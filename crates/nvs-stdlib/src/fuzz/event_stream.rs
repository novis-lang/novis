//! The door to the walks over a streamed reply, which are private to
//! `crate::http::stream`. This module is that one's child, so it reads them
//! without a wider visibility.

use nvs_runtime::Ctx;

use super::{
    CoreClass, EVENT_DATA_AT, EVENTS, Framing, LINES, READER_CURRENT_AT, Value, event_walk, step,
    walk,
};
use crate::fuzz::{Owned, verdict};

/// The most bytes one line of a streamed reply may have.
pub const STREAM_LINE_MAX: usize = super::transport::LINE_CEILING;

/// The most bytes of `data` one event may have.
pub const EVENT_DATA_MAX: usize = super::transport::EVENT_CEILING;

/// One event of a stream.
#[derive(Debug, PartialEq, Eq)]
pub struct StreamEvent {
    /// The `data` lines, joined by newlines.
    pub data: String,
    /// The `event` line, where the block had one.
    pub name: Option<String>,
    /// The id in force, where one was set.
    pub id: Option<String>,
}

/// Every event `events()` gives for a reply with the body `sent`, which arrives
/// in pieces of at most `chunk` octets, and whether the walk came to the end of
/// the body. It is `false` where the walk threw.
///
/// # Panics
///
/// On a `FATAL`, which is a bug.
#[must_use]
pub fn stream_events(sent: &[u8], chunk: usize) -> (Vec<StreamEvent>, bool) {
    walked(sent, chunk, &EVENTS, Framing::Events, |event| {
        let event = event.obj_ptr().expect("an event is an object");
        let text = |at: usize| {
            crate::instance::slot(event, at)
                .as_text()
                .map(str::to_owned)
        };
        StreamEvent {
            data: text(EVENT_DATA_AT).expect("an event has its data"),
            name: text(EVENT_DATA_AT + 1),
            id: text(EVENT_DATA_AT + 2),
        }
    })
}

/// Every line `lines()` gives for a reply with the body `sent`, as
/// [`stream_events`] does for events.
///
/// # Panics
///
/// On a `FATAL`, which is a bug.
#[must_use]
pub fn stream_lines(sent: &[u8], chunk: usize) -> (Vec<String>, bool) {
    walked(sent, chunk, &LINES, Framing::Lines, |line| {
        line.as_text().expect("a line is a string").to_owned()
    })
}

/// Each element of one walk over `sent`, read with `read`, and whether the walk
/// came to its end.
fn walked<T>(
    sent: &[u8],
    chunk: usize,
    class: &'static CoreClass,
    framing: Framing,
    read: impl Fn(Value) -> T,
) -> (Vec<T>, bool) {
    let mut ctx = Ctx::buffered();
    let Some(body) = super::transport::fuzz_door::streamed(sent, chunk) else {
        return (Vec::new(), false);
    };
    let key = Value::uint(ctx.hold_open_reader(Box::new(body)));
    let walk = match framing {
        Framing::Events => event_walk(key),
        Framing::Lines | Framing::Chunks => walk(class, key),
    };
    #[expect(
        unsafe_code,
        reason = "both functions build a new instance with one reference its caller owns"
    )]
    // SAFETY: as the reason says, and the copy it takes over is not used again.
    let walk = unsafe { Owned::adopt(walk) };
    let object = walk.get().obj_ptr().expect("a walk is an object");
    let mut found = Vec::new();
    loop {
        match verdict(step(&mut ctx, walk.get(), class, framing)) {
            None => return (found, false),
            Some(more) if more.as_bool() == Some(true) => {
                found.push(read(crate::instance::slot(object, READER_CURRENT_AT)));
            }
            Some(_) => return (found, true),
        }
    }
}
