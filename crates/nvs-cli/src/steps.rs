//! The step times of a compile, printed only when `NOVIS_STEP_TIMES` is set, for diagnosis.
//!
//! With the variable set, every compile prints one `steps:` line on standard error once its unit
//! is built: the entry, then the milliseconds this thread spent in each step.
//!
//! ```text
//! steps: entry=public/index.nvs front=41.2 check=88.0 lower=12.5 codegen=30.1 place=1.9 store=4.4
//! ```
//!
//! | step | timed around |
//! |---|---|
//! | `front` | the front end (`crate::front_end_looking`): the reads, the parse and the resolve, without the check |
//! | `check` | `nvs_types`'s check of the program |
//! | `lower` | each lowering of the program into IR |
//! | `codegen` | the code generator, without the placement inside it |
//! | `place` | placing a unit's code, from the store or the code generator (`crate::cache::per_file`'s `place` and `place_files`) |
//! | `store` | each store write (`crate::cache::Cache::store` and `Cache::replace`) |
//!
//! Each step's time is exclusive: a step timed inside another is taken out of the outer one, so
//! the six add up to the time the compile spent in them. `nvs run`, `nvs check` and `nvs test`
//! print the line once, after their compile. A server prints one per compile on its standard
//! error, and its store writes after a swap are not on it.
//!
//! **It is for a person, and nothing reads it.** A time differs on every run and every machine,
//! so it never goes on the `compile:` line of `--count`, which promises the same numbers on every
//! machine, and never into a server record (`rule:testing/bench-counters`,
//! `rule:programs/less-work-is-taken`). No check or bound reads it. It works in every build.
//!
//! Cost when unset: one cached flag read per timed call. When set: two clock reads per timed call,
//! and seven words per thread.

use std::cell::Cell;
use std::fmt::Write as _;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

/// The variable that turns the step times on. It works on presence.
pub(crate) const STEP_TIMES: &str = "NOVIS_STEP_TIMES";

/// One step of a compile, as the `steps:` line names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    Front,
    Check,
    Lower,
    Codegen,
    Place,
    Store,
}

/// The steps in the order the line prints them, with their names.
const STEPS: [(Step, &str); 6] = [
    (Step::Front, "front"),
    (Step::Check, "check"),
    (Step::Lower, "lower"),
    (Step::Codegen, "codegen"),
    (Step::Place, "place"),
    (Step::Store, "store"),
];

thread_local! {
    /// The time this thread spent in each step since its last line, exclusive of the steps
    /// nested in it.
    static SPENT: Cell<[Duration; 6]> = const { Cell::new([Duration::ZERO; 6]) };
    /// The step this thread is timing now, which a nested step takes its time out of.
    static CURRENT: Cell<Option<Step>> = const { Cell::new(None) };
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
        let elapsed = started.elapsed();
        CURRENT.with(|current| current.set(self.outer));
        SPENT.with(|spent| {
            let mut times = spent.get();
            times[self.step as usize] += elapsed;
            if let Some(outer) = self.outer {
                times[outer as usize] = times[outer as usize].saturating_sub(elapsed);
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

/// Forgets what this thread timed so far, so the next line counts one compile. A thread that
/// compiles many programs, such as a server's, calls it before each.
pub(crate) fn reset() {
    if enabled() {
        SPENT.with(|spent| spent.set([Duration::ZERO; 6]));
    }
}

/// Prints the `steps:` line of the compile of `entry` on standard error, where the step times
/// are on, and starts the next line from zero. `nvs test` names its entry `tests`.
pub(crate) fn print(entry: &dyn std::fmt::Display) {
    if !enabled() {
        return;
    }
    let times = SPENT.with(|spent| spent.replace([Duration::ZERO; 6]));
    eprintln!("{}", line(entry, &times));
}

/// The `steps:` line for `entry` with `times`, in milliseconds with one decimal.
fn line(entry: &dyn std::fmt::Display, times: &[Duration; 6]) -> String {
    let mut line = format!("steps: entry={entry}");
    for (step, name) in STEPS {
        let ms = times[step as usize].as_secs_f64() * 1000.0;
        let _ = write!(line, " {name}={ms:.1}");
    }
    line
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_names_every_step_in_order() {
        let mut times = [Duration::ZERO; 6];
        times[Step::Check as usize] = Duration::from_micros(1500);
        assert_eq!(
            line(&"a.nvs", &times),
            "steps: entry=a.nvs front=0.0 check=1.5 lower=0.0 codegen=0.0 place=0.0 store=0.0"
        );
    }
}
