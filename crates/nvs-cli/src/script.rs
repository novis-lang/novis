//! `nvs-cli`'s half of [`nvs_runtime::script`]: the path a `spawn script`
//! wrote, compiled into a [`Program`] an isolate can run.
//!
//! The seam's own module doc owns why the compiler is reached this way round
//! rather than from `nvs-host`. This file owns what only an implementor can
//! decide.
//!
//! # Decision: a relative path is anchored at the working directory
//!
//! Not at the entry file.
//! `rule:config/an-application-is-its-entry-file-path`
//! makes an application an entry-file path and says nothing about a child, so
//! there was a choice to make, and the working directory is the one a reader of
//! the program can already predict: it is what every other path a CLI program
//! writes is relative to — `require`'s spelling excepted, which `rule:statements/require-is-the-only-inclusion-construct`
//! resolves against the requiring file because a library has to move as a unit.
//! A `spawn script` target is not a library; it is a second program, named the
//! way the shell that started this one would name it. `examples/isolate.nvs`
//! is written against exactly this and says so in its own comment.
//!
//! # Decision: one unit per written path, swapped when its content moves
//!
//! `rule:security/isolate-shares-nothing`'s "an isolate shares immutable compiled code" is a property of this
//! cache and of nothing else — the seam hands over a Rust closure and has no opinion
//! about what is behind it. So a path is compiled once and every later isolate
//! over it runs the same pages, which is what makes spawning a child cheap
//! enough to be worth doing, until the file behind it changes.
//!
//! It is keyed by the path **as written**, so two spellings of one file compile
//! twice. Canonicalizing would buy the sharing back at the cost of a syscall on
//! every spawn and of a failure mode before the front end has run — and what a
//! program controls is its own text, which is the thing this key already is.
//!
//! **What it spends:** at most three compiled units per distinct written path —
//! the one in force, the one it replaced, so that undoing the last change is a
//! pointer swap and not a compile, and, while an edit does not compile, the
//! failure the next resolve of that same content is answered with — plus, per
//! unit, its key and its [`Trace`]. O(the program's text), never
//! O(isolates spawned) and never O(edits), per
//! `rule:programs/memory-priority` — and freed with
//! the resolver, which is a local of `nvs run` published through
//! [`nvs_runtime::script::scoped`] rather than leaked.
//!
//! **What a unit costs, measured.** On `apps/registry` (Windows, release,
//! `bun nv serve-mem --app registry --oks 30`), a finished unit keeps about
//! 10 MB of private memory: its code pages, its class tables, and about 143 KB
//! of heap the compile thread allocated for it. The JIT module's own heap, 5.9 MB
//! on that app, is freed when the unit is finished (`nvs_codegen`'s `JitPages`).
//! A compile also allocates about 22 MB for the front end and frees it when the
//! compile ends. Under `nvs serve` the units alive are these three, and none is
//! kept per edit or per request: each swap rings [`Compiler::swaps`], and every
//! core then reads its slots again and lets the replaced unit go
//! (`crate::serve::mounts`).
//!
//! A compile that fails keeps about 22 KB on that app: its message and its
//! [`Trace`], which the next failure of the path replaces. A compile that
//! panics keeps the same 22 KB and ends no thread (measured with the compile
//! thread's live-byte counter, on a compile made to panic in the lowering).
//! The private bytes of 25 panics in a row still rise by about 8 MB more
//! than 25 failures. A panic
//! stops in the lowering, after the whole front end ran, so its peak is
//! larger, and the heap keeps the freed pages. No byte stays live.
//!
//! # Decision: `rule:config/an-edit-reaches-the-next-request-without-a-restart`'s five steps, and the shared cache they make
//!
//! `rule:config/an-edit-reaches-the-next-request-without-a-restart`'s § *Decision* is implemented here whole, because this is the
//! tree's only in-memory unit table: a [`PathEntry`] holding the digest and the
//! stamp the last check observed, in front of a table keyed by
//! [`UnitKey`]`{ path, program_digest, probe_hash, env_hash }`. A request for a
//! path with a pointer is step 1 alone: a map lookup, and no file-system call.
//! [`Compiler::revalidate`] walks the other four for every pointer, on
//! [`watch`]'s thread once per `revalidate_freq`: `stat`, and re-read the
//! source only where the stamp cannot answer; wait until the program has been
//! quiet for `settle`; compile only content this table has not seen; move the
//! pointer on success; leave it alone on failure, and name the failure the
//! path's requests are answered with ([`PathEntry::failed`]). A path with no
//! pointer yet is walked by the request that names it, as a cold compile.
//!
//! **A unit is keyed on its whole program, which only a compile can name**, so
//! the table is addressed in two moves rather than one. A program is every file
//! its `require`/`autoload` graph reached, and
//! `rule:packaging/autoload-probes-fold-into-the-cache-key` adds the paths its
//! `autoload` resolution probed — the misses included, because a file appearing
//! *in front of* the one that was reached changes the answer without touching a
//! byte anything hashed. Both lists exist only once the front end has run.
//! [`Compiler::traces`] is the index that closes the circle: a resolve reads the
//! [`Trace`] recorded for this path's entry-file content and spells its key
//! with it — the whole-program digest and the probe digest — and a content
//! nothing here has compiled yet spells the entry file's own digest and
//! [`ProbeHash::unrecorded`]. The compile then publishes its unit under the key
//! its own trace gives. What the second move re-keys is the table entry, so a
//! cold path still costs one compile and not two.
//!
//! **Every path a trace names is revalidated like the entry file.** A check
//! looks at every file the compile read, under the same `validate`, every path it
//! looked for and did not find, and every path its `autoload` resolution
//! probed. Where one of them moved, the trace is no longer current, and that
//! sends the content to a compile, because the key it would be answered under
//! is now nobody's. That covers the edits no entry-file digest moves: an edit
//! to a `require`d file, and writing `src/Thing.nvs` where `App\Thing` resolves
//! through `vendor/compat/Thing.nvs`. One entry-file content can have a trace
//! for each unit the table keeps, and a check that finds the current one moved
//! looks at the others before it gives up, so undoing an edit to a `require`d
//! file finds the unit compiled before it.
//!
//! **A failed compile records a trace too.** The front end reports what it read
//! and missed however it ends, so a broken `require`d file, or a deleted one,
//! is watched like any other, and the edit that fixes it reaches the next
//! resolve. Without that trace the failure would stay keyed to an entry file
//! that never changes.
//!
//! **A reader never waits behind a compile.** Both maps are [`RwLock`]s: a
//! resolve that hits takes the read half and contends with nothing, and the
//! write half is taken for a single `insert` *after* the front end and the
//! backend have already finished. **Neither guard is ever held across a
//! compile**, which is what makes step 3 re-entrant — the program being
//! compiled may itself `spawn script` back into this resolver — and is the
//! whole of what keeps a serving core free where that rule keeps a thread free
//! with a compile pool.
//!
//! **A compile is single-flighted, so the fleet pays for one.** That rule
//! specifies a `Compiling`/`Ready`/`Failed` broadcast every racing caller waits
//! on, and [`CompileState`] holds all three. The caller that claims a content's
//! key under the write guard is the one that compiles it; every caller that
//! arrives while that runs finds the [`Flight`] it left in the table, waits on
//! that, and is then answered out of the table like any other hit. This is what
//! makes single-flight compilation a claim about the fleet rather than
//! about one core, and why
//! [`Compiler::compiles`] counts contents rather than workers.
//!
//! **A cold compile runs off the core, and a waiter on a core parks.** On a
//! core, [`Compiler::unit`] reads the entry file as one job on the core's
//! blocking pool, makes the claim on the core, and hands the compile of the
//! caller that claims it to the pool as a second job, charged to the process
//! and not to the request. A caller behind that flight, or behind the gate of
//! request compiles ([`Compiler::requested`]), parks on its core with a
//! `RemoteWake` the landing or the freed place fires. So the core runs its other
//! tasks meanwhile, and a storm of requests to one cold program holds one pool
//! thread, the compile's. Off a core, as under `nvs run` and the background
//! check, the same steps run on the calling thread, and a waiter sleeps on a
//! condition variable. Neither map's guard is held across a wait, so nothing
//! else this cache answers waits behind a flight.
//!
//! **What it spends:** one mutex and one condition variable per compile in
//! flight, dropped with the entry that compile's result replaces —
//! O(contents being compiled right now), which the cores bound, and never
//! O(requests waiting behind one). One `RemoteWake` per caller parked on a
//! core, freed when it is woken, and two hand-offs per cold compile against a
//! compile of seconds.
//!
//! Step 4 races on the same terms: [`Compiler::advance`] publishes only where
//! the pointer still names what the resolve read on its way in, so the slower
//! of two revalidations cannot roll the fresher one back. Two revalidations
//! that observed *different* content are two compiles by definition, and the
//! loser's [`Compiler::record`] can still sweep the winner's entry out of the
//! unit table on the way past, costing the next resolve of that path one
//! recompile. What holds however a resolve arrives is the cheaper half of the
//! same claim: one landing on content that has already failed is answered from
//! the table rather than compiled again.
//!
//! **A `Ready` entry is one unit, published rather than copied.** [`Compiled`]
//! holds an [`Arc`] of an [`nvs_codegen::Unit`], and that `Unit` is [`Send`]
//! and [`Sync`] for the reasons its own type doc states, so every core
//! resolving the same content reads the pointer this cache published instead
//! of compiling the file for itself. That is what turns the locks above from
//! the shape of a shared cache into one: nothing in an entry is thread-affine,
//! and what a resolve hands back is a clone of the published pointer.
//!
//! **Every worker publishes to and reads from one of these.** `crate::serve`
//! builds it before it binds anything and hands each core it spawns a clone of
//! the [`Arc`], so the sharing above is what a served request actually reaches
//! rather than a shape only this module's own tests exercise.
//!
//! **A failure renders its spans once.** The front end writes diagnostics to
//! standard error as it compiles (see [`Resolver::resolve`]), so the resolve
//! that reached a broken edit is the one that printed it; a later resolve of
//! the same content gets the one-line summary out of the table. That is what
//! step 5's shared `Failed` entry means, and it is the difference between a
//! request storm against a broken file costing one compile and costing one per
//! request.
//!
//! This is also the mechanism
//! `rule:concurrency/connection-bounds-are-finite`'s
//! second bullet is a statement about. The swap is a write to the *table*: a
//! [`Program`] already handed out owns its unit's pages through its own `Arc`,
//! so a connection isolate runs to completion on the code it began with while
//! the next resolve of that path hands the new unit to whoever asks next.
//!

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock, Weak};
use std::time::{Duration, SystemTime};

use nvs_config::cache::{
    Digest, EnvHash, ProbeHash, Revalidation, UnitKey, Validate, content_hash, discovery_hash,
    env_hash,
};
use nvs_config::tree::Config;
use nvs_host::debug::{DebugFunction, DebugUnit, DebugVariable, Debugger, SiteLine, VariableType};
use nvs_host::{PastWallTime, RemoteWake, Waiting};
use nvs_runtime::script::{Prepared, Program, Resolver};
use nvs_runtime::{Ctx, Value};
use parking_lot::{Condvar, Mutex, RwLock, RwLockReadGuard, RwLockWriteGuard};

/// One compiled unit, and the one compile product a *caller* of this cache
/// still needs beside it.
///
/// `rule:routing/matched-once-before-the-handler`'s table is not something the unit's code can be asked for: it
/// is matched against **before** any of that code runs, by the door, so it has
/// to be reachable without running the program. Holding it here is what makes
/// "the compiled unit's route table" a thing the server can have — the cache
/// that already answers "which unit serves this file" is the one place both
/// halves of that answer exist.
#[derive(Debug)]
pub(crate) struct Compiled {
    /// The unit itself, whose `Arc` is what keeps its pages mapped and what
    /// lets one compile of them serve every core.
    unit: Arc<nvs_codegen::Unit>,
    /// The routes it declared, already crossed into the runtime's own shape.
    /// Empty for a program with no `#[Route]`, which is `rule:routing/table-is-opt-in`'s opt-in
    /// rule and is one case rather than an `Option`'s two.
    routes: Arc<nvs_runtime::routes::Routes>,
    /// `rule:programs/program-id`'s identity of the program this unit is,
    /// computed once here, where the resolved graph and the environment digest
    /// are both in hand. Every context [`program_over`] arms shares it, so a
    /// served request and a spawned child read the same 64 bytes. A reload
    /// that moves the environment drops the unit and compiles a new one, so
    /// the id follows the swap with nothing else to update.
    id: Arc<str>,
    /// The extension set this unit was typed against, where it calls a class of that set. Every
    /// context [`program_over`] arms has it, so a request that calls first after a reload still
    /// reaches a component with the signature this code was compiled for (`crate::extensions`).
    ///
    /// **Memory:** it keeps that set's components for as long as the unit or a request on it lives.
    extensions: Option<Arc<nvs_ext::load::Set>>,
    /// The debug session this unit was compiled for, and its sites, lines and
    /// functions. Every context [`program_over`] arms is attached to the
    /// session with this unit, so a request stops at the sites of the unit it
    /// runs. `None` for a compiler without the debug switch.
    debug: Option<(Debugger, Arc<DebugUnit>)>,
    /// A zeroed coverage table of this unit's shape, located by file and line, which
    /// [`program_over`] copies for each development request it runs. `None` for a compiler that
    /// does not count ([`Compiler::counting`]).
    coverage: Option<nvs_runtime::StmtHits>,
    /// The unit's query site table, which every context [`program_over`] arms shares, so a traced
    /// query names the file and line of its call.
    query_sites: Arc<nvs_runtime::QuerySites>,
    /// The unit's copy site table, which every context [`program_over`] arms shares, so a
    /// recorded request counts its copies by site.
    copy_sites: Arc<nvs_runtime::CopySites>,
    /// The functions the compile that built this unit compiled and reused, which the
    /// `program reloaded` record carries.
    work: crate::cache::Work,
    /// How many files' bodies the compile that built this unit checked, which the
    /// `program reloaded` record carries.
    checked: usize,
    /// How many source files the compile that built this unit lowered, which the
    /// `program reloaded` record carries: every file of the program, because the
    /// lowering runs over the whole program.
    lowered: usize,
    /// The store writes the compile that built this unit owes, made once the
    /// unit serves ([`Compiler::store_after_swap`]). `None` once made, and for
    /// a unit that owes none.
    pending: Mutex<Option<crate::cache::Pending>>,
    /// The record of each file the compile checked, written once the unit serves
    /// beside [`Self::pending`]. `None` once written, and where no file was checked.
    records: Mutex<Option<crate::cache::record::Records>>,
    /// The program's manifest, encoded and written once the unit serves beside
    /// [`Self::pending`] ([`crate::whole`]). `None` once written, and where the compile
    /// writes none.
    manifest: Mutex<Option<OwedManifest>>,
    /// The code and lowering the compile that built this unit started from, which the unit's
    /// own kept code replaced. Freed after the swap beside [`Self::pending`], so the compile
    /// does not wait for the free. `None` once freed, and where nothing was kept.
    ///
    /// **Memory:** the last compile's kept code, until the writes after the swap. One per
    /// compile in flight, freed with the unit where it never serves.
    replaced: Mutex<Option<Arc<crate::cache::Kept>>>,
    /// Whether this unit came from the program's manifest, with no file parsed, checked or
    /// lowered ([`Whole::Hit`]), or from a compile that read no manifest it could use
    /// ([`Whole::Miss`], with why). `None` where the compiler reads no manifest. A server's
    /// `program loaded` record carries it.
    whole: Option<Whole>,
    /// The compile's own file-system, parse and store work, counted on the thread that ran it
    /// ([`nvs_diagnostics::work::counted`]), which the `program loaded` and `program reloaded`
    /// records carry. The store writes made after the swap are added where no `program stored`
    /// record carries them ([`Compiler::store_after_swap`]). Cost: eleven words per unit.
    files: Mutex<nvs_diagnostics::work::FileWork>,
    /// Set by each program built over this unit ([`program_over`]), and cleared by the compile
    /// check's thread, which reads it to unload a program nobody used for the long idle
    /// ([`Compiler::unload_unused`]). A request reads it and writes it only where it is clear,
    /// so a unit in use is written once per pass of that thread, not once per request.
    ///
    /// **What it costs:** one byte per unit, and one relaxed load per request. No clock read and
    /// no lock on the request path.
    used: AtomicBool,
    /// Whether this unit's swap was logged. A watcher's pass and an `nvs reload` that joined
    /// its compile find the same swap, and only the first logs it
    /// ([`Compiler::first_report`]). Cost: one byte per unit.
    reported: AtomicBool,
}

/// The copy site table of `program`, whose files `map` has: one row per copy the ownership pass
/// the program counts, by the id its compiled `CopyCount` passes, which is the site's index in
/// [`nvs_ir::Program::copy_site_rows`] plus one. A row whose file `map` does not have is skipped,
/// so the ids stay in step. Built once per compiled program and shared by every context that runs
/// it.
///
/// **What it spends:** one row per kept copy, and the hex of each file's text hash, which the read
/// already made, at compile time and never on the request path.
pub(crate) fn copy_sites(
    program: &nvs_ir::Program,
    map: &nvs_diagnostics::SourceMap,
) -> Arc<nvs_runtime::CopySites> {
    copy_sites_from(&copy_site_rows(program, map))
}

/// One located copy site: its file, its line, the hash of the file's text and why the copy is
/// kept.
pub(crate) type CopyRow = (String, u32, String, nvs_ir::copies::Reason);

/// Each row of [`copy_sites`]' table, by site id, and `None` for a site whose file `map` does
/// not have. A program's manifest stores these, so a start that lowers nothing builds the same
/// table ([`copy_sites_from`]).
pub(crate) fn copy_site_rows(
    program: &nvs_ir::Program,
    map: &nvs_diagnostics::SourceMap,
) -> Vec<Option<CopyRow>> {
    // `copy_table` keeps the rows' order and leaves out a row whose file is not in `map`, so
    // walking both together finds each copy's located row, or none.
    let mut located = program.copy_table(map).into_iter().peekable();
    let rows: Vec<_> = program
        .copies
        .iter()
        .map(|copy| located.next_if(|row| row.span == copy.span && row.reason == copy.reason))
        .collect();
    // Compiled code numbers its sites in function order, which is not the table's order.
    program
        .copy_site_rows()
        .into_iter()
        .map(|site| {
            let row = usize::try_from(site)
                .ok()
                .and_then(|site| site.checked_sub(1))
                .and_then(|at| rows.get(at)?.as_ref())?;
            Some((
                row.file.clone(),
                row.line,
                row.text_hash.clone(),
                row.reason,
            ))
        })
        .collect()
}

/// The copy site table of `rows`, which [`copy_site_rows`] gave.
pub(crate) fn copy_sites_from(rows: &[Option<CopyRow>]) -> Arc<nvs_runtime::CopySites> {
    let mut sites = nvs_runtime::CopySites::new();
    for row in rows {
        match row {
            Some((file, line, hash, reason)) => sites.push(file, *line, hash, reason.name()),
            None => sites.skip(),
        }
    }
    Arc::new(sites)
}

/// The query site table of `program`, whose files `map` has
/// (`rule:observability/a-query-span-names-its-call-site`). Built once per compiled program and
/// shared by every context that runs it.
///
/// **What it spends:** one row per `Core\Db` call that sends a statement, and the hex of each
/// file's text hash, which the read already made, at compile time and never on the request path.
pub(crate) fn query_sites(
    program: &nvs_ir::Program,
    map: &nvs_diagnostics::SourceMap,
) -> Arc<nvs_runtime::QuerySites> {
    query_sites_from(&query_site_rows(program, map))
}

/// Each row of [`query_sites`]' table, by site id: the file, the line and the hash of the
/// file's text. A program's manifest stores these ([`query_sites_from`]).
pub(crate) fn query_site_rows(
    program: &nvs_ir::Program,
    map: &nvs_diagnostics::SourceMap,
) -> Vec<(String, u32, String)> {
    program
        .query_site_table(map)
        .into_iter()
        .map(|site| (site.file, site.line, site.text_hash))
        .collect()
}

/// The query site table of `rows`, which [`query_site_rows`] gave.
pub(crate) fn query_sites_from(rows: &[(String, u32, String)]) -> Arc<nvs_runtime::QuerySites> {
    let mut sites = nvs_runtime::QuerySites::new();
    for (file, line, hash) in rows {
        sites.push(file, *line, hash);
    }
    Arc::new(sites)
}

/// What one written path resolved to last, and when that was checked: the
/// pointer an edit swaps in
/// `rule:config/an-edit-reaches-the-next-request-without-a-restart`.
///
/// Copied out of the map rather than read under a guard held across the `stat`
/// and the compile below it, which is why every field is [`Copy`]: a guard
/// spanning a front-end run would deadlock against the `spawn script` that run
/// may itself perform.
///
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct PathEntry {
    /// The unit in force: the digest of the entry-file content this path last
    /// *compiled* to, and the two key fields that compile's [`Trace`] gave.
    unit: Generation,
    /// The unit in force before [`Self::unit`], which the table keeps beside
    /// it so that undoing the last change is a pointer swap and not a compile.
    /// `None` until the pointer has moved once.
    replaced: Option<Generation>,
    /// The failure a request of this path is answered with instead of
    /// [`Self::unit`], while the disk holds a program that does not compile
    /// (`rule:config/a-broken-edit-fails-the-requests-that-resolve-it`).
    /// `None` again once the pointer moves.
    failed: Option<Generation>,
    /// What `validate = "mtime"` compares against, and `None` where the file
    /// system answered with neither — a path whose stamp cannot be read is
    /// re-hashed rather than trusted. Always the stamp [`Self::unit`]'s
    /// content was observed with.
    stamp: Option<Stamp>,
}

impl PathEntry {
    /// What a request of this path is answered with: the failure, while there
    /// is one, and otherwise the unit in force.
    fn serving(&self) -> Generation {
        self.failed.unwrap_or(self.unit)
    }
}

/// One compiled program of one path: the entry file's digest, and the
/// whole-program digest and probe digest its [`Trace`] gave. With the path and
/// the environment it is a [`UnitKey`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Generation {
    content: Digest,
    program: Digest,
    probes: ProbeHash,
}

/// The traces [`Compiler::traces`] keeps for one path at one entry-file
/// content, and which of them that content is answered under now.
///
/// There can be more than one because the entry file is not the whole
/// program: an edit to a `require`d file and its revert leave the entry file's
/// digest where it was, and each of the two programs has a trace of its own.
#[derive(Debug, Default)]
struct Traced {
    /// The program digest and probe digest of the trace that still describes
    /// the disk, and `None` where the last check found every trace here moved.
    current: Option<(Digest, ProbeHash)>,
    /// The program digest and probe digest of the trace the last compile here
    /// recorded, kept where a check found it moved. A second look before the
    /// next compile still checks that trace's probes, missed paths and
    /// listings for the kept walk ([`Observed::outside_held`]).
    last: Option<(Digest, ProbeHash)>,
    traces: Vec<Trace>,
}

/// One stamp to keep per file, or per listed directory, in order.
type Stamps = Vec<Option<Stamp>>;

/// The newest modification time among the stamps one check of a trace took
/// ([`describes_the_disk`]). The settle wait reads it, so a check `stat`s each
/// file once. `whole` is false where the check stopped before it `stat`ed
/// every path, and the wait then takes its own stamps.
///
/// A stamp later than the moment it was read is left out. The clock that
/// wrote it is not this one, and holding a change back until that moment
/// could hold it for as long as the two clocks disagree.
#[derive(Clone, Copy, Debug)]
struct Sweep {
    newest: Option<SystemTime>,
    whole: bool,
}

impl Default for Sweep {
    fn default() -> Self {
        Self {
            newest: None,
            whole: true,
        }
    }
}

/// What one look at a trace keeps besides its verdict: the newest stamp it took,
/// and, for a server's round, the hash each file was confirmed to hold
/// ([`describes_the_disk`]).
struct Seen<'a> {
    sweep: &'a mut Sweep,
    confirmed: Option<&'a mut nvs_lsp::graph::Confirmed>,
    /// Set to whether every probe, missed path and listed directory of the
    /// trace was found as it was, for the program's current trace. A compile
    /// may then take its kept walk ([`Observed::outside_held`]).
    held: Option<&'a mut bool>,
    /// For a server's round, the stamp each confirmed file had, every path confirmed
    /// empty, and every probe answer that held ([`Known`]).
    known: Option<&'a mut Known>,
}

/// What a server's round confirmed besides each file's hash: the stamp of the text
/// each confirmed file holds, every path it found nothing at, and every probe
/// answer that held. A background compile takes its doc tags' digests and its
/// probe answers from here, so it `stat`s none of them ([`looks`]): the compare
/// after the compile `stat`s each again ([`Compiler::moved`]).
///
/// A later trace of the same look takes each of these as found too
/// ([`Seen::found`]), so a path two traces share is looked at once.
///
/// **What it spends:** per round, one path and one stamp per confirmed file, and
/// one path per missed path and per probe, freed with the round. Under
/// `validate = "hash"`, one path more per file confirmed by its stamp alone.
#[derive(Debug, Default)]
struct Known {
    stamps: HashMap<PathBuf, Stamp>,
    missing: HashSet<PathBuf>,
    answers: HashMap<PathBuf, bool>,
    /// Under `validate = "hash"`, each file confirmed by an unmoved stamp and not
    /// read: a later trace of the same look reads it ([`Seen::found`]).
    unread: HashSet<PathBuf>,
    /// Each file the look read and found moved: its text, the stamp taken
    /// before the read, and the text's hash. The compile takes the text from
    /// here, so a moved file is read and hashed once per round
    /// ([`Compiler::compile`]). A later trace of the same look compares its
    /// digest with this hash and reads nothing. **What it spends:** one copy of
    /// each moved file's text, per round, which the program's session keeps.
    fresh: HashMap<PathBuf, Fresh>,
}

/// A file a server's look read and found moved ([`Known::fresh`]).
#[derive(Debug)]
struct Fresh {
    text: String,
    stamp: Stamp,
    hash: Digest,
}

impl Seen<'_> {
    /// A look with no confirmed hashes to keep.
    fn sweep(sweep: &mut Sweep) -> Seen<'_> {
        Seen {
            sweep,
            confirmed: None,
            held: None,
            known: None,
        }
    }

    /// Records that the file of `read` still holds the text its digest names, at
    /// `stamp`, or that nothing is still there.
    fn confirm(&mut self, read: &Read, stamp: Option<Stamp>) {
        if let (Some(confirmed), Some(digest)) = (self.confirmed.as_deref_mut(), read.digest) {
            confirmed.insert(read.path.clone(), *digest.as_bytes());
        }
        let Some(known) = self.known.as_deref_mut() else {
            return;
        };
        match (read.digest, stamp) {
            (None, _) => {
                known.missing.insert(read.path.clone());
            }
            (Some(_), Some(stamp)) => {
                known.stamps.insert(read.path.clone(), stamp);
            }
            (Some(_), None) => {}
        }
    }

    /// What this look already found at the path of `read`: `Some` with the stamp
    /// it confirmed where an earlier trace of the look found the same digest
    /// there, or found nothing where `read` found nothing. `None` where the look
    /// has not confirmed that, and under `validate = "hash"` where only a stamp
    /// confirmed it.
    fn found(&self, read: &Read) -> Option<Option<Stamp>> {
        let known = self.known.as_deref()?;
        match read.digest {
            None => known.missing.contains(&read.path).then_some(None),
            Some(digest) => {
                let confirmed = self.confirmed.as_deref()?;
                (confirmed.get(&read.path) == Some(digest.as_bytes())
                    && !known.unread.contains(&read.path))
                .then(|| known.stamps.get(&read.path).copied())
            }
        }
    }

    /// Whether an earlier trace of this look found the probe of `probed` giving
    /// `existed`.
    fn probed(&self, probed: &Path, existed: bool) -> bool {
        self.known
            .as_deref()
            .is_some_and(|known| known.answers.get(probed) == Some(&existed))
    }

    /// Records that the file of `read` was confirmed by its stamp alone, under
    /// `validate = "hash"`.
    fn unread(&mut self, read: &Read) {
        if let Some(known) = self.known.as_deref_mut() {
            known.unread.insert(read.path.clone());
        }
    }

    /// The hash of the text this look already read at `path` and found moved.
    fn fresh_hash(&self, path: &Path) -> Option<Digest> {
        let known = self.known.as_deref()?;
        known.fresh.get(path).map(|fresh| fresh.hash)
    }

    /// Keeps `bytes`, read at `path` after its stamp was `stamp`, for the
    /// compile of a server's round. A file with no stamp or a text that is not
    /// UTF-8 is not kept, and the compile reads it.
    fn fresh(&mut self, path: &Path, stamp: Option<Stamp>, bytes: Vec<u8>, hash: Digest) {
        let Some(known) = self.known.as_deref_mut() else {
            return;
        };
        if let (Some(stamp), Ok(text)) = (stamp, String::from_utf8(bytes)) {
            known
                .fresh
                .insert(path.to_path_buf(), Fresh { text, stamp, hash });
        }
    }

    /// Records every answer of `answers`, which all held.
    fn answered(&mut self, answers: &[(PathBuf, bool)]) {
        if let Some(known) = self.known.as_deref_mut() {
            known.answers.extend(answers.iter().cloned());
        }
    }
}

/// The files and listed directories of the trace a narrowed pass looks at, by
/// path, which every other trace of the same content is compared with
/// ([`describes_the_disk`]). Built once per look, and only where that trace
/// moved. Cost: two maps of one entry per path of the trace, freed with the
/// look.
struct Basis<'a> {
    files: HashMap<&'a Path, &'a Read>,
    listed: HashMap<&'a Path, &'a Listed>,
}

impl<'a> Basis<'a> {
    fn of(trace: &'a Trace) -> Self {
        Self {
            files: trace
                .files
                .iter()
                .map(|read| (read.path.as_path(), read))
                .collect(),
            listed: trace
                .listed
                .iter()
                .map(|listed| (listed.dir.as_path(), listed))
                .collect(),
        }
    }
}

/// What the watcher's events named since the last pass ([`Compiler::narrowed`]).
#[derive(Debug, Default)]
struct Hinted {
    /// An event that counts arrived.
    evented: bool,
    /// An event named every program: a rescan or an error of the watch.
    every: bool,
    /// The entry paths of the programs the events named, and of the programs a
    /// pass held back for `settle`.
    named: HashSet<PathBuf>,
    /// The paths the events named, as the traces spell them
    /// ([`crate::watcher::Woke::paths`]). A pass that holds a program back for
    /// `settle` puts its paths back, so the pass timed for that wait looks at
    /// them and no others.
    paths: HashSet<PathBuf>,
    /// A pass held a program back for `settle`, so the next pass is narrowed
    /// as the one an event started.
    held: bool,
    /// When a pass last looked at every program. The compiler's start counts:
    /// a program loaded since then has stamps its own compile took.
    whole: Option<std::time::Instant>,
}

/// What a pass a watcher event started looks at ([`Compiler::narrowed`]): the
/// programs the events named, and the paths they named, which are the only ones
/// it `stat`s in each program's current trace before the compile.
#[derive(Debug, Default)]
struct Narrowed {
    programs: HashSet<PathBuf>,
    paths: HashSet<PathBuf>,
}

/// Stops every background compile of `path` in `units` under a key other than
/// `keep`, at its next stop point ([`Compiler::want_for`]).
fn stop_compiles(
    units: &RwLock<HashMap<UnitKey, CompileState>>,
    path: &Path,
    keep: Option<&UnitKey>,
) {
    for (key, state) in shared(units).iter() {
        if let CompileState::Compiling(flight) = state
            && key.path() == path
            && Some(key) != keep
        {
            flight.stopped.store(true, Ordering::Relaxed);
        }
    }
}

impl Sweep {
    /// Folds in `stamp`, taken during a check that began at `checked`.
    fn saw(&mut self, stamp: Option<Stamp>, checked: SystemTime) {
        let Some(modified) = stamp.map(|stamp| stamp.modified) else {
            return;
        };
        // Only a stamp past the check's start can be in the future, so only
        // that one reads the clock again.
        if modified > checked && modified > SystemTime::now() {
            return;
        }
        self.newest = self.newest.max(Some(modified));
    }

    /// How long until `newest` has been quiet for `settle` at `now`, and
    /// `None` where it already has.
    fn wait(newest: Option<SystemTime>, settle: Duration, now: SystemTime) -> Option<Duration> {
        (newest? + settle)
            .duration_since(now)
            .ok()
            .filter(|wait| !wait.is_zero())
    }
}

/// What a resolve gives its caller: the compiled unit itself, or the one-line
/// summary of why it did not compile. A caller builds its program from the unit
/// ([`Compiled::program`]), so a holder of the unit needs no second lookup.
type Answer = Result<Arc<Compiled>, String>;

/// The `mtime`/size pair `rule:config/an-edit-reaches-the-next-request-without-a-restart` calls the cheap
/// pre-filter: enough to say a file did *not* change, never enough to say what
/// it now holds.
///
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Stamp {
    modified: SystemTime,
    len: u64,
}

impl From<nvs_diagnostics::Stamp> for Stamp {
    fn from(stamp: nvs_diagnostics::Stamp) -> Self {
        Self {
            modified: stamp.modified(),
            len: stamp.size(),
        }
    }
}

/// What one compile of one entry-file content read: the two key fields only it
/// could produce, and the paths a later resolve checks again.
///
/// A failed compile has one too, built from what the front end read before it
/// stopped, so that the edit fixing it is noticed.
///
/// **What it spends:** per unit, one path, one stamp and one digest for each
/// file the program read or missed, one path and one bool for each `autoload`
/// probe, and one path, one stamp and the listed names for each directory a
/// discovery scan listed. O(the program's files), never O(edits).
#[derive(Clone, Debug)]
struct Trace {
    /// The whole-program digest the unit is published under: the on-disk
    /// artifact cache's [`crate::cache::program_digest`] for a compile that
    /// reached the backend, and [`failed_program`]'s fold for one that did not.
    program: Digest,
    /// The other key field, [`discovery_hash`] over the probed paths and the
    /// listings below.
    probes: ProbeHash,
    /// Every path the `autoload` resolution probed, in probe order, with
    /// whether it existed
    /// (`rule:packaging/autoload-probes-fold-into-the-cache-key`).
    ///
    /// The bool is the **negative entry**, and it is the whole point of keeping
    /// the misses: a path probed and not found is what says the answer was a
    /// question, so a file created there later resolves differently with no
    /// file that was compiled having changed. A path that *was* found is kept
    /// on the same terms, because a deletion moves the answer to the next root
    /// just as an addition moves it to the earlier one.
    ///
    /// **The answers are taken as the front end returns**, not as it probed,
    /// so a file created between the probe and the end of that compile is
    /// recorded as having been there, and the unit stands until something else
    /// moves.
    answers: Vec<(PathBuf, bool)>,
    /// Every file the program read other than the entry file, which
    /// [`Compiler::paths`] already watches, and every path it looked for and
    /// did not find.
    files: Vec<Read>,
    /// Every directory a discovery scan listed
    /// (`rule:packaging/autoload-probes-fold-into-the-cache-key`): a
    /// glob's base, and every directory a `Core\Program::classes` scan walked.
    listed: Vec<Listed>,
    /// Every path below the entry that led through a link. The paths above are the ones it led
    /// to, which a switched link does not move, so each is resolved again by every check. It
    /// costs one resolve per such path, and nothing for a program without links.
    links: Vec<nvs_diagnostics::Link>,
    /// The entry file's path through every symlink and junction ([`real_path`]),
    /// which is the path the compile read the program through. Where the entry
    /// path resolves to another one now, a `current` link was switched, and the
    /// trace no longer describes the disk whatever the files behind it hold.
    /// `None` for an entry that exists only in memory, which no link can move.
    real: Option<PathBuf>,
}

/// One directory a discovery scan listed, and what it held.
#[derive(Clone, Debug)]
struct Listed {
    dir: PathBuf,
    /// What `validate = "mtime"` compares against, with [`Read::stamp`]'s
    /// meaning: `None` re-lists the directory on the next check.
    stamp: Option<Stamp>,
    /// [`nvs_hir::autoload::listed_names`] as the compile saw it. A directory
    /// is re-listed when its stamp moves, and only a change here moves the
    /// unit, so a file the scan passes over recompiles nothing.
    names: Option<Vec<String>>,
}

/// One file a compile read, or one path it looked for and found nothing at.
#[derive(Clone, Debug)]
struct Read {
    path: PathBuf,
    /// What `validate = "mtime"` compares against. `None` means the next check
    /// re-reads the file: its stamp could not be read, or it was taken too
    /// close to the read to vouch for it ([`vouching`]).
    stamp: Option<Stamp>,
    /// The digest of the text the compile read, and `None` for a path it found
    /// nothing at.
    digest: Option<Digest>,
    /// The stamp the file had when the text the compile used was read, where
    /// the compile's map keeps texts. A kept text may have been read in an
    /// earlier round, so a stamp that is not this one never vouches for it
    /// ([`Compiler::moved`], [`looks`]).
    used: Option<Stamp>,
}

/// `rule:config/an-edit-reaches-the-next-request-without-a-restart` step 3's state machine, whole.
///
#[derive(Debug)]
enum CompileState {
    /// A compile of this content that some caller is running now, and the thing
    /// every other caller of it waits on instead of running a second one.
    Compiling(Arc<Flight>),
    /// The unit, and the route table beside it — one pointer, which is what
    /// every core resolving this content is handed a clone of.
    Ready(Arc<Compiled>),
    /// What this content failed with, kept so that every later resolve
    /// landing on the same [`UnitKey`] is answered rather than recompiled.
    Failed(Failure),
}

/// A compile that failed: the one-line summary a request of it is answered
/// with, and the first error its front end reported, which a reload's reply
/// names (`crate::reload_endpoint`). `first` is `None` where no error had a
/// place in a file: an unreadable entry file, a backend error or a panic.
///
/// Cost: one message and one file name more per failed content.
#[derive(Debug)]
struct Failure {
    message: String,
    first: Option<crate::Located>,
}

/// What [`Compiler::revalidate_now`] found for one loaded program.
#[derive(Debug)]
#[expect(
    clippy::large_enum_variant,
    reason = "one value per loaded program per round, moved once into its record; a box would \
              add an allocation per swap and save no copy"
)]
pub(crate) enum Rechecked {
    /// The path serves a new unit now, and `program` is its whole-program
    /// digest. `checked` counts the files whose bodies the compile that built
    /// it checked, `lowered` the files it lowered, `emitted` the functions
    /// whose Cranelift IR it built, `compiled` and `reused` the functions it
    /// compiled and took without a compile, `placed` the bytes of code it
    /// mapped, and `written` the source-file entries it stores after the swap.
    /// `probed` counts the store entries it asked the disk about, and `held`
    /// the source files whose lowered IR the process holds once it swapped.
    /// `units` and `traces` are the entries the unit table and its
    /// trace index hold once it swapped, every path's together: a count that
    /// grows with edits is a leak, and a test outside the process reads it.
    /// `traced` is how many paths the unit's trace names, which the compare
    /// before the swap `stat`s once each ([`Compiler::traced_paths`]).
    /// `interner`, `settled` and `rebuilds` are the kept front-end session's
    /// type interner size, its size at its first settle, and how many times it
    /// was dropped for reaching twice that, all `0` without `incremental`.
    /// `editing` is how many files of that graph keep their trivia and syntax
    /// index, which no reload reads, so it is `0`. `files` is the compile's own
    /// file-system, parse and store work through its swap
    /// ([`nvs_diagnostics::work`]), and `placed_files` the source files whose
    /// code it placed.
    Swapped {
        files: nvs_diagnostics::work::FileWork,
        placed_files: usize,
        interner: usize,
        settled: usize,
        rebuilds: usize,
        editing: usize,
        entry: PathBuf,
        program: Digest,
        checked: usize,
        lowered: usize,
        emitted: usize,
        compiled: usize,
        reused: usize,
        descriptors: usize,
        placed: usize,
        code: usize,
        shared: usize,
        written: usize,
        probed: usize,
        held: usize,
        units: usize,
        traces: usize,
        traced: usize,
    },
    /// The program on disk does not compile, and a request of the path fails
    /// with `message`. `first` is its first error, where it has a place in a
    /// file.
    Failed {
        entry: PathBuf,
        message: String,
        first: Option<crate::Located>,
    },
}

/// What a background compile started under: the process's `wanted` generation
/// when it started, and its own flight. Every `nvs reload` moves the
/// generation, which stops every background compile. A change the timed check
/// finds in one program stops that program's flights alone
/// ([`Compiler::want_for`]). A request's compile has none, and never stops.
#[derive(Clone, Copy)]
struct Under<'a> {
    at: u64,
    flight: &'a Arc<Flight>,
}

/// Whether `wanted` moved since a compile recorded `under`, or a change to its
/// own program stopped its flight, which is [`Compiler::outdated`]. A compile
/// with no `under` is a request's, and is never outdated.
fn outdated_at(wanted: &AtomicU64, under: Option<Under<'_>>) -> bool {
    under.is_some_and(|under| {
        wanted.load(Ordering::Relaxed) != under.at || under.flight.stopped.load(Ordering::Relaxed)
    })
}

/// How many compiles requests may run at once in one [`Compiler`]
/// ([`Compiler::requested`]).
const REQUEST_COMPILES: usize = 2;

/// How many times one [`Compiler::revalidate`] pass takes a program whose
/// compile the compare before the swap threw away. A tree that keeps moving
/// past it waits for the next pass, so one busy program never holds the
/// watcher's thread. Each try is one look and one compile, on no request's path.
const RETAKES: usize = 3;

/// Held by [`Compiler::after_reply`]'s work, so two reloads' store writes and
/// rewatches run one after the other.
static AFTER: Mutex<()> = parking_lot::const_mutex(());

/// The gate a compile a request starts passes through ([`Compiler::requested`]):
/// at most [`REQUEST_COMPILES`] run, and every other one waits for a place.
///
/// A caller on a core parks for its place, so it holds neither its core nor a
/// thread of the core's blocking pool. Its wake waits in [`GateState::parked`],
/// and each place given back wakes the first one. A caller off a core waits on
/// [`Self::frees`].
#[derive(Debug, Default)]
struct Gate {
    state: Mutex<GateState>,
    frees: Condvar,
}

/// How many compiles hold a place in a [`Gate`], and how many wait for one.
#[derive(Debug, Default)]
struct GateState {
    running: usize,
    waiting: usize,
    /// The wake of each caller parked on a core for a place, first come first,
    /// beside the ticket that caller reads to tell whether it is still queued.
    /// **What it spends:** one entry per parked caller, freed when a place
    /// wakes it or the caller takes one.
    parked: VecDeque<(u64, RemoteWake)>,
    /// The ticket the next parked caller takes.
    tickets: u64,
}

impl Gate {
    /// Waits for a place, and holds it until the returned guard is dropped,
    /// on every way out of the compile, a panic included.
    fn enter(&self) -> InGate<'_> {
        self.acquire();
        InGate::Here(self)
    }

    /// Waits for a place and takes it. [`InGate`] gives it back with
    /// [`Self::leave`] when it is dropped. On a core the caller parks.
    fn acquire(&self) {
        let mut state = self.state.lock();
        state.waiting += 1;
        let mut ticket: Option<u64> = None;
        while state.running >= REQUEST_COMPILES {
            // A caller a freed place woke, and that found the place taken, is
            // out of the queue and joins it again at the end. A caller woken
            // by anything else is still queued.
            let queued = ticket.is_some_and(|mine| state.parked.iter().any(|(at, _)| *at == mine));
            if !queued && let Some(wake) = own_wake() {
                let mine = state.tickets;
                state.tickets += 1;
                state.parked.push_back((mine, wake));
                ticket = Some(mine);
            }
            if ticket.is_some() {
                drop(state);
                park_on_core();
                state = self.state.lock();
            } else {
                self.frees.wait(&mut state);
            }
        }
        // A caller that found a place while still queued leaves the queue, so
        // the next place freed wakes a caller that still waits.
        if let Some(mine) = ticket {
            state.parked.retain(|(at, _)| *at != mine);
        }
        state.waiting -= 1;
        state.running += 1;
    }

    /// Gives a place back, and wakes the first caller parked for one and one
    /// caller waiting off a core. The one that does not get the place waits
    /// again.
    fn leave(&self) {
        let mut state = self.state.lock();
        state.running -= 1;
        let next = state.parked.pop_front();
        drop(state);
        self.frees.notify_one();
        if let Some((_, wake)) = next {
            // A failed poke loses the wake's promptness, not the wake.
            let _ = wake.wake();
        }
    }

    /// How many compiles wait for a place now.
    #[cfg(test)]
    fn waiting(&self) -> usize {
        self.state.lock().waiting
    }
}

/// One place in a [`Gate`], given back when it is dropped.
enum InGate<'a> {
    /// A place a compile on the thread that took it holds.
    Here(&'a Gate),
    /// A place a caller on a core took and handed to the compile's job on the
    /// blocking pool, in [`Compiler::requested`] of the compiler it names.
    Shared(Arc<Compiler>),
}

impl Drop for InGate<'_> {
    fn drop(&mut self) {
        match self {
            Self::Here(gate) => gate.leave(),
            Self::Shared(compiler) => compiler.requested.leave(),
        }
    }
}

/// The running task's own wake, where this thread is a core running a task,
/// and `None` off a core. A wait of this compiler parks with it, so the core
/// runs its other tasks and no thread of its blocking pool is held.
fn own_wake() -> Option<RemoteWake> {
    let me = nvs_host::current_task()?;
    nvs_host::reactor::with_current(|reactor| reactor.remote_wake(me))
}

/// Parks the running task until a wake [`own_wake`] gave ends the park. A wake
/// is a hint, so the caller reads its state again.
///
/// The wait is for a compile on the blocking pool. It is not bounded by the
/// request's `wall_time`, as the wait of the caller that runs the compile is
/// not.
fn park_on_core() {
    let resumed = nvs_host::suspend_current(Waiting::ParkedPast(PastWallTime::BlockingJob));
    if !resumed.suspended() {
        // Only in a panic's unwind, which may not park. The compile ends on a
        // thread of the pool, so the caller's loop reads its state again.
        std::thread::yield_now();
    }
}

/// A background compile a newer change stopped at a stop point
/// ([`Compiler::outdated`]). It publishes nothing and fails no request. Its
/// caller writes `program compile stopped` at the `debug` level with the work
/// it did before it stopped ([`crate::reload::Reports::stopped`]). What it
/// finished stays where each piece is kept: each file's checked result in the
/// path's front-end session.
struct Stopped;

/// Whether a unit came from its program's manifest: `Hit`, or `Miss` with the cause, in the
/// wording the `compile:` line prints after `why=` ([`crate::whole::Miss`]). A miss has no
/// cause where the compile did not look for a manifest: one whose path keeps its code in
/// memory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Whole {
    Hit,
    Miss(Option<String>),
}

/// Gives the pages a compile freed back to the system when it is dropped, on
/// every way out of [`Compiler::take`] once a compile ran: a finished one, a
/// stopped one, one whose files moved while it ran, and a panic.
///
/// A background compile is stopped or thrown away more often than it ends in a
/// burst, and each of those freed as much as a finished one. Cost: one collect
/// per compile, never on a request's path except a path's first compile.
///
/// It also counts the compiles in flight, which the reload endpoint's `heap 1`
/// line replies, so a reading of a process at rest can tell a compile from a
/// leak. Cost: two atomic adds per compile.
struct ReturnFreed;

/// How many compiles run now, counted by [`ReturnFreed`].
static COMPILES_IN_FLIGHT: AtomicU64 = AtomicU64::new(0);

impl ReturnFreed {
    fn start() -> Self {
        COMPILES_IN_FLIGHT.fetch_add(1, Ordering::Relaxed);
        Self
    }
}

impl Drop for ReturnFreed {
    fn drop(&mut self) {
        nvs_runtime::budget::return_freed_memory();
        COMPILES_IN_FLIGHT.fetch_sub(1, Ordering::Relaxed);
    }
}

/// How many compiles run in the process now.
pub(crate) fn compiles_in_flight() -> u64 {
    COMPILES_IN_FLIGHT.load(Ordering::Relaxed)
}

/// How many passes of [`watch`]'s thread freed state and then collected
/// every heap, the long idle's or an unload's.
static IDLE_PASSES: AtomicU64 = AtomicU64::new(0);

/// How many passes of [`watch`]'s thread freed state and ended their last
/// collect. A probe reads it before it moves the idle clock and waits until it
/// moves, so it reads the process's memory after the long idle's collects and
/// not between them. Measured on Windows with `bun nv serve-mem --copies 16`,
/// a rest read during the pass was up to 180 MB above the others, and one held
/// the 24 MB graph the pass had not freed yet.
pub(crate) fn idle_passes() -> u64 {
    IDLE_PASSES.load(Ordering::SeqCst)
}

/// How many passes of [`watch`]'s thread started.
static PASSES_STARTED: AtomicU64 = AtomicU64::new(0);

/// How many passes of [`watch`]'s thread ended, each with its memory freed.
static PASSES_ENDED: AtomicU64 = AtomicU64::new(0);

/// One pass of [`watch`]'s thread, counted for [`beside_a_pass`]. The drop ends
/// it, so a pass that unwinds ends too. Cost: two atomic adds and a fence per
/// pass.
struct Pass;

impl Pass {
    fn start() -> Self {
        PASSES_STARTED.fetch_add(1, Ordering::SeqCst);
        // A reader that sees an allocation of the pass also sees the pass.
        std::sync::atomic::fence(Ordering::SeqCst);
        Self
    }
}

impl Drop for Pass {
    fn drop(&mut self) {
        PASSES_ENDED.fetch_add(1, Ordering::SeqCst);
    }
}

/// Runs `read`, and says whether a pass of [`watch`]'s thread ran at any moment
/// of it. A pass allocates while it checks the disk, so a live heap read beside
/// one counts bytes the pass frees before it ends.
///
/// Unlike [`Watch::between_passes`] it never waits, because a pass may compile
/// and the reload endpoint's reply has a deadline. The reader asks again.
pub(crate) fn beside_a_pass<R>(read: impl FnOnce() -> R) -> (R, bool) {
    // The ended count is read first. In the other order, a pass that starts and
    // ends between the two loads would hide one that still runs.
    let ended = PASSES_ENDED.load(Ordering::SeqCst);
    let started = PASSES_STARTED.load(Ordering::SeqCst);
    let value = read();
    std::sync::atomic::fence(Ordering::SeqCst);
    let passed = started != ended || PASSES_STARTED.load(Ordering::SeqCst) != started;
    (value, passed)
}

/// One compile in flight, as the two things a caller waiting on it needs: a
/// flag it can read and a signal it can sleep on.
///
/// **It is only ever waited on from another task or thread.** Nothing between
/// the claim and the landing runs Novis code — the front end and the backend
/// compile a program, they do not execute one — so the caller holding a flight
/// cannot re-enter this resolver for the content it is compiling, which is the
/// one shape that would have it wait on itself.
///
/// **A caller on a core parks.** Its wake waits in [`Landed::parked`] and the
/// landing wakes every one, so a storm of requests to one cold program holds
/// one pool thread, the compile's, and not one per request. A caller off a core
/// waits on [`Self::lands`].
///
/// It deliberately carries **no result**. What the compile publishes is the
/// [`CompileState`] under its own key, which is where every other path through
/// [`Compiler::compiled`] reads an answer from, and this only says when to go
/// and look. One copy of an answer cannot disagree with itself, and it is what
/// lets a caller woken by a compile that died mid-flight simply find nothing
/// and claim the content again.
#[derive(Debug, Default)]
struct Flight {
    landed: Mutex<Landed>,
    lands: Condvar,
    /// Set when the timed check finds a change in this flight's program
    /// ([`Compiler::want_for`]). A background compile stops at its next stop
    /// point once it is set ([`Under`]).
    ///
    /// The flag lives on the flight and not in a count per program, because
    /// the flight lives exactly as long as the compile does. A count per
    /// program would be a table that grows and shrinks with the loaded
    /// programs, and a change elsewhere would still have to find it.
    stopped: AtomicBool,
}

/// Whether a [`Flight`] has landed, and the callers parked on a core for it.
#[derive(Debug, Default)]
struct Landed {
    done: bool,
    /// The wake of each caller parked on a core, all taken and woken by
    /// [`Flight::land`]. **What it spends:** one entry per parked caller.
    parked: Vec<RemoteWake>,
}

/// The process's front-end graph in [`Compiler::fronts`]: kept between two
/// compiles, or lent to the compile that runs now.
#[derive(Debug)]
enum Front {
    Lent,
    Kept(Box<nvs_lsp::Session>),
}

/// [`Compiler::fronts`]: the one graph, and the canonical path of every file
/// each written path's last compile read. A compile's settle keeps the files
/// of every program, so one program's compile never frees another's.
#[derive(Debug, Default)]
struct Fronts {
    graph: Option<Front>,
    read: HashMap<PathBuf, HashSet<PathBuf>>,
    /// The texts each load from the store read, not yet in the graph
    /// ([`Compiler::whole_hit`]).
    owed: Vec<OwedTexts>,
}

impl Fronts {
    /// Frees the graph, what each program read and the owed texts, unless a
    /// compile has the graph: that compile frees it on its return.
    fn free_kept(&mut self) {
        if matches!(self.graph, Some(Front::Kept(_))) {
            self.graph = None;
            self.read.clear();
        }
        self.owed.clear();
    }

    /// Puts every owed text into `session` with the stamp it had before its
    /// read and the digest the load checked, as the load's own compile would
    /// have kept it. It hashes no text again.
    fn pay(&mut self, session: &mut nvs_lsp::Session) {
        let _kept = crate::steps::start(crate::steps::Step::Kept);
        for owed in self.owed.drain(..) {
            for file in owed.map.files() {
                if let Some(path) = file.path()
                    && let Some((stamp, digest)) = owed.read.get(path)
                {
                    session.unmark_hashed(path, file.text(), *stamp, *digest);
                }
            }
        }
    }
}

/// The source texts one load from the store read, with the stamp each file
/// had before its read. The load keeps them here and not in the graph, so the
/// first request after it neither waits for a compile that has the graph nor
/// copies each text into it. The next loan of the graph, or the pass the load
/// starts, puts them in ([`Fronts::pay`]).
///
/// **What it spends:** the load's source map, which it already built, until
/// that pass. The idle frees it with the graph.
struct OwedTexts {
    map: nvs_diagnostics::SourceMap,
    /// By path, the stamp each source file had before its read and the
    /// digest the load checked its text against.
    read: HashMap<PathBuf, (nvs_diagnostics::Stamp, [u8; 32])>,
}

impl std::fmt::Debug for OwedTexts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OwedTexts")
            .field("read", &self.read.len())
            .finish_non_exhaustive()
    }
}

/// One compile's loan of the process's front-end graph
/// ([`Compiler::front_for`]). [`Self::give_back`] returns the graph, and a
/// loan dropped without it, as on a panic, frees the graph, so a compile
/// that waits for it never waits for ever.
///
/// A compile older than the configuration in force gets a session of its own and not the graph
/// ([`Compiler::front_for`]). Its loan has `took` unset, and giving it back touches nothing.
struct Lending<'a> {
    compiler: &'a Compiler,
    written: PathBuf,
    back: bool,
    took: bool,
    /// The [`CompileBasis::count`] of the compile.
    count: u64,
}

impl Lending<'_> {
    /// Keeps `session` for the next compile of any path, with `program` as
    /// the files this path's program read. `None` keeps the files it read
    /// before, as for a compile that stopped before its walk. Wakes every
    /// compile that waits.
    fn give_back(mut self, session: Option<nvs_lsp::Session>, program: Option<HashSet<PathBuf>>) {
        self.back = true;
        if self.took {
            self.compiler
                .keep_front(&self.written, session, program, self.count);
        }
    }
}

/// A lent graph a compile keeps after its check until its lowering ends, because the check
/// left expression facts encoded in the session, and only the session decodes them for a
/// whole lowering (`crate::complete_session_facts`). It is given back on every path, and at
/// the latest when it is dropped.
///
/// **Cost:** on a compile whose check found lowered parts in the store, which is the first
/// compile of a program in a process, another compile waits for this one's lowering and code
/// generation as well as its check.
struct Held<'a> {
    lending: Option<Lending<'a>>,
    session: Option<nvs_lsp::Session>,
    read: HashSet<PathBuf>,
}

impl Held<'_> {
    /// Gives the session back for the next compile, once.
    fn give_back(&mut self) {
        if let Some(lending) = self.lending.take() {
            let read = std::mem::take(&mut self.read);
            lending.give_back(self.session.take(), (!read.is_empty()).then_some(read));
        }
    }
}

impl Drop for Held<'_> {
    fn drop(&mut self) {
        self.give_back();
    }
}

impl Drop for Lending<'_> {
    fn drop(&mut self) {
        if !self.back && self.took {
            self.compiler
                .keep_front(&self.written, None, None, self.count);
        }
    }
}

impl Flight {
    /// Blocks until the compile behind this flight has finished, whatever it
    /// finished as.
    ///
    /// On a core the caller parks. Only [`Self::land`] takes a wake out of the
    /// list, and it sets the flag first, so a caller woken early by anything
    /// else is still in the list and does not register again.
    fn wait(&self) {
        let mut landed = self.landed.lock();
        let mut parked = false;
        while !landed.done {
            if !parked && let Some(wake) = own_wake() {
                landed.parked.push(wake);
                parked = true;
            }
            if parked {
                drop(landed);
                park_on_core();
                landed = self.landed.lock();
            } else {
                self.lands.wait(&mut landed);
            }
        }
    }

    /// Whether the compile behind this flight has finished. A placeholder whose
    /// flight has landed holds nothing anyone may wait on.
    fn has_landed(&self) -> bool {
        self.landed.lock().done
    }

    /// Releases everyone waiting. Set under the mutex and signalled after it,
    /// so a caller between its read of the flag and its `wait` cannot miss this.
    fn land(&self) {
        let parked = {
            let mut landed = self.landed.lock();
            landed.done = true;
            std::mem::take(&mut landed.parked)
        };
        self.lands.notify_all();
        for wake in parked {
            // A failed poke loses the wake's promptness, not the wake.
            let _ = wake.wake();
        }
    }
}

/// The landing a compile owes the callers waiting on its flight, taken on the
/// way in so that it is paid on the way out.
///
/// A guard rather than a call because the way out includes a panic. A panic in
/// the compiler is caught by [`Compiler::compile`] and recorded as a failed
/// compile, so this is for a panic anywhere else between the claim and the
/// record. `Cargo.toml`'s profiles all unwind, so this drop runs, and a caller
/// woken by it finds nothing under the key. That caller then claims the key
/// again, and [`Compiler::claim`] gives it a placeholder whose flight landed,
/// so it never waits again on a compile that is not happening.
///
/// It owns its flight, so a compile handed to the blocking pool carries it into
/// the job, and a job dropped before it ran still lands the flight.
struct Landing(Arc<Flight>);

impl Drop for Landing {
    fn drop(&mut self) {
        self.0.land();
    }
}

/// A compile this caller claimed ([`Compiler::claim_or_answer`]): the key it
/// publishes under, the landing it owes the callers behind it, and the place in
/// [`Compiler::requested`] a request's compile holds while it runs.
struct Mine<'a> {
    key: UnitKey,
    landing: Landing,
    place: Option<InGate<'a>>,
}

/// [`Compiler::claim_or_answer`]'s two outcomes.
enum Claimed<'a> {
    /// The table had the answer, or a compile this caller waited behind
    /// published it.
    Answered(Answer),
    /// This caller compiles the content.
    Mine(Mine<'a>),
}

/// What a caller that reached step 3 does about the content it is there to
/// compile — [`Compiler::claim`]'s answer, decided under one write guard.
enum Claim {
    /// Nobody holds this content: this caller compiles it, and the flight it
    /// left in the table is what everyone arriving meanwhile waits on.
    Mine,
    /// Someone else's compile of it is already running.
    Behind(Arc<Flight>),
    /// It landed between this caller's own lookup and its claim.
    Landed,
}

/// What one resolve saw of the file behind a path. `files` is the work the look did: the `stat`
/// of every file the program read, and the reads it needed. A compile of what it saw adds it to
/// its own counts, so its record names the check's `stat` calls too.
struct Observed {
    content_hash: Digest,
    stamp: Option<Stamp>,
    files: nvs_diagnostics::work::FileWork,
    /// The newest stamp the check of this content's traces took, and `None`
    /// where no trace is kept for it ([`Compiler::revalidate_trace`]).
    swept: Option<Sweep>,
    /// The hash each file was confirmed to hold by that check, and the entry
    /// file's, so the compile reads none of them again ([`describes_the_disk`]).
    confirmed: nvs_lsp::graph::Confirmed,
    /// Whether that check found every probe, missed path and listed directory
    /// of the program's current trace as it was. Only then may the compile
    /// take the program's kept walk (`nvs_lsp::graph::KeptResolution`): a
    /// moved file of the walk is spliced, and anything else walks again.
    outside_held: bool,
    /// The stamps, empty paths and probe answers that check confirmed.
    known: Known,
}

/// What the configuration in force gives every compile: all of it is read at once, so a unit is
/// never typed against one configuration and stored under the key of another.
///
/// A compile clones it once at its start ([`Compiler::basis`]) and reads nothing of it again.
/// [`Compiler::rekey_to`] replaces it under one write guard.
///
/// **What it spends:** one clone per compile, which is one path and two reference counts.
#[derive(Clone, Debug)]
struct CompileBasis {
    /// How many times [`Self::env`] or [`Self::backtracking`] moved. A compile whose number is
    /// not the one in force is older, and stores and takes nothing ([`Compiler::is_older`]).
    count: u64,
    /// The environment half of every key here — `rule:config/the-extension-set-is-in-every-unit-key`'s digest.
    env: EnvHash,
    /// `[regex] backtracking` (`rule:core-classes/regex-compile-time-tiering`), which is in no
    /// unit key.
    backtracking: nvs_types::Backtracking,
    /// The `[[extension]]` set a program is typed against, which is the one [`Self::env`] has
    /// the pins of. `None` for a host that loads none.
    extensions: Option<Arc<nvs_ext::load::Set>>,
    /// `rule:packaging/an-artifact-is-one-immutable-content-addressed-file`'s on-disk cache, or
    /// [`None`] for a host that consults none. A path this compiler has already resolved never
    /// reaches it. A compile asks it before it runs the code generator.
    ///
    /// **What it spends:** one open of a content-addressed path per compile.
    cache: Option<crate::cache::Cache>,
}

/// The one implementor: the front end and the backend `nvs run` already
/// carries, plus `rule:config/an-edit-reaches-the-next-request-without-a-restart`'s two maps in front of them.
///
#[derive(Debug)]
pub(crate) struct Compiler {
    /// Written path to what the last check of it observed. Behind a lock
    /// because the seam borrows a resolver shared, and a cache that could not
    /// be written on a hit would not be one — and a [`RwLock`] rather than a
    /// mutex because a hit only reads it, which is every resolve after the
    /// first.
    paths: RwLock<HashMap<PathBuf, PathEntry>>,
    /// The unit table proper, addressed by content rather than by path, so that
    /// two paths holding the same source compile once and a reverted edit is a
    /// hit rather than a recompile.
    units: Arc<RwLock<HashMap<UnitKey, CompileState>>>,
    /// What each compile of a path's entry-file content read — the index a
    /// lookup needs in front of the table above, since the whole-program digest
    /// and the probe digest that complete a [`UnitKey`] are produced by the
    /// compile the key is meant to spare.
    ///
    /// A lookup reads the [`Traced::current`] trace to spell the key it is
    /// about to ask with. Content this process has not compiled, or whose every
    /// trace has moved, has none, and spells the entry file's digest and
    /// [`ProbeHash::unrecorded`] — the key a compile then claims under and
    /// re-keys away from ([`Self::record`]). A trace stays here exactly as long
    /// as the unit it addresses stays in `units`.
    ///
    /// The paths a trace names are **not** entries in [`Self::paths`]. That map
    /// answers *what a written path last compiled to* — one entry per path
    /// resolved as an entry point, each carrying the digest of a unit — and a
    /// `require`d file has no unit while being perfectly able to become an
    /// entry point later, through a `spawn script` of its own. Two meanings in
    /// one map is how the second one comes to read the first one's stamp.
    ///
    /// **What it spends:** one [`Trace`] per unit in `units`, swept by `units`'
    /// own rule, so the pair stays O(the program's files) rather than O(edits)
    /// — `rule:programs/memory-priority`, and `nvs_hir::autoload::ProbeTrace` is
    /// where the probe list's length is bounded.
    traces: RwLock<HashMap<(PathBuf, Digest), Traced>>,
    /// What a compile is made from beside its files ([`CompileBasis`]). Behind a lock because a reload
    /// moves it ([`Self::rekey_to`], [`Self::recache`]). Each lookup reads its environment, which
    /// is one uncontended [`RwLock`] read on a path that already takes two of them, and a
    /// reload writes it.
    basis: RwLock<CompileBasis>,
    /// [`CompileBasis::count`] of the basis in force, so a table's writer compares it under that
    /// table's own lock and takes no second one. It moves under the basis's write guard and
    /// before [`Self::rekey_to`] clears any table. So an older compile that stores before a
    /// clear is cleared, and one that comes after it reads the new number and stores nothing.
    ///
    /// **What it spends:** one word per cache, and one load per table a compile writes.
    count: AtomicU64,
    /// `[opcache] validate`, `revalidate_freq`, `settle` and `incremental`. All
    /// four are `System`-class, so no request can move them, and all four
    /// reload, so a reload can ([`Self::reconfigure`]). Behind a lock for
    /// [`Self::basis`]'s reason: one uncontended read per check, and a write per
    /// reload.
    revalidation: RwLock<Revalidation>,
    /// Under `[opcache] incremental`, each written path's function code for the
    /// unit its last compile built, which the next compile of the path reuses
    /// before it reads the disk ([`crate::cache::Kept`]). Empty with
    /// `incremental` off: a compile removes its path's entry, and a reload that
    /// turns it off empties the map.
    ///
    /// **What it spends:** one copy of each loaded program's machine code, per
    /// written path, never per request or per edit. A mutex, because only a
    /// compile reads or writes it, once before its backend and once after.
    kept: Mutex<HashMap<PathBuf, Arc<crate::cache::Kept>>>,
    /// Under `[opcache] incremental`, the process's one front-end graph: the
    /// parse of every file a loaded program read and the checked output of
    /// every file's bodies, which the next compile of any path reuses where a
    /// file's text and recorded reads did not move ([`nvs_lsp::Session`]).
    /// So a library many programs read is parsed and checked once per reload.
    /// Empty with `incremental` off, under the same rules as [`Self::kept`].
    ///
    /// **What it spends:** about what `nvs check` peaks at over the union of
    /// the loaded programs, each shared file once, never per request or per
    /// edit, and one canonical path per file each program read. A compile
    /// takes the graph out while its front end runs, so two compiles never
    /// share it. A second compile, of any path, waits for it
    /// ([`Self::front_for`]): the front ends of two programs run one after the
    /// other, and their backends still run at once. Two front ends at once
    /// would check a shared file twice and hold two copies of its parse.
    fronts: Mutex<Fronts>,
    /// Rung when a compile gives the graph back to [`Self::fronts`].
    fronts_back: Condvar,
    /// The signal of the [`watch`] thread checking this cache, so that
    /// [`Self::wake_watch`] can wake it. Empty until [`watch`] runs, and after
    /// its thread ends.
    watcher: Mutex<Weak<Signal>>,
    /// How many times [`Self::compile`] has run on this cache — the counter
    /// single-flight compilation's "compiles it exactly once" claim is
    /// asserted against, and the only number a caller could
    /// state it as: every other observable — the table's length, what a
    /// resolve hands back — is equal for a unit compiled once and one
    /// compiled a thousand times.
    ///
    /// It counts **compiles and not cores**: one per cache rather than one per
    /// worker, so a fleet sharing a cache sums into it and content compiled
    /// once reads as one however many cores asked for it. That is the whole
    /// point of sharing the cache, and the number that says the sharing works.
    ///
    /// **What it spends:** one word per cache, and a relaxed increment on the
    /// one step that already costs a front end and a backend — relaxed for
    /// `nvs_server::admit`'s reason, that nothing orders anything else against
    /// this and every increment only has to land. Deliberately not
    /// `#[cfg(test)]`: a field that exists in one profile makes the release
    /// build a different struct, and this is the number an `nvs info` would
    /// report if it ever reported one.
    compiles: AtomicU64,
    /// How many write guards this cache has taken on any of its locks. Every
    /// write goes through [`Self::exclusive`], which moves this number while it
    /// holds the guard, so a change to any map moves it.
    ///
    /// A core keeps one slot per mount row with the unit of the row's entry
    /// (`crate::serve::mounts`), stamped with this number. A slot whose stamp
    /// still equals it is current, so a request for a row's entry takes no lock
    /// here. The reader loads this number before it reads a map, so a slot is
    /// never stamped newer than what it holds.
    ///
    /// **What it spends:** one word per cache, and one write per write guard,
    /// which is never on a request that reads a slot. A background check moves
    /// it once per pass, so each core reads its slots again once per
    /// `revalidate_freq`.
    epoch: AtomicU64,
    /// The debug session every unit is compiled for, under the debug switch
    /// (`rule:testing/a-debugged-program-is-compiled-with-a-debug-switch`).
    /// Each compile loads its unit into the session, which resolves every
    /// breakpoint again against it. `None` for every compiler but
    /// [`Self::debugging`]'s, and set for the compiler's whole life, so no
    /// request runs a unit of the other kind.
    debug: Option<Debugger>,
    /// Whether each unit is compiled with a coverage table beside it ([`Self::counting`]).
    counts: bool,
    /// Where a check reports each program it swapped or found broken, under
    /// `nvs serve` ([`Self::reporting`]). Empty for every other host, which
    /// logs nothing for a check.
    reports: OnceLock<crate::reload::Reports>,
    /// This compiler's own `Arc`, set by [`Self::into_shared`], so a cold
    /// compile can move to its core's blocking pool as one job that owns the
    /// compiler ([`Self::unit`]). Empty for a compiler kept outside an `Arc`,
    /// whose cold compile runs on the calling thread.
    me: OnceLock<Weak<Self>>,
    /// The `wanted` generation of
    /// `rule:config/an-edit-reaches-the-next-request-without-a-restart`: a
    /// watcher event that names every program, a rescan or an error of the
    /// watch, raises it ([`watch_with_events`]). A background compile records
    /// it when it starts and stops at its first stop point where it moved
    /// ([`Self::outdated`]). An event that names its programs, a change the
    /// timed pass finds and an `nvs reload` stop only those programs'
    /// compiles ([`Self::want_for`]).
    ///
    /// **What it spends:** one word per cache, and two relaxed loads per stop
    /// point of a background compile. A request's compile never reads it.
    wanted: Arc<AtomicU64>,
    /// The gate every compile a request starts passes through: at most
    /// [`REQUEST_COMPILES`] run at once, and a third waits for a place inside
    /// its own request's time. Such a compile is counted against the process,
    /// because its unit outlives the request, so no request's memory limit
    /// bounds it. The gate does.
    ///
    /// **What it spends:** at most two compiles' working memory beyond the
    /// loaded units, about 22 MB each on a large app. The cost is latency for
    /// a third program nobody has loaded, asked for at the same moment, which
    /// happens after a start or a long idle and not in steady state. A
    /// background check does not pass it.
    requested: Gate,
    /// A development server's file watcher ([`watch_with_events`]), and
    /// empty for every other host. [`Self::rewatch`] replaces its watch set.
    events: OnceLock<crate::watcher::Events>,
    /// When the watcher last saw an event that counts. A check waits `settle`
    /// from the later of this and the newest stamp, so an event never makes the
    /// quiet window shorter. One word behind a lock per cache.
    evented: Arc<Mutex<Option<SystemTime>>>,
    /// The programs the watcher's events named since the last pass, which the
    /// next pass looks at instead of every program ([`Self::narrowed`]).
    hinted: Arc<Mutex<Hinted>>,
    /// Rung each time a path's pointer moves to another unit, and when a
    /// new environment empties the cache ([`Self::swaps`]). Each core of
    /// `nvs serve` waits on it, so a core that serves nothing still frees
    /// the unit its slot held (`crate::serve::mounts`).
    ///
    /// **What it spends:** one lock per swap, and one boxed wake per
    /// waiting core.
    swapped: nvs_stdlib::queue::Bell,
    /// How long a program goes with no request before [`watch`]'s thread unloads it
    /// ([`Self::unload_unused`]). A development server sets the long idle
    /// ([`watch_with_events`]). Every other host unloads after [`UNLOAD_IN_PRODUCTION`].
    unload_after: OnceLock<Duration>,
    /// The script of every `[[schedule]]` entry the configuration in force writes, as written.
    /// [`Self::unload_unused`] never unloads one of them, so a scheduled run starts on time and
    /// compiles nothing on the core that ticks. [`Self::reconfigure`] replaces the list.
    ///
    /// **What it spends:** one path per entry, and each scheduled program's code and tables for
    /// the life of the process, which is what the process held before it first went idle.
    scheduled: RwLock<Vec<PathBuf>>,
    /// Set where a compile reads the program's manifest first and a clean compile writes one
    /// ([`Self::reading_manifests`]): a server's, with the configuration files its boot read.
    /// A compile with nothing kept for its path whose manifest's reads are unchanged parses,
    /// checks and lowers no file. Empty for every other host.
    ///
    /// **What it spends:** one path and one digest per configuration file, per process.
    manifests: OnceLock<crate::whole::ConfigFiles>,
    /// Set where a path got its first pointer since the watch thread's last pass. That pass
    /// then sets the watches before it looks at the disk, so a write in between is found by
    /// the look, and a write after it by the watcher. A program loaded after an unload is read
    /// from the store in a moment, and an edit saved right after it was missed until the next
    /// timed pass. **What it costs:** one more walk of the traces in the pass after a load.
    loaded_unwatched: AtomicBool,
}

/// The script of every `[[schedule]]` entry in `config`, as written, which is the path a fire
/// resolves (`crate::serve`'s `Scheduled`).
fn scheduled_scripts(config: &Config) -> Vec<PathBuf> {
    config
        .schedule
        .iter()
        .filter_map(|entry| entry.script.as_deref().map(PathBuf::from))
        .collect()
}

/// How long a program of a production server, or of `nvs run`, goes with no request before it is
/// unloaded. Its next request pays a compile from the store, which costs more than a warm hit, so
/// production waits longer than the long idle (`rule:programs/memory-comes-back-to-its-baseline`).
const UNLOAD_IN_PRODUCTION: Duration = Duration::from_secs(3600);

impl Default for Compiler {
    /// The compiler of a host with **no configuration file anywhere**, which is
    /// [`nvs_config::Snapshot::default`]'s own state: the default revalidation
    /// policy, and the environment digest of a host with no `[[extension]]`.
    ///
    /// This is what a caller with no snapshot in hand holds, and it is a
    /// correct answer rather than a placeholder: the digest separates
    /// environments, and a run that read no configuration has exactly this one.
    /// Every subcommand that installs a resolver holds one — `nvs test`
    /// resolves the tree above the suite's compile, because `rule:packaging/an-artifact-is-one-immutable-content-addressed-file`'s artifact
    /// key is half configuration — so what is left here is this crate's own
    /// tests.
    fn default() -> Self {
        Self::new(&Config::default())
    }
}

impl Compiler {
    /// The compiler for a process running under `config`: its environment
    /// digest, the `[opcache]` block's answer to when a resolve looks at a file
    /// it has already compiled, and the artifact cache that same block places.
    ///
    /// The digest folds in the empty grant table. Each entry's `[grants]` is
    /// read by its own compile, from the `package.toml` above that entry, and
    /// is one of the files the unit's [`Trace`] watches, with each directory's
    /// `package.toml` the walk missed. So an edited or created grant table
    /// sends the content to a compile, and the front end checks it again. One
    /// digest per process could not do this: two mounted entries may sit under
    /// two `package.toml` files.
    pub(crate) fn new(config: &Config) -> Self {
        Self {
            paths: RwLock::new(HashMap::new()),
            units: Arc::new(RwLock::new(HashMap::new())),
            traces: RwLock::new(HashMap::new()),
            basis: RwLock::new(CompileBasis {
                count: 0,
                env: env_hash(config, &nvs_config::grants::Grants::default()),
                backtracking: nvs_types::Backtracking::of_config(config),
                extensions: crate::extensions::live(),
                cache: crate::cache::from_config(config),
            }),
            count: AtomicU64::new(0),
            revalidation: RwLock::new(Revalidation::from_config(config)),
            kept: Mutex::new(HashMap::new()),
            fronts: Mutex::new(Fronts::default()),
            fronts_back: Condvar::new(),
            watcher: Mutex::new(Weak::new()),
            compiles: AtomicU64::new(0),
            epoch: AtomicU64::new(0),
            debug: None,
            counts: false,
            reports: OnceLock::new(),
            me: OnceLock::new(),
            wanted: Arc::new(AtomicU64::new(0)),
            requested: Gate::default(),
            events: OnceLock::new(),
            evented: Arc::new(Mutex::new(None)),
            hinted: Arc::new(Mutex::new(Hinted {
                whole: Some(std::time::Instant::now()),
                ..Hinted::default()
            })),
            swapped: nvs_stdlib::queue::Bell::detached(),
            unload_after: OnceLock::new(),
            scheduled: RwLock::new(scheduled_scripts(config)),
            manifests: OnceLock::new(),
            loaded_unwatched: AtomicBool::new(false),
        }
    }

    /// Sets the file watcher's watches to the directories of every file the
    /// loaded programs read and every directory they listed, which is how the
    /// watch set follows the programs. A compiler with no watcher does nothing.
    ///
    /// **What it costs:** one walk of the traces of every loaded program, and a
    /// `canonicalize` per file, on the check's thread after each pass and at the
    /// end of each reload. Nothing on a request's path.
    fn rewatch(&self) {
        let _rewatch = crate::steps::round(crate::steps::Round::Rewatch);
        let Some(events) = self.events.get() else {
            return;
        };
        let held: Vec<(PathBuf, Digest)> = shared(&self.paths)
            .iter()
            .map(|(path, entry)| (path.clone(), entry.unit.content))
            .collect();
        // Each path with the program that read or listed it, so an event names
        // the programs it counts for.
        let mut files: Vec<(PathBuf, u32)> = Vec::new();
        let mut listed: Vec<(PathBuf, u32)> = Vec::new();
        let mut programs: Vec<PathBuf> = Vec::with_capacity(held.len());
        {
            let traces = shared(&self.traces);
            for (written, content) in held {
                let at = u32::try_from(programs.len()).unwrap_or(u32::MAX);
                for trace in traces
                    .get(&(written.clone(), content))
                    .into_iter()
                    .flat_map(|traced| &traced.traces)
                {
                    files.extend(trace.files.iter().map(|read| (read.path.clone(), at)));
                    listed.extend(trace.listed.iter().map(|listing| (listing.dir.clone(), at)));
                }
                files.push((written.clone(), at));
                programs.push(written);
            }
        }
        files.sort();
        files.dedup();
        listed.sort();
        listed.dedup();
        let config = crate::reload::installed()
            .map(|process| process.watched())
            .unwrap_or_default();
        events.set(programs, &files, &listed, &config, self.revalidation().freq);
    }

    /// Stops every background compile of `path` running now under a key other
    /// than `keep`, at its next stop point, and no other program's. `keep` is
    /// the key the caller's own look at the disk spells, so a compile of the
    /// disk the caller sees goes on, and the caller's [`Self::take`] waits for
    /// it. A timed pass that finds a change in `path`'s program calls it, and
    /// so does `nvs reload`'s look. A program that reads a changed file of
    /// another program finds its own change in the same pass.
    ///
    /// A compile that started on its own account, without a flight in the
    /// table, is not reached here. If the tree moved under it, it is thrown
    /// away at its end ([`Self::moved`]).
    ///
    /// `keep` `None` stops every compile of `path`: a watcher event that names
    /// the program ([`watch_with_events`]) has not looked at the disk yet.
    ///
    /// **What it costs:** one walk of the unit table, on the check's thread,
    /// once per change found and once per program a reload looks at, and on
    /// the watcher's thread once per program an event names.
    fn want_for(&self, path: &Path, keep: Option<&UnitKey>) {
        stop_compiles(&self.units, path, keep);
    }

    /// The programs this pass looks at: `None` for every one, and otherwise
    /// the entries the watcher's events named since the last pass, with the
    /// programs an earlier pass held back for `settle`. A pass looks at every
    /// program when no event started it, when an event named every program
    /// (a rescan or an error of the watch), and when no pass looked at every
    /// program for a `revalidate_freq`, so an event the watcher lost is still
    /// found at the timed pass's pace.
    ///
    /// **What it costs:** one lock and one clock read per pass, and one entry
    /// path per named program and one path per named file until the next pass
    /// takes them.
    fn narrowed(&self) -> Option<Narrowed> {
        let mut hinted = self.hinted.lock();
        let hinted = &mut *hinted;
        let now = std::time::Instant::now();
        let fresh = hinted
            .whole
            .is_some_and(|at| now.duration_since(at) < self.revalidation().freq);
        let narrow = (hinted.evented || hinted.held) && !hinted.every && fresh;
        hinted.evented = false;
        hinted.held = false;
        hinted.every = false;
        let programs = std::mem::take(&mut hinted.named);
        let paths = std::mem::take(&mut hinted.paths);
        if narrow {
            return Some(Narrowed { programs, paths });
        }
        hinted.whole = Some(now);
        None
    }

    /// The look an `nvs reload` takes when it arrives while another reload's
    /// check runs (`rule:config/a-reload-command-checks-now-and-waits`). Every
    /// loaded program is looked at, and each compile of a disk that moved
    /// since stops at its next stop point ([`Self::want_for`]). A compile of
    /// the disk this look sees goes on, and the next check joins its result.
    ///
    /// **What it costs:** one look per loaded program, on the reload's thread,
    /// only for a reload that arrives during another reload's check.
    pub(crate) fn stop_moved(&self) {
        let held: Vec<(PathBuf, PathEntry)> = shared(&self.paths)
            .iter()
            .map(|(path, entry)| (path.clone(), *entry))
            .collect();
        for (written, entry) in held {
            let path = written.to_string_lossy();
            if let Ok(observed) = self.look(&path, &written, Some(entry), None) {
                self.want_for(&written, Some(&self.key(&written, observed.content_hash)));
            }
        }
    }

    /// The `wanted` generation a background compile starting now records.
    fn started(&self) -> u64 {
        self.wanted.load(Ordering::Relaxed)
    }

    /// Whether a compile that started under `started` is outdated: the one
    /// place a compile asks whether to stop. Every stop point calls it, and
    /// the code generator's stop test is this function ([`Self::stop_test`]).
    /// `None` is a request's compile, which never stops: the request has
    /// nothing else to serve.
    fn outdated(&self, under: Option<Under<'_>>) -> bool {
        outdated_at(&self.wanted, under)
    }

    /// [`Self::outdated`] as the code generator's stop test, asked before each
    /// function it hands out.
    fn stop_test(&self, under: Under<'_>) -> nvs_codegen::Stop {
        let wanted = Arc::clone(&self.wanted);
        let flight = Arc::clone(under.flight);
        let at = under.at;
        Arc::new(move || {
            outdated_at(
                &wanted,
                Some(Under {
                    at,
                    flight: &flight,
                }),
            )
        })
    }

    /// Sends what every later check finds to `reports`: one log record per
    /// program swapped or newly broken, and one reload outcome per timed pass
    /// that found any (`rule:config/a-reload-command-checks-now-and-waits`).
    /// The first call wins.
    pub(crate) fn reporting(&self, reports: crate::reload::Reports) {
        drop(self.reports.set(reports));
    }

    /// How many loaded programs do not compile now: each path whose requests
    /// are answered with a failure.
    pub(crate) fn failing(&self) -> usize {
        shared(&self.paths)
            .values()
            .filter(|entry| entry.failed.is_some())
            .count()
    }

    /// What one check changed for `written`, whose pointer was `before` and
    /// is `now`: a program that serves a new unit, or one that broke since.
    /// `None` where it serves what it served.
    fn changed_since(
        &self,
        written: &Path,
        before: PathEntry,
        now: PathEntry,
    ) -> Option<Rechecked> {
        match now.failed {
            Some(failed) if before.failed != Some(failed) => {
                let (message, first) = self.failure_at(written, failed).unwrap_or_else(|| {
                    (
                        format!("`{}` could not be compiled", written.display()),
                        None,
                    )
                });
                Some(Rechecked::Failed {
                    entry: written.to_path_buf(),
                    message,
                    first,
                })
            }
            Some(_) => None,
            None => (now.serving() != before.serving()).then(|| self.swapped(written, now)),
        }
    }

    /// The record of the program `written` serves now, with the work of the
    /// compile that built it, as a server's start writes it: `None` where the
    /// path has no program or its program does not compile.
    pub(crate) fn loaded(&self, written: &Path) -> Option<Rechecked> {
        let now = self.pointer(written)?;
        now.failed.is_none().then(|| self.swapped(written, now))
    }

    /// The swap of `written` to the unit `now` points at, with the work of the
    /// compile that built it.
    fn swapped(&self, written: &Path, now: PathEntry) -> Rechecked {
        let (work, checked, lowered, files) = self.work_at(written, now.unit).unwrap_or_default();
        let (interner, settled, rebuilds, editing) = self.front_counts();
        Rechecked::Swapped {
            files,
            placed_files: work.placed_files,
            interner,
            settled,
            rebuilds,
            editing,
            entry: written.to_path_buf(),
            program: now.unit.program,
            checked,
            lowered,
            emitted: work.emitted,
            compiled: work.compiled,
            reused: work.reused,
            descriptors: work.descriptors,
            placed: work.placed,
            code: work.code,
            shared: work.shared,
            written: work.written,
            probed: work.probed,
            held: nvs_ir::ir::held_files(),
            units: shared(&self.units).len(),
            traces: shared(&self.traces).len(),
            traced: self.traced_paths(written, now.unit),
        }
    }

    /// How many paths the trace of `generation` names: its probes, the files it
    /// read or missed, and the directories it listed. The compare before a swap
    /// `stat`s each once ([`Self::moved`]). `0` where no trace is kept for it.
    fn traced_paths(&self, written: &Path, generation: Generation) -> usize {
        shared(&self.traces)
            .get(&(written.to_path_buf(), generation.content))
            .and_then(|traced| {
                traced.traces.iter().find(|trace| {
                    (trace.program, trace.probes) == (generation.program, generation.probes)
                })
            })
            .map_or(0, |trace| {
                trace.answers.len() + trace.files.len() + trace.listed.len()
            })
    }

    /// The back-end work of the compile of `generation`, the files it checked
    /// and lowered, and its file-system, parse and store work, where its unit is
    /// in the table.
    fn work_at(
        &self,
        path: &Path,
        generation: Generation,
    ) -> Option<(
        crate::cache::Work,
        usize,
        usize,
        nvs_diagnostics::work::FileWork,
    )> {
        let key = self.key_of(path, generation);
        match shared(&self.units).get(&key)? {
            CompileState::Ready(compiled) => Some((
                compiled.work,
                compiled.checked,
                compiled.lowered,
                *compiled.files.lock(),
            )),
            CompileState::Compiling(_) | CompileState::Failed(_) => None,
        }
    }

    /// Whether the unit `written` serves now came from its manifest ([`Whole::Hit`]), or from a
    /// compile that could have read one and did not find it unchanged ([`Whole::Miss`]). `None`
    /// for a compile that does not read a manifest, and for a path with no unit.
    pub(crate) fn whole_at(&self, written: &Path) -> Option<Whole> {
        let now = self.pointer(written)?;
        let key = self.key_of(written, now.unit);
        match shared(&self.units).get(&key)? {
            CompileState::Ready(compiled) => compiled.whole.clone(),
            CompileState::Compiling(_) | CompileState::Failed(_) => None,
        }
    }

    /// Reads and writes a manifest of each program this compiler compiles
    /// (`rule:packaging/a-warm-hit-skips-codegen-not-the-front-end`), with `config` the
    /// configuration files the server's boot read. A server sets it once, before its first
    /// compile, and every other host leaves it unset.
    pub(crate) fn reading_manifests(&self, config: crate::whole::ConfigFiles) {
        drop(self.manifests.set(config));
    }

    /// The function code kept for `written` by its last compile, under
    /// `[opcache] incremental`. `None` for a compile whose `count` is older
    /// ([`Self::is_older`]), because the kept code is not of its configuration.
    fn kept_for(&self, written: &Path, count: u64) -> Option<Arc<crate::cache::Kept>> {
        let held = self.kept.lock();
        if self.is_older(count) {
            return None;
        }
        held.get(written).cloned()
    }

    /// Lends the process's front-end graph to a compile of `written`, or a new
    /// one, under `[opcache] incremental`, and `None` without it. The set is
    /// every file the other paths' programs read, which the compile's settle
    /// keeps. Where another compile has the graph, this waits until it gives
    /// it back: a second graph would check every shared file again and hold a
    /// second copy of its parse.
    ///
    /// A compile whose `count` is older ([`Self::is_older`]), also after it waited, gets a new
    /// session and no graph: the graph's checked files are of another extension set.
    fn front_for(
        &self,
        written: &Path,
        count: u64,
    ) -> Option<(nvs_lsp::Session, HashSet<PathBuf>, Lending<'_>)> {
        if !self.revalidation().incremental {
            return None;
        }
        let lending = |took| Lending {
            compiler: self,
            written: written.to_path_buf(),
            back: false,
            took,
            count,
        };
        let mut fronts = self.fronts.lock();
        let session = loop {
            if self.is_older(count) {
                return Some((nvs_lsp::Session::lean(), HashSet::new(), lending(false)));
            }
            match fronts.graph.replace(Front::Lent) {
                Some(Front::Lent) => {
                    #[cfg(test)]
                    stop_point::at(written, stop_point::Point::Waits);
                    self.fronts_back.wait(&mut fronts);
                }
                Some(Front::Kept(session)) => break *session,
                None => break nvs_lsp::Session::lean(),
            }
        };
        let mut session = session;
        fronts.pay(&mut session);
        let others = fronts
            .read
            .iter()
            .filter(|(path, _)| path.as_path() != written)
            .flat_map(|(_, files)| files.iter().cloned())
            .collect();
        Some((session, others, lending(true)))
    }

    /// The interner's size of the kept front-end graph, its size at its last
    /// baseline, how many times it was rebuilt for its size, and how many of
    /// its files keep their trivia and syntax index. All four are `0` where
    /// no graph is kept, as without `incremental`.
    fn front_counts(&self) -> (usize, usize, usize, usize) {
        match &self.fronts.lock().graph {
            Some(Front::Kept(session)) => (
                session.interner_len(),
                session.settled_interner_len(),
                session.rebuilds(),
                session.editing(),
            ),
            Some(Front::Lent) | None => (0, 0, 0, 0),
        }
    }

    /// Holds `session` after a compile of `written`, with `program` as the
    /// files its program read, or frees the graph where `incremental` is now
    /// off, the compile lost it or its `count` is older ([`Self::is_older`]),
    /// and wakes every compile that waits for it.
    /// The front end already freed the files no program reads
    /// ([`crate::Looked`]).
    fn keep_front(
        &self,
        written: &Path,
        session: Option<nvs_lsp::Session>,
        program: Option<HashSet<PathBuf>>,
        count: u64,
    ) {
        let mut fronts = self.fronts.lock();
        match session.filter(|_| self.revalidation().incremental && !self.is_older(count)) {
            Some(session) => {
                fronts.graph = Some(Front::Kept(Box::new(session)));
                if let Some(program) = program {
                    fronts.read.insert(written.to_path_buf(), program);
                }
            }
            None => {
                fronts.graph = None;
                fronts.read.clear();
            }
        }
        drop(fronts);
        self.fronts_back.notify_all();
    }

    /// Holds `kept` for `written` in place of what was held, or frees what was
    /// held where there is nothing to keep. A compile whose `count` is older
    /// ([`Self::is_older`]) changes nothing.
    fn keep(&self, written: &Path, kept: Option<crate::cache::Kept>, count: u64) {
        let mut held = self.kept.lock();
        if self.is_older(count) {
            return;
        }
        match kept {
            Some(kept) => {
                held.insert(written.to_path_buf(), Arc::new(kept));
            }
            None => {
                held.remove(written);
            }
        }
    }

    /// Writes `found`'s log record, where this compiler reports.
    fn report(&self, found: &Rechecked) {
        if let Some(reports) = self.reports.get() {
            reports.program(found);
        }
    }

    /// Whether `found` is logged here: a failure always is, and a swap only by the
    /// first check that finds it. A watcher's pass and an `nvs reload` that joined
    /// its compile find the same swap of `written` to `now`, so its work is on
    /// one record.
    fn first_report(&self, written: &Path, now: PathEntry, found: &Rechecked) -> bool {
        if !matches!(found, Rechecked::Swapped { .. }) {
            return true;
        }
        let key = self.key_of(written, now.unit);
        match shared(&self.units).get(&key) {
            Some(CompileState::Ready(compiled)) => !compiled.reported.swap(true, Ordering::AcqRel),
            _ => true,
        }
    }

    /// Makes the store writes the unit in force for `written` still owes, and
    /// logs `program stored` with the entries it wrote and every store write it
    /// made, where this compiler reports. Called once the unit serves and its
    /// swap is logged, on the thread that compiled it, so a swap waits on no
    /// disk write. A unit that owes none, or whose writes were made, writes
    /// nothing.
    ///
    /// Where no `program stored` record is written, such as at a server's start
    /// before its log is the server's, the writes are added to the unit's own
    /// counts, which its `program loaded` record carries. So every store write
    /// is on exactly one record.
    ///
    /// **Cost:** the writes the compile used to make before its swap, made
    /// after it; nothing more.
    fn store_after_swap(&self, written: &Path) {
        let _after = crate::steps::round(crate::steps::Round::After);
        let Some(now) = self.pointer(written) else {
            return;
        };
        let key = self.key_of(written, now.unit);
        let unit = match shared(&self.units).get(&key) {
            Some(CompileState::Ready(compiled)) => Some(Arc::clone(compiled)),
            _ => None,
        };
        let Some(unit) = unit else {
            return;
        };
        let (entries, work) = nvs_diagnostics::work::counted(|| self.write_owed(&unit));
        match (self.reports.get(), entries) {
            (Some(reports), Some(entries)) => reports.stored(written, entries, work.store_writes),
            _ => *unit.files.lock() += work,
        }
    }

    /// The store writes `unit` still owes, made: the records, the code entries and the
    /// manifest. `Some` with the code entries written where it owed code entries.
    fn write_owed(&self, unit: &Compiled) -> Option<usize> {
        let (pending, records, manifest, replaced) = (
            unit.pending.lock().take(),
            unit.records.lock().take(),
            unit.manifest.lock().take(),
            unit.replaced.lock().take(),
        );
        let cache = records
            .as_ref()
            .map(crate::cache::record::Records::cache)
            .or_else(|| pending.as_ref().map(crate::cache::Pending::cache))
            .cloned()
            .or_else(|| manifest.as_ref().and_then(|owed| owed.cache.clone()));
        if let Some(records) = records {
            records.write();
        }
        let entries = pending.map(crate::cache::Pending::write);
        // The manifest goes last: it names the unit's list, which the writes above publish.
        // A server prints no count line, so why a manifest was not written is not kept.
        if let (Some(owed), Some(cache)) = (manifest, cache.as_ref())
            && let Ok((key, manifest)) = owed.later.finish(&owed.checked, &owed.lowered)
        {
            drop(crate::cache::manifest::write(cache, key, &manifest));
        }
        // The roll for eviction comes once, after the unit's last write.
        if let Some(cache) = cache {
            cache.roll();
        }
        // The kept code the compile started from is freed last, after every write.
        drop(replaced);
        entries
    }

    /// This compiler, building a located coverage table beside each unit where `counts` is set:
    /// a server whose `[debug] mode` names `coverage` (`rule:testing/debug-mode-directive`).
    ///
    /// **What it spends:** one `u64` per statement and edge and one file and line per statement,
    /// once per unit, and nothing where `counts` is off.
    pub(crate) fn counting(self, counts: bool) -> Self {
        Self { counts, ..self }
    }

    /// This compiler in an `Arc` that it knows, so [`Self::unit`] can hand a
    /// cold compile to the calling core's blocking pool. Every host that shares
    /// a compiler builds its `Arc` here.
    ///
    /// **What it spends:** one `Weak` per compiler.
    pub(crate) fn into_shared(self) -> Arc<Self> {
        let shared = Arc::new(self);
        let _ = shared.me.set(Arc::downgrade(&shared));
        shared
    }

    /// Whether this compiler builds a coverage table beside each unit ([`Self::counting`]).
    pub(crate) fn counts(&self) -> bool {
        self.counts
    }

    /// [`Self::new`]'s compiler with the debug switch on: every unit it
    /// compiles is loaded into `debugger`, and every request on it is
    /// attached to `debugger`. It reads and writes no artifact
    /// ([`crate::cache::unit_for_kept`]).
    ///
    /// **What it spends:** a debug unit's slower code, and its sites, lines
    /// and functions beside each unit the table holds. A compiler without the
    /// switch spends nothing.
    pub(crate) fn debugging(config: &Config, debugger: Debugger) -> Self {
        Self {
            debug: Some(debugger),
            ..Self::new(config)
        }
    }

    /// The environment every key this cache holds was built under.
    fn env(&self) -> EnvHash {
        shared(&self.basis).env
    }

    /// What a compile that starts now is made from. Its cache is keyed with its own
    /// environment, whichever configuration placed the cache.
    fn basis(&self) -> CompileBasis {
        let mut basis = shared(&self.basis).clone();
        if let Some(cache) = basis.cache.as_mut() {
            cache.rekey(basis.env);
        }
        basis
    }

    /// Whether a reload moved the environment or the `[regex] backtracking` policy since a
    /// compile cloned the [`CompileBasis`] with `count`. Such a compile's caller still gets the unit,
    /// which is right for the configuration its request started under. No later request may, so
    /// nothing of it is stored.
    ///
    /// Called under the lock of the table that is about to be read or written ([`Self::count`]).
    fn is_older(&self, count: u64) -> bool {
        self.count.load(Ordering::Acquire) != count
    }

    /// The `[opcache]` policy in force now.
    fn revalidation(&self) -> Revalidation {
        *shared(&self.revalidation)
    }

    /// `[opcache] settle`: how long a changed tree must be quiet before it is
    /// read. The mount table's background expansion waits for it too
    /// (`crate::serve`'s `mounts`).
    pub(crate) fn settle(&self) -> Duration {
        self.revalidation().settle
    }

    /// Moves `[opcache] validate`, `revalidate_freq` and `settle` to what
    /// `config` writes, which is how a reload reaches them
    /// (`rule:config/reloadability-is-its-own-field`). The next check reads the
    /// new policy. It also replaces the scripts `[[schedule]]` names, which the
    /// next unload skips.
    ///
    /// It wakes nothing: the reload wakes [`watch`]'s thread once, after this
    /// call ([`Self::wake_watch`]). That thread runs one pass under the new
    /// policy and then waits the new `revalidate_freq`.
    pub(crate) fn reconfigure(&self, config: &Config) {
        let scripts = scheduled_scripts(config);
        if *shared(&self.scheduled) != scripts {
            *self.exclusive(&self.scheduled) = scripts;
        }
        let next = Revalidation::from_config(config);
        {
            let mut held = self.exclusive(&self.revalidation);
            if *held == next {
                return;
            }
            *held = next;
        }
        if !next.incremental {
            self.drop_analysis();
        }
    }

    /// Frees the kept code of every path and the kept front-end graph. A lent graph stays lent:
    /// its compile frees it on its return. The next compile of each path reads what it needs
    /// from the store, as a first compile does.
    fn drop_analysis(&self) {
        self.kept.lock().clear();
        self.fronts.lock().free_kept();
    }

    /// Wakes [`watch`]'s thread, which runs a pass now and then waits its interval again. A
    /// compiler with no running thread does nothing.
    pub(crate) fn wake_watch(&self) {
        let watcher = self.watcher.lock().upgrade();
        if let Some(signal) = watcher {
            let (state, wakes) = &*signal;
            state.lock().retimed = true;
            wakes.notify_all();
        }
    }

    /// Unloads every program that no request used for [`Self::unload_after`]: its pointer, its
    /// units, its traces, its kept code and the files its program read leave this cache, and
    /// each core lets go of the unit its slot holds ([`Self::swaps`]). A request that holds the
    /// unit keeps it until it ends (`rule:config/a-request-keeps-the-unit-it-resolved`). The
    /// program's next request compiles it as a first request does, and reads the front end and
    /// the code of every unchanged file from the store.
    ///
    /// `used` is when each path was last seen used, on the idle clock, which only [`watch`]'s
    /// thread keeps. A use this pass finds counts from `found`, the clock before every skip made
    /// since the last pass. A path with a compile in flight is left alone.
    ///
    /// A program a `[[schedule]]` entry names is never unloaded ([`Self::scheduled`]).
    ///
    /// Returns how many programs it unloaded. **What it frees:** each program's unit, about
    /// 10 MB on a large app, once no request holds it. **What it costs:** one map lookup and one
    /// atomic load per loaded path per pass, on the check's thread.
    fn unload_unused(
        &self,
        used: &mut HashMap<PathBuf, std::time::Instant>,
        now: std::time::Instant,
        found: std::time::Instant,
    ) -> usize {
        let after = self
            .unload_after
            .get()
            .copied()
            .unwrap_or(UNLOAD_IN_PRODUCTION);
        let held: Vec<(PathBuf, PathEntry)> = shared(&self.paths)
            .iter()
            .map(|(path, entry)| (path.clone(), *entry))
            .collect();
        used.retain(|path, _| held.iter().any(|(held, _)| held == path));
        let scheduled = shared(&self.scheduled);
        let mut unloaded = 0;
        for (path, entry) in held {
            if scheduled.contains(&path) {
                continue;
            }
            // Made for every path held, a compile in flight included, so the map has one entry
            // per loaded path at every pass. Made only after the compile, the entry appeared at
            // whichever pass first found no compile in flight, and a rest read it or not by chance.
            let last = used.entry(path.clone()).or_insert(found);
            let in_use = match self.answer_at(&path, entry.serving()) {
                // Written only where it is set, so an unused unit's line is only read.
                Some(Ok(compiled)) => {
                    let in_use = compiled.used.load(Ordering::Relaxed);
                    if in_use {
                        compiled.used.store(false, Ordering::Relaxed);
                    }
                    in_use
                }
                Some(Err(_)) => false,
                // A compile of it is in flight.
                None => continue,
            };
            if in_use {
                *last = found;
            }
            if now < *last + after {
                continue;
            }
            used.remove(&path);
            if self.unload(&path, entry) {
                unloaded += 1;
            }
        }
        unloaded
    }

    /// Gives each table an unload takes a path out of room for the entries it has now, and so
    /// `used`. The long idle calls it after the unload. A hash table keeps its room after a
    /// remove, so each would stay as large as the most paths ever loaded at once, such as while
    /// a scheduled job's program was loaded beside the others. A table shrunk to its entries has
    /// the room a new table filled with them has, so the resting heap does not depend on what
    /// ran. Measured with `bun nv serve-mem --copies 16 --blocks`: the paths table grew from
    /// 1428 to 2840 bytes at one burst and kept it. Cost: one rehash of each table per long idle.
    fn shrink_tables(&self, used: &mut HashMap<PathBuf, std::time::Instant>) {
        self.exclusive(&self.paths).shrink_to_fit();
        self.exclusive(&self.units).shrink_to_fit();
        self.exclusive(&self.traces).shrink_to_fit();
        self.kept.lock().shrink_to_fit();
        self.fronts.lock().read.shrink_to_fit();
        used.shrink_to_fit();
    }

    /// Takes `path` out of this cache, where its pointer is still `entry`, and answers whether it
    /// did. The pointer goes first, so a request that arrives after it compiles the path again.
    /// A request that set the pointer again between the two writes finds its unit gone, and its
    /// next lookup compiles, which [`Self::unit`] already does for a pointer with no unit.
    fn unload(&self, path: &Path, entry: PathEntry) -> bool {
        {
            let mut paths = self.exclusive(&self.paths);
            if paths.get(path) != Some(&entry) {
                return false;
            }
            paths.remove(path);
        }
        self.exclusive(&self.units)
            .retain(|key, state| key.path() != path || matches!(state, CompileState::Compiling(_)));
        self.exclusive(&self.traces)
            .retain(|(traced, _), _| traced != path);
        self.kept.lock().remove(path);
        self.fronts.lock().read.remove(path);
        self.swapped.ring();
        if let Some(reports) = self.reports.get() {
            let (interner, ..) = self.front_counts();
            reports.unloaded(
                path,
                shared(&self.units).len(),
                shared(&self.traces).len(),
                interner,
            );
        }
        true
    }

    /// Writes `program loaded` for `written`, which a request just compiled with no pointer,
    /// where this compiler reports. That is a program the long idle unloaded, a job's program
    /// at its first run, and a mount that did not compile at the start.
    ///
    /// No set of the unloaded paths is kept to tell these apart. Such a set kept one path for
    /// each program that ran once and was unloaded, so the resting heap depended on which
    /// programs ran before. Measured with
    /// `a_long_idle_after_many_programs_leaves_the_rest_of_a_few`: 12 paths kept 744 bytes.
    fn report_loaded(&self, written: &Path) {
        if let Some(reports) = self.reports.get()
            && let Some(found) = self.loaded(written)
        {
            reports.loaded(&found, self.whole_at(written).as_ref());
        }
    }

    /// Puts `cache` behind this compiler in place of the one in use, which is
    /// how a reload moves `[opcache] file_cache_dir` and the eviction policy of
    /// `rule:packaging/eviction-rides-the-cold-miss-at-a-probability`
    /// (`rule:config/reloadability-is-its-own-field`). The next compile reads and
    /// writes artifacts there. Units already in memory stay, and a compile
    /// already running finishes on the cache it cloned.
    ///
    /// Each compile keys its clone of `cache` with its own environment ([`Self::basis`]), so a
    /// reload that moves `[[extension]]` too cannot leave the two digests apart.
    pub(crate) fn recache(&self, cache: Option<crate::cache::Cache>) {
        self.exclusive(&self.basis).cache = cache;
    }

    /// How many compiled units this cache holds right now.
    ///
    /// The number `rule:config/a-reload-names-what-it-could-not-apply`'s report
    /// carries as its recompile wave, which is why it counts the unit table and
    /// not the path map: two paths holding one content are one unit, and one
    /// path whose content changed is one entry and two.
    pub(crate) fn held(&self) -> usize {
        shared(&self.units).len()
    }

    /// Moves this cache and the disk cache behind it onto the environment
    /// `config` names, dropping every unit keyed under the one it leaves — and
    /// answering how many that was. The disk cache keeps its artifacts: the next
    /// compile looks for one under the new digest, and misses.
    ///
    /// **A changed `[regex] backtracking` drops every unit too**, though it is
    /// not in the digest. A held unit serves with no check, and the policy
    /// decides a pattern literal's verdict, which only a check gives
    /// (`nvs_types::intrinsics::judge_operator`). The check records stay
    /// valid, so the next compile checks no file again: it runs the pass with
    /// the new policy, which moves first.
    ///
    /// `0` where neither has moved, which is every reload that did not
    /// touch `[[extension]]` or `[regex] backtracking`: the units stay, and the
    /// cheapest reload stays the common one.
    ///
    /// The units are **dropped** rather than left to age out, because a key is
    /// half environment (`rule:config/the-extension-set-is-in-every-unit-key`)
    /// and a unit under the old digest can never be hit again — keeping it would
    /// hold a compiled program for the life of the process in exchange for
    /// nothing. The path map goes with them: its entries point at content
    /// hashes whose units are gone, so a resolve that hit one would take step 1
    /// down to a compile anyway.
    ///
    /// **A compile that runs meanwhile stores nothing.** It was made from the [`CompileBasis`] this
    /// replaces, so its unit, its kept code and its checked files stay out of every table
    /// ([`Self::is_older`]). The live extension set is taken on every call: a reload that changes
    /// only an entry's `grants` moves no digest and still loads a new set.
    pub(crate) fn rekey_to(&self, config: &Config) -> usize {
        let env = env_hash(config, &nvs_config::grants::Grants::default());
        let backtracking = nvs_types::Backtracking::of_config(config);
        let extensions = crate::extensions::live();
        let replaced = {
            let mut basis = self.exclusive(&self.basis);
            let replaced = std::mem::replace(&mut basis.extensions, extensions);
            if basis.env == env && basis.backtracking == backtracking {
                return 0;
            }
            basis.env = env;
            basis.backtracking = backtracking;
            basis.count += 1;
            self.count.store(basis.count, Ordering::Release);
            replaced
        };
        // Freed after the guard, because the last holder of a set frees its components.
        drop(replaced);
        let mut units = self.exclusive(&self.units);
        let dropped = units.len();
        units.clear();
        self.exclusive(&self.traces).clear();
        self.exclusive(&self.paths).clear();
        // Kept code and checked outputs were made against the old
        // environment's extension set.
        self.kept.lock().clear();
        // A lent graph stays lent, so a compile waiting for it still wakes
        // when its compile gives it back.
        self.fronts.lock().free_kept();
        drop(units);
        self.swapped.ring();
        dropped
    }

    /// The program over `path`'s unit **and** that unit's route table, which is
    /// what a server needs and what [`Resolver::resolve`]'s own signature has
    /// nowhere to put.
    ///
    /// Step 1 of `rule:config/an-edit-reaches-the-next-request-without-a-restart`:
    /// a path this cache has resolved before is answered from what its pointer
    /// names, which is one map lookup and no file-system call. Moving the
    /// pointer is [`Self::revalidate`]'s job, off the request path.
    ///
    /// A path with no pointer yet goes through [`Self::look`] and
    /// [`Self::take`], the steps the background check runs, with step 3's
    /// single flight: one caller compiles a content and every other waits on it. So does a path whose unit is no
    /// longer in the table, which a reload that moved the environment leaves.
    ///
    /// # Errors
    ///
    /// The one-line summary `resolve` reports, for the same two failures: a
    /// program the front end refused, and one the backend could not compile.
    ///
    pub(crate) fn compiled(
        &self,
        path: &str,
    ) -> Result<(Program, Arc<nvs_runtime::routes::Routes>), String> {
        self.unit(path).map(|unit| {
            #[cfg(debug_assertions)]
            nvs_diagnostics::shared::wrote(nvs_diagnostics::shared::Line::Unit, 2);
            let routes = Arc::clone(&unit.routes);
            (program_over(unit), routes)
        })
    }

    /// The compiled unit of `path`, which [`Self::compiled`] and
    /// [`Resolver::resolve`] build their answers from, and which a core's slot
    /// keeps (`crate::serve::mounts`).
    ///
    /// # Errors
    ///
    /// [`Self::compiled`]'s.
    pub(crate) fn unit(&self, path: &str) -> Answer {
        // Borrowed for the lookup a served request makes, so a path with a
        // pointer is answered without allocating a copy of its name.
        let known = shared(&self.paths).get(Path::new(path)).copied();
        if let Some(entry) = known
            && let Some(answer) = self.answer_at(Path::new(path), entry.serving())
        {
            return answer;
        }
        // A cold path takes seconds to compile, so on a core it runs on the core's blocking pool,
        // and the core runs its other tasks meanwhile. Off a core, and for a compiler outside an
        // `Arc`, it runs on this thread.
        match self.me.get().and_then(Weak::upgrade) {
            Some(me) if nvs_host::current_task().is_some() && nvs_host::reactor::is_installed() => {
                me.cold_on_core(path, known)
            }
            _ => self.cold(path, known),
        }
    }

    /// [`Self::cold`] on a core. What reads the disk or compiles runs on the core's blocking
    /// pool, and every wait parks the task.
    ///
    /// [`Self::look`] is one job. The claim is made on the core, so a caller behind another
    /// caller's compile, or waiting for a place in [`Self::requested`], parks there and holds no
    /// pool thread. The caller that claims the compile hands it to the pool as a second job,
    /// with its place and its landing, and both jobs are charged to the process.
    ///
    /// **What it spends:** two hand-offs per cold compile, against a compile of seconds. A
    /// caller that waits holds one `RemoteWake` and no thread.
    fn cold_on_core(self: Arc<Self>, path: &str, known: Option<PathEntry>) -> Answer {
        let looked = {
            let me = Arc::clone(&self);
            let path = path.to_owned();
            nvs_host::blocking::run_for_process(move || {
                let _process = nvs_runtime::budget::Detached::begin();
                me.look(&path, Path::new(&path), known, None)
            })
        };
        let observed = match looked {
            Ok(observed) => observed,
            Err(answer) => return answer,
        };
        let written = PathBuf::from(path);
        let answer = match self.claim_or_answer(&written, known, &observed) {
            Claimed::Answered(answer) => answer,
            Claimed::Mine(mut mine) => {
                self.requested.acquire();
                mine.place = Some(InGate::Shared(Arc::clone(&self)));
                let me = Arc::clone(&self);
                let path = path.to_owned();
                nvs_host::blocking::run_for_process(move || {
                    let _process = nvs_runtime::budget::Detached::begin();
                    let written = PathBuf::from(&path);
                    me.compile_claimed(&path, &written, known, &observed, None, mine)
                })
            }
        };
        if known.is_none() && answer.is_ok() {
            let _process = nvs_runtime::budget::Detached::begin();
            self.report_loaded(&written);
        }
        answer
    }

    /// [`Self::unit`] for a path whose pointer names no unit: [`Self::look`],
    /// [`Self::take`], and the `program loaded` record for a path that had no
    /// pointer.
    fn cold(&self, path: &str, known: Option<PathEntry>) -> Answer {
        // The unit is this cache's, kept across requests, so its compile is counted against the
        // process and not the request that named the path. Without the bracket the first request
        // after the long idle unloaded a large program crossed `[limits] memory` and answered 500.
        let _process = nvs_runtime::budget::Detached::begin();
        let written = PathBuf::from(path);
        match self.look(path, &written, known, None) {
            Ok(observed) => {
                let answer = self.take(path, &written, known, &observed, None);
                if known.is_none() && answer.is_ok() {
                    self.report_loaded(&written);
                }
                answer
            }
            Err(answer) => answer,
        }
    }

    /// The unit `path`'s pointer names, where it names one that compiled:
    /// step 1 alone, with no file-system call and no compile. `None` for a
    /// path with no pointer, a compile in flight, and a path whose requests
    /// are answered with a failure. Those take [`Self::unit`].
    ///
    /// A core fills its slots with this (`crate::serve::mounts`), so filling
    /// one never compiles and never reads the disk. A slot never keeps a
    /// failure: only a request walks a path with no pointer, so a kept failure
    /// could hide the fix of a path no background check watches.
    pub(crate) fn standing_unit(&self, path: &Path) -> Option<Arc<Compiled>> {
        let entry = shared(&self.paths).get(path).copied()?;
        self.answer_at(path, entry.serving())?.ok()
    }

    /// The background check: every path this cache holds a pointer for, looked
    /// at again, and a change compiled and swapped in once the program has been
    /// quiet for `[opcache] settle`. [`watch`] runs it once per
    /// `revalidate_freq`.
    ///
    /// Answers how long until the soonest change it held back is quiet, and
    /// `None` where it held none back, so that the next pass can be timed to
    /// take it then.
    ///
    /// A pass a watcher event started looks only at the programs the event
    /// named, and in each one's current trace `stat`s only the paths the event
    /// named ([`Self::narrowed`]). The compare after the compile `stat`s every
    /// file, so a write the event missed is still found in this round.
    ///
    /// **What it costs:** [`Self::revalidate_trace`]'s `stat`s for every path
    /// it looks at, per call, which for an evented pass are the event's paths
    /// and the trace's probes, and one more `stat` per file of a program whose
    /// content changed. None of it is on a request's path.
    ///
    /// A compile the compare before the swap threw away is looked at and taken
    /// again in the same pass, up to [`RETAKES`] times, so a write the watcher
    /// missed is compiled in this round and never trusted to an event.
    pub(crate) fn revalidate(&self) -> Option<Duration> {
        let narrow = self.narrowed();
        let held: Vec<(PathBuf, PathEntry)> = shared(&self.paths)
            .iter()
            .filter(|(path, _)| {
                narrow
                    .as_ref()
                    .is_none_or(|named| named.programs.contains(*path))
            })
            .map(|(path, entry)| (path.clone(), *entry))
            .collect();
        let mut soonest: Option<Duration> = None;
        let mut swapped = 0_usize;
        let mut found = false;
        for (written, entry) in held {
            let path = written.to_string_lossy();
            // A compile the compare before the swap threw away, because a
            // file moved while it ran, published nothing. The program is
            // looked at again and taken once more in this pass, so a write
            // the watcher missed does not wait for the next one.
            let mut tries = 0_usize;
            loop {
                tries += 1;
                // The first look `stat`s only the event's paths. A retake
                // follows a write the event did not name, so it looks at all.
                let only = narrow
                    .as_ref()
                    .filter(|_| tries == 1)
                    .map(|named| &named.paths);
                let Ok(observed) = self.look(&path, &written, Some(entry), only) else {
                    break;
                };
                let changed = self.generation(&written, observed.content_hash) != entry.serving();
                if changed && let Some(wait) = self.unsettled(&written, entry, &observed) {
                    soonest = Some(soonest.map_or(wait, |soonest| soonest.min(wait)));
                    // The pass timed for this wait looks at this program, even
                    // where an event started it. A narrowed pass puts its paths
                    // back, so that pass is narrowed to them too. A whole pass's
                    // look named no paths, so the pass after it is whole.
                    let mut hinted = self.hinted.lock();
                    hinted.named.insert(written.clone());
                    if let Some(only) = only {
                        hinted.paths.extend(only.iter().cloned());
                        hinted.held = true;
                    }
                    break;
                }
                // A change found: a compile of this program running now of an
                // older disk stops. A compile of the disk this pass sees goes
                // on, and this pass waits for it. Another program's compile
                // goes on.
                if changed {
                    self.want_for(&written, Some(&self.key(&written, observed.content_hash)));
                }
                let started = self.started();
                crate::steps::round_compile(|| {
                    self.take(&path, &written, Some(entry), &observed, Some(started))
                });
                let landed = self
                    .pointer(&written)
                    .is_none_or(|now| now.unit != entry.unit || now.failed != entry.failed);
                if !changed || landed || tries >= RETAKES {
                    break;
                }
            }
            if let Some(moved) = self
                .pointer(&written)
                .and_then(|now| Some((now, self.changed_since(&written, entry, now)?)))
            {
                let (now, moved) = moved;
                if self.first_report(&written, now, &moved) {
                    self.report(&moved);
                }
                swapped += usize::from(matches!(moved, Rechecked::Swapped { .. }));
                found = true;
            }
            self.store_after_swap(&written);
        }
        if found && let Some(reports) = self.reports.get() {
            reports.pass(swapped, self.failing());
        }
        crate::steps::print_round("check", false);
        soonest
    }

    /// [`Self::revalidate`] for `nvs reload`
    /// (`rule:config/a-reload-command-checks-now-and-waits`): every loaded
    /// program is checked at once, without `settle`'s wait, because the caller
    /// says its writes are done. It returns once every compile it started, or
    /// waited behind, has ended.
    ///
    /// A compile a newer change stopped, or the tree moved under, is thrown
    /// away, and the program is checked again at once until a compile ends
    /// with the disk unchanged. A program whose files keep moving is not
    /// reported, and keeps what it served. A program whose entry file cannot
    /// be read keeps what it served, as in [`Self::revalidate`], and is not
    /// reported.
    ///
    /// Each program that serves a different answer now and compiles is one
    /// [`Rechecked::Swapped`]. Each that does not compile is one
    /// [`Rechecked::Failed`], whether this call or an earlier check found the
    /// failure, because a reload reports every program that does not match the
    /// disk. A path no request has loaded has no pointer, so it is not
    /// compiled here: its first request compiles it.
    ///
    /// It returns at the swap. The store writes and the rewatch run after it,
    /// on a thread of their own ([`Self::after_reply`]).
    ///
    /// **What it costs:** one [`Self::revalidate`] pass with no wait, on the
    /// reload's thread, and nothing kept.
    pub(crate) fn revalidate_now(self: &Arc<Self>) -> Vec<Rechecked> {
        let held: Vec<(PathBuf, PathEntry)> = shared(&self.paths)
            .iter()
            .map(|(path, entry)| (path.clone(), *entry))
            .collect();
        let mut found = Vec::new();
        let mut owed = Vec::new();
        for (written, before) in held {
            let path = written.to_string_lossy().into_owned();
            let settled = loop {
                // Recorded before the disk is read: a watcher event for this
                // program that lands after this read stops the compile below.
                let started = self.started();
                // Read again on every try: a timer pass may have moved the
                // pointer, and a stale one would lose step 4's compare.
                let Some(entry) = self.pointer(&written) else {
                    break None;
                };
                let Ok(observed) = self.look(&path, &written, Some(entry), None) else {
                    break None;
                };
                // A compile running now of the disk this look sees is joined:
                // `take` waits for it and its compare. One of an older disk
                // stops at its next stop point, and `take` compiles this one.
                self.want_for(&written, Some(&self.key(&written, observed.content_hash)));
                crate::steps::round_compile(|| {
                    self.take(&path, &written, Some(entry), &observed, Some(started))
                });
                let Some(now) = self.pointer(&written) else {
                    break None;
                };
                // A compile that published, or an answer the table held, left
                // the pointer naming what the disk holds. A compile a newer
                // change stopped, or the tree moved under, published nothing,
                // and the program is compiled again from what the disk holds
                // now. A program whose files keep moving is not broken: it
                // keeps serving what it served until the disk holds still.
                if self.generation(&written, observed.content_hash) == now.serving() {
                    break Some(now);
                }
            };
            let Some(now) = settled else {
                continue;
            };
            // Only what moved is logged. A program that was already broken is
            // reported again in the reply, and was logged when it broke.
            if let Some(moved) = self.changed_since(&written, before, now) {
                if self.first_report(&written, now, &moved) {
                    self.report(&moved);
                }
                if matches!(moved, Rechecked::Swapped { .. }) {
                    owed.push(written.clone());
                }
                found.push(moved);
            } else if let Some(failed) = now.failed {
                let (message, first) = self
                    .failure_at(&written, failed)
                    .unwrap_or_else(|| (format!("`{path}` could not be compiled"), None));
                found.push(Rechecked::Failed {
                    entry: written,
                    message,
                    first,
                });
            }
        }
        crate::steps::print_round("reload", true);
        self.after_reply(owed);
        found
    }

    /// The work of a reload that the reply does not wait for: the store writes
    /// of each program in `owed` that swapped ([`Self::store_after_swap`]), and
    /// [`Self::rewatch`], since a swap may have moved what the programs read.
    /// It runs on a thread of its own, so the caller replies at the swap.
    ///
    /// A store write that fails costs only reuse at the next start, so the
    /// reply loses nothing by leaving first. A file saved in a directory the
    /// swap newly reached, before the rewatch ends, waits for the next timed
    /// pass or reload. Two of these run one after the other ([`AFTER`]), and
    /// each reads the table when it starts, so the last watch set is the newest.
    /// The work counts as a compile in flight ([`ReturnFreed`]) until it ends,
    /// so a reading of the heap at rest waits for it.
    ///
    /// **What it costs:** one short-lived thread per reload, and the same
    /// writes and rewatch the reply waited for before. Where the thread cannot
    /// start, the work runs here, before the reply.
    fn after_reply(self: &Arc<Self>, owed: Vec<PathBuf>) {
        let busy = ReturnFreed::start();
        let me = Arc::clone(self);
        let work = move || {
            let _busy = busy;
            let _one = AFTER.lock();
            for written in &owed {
                me.store_after_swap(written);
            }
            me.rewatch();
        };
        let job = std::sync::Arc::new(Mutex::new(Some(work)));
        let run = {
            let job = Arc::clone(&job);
            move || {
                if let Some(work) = job.lock().take() {
                    work();
                }
            }
        };
        if std::thread::Builder::new()
            .name("nvs-after-reload".into())
            .spawn(run)
            .is_err()
            && let Some(work) = job.lock().take()
        {
            work();
        }
    }

    /// The pointer of `path` now, or `None` where it has none.
    fn pointer(&self, path: &Path) -> Option<PathEntry> {
        shared(&self.paths).get(path).copied()
    }

    /// The message and the first error of the failure the table holds for
    /// `path` at `generation`, or `None` where it holds none there.
    fn failure_at(
        &self,
        path: &Path,
        generation: Generation,
    ) -> Option<(String, Option<crate::Located>)> {
        let key = self.key_of(path, generation);
        match shared(&self.units).get(&key)? {
            CompileState::Failed(failure) => Some((failure.message.clone(), failure.first.clone())),
            CompileState::Compiling(_) | CompileState::Ready(_) => None,
        }
    }

    /// Step 2: what the file behind `written` holds now, with every path its
    /// program's last compile read, missed or probed checked again
    /// ([`Self::revalidate_trace`]). An edit to any of those is one the entry
    /// file's digest does not move.
    ///
    /// A file the system will not answer for keeps whatever it last resolved
    /// to — step 5's reading, for the same reason: the pointer still names the
    /// last content that compiled, and a path being replaced by a rename is
    /// momentarily absent. That is the `Err`, and so is a path with no pointer,
    /// reported here in the shape `front_end` would have reported it.
    fn look(
        &self,
        path: &str,
        written: &Path,
        known: Option<PathEntry>,
        only: Option<&HashSet<PathBuf>>,
    ) -> Result<Observed, Answer> {
        let before = nvs_diagnostics::work::so_far();
        let mut observed = match observe(written, self.revalidation().validate, known) {
            Ok(observed) => observed,
            Err(error) => {
                if let Some(answer) = known.and_then(|e| self.answer_at(written, e.serving())) {
                    return Err(answer);
                }
                eprintln!("error: could not read {}: {error}", written.display());
                return Err(Err(format!(
                    "`{path}` could not be compiled; see the errors above"
                )));
            }
        };
        observed.swept = self.revalidate_trace(
            written,
            observed.content_hash,
            only,
            &mut observed.confirmed,
            &mut observed.known,
            &mut observed.outside_held,
        );
        // The entry file holds the content the look hashed, at the path the compile reads it by.
        observed
            .confirmed
            .insert(real_path(written), *observed.content_hash.as_bytes());
        observed.files = nvs_diagnostics::work::so_far() - before;
        Ok(observed)
    }

    /// Steps 3 to 5 for what [`Self::look`] observed: answer it from the table,
    /// or compile it, then move the pointer on success and record the failure
    /// on one. `started` is the `wanted` generation a background check
    /// ([`Self::revalidate`], [`Self::revalidate_now`]) recorded. Its compile
    /// stops where a newer change outdated it ([`Self::outdated`]), and it
    /// discards a compile the tree moved under ([`Self::moved`]). A request's
    /// compile has no `started`, and neither stops nor discards. It waits for
    /// a place in the gate of request-started compiles ([`Self::requested`]).
    fn take(
        &self,
        path: &str,
        written: &Path,
        known: Option<PathEntry>,
        observed: &Observed,
        started: Option<u64>,
    ) -> Answer {
        let mut mine = match self.claim_or_answer(written, known, observed) {
            Claimed::Answered(answer) => return answer,
            Claimed::Mine(mine) => mine,
        };
        // A compile a request starts waits here for a place, after its claim,
        // so a caller behind it holds no place while it waits.
        mine.place = started.is_none().then(|| self.requested.enter());
        self.compile_claimed(path, written, known, observed, started, mine)
    }

    /// The answer the table holds for what [`Self::look`] observed, settled
    /// into the pointer, and `None` where it holds none.
    fn answered(
        &self,
        written: &Path,
        known: Option<PathEntry>,
        observed: &Observed,
    ) -> Option<Answer> {
        let (generation, answer) = self.answer(written, observed.content_hash)?;
        let since = known.map(|entry| entry.unit.content);
        self.settle_pointer(written, observed, generation, since, answer.is_ok());
        Some(answer)
    }

    /// The first half of [`Self::take`]: the answer the table holds, or the
    /// claim that makes this caller the one that compiles. A caller behind
    /// another caller's compile waits for it here, and on a core it parks.
    ///
    /// The table's work is inside a `Detached` bracket, because the table is
    /// the process's. The wait is outside it, because the bracket is the
    /// thread's and another task runs on the core while this one parks.
    fn claim_or_answer<'a>(
        &self,
        written: &Path,
        known: Option<PathEntry>,
        observed: &Observed,
    ) -> Claimed<'a> {
        // An observation that did not move addresses the unit the pointer
        // names, and one that did may still name a program this process
        // compiled before — a reverted edit, or a broken one being observed
        // again. Either way it is answered without reaching a flight at all.
        {
            let _process = nvs_runtime::budget::Detached::begin();
            if let Some(answer) = self.answered(written, known, observed) {
                return Claimed::Answered(answer);
            }
        }

        // 3. The compile itself, which is the only step that costs anything —
        //    and which the fleet pays for once. The caller that claims this
        //    content's key is the one that runs it; a caller that arrives while
        //    it runs waits behind the same flight, so a cold path stormed by
        //    every core at once costs one front end rather than one per core.
        //    The key claimed here is the one a lookup can spell, which is the
        //    entry file's digest and no probes the first time. What the compile
        //    publishes is that key with the whole-program digest and the probe
        //    digest its own trace gives, which only a finished front end knows.
        //
        //    Every caller but that one reads what the compile published. A
        //    caller that waited and finds nothing claims the key again: the
        //    compile it waited on stopped, was thrown away or panicked, and
        //    the next compile of this content is still one per process. Two
        //    callers that both compiled it here would each publish a unit and
        //    keep a copy of its code. Only a key found landed with nothing
        //    to answer, a [`Self::record`] for another content of this path
        //    having swept it out in between, compiles on this caller's own
        //    account, which is what every caller did before there was a flight
        //    to wait behind.
        let mine = |key, flight| {
            Claimed::Mine(Mine {
                key,
                landing: Landing(flight),
                place: None,
            })
        };
        loop {
            let ahead = {
                let _process = nvs_runtime::budget::Detached::begin();
                let key = self.key(written, observed.content_hash);
                let flight = Arc::new(Flight::default());
                match self.claim(&key, &flight) {
                    Claim::Mine => return mine(key, flight),
                    Claim::Behind(ahead) => ahead,
                    Claim::Landed => {
                        return match self.answered(written, known, observed) {
                            Some(answer) => Claimed::Answered(answer),
                            None => mine(key, flight),
                        };
                    }
                }
            };
            #[cfg(test)]
            stop_point::at(written, stop_point::Point::Behind);
            ahead.wait();
            let _process = nvs_runtime::budget::Detached::begin();
            drop(ahead);
            if let Some(answer) = self.answered(written, known, observed) {
                return Claimed::Answered(answer);
            }
        }
    }

    /// The second half of [`Self::take`]: the compile this caller claimed in
    /// `mine`, published, and the pointer moved. It holds the place `mine`
    /// carries until it returns.
    fn compile_claimed(
        &self,
        path: &str,
        written: &Path,
        known: Option<PathEntry>,
        observed: &Observed,
        started: Option<u64>,
        mine: Mine<'_>,
    ) -> Answer {
        let background = started.is_some();
        // What step 4 below compares against: the pointer as the caller found
        // it, read once so that everything after it — the `stat`, the hash and
        // the compile — happens outside the map.
        let since = known.map(|entry| entry.unit.content);
        let Mine {
            key,
            landing,
            place: _place,
        } = mine;
        let flight = Arc::clone(&landing.0);
        let under = started.map(|at| Under {
            at,
            flight: &flight,
        });
        // A failure is published under its own trace too, which is the key the
        // next check of this content spells while nothing it read has moved,
        // and is how it is answered rather than recompiled.
        // Cleared first, so a failure names only an error of this compile.
        drop(crate::take_first_error());
        // Dropped on every way out below, after the compile's memory, and on
        // the finished path the unit it replaced, are freed.
        let _return_freed = ReturnFreed::start();
        // Taken before the compile reads anything: a stamp older than this
        // vouches for what the compile read ([`Self::moved`]).
        let began = SystemTime::now();
        // Read once, so the types, the policy, the key and the store are of one configuration.
        let basis = self.basis();
        // The last stop point is here, before the pointer may move. The work is
        // counted on this thread, which runs the whole compile.
        crate::steps::reset();
        let (compiled, mut files) = nvs_diagnostics::work::counted(|| {
            // Every step inside it takes its time out of `rest`.
            let _rest = crate::steps::start(crate::steps::Step::Rest);
            self.compile(path, written, observed, under, &basis)
                .ok()
                .filter(|_| !self.outdated(under))
        });
        files += observed.files;
        crate::steps::print(&written.display());
        let first = crate::take_first_error();
        // A stopped compile publishes nothing. Its waiters find no unit, and one
        // of them claims the key again. Its work is one `debug` record.
        let Some((outcome, mut trace)) = compiled else {
            self.release(&key, &flight);
            drop(landing);
            self.report_stopped(written, "outdated", files);
            return Err(format!("`{path}` was outdated while it was compiled"));
        };
        #[cfg(test)]
        stop_point::at(written, stop_point::Point::Swap);
        // A tree that moved while the compile ran may have been read half old
        // and half new, which is a program nobody wrote. The background check
        // throws such a compile away and records nothing, so its next pass
        // looks again and compiles the tree once it is quiet. A request only
        // compiles a path with nothing else to serve, so it keeps what it read.
        let (moved, again) = nvs_diagnostics::work::counted(|| {
            background && self.moved(written, observed.content_hash, &mut trace, began)
        });
        files += again;
        if moved {
            self.release(&key, &flight);
            drop(landing);
            self.report_stopped(written, "moved", files);
            return Err(format!("`{path}` changed while it was compiled"));
        }
        let state = match outcome {
            Ok(compiled) => {
                *compiled.files.lock() = files;
                CompileState::Ready(compiled)
            }
            Err(message) => CompileState::Failed(Failure { message, first }),
        };
        // 4 and 5: the pointer moves only on success. What the table keeps for
        // this path is the unit in force and the one it replaced, plus at most
        // the failure the next resolve of this content is owed. A success
        // becomes the unit in force, so the one in force now is the one it
        // replaced, and the one before that goes.
        let ready = matches!(state, CompileState::Ready(_));
        let generation = Generation {
            content: observed.content_hash,
            program: trace.program,
            probes: trace.probes,
        };
        let keep: Vec<Generation> = known
            .map(|entry| {
                let replaced = entry
                    .replaced
                    .filter(|_| !ready || entry.unit == generation);
                [Some(entry.unit), replaced].into_iter().flatten().collect()
            })
            .unwrap_or_default();
        // Under the compile's own environment. The claimed key may be older than that, where a
        // reload came between the claim and the compile's start.
        let published = UnitKey::new(written, trace.program, trace.probes, basis.env);
        // Taken from the state before it goes into the table, so a record for
        // another content of this path, landing in between, cannot take this
        // caller's answer with it.
        let reply = reply(&state).expect("a finished compile is an answer");
        let reached = observed.content_hash;
        if !self.record(published, reached, state, &keep, trace, basis.count) {
            // A reload moved the configuration while this compiled. A request gets the unit of
            // the configuration it started under, and a background compile ends as an outdated
            // one. The waiters claim the key again and compile under the new configuration.
            self.release(&key, &flight);
            drop(landing);
            if background {
                self.report_stopped(written, "outdated", files);
                return Err(format!("`{path}` was outdated while it was compiled"));
            }
            return reply;
        }
        // The waiters, released once the answer is in the table and not before.
        // The explicit drop is the ordering; the guard is for the path where
        // the line above never ran at all.
        drop(landing);
        self.settle_pointer(written, observed, generation, since, ready);
        // A background check makes the writes once its swap is logged. A
        // request compiled a path with nothing to serve, so nothing is logged
        // and the writes follow the swap here.
        if !background {
            self.store_after_swap(written);
        }
        reply
    }

    /// Writes `program compile stopped` for a compile of `written` that ended
    /// without a unit, where this compiler reports: `why` is `outdated` for one
    /// a newer change stopped, and `moved` for one whose files moved while it
    /// ran. `files` is the work it did.
    fn report_stopped(&self, written: &Path, why: &str, files: nvs_diagnostics::work::FileWork) {
        #[cfg(test)]
        stop_point::stopped(why, files);
        if let Some(reports) = self.reports.get() {
            reports.stopped(written, why, files);
        }
    }

    /// What the table holds for `path` at `content`, and `None` where it holds
    /// nothing. The [`Generation`] beside it is the one the answer was read
    /// under.
    fn answer(&self, path: &Path, content: Digest) -> Option<(Generation, Answer)> {
        let generation = self.generation(path, content);
        Some((generation, self.answer_at(path, generation)?))
    }

    /// What the table holds for `path` at `generation` — the one place a
    /// [`CompileState`] becomes a caller's answer, and the whole of a request
    /// for a path that has a pointer.
    ///
    /// The key is spelled before `units` is read, because spelling it reads
    /// `env`, and no lock here is ever held across another ([`Self::key`]).
    fn answer_at(&self, path: &Path, generation: Generation) -> Option<Answer> {
        let key = self.key_of(path, generation);
        reply(shared(&self.units).get(&key)?)
    }

    /// How long until the program behind `path` has been quiet for `[opcache]
    /// settle`, and `None` where it already has: the newest stamp among the
    /// entry file, every file the traces of both contents read, and every
    /// directory they listed, against the settle time.
    ///
    /// A stamp in the future is left out. The clock that wrote it is not this
    /// one, and holding a change back until that moment could hold it for as
    /// long as the two clocks disagree.
    ///
    /// The stamps of the observed content's traces are the ones its check took
    /// ([`Observed::swept`]), so a program whose entry file did not move is
    /// `stat`ed once before its compile. Only a content that check did not
    /// cover is `stat`ed here: the entry's last content after an edit to the
    /// entry file, and a content whose check stopped early.
    fn unsettled(&self, path: &Path, entry: PathEntry, observed: &Observed) -> Option<Duration> {
        let _stat = crate::steps::round(crate::steps::Round::Stat);
        let swept = observed.swept.filter(|sweep| sweep.whole);
        let uncovered = [
            (entry.unit.content != observed.content_hash).then_some(entry.unit.content),
            swept.is_none().then_some(observed.content_hash),
        ];
        let watched: Vec<PathBuf> = {
            let traces = shared(&self.traces);
            uncovered
                .iter()
                .flatten()
                .filter_map(|content| traces.get(&(path.to_path_buf(), *content)))
                .flat_map(|traced| &traced.traces)
                .flat_map(|trace| {
                    let files = trace.files.iter().map(|read| read.path.clone());
                    files.chain(trace.listed.iter().map(|listed| listed.dir.clone()))
                })
                .collect()
        };
        let now = SystemTime::now();
        let evented = *self.evented.lock();
        let newest = watched
            .iter()
            .filter_map(|path| stamp_of(path))
            .chain(observed.stamp)
            .map(|stamp| stamp.modified)
            .chain(evented)
            .chain(swept.and_then(|sweep| sweep.newest))
            .filter(|modified| *modified <= now)
            .max();
        Sweep::wait(newest, self.revalidation().settle, now)
    }

    /// The program `path` at `content` is addressed by right now: the
    /// [`Traced::current`] trace [`Self::traces`] holds for that content — its
    /// whole-program digest and its probe digest. Where there is none, it is
    /// the entry file's digest and [`ProbeHash::unrecorded`], which is the key
    /// a compile of the content claims under.
    fn generation(&self, path: &Path, content: Digest) -> Generation {
        let (program, probes) = shared(&self.traces)
            .get(&(path.to_path_buf(), content))
            .and_then(|traced| traced.current)
            .unwrap_or((content, ProbeHash::unrecorded()));
        Generation {
            content,
            program,
            probes,
        }
    }

    /// The key `path` at `content` is addressed by right now: its
    /// [`Self::generation`] under the environment this process is serving.
    ///
    /// Every map is read and released before the caller touches `units`, so
    /// no lock in this resolver is ever held across another: a reload taking
    /// the write half of either cannot meet a reader holding the other.
    fn key(&self, path: &Path, content: Digest) -> UnitKey {
        self.key_of(path, self.generation(path, content))
    }

    /// `generation` of `path` as a key, under the environment this process is
    /// serving.
    fn key_of(&self, path: &Path, generation: Generation) -> UnitKey {
        UnitKey::new(path, generation.program, generation.probes, self.env())
    }

    /// Step 2's other half: every path a compile of this content read, missed
    /// or probed, checked again under the gate the entry file's `stat` rides
    /// rather than one of their own.
    ///
    /// The current trace is checked first. Where a path it names answers
    /// differently now, the next compile would read a different program, so
    /// the trace is no longer this content's, and the other traces kept for
    /// this content are checked newest first. The first one that still
    /// describes the disk becomes current, which is how undoing an edit to a
    /// `require`d file finds the unit compiled before it. Where none does,
    /// nothing is current: the check behind this call spells the unrecorded
    /// key, misses, and compiles. Where the trace that stays current had a
    /// stamp refreshed, the refreshed stamps are written back, so a file re-read
    /// once is not re-read on every later check.
    ///
    /// No trace and no unit is removed here. A trace that moved may describe
    /// the disk again after a revert, a unit is still the right answer for the
    /// key it is under, and [`Self::record`] is the one place that takes either
    /// out of its map.
    ///
    /// **What it costs:** one resolution of the entry path through its links,
    /// one `stat` per file the program read or missed and per
    /// directory a discovery scan listed, one `exists` per probed path, and a
    /// read or a listing only for a path whose stamp moved (or every one, under
    /// `validate = "hash"`) — per check, and
    /// once more for each path of another trace kept for this content that no
    /// trace before it in this look found as it has it, when the current one
    /// moved ([`Seen::found`]).
    ///
    /// It returns the newest stamp it took ([`Sweep`]), which the settle wait
    /// reads instead of a `stat` pass of its own, and `None` where no trace is
    /// kept for this content, so it took none.
    ///
    /// `only` is the paths a watcher event named, for a pass the event started
    /// or a pass timed for its `settle` wait ([`Self::narrowed`]). The trace
    /// that decides `held`, the current one or else the last compile's, then
    /// `stat`s those paths and its probes alone, and keeps every other stamp it
    /// has: the last check confirmed them, and the compare after the compile
    /// `stat`s every file ([`Self::moved`]), and under `validate = "hash"`
    /// reads every one. The event, not a stamp, says what is left out, so the
    /// two policies narrow alike. Every other trace kept for this content has
    /// stamps no check confirmed since. A path the narrowed trace keeps is
    /// compared with that trace by digest, and every other path is checked
    /// whole ([`Basis`]). So an edit undone is still found without a compile.
    ///
    /// `held` is set to whether the current trace's probes, missed paths and
    /// listed directories were found as they were ([`Observed::outside_held`]).
    /// Where an earlier look found every trace moved, the trace the last
    /// compile recorded ([`Traced::last`]) decides it, checked whole.
    fn revalidate_trace(
        &self,
        path: &Path,
        content: Digest,
        only: Option<&HashSet<PathBuf>>,
        confirmed: &mut nvs_lsp::graph::Confirmed,
        known: &mut Known,
        held: &mut bool,
    ) -> Option<Sweep> {
        let _stat = crate::steps::round(crate::steps::Round::Stat);
        let entry = (path.to_path_buf(), content);
        let validate = self.revalidation().validate;
        let checked = SystemTime::now();
        let mut sweep = Sweep::default();
        let (was, found) = {
            let traces = shared(&self.traces);
            let traced = traces.get(&entry)?;
            let id = |trace: &Trace| (trace.program, trace.probes);
            let holds = traced.current.or(traced.last);
            let first = traced
                .traces
                .iter()
                .filter(|trace| Some(id(trace)) == holds);
            let others = traced
                .traces
                .iter()
                .rev()
                .filter(|trace| Some(id(trace)) != holds);
            // A narrowed pass compares every other trace with the one it narrows,
            // built once the first one moved.
            let basis = std::cell::OnceCell::new();
            let narrowed = only.and_then(|_| first.clone().next());
            let first = first.map(|trace| (trace, false));
            let others = others.map(|trace| (trace, true));
            let found = first.chain(others).find_map(|(trace, other)| {
                let mut seen = Seen {
                    sweep: &mut sweep,
                    confirmed: Some(&mut *confirmed),
                    held: (Some(id(trace)) == holds).then_some(&mut *held),
                    known: Some(&mut *known),
                };
                let (only, basis) = match narrowed {
                    Some(narrowed) if other => {
                        (only, Some(basis.get_or_init(|| Basis::of(narrowed))))
                    }
                    _ if other => (None, None),
                    _ => (only, None),
                };
                describes_the_disk(path, trace, validate, checked, (only, basis), &mut seen)
                    .map(|stamps| (id(trace), stamps))
            });
            (traced.current, found)
        };
        if matches!(found, Some((id, None)) if Some(id) == was)
            || (found.is_none() && was.is_none())
        {
            return Some(sweep);
        }
        let mut traces = self.exclusive(&self.traces);
        // Only onto the state that was checked: a compile that landed in
        // between recorded a current trace, and stamps, of its own.
        let Some(traced) = traces.get_mut(&entry) else {
            return Some(sweep);
        };
        if traced.current != was {
            return Some(sweep);
        }
        traced.current = None;
        let Some((id, stamps)) = found else {
            return Some(sweep);
        };
        let Some(trace) = traced
            .traces
            .iter_mut()
            .find(|trace| (trace.program, trace.probes) == id)
        else {
            return Some(sweep);
        };
        traced.current = Some(id);
        if let Some((files, dirs)) = stamps {
            for (read, stamp) in trace.files.iter_mut().zip(files) {
                read.stamp = stamp;
            }
            for (listed, stamp) in trace.listed.iter_mut().zip(dirs) {
                listed.stamp = stamp;
            }
        }
        Some(sweep)
    }

    /// Whether the tree behind a compile of `written` at `content` moved while
    /// that compile ran: the entry file no longer holds `content`, the entry
    /// path resolves through its links to another file, or a file, probe or
    /// listed directory in `trace` no longer holds what the compile found there.
    ///
    /// It is also where a background compile's trace gets its stamps. The
    /// compile took none ([`looks`]), so this compare is the round's one `stat`
    /// per file and listed directory after the compile. A stamp older than
    /// `began`, taken before the compile read anything, vouches for the read
    /// ([`vouching`]), and its file is not read again. Every other file is read
    /// and hashed, and keeps no stamp, so the next check reads it.
    ///
    /// **What it costs:** one read of the entry file, one resolution of its
    /// path, one `stat` per probe, file and listed directory of the trace, and
    /// a read or a listing only where the stamp cannot vouch (or every one,
    /// under `validate = "hash"`), per background compile.
    fn moved(&self, written: &Path, content: Digest, trace: &mut Trace, began: SystemTime) -> bool {
        let _stat = crate::steps::round(crate::steps::Round::Stat);
        let entry_holds =
            std::fs::read(written).is_ok_and(|source| content_hash(&source) == content);
        if !entry_holds {
            return true;
        }
        if let Some(real) = &trace.real
            && real_path(written) != *real
        {
            return true;
        }
        if !trace.links.iter().all(nvs_diagnostics::Link::holds) {
            return true;
        }
        if trace
            .answers
            .iter()
            .any(|(probed, existed)| nvs_diagnostics::work::stat(probed).is_ok() != *existed)
        {
            return true;
        }
        let trusts = self.revalidation().validate == Validate::Mtime;
        for read in &mut trace.files {
            let Some(digest) = read.digest else {
                // A miss moved the moment anything is there.
                nvs_footprint::exists(&read.path);
                if nvs_diagnostics::work::stat(&read.path).is_ok() {
                    return true;
                }
                continue;
            };
            // A text the compile took from an earlier round was read before
            // `began`, so only its own stamp vouches for it.
            let stamp = vouching(stamp_of(&read.path), began)
                .filter(|now| read.used.is_none_or(|used| used == *now));
            if !(trusts && stamp.is_some()) {
                nvs_footprint::file(&read.path);
                let holds = read_and_hash(&read.path).is_some_and(|hash| hash == digest);
                if !holds {
                    return true;
                }
            }
            read.stamp = stamp;
        }
        for listed in &mut trace.listed {
            let stamp = vouching(stamp_of(&listed.dir), began);
            if !(trusts && stamp.is_some())
                && nvs_hir::autoload::listed_names(&listed.dir) != listed.names
            {
                return true;
            }
            listed.stamp = stamp;
        }
        false
    }

    /// Takes `flight`'s placeholder out of the table, where it is still there,
    /// for a compile that publishes nothing. A caller waiting on it then finds
    /// nothing under the key and claims it again, so one of the waiters
    /// compiles the content and the others wait behind it.
    ///
    /// The table is then shrunk to its entries, as [`Self::record`] says why.
    fn release(&self, key: &UnitKey, flight: &Arc<Flight>) {
        let mut units = self.exclusive(&self.units);
        if matches!(units.get(key), Some(CompileState::Compiling(held)) if Arc::ptr_eq(held, flight))
        {
            units.remove(key);
            units.shrink_to_fit();
        }
    }

    /// Who compiles `key`, decided under the write guard so that exactly one
    /// caller can be told to: this one, which found the table holding nothing
    /// for it and left `flight` there for whoever arrives next, or the caller
    /// already running it, or nobody because it has already landed.
    ///
    /// The two answers that are not [`Claim::Mine`] hand back no unit, and the
    /// caller re-reads the table through [`Self::answer`] instead. That keeps
    /// one place where a [`CompileState`] becomes a caller's answer, and it is
    /// also the honest shape: what a waiter wants is what the table holds when
    /// it wakes, which is not what it held when it went to sleep.
    fn claim(&self, key: &UnitKey, flight: &Arc<Flight>) -> Claim {
        let mut units = self.exclusive(&self.units);
        match units.get(key) {
            Some(CompileState::Compiling(ahead)) if !ahead.has_landed() => {
                Claim::Behind(Arc::clone(ahead))
            }
            Some(CompileState::Ready(_) | CompileState::Failed(_)) => Claim::Landed,
            // Nothing, or the placeholder of a compile that ended without
            // publishing or taking it out, as on a panic outside the compiler.
            Some(CompileState::Compiling(_)) | None => {
                units.insert(key.clone(), CompileState::Compiling(Arc::clone(flight)));
                Claim::Mine
            }
        }
    }

    /// Steps 4 and 5 for one check that reached `generation`: the pointer moves
    /// to it where it compiled ([`Self::advance`]), and where it did not, the
    /// pointer stays and names it as the failure its requests are answered
    /// with ([`Self::fail`]).
    fn settle_pointer(
        &self,
        path: &Path,
        observed: &Observed,
        generation: Generation,
        since: Option<Digest>,
        ready: bool,
    ) {
        if ready {
            self.advance(path, observed, generation, since);
        } else {
            self.fail(path, generation, since);
        }
    }

    /// Step 5's pointer write: the unit in force stays, and
    /// [`PathEntry::failed`] names `generation`, so every request of this path
    /// is answered with that failure until a check reaches a program that
    /// compiles. Only where nobody moved the pointer since, as in
    /// [`Self::advance`], and nothing at all for a path with no pointer: a path
    /// that has never compiled is looked at by each request that names it.
    ///
    /// The stamp stays the one the unit in force was observed with. [`observe`]
    /// trusts a matching stamp to mean that unit's content, so the stamp of the
    /// broken file must never stand beside it.
    fn fail(&self, path: &Path, generation: Generation, since: Option<Digest>) {
        let mut paths = self.exclusive(&self.paths);
        if let Some(entry) = paths.get_mut(path)
            && Some(entry.unit.content) == since
        {
            entry.failed = Some(generation);
        }
    }

    /// Step 4's pointer write: what this path resolves to now — published
    /// **only if nobody moved the pointer since**, which is the compare that
    /// rule's step 4 states rather than an assignment.
    ///
    /// `since` is the digest [`Self::take`] copied out of the map on its
    /// way in, and [`None`] — a path this resolve found nothing for — is one
    /// of its values rather than a case beside it, so two cold resolves of one
    /// path race on the same terms as two revalidations of it. A resolve that
    /// observed the file earlier therefore cannot roll back one that observed
    /// it later, however much longer its own compile took.
    ///
    /// Nothing is retried on a loss, and the caller is not told: the unit
    /// table is keyed by content and already holds what this resolve
    /// compiled, so it still answers with its own unit — what it has lost is
    /// only being the content the *next* resolve of this path starts from.
    /// [`bool`] is here for the tests that order two revalidations by hand.
    ///
    /// `generation` is the unit now in force. Where it differs from the one the
    /// pointer named, that one becomes [`PathEntry::replaced`]; where it is the
    /// same, the pointer keeps the one it had.
    fn advance(
        &self,
        path: &Path,
        observed: &Observed,
        generation: Generation,
        since: Option<Digest>,
    ) -> bool {
        let mut paths = self.exclusive(&self.paths);
        let known = paths.get(path).copied();
        if known.map(|entry| entry.unit.content) != since {
            return false;
        }
        let replaced = match known {
            Some(entry) if entry.unit == generation => entry.replaced,
            Some(entry) => Some(entry.unit),
            None => None,
        };
        paths.insert(
            path.to_path_buf(),
            PathEntry {
                unit: generation,
                replaced,
                failed: None,
                stamp: observed.stamp,
            },
        );
        drop(paths);
        if known.is_some_and(|entry| entry.unit != generation) {
            self.swapped.ring();
        }
        if known.is_none() {
            self.first_pointer();
            // A program loaded after the watch began is watched from its
            // first compile on. The watch thread sets the watches in the pass
            // this wake starts, before that pass looks at the disk, because a
            // request that compiles runs on a core: setting a watch waits for
            // the file watcher's thread, and that first wait makes state that
            // stays on the core's thread.
            self.loaded_unwatched.store(true, Ordering::Release);
            self.wake_watch();
        }
        true
    }

    /// Starts the [`watch`] thread that waits for this cache's first pointer,
    /// which is the first path it has something to check for. Only a path's
    /// first pointer calls this, so a request with a pointer never reaches it.
    fn first_pointer(&self) {
        let watcher = self.watcher.lock().upgrade();
        if let Some(signal) = watcher {
            let mut wake = signal.0.lock();
            if let Some(weak) = wake.waiting.take() {
                let next = self.revalidation().freq.max(FLOOR);
                start(&signal, &mut wake, weak, None, next);
            }
        }
    }

    /// `state` under `key`, and the entries this path is then allowed to keep:
    /// the program just reached, and the generations in `keep`.
    ///
    /// `keep` is what [`Self::compiled`] decides the path still owes: the unit
    /// in force and the one it replaced ([`PathEntry`]). After a success the
    /// unit in force is about to become the replaced one, and the one before it
    /// is not kept. After a failure both stay beside it. So a path holds at
    /// most three units, and at most one of them is a failure.
    ///
    /// The sweep is what keeps the table O(paths): every other generation of
    /// this path goes, and a unit a running [`Program`] still holds stays
    /// mapped through that program's own `Arc` rather than through this map.
    /// The traces go with their units, and a [`Traced::current`] whose trace
    /// went is cleared.
    ///
    /// A generation is the whole key, so the placeholder a compile claimed
    /// under — the entry file's digest and [`ProbeHash::unrecorded`] — goes the
    /// moment the trace that replaces it lands. [`Self::traces`] is then told
    /// the trace, keyed by `reached`, the entry file's digest, and made current,
    /// after the unit is in the table and before the waiters are released, so
    /// every caller woken by the landing spells the new key and finds the unit
    /// already under it. A caller arriving cold *between* the two writes spells
    /// the old key, finds the placeholder gone and compiles on its own account
    /// — the same answer the map already gives a waiter whose flight died, and
    /// it converges on the same entry rather than on a second one.
    ///
    /// **Both tables are shrunk to their entries after the sweep**, and the
    /// unit table again when [`Self::release`] takes a placeholder out. A hash
    /// table keeps its room after a remove, so it stays as large as the most
    /// entries it ever held. That peak depends on timing: a placeholder claimed
    /// while a path holds its three units, two checks claiming at once, or a
    /// check that read a file half written. A stopped compile under load left
    /// the unit table at 1688 bytes in some runs and 852 in others, with the
    /// same entries at rest. Shrunk, a table has the room a new table filled
    /// with its entries has. Cost: a capacity check per call, and one rehash
    /// of the table where it held more entries than it does now.
    ///
    /// Answers whether both tables have the entry. `false` is a compile whose `count` is older
    /// ([`Self::is_older`]). Where the reload came between the two tables, its clear took the
    /// unit out of the first one.
    fn record(
        &self,
        key: UnitKey,
        reached: Digest,
        state: CompileState,
        keep: &[Generation],
        trace: Trace,
        count: u64,
    ) -> bool {
        let path = key.path();
        let published = Generation {
            content: reached,
            program: trace.program,
            probes: trace.probes,
        };
        // Spelled before either guard is taken, because a key reads the basis.
        let kept_keys: Vec<UnitKey> = keep.iter().map(|g| self.key_of(path, *g)).collect();
        {
            let mut units = self.exclusive(&self.units);
            if self.is_older(count) {
                return false;
            }
            units.retain(|other, _| {
                other.path() != path || other == &key || kept_keys.contains(other)
            });
            units.insert(key.clone(), state);
            units.shrink_to_fit();
        }
        let mut traces = self.exclusive(&self.traces);
        if self.is_older(count) {
            return false;
        }
        traces.retain(|(traced_path, content), traced| {
            if traced_path != path {
                return true;
            }
            traced.traces.retain(|kept| {
                let generation = Generation {
                    content: *content,
                    program: kept.program,
                    probes: kept.probes,
                };
                generation == published || keep.contains(&generation)
            });
            if let Some(current) = traced.current
                && !traced
                    .traces
                    .iter()
                    .any(|kept| (kept.program, kept.probes) == current)
            {
                traced.current = None;
            }
            if let Some(last) = traced.last
                && !traced
                    .traces
                    .iter()
                    .any(|kept| (kept.program, kept.probes) == last)
            {
                traced.last = None;
            }
            !traced.traces.is_empty()
        });
        let traced = traces.entry((path.to_path_buf(), reached)).or_default();
        traced
            .traces
            .retain(|kept| (kept.program, kept.probes) != (trace.program, trace.probes));
        traced.current = Some((trace.program, trace.probes));
        traced.last = traced.current;
        traced.traces.push(trace);
        traces.shrink_to_fit();
        true
    }

    /// Whether a compile here may read and write a program's manifest: not under the
    /// debugger, not with coverage counted and not under the type checks. Each of these
    /// lowers the whole program, so a manifest would skip work the compile must do.
    fn reads_whole(&self) -> bool {
        self.debug.is_none() && !self.counts && !nvs_codegen::is_checking_types()
    }

    /// The server's settings for the back end ([`crate::back_end`]): no test code, a manifest
    /// of kind `serve` and writes after the swap. Under `incremental`, each function's code
    /// and each file's lowering are kept and placed per file. The debugger, coverage counts,
    /// the type checks and a production compile each lower the whole program.
    fn back_end_settings(&self, basis: &CompileBasis) -> crate::back_end::Settings {
        use crate::back_end::Whole;
        let whole = if self.debug.is_some() {
            Some(Whole::Debugger)
        } else if self.counts {
            Some(Whole::Coverage)
        } else if nvs_codegen::is_checking_types() {
            Some(Whole::TypeChecks)
        } else {
            None
        };
        crate::back_end::Settings::serve(basis.backtracking, self.revalidation().incremental, whole)
    }

    /// The compile of `written` from its manifest, where this compiler reads manifests
    /// ([`Self::reading_manifests`]), keeps nothing for the path yet, and every read the
    /// manifest names is unchanged. `real` is the entry file's path through every link.
    /// `None` for a miss, which takes the front end.
    ///
    /// A hit parses, checks and lowers no file. It prints the warnings the cold compile
    /// printed, places the stored code as the cold compile placed it, and keeps that code, so
    /// the next compile of the path reuses it. It keeps no lowering: that compile reads each
    /// file's lowered part from the store, as a new process does. Its [`Trace`] is the cold
    /// compile's, with the stamp each file and listed folder had before the
    /// hit read it, so the first check compares stamps and reads no file.
    ///
    /// Cost of a hit: one read and one hash of each file the manifest names, the decode of
    /// its tables and its load view, and the placement of the stored code. `basis` is what this
    /// compile is made from, and `extensions` the manifests of its extension set,
    /// which hold the text of each file an extension carries.
    fn whole_hit(
        &self,
        written: &Path,
        real: &Path,
        basis: &CompileBasis,
        extensions: &[nvs_ext::manifest::Manifest],
    ) -> Result<(Answer, Trace), Option<crate::whole::Miss>> {
        if self.manifests.get().is_none()
            || !self.reads_whole()
            || self.kept_for(written, basis.count).is_some()
        {
            return Err(None);
        }
        let cache = basis.cache.as_ref().ok_or(None)?;
        let settings = self.back_end_settings(basis);
        let hit =
            crate::whole::hit_placed(cache, settings, written, false, extensions).map_err(Some)?;
        let crate::whole::Hit {
            map,
            mut tables,
            id,
            unit,
            work,
            kept,
            stamps,
            digests,
            ..
        } = hit;
        let stamp = |path: &Path| stamps.get(path).copied().map(Stamp::from);
        let served = tables
            .served
            .take()
            .ok_or(Some(crate::whole::Miss::Decode))?;
        let mut diags = nvs_diagnostics::Diagnostics::new();
        for warning in std::mem::take(&mut tables.warnings) {
            diags.report(warning);
        }
        crate::render_diagnostics(&mut diags, &map);
        self.keep(written, kept, basis.count);
        let links = served
            .links
            .into_iter()
            .map(|(written, found)| nvs_diagnostics::Link {
                written: PathBuf::from(written),
                found: PathBuf::from(found),
            })
            .collect();
        let answers: Vec<(PathBuf, bool)> = served
            .answers
            .into_iter()
            .map(|(path, found)| (PathBuf::from(path), found))
            .collect();
        let files = served
            .files
            .into_iter()
            .map(|(path, digest)| {
                let path = PathBuf::from(path);
                Read {
                    // A miss has no stamp: it moves the moment anything is there.
                    stamp: digest.and_then(|_| stamp(&path)),
                    path,
                    digest: digest.map(Digest::from_bytes),
                    used: None,
                }
            })
            .collect();
        let listed: Vec<Listed> = served
            .listed
            .into_iter()
            .map(|(dir, names)| {
                let dir = PathBuf::from(dir);
                Listed {
                    stamp: stamp(&dir),
                    dir,
                    names,
                }
            })
            .collect();
        let probes = discovery_hash(
            &answers
                .iter()
                .map(|(path, _)| path.clone())
                .collect::<Vec<_>>(),
            &listed
                .iter()
                .map(|listed| (listed.dir.clone(), listed.names.clone()))
                .collect::<Vec<_>>(),
        );
        let compiled = Arc::new(Compiled {
            extensions: crate::extensions::kept_for(
                basis.extensions.clone(),
                unit.extension_classes(),
            ),
            unit: Arc::new(unit),
            routes: Arc::new(nvs_types::crossing::routes_from(
                &tables.routes,
                tables.links_absolutely,
                tables.module_links,
            )),
            id: id.into(),
            debug: None,
            coverage: None,
            query_sites: query_sites_from(&tables.query_sites),
            copy_sites: copy_sites_from(&tables.copy_sites),
            work,
            checked: 0,
            lowered: 0,
            pending: Mutex::new(None),
            records: Mutex::new(None),
            manifest: Mutex::new(None),
            replaced: Mutex::new(None),
            whole: Some(Whole::Hit),
            files: Mutex::default(),
            used: AtomicBool::new(false),
            reported: AtomicBool::new(false),
        });
        let trace = Trace {
            program: Digest::from_bytes(served.program),
            probes,
            answers,
            files,
            listed,
            links,
            real: Some(real.to_path_buf()),
        };
        // Each source text the hit read goes into the front-end graph with the stamp it had
        // before the read, off this request's path ([`OwedTexts`]). So the next compile takes
        // a file whose stamp held from here, and reads only the files that moved.
        if self.revalidation().incremental {
            let read: HashMap<PathBuf, (nvs_diagnostics::Stamp, [u8; 32])> = map
                .files()
                .filter_map(|file| file.path())
                .filter_map(|path| {
                    let stamp = stamps.get(path)?;
                    let digest = digests.get(path)?;
                    Some((path.to_path_buf(), (*stamp, *digest)))
                })
                .collect();
            let program: HashSet<PathBuf> = read.keys().cloned().collect();
            let mut fronts = self.fronts.lock();
            if !self.is_older(basis.count) {
                fronts.read.insert(written.to_path_buf(), program);
                fronts.owed.push(OwedTexts { map, read });
            }
        }
        Ok((Ok(compiled), trace))
    }

    /// Puts the texts the loads from the store owe into the kept front-end
    /// graph, or a new one, unless a compile has it: that compile's loan took
    /// them. Run by the pass a load starts, so the texts wait for no edit.
    fn pay_owed_texts(&self) {
        let mut fronts = self.fronts.lock();
        if fronts.owed.is_empty() || !self.revalidation().incremental {
            return;
        }
        let mut session = match fronts.graph.take() {
            Some(Front::Kept(session)) => *session,
            None => nvs_lsp::Session::lean(),
            Some(Front::Lent) => {
                fronts.graph = Some(Front::Lent);
                return;
            }
        };
        fronts.pay(&mut session);
        fronts.graph = Some(Front::Kept(Box::new(session)));
    }

    /// The front end and the backend, over one path, with this process's own
    /// table holding nothing for it: the whole of what step 3 costs.
    ///
    /// The outcome comes back beside the [`Trace`] of what the front end read,
    /// missed and probed, failure or not, because the caller's key is not
    /// complete until it has one and nothing short of this function can produce
    /// it. `content` is the entry file's digest, which [`failed_program`] folds
    /// in where there is no program digest to take.
    ///
    /// Everything the configuration gives comes from `basis`, which the caller cloned once. This
    /// reads no live value of it, so a reload while it runs cannot mix two configurations.
    ///
    /// The backend half may still come off disk — [`CompileBasis::cache`] is asked here
    /// and nowhere else — and that is why the counter below keeps counting a
    /// warm hit as a compile. `rule:packaging/an-artifact-is-a-relocatable-object-behind-a-self-describing-header` is explicit that a hit skips
    /// codegen and not the front end, so the front end really did run; what a
    /// hit saves is the Cranelift walk, which this counter never claimed to
    /// measure.
    ///
    /// A background compile records the `wanted` generation it started
    /// under and its own flight ([`Under`]), and returns [`Stopped`] at the
    /// first stop point a newer reload, or a newer change to its own program,
    /// outdated it: before the front end, after it, before and after the
    /// lowering, and before each function the code generator hands out. The
    /// front end keeps each file it checked in the path's session before the
    /// second stop point, so the next compile reuses it. Nothing else of a
    /// stopped compile is kept.
    ///
    /// Under `incremental`, the front end takes each kept text whose hash the
    /// round's look confirmed ([`Observed::confirmed`]), and reads and keeps
    /// every other file, so a body edit reads and hashes its own file alone.
    /// **What it spends:** one copy of each loaded file's text in the
    /// program's session, freed with the session.
    fn compile(
        &self,
        path: &str,
        written: &Path,
        observed: &Observed,
        under: Option<Under<'_>>,
        basis: &CompileBasis,
    ) -> Result<(Result<Arc<Compiled>, String>, Trace), Stopped> {
        let content = observed.content_hash;
        // Counted here rather than at the call site, and before the front end
        // rather than after it: a compile that *failed* is still a compile
        // this cache paid for, and the claim being counted is about how many
        // times the file was put through the front end at all.
        self.compiles.fetch_add(1, Ordering::Relaxed);
        // Resolved once, and the whole program is read below it: a link
        // switched while the front end runs cannot hand it one file from each
        // release. [`Self::moved`] resolves it again afterwards.
        let real = real_path(written);
        // Taken before the front end reads anything: a file whose stamp is
        // not older than this may have changed after it was read ([`vouching`]).
        let started = SystemTime::now();
        // Under `incremental`, the front end parses and checks only what moved.
        #[cfg(test)]
        stop_point::at(written, stop_point::Point::Check);
        if self.outdated(under) {
            return Err(Stopped);
        }
        // Typed against the extension set whose pins the key has. The manifest's check reads
        // the same set.
        let extensions = crate::extensions::manifests_of(basis.extensions.as_deref());
        // A program whose manifest's reads are all unchanged parses, checks and lowers nothing.
        // A miss keeps its cause for the `program loaded` record.
        let hit = crate::steps::timed(crate::steps::Step::Hit, || {
            self.whole_hit(written, &real, basis, &extensions)
        });
        let why = match hit {
            Ok(hit) => return Ok(hit),
            Err(why) => why.map(|why| why.to_string()),
        };
        let (session, others, lending) = match self.front_for(written, basis.count) {
            Some((mut session, others, lending)) => {
                // Each file the look read and found moved is kept with the hash it made.
                for (path, fresh) in &observed.known.fresh {
                    let stamp = nvs_diagnostics::Stamp::new(fresh.stamp.modified, fresh.stamp.len);
                    session.unmark_hashed(path, &fresh.text, stamp, *fresh.hash.as_bytes());
                }
                (Some(session), others, Some(lending))
            }
            None => (None, HashSet::new(), None),
        };
        #[cfg(test)]
        if lending.is_some() {
            stop_point::at(written, stop_point::Point::Lent);
        }
        let keeps = session.is_some();
        let mut looked = crate::Looked::with_session(session, others);
        if keeps {
            let mut confirmed = observed.confirmed.clone();
            confirmed.extend(
                (observed.known.fresh.iter())
                    .map(|(path, fresh)| (path.clone(), *fresh.hash.as_bytes())),
            );
            looked.confirmed = Some(Arc::new(confirmed));
            looked.walk_may_hold = observed.outside_held;
        }
        // A session's first check starts from each file's record in the store, and the
        // records of the files it checks are written after the swap.
        looked.store = basis.cache.clone();
        looked.defer_records = true;
        // Where no lowering is kept in memory, each file's lowered part comes from the store,
        // so the check decodes the expression facts only of the files the store has no part
        // for. A debugged, counted or checked build lowers the whole program, so it wants all.
        let settings = self.back_end_settings(basis);
        looked.lowers = settings.lowers();
        // Taken once, so the check and the back end see the same kept code also where a reload
        // clears the table between them.
        let kept_before = self
            .kept_for(written, basis.count)
            .filter(|_| settings.keep);
        looked.lowers_parts = settings.reuses_parts()
            && !kept_before
                .as_ref()
                .is_some_and(|kept| kept.holds_lowering());
        // A panic is caught here and in the backend below, where the trace of
        // what the front end read is still in hand. So a panic is recorded as
        // a failure of this content, and an edit to any file it read compiles
        // it again ([`stopped`]).
        let checked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            #[cfg(test)]
            panic_failpoint::hit(written);
            crate::front_end_looking(&real, extensions, basis.backtracking, &mut looked)
        }));
        let session = looked.session.take();
        let read = std::mem::take(&mut looked.program);
        let found = looked.parts.take();
        let checked_files = looked.checked;
        let rows = looked.rows;
        let records = looked.records.take();
        let Looks {
            answers,
            reads,
            listed,
            links,
            probes,
        } = looks(
            &looked,
            Some(&real),
            under.is_none().then_some(started),
            Some((&observed.confirmed, &observed.known)),
        );
        // A check that found parts may have left facts encoded in the session, and only the
        // session can decode them, so it is held until the lowering ends.
        let mut held = Held {
            lending,
            session,
            read,
        };
        if found.is_none() {
            held.give_back();
        }
        let checked = match checked {
            Ok(Ok(checked)) => Ok(checked),
            Ok(Err(_)) => Err(format!(
                "`{path}` could not be compiled; see the errors above"
            )),
            Err(panic) => Err(stopped(path, &*panic)),
        };
        let checked = match checked {
            Ok(checked) => checked,
            Err(message) => {
                let program = failed_program(content, &reads);
                return Ok((
                    Err(message),
                    Trace {
                        program,
                        probes,
                        answers,
                        files: reads,
                        listed,
                        links,
                        real: Some(real),
                    },
                ));
            }
        };
        #[cfg(test)]
        stop_point::at(written, stop_point::Point::Lower);
        if self.outdated(under) {
            return Err(Stopped);
        }
        // Held across the lowering and the key alike: the digest of
        // `rule:packaging/an-artifact-is-one-immutable-content-addressed-file` is over
        // every file the `require`/`autoload` graph reached, which is the same
        // list that was lowered and not the entry file alone.
        let source = crate::cache::program_source(&checked.program_files(), &checked.grants);
        let program = source.digest;
        let mut checked = checked;
        let backend = || {
            // Every file's facts, decoded into the held session before a lowering reads a
            // file whose facts the check left encoded.
            let mut complete = |checked: &mut crate::Checked| {
                let decoded = held
                    .session
                    .as_mut()
                    .is_none_or(|session| crate::complete_session_facts(checked, session));
                if decoded {
                    return Ok(());
                }
                crate::report_internal(format!("`{path}`: a stored check record did not decode"));
                Err(format!(
                    "`{path}` could not be compiled; see the errors above"
                ))
            };
            let stop = || self.outdated(under);
            let served = || served_of(program, &answers, &reads, &listed, &links);
            // The program's manifest, written after the swap, so the next start of it
            // unchanged reads this compile's work ([`Self::whole_hit`]).
            let reads_whole = self.manifests.get().filter(|_| self.reads_whole());
            let input = crate::back_end::Input {
                source,
                rows,
                found,
                records,
                cache: basis.cache.as_ref(),
                kept: kept_before.as_deref(),
                env: Some(basis.env),
            };
            let emit = crate::back_end::Emit {
                complete: &mut complete,
                id_env: basis.env,
                manifest: reads_whole.map(|config| crate::back_end::Manifest {
                    entry: written,
                    looked: &looked,
                    config,
                    served: Some(&served),
                }),
            };
            let output = match crate::back_end::compile(&mut checked, settings, input, &stop, emit)
            {
                Ok(output) => output,
                Err(crate::back_end::Error::Message(message)) => return Err(message),
                Err(crate::back_end::Error::Codegen(error)) => {
                    // A compile the code generator stopped is not a failure.
                    if !self.outdated(under) {
                        crate::report_internal(format!("`{path}`: {error}"));
                    }
                    return Err(format!(
                        "`{path}` could not be compiled; see the errors above"
                    ));
                }
            };
            let crate::back_end::Output {
                unit,
                lowered,
                count,
                id,
                work,
                kept,
                mut owed,
                ..
            } = output;
            let later = owed.manifest.take();
            let tables = crate::steps::start(crate::steps::Step::Unit);
            // Under `incremental` the unit's code is held for the next compile of this path;
            // without it, whatever was held is freed.
            self.keep(written, kept, basis.count);
            let debug = self.debug.as_ref().and_then(|debugger| {
                let unit = debug_unit(&unit, &lowered, &checked.map, crate::dap::file_key)?;
                debugger.load(&unit);
                Some((debugger.clone(), unit))
            });
            let coverage = self.counts.then(|| {
                let probes = crate::coverage::Probes::of(&lowered);
                crate::coverage::Sites::of(probes, &checked.map).table()
            });
            let compiled = Arc::new(Compiled {
                extensions: crate::extensions::kept_for(
                    basis.extensions.clone(),
                    unit.extension_classes(),
                ),
                unit: Arc::new(unit),
                routes: Arc::new(nvs_types::crossing::runtime_routes(&checked.exprs)),
                id,
                debug,
                coverage,
                query_sites: query_sites(&lowered, &checked.map),
                copy_sites: copy_sites(&lowered, &checked.map),
                work,
                checked: checked_files,
                lowered: count,
                pending: Mutex::new(owed.pending),
                records: Mutex::new(owed.records),
                manifest: Mutex::new(None),
                // The code the compile started from is freed after the swap.
                replaced: Mutex::new(kept_before),
                whole: reads_whole.map(|_| Whole::Miss(why.clone())),
                files: Mutex::default(),
                used: AtomicBool::new(false),
                reported: AtomicBool::new(false),
            });
            drop(tables);
            // An owed manifest keeps the lowered program's load view until its encode after the
            // swap: its stubs keep every span, query site and copy site the manifest reads, and
            // no instruction, so the unit serves with no file's lowered IR held.
            let view = later.map(|later| {
                let _manifest = crate::steps::start(crate::steps::Step::Manifest);
                let view = crate::steps::timed(crate::steps::Step::LoadView, || {
                    lowered.load_view(|_| None)
                });
                (later, view)
            });
            // Freed here and not at the return, so the step times name what freeing costs.
            {
                let _free = crate::steps::start(crate::steps::Step::Free);
                drop(lowered);
            }
            Ok((compiled, view))
        };
        let backend = || match under {
            Some(started) => nvs_codegen::stopping(self.stop_test(started), backend),
            None => backend(),
        };
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(backend))
            .unwrap_or_else(|panic| Err(stopped(path, &*panic)));
        // Freed here and not at the return, so the step times name what freeing costs. An
        // owed manifest takes the checked program with it, and the server frees both after
        // its write.
        let outcome = {
            let _free = crate::steps::start(crate::steps::Step::Free);
            held.give_back();
            drop(looked);
            outcome.map(|(compiled, owed)| {
                match owed {
                    Some((later, lowered)) => {
                        *compiled.manifest.lock() = Some(OwedManifest {
                            cache: basis.cache.clone(),
                            later,
                            checked,
                            lowered,
                        });
                    }
                    None => drop(checked),
                }
                compiled
            })
        };
        if self.outdated(under) {
            return Err(Stopped);
        }
        Ok((
            outcome,
            Trace {
                program,
                probes,
                answers,
                files: reads,
                listed,
                links,
                real: Some(real),
            },
        ))
    }
}

/// A compile of `path` that panicked, as the failure its content is answered
/// with until the content or a file it read changes.
///
/// A panic is a bug in Novis whatever text reached it, so the line on stderr
/// asks the reader to report it. It is printed once per content, because the
/// failure is recorded under the content's key like any other and is not
/// compiled again (`rule:config/a-broken-edit-fails-the-requests-that-resolve-it`).
///
/// **What it costs:** one `catch_unwind` around each half of a compile, and the
/// one message the compile table keeps for a failed content.
fn stopped(path: &str, panic: &(dyn std::any::Any + Send)) -> String {
    let text = panic
        .downcast_ref::<&'static str>()
        .copied()
        .or_else(|| panic.downcast_ref::<String>().map(String::as_str))
        .unwrap_or("no message");
    crate::report_internal(format!(
        "The compiler stopped on an internal error in `{path}`. The error is: {text}. \
         This is a bug in Novis. Please report it."
    ));
    format!("`{path}` could not be compiled. The compiler stopped on an internal error.")
}

/// A manifest a compile owes, with the checked program and the lowered program's load view it
/// is encoded from ([`crate::whole::Later`]).
///
/// **Memory:** the compile's checked program and the load view, a stub per function with no
/// instruction, kept from the swap until the write after it. The lowered program itself is
/// freed in the compile, so no file's lowered IR outlives it. One per compile in flight, and
/// never per request: a unit replaced before its write frees it with the unit.
struct OwedManifest {
    /// The compile's own cache, whose environment is the one the manifest was made under.
    cache: Option<crate::cache::Cache>,
    later: crate::whole::Later,
    checked: crate::Checked,
    lowered: nvs_ir::Program,
}

impl std::fmt::Debug for OwedManifest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("OwedManifest")
    }
}

/// What a server's manifest keeps of a cold compile's [`Trace`]: `program`, its whole-program
/// digest, `links`, and `answers`, `reads` and `listed` without their stamps. `None` where a path is not
/// UTF-8, so the compile writes no manifest.
fn served_of(
    program: Digest,
    answers: &[(PathBuf, bool)],
    reads: &[Read],
    listed: &[Listed],
    links: &[nvs_diagnostics::Link],
) -> Option<crate::whole::Served> {
    let text = |path: &Path| path.to_str().map(str::to_owned);
    Some(crate::whole::Served {
        program: *program.as_bytes(),
        answers: answers
            .iter()
            .map(|(path, found)| Some((text(path)?, *found)))
            .collect::<Option<_>>()?,
        files: reads
            .iter()
            .map(|read| {
                Some((
                    text(&read.path)?,
                    read.digest.map(|digest| *digest.as_bytes()),
                ))
            })
            .collect::<Option<_>>()?,
        listed: listed
            .iter()
            .map(|listed| Some((text(&listed.dir)?, listed.names.clone())))
            .collect::<Option<_>>()?,
        links: links
            .iter()
            .map(|link| Some((text(&link.written)?, text(&link.found)?)))
            .collect::<Option<_>>()?,
    })
}

/// What one front-end run looked at, in the shape a [`Trace`] keeps it.
struct Looks {
    answers: Vec<(PathBuf, bool)>,
    reads: Vec<Read>,
    listed: Vec<Listed>,
    links: Vec<nvs_diagnostics::Link>,
    probes: ProbeHash,
}

/// `looked` as a [`Trace`]'s parts. A file read at `skip` is left out, and a
/// stamp is kept only where it can vouch for a read that began at `started`.
///
/// With no `started`, no file and no listed directory is `stat`ed, and none
/// keeps a stamp: a background compile takes its stamps in the compare after
/// it ([`Compiler::moved`]), so its round `stat`s each of them once. Its probe
/// answers and doc tags' digests come from what its round's look confirmed
/// (`seen`), and only a path that look did not confirm is `stat`ed here. A
/// doc file's [`Read::used`] is the stamp the look confirmed its digest at, so
/// the compare reads again a file that moved since.
fn looks(
    looked: &crate::Looked,
    skip: Option<&Path>,
    started: Option<SystemTime>,
    seen: Option<(&nvs_lsp::graph::Confirmed, &Known)>,
) -> Looks {
    let _stat = crate::steps::round(crate::steps::Round::Stat);
    let seen = seen.filter(|_| started.is_none());
    let answers = looked
        .probed
        .iter()
        .map(|probed| {
            let found = seen
                .and_then(|(_, known)| known.answers.get(probed).copied())
                .unwrap_or_else(|| nvs_diagnostics::work::stat(probed).is_ok());
            (probed.clone(), found)
        })
        .collect();
    let reads = looked
        .read
        .iter()
        .filter(|(read, _, _)| Some(read.as_path()) != skip)
        .map(|(read, digest, used)| Read {
            path: read.clone(),
            // A kept text was read in an earlier round, so only its own stamp vouches for it.
            stamp: started
                .and_then(|started| vouching(stamp_of(read), started))
                .filter(|now| used.is_none_or(|used| Stamp::from(used) == *now)),
            digest: Some(*digest),
            used: used.map(Stamp::from),
        })
        .chain(looked.missed.iter().map(|missed| Read {
            path: missed.clone(),
            stamp: None,
            digest: None,
            used: None,
        }))
        // Each path a doc comment tag looked for: its text where a file is there, since a `@see`
        // anchor's heading is in it, and a miss where nothing is. A folder there is left out.
        .chain(looked.docs.iter().filter_map(|doc| {
            if let Some((confirmed, known)) = seen {
                if let (Some(digest), Some(stamp)) = (confirmed.get(doc), known.stamps.get(doc)) {
                    return Some(Read {
                        path: doc.clone(),
                        stamp: None,
                        digest: Some(Digest::from_bytes(*digest)),
                        used: Some(*stamp),
                    });
                }
                if known.missing.contains(doc) {
                    return Some(Read {
                        path: doc.clone(),
                        stamp: None,
                        digest: None,
                        used: None,
                    });
                }
            }
            let digest = match nvs_diagnostics::work::stat(doc) {
                Err(_) => None,
                Ok(meta) if meta.is_file() => Some(content_hash(&std::fs::read(doc).ok()?)),
                Ok(_) => return None,
            };
            Some(Read {
                path: doc.clone(),
                stamp: started.and_then(|started| vouching(stamp_of(doc), started)),
                digest,
                used: None,
            })
        }))
        .collect();
    let listed: Vec<Listed> = looked
        .listed
        .iter()
        .map(|listing| Listed {
            stamp: started.and_then(|started| vouching(stamp_of(&listing.dir), started)),
            dir: listing.dir.clone(),
            names: listing.names.clone(),
        })
        .collect();
    let probes = discovery_hash(
        &looked.probed,
        &listed
            .iter()
            .map(|listed| (listed.dir.clone(), listed.names.clone()))
            .collect::<Vec<_>>(),
    );
    Looks {
        answers,
        reads,
        listed,
        links: looked.links().cloned().collect(),
        probes,
    }
}

/// The shortest time between two passes of [`watch`]'s thread. A written
/// `revalidate_freq` of zero checks this often, and does not spin a core.
const FLOOR: Duration = Duration::from_millis(10);

/// What wakes [`watch`]'s thread before its interval is over, and the thread
/// itself.
#[derive(Debug, Default)]
struct Wake {
    /// The [`Watch`] was dropped, and the thread ends.
    stopped: bool,
    /// [`Compiler::wake_watch`] asked for a pass, after a reload for one. The
    /// thread runs it now and then waits the interval the policy names.
    retimed: bool,
    /// The file watcher saw an event that counts, and the thread runs a pass
    /// now ([`watch_with_events`]).
    evented: bool,
    /// The compiler of a [`watch`] with no `also`, whose thread has not
    /// started: [`Compiler::first_pointer`] starts it, and takes this.
    waiting: Option<Weak<Compiler>>,
    /// The running thread. Written under this lock by whoever starts it, and
    /// taken under it by [`Watch`]'s drop, so a start and a stop never race.
    thread: Option<std::thread::JoinHandle<()>>,
    /// The thread is in a pass, from its wake to the end of the pass's last
    /// step. [`Watch::between_passes`] waits until this is clear.
    passing: bool,
}

/// [`Wake`] and the condition variable its thread waits on.
type Signal = (Mutex<Wake>, Condvar);

/// The thread [`watch`] starts. Dropping this stops the thread and waits for
/// it, so no check outlives the run that started it.
#[derive(Debug)]
pub(crate) struct Watch {
    stop: Arc<Signal>,
}

impl Watch {
    /// Runs `read` while the thread is between two passes, and keeps the next
    /// pass from starting until `read` returns. A pass allocates while it
    /// checks the disk, so a reading of the live heap taken during one counts
    /// bytes the pass frees before it ends.
    pub(crate) fn between_passes<R>(&self, read: impl FnOnce() -> R) -> R {
        let (state, wakes) = &*self.stop;
        let mut between = state.lock();
        wakes.wait_while(&mut between, |wake| wake.passing);
        read()
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        let (state, wakes) = &*self.stop;
        let thread = {
            let mut wake = state.lock();
            wake.stopped = true;
            wake.waiting = None;
            wake.thread.take()
        };
        wakes.notify_all();
        if let Some(thread) = thread {
            let _ = thread.join();
        }
    }
}

/// A second check [`watch`]'s thread runs after each [`Compiler::revalidate`],
/// answering the same way: how long until a change it held back is quiet, or
/// `None`.
pub(crate) type Also = Box<dyn FnMut(&Compiler) -> Option<Duration> + Send>;

/// Starts the background check of
/// `rule:config/an-edit-reaches-the-next-request-without-a-restart`: one
/// thread that runs [`Compiler::revalidate`], and then `also` where there is
/// one, once per `revalidate_freq`, or sooner where a change either held back
/// becomes quiet before that. `nvs serve` passes its mount table's expansion
/// as `also`.
///
/// The thread holds the compiler weakly, so it stops by itself when the last
/// owner drops the compiler. A pass that panics beneath the front end is
/// caught, and the next pass runs as usual. A thread that cannot be started
/// is reported once, and then no edit reaches this process.
///
/// **Without `also`, the thread starts with the cache's first pointer.** A
/// pass then has nothing to check until a path has compiled, so `nvs run` on a
/// program that never runs `spawn script` starts no thread for it. `also` is
/// work of its own, so a watch with one starts its thread here.
///
/// **Each pass ends by giving back the freed memory whose wait is over**
/// (`nvs_runtime::budget::return_due_memory`), so memory any thread freed
/// after a compile's own collect leaves the process within one pass.
///
/// **The thread rests at the short idle**
/// (`rule:programs/memory-comes-back-to-its-baseline`). The first pass that
/// finds no compile for [`nvs_host::quiet::SHORT_IDLE`] on the idle clock hands
/// the thread's cached blocks back and returns the freed pages, once, and again
/// only after the next compile. The change graph a compile keeps stays until
/// the long idle, because the next reload reads it.
///
/// **The long idle frees the analysis state and the programs nobody used**
/// ([`Compiler::rest`]). The first pass that finds no compile for
/// [`nvs_host::quiet::LONG_IDLE`] frees the change graph and the kept code.
/// Each pass also unloads every program no request used for
/// [`Compiler::unload_unused`]'s time: the long idle on a development server,
/// and an hour elsewhere. Nothing of this is on a request's path, and the
/// passes this thread already makes are the only wakes it needs.
///
/// **What it spends:** one thread per process, asleep between passes, from
/// the first compiled path on where there is no `also`.
pub(crate) fn watch(compiler: &Arc<Compiler>, also: Option<Also>) -> Watch {
    let stop: Arc<Signal> = Arc::new((Mutex::new(Wake::default()), Condvar::new()));
    *compiler.watcher.lock() = Arc::downgrade(&stop);
    let weak = Arc::downgrade(compiler);
    let mut wake = stop.0.lock();
    let loaded = !shared(&compiler.paths).is_empty();
    if also.is_some() || loaded {
        // A program the boot compiled gets its first pass at once, as a program loaded later
        // does through `first_pointer`'s wake. Its watches and the pass's own state then exist
        // from the start. Waiting one interval made them appear about 2 s after the boot, in
        // the middle of whatever the server did then, and a reading of the live heap at rest
        // saw them or not by chance. Cost: one pass at the boot.
        wake.retimed = loaded;
        let next = compiler.revalidation().freq.max(FLOOR);
        start(&stop, &mut wake, weak, also, next);
    } else {
        wake.waiting = Some(weak);
    }
    drop(wake);
    Watch { stop }
}

/// [`watch`], with the system's file watcher in front of the timed pass: the
/// check of a development server
/// (`rule:config/an-edit-reaches-the-next-request-without-a-restart`). An
/// event that counts ([`crate::watcher`]) stops the compiles of the programs it
/// names, and wakes the thread, which runs a pass of those programs at once
/// ([`Compiler::narrowed`]). A rescan stops every compile and wakes a pass of
/// every program. The timed pass goes on at `revalidate_freq` as the fallback,
/// and looks at every program. A watcher that cannot start is one log line,
/// and the check is then [`watch`]'s alone.
///
/// A production server never calls this: its timed pass is its only one.
///
/// **What it spends:** [`watch`]'s thread, and [`crate::watcher::Events`]'s
/// watches and thread, for the compiler's life. One watch is one OS watch on a
/// directory, about a hundred bytes, and the watched set is the directories
/// the loaded programs read or list, never their files: `bun nv serve-mem
/// --copies 16`'s program of about 1,360 files is under twenty watches. The
/// set is replaced after each check, so neither edits nor stopped compiles
/// add a watch.
pub(crate) fn watch_with_events(compiler: &Arc<Compiler>, also: Option<Also>) -> Watch {
    // A development server unloads a program nobody used at the long idle. The first set wins.
    let _ = compiler.unload_after.set(nvs_host::quiet::LONG_IDLE);
    let watching = watch(compiler, also);
    let signal = Arc::downgrade(&watching.stop);
    let wanted = Arc::clone(&compiler.wanted);
    let evented = Arc::clone(&compiler.evented);
    let hinted = Arc::clone(&compiler.hinted);
    let units = Arc::clone(&compiler.units);
    let hit: crate::watcher::Hit = Box::new(move |woke| {
        if woke.config {
            crate::reload::nudge();
        }
        if !woke.programs {
            return;
        }
        *evented.lock() = Some(SystemTime::now());
        // Only the named programs' compiles stop. An event that names every
        // program stops every compile, as a rescan must.
        if woke.named.is_empty() {
            wanted.fetch_add(1, Ordering::Relaxed);
        } else {
            for entry in &woke.named {
                stop_compiles(&units, entry, None);
            }
        }
        {
            let mut hinted = hinted.lock();
            hinted.evented = true;
            hinted.every |= woke.named.is_empty();
            hinted.named.extend(woke.named);
            hinted.paths.extend(woke.paths);
        }
        if let Some(signal) = signal.upgrade() {
            let (state, wakes) = &*signal;
            state.lock().evented = true;
            wakes.notify_all();
        }
    });
    if let Some(events) = crate::watcher::Events::start(hit, compiler.revalidation().freq)
        && compiler.events.set(events).is_ok()
    {
        compiler.rewatch();
    }
    watching
}

/// Spawns [`watch`]'s thread over `signal`, waiting `next` before its first
/// pass, and puts its handle in `wake`, which is `signal`'s state held locked.
fn start(
    signal: &Arc<Signal>,
    wake: &mut Wake,
    weak: Weak<Compiler>,
    mut also: Option<Also>,
    mut next: Duration,
) {
    if wake.stopped {
        return;
    }
    let stopping = Arc::clone(signal);
    // Made before the spawn, so a skip of the idle clock after this call counts.
    let mut quiet = CompileQuiet::new();
    let spawned = std::thread::Builder::new()
        .name("nvs-revalidate".to_owned())
        .stack_size(nvs_syntax::TREE_STACK)
        .spawn(move || {
            let (state, wakes) = &*stopping;
            loop {
                let mut guard = state.lock();
                wakes.wait_while_for(
                    &mut guard,
                    |wake| !wake.stopped && !wake.retimed && !wake.evented,
                    next,
                );
                if guard.stopped {
                    return;
                }
                guard.retimed = false;
                guard.evented = false;
                let Some(compiler) = weak.upgrade() else {
                    return;
                };
                guard.passing = true;
                drop(guard);
                let pass = Pass::start();
                // A program loaded since the last pass is watched before the look below.
                if compiler.loaded_unwatched.swap(false, Ordering::AcqRel) {
                    drop(std::panic::catch_unwind(std::panic::AssertUnwindSafe(
                        || compiler.rewatch(),
                    )));
                }
                drop(std::panic::catch_unwind(std::panic::AssertUnwindSafe(
                    || compiler.pay_owed_texts(),
                )));
                let held = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    compiler.revalidate()
                }));
                let also_held = also.as_mut().and_then(|also| {
                    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| also(&compiler)))
                        .ok()
                        .flatten()
                });
                // The idle steps, and the programs nobody used, before the
                // watch set is read again.
                let freed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    compiler.rest(&mut quiet)
                }))
                .unwrap_or(false);
                // A swap or an unload may have moved what the programs read.
                drop(std::panic::catch_unwind(std::panic::AssertUnwindSafe(
                    || compiler.rewatch(),
                )));
                if freed {
                    // After the watch set is read again, so the blocks that read frees do not
                    // stay cached, each one keeping a page the freed state emptied.
                    nvs_runtime::budget::return_freed_memory();
                    IDLE_PASSES.fetch_add(1, Ordering::SeqCst);
                } else {
                    // Other threads free memory after a compile's own collect, and
                    // nothing else gives it back while the server is quiet.
                    nvs_runtime::budget::return_due_memory();
                }
                // Read again each pass, so a reload's interval is the one this
                // thread waits next.
                let tick = compiler.revalidation().freq.max(FLOOR);
                drop(compiler);
                next = held
                    .ok()
                    .flatten()
                    .into_iter()
                    .chain(also_held)
                    .min()
                    .map_or(tick, |wait| wait.min(tick))
                    .max(FLOOR);
                drop(pass);
                state.lock().passing = false;
                wakes.notify_all();
            }
        });
    match spawned {
        Ok(thread) => wake.thread = Some(thread),
        Err(error) => {
            eprintln!("warning: source files will not be checked for changes: {error}");
        }
    }
}

/// [`watch`]'s thread's quiet clock: the compiles it last saw, since when on
/// the idle clock, and whether the thread rested since, at the short idle and at
/// the long one. Beside it, when each loaded program was last seen used
/// ([`Compiler::unload_unused`]).
///
/// **What it spends:** a few words, and one path and one instant per loaded
/// program, removed with the program.
#[derive(Debug)]
struct CompileQuiet {
    seen: Option<u64>,
    since: Option<std::time::Instant>,
    rested: bool,
    long_rested: bool,
    /// [`nvs_runtime::budget::idle_time_skipped`] as the last pass read it.
    skipped: u64,
    used: HashMap<PathBuf, std::time::Instant>,
}

/// What one pass of [`CompileQuiet`] found due.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Rest {
    /// The short idle passed: the thread handed its cached blocks back.
    short: bool,
    /// The long idle passed: the caller drops the whole analysis state.
    long: bool,
}

impl CompileQuiet {
    /// A quiet clock that counts skips of the idle clock from now.
    fn new() -> Self {
        Self {
            seen: None,
            since: None,
            rested: false,
            long_rested: false,
            skipped: nvs_runtime::budget::idle_time_skipped(),
            used: HashMap::new(),
        }
    }

    /// The idle clock now, and the time a change this pass finds counts from: the
    /// clock before every skip made since the last pass. A real clock is never
    /// skipped, so the two are the same outside a test. A test that moves the
    /// clock right after its work sees that work as done before the move.
    fn clock(&mut self) -> (std::time::Instant, std::time::Instant) {
        // Read before the clock, so the clock is at least as far as this skip.
        let skipped = nvs_runtime::budget::idle_time_skipped();
        let now = nvs_runtime::budget::idle_clock();
        let moved = Duration::from_millis(skipped.saturating_sub(self.skipped));
        self.skipped = skipped;
        (now, now.checked_sub(moved).unwrap_or(now))
    }

    /// Called after each pass with the compiler's count of compiles, the idle
    /// clock `now`, and `found`, the time a new compile counts from
    /// ([`Self::clock`]). Rests the thread once no compile ran for the short
    /// idle, and says the long idle is due once none ran for the long one.
    /// Each is due once, and again only after the next compile.
    ///
    /// Either idle frees the lists this thread's front end and record writers
    /// keep for their next file (`nvs_lsp::free_thread_spares`). A request's own
    /// thread or this one makes a compile's store writes, whichever comes first,
    /// and only this one lives on. Without the free, the heap at rest was about
    /// 32 KB higher from the first write this thread made. **Cost:** the next
    /// compile on this thread grows those lists again.
    fn pass(&mut self, compiles: u64, now: std::time::Instant, found: std::time::Instant) -> Rest {
        if self.seen != Some(compiles) {
            self.seen = Some(compiles);
            self.since = Some(found);
            self.rested = false;
            self.long_rested = false;
        }
        let since = *self.since.get_or_insert(found);
        let short = !self.rested && now >= since + nvs_host::quiet::SHORT_IDLE;
        let long = !self.long_rested && now >= since + nvs_host::quiet::LONG_IDLE;
        if short || long {
            nvs_lsp::free_thread_spares();
        }
        if short {
            nvs_runtime::budget::release_pooled_blocks();
            self.rested = true;
        }
        self.long_rested |= long;
        Rest { short, long }
    }
}

impl Compiler {
    /// One pass of [`watch`]'s quiet clock over this compiler: the short idle,
    /// the long idle, and the programs nobody used.
    ///
    /// **The long idle frees the whole analysis state** — the kept front-end
    /// graph and every path's kept code ([`Self::drop_analysis`]) — once no
    /// compile ran for [`nvs_host::quiet::LONG_IDLE`], and so do the process
    /// caches that grow with configured names (`nvs_runtime::long_idle`). After the
    /// unload it renews the file watcher (`crate::watcher::Events::renew`). Then
    /// the freed pages go back to the system. The next compile of each path reads what it needs
    /// from the store. **What it frees:** about what `nvs check` peaks at over
    /// the loaded programs, and one copy of each program's machine code.
    ///
    /// Returns whether it freed that state or a program. The caller then collects this thread's
    /// heap once the pass is over (`budget::return_freed_memory`): the cores drop their last
    /// reference to each unloaded unit before they collect, and this thread collects after them,
    /// so it also gets back the pages of the units it compiled. Measured on Windows with `bun nv
    /// serve-mem --copies 16`, a collect before the end of the pass left about 700 blocks of the
    /// watch set in this thread's cache, and some rests read 20 to 70 MB above the others.
    fn rest(&self, quiet: &mut CompileQuiet) -> bool {
        let (now, found) = quiet.clock();
        let rest = quiet.pass(self.compiles.load(Ordering::Relaxed), now, found);
        if rest.long {
            self.drop_analysis();
            nvs_runtime::long_idle::free_caches();
        }
        let unloaded = self.unload_unused(&mut quiet.used, now, found);
        if rest.long {
            // After the unload, so each table has room for the paths still loaded alone.
            self.shrink_tables(&mut quiet.used);
            // After the unload too. A core's mount refresh keeps the folder of each path whose
            // unit stands (`serve::mounts`), so a forget before the unload was undone by a
            // refresh that ran in between, and the rest kept one folder or none by chance.
            if let Some(process) = crate::reload::installed() {
                process.forget_folders();
            }
            if let Some(events) = self.events.get() {
                // The watches follow the unload first, so the renewal reads the directories
                // the loaded programs still need. Without it, the renewal read the directories
                // of the programs just unloaded and kept the watcher's room for them.
                self.rewatch();
                events.renew(self.revalidation().freq);
            }
        }
        let freed = rest.long || unloaded > 0;
        if freed {
            // A request's core compiled what was freed, so its pages are on that core's heap.
            nvs_host::quiet::collect_everywhere();
        }
        freed
    }
}

/// What one pass of `nvs test --watch` compiled, as the trace [`Rerun`]
/// checks: every file the front end read or missed, every path its `autoload`
/// resolution probed, every directory a discovery scan listed, and the folders
/// a folder of programs is read from.
#[derive(Debug)]
pub(crate) struct Watched {
    written: PathBuf,
    trace: Trace,
}

impl Watched {
    /// What a compile of `written` that began at `started` looked at, and
    /// `dirs` listed. An entry that exists only in memory is `synthesized`, and
    /// is left out: no edit can reach it.
    pub(crate) fn new(
        written: &Path,
        looked: &crate::Looked,
        started: SystemTime,
        synthesized: bool,
        dirs: &[PathBuf],
    ) -> Self {
        let Looks {
            answers,
            reads,
            mut listed,
            links,
            probes,
        } = looks(looked, synthesized.then_some(written), Some(started), None);
        listed.extend(dirs.iter().map(|dir| Listed {
            dir: dir.clone(),
            stamp: vouching(stamp_of(dir), started),
            names: nvs_hir::autoload::listed_names(dir),
        }));
        Self {
            written: written.to_path_buf(),
            trace: Trace {
                // Nothing is keyed by this trace, so its program digest is
                // never read.
                program: content_hash(&[]),
                probes,
                answers,
                files: reads,
                listed,
                links,
                // An entry made in memory is not on disk, so there is no path
                // to resolve, now or at a later check.
                real: (!synthesized).then(|| real_path(written)),
            },
        }
    }

    /// How long until the newest file this trace names has been quiet for
    /// `settle`, or `None` where it already has. It reads the stamps the check
    /// before it took in `sweep`, and takes its own only where that check
    /// stopped before it `stat`ed every path.
    fn unsettled(&self, sweep: Sweep, settle: Duration, now: SystemTime) -> Option<Duration> {
        let newest = if sweep.whole {
            sweep.newest
        } else {
            self.trace
                .files
                .iter()
                .map(|read| read.path.as_path())
                .chain(self.trace.listed.iter().map(|listed| listed.dir.as_path()))
                .filter_map(stamp_of)
                .map(|stamp| stamp.modified)
                .filter(|modified| *modified <= now)
                .max()
        };
        Sweep::wait(newest, settle, now)
    }
}

/// What [`Rerun`] found moved when it reported a change: the files the next
/// pass reads again, and the time taken before it looked.
///
/// A file whose stamp moved, or whose stamp the trace did not vouch for, is
/// in [`paths`](Self::paths), and every other file of the trace kept its
/// stamp. Under `validate = "hash"` a stamp vouches for nothing, so `paths`
/// is `None` and every file is read again. A write after [`at`](Self::at) is
/// not in `paths`. The next pass starts its trace at `at`, so such a file's
/// stamp is not vouched for, and the check after the pass reads it again.
///
/// **What it spends:** one path per moved file, until the next pass starts.
/// The look is one `stat` per file of the trace, on the check's thread, once
/// per reported change.
#[derive(Debug)]
pub(crate) struct Moved {
    pub(crate) at: SystemTime,
    pub(crate) paths: Option<Vec<PathBuf>>,
}

impl Moved {
    /// What moved since `trace` was taken, under `validate`.
    fn of(trace: &Trace, validate: Validate) -> Self {
        let at = SystemTime::now();
        let paths = (validate == Validate::Mtime).then(|| {
            trace
                .files
                .iter()
                .filter(|read| read.stamp.is_none() || stamp_of(&read.path) != read.stamp)
                .map(|read| read.path.clone())
                .collect()
        });
        Self { at, paths }
    }
}

/// `rule:testing/watch-reruns-on-an-edit`'s change signal: [`watch`]'s thread,
/// with an `also` that checks the last pass's [`Watched`] each time it runs.
///
/// The check is [`describes_the_disk`], the one a served program's trace gets,
/// under the same `[opcache]` policy. A change is held back until the files
/// have been quiet for `settle`, and is then reported once. The trace is
/// disarmed when it is reported. A pass arms it once its compile ends, so a
/// change made while the tests run is reported then: the check prints one
/// line and sets the flag [`arm`](Self::arm) returned, and the runner starts
/// no later test.
///
/// **What it spends:** [`watch`]'s one thread, one trace between passes, and
/// one flag the runner reads once per test.
pub(crate) struct Rerun {
    armed: Arc<Mutex<Option<Watched>>>,
    /// Set when the armed trace moved, and cleared by [`arm`](Self::arm).
    stop: Arc<std::sync::atomic::AtomicBool>,
    changed: crossbeam_channel::Receiver<Moved>,
    watch: Watch,
    _compiler: Arc<Compiler>,
}

impl Rerun {
    /// Starts the check under `config`'s `[opcache]` policy, with nothing
    /// armed.
    pub(crate) fn start(config: &Config) -> Self {
        let compiler = Compiler::new(config).into_shared();
        let armed: Arc<Mutex<Option<Watched>>> = Arc::new(Mutex::new(None));
        let (sender, changed) = crossbeam_channel::unbounded();
        let checked = Arc::clone(&armed);
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stopping = Arc::clone(&stop);
        let also: Also = Box::new(move |compiler: &Compiler| {
            let mut armed = checked.lock();
            let watched = armed.as_mut()?;
            let policy = compiler.revalidation();
            let now = SystemTime::now();
            let mut sweep = Sweep::default();
            if let Some(stamps) = describes_the_disk(
                &watched.written,
                &watched.trace,
                policy.validate,
                now,
                (None, None),
                &mut Seen::sweep(&mut sweep),
            ) {
                if let Some((files, dirs)) = stamps {
                    for (read, stamp) in watched.trace.files.iter_mut().zip(files) {
                        read.stamp = stamp;
                    }
                    for (listed, stamp) in watched.trace.listed.iter_mut().zip(dirs) {
                        listed.stamp = stamp;
                    }
                }
                return None;
            }
            if let Some(wait) = watched.unsettled(sweep, policy.settle, now) {
                return Some(wait);
            }
            let moved = Moved::of(&watched.trace, policy.validate);
            *armed = None;
            stopping.store(true, Ordering::Release);
            println!("\nA file changed, so the tests run again.");
            let _ = sender.send(moved);
            None
        });
        let watch = watch(&compiler, Some(also));
        Self {
            armed,
            stop,
            changed,
            watch,
            _compiler: compiler,
        }
    }

    /// Checks `watched` from now on, in place of what was armed before, and
    /// returns the flag the check sets when `watched` moves.
    pub(crate) fn arm(&self, watched: Watched) -> Arc<std::sync::atomic::AtomicBool> {
        let mut armed = self.armed.lock();
        self.stop.store(false, Ordering::Release);
        *armed = Some(watched);
        Arc::clone(&self.stop)
    }

    /// Blocks until the armed trace moves, and returns what moved. `None`
    /// where no check is running, so no change will ever be reported.
    pub(crate) fn wait(&self) -> Option<Moved> {
        self.changed.recv().ok()
    }

    /// Runs `read` between two passes of the check ([`Watch::between_passes`]).
    pub(crate) fn between_passes<R>(&self, read: impl FnOnce() -> R) -> R {
        self.watch.between_passes(read)
    }
}

/// What the table holds under one key, as a caller's answer — and `None` for a
/// compile still in flight, which is not an answer.
///
/// Saying so is what sends a step-1 hit on that content down to step 3 to wait
/// for the compile rather than reporting that the cache holds nothing.
fn reply(state: &CompileState) -> Option<Answer> {
    match state {
        CompileState::Compiling(_) => None,
        CompileState::Ready(compiled) => {
            // The unit's own count.
            #[cfg(debug_assertions)]
            nvs_diagnostics::shared::wrote(nvs_diagnostics::shared::Line::Unit, 2);
            Some(Ok(Arc::clone(compiled)))
        }
        CompileState::Failed(failure) => Some(Err(failure.message.clone())),
    }
}

/// The digest a failed compile is published under, in place of the program
/// digest only a compile that reached the backend has: the entry file's digest,
/// then each path the failed run read or missed and what it found there.
///
/// Two failures of one entry content that read different files are two keys,
/// so the one a later resolve spells is the one its trace names.
fn failed_program(content: Digest, files: &[Read]) -> Digest {
    let mut bytes = content.as_bytes().to_vec();
    for read in files {
        let path = read.path.to_string_lossy();
        bytes.extend_from_slice(&u64::try_from(path.len()).unwrap_or(u64::MAX).to_le_bytes());
        bytes.extend_from_slice(path.as_bytes());
        match read.digest {
            Some(digest) => {
                bytes.push(1);
                bytes.extend_from_slice(digest.as_bytes());
            }
            None => bytes.push(0),
        }
    }
    content_hash(&bytes)
}

/// The `mtime`/size pair of the file at `path`, or `None` where the file system
/// answers with neither.
fn stamp_of(path: &Path) -> Option<Stamp> {
    // The watcher's own looks at the disk are recorded like the compile's, when
    // `NVS_FOOTPRINT_LOG` names a log.
    nvs_footprint::exists(path);
    let meta = nvs_diagnostics::work::stat(path).ok()?;
    Some(Stamp {
        modified: meta.modified().ok()?,
        len: meta.len(),
    })
}

/// `written` through every symlink and junction: the real path a compile reads
/// the program through, so that every file it names comes from one release
/// however a `current` link moves (`rule:config/an-edit-reaches-the-next-request-without-a-restart`
/// § *An atomic deploy is atomic*). A path that does not resolve is its own
/// answer, and the front end then reports the file missing.
///
/// `nvs_config::trust::canonical`, so that a Windows path keeps the spelling
/// every other path in the program has and not the verbatim `\\?\` one.
///
/// So a compile resolves its entry twice: once here, and once when the
/// `require` walk keys it under `std::fs::canonicalize`'s verbatim form.
/// Turning one form into the other without the syscall would be a second
/// canonicalizer beside the walk's, which `Unowned::trust`'s doc warns lets a
/// symlinked cycle through. It costs one syscall per compile, not per file.
fn real_path(written: &Path) -> PathBuf {
    nvs_config::trust::canonical(written).unwrap_or_else(|_| written.to_path_buf())
}

/// `stamp`, if it can vouch for a read that began at `started`.
///
/// A file modified at or after that moment may have changed after it was read,
/// with a stamp that then matches forever under `mtime`. So such a stamp is not
/// kept, and the next check re-reads the file instead. A stamp older than the
/// read is safe to trust.
fn vouching(stamp: Option<Stamp>, started: SystemTime) -> Option<Stamp> {
    stamp.filter(|stamp| stamp.modified < started)
}

/// Whether the file behind `read` still holds what the compile read — and if it
/// does, the stamp to keep for it. `None` means it moved.
///
/// Under `mtime` a stamp that matches the recorded one answers without a read.
/// Otherwise the file is read and hashed, which is what makes the digest, and
/// never the stamp, the thing that decides. A path that was absent moves the
/// moment anything is there.
fn unmoved(
    read: &Read,
    validate: Validate,
    checked: SystemTime,
    seen: &mut Seen<'_>,
) -> Option<Option<Stamp>> {
    let Some(digest) = read.digest else {
        nvs_footprint::exists(&read.path);
        return nvs_diagnostics::work::stat(&read.path)
            .is_err()
            .then_some(None);
    };
    let stamp = stamp_of(&read.path);
    seen.sweep.saw(stamp, checked);
    if validate == Validate::Mtime && stamp.is_some() && stamp == read.stamp {
        return Some(stamp);
    }
    // A file an earlier trace of this look read and found moved is not read again.
    if let Some(hash) = seen.fresh_hash(&read.path) {
        return (hash == digest).then(|| vouching(stamp, checked));
    }
    nvs_footprint::file(&read.path);
    let (hash, bytes) = read_and_hash_bytes(&read.path)?;
    if hash == digest {
        return Some(vouching(stamp, checked));
    }
    // The stamp was taken before the read, so the text is never older than it.
    seen.fresh(&read.path, stamp, bytes, hash);
    None
}

/// The digest of the bytes of the file at `path`, read whole: one counted
/// [`Kind::Read`](nvs_diagnostics::work::Kind::Read) and one counted
/// [`Kind::Hashed`](nvs_diagnostics::work::Kind::Hashed). `None` where it does not read.
fn read_and_hash(path: &Path) -> Option<Digest> {
    read_and_hash_bytes(path).map(|(hash, _)| hash)
}

/// [`read_and_hash`], with the bytes it read.
fn read_and_hash_bytes(path: &Path) -> Option<(Digest, Vec<u8>)> {
    use nvs_diagnostics::work::{Kind, count};
    count(Kind::Read);
    let source = std::fs::read(path).ok()?;
    count(Kind::Hashed);
    Some((content_hash(&source), source))
}

/// [`unmoved`] for a directory a discovery scan listed: under `mtime` a stamp
/// that matches answers without a listing, and otherwise the directory is
/// listed again through the scan's own filter. Only the names decide.
fn unlisted(
    listed: &Listed,
    validate: Validate,
    checked: SystemTime,
    seen: &mut Seen<'_>,
) -> Option<Option<Stamp>> {
    let stamp = stamp_of(&listed.dir);
    seen.sweep.saw(stamp, checked);
    if validate == Validate::Mtime && stamp.is_some() && stamp == listed.stamp {
        return Some(stamp);
    }
    (nvs_hir::autoload::listed_names(&listed.dir) == listed.names).then(|| vouching(stamp, checked))
}

/// Whether every path `trace` names still answers the way the compile saw it:
/// `None` where the entry path `written` resolves to another real path, or a
/// probe, a file or a listed directory moved, and otherwise the stamps to write
/// back — `None` inside where none of them was refreshed.
///
/// Every file and listed directory is `stat`ed once, even after one moved, and
/// `sweep` gets the newest stamp among them. So the settle wait after this
/// pass reads `sweep` and makes no `stat` of its own. A file after the first
/// that moved is only `stat`ed, never read. An entry path that resolves to
/// another real path stats nothing and leaves `sweep` partial.
///
/// With `only`, the paths a watcher event named, a file or listed directory
/// outside it keeps the stamp it has and is not `stat`ed, and `sweep` reads
/// that stamp. A file with a digest and no stamp is still checked, since its
/// last check could not vouch for it. The probes are always checked.
///
/// With a `basis` beside `only`, `trace` is another trace than the one the pass
/// narrows, and `basis` is that one's files and listings. A file or listed
/// directory outside `only` that the basis would keep holds what the basis
/// says, so it is compared with the basis by digest or names, and takes the
/// basis's stamp. Every other path of `trace` is checked whole.
///
/// A file or probe an earlier trace of the same look already found as `trace`
/// has it ([`Seen::found`]) takes that finding and is not `stat`ed again. So a
/// whole look that checks several traces of one content looks at each shared
/// path once.
///
/// Each file this pass found as the trace has it goes into `seen`'s
/// `confirmed` with the trace's digest: one it left out, one whose stamp did
/// not move, and one whose text it read and hashed again. A compile then takes
/// the kept text of each one, and the compare after it ([`Compiler::moved`])
/// still checks every file against the stamp of the text the compile used.
fn describes_the_disk(
    written: &Path,
    trace: &Trace,
    validate: Validate,
    checked: SystemTime,
    (only, basis): (Option<&HashSet<PathBuf>>, Option<&Basis<'_>>),
    seen: &mut Seen<'_>,
) -> Option<Option<(Stamps, Stamps)>> {
    if let Some(real) = &trace.real
        && real_path(written) != *real
    {
        seen.sweep.whole = false;
        return None;
    }
    // A switched link gives another program, which the kept walk does not describe.
    if !trace.links.iter().all(nvs_diagnostics::Link::holds) {
        seen.sweep.whole = false;
        if let Some(held) = seen.held.as_deref_mut() {
            *held = false;
        }
        return None;
    }
    let kept = |path: &Path, stamp: Option<Stamp>, vouched: bool| {
        only.is_some_and(|named| !named.contains(path)) && (stamp.is_some() || vouched)
    };
    // What the narrowed trace keeps at a path: only that trace's own paths keep
    // their stamps without a basis.
    let based_read = |path: &Path| {
        basis
            .and_then(|basis| basis.files.get(path).copied())
            .filter(|was| kept(&was.path, was.stamp, was.digest.is_none()))
    };
    let based_dir = |dir: &Path| {
        basis
            .and_then(|basis| basis.listed.get(dir).copied())
            .filter(|was| kept(&was.dir, was.stamp, false))
    };
    let own = basis.is_none();
    let mut moved = trace.answers.iter().any(|(probed, existed)| {
        !seen.probed(probed, *existed) && nvs_diagnostics::work::stat(probed).is_ok() != *existed
    });
    if !moved {
        seen.answered(&trace.answers);
    }
    // Whether a probe, a missed path or a listed directory moved: what a
    // splice of the kept walk cannot see.
    let mut outside = moved;
    let mut files = Stamps::with_capacity(if moved { 0 } else { trace.files.len() });
    for read in &trace.files {
        if let Some(was) = based_read(&read.path) {
            seen.sweep.saw(was.stamp, checked);
            if was.digest == read.digest {
                seen.confirm(read, was.stamp);
                if !moved {
                    files.push(was.stamp);
                }
            } else {
                outside |= read.digest.is_none() || was.digest.is_none();
                moved = true;
            }
        // A path the compile found nothing at has no stamp to keep: no event
        // named it, so nothing is there yet.
        } else if own && kept(&read.path, read.stamp, read.digest.is_none()) {
            seen.sweep.saw(read.stamp, checked);
            seen.confirm(read, read.stamp);
            if !moved {
                files.push(read.stamp);
            }
        // A path an earlier trace of this look found as this one has it.
        } else if let Some(stamp) = seen.found(read) {
            seen.sweep.saw(stamp, checked);
            if !moved {
                files.push(stamp);
            }
        } else if moved {
            let stamp = stamp_of(&read.path);
            seen.sweep.saw(stamp, checked);
            if stamp.is_some() && stamp == read.stamp {
                seen.confirm(read, stamp);
                if validate == Validate::Hash && read.digest.is_some() {
                    seen.unread(read);
                }
            }
            outside |= read.digest.is_none() && stamp.is_some();
        } else if let Some(stamp) = unmoved(read, validate, checked, seen) {
            seen.confirm(read, stamp);
            files.push(stamp);
        } else {
            outside |= read.digest.is_none();
            moved = true;
        }
    }
    let mut dirs = Stamps::with_capacity(if moved { 0 } else { trace.listed.len() });
    for listed in &trace.listed {
        if let Some(was) = based_dir(&listed.dir) {
            seen.sweep.saw(was.stamp, checked);
            if was.names == listed.names {
                if !moved {
                    dirs.push(was.stamp);
                }
            } else {
                outside = true;
                moved = true;
            }
        } else if own && kept(&listed.dir, listed.stamp, false) {
            seen.sweep.saw(listed.stamp, checked);
            if !moved {
                dirs.push(listed.stamp);
            }
        } else if moved {
            let stamp = stamp_of(&listed.dir);
            seen.sweep.saw(stamp, checked);
            outside |= stamp.is_none() || stamp != listed.stamp;
        } else if let Some(stamp) = unlisted(listed, validate, checked, seen) {
            dirs.push(stamp);
        } else {
            outside = true;
            moved = true;
        }
    }
    if let Some(held) = seen.held.as_deref_mut() {
        *held = !outside;
    }
    if moved {
        return None;
    }
    let changed = trace
        .files
        .iter()
        .map(|read| read.stamp)
        .zip(&files)
        .chain(trace.listed.iter().map(|listed| listed.stamp).zip(&dirs))
        .any(|(was, now)| was != *now);
    Some(changed.then_some((files, dirs)))
}

/// A read guard on one of [`Compiler`]'s two maps: the hit path, and the one
/// every resolve after the first takes.
fn shared<T>(lock: &RwLock<T>) -> RwLockReadGuard<'_, T> {
    #[cfg(debug_assertions)]
    nvs_diagnostics::shared::wrote(nvs_diagnostics::shared::Line::UnitsLock, 2);
    lock.read()
}

impl Compiler {
    /// A write guard on one of this cache's locks, held for one `insert` and
    /// never across a compile — the module doc's *A reader never waits behind
    /// a compile*.
    ///
    /// This is the one place a write guard is taken, and it moves
    /// [`Self::epoch`] while it holds the guard. A slot stamped before this
    /// write therefore no longer matches, and its reader looks again.
    fn exclusive<'a, T>(&self, lock: &'a RwLock<T>) -> RwLockWriteGuard<'a, T> {
        #[cfg(debug_assertions)]
        nvs_diagnostics::shared::wrote(nvs_diagnostics::shared::Line::UnitsLock, 2);
        let guard = lock.write();
        self.epoch.fetch_add(1, Ordering::AcqRel);
        guard
    }

    /// [`Self::epoch`] now. A reader loads it before it reads any map, and a
    /// slot it fills is current while this number has not moved.
    pub(crate) fn epoch(&self) -> u64 {
        self.epoch.load(Ordering::Acquire)
    }

    /// The bell rung each time a path's pointer moves to another unit, and
    /// each time a new environment empties the cache. A waiter reads
    /// [`nvs_stdlib::queue::Bell::rings`] before it reads the pointers, so
    /// a swap between the two refuses its registration.
    pub(crate) fn swaps(&self) -> &nvs_stdlib::queue::Bell {
        &self.swapped
    }
}

/// Step 2: what the file behind `path` holds now.
///
/// The stamp is read first and the source only where it cannot answer, which is
/// the whole of the `mtime` policy — under `hash` the source is read every time
/// a check happens at all, which is what a file rewritten twice inside one
/// timestamp tick needs.
///
/// **The source is read once more than the compile alone would need**: this
/// read hashes it, and the front end opens it again through its own
/// `SourceMap`. One extra read of one file per compile, and per check that
/// observes a change, against a compile. Under `hash` the hash is what is
/// trusted, because the stamps are not (`rule:config/opcache-revalidation-is-system-class`),
/// and there is no `SourceMap` to hand here.
///
/// # Errors
///
/// The read's own error, for a path that is absent or unreadable. A `stat` that
/// fails is not an error by itself: it leaves the stamp unknown and the read
/// below reports whatever is really wrong.
fn observe(path: &Path, validate: Validate, known: Option<PathEntry>) -> std::io::Result<Observed> {
    let stamp = stamp_of(path);
    if validate == Validate::Mtime
        && let (Some(stamp), Some(known)) = (stamp, known)
        && known.stamp == Some(stamp)
    {
        return Ok(Observed {
            content_hash: known.unit.content,
            stamp: Some(stamp),
            files: nvs_diagnostics::work::FileWork::default(),
            swept: None,
            confirmed: nvs_lsp::graph::Confirmed::new(),
            outside_held: false,
            known: Known::default(),
        });
    }
    nvs_footprint::file(path);
    let source = std::fs::read(path)?;
    Ok(Observed {
        content_hash: content_hash(&source),
        stamp,
        files: nvs_diagnostics::work::FileWork::default(),
        swept: None,
        confirmed: nvs_lsp::graph::Confirmed::new(),
        outside_held: false,
        known: Known::default(),
    })
}

impl Resolver for Compiler {
    /// Compiles `path` if it has not been compiled already, and hands back a
    /// program over its unit.
    ///
    /// The front end **renders its own diagnostics** to this process's standard
    /// error, exactly as `nvs check` does, and the message returned here is the
    /// one-line summary the parent sees as its failure value. Those are two
    /// audiences rather than one: a person fixing the child wants the spans, and
    /// the parent program wants a string it can print. `rule:security/isolate-shares-nothing`'s
    /// failure-is-a-value rule is about the second and says nothing that
    /// forbids the first.
    fn resolve(&self, path: &str) -> Result<Prepared, String> {
        // A spawned isolate is not answering a request, so the route table
        // [`Self::prepared`] hands back is the half this seam has nothing to
        // do with — it still travels *into* the child, because the program
        // installs it on its own context.
        self.unit(path).map(|unit| Prepared {
            classes: unit.unit.runtime_error_class(),
            program: program_over(unit),
        })
    }
}

impl Compiled {
    /// A program over this unit, which keeps one reference to it.
    pub(crate) fn program(self: &Arc<Self>) -> Program {
        program_over(Arc::clone(self))
    }

    /// Builds this core's set of the unit's constant arrays, where it has none
    /// ([`nvs_codegen::Unit::take_on_this_core`]).
    pub(crate) fn take_on_this_core(&self) {
        self.unit.take_on_this_core();
    }

    /// The route table this unit declared.
    pub(crate) fn routes(&self) -> &Arc<nvs_runtime::routes::Routes> {
        &self.routes
    }

    /// Every extension class this unit calls a method of — `nvs_codegen::Unit::extension_classes`.
    pub(crate) fn extension_classes(&self) -> &[String] {
        self.unit.extension_classes()
    }
}

/// The [`Program`] over one compiled unit: arm the isolate's context with that
/// unit's own tables, take the argument, and call the script frame.
///
/// The `Arc` is what keeps the code mapped for as long as the program can run
/// — a `Unit` owns its pages (`nvs_codegen::Unit`) — and it is a clone of the
/// cache's, so a second isolate over the same path, on this core or on
/// another, shares them rather than compiling again.
fn program_over(compiled: Arc<Compiled>) -> Program {
    // Read before it is written, so a unit in use is written once per pass of the compile check.
    if !compiled.used.load(Ordering::Relaxed) {
        #[cfg(debug_assertions)]
        nvs_diagnostics::shared::wrote(nvs_diagnostics::shared::Line::Unit, 1);
        compiled.used.store(true, Ordering::Relaxed);
    }
    Box::new(move |ctx: &mut Ctx, args: Value| -> Value {
        // The unit's tables this frame copies onto the context: its statics,
        // its error class where it has one, its routes where it has any, its
        // id and its query sites.
        #[cfg(debug_assertions)]
        nvs_diagnostics::shared::wrote(
            nvs_diagnostics::shared::Line::Unit,
            6 + if compiled.unit.runtime_error_class().is_some() {
                2
            } else {
                0
            } + if compiled.routes.rows().is_empty() {
                0
            } else {
                2
            },
        );
        // The child unit's statics and its error class, which
        // `nvs_runtime::script::Program` requires before any of its code runs
        // and `Ctx::isolate` deliberately left empty.
        compiled.unit.install_in(ctx);
        // And `rule:routing/matched-once-before-the-handler`'s table, on the same terms and for the same reason
        // `nvs run` installs one: a member that reads it is reading a compile
        // product of *this* unit, and an isolate shares nothing else.
        if !compiled.routes.rows().is_empty() {
            ctx.set_routes(Arc::clone(&compiled.routes));
        }
        // And its identity, which `Core\Program::id()` reads. A child is a
        // program of its own, so it reads its own unit's id and not its
        // parent's.
        ctx.set_program_id(Arc::clone(&compiled.id));
        // And the extension set its calls were typed against. A child by path is another unit,
        // so it never takes its parent's.
        if let Some(set) = &compiled.extensions {
            ctx.set_unit_extensions(Arc::<nvs_ext::load::Set>::clone(set));
        }
        // And its query site table, so a traced query names the line of its call in this unit.
        ctx.set_query_sites(Arc::clone(&compiled.query_sites));
        // And its copy site table, so a recorded request counts its copies by site in this unit.
        ctx.set_copy_sites(Arc::clone(&compiled.copy_sites));
        // And the debug session, on the unit this context runs. A served
        // request's context is set up for its request by now, so the stop
        // handler is set on the request's own tree.
        if let Some((debugger, unit)) = &compiled.debug {
            debugger.attach(ctx, unit);
        }
        // And a coverage table of this unit's shape, on a development request of a server that
        // counts, so `Core\Debug::coverage` and the request's `coverage` line name what ran. A
        // production request under the same tree counts nothing.
        if let Some(table) = &compiled.coverage
            && ctx
                .config()
                .is_some_and(|config| config.mode() == nvs_config::mode::DEVELOPMENT)
        {
            ctx.set_stmt_hits(Some(Arc::new(table.fresh_like())));
            ctx.set_debug_flags(ctx.debug_flags() | nvs_runtime::DebugFlags::COVERAGE);
        }
        // Ownership discharged into the isolate's own root; the seam's type
        // doc owns why this and not a release here.
        ctx.set_isolate_argument(args);

        let Some(entry) = compiled.unit.script() else {
            // Not reachable for a unit that compiled — every program has a
            // script frame — but it is a failure value rather than a panic,
            // because a child may not be able to end its parent.
            ctx.set_pending("the child's script frame was not compiled");
            return Value::null();
        };
        // A throw leaves its object on the context, which is where
        // `nvs_host::Isolate`'s own `finish` reads it from — but an
        // `nvs_runtime::EXITED` leaves nothing there at all, and a `Program`
        // answers a `Value` and no status. So the status is recorded on the
        // context beside the answer, and `Ctx::set_ending` owns why that is the
        // only way an `exit` reaches the classifier.
        match entry.call(ctx) {
            Ok(answer) => answer,
            Err(status) => {
                ctx.set_ending(status);
                Value::null()
            }
        }
    })
}

/// The sites, lines and functions of `unit`, compiled from `program` under the
/// debug switch. Each site's file is `key` of the name `map` gives it, and
/// `key` runs once per file. `None` for a unit compiled without the switch.
pub(crate) fn debug_unit(
    unit: &nvs_codegen::Unit,
    program: &nvs_ir::Program,
    map: &nvs_diagnostics::SourceMap,
    key: fn(&str) -> String,
) -> Option<Arc<DebugUnit>> {
    let sites = unit.debug_sites()?;
    let mut keys = rustc_hash::FxHashMap::default();
    let lines = program
        .stmt_lines(map)
        .into_iter()
        .map(|(file, line)| {
            let file = keys
                .entry(file)
                .or_insert_with_key(|file| key(file))
                .clone();
            SiteLine { file, line }
        })
        .collect();
    let owners = (0u32..)
        .zip(&program.functions)
        .flat_map(|(index, function)| std::iter::repeat_n(index, function.stmt_spans.len()))
        .collect();
    let functions = (0u32..)
        .map_while(|index| unit.debug_function(index))
        .map(|name| DebugFunction {
            name: name.to_owned(),
            slots: unit
                .debug_slots(name)
                .unwrap_or_default()
                .iter()
                .map(|slot| DebugVariable {
                    name: slot.name.clone(),
                    secret: slot.secret,
                    ty: variable_type(slot.ty),
                })
                .collect(),
        })
        .collect();
    Some(DebugUnit::new(
        Arc::clone(sites),
        lines,
        owners,
        functions,
        program.stmt_catches(),
    ))
}

/// What a breakpoint's condition knows of a slot of representation `ty`.
fn variable_type(ty: nvs_ir::Ty) -> VariableType {
    match ty {
        nvs_ir::Ty::Bool => VariableType::Bool,
        nvs_ir::Ty::Int => VariableType::Int,
        nvs_ir::Ty::Uint => VariableType::Uint,
        nvs_ir::Ty::Float => VariableType::Float,
        nvs_ir::Ty::Str => VariableType::Str,
        _ => VariableType::Other,
    }
}

/// A context granting `script.spawn` for everything, and nothing else.
///
/// Every test in this binary that runs a fixture which spawns needs one:
/// `rule:security/script-spawn-capability` denies by default, so a bare `Ctx` refuses at
/// [`nvs_runtime::script::resolve`]'s door and the test then asserts the denial
/// instead of whatever it was about. It lives here, beside the resolver, so
/// that the grant has one spelling in this crate rather than one per test
/// module — and it is deliberately not a production constructor, because
/// nothing outside a test should be able to hand itself a capability.
#[cfg(test)]
pub(crate) fn granting_ctx() -> nvs_runtime::Ctx {
    let mut ctx = nvs_runtime::Ctx::new(nvs_runtime::OutputSink::Buffer(Vec::new()));
    ctx.set_config(std::sync::Arc::new(granting_snapshot()));
    ctx
}

/// [`granting_ctx`]'s grant as the snapshot itself, for a test that arms
/// something which builds its own contexts.
///
/// `crate::worker::start` gives every job the configuration in force when it
/// is claimed — that module's *What a job's grants are* section is why — so a
/// test arming a queue worker has no context to hand it and needs the snapshot
/// underneath one. The same grant either way, which is the whole reason the
/// pair is here rather than a second capability literal in that test module.
#[cfg(test)]
pub(crate) fn granting_snapshot() -> nvs_config::Snapshot {
    let mut snapshot = nvs_config::Snapshot::default();
    snapshot.config.capabilities = Some(nvs_config::tree::Capabilities {
        script: Some(nvs_config::tree::CapScript {
            spawn: Some(nvs_config::tree::Setting::Bool(true)),
        }),
        // And `rule:http-server/allow-url-pins-the-address`'s outbound pair, for the fixture that reaches `rule:testing/in-process-request`'s ephemeral listener over the wire. Both halves are needed and
        // that is the rule rather than an inconvenience: `connect` names the
        // host, and `internal` is the operator's written exception for the
        // loopback range `rule:security/net-address-policy` denies — a `#[Test(server: true)]` in a real program
        // grants exactly this pair to reach its own listener, which is why the
        // helper grants it rather than the runner carving a hole for itself.
        net: Some(nvs_config::tree::CapNet {
            connect: Some(nvs_config::tree::Setting::List(vec!["127.0.0.1".into()])),
            internal: Some(nvs_config::tree::Setting::List(vec!["127.0.0.1".into()])),
            // None of the other grants is one `connect` implies, and none is asked here
            // (`rule:security/net-listen-is-a-separate-grant-from-net-connect`): the
            // ephemeral listener is opened by the runner rather than by the program under
            // test, so nothing in the fixture binds an endpoint, a TCP listener has no
            // socket path either way, the fixture reaches an address it wrote itself
            // rather than one it named with `connectTo`, and it follows no redirect at all
            // — least of all one down to plaintext.
            listen: None,
            local: None,
            connect_to: None,
            downgrade: None,
        }),
        ..nvs_config::tree::Capabilities::default()
    });
    snapshot
}

/// A test's way to make [`Compiler::compile`] panic for one content: it panics
/// for a file whose text has a marker the test registered. A marker is
/// registered for the whole process, so each test registers one of its own.
#[cfg(test)]
mod panic_failpoint {
    use parking_lot::Mutex;

    static MARKERS: Mutex<Vec<String>> = Mutex::new(Vec::new());

    /// Makes every later compile of a file with `marker` in its text panic.
    pub(crate) fn arm(marker: &str) {
        MARKERS.lock().push(marker.to_owned());
    }

    pub(crate) fn hit(written: &std::path::Path) {
        let Ok(text) = std::fs::read_to_string(written) else {
            return;
        };
        let armed = MARKERS
            .lock()
            .iter()
            .any(|marker| text.contains(marker.as_str()));
        assert!(!armed, "the test failpoint stopped this compile");
    }
}

/// A test's way to hold a compile at one of its stop points, and to count the stop points a
/// compile passed. A compile is marked by its entry file's text at [`Point::Check`]: it is
/// marked by every counted marker that text contains, until it reaches [`Point::Swap`]. A
/// marker is counted for the whole process, so each test uses one of its own.
///
/// A held compile signals [`Held::reached`] and waits for [`Held::release`], so a test can make
/// a change arrive while the compile runs without waiting on time.
#[cfg(test)]
pub(crate) mod stop_point {
    use std::cell::RefCell;
    use std::thread::ThreadId;

    use crossbeam_channel::{Receiver, Sender};
    use parking_lot::{Condvar, Mutex};

    /// Where a compile can be held. A compile that ran to its end passes all three, and
    /// [`Point::Swap`] last.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(crate) enum Point {
        /// Before the front end reads the program.
        Check,
        /// Once the compile has its path's front-end session, under
        /// `incremental`.
        Lent,
        /// Where a compile finds its path's session lent to another compile,
        /// before it waits for it.
        Waits,
        /// Where a caller finds another compile of the same key running,
        /// before it waits behind it. It marks the caller as
        /// [`Point::Check`] does, because the caller has not checked yet.
        Behind,
        /// After the front end checked it, before the lowering.
        Lower,
        /// After the compile, before the pointer may move.
        Swap,
    }

    /// One armed hold: the next compile marked `marker` that reaches `point` waits there.
    struct Hold {
        marker: String,
        point: Point,
        reached: Sender<()>,
        release: Receiver<()>,
    }

    static HOLDS: Mutex<Vec<Hold>> = Mutex::new(Vec::new());
    static COUNTED: Mutex<Vec<String>> = Mutex::new(Vec::new());
    static PASSES: Mutex<Vec<(String, Point, ThreadId)>> = Mutex::new(Vec::new());
    /// Signalled each time a pass is counted, for [`passed_within`].
    static PASSED: Condvar = Condvar::new();

    thread_local! {
        /// The markers of the compile this thread runs.
        static MARKED: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    }

    /// The test's half of one hold.
    pub(crate) struct Held {
        reached: Receiver<()>,
        release: Sender<()>,
    }

    impl Held {
        /// Blocks until the held compile has reached its stop point.
        pub(crate) fn reached(&self) {
            self.reached
                .recv()
                .expect("the held compile reached its stop point");
        }

        /// Whether the held compile reached its stop point within `bound`. The bound is for a
        /// case that fails: a compile that never gets there ends the wait, and the case does not
        /// hang.
        pub(crate) fn reached_within(&self, bound: std::time::Duration) -> bool {
            self.reached.recv_timeout(bound).is_ok()
        }

        /// Lets the held compile go on.
        pub(crate) fn release(&self) {
            let _ = self.release.send(());
        }
    }

    /// Counts the stop points every compile marked `marker` passes.
    pub(crate) fn count(marker: &str) {
        let mut counted = COUNTED.lock();
        if !counted.iter().any(|known| known == marker) {
            counted.push(marker.to_owned());
        }
    }

    /// Holds the next compile marked `marker` at `point`, and counts it.
    pub(crate) fn hold(marker: &str, point: Point) -> Held {
        count(marker);
        let (reached_to, reached) = crossbeam_channel::unbounded();
        let (release, release_from) = crossbeam_channel::unbounded();
        HOLDS.lock().push(Hold {
            marker: marker.to_owned(),
            point,
            reached: reached_to,
            release: release_from,
        });
        Held { reached, release }
    }

    /// How many times a compile marked `marker` passed `point`.
    pub(crate) fn passed(marker: &str, point: Point) -> usize {
        PASSES
            .lock()
            .iter()
            .filter(|(known, at, _)| known == marker && *at == point)
            .count()
    }

    /// The threads a compile marked `marker` passed `point` on, in the order it passed.
    pub(crate) fn passed_on(marker: &str, point: Point) -> Vec<ThreadId> {
        PASSES
            .lock()
            .iter()
            .filter(|(known, at, _)| known == marker && *at == point)
            .map(|(_, _, thread)| *thread)
            .collect()
    }

    /// Whether compiles marked `marker` passed `point` at least `times` times within `bound`.
    /// It waits for each pass. The bound is for a case that fails, as in
    /// [`Held::reached_within`].
    pub(crate) fn passed_within(
        marker: &str,
        point: Point,
        times: usize,
        bound: std::time::Duration,
    ) -> bool {
        let mut passes = PASSES.lock();
        PASSED.wait_while_for(
            &mut passes,
            |passes| {
                passes
                    .iter()
                    .filter(|(known, at, _)| known == marker && *at == point)
                    .count()
                    < times
            },
            bound,
        );
        passes
            .iter()
            .filter(|(known, at, _)| known == marker && *at == point)
            .count()
            >= times
    }

    /// The compiles that ended without a unit, each with the markers it carried, why it stopped
    /// and the work it did: what its `program compile stopped` record says.
    static STOPPED: Mutex<Vec<(Vec<String>, String, nvs_diagnostics::work::FileWork)>> =
        Mutex::new(Vec::new());

    /// The compile on this thread ended without a unit, for `why`, having done `files`.
    pub(crate) fn stopped(why: &str, files: nvs_diagnostics::work::FileWork) {
        let marked = MARKED.with(|current| current.borrow().clone());
        if !marked.is_empty() {
            STOPPED.lock().push((marked, why.to_owned(), files));
        }
    }

    /// Why each compile marked `marker` ended without a unit, and the work it did, in order.
    pub(crate) fn stops(marker: &str) -> Vec<(String, nvs_diagnostics::work::FileWork)> {
        STOPPED
            .lock()
            .iter()
            .filter(|(marked, ..)| marked.iter().any(|known| known == marker))
            .map(|(_, why, files)| (why.clone(), *files))
            .collect()
    }

    /// The compile of `written` on this thread is at `point`.
    pub(crate) fn at(written: &std::path::Path, point: Point) {
        if matches!(point, Point::Check | Point::Behind) {
            let counted = COUNTED.lock().clone();
            let text = if counted.is_empty() {
                String::new()
            } else {
                std::fs::read_to_string(written).unwrap_or_default()
            };
            let marked: Vec<String> = counted
                .into_iter()
                .filter(|marker| text.contains(marker.as_str()))
                .collect();
            MARKED.with(|current| *current.borrow_mut() = marked);
        }
        let marked = MARKED.with(|current| current.borrow().clone());
        if point == Point::Swap {
            MARKED.with(|current| current.borrow_mut().clear());
        }
        if marked.is_empty() {
            return;
        }
        PASSES.lock().extend(
            marked
                .iter()
                .map(|marker| (marker.clone(), point, std::thread::current().id())),
        );
        PASSED.notify_all();
        let hold = {
            let mut holds = HOLDS.lock();
            holds
                .iter()
                .position(|hold| hold.point == point && marked.contains(&hold.marker))
                .map(|at| holds.remove(at))
        };
        if let Some(hold) = hold {
            let _ = hold.reached.send(());
            let _ = hold.release.recv();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{CompileState, Compiler, ProbeHash, granting_ctx as granting, shared};
    use nvs_runtime::script::{Prepared, Program, ResolveError, Resolver, resolve, scoped};
    use nvs_runtime::{Ctx, OutputSink, Value};
    use std::sync::Arc;
    use std::sync::atomic::Ordering;

    /// The watch thread rests once after the short idle with no compile, and again only after
    /// the next compile.
    #[test]
    fn the_watch_thread_rests_once_per_quiet_spell() {
        let mut quiet = super::CompileQuiet::new();
        let mut pass = |compiles| {
            let (now, found) = quiet.clock();
            quiet.pass(compiles, now, found)
        };
        assert!(!pass(1).short, "the first pass starts the quiet clock");
        nvs_runtime::budget::skip_idle_time(nvs_host::quiet::SHORT_IDLE);
        assert!(
            pass(1).short,
            "no compile for the short idle, so the thread rests"
        );
        assert!(!pass(1).short, "a thread rests once");
        assert!(!pass(2).short, "a compile starts the quiet clock again");
        nvs_runtime::budget::skip_idle_time(nvs_host::quiet::SHORT_IDLE);
        assert!(pass(2).short);
    }

    /// A record written on the watch thread leaves its buffer for the next one, and the short
    /// idle frees it. The thread is the test's own, so no other test's lists are counted.
    #[test]
    fn the_watch_threads_rest_frees_the_buffer_of_the_last_record_it_wrote() {
        const TEXT: usize = 32 << 10;
        let (kept, rested) = std::thread::spawn(|| {
            let live = nvs_runtime::budget::thread_live_bytes;
            let start = std::time::Instant::now();
            let mut quiet = super::CompileQuiet::new();
            quiet.pass(1, start, start);
            let interner = nvs_types::TypeInterner::default();
            let text = "x".repeat(TEXT);
            let before = live();
            drop(nvs_types::record::encode_with(&interner, &[], |w| {
                nvs_types::record::Codec::put(&text, w);
            }));
            let kept = live() - before;
            let later = start + nvs_host::quiet::SHORT_IDLE;
            assert!(quiet.pass(1, later, later).short);
            (kept, live() - before)
        })
        .join()
        .expect("the thread ends");
        let text = isize::try_from(TEXT).expect("a small size");
        assert!(
            kept >= text,
            "the thread kept {kept} bytes for its next record"
        );
        assert!(
            rested < text,
            "the thread at rest still holds {rested} bytes"
        );
    }

    /// The long idle is due once no compile ran for it, once, and again only after the next
    /// compile. A compile found right after a skip of the clock counts from before the skip.
    /// The instants are made here: a skip of the process's clock by the long idle would drop
    /// the kept state of another test's compiler.
    #[test]
    fn the_long_idle_is_due_once_per_quiet_spell() {
        let long = nvs_host::quiet::LONG_IDLE;
        let start = std::time::Instant::now();
        let mut quiet = super::CompileQuiet::new();
        assert!(!quiet.pass(1, start, start).long);
        let rest = quiet.pass(1, start + long, start + long);
        assert!(rest.long && rest.short, "{rest:?}");
        assert!(!quiet.pass(1, start + long, start + long).long, "due once");
        assert!(!quiet.pass(2, start + long, start + long).long);
        let later = start + long + long;
        assert!(
            quiet.pass(2, later, later).long,
            "due after the next compile"
        );
        // A compile found in a pass whose clock moved by the long idle since its work.
        let rest = quiet.pass(3, later + long, later);
        assert_eq!(
            rest,
            super::Rest {
                short: true,
                long: true
            }
        );
    }

    #[test]
    fn the_watchers_look_at_a_file_is_recorded() {
        let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
        let (seen, lines) =
            nvs_footprint::capture(|| super::observe(&manifest, super::Validate::Hash, None));
        assert!(seen.is_ok());
        let shown = nvs_footprint::shown(&manifest);
        assert_eq!(
            lines,
            [format!("exists\t{shown}"), format!("file\t{shown}")]
        );
    }

    /// A program under the repository root, which `cargo test` does not run in. Its whole
    /// directory is recorded as read, since a program may open the files beside it.
    fn from_root(relative: &str) -> String {
        let (dir, file) = relative
            .rsplit_once('/')
            .expect("a program path names its directory");
        nvs_repo::path(dir)
            .join(file)
            .to_string_lossy()
            .into_owned()
    }

    /// Runs a resolved program inside a real isolate, which is the only way to
    /// read the two things the program actually produces: what the child wrote,
    /// and what its top-level `return` answered.
    fn run_child(path: &str) -> nvs_host::Completion {
        let compiler = Compiler::default();
        run_program(compiler.resolve(path).expect("the child compiles"))
    }

    /// The same, over a program resolved earlier — which is what a holder of
    /// one does with it after the cache has moved on.
    fn run_program(program: impl Into<Prepared>) -> nvs_host::Completion {
        run_under(program, Ctx::new(OutputSink::Buffer(Vec::new())))
    }

    /// The same over a parent that may `spawn script`, on a scheduler and a
    /// reactor of its own — which is the whole of what a program reaching this
    /// resolver from inside its own run needs, and is what `main`'s run
    /// installs for exactly the same reason. The capability is `rule:security/capability-question-is-grant-and-scope`'s,
    /// denied by default, and [`granting_ctx`] is why the grant has one
    /// spelling in this crate.
    fn run_serving(program: impl Into<Prepared> + 'static) -> nvs_host::Completion {
        let mut sched = nvs_host::Scheduler::new();
        let completion = std::rc::Rc::new(std::cell::RefCell::new(None));
        sched.spawn(granting(), nvs_runtime::TaskRoot::Request, {
            let completion = std::rc::Rc::clone(&completion);
            move |ctx| {
                *completion.borrow_mut() = Some(
                    nvs_host::Isolate::new(program, Value::null(), nvs_host::Output::Capture)
                        .run(ctx)
                        .expect("a null argument crosses"),
                );
            }
        });
        let installed =
            nvs_host::reactor::install(nvs_host::Reactor::new().expect("a reactor starts"));
        nvs_host::run_until_idle(&mut sched).expect("the scheduler finishes");
        drop(installed);
        let taken = completion.borrow_mut().take();
        taken.expect("the task ran")
    }

    fn run_under(program: impl Into<Prepared>, mut parent: Ctx) -> nvs_host::Completion {
        nvs_host::Isolate::new(program, Value::null(), nvs_host::Output::Capture)
            .run(&mut parent)
            .expect("a null argument crosses")
    }

    /// A `.nvs` file this test owns, in a scratch directory of its own that is
    /// deleted when the case drops. It derefs to the file's path, and
    /// [`Case::say`] and [`Case::run`] are the edit.
    struct Case {
        _dir: nvs_repo::Scratch,
        path: std::path::PathBuf,
    }

    impl Case {
        /// The edit: the same file, its whole body now echoing `said`.
        fn say(&self, said: &str) {
            self.run(&echoing(said));
        }

        /// The edit, with a body of its own.
        fn run(&self, body: &str) {
            std::fs::write(&self.path, format!("<?nvs\n{body}\n")).expect("the case is writable");
        }
    }

    impl std::ops::Deref for Case {
        type Target = std::path::PathBuf;

        fn deref(&self) -> &std::path::PathBuf {
            &self.path
        }
    }

    /// The body of a file that echoes `said` and a newline.
    fn echoing(said: &str) -> String {
        format!("echo \"{said}\", \"\\n\";")
    }

    /// A [`Case`] whose whole body echoes `said`.
    fn a_file_saying(name: &str, said: &str) -> Case {
        a_file_running(name, &echoing(said))
    }

    /// The same file with a body of its own, for a case whose statement is not
    /// an `echo`. The path is handed back with forward slashes available from
    /// [`written`], because a Windows path inside a string literal in the source is a
    /// run of escapes rather than a path.
    fn a_file_running(name: &str, body: &str) -> Case {
        let dir = nvs_repo::scratch(&format!("swap-{name}"));
        let case = Case {
            path: dir.join("entry.nvs"),
            _dir: dir,
        };
        case.run(body);
        case
    }

    /// One of those paths in a form a string literal in the source can carry.
    fn written(path: &std::path::Path) -> String {
        path.to_string_lossy().replace('\\', "/")
    }

    /// A compiler whose check reads the content itself, and takes a change the
    /// moment it sees one. A test runs the check by hand, with
    /// [`Compiler::revalidate`], where a server runs it on [`watch`]'s thread.
    ///
    /// No value is the production default, and all three are spelled in
    /// `[opcache]` on purpose: `mtime` answers from a stamp that two writes
    /// inside one filesystem tick share, and the default one-second `settle`
    /// would hold back an edit a test made microseconds ago. What is being
    /// asserted below is the swap, not the timing —
    /// `nvs_config::cache::Revalidation` is where all three are decided.
    fn revalidating() -> Compiler {
        checking("hash", "0s")
    }

    /// The same, with `validate` and `revalidate_freq` chosen by the test.
    fn checking(validate: &str, freq: &str) -> Compiler {
        Compiler::new(&checking_config(validate, freq))
    }

    /// The configuration [`checking`]'s compiler is built from.
    fn checking_config(validate: &str, freq: &str) -> nvs_config::tree::Config {
        use nvs_config::tree::{Config, Opcache, Setting};
        Config {
            opcache: Some(Opcache {
                validate: Some(Setting::Text(validate.to_owned())),
                revalidate_freq: Some(Setting::Text(freq.to_owned())),
                settle: Some(Setting::Text("0s".to_owned())),
                ..Opcache::default()
            }),
            ..Config::default()
        }
    }

    #[test]
    fn an_edit_to_a_watched_file_starts_the_next_pass_and_only_one() {
        use nvs_config::tree::{Config, Opcache, Setting};
        use std::time::{Duration, SystemTime};
        let dir = nvs_repo::scratch("watched");
        let lib = dir.join("lib.nvs");
        let looked_at = |text: &str| {
            std::fs::write(&lib, text).expect("the watched file");
            crate::Looked {
                read: vec![(lib.clone(), super::content_hash(text.as_bytes()), None)],
                ..crate::Looked::default()
            }
        };
        let rerun = super::Rerun::start(&Config {
            opcache: Some(Opcache {
                validate: Some(Setting::Text("hash".to_owned())),
                revalidate_freq: Some(Setting::Text("0s".to_owned())),
                settle: Some(Setting::Text("0s".to_owned())),
                ..Opcache::default()
            }),
            ..Config::default()
        });
        let entry = dir.join("entry.nvs");

        let looked = looked_at("<?nvs\necho 1;\n");
        rerun.arm(super::Watched::new(
            &entry,
            &looked,
            SystemTime::now(),
            false,
            &[],
        ));
        let quiet = rerun.changed.recv_timeout(Duration::from_millis(200));
        std::fs::write(&lib, "<?nvs\necho 2;\n").expect("the first edit");
        let first = rerun.changed.recv_timeout(Duration::from_secs(10));
        // Nothing is armed until the next pass arms its own trace, so a second
        // edit made during the pass reports nothing yet.
        std::fs::write(&lib, "<?nvs\necho 3;\n").expect("an edit during the pass");
        let during = rerun.changed.recv_timeout(Duration::from_millis(200));
        let looked = crate::Looked {
            read: vec![(lib.clone(), super::content_hash(b"<?nvs\necho 2;\n"), None)],
            ..crate::Looked::default()
        };
        rerun.arm(super::Watched::new(
            &entry,
            &looked,
            SystemTime::now(),
            false,
            &[],
        ));
        let after = rerun.changed.recv_timeout(Duration::from_secs(10));

        assert!(quiet.is_err(), "a file nobody edited started a pass");
        assert!(first.is_ok(), "the edit did not start a pass");
        assert!(during.is_err(), "a pass was started while one was running");
        assert!(
            after.is_ok(),
            "the edit made during the pass did not start the pass after it"
        );
    }

    /// The compiler of the `stop` cases below: [`revalidating`]'s, with
    /// `incremental` on, so a compile keeps each file's checked result.
    fn incremental() -> Compiler {
        let mut config = checking_config("hash", "0s");
        if let Some(opcache) = config.opcache.as_mut() {
            opcache.incremental = Some(true);
            opcache.file_cache = Some(false);
        }
        Compiler::new(&config)
    }

    /// `rule:config/an-edit-reaches-the-next-request-without-a-restart`'s
    /// "a newer change stops the compile it outdates": a reload's compile is
    /// held before its check, a newer edit arrives and a timed pass finds it,
    /// and the held compile stops at its next stop point. It never reaches
    /// the swap, publishes no unit, and the program serves the newer edit.
    #[test]
    fn a_change_during_a_compile_stops_it_and_publishes_nothing() {
        use super::stop_point::{self, Point};
        const MARKER: &str = "stop-publishes-2";
        let dir = nvs_repo::scratch("stop-publishes");
        let entry = dir.join("entry.nvs");
        std::fs::write(&entry, "<?nvs\necho 1;\n").expect("the entry point");
        let written = entry.to_string_lossy().into_owned();
        let compiler = Arc::new(incremental());
        let (first, _routes) = compiler.compiled(&written).expect("the entry compiles");
        assert_eq!(said(first), "1");

        let outdated = format!("<?nvs\n// {MARKER}\necho 2;\n");
        let held = stop_point::hold(MARKER, Point::Check);
        std::fs::write(&entry, &outdated).expect("the edit the reload compiles");
        let reload = {
            let compiler = Arc::clone(&compiler);
            std::thread::spawn(move || compiler.revalidate_now())
        };
        held.reached();
        std::fs::write(&entry, "<?nvs\necho 3;\n").expect("the newer edit");
        compiler.revalidate();
        held.release();
        let found = reload.join().expect("the reload does not panic");

        let finished = stop_point::passed(MARKER, Point::Swap);
        let published = compiler
            .answer(&entry, super::content_hash(outdated.as_bytes()))
            .is_some();
        let (now, _routes) = compiler
            .compiled(&written)
            .expect("the newer edit compiles");
        assert_eq!(finished, 0, "the outdated compile ran to its end");
        assert!(!published, "the outdated compile published a unit");
        assert_eq!(said(now), "3", "the newer edit is not served");
        assert!(
            !found
                .iter()
                .any(|found| matches!(found, super::Rechecked::Failed { .. })),
            "the reload reported a failure"
        );
    }

    /// A reload that moves the configuration while a request's compile runs: the request gets the
    /// unit it compiled, and no table keeps anything of it. The next request compiles the program
    /// again, under the new configuration. In the first case only `[regex] backtracking` moves,
    /// which is in no unit key, and in the second another `[[extension]]` pin moves every key.
    // covers: tools:cli/the-compile-cache
    #[test]
    fn a_compile_that_a_reload_overtakes_stores_nothing() {
        use super::stop_point::{self, Point};
        use nvs_config::tree::{Extension, Regex};
        for (marker, pins) in [("overtaken-by-policy", false), ("overtaken-by-pin", true)] {
            let (_dir, written) = marked_entry(marker, marker);
            let mut config = checking_config("hash", "0s");
            if let Some(opcache) = config.opcache.as_mut() {
                opcache.incremental = Some(true);
                opcache.file_cache = Some(false);
            }
            let compiler = Arc::new(Compiler::new(&config));
            let held = stop_point::hold(marker, Point::Lower);
            let request = {
                let compiler = Arc::clone(&compiler);
                let written = written.clone();
                std::thread::spawn(move || {
                    let (program, _routes) = compiler.compiled(&written).expect("it compiles");
                    said(program)
                })
            };
            held.reached();
            if pins {
                config.extension = vec![Extension {
                    sha256: Some("ab".repeat(32)),
                    ..Extension::default()
                }];
            } else {
                config.regex = Some(Regex {
                    backtracking: Some("deny".to_owned()),
                });
            }
            compiler.rekey_to(&config);
            held.release();
            let answered = request.join().expect("the request does not panic");

            assert_eq!(answered, "1", "{marker}: the request lost its unit");
            assert_eq!(compiler.held(), 0, "{marker}: the older unit is kept");
            assert!(
                shared(&compiler.traces).is_empty() && shared(&compiler.paths).is_empty(),
                "{marker}: a trace or a pointer of the older unit is kept"
            );
            assert!(
                compiler.kept.lock().is_empty(),
                "{marker}: the older function code is kept"
            );
            assert!(
                compiler.fronts.lock().graph.is_none(),
                "{marker}: the older checked files are kept"
            );
            let (next, _routes) = compiler.compiled(&written).expect("it compiles again");
            assert_eq!(said(next), "1");
            assert_eq!(
                compiler.compiles.load(Ordering::Relaxed),
                2,
                "{marker}: the next request did not compile again"
            );
            assert_eq!(compiler.held(), 1, "{marker}: the newer unit is not kept");
        }
    }

    /// The compile after a stop starts while the stopped one is still held,
    /// and it checks only what the stopped one did not: the stopped compile
    /// checked `a.nvs` before it stopped, so the next compile checks the entry
    /// and `b.nvs` alone, two files of four.
    #[test]
    fn a_change_during_a_compile_starts_the_next_one_at_once_and_reuses_what_it_finished() {
        use super::stop_point::{self, Point};
        const MARKER: &str = "stop-reuses-2";
        let dir = nvs_repo::scratch("stop-reuses");
        let entry = dir.join("entry.nvs");
        let class = |name: &str, value: u32| {
            format!(
                "<?nvs\nclass {name} {{\n    public static function value(): int {{\n        return {value};\n    }}\n}}\n"
            )
        };
        let app = |note: &str| {
            format!(
                "<?nvs\n// {note}\nrequire './a.nvs';\nrequire './b.nvs';\nrequire './c.nvs';\necho A::value() + B::value() + C::value();\n"
            )
        };
        for (name, value) in [("A", 1), ("B", 2), ("C", 3)] {
            std::fs::write(
                dir.join(format!("{}.nvs", name.to_lowercase())),
                class(name, value),
            )
            .expect("a library file");
        }
        std::fs::write(&entry, app("edit 1")).expect("the entry point");
        let written = entry.to_string_lossy().into_owned();
        let compiler = Arc::new(incremental());
        let (first, _routes) = compiler.compiled(&written).expect("the program compiles");
        assert_eq!(said(first), "6");

        let held = stop_point::hold(MARKER, Point::Lower);
        std::fs::write(dir.join("a.nvs"), class("A", 10)).expect("the first edit");
        std::fs::write(&entry, app(MARKER)).expect("the entry of the first edit");
        let reload = {
            let compiler = Arc::clone(&compiler);
            std::thread::spawn(move || compiler.revalidate_now())
        };
        held.reached();
        std::fs::write(dir.join("b.nvs"), class("B", 20)).expect("the newer edit");
        std::fs::write(&entry, app("edit 3")).expect("the entry of the newer edit");
        compiler.revalidate();
        let next = compiler
            .pointer(&entry)
            .and_then(|now| compiler.work_at(&entry, now.unit))
            .map(|(_, checked, ..)| checked);
        held.release();
        drop(reload.join().expect("the reload does not panic"));

        let finished = stop_point::passed(MARKER, Point::Swap);
        let (now, _routes) = compiler
            .compiled(&written)
            .expect("the newer edit compiles");
        assert_eq!(finished, 0, "the outdated compile ran to its end");
        assert_eq!(
            next,
            Some(2),
            "the next compile did not check the entry and `b.nvs` alone"
        );
        assert_eq!(said(now), "33", "the newer edit is not served");
    }

    /// A timed pass that finds a change while a reload compiles it stops that
    /// compile and waits behind it. Once it stops, the change is compiled once:
    /// the pass claims the key again, and the reload's next try waits behind
    /// the pass or reads what it published. A pass that compiled on its own
    /// account beside the reload's next try published the program twice.
    #[test]
    fn a_change_whose_compile_was_stopped_is_compiled_once_by_the_callers_behind_it() {
        use super::stop_point::{self, Point};
        const MARKER: &str = "behind-once";
        let dir = nvs_repo::scratch("behind-once");
        let entry = dir.join("entry.nvs");
        std::fs::write(&entry, "<?nvs\necho 1;\n").expect("the entry point");
        let written = entry.to_string_lossy().into_owned();
        let compiler = Arc::new(incremental());
        let (first, _routes) = compiler.compiled(&written).expect("the entry compiles");
        assert_eq!(said(first), "1");

        let held = stop_point::hold(MARKER, Point::Lower);
        std::fs::write(&entry, format!("<?nvs\n// {MARKER}\necho 2;\n")).expect("the edit");
        let reload = {
            let compiler = Arc::clone(&compiler);
            std::thread::spawn(move || compiler.revalidate_now())
        };
        held.reached();
        // The reload's compile goes on, and stops, once the timed pass waits
        // behind it.
        let releaser = std::thread::spawn(move || {
            while stop_point::passed(MARKER, Point::Behind) == 0 {
                std::thread::yield_now();
            }
            held.release();
        });
        compiler.revalidate();
        releaser.join().expect("the releaser does not panic");
        drop(reload.join().expect("the reload does not panic"));

        let finished = stop_point::passed(MARKER, Point::Swap);
        let (now, _routes) = compiler.compiled(&written).expect("the edit compiles");
        assert_eq!(finished, 1, "the change was not compiled exactly once");
        assert_eq!(said(now), "2", "the edit is not served");
    }

    /// A change the timed pass finds in one program stops that program's
    /// compiles alone. A reload's compile of `b` is held before its check, a
    /// timed pass finds and compiles a change in `a`, and `b`'s compile then
    /// runs to its end once: it is checked once and swapped once. `b`'s edit
    /// is not quiet yet, so the timed pass leaves `b` to the reload.
    #[test]
    fn a_change_to_one_program_lets_another_programs_compile_finish() {
        use super::stop_point::{self, Point};
        const MARKER: &str = "other-program-goes-on";
        let hour = std::time::Duration::from_secs(3600);
        let dir = nvs_repo::scratch("other-program-goes-on");
        let a = dir.join("a.nvs");
        let b = dir.join("b.nvs");
        write_aged(&a, "<?nvs\necho 'a1';\n", hour);
        write_aged(&b, "<?nvs\necho 'b1';\n", hour);
        let (a_written, b_written) = (
            a.to_string_lossy().into_owned(),
            b.to_string_lossy().into_owned(),
        );
        let compiler = Arc::new(production());
        for written in [&a_written, &b_written] {
            drop(compiler.compiled(written).expect("each program compiles"));
        }

        let held = stop_point::hold(MARKER, Point::Check);
        std::fs::write(&b, format!("<?nvs\n// {MARKER}\necho 'b2';\n")).expect("b's edit");
        let reload = {
            let compiler = Arc::clone(&compiler);
            std::thread::spawn(move || compiler.revalidate_now())
        };
        held.reached();
        write_aged(&a, "<?nvs\necho 'a2';\n", hour);
        compiler.revalidate();
        held.release();
        drop(reload.join().expect("the reload does not panic"));

        let (a_now, _routes) = compiler.compiled(&a_written).expect("a compiles");
        let (b_now, _routes) = compiler.compiled(&b_written).expect("b compiles");
        assert_eq!(said(a_now), "a2", "a's change is not served");
        assert_eq!(said(b_now), "b2", "b's edit is not served");
        assert_eq!(
            stop_point::passed(MARKER, Point::Check),
            1,
            "a's change stopped b's compile, and b was compiled again"
        );
        assert_eq!(stop_point::passed(MARKER, Point::Swap), 1);
    }

    /// Compiles that requests start pass a gate two wide. Two are held before
    /// their check, and a third waits at the gate and does not reach its check
    /// until one of the two ends.
    #[test]
    fn at_most_two_request_started_compiles_run_at_once() {
        use super::stop_point::{self, Point};
        let markers = ["request-gate-1", "request-gate-2", "request-gate-3"];
        let dir = nvs_repo::scratch("request-gate");
        let compiler = Arc::new(production());
        let entries: Vec<String> = markers
            .iter()
            .map(|marker| {
                let entry = dir.join(format!("{marker}.nvs"));
                std::fs::write(&entry, format!("<?nvs\n// {marker}\necho '{marker}';\n"))
                    .expect("the entry point");
                entry.to_string_lossy().into_owned()
            })
            .collect();
        let request = |written: &String| {
            let compiler = Arc::clone(&compiler);
            let written = written.clone();
            std::thread::spawn(move || {
                let (program, _routes) = compiler.compiled(&written).expect("it compiles");
                said(program)
            })
        };
        let first = stop_point::hold(markers[0], Point::Check);
        let second = stop_point::hold(markers[1], Point::Check);
        stop_point::count(markers[2]);
        let running = [request(&entries[0]), request(&entries[1])];
        first.reached();
        second.reached();
        let third = request(&entries[2]);
        while compiler.requested.waiting() == 0 {
            std::thread::yield_now();
        }
        assert_eq!(
            stop_point::passed(markers[2], Point::Check),
            0,
            "a third request-started compile ran beside two"
        );
        first.release();
        while stop_point::passed(markers[2], Point::Check) == 0 {
            std::thread::yield_now();
        }
        second.release();
        let [one, two] = running;
        for (thread, marker) in [one, two, third].into_iter().zip(markers) {
            assert_eq!(thread.join().expect("the request does not panic"), marker);
        }
    }

    /// A production server's compiler: `incremental` off, as production's
    /// startup default is, and a `settle` of ten minutes. A test ages a file's
    /// stamp instead of waiting, so a stamp an hour old is quiet and a stamp of
    /// now is not.
    fn production() -> Compiler {
        let mut config = checking_config("hash", "2s");
        if let Some(opcache) = config.opcache.as_mut() {
            opcache.settle = Some(nvs_config::tree::Setting::Text("10m".to_owned()));
            opcache.incremental = Some(false);
            opcache.file_cache = Some(false);
        }
        Compiler::new(&config)
    }

    /// Writes `text` to `path` and moves its stamp `age` into the past.
    fn write_aged(path: &std::path::Path, text: &str, age: std::time::Duration) {
        std::fs::write(path, text).expect("the case's file");
        std::fs::File::options()
            .write(true)
            .open(path)
            .and_then(|file| file.set_modified(std::time::SystemTime::now() - age))
            .expect("the case's file takes a stamp");
    }

    /// An hour: older than [`production`]'s `settle` of ten minutes.
    const HOUR: std::time::Duration = std::time::Duration::from_secs(3600);

    /// `rule:config/an-edit-reaches-the-next-request-without-a-restart`'s
    /// quiet window, unchanged by the watcher. A timed pass compiles a change
    /// only once no file of the program moved for `settle`, measured from the
    /// newest stamp. An event only moves the window's start later: an event
    /// just now holds back a change whose stamp is an hour old, and an event an
    /// hour old does not let a stamp of now through. A production server has no
    /// watcher, so its window is the stamps' alone, as before.
    #[test]
    fn a_production_server_waits_the_same_quiet_window_with_the_watcher() {
        use std::time::{Duration, SystemTime};
        let dir = nvs_repo::scratch("quiet-window");
        let entry = dir.join("entry.nvs");
        write_aged(&entry, "<?nvs\necho 1;\n", HOUR * 2);
        let written = entry.to_string_lossy().into_owned();
        let compiler = production();
        let (first, _routes) = compiler.compiled(&written).expect("the entry compiles");
        assert_eq!(said(first), "1");
        let evented = |at: Option<SystemTime>| {
            *compiler.evented.lock() = at;
        };

        write_aged(&entry, "<?nvs\necho 2;\n", Duration::ZERO);
        let fresh = compiler.revalidate();
        evented(Some(SystemTime::now() - HOUR));
        let old_event = compiler.revalidate();
        write_aged(&entry, "<?nvs\necho 2;\n", HOUR);
        evented(Some(SystemTime::now()));
        let new_event = compiler.revalidate();
        let (held, _routes) = compiler.compiled(&written).expect("the entry compiles");
        let held = said(held);
        evented(None);
        let quiet = compiler.revalidate();
        let (now, _routes) = compiler.compiled(&written).expect("the edit compiles");

        let window = Duration::from_secs(600);
        for (case, wait) in [
            ("a stamp of now", fresh),
            ("an old event and a stamp of now", old_event),
            ("an event of now and an old stamp", new_event),
        ] {
            assert!(
                wait.is_some_and(|wait| !wait.is_zero() && wait <= window),
                "{case} did not wait for the quiet window: {wait:?}"
            );
        }
        assert_eq!(held, "1", "a change was compiled inside the quiet window");
        assert_eq!(quiet, None, "a quiet change still waits");
        assert_eq!(said(now), "2", "the quiet change is not served");
    }

    /// A write that lands while a production compile runs: the compile is of
    /// an older disk, so it never swaps. The timed pass runs its compiles on
    /// its own thread, so the write is seen by an `nvs reload` that arrives,
    /// which stops the compile at its next stop point, or else by the compare
    /// before the swap. Here a reload arrives, its look sees a newer disk, the
    /// held compile stops before its swap, and the newest write is served.
    #[test]
    fn a_write_during_a_production_compile_stops_it_and_swaps_nothing() {
        use super::stop_point::{self, Point};
        use std::time::Duration;
        const MARKER: &str = "production-stops";
        let dir = nvs_repo::scratch("production-stops");
        let entry = dir.join("entry.nvs");
        write_aged(&entry, "<?nvs\necho 1;\n", HOUR * 2);
        let written = entry.to_string_lossy().into_owned();
        let compiler = Arc::new(production());
        let (first, _routes) = compiler.compiled(&written).expect("the entry compiles");
        assert_eq!(said(first), "1");

        let outdated = format!("<?nvs\n// {MARKER}\necho 2;\n");
        let held = stop_point::hold(MARKER, Point::Lower);
        write_aged(&entry, &outdated, HOUR);
        let pass = {
            let compiler = Arc::clone(&compiler);
            std::thread::spawn(move || compiler.revalidate())
        };
        held.reached();
        write_aged(&entry, "<?nvs\necho 3;\n", Duration::ZERO);
        let found = compiler.revalidate_now();
        held.release();
        let _ = pass.join().expect("the timed pass does not panic");

        let finished = stop_point::passed(MARKER, Point::Swap);
        let published = compiler
            .answer(&entry, super::content_hash(outdated.as_bytes()))
            .is_some();
        let (now, _routes) = compiler.compiled(&written).expect("the write compiles");
        assert_eq!(finished, 0, "the outdated compile ran to its end");
        assert!(!published, "the outdated compile published a unit");
        assert_eq!(said(now), "3", "the newest write is not served");
        assert!(
            !found
                .iter()
                .any(|found| matches!(found, super::Rechecked::Failed { .. })),
            "the reload reported a failure"
        );
    }

    /// The compare before a swap reads every file the program read, the ones
    /// whose checked result the compile reused included. `b.nvs` is unchanged
    /// when the reload's compile checks, so its check is reused. It changes
    /// while the compile is held after the check. The compile then ends, and
    /// the compare finds `b.nvs` moved, so it publishes nothing and the
    /// reload compiles again. The program serves both edits, never the new
    /// `a.nvs` with the old `b.nvs`.
    #[test]
    fn the_swap_compares_every_file_the_program_read_with_the_disk_including_reused_results() {
        use super::stop_point::{self, Point};
        const MARKER: &str = "compares-reused";
        let dir = nvs_repo::scratch("compares-reused");
        let entry = dir.join("entry.nvs");
        let class = |name: &str, value: u32| {
            format!(
                "<?nvs\nclass {name} {{\n    public static function value(): int {{\n        return {value};\n    }}\n}}\n"
            )
        };
        let app = |note: &str| {
            format!(
                "<?nvs\n// {note}\nrequire './a.nvs';\nrequire './b.nvs';\necho A::value() + B::value();\n"
            )
        };
        std::fs::write(dir.join("a.nvs"), class("A", 1)).expect("a library file");
        std::fs::write(dir.join("b.nvs"), class("B", 2)).expect("a library file");
        std::fs::write(&entry, app("edit 1")).expect("the entry point");
        let written = entry.to_string_lossy().into_owned();
        let compiler = Arc::new(incremental());
        let (first, _routes) = compiler.compiled(&written).expect("the program compiles");
        assert_eq!(said(first), "3");

        let held = stop_point::hold(MARKER, Point::Lower);
        std::fs::write(dir.join("a.nvs"), class("A", 10)).expect("the edit of `a.nvs`");
        std::fs::write(&entry, app(MARKER)).expect("the entry of the edit");
        let reload = {
            let compiler = Arc::clone(&compiler);
            std::thread::spawn(move || compiler.revalidate_now())
        };
        held.reached();
        std::fs::write(dir.join("b.nvs"), class("B", 20)).expect("the edit of `b.nvs`");
        held.release();
        let found = reload.join().expect("the reload does not panic");

        let (now, _routes) = compiler.compiled(&written).expect("both edits compile");
        assert_eq!(said(now), "30", "the program does not serve both edits");
        assert!(
            !found
                .iter()
                .any(|found| matches!(found, super::Rechecked::Failed { .. })),
            "the reload reported a failure"
        );
    }

    /// Two compiles of one path at once share its front-end session. The
    /// second waits until the first gives the session back, then checks only
    /// the files that moved since the first checked them. A new session would
    /// check every file and hold a second copy of the program's parses.
    #[test]
    fn a_second_compile_of_a_path_waits_for_its_session_and_checks_only_what_moved() {
        use super::stop_point::{self, Point};
        const FIRST: &str = "lent-first";
        const SECOND: &str = "lent-second";
        let dir = nvs_repo::scratch("lent-session");
        let entry = dir.join("entry.nvs");
        let class = |name: &str, value: u32| {
            format!(
                "<?nvs\nclass {name} {{\n    public static function value(): int {{\n        return {value};\n    }}\n}}\n"
            )
        };
        let app = |note: &str| {
            format!(
                "<?nvs\n// {note}\nrequire './a.nvs';\nrequire './b.nvs';\nrequire './c.nvs';\necho A::value() + B::value() + C::value();\n"
            )
        };
        for (name, value) in [("A", 1), ("B", 2), ("C", 3)] {
            std::fs::write(
                dir.join(format!("{}.nvs", name.to_lowercase())),
                class(name, value),
            )
            .expect("a library file");
        }
        std::fs::write(&entry, app("edit 1")).expect("the entry point");
        let written = entry.to_string_lossy().into_owned();
        let compiler = Arc::new(incremental());
        let (first, _routes) = compiler.compiled(&written).expect("the program compiles");
        assert_eq!(said(first), "6");

        stop_point::count(SECOND);
        let held = stop_point::hold(FIRST, Point::Lent);
        std::fs::write(dir.join("a.nvs"), class("A", 10)).expect("the first edit");
        std::fs::write(&entry, app(FIRST)).expect("the entry of the first edit");
        let reload = {
            let compiler = Arc::clone(&compiler);
            std::thread::spawn(move || compiler.revalidate_now())
        };
        held.reached();
        std::fs::write(dir.join("b.nvs"), class("B", 20)).expect("the second edit");
        std::fs::write(&entry, app(SECOND)).expect("the entry of the second edit");
        // The first compile goes on once the second waits for the session,
        // or once the second ended without waiting.
        let done = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let releaser = {
            let done = Arc::clone(&done);
            std::thread::spawn(move || {
                while stop_point::passed(SECOND, Point::Waits) == 0 && !done.load(Ordering::SeqCst)
                {
                    std::thread::yield_now();
                }
                held.release();
            })
        };
        compiler.revalidate();
        done.store(true, Ordering::SeqCst);
        let checked = compiler
            .pointer(&entry)
            .and_then(|now| compiler.work_at(&entry, now.unit))
            .map(|(_, checked, ..)| checked);
        releaser.join().expect("the releaser does not panic");
        drop(reload.join().expect("the reload does not panic"));

        let waited = stop_point::passed(SECOND, Point::Waits);
        let (now, _routes) = compiler
            .compiled(&written)
            .expect("the second edit compiles");
        assert_eq!(waited, 1, "the second compile did not wait for the session");
        // The first compile, released, read the disk with both edits on it
        // and gave back a session that has them checked. A new session
        // checks all four files.
        assert_eq!(
            checked,
            Some(0),
            "the second compile checked files the first had checked"
        );
        assert_eq!(said(now), "33", "the second edit is not served");
    }

    /// A compile a newer change stopped after its front end counts the work it did: the files
    /// it read and parsed. Its `program compile stopped` record carries
    /// them, so a reload's work includes the compiles it stopped.
    // covers: tools:server/nvs-reload
    #[test]
    fn a_stopped_compile_writes_a_debug_record_of_its_work() {
        use super::stop_point::{self, Point};
        const MARKER: &str = "stopped-counts-1";
        let (_dir, written) = marked_entry("stopped-counts", "first");
        let entry = std::path::PathBuf::from(&written);
        let compiler = Arc::new(incremental());
        let (first, _routes) = compiler.compiled(&written).expect("the entry compiles");
        assert_eq!(said(first), "1");

        let held = stop_point::hold(MARKER, Point::Lower);
        std::fs::write(&entry, format!("<?nvs\n// {MARKER}\necho 2;\n")).expect("an edit");
        let reload = {
            let compiler = Arc::clone(&compiler);
            std::thread::spawn(move || compiler.revalidate_now())
        };
        held.reached();
        std::fs::write(&entry, "<?nvs\necho 3;\n").expect("the newer edit");
        compiler.revalidate();
        held.release();
        drop(reload.join().expect("the reload does not panic"));

        let stops = stop_point::stops(MARKER);
        let (why, files) = stops.first().expect("the held compile stopped");
        assert_eq!(why, "outdated", "{stops:?}");
        assert!(
            files.parsed >= 1,
            "the front end parsed the entry: {stops:?}"
        );
        assert!(files.read >= 1, "the front end read the entry: {stops:?}");
        assert_eq!(
            files.store_writes, 0,
            "a stopped compile stores nothing: {stops:?}"
        );
    }

    /// A program whose files move during every compile of a reload is not
    /// broken. Each compile the tree moved under is stopped, and the reload
    /// compiles again until one ends with the disk unchanged. It writes no
    /// failure record, fails no request, and serves the last edit.
    #[test]
    fn a_stopped_compile_writes_no_record_and_fails_no_request() {
        use super::stop_point::{self, Point};
        let dir = nvs_repo::scratch("keeps-moving");
        let entry = dir.join("entry.nvs");
        std::fs::write(&entry, "<?nvs\necho 1;\n").expect("the entry point");
        let written = entry.to_string_lossy().into_owned();
        let compiler = Arc::new(incremental());
        let (first, _routes) = compiler.compiled(&written).expect("the entry compiles");
        assert_eq!(said(first), "1");

        let version = |n: u32| format!("<?nvs\n// keeps-moving-{n}\necho {n};\n");
        let holds: Vec<_> = (2..=4)
            .map(|n| stop_point::hold(&format!("keeps-moving-{n}"), Point::Check))
            .collect();
        std::fs::write(&entry, version(2)).expect("the first edit");
        let reload = {
            let compiler = Arc::clone(&compiler);
            std::thread::spawn(move || compiler.revalidate_now())
        };
        for (held, next) in holds.iter().zip(3..) {
            held.reached();
            let text = if next == 5 {
                "<?nvs\necho 5;\n".to_owned()
            } else {
                version(next)
            };
            std::fs::write(&entry, text).expect("an edit during the compile");
            held.release();
        }
        let found = reload.join().expect("the reload does not panic");

        let failed: Vec<_> = found
            .iter()
            .filter(|found| matches!(found, super::Rechecked::Failed { .. }))
            .collect();
        assert!(failed.is_empty(), "the reload reported {failed:?}");
        assert_eq!(compiler.failing(), 0, "a request of the path fails");
        let (now, _routes) = compiler.compiled(&written).expect("the last edit compiles");
        assert_eq!(said(now), "5", "the last edit is not served");
    }

    /// What a resolved program prints — which is how a test reads *which* unit
    /// a resolve handed back, there being nothing else to compare two
    /// [`Program`]s by.
    fn said(program: Program) -> String {
        let completion = run_program(program);
        assert!(completion.ok, "error: {:?}", completion.error);
        String::from_utf8_lossy(&completion.output.to_bytes()).into_owned()
    }

    #[test]
    fn a_path_becomes_a_program_that_runs_as_an_isolate() {
        let completion = run_child(&from_root("examples/isolate/hello.nvs"));
        assert!(completion.ok, "error: {:?}", completion.error);
        assert_eq!(
            String::from_utf8_lossy(&completion.output.to_bytes()),
            "child said hello\n"
        );
    }

    #[test]
    fn a_childs_uncaught_throw_arrives_as_a_failure_value_rather_than_an_err() {
        // The other half of the boundary's asymmetry, reached through a real
        // compiled child rather than a hand-built Rust closure: the program ran, so
        // this is the child's fault and not the argument's.
        let completion = run_child(&from_root("examples/isolate/throws.nvs"));
        assert!(!completion.ok);
        let error = completion.error.expect("a failure carries one");
        assert_eq!(error.class, "RuntimeError");
        assert_eq!(error.message, "child could not finish");
    }

    #[test]
    fn one_written_path_is_compiled_once_however_many_isolates_run_it() {
        // `rule:security/isolate-shares-nothing`'s "shares immutable compiled code", which is this cache and
        // nothing else — the module doc says so, and this is what says it is
        // true.
        let compiler = Compiler::default();
        let path = from_root("examples/isolate/capture.nvs");
        let _first = compiler.resolve(&path).expect("the child compiles");
        let _second = compiler.resolve(&path).expect("and again, from the cache");
        assert_eq!(shared(&compiler.units).len(), 1);
    }

    /// A request that names a path with no unit compiles it, as the first request after the long
    /// idle unloaded it does. The unit is the process's, so the compile is not charged to the
    /// request: a 64 KB limit is neither crossed nor moved.
    #[test]
    fn a_compile_a_request_makes_is_not_charged_to_the_request() {
        let compiler = Compiler::default();
        let path = from_root("examples/isolate/capture.nvs");
        let mut ctx = Ctx::new(OutputSink::Sink);
        ctx.set_memory_limit(64 * 1024);
        let before = ctx.memory_used();
        let unit = compiler.unit(&path);
        let refused = nvs_runtime::budget::refused();
        let used = ctx.memory_used();
        assert!(unit.is_ok(), "the program compiles: {:?}", unit.err());
        drop(unit);
        assert!(!refused, "the compile crossed the request's memory limit");
        assert_eq!(used, before, "the compile was charged to the request");
    }

    /// A scratch entry file whose text carries `marker`, so a test can hold and count its compile,
    /// and the folder it is in, which is deleted when the test drops it.
    fn marked_entry(scratch: &str, marker: &str) -> (nvs_repo::Scratch, String) {
        let dir = nvs_repo::scratch(scratch);
        let entry = dir.join("entry.nvs");
        std::fs::write(&entry, format!("<?nvs\n// {marker}\necho 1;\n")).expect("the entry point");
        let written = entry.to_string_lossy().into_owned();
        (dir, written)
    }

    /// A request on a core names a program with no unit. Its compile runs as one job on the core's
    /// blocking pool, and the core runs another task to its end while the compile is held before
    /// its check. That task finds no compile finished. The request then gets the unit.
    ///
    /// The other task parks on its core until the compile is held, so it never holds the core
    /// the request's claim runs on.
    // covers: tools:server/nvs-serve
    #[test]
    fn a_cold_compile_leaves_its_core_free_for_other_tasks() {
        use super::stop_point::{self, Point};
        use std::cell::RefCell;
        use std::rc::Rc;
        use std::sync::atomic::AtomicBool;
        const MARKER: &str = "off-core-free-1";
        let (_dir, written) = marked_entry("off-core-free", MARKER);
        let compiler = Compiler::default().into_shared();
        let held = stop_point::hold(MARKER, Point::Check);
        let (wake_to, wake_from) = crossbeam_channel::unbounded::<nvs_host::RemoteWake>();
        let checking = Arc::new(AtomicBool::new(false));
        let (other_ended_to, other_ended) = crossbeam_channel::unbounded::<()>();
        // Lets the held compile go on once the other task has ended. Where the compile holds the
        // core, the other task cannot run, so the bound lets the compile go and the case fails.
        // The other task is woken on every way out, so its wait always ends.
        let bound = std::time::Duration::from_secs(60);
        let releaser = {
            let checking = Arc::clone(&checking);
            std::thread::spawn(move || {
                let reached = held.reached_within(bound);
                checking.store(true, Ordering::SeqCst);
                if let Ok(wake) = wake_from.recv_timeout(bound) {
                    let _ = wake.wake();
                }
                if reached {
                    let _ = other_ended.recv_timeout(bound);
                }
                held.release();
            })
        };

        let core = std::thread::current().id();
        let compiled = Rc::new(RefCell::new(None));
        let swaps_seen = Rc::new(RefCell::new(None));
        let mut sched = nvs_host::Scheduler::new();
        let _installed =
            nvs_host::reactor::install(nvs_host::Reactor::new().expect("the OS refused a poll"));
        #[cfg(debug_assertions)]
        let before = nvs_host::counts::Counts::now();
        {
            let (compiler, written, compiled) =
                (Arc::clone(&compiler), written.clone(), Rc::clone(&compiled));
            sched.spawn(Ctx::buffered(), nvs_runtime::TaskRoot::Request, move |_| {
                let answer = compiler.compiled(&written).map(|_| ());
                *compiled.borrow_mut() = Some(answer);
            });
        }
        {
            let swaps_seen = Rc::clone(&swaps_seen);
            sched.spawn(Ctx::buffered(), nvs_runtime::TaskRoot::Request, move |_| {
                let me = nvs_host::current_task().expect("a task runs this");
                let wake = nvs_host::reactor::with_current(|reactor| reactor.remote_wake(me))
                    .expect("the core has a reactor");
                let _ = wake_to.send(wake);
                while !checking.load(Ordering::SeqCst) {
                    let _ = nvs_host::suspend_current(nvs_host::Waiting::Parked);
                }
                *swaps_seen.borrow_mut() = Some(stop_point::passed(MARKER, Point::Swap));
                let _ = other_ended_to.send(());
            });
        }
        nvs_host::run_until_idle(&mut sched).expect("the loop failed");
        // Only a debug build counts blocking jobs.
        #[cfg(debug_assertions)]
        let jobs = nvs_host::counts::Counts::now().since(before).blocking_jobs;
        releaser.join().expect("the releaser does not panic");

        assert_eq!(
            swaps_seen.take(),
            Some(0),
            "the other task ran only after the compile ended"
        );
        let compiled = compiled.take().expect("the request ran to its end");
        assert_eq!(compiled, Ok(()), "the request gets its unit");
        let (program, _routes) = compiler.compiled(&written).expect("the unit is published");
        assert_eq!(said(program), "1");
        assert_eq!(
            stop_point::passed(MARKER, Point::Check),
            1,
            "the unit was compiled again"
        );
        let threads = stop_point::passed_on(MARKER, Point::Check);
        assert!(
            !threads.is_empty() && !threads.contains(&core),
            "the compile ran on the core"
        );
        #[cfg(debug_assertions)]
        assert!(jobs >= 1, "the compile was not a blocking job");
    }

    /// The compile a request on a core starts is the process's: a 64 KB memory limit on the
    /// request is neither crossed nor reached by the unit the compile keeps.
    // covers: tools:server/nvs-serve
    #[test]
    fn a_cold_compile_is_charged_to_the_process_not_the_request() {
        use super::stop_point::{self, Point};
        use std::cell::Cell;
        use std::rc::Rc;
        const MARKER: &str = "off-core-charge-1";
        const LIMIT: usize = 64 * 1024;
        stop_point::count(MARKER);
        let (_dir, written) = marked_entry("off-core-charge", MARKER);
        let compiler = Compiler::default().into_shared();
        let core = std::thread::current().id();
        let read = Rc::new(Cell::new(None));
        let mut sched = nvs_host::Scheduler::new();
        let _installed =
            nvs_host::reactor::install(nvs_host::Reactor::new().expect("the OS refused a poll"));
        let mut ctx = Ctx::new(OutputSink::Sink);
        ctx.set_memory_limit(LIMIT);
        {
            let (compiler, into) = (Arc::clone(&compiler), Rc::clone(&read));
            sched.spawn(ctx, nvs_runtime::TaskRoot::Request, move |ctx| {
                let before = ctx.memory_used();
                let unit = compiler.unit(&written);
                let refused = nvs_runtime::budget::refused();
                let used = ctx.memory_used();
                into.set(Some((unit.is_ok(), refused, before, used)));
            });
        }
        nvs_host::run_until_idle(&mut sched).expect("the loop failed");

        let (compiled, refused, before, used) = read.get().expect("the request ran to its end");
        assert!(compiled, "the program compiles");
        assert!(!refused, "the compile crossed the request's memory limit");
        // The request keeps the few bytes it handed to the job, such as the path.
        assert!(
            used.saturating_sub(before) < 4 * 1024,
            "the compile was charged to the request: {before} bytes before, {used} after"
        );
        let threads = stop_point::passed_on(MARKER, Point::Check);
        assert!(
            !threads.is_empty() && !threads.contains(&core),
            "the compile ran on the core"
        );
    }

    /// Off a core, as under `nvs run` and the background check, a cold compile runs on the thread
    /// that names the program, and its unit is the same.
    #[test]
    fn off_a_core_a_cold_compile_runs_on_the_calling_thread() {
        use super::stop_point::{self, Point};
        const MARKER: &str = "off-core-inline-1";
        stop_point::count(MARKER);
        let (_dir, written) = marked_entry("off-core-inline", MARKER);
        let compiler = Compiler::default().into_shared();
        let (program, _routes) = compiler.compiled(&written).expect("the entry compiles");
        assert_eq!(said(program), "1");
        assert_eq!(
            stop_point::passed_on(MARKER, Point::Check),
            vec![std::thread::current().id()],
            "the compile left the calling thread"
        );
    }

    /// Three requests on one core name one cold program, and the core's pool has two threads.
    /// The first request's compile is held before its check, on one of them. The other two
    /// requests each reach that compile and park on the core behind it. A request that waited on
    /// a pool thread would hold the second thread, and the third request's read of its file could
    /// not run until the compile ended.
    // covers: tools:server/nvs-serve
    #[test]
    fn a_caller_behind_a_compile_parks_without_a_pool_thread() {
        use super::stop_point::{self, Point};
        use std::cell::RefCell;
        use std::rc::Rc;
        const MARKER: &str = "parked-flight-1";
        let (_dir, written) = marked_entry("parked-flight", MARKER);
        let compiler = Compiler::default().into_shared();
        let held = stop_point::hold(MARKER, Point::Check);
        let bound = std::time::Duration::from_secs(60);
        let releaser = std::thread::spawn(move || {
            let behind = held.reached_within(bound)
                && stop_point::passed_within(MARKER, Point::Behind, 2, bound);
            held.release();
            behind
        });

        let core = std::thread::current().id();
        nvs_host::blocking::bound_this_core(2);
        let answers = Rc::new(RefCell::new(Vec::new()));
        let mut sched = nvs_host::Scheduler::new();
        let _installed =
            nvs_host::reactor::install(nvs_host::Reactor::new().expect("the OS refused a poll"));
        for _ in 0..3 {
            let (compiler, written, answers) =
                (Arc::clone(&compiler), written.clone(), Rc::clone(&answers));
            sched.spawn(Ctx::buffered(), nvs_runtime::TaskRoot::Request, move |_| {
                let answer = compiler
                    .compiled(&written)
                    .map(|(program, _routes)| said(program));
                answers.borrow_mut().push(answer);
            });
        }
        nvs_host::run_until_idle(&mut sched).expect("the loop failed");
        let behind = releaser.join().expect("the releaser does not panic");

        assert!(
            behind,
            "a request behind the compile held a pool thread, so the third could not reach it"
        );
        assert_eq!(answers.take(), vec![Ok("1".to_owned()); 3]);
        assert_eq!(
            stop_point::passed_on(MARKER, Point::Behind),
            vec![core, core],
            "a request waited behind the compile off its core"
        );
        assert_eq!(
            stop_point::passed(MARKER, Point::Check),
            1,
            "the program was compiled more than once"
        );
        let (threads, most) = nvs_host::blocking::pool_size();
        assert!(threads <= most && most == 2, "the pool grew past its bound");
    }

    /// Two requests on one core hold the two places of the request-compile gate, each compile
    /// held before its check. A third request on that core, started once both are held, waits
    /// for a place, parked on the core.
    /// Another task on the core then runs a blocking job to its end, on the third thread of the
    /// core's pool, while both compiles are still held. A request that waited for its place on a
    /// pool thread would hold that third thread.
    // covers: tools:server/nvs-serve
    #[test]
    fn a_caller_waiting_for_the_request_gate_parks_without_its_core() {
        use super::stop_point::{self, Point};
        use std::cell::RefCell;
        use std::rc::Rc;
        use std::sync::atomic::AtomicBool;
        let markers = ["parked-gate-1", "parked-gate-2", "parked-gate-3"];
        let entries: Vec<(nvs_repo::Scratch, String)> = markers
            .iter()
            .map(|marker| marked_entry(marker, marker))
            .collect();
        let compiler = Compiler::default().into_shared();
        let first = stop_point::hold(markers[0], Point::Check);
        let second = stop_point::hold(markers[1], Point::Check);
        stop_point::count(markers[2]);
        let (wake_to, wake_from) = crossbeam_channel::unbounded::<nvs_host::RemoteWake>();
        let (admit_to, admit_from) = crossbeam_channel::unbounded::<nvs_host::RemoteWake>();
        let (ran_to, ran) = crossbeam_channel::unbounded::<()>();
        let go = Arc::new(AtomicBool::new(false));
        let admitted = Arc::new(AtomicBool::new(false));
        let bound = std::time::Duration::from_secs(60);
        let releaser = {
            let (compiler, go, admitted) = (
                Arc::clone(&compiler),
                Arc::clone(&go),
                Arc::clone(&admitted),
            );
            std::thread::spawn(move || {
                let full = first.reached_within(bound) && second.reached_within(bound);
                // The third request starts only once the first two hold both places. All
                // three look their files up on the pool at once, so without this the third
                // could take a place first, and then it would never wait.
                admitted.store(true, Ordering::SeqCst);
                if let Ok(wake) = admit_from.recv_timeout(bound) {
                    let _ = wake.wake();
                }
                // The bound ends the wait in a case where the third request never waits.
                let since = std::time::Instant::now();
                while full && compiler.requested.waiting() == 0 && since.elapsed() < bound {
                    std::thread::yield_now();
                }
                let waits = full && compiler.requested.waiting() == 1;
                go.store(true, Ordering::SeqCst);
                if let Ok(wake) = wake_from.recv_timeout(bound) {
                    let _ = wake.wake();
                }
                let ran_while_held = waits && ran.recv_timeout(bound).is_ok();
                first.release();
                second.release();
                ran_while_held
            })
        };

        nvs_host::blocking::bound_this_core(3);
        let answers = Rc::new(RefCell::new(Vec::new()));
        let mut sched = nvs_host::Scheduler::new();
        let _installed =
            nvs_host::reactor::install(nvs_host::Reactor::new().expect("the OS refused a poll"));
        let mut admit_to = Some(admit_to);
        for (at, (_dir, written)) in entries.iter().enumerate() {
            let (compiler, written, answers) =
                (Arc::clone(&compiler), written.clone(), Rc::clone(&answers));
            // The third request waits to be admitted.
            let admit = (at == 2).then(|| {
                let admit_to = admit_to.take().expect("one third request");
                (admit_to, Arc::clone(&admitted))
            });
            sched.spawn(Ctx::buffered(), nvs_runtime::TaskRoot::Request, move |_| {
                if let Some((admit_to, admitted)) = admit {
                    let me = nvs_host::current_task().expect("a task runs this");
                    let wake = nvs_host::reactor::with_current(|reactor| reactor.remote_wake(me))
                        .expect("the core has a reactor");
                    let _ = admit_to.send(wake);
                    while !admitted.load(Ordering::SeqCst) {
                        let _ = nvs_host::suspend_current(nvs_host::Waiting::Parked);
                    }
                }
                let answer = compiler
                    .compiled(&written)
                    .map(|(program, _routes)| said(program));
                answers.borrow_mut().push(answer);
            });
        }
        sched.spawn(Ctx::buffered(), nvs_runtime::TaskRoot::Request, move |_| {
            let me = nvs_host::current_task().expect("a task runs this");
            let wake = nvs_host::reactor::with_current(|reactor| reactor.remote_wake(me))
                .expect("the core has a reactor");
            let _ = wake_to.send(wake);
            while !go.load(Ordering::SeqCst) {
                let _ = nvs_host::suspend_current(nvs_host::Waiting::Parked);
            }
            nvs_host::blocking::run(|| ());
            let _ = ran_to.send(());
        });
        nvs_host::run_until_idle(&mut sched).expect("the loop failed");
        let ran_while_held = releaser.join().expect("the releaser does not panic");

        assert!(
            ran_while_held,
            "the request waiting for a place held a thread of the core's pool"
        );
        assert_eq!(answers.take(), vec![Ok("1".to_owned()); 3]);
        assert_eq!(stop_point::passed(markers[2], Point::Check), 1);
        let (threads, most) = nvs_host::blocking::pool_size();
        assert!(threads <= most && most == 3, "the pool grew past its bound");
    }

    /// A program whose `autoload` resolution really probes: `Framework\Core` is
    /// declared under the *second* root, so the trace it records is a miss
    /// under `./src` and a hit under `./vendor` — which is
    /// `rule:packaging/autoload-probes-fold-into-the-cache-key`'s own example.
    /// The directory is a fresh scratch one, deleted when the guard drops,
    /// because a `src/Core.nvs` left by an earlier run is the very thing the
    /// cases below create themselves.
    fn an_autoloading_program(name: &str) -> (nvs_repo::Scratch, String) {
        let dir = nvs_repo::scratch(&format!("probe-{name}"));
        std::fs::create_dir_all(dir.join("src")).expect("the root the probe misses");
        std::fs::create_dir_all(dir.join("vendor")).expect("the root it hits");
        std::fs::write(
            dir.join("Bootstrap.nvs"),
            "<?nvs\nautoload(['./src', './vendor'], {prefix: 'Framework', code: true, routes: true, commands: true, tests: true, discoverable: true, links: true});\n",
        )
        .expect("the file declaring the map");
        std::fs::write(dir.join("vendor").join("Core.nvs"), declaring("vendor"))
            .expect("the autoloaded class, under the second root");
        std::fs::write(
            dir.join("entry.nvs"),
            "<?nvs\nrequire './Bootstrap.nvs';\nvar $app = new Framework\\Core();\necho $app->say(), \"\\n\";\n",
        )
        .expect("the entry point");
        let written = dir.join("entry.nvs").to_string_lossy().into_owned();
        (dir, written)
    }

    /// `Framework\Core`, saying which root it was found under — the one thing
    /// two copies of it under two roots differ by.
    fn declaring(root: &str) -> String {
        format!(
            "<?nvs\nnamespace Framework;\nclass Core {{ public function say(): string {{ return '{root}'; }} }}\n"
        )
    }

    #[test]
    fn a_unit_is_published_under_the_trace_its_autoload_resolution_probed() {
        // `rule:packaging/autoload-probes-fold-into-the-cache-key` from the
        // side that has to *spell* a key: the trace is produced by the very
        // compile the key exists to spare, so a resolve addresses the table
        // once with what it knows and the compile re-keys its result with what
        // it probed. A program whose trace is not empty is the only case where
        // those two keys differ, and what would break here is a second resolve
        // spelling a key nothing is under — which is a permanent recompile
        // rather than a wrong answer, hence the counter.
        let (_dir, written) = an_autoloading_program("published");

        let compiler = Compiler::default();
        let (_program, _routes) = compiler.compiled(&written).expect("the entry compiles");
        let probed = shared(&compiler.traces)
            .values()
            .next()
            .and_then(|traced| traced.current)
            .expect("one current trace")
            .1;
        assert_ne!(
            probed,
            ProbeHash::unrecorded(),
            "the miss under `./src` and the hit under `./vendor` reached no key",
        );
        let units = shared(&compiler.units);
        assert_eq!(units.len(), 1, "the claimed key outlived the published one");
        assert_eq!(
            units.keys().next().expect("one unit").probes(),
            probed,
            "the unit is not under the trace the map in front of it names",
        );
        drop(units);

        let (_again, _routes) = compiler
            .compiled(&written)
            .expect("and again, from the cache");
        assert_eq!(
            compiler.compiles.load(Ordering::Relaxed),
            1,
            "the second resolve could not spell the key the first one published",
        );
        assert_eq!(shared(&compiler.units).len(), 1);
    }

    #[test]
    fn a_file_created_where_a_probe_missed_recompiles_the_unit() {
        // `rule:packaging/autoload-probes-fold-into-the-cache-key`'s claim end
        // to end. Between the two resolves below, every file the first one
        // compiled is byte-for-byte what it was and the entry point's own
        // digest has not moved — so a table keyed on content alone would serve
        // the vendor unit forever, and the recorded miss under `./src` is the
        // only thing that says the answer was ever a question.
        // `crates/nvs-hir/src/requires.rs` pins the trace this rests on; what
        // is asked here is the cache in front of it.
        let (dir, written) = an_autoloading_program("shadowing");
        let compiler = revalidating();

        let (before, _routes) = compiler.compiled(&written).expect("the entry compiles");
        assert_eq!(said(before), "vendor\n");

        std::fs::write(dir.join("src").join("Core.nvs"), declaring("src"))
            .expect("the shadowing class, under the first root");
        compiler.revalidate();
        let (after, _routes) = compiler
            .compiled(&written)
            .expect("and again, with the shadow in place");
        assert_eq!(
            said(after),
            "src\n",
            "the unit compiled before `src/Core.nvs` existed is still being served",
        );
        assert_eq!(
            compiler.compiles.load(Ordering::Relaxed),
            2,
            "the shadow was noticed by something other than a compile",
        );
        assert_eq!(
            shared(&compiler.units).len(),
            2,
            "the table holds more than the unit in force and the one it replaced",
        );
    }

    #[test]
    fn an_edit_to_a_required_file_recompiles_the_unit_and_a_deleted_one_fails_it() {
        // `rule:config/an-edit-reaches-the-next-request-without-a-restart`'s
        // whole-program key. The entry file never changes below, so every
        // answer that moves was noticed through the trace of the files the
        // compile read — and the restore is noticed through the path the
        // failed compile looked for and did not find.
        let dir = nvs_repo::scratch("required");
        let lib = dir.join("lib.nvs");
        std::fs::write(&lib, "<?nvs\necho \"one\\n\";\n").expect("the required file");
        std::fs::write(dir.join("entry.nvs"), "<?nvs\nrequire './lib.nvs';\n")
            .expect("the entry point");
        let written = dir.join("entry.nvs").to_string_lossy().into_owned();
        let compiler = revalidating();

        let (first, _routes) = compiler.compiled(&written).expect("the entry compiles");
        assert_eq!(said(first), "one\n");

        std::fs::write(&lib, "<?nvs\necho \"two\\n\";\n").expect("the edit");
        compiler.revalidate();
        let (edited, _routes) = compiler.compiled(&written).expect("the edit compiles");
        assert_eq!(
            said(edited),
            "two\n",
            "the required file's edit was not seen"
        );

        std::fs::remove_file(&lib).expect("the deletion");
        compiler.revalidate();
        assert!(
            compiler.compiled(&written).is_err(),
            "a program whose required file is gone still compiled",
        );

        std::fs::write(&lib, "<?nvs\necho \"three\\n\";\n").expect("the restore");
        compiler.revalidate();
        let (restored, _routes) = compiler.compiled(&written).expect("the restore compiles");
        assert_eq!(said(restored), "three\n", "the restored file was not seen");
        assert_eq!(
            shared(&compiler.units).len(),
            2,
            "the table holds more than the unit in force and the one it replaced",
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_package_toml_created_or_edited_beside_the_entry_recompiles_the_unit() {
        // `rule:security/grants-are-keyed-on-a-namespace` on a server. The
        // program never changes below, so the unit it compiled to is the same
        // key each time: what moves the answer is the trace, which holds the
        // `package.toml` the compile read and each one it looked for and missed.
        let dir = nvs_repo::scratch("granted");
        std::fs::write(
            dir.join("entry.nvs"),
            "<?nvs\nnamespace Acme\\Http;\nvar $size = fn (): uint => Core\\IO::size(\"note.txt\");\necho \"ran\\n\";\n",
        )
        .expect("the entry point");
        let written = dir.join("entry.nvs").to_string_lossy().into_owned();
        let manifest = dir.join(nvs_config::grants::FILE);
        let compiler = revalidating();

        let (first, _routes) = compiler
            .compiled(&written)
            .expect("no table, so it compiles");
        assert_eq!(said(first), "ran\n");

        std::fs::write(&manifest, "[grants]\n'Acme\\Http' = []\n").expect("an empty line");
        compiler.revalidate();
        assert!(
            compiler.compiled(&written).is_err(),
            "a `package.toml` created beside the entry was not seen",
        );

        std::fs::write(&manifest, "[grants]\n'Acme\\Http' = [\"fs.read\"]\n").expect("the grant");
        compiler.revalidate();
        let (granted, _routes) = compiler.compiled(&written).expect("the grant compiles");
        assert_eq!(said(granted), "ran\n", "the edited grant line was not seen");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_reverted_edit_to_a_required_file_is_answered_without_a_compile() {
        // `rule:config/an-edit-reaches-the-next-request-without-a-restart`'s
        // reverted edit, where the entry file's digest never moves: both
        // programs have a trace under the same entry content, and the check
        // finds the older one describing the disk again.
        let dir = nvs_repo::scratch("reverted");
        let lib = dir.join("lib.nvs");
        std::fs::write(&lib, "<?nvs\necho \"one\\n\";\n").expect("the required file");
        std::fs::write(dir.join("entry.nvs"), "<?nvs\nrequire './lib.nvs';\n")
            .expect("the entry point");
        let written = dir.join("entry.nvs").to_string_lossy().into_owned();
        let compiler = revalidating();

        let (first, _routes) = compiler.compiled(&written).expect("the entry compiles");
        assert_eq!(said(first), "one\n");
        std::fs::write(&lib, "<?nvs\necho \"two, edited\\n\";\n").expect("the edit");
        compiler.revalidate();
        let (edited, _routes) = compiler.compiled(&written).expect("the edit compiles");
        assert_eq!(said(edited), "two, edited\n");

        std::fs::write(&lib, "<?nvs\necho \"one\\n\";\n").expect("the revert");
        compiler.revalidate();
        let (reverted, _routes) = compiler.compiled(&written).expect("the revert resolves");
        assert_eq!(said(reverted), "one\n", "the revert was not seen");
        assert_eq!(
            compiler.compiles.load(Ordering::Relaxed),
            2,
            "the reverted program was compiled again",
        );

        // And the edit it undid is now the unit it replaced, so redoing it is a
        // swap back.
        std::fs::write(&lib, "<?nvs\necho \"two, edited\\n\";\n").expect("the redo");
        compiler.revalidate();
        let (redone, _routes) = compiler.compiled(&written).expect("the redo resolves");
        assert_eq!(said(redone), "two, edited\n", "the redo was not seen");
        assert_eq!(
            compiler.compiles.load(Ordering::Relaxed),
            2,
            "the redone program was compiled again",
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn ten_thousand_concurrent_cold_requests_compile_the_file_exactly_once() {
        // Single-flight compilation's core requirement, asserted at the only place a
        // compile happens: ten thousand requests for one cold file, every one
        // of them created before any of them runs — `Scheduler::spawn`'s own
        // doc says nothing runs until `run` is called, so this is the widest
        // concurrency one core admits — and one compile between them.
        //
        // `[opcache]` is written at `hash`/`0s` rather than left at the
        // default, because the default answers requests 2..N from step 1
        // without looking at the file and would make this a test of the rate
        // cap. Here every request after the first re-observes the file, hashes
        // it, and is still answered out of the unit table, because on one
        // accepting core no second resolve of the path runs between an
        // observation and the write that follows it. This is the number that
        // says so, and the module doc's second known gap is what has to land
        // before it says the same thing on four cores.
        const REQUESTS: usize = 10_000;

        let entry = a_file_saying("cold", "served");
        let path = entry.to_string_lossy().into_owned();
        let compiler = std::rc::Rc::new(revalidating());
        let answered = std::rc::Rc::new(std::cell::Cell::new(0_usize));

        let mut sched = nvs_host::Scheduler::new();
        for _ in 0..REQUESTS {
            let compiler = std::rc::Rc::clone(&compiler);
            let answered = std::rc::Rc::clone(&answered);
            let path = path.clone();
            // One task per request, as `serve::run` spawns one per connection,
            // reaching the same `Rc<Compiler>` that command builds per core.
            sched.spawn(
                Ctx::new(OutputSink::Buffer(Vec::new())),
                nvs_runtime::TaskRoot::Request,
                move |_ctx| {
                    let (_program, _routes) = compiler.compiled(&path).expect("the entry compiles");
                    answered.set(answered.get() + 1);
                },
            );
        }
        let report = sched.run();

        assert_eq!(report.finished, REQUESTS, "a request never reached its end");
        assert_eq!(
            answered.get(),
            REQUESTS,
            "a request was answered with no unit"
        );
        assert_eq!(
            compiler.compiles.load(std::sync::atomic::Ordering::Relaxed),
            1,
            "the file was put through the front end more than once"
        );
        // And the table did not grow an entry per request either, which is the
        // same claim stated as what the cache holds afterwards.
        assert_eq!(shared(&compiler.units).len(), 1);
    }

    #[test]
    fn ten_thousand_concurrent_cold_requests_for_one_file_compile_it_exactly_once() {
        // The test above's claim, made about the fleet — which is the shape
        // this module's doc states it in and the only shape a served request
        // meets. One core collapses the race by construction: no second resolve
        // of a path runs between an observation and the write that follows it.
        // Here the ten thousand requests are spread over four workers sharing
        // one `Arc<Compiler>`, as `serve::run` hands every core a clone of one,
        // and every request is cold — so what holds the count at one is step
        // 3's flight rather than anything about the shape of the test.
        //
        // A worker is an OS thread driving a `Scheduler` of its own, because
        // that is what a worker is: a `Scheduler` is `!Send`, and every request
        // on it reaches the cache from that thread. The barrier is what makes
        // the requests concurrent rather than merely numerous — each worker has
        // its whole queue spawned before any worker takes a turn of one, so the
        // fleet arrives at a cold cache together.
        //
        // `[opcache]` is `hash`/`0s` for the reason the test above names: the
        // default would answer requests 2..N without looking at the file, which
        // would make this a test of the rate cap.
        const WORKERS: usize = 4;
        const PER_WORKER: usize = 2_500;

        let entry = a_file_saying("fleet-cold", "served");
        let path = entry.to_string_lossy().into_owned();
        let compiler = Arc::new(revalidating());
        let answered = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let ready = std::sync::Barrier::new(WORKERS);

        let finished: usize = std::thread::scope(|fleet| {
            let workers: Vec<_> = (0..WORKERS)
                .map(|_| {
                    fleet.spawn(|| {
                        let mut sched = nvs_host::Scheduler::new();
                        for _ in 0..PER_WORKER {
                            let compiler = Arc::clone(&compiler);
                            let answered = Arc::clone(&answered);
                            let path = path.clone();
                            sched.spawn(
                                Ctx::new(OutputSink::Buffer(Vec::new())),
                                nvs_runtime::TaskRoot::Request,
                                move |_ctx| {
                                    let (_program, _routes) =
                                        compiler.compiled(&path).expect("the entry compiles");
                                    answered.fetch_add(1, Ordering::Relaxed);
                                },
                            );
                        }
                        ready.wait();
                        sched.run().finished
                    })
                })
                .collect();
            workers
                .into_iter()
                .map(|worker| worker.join().expect("a worker ran its queue"))
                .sum()
        });

        assert_eq!(
            finished,
            WORKERS * PER_WORKER,
            "a request never reached its end"
        );
        assert_eq!(
            answered.load(Ordering::Relaxed),
            WORKERS * PER_WORKER,
            "a request was answered with no unit"
        );
        assert_eq!(
            compiler.compiles.load(Ordering::Relaxed),
            1,
            "a worker put the file through the front end for itself"
        );
        // And what the fleet holds afterwards is one entry rather than one per
        // worker: the flight they waited behind was replaced by the unit every
        // one of them was answered with.
        assert_eq!(shared(&compiler.units).len(), 1);
    }

    #[test]
    fn a_compiled_unit_is_read_by_every_core_through_one_arc() {
        // The same "compile exactly once" claim as the test above, stated
        // about the fleet rather than about one core, and the half a
        // scheduler cannot state: the readers here are real OS threads, and
        // what each of them is handed is a clone of the *one* published
        // `Arc<Compiled>` rather than a unit of its own.
        //
        // The compile is warmed on this thread first, deliberately. Four cold
        // resolves racing would be a test of the flight step 3 puts them behind
        // — which is the test above — rather than of the publishing this one is
        // about.
        const CORES: usize = 4;

        let entry = a_file_saying("one-arc", "served");
        let path = entry.to_string_lossy().into_owned();
        let compiler = Arc::new(revalidating());
        let (warm, _routes) = compiler.compiled(&path).expect("the entry compiles");
        // Dropped so that every reference counted below belongs to a core.
        drop(warm);

        // Two barriers rather than a join, because the count being asserted
        // is only true while the readers are still holding what they read: a
        // thread that has already returned has dropped its clone.
        let holding = std::sync::Barrier::new(CORES + 1);
        let releasing = std::sync::Barrier::new(CORES + 1);
        std::thread::scope(|cores| {
            for _ in 0..CORES {
                cores.spawn(|| {
                    let (program, _routes) = compiler.compiled(&path).expect("the entry compiles");
                    holding.wait();
                    releasing.wait();
                    drop(program);
                });
            }

            holding.wait();
            let units = shared(&compiler.units);
            let CompileState::Ready(published) = units.values().next().expect("one entry") else {
                panic!("the published entry is a failure");
            };
            assert_eq!(
                Arc::strong_count(published),
                CORES + 1,
                "a core is holding something other than the published entry"
            );
            // And the unit inside it is one allocation, referenced by that
            // one entry: this is what "through one arc" means, and it is the
            // number that would be `CORES` if each core had compiled its own.
            assert_eq!(
                Arc::strong_count(&published.unit),
                1,
                "the published unit exists more than once"
            );
            drop(units);
            releasing.wait();
        });

        assert_eq!(
            compiler.compiles.load(Ordering::Relaxed),
            1,
            "a core put the file through the front end for itself"
        );
    }

    #[test]
    fn a_reader_holding_the_old_unit_keeps_answering_until_it_drops_it() {
        // `rule:config/an-edit-reaches-the-next-request-without-a-restart`'s
        // step 4 seen from a core that resolved *before* two swaps. The table
        // keeps the unit in force and the one it replaced, so [`record`]'s
        // sweep takes the first generation out when the third is published,
        // and the only thing keeping that reader's pages mapped is the `Arc`
        // its own [`Program`] carries — and the counts below are that sentence
        // as a number, rather than an argument from the program having run.
        let path = a_file_saying("outlives", "one");
        let written = path.to_string_lossy().into_owned();
        let compiler = Arc::new(revalidating());

        // The published entry, cloned out while it is still reachable: once
        // the edit lands there is no route back to it through the cache, which
        // is the whole of what is being asserted.
        let (warm, _routes) = compiler.compiled(&written).expect("the entry compiles");
        let old = {
            let units = shared(&compiler.units);
            let CompileState::Ready(published) = units.values().next().expect("one entry") else {
                panic!("the published entry is a failure");
            };
            Arc::clone(published)
        };
        // Dropped so that every reference counted below belongs to a reader.
        drop(warm);

        // Two barriers for the reason the test above has two: the reader has
        // to be holding what it resolved while the edit is published, and it
        // has to still be holding it afterwards.
        let resolved = std::sync::Barrier::new(2);
        let swapped = std::sync::Barrier::new(2);
        std::thread::scope(|cores| {
            cores.spawn(|| {
                let (program, _routes) = compiler.compiled(&written).expect("the entry compiles");
                resolved.wait();
                swapped.wait();
                assert_eq!(
                    said(program),
                    "one\n",
                    "a reader was overtaken by an edit it never resolved"
                );
            });

            resolved.wait();
            path.say("two");
            compiler.revalidate();
            let (between, _routes) = compiler
                .compiled(&written)
                .expect("the edited entry compiles");
            drop(between);
            path.say("three");
            compiler.revalidate();
            let (after, _routes) = compiler
                .compiled(&written)
                .expect("the edited entry compiles again");
            let held = shared(&compiler.units).len();
            let holders = Arc::strong_count(&old);
            // Released before asserting, so a failure below cannot leave the
            // reader waiting on the barrier for ever.
            swapped.wait();
            drop(after);
            assert_eq!(
                held, 2,
                "the table holds more than the unit in force and the one it replaced"
            );
            assert_eq!(
                holders, 2,
                "the old unit is held by something other than its reader and this test"
            );
        });

        // The reader has returned, so its clone is gone and the last hold on
        // the old unit is this test's own: nothing in the cache outlived it.
        assert_eq!(
            Arc::strong_count(&old),
            1,
            "the old unit is still held after its last reader dropped it"
        );
    }

    #[test]
    fn units_held_stay_bounded_after_two_hundred_edits() {
        // `rule:config/an-edit-reaches-the-next-request-without-a-restart`'s
        // last paragraph: the table keeps, per path, the unit in force and the
        // one it replaced, so what it holds is in proportion to entry files and
        // never to edits. Every edit below is a content the table has not seen,
        // so each one is compiled and published, and each publish is a sweep.
        // The bound is asserted after every edit, so a table that grows with
        // edits fails within the first few of them: the count only has to be
        // well past two, and a larger one buys nothing but compile time.
        // The artifact cache is off, so the run leaves no file behind it.
        use nvs_config::tree::{Config, Opcache, Setting};
        const EDITS: u64 = 200;
        let dir = nvs_repo::scratch("bounded");
        let lib = dir.join("lib.nvs");
        std::fs::write(&lib, "<?nvs\necho \"0\";\n").expect("the required file");
        std::fs::write(dir.join("entry.nvs"), "<?nvs\nrequire './lib.nvs';\n")
            .expect("the entry point");
        let written = dir.join("entry.nvs").to_string_lossy().into_owned();
        let compiler = Compiler::new(&Config {
            opcache: Some(Opcache {
                validate: Some(Setting::Text("hash".to_owned())),
                revalidate_freq: Some(Setting::Text("0s".to_owned())),
                settle: Some(Setting::Text("0s".to_owned())),
                file_cache: Some(false),
                ..Opcache::default()
            }),
            ..Config::default()
        });

        let (first, _routes) = compiler.compiled(&written).expect("the entry compiles");
        for edit in 1..=EDITS {
            std::fs::write(&lib, format!("<?nvs\necho \"{edit}\";\n")).expect("the edit");
            compiler.revalidate();
            assert!(
                compiler.held() <= 2,
                "after edit {edit} the table holds {} units",
                compiler.held()
            );
        }
        let (last, _routes) = compiler.compiled(&written).expect("the last edit compiles");
        assert_eq!(
            said(last),
            EDITS.to_string(),
            "the last edit was not swapped in"
        );
        assert_eq!(
            compiler.compiles.load(Ordering::Relaxed),
            EDITS + 1,
            "an edit was answered without its own compile"
        );
        assert_eq!(
            shared(&compiler.paths).len(),
            1,
            "one path holds more than one pointer"
        );
        let traces: usize = shared(&compiler.traces)
            .values()
            .map(|traced| traced.traces.len())
            .sum();
        assert!(traces <= 2, "the trace table holds {traces} traces");
        // A request that resolved before the first edit still holds its unit,
        // which the table let go of long ago.
        assert_eq!(
            said(first),
            "0",
            "an old unit did not outlive the table's hold on it"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_revalidation_that_wins_publishes_and_readers_never_block_on_a_compile() {
        // The two halves of `rule:config/an-edit-reaches-the-next-request-without-a-restart`'s
        // step 4 that only a fleet has a spelling for: the revalidation that
        // wins the compare moves the pointer, and the cores serving requests
        // meanwhile are answered *throughout* it.
        // `no_request_stalls_while_the_file_is_compiled` states the second half
        // on one core, where a stall is a resume; here it is a thread. The test
        // holds the edit's compile before its lowering, so that compile stays
        // in flight until every reader
        // has been answered twice more. A reader that waited for the compile is
        // never answered, and the test hangs. Nothing here waits on time, so a
        // reader the OS schedules late under load only makes the test slower.
        //
        // The readers resolve a path nobody edits, deliberately. A reader
        // landing on the edited one would wait behind step 3's flight for the
        // revalidation's own compile, and that is a test of the wait rather
        // than of the publish.
        use super::stop_point::{self, Point};
        const READERS: usize = 3;
        const MARKER: &str = "winner-swap-edit";

        let read = a_file_saying("winner-read", "one");
        let reading = read.to_string_lossy().into_owned();
        let swap = a_file_saying("winner-swap", "one");
        let swapping = swap.to_string_lossy().into_owned();
        let compiler = Arc::new(revalidating());

        // Both warm first, so that what races below is a revalidation against
        // readers rather than two cold compiles against each other.
        let (warm_read, _routes) = compiler
            .compiled(&reading)
            .expect("the read entry compiles");
        drop(warm_read);
        let (warm_swap, _routes) = compiler
            .compiled(&swapping)
            .expect("the swapped entry compiles");
        drop(warm_swap);
        let before = shared(&compiler.paths)[&*swap].unit.content;

        let started = std::sync::Barrier::new(READERS + 1);
        let published = std::sync::atomic::AtomicBool::new(false);
        let answers: Vec<std::sync::atomic::AtomicUsize> = (0..READERS)
            .map(|_| std::sync::atomic::AtomicUsize::new(0))
            .collect();
        std::thread::scope(|cores| {
            let (started, published, compiler, reading) =
                (&started, &published, &compiler, &reading);
            let readers: Vec<_> = answers
                .iter()
                .map(|count| {
                    cores.spawn(move || {
                        started.wait();
                        while !published.load(Ordering::Acquire) {
                            let (program, _routes) =
                                compiler.compiled(reading).expect("the read entry compiles");
                            count.fetch_add(1, Ordering::Release);
                            drop(program);
                        }
                    })
                })
                .collect();

            // The edit, made while every reader is already looping. Its compile
            // stops at the point this thread holds.
            started.wait();
            let held = stop_point::hold(MARKER, Point::Lower);
            let editor = cores.spawn(|| {
                swap.run(&format!("// {MARKER}\n{}", echoing("two")));
                compiler.revalidate();
                let (after, _routes) = compiler
                    .compiled(&swapping)
                    .expect("the edited entry compiles");
                said(after)
            });
            held.reached();
            // The compile has started and cannot end before the release.
            let marks: Vec<usize> = answers
                .iter()
                .map(|count| count.load(Ordering::Acquire))
                .collect();
            while answers
                .iter()
                .zip(&marks)
                .any(|(count, mark)| count.load(Ordering::Acquire) < mark + 2)
            {
                std::thread::yield_now();
            }
            held.release();
            let after = editor.join().expect("the edit finished");
            published.store(true, Ordering::Release);

            for reader in readers {
                reader.join().expect("a reader finished");
            }
            assert_eq!(
                after, "two\n",
                "the revalidation that won published something else"
            );
        });

        assert_ne!(
            shared(&compiler.paths)[&*swap].unit.content,
            before,
            "the revalidation won the compare and did not publish"
        );
        assert_eq!(
            shared(&compiler.units).len(),
            3,
            "the read path's unit, and the swapped path's unit in force and the one it replaced"
        );
        // Three compiles: the two warm-ups and the edit. A reader that had been
        // made to wait for the compile would have gone back to the table
        // afterwards; one that had gone through the front end for itself would
        // be counted here.
        assert_eq!(
            compiler.compiles.load(Ordering::Relaxed),
            3,
            "a reader put something through the front end of its own"
        );
        // And the path they were reading is untouched by the swap beside it.
        let (still, _routes) = compiler
            .compiled(&reading)
            .expect("the read entry compiles");
        assert_eq!(said(still), "one\n");
    }

    #[test]
    fn a_stale_revalidation_does_not_overwrite_a_fresher_published_one() {
        // Step 4's compare, driven at [`Compiler::advance`] because that is
        // the one place two revalidations of a path can be *ordered* rather
        // than raced: a resolve that observed the file before the edit is
        // exactly a caller arriving with a `since` the pointer has moved past,
        // and threads could only reproduce that by winning a coin toss.
        let path = a_file_saying("stale", "one");
        let written = path.to_string_lossy().into_owned();
        let compiler = revalidating();
        let (first, _routes) = compiler.compiled(&written).expect("the entry compiles");
        drop(first);
        let stale_unit = shared(&compiler.paths)[&*path].unit;
        let stale = stale_unit.content;

        path.say("two");
        compiler.revalidate();
        let (second, _routes) = compiler
            .compiled(&written)
            .expect("the edited entry compiles");
        drop(second);
        let fresher = shared(&compiler.paths)[&*path].unit.content;
        assert_ne!(stale, fresher, "the edit never reached the pointer");

        // The slower revalidation, landing after the one that overtook it. It
        // compiled content this table already holds, so it is answered either
        // way; what it must not do is name that content as the path's current
        // one a second time.
        let observed = super::Observed {
            content_hash: stale,
            stamp: None,
            files: nvs_diagnostics::work::FileWork::default(),
            swept: None,
            confirmed: nvs_lsp::graph::Confirmed::new(),
            outside_held: false,
            known: super::Known::default(),
        };
        assert!(
            !compiler.advance(&path, &observed, stale_unit, Some(stale)),
            "a revalidation that observed the file first won step 4 by finishing last"
        );
        assert_eq!(
            shared(&compiler.paths)[&*path].unit.content,
            fresher,
            "the published content was rolled back to what a slower resolve saw"
        );

        // And the next resolve starts from the fresher pointer, which is the
        // whole of what step 4 is for.
        let (after, _routes) = compiler.compiled(&written).expect("the entry compiles");
        assert_eq!(said(after), "two\n");
    }

    #[test]
    fn a_revalidation_that_fails_to_compile_fails_only_the_requests_that_resolve_it_afterwards() {
        // `rule:config/a-broken-edit-fails-the-requests-that-resolve-it`'s
        // first paragraph, over the three things it decides at once: the
        // caller that resolves the broken content is handed the failure as
        // ordinary checked-return data, the path's pointer is left naming the
        // content that compiled, and the request already holding the last good
        // unit runs to completion regardless
        // (`rule:config/a-request-keeps-the-unit-it-resolved`).
        //
        // A resolve answers from the pointer without looking at the file, so
        // the check that reaches the edit is [`Compiler::revalidate`], run by
        // hand where a server runs it on [`watch`]'s thread.
        let path = a_file_saying("broken-edit", "one");
        let written = path.to_string_lossy().into_owned();
        let compiler = revalidating();

        let (running, _routes) = compiler.compiled(&written).expect("the entry compiles");
        let good = shared(&compiler.paths)[&*path].unit.content;

        // The edit that does not parse, and the resolve that reaches it. What
        // comes back is a message rather than a panic or a stale unit, which
        // is the rule's "fail loudly".
        path.run("echo \"one\" \"two\";");
        compiler.revalidate();
        let Err(refusal) = compiler.compiled(&written) else {
            panic!("a file that does not parse was handed back as a program");
        };
        assert!(
            refusal.contains("could not be compiled"),
            "unhelpful refusal: {refusal}"
        );
        assert_eq!(
            compiler.compiles.load(Ordering::Relaxed),
            2,
            "the broken content never reached the front end"
        );

        // Step 4 never ran, so the path still resolves to the content that
        // compiled — and [`Compiler::record`]'s `keep` is why that unit is
        // still in the table beside the failure rather than swept by it.
        assert_eq!(
            shared(&compiler.paths)[&*path].unit.content,
            good,
            "a broken edit moved the pointer"
        );
        assert_eq!(
            shared(&compiler.units).len(),
            2,
            "the unit still in force, and the failure the next resolve of that content is owed"
        );

        // The request that resolved before the edit is unaffected by it: it
        // holds its own unit and the file behind it is not read again.
        assert_eq!(said(running), "one\n");

        // And a repair reaches the next resolve on the same terms the break
        // did, nothing about the failure being sticky past its own content key.
        path.say("two");
        compiler.revalidate();
        let (repaired, _routes) = compiler
            .compiled(&written)
            .expect("the repaired entry compiles");
        assert_eq!(said(repaired), "two\n");
        assert_ne!(
            shared(&compiler.paths)[&*path].unit.content,
            good,
            "the repair never reached the pointer"
        );
    }

    #[test]
    fn a_storm_against_a_broken_file_costs_one_compile_and_one_rendering_of_its_spans() {
        // The same rule's cost claim, in the shape only a fleet has a spelling
        // for: every request after the first lands on the same `UnitKey` and
        // is answered from the table, so the break is compiled — and its spans
        // rendered — once however many requests arrive against it.
        // [`Compiler::compiles`] is what says so, because it counts a compile
        // that failed and the front end it counts is the half that renders.
        const WORKERS: usize = 4;
        const PER_WORKER: usize = 500;

        let entry = a_file_saying("broken-storm", "served");
        let path = entry.to_string_lossy().into_owned();
        let compiler = Arc::new(revalidating());

        // Warmed first, so what the storm meets is a break in a file this
        // cache already serves rather than a cold path that never compiled.
        let (warm, _routes) = compiler.compiled(&path).expect("the entry compiles");
        let good = shared(&compiler.paths)[&*entry].unit.content;
        drop(warm);
        entry.run("echo \"one\" \"two\";");
        compiler.revalidate();

        let refused = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let ready = std::sync::Barrier::new(WORKERS);
        let finished: usize = std::thread::scope(|fleet| {
            let workers: Vec<_> = (0..WORKERS)
                .map(|_| {
                    fleet.spawn(|| {
                        let mut sched = nvs_host::Scheduler::new();
                        for _ in 0..PER_WORKER {
                            let compiler = Arc::clone(&compiler);
                            let refused = Arc::clone(&refused);
                            let path = path.clone();
                            sched.spawn(
                                Ctx::new(OutputSink::Buffer(Vec::new())),
                                nvs_runtime::TaskRoot::Request,
                                move |_ctx| {
                                    if compiler.compiled(&path).is_err() {
                                        refused.fetch_add(1, Ordering::Relaxed);
                                    }
                                },
                            );
                        }
                        ready.wait();
                        sched.run().finished
                    })
                })
                .collect();
            workers
                .into_iter()
                .map(|worker| worker.join().expect("a worker ran its queue"))
                .sum()
        });

        assert_eq!(
            finished,
            WORKERS * PER_WORKER,
            "a request never reached its end"
        );
        assert_eq!(
            refused.load(Ordering::Relaxed),
            WORKERS * PER_WORKER,
            "a request resolving the broken content was answered with a unit"
        );
        assert_eq!(
            compiler.compiles.load(Ordering::Relaxed),
            2,
            "the storm put the same break through the front end more than once"
        );
        assert_eq!(
            shared(&compiler.paths)[&*entry].unit.content,
            good,
            "the storm moved the pointer off the content that compiled"
        );
    }

    #[test]
    fn a_compile_that_panics_is_not_compiled_again_until_its_content_changes() {
        const MARKER: &str = "panics-in-the-compiler-for-this-test";
        super::panic_failpoint::arm(MARKER);
        let entry = a_file_saying("compile-panics", "served");
        let path = entry.to_string_lossy().into_owned();
        let compiler = revalidating();
        let (warm, _routes) = compiler.compiled(&path).expect("the entry compiles");
        drop(warm);
        assert_eq!(compiler.compiles.load(Ordering::Relaxed), 1);

        entry.say(MARKER);
        for pass in 1..=3 {
            compiler.revalidate();
            let failed = compiler
                .compiled(&path)
                .err()
                .unwrap_or_else(|| panic!("pass {pass}: the content that panics was served"));
            assert!(
                failed.contains("internal error"),
                "pass {pass}: the failure does not say the compiler stopped: {failed}"
            );
        }
        assert_eq!(
            compiler.compiles.load(Ordering::Relaxed),
            2,
            "the content that panics was compiled again"
        );

        entry.say("fixed");
        compiler.revalidate();
        let (fixed, _routes) = compiler.compiled(&path).expect("the fixed entry compiles");
        drop(fixed);
        assert_eq!(
            compiler.compiles.load(Ordering::Relaxed),
            3,
            "the fixed content was not compiled once"
        );
    }

    #[test]
    fn the_compile_counter_counts_compiles_and_not_cores() {
        // [`Compiler::compiles`]'s own claim, which is what single-flight
        // compilation's "compiles it exactly once" is asserted against: one counter per
        // cache rather than one per worker. Two contents move it twice; any
        // number of cores reading either of them does not move it at all.
        const CORES: usize = 4;

        let path = a_file_saying("counted", "one");
        let written = path.to_string_lossy().into_owned();
        let compiler = Arc::new(revalidating());

        let (warm, _routes) = compiler.compiled(&written).expect("the entry compiles");
        drop(warm);
        assert_eq!(compiler.compiles.load(Ordering::Relaxed), 1);

        // The cores resolve warm on purpose: four *cold* resolves racing would
        // be counting the flight they wait behind, which has its own test,
        // rather than this claim about what moves the counter at all.
        let read_by_every_core = || {
            std::thread::scope(|cores| {
                for _ in 0..CORES {
                    cores.spawn(|| {
                        let (_program, _routes) =
                            compiler.compiled(&written).expect("the entry compiles");
                    });
                }
            });
        };

        read_by_every_core();
        assert_eq!(
            compiler.compiles.load(Ordering::Relaxed),
            1,
            "a core reading the published unit was counted as a compile"
        );

        // A second content is a second compile: the number moves with what was
        // put through the front end, and it stays where it is however many
        // cores then read the result.
        path.say("two");
        compiler.revalidate();
        let (edited, _routes) = compiler
            .compiled(&written)
            .expect("the edited entry compiles");
        drop(edited);
        assert_eq!(
            compiler.compiles.load(Ordering::Relaxed),
            2,
            "a new content reached the front end without being counted"
        );

        read_by_every_core();
        assert_eq!(
            compiler.compiles.load(Ordering::Relaxed),
            2,
            "a core reading the swapped-in unit was counted as a compile"
        );
    }

    #[test]
    fn no_request_stalls_while_the_file_is_compiled() {
        // The other half of single-flight compilation's core requirement, and the half
        // the number above cannot state: compiling once is worth nothing if
        // the other requests paid for it by waiting.
        //
        // On one core a stall has exactly one shape — a suspension. A request
        // made to wait for a compile in flight would have to give the core
        // back and be resumed once the unit existed, and `RunReport::resumes`
        // counts precisely that: a task that runs from its first turn to its
        // end without ever yielding costs one resume, and every wait costs
        // another. So `resumes == REQUESTS` is "nobody waited", asserted rather
        // than argued from what step 3 does.
        //
        // It stays true now that step 3 has a flight to wait behind, and this
        // is why: on one accepting core no second resolve of a path runs
        // between an observation and the write that follows it, so the flight
        // is never contended and the wait it exists for is one only a second
        // worker can reach. That wait is a thread block rather than a
        // suspension in any case, so it could never show up in this count —
        // `ten_thousand_concurrent_cold_requests_for_one_file_compile_it_exactly_once`
        // is where it is asserted instead.
        const REQUESTS: usize = 64;

        let entry = a_file_saying("unstalled", "served");
        let path = entry.to_string_lossy().into_owned();
        let compiler = std::rc::Rc::new(revalidating());
        let held: std::rc::Rc<std::cell::RefCell<Vec<Program>>> =
            std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));

        let mut sched = nvs_host::Scheduler::new();
        for _ in 0..REQUESTS {
            let compiler = std::rc::Rc::clone(&compiler);
            let held = std::rc::Rc::clone(&held);
            let path = path.clone();
            sched.spawn(
                Ctx::new(OutputSink::Buffer(Vec::new())),
                nvs_runtime::TaskRoot::Request,
                move |_ctx| {
                    let (program, _routes) = compiler.compiled(&path).expect("the entry compiles");
                    held.borrow_mut().push(program);
                },
            );
        }
        let report = sched.run();

        assert_eq!(report.finished, REQUESTS, "a request never reached its end");
        assert_eq!(report.parked, 0, "a request was left parked on the compile");
        assert_eq!(
            report.resumes, REQUESTS,
            "a request gave the core back and was resumed, which is the stall"
        );
        assert_eq!(
            compiler.compiles.load(std::sync::atomic::Ordering::Relaxed),
            1
        );
        // And what the requests that did not compile were handed is the unit,
        // not a placeholder waiting to be filled in: every one of them runs.
        assert_eq!(held.borrow().len(), REQUESTS);
        for program in held.borrow_mut().drain(..) {
            assert_eq!(said(program), "served\n");
        }
    }

    #[test]
    fn a_path_that_is_not_a_program_is_refused_with_a_message_rather_than_a_panic() {
        let compiler = Compiler::default();
        let Err(refusal) =
            compiler.resolve(&from_root("examples/isolate/there-is-no-such-file.nvs"))
        else {
            panic!("nothing to compile, so nothing to hand back");
        };
        assert!(
            refusal.contains("could not be compiled"),
            "unhelpful refusal: {refusal}"
        );
    }

    #[test]
    fn an_open_connection_keeps_its_compiled_unit_across_an_edit() {
        // `rule:concurrency/connection-bounds-are-finite`'s second bullet, first half — asserted at the cache the
        // bullet is a statement about. A connection isolate's hold on its code
        // *is* the [`Program`] a resolve handed it (`nvs_host::Isolate` runs
        // one), and `nvs serve` resolves per request through this compiler, so
        // an edit reaches a connection only if it reaches this table. What
        // cannot be driven from here is the socket: `serve::run` is an
        // `ExitCode` entry point over one accept loop, so the second
        // connection the bullet compares against has no spelling in a unit
        // test of this crate.
        let path = a_file_saying("keeps", "one");
        let compiler = revalidating();
        let (open, _) = compiler
            .compiled(&path.to_string_lossy())
            .expect("the entry compiles");

        // The edit, and a resolve after it — a new connection's, which is what
        // makes this a test of the swap rather than of a cache nobody touched.
        path.say("two");
        compiler.revalidate();
        let (_swapped, _) = compiler
            .compiled(&path.to_string_lossy())
            .expect("the edited entry compiles");

        let completion = run_program(open);
        assert!(completion.ok, "error: {:?}", completion.error);
        assert_eq!(
            String::from_utf8_lossy(&completion.output.to_bytes()),
            "one\n"
        );
    }

    /// Runs a request for `path` through `compiler` on a core of its own, so
    /// the test thread can drive the debug session while the request is
    /// stopped. The handle gives what the request printed.
    fn serve_on_a_core(
        compiler: &Arc<Compiler>,
        path: &std::path::Path,
    ) -> std::thread::JoinHandle<String> {
        let compiler = Arc::clone(compiler);
        let path = path.to_string_lossy().into_owned();
        std::thread::spawn(move || {
            let (program, _) = compiler.compiled(&path).expect("the entry compiles");
            let completion = run_serving(program);
            assert!(completion.ok, "error: {:?}", completion.error);
            String::from_utf8_lossy(&completion.output.to_bytes()).into_owned()
        })
    }

    #[test]
    fn a_breakpoint_outlives_an_edit_and_a_stopped_request_finishes_on_its_own_unit() {
        use nvs_host::debug::{BreakpointSpec, Debugger, Stop, StopReason};

        // A guard against a hang, never a wait for something to happen.
        const HANG: std::time::Duration = std::time::Duration::from_secs(60);
        let next = |stops: &crossbeam_channel::Receiver<Stop>| {
            stops
                .recv_timeout(HANG)
                .expect("the request did not stop at its breakpoint")
        };
        // The script frame's line and its `$total`.
        let seen = |stop: &Stop| {
            let frame = stop.frames.last().expect("a stop has the script frame");
            let total = frame
                .variables
                .iter()
                .find(|variable| variable.name == "total")
                .map(|variable| variable.value.clone());
            (frame.at.as_ref().map(|at| at.line), total)
        };
        let int = |n| Some(nvs_runtime::record::node(Value::int(n)));

        let path = a_file_running(
            "debug-edit",
            "int $price = 4;\nint $total = $price * 3;\necho $total, \"\\n\";\necho \"done\\n\";",
        );
        let file = crate::dap::file_key(&path.to_string_lossy());
        let (debugger, stops) = Debugger::new();
        let compiler = Arc::new(Compiler::debugging(
            &checking_config("hash", "0s"),
            debugger.clone(),
        ));
        debugger.set_breakpoints(&file, &BreakpointSpec::lines(&[4, 5]));

        let old = serve_on_a_core(&compiler, &path);
        let stop = next(&stops);
        assert_eq!(stop.reason, StopReason::Breakpoint);
        assert_eq!(seen(&stop), (Some(4), int(12)));

        // The edit, while the request is stopped: a new price, and no line 5.
        path.run("int $price = 5;\nint $total = $price * 3;\necho $total, \"\\n\";");
        compiler.revalidate();
        assert_eq!(compiler.compiles.load(Ordering::Relaxed), 2);

        // The stopped request runs on its own unit, whose line 5 still stops.
        debugger.resume();
        assert_eq!(seen(&next(&stops)).0, Some(5));
        debugger.resume();
        assert_eq!(old.join().expect("the old request ended"), "12\ndone\n");

        // The next request runs the new unit and stops at the same line.
        let new = serve_on_a_core(&compiler, &path);
        assert_eq!(seen(&next(&stops)), (Some(4), int(15)));
        debugger.resume();
        assert_eq!(new.join().expect("the new request ended"), "15\n");

        let resolved = debugger.set_breakpoints(&file, &BreakpointSpec::lines(&[4, 5]));
        assert_eq!(
            resolved.iter().map(|b| b.verified).collect::<Vec<_>>(),
            [true, false],
            "line 5 has no statement in the new unit"
        );
    }

    #[test]
    fn a_connection_opened_after_the_swap_runs_the_new_unit() {
        // The other half of the bullet, over the same fixture: what a resolve
        // taken after the edits hands back is the *new* unit. The length
        // assertion is `rule:config/an-edit-reaches-the-next-request-without-a-restart`'s
        // own accounting — the table keeps the unit in force and the one it
        // replaced, rather than growing an entry per edit — and it holds while
        // the program resolved before the edits is still alive, because that
        // one's pages are kept by its own `Arc` (`script`'s module doc).
        let path = a_file_saying("swaps", "one");
        let compiler = revalidating();
        let (before, _) = compiler
            .compiled(&path.to_string_lossy())
            .expect("the entry compiles");

        path.say("two");
        compiler.revalidate();
        let (between, _) = compiler
            .compiled(&path.to_string_lossy())
            .expect("the edited entry compiles");
        drop(between);
        path.say("three");
        compiler.revalidate();
        let (after, _) = compiler
            .compiled(&path.to_string_lossy())
            .expect("the edited entry compiles again");

        let completion = run_program(after);
        assert!(completion.ok, "error: {:?}", completion.error);
        assert_eq!(
            String::from_utf8_lossy(&completion.output.to_bytes()),
            "three\n"
        );
        assert_eq!(shared(&compiler.units).len(), 2);
        drop(before);
    }

    #[test]
    fn a_swap_never_blocks_a_request_serving_core() {
        // `rule:config/an-edit-reaches-the-next-request-without-a-restart`: the
        // swap is the background check's, and a serving core only reads the
        // pointer it moved. The caller that proves the core is free is a
        // program already in flight, because its `spawn script` re-enters this
        // resolver from inside the very run a held guard would have to span.
        let child = a_file_saying("in-flight", "one");
        let compiler = revalidating();
        let (holding, _) = compiler
            .compiled(&child.to_string_lossy())
            .expect("the child compiles");
        let before = shared(&compiler.paths)[&*child].unit.content;

        // The edit, the check that swaps it in, and the request after it: this
        // parent resolves the edited path mid-run, through the seam `spawn
        // script` lowers to.
        child.say("two");
        compiler.revalidate();
        let parent = a_file_running(
            "serving",
            &format!(
                "var $swapped = spawn script '{}';\necho \"served\", \"\\n\";",
                written(&child)
            ),
        );
        let (running, _) = compiler
            .compiled(&parent.to_string_lossy())
            .expect("the parent compiles");
        let completion = scoped(&compiler, || run_serving(running));

        // The core served its own request through the swap, the swap published
        // — step 4's pointer write happened underneath a running program — and
        // the unit that program was handed before the edit is untouched, which
        // is the same paragraph's first half.
        assert!(completion.ok, "error: {:?}", completion.error);
        assert_eq!(
            String::from_utf8_lossy(&completion.output.to_bytes()),
            "served\n"
        );
        assert_ne!(
            shared(&compiler.paths)[&*child].unit.content,
            before,
            "the swap did not publish"
        );
        assert_eq!(said(holding), "one\n");
    }

    /// A watch with no `also` starts its thread with the first compiled path,
    /// and a dropped one stops it.
    #[test]
    fn a_watch_with_nothing_to_check_starts_no_thread_until_a_path_compiles() {
        let path = a_file_saying("first-pointer", "one");
        let compiler = Arc::new(revalidating());
        let watching = super::watch(&compiler, None);
        let started = |watching: &super::Watch| watching.stop.0.lock().thread.is_some();
        let before = started(&watching);
        let _unit = compiler
            .compiled(&path.to_string_lossy())
            .expect("the entry compiles");
        let after = started(&watching);
        drop(watching);
        assert!(!before, "a watch with nothing to check started its thread");
        assert!(after, "the first compiled path started no thread");
    }

    #[test]
    fn revalidation_is_lazy_and_rate_capped() {
        // `rule:config/an-edit-reaches-the-next-request-without-a-restart`: no
        // request looks at the file, and the background check is what does.
        // What a resolve hands back is what the last look observed, so an edit
        // between two resolves says whether the second one looked.
        // `many_resolves_between_two_checks_look_at_no_file` counts the looks.
        //
        // `revalidate_freq` is zero, which is the setting that made every
        // resolve look while the check ran inside it.
        let path = a_file_saying("lazy", "one");
        let compiler = revalidating();
        let (before, _) = compiler
            .compiled(&path.to_string_lossy())
            .expect("the entry compiles");
        path.say("two");
        let (unlooked, _) = compiler
            .compiled(&path.to_string_lossy())
            .expect("the entry resolves again");
        assert_eq!(said(before), "one\n");
        assert_eq!(said(unlooked), "one\n", "a resolve read the file");
        assert_eq!(compiler.compiles.load(Ordering::Relaxed), 1);

        // The check sees the edit, and compiles it before any request asks.
        compiler.revalidate();
        assert_eq!(
            compiler.compiles.load(Ordering::Relaxed),
            2,
            "the check did not compile the edit"
        );
        let (checked, _) = compiler
            .compiled(&path.to_string_lossy())
            .expect("the edited entry resolves");
        assert_eq!(said(checked), "two\n", "the check did not swap the edit in");
        assert_eq!(compiler.compiles.load(Ordering::Relaxed), 2);
    }

    #[test]
    fn many_resolves_between_two_checks_look_at_no_file() {
        // `rule:config/an-edit-reaches-the-next-request-without-a-restart`: no
        // request makes a file-system call to revalidate. Every look this
        // resolver takes at the disk writes a footprint line, a `stat` through
        // `stamp_of` and a read through `observe` and `unmoved`, and
        // `nvs_footprint::capture` keeps each line each time it is written.
        // So the lines are the count of file-system calls.
        //
        // `mtime` with `revalidate_freq` zero is the setting under which a
        // resolve that checked would check the most often.
        let path = a_file_saying("no-stat-per-request", "one");
        let compiler = checking("mtime", "0s");
        let entry = path.to_string_lossy().into_owned();
        let (_, _) = compiler.compiled(&entry).expect("the entry compiles");

        let ((), resolving) = nvs_footprint::capture(|| {
            for _ in 0..1000 {
                let (_, _) = compiler.compiled(&entry).expect("the entry resolves again");
            }
        });
        assert_eq!(
            resolving,
            Vec::<String>::new(),
            "a resolve looked at the disk"
        );

        // The check is what looks: one `stat` of the program's one file.
        let (_, checking) = nvs_footprint::capture(|| compiler.revalidate());
        let named = nvs_footprint::shown(&path);
        let looks = checking
            .iter()
            .filter(|line| line.ends_with(&named))
            .count();
        assert_eq!(looks, 1, "the check's looks: {checking:?}");
        assert_eq!(compiler.compiles.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn a_change_is_held_back_until_the_program_is_quiet_for_settle() {
        // `[opcache] settle`: an edit younger than the settle time is left
        // alone by the check, and taken by the first check after it.
        //
        // The settle time is as long as a hang guard, so the first check runs
        // inside it on any machine. The edit is then made old by moving the
        // file's modification time back past the settle time, which is the
        // stamp the check reads, so the test never sleeps it out
        // (`rule:testing/a-test-holds-at-any-speed`).
        use nvs_config::tree::{Config, Opcache, Setting};
        let settle = std::time::Duration::from_secs(10);
        let path = a_file_saying("settling", "one");
        let compiler = Compiler::new(&Config {
            opcache: Some(Opcache {
                validate: Some(Setting::Text("hash".to_owned())),
                settle: Some(Setting::Text("10s".to_owned())),
                ..Opcache::default()
            }),
            ..Config::default()
        });
        let (_, _) = compiler
            .compiled(&path.to_string_lossy())
            .expect("the entry compiles");
        path.say("two");
        let wait = compiler.revalidate().expect("the edit is held back");
        assert!(wait <= settle, "{wait:?}");
        assert_eq!(compiler.compiles.load(Ordering::Relaxed), 1);

        std::fs::File::options()
            .write(true)
            .open(&*path)
            .expect("the case is writable")
            .set_modified(std::time::SystemTime::now() - settle - std::time::Duration::from_secs(1))
            .expect("the case's modification time is settable");
        assert_eq!(compiler.revalidate(), None);
        assert_eq!(compiler.compiles.load(Ordering::Relaxed), 2);
        let (after, _) = compiler
            .compiled(&path.to_string_lossy())
            .expect("the edited entry resolves");
        assert_eq!(said(after), "two\n");
    }

    #[test]
    fn a_check_stats_every_file_past_one_that_moved_and_keeps_the_newest_stamp() {
        // The settle wait reads the newest stamp the check took. So a check
        // that finds a moved file still `stat`s the files after it, and reads
        // none of them.
        use super::{Read, Seen, Sweep, Trace, Validate, content_hash, describes_the_disk};
        use std::path::Path;
        use std::time::SystemTime;
        let dir = nvs_repo::scratch("sweep-newest");
        let moved = dir.join("moved.nvs");
        let later = dir.join("later.nvs");
        std::fs::write(&moved, "now").expect("the moved file is writable");
        std::fs::write(&later, "same").expect("the later file is writable");
        let hour = std::time::Duration::from_secs(3600);
        let newest = SystemTime::now() - hour;
        for (path, at) in [(&moved, newest - hour), (&later, newest)] {
            std::fs::File::options()
                .write(true)
                .open(path)
                .expect("the file opens")
                .set_modified(at)
                .expect("the modification time is settable");
        }
        let read = |path: &Path, said: &str| Read {
            path: path.to_path_buf(),
            stamp: None,
            digest: Some(content_hash(said.as_bytes())),
            used: None,
        };
        let trace = Trace {
            program: content_hash(b""),
            probes: ProbeHash::unrecorded(),
            answers: Vec::new(),
            files: vec![read(&moved, "before"), read(&later, "same")],
            listed: Vec::new(),
            links: Vec::new(),
            real: None,
        };
        let mut sweep = Sweep::default();
        let before = nvs_diagnostics::work::so_far();
        let found = describes_the_disk(
            &moved,
            &trace,
            Validate::Mtime,
            SystemTime::now(),
            (None, None),
            &mut Seen::sweep(&mut sweep),
        );
        let work = nvs_diagnostics::work::so_far() - before;
        assert!(found.is_none(), "the moved file was not found");
        assert!(sweep.whole);
        let to_second = |at: Option<SystemTime>| {
            at.and_then(|at| at.duration_since(SystemTime::UNIX_EPOCH).ok())
                .map(|since| since.as_secs())
        };
        assert_eq!(to_second(sweep.newest), to_second(Some(newest)));
        assert_eq!(work.stat, 2, "each file is stat'ed once: {work:?}");
    }

    #[test]
    fn the_seam_reaches_this_resolver_once_it_is_installed() {
        // The route itself, end to end: what `nvs run` installs is what a
        // lowered `spawn script` will call, and neither names the other.
        let mut ctx = granting();
        assert_eq!(
            resolve(
                &ctx,
                &from_root("examples/isolate/hello.nvs"),
                "spawn script"
            )
            .err(),
            Some(ResolveError::NoResolver)
        );
        let compiler = Compiler::default();
        scoped(&compiler, || {
            let prepared = resolve(
                &ctx,
                &from_root("examples/isolate/hello.nvs"),
                "spawn script",
            )
            .expect("the installed resolver answers");
            let _ = (prepared.program)(&mut ctx, Value::null());
        });
        // And gone again the moment the call returned, which is the half a
        // leaked resolver could not have.
        assert_eq!(
            resolve(
                &ctx,
                &from_root("examples/isolate/hello.nvs"),
                "spawn script"
            )
            .err(),
            Some(ResolveError::NoResolver)
        );
        assert_eq!(
            String::from_utf8_lossy(&ctx.take_buffered_output().unwrap_or_default()),
            "child said hello\n"
        );
    }

    /// A context granting every write and naming `root` as `rule:core-classes/temporary-directory-sweep`'s owned
    /// root, written the way an operator writes both — the grant because
    /// `Core\IO::createTemporaryDirectory` asks `fs.write` for the path it is about to
    /// create (`rule:security/capability-check-at-the-door`), and the root because the default is the platform
    /// one and a case asserting a root is empty must own that root outright.
    ///
    /// Not [`granting_ctx`]: that one is the `script.spawn` grant a fixture
    /// which spawns needs, and this case spawns nothing.
    fn rooted_at(root: &std::path::Path) -> Ctx {
        use nvs_config::tree::{CapFs, Capabilities, Io, Setting};

        let mut snapshot = nvs_config::Snapshot::default();
        snapshot.config.capabilities = Some(Capabilities {
            fs: Some(CapFs {
                write: Some(Setting::Bool(true)),
                ..CapFs::default()
            }),
            ..Capabilities::default()
        });
        snapshot.config.io = Some(Io {
            temp_root: Some(root.to_string_lossy().into_owned()),
        });
        let mut ctx = Ctx::new(OutputSink::Buffer(Vec::new()));
        ctx.set_config(std::sync::Arc::new(snapshot));
        ctx
    }

    /// `rule:core-classes/temporary-directory-sweep` read end to end: a whole script asks for a temporary
    /// directory, fills it, ends — and the owned root holds nothing.
    ///
    /// `-p nvs-runtime` already pins the sweep per context, which is the same
    /// claim one layer down; what only this layer can say is that a *program*
    /// compiled from a file and run as an isolate reaches it, because the
    /// context that owns the tracked path is the one `nvs_host::Isolate::run`
    /// makes and drops, and nothing in this crate arranges that on purpose.
    ///
    /// Three assertions and each is load-bearing. The directory landing under
    /// the configured root is what stops the emptiness below from being vacuous
    /// — a member ignoring `[io] temp_root` leaves a root that was empty all
    /// along. The file written inside it is what makes the removal recursive
    /// rather than an `rmdir` that happened to succeed on an empty directory.
    /// And the root *surviving* is `rule:core-classes/temporary-directory-sweep`'s: the sweep takes what `rule:core-api/one-temporary-directory-member` handed out,
    /// never the root it created under, which is the one directory the next
    /// script on this host still needs.
    #[test]
    fn a_finished_scripts_temporary_dir_is_gone_from_the_owned_root() {
        // A root that does not exist yet, so the run is what creates it.
        let scratch = nvs_repo::scratch("swept");
        let root = scratch.join("root");
        let entry = a_file_running(
            "temporary-dir",
            r#"string $dir = Core\IO::createTemporaryDirectory();
Core\IO::write($dir . "/note.txt", "written while the script ran");
echo $dir, "\n";"#,
        );

        let compiler = Compiler::default();
        let program = compiler
            .resolve(&entry.to_string_lossy())
            .expect("the entry compiles");
        let completion = run_under(program, rooted_at(&root));

        assert!(completion.ok, "error: {:?}", completion.error);
        let made = std::path::PathBuf::from(
            String::from_utf8_lossy(&completion.output.to_bytes()).trim_end(),
        );
        assert!(
            made.starts_with(&root),
            "the script's directory was made under the configured root: {} is not under {}",
            made.display(),
            root.display()
        );
        assert!(
            !made.exists(),
            "and the script ending took it away, note and all: {} is still there",
            made.display()
        );
        assert!(
            root.is_dir()
                && root
                    .read_dir()
                    .is_ok_and(|mut entries| entries.next().is_none()),
            "leaving the owned root itself standing and empty"
        );
    }
}
