//! A development server's file watcher
//! (`rule:config/an-edit-reaches-the-next-request-without-a-restart`): the system's events start
//! the check of the loaded programs at once, and the timed pass stays their fallback.
//!
//! [`Events`] wraps one `notify` watcher: ReadDirectoryChangesW on Windows, inotify on Linux and
//! FSEvents on macOS. It watches each directory that holds a file a loaded program read and each
//! directory a discovery query listed, never a whole tree, and [`Events::set`] replaces that set
//! after each check. Only `nvs serve` started in `development` mode makes one.
//!
//! **An event is a hint, never a fact.** Its kind is never read. A path counts when a loaded
//! program read or probed it, or when it is a new `.nvs` or `package.toml` in a listed directory,
//! and a rescan counts always. A path that counts raises the compiler's `wanted` generation and
//! wakes the check's thread ([`Hit`]). What changed is still decided by the stamps and digests the
//! check compares, so a lost or late event costs a delay, never stale code.
//!
//! **A watch that cannot be set is one line.** The watcher that cannot start, a watch limit, and
//! every other error but a directory that does not exist log one warning naming the timed check,
//! once per process ([`fallback`]). The check then goes on at `revalidate_freq` alone. A directory
//! on a file system that sends no events ([`nvs_host::fs_events`]), such as NFS, SMB or WSL's
//! `/mnt/<drive>`, logs the same line and stays unwatched, and the other directories keep theirs.
//!
//! **What it spends:** one OS watch per watched directory, about a hundred bytes each, the thread
//! `notify` starts, and two sets of paths: the files the loaded programs read and the directories
//! they listed. All of it is O(the loaded programs' files), never O(edits) or O(requests).
//!
//! **The long idle renews a watcher that once watched more directories than it watches now**
//! ([`Events::renew`]). A hash table keeps its room after a
//! remove, and so does the table of watches `notify` keeps on its own thread. Both would stay as
//! large as the most directories ever watched at once, such as while a scheduled job's program
//! was loaded beside the others. So the resting heap would depend on what ran. A new watcher,
//! with every directory still wanted, has room for those alone. Cost: one thread start and one
//! watch per directory, at most once per long idle. An event that arrives while the watcher changes is
//! lost, and the timed check finds the change.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError, RwLock};
use std::time::Duration;

use notify::{EventKindMask, RecursiveMode, Watcher as _};

/// What an event that counts does: for a program's file, raises `wanted` and wakes the check's
/// thread, and for a configuration file, wakes the configuration check. Called on the thread
/// `notify` starts.
pub(crate) type Hit = Box<dyn Fn(Woke) + Send + Sync>;

/// Which checks an event wakes. A rescan or an error of the watch wakes both.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Woke {
    /// The check of the loaded programs.
    pub(crate) programs: bool,
    /// The configuration check (`crate::reload::check`).
    pub(crate) config: bool,
}

impl Woke {
    /// Both checks.
    const BOTH: Self = Self {
        programs: true,
        config: true,
    };
}

/// The paths an event counts for, compared as [`key`] spells them.
#[derive(Debug, Default)]
struct Filter {
    /// Every file a loaded program read or probed.
    files: HashSet<PathBuf>,
    /// Every directory a loaded program listed.
    listed: HashSet<PathBuf>,
    /// Every configuration file the server read or probed.
    config: HashSet<PathBuf>,
}

impl Filter {
    /// The checks an event at `path` wakes.
    fn wakes(&self, path: &Path) -> Woke {
        Woke {
            programs: self.counts(path),
            config: self.config.contains(&key(path)),
        }
    }

    /// Whether an event at `path` counts: a file a program read, or a new `.nvs` or
    /// `package.toml` in a listed directory.
    fn counts(&self, path: &Path) -> bool {
        if self.files.contains(&key(path)) {
            return true;
        }
        let named = path.file_name().and_then(|name| name.to_str());
        let source = named.is_some_and(|name| {
            name.eq_ignore_ascii_case("package.toml")
                || Path::new(name)
                    .extension()
                    .is_some_and(|extension| extension.eq_ignore_ascii_case("nvs"))
        });
        source
            && path
                .parent()
                .is_some_and(|dir| self.listed.contains(&key_of_dir(dir)))
    }
}

/// Calls `nvs_runtime::budget::shut_pooled_blocks` when it is dropped, so the watcher's thread
/// does it after each event, on every way out of the handler.
struct ShutAfter;

impl Drop for ShutAfter {
    fn drop(&mut self) {
        nvs_runtime::budget::shut_pooled_blocks();
    }
}

/// The watcher and the directories it watches now.
struct Watching {
    watcher: notify::RecommendedWatcher,
    dirs: HashSet<PathBuf>,
    /// The wanted directories on a file system that sends no events, which the timed check
    /// covers. Kept so that each is tested once while it stays wanted.
    unwatched: HashSet<PathBuf>,
    /// The most directories this watcher watched at once, which its tables have room for.
    peak: usize,
}

/// One development server's file watcher. Dropping it ends every watch.
pub(crate) struct Events {
    filter: Arc<RwLock<Filter>>,
    watching: Mutex<Option<Watching>>,
    /// What an event that counts does, kept for the watcher [`Self::renew`] starts.
    hit: Arc<Hit>,
}

impl std::fmt::Debug for Events {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Events").finish_non_exhaustive()
    }
}

impl Events {
    /// Starts the watcher, which calls `hit` for each event that counts. With no watch set yet,
    /// nothing counts. A watcher that cannot start is [`fallback`]'s line, and gives `None`.
    pub(crate) fn start(hit: Hit, freq: Duration) -> Option<Self> {
        if failing_on_purpose() {
            fallback("the test hook makes every watch fail", freq);
            return None;
        }
        let filter: Arc<RwLock<Filter>> = Arc::default();
        let hit = Arc::new(hit);
        match Self::watcher(&filter, &hit) {
            Ok(watcher) => Some(Self {
                filter,
                watching: Mutex::new(Some(Watching {
                    watcher,
                    dirs: HashSet::new(),
                    unwatched: HashSet::new(),
                    peak: 0,
                })),
                hit,
            }),
            Err(error) => {
                fallback(&error.to_string(), freq);
                None
            }
        }
    }

    /// Replaces the watcher with a new one that watches the same directories, and the sets of
    /// directories with sets that have room for those alone, when it once watched more than it
    /// watches now. The long idle calls it, so neither keeps the room of the most directories
    /// watched at once. A watcher or a watch that cannot start ends every watch and is
    /// [`fallback`]'s line.
    ///
    /// A watcher at its peak is kept. Its thread shuts its block cache at its first event, and a
    /// thread that ends with no event leaves the blocks it cached, so a renewal is made only
    /// where it frees room.
    pub(crate) fn renew(&self, freq: Duration) {
        let mut held = self.watching.lock().unwrap_or_else(PoisonError::into_inner);
        if held
            .as_ref()
            .is_none_or(|watching| watching.peak <= watching.dirs.len() + watching.unwatched.len())
        {
            return;
        }
        let Some(old) = held.take() else {
            return;
        };
        let dirs: Vec<PathBuf> = old.dirs.iter().cloned().collect();
        let unwatched: HashSet<PathBuf> = old.unwatched.iter().cloned().collect();
        // The old watcher's thread ends before the new one starts.
        drop(old);
        let watcher = match Self::watcher(&self.filter, &self.hit) {
            Ok(watcher) => watcher,
            Err(error) => {
                fallback(&error.to_string(), freq);
                return;
            }
        };
        let mut fresh = Watching {
            watcher,
            dirs: HashSet::with_capacity(dirs.len()),
            peak: dirs.len() + unwatched.len(),
            unwatched,
        };
        for dir in dirs {
            match fresh.watcher.watch(&dir, RecursiveMode::NonRecursive) {
                Ok(()) => {
                    fresh.dirs.insert(dir);
                }
                // The directory went away since it was watched: the timed pass sees it return.
                Err(error) if matches!(error.kind, notify::ErrorKind::PathNotFound) => {}
                Err(error) if is_missing(&error) => {}
                Err(error) => {
                    fallback(&format!("`{}`: {error}", dir.display()), freq);
                    return;
                }
            }
        }
        *held = Some(fresh);
    }

    /// A `notify` watcher that calls `hit` for each event that counts by `filter`.
    fn watcher(
        filter: &Arc<RwLock<Filter>>,
        hit: &Arc<Hit>,
    ) -> notify::Result<notify::RecommendedWatcher> {
        let reading = Arc::clone(filter);
        let hit = Arc::clone(hit);
        let handler = move |event: notify::Result<notify::Event>| {
            // The watcher's own thread is never told the server went quiet, so it keeps no
            // cached block and gives its freed pages back after each event.
            let _shut = ShutAfter;
            let Ok(event) = event else {
                // An error of the watch itself: the events after it may be lost, so every
                // program is checked, which a rescan does too.
                hit(Woke::BOTH);
                return;
            };
            let woke = if event.need_rescan() {
                Woke::BOTH
            } else {
                let filter = reading.read().unwrap_or_else(PoisonError::into_inner);
                event.paths.iter().fold(Woke::default(), |woke, path| {
                    let this = filter.wakes(path);
                    Woke {
                        programs: woke.programs || this.programs,
                        config: woke.config || this.config,
                    }
                })
            };
            if woke != Woke::default() {
                hit(woke);
            }
        };
        let config = notify::Config::default()
            .with_event_kinds(EventKindMask::CORE | EventKindMask::ACCESS_CLOSE)
            .with_fsevent_latency(Duration::ZERO);
        notify::RecommendedWatcher::new(handler, config)
    }

    /// Replaces the watch set with the directories of `files` and of `config`, and with `listed`,
    /// and the filter with all three. A directory already watched keeps its watch. A watch that
    /// fails for any reason but a missing directory ends every watch and is [`fallback`]'s line.
    pub(crate) fn set(
        &self,
        files: &[PathBuf],
        listed: &[PathBuf],
        config: &[PathBuf],
        freq: Duration,
    ) {
        let files: HashSet<PathBuf> = files.iter().map(|path| key(path)).collect();
        let listed: HashSet<PathBuf> = listed.iter().map(|dir| key_of_dir(dir)).collect();
        let config: HashSet<PathBuf> = config.iter().map(|path| key(path)).collect();
        let mut wanted: HashSet<PathBuf> = files
            .iter()
            .chain(&config)
            .filter_map(|file| file.parent().map(Path::to_path_buf))
            .collect();
        wanted.extend(listed.iter().cloned());
        let mut held = self.watching.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(watching) = held.as_mut() else {
            return;
        };
        let gone: Vec<PathBuf> = watching.dirs.difference(&wanted).cloned().collect();
        for dir in gone {
            let _ = watching.watcher.unwatch(&dir);
            watching.dirs.remove(&dir);
        }
        watching.unwatched.retain(|dir| wanted.contains(dir));
        let new: Vec<PathBuf> = wanted
            .difference(&watching.dirs)
            .filter(|dir| !watching.unwatched.contains(*dir))
            .cloned()
            .collect();
        for dir in new {
            if let Some(kind) = nvs_host::fs_events::without_events(&dir) {
                fallback(
                    &format!(
                        "`{}` is on {kind}, which sends no change events",
                        dir.display()
                    ),
                    freq,
                );
                watching.unwatched.insert(dir);
                continue;
            }
            match watching.watcher.watch(&dir, RecursiveMode::NonRecursive) {
                Ok(()) => {
                    watching.dirs.insert(dir);
                }
                // A probed directory that does not exist yet: its parent's listing or the
                // timed pass sees it appear.
                Err(error) if matches!(error.kind, notify::ErrorKind::PathNotFound) => {}
                Err(error) if is_missing(&error) => {}
                Err(error) => {
                    fallback(&format!("`{}`: {error}", dir.display()), freq);
                    *held = None;
                    return;
                }
            }
        }
        watching.peak = watching
            .peak
            .max(watching.dirs.len() + watching.unwatched.len());
        *self.filter.write().unwrap_or_else(PoisonError::into_inner) = Filter {
            files,
            listed,
            config,
        };
    }
}

/// Whether `error` is an I/O error for a path that does not exist.
fn is_missing(error: &notify::Error) -> bool {
    matches!(&error.kind, notify::ErrorKind::Io(io) if io.kind() == std::io::ErrorKind::NotFound)
}

/// Whether every watch fails on purpose: `NVS_TEST_WATCH_FAILS` set in a debug build. A release
/// binary has no such hook.
fn failing_on_purpose() -> bool {
    #[cfg(debug_assertions)]
    {
        std::env::var_os("NVS_TEST_WATCH_FAILS").is_some()
    }
    #[cfg(not(debug_assertions))]
    {
        false
    }
}

/// Logs, once per process, that saved files are found by the timed check alone, and why.
fn fallback(cause: &str, freq: Duration) {
    static SAID: AtomicBool = AtomicBool::new(false);
    if SAID.swap(true, Ordering::Relaxed) {
        return;
    }
    crate::server_log::say(
        nvs_runtime::spool::LogSource::Start,
        &format!(
            "warning: the file watch could not be set ({cause}), so changed files are found \
             every `revalidate_freq` ({})",
            humantime_like(freq)
        ),
    );
}

/// `freq` as a person writes it in `nvs.toml`: `2s`, `500ms` or `1h`.
fn humantime_like(freq: Duration) -> String {
    let millis = freq.as_millis();
    if millis.is_multiple_of(3_600_000) && millis > 0 {
        format!("{}h", millis / 3_600_000)
    } else if millis.is_multiple_of(60_000) && millis > 0 {
        format!("{}m", millis / 60_000)
    } else if millis.is_multiple_of(1_000) {
        format!("{}s", millis / 1_000)
    } else {
        format!("{millis}ms")
    }
}

/// `path` as the watcher reports it: its directory resolved ([`key_of_dir`]) and its name joined
/// to it, in lower case where the file system ignores case.
fn key(path: &Path) -> PathBuf {
    match (path.parent(), path.file_name()) {
        (Some(dir), Some(name)) => key_of_dir(dir).join(folded(Path::new(name))),
        _ => folded(&absolute(path)),
    }
}

/// `dir` resolved through every link, as the watcher reports the paths under it, or made
/// absolute where it does not exist. In lower case where the file system ignores case.
fn key_of_dir(dir: &Path) -> PathBuf {
    let dir = if dir.as_os_str().is_empty() {
        Path::new(".")
    } else {
        dir
    };
    folded(&std::fs::canonicalize(dir).unwrap_or_else(|_| absolute(dir)))
}

/// `path` made absolute against the working directory, or as it is where that fails.
fn absolute(path: &Path) -> PathBuf {
    std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf())
}

/// `path` in lower case on Windows and macOS, whose file systems ignore case by default, and as
/// it is elsewhere.
fn folded(path: &Path) -> PathBuf {
    if cfg!(any(windows, target_os = "macos")) {
        PathBuf::from(path.to_string_lossy().to_lowercase())
    } else {
        path.to_path_buf()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_event_counts_for_a_read_file_and_a_new_source_in_a_listed_directory() {
        let dir = nvs_repo::scratch("watcher-filter");
        let filter = Filter {
            files: [key(&dir.join("read.nvs"))].into_iter().collect(),
            listed: [key_of_dir(&dir)].into_iter().collect(),
            config: [key(&dir.join("nvs.toml"))].into_iter().collect(),
        };
        assert!(filter.counts(&dir.join("read.nvs")));
        assert!(filter.counts(&dir.join("new.nvs")));
        assert!(filter.counts(&dir.join("package.toml")));
        assert!(!filter.counts(&dir.join(".new.nvs.tmp")));
        assert!(!filter.counts(&dir.join("other").join("x.nvs")));
        let config = Woke {
            programs: false,
            config: true,
        };
        assert_eq!(filter.wakes(&dir.join("nvs.toml")), config);
        assert_eq!(filter.wakes(&dir.join("other.toml")), Woke::default());
    }
}
