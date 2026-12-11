//! How much file-system and index work this thread did, counted and never timed.
//!
//! Seven kinds, each counted in the one function that does that work:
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
//!
//! Two more kinds are counted only in a debug build's process totals ([`totals`]): `parsed`, in
//! `nvs_syntax::parse`, one source file parsed, and `walked`, in `nvs_types`'s check, one file's
//! bodies type-checked.
//!
//! `nvs check --count` and `nvs run --count` print them after the compile counts, and the language
//! server's index sums them per entry (`rule:testing/bench-counters`). The language server also logs
//! them for each message when its client asks (`nvs_lsp`'s `Settings::count_work`), and
//! `crates/nvs-lsp/tests/walk.rs` compares them at two project sizes. `loaded` and `visited` say
//! whether a request reads in proportion to the project: a request whose `loaded` or `visited` grows
//! with the tree reads the tree. A count is the same on every machine, so a test can bound it per
//! file. They are a feature of `--count`, not a test hook.
//!
//! **The counters are thread-local.** Tests in one binary run on several threads at once, and each
//! reads a delta around the work it runs on its own thread, so one test never sees another's work.
//! A command that runs its work on other threads sums what each thread reports. A read inside a
//! bundled executable is answered from the payload and is not counted, because it touches no disk.
//!
//! Cost: one thread-local add per counted call, and seven words per thread. Five kinds sit beside a
//! syscall that costs about a thousand times more. `loaded` sits beside a file's parse or its copy
//! out of a cache, and `visited` beside the read of one index entry that the scan already pays.

use std::cell::Cell;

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
    /// A source file parsed. Counted in the process's totals alone ([`totals`]).
    Parsed,
    /// A source file's bodies walked by the type check. Counted in the process's totals alone.
    Walked,
}

/// The seven counts, as one thread's running totals or as the delta between two of them.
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
    };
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
            Kind::Parsed | Kind::Walked => return,
        };
        *slot = slot.wrapping_add(1);
        counts.set(now);
    });
}

/// The work every thread of this process did, in a debug build: the seven kinds and the files
/// parsed and walked. A command whose work runs on worker threads is counted whole here, where
/// [`so_far`] sees one thread. A release build keeps no totals and returns `None`.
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
    const NAMES: [&str; 9] = [
        "resolved", "read", "listed", "settings", "programs", "loaded", "visited", "parsed",
        "walked",
    ];

    static TOTALS: [AtomicU64; 9] = [const { AtomicU64::new(0) }; 9];

    pub(super) fn add(kind: Kind) {
        TOTALS[kind as usize].fetch_add(1, Ordering::Relaxed);
    }

    /// `work: resolved=1 read=2 ... parsed=2 walked=2`.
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
        }
    }
}

impl std::ops::AddAssign for FileWork {
    fn add_assign(&mut self, other: Self) {
        self.resolved += other.resolved;
        self.read += other.read;
        self.listed += other.listed;
        self.settings += other.settings;
        self.programs += other.programs;
        self.loaded += other.loaded;
        self.visited += other.visited;
    }
}

impl std::fmt::Display for FileWork {
    /// `--count`'s spelling: `resolved=1 read=2 listed=0 settings=0 programs=0 loaded=2 visited=0`.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "resolved={} read={} listed={} settings={} programs={} loaded={} visited={}",
            self.resolved,
            self.read,
            self.listed,
            self.settings,
            self.programs,
            self.loaded,
            self.visited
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
            "resolved=2 read=0 listed=1 settings=0 programs=0 loaded=0 visited=1"
        );
    }
}
