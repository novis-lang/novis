//! The running `nvs serve`'s configuration reload: the process that publishes
//! a tree the files hold now over the one it is serving, and the check that
//! notices a saved file and asks for that publish.
//!
//! What is here is the four things only this binary holds: the roots the boot
//! resolved and can resolve again, the unit cache the fleet shares, the valve
//! the accept loop counts through, and this process's drain bit.
//!
//! **A reload is one function**, and it is
//! [`nvs_config::reload::reload`]: this module resolves the tree exactly as the
//! boot did and hands the result to it, so every reload the configuration
//! check starts ends in the same publish and the same
//! `rule:config/a-reload-names-what-it-could-not-apply` report. Nothing here
//! decides what a `Boot` key does — [`nvs_config::Current::publish`] carries
//! the running value back over the incoming tree, and each key it reports is
//! logged once with the value in force and the value written, until the files
//! hold a different value for it. It is also where a service manager
//! is told a reload is happening and then that it is over
//! ([`crate::service::State`]), for the same reason: one function, so one pair
//! of transitions for every reload. That pair reports a reload and never
//! starts one. The one start from outside this process is `nvs reload`,
//! through [`crate::reload_endpoint`] and [`Process::reload_now`], which
//! skips the timed check's wait for a stamp to hold. One lock covers
//! the whole of it, so two reloads never interleave two snapshots.
//!
//! **The server checks its own configuration files** —
//! `rule:config/the-config-is-an-immutable-snapshot`'s last paragraph. [`check`]
//! starts one thread that, every [`CHECK`], takes the stamp (`mtime`, size and
//! file identity) of each root as given and every path the serving tree was
//! read from or probed ([`Snapshot::files`] and [`Snapshot::probed`]). The
//! root's stamp follows its links, so a link swapped to a new file moves it
//! even when the old file is still there. A stamp that moved and then
//! holds for one more check is a saved file, and [`Process::noticed`] resolves
//! the tree again and publishes it through the same steps every reload runs.
//! A tree equal to the one serving publishes nothing, so a file saved with the
//! same content does not start a new generation. A refusal is logged once per
//! rendered diagnostic, so a broken file is reported when it is saved and not
//! every two seconds after. A tree whose roots are the shipped defaults read no
//! file, and this check has nothing to stat.
//!
//! **A reload re-reads the roots the boot stored; it never chooses or writes
//! one.** The boot stored each root as the absolute path it was given
//! (`rule:config/the-resolved-root-is-announced-and-stored`), and a reload
//! resolves those paths through [`crate::config::stored_set`], following their
//! links again. So a swapped `current` link or a changed Kubernetes ConfigMap
//! is read without a restart. It never asks the working directory or the data
//! folder again, so a `nvs.toml` that appears there later is not read. A boot on the
//! shipped defaults reloads the shipped defaults. The boot may have created a
//! default `nvs.toml` ([`crate::config::Init`]), and a reload never does: that
//! would be a file appearing on disk because a file next to it was saved.
//!
//! **A reload that moves the queue workers asks their storage first.** Where
//! the new tree's workers would claim out of a connection or a `[db.<name>]`
//! block the running ones do not, the reload opens it and reads its catalog,
//! and a queue behind its schema or a database that cannot be opened refuses
//! the whole reload, as the boot does ([`crate::serve::queue_storage_refusal`]).
//! This runs on the reload's thread, so no core waits on it. The workers
//! themselves follow the published tree on the core that ticks
//! ([`crate::worker::Crew`]).
//!
//! **The unit cache is re-keyed and not merely counted.** `[[extension]]` is the
//! configuration's whole contribution to
//! `rule:config/the-extension-set-is-in-every-unit-key`'s environment digest and
//! it is a reloadable directive, so a reload that changes it makes every unit
//! this process holds a unit compiled for a different environment.
//! [`crate::script::Compiler::rekey_to`] is what makes the `invalidated` count the
//! report carries a fact rather than a prediction: the units are dropped and the
//! compiler is keying on the published environment before the answer is written.
//!
//! **A reload drains the connections the old tree accepted.**
//! `rule:concurrency/a-drain-closes-a-connection-cleanly` gives a reload the
//! ending a stop has, so a published tree begins the drain of every connection
//! accepted under an older one ([`nvs_server::Generations`]). An idle
//! connection closes, and one with a request running finishes it under the old
//! tree and then closes. The accept loops keep accepting, and the health probe
//! and `Core\Server::isDraining()` still report a server that is serving: they
//! read the process's drain, which only a stop begins.
//!
//! Cost, as `rule:programs/memory-priority` requires: one of these per process,
//! holding the roots as given, the restart keys already logged with their two
//! values, and the last refusal the check logged. A reload holds one snapshot's
//! worth of tree while it resolves and drops the previous one when the new one
//! is published; requests already running keep theirs, which is
//! `rule:config/the-config-is-an-immutable-snapshot`'s own promise and bounds
//! that hold at O(in-flight). The check is one thread per process, asleep
//! between passes, and one `stat` per configuration file and per root per
//! [`CHECK`], with one open more on Windows to read the file index. Each stamp
//! is two more integers than a time and a size. No request makes one.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, SystemTime};

use nvs_config::reload::Report;
use nvs_config::resolve::Origin;
use nvs_config::snapshot::{AppBlocks, Current, Snapshot, value_at};
use nvs_config::{Apply, DIRECTIVES};
use nvs_diagnostics::{Diagnostic, Renderer, SourceMap};
use nvs_render::{Level, Node, Record, Rendered, Scalar};
use nvs_runtime::LogWriter;
use nvs_runtime::spool::LogSource;
use nvs_server::{Admission, Ceiling, Draining, Generations};
use parking_lot::{Condvar, Mutex};

use crate::script::Compiler;
use crate::server_log::say;
use crate::service::{Notify, State};

/// The process `nvs serve` installed, for the two callers that are handed
/// nothing: a service manager's control handler (`crate::dispatch`), and the
/// mount table's background expansion, which renders a refusal against the
/// source map of the tree a reload published (`crate::serve::mounts`).
static PROCESS: OnceLock<Arc<Process>> = OnceLock::new();

/// Keeps `process` as this process's, for [`installed`].
///
/// Installed once — a second call keeps the first, because `nvs serve` runs
/// once per process.
pub(crate) fn install(process: Arc<Process>) {
    drop(PROCESS.set(process));
}

/// What [`install`] left, or `None` before the boot got that far.
pub(crate) fn installed() -> Option<Arc<Process>> {
    PROCESS.get().cloned()
}

/// A restart key the configuration files change and this process does not
/// apply until it restarts — `rule:config/a-reload-names-what-it-could-not-apply`.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Pending {
    /// The dotted key, `server.workers`.
    key: &'static str,
    /// The value in force, as TOML, or `not written`.
    running: String,
    /// The value the files now hold, written the same way.
    written: String,
}

/// The running `nvs serve`, as a reload needs it.
pub(crate) struct Process {
    /// The published tree — what the accept loop hands a request at its start,
    /// and what a reload replaces whole.
    current: Arc<Current>,
    /// The roots this boot was given, absolute and not canonical
    /// (`crate::config::Root::stored`), so a reload follows their links again
    /// and never asks the working directory or the data folder again
    /// (`rule:config/the-resolved-root-is-announced-and-stored`).
    roots: nvs_config::Roots,
    /// The mount rows the server answers from, whose entries a reload folds
    /// before it publishes (`rule:http-server/the-served-file-is-optional`), or
    /// `None` where no server is serving.
    rows: Option<Arc<crate::serve::mounts::Mounts>>,
    /// The fleet's one unit cache, for the count a reload reports and the
    /// re-key it owes.
    compiler: Arc<Compiler>,
    /// The valve every request is admitted through, which is where the in-flight
    /// count already lives, and whose ceiling a reload moves.
    admission: Arc<Admission>,
    /// This process's drain bit.
    draining: Draining,
    /// The drains of the connections accepted under each published tree, which
    /// a publish begins for every tree older than the one it published.
    generations: Arc<Generations>,
    /// Whatever started this process, told `RELOADING=1` and `READY=1` around
    /// every reload [`Process::noticed`] publishes — the transitions
    /// `rule:packaging/the-generated-unit-is-hardened`'s `Type=notify` unit is
    /// owed.
    notify: Notify,
    /// Held for the whole of a reload, so two reloads publish one at a time.
    reloading: Mutex<()>,
    /// The `Boot` keys the last reload reported and left unapplied, each with
    /// its two values, so a key is logged once for each value written to it.
    /// Empty until one has happened: a process that has never reloaded has
    /// ignored nothing.
    pending: Mutex<Vec<Pending>>,
    /// The refusal [`Process::noticed`] last logged, rendered. A publish
    /// clears it.
    refused: Mutex<Option<String>>,
    /// The generation of the snapshot the last reload published, and the
    /// source map its origins point into. `None` until a reload publishes.
    sources: Mutex<Option<(u64, Arc<SourceMap>)>>,
    /// One open handle per log file the standing publish names, kept until
    /// the next publish stands, so no request opens a configured log file.
    /// One descriptor per configured log file.
    logs: Mutex<Vec<nvs_runtime::logfile::LogFile>>,
    /// Where each logged outcome is also recorded, for the `on = "reload"`
    /// entries the ticker runs (`rule:config/an-entry-runs-on-a-server-event`).
    /// `None` where no ticker reads it.
    events: Option<Arc<nvs_server::Events>>,
}

/// What [`Process::reload_now`] did to the configuration, for the reply of
/// `nvs reload`.
#[derive(Debug)]
pub(crate) enum Configured {
    /// The files hold the tree that is serving.
    Unchanged,
    /// A new tree is serving. `restart` names each key it changed that waits
    /// for a restart.
    Applied { restart: Vec<String> },
    /// The files do not resolve, or the tree was refused, and the running tree
    /// still serves. `at` is where the refusal points, where it points into a
    /// file, and `message` its one line.
    Refused {
        message: String,
        at: Option<crate::Located>,
    },
}

thread_local! {
    /// Where the last refusal [`rendered`] on this thread points, for the
    /// reply of [`Process::reload_now`], which renders on its own thread.
    static REFUSED_AT: std::cell::RefCell<Option<crate::Located>> =
        const { std::cell::RefCell::new(None) };
}

/// What [`rendered`] last kept on this thread, and nothing after it.
fn take_refused_at() -> Option<crate::Located> {
    REFUSED_AT.with(|slot| slot.borrow_mut().take())
}

/// What a reload does to the on-disk artifact cache, decided before the publish.
enum Recache {
    /// `[opcache]` places the cache where it already is.
    Stay,
    /// The cache the tree now places, already built, or none.
    Swap(Option<crate::cache::Cache>),
    /// The `file_cache_dir` the tree now names was refused, so the key keeps
    /// its running value.
    Keep,
}

/// What a reload does to the outbound TLS client, decided before the publish.
enum Retrust {
    /// The client `[tls.client]` builds, installed after the publish.
    /// `nvs_host::tls::install` keeps the running one when the two are the same.
    Swap(nvs_host::tls::Client),
    /// The block did not build and is the one the running client was built
    /// from, so nothing changes.
    Stay,
    /// The block did not build and differs from the running one, so the key
    /// keeps its running value.
    Keep,
}

/// A tree resolved from the files as they stand now, with what a refusal of
/// it is rendered against.
struct Tree {
    /// The host's snapshot, with no `[[app]]` block folded.
    next: Arc<Snapshot>,
    /// The roster each entry's own snapshot is folded from.
    blocks: AppBlocks,
    origins: BTreeMap<String, Origin>,
    sources: SourceMap,
}

impl Process {
    /// The process serving `current`, resolved from `roots`.
    pub(crate) fn new(
        current: Arc<Current>,
        roots: nvs_config::Roots,
        compiler: Arc<Compiler>,
        admission: Arc<Admission>,
        draining: Draining,
        notify: Notify,
    ) -> Self {
        Self {
            current,
            roots,
            rows: None,
            compiler,
            admission,
            draining,
            generations: Arc::new(Generations::default()),
            notify,
            reloading: Mutex::new(()),
            pending: Mutex::new(Vec::new()),
            refused: Mutex::new(None),
            sources: Mutex::new(None),
            logs: Mutex::new(Vec::new()),
            events: None,
        }
    }

    /// The same process, recording each reload outcome it logs in `events`.
    ///
    /// A step after the constructor for the same reason as
    /// [`draining_through`](Process::draining_through): only a server has a
    /// ticker to read it.
    #[must_use]
    pub(crate) fn feeding(mut self, events: Arc<nvs_server::Events>) -> Self {
        self.events = Some(events);
        self
    }

    /// The same process, holding open each log file the standing publish
    /// names ([`nvs_runtime::logfile::held_for`]).
    #[must_use]
    pub(crate) fn holding_logs(self) -> Self {
        let held = nvs_runtime::logfile::held_for(&self.current.published_at().1);
        *self.logs.lock() = held;
        self
    }

    /// The same process, draining the connections the server behind
    /// `generations` accepted under a tree a reload replaces.
    ///
    /// A step after the constructor because a process over a tree that no
    /// server is serving has no connection to drain.
    #[must_use]
    pub(crate) fn draining_through(mut self, generations: Arc<Generations>) -> Self {
        self.generations = generations;
        self
    }

    /// The same process, folding the entries of `rows` into every publish.
    ///
    /// A step after the constructor for the same reason as
    /// [`draining_through`](Process::draining_through): a process no server is
    /// serving has no rows.
    #[must_use]
    pub(crate) fn serving_rows(mut self, rows: Arc<crate::serve::mounts::Mounts>) -> Self {
        self.rows = Some(rows);
        self
    }

    /// What `next` does to the on-disk artifact cache. The new cache is built
    /// here, before the publish, so a `file_cache_dir` the ownership check
    /// refuses is known in time to keep the key's running value. A refused
    /// directory that is already the running one changes nothing.
    fn caching(&self, next: &Snapshot) -> Recache {
        let running = self.current.load();
        if !crate::cache::placement_moved(&running.config, &next.config) {
            return Recache::Stay;
        }
        match crate::cache::placed(&next.config) {
            Ok(cache) => Recache::Swap(cache),
            Err((written, why)) => {
                let in_force = running
                    .config
                    .opcache
                    .as_ref()
                    .and_then(|opcache| opcache.file_cache_dir.as_deref());
                if in_force == Some(written.as_str()) {
                    return Recache::Stay;
                }
                let config = nvs_config::Request::new(running);
                logged_as(
                    &config,
                    LogSource::Reload,
                    &uncached(&written, why.message()),
                );
                Recache::Keep
            }
        }
    }

    /// What `next` does to the outbound TLS client. The client is built here,
    /// before the publish, so a bundle that does not parse is known in time to
    /// keep the key's running value. It is built on every reload, not only
    /// when the block changed, so a bundle replaced in place reaches the next
    /// connection too.
    fn trusting(&self, next: &Snapshot) -> Retrust {
        let written = crate::config::policy_of(next);
        match nvs_host::tls::Client::build(&written) {
            Ok(client) => Retrust::Swap(client),
            Err(why) => {
                let running = self.current.load();
                let unchanged = crate::config::policy_of(&running) == written;
                let config = nvs_config::Request::new(running);
                logged_as(&config, LogSource::Reload, &untrusted(&why.to_string()));
                if unchanged {
                    Retrust::Stay
                } else {
                    Retrust::Keep
                }
            }
        }
    }

    /// The source map the origins of the snapshot numbered `generation` point
    /// into, where the last reload published that snapshot, and `None`
    /// otherwise.
    pub(crate) fn sources_of(&self, generation: u64) -> Option<Arc<SourceMap>> {
        self.sources
            .lock()
            .as_ref()
            .filter(|(published, _)| *published == generation)
            .map(|(_, sources)| Arc::clone(sources))
    }

    /// The tree the roots resolve to now, as the boot resolved it: the host's
    /// snapshot and the `[[app]]` roster, whatever file the command named.
    ///
    /// # Errors
    ///
    /// The tree does not resolve, rendered.
    fn resolved(&self) -> Result<Tree, String> {
        let mut sources = SourceMap::new();
        let (next, blocks, origins) = crate::config::stored_set(&self.roots, &mut sources)
            .map_err(|refusal| rendered(&refusal, &sources))?;
        Ok(Tree {
            next,
            blocks,
            origins,
            sources,
        })
    }

    /// The entry file of every mount row standing now, which a publish folds
    /// before it swaps anything.
    fn entries(&self) -> Vec<PathBuf> {
        self.rows
            .as_ref()
            .map_or_else(Vec::new, |rows| rows.entries())
    }

    /// The reload itself, from a resolved tree, which is everything except
    /// saying that one is happening.
    ///
    /// # Errors
    ///
    /// The publish refused the tree. This process is still serving the tree it
    /// had, which is what makes the `READY=1` its caller sends next true.
    fn published(&self, tree: Tree) -> Result<Report, String> {
        let Tree {
            next,
            blocks,
            origins,
            sources,
        } = tree;
        // Asked of the incoming set before the publish, so an `[[app]]` block
        // that does not fold for one mounted entry, or a `[limits]` memory
        // setting admission cannot read in any entry's snapshot,
        // refuses the reload the way it refuses a boot, and leaves the running
        // set serving. The publish folds the entries again over the carried
        // `Boot` values, so a reload folds each mounted entry twice.
        let entries = self.entries();
        let incoming = nvs_config::Published::new(
            Arc::clone(&next),
            blocks.clone(),
            &entries,
            &crate::config::ServedFiles,
        )
        .map_err(|refusal| rendered(&refusal, &sources))?;
        capacity_of(&incoming, &origins).map_err(|refusal| rendered(&refusal, &sources))?;
        // Its entry snapshots share `next`, which the publish below takes by value.
        drop(incoming);
        nvs_config::debug::refuse_serving(&next.config, &origins)
            .map_err(|refusal| rendered(&refusal, &sources))?;
        nvs_config::debug::refuse_switch(self.compiler.counts(), &next.config, &origins)
            .map_err(|refusal| rendered(&refusal, &sources))?;
        // Before anything is built for the new tree, so a refused tree has
        // created nothing. Queue workers that would start on a new connection
        // start only where its storage holds the queue's schema, as at boot.
        if let Some(refusal) =
            crate::serve::queue_storage_refusal(&next.config, &self.current.load().config)
        {
            return Err(refusal);
        }
        // Every extension file read and verified again, before anything moves:
        // one that does not load refuses the reload, and the set loaded with the
        // running tree stays live.
        let extensions = crate::extensions::loaded(
            &next.config,
            &origins,
            &sources,
            crate::extensions::Requests::Served,
        )
        .map_err(|refusal| rendered(&refusal, &sources))?;
        // The boot's line about where log records go, for the tree serving now: printed again
        // below when the reload moves the target, because the reload's own record goes to the
        // new target and a reader of standard error would otherwise see nothing.
        let destination = crate::config::log_destination(&self.current.load().config);
        let recache = self.caching(&next);
        let retrust = self.trusting(&next);
        let mut keep: Vec<&str> = Vec::new();
        if matches!(recache, Recache::Keep) {
            keep.push("opcache.file_cache_dir");
        }
        if matches!(retrust, Retrust::Keep) {
            keep.push("tls.client");
        }
        // The publish takes a snapshot by value and this one was built for it,
        // so the clone is the branch that never runs: a tree just resolved is
        // held by nobody else.
        let next = Arc::try_unwrap(next).unwrap_or_else(|held| Snapshot::clone(&held));
        // The written value of every key the publish carries, taken before it
        // carries the running value back over it.
        let written: Vec<(&'static str, String)> = DIRECTIVES
            .iter()
            .filter(|row| row.apply == Apply::Boot || keep.contains(&row.key))
            .map(|row| (row.key, shown(value_at(&next.table, row.key))))
            .collect();
        let report = nvs_config::reload::reload(
            &self.current,
            next,
            blocks,
            &entries,
            &crate::config::ServedFiles,
            self.compiler.held(),
            &keep,
        )
        .map_err(|refusal| rendered(&refusal, &sources))?;
        // After the publish, so a connection accepted from here on is under the
        // new tree and is not drained with the old one.
        self.generations
            .retire_before(self.current.load().generation);
        crate::extensions::install(extensions);
        // After the publish, from the tree that is now serving: the report's
        // `invalidated` count was derived from the same comparison, so doing
        // this first would leave a window where the two disagree.
        let serving = self.current.load();
        let moved = crate::config::log_destination(&serving.config);
        if moved != destination {
            say(LogSource::Reload, &moved);
        }
        *self.sources.lock() = Some((serving.generation, Arc::new(sources)));
        // The new set is opened before the old one is dropped, so a path both
        // name stays open.
        let held = nvs_runtime::logfile::held_for(&self.current.published_at().1);
        drop(std::mem::replace(&mut *self.logs.lock(), held));
        let pending: Vec<Pending> = report
            .ignored
            .iter()
            .map(|key| Pending {
                key,
                running: shown(value_at(&serving.table, key)),
                written: written
                    .iter()
                    .find(|(row, _)| row == key)
                    .map_or_else(|| shown(None), |(_, value)| value.clone()),
            })
            .collect();
        // Logged once for each written value: a key already pending with the
        // same written value was logged by the reload that first saw it.
        let seen = std::mem::replace(&mut *self.pending.lock(), pending.clone());
        let config = nvs_config::Request::new(Arc::clone(&serving));
        // A reload that turns `[debug] store` on or off, or moves `spool_max`, is followed by the
        // server's own lines from here, the records below among them.
        crate::server_log::opened(&config);
        let mut writer = LogWriter::resolve(Some(&config));
        for fresh in pending.iter().filter(|entry| !seen.contains(entry)) {
            let record = restart_pending(fresh);
            drop(writer.write(&record));
            crate::server_log::recorded(LogSource::Reload, &record);
        }
        *self.refused.lock() = None;
        self.compiler.rekey_to(&serving.config);
        if let Recache::Swap(cache) = recache {
            self.compiler.recache(cache);
        }
        // A handshake already running keeps the client it started with, and a
        // pooled connection it made is filed under the old client's generation.
        if let Retrust::Swap(client) = retrust {
            nvs_host::tls::install(client);
        }
        nvs_host::tls::reread_bundles();
        self.compiler.reconfigure(&serving.config);
        // The mount rescan on the watch thread holds the tree it last folded. Its pass now reads
        // the new tree's `[server] root`, `[[server.mount]]` and `[[app]] origin`, and frees the
        // replaced tree. Without the wake both wait up to `revalidate_freq`. Cost: one pass of
        // that thread per reload.
        self.compiler.wake_watch();
        // `rule:http-server/admission-is-arithmetic-not-a-number` over the set
        // now serving: `limits.memory` reloads in every entry's snapshot, and
        // `[server] max_in_flight` is whatever the publish carried. Requests
        // already admitted keep their places. The set passed the same reading
        // above, so the error arm keeps the numbers it had and never runs.
        if let Ok(capacity) = capacity_of(&self.current.published(), &origins) {
            let ceiling = Ceiling::of(&capacity);
            ceiling.arm();
            self.admission.resize(&ceiling);
        }
        Ok(report)
    }

    /// The configuration check's reload: `changed` are the paths whose stamps
    /// moved and then held.
    ///
    /// A tree equal to the one serving publishes nothing, and clears the
    /// pending restart keys: every one of them is back at its running value.
    /// A refusal is logged
    /// unless it is the same rendered diagnostic this check logged last, which
    /// is a file saved again with the same fault.
    pub(crate) fn noticed(&self, changed: &[PathBuf]) {
        let _one = self.reloading.lock();
        if self.draining.is_draining() {
            return;
        }
        if let Some(outcome) = self.reread()
            && self.reported(&outcome, changed)
        {
            self.recorded(&outcome);
        }
    }

    /// `nvs reload`'s configuration check
    /// (`rule:config/a-reload-command-checks-now-and-waits`): the files are
    /// read at once, without the timed check's wait for a stamp to hold,
    /// because the caller says its writes are done. It publishes or refuses
    /// as [`Process::noticed`] does, and logs the same way.
    ///
    /// It waits for a timed check that is running, because both hold the one
    /// reload lock, and then reads the files again. `None` is a process that
    /// is draining, which reloads nothing.
    pub(crate) fn reload_now(&self) -> Option<Configured> {
        let _one = self.reloading.lock();
        if self.draining.is_draining() {
            return None;
        }
        drop(take_refused_at());
        let Some(outcome) = self.reread() else {
            return Some(Configured::Unchanged);
        };
        let at = take_refused_at();
        let configured = match &outcome {
            Ok(report) => Configured::Applied {
                restart: report.ignored.iter().map(|key| (*key).to_owned()).collect(),
            },
            Err(refusal) => Configured::Refused {
                message: at
                    .as_ref()
                    .map_or_else(|| refusal.clone(), |at| at.message.clone()),
                at,
            },
        };
        self.reported(&outcome, &[]);
        Some(configured)
    }

    /// The `[debug.remote]` block serving now, where it sets any key.
    pub(crate) fn debug_remote(&self) -> Option<nvs_config::tree::DebugRemote> {
        self.current
            .load()
            .config
            .debug
            .as_ref()
            .and_then(|debug| debug.remote.clone())
            .filter(nvs_config::debug_remote::written)
    }

    /// Ends every capture armed with a key the `[debug.remote]` serving now does not list
    /// (`rule:testing/a-capture-is-armed-for-a-window`).
    fn end_removed_keys(&self) {
        let remote = self.debug_remote();
        let listed = |key: &str| {
            remote.as_ref().is_some_and(|remote| {
                remote
                    .keys
                    .iter()
                    .any(|entry| entry.name.as_deref() == Some(key))
            })
        };
        nvs_config::capture::end_keys_not_in(listed);
    }

    /// The fleet's unit cache, which a reload checks after the configuration.
    pub(crate) fn compiler(&self) -> &Arc<Compiler> {
        &self.compiler
    }

    /// Resolves the tree from the files and publishes it, under the reload
    /// lock the caller holds. A tree equal to the one serving publishes nothing
    /// and clears the pending restart keys: every one of them is back at its
    /// running value. It is `None`, except where a file of trusted certificates
    /// has other content now ([`Process::retrusted`]).
    fn reread(&self) -> Option<Result<Report, String>> {
        match self.resolved() {
            Ok(tree) if same_tree(&tree.next, &self.current.load()) => {
                self.pending.lock().clear();
                let applied = self.retrusted(&tree.next);
                (!applied.is_empty()).then(|| {
                    Ok(Report {
                        applied,
                        ..Report::default()
                    })
                })
            }
            Ok(tree) => {
                self.notify.state(State::Reloading);
                let outcome = self.published(tree);
                self.notify.state(State::Ready);
                Some(outcome)
            }
            Err(refusal) => Some(Err(refusal)),
        }
    }

    /// Reads the files of trusted certificates again for a tree equal to the one
    /// serving, and returns the keys whose files have other content now. The tree
    /// names the files and does not have their content, so an equal tree says
    /// nothing about them. The next connection is judged by the new content.
    ///
    /// A `[tls.client]` that does not build is logged, and the running client stays.
    fn retrusted(&self, next: &Snapshot) -> Vec<String> {
        let mut applied = Vec::new();
        if let Retrust::Swap(client) = self.trusting(next)
            && nvs_host::tls::install(client)
        {
            applied.push("tls.client.roots".to_owned());
        }
        if nvs_host::tls::reread_bundles() {
            applied.push("tls_ca_file".to_owned());
        }
        applied
    }

    /// Logs `outcome`, except a refusal that is the same rendered diagnostic
    /// as the one logged last, which is a file saved again with the same fault.
    fn reported(&self, outcome: &Result<Report, String>, changed: &[PathBuf]) -> bool {
        if let Err(refusal) = outcome {
            let mut last = self.refused.lock();
            if last.as_deref() == Some(refusal.as_str()) {
                return false;
            }
            *last = Some(refusal.clone());
        } else {
            self.end_removed_keys();
        }
        self.logged(outcome, changed);
        true
    }

    /// Records one `nvs reload` as one reload outcome: what its configuration
    /// check did, and its programs' counts. `failed` counts every loaded
    /// program that does not compile now.
    pub(crate) fn reloaded(&self, configured: &Configured, programs: usize, failed: usize) {
        let Some(events) = &self.events else {
            return;
        };
        let (applied, restart) = match configured {
            Configured::Unchanged => (true, Vec::new()),
            Configured::Applied { restart } => (true, restart.clone()),
            Configured::Refused { .. } => (false, Vec::new()),
        };
        events.reloaded(nvs_server::Reloaded {
            applied,
            restart,
            programs,
            failed,
        });
    }

    /// Every path the serving tree was read from or probed, and each root as
    /// the boot was given it, with its stamp now. The tree's files are canonical,
    /// so a root's own stamp is what sees a link that points somewhere new.
    ///
    /// Only [`check`] calls this, once before its thread starts and then once
    /// per pass, so the `stat` calls grow with the passes and never with the
    /// requests.
    fn stamps(&self) -> Vec<(PathBuf, Stamp)> {
        self.watched()
            .into_iter()
            .map(|path| {
                let stamp = stamp(&path);
                (path, stamp)
            })
            .collect()
    }

    /// Frees the app folders the publish in force worked out for the paths it was asked about
    /// (`nvs_config::Published::forget_folders`). The compile check's long idle calls it.
    pub(crate) fn forget_folders(&self) {
        self.current.published().forget_folders();
    }

    /// Every path the serving tree read or probed, the root files first: what [`check`] stamps,
    /// and what a development server's file watcher watches for it.
    pub(crate) fn watched(&self) -> Vec<PathBuf> {
        let serving = self.current.load();
        let roots = match &self.roots {
            nvs_config::Roots::Defaults => &[][..],
            nvs_config::Roots::Files(paths) => &paths[..],
        };
        roots
            .iter()
            .chain(&serving.files)
            .chain(&serving.probed)
            .cloned()
            .collect()
    }

    /// Writes what the reload did where `[log] target` says: every reload is
    /// written to `Core\Log` with its outcome.
    ///
    /// **Written from the tree that is now serving**, which is the new one after
    /// a publish and the old one after a refusal: either way it is the tree this
    /// process is running under by the time the line is written, so an operator
    /// who moved `[log] target` in the reload that just landed finds the record
    /// at the new target rather than at the one it replaced.
    ///
    /// The directives behind that sink are read by
    /// [`nvs_runtime::LogWriter`] and not here, so this thread is not a second
    /// reader of them — its doc comment owns why, and owns where a record goes
    /// when the tree names no target at all.
    ///
    /// The write's own failure is swallowed, per `rule:errors/engine-floor`: a
    /// full disk under the log target is not a reason to fail the reload that
    /// already happened.
    ///
    fn logged(&self, outcome: &Result<Report, String>, changed: &[PathBuf]) {
        let config = nvs_config::Request::new(self.current.load());
        logged_as(&config, LogSource::Reload, &record(outcome, changed));
    }

    /// Records the timed check's `outcome` in [`Process::events`], beside its
    /// log record, so a `reload` entry runs once for each outcome the log
    /// shows. `nvs reload` records one outcome for its configuration and its
    /// programs together ([`Process::reloaded`]).
    ///
    /// An outcome carries the names of the restart keys and the program
    /// counts, and nothing else: no value, and no refusal text, which quotes a
    /// line that can hold a secret. `failed` counts every loaded program that
    /// does not compile now, so a broken program keeps the outcome `refused`.
    fn recorded(&self, outcome: &Result<Report, String>) {
        let Some(events) = &self.events else {
            return;
        };
        let failed = self.compiler.failing();
        events.reloaded(match outcome {
            Ok(report) => nvs_server::Reloaded {
                applied: true,
                restart: report.ignored.iter().map(|key| (*key).to_owned()).collect(),
                programs: 0,
                failed,
            },
            Err(_) => nvs_server::Reloaded {
                failed,
                ..nvs_server::Reloaded::default()
            },
        });
    }
}

impl crate::service::hosted::Running for Process {
    fn in_flight(&self) -> usize {
        self.admission.in_flight()
    }
}

/// How often the configuration check takes every stamp. Fixed and not a
/// directive: no operator needs to tune how quickly a saved file is noticed.
pub(crate) const CHECK: Duration = Duration::from_secs(2);

/// How long the configuration check waits after a file watcher's event before it takes the
/// stamps a second time. A save that is still being written moves a stamp again within it, and
/// its own event starts the wait again. Only a development server sends such events.
const NUDGED: Duration = Duration::from_millis(100);

/// The configuration check's wake: set by [`nudge`], and taken by [`check`]'s thread.
static NUDGE: (Mutex<bool>, Condvar) = (Mutex::new(false), Condvar::new());

/// Runs the configuration check's next pass now. A development server's file watcher calls it
/// for an event on a configuration file the server read or probed. Without a running check, it
/// does nothing.
pub(crate) fn nudge() {
    let (nudged, wakes) = &NUDGE;
    *nudged.lock() = true;
    wakes.notify_all();
}

/// Waits `wait`, or less when [`nudge`] runs first. Gives whether it did.
fn rest(wait: Duration) -> bool {
    let (nudged, wakes) = &NUDGE;
    let mut held = nudged.lock();
    wakes.wait_while_for(&mut held, |nudged| !*nudged, wait);
    std::mem::take(&mut *held)
}

/// A path's modification time, size and file identity, or `None` where it is
/// absent. The identity is what moves when a link is swapped to a file with the
/// same time and size, and it is `None` where it could not be read.
pub(crate) type Stamp = Option<(SystemTime, u64, Option<(u64, u64)>)>;

/// The stamp of `path` now, following its links. The remote debug service takes the same stamps
/// to reload its keys (`crate::debug::listen`).
pub(crate) fn stamp(path: &Path) -> Stamp {
    let meta = nvs_diagnostics::work::stat(path).ok()?;
    Some((meta.modified().ok()?, meta.len(), identity(path, &meta)))
}

/// The device and inode `path` reaches.
#[cfg(unix)]
fn identity(_path: &Path, meta: &std::fs::Metadata) -> Option<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    Some((meta.dev(), meta.ino()))
}

/// The volume serial number and file index `path` reaches.
#[cfg(windows)]
fn identity(path: &Path, _meta: &std::fs::Metadata) -> Option<(u64, u64)> {
    file_identity(&std::fs::File::open(path).ok()?)
}

/// No identity where the platform has none to read.
#[cfg(not(any(unix, windows)))]
fn identity(_path: &Path, _meta: &std::fs::Metadata) -> Option<(u64, u64)> {
    None
}

/// The device and inode of the open `file`.
#[cfg(unix)]
pub(crate) fn file_identity(file: &std::fs::File) -> Option<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    let meta = file.metadata().ok()?;
    Some((meta.dev(), meta.ino()))
}

/// The volume serial number and file index of the open `file`. `std` keeps both
/// behind an unstable feature, so they are read off its handle.
#[cfg(windows)]
pub(crate) fn file_identity(file: &std::fs::File) -> Option<(u64, u64)> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle,
    };
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    #[expect(
        unsafe_code,
        reason = "`GetFileInformationByHandle` is the stable way to read a file's volume and file \
                  number off a handle. The handle is borrowed from a live `File`, and the \
                  out-parameter is a stack struct this call owns exclusively."
    )]
    let ok = unsafe { GetFileInformationByHandle(file.as_raw_handle(), &raw mut info) };
    (ok != 0).then(|| {
        (
            u64::from(info.dwVolumeSerialNumber),
            u64::from(info.nFileIndexHigh) << 32 | u64::from(info.nFileIndexLow),
        )
    })
}

/// No identity where the platform has none to read.
#[cfg(not(any(unix, windows)))]
pub(crate) fn file_identity(_file: &std::fs::File) -> Option<(u64, u64)> {
    None
}

/// Starts the configuration check: one thread that, every [`CHECK`], takes
/// the stamp of every path the serving tree read or probed, and hands a change
/// that held for one more check to [`Process::noticed`]. A [`nudge`] runs the
/// next pass at once, and the pass that confirms a change then follows after
/// [`NUDGED`].
///
/// The thread is detached: it has no end of its own, and the process ending is
/// what stops it. A pass that panics is caught, and the next pass runs as
/// usual. A thread that cannot be started is reported once, and then a saved
/// file is applied by the next start.
pub(crate) fn check(process: &Arc<Process>) {
    let process = Arc::clone(process);
    // Taken here, before any listener exists, and not by the thread: a thread
    // that first runs after a file was saved would take the saved stamps as
    // the boot's, and never notice that save.
    let mut seen = process.stamps();
    let spawned = std::thread::Builder::new()
        .name("nvs-config-check".to_owned())
        .spawn(move || {
            let mut moved: Option<Vec<(PathBuf, Stamp)>> = None;
            let mut nudged = false;
            loop {
                let wait = if nudged && moved.is_some() {
                    NUDGED
                } else {
                    CHECK
                };
                nudged = rest(wait) || (nudged && moved.is_some());
                let now = process.stamps();
                if now == seen {
                    moved = None;
                    continue;
                }
                // A file still being written moves again before the next pass,
                // so only a stamp that held for a whole pass is read.
                if moved.as_ref() != Some(&now) {
                    moved = Some(now);
                    continue;
                }
                let changed: Vec<PathBuf> = now
                    .iter()
                    .filter(|entry| !seen.contains(entry))
                    .map(|(path, _)| path.clone())
                    .collect();
                moved = None;
                // The stamps taken before the tree is read again: a save that
                // lands while it is read moves one of them, and the next pass
                // reads the tree once more.
                seen = now;
                drop(std::panic::catch_unwind(std::panic::AssertUnwindSafe(
                    || {
                        process.noticed(&changed);
                    },
                )));
            }
        });
    if let Err(error) = spawned {
        say(
            LogSource::Reload,
            &format!("warning: the configuration files will not be checked for changes: {error}"),
        );
    }
}

/// `rule:http-server/admission-is-arithmetic-not-a-number`'s inputs over `set`:
/// the host's ceiling, and the largest per-request cap any entry's snapshot folded
/// so far gives, as the boot asks it.
fn capacity_of(
    set: &nvs_config::Published,
    origins: &BTreeMap<String, Origin>,
) -> Result<nvs_config::server::Capacity, Diagnostic> {
    let folded = set.snapshots();
    let entries: Vec<&nvs_config::Config> =
        folded.iter().map(|snapshot| &snapshot.config).collect();
    nvs_config::server::capacity_across(&set.host().config, &entries, origins)
}

/// Whether `next` is the tree `serving` already is: the same keys and values,
/// each written in the same file, from the same files. A publish of it would
/// change nothing but the generation, which empties the process cache.
fn same_tree(next: &Snapshot, serving: &Snapshot) -> bool {
    nvs_footprint::every_app();
    next.table == serving.table
        && next.roster == serving.roster
        && next.blocks == serving.blocks
        && next.files == serving.files
        && next.probed == serving.probed
        && next.secrets == serving.secrets
        && next.origins.len() == serving.origins.len()
        && next
            .origins
            .iter()
            .zip(&serving.origins)
            .all(|((key, origin), (was, then))| key == was && origin.path == then.path)
}

/// A moved `[opcache] file_cache_dir` the ownership check refused, as the
/// record [`Process::caching`] writes: `Warn`, with the key, the directory
/// written and the reason.
fn uncached(written: &str, reason: &str) -> Record {
    let mut record = Record::at(Level::Warn);
    record.envelope.message = Some(Rendered::new("configuration key not applied"));
    record.envelope.fields = vec![
        ("key".to_string(), text("opcache.file_cache_dir")),
        ("written".to_string(), text(written)),
        ("reason".to_string(), text(reason)),
    ];
    record
}

/// An `[tls.client]` block that did not build, as the record
/// [`Process::trusting`] writes: `Warn`, with the key and the reason, which
/// names the file.
fn untrusted(reason: &str) -> Record {
    let mut record = Record::at(Level::Warn);
    record.envelope.message = Some(Rendered::new("configuration key not applied"));
    record.envelope.fields = vec![
        ("key".to_string(), text("tls.client")),
        ("reason".to_string(), text(reason)),
    ];
    record
}

/// A value as TOML, or `not written`.
fn shown(value: Option<&toml::Value>) -> String {
    value.map_or_else(|| "not written".to_string(), ToString::to_string)
}

/// One restart key the files changed, as the record the reload that first saw
/// its written value writes: `Warn`, with the key and both values in fields.
fn restart_pending(entry: &Pending) -> Record {
    let mut record = Record::at(Level::Warn);
    record.envelope.message = Some(Rendered::new("configuration restart pending"));
    record.envelope.fields = vec![
        ("key".to_string(), text(entry.key)),
        ("running".to_string(), text(&entry.running)),
        ("written".to_string(), text(&entry.written)),
    ];
    record
}

/// The reload's outcome as one record — what [`Process::logged`] writes.
///
/// **The message is a fixed line either way and the outcome is in the fields.**
/// A deployment then greps one string for every reload this process performed
/// and reads the answer beside it, instead of matching a sentence that varies
/// with what changed; and the fields are already the shape
/// `rule:errors/log-fields` keeps a compile-time schema possible for.
///
/// `ignored` names its keys one at a time rather than counting them, which is
/// `rule:config/a-reload-names-what-it-could-not-apply` in the log as well as in
/// the answer: a deployment that silently ignores a changed listen address
/// believes it applied a change it did not.
///
/// A refusal's rendered diagnostic is a field for the same reason — it is many
/// lines with a span in it, and a message is a line.
///
/// A reload also names the files whose stamps moved, in a `changed` field,
/// which is left out where that list is empty.
fn record(outcome: &Result<Report, String>, changed: &[PathBuf]) -> Record {
    match outcome {
        Ok(report) => {
            let mut record = Record::at(Level::Info);
            record.envelope.message = Some(Rendered::new("configuration reloaded"));
            if !changed.is_empty() {
                record.envelope.fields.push((
                    "changed".to_string(),
                    Node::Sequence(
                        changed
                            .iter()
                            .map(|path| text(&path.display().to_string()))
                            .collect(),
                    ),
                ));
            }
            record.envelope.fields.extend([
                (
                    "applied".to_string(),
                    names(report.applied.iter().map(String::as_str)),
                ),
                ("ignored".to_string(), names(report.ignored.iter().copied())),
                (
                    "invalidated".to_string(),
                    Node::Scalar(Scalar::Uint(
                        u64::try_from(report.invalidated).unwrap_or(u64::MAX),
                    )),
                ),
            ]);
            record
        }
        Err(refusal) => {
            let mut record = Record::at(Level::Error);
            record.envelope.message = Some(Rendered::new(
                "configuration reload refused; the running configuration is unchanged",
            ));
            record.envelope.fields = vec![("refusal".to_string(), text(refusal))];
            record
        }
    }
}

/// Where the unit cache's checks report what they found under `nvs serve`
/// (`rule:config/a-reload-command-checks-now-and-waits`): the log, read from
/// the tree serving now, and the reload outcomes `on = "reload"` entries run on.
///
/// It is apart from [`Process`] because the process holds the compiler, and the
/// compiler holds this. **What it spends:** two `Arc`s per process, and one
/// record per edit, never one per request.
pub(crate) struct Reports {
    current: Arc<Current>,
    events: Arc<nvs_server::Events>,
}

impl std::fmt::Debug for Reports {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Reports").finish_non_exhaustive()
    }
}

/// Writes `record` to the log file `config` names and to the debug spool as the server's own line
/// from `source`. The log file's write failure is swallowed, per `rule:errors/engine-floor`.
fn logged_as(config: &nvs_config::Request, source: LogSource, record: &Record) {
    drop(LogWriter::resolve(Some(config)).write(record));
    crate::server_log::recorded(source, record);
}

impl Reports {
    pub(crate) const fn new(current: Arc<Current>, events: Arc<nvs_server::Events>) -> Self {
        Self { current, events }
    }

    /// Writes one record: `program reloaded` for a swapped program, and
    /// `program reload failed` for one that does not compile. A compile a
    /// newer change stopped is neither, and writes no record. A write that
    /// fails is swallowed, as [`Process::logged`]'s is.
    pub(crate) fn program(&self, found: &crate::script::Rechecked) {
        let config = nvs_config::Request::new(self.current.load());
        logged_as(&config, LogSource::Compile, &program_record(found));
    }

    /// Writes `program loaded`: a server's start compiled the program `found`
    /// names, with the same counts as `program reloaded`. A warm start's
    /// `checked`, `lowered` and `emitted` are what it did not take from the
    /// store (`rule:packaging/a-warm-hit-skips-codegen-not-the-front-end`). Where the compiler
    /// reads manifests, `whole` is `hit` for a start that took the program's manifest and
    /// parsed, checked and lowered no file, and `miss` for one that did not. A miss names its
    /// cause in `why`, in the wording of the `compile:` line's `why=`.
    pub(crate) fn loaded(
        &self,
        found: &crate::script::Rechecked,
        whole: Option<&crate::script::Whole>,
    ) {
        use crate::script::Whole;
        let config = nvs_config::Request::new(self.current.load());
        let mut record = program_record(found);
        if matches!(found, crate::script::Rechecked::Swapped { .. }) {
            record.envelope.message = Some(Rendered::new("program loaded"));
            if let Some(whole) = whole {
                let (said, why) = match whole {
                    Whole::Hit => ("hit", None),
                    Whole::Miss(why) => ("miss", why.as_deref()),
                };
                record
                    .envelope
                    .fields
                    .insert(1, ("whole".to_string(), text(said)));
                if let Some(why) = why {
                    record
                        .envelope
                        .fields
                        .insert(2, ("why".to_string(), text(why)));
                }
            }
        }
        logged_as(&config, LogSource::Compile, &record);
    }

    /// Writes `program stored`: the store writes a compile owed were made after its swap, and
    /// `written` source-file entries were published for the program whose entry file is `entry`.
    /// `store_writes` counts every store entry those writes wrote: the records, the code entries
    /// and the manifest.
    pub(crate) fn stored(&self, entry: &std::path::Path, written: usize, store_writes: u64) {
        let config = nvs_config::Request::new(self.current.load());
        let mut record = Record::at(Level::Info);
        record.envelope.message = Some(Rendered::new("program stored"));
        record.envelope.fields = vec![
            ("entry".to_string(), text(&entry.display().to_string())),
            (
                "written".to_string(),
                Node::Scalar(Scalar::Uint(u64::try_from(written).unwrap_or(u64::MAX))),
            ),
            (
                "store_writes".to_string(),
                Node::Scalar(Scalar::Uint(store_writes)),
            ),
        ];
        logged_as(&config, LogSource::Compile, &record);
    }

    /// Writes `program compile stopped` at the `debug` level: a compile of the program whose
    /// entry file is `entry` ended without a unit, `outdated` by a newer change or with files
    /// that `moved` while it ran. `files` is the work it did before it stopped. The record is
    /// formatted only where the log level admits `debug`.
    pub(crate) fn stopped(
        &self,
        entry: &std::path::Path,
        why: &str,
        files: nvs_diagnostics::work::FileWork,
    ) {
        let config = nvs_config::Request::new(self.current.load());
        logged_as(
            &config,
            LogSource::Compile,
            &stopped_record(entry, why, &files),
        );
    }

    /// Writes `program unloaded`: no request used the program whose entry file is `entry` for
    /// the unload time, so it left the unit table, and its next request compiles it again. The
    /// record names the entries the unit table and the trace index hold after it, every path's,
    /// and the kept front end's interner size, `0` once the long idle freed it.
    pub(crate) fn unloaded(
        &self,
        entry: &std::path::Path,
        units: usize,
        traces: usize,
        interner: usize,
    ) {
        let count = |n: usize| Node::Scalar(Scalar::Uint(u64::try_from(n).unwrap_or(u64::MAX)));
        let config = nvs_config::Request::new(self.current.load());
        let mut record = Record::at(Level::Info);
        record.envelope.message = Some(Rendered::new("program unloaded"));
        record.envelope.fields = vec![
            ("entry".to_string(), text(&entry.display().to_string())),
            ("units".to_string(), count(units)),
            ("traces".to_string(), count(traces)),
            ("interner".to_string(), count(interner)),
        ];
        logged_as(&config, LogSource::Compile, &record);
    }

    /// Records a timed check pass that swapped or refused a program as one
    /// reload outcome. The configuration was not part of it, so it is applied.
    pub(crate) fn pass(&self, programs: usize, failed: usize) {
        self.events.reloaded(nvs_server::Reloaded {
            applied: true,
            restart: Vec::new(),
            programs,
            failed,
        });
    }
}

/// The `program compile stopped` record, at the `debug` level: the entry file, why the compile
/// stopped, and the work it did ([`Reports::stopped`]).
fn stopped_record(
    entry: &std::path::Path,
    why: &str,
    files: &nvs_diagnostics::work::FileWork,
) -> Record {
    let mut record = Record::at(Level::Debug);
    record.envelope.message = Some(Rendered::new("program compile stopped"));
    record.envelope.fields = vec![
        ("entry".to_string(), text(&entry.display().to_string())),
        ("why".to_string(), text(why)),
    ];
    record.envelope.fields.extend(file_work(files));
    record
}

/// The fields of a compile's file-system, parse and store work, in a record: the source files
/// parsed, the `stat` calls, the store entries read and written, the source texts hashed, and
/// the whole-program steps of the front end: entries resolved, grant tables looked up, packages
/// checked and surfaces built, and the back end's: class layouts built, functions declared and
/// stub records copied, and placement's: reused pieces copied under another name and rows of
/// the name maps and call table written ([`nvs_diagnostics::work`]). Each is a count, never a
/// clock. Last, the class descriptors built, the compiles made again with none shared, the
/// kept files whose recorded reads the check compared, and the files whose expression facts
/// the check merged into the program's table.
fn file_work(files: &nvs_diagnostics::work::FileWork) -> [(String, Node); 18] {
    let count = |n: u64| Node::Scalar(Scalar::Uint(n));
    [
        ("parsed".to_string(), count(files.parsed)),
        ("stat".to_string(), count(files.stat)),
        ("store_reads".to_string(), count(files.store_reads)),
        ("store_writes".to_string(), count(files.store_writes)),
        ("hashed".to_string(), count(files.hashed)),
        ("entries".to_string(), count(files.entries)),
        ("grants".to_string(), count(files.grants)),
        ("packages".to_string(), count(files.packages)),
        ("surfaces".to_string(), count(files.surfaces)),
        ("layouts".to_string(), count(files.layouts)),
        ("declared".to_string(), count(files.declared)),
        ("cloned".to_string(), count(files.cloned)),
        ("copied".to_string(), count(files.copied)),
        ("rows".to_string(), count(files.rows)),
        ("described".to_string(), count(files.described)),
        ("retried".to_string(), count(files.retried)),
        ("compared".to_string(), count(files.compared)),
        ("merged".to_string(), count(files.merged)),
    ]
}

/// The record of one program a check swapped or found broken. A swap names
/// the entry file, its new program digest, and the work of the compile: files
/// checked and lowered, functions emitted, compiled and reused, bytes placed,
/// entries written. A failure names the entry file
/// and its first error's file, line and message, where it has a place.
fn program_record(found: &crate::script::Rechecked) -> Record {
    use crate::script::Rechecked;
    match found {
        Rechecked::Swapped {
            files,
            placed_files,
            entry,
            program,
            checked,
            lowered,
            emitted,
            compiled,
            reused,
            descriptors,
            placed,
            code,
            shared,
            written,
            probed,
            held,
            units,
            traces,
            traced,
            interner,
            settled,
            rebuilds,
            editing,
        } => {
            let count =
                |n: &usize| Node::Scalar(Scalar::Uint(u64::try_from(*n).unwrap_or(u64::MAX)));
            let mut record = Record::at(Level::Info);
            record.envelope.message = Some(Rendered::new("program reloaded"));
            record.envelope.fields = vec![
                ("entry".to_string(), text(&entry.display().to_string())),
                ("program".to_string(), text(&program.to_string())),
                ("checked".to_string(), count(checked)),
                // The back end's work: files lowered, functions emitted, and the bytes of code
                // mapped, which `rule:config/an-edit-reaches-the-next-request-without-a-restart`
                // holds to what the change reached.
                ("lowered".to_string(), count(lowered)),
                ("emitted".to_string(), count(emitted)),
                ("compiled".to_string(), count(compiled)),
                ("reused".to_string(), count(reused)),
                // The class descriptors the compile built, which a reload builds once.
                ("descriptors".to_string(), count(descriptors)),
                ("placed".to_string(), count(placed)),
                // The bytes of code the new version runs, and of those the bytes it shares with
                // the version before: `placed` and `shared` add up to `code`. Under
                // `[opcache] incremental` an unchanged file's code is shared.
                ("code".to_string(), count(code)),
                ("shared".to_string(), count(shared)),
                // The code mappings this process holds now, every program's: one per source
                // file of each version in use under `incremental`, so a count that grows with
                // edits is a leak. One relaxed load per record.
                ("mappings".to_string(), count(&crate::cache::mappings())),
                ("written".to_string(), count(written)),
                // The store entries the compile asked the disk about, and the source files whose
                // lowered IR the process still holds: both `0` on a reload with code kept.
                ("probed".to_string(), count(probed)),
                ("held".to_string(), count(held)),
                // The compiled units this process maps now, read as the record is written: a
                // compile a newer change stopped leaves none behind, and a test reads it here.
                // One relaxed load per record.
                (
                    "mapped".to_string(),
                    count(&nvs_codegen::mapped_jit_units()),
                ),
                // The unit table's and the trace index's entries, every path's: at most three
                // units and their traces per path, so a count that grows with edits is a leak.
                ("units".to_string(), count(units)),
                ("traces".to_string(), count(traces)),
                // The paths the new unit's trace names: its probes, the files it read or missed
                // and the directories it listed. The compare before the swap `stat`s each once,
                // so a round's `stat` is bounded by it.
                ("traced".to_string(), count(traced)),
                // The kept front end's type interner under `incremental`: its size, its size at
                // its first settle, and how many times it was dropped for reaching twice that.
                // A size that passes twice `settled` without a rebuild is a leak.
                ("interner".to_string(), count(interner)),
                ("settled".to_string(), count(settled)),
                ("rebuilds".to_string(), count(rebuilds)),
                // The files of that graph that keep their trivia and syntax index, which only
                // the editor reads: `0`, so the server keeps no part of a parse no reload reads.
                ("editing".to_string(), count(editing)),
                // The source files whose code the compile placed, beside `placed`'s bytes.
                ("placed_files".to_string(), count(placed_files)),
            ];
            // The compile's own file-system, parse and store work, the kinds the `compile:`
            // line of `--count` prints.
            record.envelope.fields.extend(file_work(files));
            record
        }
        Rechecked::Failed {
            entry,
            message,
            first,
        } => {
            let mut record = Record::at(Level::Error);
            record.envelope.message = Some(Rendered::new("program reload failed"));
            record.envelope.fields =
                vec![("entry".to_string(), text(&entry.display().to_string()))];
            match first.as_ref().filter(|at| !at.file.is_empty()) {
                Some(at) => record.envelope.fields.extend([
                    ("file".to_string(), text(&at.file)),
                    (
                        "line".to_string(),
                        Node::Scalar(Scalar::Uint(u64::try_from(at.line).unwrap_or(u64::MAX))),
                    ),
                    ("error".to_string(), text(&at.message)),
                ]),
                None => record.envelope.fields.push((
                    "error".to_string(),
                    text(
                        first
                            .as_ref()
                            .map_or(message.as_str(), |at| at.message.as_str()),
                    ),
                )),
            }
            record
        }
    }
}

/// One string as a record node, with `rule:tooling/terminal-output-is-a-sink`'s
/// substitution applied by [`Rendered`] and the value's own length beside it.
fn text(value: &str) -> Node {
    Node::Scalar(Scalar::Str {
        text: Rendered::new(value),
        bytes: value.len(),
    })
}

/// A list of directive names as a node — empty where the reload changed or
/// ignored nothing, which is the honest answer and not an absent field.
fn names<'a>(keys: impl Iterator<Item = &'a str>) -> Node {
    Node::Sequence(keys.map(text).collect())
}

/// A refusal as the text a reload returns and its log record carries.
///
/// Rendered rather than summarised, because a malformed `nvs.toml` is a
/// diagnostic with a span into a file and the operator reading the record is
/// the one who just edited that line. Colour is off: the text is a field in a
/// log record, not a write to a terminal.
fn rendered(refusal: &Diagnostic, sources: &SourceMap) -> String {
    REFUSED_AT.with(|slot| *slot.borrow_mut() = Some(crate::locate(refusal, sources)));
    let mut out = Vec::new();
    drop(
        Renderer::new()
            .with_color(false)
            .render(refusal, sources, &mut out),
    );
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The place of a refusal is read once, so the next reload on this thread never reports it.
    #[test]
    fn the_place_of_a_refusal_is_gone_once_it_is_read() {
        let refusal = Diagnostic::error(
            nvs_diagnostics::code::E_BAD_DIRECTIVE,
            "`[server] workers` is not a number",
        );
        rendered(&refusal, &SourceMap::new());
        let at = take_refused_at().expect("the refusal just rendered");
        assert_eq!(at.message, refusal.message);
        assert!(take_refused_at().is_none(), "the place is still there");
    }

    /// A stopped compile's record is at the `debug` level, so a server's default log level does
    /// not print it, and it names every count of its work.
    #[test]
    fn the_stopped_record_is_debug_and_counts_its_work() {
        let files = nvs_diagnostics::work::FileWork {
            parsed: 3,
            stat: 5,
            store_reads: 2,
            ..Default::default()
        };
        let record = stopped_record(std::path::Path::new("a.nvs"), "outdated", &files);
        assert_eq!(record.envelope.level, Level::Debug);
        let names: Vec<&str> = record
            .envelope
            .fields
            .iter()
            .map(|(name, _)| name.as_str())
            .collect();
        assert_eq!(
            names,
            [
                "entry",
                "why",
                "parsed",
                "stat",
                "store_reads",
                "store_writes",
                "hashed",
                "entries",
                "grants",
                "packages",
                "surfaces",
                "layouts",
                "declared",
                "cloned",
                "copied",
                "rows",
                "described",
                "retried",
                "compared",
                "merged"
            ]
        );
    }

    /// Every reload is written to `Core\Log` with its outcome: a reload that
    /// landed is one `Info` record naming the three answers its report carries,
    /// each in a field.
    #[test]
    fn a_reload_that_landed_is_one_info_record_naming_what_it_did() {
        let written = record(
            &Ok(Report {
                applied: vec!["server.workers".to_string()],
                ignored: vec!["server.listen"],
                invalidated: 12,
            }),
            &[],
        );
        assert_eq!(written.envelope.level, Level::Info);
        let named: Vec<&str> = written
            .envelope
            .fields
            .iter()
            .map(|(name, _)| name.as_str())
            .collect();
        assert_eq!(named, ["applied", "ignored", "invalidated"]);
        assert_eq!(
            written.envelope.fields[1].1,
            names(["server.listen"].into_iter()),
            "a `Boot` key left unapplied was counted instead of named"
        );
    }

    /// A refused reload says so at `Error` and carries the diagnostic in a
    /// field, so the message is the same greppable line as the one above.
    #[test]
    fn a_refused_reload_is_one_error_record_carrying_the_diagnostic_in_a_field() {
        let refusal = "E0601: the tree does not deserialize\n  --> nvs.toml:4:1";
        let written = record(&Err(refusal.to_string()), &[]);
        assert_eq!(written.envelope.level, Level::Error);
        assert_eq!(
            written.envelope.fields,
            vec![("refusal".to_string(), text(refusal))]
        );
    }

    /// A reload the configuration check started names the files whose stamps
    /// moved, before the three answers every reload's record carries.
    #[test]
    fn a_noticed_reload_names_the_files_that_changed() {
        let written = record(
            &Ok(Report {
                applied: vec!["limits.memory".to_string()],
                ignored: Vec::new(),
                invalidated: 0,
            }),
            &[PathBuf::from("/etc/nvs/nvs.toml")],
        );
        let named: Vec<&str> = written
            .envelope
            .fields
            .iter()
            .map(|(name, _)| name.as_str())
            .collect();
        assert_eq!(named, ["changed", "applied", "ignored", "invalidated"]);
    }

    /// A pending restart key is one `Warn` record with the key and both
    /// values, each in a field.
    #[test]
    fn a_pending_restart_key_is_one_warn_record_with_both_values() {
        let written = restart_pending(&Pending {
            key: "server.workers",
            running: "4".to_string(),
            written: "2".to_string(),
        });
        assert_eq!(written.envelope.level, Level::Warn);
        assert_eq!(
            written.envelope.fields,
            vec![
                ("key".to_string(), text("server.workers")),
                ("running".to_string(), text("4")),
                ("written".to_string(), text("2")),
            ]
        );
    }
}
