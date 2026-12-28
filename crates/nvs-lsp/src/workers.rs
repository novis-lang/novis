//! The threads that analyse the index's waiting entries while the server's
//! own thread answers the client.
//!
//! `rule:ide/the-server-is-synchronous` keeps the store, the index and every
//! answer on one thread. This module moves only the analysis of a waiting
//! entry off it. A worker takes a [`Job`], analyses the entry through the
//! job's [`Snapshot`] with a session and a configuration cache of its own, and
//! sends back what it found, which owns everything it holds. It never sends
//! the `Analysed`, whose type ids belong to its worker's interner. The index
//! files each result on the server's thread in entry path order
//! ([`crate::SymbolIndex::advance`]), so the index is the one the serial loop
//! builds.
//!
//! # Decision: the workers split one graph, and never check a file twice
//!
//! A job is one of two [`Task`]s. A **plan** resolves an entry's graph, which
//! parses its files and reads their declarations and checks no body, and
//! returns the graph's files and its resolution
//! ([`Resolution`]). A **part** checks the bodies of the files it names
//! alone, against the plan's resolution, and resolves nothing. A part of a
//! graph the index knew before, which no plan resolved since, or one sent
//! after the index's change counter moved past its plan, resolves the graph
//! itself. The index plans the entry whose graph
//! it does not know, then splits the graph's files that no entry indexed and
//! no part in flight claims into one part per worker, in path order, and at
//! most 128 files a part (`index::PART_FILES`). An entry is split only once
//! every entry before it in the index's turn order was, so the first entry in
//! that order to reach a file is the one that checks it, as in the serial
//! loop. The turn order is path order, with a lending program moved before the
//! first file it lends to. The claims are kept here, on the server's thread,
//! so nothing shared is locked.
//!
//! A part leaves out every file outside it. A left-out file this worker never
//! checked counts no anonymous functions, so the names of the anonymous
//! functions in a later file may differ from a whole check's. The index
//! records no anonymous function's name, so the records are the same.
//!
//! A file a loaded extension carries has no path, so no part can name it. The
//! entry's first part checks it and every other part leaves it out, as a plan
//! does. So it is checked once per graph that reads it, and never by a plan.
//!
//! # Decision: plans run ahead of the split, in parallel
//!
//! A plan claims nothing, so the order plans come back in changes no index.
//! Once the split cursor has used the room it needs, the index plans the
//! entries past it whose graph it does not know, in path order, in the room
//! that is left ([`Pool::has_room_to_plan`]). That keeps every worker busy
//! where most entries are programs of one file: each is a plan and then one
//! part. They start once one plan came back, so the next plans read that
//! plan's parses and a library many programs share is parsed once. An entry
//! whose own file a graph that came back reaches is left for its turn, which
//! most often skips it. So is an entry that borrows the `autoload` map of a
//! waiting program whose graph is not known yet. That program's plan most
//! often loads the entry's files, and two plans in flight at once would parse
//! them twice, since neither reads the other's parses. At most twice the pool's size of graphs wait for
//! their split.
//!
//! There are `available_parallelism() - 1` workers, and at least one. They are
//! started when the first job is sent and stopped once no entry waits, so a
//! settled server has no worker thread.
//!
//! # What it costs
//!
//! One session and one configuration cache per worker, for as long as
//! entries wait, freed when the queue empties. A worker keeps its session
//! between jobs, so the workers together hold about one copy of the checked
//! output of the files they checked. Each part shares its plan's resolution
//! through an `Arc`, which the server keeps from the plan's return to the
//! split and each part frees before it sends its result: one resolution per
//! graph that waits or is in flight, and a copy of the entry's trivia, syntax index and
//! resolution diagnostics per part. Measured on `large_program` with 15
//! workers, a cold `nvs code refs` loads each file 4.52 times, as at one
//! worker, where each part resolving the graph again loaded it 41.6 times.
//! The resolution also carries the interner and the signature parts the
//! plan's check left (`crate::graph::SharedSignatures`). A part's session
//! starts from them and drops the outputs it kept, whose types are in its old
//! interner, so no worker collects the graph's signatures again. The peak
//! fell from 4.09 to 1.72 times the one-worker peak. Each part copies the
//! plan's interner at its first new type, one interner per part. A worker reads the server's parses
//! (`crate::parse_cache`), so the parses are kept once, on the server's
//! thread. Each job copies the open buffers' text, and each part one set of
//! the paths it checks. A plan is one extra resolve
//! of a graph no entry indexed yet. Plans that run ahead keep more workers
//! busy at once, and each busy worker holds its session's output, so the
//! peak grows by about a fifth on this repository. Each graph that waits
//! for its split costs its list of paths. That memory buys the latency of a
//! cold index, which the priority ordering allows.
//!
//! Measured with `bun nv lsp-start . --cold` on this repository, 16 cores, so
//! 15 workers, over 9147 files: the index settles in 5.3 s of wall time and
//! 59 s of CPU time, and peaks at 990 MB paged, 785 MB private once it
//! settles. It parses 13833 files, checks 13292 bodies, and runs up to 15
//! plans at once. Every body above one per file is a file an extension
//! carries, checked once per graph that reads it. When plans ran one at a
//! time and every plan and part checked the extension's files, it settled in
//! 20 s and checked 17520 bodies, at a peak of 808 MB paged.
//!
//! Measured with `bun nv lsp-start --copies 12 --cold --edits 5` over 972
//! files: a cold index parses and checks each file once, settles in 3.9 s and
//! peaks at 948 MB paged, 522 MB private once it settles. When each
//! worker checked every body it read, it peaked at 5752 MB. A surface edit
//! checks each file once more and peaks at about 1.1 GB paged. The live bytes
//! after each edit stay at the settled 228 MB, summed over every thread. The
//! platform heap keeps the freed pages of an edit's run, so the private bytes
//! climb to about 1 GB after 5 edits.
//!
//! A worker hands its allocator's cached blocks back before its thread ends
//! (`nvs_runtime::budget::run_then_release_pooled_blocks`). Without that, the blocks of
//! every worker that ever ran stayed allocated, up to about 1 MB per worker
//! per run, and the private bytes grew with each edit.
//!
//! **Declined:** a cap on the number of workers. The memory grew with the
//! workers because each one checked the same bodies again. A cap hid that
//! cause and made the cold index slower on every machine.

use std::collections::BTreeMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;

use crossbeam_channel::{Receiver, Sender};
use parking_lot::Mutex;
use rustc_hash::FxHashSet;

use crate::document::{Entry, Resolution, Snapshot, Work};
use crate::graph::Carried;
use crate::index::{Analysis, Planned, analyse_entry, analyse_part, plan_entry};
use crate::parse_cache::{Made, Shared};
use crate::session::Session;
use crate::tree_cache::TreeCache;

/// What a [`Job`] does with its entry.
pub(crate) enum Task {
    /// Resolve the entry's graph, check no body, and return the graph's files.
    Plan,
    /// Analyse the entry, check the bodies of these files alone, and build
    /// their records. The resolution is the plan's, which the part checks
    /// against and resolves nothing, or `None` when the part resolves the
    /// graph itself.
    Part(Arc<FxHashSet<PathBuf>>, Option<Arc<Resolution>>),
}

/// One entry for a worker to plan or analyse.
pub(crate) struct Job {
    /// The entry point, under `canonical_key`.
    pub(crate) entry: PathBuf,
    /// What the analysis reads from the store, taken when the job was sent.
    pub(crate) snapshot: Snapshot,
    /// The version of the entry's open buffer, or `NO_BUFFER`.
    pub(crate) version: i32,
    /// What the job does.
    pub(crate) task: Task,
    /// The part's place among the entry's parts. A plan is part `0`.
    pub(crate) part: usize,
    /// The index's change counter when the job was sent.
    pub(crate) change: u64,
    /// The server's pins and parses, which the worker reads before it parses.
    pub(crate) parses: Shared,
    /// The reads the server's graph recorded for the files a part checks,
    /// which the worker compares before it checks. Empty for a plan.
    pub(crate) reads: Carried,
}

/// What a worker found for one [`Job`].
pub(crate) enum Found {
    /// The graph's files in the order it loaded them, the work of resolving
    /// it, and its resolution. `None` when the entry could not be loaded.
    Plan(Option<Planned>),
    /// The part's analysis, or `None` when the entry could not be loaded.
    Part(Option<Analysis>),
    /// The job panicked. The server skips the entry until its file changes,
    /// and never analyses it on its own thread.
    Panicked,
}

/// What a worker sends back for one [`Job`].
pub(crate) struct Done {
    /// The job's entry.
    pub(crate) entry: PathBuf,
    /// The job's change counter.
    pub(crate) change: u64,
    /// The job's part.
    pub(crate) part: usize,
    /// What it found.
    pub(crate) found: Found,
    /// The parses it made, for the server to file.
    pub(crate) parses: Made,
    /// The reads of each file it checked, for the server's graph to file.
    pub(crate) reads: Carried,
}

/// A result is sent from the worker that built it to the server's thread.
const _: () = {
    const fn sendable<T: Send>() {}
    sendable::<Job>();
    sendable::<Done>();
};

/// One entry sent and not filed yet.
enum Flight {
    /// Its plan job runs.
    Planning {
        /// The change counter the job carried.
        change: u64,
    },
    /// Its parts run, or wait for its turn.
    Split {
        /// The change counter every part carried.
        change: u64,
        /// Each part's analysis once it arrived, in part order.
        parts: Vec<Option<Option<Analysis>>>,
        /// The files its parts check, held out of every later entry's parts.
        claims: Vec<PathBuf>,
    },
}

/// The workers, the jobs they run, and the results that wait for their turn.
pub(crate) struct Pool {
    /// How many workers run at most.
    size: usize,
    /// The job channel. `None` while no worker runs, and dropping it is what
    /// stops them.
    jobs: Option<(Sender<Job>, Receiver<Job>)>,
    /// The side the workers send results on, cloned into each.
    done: Sender<Done>,
    /// The side the server's thread reads results from.
    results: Receiver<Done>,
    /// One handle per running worker.
    threads: Vec<JoinHandle<()>>,
    /// Each entry sent and not filed yet.
    in_flight: BTreeMap<PathBuf, Flight>,
    /// Each file a split entry in flight checks.
    claimed: FxHashSet<PathBuf>,
    /// The graph each plan returned, for an entry not split yet.
    graphs: BTreeMap<PathBuf, Vec<PathBuf>>,
    /// The resolution each plan returned, with the change counter its job
    /// carried, for an entry not split yet.
    resolutions: BTreeMap<PathBuf, (u64, Arc<Resolution>)>,
    /// The work of the plans that arrived, for the index to count.
    work: Work,
    /// The parses the workers made, for the server to file.
    parses: Vec<Made>,
    /// The reads the workers recorded, for the server's graph to file.
    reads: Vec<Carried>,
    /// The last entry split or passed ahead of its turn, so the next look for
    /// one starts after it.
    pub(crate) cursor: Option<PathBuf>,
    /// The last entry planned or passed ahead of the split cursor, so the next
    /// look for one to plan starts after it.
    pub(crate) plan_cursor: Option<PathBuf>,
    /// Every file a graph that came back reaches, until the pool stops.
    reached: FxHashSet<PathBuf>,
    /// The entries whose job panicked, for the index to log and skip.
    panicked: Vec<PathBuf>,
}

impl std::fmt::Debug for Pool {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pool")
            .field("size", &self.size)
            .field("running", &self.threads.len())
            .field("in_flight", &self.in_flight.len())
            .field("claimed", &self.claimed.len())
            .finish_non_exhaustive()
    }
}

impl Pool {
    /// A pool of `size` workers, at least one, none of them started.
    pub(crate) fn new(size: usize) -> Self {
        let (done, results) = crossbeam_channel::unbounded();
        Self {
            size: size.max(1),
            jobs: None,
            done,
            results,
            threads: Vec::new(),
            in_flight: BTreeMap::new(),
            claimed: FxHashSet::default(),
            graphs: BTreeMap::new(),
            resolutions: BTreeMap::new(),
            work: Work::default(),
            parses: Vec::new(),
            reads: Vec::new(),
            cursor: None,
            plan_cursor: None,
            reached: FxHashSet::default(),
            panicked: Vec::new(),
        }
    }

    /// `available_parallelism() - 1` workers, and at least one: the server's
    /// own thread keeps a core for the client.
    ///
    /// A debug build takes the count from `NOVIS_INDEX_WORKERS` when it is set
    /// to a number, so `crates/nvs-cli/tests/start_cost.rs` can count a cold
    /// index at one worker and at every core on any machine. A release build
    /// never reads it: users get no setting, because the fix for a peak that
    /// grows with the workers is a peak that does not, never a cap on them.
    pub(crate) fn sized_to_the_machine() -> Self {
        #[cfg(debug_assertions)]
        if let Some(size) = std::env::var("NOVIS_INDEX_WORKERS")
            .ok()
            .and_then(|count| count.trim().parse::<usize>().ok())
        {
            return Self::new(size);
        }
        let cores = std::thread::available_parallelism().map_or(1, std::num::NonZeroUsize::get);
        Self::new(cores.saturating_sub(1))
    }

    /// How many parts an entry is split into at most: one per worker.
    pub(crate) fn size(&self) -> usize {
        self.size
    }

    /// The jobs sent whose result has not arrived.
    fn running_jobs(&self) -> usize {
        self.in_flight
            .values()
            .map(|flight| match flight {
                Flight::Planning { .. } => 1,
                Flight::Split { parts, .. } => parts.iter().filter(|part| part.is_none()).count(),
            })
            .sum()
    }

    /// Whether a job was sent and its entry is not filed yet.
    pub(crate) fn has_jobs(&self) -> bool {
        !self.in_flight.is_empty()
    }

    /// The jobs sent and not filed, arrived or not.
    fn unfiled_jobs(&self) -> usize {
        self.in_flight
            .values()
            .map(|flight| match flight {
                Flight::Planning { .. } => 1,
                Flight::Split { parts, .. } => parts.len(),
            })
            .sum()
    }

    /// Whether another entry can be sent now: a worker is free, and the
    /// results that wait for their turn stay under twice the pool's size.
    pub(crate) fn has_room(&self) -> bool {
        self.running_jobs() < self.size && self.unfiled_jobs() < 2 * self.size
    }

    /// Whether an entry past the split cursor can be planned now: there is
    /// room, one plan came back already, and the graphs that wait for their
    /// split stay under twice the pool's size.
    pub(crate) fn has_room_to_plan(&self) -> bool {
        self.has_room() && !self.reached.is_empty() && self.graphs.len() < 2 * self.size
    }

    /// Sends a plan job for its entry. Returns `false` when no worker runs and
    /// none could be started, and then nothing is in flight.
    pub(crate) fn send_plan(&mut self, job: Job) -> bool {
        let entry = job.entry.clone();
        self.in_flight
            .insert(entry.clone(), Flight::Planning { change: job.change });
        if self.dispatch(job) {
            let planning = self
                .in_flight
                .values()
                .filter(|flight| matches!(flight, Flight::Planning { .. }))
                .count();
            self.work.planned = self.work.planned.max(planning);
            return true;
        }
        self.in_flight.remove(&entry);
        false
    }

    /// Sends one entry's parts, which check `claims` between them. Returns
    /// `false` when no worker runs and none could be started, and then
    /// nothing is in flight.
    pub(crate) fn send_parts(&mut self, jobs: Vec<Job>, claims: Vec<PathBuf>) -> bool {
        let Some(first) = jobs.first() else {
            return false;
        };
        let entry = first.entry.clone();
        let change = first.change;
        self.graphs.remove(&entry);
        self.resolutions.remove(&entry);
        self.in_flight.insert(
            entry.clone(),
            Flight::Split {
                change,
                parts: jobs.iter().map(|_| None).collect(),
                claims: Vec::new(),
            },
        );
        for job in jobs {
            if !self.dispatch(job) {
                self.in_flight.remove(&entry);
                return false;
            }
        }
        self.claimed.extend(claims.iter().cloned());
        if let Some(Flight::Split { claims: kept, .. }) = self.in_flight.get_mut(&entry) {
            *kept = claims;
        }
        true
    }

    /// Puts `job` on the channel, and starts a worker for it when fewer than
    /// the pool's size run and fewer than the jobs that wait.
    fn dispatch(&mut self, job: Job) -> bool {
        let waiting = self.running_jobs();
        let (sender, receiver) = self.jobs.get_or_insert_with(crossbeam_channel::unbounded);
        if self.threads.len() < self.size && self.threads.len() < waiting {
            let receiver = receiver.clone();
            let done = self.done.clone();
            let started = std::thread::Builder::new()
                .name("nvs-lsp-index".to_owned())
                .stack_size(nvs_syntax::TREE_STACK)
                .spawn(move || work(&receiver, &done));
            // A thread the system would not start leaves the job in the
            // channel for the workers that run. With none, the entry is
            // analysed on the server's thread at its turn.
            match started {
                Ok(thread) => self.threads.push(thread),
                Err(_) if self.threads.is_empty() => return false,
                Err(_) => {}
            }
        }
        // The receiving side is kept here beside the sender, so a send fails
        // only when the pool is gone.
        sender.send(job).is_ok()
    }

    /// The side results arrive on, cloned for a `select!`.
    pub(crate) fn results(&self) -> Receiver<Done> {
        self.results.clone()
    }

    /// Files `done` beside its entry. A result of an earlier job for the same
    /// entry, which a refresh has moved the counter past, is dropped. A plan's
    /// graph is kept until the entry is split. The parses it made are kept
    /// for the server to file, whatever its counter, since a parse is right
    /// for its own text.
    pub(crate) fn receive(&mut self, done: Done) {
        let Done {
            entry,
            change: sent,
            part,
            found,
            parses,
            reads,
        } = done;
        if !parses.is_empty() {
            self.parses.push(parses);
        }
        // Reads are right for the inputs they hashed, whatever the counter,
        // so they are filed as a parse is.
        if !reads.is_empty() {
            self.reads.push(reads);
        }
        match (self.in_flight.get_mut(&entry), found) {
            (Some(Flight::Planning { change }), Found::Plan(graph)) if *change == sent => {
                self.in_flight.remove(&entry);
                // An entry that could not be loaded is planned as a graph of
                // its own file, so its turn analyses it and finds that out.
                let graph = graph.map_or_else(
                    || vec![entry.clone()],
                    |(graph, work, resolution)| {
                        self.work += work;
                        if let Some(resolution) = resolution {
                            self.resolutions.insert(entry.clone(), (sent, resolution));
                        }
                        graph
                    },
                );
                self.reached.extend(graph.iter().cloned());
                self.graphs.insert(entry, graph);
            }
            (Some(Flight::Split { change, parts, .. }), Found::Part(analysis))
                if *change == sent =>
            {
                if let Some(slot @ None) = parts.get_mut(part) {
                    *slot = Some(analysis);
                }
            }
            // The entry leaves the flight and its claims are released. A part
            // of it that arrives later finds no flight and is dropped.
            (Some(Flight::Planning { change } | Flight::Split { change, .. }), Found::Panicked)
                if *change == sent =>
            {
                if let Some(Flight::Split { claims, .. }) = self.in_flight.remove(&entry) {
                    for claim in &claims {
                        self.claimed.remove(claim);
                    }
                }
                self.panicked.push(entry);
            }
            _ => {}
        }
    }

    /// The entries whose job panicked since the last call.
    pub(crate) fn take_panicked(&mut self) -> Vec<PathBuf> {
        std::mem::take(&mut self.panicked)
    }

    /// The parts of `entry`, in part order, taken out of flight once every
    /// one arrived. Its claims are released.
    pub(crate) fn take(&mut self, entry: &Path) -> Option<(u64, Vec<Option<Analysis>>)> {
        let Some(Flight::Split { parts, .. }) = self.in_flight.get(entry) else {
            return None;
        };
        if parts.iter().any(Option::is_none) {
            return None;
        }
        let Some(Flight::Split {
            change,
            parts,
            claims,
        }) = self.in_flight.remove(entry)
        else {
            return None;
        };
        for claim in &claims {
            self.claimed.remove(claim);
        }
        Some((change, parts.into_iter().flatten().collect()))
    }

    /// Whether `entry` was sent and a result of it has not arrived.
    pub(crate) fn is_running(&self, entry: &Path) -> bool {
        match self.in_flight.get(entry) {
            Some(Flight::Planning { .. }) => true,
            Some(Flight::Split { parts, .. }) => parts.iter().any(Option::is_none),
            None => false,
        }
    }

    /// Whether `entry` was sent and is not filed yet.
    pub(crate) fn is_sent(&self, entry: &Path) -> bool {
        self.in_flight.contains_key(entry)
    }

    /// Whether a graph that came back reaches `file`.
    pub(crate) fn is_reached(&self, file: &Path) -> bool {
        self.reached.contains(file)
    }

    /// Whether `entry`'s plan job runs.
    pub(crate) fn is_planning(&self, entry: &Path) -> bool {
        matches!(self.in_flight.get(entry), Some(Flight::Planning { .. }))
    }

    /// Whether `entry` was split and not filed yet.
    pub(crate) fn is_split(&self, entry: &Path) -> bool {
        matches!(self.in_flight.get(entry), Some(Flight::Split { .. }))
    }

    /// Whether a split entry in flight checks `file`.
    pub(crate) fn is_claimed(&self, file: &Path) -> bool {
        self.claimed.contains(file)
    }

    /// The graph a plan returned for `entry`, until it is split.
    pub(crate) fn graph(&self, entry: &Path) -> Option<&[PathBuf]> {
        self.graphs.get(entry).map(Vec::as_slice)
    }

    /// Takes the resolution a plan returned for `entry`, where the plan's job
    /// carried the change counter `change`. One planned at another counter
    /// may have read a file that changed since, and is dropped.
    pub(crate) fn take_resolution(&mut self, entry: &Path, change: u64) -> Option<Arc<Resolution>> {
        let (planned, resolution) = self.resolutions.remove(entry)?;
        (planned == change).then_some(resolution)
    }

    /// Forgets every entry `keep` does not keep: its flight, its claims and
    /// its plan. A result that arrives for it later is dropped.
    pub(crate) fn retain(&mut self, keep: impl Fn(&Path) -> bool) {
        let gone: Vec<PathBuf> = self
            .in_flight
            .keys()
            .filter(|entry| !keep(entry))
            .cloned()
            .collect();
        for entry in gone {
            if let Some(Flight::Split { claims, .. }) = self.in_flight.remove(&entry) {
                for claim in &claims {
                    self.claimed.remove(claim);
                }
            }
        }
        self.graphs.retain(|entry, _| keep(entry));
        self.resolutions.retain(|entry, _| keep(entry));
    }

    /// The work of the plans that arrived since the last call.
    pub(crate) fn take_work(&mut self) -> Work {
        std::mem::take(&mut self.work)
    }

    /// The parses the workers made since the last call.
    pub(crate) fn take_parses(&mut self) -> Vec<Made> {
        std::mem::take(&mut self.parses)
    }

    /// The reads the workers recorded since the last call.
    pub(crate) fn take_reads(&mut self) -> Vec<Carried> {
        std::mem::take(&mut self.reads)
    }

    /// Takes every result that already arrived, without waiting.
    pub(crate) fn collect(&mut self) {
        while let Ok(done) = self.results.try_recv() {
            self.receive(done);
        }
    }

    /// Waits for one result and files it. Returns `false` when every job in
    /// flight has its result already, so nothing more could arrive.
    pub(crate) fn wait(&mut self) -> bool {
        if self.running_jobs() == 0 {
            return false;
        }
        match self.results.recv() {
            Ok(done) => {
                self.receive(done);
                true
            }
            Err(_) => false,
        }
    }

    /// Stops every worker, and waits for each to end. A worker ends once the
    /// job channel closes and its own job, if it has one, is done. The results
    /// nobody will file are dropped with it.
    pub(crate) fn stop(&mut self) {
        self.jobs = None;
        for thread in self.threads.drain(..) {
            let _ = thread.join();
        }
        // A new pool in place of this one, its size and its unfiled work
        // kept: every table and the result channel are freed, not emptied,
        // so a stopped pool holds the same bytes whatever it ran.
        let mut fresh = Self::new(self.size);
        fresh.work = std::mem::take(&mut self.work);
        *self = fresh;
    }

    /// How many worker threads run.
    pub(crate) fn running(&self) -> usize {
        self.threads.len()
    }
}

/// One worker: runs each job it takes until the job channel closes. It keeps
/// its session between jobs. Before the thread ends, it frees the session and
/// hands its allocator's cached blocks back, which nothing else could use.
fn work(jobs: &Receiver<Job>, done: &Sender<Done>) {
    nvs_runtime::budget::run_then_release_pooled_blocks(|| run_jobs(jobs, done));
}

/// The loop of [`work`], which owns everything the worker holds.
fn run_jobs(jobs: &Receiver<Job>, done: &Sender<Done>) {
    let mut session = Session::default();
    let mut trees = TreeCache::default();
    while let Ok(job) = jobs.recv() {
        let at = Entry {
            path: &job.entry,
            key: &job.entry,
        };
        // A panic in one job is that entry's result, `Found::Panicked`, and
        // not a server that waits for ever. Adopting the server's parses and
        // taking the new ones run inside the guard too. The caches it may have
        // left half written are started again, and its parses are dropped.
        let ran = catch_unwind(AssertUnwindSafe(|| {
            session.parses.adopt(job.parses.clone());
            session.adopt(job.reads.clone());
            if panics_on(&job.entry) {
                panic!("a check made to panic for a test");
            }
            let found = match &job.task {
                Task::Plan => Found::Plan(plan_entry(
                    &job.snapshot,
                    &mut session,
                    &mut trees,
                    at,
                    job.version,
                )),
                Task::Part(files, Some(resolution)) => Found::Part(
                    analyse_part(
                        &job.snapshot,
                        &mut session,
                        &mut trees,
                        resolution,
                        at,
                        job.version,
                        |key| !files.contains(key),
                        files.contains(&job.entry),
                        job.part == 0,
                    )
                    .map(|(_, analysis)| analysis),
                ),
                Task::Part(files, None) => Found::Part(
                    analyse_entry(
                        &job.snapshot,
                        &mut session,
                        &mut trees,
                        at,
                        job.version,
                        |key| !files.contains(key),
                        files.contains(&job.entry),
                        job.part == 0,
                    )
                    .map(|(_, analysis)| analysis),
                ),
            };
            (found, session.parses.take_made(), session.take_fresh())
        }));
        let (found, parses, reads) = ran.unwrap_or_else(|_| {
            session = Session::default();
            trees = TreeCache::default();
            (Found::Panicked, Made::default(), Carried::default())
        });
        // What the job read is freed before its result is sent: the copied
        // buffers, the shared parses and the plan's resolution. The server files
        // the result at once, so a job freed after it would add its memory to
        // the peak whenever the system pauses this thread in between.
        let Job {
            entry,
            change,
            part,
            snapshot,
            task,
            parses: shared,
            reads: recorded,
            version: _,
        } = job;
        drop((snapshot, task, shared, recorded));
        let sent = done.send(Done {
            entry,
            change,
            part,
            found,
            parses,
            reads,
        });
        if sent.is_err() {
            return;
        }
    }
}

/// Whether [`panic_on_worker`] set a file name. One load per job, and the lock
/// is taken only in a test that set one.
static PANIC_ARMED: AtomicBool = AtomicBool::new(false);

/// The file name whose job panics on a worker.
static PANIC_ON: Mutex<Option<PathBuf>> = Mutex::new(None);

/// Makes every worker job of an entry whose path ends in `name` panic, or
/// stops that with `None`. For `tests/worker_panic.rs`; no server sets it.
#[doc(hidden)]
pub fn panic_on_worker(name: Option<PathBuf>) {
    let mut held = PANIC_ON.lock();
    PANIC_ARMED.store(name.is_some(), Ordering::Release);
    *held = name;
}

/// Whether [`panic_on_worker`] names `entry`.
fn panics_on(entry: &Path) -> bool {
    if !PANIC_ARMED.load(Ordering::Acquire) {
        return false;
    }
    PANIC_ON
        .lock()
        .as_deref()
        .is_some_and(|name| entry.ends_with(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A worker frees what a job read before it sends the result, so the server never files a
    /// result while the worker still has the plan's resolution. The channel has no room, so the
    /// worker stays inside its send until the result is taken. A job it still had there would
    /// never be freed before that.
    #[test]
    fn a_job_is_freed_before_its_result_arrives() {
        let dir = nvs_repo::scratch("lsp-workers-job-freed");
        let path = dir.join("app.nvs");
        std::fs::write(&path, "<?nvs\necho 1;\n").expect("the scratch folder is writable");
        let entry = nvs_diagnostics::canonical_key(&path);
        let documents = crate::Documents::new();
        let files = Arc::new(FxHashSet::from_iter([entry.clone()]));
        let (jobs, taken) = crossbeam_channel::unbounded();
        let (done, results) = crossbeam_channel::bounded(0);
        let worker = std::thread::spawn(move || work(&taken, &done));
        let job = Job {
            entry: entry.clone(),
            snapshot: documents.snapshot(),
            version: crate::index::NO_BUFFER,
            task: Task::Part(Arc::clone(&files), None),
            part: 0,
            change: 0,
            parses: documents.share_parses([]),
            reads: Carried::default(),
        };
        assert!(jobs.send(job).is_ok(), "the worker runs");
        let started = std::time::Instant::now();
        while Arc::strong_count(&files) > 1 {
            assert!(
                started.elapsed() < std::time::Duration::from_secs(30),
                "the worker sends its result with the job still there"
            );
            std::thread::yield_now();
        }
        let result = results.recv().expect("the worker sends a result");
        assert!(matches!(result.found, Found::Part(Some(_))));
        drop(jobs);
        worker.join().expect("the worker ends");
    }
}
