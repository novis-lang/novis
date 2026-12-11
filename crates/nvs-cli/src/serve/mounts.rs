//! `rule:http-server/a-mount-table-expands-at-boot`'s table while the server
//! runs: the rows every core answers from, and the background expansion that
//! keeps them following the disk.
//!
//! **One set of rows for the process, and a table per core.** [`Mounts`] holds
//! the rows and a generation number. A core keeps its own
//! `nvs_server::mount::Table` over them, because a `Table` belongs to the
//! thread that reads it, and builds a new one when the generation moved
//! ([`Local::table`]). While the rows stand still, a request pays one atomic
//! load for this and takes no lock.
//!
//! **Each row has a slot on each core.** The slot holds what a request for
//! the row's own entry runs: the entry's snapshot, the core's own copy of the
//! app folder, and the compiled unit ([`Entry`]). It was read under one publish
//! generation and one epoch of the compile cache (`Compiler::epoch`), and it is
//! current while both stand. A request for the entry then reads it with no lock
//! and no write another core sees ([`Local::entry`]). Where either number
//! moved, the request reads the slot again first, so an edit the cache swapped
//! in reaches the next request on every core. The core fills every slot when it
//! builds its table, from units the cache already holds, so filling one never
//! compiles and never reads the disk. A file `dispatch = "path"` selects below
//! the mount, and an entry with nothing in its slot, take the shared lookups
//! ([`Entry::looked_up`]). Their paths come from requests, and a slot keyed by
//! them would grow with what clients ask.
//!
//! **The expansion runs on `crate::script::watch`'s thread**, after each pass
//! of the compiled-unit check ([`Rescan::pass`]). It keeps the stamp of every
//! directory the last expansion looked in ([`Stamping`]), taken before it
//! looked. While none of them moved, a pass is one `stat` per directory. When
//! one moved, the pass waits until the newest of them has been still for
//! `[opcache] settle`, and then expands the configuration's blocks again with
//! `nvs_config::mount::expand_again`:
//!
//! - A match boot would refuse is logged and left out, and the rest of the
//!   table is published.
//! - A row the table did not hold is compiled first, and
//!   `rule:routing/an-origin-is-per-mount-and-checked-at-boot`'s check is asked
//!   of it. A row that fails the check is logged and left out.
//! - A row whose entry does not compile is kept, so its own requests fail and
//!   no other row's do (`rule:config/a-broken-edit-fails-the-requests-that-resolve-it`).
//!   Boot keeps such a row the same way. Every pass compiles it again, and the
//!   pass it first compiles in asks it the origin check, so a row that never
//!   compiled is never served unchecked.
//! - A row the disk no longer has is gone from the table, and its requests
//!   answer `404`.
//!
//! No path is derived from a URL here either
//! (`rule:http-server/a-path-is-never-derived-from-a-url`): the rows are still
//! enumerated from the configuration's globs, only more than once.
//!
//! **The table follows a reload.** Each pass reads `[server] root` and
//! `[[server.mount]]` from the host's snapshot a reload published last. Where
//! either changed, the pass expands the published tree at once
//! ([`Rescan::rewritten`]), with no wait for `settle`, and renders a refusal
//! against the source map that reload recorded
//! (`crate::reload::Process::sources_of`). After any expansion and after any
//! publish, each row takes the `[[app]] origin` of its own entry's snapshot in
//! the set standing then (`super::fold_origins`,
//! `rule:http-server/the-served-file-is-optional`). A row the rescan
//! adds is folded into that set as it is read. Either way the pass asks the
//! origin check of every row that changed, and publishes. A reload folds the
//! entries of the rows standing when it runs ([`Mounts::entries`]). A named file over a tree that writes no
//! `[[server.mount]]` is one row that is never expanded again, and a reload
//! that removes the last block leaves that row. Boot's check that a named
//! file is one of the table's entries is not asked again.
//!
//! **The table's three switches follow a reload.** `[server] dispatch` and
//! `static`, resolved against the mode by
//! `nvs_config::server::switches_for`, and `health_path` are read from the
//! snapshot the request cloned ([`Local::table`]), and so are the `[db]`
//! files the table withholds from static serving. A core builds a new table
//! when one of them differs from the table it holds, and otherwise keeps it,
//! so a reload that changes only `[mode] default` or a database's `path`
//! builds a new one too.
//!
//! **What it spends:** one `stat` per directory the expansion looked in, per
//! `revalidate_freq`, off the request path, and one cached compile lookup per
//! row kept while it does not compile, on the same pass. Two sets of rows live during a
//! swap, and each core rebuilds its table once per swap. Each core keeps one
//! slot per row: three references and a copy of the folder path, so
//! O(cores × rows) for the life of the rows.
//!
//! **An idle core frees the unit a swap replaced.** The compiler rings a bell
//! each time a path's pointer moves to another unit
//! ([`Compiler::swaps`]). One parked task per core waits on it, and reads again
//! every slot that is not current ([`Local::refresh`]). So a core that serves
//! nothing after an edit drops the unit it last ran, and the units alive for
//! one row are the compile cache's three. Before this, each core kept its last
//! unit until it served the row again. On a program of 1,400 files a unit is
//! about 30 MB, so 16 cores kept about 500 MB that grew with the edits.
//!
//! The slot is filled with the unit the cache serves, so the next request on
//! that core finds it current and takes no lock. Emptying every slot on a swap
//! was declined: the first request after each edit would then pay a locked
//! lookup on the request path. **What it spends:** one parked task and one
//! registered wake per core, and on each swap one lookup per row on every core,
//! run as a task of that core and never inside a request.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime};

use nvs_config::mount::Mounted;
use nvs_config::resolve::Files;
use nvs_config::tree::Mount;
use nvs_diagnostics::{Diagnostic, Diagnostics, SourceMap};
use nvs_server::Table;
use nvs_server::mount::databases;

use crate::config::LocalFiles;
use crate::script::{Compiled, Compiler};

/// The rows every core answers from, and how many times they were replaced.
#[derive(Debug)]
pub(crate) struct Mounts {
    /// Moved once per [`Mounts::publish`], always under [`Self::rows`]' lock, so
    /// a reader that sees it move and then takes the lock reads the rows of
    /// that generation or a later one.
    generation: AtomicU64,
    rows: Mutex<(u64, Arc<[Mounted]>)>,
}

impl Mounts {
    /// The rows boot expanded.
    pub(super) fn new(rows: Vec<Mounted>) -> Self {
        Self {
            generation: AtomicU64::new(0),
            rows: Mutex::new((0, rows.into())),
        }
    }

    /// The rows standing now, with their generation.
    fn rows(&self) -> (u64, Arc<[Mounted]>) {
        let held = self.rows.lock().unwrap_or_else(PoisonError::into_inner);
        (held.0, Arc::clone(&held.1))
    }

    /// The entry file of every row standing now, which a reload folds before
    /// it publishes (`crate::reload`).
    pub(crate) fn entries(&self) -> Vec<PathBuf> {
        self.rows().1.iter().map(|row| row.entry.clone()).collect()
    }

    /// Replaces the rows. A request already running keeps the row it
    /// selected, and the next request on each core reads the new ones.
    fn publish(&self, rows: Vec<Mounted>) {
        let mut held = self.rows.lock().unwrap_or_else(PoisonError::into_inner);
        let generation = held.0 + 1;
        *held = (generation, rows.into());
        self.generation.store(generation, Ordering::Release);
    }
}

/// One core's table over the process's [`Mounts`], with one slot per row.
pub(super) struct Local {
    mounts: Arc<Mounts>,
    /// The cache every slot reads its unit from.
    compiler: Arc<Compiler>,
    built: RefCell<Built>,
}

/// The table a core built, and what it was built from.
struct Built {
    /// The generation of the rows it holds.
    generation: u64,
    /// The snapshot its switches were read from. Compared by pointer first,
    /// so a request under the same snapshot compares nothing else.
    of: Arc<nvs_config::Snapshot>,
    table: Rc<Table>,
    /// One slot per row of `table`, in the table's order.
    slots: Vec<Slot>,
}

/// What a request for one row's own entry runs, as this core last read it.
///
/// The slot is current while the publish generation and the compile cache's
/// epoch (`Compiler::epoch`) are the two it was read under. A request then
/// reads it with no lock and no write another core sees.
struct Slot {
    /// The publish generation and the epoch this slot was read under.
    read: (u64, u64),
    /// `None` where the entry's blocks do not fold, or its pointer names no
    /// unit that compiled. A request for it takes the shared lookup.
    entry: Option<Rc<Entry>>,
}

/// What one request runs: the snapshot, the app folder and the unit.
pub(super) struct Entry {
    /// The snapshot the `[[app]]` blocks matching the file fold to, and `None`
    /// where they do not fold.
    pub(super) config: Option<Arc<nvs_config::Snapshot>>,
    /// The app folder. A slot's folder is this core's own copy, so its count
    /// is written by this core alone.
    pub(super) folder: Arc<Path>,
    /// The compiled unit, or the one-line summary of why it did not compile.
    pub(super) unit: Result<Arc<Compiled>, String>,
}

impl Entry {
    /// The request's own reference to its snapshot, which its context keeps.
    pub(super) fn config(&self) -> Option<Arc<nvs_config::Snapshot>> {
        #[cfg(debug_assertions)]
        if self.config.is_some() {
            nvs_diagnostics::shared::wrote(nvs_diagnostics::shared::Line::Snapshot, 2);
        }
        self.config.clone()
    }

    /// What a request for `file` under `published` runs, read through the
    /// shared lookups: the publish's resolved entries and folders, and the
    /// compile cache, which compiles a file it has not seen.
    pub(super) fn looked_up(
        compiler: &Compiler,
        file: &Path,
        folder_of: &Path,
        published: &nvs_config::Published,
    ) -> Self {
        let folder = published.folder(folder_of, &crate::config::ServedFiles);
        let (config, unit) = match published.entry(file, &crate::config::ServedFiles) {
            Err(refused) => (None, Err(refused.message)),
            Ok(found) => (Some(found), compiler.unit(&file.to_string_lossy())),
        };
        Self {
            config,
            folder,
            unit,
        }
    }
}

impl Slot {
    /// `entry`'s slot under `published`, read with no compile and no read of
    /// the disk for the unit. `epoch` is the cache's epoch, loaded before any
    /// of its maps is read.
    fn read(
        compiler: &Compiler,
        entry: &Path,
        generation: u64,
        epoch: u64,
        published: &nvs_config::Published,
    ) -> Self {
        let filled = published
            .entry(entry, &crate::config::ServedFiles)
            .ok()
            .zip(compiler.standing_unit(entry))
            .map(|(config, unit)| {
                // The core takes this unit now, so it builds the unit's constant
                // arrays now, before any request of it runs.
                unit.take_on_this_core();
                let folder = published.folder(entry, &crate::config::ServedFiles);
                // The long idle unloads first and forgets the kept folders after
                // (`Compiler::rest`). A unit unloaded since the read above may have its
                // folder kept again here after that forget, so it is freed here.
                if compiler.standing_unit(entry).is_none() {
                    published.forget_folder(entry);
                }
                Rc::new(Entry {
                    config: Some(config),
                    folder: Arc::from(&*folder),
                    unit: Ok(unit),
                })
            });
        Self {
            read: (generation, epoch),
            entry: filled,
        }
    }

    /// One slot for each row of `table`.
    fn every(
        compiler: &Compiler,
        table: &Table,
        generation: u64,
        published: &nvs_config::Published,
    ) -> Vec<Self> {
        let epoch = compiler.epoch();
        table
            .mounts()
            .iter()
            .map(|row| Self::read(compiler, &row.entry, generation, epoch, published))
            .collect()
    }
}

/// The place of `mount` in `rows`, found by its address, and `None` where it
/// is not one of them.
pub(super) fn row_of(rows: &[Mounted], mount: &Mounted) -> Option<usize> {
    let offset = std::ptr::from_ref(mount)
        .addr()
        .checked_sub(rows.as_ptr().addr())?;
    let at = offset / std::mem::size_of::<Mounted>().max(1);
    rows.get(at)
        .is_some_and(|row| std::ptr::eq(row, mount))
        .then_some(at)
}

/// What a table is built with besides its rows and the database files it
/// withholds (`nvs_server::mount::databases`): the dispatch and the
/// static-file switch as the mode resolves them, and the health path. The
/// switches are compared resolved, so a reload that changes only the mode
/// builds a new table.
fn switches(config: &nvs_config::Config) -> (nvs_config::server::Switches, Option<&str>) {
    (
        nvs_config::server::switches_for(config),
        config
            .server
            .as_ref()
            .and_then(|server| server.health_path.as_deref()),
    )
}

impl Local {
    /// The core's table over `mounts` under the publish `published`, read at
    /// the holder's `generation`, with every row's slot filled.
    pub(super) fn new(
        mounts: Arc<Mounts>,
        compiler: Arc<Compiler>,
        generation: u64,
        published: &Arc<nvs_config::Published>,
    ) -> Self {
        let built = Self::build(&mounts, &compiler, generation, published);
        Self {
            mounts,
            compiler,
            built: RefCell::new(built),
        }
    }

    /// A table over the rows standing now, with every slot filled.
    fn build(
        mounts: &Mounts,
        compiler: &Compiler,
        generation: u64,
        published: &Arc<nvs_config::Published>,
    ) -> Built {
        let snapshot = published.host();
        let (rows_at, rows) = mounts.rows();
        let table = Rc::new(Table::from_config(rows.to_vec(), &snapshot.config));
        let slots = Slot::every(compiler, &table, generation, published);
        Built {
            generation: rows_at,
            of: Arc::clone(snapshot),
            table,
            slots,
        }
    }

    /// The table a request under `published` selects its mount from. This is
    /// the table the core built, unless the rows were replaced since or the
    /// host's snapshot sets different switches. Then the core builds a new one
    /// and fills every slot.
    ///
    /// A request under the snapshot the table was built from pays one atomic
    /// load and one pointer comparison.
    pub(super) fn table(
        &self,
        generation: u64,
        published: &Arc<nvs_config::Published>,
    ) -> Rc<Table> {
        let snapshot = published.host();
        let standing = self.mounts.generation.load(Ordering::Acquire);
        let mut built = self.built.borrow_mut();
        let same_rows = built.generation == standing;
        if same_rows && Arc::ptr_eq(&built.of, snapshot) {
            return Rc::clone(&built.table);
        }
        if same_rows
            && switches(&built.of.config) == switches(&snapshot.config)
            && databases(&built.of.config).eq(databases(&snapshot.config))
        {
            built.of = Arc::clone(snapshot);
            return Rc::clone(&built.table);
        }
        *built = Self::build(&self.mounts, &self.compiler, generation, published);
        Rc::clone(&built.table)
    }

    /// What a request for `mount`'s own entry runs, out of this core's slot
    /// for the row. The slot is read again first where the publish generation
    /// or the compile cache's epoch moved since it was read.
    ///
    /// `None` where `table` is not the one this core holds, and where the slot
    /// has nothing to run. The request then takes [`Entry::looked_up`].
    pub(super) fn entry(
        &self,
        table: &Table,
        mount: &Mounted,
        generation: u64,
        published: &nvs_config::Published,
    ) -> Option<Rc<Entry>> {
        let epoch = self.compiler.epoch();
        let mut built = self.built.borrow_mut();
        if !std::ptr::eq(&*built.table, table) {
            return None;
        }
        let at = row_of(table.mounts(), mount)?;
        let slot = built.slots.get_mut(at)?;
        if slot.read != (generation, epoch) {
            *slot = Slot::read(&self.compiler, &mount.entry, generation, epoch, published);
        }
        slot.entry.clone()
    }

    /// Reads again every slot that is not current under `published` and the
    /// compile cache's epoch, after the table is rebuilt where the rows or
    /// the switches moved. A slot that held a unit the cache no longer serves
    /// then holds the one it serves, and the old unit is freed once no other
    /// core and no request holds it.
    ///
    /// A core calls this while it serves nothing, when [`Compiler::swaps`]
    /// rings (`crate::serve`'s `free_replaced_units`).
    pub(super) fn refresh(&self, generation: u64, published: &Arc<nvs_config::Published>) {
        drop(self.table(generation, published));
        let epoch = self.compiler.epoch();
        let mut built = self.built.borrow_mut();
        let Built { table, slots, .. } = &mut *built;
        for (row, slot) in table.mounts().iter().zip(slots.iter_mut()) {
            if slot.read != (generation, epoch) {
                *slot = Slot::read(&self.compiler, &row.entry, generation, epoch, published);
            }
        }
    }

    /// The unit each slot holds, in the table's order, for a test that checks
    /// what a core keeps.
    #[cfg(test)]
    fn held(&self) -> Vec<Option<Arc<Compiled>>> {
        self.built
            .borrow()
            .slots
            .iter()
            .map(|slot| {
                slot.entry
                    .as_ref()
                    .and_then(|entry| entry.unit.as_ref().ok().cloned())
            })
            .collect()
    }
}

/// Gives every row its links to other modules (`super::link_rows`), after the
/// rescan compiled them. A row whose link meets a tie `canonical` does not
/// break is left out, and the links are built again over the rows that stay,
/// since the row left out may have been a candidate. Answers the sentence of
/// each row left out and of each link no row serves, for the pass to log once.
///
/// Every row here compiled already in this pass or an earlier one, so reading
/// its route table compiles nothing, except a row in `failing`, which is not
/// read and serves nothing.
fn linked(
    compiler: &Compiler,
    rows: &mut Vec<Mounted>,
    failing: &BTreeSet<PathBuf>,
) -> Vec<String> {
    let mut routes: Vec<_> = rows
        .iter()
        .map(|row| {
            (!failing.contains(&row.entry))
                .then(|| compiler.compiled(&row.entry.to_string_lossy()).ok())
                .flatten()
                .map(|(_program, routes)| routes)
        })
        .collect();
    let mut left_out = Vec::new();
    loop {
        let unlinked = super::link_rows(rows, &routes);
        let tied: BTreeSet<usize> = unlinked
            .iter()
            .filter(|one| one.tie)
            .map(|one| one.row)
            .collect();
        if tied.is_empty() {
            left_out.extend(unlinked.into_iter().map(|one| one.sentence));
            return left_out;
        }
        left_out.extend(
            unlinked
                .into_iter()
                .filter(|one| one.tie)
                .map(|one| format!("left out of the mount table: {}", one.sentence)),
        );
        let mut at = 0;
        rows.retain(|_| {
            at += 1;
            !tied.contains(&(at - 1))
        });
        let mut at = 0;
        routes.retain(|_| {
            at += 1;
            !tied.contains(&(at - 1))
        });
    }
}

/// The stamp a directory is compared by: its modification time, or `None`
/// where it is not there.
type Stamp = Option<SystemTime>;

/// The disk, read through `crate::config::LocalFiles`, recording the stamp of
/// every directory an expansion looks in before it looks.
///
/// A directory's modification time moves when an entry is added to it,
/// removed or renamed. So the stamps of every directory a `*` listed and of
/// every directory a fixed segment or an entry file was looked for in are
/// enough to know when an expansion could give a different answer. Where a
/// path's directory is not there, the nearest one above it that is gets
/// stamped, because that is where the missing one will appear.
#[derive(Default)]
pub(super) struct Stamping {
    seen: RefCell<BTreeMap<PathBuf, Stamp>>,
}

impl Stamping {
    /// What was recorded, one stamp per directory.
    pub(super) fn stamps(self) -> BTreeMap<PathBuf, Stamp> {
        self.seen.into_inner()
    }

    /// Records `dir`'s stamp, unless it has one already, and returns whether
    /// `dir` is there.
    fn stamp(&self, dir: &Path) -> bool {
        self.seen
            .borrow_mut()
            .entry(dir.to_path_buf())
            .or_insert_with(|| modified(dir))
            .is_some()
    }

    /// Stamps each directory above `path`, up to and including the first one
    /// that is there.
    fn above(&self, path: &Path) {
        for dir in path.ancestors().skip(1) {
            if self.stamp(dir) {
                break;
            }
        }
    }
}

impl Files for Stamping {
    fn trust(&self, path: &Path) -> Result<PathBuf, nvs_config::trust::Untrusted> {
        LocalFiles.trust(path)
    }

    fn canonical(&self, path: &Path) -> Result<PathBuf, String> {
        self.above(path);
        LocalFiles.canonical(path)
    }

    fn canonical_block(&self, path: &Path) -> Result<PathBuf, String> {
        self.above(path);
        LocalFiles.canonical_block(path)
    }

    fn read(&self, path: &Path) -> Result<String, String> {
        LocalFiles.read(path)
    }

    fn read_config(&self, path: &Path) -> Result<String, String> {
        LocalFiles.read_config(path)
    }

    fn read_bytes(&self, path: &Path) -> Result<Vec<u8>, String> {
        LocalFiles.read_bytes(path)
    }

    fn exposure(&self, path: &Path) -> Option<String> {
        LocalFiles.exposure(path)
    }

    fn list(&self, dir: &Path) -> Result<Vec<PathBuf>, String> {
        if !self.stamp(dir) {
            self.above(dir);
        }
        LocalFiles.list(dir)
    }

    fn exists(&self, path: &Path) -> bool {
        self.above(path);
        LocalFiles.exists(path)
    }
}

/// `path`'s modification time, or `None` where it is not there.
fn modified(path: &Path) -> Stamp {
    std::fs::metadata(path).ok()?.modified().ok()
}

/// The background expansion: the configuration it expands, the rows it
/// publishes to, and the stamps that say when to expand again.
pub(super) struct Rescan {
    /// The tree the rows were last expanded from. `[server] root`,
    /// `[[server.mount]]` and the origins of both are read from it.
    expanded_from: Arc<nvs_config::Snapshot>,
    /// The source map [`Self::expanded_from`]'s origins point into, which a
    /// refusal's line is rendered from.
    sources: Arc<SourceMap>,
    /// The file the command named, or `None` where it named none. Over a tree
    /// that writes no `[[server.mount]]` it is the one row.
    named: Option<PathBuf>,
    /// The tree a reload publishes, which `[[app]] origin`, `[server] root`
    /// and `[[server.mount]]` are read from.
    current: Arc<nvs_config::Current>,
    /// The rows the last expansion gave, before `[[app]] origin` was folded
    /// into them.
    written: Vec<Mounted>,
    /// The publish whose entry snapshots the rows standing now took their
    /// `[[app]] origin` from.
    folded: Arc<nvs_config::Published>,
    mounts: Arc<Mounts>,
    stamps: BTreeMap<PathBuf, Stamp>,
    /// The refusals the last expansion logged. An expansion logs only what is
    /// not in here, so a match that stays refused is logged once and not on
    /// every pass.
    refused: BTreeSet<String>,
    /// The origin sentences the last fold logged, kept for the same reason.
    unreached: BTreeSet<String>,
    /// The entries of the rows kept while they did not compile. Each pass
    /// compiles them again, and asks the origin check of one once it compiles.
    failing: BTreeSet<PathBuf>,
}

/// What an expansion reads from a tree: `[server] root`, the file that wrote
/// it, which a relative root is resolved against, and `[[server.mount]]`.
fn mounting(snapshot: &nvs_config::Snapshot) -> (Option<&str>, Option<&Path>, &[Mount]) {
    let server = snapshot.config.server.as_ref();
    (
        server.and_then(|server| server.root.as_deref()),
        snapshot
            .origins
            .get("server.root")
            .map(|origin| origin.path.as_path()),
        server.map_or(&[][..], |server| server.mount.as_slice()),
    )
}

impl Rescan {
    /// The expansion that follows boot's, which expanded `snapshot` into
    /// `written` and took `stamps`. Boot folded each row's own `[[app]]
    /// origin` out of the set `current` serves, and kept the rows whose
    /// entries are in `failing` while they did not compile.
    #[expect(
        clippy::too_many_arguments,
        reason = "each is one piece of boot's state, handed over once"
    )]
    pub(super) fn new(
        snapshot: Arc<nvs_config::Snapshot>,
        sources: SourceMap,
        named: Option<PathBuf>,
        current: Arc<nvs_config::Current>,
        mounts: Arc<Mounts>,
        written: Vec<Mounted>,
        stamps: BTreeMap<PathBuf, Stamp>,
        failing: BTreeSet<PathBuf>,
    ) -> Self {
        let folded = current.published();
        Self {
            expanded_from: snapshot,
            sources: Arc::new(sources),
            named,
            current,
            written,
            folded,
            mounts,
            stamps,
            refused: BTreeSet::new(),
            unreached: BTreeSet::new(),
            failing,
        }
    }

    /// One pass: nothing while no directory moved and no reload published,
    /// and otherwise the rows folded again and published where they changed.
    /// The module doc lists what happens to each row.
    ///
    /// Answers how long until a change it held back is quiet, and `None`
    /// where it held none back, as `Compiler::revalidate` does.
    pub(super) fn pass(&mut self, compiler: &Compiler) -> Option<Duration> {
        let published = self.current.published();
        let serving = Arc::clone(published.host());
        let (expanded, wait) = if mounting(&serving) == mounting(&self.expanded_from) {
            self.expand(compiler.settle())
        } else {
            (self.rewritten(serving), None)
        };
        if !expanded && Arc::ptr_eq(&published, &self.folded) && self.failing.is_empty() {
            return wait;
        }
        self.folded = published;
        let mut rows = self.written.clone();
        super::fold_origins(&mut rows, &self.folded);
        let (_, standing) = self.mounts.rows();
        let mut unreached = Vec::new();
        let failing = &mut self.failing;
        rows.retain(|row| {
            if standing.iter().any(|held| held.same_row(row)) && !failing.contains(&row.entry) {
                return true;
            }
            match compiler.compiled(&row.entry.to_string_lossy()) {
                Ok((_program, routes)) => {
                    failing.remove(&row.entry);
                    match super::unreached_origin(row, &routes) {
                        Some(sentence) => {
                            unreached.push(format!("left out of the mount table: {sentence}"));
                            false
                        }
                        None => true,
                    }
                }
                // The front end has printed why. The row stays, and a request
                // that selects it gets that failure.
                Err(_) => {
                    failing.insert(row.entry.clone());
                    true
                }
            }
        });
        failing.retain(|entry| rows.iter().any(|row| row.entry == *entry));
        unreached.extend(linked(compiler, &mut rows, failing));
        let mut said = BTreeSet::new();
        for sentence in unreached {
            if !self.unreached.contains(&sentence) {
                eprintln!("warning: {sentence}");
            }
            said.insert(sentence);
        }
        self.unreached = said;
        if *standing != *rows {
            self.mounts.publish(rows);
        }
        wait
    }

    /// Expands the configuration's blocks again into [`Self::written`] where a
    /// directory moved and has been still for `settle`.
    ///
    /// Answers whether it expanded, and how long until a directory that moved
    /// is still. A named file over a tree that writes no `[[server.mount]]`
    /// stamped no directory, so it is never expanded again.
    fn expand(&mut self, settle: Duration) -> (bool, Option<Duration>) {
        let now = SystemTime::now();
        let moved: Vec<Stamp> = self
            .stamps
            .iter()
            .map(|(dir, was)| (modified(dir), was))
            .filter(|(is, was)| is != *was)
            .map(|(is, _)| is)
            .collect();
        if moved.is_empty() {
            return (false, None);
        }
        if let Some(newest) = moved.iter().flatten().filter(|at| **at <= now).max()
            && let Ok(wait) = (*newest + settle).duration_since(now)
            && !wait.is_zero()
        {
            return (false, Some(wait));
        }
        (self.expanded(), None)
    }

    /// Expands `serving`, a published tree whose `[server] root` or
    /// `[[server.mount]]` differ from the tree the rows were expanded from, at
    /// once and without waiting for `settle`: the operator saved the change.
    ///
    /// Answers whether it expanded. A tree whose source map the reload has not
    /// recorded yet is expanded on the next pass.
    fn rewritten(&mut self, serving: Arc<nvs_config::Snapshot>) -> bool {
        let Some(sources) =
            crate::reload::installed().and_then(|process| process.sources_of(serving.generation))
        else {
            return false;
        };
        self.expanded_from = serving;
        self.sources = sources;
        self.expanded()
    }

    /// Expands [`Self::expanded_from`] into [`Self::written`], and answers
    /// whether it did.
    ///
    /// A tree that writes `[[server.mount]]` is expanded against the disk,
    /// and its directories are stamped. A tree that writes none is the named
    /// file's one row, which stamps nothing. Where no file was named, or the
    /// named one cannot be served, the rows stay as they are, and the reason
    /// is logged.
    fn expanded(&mut self) -> bool {
        let snapshot = Arc::clone(&self.expanded_from);
        if !super::writes_mounts(&snapshot) {
            self.stamps = BTreeMap::new();
            let row = self.named.as_deref().map(super::one_mount);
            return match row {
                Some(Ok(row)) => {
                    self.written = vec![row];
                    true
                }
                Some(Err(sentence)) => {
                    eprintln!("warning: the mount table stays as it was: {sentence}");
                    false
                }
                None => {
                    eprintln!(
                        "warning: the mount table stays as it was: no file was named and the \
                         configuration writes no `[[server.mount]]`"
                    );
                    false
                }
            };
        }
        let stamping = Stamping::default();
        let expanded =
            nvs_config::mount::expand_again(&snapshot.config, &snapshot.origins, &stamping);
        self.stamps = stamping.stamps();
        match expanded {
            Ok((rows, left_out)) => {
                self.log(left_out);
                self.written = rows;
                true
            }
            // The configuration's own problem, which is `[server] root` gone:
            // the rows stay as they are until that directory is back.
            Err(diagnostic) => {
                self.log(vec![diagnostic]);
                false
            }
        }
    }

    /// Writes each refusal the last expansion did not already write.
    fn log(&mut self, refused: Vec<Diagnostic>) {
        let mut said = BTreeSet::new();
        let mut diags = Diagnostics::new();
        for diagnostic in refused {
            let message = diagnostic.message.clone();
            if !self.refused.contains(&message) {
                diags.report(diagnostic);
            }
            said.insert(message);
        }
        if !diags.is_empty() {
            eprintln!(
                "warning: `[[server.mount]]` left a match out of the table, and serves the rest:"
            );
            crate::render_diagnostics(&mut diags, &self.sources);
        }
        self.refused = said;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A published snapshot over the configuration file `text`.
    fn snapshot(text: &str) -> Arc<nvs_config::Snapshot> {
        Arc::new(nvs_config::Snapshot {
            config: toml::from_str(text).expect("the fixture did not deserialize"),
            ..nvs_config::Snapshot::default()
        })
    }

    /// A publish of `snapshot` alone.
    fn published(snapshot: Arc<nvs_config::Snapshot>) -> Arc<nvs_config::Published> {
        Arc::new(nvs_config::Published::host_only(snapshot))
    }

    /// A core's table over `rows` under `snapshot`, with a compiler that has
    /// compiled nothing.
    fn local(rows: Vec<Mounted>, snapshot: Arc<nvs_config::Snapshot>) -> Local {
        Local::new(
            Arc::new(Mounts::new(rows)),
            Arc::new(Compiler::default()),
            0,
            &published(snapshot),
        )
    }

    /// `rule:config/a-startup-default-is-never-flipped` at a reload: a snapshot
    /// that differs only in `[mode] default` resolves different switches, so
    /// the core builds a new table. A new snapshot with the same mode keeps
    /// the table the core holds.
    #[test]
    fn a_snapshot_that_differs_only_in_its_mode_rebuilds_the_table() {
        let local = local(Vec::new(), snapshot("[mode]\ndefault = \"production\"\n"));
        let table = |text: &str| local.table(0, &published(snapshot(text)));
        let first = table("[mode]\ndefault = \"production\"\n");
        let same = table("[mode]\ndefault = \"production\"\n");
        assert!(
            Rc::ptr_eq(&first, &same),
            "a snapshot with the same switches rebuilt the table"
        );
        let development = table("[mode]\ndefault = \"development\"\n");
        assert!(
            !Rc::ptr_eq(&first, &development),
            "a snapshot that changed only the mode kept the old table"
        );
    }

    /// A reload that moves only a `[db]` block's file builds a new table, so
    /// the new file is withheld from static serving and the old table is not
    /// kept. Before and after, the file the snapshot names under the static
    /// root falls through to the entry.
    #[test]
    fn a_snapshot_that_moves_only_a_database_file_rebuilds_the_table() {
        let dir = nvs_repo::scratch("mounts-database-moves");
        let root = nvs_config::trust::canonical(&dir).expect("the scratch folder");
        for name in ["index.nvs", "old.sqlite", "new.sqlite", "style.css"] {
            std::fs::write(root.join(name), "x").expect("a scratch file");
        }
        let entry = root.join("index.nvs");
        let rows = vec![Mounted {
            prefix: "/".to_owned(),
            host: None,
            root: root.clone(),
            entry: entry.clone(),
            origin: None,
            captures: Vec::new(),
            block: 0,
            canonical: false,
            name: None,
            links: None,
        }];
        let tree = |file: &str| {
            let path = root.join(file).to_string_lossy().replace('\\', "/");
            snapshot(&format!(
                "[mode]\ndefault = \"development\"\n[db.main]\ndriver = \"sqlite\"\npath = \"{path}\"\n"
            ))
        };
        let local = local(rows, tree("old.sqlite"));
        let what = |table: &Table, path: &str| {
            table
                .resolve(None, path, &nvs_server::OnDisk)
                .and_then(nvs_server::Resolved::selection)
                .expect("the root mount covers every path")
                .what
        };
        let before = local.table(0, &published(tree("old.sqlite")));
        assert_eq!(
            what(&before, "/old.sqlite"),
            nvs_server::What::Run(entry.clone())
        );
        assert_eq!(
            what(&before, "/style.css"),
            nvs_server::What::Static(root.join("style.css"))
        );
        let after = local.table(0, &published(tree("new.sqlite")));
        assert!(
            !Rc::ptr_eq(&before, &after),
            "a snapshot that moved only its database file kept the old table"
        );
        assert_eq!(what(&after, "/new.sqlite"), nvs_server::What::Run(entry));
    }

    /// Two cores over one compiler. An edit swaps the unit and rings the
    /// compiler's bell once, which is what wakes a core that serves nothing.
    /// The core that serves runs the new unit. The idle core keeps the old
    /// unit until it refreshes, and then holds only the new one.
    #[test]
    fn an_idle_core_drops_the_unit_a_swap_replaced() {
        use nvs_config::tree::{Config, Opcache, Setting};
        let dir = nvs_repo::scratch("mounts-idle-core");
        let root = nvs_config::trust::canonical(&dir).expect("the scratch folder");
        let entry = root.join("index.nvs");
        std::fs::write(&entry, "<?nvs\necho \"one\\n\";\n").expect("the entry");
        let compiler = Arc::new(Compiler::new(&Config {
            opcache: Some(Opcache {
                validate: Some(Setting::Text("hash".to_owned())),
                revalidate_freq: Some(Setting::Text("0s".to_owned())),
                settle: Some(Setting::Text("0s".to_owned())),
                ..Opcache::default()
            }),
            ..Config::default()
        }));
        let written = entry.to_string_lossy().into_owned();
        drop(compiler.compiled(&written).expect("the entry compiles"));
        let first = compiler.standing_unit(&entry).expect("the first unit");
        let mounts = Arc::new(Mounts::new(vec![Mounted {
            prefix: "/".to_owned(),
            host: None,
            root: root.clone(),
            entry: entry.clone(),
            origin: None,
            captures: Vec::new(),
            block: 0,
            canonical: false,
            name: None,
            links: None,
        }]));
        let publish = published(snapshot(""));
        let serving = Local::new(Arc::clone(&mounts), Arc::clone(&compiler), 0, &publish);
        let idle = Local::new(mounts, Arc::clone(&compiler), 0, &publish);
        let holds = |local: &Local, unit: &Arc<Compiled>| {
            local
                .held()
                .iter()
                .flatten()
                .any(|held| Arc::ptr_eq(held, unit))
        };
        assert!(
            holds(&serving, &first) && holds(&idle, &first),
            "a core's slot was not filled from the first compile"
        );

        let rung = compiler.swaps().rings();
        std::fs::write(&entry, "<?nvs\necho \"two\\n\";\n").expect("the edit");
        compiler.revalidate();
        assert_eq!(
            compiler.swaps().rings(),
            rung + 1,
            "the swap did not ring the compiler's bell exactly once"
        );
        let second = compiler.standing_unit(&entry).expect("the edited unit");
        assert!(!Arc::ptr_eq(&first, &second), "the edit swapped nothing");

        let table = serving.table(0, &publish);
        let ran = serving
            .entry(&table, &table.mounts()[0], 0, &publish)
            .expect("the serving core's slot");
        assert!(
            matches!(&ran.unit, Ok(unit) if Arc::ptr_eq(unit, &second)),
            "the serving core did not run the edited unit"
        );
        assert!(
            holds(&idle, &first),
            "the idle core let its unit go before it refreshed"
        );
        idle.refresh(0, &publish);
        assert!(
            !holds(&idle, &first) && holds(&idle, &second),
            "the idle core still held the replaced unit after it refreshed"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
