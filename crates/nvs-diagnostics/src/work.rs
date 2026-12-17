//! How much file-system, parse, store and index work this thread did, counted and never timed.
//!
//! Twenty-five kinds, each counted in the one function that does that work:
//!
//! | kind | counted in | one count is |
//! |---|---|---|
//! | `resolved` | [`crate::canonical_key`], `nvs_hir::requires::canonicalize`, `nvs_config`'s `Disk::trust` and `Disk::canonical` | one path made canonical, a `canonicalize` syscall |
//! | `read` | [`crate::SourceMap::load`] | one source file read from disk |
//! | `listed` | `nvs_hir::autoload`'s listing, `nvs_hir::lenders::sources`, `nvs_config`'s `Disk::list` | one directory listed |
//! | `settings` | `nvs_config`'s `Disk::read_config` | one configuration file read to be parsed |
//! | `programs` | `nvs_hir::lenders::Lender::walk` | one program's graph walked to learn whether it lends its `autoload` map |
//! | `loaded` | `nvs_hir::requires`'s walk | one file brought into an analysis, from disk, a buffer or a kept parse |
//! | `visited` | `nvs_lsp`'s `SymbolIndex::entries` | one file's entry of the language server's index, read by a scan of the whole index |
//! | `parsed` | `nvs_syntax`'s whole-file parse | one source file parsed |
//! | `stat` | [`stat`], called where a compile or a watcher reads a file's metadata | one `metadata` or `symlink_metadata` call |
//! | `store_reads` | `nvs_cli`'s `Cache::load` | one entry read from the artifact store |
//! | `store_writes` | `nvs_cli`'s `Cache::store` and `Cache::replace` | one entry written to the artifact store |
//! | `hashed` | [`crate::SourceFile::text_hash`]'s first call, `nvs_lsp`'s `ParseCache::keep_text` | one source file's text hashed |
//! | `entries` | `nvs_cli`'s `resolve_entry` | one entry's `require` and `autoload` graph resolved |
//! | `grants` | `nvs_config`'s `Grants::read` | one `package.toml` grant table looked up |
//! | `packages` | `nvs_types::package::check` | one program's packages checked |
//! | `surfaces` | `nvs_lsp`'s graph, where it builds `Surfaces` | one file's rows taken into an analysis's surfaces |
//! | `layouts` | `nvs_types::layout`'s walk of one class, `nvs_codegen`'s `Classes::define` where no kept layout fits | one class's layout built |
//! | `declared` | `nvs_codegen`'s declaration of a function to the code generator | one function declared |
//! | `cloned` | `nvs_ir::lower::reuse`, where a reused file's lowered part is copied | one reused file's part copied |
//! | `copied` | `nvs_cli`'s `compile_and_store`, where a reused function's code is taken under a name it was not kept under | one function's piece copied |
//! | `rows` | `nvs_cli`'s `place_files` and `calls_table` | one line, address or call-table row written |
//! | `described` | `nvs_codegen`'s `Classes::define`, where a class's descriptor is not shared with the last unit | one class descriptor built |
//! | `retried` | `nvs_cli`'s `compile_and_store`, where a shared class reached a file placed anew | one compile made again with no class shared |
//! | `compared` | `nvs_lsp`'s graph, where a check compares a kept file's recorded reads with its surfaces | one file's reads compared |
//! | `merged` | `nvs_types`'s `check_files`, where a file's expression facts are moved or copied into the program's table | one file's facts merged |
//!
//! One more kind is counted only in a debug build's process totals ([`totals`]): `walked`, in
//! `nvs_types`'s check, one file's bodies type-checked. `parsed` is counted there too.
//!
//! `nvs check --count`, `nvs run --count` and `nvs test --count` print them after the compile
//! counts, and the language server's index sums them per entry (`rule:testing/bench-counters`). The
//! language server also logs them for each message when its client asks (`nvs_lsp`'s
//! `Settings::count_work`), and `crates/nvs-lsp/tests/walk.rs` compares them at two project sizes.
//! `loaded` and `visited` say whether a request reads in proportion to the project: a request whose
//! `loaded` or `visited` grows with the tree reads the tree. A count is the same on every machine,
//! so a test can bound it per file. They are a feature of `--count`, not a test hook.
//!
//! **The counters are thread-local.** Tests in one binary run on several threads at once, and each
//! reads a delta around the work it runs on its own thread, so one test never sees another's work.
//! A command that runs its work on other threads sums what each thread reports: the thread returns
//! its delta with its result, and the caller adds it with [`add`]. A read inside a bundled
//! executable is answered from the payload and is not counted, because it touches no disk.
//!
//! Cost: one thread-local add per counted call, and twenty-five words per thread. Eight kinds sit beside
//! a syscall that costs about a thousand times more. `parsed` sits beside a file's parse, `loaded`
//! beside a file's parse or its copy out of a cache, `visited` beside the read of one index
//! entry that the scan already pays, and `hashed` beside a BLAKE3 pass over a file's text. The
//! four after it sit beside a step over the whole program, once per compile. The three after
//! them sit beside a class's walk, a declaration and a copy of a stub record. `copied` sits
//! beside a copy of a function's name and two shared slices, and `rows` beside a map insert or
//! a symbol's resolve. `described` sits beside a class descriptor's build, `retried`
//! beside a second code generation of the whole program, `compared` beside the hashes of
//! every read one file recorded, and `merged` beside a rehash of every span one file's facts
//! name.

use std::cell::Cell;
use std::path::Path;

/// One kind of counted work.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A path made canonical.
    Resolved,
    /// A source file read.
    Read,
    /// A directory listed.
    Listed,
    /// A configuration file read to be parsed.
    Settings,
    /// A program's graph walked to find whether it lends its `autoload` map.
    Programs,
    /// A file brought into an analysis.
    Loaded,
    /// An index entry read by a scan of the whole index.
    Visited,
    /// A source file parsed.
    Parsed,
    /// A source file's bodies walked by the type check. Counted in the process's totals alone.
    Walked,
    /// One `metadata` or `symlink_metadata` call.
    Stat,
    /// One entry read from the artifact store.
    StoreRead,
    /// One entry written to the artifact store.
    StoreWrite,
    /// One source file's text hashed.
    Hashed,
    /// One entry's `require` and `autoload` graph resolved.
    Entries,
    /// One `package.toml` grant table looked up.
    Grants,
    /// One program's packages checked.
    Packages,
    /// One file's rows taken into an analysis's surfaces.
    Surfaces,
    /// One class's layout built.
    Layouts,
    /// One function declared to the code generator.
    Declared,
    /// One reused function's stub record copied, because a link changed it while a kept part
    /// or another program shared it.
    Cloned,
    /// One reused function's machine code copied under another name.
    Copied,
    /// One row of placement's name maps or of a version's call table written.
    Rows,
    /// One class descriptor built, not shared with the last unit.
    Described,
    /// One compile made again with no class descriptor shared.
    Retried,
    /// One kept file's recorded reads compared with a check's surfaces.
    Compared,
    /// One file's expression facts moved or copied into a check's program table.
    Merged,
}

/// The twenty-five counts, as one thread's running totals or as the delta between two of them.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct FileWork {
    /// Paths made canonical.
    pub resolved: u64,
    /// Source files read.
    pub read: u64,
    /// Directories listed.
    pub listed: u64,
    /// Configuration files read to be parsed.
    pub settings: u64,
    /// Programs walked to find a lender.
    pub programs: u64,
    /// Files brought into an analysis.
    pub loaded: u64,
    /// Index entries read by a scan of the whole index.
    pub visited: u64,
    /// Source files parsed.
    pub parsed: u64,
    /// `metadata` and `symlink_metadata` calls.
    pub stat: u64,
    /// Entries read from the artifact store.
    pub store_reads: u64,
    /// Entries written to the artifact store.
    pub store_writes: u64,
    /// Source files' texts hashed.
    pub hashed: u64,
    /// Entries resolved.
    pub entries: u64,
    /// Grant tables looked up.
    pub grants: u64,
    /// Programs' packages checked.
    pub packages: u64,
    /// Files whose rows were taken into an analysis's surfaces.
    pub surfaces: u64,
    /// Class layouts built.
    pub layouts: u64,
    /// Functions declared to the code generator.
    pub declared: u64,
    /// Reused files' lowered parts copied.
    pub cloned: u64,
    /// Reused functions' machine code copied under another name.
    pub copied: u64,
    /// Rows of placement's name maps and of a version's call table written.
    pub rows: u64,
    /// Class descriptors built, not shared with the last unit.
    pub described: u64,
    /// Compiles made again with no class descriptor shared.
    pub retried: u64,
    /// Kept files' recorded reads compared with a check's surfaces.
    pub compared: u64,
    /// Files whose expression facts were moved or copied into a check's program table.
    pub merged: u64,
}

impl FileWork {
    /// No work at all, for a `const` context, where `Default` cannot be called.
    pub const ZERO: Self = Self {
        resolved: 0,
        read: 0,
        listed: 0,
        settings: 0,
        programs: 0,
        loaded: 0,
        visited: 0,
        parsed: 0,
        stat: 0,
        store_reads: 0,
        store_writes: 0,
        hashed: 0,
        entries: 0,
        grants: 0,
        packages: 0,
        surfaces: 0,
        layouts: 0,
        declared: 0,
        cloned: 0,
        copied: 0,
        rows: 0,
        described: 0,
        retried: 0,
        compared: 0,
        merged: 0,
    };

    /// The counts spelled as [`Display`](std::fmt::Display) spells them, without `parsed=`, for a
    /// line that prints a `parsed=` of its own: the language server's lines print the files its
    /// analyses parsed first.
    #[must_use]
    pub fn without_parsed(&self) -> String {
        format!(
            "resolved={} read={} listed={} settings={} programs={} loaded={} visited={} stat={} \
             store_reads={} store_writes={} hashed={} entries={} grants={} packages={} surfaces={} \
             layouts={} declared={} cloned={} copied={} rows={} described={} retried={} \
             compared={} merged={}",
            self.resolved,
            self.read,
            self.listed,
            self.settings,
            self.programs,
            self.loaded,
            self.visited,
            self.stat,
            self.store_reads,
            self.store_writes,
            self.hashed,
            self.entries,
            self.grants,
            self.packages,
            self.surfaces,
            self.layouts,
            self.declared,
            self.cloned,
            self.copied,
            self.rows,
            self.described,
            self.retried,
            self.compared,
            self.merged
        )
    }
}

thread_local! {
    static COUNTS: Cell<FileWork> = const { Cell::new(FileWork::ZERO) };
}

/// Counts one piece of `kind`'s work on this thread, and in a debug build in the process's totals.
pub fn count(kind: Kind) {
    #[cfg(debug_assertions)]
    process::add(kind);
    COUNTS.with(|counts| {
        let mut now = counts.get();
        let slot = match kind {
            Kind::Resolved => &mut now.resolved,
            Kind::Read => &mut now.read,
            Kind::Listed => &mut now.listed,
            Kind::Settings => &mut now.settings,
            Kind::Programs => &mut now.programs,
            Kind::Loaded => &mut now.loaded,
            Kind::Visited => &mut now.visited,
            Kind::Parsed => &mut now.parsed,
            Kind::Stat => &mut now.stat,
            Kind::StoreRead => &mut now.store_reads,
            Kind::StoreWrite => &mut now.store_writes,
            Kind::Hashed => &mut now.hashed,
            Kind::Entries => &mut now.entries,
            Kind::Grants => &mut now.grants,
            Kind::Packages => &mut now.packages,
            Kind::Surfaces => &mut now.surfaces,
            Kind::Layouts => &mut now.layouts,
            Kind::Declared => &mut now.declared,
            Kind::Cloned => &mut now.cloned,
            Kind::Copied => &mut now.copied,
            Kind::Rows => &mut now.rows,
            Kind::Described => &mut now.described,
            Kind::Retried => &mut now.retried,
            Kind::Compared => &mut now.compared,
            Kind::Merged => &mut now.merged,
            Kind::Walked => return,
        };
        *slot = slot.wrapping_add(1);
        counts.set(now);
    });
}

/// Counts `n` pieces of `kind`'s work on this thread, as `n` calls of [`count`] would.
pub fn count_n(kind: Kind, n: usize) {
    for _ in 0..n {
        count(kind);
    }
}

/// `std::fs::metadata(path)`, counted as one [`Kind::Stat`].
///
/// # Errors
///
/// What `std::fs::metadata` returns.
pub fn stat(path: &Path) -> std::io::Result<std::fs::Metadata> {
    count(Kind::Stat);
    std::fs::metadata(path)
}

/// `std::fs::symlink_metadata(path)`, counted as one [`Kind::Stat`].
///
/// # Errors
///
/// What `std::fs::symlink_metadata` returns.
pub fn lstat(path: &Path) -> std::io::Result<std::fs::Metadata> {
    count(Kind::Stat);
    std::fs::symlink_metadata(path)
}

/// Adds `work`, which another thread did for this one and returned as its delta, to this thread's
/// counts. The process's totals counted it already, on the thread that did it.
pub fn add(work: FileWork) {
    COUNTS.with(|counts| {
        let mut now = counts.get();
        now += work;
        counts.set(now);
    });
}

/// Runs `work` and returns its result with the counts it added on this thread. A worker thread
/// returns both, and the thread it works for gives the counts to [`add`].
pub fn counted<T>(work: impl FnOnce() -> T) -> (T, FileWork) {
    let before = so_far();
    let result = work();
    (result, so_far() - before)
}

/// The work every thread of this process did, in a debug build: the twenty-five kinds and the files
/// walked. A command whose work runs on worker threads is counted whole here, where [`so_far`]
/// sees one thread. A release build keeps no totals and returns `None`.
///
/// `NOVIS_COUNT_WORK` makes a debug `nvs` print them as one `work:` line on standard error when
/// any command ends, so a command with no `--count` is counted too
/// (`crates/nvs-cli/tests/start_cost.rs` bounds them). `nvs` ends the line with two figures this
/// crate cannot see, `allocations=` and `peak_heap=`, the process's allocations and highest live
/// heap in bytes (`nvs_runtime::budget::process_heap`). Cost, in a debug build alone: one atomic
/// add per counted call.
#[must_use]
pub fn totals() -> Option<String> {
    #[cfg(debug_assertions)]
    {
        Some(process::line())
    }
    #[cfg(not(debug_assertions))]
    {
        None
    }
}

#[cfg(debug_assertions)]
mod process {
    use std::sync::atomic::{AtomicU64, Ordering};

    use super::Kind;

    /// Each kind's name on the `work:` line, in [`Kind`]'s order.
    const NAMES: [&str; 26] = [
        "resolved",
        "read",
        "listed",
        "settings",
        "programs",
        "loaded",
        "visited",
        "parsed",
        "walked",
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
        "merged",
    ];

    static TOTALS: [AtomicU64; 26] = [const { AtomicU64::new(0) }; 26];

    pub(super) fn add(kind: Kind) {
        TOTALS[kind as usize].fetch_add(1, Ordering::Relaxed);
    }

    /// `work: resolved=1 read=2 ... parsed=2 walked=2 stat=3 store_reads=1 store_writes=0 hashed=2 entries=1 grants=1 packages=1 surfaces=0 layouts=0 declared=0 cloned=0 copied=0 rows=0 described=0 retried=0 compared=0 merged=0`.
    pub(super) fn line() -> String {
        let mut line = String::from("work:");
        for (name, total) in NAMES.iter().zip(&TOTALS) {
            line.push_str(&format!(" {name}={}", total.load(Ordering::Relaxed)));
        }
        line
    }
}

/// This thread's running totals. Two readings around some work give its count:
/// `so_far() - before`.
#[must_use]
pub fn so_far() -> FileWork {
    COUNTS.with(Cell::get)
}

impl std::ops::Sub for FileWork {
    type Output = Self;

    fn sub(self, before: Self) -> Self {
        Self {
            resolved: self.resolved.wrapping_sub(before.resolved),
            read: self.read.wrapping_sub(before.read),
            listed: self.listed.wrapping_sub(before.listed),
            settings: self.settings.wrapping_sub(before.settings),
            programs: self.programs.wrapping_sub(before.programs),
            loaded: self.loaded.wrapping_sub(before.loaded),
            visited: self.visited.wrapping_sub(before.visited),
            parsed: self.parsed.wrapping_sub(before.parsed),
            stat: self.stat.wrapping_sub(before.stat),
            store_reads: self.store_reads.wrapping_sub(before.store_reads),
            store_writes: self.store_writes.wrapping_sub(before.store_writes),
            hashed: self.hashed.wrapping_sub(before.hashed),
            entries: self.entries.wrapping_sub(before.entries),
            grants: self.grants.wrapping_sub(before.grants),
            packages: self.packages.wrapping_sub(before.packages),
            surfaces: self.surfaces.wrapping_sub(before.surfaces),
            layouts: self.layouts.wrapping_sub(before.layouts),
            declared: self.declared.wrapping_sub(before.declared),
            cloned: self.cloned.wrapping_sub(before.cloned),
            copied: self.copied.wrapping_sub(before.copied),
            rows: self.rows.wrapping_sub(before.rows),
            described: self.described.wrapping_sub(before.described),
            retried: self.retried.wrapping_sub(before.retried),
            compared: self.compared.wrapping_sub(before.compared),
            merged: self.merged.wrapping_sub(before.merged),
        }
    }
}

impl std::ops::AddAssign for FileWork {
    fn add_assign(&mut self, other: Self) {
        self.resolved = self.resolved.wrapping_add(other.resolved);
        self.read = self.read.wrapping_add(other.read);
        self.listed = self.listed.wrapping_add(other.listed);
        self.settings = self.settings.wrapping_add(other.settings);
        self.programs = self.programs.wrapping_add(other.programs);
        self.loaded = self.loaded.wrapping_add(other.loaded);
        self.visited = self.visited.wrapping_add(other.visited);
        self.parsed = self.parsed.wrapping_add(other.parsed);
        self.stat = self.stat.wrapping_add(other.stat);
        self.store_reads = self.store_reads.wrapping_add(other.store_reads);
        self.store_writes = self.store_writes.wrapping_add(other.store_writes);
        self.hashed = self.hashed.wrapping_add(other.hashed);
        self.entries = self.entries.wrapping_add(other.entries);
        self.grants = self.grants.wrapping_add(other.grants);
        self.packages = self.packages.wrapping_add(other.packages);
        self.surfaces = self.surfaces.wrapping_add(other.surfaces);
        self.layouts = self.layouts.wrapping_add(other.layouts);
        self.declared = self.declared.wrapping_add(other.declared);
        self.cloned = self.cloned.wrapping_add(other.cloned);
        self.copied = self.copied.wrapping_add(other.copied);
        self.rows = self.rows.wrapping_add(other.rows);
        self.described = self.described.wrapping_add(other.described);
        self.retried = self.retried.wrapping_add(other.retried);
        self.compared = self.compared.wrapping_add(other.compared);
        self.merged = self.merged.wrapping_add(other.merged);
    }
}

impl std::fmt::Display for FileWork {
    /// `--count`'s spelling: `resolved=1 read=2 listed=0 settings=0 programs=0 loaded=2 visited=0
    /// parsed=2 stat=3 store_reads=1 store_writes=0 hashed=2 entries=1 grants=1 packages=1
    /// surfaces=0 layouts=0 declared=0 cloned=0 copied=0 rows=0 described=0 retried=0 compared=0
    /// merged=0`. The first
    /// seven keep their places, so a
    /// reader of those keeps working.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "resolved={} read={} listed={} settings={} programs={} loaded={} visited={} parsed={} \
             stat={} store_reads={} store_writes={} hashed={} entries={} grants={} packages={} \
             surfaces={} layouts={} declared={} cloned={} copied={} rows={} described={} \
             retried={} compared={} merged={}",
            self.resolved,
            self.read,
            self.listed,
            self.settings,
            self.programs,
            self.loaded,
            self.visited,
            self.parsed,
            self.stat,
            self.store_reads,
            self.store_writes,
            self.hashed,
            self.entries,
            self.grants,
            self.packages,
            self.surfaces,
            self.layouts,
            self.declared,
            self.cloned,
            self.copied,
            self.rows,
            self.described,
            self.retried,
            self.compared,
            self.merged
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_delta_counts_only_the_work_between_two_readings() {
        let before = so_far();
        count(Kind::Resolved);
        count(Kind::Resolved);
        count(Kind::Listed);
        count(Kind::Visited);
        let delta = so_far() - before;
        assert_eq!(
            delta,
            FileWork {
                resolved: 2,
                listed: 1,
                visited: 1,
                ..FileWork::default()
            }
        );
        assert_eq!(
            delta.to_string(),
            "resolved=2 read=0 listed=1 settings=0 programs=0 loaded=0 visited=1 parsed=0 stat=0 \
             store_reads=0 store_writes=0 hashed=0 entries=0 grants=0 packages=0 surfaces=0 \
             layouts=0 declared=0 cloned=0 copied=0 rows=0 described=0 retried=0 compared=0 \
             merged=0"
        );
    }

    #[test]
    fn a_delta_counts_parses_stats_and_store_reads_and_writes() {
        let before = so_far();
        count(Kind::Parsed);
        count(Kind::Walked);
        let _ = stat(Path::new("."));
        let _ = lstat(Path::new("."));
        count(Kind::StoreRead);
        count(Kind::StoreWrite);
        count(Kind::StoreWrite);
        count(Kind::Hashed);
        // Another thread's work reaches this one only when it is handed over.
        let ((), other) = std::thread::spawn(|| counted(|| count(Kind::StoreRead)))
            .join()
            .expect("the thread ends");
        assert_eq!(
            so_far() - before,
            FileWork {
                parsed: 1,
                stat: 2,
                store_reads: 1,
                store_writes: 2,
                hashed: 1,
                ..FileWork::default()
            }
        );
        add(other);
        let delta = so_far() - before;
        assert_eq!(delta.store_reads, 2);
        assert_eq!(
            delta.without_parsed(),
            "resolved=0 read=0 listed=0 settings=0 programs=0 loaded=0 visited=0 stat=2 \
             store_reads=2 store_writes=2 hashed=1 entries=0 grants=0 packages=0 surfaces=0 \
             layouts=0 declared=0 cloned=0 copied=0 rows=0 described=0 retried=0 compared=0 \
             merged=0"
        );
        assert!(delta.to_string().contains(" parsed=1 stat=2 "));
    }
}
