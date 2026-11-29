//! A `fault` event: a request or a run stopped by a panic or a limit, or a TLS connection that
//! failed, with its cause and its message
//! (`rule:testing/the-debug-stream-reaches-the-service-through-the-disk`'s `event` row).
//!
//! A panic or a limit is read off the context as it finishes ([`FaultCause::of`]), carried on
//! [`super::Finished::fault`], and written beside the `request` or `run` line that records the
//! ending ([`fault_line`]). A TLS failure is written where the client call that failed files its
//! own event (`crate::Ctx::record_fault`), with the message `nvs-stdlib`'s `tls_fix` wrote.
//!
//! **What it spends:** where `[debug] store` is on, one event per fault, with a message of at most
//! [`FAULT_MESSAGE_MAX`] bytes, and one byte on each [`super::Finished`]. Nothing per request that
//! did not fail.

use serde::{Deserialize, Serialize};

use super::{Event, EventKind, Outcome, Record};

/// The most bytes of a fault's message a record keeps: the first ones.
pub const FAULT_MESSAGE_MAX: usize = 4 << 10;

/// What stopped a request or a run, or what failed in it, as a `fault` event's `cause`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FaultCause {
    /// A bug in the runtime or a `Core` member panicked, and the request was stopped.
    Panic,
    /// `[limits] memory` was reached.
    MemoryLimit,
    /// `[limits] cpu_time` was reached.
    CpuTime,
    /// `[limits] wall_time` was reached.
    Timeout,
    /// `[limits] max_output` was reached.
    OutputLimit,
    /// A TLS connection to another server failed.
    Tls,
}

impl FaultCause {
    /// The name a line and the index write.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Panic => "panic",
            Self::MemoryLimit => "memory_limit",
            Self::CpuTime => "cpu_time",
            Self::Timeout => "timeout",
            Self::OutputLimit => "output_limit",
            Self::Tls => "tls",
        }
    }

    /// What stopped the request `ctx` runs, read as it finishes: the first limit it reached,
    /// then a panic a member's boundary contained, and `None` for every other ending. A limit
    /// that is a throw the program can catch, such as `[limits] max_tasks`, is not a fault.
    #[must_use]
    pub fn of(ctx: &crate::Ctx) -> Option<Self> {
        match ctx.limit_reached() {
            Some(crate::Limit::Memory) => Some(Self::MemoryLimit),
            Some(crate::Limit::CpuTime) => Some(Self::CpuTime),
            Some(crate::Limit::WallTime) => Some(Self::Timeout),
            Some(crate::Limit::Output) => Some(Self::OutputLimit),
            Some(crate::Limit::ScriptDepth | crate::Limit::Tasks) | None => {
                ctx.panicked().then_some(Self::Panic)
            }
        }
    }
}

/// `message` cut to [`FAULT_MESSAGE_MAX`] bytes at a character boundary.
#[must_use]
pub fn fault_message(message: &str) -> String {
    let mut end = message.len().min(FAULT_MESSAGE_MAX);
    while !message.is_char_boundary(end) {
        end -= 1;
    }
    message[..end].to_owned()
}

/// The `fault` event of `cause` with `message`, at `at_us`. Its label is the cause, so the stream
/// and the timeline name it with no outcome to read.
#[must_use]
pub fn fault_line(cause: FaultCause, message: &str, at_us: u64) -> Record {
    Record::Event(Box::new(Event {
        event: EventKind::Fault,
        label: cause.as_str().to_owned(),
        start_us: at_us,
        end_us: at_us,
        status: None,
        query: None,
        target: None,
        site: None,
        outcome: Outcome {
            cause: Some(cause),
            message: Some(fault_message(message)),
            ..Outcome::default()
        },
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A long message is cut at a character boundary, and the label names the cause.
    #[test]
    fn a_fault_line_names_its_cause_and_cuts_its_message() {
        let long = "é".repeat(FAULT_MESSAGE_MAX);
        let Record::Event(event) = fault_line(FaultCause::MemoryLimit, &long, 7) else {
            panic!("a fault line is an event");
        };
        assert_eq!(event.event, EventKind::Fault);
        assert_eq!(event.label, "memory_limit");
        let message = event
            .outcome
            .message
            .as_deref()
            .expect("a fault has a message");
        assert!(message.len() <= FAULT_MESSAGE_MAX);
        assert!(message.chars().all(|c| c == 'é'));
        let json = serde_json::to_string(&*event).expect("an event serializes");
        assert!(json.contains(r#""cause":"memory_limit""#), "{json}");
    }
}
