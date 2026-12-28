//! The blocking pool: where a call that has no readiness to wait on runs, so
//! that it runs somewhere other than on a core.
//!
//! `rule:http-server/a-core-is-never-blocked-on-a-syscall`
//! is this module's specification and its one home: filesystem calls, name
//! resolution and waiting on a child process go here, the reactor thread issues
//! no call that can block on external state, and the pool is **bounded at twice
//! the core count**. A socket read is not one of these — [`crate::net`] parks on
//! readiness and hands the core back, which is the cheaper mechanism and the one
//! to reach for whenever the kernel can report the wait.
//!
//! # What a handoff is, end to end
//!
//! [`run`] is the whole of it. On the core: take a [`RemoteWake`](reactor::RemoteWake) for the
//! running task, box the work with that handle and a slot for its answer, hand
//! it to this thread's pool, and park. Off the core: run it, put the outcome in
//! the slot, and drop the handle, which wakes the task. Back on the core: take
//! the answer out of the slot and return it — or park again, because a wake is
//! always a hint ([`crate::reactor`]'s rule 2), and here that means *the slot is
//! the record and the wake only ends the wait*.
//!
//! **Off a core, [`run`] simply calls the function.** There is no core to hand
//! back, so there is nothing to protect and no reason to pay a thread handoff —
//! the same answer [`crate::timer::park_until`] gives a sleep, for the same
//! reason.
//!
//! # A thread held for a walk
//!
//! [`pin`] is the same handoff kept open. Where [`run`] hands over one Rust closure
//! and takes its answer back, `pin` hands over a Rust closure that *stays* on the
//! thread, holding state the core cannot be given — a cursor that borrows the
//! thing it is walking — and answers one [`Pinned::ask`] at a time. The park is
//! per question and identical: a [`RemoteWake`](reactor::RemoteWake) out with
//! the question, the answer read off a channel, the wake only ending the wait.
//!
//! A SQLite transaction a program opens is the other user: its thread runs each statement the
//! core sends it, so the writer that holds the file's lock never waits for a free thread.
//!
//! A pinned thread is outside [`bound`]. While a walk or a transaction keeps a
//! thread, the pool may start one more, so open transactions never stop another
//! request's file read. [`pin`]'s own docs say what that spends.
//!
//! # A job that waits for something else
//!
//! A job of [`run`] can also wait for something that is not this machine's disk: a
//! child process, a name server, or the lock another request has on a database.
//! Such a job calls [`outside_the_bound`] first, and its thread then counts as a
//! pinned one until the job ends. So a few slow child processes never stop another
//! request's file read either.
//!
//! # The bound, and what the pool spends
//!
//! [`bound`] threads, lazily: a thread is started only when work arrives and
//! every existing one is busy, so the ordinary steady state of a worker doing no
//! blocking work is **no threads at all**. What `rule:programs/memory-priority` asks to be said out
//! loud: at most [`bound`] OS thread stacks per worker, reserved by the platform
//! and resident only in what a job touches, plus one boxed Rust closure per job in
//! flight. That is O(cores) and O(in-flight); nothing here grows with requests
//! served, which is the property that makes an unbounded pool the wrong default
//! rather than a generous one. Each [`pin`] and each job that called
//! [`outside_the_bound`] adds one thread to the most the pool may have, until it
//! ends. That is O(walks and waits open at once) and so still O(in-flight).
//! A job whose task stopped waiting is not in flight any more, and
//! [`MOST_LEFT_RUNNING`] bounds those.
//! A pool with nothing to do ends at its core's rest, threads and all
//! ([`collect_idle_threads`]). A pool that runs a job at the rest ends when it
//! has nothing to do, and its last job's thread wakes the core to end it
//! ([`end_pool_when_idle`]). So a rested core holds no pool once its jobs end.
//!
//! A pool is **per worker** and its threads are its own. That is
//! `rule:http-server/a-core-is-never-blocked-on-a-syscall`'s word,
//! and it is also what keeps this crate shared-nothing: a queue shared between
//! cores would be one piece of contended state on the request path, and the
//! [`RemoteWake`](reactor::RemoteWake) a job carries is already per-core because the reactor it pokes
//! is.
//!
//! # A job that panics does not shrink the pool
//!
//! Two containments, and they are not the same one. [`run`] catches the panic of
//! the function it was given and carries it back to the *task's own stack*,
//! where it resumes and meets the containment boundary `rule:http-server/containment-does-not-end-at-the-helper` put at the
//! task root — a panicking `Core\IO` call fails one request, exactly as it
//! would have on the core. The pool thread catches anything that still escapes a
//! job, because a thread lost to an unwind is a thread the bound above no longer
//! accounts for. In both cases the [`RemoteWake`](reactor::RemoteWake) fires from its own `Drop`, so
//! a task is never left parked on an answer that has stopped coming.

use parking_lot::{Condvar, Mutex};
use std::collections::VecDeque;
use std::panic::AssertUnwindSafe;
use std::sync::Arc;

use std::time::{Duration, Instant};

use crate::affinity::process_cpus;
use crate::cpuclock::ThreadClock;
use crate::reactor;
use crate::scheduler::{PastWallTime, Waiting, current_task, suspend_current};

/// A unit of work handed off the core.
struct Job {
    run: Box<dyn FnOnce(&Release<'_>) + Send + 'static>,
    /// Whether this is a [`pin`], which [`Queue::pinned`] counts until it returns.
    pins: bool,
}

/// How many threads one worker's pool may have for jobs that are not a [`pin`].
///
/// **Twice the core count**, which is `rule:http-server/a-core-is-never-blocked-on-a-syscall`'s number and its reasoning:
/// blocking work is waiting rather than computing, so a core may have several
/// calls outstanding at once, and the factor is what lets it — while the *bound*
/// is what keeps a workload's blocking fan-out from turning into a thread count
/// nothing accounts for. One core when the platform will not say how many CPUs there
/// are, matching [`process_cpus`]'s own answer for that case.
///
/// The count is the process's and not the calling thread's. On Linux a pinned worker
/// can run on one CPU only, and a pool of two threads would be full with two slow
/// file reads. Every other request on that worker would then wait for them.
#[must_use]
pub fn bound() -> usize {
    process_cpus().len().max(1) * 2
}

/// How many jobs one worker's pool may have running whose task stopped waiting.
/// While it has that many, [`run_until`] starts no other job.
///
/// Such a job is a name lookup in almost every case, and nothing can stop it: its
/// thread stays until the system's resolver gives up, which can take many seconds.
/// Its request may have ended by then, so no bound of requests counts it. Without
/// this number a slow name server would start threads at the rate of the requests.
///
/// It is large, because a full count makes the worker's other lookups fail too. It
/// spends at most this many thread stacks per worker, resident only in what a
/// lookup touches.
const MOST_LEFT_RUNNING: usize = 128;

/// What the pool's threads and their feeder share.
struct Shared {
    queue: Mutex<Queue>,
    /// Signalled for each job pushed and broadcast once at shutdown.
    work: Condvar,
    /// Ends the poll of the core that built the pool, so the core ends a pool
    /// that was running a job at its rest once the pool is idle
    /// ([`Queue::end_when_idle`]). `None` for a pool built with no reactor on
    /// its thread.
    core: Option<reactor::Poke>,
}

impl Shared {
    /// Called with the lock held after a job freed its thread. Takes
    /// [`Queue::end_when_idle`] and returns whether the core is to be poked,
    /// which is when the pool now has nothing to do.
    fn ends_now(queue: &mut Queue) -> bool {
        if queue.end_when_idle && queue.busy == 0 && queue.jobs.is_empty() {
            queue.end_when_idle = false;
            return true;
        }
        false
    }

    /// Pokes the pool's core, so its next wait ends the pool.
    fn poke_core(&self) {
        if let Some(core) = &self.core {
            core.poke();
        }
    }
}

/// The queue itself, and the state that decides whether a new thread is started
/// for a job or an existing one is woken for it.
struct Queue {
    jobs: VecDeque<Job>,
    /// How many threads the pool has. It is at most the bound and [`Self::pinned`]
    /// together.
    threads: usize,
    /// How many [`pin`]s are queued or running, and how many running jobs called
    /// [`outside_the_bound`]. Each allows the pool one thread above its bound. It
    /// goes up as the pin is queued or the job makes that call, and down when the
    /// job frees its thread. A thread that then looks for work ends if the pool has
    /// too many.
    pinned: usize,
    /// How many running jobs have a task that stopped waiting at its deadline
    /// ([`run_until`]). It goes up as the task leaves and down as the job ends.
    left_running: usize,
    /// How many threads are running a job. A thread that is not busy is free:
    /// parked on [`Shared::work`], or about to look at the queue again. A job
    /// pushed when there are more jobs queued than free threads is the whole
    /// test for starting another.
    ///
    /// A count of work rather than of parked threads, because a thread counts
    /// as free from the moment its job [`Release`]s it, which is before the
    /// task it answered is woken. A thread that is still on its way back to the
    /// wait is therefore never a reason to start a second one, so a task making
    /// one blocking call after another uses one thread on every run, however
    /// the two threads are scheduled. Counting parked threads made that
    /// depend on whether the pool thread reached its wait before the task
    /// submitted its next call.
    busy: usize,
    /// Set once, by [`BlockingPool::drop`]. A thread that sees it with an empty
    /// queue returns rather than waiting again.
    shutdown: bool,
    /// How many times the pool's core asked its idle threads to give their
    /// memory back ([`collect_idle_threads`]). Each thread keeps the count it
    /// last acted on.
    collects: u64,
    /// Set by a rest of the pool's core that found a job running
    /// ([`end_pool_when_idle`]). The thread that leaves the pool with nothing to
    /// do clears it and pokes the core ([`Shared::core`]), and the core ends the
    /// pool at its next wait.
    end_when_idle: bool,
}

impl Queue {
    /// Whether a job waits that no free thread will take, and the pool may have
    /// one thread more than it has.
    fn needs_a_thread(&self, bound: usize) -> bool {
        let free = self.threads.saturating_sub(self.busy);
        self.jobs.len() > free && self.threads < bound.saturating_add(self.pinned)
    }

    /// Counts a job's thread as free, and gives back the extra thread of a job
    /// that was outside the bound. Returns whether the pool's core is to be
    /// poked, as [`Shared::ends_now`] says.
    fn job_ended(&mut self, outside: bool) -> bool {
        self.busy -= 1;
        if outside {
            self.pinned -= 1;
        }
        Shared::ends_now(self)
    }
}

/// One worker's supply of threads for calls that cannot be waited on.
///
/// Created on the worker's thread and dropped with it — see this module's docs
/// for why a pool is per worker rather than per process. Dropping it tells every
/// thread to stop and does **not** wait for them; [`BlockingPool::drop`] owns
/// the reason, which is a real deadlock and not a preference.
pub struct BlockingPool {
    shared: Arc<Shared>,
    bound: usize,
    /// [`MOST_LEFT_RUNNING`], or a smaller number in a test.
    most_left_running: usize,
}

impl std::fmt::Debug for BlockingPool {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (threads, pinned, queued) = {
            let queue = self.shared.queue.lock();
            (queue.threads, queue.pinned, queue.jobs.len())
        };
        f.debug_struct("BlockingPool")
            .field("threads", &threads)
            .field("bound", &self.bound)
            .field("pinned", &pinned)
            .field("queued", &queued)
            .finish()
    }
}

impl Default for BlockingPool {
    fn default() -> Self {
        Self::new(bound())
    }
}

impl BlockingPool {
    /// An empty pool that will start at most `bound` threads, and one more for
    /// each open [`pin`].
    ///
    /// No thread is started here: the first one arrives with the first job, so
    /// a worker that never blocks never pays for this at all. `bound` is
    /// clamped up to one, because a pool that may start no threads is a queue
    /// nothing drains. The pool keeps a [`reactor::Poke`] for the reactor of the
    /// thread that builds it, if it has one.
    #[must_use]
    pub fn new(bound: usize) -> Self {
        Self {
            shared: Arc::new(Shared {
                queue: Mutex::new(Queue {
                    jobs: VecDeque::new(),
                    threads: 0,
                    pinned: 0,
                    left_running: 0,
                    busy: 0,
                    shutdown: false,
                    collects: 0,
                    end_when_idle: false,
                }),
                work: Condvar::new(),
                core: reactor::poke_this_core(),
            }),
            bound: bound.max(1),
            most_left_running: MOST_LEFT_RUNNING,
        }
    }

    /// Hands `job` to the pool, starting a thread for it if every existing one
    /// is busy and the bound allows another.
    ///
    /// At the bound the job waits in the queue instead, which is the bound
    /// doing its job rather than a failure: the alternative — refusing the work
    /// — would put an error on every filesystem call that means nothing but
    /// "the machine is busy", and the alternative to *that* is the unbounded
    /// pool `rule:http-server/a-core-is-never-blocked-on-a-syscall` rejects.
    pub fn submit<F>(&mut self, job: F)
    where
        F: FnOnce() + Send + 'static,
    {
        self.submit_releasing(move |_: &Release<'_>| job());
    }

    /// [`Self::submit`] for a [`pin`], which keeps its thread for a whole walk or
    /// transaction. The pool may have one thread more until `job` returns, so the
    /// job never waits for a thread that another pin keeps.
    fn submit_pin<F>(&mut self, job: F)
    where
        F: FnOnce() + Send + 'static,
    {
        self.push(Job {
            run: Box::new(move |_: &Release<'_>| job()),
            pins: true,
        });
    }

    /// [`Self::submit`] for a job that frees its thread before it is done:
    /// [`run`]'s, which calls [`Release::release`] before it publishes its
    /// answer. Any other job holds its thread until it returns.
    fn submit_releasing<F>(&mut self, job: F)
    where
        F: FnOnce(&Release<'_>) + Send + 'static,
    {
        self.push(Job {
            run: Box::new(job),
            pins: false,
        });
    }

    /// Queues `job`, and starts a thread for it or wakes one.
    fn push(&mut self, job: Job) {
        let mut queue = self.shared.queue.lock();
        if job.pins {
            queue.pinned += 1;
        }
        queue.jobs.push_back(job);
        let start_one = queue.needs_a_thread(self.bound);
        if start_one {
            queue.threads += 1;
        }
        drop(queue);

        if start_one {
            start_thread(&self.shared, self.bound);
        } else {
            // One job, one wake: `notify_all` here would wake every idle thread
            // to have all but one of them find the queue empty and park again.
            self.shared.work.notify_one();
        }
    }

    /// How many threads this pool has.
    #[must_use]
    pub fn threads(&self) -> usize {
        self.shared.queue.lock().threads
    }

    /// The most threads this pool may have while no [`pin`] is open and no job is
    /// [`outside_the_bound`].
    #[must_use]
    pub fn bound(&self) -> usize {
        self.bound
    }

    /// How many jobs are waiting for a thread.
    #[must_use]
    pub fn queued(&self) -> usize {
        self.shared.queue.lock().jobs.len()
    }
}

/// Starts one thread of the pool, which the caller has already counted in
/// [`Queue::threads`].
///
/// A thread that the OS refuses is not an error the caller can do anything
/// with — the job is already queued and whatever threads exist will reach
/// it — so a refusal leaves the pool one thread smaller and the queue
/// draining more slowly, which is the same shape as being at the bound.
fn start_thread(shared: &Arc<Shared>, bound: usize) {
    let of_pool = Arc::clone(shared);
    let started = std::thread::Builder::new()
        .name("nvs-blocking".to_owned())
        // A server compiles on this pool, and the tallest tree the parser takes
        // needs more than the 2 MiB that a thread has by default. It spends
        // address space alone, because a page is committed when it is touched.
        .stack_size(crate::stack::DEEP_STACK_SIZE)
        // A pool ends at a core's rest, so a thread ends before the process
        // does, and hands its cached blocks back as it ends.
        .spawn(move || {
            nvs_runtime::budget::run_then_release_pooled_blocks(|| {
                MINE.set(Some((Arc::clone(&of_pool), bound)));
                run_jobs(&of_pool, bound);
                MINE.set(None);
            });
        });
    if started.is_err() {
        shared.queue.lock().threads -= 1;
        // Nothing is idle by construction here, so this only matters if a
        // thread is about to become idle; the wake costs a syscall at most.
        shared.work.notify_one();
    }
}

impl Drop for BlockingPool {
    fn drop(&mut self) {
        {
            let mut queue = self.shared.queue.lock();
            queue.shutdown = true;
        }
        self.shared.work.notify_all();
        // And **no join**, which is not the obvious choice and is not a
        // shortcut. This pool lives in a thread-local, so its drop runs from a
        // TLS destructor — and on Windows those run under the loader lock,
        // while a thread being joined needs that same lock to run its own
        // destructors and exit. Joining here deadlocks the worker at the one
        // moment it is trying to finish, which is the wedge `rule:http-server/a-requests-blast-radius-is-bounded-at-four-tiers` is about,
        // arriving from the teardown path rather than from a request.
        //
        // What the threads do instead: each sees `shutdown` the next time it
        // looks for work and returns, and the `Arc` above keeps the queue alive
        // until the last of them is gone. A job still running keeps running —
        // its `RemoteWake` fires into a reactor that may already be closed,
        // which `RemoteWake`'s own docs record as inert rather than unsound.
    }
}

/// What a running job is given to free its thread before it returns.
///
/// [`run`]'s job calls [`Self::release`] once its answer is ready and before it
/// publishes it. From then on the pool counts the thread as free, so the task
/// the answer wakes cannot see a busy thread that is only on its way back to
/// the queue. A job that never calls it is released when it returns.
struct Release<'a> {
    shared: &'a Shared,
    released: std::cell::Cell<bool>,
}

impl Release<'_> {
    /// Counts this thread as free. A second call does nothing.
    fn release(&self) {
        if !self.released.replace(true) {
            let ends = self.shared.queue.lock().job_ended(OUTSIDE.take());
            if ends {
                self.shared.poke_core();
            }
        }
    }
}

/// One pool thread's whole life: take a job, run it, wait for the next.
///
/// A thread that looks for work returns when the pool has more threads than
/// `bound` and the jobs outside it allow. The other threads take the queued jobs.
fn run_jobs(shared: &Shared, bound: usize) {
    // Whether the last job returned without releasing its thread, so the
    // count comes down under the lock the next look at the queue takes anyway.
    let mut owed = false;
    let mut collected = 0;
    loop {
        let mut queue = shared.queue.lock();
        let ends = std::mem::take(&mut owed) && queue.job_ended(OUTSIDE.take());
        let retires = queue.threads > bound.saturating_add(queue.pinned);
        if retires {
            queue.threads -= 1;
        }
        if ends || retires {
            drop(queue);
            if ends {
                shared.poke_core();
            }
            if retires {
                return;
            }
            queue = shared.queue.lock();
        }
        let job = loop {
            if let Some(job) = queue.jobs.pop_front() {
                break job;
            }
            if queue.shutdown {
                return;
            }
            if queue.collects != collected {
                collected = queue.collects;
                drop(queue);
                nvs_runtime::budget::release_pooled_blocks();
                queue = shared.queue.lock();
                continue;
            }
            shared.work.wait(&mut queue);
        };
        queue.busy += 1;
        drop(queue);
        let Job { run, pins } = job;
        OUTSIDE.set(pins);
        let release = Release {
            shared,
            released: std::cell::Cell::new(false),
        };
        // The lock is not held while the job runs — a slow call is the whole
        // reason the pool exists — and a panic escaping a job is
        // swallowed rather than allowed to end this thread, which would shrink
        // the pool below what its bound accounts for. `run` has already turned
        // its own function's panic into a value by this point; what this
        // catches is a job submitted directly.
        let _ = std::panic::catch_unwind(AssertUnwindSafe(|| run(&release)));
        owed = !release.released.get();
    }
}

thread_local! {
    /// This thread's pool, built on first use and dropped with the thread.
    ///
    /// Lazily rather than installed by [`crate::Worker`], because a worker that
    /// never makes a blocking call should not own a queue and a mutex to prove
    /// it, and because the thread-local is what lets [`run`] be reachable from
    /// a `Core` member that was handed nothing but its arguments — the same
    /// route, and the same reasoning, as [`crate::reactor::with_current`].
    static POOL: std::cell::RefCell<Option<BlockingPool>> =
        const { std::cell::RefCell::new(None) };

    /// This thread's CPU clock when the job it is running started, or `None`
    /// outside a job. [`run`] sets it for the length of its job, and
    /// [`Asked::next_question`] for each question of a walk. [`job_cpu`] reads it.
    static JOB_STARTED: std::cell::Cell<Option<Duration>> = const { std::cell::Cell::new(None) };

    /// The pool this thread works for and that pool's bound, or `None` on a thread
    /// of no pool. [`outside_the_bound`] reads it.
    static MINE: std::cell::RefCell<Option<(Arc<Shared>, usize)>> =
        const { std::cell::RefCell::new(None) };

    /// Whether [`Queue::pinned`] counts the job this pool thread runs. It is set as
    /// a [`pin`] starts and by [`outside_the_bound`], and cleared as the job frees
    /// its thread.
    static OUTSIDE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Takes the running job out of its pool's [`bound`], until the job ends.
///
/// A job calls this before it waits for something that is not this machine's disk:
/// a child process, a name server, or a lock another request has. Such a wait can
/// take as long as the other side likes. Inside the bound, a few of them would keep
/// every thread, and every other request of the worker that reads a file would wait
/// for them (`rule:http-server/a-core-is-never-blocked-on-a-syscall`).
///
/// The pool may then have one thread more. One is started here, on the pool thread,
/// when a job is already queued with no free thread to take it. A thread above the
/// bound ends once the job is done.
///
/// A second call in one job does nothing, and neither does a call on a thread that
/// belongs to no pool, where [`run`] runs its job in place.
///
/// **What it spends**: one uncontended lock per call, and one thread stack for each
/// job that waits while the pool is full. The caller's own limit caps how many
/// there are: a child process is started before anything waits for it, and
/// `[db.<name>.pool] max` caps the statements. A job whose task left at a deadline
/// is capped by [`MOST_LEFT_RUNNING`].
pub fn outside_the_bound() {
    MINE.with_borrow(|mine| {
        let Some((shared, bound)) = mine else {
            return;
        };
        if OUTSIDE.replace(true) {
            return;
        }
        let start_one = {
            let mut queue = shared.queue.lock();
            queue.pinned += 1;
            let start_one = queue.needs_a_thread(*bound);
            if start_one {
                queue.threads += 1;
            }
            start_one
        };
        if start_one {
            start_thread(shared, *bound);
        }
    });
}

/// Ends the calling core's pool when no thread of it runs a job and no job
/// waits. Otherwise asks every idle thread to hand its allocator's cached
/// blocks back and give its heap's empty pages to the system, once, and a
/// thread running a job does it when the job ends and the queue is empty.
/// A pool that runs a job is ended once it has nothing to do, as
/// [`end_pool_when_idle`] says. Returns whether the core still has a pool.
///
/// A core calls it when it rests and when it collects ([`crate::quiet`]).
/// **An idle pool ends whole, its threads with it.** Each thread the pool
/// started stays until the pool ends, with its name and its own
/// thread-local state. A pool kept at rest would hold as many threads as the
/// busiest moment since the process started, so the resting live heap would
/// depend on what ran before (`rule:programs/memory-comes-back-to-its-baseline`).
/// An ended thread releases its allocator's cached blocks as it ends
/// ([`start_thread`]). Cost: the first blocking
/// call after a rest starts a thread again, at most once per short idle.
pub(crate) fn collect_idle_threads() -> bool {
    end_pool(true)
}

/// Ends the calling core's pool when it has nothing to do, and returns whether
/// the core still has a pool.
///
/// **A pool that runs a job at the core's rest ends when the job ends.** The
/// call records that in the pool ([`Queue::end_when_idle`]). The pool thread
/// that leaves the pool with nothing to do pokes the core's reactor
/// ([`reactor::Poke`]), which wakes no task and so is no turn of work. The
/// resting core calls this again at that wait and ends the pool. A pool thread
/// cannot end the pool itself, because the pool lives in the core's
/// thread-local ([`BlockingPool::drop`]). Cost: one poke per rest that found a
/// job running, and nothing on the job path but a flag read under the lock
/// the job's end already takes.
pub(crate) fn end_pool_when_idle() -> bool {
    end_pool(false)
}

/// [`collect_idle_threads`] when `collect` is set, and [`end_pool_when_idle`]
/// when it is not.
fn end_pool(collect: bool) -> bool {
    POOL.try_with(|slot| {
        let Ok(mut slot) = slot.try_borrow_mut() else {
            return false;
        };
        let Some(pool) = slot.as_ref() else {
            return false;
        };
        let idle = {
            let mut queue = pool.shared.queue.lock();
            let idle = queue.busy == 0 && queue.jobs.is_empty();
            if !idle {
                queue.end_when_idle = true;
                if collect {
                    queue.collects += 1;
                }
            }
            idle
        };
        if idle {
            // The pool's drop tells every thread to end.
            drop(slot.take());
            return false;
        }
        if collect {
            pool.shared.work.notify_all();
        }
        true
    })
    .unwrap_or(false)
}

/// The CPU time the job running on this thread has spent so far, or `None`
/// outside a job and on a platform with no thread clock ([`crate::cpuclock`]).
///
/// What a job checks to stop itself near its request's `[limits] cpu_time`:
/// the request is charged for the job only when its answer lands, so a long job
/// is the one place the ceiling is not checked while the time is spent.
/// `nvs_db::sqlite::Interrupt` asks it from SQLite's progress handler. Each call
/// is one clock read.
#[must_use]
pub fn job_cpu() -> Option<Duration> {
    let started = JOB_STARTED.get()?;
    Some(cpu_now()?.saturating_sub(started))
}

/// Runs `f` on this thread as one job, so [`job_cpu`] measures it there too.
///
/// [`run`]'s way for a thread with no task or no reactor, which runs the job
/// where it is asked. The outer reading is put back afterwards, on the
/// panicking path as well.
fn inline<T>(f: impl FnOnce() -> T) -> T {
    struct Restore(Option<Duration>);
    impl Drop for Restore {
        fn drop(&mut self) {
            JOB_STARTED.set(self.0);
        }
    }
    let _restore = Restore(JOB_STARTED.replace(cpu_now()));
    f()
}

/// Whether this thread is inside a job, for [`crate::thread_state`].
pub(crate) fn runs_a_job() -> bool {
    JOB_STARTED.get().is_some()
}

/// Runs `f` against this thread's pool, building one if this is its first job.
///
/// # Panics
///
/// If a borrow is already outstanding on this thread, which means one was held
/// across a suspend point. [`run`] takes it for the submission alone and drops
/// it before it parks, which is the reactor's borrow rule applied to the pool.
fn with_pool<T>(f: impl FnOnce(&mut BlockingPool) -> T) -> T {
    POOL.with_borrow_mut(|slot| f(slot.get_or_insert_with(BlockingPool::default)))
}

/// How many threads this thread's pool has, and its bound.
///
/// `(0, _)` for a thread that has never made a blocking call, which is what a
/// worker serving only sockets stays at.
#[must_use]
pub fn pool_size() -> (usize, usize) {
    with_pool(|pool| (pool.threads(), pool.bound()))
}

/// Sets this thread's pool bound to `n` threads, before its first job.
///
/// A test hook, as `nvs_runtime::budget::skip_idle_time` is one: a test that
/// needs a core's pool to be full with few jobs sets a small bound. No
/// configuration key reaches it. `n` is clamped up to one, as
/// [`BlockingPool::new`] clamps it.
///
/// # Panics
///
/// If this thread's pool has already started a thread, because a bound set
/// then would not hold for the jobs already running.
#[doc(hidden)]
pub fn bound_this_core(n: usize) {
    POOL.with_borrow_mut(|slot| {
        assert!(
            slot.as_ref().is_none_or(|pool| pool.threads() == 0),
            "bound_this_core is called before the pool's first job"
        );
        *slot = Some(BlockingPool::new(n));
    });
}

/// Runs `f` off this core and returns what it returned, giving the core back
/// while it runs.
///
/// This is the *only* way a call with no readiness to wait on reaches a thread
/// in this crate — see this module's docs for the handoff end to end, and
/// `rule:http-server/a-core-is-never-blocked-on-a-syscall` for why there is no third
/// option beside this and parking on
/// readiness.
///
/// Off a core the function is simply called on this thread: there is no core to
/// protect and nothing to hand back.
///
/// **What the job leaves allocated is charged to the caller.** The answer is
/// allocated on a pool thread and freed on the core, and
/// [`nvs_runtime::budget`]'s per-thread balances would otherwise leave the
/// charge on the pool and a credit on the request — a credit a request that
/// keeps each answer can spend past `[limits] memory`. So the pool thread's
/// balance before and after the job is compared, and the difference is moved
/// from that thread to this one with [`nvs_runtime::budget::carry`]. It is
/// negative when the job freed more than it kept, as a write does with the
/// buffer it was handed, and moving it takes that buffer off the request too.
///
/// **So is the CPU time the job spent.** The pool thread reads its own CPU
/// clock before and after the job, and the task adds the difference to its
/// request's charge when the answer lands ([`crate::watchdog`]), so
/// `[limits] cpu_time` counts work moved off the core. That is two clock reads
/// per job.
///
/// # Panics
///
/// If `f` panics, the panic is carried back and resumed on the task's own
/// stack, where the task root's containment boundary meets it and one request
/// fails. It is not swallowed and it does not reach the pool thread's own
/// unwind.
pub fn run<T, F>(f: F) -> T
where
    F: FnOnce() -> T + Send + 'static,
    T: Send + 'static,
{
    match handed_off(None, Charge::Caller, f) {
        Some(value) => value,
        // `handed_off` gives `None` only at a deadline, and this call has none.
        None => unreachable!("a wait with no deadline ended without an answer"),
    }
}

/// [`run`] for work the process owns, not the request that waits for it: the
/// job's CPU time and what it leaves allocated are charged to no request.
///
/// A cold compile is the one user (`nvs-cli`'s `script` module). The unit it
/// publishes is a cache the process keeps across requests, and a compile can
/// take seconds. Charged to the first request that named the program, those
/// seconds would count against that request's `[limits] cpu_time`, and the
/// unit against its `[limits] memory`. Otherwise the job runs as [`run`] runs
/// it: the task parks, the core runs its other tasks, and a panic is resumed on
/// the task's own stack.
///
/// What the caller moved into `f` and the job freed stays charged to the
/// caller, which is the safe direction. What `f` allocates stays on the pool
/// thread's balance, which no request reads. What it spends: one comparison
/// per job, and nothing per request.
///
/// Off a core `f` runs on this thread, as [`run`] does.
///
/// # Panics
///
/// As [`run`].
pub fn run_for_process<T, F>(f: F) -> T
where
    F: FnOnce() -> T + Send + 'static,
    T: Send + 'static,
{
    match handed_off(None, Charge::Process, f) {
        Some(value) => value,
        // `handed_off` gives `None` only at a deadline, and this call has none.
        None => unreachable!("a wait with no deadline ended without an answer"),
    }
}

/// Who a job's CPU time and leftover allocation are charged to.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Charge {
    /// The request of the task that waits for the job: [`run`] and [`run_until`].
    Caller,
    /// No request: [`run_for_process`].
    Process,
}

/// Why [`run_until`] has no answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoAnswer {
    /// The deadline passed first.
    Late,
    /// The job was not started, because too many jobs of this worker still run
    /// after their tasks stopped waiting.
    TooManyLeft,
}

impl From<NoAnswer> for std::io::Error {
    /// `TimedOut` for a deadline that passed, and `ResourceBusy` for a job that
    /// was not started.
    fn from(why: NoAnswer) -> Self {
        match why {
            NoAnswer::Late => std::io::ErrorKind::TimedOut.into(),
            NoAnswer::TooManyLeft => std::io::Error::new(
                std::io::ErrorKind::ResourceBusy,
                "too many earlier calls are still running after their time limit",
            ),
        }
    }
}

/// [`run`], waiting no later than `deadline`: `Ok` with what `f` returned,
/// or [`NoAnswer::Late`] once the deadline has passed with the job still running.
///
/// At the deadline the task stops waiting and the job finishes on its pool
/// thread. Its answer is freed there, and nothing reaches the task. That
/// thread's memory balance is left as it was before the job, so the task
/// keeps the charge for anything it moved into `f`. This is the safe
/// direction, and the request that set the deadline is usually ending at it.
/// The CPU time of an abandoned job is not charged to the request. Until the
/// job ends, its thread is busy and counts against the pool's bound.
///
/// A job abandoned while still in the queue never runs: the pool thread reads
/// its slot before it calls `f`, at one uncontended lock per job. A job that
/// has started runs to its end. While a worker has 128 of those, this call
/// returns [`NoAnswer::TooManyLeft`] at once and never runs `f`.
///
/// Off a core `f` runs on this thread, and the deadline is not read.
///
/// What the bound costs: one timer armed and disarmed and one uncontended lock
/// per call.
///
/// # Errors
///
/// [`NoAnswer`], whose two cases are above.
///
/// # Panics
///
/// As [`run`], when the answer lands before the deadline. A job that panics
/// after the task stopped waiting is dropped with its answer.
pub fn run_until<T, F>(deadline: Instant, f: F) -> Result<T, NoAnswer>
where
    F: FnOnce() -> T + Send + 'static,
    T: Send + 'static,
{
    // Off a core this thread's pool has no job, so the count is zero there.
    if with_pool(|pool| pool.shared.queue.lock().left_running >= pool.most_left_running) {
        return Err(NoAnswer::TooManyLeft);
    }
    handed_off(Some(deadline), Charge::Caller, f).ok_or(NoAnswer::Late)
}

/// The answer a pool thread hands back: what `f` returned or the panic it
/// raised, the bytes it kept and the CPU time it spent.
type Answer<T> = (std::thread::Result<T>, isize, Duration);

/// Where a job's answer is passed from the pool thread to its task.
enum Slot<T> {
    /// The job is queued and the task is waiting for it.
    Waiting,
    /// The job is running and the task is waiting for it.
    Running,
    /// The task stopped waiting at its deadline, so the answer is not wanted.
    /// [`Queue::left_running`] counts the job if it was running by then.
    Abandoned,
    /// The answer, until the task takes it.
    Done(Answer<T>),
}

/// [`run`], [`run_until`] and [`run_for_process`]'s one body. `None` only once
/// `deadline` passed.
fn handed_off<T, F>(deadline: Option<Instant>, charge: Charge, f: F) -> Option<T>
where
    F: FnOnce() -> T + Send + 'static,
    T: Send + 'static,
{
    #[cfg(debug_assertions)]
    crate::counts::blocking_job();
    let Some(me) = current_task() else {
        return Some(inline(f));
    };
    let Some(wake) = reactor::with_current(|reactor| reactor.remote_wake(me)) else {
        return Some(inline(f));
    };

    let slot: Arc<Mutex<Slot<T>>> = Arc::new(Mutex::new(Slot::Waiting));
    let answer = Arc::clone(&slot);
    with_pool(|pool| {
        pool.submit_releasing(move |release: &Release<'_>| {
            let before = nvs_runtime::budget::live_bytes();
            let abandoned = {
                let mut slot = answer.lock();
                let abandoned = matches!(*slot, Slot::Abandoned);
                if !abandoned {
                    *slot = Slot::Running;
                }
                abandoned
            };
            if abandoned {
                // The task stopped waiting while the job sat in the queue, so
                // `f` never runs. The thread goes back to the pool, what `f`
                // holds is freed here with its charge put back, and the wake
                // goes out as after any job. One uncontended lock per job.
                release.release();
                drop(f);
                let left = nvs_runtime::budget::live_bytes().wrapping_sub(before);
                nvs_runtime::budget::carry(left.wrapping_neg());
                drop(wake);
                return;
            }
            let started = cpu_now();
            JOB_STARTED.set(started);
            let outcome = std::panic::catch_unwind(AssertUnwindSafe(f));
            JOB_STARTED.set(None);
            let spent = cpu_since(started);
            let mut published = answer.lock();
            if matches!(*published, Slot::Abandoned) {
                drop(published);
                release.shared.queue.lock().left_running -= 1;
                release.release();
                // Freed here, where it was charged. The balance then moves back
                // to where it stood before the job, so an abandoned job leaves
                // this thread's count as it found it.
                drop(outcome);
                let left = nvs_runtime::budget::live_bytes().wrapping_sub(before);
                nvs_runtime::budget::carry(left.wrapping_neg());
            } else {
                // A job the process owns moves nothing: its bytes stay on this
                // thread, and its CPU time reaches no request.
                let (kept, spent) = match charge {
                    Charge::Caller => {
                        let kept = nvs_runtime::budget::live_bytes().wrapping_sub(before);
                        nvs_runtime::budget::carry(kept.wrapping_neg());
                        (kept, spent)
                    }
                    Charge::Process => (0, Duration::ZERO),
                };
                // Free before the answer is published: the task can submit its
                // next call as soon as it sees the answer, and that call must
                // find this thread free ([`Queue::busy`]). The slot's lock is
                // held, so the task cannot see the answer before the release.
                release.release();
                *published = Slot::Done((outcome, kept, spent));
                drop(published);
            }
            // Explicit rather than left to the end of the Rust closure: the answer is
            // in the slot *before* the wake goes out, so the task cannot be
            // resumed to find it missing. The drop would deliver anyway, which
            // is what covers the panicking path above. After an abandon the
            // wake reaches a task that may be parked on something else, which
            // the parking contract allows: an early wake sends a wait round
            // again.
            drop(wake);
        });
    });

    loop {
        {
            let mut published = slot.lock();
            if matches!(*published, Slot::Done(_)) {
                let Slot::Done((outcome, kept, spent)) =
                    std::mem::replace(&mut *published, Slot::Waiting)
                else {
                    unreachable!("the slot was read as done under the same lock");
                };
                drop(published);
                nvs_runtime::budget::carry(kept);
                crate::watchdog::charge_running(spent);
                return match outcome {
                    Ok(value) => Some(value),
                    Err(panic) => std::panic::resume_unwind(panic),
                };
            }
            if deadline.is_some_and(|at| Instant::now() >= at) {
                if matches!(*published, Slot::Running) {
                    // The slot's lock is held, so the job counts itself out
                    // after this and never before.
                    with_pool(|pool| pool.shared.queue.lock().left_running += 1);
                }
                *published = Slot::Abandoned;
                return None;
            }
        }
        // A cancellation is not a way out of this wait, because a caller of
        // `run` has no way to read an early end. The request's context keeps the
        // notice, and the request ends when the member that called `run`
        // returns ([`nvs_runtime::current_was_cancelled`]). Only the deadline
        // ends the wait early.
        if let Some(at) = deadline {
            reactor::with_current(|reactor| reactor.timers().arm(me, at));
        }
        let resumed = suspend_current(Waiting::ParkedPast(PastWallTime::BlockingJob));
        if deadline.is_some() {
            // Always: a timer that fired is already off the reactor, and one
            // that did not would stay filed against a task that went on.
            reactor::with_current(|reactor| reactor.timers().disarm(me));
        }
        if !resumed.suspended() {
            // Only in a panic's unwind, which may not park. The job ends on a
            // thread of the pool, so this thread waits for it here.
            std::thread::yield_now();
        }
    }
}

/// This thread's CPU clock now, or `None` where the platform has no thread
/// clock ([`crate::cpuclock`]).
fn cpu_now() -> Option<Duration> {
    ThreadClock::current()?.burned()
}

/// The CPU time this thread spent since `started`, a [`cpu_now`] reading.
/// Zero where there was no reading, which charges nothing: a platform with no
/// thread clock has no CPU ceiling either.
fn cpu_since(started: Option<Duration>) -> Duration {
    match (started, cpu_now()) {
        (Some(started), Some(now)) => now.saturating_sub(started),
        _ => Duration::ZERO,
    }
}

/// One question for a pinned thread, the channel its answer travels back down,
/// and the wake that ends the asker's park.
///
/// **The field order is the protocol.** A dropped request delivers the closed
/// channel before it delivers the wake, so an asker woken by a thread that went
/// away finds the disconnection rather than parking again on an answer that has
/// stopped coming — the same ordering [`run`] writes by hand when it fills its
/// slot before dropping its handle.
pub struct Request<Q, A> {
    question: Q,
    /// The pinned thread's balance when [`Asked::next_question`] handed this
    /// out, so [`Request::answer`] can move what the answer holds to the asker.
    asked_at: isize,
    /// The pinned thread's CPU clock at the same moment, so the answer carries
    /// the CPU time the question cost, for [`run`]'s reason.
    cpu_at: Option<Duration>,
    reply: crossbeam_channel::Sender<(A, isize, Duration)>,
    #[expect(
        dead_code,
        reason = "held for its `Drop`, which is what ends the asker's park — \
                  nothing reads it, and taking it out early would deliver the \
                  wake before the answer"
    )]
    wake: Option<reactor::RemoteWake>,
}

impl<Q, A> std::fmt::Debug for Request<Q, A> {
    /// Without a bound on the question, which is the whole point of one: a
    /// pinned walk's questions carry what it is walking, and a `Debug` bound
    /// here would be this module dictating that.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Request").finish_non_exhaustive()
    }
}

impl<Q, A> Request<Q, A> {
    /// What is being asked.
    pub fn question(&self) -> &Q {
        &self.question
    }

    /// Answers it, waking the task that is parked on it.
    ///
    /// The answer is in the channel before this returns and before the wake
    /// fires. A request dropped without one is not an error here: the asker
    /// reads the closed channel as [`Pinned::ask`]'s `None`, which is what a
    /// thread that ended mid-walk looks like from the core.
    ///
    /// What this thread allocated since the question arrived and still holds is
    /// moved to the asker's balance with the answer, for [`run`]'s reason. That
    /// is the answer and whatever the walk grew while building it; the second
    /// is charged to the request until the walk ends, which errs toward the
    /// ceiling rather than away from it.
    pub fn answer(self, answer: A) {
        let spent = cpu_since(self.cpu_at);
        let kept = nvs_runtime::budget::live_bytes().wrapping_sub(self.asked_at);
        nvs_runtime::budget::carry(kept.wrapping_neg());
        if self.reply.send((answer, kept, spent)).is_err() {
            // Nobody took it, so it is freed here and its charge stays here.
            nvs_runtime::budget::carry(kept);
        }
    }
}

/// The questions a pinned thread has been asked, in the order they were asked.
///
/// Held by the Rust closure [`pin`] handed to the pool, which owns everything the
/// walk is made of and blocks here between steps.
pub struct Asked<Q, A> {
    asked: crossbeam_channel::Receiver<Request<Q, A>>,
}

impl<Q, A> std::fmt::Debug for Asked<Q, A> {
    /// [`Request`]'s reason for writing this by hand.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Asked").finish_non_exhaustive()
    }
}

impl<Q, A> Asked<Q, A> {
    /// Blocks this pool thread until the next question arrives, and answers
    /// `None` once the [`Pinned`] handle is gone.
    ///
    /// That `None` is how a walk ends when nobody ended it: the task that owned
    /// the handle died, its connection was dropped, and the Rust closure returns —
    /// releasing whatever it was holding and giving the thread back to the pool.
    pub fn next_question(&mut self) -> Option<Request<Q, A>> {
        let mut request = self.asked.recv().ok()?;
        request.asked_at = nvs_runtime::budget::live_bytes();
        request.cpu_at = cpu_now();
        JOB_STARTED.set(request.cpu_at);
        Some(request)
    }
}

/// A pool thread held for the life of a walk, answering one question at a time.
///
/// [`run`] is the shape to reach for first and this is the one it cannot cover:
/// state that **cannot leave the thread it was built on**. A `rusqlite`
/// statement borrows its connection, so the rows it steps cannot be carried back
/// to the core the way `run`'s answer is — either the whole result set is
/// materialized before the Rust closure returns, or the thread keeps the statement
/// and answers a row per question. This is the second.
///
/// Dropping it closes the channel, which is what ends the walk: the Rust closure's
/// next [`Asked::next_question`] answers `None`, it returns, and the thread goes
/// back to the pool. Nothing has to remember to release it.
pub struct Pinned<Q, A> {
    asking: crossbeam_channel::Sender<Request<Q, A>>,
}

impl<Q, A> std::fmt::Debug for Pinned<Q, A> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pinned").finish_non_exhaustive()
    }
}

impl<Q, A> Pinned<Q, A> {
    /// Asks one question and hands the core back until the answer lands.
    ///
    /// [`run`]'s park, per question rather than per call: a fresh
    /// [`RemoteWake`](reactor::RemoteWake) goes out with each one, the channel is
    /// the record and the wake only ends the wait. Off a core there is no core
    /// to give back and this blocks on the channel instead, which is the same
    /// answer [`run`] gives by calling its function inline.
    ///
    /// `None` where the thread ended without answering — a Rust closure that
    /// returned, a panic the pool swallowed, or a pool shutting down. It is the
    /// caller's to turn into whatever a half-read walk means to it.
    pub fn ask(&self, question: Q) -> Option<A> {
        let (reply, answer) = crossbeam_channel::unbounded();
        let wake = current_task().and_then(|me| reactor::with_current(|r| r.remote_wake(me)));
        let parked = wake.is_some();
        self.asking
            .send(Request {
                question,
                asked_at: 0,
                cpu_at: None,
                reply,
                wake,
            })
            .ok()?;

        // The charges [`Request::answer`] moved off the pinned thread land here.
        let landed = |(answer, kept, spent): (A, isize, Duration)| {
            nvs_runtime::budget::carry(kept);
            crate::watchdog::charge_running(spent);
            answer
        };
        if !parked {
            return answer.recv().ok().map(landed);
        }

        loop {
            match answer.try_recv() {
                Ok(answered) => return Some(landed(answered)),
                Err(crossbeam_channel::TryRecvError::Disconnected) => return None,
                // A wake is always a hint, so the channel is what is read and
                // the park is what is repeated — [`run`]'s loop exactly.
                Err(crossbeam_channel::TryRecvError::Empty) => {}
            }
            if !suspend_current(Waiting::ParkedPast(PastWallTime::BlockingJob)).suspended() {
                std::thread::yield_now();
            }
        }
    }
}

/// Hands `serve` a thread of this thread's pool and keeps it until the answer
/// handle is dropped.
///
/// `serve` owns the walk: it takes its questions off [`Asked`], holds
/// whatever it is walking on its own stack, and returns when the handle goes
/// away. Everything it holds is released by that return, so a task that dies
/// mid-walk releases the thread at the same moment it releases everything else.
///
/// # What a full pool does
///
/// It starts one thread more. A pinned thread is outside [`bound`], because its
/// holder runs program code between two questions, and that code can wait for
/// anything. Inside the bound, a few open transactions would keep every thread,
/// and every other request of the worker that reads a file would wait for them
/// (`rule:http-server/a-core-is-never-blocked-on-a-syscall`).
///
/// **What it spends**: one thread stack for each open walk or transaction. The
/// handle dies with the task, so a thread is pinned for the life of one request
/// at most, and `[db.<name>.pool] max` caps the connections that can pin one. A
/// thread above the bound ends when a pin does.
///
/// The walk runs as one job, so [`job_cpu`] measures nothing of it once it ends.
/// That costs one clock read per walk.
pub fn pin<Q, A, F>(serve: F) -> Pinned<Q, A>
where
    Q: Send + 'static,
    A: Send + 'static,
    F: FnOnce(Asked<Q, A>) + Send + 'static,
{
    #[cfg(debug_assertions)]
    crate::counts::pinned_thread();
    let (asking, asked) = crossbeam_channel::unbounded();
    with_pool(|pool| pool.submit_pin(move || inline(|| serve(Asked { asked }))));
    Pinned { asking }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reactor::{Reactor, install, run_until_idle};
    use crate::scheduler::Scheduler;
    use nvs_runtime::{Ctx, OutputSink, TaskRoot};
    use std::cell::Cell;
    use std::rc::Rc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    fn ctx() -> Ctx {
        Ctx::new(OutputSink::Sink)
    }

    #[test]
    fn the_bound_is_twice_the_core_count() {
        assert_eq!(
            bound(),
            process_cpus().len().max(1) * 2,
            "`rule:http-server/a-core-is-never-blocked-on-a-syscall`'s number"
        );
        assert!(
            bound() >= 2,
            "a pool that can start no threads drains nothing"
        );
    }

    /// On Linux a pinned thread lists its own CPU alone, and its pool still has twice the
    /// core count of the process.
    #[test]
    fn a_pinned_worker_has_the_bound_of_the_whole_process() {
        let whole = bound();
        let pinned = std::thread::spawn(|| {
            if let Some(&cpu) = process_cpus().first() {
                crate::affinity::pin_current_thread(cpu);
            }
            bound()
        })
        .join()
        .expect("the pinned thread ends");
        assert_eq!(pinned, whole);
    }

    thread_local! {
        /// What the job of [`nvs_blocking_test_wait`] waits for.
        static JOB_ENDS: std::cell::RefCell<Option<crossbeam_channel::Receiver<()>>> =
            const { std::cell::RefCell::new(None) };
        /// How often the body of [`nvs_blocking_test_effect`] ran.
        static EFFECTS: Cell<usize> = const { Cell::new(0) };
    }

    nvs_runtime::nvs_helper! {
        /// A member that waits for the pool and ignores how the wait ended. `0` waits with
        /// [`run`] and returns, `1` throws after that wait, `2` waits with [`Pinned::ask`],
        /// and `3` calls another member after the wait.
        fn nvs_blocking_test_wait(ctx, args: [1]) {
            let job = JOB_ENDS.take().expect("the test set the channel");
            let kind = args[0].as_int();
            if kind == Some(2) {
                let walk = pin(move |mut asked: Asked<(), ()>| {
                    let request = asked.next_question().expect("the member asks once");
                    let _ = job.recv();
                    request.answer(());
                });
                walk.ask(()).expect("the walk ended before its answer");
            } else {
                run(move || job.recv().ok());
            }
            match kind {
                Some(1) => Err(nvs_runtime::Fault::thrown("the wait failed")),
                Some(3) => nvs_runtime::call(nvs_blocking_test_effect::HELPER, ctx, &[])
                    .map_err(nvs_runtime::Fault::Pending),
                _ => Ok(nvs_runtime::Value::int(7)),
            }
        }
    }

    nvs_runtime::nvs_helper! {
        /// A member with an effect.
        fn nvs_blocking_test_effect(_ctx, _args: [0]) {
            EFFECTS.set(EFFECTS.get() + 1);
            Ok(nvs_runtime::Value::null())
        }
    }

    /// `rule:concurrency/cancellation-runs-no-user-code`: a request cancelled while a member
    /// waits for the pool ends at that member. The member returns a value, throws or calls
    /// on, and none of the three reaches the program.
    #[test]
    fn a_request_cancelled_while_a_job_runs_ends_at_the_member_that_waited() {
        for kind in 0..4 {
            let mut sched = Scheduler::new();
            let _installed = install(Reactor::new().expect("the OS refused a poll"));
            let (end, ends) = crossbeam_channel::unbounded();
            JOB_ENDS.set(Some(ends));
            EFFECTS.set(0);

            let status = Rc::new(Cell::new(None));
            let into = Rc::clone(&status);
            let id = sched.spawn(ctx(), TaskRoot::Request, move |ctx| {
                let args = [nvs_runtime::Value::int(kind)];
                let waited = nvs_runtime::call(nvs_blocking_test_wait::HELPER, ctx, &args);
                into.set(Some((waited.err(), ctx.cancelled())));
            });
            sched.spawn(ctx(), TaskRoot::Worker, move |_ctx| {
                assert_eq!(crate::scheduler::cancel_task(id), 1);
                // The request reads its notice before the job ends.
                suspend_current(Waiting::Yielded);
                suspend_current(Waiting::Yielded);
                end.send(()).expect("the job went away");
            });
            run_until_idle(&mut sched).expect("the loop failed");
            assert_eq!(
                status.get(),
                Some((Some(nvs_runtime::FATAL), true)),
                "kind {kind}: the program went on after the wait"
            );
            assert_eq!(
                EFFECTS.get(),
                0,
                "kind {kind}: a member ran after the notice"
            );
        }
    }

    /// Waits until every pin of this core's pool has returned.
    fn no_pin_is_open() {
        let give_up = Instant::now() + Duration::from_secs(60);
        while with_pool(|pool| pool.shared.queue.lock().pinned) != 0 {
            assert!(Instant::now() < give_up, "a pin did not end");
            std::thread::yield_now();
        }
    }

    /// Waits until this core's pool has nothing to do and at most `most` threads.
    fn the_pool_is_idle_with_at_most(most: usize) {
        let give_up = Instant::now() + Duration::from_secs(60);
        while with_pool(|pool| {
            let queue = pool.shared.queue.lock();
            queue.busy != 0 || !queue.jobs.is_empty() || queue.threads > most
        }) {
            assert!(Instant::now() < give_up, "a job or a thread did not end");
            std::thread::yield_now();
        }
    }

    /// `rule:http-server/a-core-is-never-blocked-on-a-syscall`: a job that waits for
    /// something outside the program keeps no thread of the bound. The pool has one
    /// thread, and two jobs wait until the third one ran. The third is queued before
    /// or after they call [`outside_the_bound`], and it runs in both orders. Once all
    /// ended, the pool has one thread again.
    #[test]
    fn a_job_runs_beside_waits_outside_the_bound_on_a_pool_of_one_thread() {
        for queued_first in [true, false] {
            end_pool(false);
            bound_this_core(1);
            let mut sched = Scheduler::new();
            let _installed = install(Reactor::new().expect("the OS refused a poll"));
            let (end, ends) = crossbeam_channel::unbounded::<()>();
            let (go, gone) = crossbeam_channel::unbounded::<()>();
            let ended = Rc::new(Cell::new(0));
            for _ in 0..2 {
                let (ends, gone, ended) = (ends.clone(), gone.clone(), Rc::clone(&ended));
                sched.spawn(ctx(), TaskRoot::Worker, move |_ctx| {
                    run(move || {
                        gone.recv().expect("the test lets each wait start");
                        outside_the_bound();
                        outside_the_bound();
                        let _ = ends.recv_timeout(Duration::from_secs(60));
                    });
                    ended.set(ended.get() + 1);
                });
            }
            let start = move || {
                for _ in 0..2 {
                    go.send(()).expect("the waits are alive");
                }
            };
            let answer = Rc::new(Cell::new(None));
            let into = Rc::clone(&answer);
            let mut early = None;
            let mut late = Some(start);
            if queued_first {
                early = late.take();
            }
            sched.spawn(ctx(), TaskRoot::Worker, move |_ctx| {
                if let Some(start) = late {
                    start();
                    while with_pool(|pool| pool.shared.queue.lock().pinned) != 2 {
                        suspend_current(Waiting::Yielded);
                    }
                }
                into.set(run_until(Instant::now() + Duration::from_secs(50), || 3_u32).ok());
                drop(end);
            });
            // Runs once the task above has queued its job and parked.
            sched.spawn(ctx(), TaskRoot::Worker, move |_ctx| {
                if let Some(start) = early {
                    start();
                }
            });
            run_until_idle(&mut sched).expect("the loop failed");
            assert_eq!(answer.get(), Some(3), "the waits kept every thread");
            assert_eq!(ended.get(), 2);
            the_pool_is_idle_with_at_most(1);
        }
    }

    /// A wait outside the bound that panics gives back its extra thread too.
    #[test]
    fn a_wait_outside_the_bound_that_panics_is_no_longer_counted() {
        bound_this_core(1);
        with_pool(|pool| {
            pool.submit(|| {
                outside_the_bound();
                panic!("a wait went wrong");
            });
        });
        the_pool_is_idle_with_at_most(1);
        assert_eq!(with_pool(|pool| pool.shared.queue.lock().pinned), 0);
    }

    /// `rule:http-server/a-core-is-never-blocked-on-a-syscall`: an open pin keeps no
    /// thread of the bound, so the jobs of other requests run beside it. The pool has
    /// one thread and two pins are open. Once they end, it has one thread again.
    #[test]
    fn a_job_runs_beside_open_pins_on_a_pool_of_one_thread() {
        fn echo(mut asked: Asked<u32, u32>) {
            while let Some(request) = asked.next_question() {
                let answer = *request.question();
                request.answer(answer);
            }
        }
        bound_this_core(1);
        let mut sched = Scheduler::new();
        let _installed = install(Reactor::new().expect("the OS refused a poll"));
        let (first, second) = (pin(echo), pin(echo));
        assert_eq!(first.ask(1), Some(1));
        assert_eq!(second.ask(2), Some(2));

        let answer = Rc::new(Cell::new(None));
        let into = Rc::clone(&answer);
        sched.spawn(ctx(), TaskRoot::Worker, move |_ctx| {
            into.set(run_until(Instant::now() + Duration::from_secs(60), || 3_u32).ok());
        });
        run_until_idle(&mut sched).expect("the loop failed");
        assert_eq!(answer.get(), Some(3), "the open pins kept every thread");
        assert_eq!(pool_size().0, 3);

        drop((first, second));
        no_pin_is_open();
        assert_eq!(pool_size().0, 1, "a thread above the bound did not end");
    }

    /// A pin that panics gives back its extra thread too.
    #[test]
    fn a_pin_that_panics_is_no_longer_counted() {
        bound_this_core(1);
        let walk: Pinned<(), ()> = pin(|_| panic!("a walk went wrong"));
        assert_eq!(walk.ask(()), None);
        no_pin_is_open();
        assert_eq!(pool_size().0, 1);
    }

    /// A walk that ended leaves its pool thread outside any job, so the next job there
    /// reads no CPU time of the walk.
    #[test]
    fn a_walk_that_ended_leaves_no_job_on_its_thread() {
        bound_this_core(1);
        let walk = pin(|mut asked: Asked<(), Option<Duration>>| {
            while let Some(request) = asked.next_question() {
                request.answer(job_cpu());
            }
        });
        let during = walk.ask(()).expect("the walk ended before its answer");
        assert_eq!(
            during.is_some(),
            cpu_now().is_some(),
            "a question of a walk is measured wherever the thread has a clock"
        );
        drop(walk);
        no_pin_is_open();

        let (tell, told) = crossbeam_channel::unbounded();
        with_pool(|pool| {
            pool.submit(move || {
                let _ = tell.send(job_cpu());
            });
        });
        let after = told
            .recv_timeout(Duration::from_secs(60))
            .expect("the job after the walk never ran");
        assert_eq!(after, None, "the walk's job is still on its thread");
        assert_eq!(pool_size().0, 1, "the job ran on another thread");
    }

    #[test]
    fn a_pool_starts_no_threads_until_it_is_given_work() {
        let mut pool = BlockingPool::new(4);
        assert_eq!(pool.threads(), 0);

        let (done, ran) = crossbeam_channel::unbounded();
        pool.submit(move || done.send(()).expect("the receiver went away"));
        ran.recv_timeout(Duration::from_secs(5))
            .expect("the job never ran");
        assert_eq!(pool.threads(), 1);
    }

    /// Sends once its thread ends, from the thread-local destructors.
    struct SaysItEnded(crossbeam_channel::Sender<()>);

    impl Drop for SaysItEnded {
        fn drop(&mut self) {
            let _ = self.0.send(());
        }
    }

    thread_local! {
        static ENDS: std::cell::RefCell<Option<SaysItEnded>> = const { std::cell::RefCell::new(None) };
    }

    /// `rule:programs/memory-comes-back-to-its-baseline`: a core's rest ends a
    /// pool with nothing to do, threads and all, and keeps a pool that runs a job.
    #[test]
    fn a_cores_rest_ends_an_idle_pool_and_its_threads() {
        POOL.with_borrow_mut(|slot| *slot = Some(BlockingPool::new(2)));
        let (ended_tx, ended) = crossbeam_channel::unbounded();
        let (done, ran) = crossbeam_channel::unbounded();
        with_pool(|pool| {
            pool.submit_releasing(move |release: &Release<'_>| {
                ENDS.with_borrow_mut(|ends| *ends = Some(SaysItEnded(ended_tx)));
                release.release();
                done.send(()).expect("the receiver went away");
            });
        });
        ran.recv_timeout(Duration::from_secs(5))
            .expect("the job never ran");
        collect_idle_threads();
        assert!(
            POOL.with_borrow(Option::is_none),
            "a rested core kept a pool with nothing to do"
        );
        ended
            .recv_timeout(Duration::from_secs(5))
            .expect("the ended pool's thread did not end");

        // A pool whose thread runs a job is kept.
        let (started, running) = crossbeam_channel::unbounded();
        let (release, wait) = crossbeam_channel::unbounded::<()>();
        with_pool(|pool| {
            pool.submit(move || {
                started.send(()).expect("the receiver went away");
                wait.recv().expect("the sender went away");
            });
        });
        running
            .recv_timeout(Duration::from_secs(5))
            .expect("the job never started");
        collect_idle_threads();
        assert_eq!(pool_size().0, 1, "a rest ended a pool that runs a job");
        release.send(()).expect("the job went away");
        POOL.with_borrow_mut(|slot| *slot = None);
    }

    /// `rule:programs/memory-comes-back-to-its-baseline`: a pool that runs a job
    /// at its core's rest pokes the core when the job ends, and the core's next
    /// wait ends the pool and its thread.
    #[test]
    fn a_pool_busy_at_the_rest_pokes_its_core_and_ends_once_its_job_ends() {
        let _reactor = install(Reactor::new().expect("no reactor"));
        POOL.with_borrow_mut(|slot| *slot = Some(BlockingPool::new(2)));
        let (ended_tx, ended) = crossbeam_channel::unbounded();
        let (started, running) = crossbeam_channel::unbounded();
        let (release, wait) = crossbeam_channel::unbounded::<()>();
        with_pool(|pool| {
            pool.submit(move || {
                ENDS.with_borrow_mut(|ends| *ends = Some(SaysItEnded(ended_tx)));
                started.send(()).expect("the receiver went away");
                wait.recv().expect("the sender went away");
            });
        });
        running
            .recv_timeout(Duration::from_secs(5))
            .expect("the job never started");
        assert!(
            collect_idle_threads(),
            "a rest ended a pool that runs a job"
        );
        assert!(end_pool_when_idle(), "a wait ended a pool that runs a job");

        // The job ends, and its thread pokes the core's reactor. The poll ends
        // on that poke, which wakes no task.
        release.send(()).expect("the job went away");
        let ready = crate::reactor::with_current(|reactor| {
            reactor
                .poll(Some(Duration::from_secs(30)))
                .map(<[_]>::len)
                .expect("the poll failed")
        })
        .expect("no reactor installed");
        assert_eq!(ready, 0, "the poke woke a task");
        POOL.with_borrow(|slot| {
            let queue = slot
                .as_ref()
                .expect("the pool ended early")
                .shared
                .queue
                .lock();
            assert_eq!(queue.busy, 0, "the poll ended before the job did");
            assert!(
                !queue.end_when_idle,
                "the job's end did not take the request to end the pool"
            );
        });

        assert!(!end_pool_when_idle(), "the core kept an idle pool");
        assert!(POOL.with_borrow(Option::is_none));
        ended
            .recv_timeout(Duration::from_secs(5))
            .expect("the ended pool's thread did not end");
    }

    #[test]
    fn work_past_the_bound_waits_for_a_thread_rather_than_starting_one() {
        let mut pool = BlockingPool::new(1);
        let (started, running) = crossbeam_channel::unbounded();
        let (release, wait) = crossbeam_channel::unbounded::<()>();
        let (done, ran) = crossbeam_channel::unbounded();

        // The one thread this pool may start is held inside the first job, and
        // the test waits until it genuinely is: asserting on the queue while
        // the thread might not have taken its job yet is a race, not a bound.
        pool.submit(move || {
            started.send(()).expect("the receiver went away");
            wait.recv().expect("the sender went away");
        });
        running
            .recv_timeout(Duration::from_secs(5))
            .expect("the first job never started");
        for _ in 0..3 {
            let done = done.clone();
            pool.submit(move || done.send(()).expect("the receiver went away"));
        }
        assert_eq!(pool.threads(), 1, "the bound was exceeded");
        assert_eq!(pool.queued(), 3, "work past the bound did not queue");

        // The same thread now runs all three, which is the other half of the
        // bound: at it, work waits for a thread rather than for a new one.
        release.send(()).expect("the job went away");
        for _ in 0..3 {
            ran.recv_timeout(Duration::from_secs(5))
                .expect("a queued job never ran");
        }
        assert_eq!(pool.threads(), 1);
    }

    /// `rule:http-server/a-core-is-never-blocked-on-a-syscall`: a job whose
    /// task stopped waiting while it sat in the queue never runs. The pool has
    /// one thread, a first job holds it, and the second job's deadline passes
    /// in the queue. A third job, queued behind it, shows the thread went on.
    #[test]
    fn a_job_abandoned_in_the_queue_is_skipped_when_it_is_dequeued() {
        POOL.with_borrow_mut(|slot| *slot = Some(BlockingPool::new(1)));
        let mut sched = Scheduler::new();
        let _installed = install(Reactor::new().expect("the OS refused a poll"));
        let ran = Arc::new(AtomicUsize::new(0));
        let (go, wait) = crossbeam_channel::unbounded::<()>();
        let answers = Rc::new(Cell::new((None, None)));

        let first = Rc::clone(&answers);
        sched.spawn(ctx(), TaskRoot::Worker, move |_ctx| {
            run(move || wait.recv().ok());
            let after = run(|| 3_u32);
            first.set((first.get().0, Some(after)));
        });
        let body = Arc::clone(&ran);
        let second = Rc::clone(&answers);
        sched.spawn(ctx(), TaskRoot::Worker, move |_ctx| {
            let skipped = run_until(Instant::now(), move || body.fetch_add(1, Ordering::SeqCst));
            second.set((Some(skipped), second.get().1));
            go.send(()).expect("the first job is still waiting");
        });

        run_until_idle(&mut sched).expect("the loop failed");
        assert_eq!(answers.get(), (Some(Err(NoAnswer::Late)), Some(3)));
        assert_eq!(
            ran.load(Ordering::SeqCst),
            0,
            "the abandoned job's body ran"
        );
        assert_eq!(pool_size().0, 1, "the pool started a second thread");
    }

    #[test]
    fn a_panicking_job_leaves_the_pool_its_thread() {
        // Bound of one, so the second job can only be answered by the thread
        // the first one panicked on. A larger bound would let the pool paper
        // over a lost thread by starting another, which is the thing under
        // test.
        let mut pool = BlockingPool::new(1);
        let (done, ran) = crossbeam_channel::unbounded();

        pool.submit(|| panic!("a job went wrong"));
        pool.submit(move || done.send(()).expect("the receiver went away"));
        ran.recv_timeout(Duration::from_secs(5))
            .expect("the pool lost its thread to a panic");
        assert_eq!(pool.threads(), 1);
    }

    /// The point of the whole module: the blocking call happens somewhere else,
    /// and the core runs its other task while it does.
    #[test]
    fn a_blocking_call_hands_the_core_to_the_neighbour_and_still_answers() {
        let mut sched = Scheduler::new();
        let _installed = install(Reactor::new().expect("the OS refused a poll"));

        let order = Rc::new(std::cell::RefCell::new(Vec::new()));
        let blocker = Rc::clone(&order);
        sched.spawn(ctx(), TaskRoot::Worker, move |_ctx| {
            let answer = run(|| {
                std::thread::sleep(Duration::from_millis(30));
                7_u32
            });
            assert_eq!(answer, 7, "the value did not come back off the pool");
            blocker.borrow_mut().push("blocked");
        });
        let neighbour = Rc::clone(&order);
        sched.spawn(ctx(), TaskRoot::Worker, move |_ctx| {
            neighbour.borrow_mut().push("neighbour");
        });

        let report = run_until_idle(&mut sched).expect("the loop failed");
        assert_eq!(report.finished, 2);
        assert_eq!(
            *order.borrow(),
            ["neighbour", "blocked"],
            "the call blocked the core instead of parking"
        );
    }

    /// `run_until` stops waiting at its deadline: the job here is blocked on a
    /// channel, and is let go only after the task has its `None`. A job that
    /// a pool thread had started by then runs to its end, and one still in
    /// the queue is skipped, so `done` is sent exactly when `started` was.
    /// Which of the two happens depends on the host's load, and both are
    /// checked. A job that answers in time gives `Some`, and the loop ends
    /// with no timer left filed.
    #[test]
    fn a_bounded_blocking_call_stops_waiting_at_its_deadline() {
        let mut sched = Scheduler::new();
        let _installed = install(Reactor::new().expect("the OS refused a poll"));

        let seen = Rc::new(Cell::new((None, None)));
        let into = Rc::clone(&seen);
        sched.spawn(ctx(), TaskRoot::Worker, move |_ctx| {
            let (go, wait) = crossbeam_channel::unbounded::<()>();
            let (began, started) = crossbeam_channel::unbounded::<()>();
            let (done, finished) = crossbeam_channel::unbounded::<()>();
            let late = run_until(Instant::now() + Duration::from_millis(20), move || {
                began.send(()).ok();
                wait.recv().ok();
                done.send(()).ok();
                1_u32
            });
            // A skipped job has dropped `wait`, so this send may fail.
            go.send(()).ok();
            let ran = finished.recv().is_ok();
            assert_eq!(
                ran,
                started.try_recv().is_ok(),
                "a started job did not run to its end, or a skipped one ran"
            );
            let prompt = run_until(Instant::now() + Duration::from_secs(60), || 2_u32);
            into.set((late.err(), prompt.ok()));
        });

        let report = run_until_idle(&mut sched).expect("the loop failed");
        assert_eq!(report.finished, 1);
        assert_eq!(
            seen.get(),
            (Some(NoAnswer::Late), Some(2)),
            "the deadline did not end the wait"
        );
    }

    /// `rule:http-server/a-core-is-never-blocked-on-a-syscall`: jobs whose tasks
    /// stopped waiting never grow with the calls made. The pool may have three of
    /// them here. Each job waits for the test, as a lookup waits for a name server
    /// that never replies. Once three run on, no later call starts one, a call with
    /// no deadline still runs, and a call works again after the three ended.
    #[test]
    fn jobs_left_running_at_their_deadline_are_bounded() {
        const MOST: usize = 3;
        bound_this_core(1);
        with_pool(|pool| pool.most_left_running = MOST);
        let mut sched = Scheduler::new();
        let _installed = install(Reactor::new().expect("the OS refused a poll"));
        let started = Arc::new(AtomicUsize::new(0));
        let (count, seen) = (Arc::clone(&started), Rc::new(Cell::new(None)));
        let into = Rc::clone(&seen);
        sched.spawn(ctx(), TaskRoot::Worker, move |_ctx| {
            let (end, ends) = crossbeam_channel::unbounded::<()>();
            let leave_one = || {
                let (ends, count) = (ends.clone(), Arc::clone(&count));
                run_until(Instant::now() + Duration::from_millis(20), move || {
                    outside_the_bound();
                    count.fetch_add(1, Ordering::SeqCst);
                    let _ = ends.recv_timeout(Duration::from_secs(60));
                })
            };
            // A call whose job no thread took in time leaves nothing running, so
            // the calls go on until the jobs have started.
            while count.load(Ordering::SeqCst) < MOST {
                let _ = leave_one();
            }
            let refused = (0..10)
                .filter(|_| leave_one() == Err(NoAnswer::TooManyLeft))
                .count();
            let unbounded = run(|| 3_u32);
            drop(end);
            while with_pool(|pool| pool.shared.queue.lock().left_running) != 0 {
                std::thread::yield_now();
            }
            let again = run_until(Instant::now() + Duration::from_secs(60), || 4_u32);
            into.set(Some((refused, unbounded, again)));
        });
        run_until_idle(&mut sched).expect("the loop failed");
        assert_eq!(
            started.load(Ordering::SeqCst),
            MOST,
            "a call past the bound started a job"
        );
        assert_eq!(seen.get(), Some((10, 3, Ok(4))));
        the_pool_is_idle_with_at_most(1);
    }

    /// `run`'s charge: the answer is on the caller's balance from the moment
    /// it arrives, and off it once it is dropped. Left on the pool thread's
    /// balance, the drop would take a mebibyte the request was never charged
    /// off the request's reading, and a program keeping one answer per call
    /// would hold as much as it liked under any `[limits] memory`.
    #[test]
    fn a_blocking_calls_answer_is_charged_to_the_caller_and_released_with_it() {
        const ANSWER: isize = 1 << 20;
        let mut sched = Scheduler::new();
        let _installed = install(Reactor::new().expect("the OS refused a poll"));

        let seen = Rc::new(Cell::new((0_isize, 0_isize)));
        let into = Rc::clone(&seen);
        sched.spawn(ctx(), TaskRoot::Worker, move |_ctx| {
            let before = nvs_runtime::budget::live_bytes();
            let answer = run(|| vec![7_u8; 1 << 20]);
            let holding = nvs_runtime::budget::live_bytes() - before;
            drop(answer);
            let after = nvs_runtime::budget::live_bytes() - before;
            into.set((holding, after));
        });
        run_until_idle(&mut sched).expect("the loop failed");

        let (holding, after) = seen.get();
        assert!(
            holding >= ANSWER,
            "the caller holds a mebibyte its balance shows only {holding} bytes of"
        );
        assert!(
            after.abs() < ANSWER / 16,
            "dropping the answer left the caller's balance {after} bytes from where it began"
        );
    }

    /// The same charge for a pinned thread's answer, which crosses back one
    /// question at a time rather than once when the job ends.
    #[test]
    fn a_pinned_threads_answer_is_charged_to_the_asker_and_released_with_it() {
        const ANSWER: isize = 1 << 20;
        let mut sched = Scheduler::new();
        let _installed = install(Reactor::new().expect("the OS refused a poll"));

        let seen = Rc::new(Cell::new((0_isize, 0_isize)));
        let into = Rc::clone(&seen);
        sched.spawn(ctx(), TaskRoot::Worker, move |_ctx| {
            let walk = pin(|mut asked: Asked<u8, Vec<u8>>| {
                while let Some(request) = asked.next_question() {
                    let fill = *request.question();
                    request.answer(vec![fill; 1 << 20]);
                }
            });
            let before = nvs_runtime::budget::live_bytes();
            let answer = walk.ask(7).expect("the pinned thread answered");
            let holding = nvs_runtime::budget::live_bytes() - before;
            drop(answer);
            let after = nvs_runtime::budget::live_bytes() - before;
            drop(walk);
            into.set((holding, after));
        });
        run_until_idle(&mut sched).expect("the loop failed");

        let (holding, after) = seen.get();
        assert!(
            holding >= ANSWER,
            "the asker holds a mebibyte its balance shows only {holding} bytes of"
        );
        assert!(
            after.abs() < ANSWER / 16,
            "dropping the answer left the asker's balance {after} bytes from where it began"
        );
    }

    /// Item 6's two halves in one place: the call reaches the *pool* rather
    /// than the core, and the pool it reaches is `rule:http-server/a-core-is-never-blocked-on-a-syscall`'s — bounded at
    /// twice the core count, per worker, however many calls are in flight. The
    /// jobs overlap by construction rather than by timing: each holds its
    /// thread until the pool is full, so a pool that grew with the fan-out would
    /// be caught here rather than merely being under its bound by luck, and a
    /// loaded machine — the sanitizer leg running beside a release build —
    /// cannot let one job finish before the rest are submitted and bring the
    /// thread count up short.
    #[test]
    fn a_blocking_call_goes_to_a_pool_bounded_at_twice_the_core_count() {
        let mut sched = Scheduler::new();
        let _installed = install(Reactor::new().expect("the OS refused a poll"));
        assert_eq!(
            pool_size(),
            (0, bound()),
            "this thread's pool had already started threads"
        );

        // Two more calls than the pool may have threads, so the last two have
        // to wait for a thread rather than make one.
        let full = bound();
        let calls = full + 2;
        let elsewhere = Rc::new(Cell::new(0_usize));
        let here = std::thread::current().id();
        // How many jobs have reached a pool thread. A job waits until the count
        // is the bound, which needs that many threads alive at once; the two
        // extra jobs find the count already there and pass straight through, on
        // a thread one of the first ones freed.
        let running = Arc::new(AtomicUsize::new(0));
        for _ in 0..calls {
            let counted = Rc::clone(&elsewhere);
            let running = Arc::clone(&running);
            sched.spawn(ctx(), TaskRoot::Worker, move |_ctx| {
                let ran_on = run(move || {
                    running.fetch_add(1, Ordering::SeqCst);
                    while running.load(Ordering::SeqCst) < full {
                        std::thread::sleep(Duration::from_millis(1));
                    }
                    std::thread::current().id()
                });
                assert_ne!(ran_on, here, "the blocking call ran on the core");
                counted.set(counted.get() + 1);
            });
        }

        let report = run_until_idle(&mut sched).expect("the loop failed");
        assert_eq!(report.finished, calls, "a blocking call never came back");
        assert_eq!(elsewhere.get(), calls);

        let (threads, limit) = pool_size();
        assert_eq!(
            limit,
            process_cpus().len().max(1) * 2,
            "`rule:http-server/a-core-is-never-blocked-on-a-syscall`'s number"
        );
        assert!(
            threads <= limit,
            "{calls} concurrent calls started {threads} threads against a bound of {limit}"
        );
        assert_eq!(
            threads, limit,
            "the calls did not overlap, so the bound was never the thing being tested"
        );
    }

    /// One task making one blocking call after another uses one thread, and
    /// every batch of its calls allocates the same on the core. The job does
    /// nothing, so its answer often lands before the task parks, and the next
    /// call is submitted while the pool thread is still on its way back to the
    /// queue. Counting that thread as busy started a second one, by timing
    /// alone, and the thread's own allocations landed in the task's counts
    /// (`Queue::busy`). The warm-up parks the task once on a wake it sent itself, because the
    /// warm-up call may return before it parks, and the scheduler's parked set
    /// allocates on its first park (one allocation, seen under TSAN). The test
    /// holds the idle clock: a skip made by another test of this binary made
    /// the parked core rest inside one batch, which allocated 13 times more.
    #[test]
    fn calls_one_after_another_use_one_thread_and_allocate_the_same() {
        const BATCH: usize = 500;
        let _clock = crate::quiet::IDLE_CLOCK.lock();
        let mut sched = Scheduler::new();
        let _installed = install(Reactor::new().expect("the OS refused a poll"));

        let batches = Rc::new(std::cell::RefCell::new(Vec::new()));
        let into = Rc::clone(&batches);
        sched.spawn(ctx(), TaskRoot::Worker, move |_ctx| {
            run(|| ());
            reactor::wake_this_task()
                .expect("the task has a reactor")
                .wake()
                .expect("the poke failed");
            assert!(suspend_current(Waiting::Parked).suspended());
            for _ in 0..4 {
                let before = nvs_runtime::budget::allocations();
                for _ in 0..BATCH {
                    run(|| ());
                }
                into.borrow_mut()
                    .push(nvs_runtime::budget::allocations().wrapping_sub(before));
            }
        });
        run_until_idle(&mut sched).expect("the loop failed");

        assert_eq!(
            pool_size().0,
            1,
            "calls that never overlap started a second thread"
        );
        let batches = batches.borrow();
        assert!(
            batches.iter().all(|&count| count == batches[0]),
            "batches of {BATCH} calls allocated {batches:?}"
        );
    }

    #[test]
    fn a_blocking_call_off_a_core_runs_on_this_thread() {
        let ran = Rc::new(Cell::new(false));
        let flag = Rc::clone(&ran);
        // Not `Send`, which is the point: off a core there is no handoff, so
        // there is nothing for the value to cross.
        let answer = if current_task().is_none() {
            flag.set(true);
            run(|| 3_u8)
        } else {
            unreachable!("a test thread is not a task")
        };
        assert_eq!(answer, 3);
        assert!(ran.get());
        assert_eq!(pool_size().0, 0, "an off-core call started a thread");
    }

    /// A panic in the work is the request's, not the pool's: it comes back to
    /// the task's own stack, where `rule:http-server/containment-does-not-end-at-the-helper`'s containment boundary is.
    #[test]
    fn a_panic_in_the_work_comes_back_to_the_task() {
        let mut sched = Scheduler::new();
        let _installed = install(Reactor::new().expect("the OS refused a poll"));

        sched.spawn(ctx(), TaskRoot::Worker, |_ctx| {
            let outcome = std::panic::catch_unwind(AssertUnwindSafe(|| {
                run(|| panic!("the syscall wrapper went wrong"));
            }));
            assert!(outcome.is_err(), "the panic was swallowed off the core");
        });

        let report = run_until_idle(&mut sched).expect("the loop failed");
        assert_eq!(report.finished, 1, "the task never came back");
    }
}
