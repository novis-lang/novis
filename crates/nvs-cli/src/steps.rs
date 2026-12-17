//! The step times of a compile, printed only when `NOVIS_STEP_TIMES` is set, for diagnosis.
//!
//! With the variable set, every compile prints one `steps:` line on standard error once its unit
//! is built: the entry, then the milliseconds this thread spent in each step.
//!
//! ```text
//! steps: entry=public/index.nvs hit=0.0 sources=0.0 view=0.0 entries=0.0 front=21.2 take=0.0 seed=4.0 fold=2.0 surfaces=3.0 moved=5.0 records=6.0 resolve=3.0 grants=0.4 package=0.2 check=8.0 tables=20.0 signatures=30.0 files=20.0 copy=10.0 layout=1.1 hash=0.9 lower=12.5 warm=0.1 codegen=30.1 pieces=0.7 place=1.9 kept=0.3 pending=0.9 bind=0.4 lowered=0.3 parts=0.5 manifest=1.2 loadview=0.8 unit=0.5 store=4.4 free=1.2 rest=0.0
//! ```
//!
//! | step | timed around |
//! |---|---|
//! | `hit` | a server's check of the program's stored manifest before the front end (`crate::script::Compiler::whole_hit`), without the steps below |
//! | `sources` | the read, the stamp and the hash of every file a stored manifest names (`manifest::Manifest::check`) |
//! | `view` | the decode of a stored manifest's tables and of its load view (`crate::whole::unchanged` and `hit_placed`) |
//! | `entries` | the read and the decode of every code entry a program list names (`per_file`'s `entries_of`) |
//! | `front` | the front end (`crate::front_end_looking`): the reads, the parse and the walk, without the steps below |
//! | `take` | a server's take of the program's kept walk, with the load of every kept file (`kept_walk::take`) |
//! | `seed` | the check records a store holds, seeded into the session (`cache::record::seed`) |
//! | `fold` | the session's check without the steps below: which bodies are walked, and the fold of every kept output (`Session::check_wanting`) |
//! | `surfaces` | the session's surfaces, kept, refit or built for the check |
//! | `moved` | the session's compare of each kept output's recorded reads with the surfaces |
//! | `records` | the check records prepared for the store, and the session's row hash (`cache::record::prepare`, `Session::rows`) |
//! | `resolve` | the `require` and `autoload` walk from the entry (`crate::resolve_entry`) |
//! | `grants` | the namespace grant table read from the nearest `package.toml` (`Grants::read`) |
//! | `package` | the package checks over every file the walk loaded (`nvs_types::package::check`) |
//! | `check` | `nvs_types`'s check of the program, without the three parts below |
//! | `tables` | the check's whole-program tables before its walk: enums, constants, restrictions, attributes, deprecations and test code |
//! | `signatures` | the check's signatures, folded from each file's part or built whole |
//! | `files` | the check's loop over the files: each file walked, and each kept output absorbed |
//! | `copy` | the copy of each kept check output the check's loop takes (`CheckCache::current`) |

//! | `layout` | the class layouts (`nvs_types::build_class_layouts`) |
//! | `hash` | the digests of the program's files (`crate::cache::unit_digests`, `program_source` and `lowering_keys`) |
//! | `lower` | each lowering of the program into IR, the lowering's reuse of stored parts included |
//! | `warm` | the look in the store for the unit's whole list before any code is generated (`per_file::warm_list`) |
//! | `codegen` | the code generator, its declarations included, without the placement inside it |
//! | `pieces` | the code of every function gathered for placement: the index of the kept pieces, each reused piece shared under its name, and the last compile's literals (`per_file::compile_and_store`) |
//! | `place` | placing a unit's code, from the store or the code generator (`crate::cache::per_file`'s `place` and `place_files`) |
//! | `kept` | the kept pieces a placement builds for the next compile (`per_file`'s `Kept::of`), with the copy of the layouts it keeps, and the texts a server's hit keeps with their stamps (`Compiler::whole_hit`) |
//! | `pending` | the store entries, list and hint encoded for a write after the swap (`per_file`'s `prepare`) |
//! | `bind` | the unit built from its placed code: the method tables, the entry and shape maps and the class descriptions (`nvs_codegen`'s `into_unit`) |
//! | `lowered` | the lowered parts kept for the next compile (`Kept::keep_lowering`) |
//! | `parts` | the part records prepared for the store (`record::prepare_parts`), without `lowered` |
//! | `manifest` | the program's manifest prepared for the store (`crate::whole::prepare`); a server takes only its reads here (`crate::whole::later`), and encodes it in the round's `after` |
//! | `loadview` | the load view a server keeps of the lowered program for that encode (`nvs_ir::Program::load_view`) |
//! | `unit` | a server's tables built beside the unit: the routes, the query and copy sites, the debugger's and coverage's tables, and the code kept for the next compile |
//! | `store` | each store write (`crate::cache::Cache::store` and `Cache::replace`) |
//! | `free` | a compile freeing the code generator's output, and a server's freeing its front end's session, its checked program and its lowered program, before it returns |
//! | `rest` | a server's compile (`crate::script::Compiler::compile`) without every step above: the time this thread spent in no other step |
//!
//! Each step's time is exclusive: a step timed inside another is taken out of the outer one, so
//! the steps add up to the time the compile spent in them. `nvs run`, `nvs check` and `nvs test`
//! print the line once, after their compile, with `rest` at zero. A server prints one per compile
//! on its standard error, and its store writes after a swap are not on it. Its steps add up to its
//! compile on this thread, so the round's `compile` time minus them is time spent on other threads.
//!
//! **A server's check of its programs prints a `round:` line too**, once per pass that compiled
//! something and once per `nvs reload`. It names what the pass did around its compiles:
//!
//! ```text
//! round: entry=reload stat=4.1 compile=180.3 after=12.0 rewatch=0.8
//! ```
//!
//! | step | timed around |
//! |---|---|
//! | `stat` | every `stat` pass of the round (`revalidate_trace`, `unsettled`, `looks` and `moved`) |
//! | `compile` | each compile the round started or waited for, without the `stat` passes inside it |
//! | `after` | the store writes after a swap, the manifest's encode included, and the free of what that encode read and of the kept code the compile started from (`store_after_swap`) |
//! | `rewatch` | the watch set replaced after the round (`rewatch`) |
//!
//! The round's steps are exclusive among themselves and are timed apart from a compile's: the
//! `steps:` line of each compile in the round splits its `compile` time.
//!
//! **It is for a person, and nothing reads it.** A time differs on every run and every machine,
//! so it never goes on the `compile:` line of `--count`, which promises the same numbers on every
//! machine, and never into a server record (`rule:testing/bench-counters`,
//! `rule:programs/less-work-is-taken`). No check or bound reads it. It works in every build.
//!
//! `surfaces`, `moved`, `tables`, `signatures`, `files` and `copy` are timed in `nvs_lsp` and `nvs_types` through the hook of
//! `nvs_diagnostics::times`, which [`start`] sets on its thread.
//!
//! Cost when unset: one cached flag read per timed call, and one thread-local read per part the
//! check marks. When set: two clock reads per timed call, forty-three words per thread, and a
//! stack of the parts open on the thread.

use std::cell::Cell;
use std::fmt::Write as _;
use std::sync::OnceLock;
use std::time::Instant;

/// The variable that turns the step times on. It works on presence.
pub(crate) const STEP_TIMES: &str = "NOVIS_STEP_TIMES";

/// One step of a compile, as the `steps:` line names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    Hit,
    Sources,
    View,
    Entries,
    Front,
    Take,
    Seed,
    Fold,
    Surfaces,
    Moved,
    Records,
    Resolve,
    Grants,
    Package,
    Check,
    Tables,
    Signatures,
    Files,
    Copy,
    Layout,
    Hash,
    Lower,
    Warm,
    Codegen,
    Pieces,
    Place,
    Kept,
    Pending,
    Bind,
    Lowered,
    Parts,
    Manifest,
    LoadView,
    Unit,
    Store,
    Free,
    Rest,
}

/// How many steps a `steps:` line names.
const COUNT: usize = 37;

/// The steps in the order the line prints them, with their names.
const STEPS: [(Step, &str); COUNT] = [
    (Step::Hit, "hit"),
    (Step::Sources, "sources"),
    (Step::View, "view"),
    (Step::Entries, "entries"),
    (Step::Front, "front"),
    (Step::Take, "take"),
    (Step::Seed, "seed"),
    (Step::Fold, "fold"),
    (Step::Surfaces, "surfaces"),
    (Step::Moved, "moved"),
    (Step::Records, "records"),
    (Step::Resolve, "resolve"),
    (Step::Grants, "grants"),
    (Step::Package, "package"),
    (Step::Check, "check"),
    (Step::Tables, "tables"),
    (Step::Signatures, "signatures"),
    (Step::Files, "files"),
    (Step::Copy, "copy"),
    (Step::Layout, "layout"),
    (Step::Hash, "hash"),
    (Step::Lower, "lower"),
    (Step::Warm, "warm"),
    (Step::Codegen, "codegen"),
    (Step::Pieces, "pieces"),
    (Step::Place, "place"),
    (Step::Kept, "kept"),
    (Step::Pending, "pending"),
    (Step::Bind, "bind"),
    (Step::Lowered, "lowered"),
    (Step::Parts, "parts"),
    (Step::Manifest, "manifest"),
    (Step::LoadView, "loadview"),
    (Step::Unit, "unit"),
    (Step::Store, "store"),
    (Step::Free, "free"),
    (Step::Rest, "rest"),
];

/// One step of a server's check round, as the `round:` line names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Round {
    Stat,
    Compile,
    After,
    Rewatch,
}

/// The round's steps in the order the line prints them, with their names.
const ROUND: [(Round, &str); 4] = [
    (Round::Stat, "stat"),
    (Round::Compile, "compile"),
    (Round::After, "after"),
    (Round::Rewatch, "rewatch"),
];

thread_local! {
    /// The nanoseconds this thread spent in each step since its last line, exclusive of the
    /// steps nested in it. They are signed: a nested step ends first and takes its time out of
    /// the outer step, which adds its whole time only when it ends.
    static SPENT: Cell<[i64; COUNT]> = const { Cell::new([0; COUNT]) };
    /// The step this thread is timing now, which a nested step takes its time out of.
    static CURRENT: Cell<Option<Step>> = const { Cell::new(None) };
    /// [`SPENT`] for the round's steps.
    static ROUND_SPENT: Cell<[i64; 4]> = const { Cell::new([0; 4]) };
    /// [`CURRENT`] for the round's steps.
    static ROUND_CURRENT: Cell<Option<Round>> = const { Cell::new(None) };
    /// The parts `nvs_types` opened on this thread through [`part_hook`], innermost last.
    static PARTS: std::cell::RefCell<Vec<Timer>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// The hook [`start`] sets on its thread: each part a crate below this one marks is timed as
/// its step, nested in the step open when it starts.
fn part_hook(part: nvs_diagnostics::times::Part, starts: bool) {
    use nvs_diagnostics::times::Part;
    if starts {
        let step = match part {
            Part::Tables => Step::Tables,
            Part::Signatures => Step::Signatures,
            Part::Files => Step::Files,
            Part::Copy => Step::Copy,
            Part::Surfaces => Step::Surfaces,
            Part::Moved => Step::Moved,
        };
        let timer = start(step);
        PARTS.with(|parts| parts.borrow_mut().push(timer));
    } else {
        let timer = PARTS.with(|parts| parts.borrow_mut().pop());
        drop(timer);
    }
}

/// Whether `NOVIS_STEP_TIMES` is set, read once per process.
pub(crate) fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os(STEP_TIMES).is_some())
}

/// One step being timed on this thread, from [`start`] until it is dropped. It times nothing
/// where the step times are off.
pub(crate) struct Timer {
    step: Step,
    outer: Option<Step>,
    started: Option<Instant>,
}

/// Starts timing `step` on this thread, until the [`Timer`] is dropped. A function that is one
/// step whole calls it on its first line.
pub(crate) fn start(step: Step) -> Timer {
    if !enabled() {
        return Timer {
            step,
            outer: None,
            started: None,
        };
    }
    nvs_diagnostics::times::set_hook(Some(part_hook));
    Timer {
        step,
        outer: CURRENT.with(|current| current.replace(Some(step))),
        started: Some(Instant::now()),
    }
}

impl Drop for Timer {
    fn drop(&mut self) {
        let Some(started) = self.started else {
            return;
        };
        let elapsed = nanos(started);
        CURRENT.with(|current| current.set(self.outer));
        SPENT.with(|spent| {
            let mut times = spent.get();
            times[self.step as usize] += elapsed;
            if let Some(outer) = self.outer {
                times[outer as usize] -= elapsed;
            }
            spent.set(times);
        });
    }
}

/// Runs `work` as `step`, and adds its time to the step where the step times are on.
pub(crate) fn timed<T>(step: Step, work: impl FnOnce() -> T) -> T {
    let _timer = start(step);
    work()
}

/// One round step being timed on this thread, from [`round`] until it is dropped.
pub(crate) struct RoundTimer {
    step: Round,
    outer: Option<Round>,
    started: Option<Instant>,
}

/// Starts timing the round step `step` on this thread, until the [`RoundTimer`] is dropped.
pub(crate) fn round(step: Round) -> RoundTimer {
    if !enabled() {
        return RoundTimer {
            step,
            outer: None,
            started: None,
        };
    }
    RoundTimer {
        step,
        outer: ROUND_CURRENT.with(|current| current.replace(Some(step))),
        started: Some(Instant::now()),
    }
}

impl Drop for RoundTimer {
    fn drop(&mut self) {
        let Some(started) = self.started else {
            return;
        };
        let elapsed = nanos(started);
        ROUND_CURRENT.with(|current| current.set(self.outer));
        ROUND_SPENT.with(|spent| {
            let mut times = spent.get();
            times[self.step as usize] += elapsed;
            if let Some(outer) = self.outer {
                times[outer as usize] -= elapsed;
            }
            spent.set(times);
        });
    }
}

/// The nanoseconds since `started`, which a step of a compile never takes 292 years to reach.
fn nanos(started: Instant) -> i64 {
    i64::try_from(started.elapsed().as_nanos()).unwrap_or(i64::MAX)
}

/// Runs `work`, a compile a round started or waited for, as the round's `compile` step, and
/// drops what it returns: the round reads the outcome from the pointer.
pub(crate) fn round_compile<T>(work: impl FnOnce() -> T) {
    let _compile = round(Round::Compile);
    drop(work());
}

/// Forgets what this thread timed so far, so the next line counts one compile. A thread that
/// compiles many programs, such as a server's, calls it before each.
pub(crate) fn reset() {
    if enabled() {
        SPENT.with(|spent| spent.set([0; COUNT]));
    }
}

/// Prints the `steps:` line of the compile of `entry` on standard error, where the step times
/// are on, and starts the next line from zero. `nvs test` names its entry `tests`.
pub(crate) fn print(entry: &dyn std::fmt::Display) {
    if !enabled() {
        return;
    }
    let times = SPENT.with(|spent| spent.replace([0; COUNT]));
    eprintln!("{}", line("steps", entry, &STEPS, &times));
}

/// Prints the `round:` line of the round `entry` names on standard error, where the step times
/// are on and the round compiled something or `always` is set, and starts the next round from
/// zero.
pub(crate) fn print_round(entry: &str, always: bool) {
    if !enabled() {
        return;
    }
    let times = ROUND_SPENT.with(|spent| spent.replace([0; 4]));
    if always || times[Round::Compile as usize] != 0 {
        eprintln!("{}", line("round", &entry, &ROUND, &times));
    }
}

/// The `<label>:` line for `entry` with `times`, in milliseconds with one decimal.
fn line<S: Copy + Into<usize>, const N: usize>(
    label: &str,
    entry: &dyn std::fmt::Display,
    steps: &[(S, &str); N],
    times: &[i64; N],
) -> String {
    let mut line = format!("{label}: entry={entry}");
    for (step, name) in steps {
        // A step whose open timer was cut off by a reset can read below zero.
        #[allow(
            clippy::cast_precision_loss,
            reason = "a step's time is far below 2^52 ns"
        )]
        let ms = times[(*step).into()].max(0) as f64 / 1_000_000.0;
        let _ = write!(line, " {name}={ms:.1}");
    }
    line
}

impl From<Step> for usize {
    fn from(step: Step) -> Self {
        step as Self
    }
}

impl From<Round> for usize {
    fn from(step: Round) -> Self {
        step as Self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_names_every_step_in_order() {
        let mut times = [0; COUNT];
        times[Step::Check as usize] = 1_500_000;
        assert_eq!(
            line("steps", &"a.nvs", &STEPS, &times),
            "steps: entry=a.nvs hit=0.0 sources=0.0 view=0.0 entries=0.0 front=0.0 take=0.0 seed=0.0 fold=0.0 \
             surfaces=0.0 moved=0.0 records=0.0 resolve=0.0 grants=0.0 package=0.0 check=1.5 tables=0.0 \
             signatures=0.0 files=0.0 copy=0.0 \
             layout=0.0 hash=0.0 lower=0.0 warm=0.0 codegen=0.0 pieces=0.0 place=0.0 kept=0.0 \
             pending=0.0 bind=0.0 lowered=0.0 parts=0.0 manifest=0.0 loadview=0.0 unit=0.0 store=0.0 free=0.0 rest=0.0"
        );
    }

    /// A nested step ends first, and its time comes out of the outer step's, which adds its
    /// own whole time later. The outer step keeps only the time in no nested step.
    #[test]
    fn a_nested_step_takes_its_time_out_of_the_outer_one() {
        // Started in the past, so nothing waits: the outer step 10 s ago, the nested one 8 s ago.
        let now = Instant::now();
        let ago = |secs| now.checked_sub(std::time::Duration::from_secs(secs));
        let (Some(outer), Some(inner)) = (ago(10), ago(8)) else {
            return;
        };
        CURRENT.with(|current| current.set(None));
        SPENT.with(|spent| spent.set([0; COUNT]));
        {
            let _rest = Timer {
                step: Step::Rest,
                outer: CURRENT.with(|current| current.replace(Some(Step::Rest))),
                started: Some(outer),
            };
            let _front = Timer {
                step: Step::Front,
                outer: CURRENT.with(|current| current.replace(Some(Step::Front))),
                started: Some(inner),
            };
        }
        let times = SPENT.with(|spent| spent.replace([0; COUNT]));
        let secs = |step: Step| times[step as usize] / 1_000_000_000;
        assert_eq!(secs(Step::Front), 8, "{times:?}");
        assert_eq!(
            secs(Step::Rest),
            2,
            "the outer step kept the nested one's time: {times:?}"
        );
    }

    #[test]
    fn the_round_line_names_every_round_step_in_order() {
        let mut times = [0; 4];
        times[Round::After as usize] = 2_500_000;
        assert_eq!(
            line("round", &"reload", &ROUND, &times),
            "round: entry=reload stat=0.0 compile=0.0 after=2.5 rewatch=0.0"
        );
    }
}
