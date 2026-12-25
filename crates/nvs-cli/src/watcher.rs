//! A development server's file watcher
//! (`rule:config/an-edit-reaches-the-next-request-without-a-restart`): the system's events start
//! the check of the loaded programs at once, and the timed pass stays their fallback.
//!
//! [`Events`] wraps one `notify` watcher: ReadDirectoryChangesW on Windows, inotify on Linux and
//! FSEvents on macOS. It watches each directory that holds a file a loaded program read and each
//! directory a discovery query listed, never a whole tree, and [`Events::set`] replaces that set
//! after each check. Only `nvs serve` started in `development` mode makes one.
//!
//! **An event is a hint, never a fact.** Its kind is read for one thing alone: the event that only
//! repeats a rename is left out ([`repeats`]). A path counts when a loaded
//! program read or probed it, or when it is a new `.nvs` or `package.toml` in a listed directory,
//! and a rescan counts always. An event names the programs that read or listed its paths
//! ([`Woke::named`]), and a rescan names every program. The hit stops those programs' compiles
//! and wakes the check's thread, which looks at those programs ([`Hit`]). What changed is still
//! decided by the stamps and digests the check compares, so a lost or late event costs a delay,
//! never stale code.
//!
//! **A watch that cannot be set is one line.** The watcher that cannot start, a watch limit, and
//! every other error but a directory that does not exist log one warning naming the timed check,
//! once per process ([`fallback`]). The check then goes on at `revalidate_freq` alone. A directory
//! on a file system that sends no events ([`nvs_host::fs_events`]), such as NFS, SMB or WSL's
//! `/mnt/<drive>`, logs the same line and stays unwatched, and the other directories keep theirs.
//!
//! **What it spends:** one OS watch per watched directory, about a hundred bytes each, the thread
//! `notify` starts, and two maps of paths: the files the loaded programs read and the directories
//! they listed, each with the programs that did, four bytes per program, and each way their traces
//! spell it, one path in all but a program that names a file twice. An event carries those
//! spellings ([`Woke::paths`]), so the check `stat`s the event's paths alone before its compile.
//! All of it is O(the loaded programs' files), never O(edits) or O(requests).
//!
//! **Every long idle renews the watcher** ([`Events::renew`]). A hash table keeps its room after
//! a remove, and so does the table of watches `notify` keeps on its own thread. Both would stay
//! as large as the most directories ever watched at once, such as while a scheduled job's program
//! was loaded beside the others. `notify`'s thread also never collects its heap, so the pages it
//! freed stayed with the process. A new watcher, with every directory still wanted, has room for
//! those alone, and the old thread's heap is purged once it ends. Cost: one thread start and one
//! watch per directory, once per long idle. An event that arrives while the watcher changes is
//! lost, and the timed check finds the change.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use notify::event::{ModifyKind, RenameMode};
use notify::{EventKind, EventKindMask, RecursiveMode, Watcher as _};
use parking_lot::{Mutex, RwLock};

/// What an event that counts does: for a program's file, stops the compiles of the programs it
/// names and wakes the check's thread, and for a configuration file, wakes the configuration
/// check. Called on the thread `notify` starts.
pub(crate) type Hit = Box<dyn Fn(Woke) + Send + Sync>;

/// Which checks an event wakes. A rescan or an error of the watch wakes both, and names every
/// program.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Woke {
    /// The check of the loaded programs.
    pub(crate) programs: bool,
    /// The entry paths of the programs the event's paths count for, each once, as the compiler
    /// holds them. Empty while `programs` is set: every program.
    pub(crate) named: Vec<PathBuf>,
    /// The paths that counted, each once, as the loaded programs' traces spell them: each file
    /// read, and each listed directory a new source appeared in. The check of a named program
    /// `stat`s these alone before its compile.
    pub(crate) paths: Vec<PathBuf>,
    /// The configuration check (`crate::reload::check`).
    pub(crate) config: bool,
}

impl Woke {
    /// Both checks, of every program.
    fn both() -> Self {
        Self {
            programs: true,
            named: Vec::new(),
            paths: Vec::new(),
            config: true,
        }
    }

    /// Adds the program whose entry is `entry`.
    fn name(&mut self, entry: &Path) {
        self.programs = true;
        if !self.named.iter().any(|named| named == entry) {
            self.named.push(entry.to_path_buf());
        }
    }

    /// Adds the spellings of a path that counted.
    fn saw(&mut self, spelled: &[PathBuf]) {
        for path in spelled {
            if !self.paths.contains(path) {
                self.paths.push(path.clone());
            }
        }
    }
}

/// One path an event counts for: the programs that read or listed it, as indexes into
/// [`Filter::programs`], and each way their traces spell it.
#[derive(Debug, Default)]
struct Counted {
    programs: Vec<u32>,
    spelled: Vec<PathBuf>,
}

/// The paths an event counts for, compared as [`key`] spells them, each with the programs it
/// counts for.
#[derive(Debug, Default)]
struct Filter {
    /// Every loaded program's entry path, as the compiler holds it.
    programs: Vec<PathBuf>,
    /// Every file a loaded program read or probed.
    files: HashMap<PathBuf, Counted>,
    /// Every directory a loaded program listed.
    listed: HashMap<PathBuf, Counted>,
    /// Every configuration file the server read or probed.
    config: HashSet<PathBuf>,
}

impl Filter {
    /// Adds the checks an event at `path` wakes to `woke`.
    fn wakes(&self, path: &Path, woke: &mut Woke) {
        let keyed = key(path);
        if self.config.contains(&keyed) {
            woke.config = true;
        }
        let Some(counted) = self.counts(path, &keyed) else {
            return;
        };
        for &at in &counted.programs {
            if let Some(entry) = self.programs.get(at as usize) {
                woke.name(entry);
            }
        }
        woke.saw(&counted.spelled);
    }

    /// What an event at `path`, spelled `keyed`, counts for: the file, where a program read it,
    /// and for a new `.nvs` or `package.toml`, its directory, where a program listed it.
    fn counts(&self, path: &Path, keyed: &Path) -> Option<&Counted> {
        if let Some(counted) = self.files.get(keyed) {
            return Some(counted);
        }
        let named = path.file_name().and_then(|name| name.to_str());
        let source = named.is_some_and(|name| {
            name.eq_ignore_ascii_case("package.toml")
                || Path::new(name)
                    .extension()
                    .is_some_and(|extension| extension.eq_ignore_ascii_case("nvs"))
        });
        if !source {
            return None;
        }
        path.parent()
            .and_then(|dir| self.listed.get(&key_of_dir(dir)))
    }
}

/// `paths`, each a path and the index of a program that read or listed it, as a map from each
/// path's key, made by `keyed`, to its programs and spellings. Each distinct path is keyed once.
fn by_key(paths: &[(PathBuf, u32)], keyed: impl Fn(&Path) -> PathBuf) -> HashMap<PathBuf, Counted> {
    let mut map: HashMap<PathBuf, Counted> = HashMap::new();
    let mut last: Option<(&Path, PathBuf)> = None;
    for (path, program) in paths {
        let key = match &last {
            Some((was, key)) if *was == path.as_path() => key.clone(),
            _ => keyed(path),
        };
        let counted = map.entry(key.clone()).or_default();
        if !counted.programs.contains(program) {
            counted.programs.push(*program);
        }
        if !counted.spelled.contains(path) {
            counted.spelled.push(path.clone());
        }
        last = Some((path, key));
    }
    map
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
    /// directories with sets that have room for those alone. The long idle calls it, so no
    /// table keeps the room of the most directories watched at once, and the old thread's
    /// heap is freed. A watcher or a watch that cannot start ends every watch and is
    /// [`fallback`]'s line.
    ///
    /// Every long idle renews, not only one after a peak. `notify`'s thread allocates for each
    /// event and each new watch, and never collects its heap, so on Linux mimalloc kept that
    /// heap's waiting purges, and `bun nv serve-mem --linux --copies 16 --bursts 10 --rest`
    /// rose about 0.2 MB per burst at one live heap. A thread that ends abandons its heap, and
    /// the forced collects after the renewal (`nvs_host::quiet::collect_everywhere`) purge it:
    /// the same run read a trend of 0.26 MB, from 2.4 MB.
    pub(crate) fn renew(&self, freq: Duration) {
        let mut held = self.watching.lock();
        if held.is_none() {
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
                hit(Woke::both());
                return;
            };
            let woke = if event.need_rescan() {
                Woke::both()
            } else if repeats(event.kind) {
                return;
            } else {
                let filter = reading.read();
                let mut woke = Woke::default();
                for path in event.paths.iter().filter(|path| !ignored_on_purpose(path)) {
                    filter.wakes(path, &mut woke);
                }
                woke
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
    ///
    /// `files` and `listed` pair each path with the index in `programs` of a program that read
    /// or listed it, sorted by path, so an event names the programs it counts for.
    pub(crate) fn set(
        &self,
        programs: Vec<PathBuf>,
        files: &[(PathBuf, u32)],
        listed: &[(PathBuf, u32)],
        config: &[PathBuf],
        freq: Duration,
    ) {
        let files = by_key(files, key);
        let listed = by_key(listed, key_of_dir);
        let config: HashSet<PathBuf> = config.iter().map(|path| key(path)).collect();
        let mut wanted: HashSet<PathBuf> = files
            .keys()
            .chain(&config)
            .filter_map(|file| file.parent().map(Path::to_path_buf))
            .collect();
        wanted.extend(listed.keys().cloned());
        let mut held = self.watching.lock();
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
        *self.filter.write() = Filter {
            programs,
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

/// Whether the events for `path` are dropped on purpose: its file name is the value of
/// `NVS_TEST_WATCH_IGNORES`, set in a debug build. A test makes a write the watcher misses with it,
/// so a check must find that write by its own `stat`. A release binary has no such hook.
fn ignored_on_purpose(path: &Path) -> bool {
    #[cfg(debug_assertions)]
    {
        static IGNORED: std::sync::OnceLock<Option<std::ffi::OsString>> =
            std::sync::OnceLock::new();
        IGNORED
            .get_or_init(|| std::env::var_os("NVS_TEST_WATCH_IGNORES"))
            .as_deref()
            .is_some_and(|name| path.file_name() == Some(name))
    }
    #[cfg(not(debug_assertions))]
    {
        let _ = path;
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

/// Whether an event of `kind` names only paths that events before it named. `notify` reports a
/// rename on Linux as one event for the old path, one for the new path and then one for both.
/// Most editors save with a rename, so without this the third event stops the compile the second
/// one started, and the check looks at every file of the program again. No other platform's
/// watcher sends it.
fn repeats(kind: EventKind) -> bool {
    kind == EventKind::Modify(ModifyKind::Name(RenameMode::Both))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A save that renames a file into place is one hit, so nothing stops the compile it starts.
    #[test]
    fn a_rename_into_place_hits_once() {
        let dir = nvs_repo::scratch("watcher-rename");
        let (file, temp) = (dir.join("read.nvs"), dir.join(".read.nvs.tmp"));
        let last = dir.join("last.nvs");
        std::fs::write(&file, "one").expect("the file is written");
        std::fs::write(&temp, "two").expect("the temporary file is written");
        let filter = Filter {
            programs: vec![file.clone()],
            files: by_key(&[(file.clone(), 0), (last.clone(), 0)], key),
            ..Filter::default()
        };
        let (sent, hits) = crossbeam_channel::unbounded();
        let hit: Hit = Box::new(move |woke| drop(sent.send(woke.paths)));
        let mut watcher = Events::watcher(&Arc::new(RwLock::new(filter)), &Arc::new(hit))
            .expect("the watcher starts");
        watcher
            .watch(&dir, RecursiveMode::NonRecursive)
            .expect("the directory is watched");
        std::fs::rename(&temp, &file).expect("the file is replaced");
        // The events of one directory come in order, so every event of the rename is before this
        // file's first one.
        std::fs::write(&last, "end").expect("the last file is written");
        let mut renamed = 0;
        loop {
            let paths = hits
                .recv_timeout(Duration::from_secs(60))
                .expect("the last file's event arrives");
            if paths.contains(&last) {
                break;
            }
            renamed += usize::from(paths.contains(&file));
        }
        // Another platform may name a file more than once for one rename, or a write from before
        // the watch.
        if cfg!(target_os = "linux") {
            assert_eq!(renamed, 1, "one hit for one rename");
        }
    }

    #[test]
    fn an_event_counts_for_a_read_file_and_a_new_source_in_a_listed_directory() {
        let dir = nvs_repo::scratch("watcher-filter");
        let reader = dir.join("reader.nvs");
        let lister = dir.join("lister.nvs");
        let filter = Filter {
            programs: vec![reader.clone(), lister.clone()],
            files: by_key(&[(dir.join("read.nvs"), 0)], key),
            listed: by_key(&[(dir.to_path_buf(), 1)], key_of_dir),
            config: [key(&dir.join("nvs.toml"))].into_iter().collect(),
        };
        let woken = |name: &Path| {
            let mut woke = Woke::default();
            filter.wakes(name, &mut woke);
            woke
        };
        let read = woken(&dir.join("read.nvs"));
        assert_eq!(read.named, [reader]);
        assert_eq!(
            read.paths,
            [dir.join("read.nvs")],
            "the trace's spelling of the file"
        );
        let new = woken(&dir.join("new.nvs"));
        assert_eq!(new.named, std::slice::from_ref(&lister));
        assert_eq!(new.paths, [dir.to_path_buf()], "the listed directory");
        assert_eq!(woken(&dir.join("package.toml")).named, [lister]);
        assert_eq!(woken(&dir.join(".new.nvs.tmp")), Woke::default());
        assert_eq!(woken(&dir.join("other").join("x.nvs")), Woke::default());
        let config = Woke {
            config: true,
            ..Woke::default()
        };
        assert_eq!(woken(&dir.join("nvs.toml")), config);
        assert_eq!(woken(&dir.join("other.toml")), Woke::default());
    }
}
