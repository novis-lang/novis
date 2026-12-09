//! The analysis child's side of the front's replacements
//! (`rule:ide/the-analysis-runs-in-a-child-the-front-replaces`).
//!
//! A child that runs under a front tells it four things, each as a
//! notification the front reads and never forwards:
//!
//! - [`BUILD`] as its first message, with its build stamp;
//! - [`RESTED`] at each rest after work, with the live heap then;
//! - [`OVER_CEILING`] in place of it, once per child, when that heap is over
//!   the child's ceiling ([`ceiling_of`]);
//! - [`LONG_IDLE`] after the long idle freed the analysis state, with the live
//!   heap then.
//!
//! The front decides what to do with each. A child run by hand with
//! `nvs lsp --analysis` has no front, and sends none of them.
//!
//! The heap is read at rest only, never during work, so a large check's real
//! peak never reaches the ceiling. A child has no ceiling before its first
//! rest: that rest's live heap is the baseline.
//!
//! **What it costs:** one read of the live heap and one small notification per
//! rest, and nothing while the child works.

use lsp_server::{Connection, Message, Notification};
use lsp_types::InitializeParams;
use serde_json::json;

use crate::server::ServerError;

/// The child came to rest after work. `{"live": <bytes>}`.
pub(crate) const RESTED: &str = "nvs/child/rested";

/// The child came to rest over its ceiling. `{"live": <bytes>, "ceiling":
/// <bytes>}`. Sent once per child, in place of [`RESTED`].
pub(crate) const OVER_CEILING: &str = "nvs/child/overCeiling";

/// The child's long idle freed its analysis state. `{"live": <bytes>}`.
pub(crate) const LONG_IDLE: &str = "nvs/child/longIdle";

/// The request that ends the child at once, as a crash does. A test hook,
/// honoured only in a debug build.
pub(crate) const TEST_CRASH: &str = "nvs/test/crash";

/// The exit code of a child that [`TEST_CRASH`] ended.
pub(crate) const CRASH_EXIT: i32 = 70;

/// The child's first message: its build stamp. `{"stamp": <hex> | null}`.
/// The front compares it with its own, so a binary replaced while the editor
/// runs is never spoken to as the same build.
pub(crate) const BUILD: &str = "nvs/child/build";

/// The environment variable that gives a child of a debug build one of the
/// [`Hook`]s. A test hook, ignored by a release build.
pub const TEST_CHILD: &str = "NVS_LSP_TEST_CHILD";

/// How a debug build's child misbehaves for a test of the front, as
/// [`TEST_CHILD`] names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Hook {
    /// `runs-on`: the first child keeps running for a minute after its input
    /// closes, with its output open.
    RunsOn,
    /// `exits`: every child after the first ends at its start, before its
    /// first message.
    Exits,
    /// `cannot-start`: the front cannot start any child after the first.
    CannotStart,
    /// `other-build`: every child after the first reports another build stamp.
    OtherBuild,
}

impl Hook {
    /// The hook that applies to the child of `generation`, in a debug build.
    pub(crate) fn of(generation: u64) -> Option<Self> {
        if !cfg!(debug_assertions) {
            return None;
        }
        let hook = match std::env::var(TEST_CHILD).ok()?.as_str() {
            "runs-on" => Self::RunsOn,
            "exits" => Self::Exits,
            "cannot-start" => Self::CannotStart,
            "other-build" => Self::OtherBuild,
            _ => return None,
        };
        let first = generation == 1;
        (first == (hook == Self::RunsOn)).then_some(hook)
    }
}

/// This build's stamp as text, or `None` when the binary cannot name itself.
pub(crate) fn stamp() -> Option<String> {
    nvs_config::cache::build_stamp().map(|stamp| stamp.to_string())
}

/// Sends the front [`BUILD`], the first message of a child of `generation`.
pub(crate) fn announce(connection: &Connection, generation: u64) -> Result<(), ServerError> {
    let stamp = match Hook::of(generation) {
        Some(Hook::OtherBuild) => Some("another build".to_owned()),
        _ => stamp(),
    };
    notify(connection, BUILD, json!({ "stamp": stamp }))
}

/// The least a ceiling is above the first rest's live heap.
const HEADROOM: u64 = 1 << 30;

/// How many times the first rest's live heap a ceiling is, at least.
const TIMES: u64 = 4;

/// The ceiling of a child whose first rest's live heap was `first`: the larger
/// of [`TIMES`] that heap and that heap plus [`HEADROOM`]. Both are constants
/// with no setting, for the reason
/// `rule:programs/memory-comes-back-to-its-baseline` declines a setting for the
/// idle times.
pub(crate) fn ceiling_of(first: u64) -> u64 {
    first
        .saturating_mul(TIMES)
        .max(first.saturating_add(HEADROOM))
}

/// What a child under a front keeps about its own rests.
pub(crate) struct UnderFront {
    /// The live heap at the first rest, once there was one.
    first: Option<u64>,
    /// `initializationOptions.test.ceiling`, in a debug build: the ceiling in
    /// bytes in place of [`ceiling_of`]'s.
    test_ceiling: Option<u64>,
    /// Whether [`OVER_CEILING`] was sent.
    over: bool,
}

impl UnderFront {
    /// The state of a child that `params` started.
    pub(crate) fn new(params: &InitializeParams) -> Self {
        let test_ceiling = params
            .initialization_options
            .as_ref()
            .and_then(|options| options.pointer("/test/ceiling"))
            .and_then(serde_json::Value::as_u64)
            .filter(|_| cfg!(debug_assertions));
        Self {
            first: None,
            test_ceiling,
            over: false,
        }
    }

    /// Reads the live heap at a rest after work, and tells the front: over the
    /// ceiling the first time, and the figure every other time.
    pub(crate) fn rested(&mut self, connection: &Connection) -> Result<(), ServerError> {
        let live = live();
        let Some(first) = self.first else {
            self.first = Some(live);
            return notify(connection, RESTED, json!({ "live": live }));
        };
        let ceiling = self.test_ceiling.unwrap_or_else(|| ceiling_of(first));
        if !self.over && live > ceiling {
            self.over = true;
            return notify(
                connection,
                OVER_CEILING,
                json!({ "live": live, "ceiling": ceiling }),
            );
        }
        notify(connection, RESTED, json!({ "live": live }))
    }

    /// Tells the front the long idle freed the analysis state.
    pub(crate) fn long_idle(&self, connection: &Connection) -> Result<(), ServerError> {
        notify(connection, LONG_IDLE, json!({ "live": live() }))
    }
}

/// The process's live heap now. A sum is below 0 only while threads still
/// allocate, which a rest is not, so that reads as 0.
fn live() -> u64 {
    u64::try_from(nvs_runtime::budget::process_live_bytes()).unwrap_or(0)
}

/// Sends the front one notification.
fn notify(
    connection: &Connection,
    method: &str,
    params: serde_json::Value,
) -> Result<(), ServerError> {
    connection
        .sender
        .send(Message::Notification(Notification::new(
            method.to_owned(),
            params,
        )))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_small_heap_gets_a_gibibyte_of_room_and_a_large_one_four_times_itself() {
        assert_eq!(ceiling_of(100 << 20), (100 << 20) + HEADROOM);
        assert_eq!(ceiling_of(1 << 30), 4 << 30);
        assert_eq!(ceiling_of(u64::MAX), u64::MAX);
    }
}
