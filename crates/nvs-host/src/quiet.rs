//! A core's short idle: once a core has run no turn of work for [`SHORT_IDLE`], it hands its
//! allocator's cached blocks back and gives the pages they leave empty to the system
//! (`rule:programs/memory-comes-back-to-its-baseline`).
//!
//! **A turn of work is a turn of a task whose root is [`nvs_runtime::TaskRoot::Request`]**: a
//! request, a connection, a scheduled fire, a placed child. A [`nvs_runtime::TaskRoot::Worker`]
//! task is no work: the receptionist that drains a core's inbox, and a queue worker polling its
//! table. So ringing a core's inbox bell wakes the core without restarting its quiet clock, which
//! is how [`crate::worker::skip_idle`] makes every core read a moved clock.
//!
//! The scheduler counts the turns of work with one add on [`Quiet`], and reads no clock for them.
//! The clock is read only when the core is about to wait with nothing ready
//! ([`crate::Scheduler::idle_wait`]), on [`nvs_runtime::budget::idle_clock`], so a test reaches the
//! short idle by moving that clock. The short idle is one more bound on the wait the reactor
//! already makes, beside the idle trim of the task stacks.
//!
//! A core rests once and not again until a turn of work: an idle core wakes once for the short
//! idle, and then waits for its next work with no deadline of its own.
//!
//! **What it costs:** one add per turn of work, three words per scheduler, and one clock read
//! and one atomic store each time the core is about to wait. A rest costs one pass over the
//! core's cached blocks. The blocks it freed are allocated again by the next work.

use std::time::{Duration, Instant};

/// How long a core runs no turn of work before it rests: the short idle of
/// `rule:programs/memory-comes-back-to-its-baseline`.
pub const SHORT_IDLE: Duration = Duration::from_secs(30);

/// How long a process does no work before it drops its whole analysis state and the programs
/// nobody used: the long idle of `rule:programs/memory-comes-back-to-its-baseline`. A core does
/// not wait on it; the compile check of `nvs serve` does.
pub const LONG_IDLE: Duration = Duration::from_secs(600);

/// One scheduler's quiet clock: the turns of work it ran, and since when it ran none.
#[derive(Debug, Default)]
pub(crate) struct Quiet {
    /// Turns of work this scheduler ran, counted by [`Quiet::work`].
    turns: u64,
    /// [`Quiet::turns`] as [`Quiet::wait`] last read it.
    seen: u64,
    /// When the core last ran a turn of work, on the idle clock. `None` before the first wait.
    since: Option<Instant>,
    /// Whether the core rested after its last turn of work.
    rested: bool,
}

impl Quiet {
    /// Counts one turn of work.
    pub(crate) fn work(&mut self) {
        self.turns = self.turns.wrapping_add(1);
    }

    /// Called when the core is about to wait with nothing ready. Rests once the core ran no turn
    /// of work for [`SHORT_IDLE`], and returns how long the wait may last before the short idle
    /// is due. `None` once the core rested, so the wait is not bounded for it.
    pub(crate) fn wait(&mut self) -> Option<Duration> {
        // Read before the clock, so the clock is at least as far as the skip published below.
        let skipped = nvs_runtime::budget::idle_time_skipped();
        let now = nvs_runtime::budget::idle_clock();
        if self.since.is_none() || self.turns != self.seen {
            self.seen = self.turns;
            self.since = Some(now);
            self.rested = false;
        }
        let left = if self.rested {
            None
        } else {
            let since = self.since.unwrap_or(now);
            let left = (since + SHORT_IDLE).saturating_duration_since(now);
            if left.is_zero() {
                nvs_runtime::budget::release_pooled_blocks();
                self.rested = true;
                None
            } else {
                Some(left)
            }
        };
        crate::worker::publish_quiet(skipped, self.rested);
        left
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A test that moves the process's idle clock takes this for its whole run.
    static CLOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn a_core_rests_once_after_the_short_idle_and_again_only_after_work() {
        let _clock = CLOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut quiet = Quiet::default();
        let first = quiet
            .wait()
            .expect("a core that never rested waits for the short idle");
        assert!(first <= SHORT_IDLE);
        nvs_runtime::budget::skip_idle_time(SHORT_IDLE);
        assert_eq!(
            quiet.wait(),
            None,
            "the short idle passed, so the core rests"
        );
        assert!(quiet.rested);
        nvs_runtime::budget::skip_idle_time(SHORT_IDLE);
        assert_eq!(quiet.wait(), None);
        quiet.work();
        assert!(
            quiet.wait().is_some(),
            "a turn of work starts the quiet clock again"
        );
        assert!(!quiet.rested);
    }
}
