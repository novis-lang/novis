//! How far a statement goes past the memory limit of its request, for the tests of each wire
//! driver.

use std::cell::Cell;
use std::io::{self, Read, Write};

use crate::conn::State;

/// The length of the long value that these tests bind.
pub(crate) const LONG: usize = 1 << 20;

/// A server that gives a fixed answer and keeps nothing of what it is sent, so the driver's own
/// memory is all that a test measures.
pub(crate) struct Sink<'a> {
    answer: &'a [u8],
    written: usize,
}

impl<'a> Sink<'a> {
    /// A server that sends `answer`.
    pub(crate) fn of(answer: &'a [u8]) -> Self {
        Sink { answer, written: 0 }
    }
}

impl Write for Sink<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.written += buf.len();
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Read for Sink<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.answer.read(buf)
    }
}

/// The most bytes that `read` holds past its memory limit, over limits from 1 to 16 MiB. What
/// `read` borrows was made before the limit, so it counts against none.
pub(crate) fn most_past_the_limit_in(read: impl Fn()) -> usize {
    let mut most = 0;
    for limit in (1..=16).map(|step: usize| step << 20) {
        let mut ctx = nvs_runtime::Ctx::new(nvs_runtime::OutputSink::Sink);
        ctx.set_memory_limit(limit);
        read();
        most = most.max(ctx.memory_peak().saturating_sub(limit));
    }
    most
}

/// The most bytes that `statement` holds past its memory limit, over limits from 64 KiB to 48 MiB.
///
/// `statement` runs one on a new connection to a [`Sink`] that sends `answer`. A statement past
/// the limit is an `OutOfMemory` error, and nothing of it was sent, so its connection is idle.
///
/// # Panics
///
/// When `statement` fails in another way, and when it fails or runs under every limit.
pub(crate) fn most_past_the_limit(
    answer: &[u8],
    statement: impl Fn(&mut Sink<'_>, &Cell<State>) -> io::Result<()>,
) -> usize {
    let (mut most, mut ran, mut refused) = (0, 0, 0);
    // Each power of two, and the middle to the next one.
    let limits = (16..=25).flat_map(|power| [1_usize << power, 3 << (power - 1)]);
    for limit in limits {
        let mut ctx = nvs_runtime::Ctx::new(nvs_runtime::OutputSink::Sink);
        ctx.set_memory_limit(limit);
        let mut server = Sink::of(answer);
        let state = Cell::new(State::Idle);
        match statement(&mut server, &state) {
            Ok(()) => ran += 1,
            Err(error) => {
                assert_eq!(error.kind(), io::ErrorKind::OutOfMemory, "{error}");
                assert_eq!(server.written, 0, "nothing of the statement was sent");
                assert_eq!(state.get(), State::Idle);
                refused += 1;
            }
        }
        most = most.max(ctx.memory_peak().saturating_sub(limit));
    }
    assert!(ran > 0, "the statement runs under no limit");
    assert!(refused > 0, "the statement runs under every limit");
    most
}
