//! The accept loop: one listening socket, one coroutine per connection, and one
//! `hyper` connection future driven on that coroutine's own stack.
//!
//! `rule:concurrency/one-future-per-connection`
//! is the seam and [`crate::io`] is the adapter; this module is what puts a
//! socket on either end of them. Its whole shape is three lines: accept, spawn
//! a child task, and [`nvs_host::block_on()`] the connection on that child.
//! Nothing is queued, nothing is polled centrally, and there is no executor —
//! a connection is a coroutine, and a coroutine is what the scheduler already
//! has.
//!
//! # One connection per coroutine, and the accept loop is a task too
//!
//! [`serve_on_this_core`] runs *as a task*, so every connection it accepts is
//! its child ([`nvs_host::spawn_child`], `rule:concurrency/a-child-belongs-to-the-calling-task`'s "each is a child of the
//! calling task"). That is not a convenience: it is what makes a connection
//! cancellable with the server, and it is the tree
//! `rule:concurrency/nothing-is-still-running-when-a-call-returns`
//! reads when it has to prove nothing is still running. A loop that spawned
//! roots would have to grow its own registry of live connections and its own
//! shutdown, both of which the task tree already is.
//!
//! **What it spends**, per `rule:programs/memory-priority`:
//! one coroutine stack and one `hyper` connection state per connection being
//! served, plus the accepting task's own, plus — while a request is actually
//! running on one of them — that request's isolate, which is one `Ctx` and one
//! pooled task stack under
//! `rule:security/isolate-budget-is-the-trees`
//! 's accounting. O(in-flight) at both levels: nothing is held per connection
//! already closed or per request already answered.
//!
//! # What this loop does not decide, and who does
//!
//! - **No routing inside this loop.** The handler is still the caller's
//!   function; what [`crate::mount`] gives it is
//!   `rule:http-server/a-request-resolves-in-five-steps`
//!   's five steps to answer with, and [`Reply`] is the two things this loop
//!   can do with one. Nothing here reads a path from request bytes — that
//!   module's docs own the one place a remainder meets a filesystem, and
//!   `rule:http-server/a-path-is-never-derived-from-a-url` with it.
//! - **No file policy of its own, for a selection or for a program.** A
//!   [`crate::mount::What::Static`] selection is answered in full by
//!   [`crate::statics`] — `rule:http-server/static-serving-is-one-policy`'s
//!   `ETag`, `Range` and MIME policy, one policy in
//!   both deployments — and this loop only carries the [`Reply`] back. A
//!   request that *ran* and named a file with `Core\Response::sendFile` reaches
//!   that same policy through `sent`, so the two deployments and the two ways
//!   of choosing a file are one answer. What a *program's* own response may say
//!   is the next paragraph.
//! - **No response policy beyond a status.** A request that ran answers `200`
//!   carrying what it echoed, and one that did not answers `500` carrying
//!   nothing; `answer`'s own docs are the home of that second call.
//!   `rule:errors/renderings`'s rendering of a failure into a development response is the
//!   configuration slice's, because a mode is what decides it and this loop has
//!   not been given one.
//!   `rule:http-server/an-unsafe-or-unbounded-default-is-a-defect` is not
//!   on that list: `rule:http-server/secure-headers-with-nothing-written`'s
//!   header set is filled into every response this loop writes
//!   ([`crate::secure`]) and `rule:http-server/cors-is-closed-until-origins-are-named`'s
//!   closed CORS refuses a preflight above
//!   the handler ([`crate::cors`]), neither of which a mode changes.
//! - **The accept loop backs off.** `rule:http-server/the-server-block-is-boot-class`'s last process-wide bound, as
//!   `rule:http-server/the-accept-loop-backs-off`
//!   states it: an `accept` failure that clears on its own, such as descriptor
//!   exhaustion, is waited out instead of ending the loop, and logged once per
//!   window instead of once per attempt. [`AcceptBackoff`] is both halves and
//!   nothing else in this file knows the condition. `max_in_flight` is here
//!   too: [`crate::admit`] is the
//!   memory condition and the counter, and the refusal is taken in the service below
//!   *before* the handler is asked for a [`Reply`], which is the order
//!   `rule:http-server/max-in-flight-refuses-before-allocating` makes
//!   the whole point of the valve. The four waits are here too:
//!   [`crate::io::Phase`] is which one is in force, and the connection loop
//!   below is what moves it.
//! - **A TLS handshake on this plain listener is named.** `hyper` answers it
//!   the bare `400` it gives any head it cannot parse. On that failed path
//!   alone, [`serve_connection`] reads the first two bytes `hyper` kept, and
//!   [`OncePerWindow`] limits the warning to one line a minute per listener.
//! - **One core.** The name says so: a listener bound once and handed to several
//!   cores through [`nvs_host::NvsListener::from_std`] is the fan-out, and it is
//!   the same loop on each of them.
//!
//! # What it costs
//!
//! Each core keeps one [`Record`] of the standing configuration: the publish,
//! its generation and the core's own render of the response policy
//! ([`OnCore`]). A request loads the holder's generation once and takes an
//! `Rc` clone of the record, with no lock and no write another core sees. A
//! reload replaces the record at the next request on each core, which renders
//! the policy again. That is one record per core, a few hundred bytes, and no
//! cost that grows with traffic.
//!
//! The rest of a request's shared writes are counted by
//! `nvs_diagnostics::shared` and bounded by `nvs-cli`'s keep-alive test: 16 in
//! a debug build, for one keep-alive request to a mount's compiled entry.

use parking_lot::Mutex;
use std::cell::{Cell, RefCell};
use std::convert::Infallible;
use std::io;
use std::io::{Read as _, Seek as _};
use std::ops::ControlFlow;
use std::path::Path;
use std::pin::Pin;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::task::{Context, Poll};
use std::time::{Duration, Instant};

use hyper::body::{Body, Bytes, Frame, Incoming, SizeHint};
use hyper::header::{self, HeaderName, HeaderValue};
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{HeaderMap, Request, Response, StatusCode};
use nvs_config::Waits;
use nvs_host::{
    Completion, Isolate, NvsConnection, NvsListener, Output, PastWallTime, Running, Waiting, Wake,
    block_on, spawn_child, suspend_current,
};
use nvs_runtime::host::Woken;
use nvs_runtime::spool::Refused;
use nvs_runtime::stream;
use nvs_runtime::{Ctx, Drain, OutputSink, TaskRoot};

use crate::ConnectionIo;
use crate::admit::Admission;
use crate::body::Supply;
use crate::cors::Cors;
use crate::forwarded::{Arrival, Origin, Trusted};
use crate::io::Phase;
use crate::secure::{Scheme, Secure};
use crate::statics;

/// A response body: one this server already holds in full, or one an isolate
/// writes over time.
///
/// A type of ours rather than `http-body-util`'s `Full` and its streaming
/// siblings, and that is a dependency not taken rather than a wheel reinvented.
/// Both shapes are decided before they reach here: a whole body is the output
/// an isolate produced (`rule:tooling/echo-always-has-a-sink`
/// 's table binds `echo` to the response body), a buffer the runtime hands over
/// whole; a streamed one is [`nvs_runtime::stream::Drain`], whose wake pair and
/// one-chunk-in-flight bound are that module's and not a generic stream's. What
/// an adapter crate would want is a `futures` `Stream` to adapt *from*, which
/// neither arm is.
///
/// The arms differ on the wire in exactly one place, and it is
/// [`Body::size_hint`]. A whole body and a file report their exact length,
/// which is what makes `hyper` send a `Content-Length`; a stream reports no
/// exact size, which is what makes `hyper` chunk it.
#[derive(Debug)]
pub enum Answer {
    /// The bytes are already here, and go out one frame per chunk.
    ///
    /// Almost every body is one chunk. A large `Core\Response::sendJson` document
    /// is many, and sending them one by one is what keeps the document from
    /// being joined into a second copy (`nvs_runtime::Ctx::write_body_chunks`).
    /// The length is still known, so `Content-Length` states it.
    Whole {
        /// The next frame, and `None` once every chunk is sent.
        head: Option<Bytes>,
        /// The chunks after `head`, in order. Empty for a body of one chunk,
        /// so that body allocates no list.
        rest: std::collections::VecDeque<Bytes>,
    },
    /// A file on disk, read one [`FILE_CHUNK`] at a time while `hyper` writes
    /// it ([`crate::statics`]'s body for a file it opened).
    ///
    /// `hyper` polls a body only when its write buffer has room, so what one
    /// response holds is one chunk and that buffer, whatever the file's size.
    /// Each chunk is read by one [`nvs_host::blocking::run`] job, with the file
    /// moved into the job and back, so the core serves other connections while
    /// the disk answers (`rule:http-server/a-core-is-never-blocked-on-a-syscall`).
    /// The first job seeks to the window's start. A `HEAD` reads nothing,
    /// because `hyper` never polls its body. A chunk the lookup already read
    /// ([`crate::statics::Prefetch`]) goes out first, with no job.
    File {
        /// The open file, positioned at the next byte to send once `seek` is
        /// done. `None` only while a job holds it, or after it was lost to a
        /// job that panicked.
        file: Option<std::fs::File>,
        /// The window's first bytes, already read, and `None` once sent or
        /// where nothing was read ahead.
        head: Option<Bytes>,
        /// Where the first read starts, which the first job seeks to, and
        /// `None` where the file is already positioned there.
        seek: Option<u64>,
        /// How many bytes are still to be sent, which `Content-Length` stated.
        left: u64,
    },
    /// The bytes arrive while the response is being sent —
    /// `rule:concurrency/a-stream-that-outlives-its-request-is-a-connection`'s
    /// two spellings, which differ in whose isolate holds the writing half and
    /// not in what this end does with it.
    Streaming {
        /// Where the writing isolate's chunks arrive.
        drain: stream::Drain,
        /// The bounds an event stream is held inside — its keep-alive clock
        /// and its lifetime. `None` for a request-scoped stream, and that is
        /// the line the two spellings differ on here: a streamed response is
        /// bounded by the request writing it
        /// (`rule:http-server/a-requests-blast-radius-is-bounded-at-four-tiers`),
        /// so a program that goes quiet inside one is a program the request's
        /// own ceiling is already answering for. An event stream outlives
        /// every ceiling but the connection's, and quiet is the state it is
        /// designed to spend most of its life in.
        alive: Option<crate::bounds::EventStream>,
        /// The drain period a request-scoped stream ends at, and `None` for an
        /// event stream, whose `alive` ends it under a drain instead.
        cut: Option<DrainCut>,
        /// How many bytes are still to be sent, where the program stated the
        /// body's length and `Content-Length` says so, and `None` for a
        /// chunked body. A writer that ends before this is zero ends the body
        /// in [`BodyCut::StreamEndedEarly`].
        left: Option<u64>,
        /// The debug spool's recording of the chunks sent, where the
        /// `request` line records the response body (`crate::spooled`).
        tail: Option<crate::spooled::Tail>,
        /// Whether a poll found the program stopped and yielded once before
        /// its [`BodyCut::ProgramStopped`]. `hyper` drops the connection on a
        /// body's error without writing what it framed in the same loop, so
        /// the yield is what lets it flush every chunk sent before the cut.
        stopped: bool,
    },
}

/// The end of a request-scoped stream's drain period
/// (`rule:concurrency/a-drain-closes-a-connection-cleanly`): the connection's
/// own period, read off the same cell the adapter's waits and the service's
/// cut read, so all three end at one instant.
///
/// `due` is the connection loop's `cut_due`, filed on every poll so the loop
/// wakes at the period's end (`crate::bounds::wake_at` owns why the wake is the
/// loop's). It is emptied when the body is dropped, so a stream that ended
/// leaves no deadline behind for the next request.
#[derive(Debug)]
pub struct DrainCut {
    draining: Draining,
    seen: crate::io::DrainSeen,
    period: Duration,
    due: Rc<Cell<Option<Instant>>>,
}

impl DrainCut {
    /// Whether the period has ended. Files its end for the loop's wake when a
    /// drain has begun, and nothing when none has.
    fn reached(&self) -> bool {
        let at = self
            .draining
            .is_draining()
            .then(|| self.seen.period_ends(self.period));
        self.due.set(at);
        at.is_some_and(|at| at <= Instant::now())
    }
}

impl Drop for DrainCut {
    fn drop(&mut self) {
        self.due.set(None);
    }
}

/// How many bytes of a file [`Answer::File`] reads per frame: the size
/// `Core\Response::sendFile` writes in off a request, so a file costs the same
/// per step on both paths.
pub const FILE_CHUNK: usize = 64 * 1024;

/// How many header lines a request head may have, `Host` included:
/// `rule:http-server/a-request-head-has-at-most-100-header-lines`. The 101st is
/// answered `431` and the connection is closed.
///
/// `hyper`'s own default, set here by name so the bound is this server's and
/// does not move with `hyper`'s version. `hyper` parses a head into an array of
/// this many entries, so it is also what one head costs to parse.
pub const MAX_HEADER_LINES: usize = 100;

/// The most bytes a connection's read buffer may hold, and so the longest a
/// request head may be. A head that does not end inside it is answered `431`
/// and the connection is closed.
///
/// `hyper`'s own default, 8 KiB plus 4 KiB for each of [`MAX_HEADER_LINES`],
/// set here by name for that constant's reason: the bound is this server's and
/// does not move with `hyper`'s version. A head of exactly this many bytes is
/// answered, and one byte more is `431`
/// (`rule:http-server/a-request-head-has-at-most-100-header-lines`). `hyper`
/// alone holds that only while the head arrives in pieces, so
/// [`crate::heads::Scanner`] measures every head as well.
///
/// **What it spends**, as `a_connection_holds_its_read_buffer_as_measured`
/// reads it on one core on Windows. The buffer's capacity grows by doubling,
/// so a connection can hold up to twice this limit:
///
/// - an idle keep-alive connection after a small request: 24,292 bytes;
/// - a connection with `MAX_HEAD_BYTES - 1` bytes of an unfinished head:
///   801,332 bytes more;
/// - an idle keep-alive connection after a head of `MAX_HEAD_BYTES - 1024`
///   bytes: 802,404 bytes more. `hyper` keeps the grown buffer between
///   requests.
///
/// The limit is not lowered to bound this, because the same buffer is the
/// read size of a request body, and a smaller one makes an upload take more
/// reads. The server's memory limit bounds the total instead: connections
/// between requests are closed once it is full (`crate::shed`). The query
/// string and the cookies are inside the head, so this limit bounds them, and
/// they are parsed only when read, under the request's own memory limit.
pub const MAX_HEAD_BYTES: usize = 8192 + 4096 * MAX_HEADER_LINES;

/// The longest request target a request line may have, in bytes. One byte
/// more is answered `414` and the connection is closed.
///
/// `hyper`'s own limit, which it does not let a server set. It is named here
/// so a test pins it, and a `hyper` upgrade that moves it fails that test.
pub const MAX_URI_BYTES: usize = 65_534;

/// The longest a connection that is closing reads and discards what its peer
/// still sends, after its last response is written:
/// `rule:http-server/a-response-is-not-lost-to-an-unread-body`.
///
/// Long enough for a peer to read a response it was sent while it was still
/// sending a body, and short enough that a peer which never closes holds the
/// connection's coroutine for two seconds and no longer.
pub const LINGER: Duration = Duration::from_secs(2);

/// Why a response body ended before all of it was sent.
///
/// An error rather than an end, because an end makes `hyper` finish the
/// response — the terminating chunk of a stream, or nothing more of a body
/// whose `Content-Length` was stated — and a client would read a cut body as a
/// whole one. On an error `hyper` aborts the connection instead.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BodyCut {
    /// A request-scoped stream was still being written when the drain period
    /// ended.
    DrainPeriodEnded,
    /// A file had fewer bytes than its `Content-Length` stated, because it
    /// shrank while it was sent or a read failed.
    FileEndedEarly,
    /// A stream whose length was stated ended before it had written that many
    /// bytes, because the program ended or threw.
    StreamEndedEarly,
    /// The program writing a stream threw, met a limit or was cancelled
    /// before it finished the body (`nvs_runtime::stream::Emit::abort`).
    ProgramStopped,
}

impl std::fmt::Display for BodyCut {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::DrainPeriodEnded => "the drain period ended while the response was being written",
            Self::FileEndedEarly => "the file ended before the length the response stated",
            Self::StreamEndedEarly => "the stream ended before the length the response stated",
            Self::ProgramStopped => "the program stopped before it finished the response",
        })
    }
}

impl std::error::Error for BodyCut {}

impl Answer {
    /// The body a caller already has the bytes of.
    #[must_use]
    pub fn new(bytes: impl Into<Bytes>) -> Self {
        Self::Whole {
            head: Some(bytes.into()),
            rest: std::collections::VecDeque::new(),
        }
    }

    /// The body a run wrote, sent in the chunks it was written in.
    #[must_use]
    pub fn written(written: nvs_runtime::host::Written) -> Self {
        let (head, rest) = written.into_parts();
        Self::Whole {
            head: Some(head.into()),
            rest: rest.into_iter().map(Bytes::from).collect(),
        }
    }

    /// No body at all — a `204`, a `304`, or the answer to a `HEAD`.
    #[must_use]
    pub fn empty() -> Self {
        Self::Whole {
            head: None,
            rest: std::collections::VecDeque::new(),
        }
    }

    /// The `len` bytes of `file` starting at `at`, read while they are sent.
    ///
    /// Nothing is read or sought here. The first chunk's job seeks to `at`, and
    /// a seek that fails ends the body as a file that ended early does.
    #[must_use]
    pub fn file(file: std::fs::File, at: u64, len: u64) -> Self {
        Self::File {
            file: Some(file),
            head: None,
            seek: (at != 0).then_some(at),
            left: len,
        }
    }

    /// The `len` bytes of `file` starting at `at`, where `head` is the file's
    /// first bytes, already read, and the file is positioned after them.
    ///
    /// `head` is sent first when the window starts at `0` and covers it. Any
    /// other window drops it, and the first chunk's job seeks to `at`.
    #[must_use]
    pub fn begun(file: std::fs::File, head: Bytes, at: u64, len: u64) -> Self {
        let fits = at == 0 && u64::try_from(head.len()).is_ok_and(|read| read <= len);
        Self::File {
            file: Some(file),
            head: fits.then_some(head),
            seek: (!fits).then_some(at),
            left: len,
        }
    }

    /// A body an isolate writes over time, and the writing half to hand it.
    ///
    /// The send timeout and the message bound both come from the connection's
    /// own bounds and are read here, which is the only place either is read: a
    /// cell that chose its own would be a second bound beside
    /// `rule:concurrency/connection-bounds-are-finite`'s table, invisible to
    /// the operator reading that one. `message` rather than `frame` because
    /// nothing between a program and this cell is framed — what crosses whole
    /// is the chunk, which on an event stream is one event.
    #[must_use]
    pub fn stream(bounds: &crate::bounds::Connection) -> (stream::Emit, Self) {
        let (emit, drain) = stream::open(bounds.send, bounds.message);
        (
            emit,
            Self::Streaming {
                drain,
                alive: None,
                cut: None,
                left: None,
                tail: None,
                stopped: false,
            },
        )
    }

    /// [`Self::stream`], held inside the bounds an event stream has of its own: it
    /// writes `nvs_runtime::sse::KEEPALIVE` rather than letting `write_idle`
    /// close the connection under it, and it ends at the connection's lifetime
    /// however busy it was.
    ///
    /// The wait is taken rather than the interval, because
    /// `crate::bounds::heartbeat` is the one place the second is derived from
    /// the first and a caller passing its own interval would be a second bound
    /// beside `rule:concurrency/connection-bounds-are-finite`'s table.
    ///
    /// `due_at` is the connection loop's half of the clock, and
    /// `crate::bounds::wake_at` owns why the wake is arranged there rather than
    /// from inside this poll.
    ///
    /// `place` is the stream's place under `max_open`. Both halves hold it, so
    /// it comes back once the body is dropped and the isolate has ended.
    #[must_use]
    pub fn event_stream(
        place: crate::bounds::Slot,
        bounds: &crate::bounds::Connection,
        draining: &Draining,
        write_idle: Duration,
        due_at: crate::bounds::NextBeat,
    ) -> (stream::Emit, Self) {
        let place = Rc::new(place);
        let (emit, drain) = stream::open(bounds.send, bounds.message);
        let events = emit.holding(Rc::<crate::bounds::Slot>::clone(&place));
        (
            events,
            Self::Streaming {
                drain,
                alive: Some(crate::bounds::EventStream::opened(
                    place, bounds, draining, write_idle, due_at,
                )),
                cut: None,
                left: None,
                tail: None,
                stopped: false,
            },
        )
    }

    /// The bytes a whole body carries, empty where it carries none and empty
    /// for a file or a stream, whose bytes no caller here holds.
    ///
    /// A whole response body is one buffer this crate already has, so reading it
    /// needs no poll and no `Context`. That is what makes [`crate::statics`]'s
    /// cases assertions about *bytes* — the one range that was asked for, and
    /// the empty body of a `304` — rather than about a status and a header pair
    /// that happen to look right.
    ///
    /// A body of many chunks is joined here, which only a test does.
    #[must_use]
    pub fn bytes(&self) -> std::borrow::Cow<'_, [u8]> {
        match self {
            Self::Whole { head, rest } if rest.is_empty() => {
                std::borrow::Cow::Borrowed(head.as_deref().unwrap_or_default())
            }
            Self::Whole { head, rest } => std::borrow::Cow::Owned(
                head.iter()
                    .chain(rest)
                    .flat_map(|chunk| chunk.iter().copied())
                    .collect(),
            ),
            Self::File { .. } | Self::Streaming { .. } => std::borrow::Cow::Borrowed(&[]),
        }
    }
}

impl Body for Answer {
    type Data = Bytes;
    type Error = BodyCut;

    /// A whole body's one frame, then the end of the stream. A file's next
    /// chunk, read now, and [`BodyCut::FileEndedEarly`] where the file has
    /// fewer bytes than are left to send. Or, for a stream,
    /// whatever chunk the writing isolate has put in the cell, and
    /// [`Poll::Pending`] with this poll's waker left where the writer will fire
    /// it.
    ///
    /// **A stream carrying a heartbeat answers its own silence.** A poll that
    /// would have been `Pending` past the beat's due instant writes
    /// [`nvs_runtime::sse::KEEPALIVE`] instead, which is a comment line every
    /// client discards and the only thing that makes an idle event stream
    /// outlive `write_idle`. Every other answer is a byte that moved, so the
    /// interval starts again from it and a stream under load never writes one.
    ///
    /// **An event stream's first frame is its reconnection hint**, before any
    /// event and before the cell is read at all: it is a `retry:` block with no
    /// `data:` line, so a client takes the wait and dispatches nothing, and the
    /// wait is drawn for this stream alone (`crate::bounds::reconnect_hint`).
    ///
    /// **And an event stream that has met a bound ends here** — its lifetime,
    /// or the drain of a server shutting down — ahead of the cell rather than
    /// after it: a bound that let one more chunk out would be a bound the
    /// busiest stream is never held by, which is the half of
    /// `rule:concurrency/connection-bounds-are-finite` the word *however* is
    /// doing. Under a drain a stream with nothing to write ends on the poll
    /// that finds it idle, and one still writing ends at the drain period's
    /// end (`rule:concurrency/a-drain-closes-a-connection-cleanly`). Ending
    /// the body is the whole close on this door, which has no
    /// close frame and needs none: `hyper` writes the terminating chunk, the
    /// peer reads a stream that finished rather than a connection that was
    /// reset, and the hint above is what paces its way back.
    ///
    /// **A request-scoped stream ends in [`BodyCut::DrainPeriodEnded`] at the drain
    /// period's end**, also ahead of the cell. It has no way to say it was
    /// cut, so the error is what stops `hyper` from writing the terminating
    /// chunk, and the end of `serve_connection` abandons the program still
    /// writing it.
    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Self::Data>, Self::Error>>> {
        match &mut *self {
            Self::Whole { head, rest } => {
                let next = head.take();
                *head = rest.pop_front();
                Poll::Ready(next.map(|bytes| Ok(Frame::data(bytes))))
            }
            Self::File {
                file,
                head,
                seek,
                left,
            } => {
                if *left == 0 {
                    return Poll::Ready(None);
                }
                if let Some(head) = head.take() {
                    // `begun` keeps a head only where it fits in `left`.
                    *left -= u64::try_from(head.len()).unwrap_or(*left);
                    return Poll::Ready(Some(Ok(Frame::data(head))));
                }
                let take = usize::try_from(*left).map_or(FILE_CHUNK, |left| left.min(FILE_CHUNK));
                let Some(open) = file.take() else {
                    *left = 0;
                    return Poll::Ready(Some(Err(BodyCut::FileEndedEarly)));
                };
                let at = seek.take();
                // One job per chunk: the seek, if any, and the read. The file
                // comes back with the bytes, so the next chunk reads on from it.
                let (open, chunk) = nvs_host::blocking::run(move || {
                    let mut open = open;
                    let mut chunk = vec![0_u8; take];
                    crate::mount::file_call();
                    let read = at.is_none_or(|at| open.seek(io::SeekFrom::Start(at)).is_ok())
                        && open.read_exact(&mut chunk).is_ok();
                    (open, read.then_some(chunk))
                });
                *file = Some(open);
                let Some(chunk) = chunk else {
                    *left = 0;
                    return Poll::Ready(Some(Err(BodyCut::FileEndedEarly)));
                };
                // `take` is at most `left`, so this neither widens past it nor
                // wraps.
                *left -= u64::try_from(take).unwrap_or(*left);
                Poll::Ready(Some(Ok(Frame::data(Bytes::from(chunk)))))
            }
            Self::Streaming {
                drain,
                alive,
                cut,
                left,
                tail,
                stopped,
            } => {
                if cut.as_ref().is_some_and(DrainCut::reached) {
                    return Poll::Ready(Some(Err(BodyCut::DrainPeriodEnded)));
                }
                if let Some(alive) = alive {
                    if let Some(opening) = alive.opening() {
                        return Poll::Ready(Some(Ok(Frame::data(Bytes::from(opening)))));
                    }
                    if alive.over() {
                        alive.ended();
                        return Poll::Ready(None);
                    }
                }
                match drain.next_chunk(cx.waker()) {
                    stream::Drained::Chunk(chunk) => {
                        if let Some(alive) = alive {
                            alive.moved();
                        }
                        // The writing member refuses a chunk past the window,
                        // so this only meets a writer that does not count. Its
                        // bytes would run past `Content-Length`, which is a cut
                        // rather than a longer body.
                        if let Some(left) = left {
                            let Some(rest) = u64::try_from(chunk.len())
                                .ok()
                                .and_then(|len| left.checked_sub(len))
                            else {
                                *left = 0;
                                return Poll::Ready(Some(Err(BodyCut::StreamEndedEarly)));
                            };
                            *left = rest;
                        }
                        if let Some(tail) = tail {
                            tail.push(&chunk);
                        }
                        Poll::Ready(Some(Ok(Frame::data(Bytes::from(chunk)))))
                    }
                    stream::Drained::Pending => {
                        if let Some(alive) = alive
                            && alive.drain_begun()
                        {
                            alive.ended();
                            return Poll::Ready(None);
                        }
                        if alive.as_mut().is_some_and(crate::bounds::EventStream::due) {
                            Poll::Ready(Some(Ok(Frame::data(Bytes::from_static(
                                nvs_runtime::sse::KEEPALIVE,
                            )))))
                        } else {
                            Poll::Pending
                        }
                    }
                    stream::Drained::Ended => {
                        if let Some(alive) = alive {
                            alive.ended();
                        }
                        if let Some(tail) = tail {
                            tail.ended();
                        }
                        if left.is_some_and(|left| left > 0) {
                            *left = Some(0);
                            return Poll::Ready(Some(Err(BodyCut::StreamEndedEarly)));
                        }
                        Poll::Ready(None)
                    }
                    stream::Drained::Aborted => {
                        // `hyper` writes the chunks it took into its buffer
                        // and flushes them only once a poll is pending, so
                        // one yield sends them before the error drops the
                        // connection.
                        if !*stopped {
                            *stopped = true;
                            cx.waker().wake_by_ref();
                            return Poll::Pending;
                        }
                        if let Some(alive) = alive {
                            alive.ended();
                        }
                        Poll::Ready(Some(Err(BodyCut::ProgramStopped)))
                    }
                }
            }
        }
    }

    fn is_end_stream(&self) -> bool {
        match self {
            Self::Whole { head, .. } => head.is_none(),
            Self::File { left, .. } => *left == 0,
            // A stated length that is all sent is over. Otherwise whether a
            // stream is over is the cell's answer and it is given by taking
            // from it, so the honest answer before a poll is "no".
            Self::Streaming { left, .. } => *left == Some(0),
        }
    }

    fn size_hint(&self) -> SizeHint {
        match self {
            Self::Whole { head, rest } => {
                let len = head.iter().chain(rest).map(Bytes::len).sum::<usize>();
                // Widening on every target this builds for; the fallible
                // spelling is here because the lint policy has no exception for
                // a cast that happens to be safe.
                SizeHint::with_exact(u64::try_from(len).unwrap_or(u64::MAX))
            }
            Self::File { left, .. } => SizeHint::with_exact(*left),
            // A stated length is exact, so `hyper` states `Content-Length`.
            // Without one there is no exact size, which leaves `hyper`
            // chunking it.
            Self::Streaming { left, .. } => {
                left.map_or_else(SizeHint::default, SizeHint::with_exact)
            }
        }
    }
}

/// The old path pattern a [`Reply::moved`] answered, carried on the response
/// to the `route` label the loop counts it under.
#[derive(Clone, Debug)]
struct MovedLabel(Box<str>);

/// What a handler answers one request with — `rule:http-server/a-request-resolves-in-five-steps`'s outcomes, as the
/// two things this loop can do with them.
///
/// A handler used to answer with an [`Isolate`] and nothing else, which was
/// `rule:http-server/a-request-resolves-in-five-steps` with only step 5 in it. Step 1's third arrow is a `404` and
/// step 3 is a file's bytes, and neither is a program: they are responses this
/// server already holds in full, so the type says so rather than a handler
/// inventing an isolate whose only job is to `echo` a status.
///
#[derive(Debug)]
pub enum Reply {
    /// Run this isolate as a child of the connection, and answer with what it
    /// echoed — the five steps' steps 4 and 5, and `rule:security/sink-predicate`'s table.
    ///
    /// **The second field is the connection's half of that request's body**, and
    /// it comes back out of the handler because it may not travel with the
    /// isolate: `hyper`'s [`Incoming`] is polled with the *connection's*
    /// context, and the isolate is a different task
    /// ([`crate::body`]'s module docs are the whole argument). `None` where the
    /// request carried no body, which is also what leaves
    /// [`nvs_runtime::Inbound::has_body`] false.
    ///
    /// **The third field is the snapshot the program runs under**, which the
    /// door writes onto the request's context in place of the host's
    /// (`rule:config/every-matching-app-block-applies-least-specific-first`): the
    /// one the handler took for the selected entry out of the publish of the
    /// record the door handed it ([`Record::published`]). `None` runs the program under the
    /// host's snapshot, which is what a handler with no `[[app]]` roster to
    /// match has.
    ///
    Run(Isolate, Option<Supply>, Option<Arc<nvs_config::Snapshot>>),
    /// [`Reply::Run`] for a program that calls `Core\Router::dispatch`, with
    /// the [`Rerun`] that builds a second isolate for the request when its
    /// memory or CPU-time limit stops the first
    /// (`rule:routing/a-gate-answers-around-every-handler`).
    Gated(
        Isolate,
        Option<Supply>,
        Option<Arc<nvs_config::Snapshot>>,
        Rerun,
    ),
    /// Answer with this, having run nothing: the five steps' step 1 `404`, step 3's static
    /// file, and every refusal a mount table can reach before a program exists.
    Done(Response<Answer>),
}

/// The second run of a request whose first a memory or CPU-time limit stopped:
/// the same program, the same request with no body, and
/// `nvs_runtime::routes::Refusal::Limit` on its carrier, so that its gate's
/// `failed` answers. The door builds it, because the door is what knows how a
/// carrier is made, and only for a run that has stopped.
///
/// **What it spends:** whatever the closure keeps of the request for as long
/// as the first run lasts. The door keeps a second handle on the first
/// carrier's head (`nvs_runtime::Head`), so the rerun reads the same buffer,
/// and a request that is never run again copies nothing. `hyper`'s own head is
/// freed once the body is split.
pub struct Rerun(Box<dyn FnOnce() -> Isolate>);

impl Rerun {
    /// The rerun `build` makes when it is asked for.
    pub fn new(build: impl FnOnce() -> Isolate + 'static) -> Self {
        Self(Box::new(build))
    }

    fn build(self) -> Isolate {
        (self.0)()
    }
}

/// The two halves of a [`Reply::Run`] or [`Reply::Gated`], and a
/// [`Reply::Done`]'s answer as the error.
type Started = (
    Isolate,
    Option<Supply>,
    Option<Arc<nvs_config::Snapshot>>,
    Option<Rerun>,
);

impl Reply {
    /// What is run for this reply, with the [`Rerun`] a gated one carries, or
    /// the answer of one that runs nothing.
    #[expect(
        clippy::result_large_err,
        reason = "the answer moves once, into the one caller's match; a box would allocate per static answer"
    )]
    fn started(self) -> Result<Started, Response<Answer>> {
        match self {
            Self::Run(isolate, supply, chosen) => Ok((isolate, supply, chosen, None)),
            Self::Gated(isolate, supply, chosen, rerun) => {
                Ok((isolate, supply, chosen, Some(rerun)))
            }
            Self::Done(response) => Err(response),
        }
    }
}

impl std::fmt::Debug for Rerun {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Rerun")
    }
}

impl Reply {
    /// A bodiless response carrying `status` — the shape every refusal in this
    /// crate takes until a mode says one may say more
    /// ([`answer`]'s docs own that direction).
    #[must_use]
    pub fn status(status: StatusCode) -> Self {
        let mut response = Response::new(Answer::empty());
        *response.status_mut() = status;
        Self::Done(response)
    }

    /// An empty answer with `status`, for a request the door refused for `cause`. The cause is
    /// carried on the response to the debug spool's `request` line ([`refused_for`]).
    #[must_use]
    pub fn refused(status: StatusCode, cause: Refused) -> Self {
        let mut response = Response::new(Answer::empty());
        *response.status_mut() = status;
        response.extensions_mut().insert(cause);
        Self::Done(response)
    }

    /// Run this isolate for a request that carries no body — [`Self::Run`] with
    /// nothing to supply, spelled so that a caller which never reads one does
    /// not have to name the half it has not got.
    #[must_use]
    pub fn run(isolate: Isolate) -> Self {
        Self::Run(isolate, None, None)
    }

    /// A body whose declared length is already over `[limits] upload_total`:
    /// `413`, before a mount is asked for a program.
    ///
    /// `rule:http-server/request-body-and-upload-total-are-two-caps`
    /// puts this refusal in the server rather than in each consumer, and
    /// before dispatch rather than after it, so that the honest oversized client
    /// never reaches application code and nothing has been allocated to tell it
    /// so. A peer that declares no length is bounded on the wire instead, by the
    /// supplier that is the only thing counting bytes.
    #[must_use]
    pub fn too_large() -> Self {
        Self::refused(StatusCode::PAYLOAD_TOO_LARGE, Refused::BodyLimit)
    }

    /// A checked unsafe verb the door could not tie to this deployment: `403`,
    /// before an isolate exists.
    ///
    /// `rule:security/csrf-is-on-by-default` is the decision and
    /// [`crate::route::csrf`] is where it is taken; this is only the status it
    /// comes out as. Bodiless like every other refusal here, and `403` rather
    /// than `400` because the request is well formed and this server is
    /// declining it — a distinction a browser's own reporting reads.
    #[must_use]
    pub fn forbidden() -> Self {
        Self::refused(StatusCode::FORBIDDEN, Refused::Csrf)
    }

    /// A request whose `Host` no mount may be matched against: `400`, before a
    /// mount is chosen.
    ///
    /// `rule:http-server/host-matching-is-on-the-host-part-only` is the
    /// decision and [`crate::mount::host_is_refused`] the question; the caller
    /// asks it and answers with this. Bodiless like every other refusal here.
    #[must_use]
    pub fn bad_host() -> Self {
        Self::refused(StatusCode::BAD_REQUEST, Refused::Host)
    }

    /// `rule:http-server/a-request-resolves-in-five-steps` step 1's third arrow — no mount covers the request, so
    /// there is no application to give it to and none to have written this.
    ///
    /// Spelled here rather than at each call site so that a caller does not have
    /// to depend on `hyper` to say the one thing every mount table says.
    #[must_use]
    pub fn not_found() -> Self {
        Self::refused(StatusCode::NOT_FOUND, Refused::NotFound)
    }

    /// A request to an old path: `308` with `location`, and `pattern` as its
    /// `route` label (`rule:routing/a-moved-route-redirects`).
    ///
    /// [`crate::route::moved`] builds `location` from bytes the request line
    /// already carried, so it is always a valid header value. One that is not
    /// is answered `404`, which no compiled table reaches.
    #[must_use]
    pub fn moved(location: &str, pattern: &str) -> Self {
        let Ok(value) = HeaderValue::from_str(location) else {
            return Self::not_found();
        };
        let mut response = Response::new(Answer::empty());
        *response.status_mut() = StatusCode::PERMANENT_REDIRECT;
        response.headers_mut().insert(header::LOCATION, value);
        response
            .extensions_mut()
            .insert(MovedLabel(Box::from(pattern)));
        Self::Done(response)
    }

    /// A request a development server's host guard turned away
    /// ([`crate::mount::Resolved::Misdirected`]): `421 Misdirected Request`,
    /// carrying `host` for the access line, which names it and is written at
    /// `Warn` (`rule:http-server/a-development-server-answers-the-hosts-it-knows`).
    ///
    /// The body is one line of `text/plain` that names `[server]
    /// development_hosts` and the host to add, so the person at the browser
    /// can fix the setup. The guard runs only in development, and the host is
    /// the one the request sent, so the body tells a rebinding page nothing it
    /// did not have. Control characters in the host are written escaped.
    ///
    /// `421` and not the table's `404`: RFC 9110 § 15.5.20 is "this server
    /// does not answer for this host", and a `404` reads as a mount that does
    /// not exist.
    #[must_use]
    pub fn misdirected(host: Box<str>) -> Self {
        let shown = host.escape_default();
        let text = format!(
            "421 Misdirected Request: this development server does not answer for the host \"{shown}\".\n\
             Add \"{shown}\" to development_hosts in the [server] block of nvs.toml to allow it.\n"
        );
        let mut response = Response::new(Answer::new(text));
        *response.status_mut() = StatusCode::MISDIRECTED_REQUEST;
        response.headers_mut().insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("text/plain; charset=utf-8"),
        );
        response.extensions_mut().insert(MisdirectedHost(host));
        response.extensions_mut().insert(Refused::Host);
        Self::Done(response)
    }

    /// The verb the peer wrote is outside the eight `Core\Http\Method` names, so
    /// no program is asked to answer it: `501`, before an isolate exists.
    ///
    /// `501` and not `405`, which is the route table's answer to a verb it knows
    /// standing at a path that does not accept it — a distinction RFC 9110 § 15.5
    /// draws and `Core\Router` owns the other half of. A verb this server has no
    /// case for is not implemented *anywhere* on it, and saying so before any
    /// application code runs is what keeps `Core\Request::method()`'s closed
    /// roster total: a member that answers one of eight cases can only do that if
    /// a ninth never reaches it.
    ///
    /// **The roster itself is `nvs_stdlib::request`'s**, which this crate has no
    /// dependency on and gains none for a list of eight words: the caller asks
    /// that crate and answers with this. `nvs-cli`'s handler is the one door
    /// today.
    #[must_use]
    pub fn not_implemented() -> Self {
        Self::refused(StatusCode::NOT_IMPLEMENTED, Refused::Method)
    }

    /// `rule:http-server/the-server-block-is-boot-class`'s probe, answered by a server that is accepting: `200`
    /// with an empty body, no dependency check and no version.
    ///
    /// Spelled here for [`not_found`](Reply::not_found)'s reason, and because
    /// the whole of the endpoint is its status — a body would be the thing
    /// `rule:http-server/health-path-is-off-and-checks-nothing` says it does not report.
    #[must_use]
    pub fn healthy() -> Self {
        Self::status(StatusCode::OK)
    }

    /// The same probe, answered by a server that has stopped accepting: `503`,
    /// still with an empty body.
    ///
    /// Deliberately not [`crate::admit`]'s `503`, which carries `Retry-After`
    /// because the condition it reports clears on its own. This one does not:
    /// the process is on its way out, and a proxy told to retry in a second
    /// would be told to come back to a socket that will not be there.
    #[must_use]
    pub fn draining() -> Self {
        Self::status(StatusCode::SERVICE_UNAVAILABLE)
    }

    /// The `health_path` probe as this server's own state — `200` while it accepts, `503`
    /// while it drains — which is the one place that choice is made.
    ///
    /// A server answering it from anywhere else would be a second reading of the
    /// same fact, and the fact is what a proxy takes an instance out of rotation
    /// on: the two answers have to change over at the instant the accept loop
    /// stops, which is [`Draining`]'s whole job.
    ///
    /// The response carries [`Probe`], which is how the door knows to write no
    /// access line for it.
    #[must_use]
    pub fn health(draining: &Draining) -> Self {
        let mut reply = if draining.is_draining() {
            Self::draining()
        } else {
            Self::healthy()
        };
        if let Self::Done(response) = &mut reply {
            response.extensions_mut().insert(Probe);
        }
        reply
    }
}

/// The mark [`Reply::health`] leaves on its response: the health probe writes
/// no access line (`rule:http-server/the-access-log-is-a-mode-default`),
/// whatever its status, because a proxy asks it every few seconds and its
/// `503` during a drain is the answer and not a failure.
#[derive(Clone, Copy)]
struct Probe;

/// Whether `response` is the health probe's — [`Reply::health`] marked it.
pub(crate) fn is_probe(response: &Response<Answer>) -> bool {
    response.extensions().get::<Probe>().is_some()
}

/// The host [`Reply::misdirected`] turned away, carried on its response to the
/// access line. Only a refused request allocates it.
#[derive(Clone)]
struct MisdirectedHost(Box<str>);

/// The host a development server's guard turned `response` away for, or `None`.
pub(crate) fn misdirected_host(response: &Response<Answer>) -> Option<&str> {
    response
        .extensions()
        .get::<MisdirectedHost>()
        .map(|MisdirectedHost(host)| &**host)
}

/// Why the door refused `response`, where it left a cause on it ([`Reply::refused`]).
pub(crate) fn refused_for(response: &Response<Answer>) -> Option<Refused> {
    response.extensions().get::<Refused>().copied()
}

/// Whether this server has stopped accepting — `rule:http-server/the-server-block-is-boot-class`'s drain, as the one
/// bit a probe and an application both read.
///
/// **A drain is begun by whatever is stopping, and the accept loop obeys it.**
/// What stops a process is outside this crate — a terminating signal or a
/// service manager — so each of those writes this
/// bit, and every accept loop in the process reads it and stops accepting.
/// [`serve_on_this_core`]'s `keep_serving` seam is the other direction, for a
/// loop that ends on its own terms, and its tail writes the bit as well: a loop
/// that has stopped accepting is draining however it was asked, and a probe
/// answering `200` for a socket that is already closed is exactly the window a
/// proxy uses this endpoint to avoid.
///
/// **The bit is [`nvs_runtime::Drain`] and this is the handle over it.** An
/// application reads the same drain through `Core\Server::isDraining()`, and
/// `nvs-stdlib` does not depend on this crate — so the fact sits in the crate
/// both rest on, and that module's docs own the atomic, its ordering, and why a
/// server that is this process takes the process's bit rather than one per
/// core. What lives here is the rule above: who may write it.
#[derive(Clone, Debug)]
pub struct Draining(Drain);

impl Draining {
    /// The process's drain — the handle a server that *is* this process takes,
    /// and so the one whose answer a proxy takes an instance out of rotation
    /// on.
    #[must_use]
    pub fn process() -> Self {
        Self(Drain::process())
    }

    /// A drain no other server in this process shares.
    ///
    /// For an accept loop whose stopping is not this process stopping — a
    /// second listener a harness ends on its own, and every test that runs this
    /// loop to completion beside others. [`nvs_runtime::drain`] owns why that
    /// is a case rather than an escape hatch.
    #[must_use]
    pub fn detached() -> Self {
        Self(Drain::detached())
    }

    /// Stop accepting: from here the probe answers `503`.
    ///
    /// Idempotent, because a drain that has begun cannot begin again and a
    /// second core reaching this is the same shutdown, not a new one.
    pub fn begin(&self) {
        self.0.begin();
    }

    /// Whether the drain has begun.
    #[must_use]
    pub fn is_draining(&self) -> bool {
        self.0.is_draining()
    }

    /// The bit itself, for a caller that needs to **park** on the drain rather
    /// than read it: [`serve_on_this_core`] registers a wake against it so that
    /// a loop parked in `accept` is told rather than finding out when the next
    /// connection arrives, and `nvs_host::worker::register_this_core` gives the
    /// receptionist a serving core offers itself through the same ending.
    ///
    /// [`nvs_runtime::Drain::wake_at_drain`] is the whole of what this adds over
    /// the handle — beginning a drain and reading one are already here — and
    /// what is behind it is the process's own bit, which
    /// [`nvs_runtime::Drain::process`] hands to anybody who asks for it.
    pub fn bit(&self) -> &Drain {
        &self.0
    }

    /// The drain a connection accepted under the tree `generation` reads: this
    /// server's drain joined with that tree's, so a stop and a reload both
    /// close it the same way.
    ///
    /// An accept loop makes one per tree, and each connection it accepts adds
    /// a wake to it, so it has room for [`Generations::fresh`]'s count of
    /// wakes from the start, for that function's reason.
    fn for_connection(&self, generations: &Generations, generation: u64) -> Self {
        let drain = Drain::any_of(&[&self.0, &generations.drain_for(generation)]);
        drain.reserve(nvs_host::scheduler::TASK_CAPACITY);
        Self(drain)
    }
}

/// The drain of the connections accepted under each published tree.
///
/// `rule:concurrency/a-drain-closes-a-connection-cleanly` gives a reload the
/// ending a stop has, so the connections accepted under the tree a reload
/// replaces are drained, and the accept loop keeps accepting under the new
/// one. One drain is held, the newest tree's. A newer generation begins it and
/// takes its place, whether a reload ([`Generations::retire_before`]) or an
/// accept loop that saw the newer tree first ([`Generations::drain_for`]) asks.
/// So a connection accepted between the publish and the reload's call is
/// still given the new tree's drain.
///
/// Memory: one drain per tree that still has a connection open, freed with the
/// last of them.
#[derive(Debug)]
pub struct Generations(Mutex<(u64, Drain)>);

impl Default for Generations {
    fn default() -> Self {
        Self(Mutex::new((0, Self::fresh())))
    }
}

impl Generations {
    /// A new tree's drain, with room for `TASK_CAPACITY` connections' wakes.
    ///
    /// Each connection accepted under the tree adds a wake to this drain's
    /// list and takes it out when it closes. The list keeps its room, so
    /// without this the first connection makes it, and each new peak of open
    /// connections grows it. The resting live heap then moves with which
    /// connection came first (`rule:programs/memory-comes-back-to-its-baseline`).
    /// **What it spends:** about 3.2 KB per tree a connection still holds.
    fn fresh() -> Drain {
        let drain = Drain::detached();
        drain.reserve(nvs_host::scheduler::TASK_CAPACITY);
        drain
    }

    /// The drain of the connections accepted under the tree `generation`. It
    /// has already begun when a newer tree has been published.
    pub fn drain_for(&self, generation: u64) -> Drain {
        let mut held = self.held();
        if generation < held.0 {
            let retired = Drain::detached();
            retired.begin();
            return retired;
        }
        if generation > held.0 {
            held.1.begin();
            *held = (generation, Self::fresh());
        }
        held.1.clone()
    }

    /// Begin the drain of every connection accepted under a tree older than
    /// `generation`, which is the tree a reload has just published.
    pub fn retire_before(&self, generation: u64) {
        drop(self.drain_for(generation));
    }

    /// The held drain, locked.
    fn held(&self) -> parking_lot::MutexGuard<'_, (u64, Drain)> {
        self.0.lock()
    }
}

/// What every connection this server hands over is served under: `rule:http-server/the-server-block-is-boot-class`'s
/// valve, the published tree, the policy the boot resolved for it, and the
/// drains of the trees it has served.
///
/// One argument rather than one per policy because these are the *shared* half
/// of a connection's context, one valve and one holder for the whole process.
/// Nothing here is read per request but the holder's generation: each core
/// keeps its own [`Record`] of the standing publish and renders its own policy
/// into it ([`OnCore`]). A connection copies its waits and bounds out of its
/// core's record when it is accepted, and keeps that copy for its whole life.
/// A reload reaches the next connection, and drains the ones already open
/// ([`Generations`]).
#[derive(Clone, Debug)]
pub struct Serving {
    /// `rule:http-server/max-in-flight-refuses-before-allocating`'s in-flight
    /// ceiling, asked before the handler is.
    admission: Arc<Admission>,
    /// The header set, the cross-origin policy, the proxy list and the bounds
    /// the boot resolved, for the publish `current` held at
    /// [`booted_at`](Self::booted_at). A core copies it into its record while
    /// that publish stands, and never answers a request under this copy.
    boot: Arc<Policy>,
    /// The generation of `current` the boot policy was resolved for.
    booted_at: u64,
    /// The tree this instance is serving — `rule:config/the-config-is-an-immutable-snapshot`'s
    /// published set, which every core reads through its own record.
    ///
    /// The holder rather than the snapshot, so that a reload published while
    /// the server runs reaches the next request rather than the next start
    /// (`rule:config/the-config-is-an-immutable-snapshot`). A request that has begun is
    /// unaffected either way: it holds the record it took at its start.
    current: Arc<nvs_config::Current>,
    /// The drain of the connections accepted under each tree `current` has
    /// published, which a reload begins for the tree it replaced.
    generations: Arc<Generations>,
    /// Each core's load, which its accept loops read before every accept
    /// (`crate::share`). Empty, and so checking nothing, until
    /// [`sharing`](Self::sharing) sizes it.
    share: Arc<crate::share::Share>,
}

impl Serving {
    /// What a boot resolves, as the one argument every connection is served
    /// under, over a tree nothing publishes to.
    ///
    /// For a server whose configuration cannot move under it — every embedder
    /// and every test that is about something else. A process that reloads its
    /// configuration takes [`live`](Self::live) instead, since the holder is the
    /// thing a reload publishes into.
    #[must_use]
    pub fn new(
        admission: Arc<Admission>,
        secure: Arc<Secure>,
        trusted: Arc<Trusted>,
        cors: Arc<Cors>,
        snapshot: Arc<nvs_config::Snapshot>,
    ) -> Self {
        Self::live(
            admission,
            secure,
            trusted,
            cors,
            Arc::new(nvs_config::Current::new(snapshot)),
        )
    }

    /// [`new`](Self::new) over a holder somebody else publishes into.
    ///
    /// `secure`, `cors` and `trusted` are the policies for the snapshot
    /// `current` holds now. A snapshot published later gets policies derived
    /// from its own `[http]` block and `[server] trusted_proxies`
    /// ([`OnCore::standing`]).
    #[must_use]
    pub fn live(
        admission: Arc<Admission>,
        secure: Arc<Secure>,
        trusted: Arc<Trusted>,
        cors: Arc<Cors>,
        current: Arc<nvs_config::Current>,
    ) -> Self {
        let boot = Policy {
            secure: Secure::clone(&secure),
            cors: Cors::clone(&cors),
            trusted: Trusted::clone(&trusted),
            waits: None,
            bounds: crate::bounds::Connection::default(),
        };
        Self {
            admission,
            boot: Arc::new(boot),
            booted_at: current.generation(),
            current,
            generations: Arc::new(Generations::default()),
            share: Arc::default(),
        }
    }

    /// The same server, with each of `cores` cores accepting only while it
    /// holds at most its share of the process's load (`crate::share`). The
    /// boot of a server of several cores calls it once, before any core
    /// starts. It costs two cache lines per core.
    #[must_use]
    pub fn sharing(mut self, cores: usize) -> Self {
        self.share = Arc::new(crate::share::Share::for_cores(cores));
        self
    }

    /// How many cores have taken their seat in the process's share. A core
    /// takes it when its first accept loop starts.
    #[must_use]
    pub fn seated(&self) -> usize {
        self.share.seated()
    }

    /// Waits up to `within` for `cores` cores to take their seats
    /// ([`crate::share::Share::wait_seated`]), and answers whether they have.
    #[must_use]
    pub fn wait_seated(&self, cores: usize, within: std::time::Duration) -> bool {
        self.share.wait_seated(cores, within)
    }

    /// This core's seat in the process's share, or `None` for a server with
    /// no share or a core past its count.
    #[must_use]
    pub fn seat(&self) -> Option<crate::share::Seat> {
        let seat = crate::share::Seat::take(&self.share)?;
        self.share.follow(&self.admission);
        Some(seat)
    }

    /// The drains of the trees this server has accepted under, for whoever
    /// publishes into its holder: that publisher retires the old tree's
    /// connections with [`Generations::retire_before`].
    #[must_use]
    pub fn generations(&self) -> Arc<Generations> {
        Arc::clone(&self.generations)
    }

    /// The same, under the connection bounds a boot resolved, rather than under
    /// the ones this server ships. A snapshot published later brings the
    /// bounds its own `[server.connection]` block resolves to.
    ///
    /// A step after the constructor and not a parameter of it, because that is
    /// what the two callers are: a process that read a `[server.connection]`
    /// block takes this, and every embedder and every test that is about
    /// something else is served under
    /// [`crate::bounds::Connection::default`] — which is
    /// `rule:concurrency/connection-bounds-are-finite`'s point, that the
    /// unconfigured table is already a complete one.
    #[must_use]
    pub fn bounded_by(mut self, bounds: crate::bounds::Connection) -> Self {
        let mut boot = Policy::clone(&self.boot);
        boot.bounds = bounds;
        self.boot = Arc::new(boot);
        self
    }
}

/// The policies and the connection terms one published snapshot configures.
#[derive(Clone, Debug)]
struct Policy {
    /// `rule:http-server/secure-headers-with-nothing-written`'s header set,
    /// filled into every response this loop writes.
    secure: Secure,
    /// `rule:http-server/cors-is-closed-until-origins-are-named`'s cross-origin
    /// policy, asked of a preflight before the handler is. Closed is the
    /// default — [`crate::cors`] owns what that means and why the refusal is
    /// taken here rather than in an application.
    cors: Cors,
    /// `rule:http-server/trusted-proxies-is-empty-and-empty-reads-nothing`'s
    /// `[server] trusted_proxies`, resolved: who may assert a client address
    /// or a scheme. Empty is the default and means no forwarded header is read
    /// at all — [`crate::forwarded`] owns that difference.
    trusted: Trusted,
    /// `rule:http-server/the-server-block-is-boot-class`'s waits and
    /// `drain_timeout`, for a connection accepted under this snapshot. `None`
    /// for the snapshot [`Serving`] was built with: a connection accepted under
    /// it keeps the waits its caller handed [`serve_connection`].
    waits: Option<Waits>,
    /// `rule:concurrency/connection-bounds-are-finite`'s table, for a
    /// connection accepted under this snapshot.
    bounds: crate::bounds::Connection,
}

impl Policy {
    /// This policy with header values no other core shares.
    fn own(&self) -> Self {
        Self {
            secure: self.secure.own(),
            cors: self.cors.own(),
            trusted: self.trusted.clone(),
            waits: self.waits,
            bounds: self.bounds,
        }
    }

    /// The policy `snapshot` configures, rendered on this core.
    ///
    /// `[http.headers]`, `[http.cors]` and `[server] trusted_proxies` are
    /// `Reload`-class (`rule:config/reloadability-is-its-own-field`), so a
    /// reload that moves any of them reaches the next request. An entry of the
    /// proxy list that names no network is dropped here without a note: the
    /// boot is where one is reported. `held` gives the waits and the bounds
    /// where `snapshot` does not resolve them.
    fn of(snapshot: &nvs_config::Snapshot, held: &Self) -> Self {
        let http = snapshot.config.http.as_ref();
        let (trusted, _) = Trusted::of(
            snapshot
                .config
                .server
                .as_ref()
                .and_then(|server| server.trusted_proxies.as_deref())
                .unwrap_or_default(),
        );
        // A published tree passed `nvs_config::server::validate`, so neither
        // arm below fails. If one did, the connection keeps the numbers the
        // last snapshot gave it.
        let no_origins = std::collections::BTreeMap::new();
        let waits =
            nvs_config::server::waits_for(&snapshot.config, &no_origins).map_or(held.waits, Some);
        let bounds = nvs_config::server::connection_bounds_for(&snapshot.config, &no_origins)
            .map_or(held.bounds, crate::bounds::Connection::configured);
        Self {
            secure: Secure::of(http),
            cors: Cors::of(http),
            trusted,
            waits,
            bounds,
        }
    }
}

/// One core's record of the standing configuration: the publish, its
/// generation, and the policy this core rendered for it
/// (`rule:config/the-config-is-an-immutable-snapshot`).
///
/// The door hands it to the handler, so the host's snapshot the door answers
/// under and the entry's snapshot the program runs under come from one
/// publish. A reload between the two cannot split a request across them.
///
/// Nothing of a request is in it: every value is the same for every request
/// under one publish, and nothing is keyed by what a request sends
/// (`rule:security/no-cross-request-state`).
#[derive(Debug)]
pub struct Record {
    /// The generation of the holder `published` was read at.
    generation: u64,
    /// The publish standing when this record was made.
    published: Arc<nvs_config::Published>,
    /// The policy of the host's snapshot of `published`, rendered on this core.
    policy: Policy,
}

impl Record {
    /// The publish this record was made from, which a handler takes the
    /// selected entry's snapshot out of ([`nvs_config::Published::entry`]).
    #[must_use]
    pub fn published(&self) -> &Arc<nvs_config::Published> {
        &self.published
    }

    /// The generation of the holder [`published`](Self::published) was read
    /// at. A value a core keeps beside this record is current while this
    /// number has not moved.
    #[must_use]
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// The host's snapshot of [`published`](Self::published), which the door
    /// answers under.
    #[must_use]
    pub fn host(&self) -> &Arc<nvs_config::Snapshot> {
        self.published.host()
    }

    /// The waits and the connection bounds a connection accepted under this
    /// record is served under: the snapshot's, or `booted` and the bounds
    /// [`Serving::bounded_by`] set while the boot publish stands.
    fn connection_terms(&self, booted: Waits) -> (Waits, crate::bounds::Connection) {
        (self.policy.waits.unwrap_or(booted), self.policy.bounds)
    }
}

/// The record of one core, which [`serve_on_this_core`] builds before it
/// accepts and every request on the core reads.
///
/// A request loads the holder's generation once. An equal number means the
/// record stands, and the request takes an `Rc` clone of it with no lock and
/// no write another core sees. A moved number means the record is replaced
/// before the request is admitted, so a reload reaches every core at its next
/// request, and no request runs under a configuration older than the one
/// current when it started.
///
/// What it spends: one record per core, with one rendered policy of a few
/// hundred bytes, and one atomic load per request.
#[derive(Debug)]
pub struct OnCore {
    /// What every core serves under, which this core's connections read
    /// through this value.
    serving: Serving,
    /// The record a request starting now reads while the generation stands.
    record: RefCell<Rc<Record>>,
    /// The TLS handshakes this core's listener received, and the limit on the
    /// warning about them.
    tls_on_plain_port: OncePerWindow,
    /// The connections this core closed because the server's memory was full,
    /// and the limit on the warning about them (`crate::shed`).
    shed: crate::shed::Shed,
    /// The tasks this core had no stack for, and the limit on the warning
    /// about them ([`report_no_stack`]).
    no_stack: OncePerWindow,
}

impl OnCore {
    /// The record of the publish `serving`'s holder has now, with the boot's
    /// policy copied into it while that publish is the boot's.
    #[must_use]
    pub fn new(serving: Serving) -> Self {
        let record = RefCell::new(Rc::new(Self::made(&serving, &serving.boot)));
        Self {
            serving,
            record,
            tls_on_plain_port: OncePerWindow::new(Instant::now()),
            shed: crate::shed::Shed::new(Instant::now()),
            no_stack: OncePerWindow::new(Instant::now()),
        }
    }

    /// A record of the publish standing now. `held` gives the waits and the
    /// bounds a snapshot does not resolve.
    fn made(serving: &Serving, held: &Policy) -> Record {
        let (generation, published) = serving.current.published_at();
        let policy = if generation == serving.booted_at {
            serving.boot.own()
        } else {
            Policy::of(published.host(), held)
        };
        Record {
            generation,
            published,
            policy,
        }
    }

    /// The record a request starting now reads, replaced first where a
    /// publish moved the holder's generation.
    ///
    /// # Panics
    ///
    /// Never: the cell is borrowed only here, and nothing borrowed under it
    /// can borrow it again.
    pub fn standing(&self) -> Rc<Record> {
        let generation = self.serving.current.generation();
        let held = Rc::clone(&self.record.borrow());
        if held.generation == generation {
            return held;
        }
        let record = Rc::new(Self::made(&self.serving, &held.policy));
        *self.record.borrow_mut() = Rc::clone(&record);
        record
    }
}

/// The isolate answering one request, held by the future that is waiting for it.
///
/// Two things live here that a bare `Box<dyn Running>` does not say. The first
/// is that the wait is a **poll** and not a park:
/// [`nvs_host::Running::finished`] is the non-parking question the service
/// future asks each time `hyper` polls it, which is what leaves the
/// connection's own task free to go round the dispatcher's loop — and the read
/// side of that loop is where a request's body comes from
/// ([`serve_connection`]'s docs own the argument).
///
/// The second is what a **drop** means. A service future can be dropped with
/// its request still running — `hyper` giving up on a connection whose client
/// went away, or this task being torn down under it — and a drop that simply
/// released the handle would leave an isolate running with nothing left that
/// could prove it finished, which is
/// `rule:concurrency/nothing-is-still-running-when-a-call-returns`
/// gone rather than kept. So the drop **waits for the request to end**, on this
/// connection's own task, and discards its answer:
/// `rule:http-server/a-request-outlives-a-client-that-goes-away`. The task
/// parking here is the request's same-core owner, which keeps everything the
/// connection held for the request — its admission place, the drain's count of
/// it — held until the request ends, with no second owner to hand them to.
///
/// The drop **abandons** instead — cancel, then wait, which
/// [`nvs_host::Running::abandon`] owns with the one case that may not wait —
/// for a method `[limits] cancel_on_disconnect` lists, once `disconnect_grace`
/// has passed for a request that has no `wall_time` at that moment, once the
/// drain period has ended, and when this task is itself cancelled or torn down.
/// A request with a `wall_time` is not cut by the grace, and clearing that
/// `wall_time` later wakes this wait, so the grace bounds it from then on.
struct Peer {
    running: Option<Box<dyn Running>>,
    /// The connection's half of the request's *own* body, pumped by whoever
    /// polls this connection — the wait in the service future, and the drive
    /// loop once a streamed answer's head has gone out, since answering a head
    /// early does not end the request. The drop hangs it up before it waits,
    /// because nothing pumps it after that.
    supply: Option<Supply>,
    /// Whether the request's method is listed in `cancel_on_disconnect`, read
    /// once at its start from the snapshot it runs under.
    cancels: bool,
    /// `[limits] disconnect_grace`, read beside `cancels`: how long the
    /// request runs on after its client left while it has no `wall_time`.
    grace: Duration,
    /// The request's tree, for the `wall_time` it has now and a wake when that
    /// moves — what decides whether the grace bounds the request at all.
    tree: nvs_runtime::SafepointView,
    /// The drain this connection is under, and when it saw it: what ends a
    /// wait for a request whose client is gone at the drain period's end.
    draining: Draining,
    seen: crate::io::DrainSeen,
    period: Duration,
}

impl Peer {
    /// Whether the request has ended, asked without waiting for it.
    fn finished(&self) -> bool {
        self.running
            .as_ref()
            .is_none_or(|running| running.finished())
    }

    /// Ends the request now and waits for it to stop: the drain period's cut.
    fn cancel(mut self) {
        if let Some(running) = self.running.take() {
            running.abandon();
        }
    }

    /// When the drain period ends, once a drain has begun.
    fn cut_at(&self) -> Option<Instant> {
        self.draining
            .is_draining()
            .then(|| self.seen.period_ends(self.period))
    }

    /// Takes the answer, once the request has ended.
    ///
    /// **"Ended" is the request's own frame and not its whole tree.**
    /// `rule:concurrency/after-response-outlives-the-connection`
    /// 's after-response work runs on that tree once the answer here has
    /// been filed, and `nvs_host::isolate` cuts the tree loose from this
    /// connection before it does — so a connection that closes the instant its
    /// response is written cancels none of it.
    ///
    /// `None` only for a `Peer` already collected, which the one caller cannot
    /// reach — worth an answer rather than a panic all the same, since what it
    /// would cost a future caller is one `500` instead of a connection.
    fn collect(&mut self, ctx: &mut Ctx) -> Option<Completion> {
        self.running.take().map(|running| running.join(ctx))
    }
}

impl Drop for Peer {
    fn drop(&mut self) {
        let Some(running) = self.running.take() else {
            return;
        };
        if let Some(supply) = self.supply.take() {
            supply.hang_up();
        }
        if self.cancels {
            running.abandon();
            return;
        }
        let grace_ends = Instant::now() + self.grace;
        // The request's own end wakes this task, as it does the wait in the
        // service future. The other wakes filed here are a drain beginning, the
        // drain's cut once it has, the grace's end, and the request's
        // `wall_time` moving, which decides whether the grace bounds it at all.
        while !running.finished() {
            let now = Instant::now();
            let cut_at = self.cut_at();
            let grace_at = (self.tree.wall_time() == 0).then_some(grace_ends);
            if cut_at.is_some_and(|at| at <= now)
                || grace_at.is_some_and(|at| at <= now)
                || nvs_runtime::Teardown::in_progress()
            {
                break;
            }
            // One timer per task, so the earlier of the two.
            if let Some(at) = cut_at.into_iter().chain(grace_at).min() {
                crate::bounds::wake_at(at);
            }
            // Only before a drain: one that has begun fires a wake at once,
            // and its cut is the timer above.
            let _woken_at_drain = cut_at
                .is_none()
                .then(|| nvs_host::wake_at_drain(self.draining.bit()))
                .flatten();
            if let Some(wake) = nvs_host::current_task()
                .and_then(|me| nvs_host::reactor::with_current(|reactor| reactor.remote_wake(me)))
            {
                self.tree.watch_wall_time(Box::new(move || {
                    let _ = wake.wake();
                }));
            }
            let resumed = suspend_current(Waiting::ParkedPast(PastWallTime::ConnectionDrive));
            // Taken back by this task, which settles it without a wake.
            drop(self.tree.unwatch_wall_time());
            if !resumed.suspended() || resumed.cancelled() {
                break;
            }
        }
        // Returns at once for a request that ended: what it answered is
        // dropped, because the client it was for has gone.
        running.abandon();
    }
}

/// A request that answered its head while it was still writing its body: the
/// isolate still running, and the place it holds while it runs.
///
/// Both of these are what an ordinary request keeps inside the service future's
/// own frame. A streamed answer leaves that frame early — that is the whole of
/// what "the head goes out when the member is called" costs — so the two are
/// held on the connection instead, where [`joined_when_ended`] takes them once
/// the body is over, and the end of [`serve_connection`] drops them for a peer
/// that went away first.
struct Streamed<'a> {
    /// The isolate, joined once its body has ended. If this connection ends
    /// first, [`Peer`]'s own drop waits for it or cancels it, and that drop
    /// runs before the place below is given back.
    peer: Peer,
    /// `rule:http-server/a-requests-blast-radius-is-bounded-at-four-tiers`'s
    /// tier C, held for as long as this request is still spending a core. A
    /// place given back when the head went out would be a request running
    /// outside the one ceiling that counts it, and a peer that reads slowly
    /// would be how a server acquires unbounded concurrency. Always `Some`:
    /// the service takes it out of the `Option` it keeps for a buffered answer.
    _place: Option<crate::admit::InFlight<'a>>,
    /// What a sampled request's root span is of, and the trace it belongs to —
    /// read off the carrier before the isolate took it, and held here for the
    /// same reason the isolate is: a streamed answer leaves the service
    /// future's frame early, so what its end owes the exporter travels with it.
    /// The third is the root span's start, as a trace clock reading. `None` for
    /// every request nobody is recording.
    recording: Option<(String, nvs_runtime::TraceContext, std::time::Duration)>,
    /// The `request` line this answer owes the debug spool, filled where the
    /// head is counted and written once the body has ended. `None` where
    /// `[debug] store` is off.
    line: Option<crate::spooled::Pending>,
}

/// Joins a streaming request's isolate once the body it was writing has ended,
/// and leaves it running until then.
///
/// **"The body has ended" is asked as [`nvs_host::Running::finished`]**, and the
/// two are one question rather than two: the writing half lives on the
/// request's own context and the isolate's finish path is where it is dropped
/// (`nvs_runtime::Ctx::take_body_stream`), so a body ends exactly when the
/// isolate writing it does. Asking the drain instead would be asking after a
/// half this connection has already handed to `hyper`.
///
/// Joining any earlier is what this exists to prevent, and it is not a slow
/// path but a deadlock: [`nvs_host::Running::join`] parks until the child has
/// ended, the child cannot end until the chunks it is parked on have been
/// taken, and the task that would take them is the one that just parked.
fn joined_when_ended(writing: &RefCell<Option<Streamed<'_>>>, ctx: &mut Ctx) {
    let ended = writing
        .borrow()
        .as_ref()
        .is_some_and(|streamed| streamed.peer.finished());
    if !ended {
        return;
    }
    let Some(mut streamed) = writing.borrow_mut().take() else {
        return;
    };
    let done = streamed.peer.collect(ctx);
    if let Some(line) = streamed.line.take() {
        let supply = streamed.peer.supply.as_ref();
        line.written(
            done.as_ref(),
            supply.and_then(Supply::recorded),
            supply.map(Supply::carried),
        );
    }
    if let Some(done) = done {
        // A streamed request files its events like any other, and the head
        // having gone out early is no reason for its trace to be the one that
        // is never exported.
        if let Some((request, trace, started)) = &streamed.recording {
            crate::trace::record(request, trace, *started, &done.trace);
        }
    }
    // The place goes back with `streamed`, and the connection waits for its
    // next request from here.
    drop(streamed);
    ctx.between_requests();
}

/// Waits until the streamed request before this one on the connection has ended,
/// and joins it.
///
/// `hyper` frames the next request once the body before it is over, and the
/// program that wrote the body may still run then: the answer to a `HEAD` has no
/// body, a stated length may be all sent, and a program may end its stream and
/// go on. The connection's context and `writing` are one request's at a time. A
/// request that started earlier would replace the streamed one there, and its
/// `request` line and its trace would be lost. Or the join of the streamed one
/// would mark the connection as idle while the new request runs
/// ([`nvs_runtime::Ctx::between_requests`]), and a memory shed could close it.
///
/// A buffered answer goes out when its program has ended, so the next request
/// waits as long there. A drain ends this wait at its period's end, where the
/// drop of [`Peer`] cancels the program.
async fn streamed_before_ended(
    writing: &RefCell<Option<Streamed<'_>>>,
    ctx: &RefCell<&mut Ctx>,
    cut_due: &Cell<Option<Instant>>,
) {
    let mut parked = false;
    let cut = std::future::poll_fn(|_cx| {
        let writing = writing.borrow();
        let Some(peer) = writing.as_ref().map(|streamed| &streamed.peer) else {
            return Poll::Ready(false);
        };
        if peer.finished() {
            return Poll::Ready(false);
        }
        let cut_at = peer.cut_at();
        if cut_at.is_some_and(|at| at <= Instant::now()) {
            return Poll::Ready(true);
        }
        // The isolate's own end wakes this task, as it does for the wait of the
        // service. The drive files the wake for the cut.
        cut_due.set(cut_at);
        parked = true;
        Poll::Pending
    })
    .await;
    cut_due.set(None);
    if cut {
        let streamed = writing.borrow_mut().take();
        drop(streamed);
    } else {
        joined_when_ended(writing, &mut ctx.borrow_mut());
    }
    // The second poll that an answer after a pending service needs, for the
    // reason the service's own wait gives.
    if parked {
        std::future::poll_fn(|cx| {
            cx.waker().wake_by_ref();
            Poll::Ready(())
        })
        .await;
    }
}

/// Drives one accepted connection to completion on the calling coroutine.
///
/// The whole of `rule:concurrency/one-future-per-connection`: one future, on this task's own stack, polled by
/// [`nvs_host::block_on()`]. `hyper` with `http1` and `server` alone spawns
/// nothing, so there is no executor to install and no second scheduler to
/// reconcile with [`nvs_host::Scheduler`].
///
/// `handler` is asked once per request for the [`Reply`] that request is. Where
/// that is a program it is an
/// `rule:security/isolate-shares-nothing` [`Isolate`] —
/// the same type `spawn script` runs, and deliberately **not** a second isolation
/// path, since the state-bleed suite is a parameterisation of one mechanism and
/// would prove nothing about two of them. Where it is already a response
/// (`rule:http-server/a-request-resolves-in-five-steps`'s `404`, or a file), nothing is run for it at all.
///
/// **That isolate runs as a peer task, and the service answers `Pending` until
/// it has ended.** The request is started here ([`Isolate::start`]) and
/// collected here, but it is not *run* here: what stands between the two is a
/// future that asks [`nvs_host::Running::finished`] each time `hyper` polls it,
/// so the connection's own task is free to go round its dispatcher's loop while
/// the request is still going. That is the shape the body needs and the reason
/// it is not the simpler one — `hyper`'s h1 dispatcher polls the read side and
/// the service on **one** task, so a request that has to wait for body bytes
/// can only get them if this future can answer `Pending` and be polled again;
/// a service that ran the isolate to completion inside its own poll would be
/// waiting for a read that its own frame is what owes. [`Peer`] is that wait,
/// and it is also `rule:concurrency/nothing-is-still-running-when-a-call-returns`'s cancellation.
///
/// `rule:concurrency/one-future-per-connection` is what makes answering `Pending` cheap rather than an
/// executor: the connection future is driven on this coroutine's own stack, so
/// the park is [`nvs_host::block_on()`]'s and the resume lands back inside the
/// same poll, with the core having served its other connections in between.
/// Nothing re-enters while it is parked, because a suspended task runs nothing
/// at all, which is what gives the borrow below one borrower by construction.
///
/// `ctx` is the connection task's, and that makes it the root of this
/// connection's request tree
/// (`rule:concurrency/a-child-belongs-to-the-calling-task`
/// ): a request's isolate is a child of the connection, so a client that
/// goes away takes its request's tasks with it rather than leaving them
/// behind.
///
/// The request is handed to `handler` with its body unread, and `handler`
/// hands the connection's half of it back in [`Reply::Run`]: an [`Incoming`] is
/// polled with *this* task's context, so it may not travel to the isolate, and
/// [`crate::body`]'s two halves over one cell are what crosses instead. This
/// function pumps that half once per poll of the wait above, which is what
/// makes a pull on the request's stack a read on this one.
///
/// **A body the program never reads is never drained.** Nothing here reads
/// ahead — the supply only polls the [`Incoming`] for a request that has asked
/// — so a request that ignored its body leaves bytes on the wire and `hyper`
/// ends the connection rather than framing a second request on it. That is the
/// fail-closed direction and it costs a keep-alive:
/// `rule:http-server/request-body-and-upload-total-are-two-caps`
/// 's cap bounds what a program *asks* for, and draining what it did not ask
/// for would spend the same bytes with nobody having wanted them.
///
/// **`serving` carries the `max_in_flight` valve, and it is asked before `handler` is.** A
/// request over the ceiling is answered with [`crate::admit::over_capacity`] and
/// nothing is started for it; [`crate::admit`]'s own docs own the order and why
/// it is the whole of the guarantee.
///
/// **It carries `rule:http-server/secure-headers-with-nothing-written`'s header set too, and this function is the one
/// place that set is applied.** Every response that leaves here goes through
/// [`Secure::fill`] — a program's, a mount table's `404`, a static file's and
/// the valve's `503` alike — and it *fills* rather than overwrites, which is what
/// leaves `Core\Response::setHeader` its override on one response.
/// [`crate::secure`]'s own docs own that direction, and the effective scheme
/// this passes.
///
/// **The waits and the connection bounds are the published snapshot's.**
/// Both are copied once, when this function starts, and the connection keeps
/// them for its whole life, so a reload reaches the next connection. `waits`
/// is what a connection gets while the snapshot published is still the one
/// `serving` was built with, which lets a caller frame a connection under a
/// clock of its own.
///
/// **The waits are the clock.** `rule:http-server/the-server-block-is-boot-class`
/// 's four waits bound this connection from the moment it is accepted, and
/// [`crate::io`]'s § *The clock* is where they are actually enforced; what this
/// function owns is the one phase change no adapter can see, which is that
/// `hyper` framing a head ends the header wait and answering the request starts
/// the write one.
///
/// **An upgradable request is offered
/// `rule:concurrency/a-connection-is-a-root-isolate`'s
/// slot, and only an upgradable one.** `hyper` leaves an `OnUpgrade` on the
/// requests it framed an upgrade for; this function takes it, keeps it, and
/// hands the request's isolate the other half of a
/// [`nvs_runtime::UpgradeSlot`] ([`Isolate::offering_upgrade`]) so that
/// `Core\Socket::upgrade` has somewhere to leave the connection isolate it
/// prepared. `nvs_stdlib::socket`'s module doc is the home of why the member
/// cannot start one itself.
///
/// **Every request is offered `rule:concurrency/two-doors-one-isolate`'s
/// event-stream cell, and both cells are read at one point.** An event stream
/// takes nothing of this connection — its response is
/// an ordinary `200 text/event-stream` the request already has — so
/// [`nvs_runtime::SseSlot`] is made for every request rather than for an
/// upgradable one ([`Isolate::offering_sse`]), and what it holds opens the same
/// root isolate the upgrade slot does. A request that filled **both** is answered
/// `500` and neither isolate is started: it asked for two responses where this
/// connection has one, and `nvs_runtime::SseSlot::fill` is the home of why that
/// refusal belongs here rather than in a cell that cannot see the other one.
/// The two it drops release their own arguments ([`nvs_runtime::Upgrade`]).
///
/// **This function starts what the slot was filled with, and it starts it after
/// the request has ended.** `rule:concurrency/a-connection-is-a-root-isolate`'s
/// ordering is the security property rather than
/// a sequencing detail: the request's isolate is joined first, so its arena and
/// its carrier are already released when the connection's own isolate is built,
/// and the connection cannot reach the request's session, cookies or headers
/// because there is nothing left holding them. It is started from **this
/// function's** context, which makes it the request's sibling under the
/// connection rather than a child of the request tree, and it is joined after
/// `hyper`'s connection future ends — a connection isolate outlives the request
/// that opened it, and a task cancelled with the connection that started it
/// would not.
///
/// **The socket's isolate is answered `101` and started last; the event
/// stream's is started inside the request's own future.** That is one ordering
/// stated twice, because the two hand-overs need different things. A socket
/// isolate's peer does not exist until RFC 6455's handshake is on the wire and
/// `hyper` has stopped framing, so the prepared upgrade waits here and
/// [`crate::socket`] frames the connection `http1::Connection::into_parts`
/// hands back — and the `101` *replaces* whatever the request wrote for itself,
/// this connection having one response left. An event stream takes no socket,
/// so nothing is waiting for it.
///
/// The handshake is read off the request rather than assumed: `hyper` framing
/// an upgrade says the connection can be taken over, and
/// [`websocket_opening`] says a WebSocket is what asked. A request that fails
/// either is offered no slot at all, so it cannot upgrade and is answered as
/// the ordinary request it is.
///
/// The event stream's `200 text/event-stream` is written here and never by the program that
/// asked for one: the request's own answer is replaced by [`event_stream`],
/// whose body is the half [`nvs_host::Isolate::over_event_stream`] hands the
/// connection's isolate, exactly as the `101` replaces an upgrading request's.
/// The isolate still runs with `Output::Capture`, what it echoes being no part
/// of that body.
///
/// **Every request is offered a third cell, and that one is answered before its
/// request has ended.** `rule:concurrency/a-stream-that-outlives-its-request-is-a-connection`'s
/// other spelling is a body written over time by the request's *own* isolate,
/// so `nvs_runtime::stream::BodySlot` is filled by `Core\Response::startStream`
/// while the service future is still waiting, and the wait answers with the
/// head instead of with a completion. What the peer then reads is written by an
/// isolate this connection has not joined yet: [`joined_when_ended`] is where
/// it is, once the body ends, and [`Streamed`] is what holds it until then.
///
/// **`draining` is carried through rather than read here.** No part of an HTTP
/// request's life asks it — the probe's `503` is [`Reply::health`]'s, and this
/// function is never the one holding a probe — but `rule:concurrency/connection-bounds-are-finite`'s shutdown
/// close is a connection's *own*, taken at its next `receive`, so the handle
/// travels with the socket into [`crate::socket::Framed`]. That module's
/// `receive` is where it is argued why the close is taken there and not from
/// the accept loop.
///
/// # Errors
///
/// `hyper`'s own for this connection: a peer that spoke something other than
/// h1, a socket that failed under it, a request it refused to frame, or a wait
/// that expired under it. A cancelled task is not one of them — the drive
/// answers `None` and this reports `Ok`, because the connection ended for a
/// reason its caller already knows about. **A request's own failure is not one
/// either**: `rule:security/isolate-shares-nothing`'s failure is a value, so it becomes a response instead.
pub fn serve_connection<H>(
    stream: NvsConnection,
    arrival: Arrival,
    ctx: &mut Ctx,
    handler: &H,
    waits: Waits,
    on_core: &OnCore,
    draining: &Draining,
) -> hyper::Result<()>
where
    H: Fn(Request<Incoming>, Origin, &Record) -> Reply,
{
    let serving = &on_core.serving;
    // No request is in flight on this connection until its first head arrives.
    // First, because what the connection holds is measured from here: the
    // buffers `hyper` makes below are the connection's and not a request's.
    ctx.between_requests();
    let ctx = RefCell::new(ctx);
    // Borrowed once, here, rather than captured: the service below hands its
    // captures on to a future that outlives the call that made it, and a
    // shared reference is the one kind of capture an `async move` may take out
    // of an `Fn` closure — it copies rather than moves.
    let ctx = &ctx;
    // `rule:concurrency/a-connection-is-a-root-isolate`'s isolate, between the request future that starts it and the
    // end of this function that joins it. A cell rather than a return value
    // because the two are a `hyper` connection apart: the service below is an
    // `Fn` whose futures outlive the call that made them, and the only thing
    // one of them can hand back is the response.
    //
    // At most one socket, because `hyper` stops framing at the `101`, so bytes a
    // peer pipelined behind the handshake are frames and travel with the socket
    // (`crate::socket`'s `Prefixed`) rather than being read as a second
    // request. More than one event stream, because the connection stays open
    // after a stream met its lifetime, and that stream's program runs until its
    // next send. Each has a place under `max_open`, which bounds the list, and
    // [`kept`] joins the ended ones as the next one starts. An empty list
    // allocates nothing.
    let connection_isolates: RefCell<Vec<Box<dyn Running>>> = RefCell::new(Vec::new());
    let connection_isolates = &connection_isolates;
    // `rule:concurrency/a-connection-is-a-root-isolate`'s socket hand-over,
    // waiting for the two things it needs that the
    // request cannot give it: the `101` on the wire, and the descriptor back
    // from `hyper`. A request that filled the slot leaves its prepared isolate
    // here beside the `OnUpgrade` that will yield the socket, and the end of
    // this function is where the two meet.
    //
    // At most one for the same reason the cell above holds at most one, and
    // more strongly: a connection that answered `101` frames no further request
    // on this socket, so there is no second request to fill it.
    let pending_socket: RefCell<Option<(nvs_runtime::Upgrade, Recorded)>> = RefCell::new(None);
    let pending_socket = &pending_socket;
    // `rule:concurrency/connection-bounds-are-finite`'s table and the waits
    // for this connection, copied once here from its core's record,
    // rather than read per request or per hand-over: every response written
    // over this socket writes through the same send bound, and the framing at
    // the end of this function is held inside the same numbers. A reload
    // reaches the next connection.
    let (waits, bounds) = on_core.standing().connection_terms(waits);
    let send_timeout = bounds.send;
    // A request whose head has gone out and whose body is still being written.
    // At most one, because the service waits in [`streamed_before_ended`] for
    // the request that is here before it starts the next one.
    let writing: RefCell<Option<Streamed<'_>>> = RefCell::new(None);
    let writing = &writing;
    // The place of a request whose answer was whole when the service ended,
    // held until `hyper` has written all of it. A response that waits on a peer
    // which reads slowly still holds its bytes, so it still counts against
    // `max_in_flight`. The drive loop below gives it back once a poll ends with
    // `hyper` reading again and no write waiting for room. At most one, for the
    // reason `writing` holds at most one.
    let sending: RefCell<Option<crate::admit::InFlight<'_>>> = RefCell::new(None);
    let sending = &sending;
    // When this connection's event stream, if it opened one, next owes a byte.
    // Empty on every other connection and emptied again when the stream ends,
    // so the loop below arms a wake for an event stream and for nothing else —
    // `crate::bounds::wake_at` is why the arming is the loop's and not the
    // body's.
    let beat_due: crate::bounds::NextBeat = Rc::new(Cell::new(None));
    let beat_due = &beat_due;
    // When the drain period cuts the request this connection is running, if a
    // drain has begun and the request is parked or streaming its answer.
    // Filed by the loop below for the same reason as `beat_due`, and shared
    // because a streamed body ([`DrainCut`]) outlives the service's frame.
    let cut_due: Rc<Cell<Option<Instant>>> = Rc::new(Cell::new(None));
    let cut_due = &cut_due;
    let drain_period = waits.drain;
    let io = ConnectionIo::new(stream, waits).ending_at_drain(draining);
    // Taken before the adapter is handed to `hyper`, because that is the last
    // moment anything on this side can reach it.
    let phase = io.phase();
    let phase = &phase;
    let write_parked = io.write_parked();
    let drain_seen = io.drain_seen();
    let drain_seen = &drain_seen;
    // What `crate::heads` found in the bytes `hyper` framed, and how many
    // requests this connection has been given, which is the index each one's
    // verdict is filed under.
    let heads = io.heads();
    let heads = &heads;
    let asked = Cell::new(0_u64);
    let asked = &asked;
    let service = service_fn(move |request: Request<Incoming>| async move {
        if writing.borrow().is_some() {
            phase.set(Phase::Run);
            streamed_before_ended(writing, ctx, cut_due).await;
        }
        // A head that framed is a head that arrived: what this connection is
        // waiting for from here is the body, and then nothing until the answer
        // exists. A request with no body is already past it.
        phase.set(if request.body().is_end_stream() {
            Phase::Run
        } else {
            Phase::Body
        });
        // The two facts `rule:observability/default-series`'s request series are
        // counted with that are only readable *here*: the verb, off a request
        // the handler below takes by value, and the instant the door first had
        // it. Taken whether or not this core is metering, because a standard
        // verb's clone copies an enum and `Instant::now` is a counter read —
        // less than the branch that would ask.
        let verb = request.method().clone();
        let began = Instant::now();
        // The request path, for the access line below, copied out of the head.
        // A clone of `hyper`'s `Uri` would share the buffer the head was read
        // into, and keep it for the whole request. `hyper` then reads the next
        // bytes into a second buffer, 8 KiB per waiting request. The copy costs
        // one allocation of the path's length.
        let target: Box<str> = request.uri().path().into();
        // `rule:testing/a-capture-is-armed-for-a-window`'s door: the capture this request's
        // headers or its turn match. One atomic read while nothing is armed. A cell, because a
        // route's capture is matched later, once the handler matched the route.
        let granted = std::cell::Cell::new(crate::spooled::door_capture(request.headers()));
        // The trace the door decided, read off the carrier beside the label
        // below, and the snapshot the program ran under: the access line names
        // the one and reads `[log] access` off the other. Both stay empty for
        // an answer the door wrote for itself.
        let mut traced: Option<nvs_runtime::TraceContext> = None;
        let mut ran_under: Option<Arc<nvs_config::Snapshot>> = None;
        // `rule:observability/route-label-is-the-path-pattern`'s label, filled
        // by the one arm below that can have it and empty for every answer the
        // door writes for itself. Owned rather than borrowed because the match
        // it is read off goes down with the request's own context
        // (`nvs_host::Isolate::answering_request`), while the status it is
        // counted beside does not exist until that context has ended.
        let mut labelled: Option<Box<str>> = None;
        // How the program this request ran ended, for the debug spool's
        // `request` line: its completion's gate and failure, or that the line
        // waits for a streamed body. `Door` for every answer the door wrote
        // alone (`crate::spooled`).
        let mut ending = crate::spooled::Ending::Door;
        // One place, and every answer below reaches it: a request the forwarded
        // walk refused, one the ceiling refused, a preflight the CORS policy answered, and
        // the one the handler ran. All four are responses this server wrote, so
        // all four are requests a scrape is owed — a `503` that went uncounted
        // would hide exactly the overload the series exists to show.
        //
        // `rule:http-server/the-access-log-is-a-mode-default`'s line is written
        // at the same place for the same reason, except for the health probe.
        //
        // `rule:observability/a-trace-id-exists-for-every-request`'s
        // `traceresponse` header is written here too, so no answer leaves
        // without it. An answer the door wrote before any carrier existed has
        // no trace yet, and gets a new unsampled root: the header and the
        // access line then name the same id.
        let counted = |response: &mut Response<Answer>,
                       route: Option<&str>,
                       client: Option<std::net::IpAddr>,
                       trace: Option<nvs_runtime::TraceContext>,
                       under: &Arc<nvs_config::Snapshot>,
                       ending: crate::spooled::Ending,
                       input: Option<Box<crate::spooled::Held>>| {
            let trace = trace.unwrap_or_else(nvs_runtime::TraceContext::started);
            crate::trace::respond(
                response.headers_mut(),
                &trace,
                crate::trace::response_header_on(under),
            );
            let took = began.elapsed();
            let status = response.status().as_u16();
            crate::metrics::count_request(verb.as_str(), status, route, took);
            let probe = is_probe(response);
            let misdirected = misdirected_host(response);
            // Read only where it decides something: the probe writes nothing,
            // and a `5xx` other than `501` is written whatever it says. A
            // misdirected request's first line in a minute is a `Warn` written
            // whatever it says, and a repeat is an ordinary access line.
            let on = !probe && (status < 500 || status == 501) && crate::trace::access_on(under);
            // The context has the snapshot of the last program that ran on this
            // connection, or none. An answer the door wrote is given the one it
            // was answered under, so its line goes to that `[log] target` and not
            // to another application's. A program's own answer already has it.
            let stands = ctx
                .borrow()
                .config()
                .is_some_and(|config| Arc::ptr_eq(config.snapshot(), under));
            if !stands {
                ctx.borrow_mut().set_config(Arc::clone(under));
            }
            // The body's length where the head knows it: the access line's `bytes` and the
            // `request` line's `bytes_out`.
            let bytes = response.body().size_hint().exact();
            crate::trace::access(
                &mut ctx.borrow_mut(),
                on,
                &crate::trace::Access {
                    probe,
                    method: verb.as_str(),
                    path: &target,
                    status,
                    took,
                    bytes,
                    client_ip: client,
                    client_ip_logged: under.client_ip_logged(),
                    route,
                    trace: Some(trace),
                    misdirected,
                },
            );
            // `rule:testing/the-debug-stream-reaches-the-service-through-the-disk`'s
            // `request` line, for every answer the access line is written for.
            if probe {
                return;
            }
            let later = matches!(ending, crate::spooled::Ending::Later);
            let refused = refused_for(response);
            let (store, outcome) =
                ending.settled(|| crate::spooled::door_store(under, granted.get()), &trace);
            // In `development`, or under a capture that keeps them, the response
            // as it goes out: its headers and the bytes of a whole body. A
            // streamed body is recorded as it is sent, and its line waits for it.
            let developed = store.filter(nvs_runtime::spool::Store::keeps_input);
            let recorded = developed.map(|store| {
                crate::spooled::response(response.headers(), response.body(), store, trace)
            });
            let tail = developed
                .filter(|store| later && store.keeps(nvs_config::capture::Keeps::BODIES))
                .and_then(|store| match response.body_mut() {
                    Answer::Streaming { tail, .. } => {
                        Some(&*tail.insert(crate::spooled::Tail::new(store, trace)))
                    }
                    Answer::Whole { .. } | Answer::File { .. } => None,
                });
            let answered = crate::spooled::Answered {
                method: verb.as_str(),
                path: &target,
                route,
                status,
                took,
                refused,
                outcome,
                bytes_out: bytes,
                input: input.map(|input| *input),
                response: recorded,
            };
            if later {
                if let Some(streamed) = writing.borrow_mut().as_mut() {
                    streamed.line =
                        crate::spooled::Pending::of(answered, began, trace, store, tail);
                }
                return;
            }
            crate::spooled::request(store, &trace, answered);
        };
        // `rule:config/the-config-is-an-immutable-snapshot`'s record, read at
        // the request's start and not when this connection was accepted: a
        // connection carries any number of requests, so a tree read once per
        // socket would answer a request under whatever stood when its peer
        // dialled. It is read before the door writes anything, because the
        // header set and the cross-origin policy every answer below carries are
        // the host's snapshot's, rendered on this core ([`OnCore::standing`]).
        // The program the handler runs is configured by its entry's snapshot
        // out of the same publish, which the handler reads off this record.
        // The door borrows the host's snapshot off the record and takes no
        // reference of its own.
        let record = on_core.standing();
        let snapshot = record.host();
        let policy = &record.policy;
        // `rule:testing/a-recorded-request-keeps-its-input-with-credentials-replaced`'s
        // head, copied before the handler takes the request, where the store
        // is on in `development`. Every answer below hands it to `counted`. It
        // is boxed because it is held across the handler's wait, and this
        // future is on the connection's stack.
        // Under an armed capture the head is copied for every request, because a capture
        // matched after the door (a route, a session, a point) still records it. The line
        // keeps it only where the request's gate does.
        let mut input = crate::spooled::door_store(snapshot, granted.get())
            .filter(nvs_runtime::spool::Store::keeps_input)
            .map(|_| ())
            .or_else(|| nvs_config::capture::any_armed().then_some(()))
            .map(|()| {
                Box::new(crate::spooled::head(
                    request.uri().query(),
                    request.headers(),
                ))
            });
        // `rule:errors/http-message-defects`'s three rows `hyper` accepts: a
        // repeated `Content-Length` and a bare LF in the head, and a path with
        // a dot-segment or an encoded separator. First, so a head two readers
        // read differently reaches nothing else, and closing, because whatever
        // followed it on this connection was read by a proxy that disagreed.
        // A head past `MAX_HEAD_BYTES` that `hyper` framed in one read is
        // answered here with the `431` `hyper` gives one it reads in pieces
        // (`crate::heads`' module doc).
        let index = asked.get();
        asked.set(index + 1);
        let refused = if heads.oversized(index) {
            Some(head_too_large())
        } else if heads.refused(index) || crate::mount::path_is_refused(request.uri().path()) {
            Some(malformed_head())
        } else {
            None
        };
        if let Some(mut refused) = refused {
            phase.set(Phase::Write);
            policy.secure.fill(refused.headers_mut(), Scheme::Http);
            counted(
                &mut refused,
                None,
                None,
                None,
                snapshot,
                crate::spooled::Ending::Door,
                input.take(),
            );
            return Ok::<_, Infallible>(refused);
        }
        // `rule:http-server/trusted-proxies-is-empty-and-empty-reads-nothing`, and it is asked here rather than once per connection
        // because what asserts it is a *header*: one connection carries many
        // requests and a proxy writes the line on each. Before the valve below,
        // for the reason the valve is before the handler — this reads borrowed
        // header bytes and allocates nothing, and a `503` that dropped HSTS
        // behind a TLS-terminating proxy would be answering with less policy
        // than the request it refused was owed.
        //
        // `rule:http-server/secure-headers-with-nothing-written`'s effective scheme is `https` here and nowhere else:
        // Novis terminates no TLS (`rule:http-server/two-deployments-and-nothing-a-proxy-owns`), so a trusted proxy's
        // `X-Forwarded-Proto` is the only thing that can assert it.
        let origin = match crate::forwarded::walk(arrival, &policy.trusted, request.headers()) {
            Ok(origin) => origin,
            // The forwarded walk's one refusal
            // (`rule:http-server/a-forwarded-token-is-read-withheld-or-refused`):
            // the walk stopped on a token that was about to
            // become the client address and is not one.
            Err(crate::forwarded::Unusable) => {
                phase.set(Phase::Write);
                let mut refused = unusable_forward();
                policy.secure.fill(refused.headers_mut(), Scheme::Http);
                counted(
                    &mut refused,
                    None,
                    None,
                    None,
                    snapshot,
                    crate::spooled::Ending::Door,
                    input.take(),
                );
                return Ok::<_, Infallible>(refused);
            }
        };
        // The whole `Origin` goes to the handler below, because the carrier a
        // request reaches its program through is built there — this loop never
        // holds one — and both of the walk's answers belong on it
        // (`nvs_runtime::Inbound::set_peer`). What stays here is the scheme,
        // read again for `rule:http-server/secure-headers-with-nothing-written`'s header set at the end of this Rust closure:
        // an `Origin` is `Copy`, so the two readings are one decision.
        //
        // `origin.ignored_address_header()` is the walk's one `Warn`
        // (`rule:http-server/x-forwarded-for-is-the-only-address-header`) and still has
        // nowhere to go: it goes wherever this loop's other reports go once it
        // has been given a log, and it changes nothing about what is served.
        let scheme = origin.scheme();
        // `rule:http-server/the-server-block-is-boot-class`, and this line is the *order* rather than the number:
        // the ceiling is asked before the handler is, so a refused request has
        // selected no mount, allocated no isolate, compiled nothing and run no
        // Novis code. A valve that allocated in order to refuse would not
        // protect what it exists to protect. The guard lives until the answer is
        // written. A streamed answer's goes to the end of the isolate writing it
        // ([`Streamed`] carries it there), and a whole answer's goes to the poll
        // that finds nothing of it left to write (`sending` holds it until then).
        // That is the whole of what "in flight" means here: a request is in
        // flight while it is still spending a core or holding the bytes of its
        // answer.
        let Some(place) = serving.admission.admit() else {
            phase.set(Phase::Write);
            let mut refused = crate::admit::over_capacity();
            policy.secure.fill(refused.headers_mut(), scheme);
            counted(
                &mut refused,
                None,
                origin.client(),
                None,
                snapshot,
                crate::spooled::Ending::Door,
                input.take(),
            );
            return Ok::<_, Infallible>(refused);
        };
        // A streamed answer moves the place onto `writing`, and a whole one
        // leaves it here for `sending` at the end of this closure.
        let mut place = Some(place);
        // `rule:http-server/cors-is-closed-until-origins-are-named`, asked here for the reason the valve above it is: a
        // preflight selects no mount, allocates no isolate and runs no Novis
        // code, under an open policy exactly as under a closed one — `[http.cors]`
        // configures the whole answer, so an application asked to produce it
        // would be answering a question already decided above it. Under the
        // valve rather than over it, because the ceiling is what protects the
        // process and a `503` is the answer a server at capacity owes every
        // request, whatever it was going to ask. [`crate::cors`] owns which
        // status the policy gives and what it grants with it.
        if let Some(preflight) = policy.cors.preflight(request.method(), request.headers()) {
            phase.set(Phase::Write);
            let mut permitted = preflighted(preflight.status());
            policy.secure.fill(permitted.headers_mut(), scheme);
            preflight.fill(permitted.headers_mut());
            counted(
                &mut permitted,
                None,
                origin.client(),
                None,
                snapshot,
                crate::spooled::Ending::Door,
                input.take(),
            );
            return Ok::<_, Infallible>(permitted);
        }
        // The CORS policy's other half, decided here because the handler below takes the
        // request by value and the `Origin` it must read is on it. The valve's
        // own `503` carries none of this on purpose: it is the door's answer
        // rather than the policy's, it carries no CORS header under any policy,
        // and saying it varied by an origin nothing looked at would be a claim
        // about an answer the policy never produced. [`crate::cors`] owns the
        // rest, including why a cache is what `Vary` is for.
        let crossing = policy.cors.answer(request.headers());
        // The `Origin` itself, kept for a request that sets its own `[http.cors]`
        // settings: its answer is decided again at the policy step below. A
        // clone of a header value shares its bytes, so this costs a reference
        // count where the request sent an `Origin`, and nothing where it did not.
        let sent_origin = request.headers().get(header::ORIGIN).cloned();
        // What a request that answers with a **file** will be answered against —
        // taken here for `crossing`'s reason, the handler below owning the
        // request from the next line on, and kept rather than the whole header
        // map because a program declares a file body only after it has run:
        // there is no earlier moment at which this loop can know whether the
        // conditional and the range will be needed. [`crate::statics::asked`]
        // is the one home of which headers those are, so this line cannot come
        // to hold a different subset than the policy reads. A request that
        // named neither leaves an empty map, which allocates nothing.
        let asked = statics::asked(request.headers());
        // `rule:concurrency/a-connection-is-a-root-isolate`'s offer, taken here for `crossing`'s reason and one more:
        // `hyper` leaves an `OnUpgrade` in the extensions of a request it framed
        // an upgrade for and of no other, so this is both the last moment
        // anything on this side can read it and the whole of the question "can
        // this connection be upgraded" — asked of `hyper`'s own answer rather
        // than of a header set re-read here. An ordinary request is offered
        // nothing, which is what `nvs_runtime::Inbound::offer_upgrade` says is
        // the point.
        //
        // The slot's clone rides out to the request below; the accept key stays
        // with this connection, because the `101` it answers is this
        // connection's response and not the request's to write.
        //
        // **The `OnUpgrade` is read and never taken.** `hyper` resolves one only
        // for a caller driving `with_upgrades()`, which wants `I: Send + 'static`
        // — a bound `crate::io::ConnectionIo` cannot meet and should not, since
        // its whole point is that this connection never leaves the core that
        // accepted it. The descriptor comes back through
        // `http1::Connection::into_parts` at the end of this function instead,
        // which is the same object by a route with no `Send` on it. What the
        // extension is still good for is the question, unchanged: `hyper` leaves
        // one on a request it framed an upgrade for and on no other.
        //
        // **`hyper`'s answer is necessary and RFC 6455's opening is the rest of
        // it.** `hyper` frames an upgrade for any `Upgrade` header, so what it
        // says is that this connection *can* be taken over — not that a
        // WebSocket is what asked. A request [`websocket_opening`] does not
        // accept is offered no slot, so the program answers it as the ordinary
        // request it is and the peer reads a status that is not `101`, which is
        // RFC 6455's own spelling of a refused handshake. No `426` and no
        // negotiation — there is one version, and a door that bargained would be
        // a second handshake to keep correct.
        let offered = request
            .extensions()
            .get::<hyper::upgrade::OnUpgrade>()
            .is_some()
            .then(|| websocket_opening(request.method(), request.headers()))
            .flatten()
            .map(|accept| (nvs_runtime::UpgradeSlot::new(), accept));
        // `rule:concurrency/two-doors-one-isolate`'s event-stream cell. The arm
        // that runs a program fills it, so an answer the door wrote alone (a
        // `404`, a static file) makes no stream cell at all.
        let mut streaming: Option<nvs_runtime::SseSlot> = None;
        let mut answered = match handler(request, origin, &record).started() {
            // Already an answer: a mount table's `404`, a file this server is
            // sending rather than running, or an old path's `308`. Nothing is
            // started for it, so the isolate accounting below does not apply to
            // it either. The `308` is the one with a route label, its old path
            // pattern (`rule:routing/a-moved-route-redirects`).
            Err(response) => {
                labelled = response
                    .extensions()
                    .get::<MovedLabel>()
                    .map(|moved| moved.0.clone());
                response
            }
            // **This future may not run the request; it may only wait for it.**
            // The reason is `hyper`'s dispatcher rather than anything here: its
            // h1 loop runs `poll_read` and `poll_write` in that order on one
            // task, and this future is what `poll_write` polls. A body chunk
            // therefore only arrives on an iteration of that loop — so a frame
            // that sat here holding the core until the request had finished
            // would be waiting for a read its own frame is what owes, which is
            // not a slow path but a deadlock, reached by the first chunk of the
            // smallest body. Starting the isolate and answering `Pending` until
            // it has ended is what takes the request off this task: the
            // isolate's pull can then park the isolate, `want`'s two-way
            // signalling wakes this connection, its `poll_read` delivers the
            // chunk and wakes the isolate back.
            //
            // The supplier is the other half of that, and it is this future's
            // to drive: `crate::body::Supply` holds the `Incoming` the handler
            // could not send to the isolate, and one `pump` per poll reads a
            // chunk for a request that is waiting for one.
            //
            // The body is a loop for `rule:routing/a-gate-answers-around-every-handler`'s
            // limit: a gated run that a memory or CPU-time limit stopped goes
            // round once more with the isolate its [`Rerun`] builds, which has
            // no body, and answers with what that one sends.
            Ok((first, first_supply, chosen, mut rerun)) => {
                // The entry's snapshot moves here, and the access line below
                // reads it. Every run of the loop borrows it.
                ran_under = chosen;
                // The event-stream cell is made for **every** request that runs,
                // and not only for a request `hyper` framed an upgrade for: an
                // event stream takes nothing of this connection but the response
                // the request already has. A request that asks for no stream
                // leaves it empty, which costs the one allocation
                // `nvs_runtime::SseSlot` documents.
                let streaming = &*streaming.insert(nvs_runtime::SseSlot::new());
                // The other stream, made on the same terms for a sharper version
                // of the same reason: a body written over time takes nothing of
                // this connection at all, being the response this request already
                // has, written in pieces. It carries the send bound above and the
                // message bound beside it, which are the two numbers of this
                // connection's a streamed body meets — a peer that stops reading,
                // and a chunk larger than the connection may hold — and nothing
                // else in `crate::bounds` is a request's to be held inside.
                // `crate::slotted`'s scripts ride the same cell, which is how a
                // slotted page reaches the wire.
                let opening = stream::BodySlot::new(send_timeout, bounds.message)
                    .with_scripts(crate::slotted::SCRIPTS);
                let mut next = Some((first, first_supply));
                let mut first_run = true;
                loop {
                    let Some((isolate, mut supply)) = next.take() else {
                        break failed();
                    };
                    let rerunning = !std::mem::replace(&mut first_run, false);
                    ending = crate::spooled::Ending::Door;
                    let mut by_limit = false;
                    // The label, off the match `crate::route::take` already wrote
                    // onto the carrier — a name out of the compile-time table, which
                    // is the whole of why this reads a match rather than a path. The
                    // one arm that can have one: a `Reply::Done` is a mount table's
                    // `404` or a file, neither of which matched a route, and the
                    // three refusals above it answered before a unit was even
                    // selected. A rerun's carrier has no match, so the first run's
                    // label stays.
                    if !rerunning {
                        labelled = isolate
                            .answering_request()
                            .and_then(crate::route::label)
                            .map(Box::from);
                        traced = isolate
                            .answering_request()
                            .and_then(nvs_runtime::Inbound::trace_context);
                        // A capture of the route this request matched, where the door
                        // gave it none. One atomic read while nothing is armed.
                        if granted.get().is_none() {
                            granted.set(
                                isolate
                                    .answering_request()
                                    .and_then(crate::spooled::route_capture),
                            );
                        }
                        // The program can read a `secret` value out of the query,
                        // which the line then leaves out.
                        if let (Some(input), Some(request)) =
                            (input.as_deref_mut(), isolate.answering_request())
                        {
                            input.follow(request);
                        }
                        // The body the program pulls, recorded under the gate
                        // of the snapshot it runs under, whose `[app.limits]`
                        // may set its own `request_body`.
                        if let (Some(supply), Some(trace)) = (supply.as_ref(), traced)
                            && input.is_some()
                            && let Some(store) = crate::spooled::door_store(
                                ran_under.as_ref().unwrap_or(snapshot),
                                granted.get(),
                            )
                            && store.keeps(nvs_config::capture::Keeps::BODIES)
                        {
                            supply.record(nvs_runtime::spool::Recorder::new(
                                nvs_runtime::spool::BodyOf::Request,
                                store,
                                trace,
                            ));
                        }
                    }
                    // The status the door refused this request with, where it runs
                    // the program in `rule:routing/a-gate-answers-around-every-handler`'s
                    // refusal mode. A run that fails answers this status with no
                    // body, which is the door's own answer, and never a `500`.
                    let refusal = isolate
                        .answering_request()
                        .and_then(nvs_runtime::Inbound::refusal)
                        .and_then(|refused| StatusCode::from_u16(refused.status()).ok());
                    // `rule:observability/four-kinds-become-a-span`'s root, taken
                    // off the carrier beside the label and at the same last moment,
                    // for the same reason: the trace the door decided rides on the
                    // request ([`crate::trace::take`]), and `Isolate::start` is
                    // about to move that request into a context this loop never
                    // holds. The request line is copied here rather than derived
                    // from the completion, which carries no request.
                    //
                    // Asked under the sampled flag, so an unsampled request pays a
                    // load and a branch and never an allocation: what `spans` would
                    // answer for one is an empty graph, and this is where that is
                    // cheapest to know. The path carries no query string, which is
                    // `rule:observability/trace-events-carry-a-kind`'s rule about
                    // what a trace is a `secret` sink for. The clock is read here,
                    // before the isolate runs, so the root's window contains every
                    // event the request files.
                    let recording = isolate.answering_request().and_then(|request| {
                        let trace = request.trace_context()?;
                        trace.sampled().then(|| {
                            (
                                format!("{} {}", request.method(), request.path()),
                                trace,
                                nvs_runtime::trace_clock(),
                            )
                        })
                    });
                    // The offer reaches the program through the carrier the handler
                    // built, which is why it is made here and not above: this loop
                    // never holds an `Inbound`, and `Isolate::offering_upgrade` is
                    // the one point at which the slot and that carrier are in the
                    // same hand. A reply that answers no request is left alone by
                    // it, exactly as `Reply::Done` is by having no arm here at all.
                    // A rerun answers with a page, so it is offered no upgrade.
                    let isolate = match offered.as_ref().filter(|_| !rerunning) {
                        Some((slot, _accept)) => isolate.offering_upgrade(slot.clone()),
                        None => isolate,
                    };
                    // The event-stream cell (`rule:concurrency/two-doors-one-isolate`),
                    // offered unconditionally beside it and in the same
                    // hand for the same reason. No `match`, because there is no
                    // question to ask: every request the server runs is offered
                    // one, and a reply that answers no request is left alone by
                    // `Isolate::offering_sse` itself.
                    let isolate = isolate.offering_sse(streaming.clone());
                    // The third cell, offered with no question asked for the reason
                    // the second one is not asked about either: every request the
                    // server runs may answer in pieces, and one that does not
                    // leaves the cell empty.
                    let isolate = isolate.offering_response_stream(opening.clone());
                    // This request's own stop word and deadline, before the line
                    // below arms anything off them: a connection carries any number
                    // of requests and the tree a request is stopped in is that
                    // request's, where a word held for the socket would make the
                    // request after a stopped one a `FATAL` at its first poll.
                    // `Ctx::reroot` owns why the pair is replaced rather than
                    // cleared, and why this is ahead of the arming and not behind
                    // it.
                    ctx.borrow_mut().reroot();
                    // The snapshot the program runs under: the one the handler
                    // chose for its entry, or the host's where it chose none. It is
                    // written to the connection's own context because that context
                    // is this request tree's root — `Ctx::isolate` carries the
                    // configuration down to the child, while the ceiling a watchdog
                    // charges the tree against is read off this one
                    // ([`nvs_host::Isolate::watched_by`]). Every ceiling under
                    // `[limits]` and every capability an entry asks for is this
                    // line: a context nobody configured states no ceiling and
                    // grants nothing.
                    // One clone of the snapshot, the context's. This future
                    // borrows the one the request already has.
                    #[cfg(debug_assertions)]
                    nvs_diagnostics::shared::wrote(nvs_diagnostics::shared::Line::Snapshot, 2);
                    let under = ran_under.as_ref().unwrap_or(snapshot);
                    ctx.borrow_mut().set_config(Arc::clone(under));
                    // The door's capture, which `Ctx::isolate` carries to the program.
                    if let Some(grant) = granted.get() {
                        ctx.borrow_mut().set_capture(grant);
                    }
                    // A statement of its own, because the borrow a `match`
                    // scrutinee takes lives to the end of the whole `match` — and
                    // the arm below borrows the same context again to collect.
                    // What the request's own context copies from this one as it starts.
                    #[cfg(debug_assertions)]
                    {
                        let (snapshot, context) = ctx.borrow().isolate_copies();
                        nvs_diagnostics::shared::wrote(
                            nvs_diagnostics::shared::Line::Snapshot,
                            snapshot,
                        );
                        nvs_diagnostics::shared::wrote(
                            nvs_diagnostics::shared::Line::Context,
                            context,
                        );
                    }
                    // One poll of the body with this task's own context, before
                    // the program starts. A body that came in the head's write
                    // is then the program's first chunk, with no park.
                    // `crate::body`'s docs say which bodies it reads and why.
                    if let Some(supply) = supply.as_mut() {
                        std::future::poll_fn(|cx| {
                            supply.prime(cx);
                            Poll::Ready(())
                        })
                        .await;
                    }
                    let started = isolate.start(&mut ctx.borrow_mut());
                    let response = match started {
                        Ok(running) => {
                            // An unreadable list is one the boot refused, so the
                            // `false` here is never reached by a request. Read off
                            // the program's snapshot, because the two keys sit
                            // under `[limits]` and an `[[app]]` block may write them.
                            // The snapshot's resolved cell read them once.
                            let disconnect = under.disconnect();
                            let mut peer = Peer {
                                running: Some(running),
                                supply,
                                cancels: disconnect
                                    .as_ref()
                                    .is_some_and(|disconnect| disconnect.cancels(verb.as_str())),
                                grace: disconnect
                                    .map_or(nvs_config::app::DISCONNECT_GRACE, |disconnect| {
                                        disconnect.grace
                                    }),
                                tree: ctx.borrow().safepoint_view(),
                                draining: draining.clone(),
                                seen: drain_seen.clone(),
                                period: drain_period,
                            };
                            let mut parked = false;
                            let mut cut = false;
                            // No waker is registered, and that is the seam rather
                            // than an omission: what ends this wait is the
                            // isolate's own end waking the **task** that started it
                            // (`Isolate::start` takes this connection's `Wake`),
                            // and `rule:concurrency/one-future-per-connection`'s loop re-polls whatever the task
                            // was resumed for. A waker stored here would be a
                            // second route to the same resume.
                            let opened = std::future::poll_fn(|cx| {
                                // The one thing this wait does besides ask: a
                                // request parked on a pull has published that it
                                // wants a chunk and woken this task, and `cx` is
                                // the context `hyper`'s `Incoming` has to be
                                // polled with. Ahead of the question, so that a
                                // request whose last act is to read its body is
                                // answered on this poll rather than one later.
                                // The pump is also where the body's end is seen,
                                // which ends the body wait.
                                if let Some(supply) = peer.supply.as_mut() {
                                    supply.pump(cx);
                                    if supply.ended() && phase.get() == Phase::Body {
                                        phase.set(Phase::Run);
                                    }
                                }
                                // The head, asked **before** the end below and
                                // never after it: a request that opened a stream
                                // and then ended between two polls still answers
                                // with the head it opened, where the other order
                                // would answer it with an empty buffered body and
                                // drop every byte it wrote. This poll's waker goes
                                // into the cell for the case the wait exists for —
                                // a program that opens a stream and then parks,
                                // whose head nothing else would come back to look
                                // for.
                                if let Some(head) = opening.take(cx.waker()) {
                                    return Poll::Ready(Some(head));
                                }
                                if peer.finished() {
                                    return Poll::Ready(None);
                                }
                                // `rule:concurrency/a-drain-closes-a-connection-cleanly`:
                                // the drain period bounds a request whose program is
                                // still running, and such a request moves no bytes, so
                                // no wait of the adapter's ends it. The cut is taken
                                // here, at the end of the same period the adapter's
                                // waits end at.
                                let cut_at = draining
                                    .is_draining()
                                    .then(|| drain_seen.period_ends(drain_period));
                                if cut_at.is_some_and(|at| at <= Instant::now()) {
                                    cut = true;
                                    return Poll::Ready(None);
                                }
                                // The drive files the wake for this instant after
                                // its pass, for `crate::bounds::wake_at`'s reason.
                                cut_due.set(cut_at);
                                parked = true;
                                Poll::Pending
                            })
                            .await;
                            cut_due.set(None);
                            // A request that made this future answer `Pending` left
                            // `hyper`'s read side blocked on the head it speculated
                            // about while the isolate ran — and a blocked read side
                            // is the one case `Conn::maybe_notify` skips its
                            // post-response read in. That read is what ends
                            // `Phase::Write` and starts the keep-alive clock
                            // (`crate::io`'s § *The clock*), so without a second
                            // poll an idle connection would sit under the write
                            // wait instead of the keep-alive one
                            // (`rule:http-server/four-idle-waits-all-finite`). One wake is the
                            // whole fix: `rule:concurrency/a-waker-is-one-permission-to-poll`'s loop re-polls with the
                            // response written and the dispatcher idle, which is
                            // where `hyper` reads again.
                            if parked {
                                std::future::poll_fn(|cx| {
                                    cx.waker().wake_by_ref();
                                    Poll::Ready(())
                                })
                                .await;
                            }
                            match opened {
                                // The head goes out with the request still running,
                                // so nothing is joined here: the isolate and the
                                // place it holds move onto the connection, and the
                                // drive loop at the end of this function collects
                                // them once the body they are writing has ended.
                                Some(head) => {
                                    let head = streamed(
                                        head,
                                        DrainCut {
                                            draining: draining.clone(),
                                            seen: drain_seen.clone(),
                                            period: drain_period,
                                            due: Rc::clone(cut_due),
                                        },
                                    );
                                    *writing.borrow_mut() = Some(Streamed {
                                        peer,
                                        _place: place.take(),
                                        recording,
                                        line: None,
                                    });
                                    ending = crate::spooled::Ending::Later;
                                    break head;
                                }
                                // The drain period ended with the program still
                                // running. The request tree is cancelled and this
                                // waits for it to end, and the client is told the
                                // server is going away.
                                None if cut => {
                                    peer.cancel();
                                    cut_by_the_drain()
                                }
                                // Nothing left to wait for, so this join does not
                                // park.
                                None => {
                                    let answer = peer.collect(&mut ctx.borrow_mut()).map_or_else(
                                        || refusal.map_or_else(failed, empty),
                                        |done| {
                                            // The events the request filed, on the
                                            // completion because that is the one channel out
                                            // of a finished isolate
                                            // (`nvs_runtime::host::Completion::trace`), and
                                            // derived here because this is where the request
                                            // has ended and its graph is complete.
                                            if let Some((request, trace, started)) = &recording {
                                                crate::trace::record(
                                                    request,
                                                    trace,
                                                    *started,
                                                    &done.trace,
                                                );
                                            }
                                            let ok = done.ok;
                                            ending = crate::spooled::Ending::of(&done);
                                            // Memory and CPU time are the limits
                                            // the gate's `failed` answers. A run
                                            // the door refused keeps its own
                                            // answer below.
                                            by_limit = refusal.is_none()
                                                && done.error.as_ref().is_some_and(|error| {
                                                    matches!(
                                                        error.limit,
                                                        Some(
                                                            nvs_runtime::Limit::Memory
                                                                | nvs_runtime::Limit::CpuTime
                                                        )
                                                    )
                                                });
                                            let response = finished(done, &asked);
                                            match refusal {
                                                Some(status) if !ok => empty(status),
                                                _ => response,
                                            }
                                        },
                                    );
                                    crate::spooled::read_into(
                                        input.as_deref_mut(),
                                        peer.supply.as_ref().and_then(Supply::recorded),
                                    );
                                    ending.read(peer.supply.as_ref().map(Supply::carried));
                                    // `rule:errors/http-message-defects`: a body
                                    // whose framing the client wrote wrong, or
                                    // that ended before its length, is a
                                    // `400` that closes, whatever the program
                                    // answered after its read failed, and no
                                    // rerun reads it again.
                                    if peer.supply.as_ref().is_some_and(Supply::malformed) {
                                        by_limit = false;
                                        malformed_head()
                                    } else {
                                        answer
                                    }
                                }
                            }
                        }
                        // The *argument* had no meaning on the other side, so no
                        // request was ever started. Everywhere else that is the
                        // parent's to raise; here the parent is a connection with
                        // nobody to raise it in, so it is one more `500`.
                        Err(_refused) => failed(),
                    };
                    // The first run's answer is dropped unsent: the rerun is what
                    // answers, and a rerun that fails as well answers the door's
                    // empty `500` through the carrier's status above.
                    match rerun.take().filter(|_| by_limit) {
                        Some(build) => next = Some((build.build(), None)),
                        None => break response,
                    }
                }
            }
        };
        // `rule:concurrency/a-connection-is-a-root-isolate` and `rule:concurrency/two-doors-one-isolate`'s other half, and the line above is what makes it
        // a root isolate rather than a resumed request: the request has been joined, so
        // its arena, its carrier and everything the peer authenticated with are
        // released before anything of the connection's exists. Both cells are
        // taken unconditionally — a `Reply::Done` never filled either, and a
        // request that ran and called neither `upgrade` member leaves them
        // empty, which is the same `None` and needs no second question.
        //
        // Started from `ctx`, which is this **connection's** context and not
        // the request's: that is the whole of "a root isolate, not a child of
        // the request tree", spelled as the parent it is given rather than as
        // a rule to remember. `Output::Capture` in both doors, because what a
        // connection *echoes* is no part of a response either way: a socket's bytes
        // are frames on a socket this response is over, and an event stream's events reach
        // the wire through the writing half the isolate is handed
        // (`nvs_host::Isolate::over_event_stream`) rather than through a sink,
        // so a stray `echo` between two events cannot land inside the framing a
        // client is parsing.
        //
        // Both cells are read here and the contradiction between them is decided here,
        // which is what `nvs_runtime::SseSlot::fill` means by "decided where
        // the response is written": a request that filled both asked for a
        // socket *and* an event stream, which is two responses where this
        // connection has one, and neither cell could have seen the other
        // without being the single tagged slot `rule:concurrency/two-doors-one-isolate`
        // spends two types to refuse.
        // Neither isolate is started, both prepared upgrades are dropped, which
        // releases their arguments (`nvs_runtime::Upgrade`), and the peer
        // is answered the `500` that says the server failed to build what it
        // was asked for. As with the refusals above it, there is no `catch`
        // left to report it to: the request that asked is over.
        //
        // The two are not started in the same place, and that is the hand-over's own
        // ordering rather than a shape this function chose: a socket isolate's
        // peer does not exist until the `101` is on the wire and `hyper` has
        // given the descriptor back, so it is prepared here and started at the
        // end of this function. An event stream's isolate takes no socket, so
        // there is nothing for it to wait for and it starts here.
        //
        // The request's own `[http]` block is taken off its response first,
        // because each arm below may replace that response, and what replaces it
        // is answered under the same block.
        let own_http = answered.extensions_mut().remove::<RequestHttp>();
        let socket = offered.as_ref().and_then(|(slot, _accept)| slot.take());
        let opened = match (
            socket,
            streaming.as_ref().and_then(nvs_runtime::SseSlot::take),
        ) {
            (Some(socket), Some(stream)) => {
                drop((socket, stream));
                answered = failed();
                None
            }
            // The upgrade's `101`, and it **replaces** whatever the request wrote for
            // itself: this connection has one response left and the peer is
            // owed the handshake rather than a page it cannot read. The request
            // still ended normally — that is what makes the upgrade legal — and
            // its own bytes are discarded here for the reason `answer` discards
            // a failed request's, which is that a half-meant body is worse than
            // none.
            (Some(socket), None) => {
                let (_slot, accept) = offered.expect("a slot that was filled came from an offer");
                answered = switching(&accept);
                *pending_socket.borrow_mut() = Some((socket, connection_record(traced, &labelled)));
                None
            }
            (None, stream) => stream,
        };
        // An event stream takes its place under `max_open` before its isolate
        // starts, as a WebSocket does at its framing. At the ceiling it is
        // answered admission's `503` with `Retry-After`, and no isolate is
        // started (`rule:concurrency/connection-bounds-are-finite`). The same
        // where the server's memory has no room for one more connection
        // (`crate::admit::Admission::a_connection_fits`).
        let opened = opened.and_then(|upgrade| {
            let place = crate::bounds::Slot::take(bounds.max_open)
                .filter(|_| serving.admission.a_connection_fits());
            if place.is_none() {
                answered = crate::admit::over_capacity();
            }
            place.map(|place| (upgrade, place))
        });
        if let Some((upgrade, place)) = opened {
            // The body before the isolate that writes it, because the two halves
            // are one call: the writing half goes into the isolate and the
            // reading half is what this connection answers with, so neither can
            // be handed anywhere before both exist.
            let (events, body) = Answer::event_stream(
                place,
                &bounds,
                draining,
                waits.write_idle,
                Rc::clone(beat_due),
            );
            let recorded = connection_record(traced, &labelled);
            if verb == hyper::Method::HEAD {
                // The head alone. The body has no exact size, so `hyper` states
                // no `Content-Length` of zero. No isolate starts:
                // nothing would read what it sends, so it would run unseen until
                // its first send.
                drop((upgrade, events));
                answered = event_stream(body);
            } else {
                match start_event_stream(upgrade, events, recorded, ctx) {
                    // The head goes out here and the events after it, so this
                    // **replaces** whatever the request wrote for itself, for the
                    // reason the upgrade's `101` does: this connection has one response
                    // left and the peer is owed the stream it asked for rather than
                    // a page it stopped reading for.
                    Some(running) => {
                        answered = event_stream(body);
                        kept(connection_isolates, running, &mut ctx.borrow_mut());
                    }
                    // The *argument* had no meaning on the other side. Not
                    // reachable through either `upgrade` member, whose own copy
                    // already accepted this graph once (`nvs_stdlib::socket`'s
                    // "copied twice per upgrade"), so there is no program to hand
                    // it back to and no `catch` left to report it in — the request
                    // that asked for a connection is over. It becomes the
                    // connection's `500` for the reason the request's refusal
                    // above does: the peer asked for something this server then
                    // failed to build, and answering it as though it had succeeded
                    // is the one thing that would be a lie.
                    None => answered = failed(),
                }
            }
        }
        // The request took as long as it took — a request's own runtime is
        // `rule:http-server/a-requests-blast-radius-is-bounded-at-four-tiers`'s ceiling and not a socket wait — and what remains on this
        // connection is a peer reading what it asked for.
        phase.set(Phase::Write);
        // Last, and once for every path above: `rule:http-server/secure-headers-with-nothing-written`'s set is what this
        // response carries beside whatever wrote it, and filling leaves a name
        // the answer already spelled for itself exactly as it is. The CORS answer
        // (`rule:http-server/cors-is-closed-until-origins-are-named`)
        // is written on the same terms and at the same point, so a response has
        // one place where policy reaches it rather than two. A request that set
        // its own `[http.headers]` or `[http.cors]` settings is answered under
        // the block they fold into (`RequestHttp`), and every other request
        // under the cached policy.
        if let Some(RequestHttp(http)) = own_http {
            Secure::of(Some(&http)).fill(answered.headers_mut(), scheme);
            Cors::of(Some(&http))
                .answer_to(sent_origin.as_ref())
                .fill(answered.headers_mut());
        } else {
            policy.secure.fill(answered.headers_mut(), scheme);
            crossing.fill(answered.headers_mut());
        }
        // After the policy is complete, so a policy from either source is the
        // one that learns the slotted page's two script hashes.
        if answered
            .extensions()
            .get::<crate::slotted::Slotted>()
            .is_some()
        {
            crate::slotted::allow_scripts(answered.headers_mut());
        }
        // At the same point and for the same reason: the `[debug] inline`
        // block's `<style>` element needs its nonce in the finished policy.
        if let Some(crate::debug_style::DebugStyle(nonce)) = answered
            .extensions_mut()
            .remove::<crate::debug_style::DebugStyle>(
        ) {
            crate::debug_style::allow_style(answered.headers_mut(), &nonce);
        }
        // After the policy and before the answer goes back, so that what is
        // counted is the response this connection actually writes — including
        // one the `101` or an event stream replaced the request's own with. A
        // streamed body's later bytes are not in the duration: what is measured
        // is the request, and a peer that reads slowly is not one.
        counted(
            &mut answered,
            labelled.as_deref(),
            origin.client(),
            traced,
            ran_under.as_ref().unwrap_or(snapshot),
            ending,
            input.take(),
        );
        // The bytes of a whole answer are still this request's until they are
        // written, so its place stays in the count until then.
        *sending.borrow_mut() = place.take();
        Ok(answered)
    });
    // **Driven through a borrow rather than moved in**, which is the whole of
    // what taking the socket back costs: `http1::Connection` is `Unpin` — the
    // service's future is already boxed inside `hyper`'s own dispatcher — so
    // polling it through a `Pin::new` leaves it owned by this frame, and
    // `into_parts` below can then have it. The alternative is
    // `with_upgrades()`, whose `I: Send + 'static` this connection cannot meet
    // and should not: [`crate::io::ConnectionIo`] is an `Rc` and a socket
    // registered on the core that accepted it, and making it `Send` to satisfy
    // a bound would be saying it may move between cores.
    let mut connection = http1::Builder::new()
        .max_headers(MAX_HEADER_LINES)
        .max_buf_size(MAX_HEAD_BYTES)
        .serve_connection(io, service);
    let mut asked_to_close = false;
    // This connection's place in its core's list, which `crate::shed` closes
    // connections from once the server's memory is full.
    let listed = crate::shed::Listed::new(&on_core.shed);
    let driven = block_on(std::future::poll_fn(|cx| {
        // A crossing a park on this core recorded is acted on at the next turn,
        // and this connection may be one of those it closes. A closed
        // connection gets no response, as a head past `header_timeout` gets
        // none. A park records the crossing its exact publish finds after the
        // poll's own check, so a shed is taken here too. Where it chose other
        // connections, this one waits one turn: they run first and free their
        // bytes, and this read would otherwise add a whole head on top of the
        // excess.
        let chose = crate::shed::shed_if_due(&on_core.shed);
        if listed.closing() {
            return Poll::Ready(Ok(()));
        }
        if chose && listed.wait_for_the_closes() {
            return Poll::Pending;
        }
        // `rule:concurrency/a-drain-closes-a-connection-cleanly`: a connection
        // idle between requests closes the moment it sees the drain, and only
        // `hyper` knows whether it is idle — the adapter's phase reads the
        // end-of-stream probe `hyper` makes during a streaming body as the
        // keep-alive wait, so the phase alone would cut a stream short. Once
        // the phase says the last answer was written, the question is put to
        // `hyper` once: an idle connection is closed on this poll, and one
        // still writing has keep-alive disabled and closes after its response.
        if !asked_to_close && phase.get() == Phase::KeepAlive && draining.is_draining() {
            asked_to_close = true;
            Pin::new(&mut connection).graceful_shutdown();
        }
        // A request that is still writing its answer may still be reading its
        // own body, and the wait that used to pump it has already returned —
        // so the pump moves here with the request. Ahead of the poll below for
        // the reason it was ahead of the question before: a chunk this task
        // already read reaches the program on this iteration rather than one
        // later. The borrow ends before the poll, which runs the service.
        if let Some(supply) = writing
            .borrow_mut()
            .as_mut()
            .and_then(|streamed| streamed.peer.supply.as_mut())
        {
            supply.pump(cx);
        }
        let polled = Pin::new(&mut connection).poll(cx);
        // The streamed half of the join above, on every poll of this connection
        // rather than at its end: a keep-alive connection frames its next
        // request as soon as this body has ended, so a join deferred to the end
        // of this function would leave one request's isolate uncollected across
        // the whole of the next one's.
        joined_when_ended(writing, &mut ctx.borrow_mut());
        // A whole answer is written once a poll ends with no write waiting for
        // room (`crate::io::ConnectionIo::write_parked`), and its place goes
        // back then. An idle keep-alive connection holds none, and what it holds
        // between requests is not counted as a request's
        // (`nvs_runtime::Ctx::between_requests`).
        if polled.is_pending() && !write_parked.get() && sending.borrow_mut().take().is_some() {
            ctx.borrow_mut().between_requests();
        }
        // What the connection holds now, for the choice a shed makes. `None`
        // while a request is in flight, so that request's connection is never
        // closed for memory.
        // A crossing this poll recorded is acted on before the turn ends, so
        // the connections it closes run before the next ready connection
        // reads. This connection may be one of them.
        if polled.is_pending() {
            // An open event stream keeps the connection, so its stack is a
            // running program's and not an idle connection's.
            listed.runs_a_program(
                connection_isolates
                    .borrow()
                    .iter()
                    .any(|isolate| !isolate.finished()),
            );
            listed.note(
                ctx.borrow().held_between_requests(),
                phase.get() == Phase::Head,
            );
            crate::shed::shed_if_due(&on_core.shed);
            if listed.closing() {
                return Poll::Ready(Ok(()));
            }
        }
        // The phase moves to `KeepAlive` inside the poll above, when `hyper`
        // reads after its answer. A drain that began earlier fired its wake
        // then, so nothing else would poll this connection again. The drive's
        // own wake polls it once more at once, and the question at the top is
        // put to `hyper` there.
        if polled.is_pending()
            && !asked_to_close
            && phase.get() == Phase::KeepAlive
            && draining.is_draining()
        {
            cx.waker().wake_by_ref();
        }
        // Last, and after the whole pass rather than inside it: an event stream
        // that is about to park has to be woken in time to write its keep-alive,
        // and a request the drain period cuts in time to be cut.
        // `crate::bounds::wake_at` owns why this is the only place that
        // deadline survives being filed. The cut's entry may replace an earlier
        // socket deadline. That wait is then read at the cut's wake, and it
        // ends no later than the request it belongs to.
        if polled.is_pending()
            && let Some(at) = beat_due.get().into_iter().chain(cut_due.get()).min()
        {
            crate::bounds::wake_at(at);
        }
        polled
    }));
    // A cancelled drive is `None`, and its connection is not closed as below:
    // the task that would wait out the peer is the one being ended. A
    // connection a shed chose is dropped at once, with nothing to answer.
    listed.leave();
    // `hyper` ends the drive in the poll that wrote a `101` or a last answer, so
    // the pending poll that gives a place back never comes. What follows is a
    // connection and no request: a socket may stay open for hours, and one that
    // kept its place would leave fewer for every other client.
    if sending.borrow_mut().take().is_some() {
        ctx.borrow_mut().between_requests();
    }
    let shed = listed.closing();
    let ended_cleanly = !shed && matches!(driven, Some(Ok(())));
    let framed = driven.unwrap_or(Ok(()));
    let upgrade = pending_socket.borrow_mut().take();
    let kept = !shed && (upgrade.is_some() || ended_cleanly);
    // Asked before the socket is framed, because the frame's buffer is the
    // largest part of what an open socket holds.
    let upgrade = upgrade.map(|(upgrade, recorded)| {
        listed.runs_a_program(true);
        Opening {
            upgrade,
            recorded,
            fits: serving.admission.a_connection_fits(),
        }
    });
    // A head `hyper` could not parse was already answered by `hyper` itself
    // (`400`, `414` or `431`), and its bytes are still at the front of the read
    // buffer. A TLS handshake is counted for the accept loop's warning. Only
    // this failed path reads the bytes, so a good request pays nothing. Both
    // paths take the parts through the one `into_parts` below: a second call is
    // a second `Parts` in this frame, which stays on every connection's stack
    // while it waits (`nvs_host::stack`'s *What a waiting request holds*).
    //
    // The refused connection is closed the way a clean end is
    // (`rule:http-server/a-response-is-not-lost-to-an-unread-body`): a head
    // over `MAX_HEAD_BYTES` leaves bytes unread, and a socket closed with bytes
    // unread is reset, which can take the `431` before the client reads it. Its
    // read buffer is freed first, so the linger holds the socket and no more.
    let unparsed = !kept && framed.as_ref().is_err_and(hyper::Error::is_parse);
    let parts = if kept || unparsed {
        let parts = connection.into_parts();
        if unparsed && starts_a_tls_handshake(&parts.read_buf) {
            on_core.tls_on_plain_port.seen();
        }
        if kept {
            Some((parts.io, parts.read_buf))
        } else {
            Some((parts.io, Bytes::new()))
        }
    } else {
        drop(connection);
        None
    };
    let drain_ends = draining
        .is_draining()
        .then(|| drain_seen.period_ends(drain_period));
    after_the_drive(
        parts,
        upgrade,
        ctx,
        connection_isolates,
        bounds,
        draining,
        drain_ends,
    );
    framed
}

/// The socket a `101` opened, as [`after_the_drive`] starts it.
struct Opening {
    /// The program that will run on the socket, and its argument.
    upgrade: nvs_runtime::Upgrade,
    /// What the connection's debug record is written under.
    recorded: Recorded,
    /// Whether the server's memory has room for one more connection
    /// (`crate::admit::Admission::a_connection_fits`).
    fits: bool,
}

/// What [`serve_connection`] does once `hyper` has stopped framing requests:
/// the socket handed to the connection isolate a `101` started, every connection
/// isolate joined, and a connection that ended cleanly closed. `parts` is what
/// `hyper` gave back of the connection, for an upgrade or a clean end.
///
/// Never inlined. Inlined, this frame is part of [`serve_connection`]'s, and
/// that frame stays on the connection's stack while it waits for each request
/// (`nvs_host::stack`'s *What a waiting request holds*).
#[inline(never)]
fn after_the_drive(
    parts: Option<(ConnectionIo, Bytes)>,
    upgrade: Option<Opening>,
    ctx: &RefCell<&mut Ctx>,
    connection_isolates: &RefCell<Vec<Box<dyn Running>>>,
    bounds: crate::bounds::Connection,
    draining: &Draining,
    drain_ends: Option<Instant>,
) {
    // `rule:concurrency/a-connection-is-a-root-isolate`'s hand-over, at the first moment both halves exist: the
    // `101` is on the wire, `hyper` has stopped framing, and the descriptor
    // under it is nobody's until this line takes it. `hyper` ends a connection
    // it answered `101` on without shutting the socket down, which is what
    // makes the same bytes a WebSocket from here.
    //
    // A connection that upgraded nothing never reaches this, and is closed by
    // [`close_after_the_response`] once its connection isolate is joined.
    let mut closing = None;
    if let Some(Opening {
        upgrade,
        recorded,
        fits,
    }) = upgrade
        && let Some((io, read_buf)) = parts
    {
        // What `hyper` read past the request head travels with the stream:
        // `crate::socket`'s docs § *What `hyper` had already read* is the home
        // of why dropping it would lose a frame for a client that did not wait
        // for the handshake.
        // `rule:concurrency/connection-bounds-are-finite`'s bounds, arming here because this is the first moment
        // the descriptor is a connection rather than a request: `crate::bounds`
        // is the home of the numbers, and every wait, frame and message from
        // this line on is inside them.
        let peer = crate::socket::Framed::new(
            io.into_stream(),
            read_buf.into(),
            // `rule:concurrency/connection-bounds-are-finite`'s numbers, the same
            // ones every response on this connection
            // was written under: they are read at the top of
            // [`serve_connection`], which is the one place they are read.
            bounds,
            // `rule:concurrency/a-drain-closes-a-connection-cleanly`: this server's drain, handed to the object
            // that acts on it. The close a shutdown sends is taken by the
            // connection's own loop, and [`crate::socket`]'s `receive` is
            // where that is argued.
            draining.clone(),
        );
        // The per-process connection ceiling (`rule:concurrency/connection-bounds-are-finite`),
        // and the ordering is the whole of what it
        // buys: a connection the process has no room for is told 1013 and
        // dropped *before* an isolate is allocated for it, which is
        // `crate::admit`'s rule about refusing before allocating applied to the
        // longer-lived thing. The same close answers a server whose memory has
        // no room for one more connection.
        if fits && peer.admitted() {
            let (program, args, narrowing) = upgrade.into_parts();
            // The *argument* had no meaning on the other side, which is the one
            // refusal left at this point and the one place it cannot be
            // reported: the request that asked is over, there is no `catch` to
            // reach and a peer that has read a `101` would not understand a
            // status. The socket closes with `peer` instead, which is the only
            // honest answer left.
            //
            // A fresh tree first, so the request's `wall_time` does not end the
            // connection (`nvs_runtime::Ctx::reroot_for_a_connection`).
            ctx.borrow_mut().reroot_for_a_connection();
            let mut isolate = Isolate::new(program, args, Output::Capture)
                .narrowed_by(narrowing)
                .over_socket(Box::new(peer));
            if let Some((trace, route)) = recorded {
                isolate = isolate.recording_connection(trace, route);
            }
            if let Ok(running) = isolate.start(&mut ctx.borrow_mut()) {
                connection_isolates.borrow_mut().push(running);
            }
        } else {
            peer.refuse();
        }
    } else if let Some((io, _)) = parts {
        closing = Some(io);
    }
    // A connection isolate outlives every request on this socket, so this is
    // where it is waited for: `hyper` has no more requests to frame, and a
    // connection task that returned here would retire with a live child, which
    // `nvs_host::Scheduler::orphan` cancels. It is the same point for both
    // doors even though they start a slice apart — an upgraded connection is
    // one whose HTTP life has ended and whose isolate now owns the socket, so
    // "after the connection future" is where its whole life is.
    //
    // The completion is dropped: nothing on this side reads a connection's
    // answer, and there is no response left to put one in. The order of the
    // joins keeps no place longer, because each isolate gives its own back.
    for running in connection_isolates.take() {
        drop(running.join(&mut ctx.borrow_mut()));
    }
    if let Some(io) = closing {
        let mut until = Instant::now() + LINGER;
        if let Some(ends) = drain_ends {
            until = until.min(ends);
        }
        close_after_the_response(io, until);
    }
}

/// Adds `running`, the isolate of an event stream, to the ones this connection joins at its end,
/// after it joined those that have ended. So a connection that opens one stream after another
/// keeps no answer of a program that is over.
///
/// Never inlined, for [`start_event_stream`]'s reason.
#[inline(never)]
fn kept(isolates: &RefCell<Vec<Box<dyn Running>>>, running: Box<dyn Running>, ctx: &mut Ctx) {
    let mut isolates = isolates.borrow_mut();
    // An ended isolate's join does not park (`Running::finished`), so the
    // borrow is over before anything else runs.
    for ended in isolates.extract_if(.., |isolate| isolate.finished()) {
        drop(ended.join(ctx));
    }
    isolates.push(running);
}

/// The upgrading request's trace and route, which a connection's debug record is written under
/// (`nvs_host::Isolate::recording_connection`), or `None` where the request had no trace.
type Recorded = Option<(nvs_runtime::TraceContext, String)>;

/// Starts the isolate of the event stream `upgrade` opened, which writes `events`, with its debug
/// record under `recorded` where the request has one. `None` where the argument had no meaning
/// on the other side.
///
/// Never inlined. Inlined, the isolate it builds and each copy its builder calls make are part
/// of the request's future, whose frame stays on the connection's stack while every request
/// waits (`nvs_host::stack`'s *What a waiting request holds*).
#[inline(never)]
fn start_event_stream(
    upgrade: nvs_runtime::Upgrade,
    events: nvs_runtime::stream::Emit,
    recorded: Recorded,
    ctx: &RefCell<&mut Ctx>,
) -> Option<Box<dyn Running>> {
    let (program, args, narrowing) = upgrade.into_parts();
    // A fresh tree first, so the request's `wall_time` does not end the
    // stream (`nvs_runtime::Ctx::reroot_for_a_connection`).
    ctx.borrow_mut().reroot_for_a_connection();
    let mut isolate = Isolate::new(program, args, Output::Capture)
        .narrowed_by(narrowing)
        .over_event_stream(events);
    if let Some((trace, route)) = recorded {
        isolate = isolate.recording_connection(trace, route);
    }
    isolate.start(&mut ctx.borrow_mut()).ok()
}

/// The [`Recorded`] of the request `traced` names, on the route `labelled` names. A request no
/// route matched has an empty route.
fn connection_record(
    traced: Option<nvs_runtime::TraceContext>,
    labelled: &Option<Box<str>>,
) -> Recorded {
    traced.map(|trace| (trace, labelled.as_deref().unwrap_or_default().to_owned()))
}

/// Closes a connection whose last response is written, so that its peer can
/// read that response: `rule:http-server/a-response-is-not-lost-to-an-unread-body`.
///
/// A socket closed while the peer's bytes are still unread in it is reset, not
/// closed, and a reset can discard a response the peer has received and not yet
/// read. A program that does not read a request body leaves that body unread,
/// and so does a `413`. So the FIN goes out first, and what the peer still
/// sends is read and discarded until it closes its side, its socket fails, or
/// `until` passes. Nothing read here reaches a program or `hyper`, so it is not
/// counted against `upload_total`: `until` is the whole bound.
///
/// What it spends: one [`crate::io::SCRATCH`] buffer of this coroutine's stack
/// while it reads, and the connection's coroutine for up to [`LINGER`] past
/// its last response. A peer that closes once it has the response ends it at
/// that read.
fn close_after_the_response(io: ConnectionIo, until: Instant) {
    let mut stream = io.into_stream();
    if stream.shutdown_write().is_err() {
        return;
    }
    stream.set_deadline(Some(until));
    let mut scratch = [0_u8; crate::io::SCRATCH];
    while let Ok(read) = stream.read(&mut scratch)
        && read > 0
    {}
}

/// The response one finished request is.
///
/// `rule:tooling/echo-always-has-a-sink`
/// 's table in code: inside an HTTP request `echo` writes to the response
/// body, and an isolate's `echo` reaches its own capture buffer, so
/// [`Completion::output`] **is** the body and no call site had to name a
/// format.
///
/// A request that failed answers `500` **with no body at all**, discarding
/// whatever it echoed before it failed. That is a decision rather than an
/// omission: a page rendered half-way is worse than none, and the failure
/// itself reaches a response only where a mode says it may
/// (`rule:errors/renderings`'s HTML rendering of a `Throwable`, in development), which is the
/// configuration slice's. Until there is a mode to ask, the fail-closed answer
/// is the status and nothing else.
/// What a response carries when nothing declared otherwise —
/// `rule:security/response-body-is-one-typed-member`
/// 's last bullet, which is what makes `rule:statements/nvs-is-the-only-open-tag`'s inline-HTML page shape
/// work with no ceremony. The runtime holds the value, so `Core\Test::request`
/// reports the same one.
const ECHOED: &str = nvs_runtime::host::ECHOED_MEDIA_TYPE;

/// What a declaration that is not a header value becomes.
///
/// `rule:http-server/a-request-resolves-in-five-steps`
/// already names this for a static file's unknown extension, and it is the
/// fail-closed answer for the same reason: `nosniff` renders it inert, so a
/// program that declared something a header cannot carry gets a body no
/// browser will execute rather than one it guesses at. Falling back to
/// [`ECHOED`] would be the opposite — the one type this server should never
/// arrive at by accident.
const UNSPELLABLE: &str = "application/octet-stream";

fn answer(done: Completion) -> Response<Answer> {
    if !done.ok {
        // Ahead of the status below, and deliberately: a request that failed
        // answers `500` whatever it had declared before it failed, because the
        // declaration was about the answer it did not manage to give.
        return failed();
    }
    // `rule:security/response-body-is-one-typed-member`: the request's own body member said what these bytes are,
    // and an `echo` said nothing, which that rule reads as HTML.
    // The default is a static value, so a request that declared nothing
    // allocates no header value.
    let content_type = done.content_type.as_deref().map_or_else(
        || HeaderValue::from_static(ECHOED),
        |declared| {
            HeaderValue::from_bytes(declared.as_bytes())
                .unwrap_or(HeaderValue::from_static(UNSPELLABLE))
        },
    );
    let mut response = Response::new(Answer::written(done.output));
    // `Core\Response`'s status, on the same channel and read the same way: the
    // request said what its answer means, and a request that said nothing
    // means `200`, which is what `Response::new` already built. `from_u16`
    // cannot refuse what `Core\Response::setStatus` admits — it accepts
    // `100..=999` and the member accepts `100..=599` — so the fallback here is
    // the same layer-below arrangement [`UNSPELLABLE`] is, kept rather than
    // reduced to a comment about one.
    if let Some(code) = done.status {
        *response.status_mut() = StatusCode::from_u16(code).unwrap_or(StatusCode::OK);
    }
    response
        .headers_mut()
        .insert(header::CONTENT_TYPE, content_type);
    // `rule:errors/debug-dump`'s `[debug] inline` block wrote a `<style>`
    // element with this nonce, and the policy step adds it to the response's
    // policy (`crate::debug_style`).
    if let Some(nonce) = done.style_nonce {
        response
            .extensions_mut()
            .insert(crate::debug_style::DebugStyle(nonce));
    }
    // [`overrides`] owns the ordering and what it costs.
    overrides(&mut response, done.headers);
    response
}

/// The response one finished request is, whichever of the two bodies it has.
///
/// A request answers with the bytes it wrote or with a file it **named**, and
/// the name is both the question and the answer: `Core\Response::sendFile`
/// leaves a path on the completion and writes nothing into
/// [`Completion::output`], so there is one field to ask and no ordering to get
/// right. [`answer`] takes the first body and [`sent`] the second.
///
/// A request that failed goes to [`answer`] whatever it named, which is that
/// function's `500` reached without opening anything: a handler that declared a
/// file and then threw did not get to give the response the file was for, and
/// reading a path for a body nobody will be sent is authority spent on nothing.
fn finished(mut done: Completion, asked: &HeaderMap) -> Response<Answer> {
    // The request's own `[http]` block, which the policy step builds this
    // response's header set and CORS answer from in place of the server's
    // (`RequestHttp`). A request that set none carries nothing here.
    let http = done.http.take();
    let mut response = match done.file_body.take() {
        Some(file) if done.ok => sent(done, file.named(), asked, &statics::Granted(&file)),
        _ => answer(done),
    };
    if let Some(http) = http {
        response.extensions_mut().insert(RequestHttp(http));
    }
    response
}

/// The `[http]` block one request's response is answered under, where the
/// request set a `[http.headers]` or `[http.cors]` setting of its own
/// (`rule:http-server/policy-headers-are-runtime-class-and-setheader-wins`).
///
/// The policy step in [`serve_connection`] takes it off the response and builds
/// a header set and a CORS answer from it for this response alone. A response
/// without one is answered under the cached [`Policy`].
///
/// **What it spends:** for a request that set such a setting, one rendered
/// header set and one CORS policy, a few hundred bytes, dropped with the
/// response. Nothing for every other request.
#[derive(Clone, Debug)]
struct RequestHttp(Box<nvs_config::tree::Http>);

/// The response a request that named a file is — [`answer`]'s other half for
/// `rule:security/response-body-is-one-typed-member`'s file row.
///
/// **The file is answered by the static policy and by nothing here**, which is
/// the whole of this function: [`crate::statics::send`] already owns the
/// media-type table, the `ETag`, the conditional and the range
/// (`rule:security/response-body-is-one-typed-member`), and it is the same policy in both
/// deployments. So a program that sends a file gets what a mount table serving
/// the same file gets, rather than a second answer this loop would have to keep
/// correct — and the bytes are read at the connection, one chunk at a time
/// while they are sent, instead of ever having passed through the request.
///
/// **Nothing about the program's authority is re-asked here.** The member
/// resolved the name under the calling namespace's `fs.read` and refused
/// everything it could not send (`nvs_stdlib::response`'s `sendFile`), and this
/// side has no capability table to ask. `source` opens the path that check
/// resolved and follows no link ([`crate::statics::Granted`]), so a link planted
/// since is a `500`. What the policy does re-ask is whether
/// the file is *still there*: one that vanished between the two answers `404`,
/// which is its own rule rather than a hole in this one.
///
/// A declared status is honoured only over the policy's `200`. A `206`, a `304`
/// and a `416` are answers about **this representation** — the peer asked a
/// question about the bytes and got the reply that question has — while a
/// program's `setStatus` was about the response as a whole, and letting it
/// overwrite a `304` would answer a validated cache with a body it did not ask
/// for. [`overrides`] applies after, unchanged: `Content-Disposition` is how a
/// download name is set on a file this member sent, and `Core\Response` gives
/// `setHeader` the last word over a policy-owned header either way.
fn sent(
    done: Completion,
    file: &Path,
    asked: &HeaderMap,
    source: &dyn statics::Source,
) -> Response<Answer> {
    // There is no isolate in a file, so the policy answers with a response and
    // never with something to run. The other arm is [`Reply`]'s second variant
    // rather than a case this can reach.
    let Reply::Done(mut response) = statics::send(file, asked, source) else {
        return failed();
    };
    let declared = done.status.filter(|_| response.status() == StatusCode::OK);
    if let Some(code) = declared {
        *response.status_mut() = StatusCode::from_u16(code).unwrap_or(StatusCode::OK);
    }
    overrides(&mut response, done.headers);
    response
}

/// The head of a response whose body is still being written, and the reading
/// half as that body.
///
/// [`answer`]'s other half, and what is *not* here is the difference: the
/// request has not ended, so there is no completion to read a status, a content
/// type or a header off. What the peer is told is what the request had declared
/// when it opened the stream, which `nvs_runtime::stream::Opened` carries and
/// owns the reasoning for. No fallback to [`ECHOED`] either — a stream declares
/// its own type by construction, the member that opens one takes the type as
/// its argument.
fn streamed(head: stream::Opened, cut: DrainCut) -> Response<Answer> {
    let content_type = HeaderValue::from_bytes(head.content_type.as_bytes())
        .unwrap_or(HeaderValue::from_static(UNSPELLABLE));
    let mut response = Response::new(Answer::Streaming {
        drain: head.drain,
        alive: None,
        cut: Some(cut),
        left: head.length,
        tail: None,
        stopped: false,
    });
    if let Some(code) = head.status {
        *response.status_mut() = StatusCode::from_u16(code).unwrap_or(StatusCode::OK);
    }
    response
        .headers_mut()
        .insert(header::CONTENT_TYPE, content_type);
    // `rule:core-classes/html-later`: a proxy that buffers would hold the shell
    // back until the last fill, which is the one thing slotting is for.
    if head.slotted {
        response.headers_mut().insert(
            HeaderName::from_static("x-accel-buffering"),
            HeaderValue::from_static("no"),
        );
        response.extensions_mut().insert(crate::slotted::Slotted);
    }
    if let Some(http) = head.http {
        response.extensions_mut().insert(RequestHttp(http));
    }
    overrides(&mut response, head.headers);
    response
}

/// The headers that frame a message or describe its connection, which
/// [`overrides`] never takes from a program.
const FRAMING: [HeaderName; 4] = [
    header::CONTENT_LENGTH,
    header::TRANSFER_ENCODING,
    header::CONNECTION,
    header::UPGRADE,
];

/// Writes what the program declared onto the response this server built.
///
/// Last, and that ordering is the whole of what `setHeader` means: it
/// gives a program an override of a policy-owned header on one response, so
/// what the program set is written after everything this server wrote for
/// itself. `rule:http-server/policy-headers-are-runtime-class-and-setheader-wins`
/// is why the policy is not narrowing-only, and the reverse order would leave
/// the member with no effect on exactly the headers it exists to change.
///
/// A pair this crate cannot spell is dropped rather than answered with:
/// `Core\Response::setHeader` refuses a name that is not a token and a value
/// outside printable ASCII at the member, so nothing a program can write
/// arrives here — this is [`UNSPELLABLE`]'s arrangement again, kept as a layer
/// below rather than reduced to a comment about one.
///
/// The value is judged by its bytes, with `HeaderValue::from_bytes`: what this
/// layer defends is the header line, and obs-text (a byte above 127) cannot end
/// one. `HeaderValue::from_str` refuses obs-text since `http` 1.6, because
/// `to_str` cannot give it back, and that is the member's rule, not this one's.
///
/// A framing header ([`FRAMING`]) is dropped the same way. `hyper` frames a
/// body by a `Content-Length` it is handed, so one that disagrees with the
/// body desynchronises the connection (and trips a debug assertion), and a
/// `Transfer-Encoding`, `Connection` or `Upgrade` is a statement about the
/// connection that only this server makes. The member refuses all four.
///
/// `insert` and `append` are the two halves of the row's own
/// `DeclaredHeader::append`, and this is the layer that would otherwise
/// collapse a repeated name: `insert` replaces every value already under it,
/// which is what an override is and what a second `Set-Cookie` must not meet.
/// Applying the rows in order is safe because `Ctx::declare_header` holds a
/// replacing row ahead of every appending one for its name.
fn overrides(response: &mut Response<Answer>, headers: Vec<nvs_runtime::DeclaredHeader>) {
    for declared in headers {
        let name = HeaderName::try_from(&*declared.name);
        let value = HeaderValue::from_bytes(declared.value.as_bytes());
        let (Ok(name), Ok(value)) = (name, value) else {
            continue;
        };
        if FRAMING.contains(&name) {
            continue;
        }
        if declared.append {
            response.headers_mut().append(name, value);
        } else {
            response.headers_mut().insert(name, value);
        }
    }
}

/// `400`, carrying nothing — `rule:http-server/trusted-proxies-is-empty-and-empty-reads-nothing`'s one refusal, joining
/// `rule:errors/http-message-defects`'s closed list.
///
/// No body for [`failed`]'s reason and one more of its own: the peer that would
/// read it is a proxy, the operator who needs the detail is reading a log, and
/// naming which hop of an `X-Forwarded-For` chain was unreadable would echo
/// attacker-written text back over the wire.
fn unusable_forward() -> Response<Answer> {
    let mut response = Response::new(Answer::empty());
    *response.status_mut() = StatusCode::BAD_REQUEST;
    response
}

/// The empty answer to a CORS preflight with `status`. A `4xx` is the policy refusing the
/// origin, and carries that cause to the debug spool's `request` line.
fn preflighted(status: StatusCode) -> Response<Answer> {
    let mut response = Response::new(Answer::empty());
    *response.status_mut() = status;
    if status.is_client_error() {
        response.extensions_mut().insert(Refused::Origin);
    }
    response
}

/// `400` with `Connection: close`, carrying nothing, for a head
/// [`crate::heads`] refused. Closing, because the bytes after that head were
/// framed by it.
fn malformed_head() -> Response<Answer> {
    closing_refusal(StatusCode::BAD_REQUEST)
}

/// The `431` for a head longer than [`MAX_HEAD_BYTES`] that `hyper` framed,
/// which closes the connection as `hyper`'s own `431` does.
fn head_too_large() -> Response<Answer> {
    closing_refusal(StatusCode::REQUEST_HEADER_FIELDS_TOO_LARGE)
}

/// An empty answer with `status` to a head the server could not read, which
/// closes the connection.
fn closing_refusal(status: StatusCode) -> Response<Answer> {
    let mut response = empty(status);
    response.extensions_mut().insert(Refused::Malformed);
    response
        .headers_mut()
        .insert(header::CONNECTION, HeaderValue::from_static("close"));
    response
}

/// RFC 6455's opening handshake, read off the request that framed an upgrade:
/// the `Sec-WebSocket-Accept` this connection would answer with, and `None`
/// where the request was not one.
///
/// **Everything RFC 6455 § 4.2.1 names is read here.** `hyper` frames an upgrade for any
/// `Upgrade` header on any verb, so it never says that a WebSocket asked. A
/// proxy that reads the whole opening forwards a request that is none as an
/// ordinary one, and a `101` to it would leave the two disagreeing on what the
/// bytes after it are. So the verb is `GET`, `Upgrade` names `websocket`,
/// `Connection` names `upgrade`, the version is 13, and there is a key to
/// derive the accept from.
///
/// **An opening has no body.** The bytes of one would be read as frames, so a
/// request that declares any is no opening. `Content-Length: 0` declares none.
pub(crate) fn websocket_opening(
    method: &hyper::Method,
    headers: &header::HeaderMap,
) -> Option<String> {
    let bodiless = !headers.contains_key(header::TRANSFER_ENCODING)
        && headers
            .get_all(header::CONTENT_LENGTH)
            .iter()
            .all(|length| length.as_bytes() == b"0");
    if method != hyper::Method::GET
        || !bodiless
        || !names_token(headers, &header::UPGRADE, b"websocket")
        || !names_token(headers, &header::CONNECTION, b"upgrade")
    {
        return None;
    }
    let thirteen = headers
        .get("sec-websocket-version")
        .is_some_and(|version| version.as_bytes() == b"13");
    if !thirteen {
        return None;
    }
    headers
        .get("sec-websocket-key")
        .map(|key| crate::socket::accept_key(key.as_bytes()))
}

/// Whether a line of the header `name` lists `token`, without regard to case.
fn names_token(headers: &header::HeaderMap, name: &header::HeaderName, token: &[u8]) -> bool {
    headers.get_all(name).iter().any(|value| {
        value
            .as_bytes()
            .split(|&byte| byte == b',')
            .any(|listed| listed.trim_ascii().eq_ignore_ascii_case(token))
    })
}

/// `101`, and the three field lines RFC 6455 answers an opening with.
///
/// It carries no body, and `hyper` treats it as the switch it is: the bytes
/// after this response are frames, and the descriptor is handed back through
/// the `OnUpgrade` this connection kept.
///
/// A malformed accept cannot reach here — [`websocket_opening`] derived it from
/// the peer's own key and base64 is header-safe — so the fallible spelling of
/// building the value is discharged with a `500`, which is the same answer the
/// rest of this door gives a thing it failed to build.
fn switching(accept: &str) -> Response<Answer> {
    let Ok(accept) = HeaderValue::from_str(accept) else {
        return failed();
    };
    let mut response = Response::new(Answer::empty());
    *response.status_mut() = StatusCode::SWITCHING_PROTOCOLS;
    let headers = response.headers_mut();
    headers.insert(header::UPGRADE, HeaderValue::from_static("websocket"));
    headers.insert(header::CONNECTION, HeaderValue::from_static("Upgrade"));
    headers.insert(header::SEC_WEBSOCKET_ACCEPT, accept);
    response
}

/// `rule:concurrency/two-doors-one-isolate`'s `200 text/event-stream`, over the
/// body a connection isolate writes its events into.
///
/// [`switching`] one door over, and the same replacement: a request that opened
/// an event stream is answered with this instead of with what it wrote for
/// itself. What differs is that there is a body — the upgrade's hand-over takes the
/// socket and this one takes nothing but the response the request already had.
///
/// **The status is `200` because the protocol says so**, which is why nothing
/// here reads what the request declared: `Core\Sse::startStream` refuses a program
/// that set one, and door one's program is a different isolate that never saw
/// this response at all. The media type and the field lines beside it are
/// [`nvs_runtime::sse`]'s, read from there by both doors so that one event
/// stream cannot arrive with a head the other would not have sent.
///
/// A name or a value this crate could not spell is skipped rather than
/// answered, which is [`overrides`]' own shape and unreachable here: these are
/// constants, and a constant that could not be a header would fail the case
/// below before it reached a peer.
///
/// **The stream's own bounds are in `body`** ([`Answer::event_stream`]), and
/// `crate::bounds::EventStream` is what they are. An event stream that sends nothing still has to move a byte before
/// `nvs_config::server::Waits::write_idle` closes the connection it is being
/// written over, and a stream saying nothing is the ordinary state of one
/// rather than a fault; and a stream that never goes quiet is closed at the
/// connection's lifetime regardless. Which of `crate::bounds::Connection`'s
/// fields an event stream reads, and which one it must not, is that type's.
fn event_stream(body: Answer) -> Response<Answer> {
    let mut response = Response::new(body);
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static(nvs_runtime::sse::MEDIA_TYPE),
    );
    for (name, value) in nvs_runtime::sse::DECLARED_HEADERS {
        let (Ok(name), Ok(value)) = (HeaderName::try_from(name), HeaderValue::from_str(value))
        else {
            continue;
        };
        headers.insert(name, value);
    }
    response
}

/// `500`, carrying nothing — `answer`'s docs own why the body is empty.
fn failed() -> Response<Answer> {
    empty(StatusCode::INTERNAL_SERVER_ERROR)
}

/// `status`, carrying nothing.
fn empty(status: StatusCode) -> Response<Answer> {
    let mut response = Response::new(Answer::empty());
    *response.status_mut() = status;
    response
}

/// `503` with `Connection: close`, for a request the drain period ended while
/// its program was still running
/// (`rule:concurrency/a-drain-closes-a-connection-cleanly`).
///
/// [`Reply::draining`]'s status, and no `Retry-After` for its reason: this
/// process is on its way out. The client gets a status it can retry on
/// another instance, where closing the connection with no answer would look
/// like a network failure.
fn cut_by_the_drain() -> Response<Answer> {
    let mut response = Response::new(Answer::empty());
    *response.status_mut() = StatusCode::SERVICE_UNAVAILABLE;
    response
        .headers_mut()
        .insert(header::CONNECTION, HeaderValue::from_static("close"));
    response
}

/// A listening socket [`serve_on_this_core`] accepts on, and the whole of what
/// differs between the families it may be.
///
/// `rule:http-server/a-unix-socket-listener` gives the server a second
/// transport and says nothing about a connection differs past the accept, so
/// the accept is where the difference is spent: one method, answering the
/// connection as [`NvsConnection`] and who connected as an [`Arrival`]. That
/// second half is why the trait is here rather than in `nvs-host` — deriving
/// an arrival is deciding what the operating system just asserted about trust
/// (`rule:http-server/trusted-proxies-is-empty-and-empty-reads-nothing`), and
/// that reading belongs in the crate that applies it.
///
/// Object-safe on purpose: a boot whose `[server] listen` mixes the two
/// families holds one collection of listeners, so `nvs serve` hands each core a
/// `dyn Listening` and the loop above is generic over `?Sized`.
pub trait Listening {
    /// The next connection, or `None` for a park that ended without one —
    /// [`nvs_host::NvsAcceptor::accept_or_woken`], with the arrival derived.
    ///
    /// # Errors
    ///
    /// The socket's own, on that function's terms.
    fn arrived_or_woken(&mut self) -> io::Result<Option<(NvsConnection, Arrival)>>;

    /// The address this listener accepts on, as a log line names it, or `None`
    /// where the socket cannot say. Read only when a line is written.
    fn address(&self) -> Option<String> {
        None
    }
}

impl Listening for NvsListener {
    /// The peer is taken from the accept rather than asked of the socket
    /// afterwards: this is the one place where who connected is a fact the
    /// operating system has just stated, and a `peer_addr` later would be
    /// re-deriving it from a descriptor that may already have failed.
    fn arrived_or_woken(&mut self) -> io::Result<Option<(NvsConnection, Arrival)>> {
        Ok(self
            .accept_or_woken()?
            .map(|(stream, peer)| (NvsConnection::Tcp(stream), Arrival::Tcp(peer.ip()))))
    }

    fn address(&self) -> Option<String> {
        self.local_addr().ok().map(|bound| bound.to_string())
    }
}

#[cfg(unix)]
impl Listening for nvs_host::NvsUnixListener {
    /// The peer is not read at all. A Unix-domain socket's address is a path or
    /// nothing, never an address a forwarded header could be checked against,
    /// and `rule:http-server/a-unix-socket-listener` makes the connection
    /// trusted for the filesystem's own reason: what decided who may connect
    /// was the mode on the socket.
    fn arrived_or_woken(&mut self) -> io::Result<Option<(NvsConnection, Arrival)>> {
        Ok(self
            .accept_or_woken()?
            .map(|(stream, _)| (NvsConnection::Unix(stream), Arrival::Unix)))
    }

    fn address(&self) -> Option<String> {
        let bound = self.local_addr().ok()?;
        bound.as_pathname().map(|path| path.display().to_string())
    }
}

/// Accepts on `listener`, giving every connection its own coroutine, until
/// `draining` begins, `keep_serving` breaks, or the listener itself fails.
///
/// Called from a task on a core: the connections are its children, which is
/// this module's docs § *One connection per coroutine*. `keep_serving` is asked
/// after each connection has been handed over — a server that runs until the
/// process ends answers `ControlFlow::Continue(())` every time, and a test that
/// wants one connection answers `Break`. It is a callback rather than a flag
/// because what stops a server is a decision the caller owns, and this loop has
/// no business polling for it.
///
/// `admission` is shared with every other core rather than cloned per core,
/// which is `rule:http-server/the-server-block-is-boot-class`'s "counted process-wide": a per-core share would let
/// one hot core refuse while its neighbours idle. Every connection this loop
/// hands over gets a handle on the same count.
///
/// `report` is handed the one line [`AcceptBackoff`] produces per window as a
/// `String`: this crate is given a socket and not a logger, and the boot that
/// chose where a note goes is the one that owns writing it there.
///
/// `draining` is read at the top of every pass and written by the tail. Read,
/// because what stops a process — a terminating signal or a service manager —
/// begins the drain from another thread entirely, and a loop
/// parked in `accept` would otherwise find out when the next connection
/// arrived: the wake registered for the loop's whole life is what ends that
/// park, and [`nvs_host::wake_at_drain`] owns its contract. Written, because a
/// loop that stopped for `keep_serving` is draining too, and the `health_path` probe
/// answers `503` through [`Reply::health`] from that line on — the tail below
/// is that drain. Handed in rather than returned because the handler is built
/// before the loop is, and it is what the probe is answered from.
///
/// `waits` are the boot's, handed to every connection, which trades them for
/// a reloaded snapshot's own ([`serve_connection`]). A connection already
/// accepted keeps the waits it started with: `header_timeout` and
/// `keepalive_timeout` apply before any Novis code exists on it, so moving
/// them under an open socket is a promise two of the four could not keep.
///
/// `serving` is cloned once, into this core's [`OnCore`], and every connection
/// the loop accepts shares that value: one valve and one holder for the whole
/// process, and one record of the standing configuration per core.
///
/// # Errors
///
/// The listener's own, which ends the whole loop — a listening socket that
/// cannot accept is not a condition the next iteration recovers from. The
/// exceptions are a shortage of descriptors or memory and a failed network of
/// the new connection, which [`AcceptBackoff`] waits out. None of them is the
/// listener's own, so ending this loop would leave the server down after they
/// clear (`rule:http-server/the-accept-loop-backs-off`).
/// [`nvs_host::NvsListener::accept`] already retries the failures that belong
/// to one connection rather than to the socket. Also `Other` when this is
/// called off a task, because there is then no parent to put a connection
/// under and serving it on this stack would silently be a one-connection
/// server.
pub fn serve_on_this_core<L, H>(
    listener: &mut L,
    handler: &Rc<H>,
    waits: Waits,
    serving: &Serving,
    draining: &Draining,
    mut report: impl FnMut(&str),
    mut keep_serving: impl FnMut() -> ControlFlow<()>,
) -> io::Result<()>
where
    L: Listening + ?Sized,
    H: Fn(Request<Incoming>, Origin, &Record) -> Reply + 'static,
{
    // Taken once, and it is also the check that this is a task at all: a wake
    // exists exactly when `spawn_child` has a parent to hang a child off.
    let Some(parent) = Wake::current().map(Rc::new) else {
        return Err(io::Error::other(
            "the accept loop must run as a task on a core",
        ));
    };
    // `rule:observability/a-registry-is-per-core-and-nothing-reads-it`'s
    // registry, taken here because this is the core that will serve through it
    // and because the tree naming the exporter is on [`Serving`] already.
    // `[metrics]` reloads (`rule:config/reloadability-is-its-own-field`), so each
    // accepted connection compares the published snapshot with the one this core
    // was last metered from, and meters it again where they differ: a new
    // exporter or `max_series` reaches the core without a counter resetting.
    // Nothing is built where no exporter is named, and every count below is then
    // a branch — `crate::metrics::meter_this_core` owns why a registry that
    // already exists is adopted rather than started again.
    //
    // The core's record is built here, before anything is accepted, so no
    // request makes it on first use. Every connection on this core shares it.
    let on_core = Rc::new(OnCore::new(serving.clone()));
    let mut metered = Arc::clone(on_core.standing().host());
    crate::metrics::meter_this_core(&metered.config);
    // The drain every connection this core accepts under one tree reads, made
    // again only when an accept finds a newer tree published. So an accept
    // costs no lock and no registration while the tree stays the same.
    let mut accepted_under = (
        metered.generation,
        draining.for_connection(&serving.generations, metered.generation),
    );
    let outstanding = Rc::new(Cell::new(0_usize));
    // This core's place in the process's fair share (`crate::share`), which
    // every accept loop of the core counts in. `None` checks nothing.
    let seat = serving.seat().map(Rc::new);
    let mut backoff = AcceptBackoff::default();
    // One registration for the whole loop rather than one per park: this task
    // outlives every connection it accepts, so a wake taken per accept would be
    // a cross-thread handle issued and dropped once per *connection served* on
    // the one path a server spends its life in. It is dropped at the tail, by
    // which point the drain it was waiting for has either fired it or is over.
    let woken_at_drain = nvs_host::wake_at_drain(draining.bit());

    loop {
        // A connection that ends wakes this loop (`Served`), so a TLS handshake
        // it counted is reported on the pass that follows, and so are the
        // connections a full memory closed. A crossing recorded since the last
        // connection turn on this core is acted on here too.
        crate::shed::shed_if_due(&on_core.shed);
        report_tls_on_plain_port(&on_core, listener, &mut report);
        report_shed(&on_core, &mut report);
        report_no_stack(&on_core, &mut report);
        // Read here rather than only through `keep_serving` below, because the
        // two answers arrive differently: a caller's seam is a decision this
        // loop asks for after a connection, and a drain is a fact some other
        // thread published while this one was parked in `accept`.
        if draining.is_draining() {
            break;
        }
        // A core over its share of the process's load parks on its own
        // connections and accepts nothing (`crate::share`). A connection that
        // ends on this core wakes it, and so do the drain and a core that goes
        // over its share while this one is under it.
        if let Some(seat) = &seat
            && seat.over_share(&serving.admission)
            && let Some(wake) = nvs_host::wake_this_task()
            && seat.ready_to_park(wake, &serving.admission)
        {
            let resumed = suspend_current(Waiting::ParkedPast(PastWallTime::ServerTask));
            if resumed.cancelled() {
                break;
            }
            // Not suspended is a loop with no core to hand back, which accepts
            // rather than spin.
            if resumed.suspended() {
                continue;
            }
        }
        let (stream, arrival) = match listener.arrived_or_woken() {
            // The park ended and named nothing — the drain above is what this
            // goes back round to read.
            Ok(None) => continue,
            Ok(Some(accepted)) => {
                backoff.accepted();
                accepted
            }
            Err(err) => {
                // `rule:http-server/the-accept-loop-backs-off`. `after` answering `None` is every other
                // failure, and those still end the loop on the terms above.
                let Some((wait, note)) = backoff.after(&err, Instant::now()) else {
                    return Err(err);
                };
                if let Some(note) = note {
                    report(&note);
                }
                // The core is handed back for the wait, so the connections this
                // loop already spawned keep being served through a shortage
                // that is the process's and not theirs. A cancelled wait is the
                // task being torn down, which is the tail's own answer below.
                if matches!(nvs_host::sleep(wait), Woken::Cancelled) {
                    break;
                }
                continue;
            }
        };
        let published = Arc::clone(on_core.standing().host());
        if published.generation != accepted_under.0 {
            accepted_under = (
                published.generation,
                draining.for_connection(&serving.generations, published.generation),
            );
        }
        if !Arc::ptr_eq(&published, &metered) {
            crate::metrics::meter_this_core(&published.config);
            metered = published;
        }
        let handler = Rc::clone(handler);
        // An `Rc`: the core's record and what it serves under are this core's,
        // so a connection takes them with no write another core sees.
        let on_core = Rc::clone(&on_core);
        // The connection's own drain, which this server's stop and a reload
        // that replaces the tree it was accepted under both begin.
        // `rule:concurrency/connection-bounds-are-finite`'s shutdown close is
        // taken by a connection isolate's own loop, so what the drain needs is
        // a handle on the far side of the hand-over. The health probe and
        // `Core\Server::isDraining()` read the server's drain, never this one.
        let draining_here = accepted_under.1.clone();
        // Counted in *here* rather than inside the body, so that a connection
        // handed over is already outstanding by the time the shutdown below can
        // look; `Served`'s `Drop` is what counts it back out, and it is a drop
        // and not a line at the end of the body because a cancelled coroutine
        // is torn down where it parked and never reaches one.
        outstanding.set(outstanding.get() + 1);
        if let Some(seat) = &seat {
            seat.enter();
        }
        let served = Served {
            outstanding: Rc::clone(&outstanding),
            parent: Rc::clone(&parent),
            seat: seat.clone(),
        };
        let spawned = spawn_child(Ctx::new(OutputSink::Sink), TaskRoot::Request, move |ctx| {
            let _served = served;
            // This task's context is the root of one connection's request tree,
            // and `OutputSink::Sink` because a connection of itself writes
            // nothing: a request's bytes are captured by its own isolate and
            // come back as data (`rule:tooling/echo-always-has-a-sink`).
            //
            // A connection's own failure is the connection's. There is nobody
            // to report a reset peer to, the socket that would carry the report
            // is the one that failed, and the accept loop above must not stop
            // for it — the log this belongs in is the slice that gives this
            // loop a configuration.
            drop(serve_connection(
                stream,
                arrival,
                ctx,
                handler.as_ref(),
                waits,
                &on_core,
                &draining_here,
            ));
        });
        if spawned.is_none() {
            // Unreachable while `Wake::current` answered above, and the guard
            // went down with the Rust closure that was never run, so the tally is
            // already honest.
            return Err(io::Error::other(
                "the accept loop must run as a task on a core",
            ));
        }
        if keep_serving().is_break() {
            break;
        }
        // One accept per turn where the cores share the load: the loop goes to
        // the back of its core's run queue before the next accept, so the
        // cores a burst woke split it. One run-queue push per connection.
        if seat.is_some() && suspend_current(Waiting::Yielded).cancelled() {
            break;
        }
    }

    // Deregistered before the tail, since what it was to wake this task for has
    // either happened or is no longer something this loop would act on.
    drop(woken_at_drain);
    // `rule:http-server/the-server-block-is-boot-class`'s drain begins here, and the tail below *is* the drain: this
    // loop has stopped accepting, so from this line the probe answers `503` and
    // a proxy can take the instance out of rotation while the connections
    // already accepted are still being answered. Marked before the park rather
    // than after it, since a drain that announced itself once it was over would
    // report the one state nobody can act on. The child spawned by the last
    // iteration has not run yet — it cannot, until this task parks — so the
    // request on it sees the drain, which is the answer a shutdown wants.
    draining.begin();

    // `rule:concurrency/nothing-is-still-running-when-a-call-returns`, and it is the whole reason this function has a tail: the
    // connections are this task's children, so a loop that simply returned
    // would take every connection still being served down with it. It parks
    // instead, and each connection's guard wakes it on the way out. The park is
    // not a lost wakeup: one core runs one task at a time, so no child can
    // finish between the read of the tally and the suspend below.
    while outstanding.get() > 0 {
        let resumed = suspend_current(Waiting::ParkedPast(PastWallTime::ServerTask));
        // Cancelled: the caller is being torn down and the children go with it,
        // which is that rule's own answer and not something to wait out. Not
        // suspended: there is no core to hand back, so there is no turn in
        // which a child could ever run and this would spin.
        if resumed.cancelled() || !resumed.suspended() {
            break;
        }
    }
    // The connections the tail waited for may have counted a handshake too.
    report_tls_on_plain_port(&on_core, listener, &mut report);
    report_shed(&on_core, &mut report);
    report_no_stack(&on_core, &mut report);
    Ok(())
}

/// Writes the warning about tasks this core had no stack for, when one is due.
///
/// Such a task never runs. A connection is closed with no response, and
/// `Served` wakes the accept loop then, so the next pass reports it. A
/// request's program is answered as a failed request. One thread-local read
/// and one atomic load on a pass with nothing counted.
fn report_no_stack(on_core: &OnCore, report: &mut impl FnMut(&str)) {
    let refused = nvs_host::take_refused_tasks();
    if refused > 0 {
        on_core.no_stack.count(refused);
    }
    if let Some(unwritten) = on_core.no_stack.due(Instant::now()) {
        report(&no_stack_line(unwritten.saturating_add(1)));
    }
}

/// The warning for `refused` tasks that got no stack.
fn no_stack_line(refused: u64) -> String {
    let times = if refused == 1 {
        "1 time".to_owned()
    } else {
        format!("{refused} times")
    };
    format!(
        "The server could not reserve memory for a new connection or request. This happened \
         {times} since the last warning. The server closed the connection, or the request failed. \
         Check how many connections the proxy in front of Novis keeps open. On Linux, a larger \
         `vm.max_map_count` allows more connections."
    )
}

/// Writes the warning about connections closed because the server's memory
/// was full, when one is due (`crate::shed::Shed::due`). One atomic load on a
/// pass with nothing counted.
fn report_shed(on_core: &OnCore, report: &mut impl FnMut(&str)) {
    if let Some((closed, bytes)) = on_core.shed.due(Instant::now(), REPORT_WINDOW) {
        report(&crate::shed::line(closed, bytes));
    }
}

/// Whether `read` starts the way every TLS handshake does: a handshake record
/// (`0x16`) of TLS 1.0 to 1.3 (`0x03`). No HTTP method starts with either byte.
fn starts_a_tls_handshake(read: &[u8]) -> bool {
    read.starts_with(&[0x16, 0x03])
}

/// Writes the warning about TLS handshakes on this plain listener through
/// `report`, when [`OncePerWindow::due`] says one is due.
///
/// One atomic load on a pass with nothing counted. The clock and the address
/// are read only when a handshake was counted.
fn report_tls_on_plain_port<L: Listening + ?Sized>(
    on_core: &OnCore,
    listener: &L,
    report: &mut impl FnMut(&str),
) {
    let counted = &on_core.tls_on_plain_port;
    if !counted.waiting() {
        return;
    }
    if let Some(unwritten) = counted.due(Instant::now()) {
        report(&tls_on_plain_port_line(
            listener.address().as_deref(),
            unwritten,
        ));
    }
}

/// The warning for a TLS handshake that reached a plain HTTP listener at
/// `address`. `unwritten` is how many more arrived since the last line and
/// were not logged.
fn tls_on_plain_port_line(address: Option<&str>, unwritten: u64) -> String {
    let listener = address.map_or_else(
        || "a plain HTTP listener".to_owned(),
        |address| format!("the plain HTTP listener {address}"),
    );
    let mut line = format!(
        "A client started a TLS handshake on {listener}. Novis does not accept TLS itself. \
         Set the proxy in front of Novis to connect to this listener with http://."
    );
    match unwritten {
        0 => {}
        1 => line.push_str(" 1 more connection like this was not logged since the last warning."),
        more => line.push_str(&format!(
            " {more} more connections like this were not logged since the last warning."
        )),
    }
    line
}

/// The value of [`OncePerWindow`]'s `written_at` before its first line.
const NEVER_WRITTEN: u64 = u64::MAX;

/// Events of one kind on this core, and the limit of one warning a minute
/// about them: TLS handshakes that reached a plain HTTP listener, or tasks
/// that got no stack.
///
/// A connection whose head `hyper` could not parse, and whose first bytes are
/// a TLS handshake, calls [`Self::seen`], and [`report_no_stack`] calls
/// [`Self::count`]. The accept loop calls [`Self::due`] on its next pass and
/// writes the line. A line is due when none was written in the last
/// [`REPORT_WINDOW`], and it gives the count of events that got no line of
/// their own. An event inside the window is only counted.
///
/// What it spends: two atomics and one `Instant` for each kind and listener on each core,
/// and one atomic load per pass of the accept loop. Nothing grows with
/// traffic.
#[derive(Debug)]
pub(crate) struct OncePerWindow {
    /// The instant `written_at` counts from.
    since: Instant,
    /// When the last line was written, in milliseconds after `since`, or
    /// [`NEVER_WRITTEN`].
    written_at: AtomicU64,
    /// The events counted since the last line was written.
    unwritten: AtomicU64,
}

impl OncePerWindow {
    /// Nothing counted and no line written yet. `since` is the instant every
    /// later `now` is measured from.
    pub(crate) fn new(since: Instant) -> Self {
        Self {
            since,
            written_at: AtomicU64::new(NEVER_WRITTEN),
            unwritten: AtomicU64::new(0),
        }
    }

    /// Counts one event.
    pub(crate) fn seen(&self) {
        self.count(1);
    }

    /// Counts `events` more.
    fn count(&self, events: u64) {
        self.unwritten.fetch_add(events, Ordering::Relaxed);
    }

    /// Whether an event is counted and has no line yet.
    pub(crate) fn waiting(&self) -> bool {
        self.unwritten.load(Ordering::Relaxed) > 0
    }

    /// `Some` when a line is due at `now`, with the number of counted
    /// events that line covers beyond its own. `None` when nothing is
    /// counted, or a line was written less than [`REPORT_WINDOW`] before `now`.
    pub(crate) fn due(&self, now: Instant) -> Option<u64> {
        if !self.waiting() {
            return None;
        }
        let at = u64::try_from(now.saturating_duration_since(self.since).as_millis())
            .unwrap_or(NEVER_WRITTEN - 1);
        let last = self.written_at.load(Ordering::Relaxed);
        let window = u64::try_from(REPORT_WINDOW.as_millis()).unwrap_or(u64::MAX);
        if last != NEVER_WRITTEN && at.saturating_sub(last) < window {
            return None;
        }
        self.written_at.store(at, Ordering::Relaxed);
        let counted = self.unwritten.swap(0, Ordering::Relaxed);
        Some(counted.saturating_sub(1))
    }
}

/// The first wait a descriptor-exhausted `accept` parks for.
///
/// Short enough that a shortage clearing in a millisecond costs a millisecond,
/// which is what keeps this off the price of an ordinary burst.
const FIRST_WAIT: Duration = Duration::from_millis(10);

/// The longest wait, and therefore the bound on how late an accept can be once
/// descriptors are back: one attempt a second is a cost the loop can carry
/// indefinitely, and a shortage that has lasted this long is not one the next
/// attempt is going to clear either.
const LONGEST_WAIT: Duration = Duration::from_secs(1);

/// How often an episode is reported. `rule:http-server/the-accept-loop-backs-off`'s own reason for a window
/// rather than a line per attempt: at [`LONGEST_WAIT`] the log alone would be a
/// line a second for as long as the condition lasts. [`OncePerWindow`]'s
/// warning uses the same window, for the same reason.
pub(crate) const REPORT_WINDOW: Duration = Duration::from_secs(60);

/// The two error numbers `rule:http-server/the-accept-loop-backs-off` names, because `io::ErrorKind` has no stable
/// variant for either: `EMFILE` and `ENFILE` on Unix, and on Windows
/// `WSAEMFILE` with the file-table exhaustion that reaches an `accept` through
/// the same door.
#[cfg(unix)]
const EXHAUSTED: &[i32] = &[24, 23];
#[cfg(windows)]
const EXHAUSTED: &[i32] = &[10024, 4];
#[cfg(not(any(unix, windows)))]
const EXHAUSTED: &[i32] = &[];

/// The other failures of an `accept` that say nothing about the listener:
/// the system is out of memory for a socket, or the network of the new
/// connection failed. `accept(2)` of Linux names the second group and tells a
/// server to try again. In order there: `ENOMEM`, `ENONET`, `EPROTO`,
/// `ENOPROTOOPT`, `ENETDOWN`, `ENETUNREACH`, `ENOBUFS`, `EHOSTDOWN` and
/// `EHOSTUNREACH`. `EOPNOTSUPP` is left out, because a socket that is no
/// listener gives it too.
#[cfg(target_os = "linux")]
const PASSING: &[i32] = &[12, 64, 71, 92, 100, 101, 105, 112, 113];
/// `ENOMEM` and `ENOBUFS`.
#[cfg(all(unix, not(target_os = "linux")))]
const PASSING: &[i32] = &[12, 55];
/// `WSAENETDOWN` and `WSAENOBUFS`.
#[cfg(windows)]
const PASSING: &[i32] = &[10050, 10055];
#[cfg(not(any(unix, windows)))]
const PASSING: &[i32] = &[];

/// Whether `err` is one of [`PASSING`].
fn passes_on_its_own(err: &io::Error) -> bool {
    err.raw_os_error()
        .is_some_and(|code| PASSING.contains(&code))
}

/// Whether `err` is the process running out of descriptors rather than anything
/// about this socket.
fn out_of_descriptors(err: &io::Error) -> bool {
    err.raw_os_error()
        .is_some_and(|code| EXHAUSTED.contains(&code))
}

/// `rule:http-server/the-accept-loop-backs-off`'s bounded backoff, and the once-per-window note that comes with
/// it.
///
/// An `accept` that failed with `EMFILE`/`ENFILE` returns immediately and will
/// fail the same way the instant it is retried, so a loop that retries at once
/// is a core pinned at full utilisation for as long as the shortage lasts and a
/// disk filled at the speed of the loop. The wait below bounds the first, the
/// window bounds the second, and neither costs an accepting listener anything:
/// [`Self::accepted`] puts the whole thing back to its default.
///
/// The wait doubles from [`FIRST_WAIT`] to [`LONGEST_WAIT`] rather than parking
/// for a fixed span, because the two shortages this covers want opposite
/// answers — a burst of connections that clears in a millisecond, and a leak
/// that will still be there in a minute — and doubling is what asks the first
/// question first.
#[derive(Debug, Default)]
pub(crate) struct AcceptBackoff {
    /// What the previous exhausted `accept` parked for, and `None` whenever the
    /// listener is accepting: the state that makes an episode an episode.
    waited: Option<Duration>,
    /// When this episode was last reported. `None` reports at once, which is
    /// what makes the first exhaustion after a recovery a line rather than
    /// silence inside a window opened by an episode already over.
    reported: Option<Instant>,
}

impl AcceptBackoff {
    /// The listener accepted: the episode is over and the next one reports.
    pub(crate) fn accepted(&mut self) {
        *self = Self::default();
    }

    /// How long to park after `err`, and the line to log when this is the first
    /// exhaustion in a window.
    ///
    /// `None` is every failure that neither [`EXHAUSTED`] nor [`PASSING`]
    /// names, which the caller ends the loop on, unchanged.
    pub(crate) fn after(
        &mut self,
        err: &io::Error,
        now: Instant,
    ) -> Option<(Duration, Option<String>)> {
        let cause = if out_of_descriptors(err) {
            "is out of file descriptors"
        } else if passes_on_its_own(err) {
            "could not take a connection"
        } else {
            return None;
        };
        let wait = match self.waited {
            None => FIRST_WAIT,
            Some(previous) => (previous * 2).min(LONGEST_WAIT),
        };
        self.waited = Some(wait);
        let due = self
            .reported
            .is_none_or(|at| now.duration_since(at) >= REPORT_WINDOW);
        if !due {
            return Some((wait, None));
        }
        self.reported = Some(now);
        Some((
            wait,
            Some(format!(
                "the accept loop {cause} and is backing off \
                 up to {LONGEST_WAIT:?} an attempt, reporting once per \
                 {REPORT_WINDOW:?}: {err}"
            )),
        ))
    }
}

/// One connection's place in the accept loop's tally, given back however that
/// connection's task ended.
///
/// A guard rather than a decrement at the end of the body: `rule:concurrency/cancellation-runs-no-user-code`'s
/// cancellation tears a coroutine down where it parked, so the end of the body
/// is exactly the line a cancelled connection never reaches. The wake is here
/// too, because a shutdown that is parked on the tally has to hear about the
/// same event however it happened.
struct Served {
    /// The loop's count of connections handed over and not yet finished.
    outstanding: Rc<Cell<usize>>,
    /// The accepting task, which may be parked on that count reaching zero.
    parent: Rc<Wake>,
    /// The core's place in the fair share, which this connection counts in
    /// until it ends. Its end wakes every accept loop of the core parked over
    /// the share, whichever listener it came from.
    seat: Option<Rc<crate::share::Seat>>,
}

impl Drop for Served {
    fn drop(&mut self) {
        self.outstanding.set(self.outstanding.get() - 1);
        if let Some(seat) = &self.seat {
            seat.leave();
        }
        // Waking a task that is not parked does nothing, which is the ordinary
        // case: the loop is usually still in `accept`.
        self.parent.wake();
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::admit::Ceiling;
    use crate::mount::OnDisk;
    use nvs_config::Capacity;
    use nvs_host::{Output, Program};
    use nvs_runtime::Value;
    use std::io::Write as _;
    use std::net::TcpStream;
    use std::time::Duration;

    /// The cause `reply` carries to the debug spool's `request` line.
    fn cause(reply: Reply) -> Option<Refused> {
        match reply {
            Reply::Done(response) => refused_for(&response),
            _ => panic!("a refusal is an answer the door wrote"),
        }
    }

    #[test]
    fn refusal_cause_csrf() {
        assert_eq!(cause(Reply::forbidden()), Some(Refused::Csrf));
    }

    #[test]
    fn refusal_cause_origin() {
        assert_eq!(
            refused_for(&preflighted(StatusCode::FORBIDDEN)),
            Some(Refused::Origin)
        );
        assert_eq!(refused_for(&preflighted(StatusCode::NO_CONTENT)), None);
    }

    #[test]
    fn refusal_cause_body_limit() {
        assert_eq!(cause(Reply::too_large()), Some(Refused::BodyLimit));
    }

    #[test]
    fn refusal_cause_not_found() {
        assert_eq!(cause(Reply::not_found()), Some(Refused::NotFound));
    }

    #[test]
    fn refusal_cause_host() {
        assert_eq!(cause(Reply::bad_host()), Some(Refused::Host));
        assert_eq!(
            cause(Reply::misdirected("shop.test".into())),
            Some(Refused::Host)
        );
    }

    #[test]
    fn refusal_cause_capacity() {
        assert_eq!(
            refused_for(&crate::admit::over_capacity()),
            Some(Refused::Capacity)
        );
    }

    #[test]
    fn refusal_cause_method() {
        assert_eq!(cause(Reply::not_implemented()), Some(Refused::Method));
    }

    #[test]
    fn refusal_cause_malformed() {
        assert_eq!(refused_for(&malformed_head()), Some(Refused::Malformed));
        assert_eq!(cause(Reply::status(StatusCode::NOT_FOUND)), None);
    }

    /// How long a test waits on a core before it gives up: the read deadline
    /// every client here sets, and the bound [`run_the_core`] drives under.
    ///
    /// Comfortably above every wait these tests configure and comfortably below
    /// any default, so a phase machine that never armed the wait under test
    /// fails the assertion instead of hanging the suite: the client's own close
    /// is what lets the accept loop finish and the test report.
    const CLIENT_PATIENCE: Duration = Duration::from_secs(10);

    /// The bound a test puts on an event it waits for, such as a drain closing
    /// a connection. It is only a hang guard, as large as the hostile timeout:
    /// the event on its own is what the test checks, and a slow machine still
    /// meets it.
    const HANG_GUARD: Duration = Duration::from_secs(10);

    /// Drives `sched` to the end of its work, the way `nvs serve` drives a
    /// worker rather than the way a one-shot program does.
    ///
    /// [`nvs_host::run_until_idle`] returns as soon as one blocking poll wakes
    /// nothing, and `rule:concurrency/the-reactor-reports-readiness` is why:
    /// the readiness it collected belongs to no parked task, and continuing
    /// would spin on a report nobody owns. Readiness for a task that has
    /// already ended is the ordinary way that happens, and **whether the
    /// platform reports it at all is the platform's**: a closed descriptor
    /// leaves an `epoll` set silently, where a completion already in flight for
    /// one is still delivered. So a single call ends a run that is still
    /// accepting — the accept loop is a parked task — at whichever stale wake
    /// came first, on some targets and not others.
    ///
    /// The loop is `nvs-cli`'s worker loop, which takes a report with anything
    /// still parked as a turn to take rather than an end. The deadline is what
    /// a test adds on top of it, so a core that really is stuck fails here
    /// instead of hanging the suite.
    fn run_the_core(sched: &mut nvs_host::Scheduler) -> nvs_host::RunReport {
        let give_up_at = Instant::now() + CLIENT_PATIENCE;
        let mut total = nvs_host::RunReport::default();
        loop {
            let turn = nvs_host::run_until_idle(sched).expect("the loop failed");
            total.resumes += turn.resumes;
            total.finished += turn.finished;
            total.cancelled += turn.cancelled;
            total.parked = turn.parked;
            if turn.parked == 0 {
                return total;
            }
            assert!(
                Instant::now() < give_up_at,
                "the core never went idle: {} task(s) are still parked, so whatever the run was \
                 waiting on never arrived",
                turn.parked
            );
        }
    }

    /// One finished request, as [`answer`] takes it.
    fn completed(output: &str, content_type: Option<&str>) -> Completion {
        Completion {
            ok: true,
            value: nvs_runtime::OwnedValue::null(),
            output: output.as_bytes().to_vec().into(),
            content_type: content_type.map(Into::into),
            file_body: None,
            style_nonce: None,
            http: None,
            status: None,
            headers: Vec::new(),
            error: None,
            wall: None,
            trace: Vec::new(),
            coverage: None,
            trace_sink: None,
            store: None,
            recorded: None,
        }
    }

    /// `rule:security/response-body-is-one-typed-member`: the body member a request used is what decides the
    /// `Content-Type`, and an `echo` that used none means HTML.
    ///
    /// This is the only place in the tree where a declaration is observable —
    /// a `.nvst` case runs a program and can assert the body bytes, never the
    /// header — so `Core\Response`'s conformance cases pin the body and this
    /// pins the half they cannot reach.
    #[test]
    fn a_declared_media_type_is_the_responses_content_type() {
        let declared = answer(completed("{}", Some("application/json")));
        assert_eq!(
            declared.headers().get(header::CONTENT_TYPE).unwrap(),
            "application/json",
            "a body member's declaration did not reach the response"
        );
        let echoed = answer(completed("<p>hi</p>", None));
        assert_eq!(
            echoed.headers().get(header::CONTENT_TYPE).unwrap(),
            ECHOED,
            "a request that only echoed did not get the HTML default"
        );
    }

    /// The files a case sends, with one `mtime` for all of them — a fake source
    /// rather than a directory, because what these two cases assert is the route
    /// from a completion into [`crate::statics`] and never the disk under it.
    struct Files(&'static [(&'static str, &'static [u8])]);

    /// The pair the file cases send: two extensions, so the media type asserted
    /// below is read off the name rather than off a constant.
    const FILES: Files = Files(&[("page.html", b"<p>hi</p>"), ("notes.txt", b"plain")]);

    impl Files {
        fn at(&self, path: &Path) -> Option<&'static [u8]> {
            self.0
                .iter()
                .find(|(name, _)| Path::new(name) == path)
                .map(|(_, bytes)| *bytes)
        }
    }

    impl statics::Source for Files {
        fn open(&self, path: &Path) -> Result<statics::Opened, statics::Unopened> {
            let bytes = self.at(path).ok_or(statics::Unopened::Missing)?;
            Ok(statics::Opened {
                stat: statics::Stat {
                    len: u64::try_from(bytes.len()).expect("a case's file fits in a u64"),
                    mtime_nanos: 7,
                },
                contents: statics::Contents::Bytes(Bytes::from_static(bytes)),
            })
        }
    }

    /// One finished request that named `file` with `Core\Response::sendFile`,
    /// answered against the request headers `asked` and whatever status the
    /// program declared.
    fn named(file: &str, asked: &[(&str, &str)], status: Option<u16>) -> Response<Answer> {
        let mut headers = HeaderMap::new();
        for (name, value) in asked {
            headers.insert(
                HeaderName::from_bytes(name.as_bytes()).expect("a header name"),
                HeaderValue::from_str(value).expect("a header value"),
            );
        }
        let mut done = completed("", None);
        done.status = status;
        // What the door keeps before the handler runs, as `serve_connection`
        // does, so a header the copy leaves out is a header this case loses.
        sent(done, Path::new(file), &statics::asked(&headers), &FILES)
    }

    /// A program's file body reads `If-Range` as a static mount does: the
    /// current tag gets the range, and an old one gets the whole file.
    #[test]
    fn a_declared_file_body_honours_if_range() {
        let tag = named("page.html", &[], None)
            .headers()
            .get(header::ETAG)
            .expect("the policy states a validator")
            .to_str()
            .expect("a validator is ASCII")
            .to_owned();

        let part = named(
            "page.html",
            &[("range", "bytes=3-5"), ("if-range", &tag)],
            None,
        );
        assert_eq!(part.status(), StatusCode::PARTIAL_CONTENT);
        assert_eq!(part.body().bytes().to_vec(), b"hi<".to_vec());

        let old = named(
            "page.html",
            &[("range", "bytes=3-5"), ("if-range", "\"9-6\"")],
            None,
        );
        assert_eq!(old.status(), StatusCode::OK, "an old tag was given a range");
        assert_eq!(old.body().bytes().to_vec(), b"<p>hi</p>".to_vec());
        assert!(old.headers().get(header::CONTENT_RANGE).is_none());
    }

    /// `rule:security/response-body-is-one-typed-member`'s file row, answered by
    /// the one static policy: a program hands over a **name**, so what the bytes
    /// are called is [`crate::statics`]'s media-type table and not this loop's.
    ///
    /// Two extensions rather than one, and neither is [`ECHOED`]: a path that
    /// declared a constant which happened to match would pass against a single
    /// file and fails against a pair. The `404` and the `500` beside them are
    /// the two ways there are no bytes to send — the file went between the
    /// member's answer and this one, and the handler threw after naming it —
    /// which is what makes the sent half a bound named on both sides.
    #[test]
    fn a_declared_file_body_is_streamed_under_the_static_policys_media_type() {
        let page = named("page.html", &[], None);
        assert_eq!(page.status(), StatusCode::OK);
        assert_eq!(
            page.headers().get(header::CONTENT_TYPE).unwrap(),
            "text/html; charset=utf-8",
            "a declared file body did not take the static policy's media type"
        );
        assert_eq!(
            page.body().bytes().to_vec(),
            b"<p>hi</p>".to_vec(),
            "the file's own bytes are the body"
        );
        let notes = named("notes.txt", &[], None);
        assert_eq!(
            notes.headers().get(header::CONTENT_TYPE).unwrap(),
            "text/plain; charset=utf-8",
            "the media type is read off the name, not declared once for every file"
        );
        assert_eq!(notes.body().bytes().to_vec(), b"plain".to_vec());

        let gone = named("vanished.html", &[], None);
        assert_eq!(
            gone.status(),
            StatusCode::NOT_FOUND,
            "a file that went between the member's answer and this one is the policy's 404"
        );

        let mut threw = completed("", None);
        threw.ok = false;
        let page = Path::new("page.html");
        threw.file_body = Some(Box::new(nvs_runtime::host::FileBody::new(page, page)));
        let refused = finished(threw, &HeaderMap::new());
        assert_eq!(
            refused.status(),
            StatusCode::INTERNAL_SERVER_ERROR,
            "a request that named a file and then failed still answers 500"
        );
        assert!(
            refused.body().bytes().is_empty(),
            "nothing was opened for a response that is not going to be given"
        );
    }

    /// The rest of the policy reaches a program's file too — the conditional and
    /// the range — which is the whole reason `sendFile` hands over a name
    /// instead of bytes.
    ///
    /// The validator is taken from the first answer rather than computed here:
    /// what is asserted is that the two answers are about one representation,
    /// which a case rebuilding the `ETag` itself would assert of its own
    /// arithmetic. The declared status rides along on both halves, because the
    /// direction that matters is the one where it does **not** win: a `201`
    /// overwriting a `304` would answer a validated cache with a body it did not
    /// ask for, while the same `201` over the policy's `200` is `Core\Response`'s
    /// `setStatus` doing exactly what it says.
    #[test]
    fn a_declared_file_body_answers_a_range_and_a_conditional_request() {
        let whole = named("page.html", &[], None);
        let tag = whole
            .headers()
            .get(header::ETAG)
            .expect("the policy states a validator")
            .to_str()
            .expect("a validator is ASCII")
            .to_owned();

        let fresh = named("page.html", &[("if-none-match", &tag)], Some(201));
        assert_eq!(
            fresh.status(),
            StatusCode::NOT_MODIFIED,
            "a program's file body did not answer its own validator"
        );
        assert!(fresh.body().bytes().is_empty(), "a 304 carries no body");

        let part = named("page.html", &[("range", "bytes=3-5")], None);
        assert_eq!(part.status(), StatusCode::PARTIAL_CONTENT);
        assert_eq!(
            part.headers().get(header::CONTENT_RANGE).unwrap(),
            "bytes 3-5/9",
            "the range is stated against the whole file's length"
        );
        assert_eq!(
            part.body().bytes().to_vec(),
            b"hi<".to_vec(),
            "only the asked-for bytes were read"
        );

        let declared = named("page.html", &[], Some(201));
        assert_eq!(
            declared.status(),
            StatusCode::CREATED,
            "setStatus has no effect on a file body the policy answered 200 for"
        );
    }

    /// A declaration a header cannot carry becomes the inert type rather than
    /// the HTML one — [`UNSPELLABLE`]'s own reasoning, asserted because the
    /// fail-open direction is the one that would look identical in every other
    /// test in this file.
    ///
    /// `Core\Response::sendBytes` refuses such a string at the member, so nothing
    /// a program can write reaches here today; this is the layer below that,
    /// and it is asserted so that it stays a layer rather than becoming a
    /// comment about one.
    #[test]
    fn a_media_type_no_header_can_carry_is_inert_and_not_html() {
        let smuggled = answer(completed("body", Some("text/html\r\nX-Injected: yes")));
        assert_eq!(
            smuggled.headers().get(header::CONTENT_TYPE).unwrap(),
            UNSPELLABLE,
            "an unspellable declaration did not fail closed"
        );
        assert_eq!(
            smuggled.headers().get("x-injected"),
            None,
            "a header value carried a second header into the response"
        );
    }

    /// `Core\Response`'s status crosses the way the media type does, and a request
    /// that declared none is `200` — pinned here for [`answer`]'s own reason:
    /// a `.nvst` case can assert a body and never a status line.
    ///
    /// The third assertion is the one with a direction to get wrong. A request
    /// that failed answers `500` whatever it declared, because a declaration
    /// describes the answer the program meant to give and a failed one did not
    /// give it; the opposite would let a handler that threw halfway through
    /// still tell the peer it had succeeded.
    #[test]
    fn a_declared_status_is_the_responses_status_and_a_failure_outranks_it() {
        let mut declared = completed("gone", None);
        declared.status = Some(410);
        assert_eq!(
            answer(declared).status(),
            StatusCode::GONE,
            "a `setStatus` did not reach the response"
        );
        assert_eq!(
            answer(completed("hi", None)).status(),
            StatusCode::OK,
            "a request that declared no status did not answer `200`"
        );
        let mut threw = completed("half a body", None);
        threw.status = Some(201);
        threw.ok = false;
        assert_eq!(
            answer(threw).status(),
            StatusCode::INTERNAL_SERVER_ERROR,
            "a failed request answered with the status it had declared"
        );
    }

    /// `Core\Response::setHeader` reaches the response, and a request that failed
    /// carries none of what it set — pinned here for the reason the three tests
    /// above are: a `.nvst` case can assert a body and never a header line.
    ///
    /// What is *not* asserted here is the override itself, because there is
    /// nothing to override yet: the one header this server writes for itself is
    /// `Content-Type`, which the member refuses outright since a body member
    /// owns it. The ordering in [`answer`] is what `rule:http-server/secure-headers-with-nothing-written`'s policy set
    /// will be overridden by when it lands, and `insert` rather than `append`
    /// is what makes that a replacement.
    #[test]
    fn a_declared_header_reaches_the_response_and_a_failure_drops_it() {
        let mut declared = completed("{}", Some("application/json"));
        declared.headers = vec![
            nvs_runtime::DeclaredHeader::set("X-Request-Id", "9f2"),
            nvs_runtime::DeclaredHeader::set("Cache-Control", "no-store"),
        ];
        let answered = answer(declared);
        assert_eq!(
            answered.headers().get("x-request-id").unwrap(),
            "9f2",
            "a `setHeader` did not reach the response"
        );
        assert_eq!(
            answered.headers().get(header::CACHE_CONTROL).unwrap(),
            "no-store",
            "the second of two declared headers did not reach the response"
        );
        assert_eq!(
            answered.headers().get(header::CONTENT_TYPE).unwrap(),
            "application/json",
            "a declared header displaced the body member's media type"
        );
        let mut threw = completed("half a body", None);
        threw.headers = vec![nvs_runtime::DeclaredHeader::set("X-Request-Id", "9f2")];
        threw.ok = false;
        assert_eq!(
            answer(threw).headers().get("x-request-id"),
            None,
            "a failed request answered with a header it had declared"
        );
    }

    /// A name declared twice survives this layer, which is the half of the
    /// `Set-Cookie` path that lives here: `insert` and `append` differ *only*
    /// for a repeated name, so nothing above can tell whether this crate kept
    /// the pair, and a dropped cookie reads as a session that lost a value
    /// rather than as a header that went missing.
    ///
    /// The replacing row beside them is the invariant `Ctx::declare_header`
    /// maintains, asserted from the far side: an override still overrides while
    /// two appending rows both survive.
    #[test]
    fn an_appending_row_joins_a_name_the_response_already_carries() {
        let mut declared = completed("ok", Some("text/plain"));
        declared.headers = vec![
            nvs_runtime::DeclaredHeader::add("Set-Cookie", "sid=1; HttpOnly"),
            nvs_runtime::DeclaredHeader::add("Set-Cookie", "theme=dark"),
            nvs_runtime::DeclaredHeader::set("Cache-Control", "no-store"),
        ];
        let answered = answer(declared);
        let cookies: Vec<&str> = answered
            .headers()
            .get_all("set-cookie")
            .iter()
            .map(|value| value.to_str().expect("a value this test wrote is ASCII"))
            .collect();
        assert_eq!(
            cookies,
            vec!["sid=1; HttpOnly", "theme=dark"],
            "two declarations of one name did not both reach the peer, in order"
        );
        assert_eq!(
            answered.headers().get(header::CACHE_CONTROL).unwrap(),
            "no-store",
            "a replacing row beside two appending ones did not reach the response"
        );
    }

    /// A declared framing header never reaches `hyper`. A `Content-Length`
    /// that disagrees with the body is how a response desynchronises the
    /// connection it is written on, so each of the four is dropped and the
    /// body's own framing stands. The declaration beside them still arrives.
    #[test]
    fn a_declared_framing_header_is_dropped_and_the_body_frames_itself() {
        let mut declared = completed("ok", Some("text/plain"));
        declared.headers = vec![
            nvs_runtime::DeclaredHeader::set("Content-Length", "0"),
            nvs_runtime::DeclaredHeader::set("transfer-encoding", "chunked"),
            nvs_runtime::DeclaredHeader::add("Connection", "upgrade"),
            nvs_runtime::DeclaredHeader::set("Upgrade", "websocket"),
            nvs_runtime::DeclaredHeader::set("X-Request-Id", "9f2"),
        ];
        let answered = answer(declared);
        for name in FRAMING {
            assert_eq!(
                answered.headers().get(&name),
                None,
                "a declared `{name}` reached the response"
            );
        }
        assert_eq!(answered.headers().get("x-request-id").unwrap(), "9f2");
    }

    /// The header injection suite — `rule:http-server/secure-headers-with-nothing-written`, one row per published
    /// technique rather than one case per spelling.
    ///
    /// **This is the lower of two layers, and the only one a `-p nvs-server`
    /// fixture can reach.** `Core\Response::setHeader` refuses a name that is
    /// not a token and a value a header line cannot carry *at the member*,
    /// which is `nvs-stdlib`'s half and is pinned by
    /// `tests/conformance/core/a-response-set-header-names-both-sides-of-a-header-line.nvst`;
    /// so every row below is a pair no program can write today, and what is
    /// asserted here is what [`answer`] does if one arrives anyway — the
    /// `continue` that drops it rather than repairing it into something
    /// spellable or answering with it.
    ///
    /// **Every row's expected answer is the response the same request would
    /// have got having declared nothing at all**, asserted by counting the head
    /// rather than by searching it for the injected name: a door that rewrote a
    /// `\r\n` to a space, or that kept the name and dropped only the value,
    /// passes a search for `X-Injected` and fails here.
    #[test]
    fn the_header_injection_suite_passes() {
        // Each row is `(the technique, the name, the value)`, and every one of
        // them is trying to reach the peer with the same marker, so a row that
        // got through is legible from its own line.
        let suite = [
            (
                "CRLF and a second header",
                "X-Request-Id",
                "9f2\r\nX-Injected: yes",
            ),
            (
                "a bare LF, which a lenient parser accepts alone",
                "X-Request-Id",
                "9f2\nX-Injected: yes",
            ),
            ("a bare CR", "X-Request-Id", "9f2\rX-Injected: yes"),
            (
                "CRLF twice, ending the head and starting a body",
                "X-Request-Id",
                "9f2\r\n\r\nX-Injected: yes",
            ),
            (
                "a leading CRLF, folding onto the line above",
                "X-Request-Id",
                "\r\n X-Injected: yes",
            ),
            ("a NUL in the value", "X-Request-Id", "9f2\0X-Injected"),
            ("a lone control character", "X-Request-Id", "\u{b}"),
            ("a DEL", "X-Request-Id", "9f2\u{7f}"),
            (
                "a colon in the name",
                "X-Request-Id: 9f2\r\nX-Injected",
                "yes",
            ),
            ("a space in the name", "X Request Id", "9f2"),
            ("CRLF in the name", "X-Request-Id\r\nX-Injected", "yes"),
            ("a NUL in the name", "X-Request\0Id", "9f2"),
            ("a name that is only a fold", "\n X-Injected", "yes"),
            ("an empty name", "", "9f2"),
        ];
        for (technique, name, value) in suite {
            let mut declared = completed("ok", Some("text/plain"));
            declared.headers = vec![nvs_runtime::DeclaredHeader::set(name, value)];
            let answered = answer(declared);
            assert_eq!(
                answered.headers().len(),
                1,
                "{technique}, spelled {name:?}: {value:?}, reached the peer"
            );
            assert_eq!(
                answered.headers().get(header::CONTENT_TYPE).unwrap(),
                "text/plain",
                "{technique} displaced the body member's media type"
            );
        }

        // The one byte the two layers disagree about, named here rather than
        // left to read as an omission from the table: `Core\Response::setHeader`
        // refuses a value outside printable ASCII *at the member*, while a
        // header line may carry obs-text, so the door admits it. That is not a
        // gap — no byte above 127 ends a header line, which is the only thing
        // this layer is defending — and the layer that refuses it is the one
        // whose rule it is.
        let mut obs_text = completed("ok", Some("text/plain"));
        obs_text.headers = vec![nvs_runtime::DeclaredHeader::set(
            "X-Request-Id",
            "9f2\u{e9}",
        )];
        assert_eq!(
            answer(obs_text).headers().len(),
            2,
            "the door drops what a header line cannot carry, which obs-text is not"
        );

        // The suite is only worth its length if a pair the member *would* have
        // admitted still reaches the peer, and if `rule:http-server/secure-headers-with-nothing-written`'s set is intact
        // beside it: a door that dropped every declaration would pass all
        // fourteen rows above and nothing here.
        let mut declared = completed("ok", Some("text/plain"));
        declared.headers = vec![
            nvs_runtime::DeclaredHeader::set("X-Request-Id", "9f2"),
            // The override `rule:http-server/policy-headers-are-runtime-class-and-setheader-wins`
            // allows, beside an attempt to smuggle a
            // second policy header in on the back of one this server writes.
            // `Secure::fill` writes a name the answer does not already carry,
            // so an accepted injection here would be a policy header the
            // program chose rather than one it overrode.
            nvs_runtime::DeclaredHeader::set("Referrer-Policy", "no-referrer"),
            nvs_runtime::DeclaredHeader::set(
                "X-Content-Type-Options",
                "nosniff\r\nX-Frame-Options: ALLOWALL",
            ),
        ];
        let mut answered = answer(declared);
        Secure::default().fill(answered.headers_mut(), Scheme::Http);
        let headers = answered.headers();
        assert_eq!(
            headers.get("x-request-id").unwrap(),
            "9f2",
            "a header the member admits did not survive the suite's own layer"
        );
        assert_eq!(
            headers.get(header::REFERRER_POLICY).unwrap(),
            "no-referrer",
            "the secure header set overwrote the program's override of one of its members"
        );
        assert_eq!(
            headers.get("x-content-type-options").unwrap(),
            "nosniff",
            "the dropped pair left its name absent, so the policy value is what is on the wire"
        );
        assert_eq!(
            headers.get("x-frame-options"),
            None,
            "an injected pair split the policy header it was declared under"
        );
        assert_eq!(
            headers.get(header::CONTENT_SECURITY_POLICY).unwrap(),
            "frame-ancestors 'none'",
            "one overridden header took the rest of the secure header set with it"
        );
        // The governing rule, over the whole head at once rather than over the
        // name a row happened to choose: nothing a program declared can put a
        // byte on the wire that ends a header line.
        for (name, value) in headers {
            assert!(
                !value
                    .as_bytes()
                    .iter()
                    .any(|&byte| matches!(byte, b'\r' | b'\n' | 0)),
                "a value on the wire carries a byte that ends a header line: {name}"
            );
        }
    }

    /// The isolate the first two tests answer with: a program that echoes the
    /// path back, so that a response asserted below is the answer to the
    /// request that asked for it and not merely a well-formed response.
    ///
    /// A Rust closure is the program a test at this level can build — turning a path
    /// into runnable code is `nvs_runtime::script`'s seam and there is no
    /// compiler in this crate — and it writes through `Ctx::write_output`,
    /// which is the buffer a compiled `echo` reaches under `rule:tooling/echo-always-has-a-sink`'s
    /// table.
    fn echo_the_path() -> Rc<impl Fn(Request<Incoming>, Origin, &Record) -> Reply> {
        Rc::new(|request: Request<Incoming>, _origin: Origin, _: &Record| {
            let path = request.uri().path().to_owned();
            let program: Program = Box::new(move |child: &mut Ctx, _args| {
                child
                    .write_output(format!("hello {path}").as_bytes())
                    .expect("a buffer");
                Value::null()
            });
            Reply::run(Isolate::new(program, Value::null(), Output::Capture))
        })
    }

    /// The isolate the carrier case answers with: a handler that reads the
    /// arrived request into `nvs_runtime::Inbound` and a program that reads it
    /// back off its **own** context, which is the whole of the seam
    /// [`Isolate::answering`] opens.
    ///
    /// It says the request line and every `X-Trace` line, in arrival order, so
    /// that the assertion is about what the peer sent rather than about a
    /// response merely being well-formed. The path is the target's own here:
    /// stripping a mount prefix is `crate::mount`'s step 2 and this crate's
    /// tests have no table.
    fn echo_the_carrier() -> Rc<impl Fn(Request<Incoming>, Origin, &Record) -> Reply> {
        Rc::new(|request: Request<Incoming>, _origin: Origin, _: &Record| {
            let mut inbound = nvs_runtime::Inbound::new(
                request.method().as_str(),
                request.uri().path(),
                request.uri().query().unwrap_or(""),
            );
            for (name, value) in request.headers() {
                inbound.push_header(name.as_str(), value.as_bytes());
            }
            let program: Program = Box::new(move |child: &mut Ctx, _args| {
                let said = {
                    let inbound = child
                        .inbound()
                        .expect("the isolate ran with no request in front of it");
                    let mut said = format!(
                        "{} {} {}",
                        inbound.method(),
                        inbound.path(),
                        inbound.query()
                    );
                    for (name, value) in inbound.headers() {
                        if name == "x-trace" {
                            said.push(' ');
                            said.push_str(&String::from_utf8_lossy(value));
                        }
                    }
                    said
                };
                child.write_output(said.as_bytes()).expect("a buffer");
                Value::null()
            });
            Reply::run(Isolate::new(program, Value::null(), Output::Capture).answering(inbound))
        })
    }

    /// A request reaches the program answering it, end to end: off the socket,
    /// through the handler, into the isolate's own context, and back out as the
    /// body — the request line and headers as `Core\Request` will read
    /// them.
    ///
    /// The two `X-Trace` lines are the load-bearing half. `Ctx::push_header`
    /// keeps one entry per *field line* rather than per name, and a carrier that
    /// folded them into a map would answer `8` alone — which reads as a working
    /// server right up to the request whose `X-Forwarded-For` chain matters.
    #[test]
    fn a_served_request_reaches_its_isolate_as_the_inbound_carrier() {
        let mut listener = NvsListener::bind("127.0.0.1:0".parse().expect("a literal address"))
            .expect("the OS refused a port");
        let addr = listener
            .local_addr()
            .expect("a bound listener had no address");

        let client = std::thread::spawn(move || {
            let mut socket = TcpStream::connect(addr).expect("the loopback refused a connection");
            socket
                .write_all(
                    b"GET /greet?who=world HTTP/1.1\r\nHost: localhost\r\nX-Trace: 7\r\n\
                      X-Trace: 8\r\nConnection: close\r\n\r\n",
                )
                .expect("the write failed");
            let mut answer = String::new();
            socket
                .read_to_string(&mut answer)
                .expect("the response could not be read");
            answer
        });

        let mut sched = nvs_host::Scheduler::new();
        let _installed =
            nvs_host::reactor::install(nvs_host::Reactor::new().expect("the OS refused a poll"));
        sched.spawn(Ctx::new(OutputSink::Sink), TaskRoot::Request, move |_ctx| {
            serve_on_this_core(
                &mut listener,
                &echo_the_carrier(),
                Waits::default(),
                &wide_open(),
                &Draining::detached(),
                |_note| {},
                || ControlFlow::Break(()),
            )
            .expect("the accept loop failed");
        });
        nvs_host::run_until_idle(&mut sched).expect("the loop failed");

        let answer = client.join().expect("the client thread panicked");
        assert!(
            answer.ends_with("GET /greet who=world 7 8"),
            "the request did not reach the program as the peer sent it: {answer}"
        );
    }

    /// A file of four gigabytes is answered at once, from a range near its end
    /// and whole, and the server never holds it: a body read whole would need
    /// four gigabytes before the head went out. The file is sparse, so the
    /// disk does not hold it either.
    ///
    /// The client reads the ranged answer, then the whole answer's head and its
    /// first chunk, and closes. The server finds the peer gone at its next
    /// write, and the connection ends there.
    #[test]
    fn a_sparse_file_of_four_gigabytes_is_sent_without_holding_it() {
        const SIZE: u64 = 4 << 30;
        let dir = nvs_repo::scratch("serve-sparse");
        let path = dir.path().join("big.bin");
        drop(std::fs::File::create(&path).expect("the scratch file was not made"));
        // NTFS keeps a file sparse only when it is flagged as one.
        #[cfg(windows)]
        assert!(
            nvs_repo::spawn("fsutil", &[])
                .args(["sparse", "setflag"])
                .arg(&path)
                .status()
                .is_ok_and(|status| status.success()),
            "the scratch file was not flagged sparse"
        );
        std::fs::OpenOptions::new()
            .write(true)
            .open(&path)
            .and_then(|file| file.set_len(SIZE))
            .expect("the scratch file was not grown");

        let mut listener = NvsListener::bind("127.0.0.1:0".parse().expect("a literal address"))
            .expect("the OS refused a port");
        let addr = listener
            .local_addr()
            .expect("a bound listener had no address");
        let client = std::thread::spawn(move || {
            let mut socket = TcpStream::connect(addr).expect("the loopback refused a connection");
            socket
                .write_all(
                    format!(
                        "GET /big.bin HTTP/1.1\r\nHost: localhost\r\nRange: bytes={}-\r\n\r\n\
                         GET /big.bin HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
                        SIZE - 6
                    )
                    .as_bytes(),
                )
                .expect("the write failed");
            // The file is zeros, so a head's blank line is the only `\r\n\r\n`.
            let mut seen = Vec::new();
            let mut buffer = [0_u8; 16 * 1024];
            loop {
                let read = socket
                    .read(&mut buffer)
                    .expect("the response could not be read");
                if read == 0 {
                    break;
                }
                seen.extend_from_slice(&buffer[..read]);
                let heads: Vec<usize> = seen
                    .windows(4)
                    .enumerate()
                    .filter(|(_, window)| *window == b"\r\n\r\n")
                    .map(|(at, _)| at + 4)
                    .collect();
                if heads.len() >= 2 && seen.len() >= heads[1] + FILE_CHUNK {
                    break;
                }
            }
            String::from_utf8_lossy(&seen).to_ascii_lowercase()
        });

        let served = path.clone();
        let handler = Rc::new(
            move |request: Request<Incoming>, _origin: Origin, _: &Record| {
                statics::send(&served, request.headers(), &OnDisk)
            },
        );
        let mut sched = nvs_host::Scheduler::new();
        let _installed =
            nvs_host::reactor::install(nvs_host::Reactor::new().expect("the OS refused a poll"));
        sched.spawn(Ctx::new(OutputSink::Sink), TaskRoot::Request, move |_ctx| {
            serve_on_this_core(
                &mut listener,
                &handler,
                Waits::default(),
                &wide_open(),
                &Draining::detached(),
                |_note| {},
                || ControlFlow::Break(()),
            )
            .expect("the accept loop failed");
        });
        nvs_host::run_until_idle(&mut sched).expect("the loop failed");

        let seen = client.join().expect("the client thread panicked");
        let (ranged, whole) = seen
            .split_once("http/1.1 200")
            .expect("the whole file was not answered");
        assert!(ranged.starts_with("http/1.1 206"), "{ranged}");
        assert!(
            ranged.contains(&format!(
                "content-range: bytes {}-{}/{SIZE}",
                SIZE - 6,
                SIZE - 1
            )),
            "{ranged}"
        );
        assert!(ranged.contains("content-length: 6\r\n"), "{ranged}");
        assert!(
            whole.contains(&format!("content-length: {SIZE}\r\n")),
            "the whole file's length was not stated"
        );
        assert!(
            !whole.contains("transfer-encoding"),
            "a file is not chunk-encoded"
        );
    }

    /// The isolate `rule:concurrency/a-connection-is-a-root-isolate`'s offer case answers with: a program that says
    /// whether its **own** carrier has an upgrade slot on it.
    ///
    /// It reads the slot through `Core\Socket::upgrade`'s own route —
    /// `Ctx::inbound()` and nothing else — so what the case sees is what that
    /// member will see, and it never touches the request's headers: whether this
    /// connection can be upgraded is `hyper`'s answer, and a handler re-reading
    /// `Connection: Upgrade` for itself would be asserting a second one.
    fn say_whether_an_upgrade_was_offered()
    -> Rc<impl Fn(Request<Incoming>, Origin, &Record) -> Reply> {
        Rc::new(|request: Request<Incoming>, _origin: Origin, _: &Record| {
            let inbound = nvs_runtime::Inbound::new(
                request.method().as_str(),
                request.uri().path(),
                request.uri().query().unwrap_or(""),
            );
            let path = request.uri().path().to_owned();
            let program: Program = Box::new(move |child: &mut Ctx, _args| {
                let offered = child
                    .inbound()
                    .and_then(nvs_runtime::Inbound::upgrade_slot)
                    .is_some();
                let said = format!("{path} {}", if offered { "offered" } else { "none" });
                child.write_output(said.as_bytes()).expect("a buffer");
                Value::null()
            });
            Reply::run(Isolate::new(program, Value::null(), Output::Capture).answering(inbound))
        })
    }

    /// `rule:concurrency/a-connection-is-a-root-isolate`'s
    /// offer, at the door: a request that opened RFC 6455's handshake reaches
    /// its program with a slot on its carrier, and neither of the two requests
    /// after it on the same connection does.
    ///
    /// **The middle one is the narrow half of the rule.** `hyper` frames an
    /// upgrade for any `Upgrade` header, which answers "can this
    /// connection be taken over" and not "did a WebSocket ask": a handshake
    /// with no `Sec-WebSocket-Key` has no accept to answer with, so the door
    /// offers nothing and the program answers it as the ordinary request it is.
    ///
    /// **All of it on one connection**, because the claim is that the offer is
    /// per *request* and not per connection — the socket really is upgradable
    /// throughout, so a door that decided once at accept time and remembered
    /// would pass a case that asked only the first question. It is also the half
    /// that makes `Core\Socket::upgrade` refuse: a request with no slot is what
    /// that member throws on, and here it is an ordinary `GET` over a connection
    /// that could have carried one.
    #[test]
    fn only_an_upgradable_request_is_offered_a_slot() {
        let mut listener = NvsListener::bind("127.0.0.1:0".parse().expect("a literal address"))
            .expect("the OS refused a port");
        let addr = listener
            .local_addr()
            .expect("a bound listener had no address");

        let client = std::thread::spawn(move || {
            let mut socket = TcpStream::connect(addr).expect("the loopback refused a connection");
            // RFC 6455's opening handshake, whole.
            socket
                .write_all(upgrade_request("/chat").as_bytes())
                .expect("the write failed");
            let mut seen = String::new();
            read_until(&mut socket, "/chat offered", &mut seen);
            // The same framing with no key, which `hyper` frames an upgrade for
            // just the same: it has the `Upgrade` header and nothing more, so
            // the door has nothing to derive an accept from and offers nothing.
            socket
                .write_all(
                    b"GET /nokey HTTP/1.1\r\nHost: localhost\r\nConnection: Upgrade\r\n\
                      Upgrade: websocket\r\n\r\n",
                )
                .expect("the keyless write failed");
            read_until(&mut socket, "/nokey none", &mut seen);
            socket
                .write_all(b"GET /plain HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
                .expect("the second write failed");
            socket
                .read_to_string(&mut seen)
                .expect("the second response could not be read");
            end_the_loop(addr);
            seen
        });

        let mut sched = nvs_host::Scheduler::new();
        let _installed =
            nvs_host::reactor::install(nvs_host::Reactor::new().expect("the OS refused a poll"));
        sched.spawn(Ctx::new(OutputSink::Sink), TaskRoot::Request, move |_ctx| {
            serve_on_this_core(
                &mut listener,
                &say_whether_an_upgrade_was_offered(),
                Waits::default(),
                &wide_open(),
                &Draining::detached(),
                |_note| {},
                until_the_loop_is_ended(),
            )
            .expect("the accept loop failed");
        });
        nvs_host::run_until_idle(&mut sched).expect("the loop failed");

        let seen = client.join().expect("the client thread panicked");
        assert!(
            seen.contains("/chat offered"),
            "an upgradable request reached its program with no slot: {seen}"
        );
        assert!(
            seen.contains("/nokey none"),
            "a request that framed an upgrade but opened no WebSocket was \
             offered a slot: {seen}"
        );
        assert!(
            seen.contains("/plain none"),
            "an ordinary request was offered an upgrade slot: {seen}"
        );
    }

    /// The handler `rule:concurrency/a-connection-is-a-root-isolate`
    /// 's three start cases answer with: a request that fills the slot on its
    /// own carrier exactly as `Core\Socket::upgrade` will — one
    /// [`nvs_runtime::Upgrade`] over a hand-written program — reports itself, and
    /// ends.
    ///
    /// `carried` is the query the request's carrier holds, so a case can put a
    /// *measurable* amount of the request's own state on it. `said` is the one
    /// place both isolates report to, in the order they ran: there is no
    /// response left for the connection's to write into and no socket yet for it
    /// to frame on. An `Rc` reaches both because the connection isolate runs on
    /// this core on a task of the connection's, which is the claim rather than a
    /// convenience.
    fn upgrade_leaving(
        door: Door,
        carried: String,
        said: Rc<RefCell<Vec<String>>>,
        connection: fn(&mut Ctx) -> String,
    ) -> Rc<impl Fn(Request<Incoming>, Origin, &Record) -> Reply> {
        Rc::new(
            move |request: Request<Incoming>, _origin: Origin, _: &Record| {
                let inbound = nvs_runtime::Inbound::new(
                    request.method().as_str(),
                    request.uri().path(),
                    &carried,
                );
                let path = request.uri().path().to_owned();
                let said = Rc::clone(&said);
                let program: Program = Box::new(move |child: &mut Ctx, _args| {
                    // What the member will leave in the slot, built here for the
                    // same reason it can be: nothing but a program and an argument
                    // crosses, so a case needs no compiler to fill the slot the way
                    // `Core\Socket::upgrade` fills it.
                    let said_over_there = Rc::clone(&said);
                    let opened: Program = Box::new(move |conn: &mut Ctx, _args| {
                        let line = connection(conn);
                        said_over_there
                            .borrow_mut()
                            .push(format!("connection {line}"));
                        Value::null()
                    });
                    let filled = door.fill(child, opened);
                    // What the *other* cell says about this same request, reported
                    // beside the fill because it is what tells the two doors apart:
                    // the upgrade slot is there only where `hyper` framed an upgrade, so
                    // an event stream that opened without one opened over a
                    // connection with no socket behind it — and nothing a `receive`
                    // could ever read from.
                    let framing = if child
                        .inbound()
                        .and_then(nvs_runtime::Inbound::upgrade_slot)
                        .is_some()
                    {
                        FRAMED
                    } else {
                        NO_FRAMING
                    };
                    let mine = if filled {
                        door.answered(&path, framing)
                    } else {
                        format!("{path} no cell")
                    };
                    // Read here, with this request's carrier still alive and its
                    // arena at its peak — the number the connection's own reading
                    // is compared against — and what this request answered with
                    // beside it. That line is reported rather than read off the
                    // wire because the event-stream door replaces it there: the peer gets the
                    // event stream, and the one place a case can still see what the
                    // request said for itself is here.
                    said.borrow_mut().push(format!(
                        "request {} {mine}",
                        nvs_runtime::budget::live_bytes()
                    ));
                    child.write_output(mine.as_bytes()).expect("a buffer");
                    Value::null()
                });
                Reply::run(Isolate::new(program, Value::null(), Output::Capture).answering(inbound))
            },
        )
    }

    /// Two mebibytes of query on an upgrading request's carrier — far more than
    /// anything either isolate holds for its own reasons, which is what makes
    /// the two readings [`balance`] compares tell one answer from the other.
    const CARRIED: usize = 2 * 1024 * 1024;

    /// What a connection isolate holds that the request's own reading did not:
    /// its context, its output buffer, and for a socket the input buffer
    /// `tungstenite` allocates per socket ([`crate::socket`]'s docs § *What it
    /// spends*). A quarter of [`CARRIED`], so the allowance cannot hide the
    /// failure the cases using it are there for.
    const CONNECTIONS_OWN: isize = 512 * 1024;

    /// A connection isolate that reports how much of this thread is still live
    /// under it, which is the reading the request's own is compared against.
    fn say_the_balance(_conn: &mut Ctx) -> String {
        nvs_runtime::budget::live_bytes().to_string()
    }

    /// The number one of `said`'s lines opens with — the first word, since the
    /// request reports what it answered with after its reading and the
    /// connection reports nothing else at all.
    fn balance(line: &str, whose: &str) -> isize {
        line.strip_prefix(whose)
            .and_then(|rest| rest.split_whitespace().next())
            .unwrap_or_else(|| panic!("{whose} never reported a balance: {line}"))
            .parse()
            .unwrap_or_else(|_| panic!("{whose} reported no number: {line}"))
    }

    /// RFC 6455 § 4.2.1: a request that lacks one part of the opening is no
    /// opening, and neither is one with a body, whose bytes would be read as
    /// frames.
    #[test]
    fn a_websocket_opening_is_whole_or_it_is_none() {
        let whole = [
            ("connection", "keep-alive, Upgrade"),
            ("upgrade", "WebSocket"),
            ("sec-websocket-version", "13"),
            ("sec-websocket-key", KEY),
        ];
        let opens = |method: hyper::Method, fields: &[(&'static str, &'static str)]| {
            let mut headers = header::HeaderMap::new();
            for &(name, value) in fields {
                headers.append(name, HeaderValue::from_static(value));
            }
            super::websocket_opening(&method, &headers).is_some()
        };
        let with = |field| [whole.as_slice(), &[field]].concat();

        assert!(opens(hyper::Method::GET, &whole));
        assert!(opens(hyper::Method::GET, &with(("content-length", "0"))));
        for method in [hyper::Method::POST, hyper::Method::HEAD] {
            assert!(!opens(method.clone(), &whole), "{method}");
        }
        for at in 0..whole.len() {
            let mut fields = whole.to_vec();
            let (name, _) = fields.remove(at);
            assert!(!opens(hyper::Method::GET, &fields), "no {name}");
        }
        for (at, value) in [(0, "close"), (1, "h2c"), (1, "websockets"), (2, "8")] {
            let mut fields = whole;
            fields[at].1 = value;
            assert!(!opens(hyper::Method::GET, &fields), "{value}");
        }
        for body in [("content-length", "6"), ("transfer-encoding", "chunked")] {
            assert!(!opens(hyper::Method::GET, &with(body)), "{body:?}");
        }
    }

    /// RFC 6455's opening handshake, written down once, as
    /// [`websocket_opening`](super::websocket_opening) reads it.
    ///
    /// It carries no `Connection: close`, because an upgradable request may not
    /// also ask for the connection to end; the client closes the socket itself
    /// once it has read the answer, which is what lets the connection future end
    /// and [`serve_connection`] reach the isolate it started.
    fn upgrade_request(path: &str) -> String {
        format!(
            "GET {path} HTTP/1.1\r\nHost: localhost\r\nConnection: Upgrade\r\n\
             Upgrade: websocket\r\nSec-WebSocket-Key: {KEY}\r\n\
             Sec-WebSocket-Version: 13\r\n\r\n"
        )
    }

    /// RFC 6455 § 1.3's own worked example, key half — so what the cases below
    /// assert is the RFC's arithmetic and not this tree's agreement with itself.
    const KEY: &str = "dGhlIHNhbXBsZSBub25jZQ==";
    /// And the accept half, which is what the peer checks before it believes a
    /// `101`.
    const ACCEPT: &str = "s3pPLMBiTxaQ9kYGzzhZRbK+xOo=";

    /// What a request reports about the upgrade slot when `hyper` framed an upgrade
    /// for it.
    const FRAMED: &str = "over a framed upgrade";
    /// And when it framed none, which is the half the event-stream case reads back.
    const NO_FRAMING: &str = "with no framed upgrade";

    /// Which of `rule:concurrency/two-doors-one-isolate`'s
    /// two cells a case's request fills — the socket hand-over or the event
    /// stream — which on this side is the whole of what separates the two
    /// doors.
    ///
    /// It decides three things at once: what the client sends, which cell the
    /// program fills, and the line the case reads back. They are one type
    /// because they are one claim — the upgrade slot is offered only where an upgrade
    /// was framed and the event-stream cell to every request — and a case that sent one
    /// door's opening and read the other's answer would assert nothing while
    /// still going green.
    #[derive(Clone, Copy)]
    enum Door {
        /// The socket, taken over RFC 6455's opening handshake.
        Socket,
        /// The event stream, opened out of an ordinary `GET`.
        Sse,
        /// Both cells at once, which is the contradiction the door refuses: it
        /// takes the socket's opening, because a request that framed no upgrade is
        /// offered only one of the two and could not ask for both.
        Both,
    }

    impl Door {
        /// The opening the client sends.
        fn opening(self, path: &str) -> String {
            match self {
                Self::Socket | Self::Both => upgrade_request(path),
                Self::Sse => format!("GET {path} HTTP/1.1\r\nHost: localhost\r\n\r\n"),
            }
        }

        /// Fills this door's cell on the request's own carrier, exactly as its
        /// `upgrade` member will, and answers whether one was there to fill.
        fn fill(self, child: &Ctx, opened: Program) -> bool {
            let Some(inbound) = child.inbound() else {
                return false;
            };
            match self {
                Self::Socket => inbound.upgrade_slot().is_some_and(|slot| {
                    slot.fill(nvs_runtime::Upgrade::new(opened, Value::null()))
                        .is_ok()
                }),
                Self::Sse => inbound.sse_slot().is_some_and(|cell| {
                    cell.fill(nvs_runtime::Upgrade::new(opened, Value::null()))
                        .is_ok()
                }),
                // The socket half runs nothing and says nothing: the claim is
                // that *neither* isolate is started, so a second program
                // reporting to `said` would only be a second way to read the
                // one line that must not be there.
                Self::Both => {
                    let socket: Program = Box::new(|_conn: &mut Ctx, _args| Value::null());
                    inbound.upgrade_slot().is_some_and(|slot| {
                        slot.fill(nvs_runtime::Upgrade::new(socket, Value::null()))
                            .is_ok()
                    }) && inbound.sse_slot().is_some_and(|cell| {
                        cell.fill(nvs_runtime::Upgrade::new(opened, Value::null()))
                            .is_ok()
                    })
                }
            }
        }

        /// The line the request writes when it filled this door's cell, with
        /// what the *other* cell said about the same request beside it.
        fn answered(self, path: &str, framing: &str) -> String {
            match self {
                Self::Socket => format!("{path} upgraded {framing}"),
                Self::Sse => format!("{path} streaming {framing}"),
                Self::Both => format!("{path} both {framing}"),
            }
        }

        /// What [`upgrade_once`] reads until — for each door, the last bytes
        /// its response puts on the wire, so that a case asserts over the whole
        /// of what its peer was sent rather than over a prefix of it.
        ///
        /// **No door's needle is the line the request wrote for itself**, and
        /// that is one claim rather than three coincidences: a request that
        /// opened either connection is answered with what the *door* writes,
        /// so a case reading its own line back would be reading the one thing
        /// that must not be there.
        fn needle(self) -> String {
            match self {
                // The handshake, because a request that upgraded does **not**
                // send the line it wrote for itself: the `101` is this
                // connection's one remaining response and the program's bytes
                // go nowhere. Reading to the accept key rather than to the
                // status line is what makes the wait cover the whole head.
                Self::Socket => ACCEPT.to_owned(),
                // The terminating chunk of the event stream's body, written
                // when the connection isolate ends and the writing half goes
                // with it — so what a case holds is the head and every event
                // the isolate sent. It cannot match inside the head: that would
                // need a field line that is a single `0`, and a head has none.
                Self::Sse => "\r\n0\r\n\r\n".to_owned(),
                // The refused case reads the *status*, because the answer this
                // request wrote for itself is the one thing it must not get.
                Self::Both => "500 Internal Server Error".to_owned(),
            }
        }
    }

    /// Runs one connection's worth of the accept loop against `handler`, sends
    /// `door`'s opening, reads until its answer and closes — the four cases
    /// below differ only in the door they go through and the program they leave
    /// in its cell. The loop is ended from the client ([`end_the_loop`]) once
    /// the answer is in, because the loop's tail begins the drain and a drain
    /// ends an idle event stream and a parked `receive` at once — which is not
    /// what any of these cases is about.
    fn upgrade_once<H>(
        handler: impl FnOnce() -> Rc<H> + 'static,
        path: &'static str,
        door: Door,
    ) -> String
    where
        H: Fn(Request<Incoming>, Origin, &Record) -> Reply + 'static,
    {
        upgrade_once_under(Waits::default(), handler, path, door)
    }

    /// [`upgrade_once`] with the waits named, for the one case whose claim is
    /// about a wait rather than about a door: a case asserting that a stream
    /// outlives `write_idle` has to name a `write_idle` it can outlive inside a
    /// test's running time.
    fn upgrade_once_under<H>(
        waits: Waits,
        handler: impl FnOnce() -> Rc<H> + 'static,
        path: &'static str,
        door: Door,
    ) -> String
    where
        H: Fn(Request<Incoming>, Origin, &Record) -> Reply + 'static,
    {
        upgrade_once_serving(wide_open(), waits, handler, path, door)
    }

    /// [`upgrade_once_under`] over `serving`, for a case about what the
    /// configuration does to a connection, such as a `[limits]` key.
    fn upgrade_once_serving<H>(
        serving: Serving,
        waits: Waits,
        handler: impl FnOnce() -> Rc<H> + 'static,
        path: &'static str,
        door: Door,
    ) -> String
    where
        H: Fn(Request<Incoming>, Origin, &Record) -> Reply + 'static,
    {
        upgrade_once_reading_to(serving, waits, handler, path, door, door.needle())
    }

    /// [`upgrade_once_serving`], reading the response up to `needle`, for a
    /// case whose answer is not the door's own.
    fn upgrade_once_reading_to<H>(
        serving: Serving,
        waits: Waits,
        handler: impl FnOnce() -> Rc<H> + 'static,
        path: &'static str,
        door: Door,
        needle: String,
    ) -> String
    where
        H: Fn(Request<Incoming>, Origin, &Record) -> Reply + 'static,
    {
        upgrade_once_talking(serving, waits, handler, move |socket| {
            socket
                .write_all(door.opening(path).as_bytes())
                .expect("the write failed");
            let mut seen = String::new();
            read_until(socket, &needle, &mut seen);
            seen
        })
    }

    /// [`upgrade_once_reading_to`] with the client's whole side named, for a
    /// case whose client sends something other than one opening of a door.
    fn upgrade_once_talking<H>(
        serving: Serving,
        waits: Waits,
        handler: impl FnOnce() -> Rc<H> + 'static,
        talk: impl FnOnce(&mut TcpStream) -> String + Send + 'static,
    ) -> String
    where
        H: Fn(Request<Incoming>, Origin, &Record) -> Reply + 'static,
    {
        let mut listener = NvsListener::bind("127.0.0.1:0".parse().expect("a literal address"))
            .expect("the OS refused a port");
        let addr = listener
            .local_addr()
            .expect("a bound listener had no address");

        let client = std::thread::spawn(move || {
            let mut socket = TcpStream::connect(addr).expect("the loopback refused a connection");
            let seen = talk(&mut socket);
            end_the_loop(addr);
            seen
        });

        let mut sched = nvs_host::Scheduler::new();
        let _installed =
            nvs_host::reactor::install(nvs_host::Reactor::new().expect("the OS refused a poll"));
        sched.spawn(Ctx::new(OutputSink::Sink), TaskRoot::Request, move |_ctx| {
            serve_on_this_core(
                &mut listener,
                &handler(),
                waits,
                &serving,
                &Draining::detached(),
                |_note| {},
                until_the_loop_is_ended(),
            )
            .expect("the accept loop failed");
        });
        nvs_host::run_until_idle(&mut sched).expect("the loop failed");
        client.join().expect("the client thread panicked")
    }

    /// `rule:concurrency/a-connection-is-a-root-isolate`: **a request's
    /// `[limits] wall_time` does not bound the connection it upgraded**, on
    /// either door.
    ///
    /// The connection reports whether its tree has a wall deadline
    /// ([`Ctx::off_core_deadline`]), which is what the scheduler bounds
    /// `Core\Socket::receive`, a topic wait and `Core\Time::sleep` by. With
    /// one, every event stream under a `wall_time` would close at it and
    /// reconnect. Beside it the connection reports the `wall_time` its
    /// configuration states, so the case cannot pass on a fixture whose
    /// setting never arrived.
    #[test]
    fn a_requests_wall_time_does_not_bound_the_connection_it_upgraded() {
        fn say_the_wall_bound(conn: &mut Ctx) -> String {
            let written = conn
                .config()
                .and_then(|config| config.get("wall_time"))
                .unwrap_or_default();
            format!(
                "wall_time {written}, bound {}",
                conn.off_core_deadline().is_some()
            )
        }

        for door in [Door::Socket, Door::Sse] {
            let said = Rc::new(RefCell::new(Vec::new()));
            let handler_said = Rc::clone(&said);
            upgrade_once_serving(
                booted_on("[limits]\nwall_time = \"60s\"\n"),
                Waits::default(),
                move || upgrade_leaving(door, String::new(), handler_said, say_the_wall_bound),
                "/live",
                door,
            );
            let said = said.borrow();
            let connection = said
                .iter()
                .find(|line| line.starts_with("connection "))
                .unwrap_or_else(|| panic!("the connection isolate did not run: {said:?}"));
            assert!(
                connection.contains("wall_time 60s"),
                "the connection was not configured with the request's `wall_time`: {said:?}"
            );
            assert!(
                connection.ends_with("bound false"),
                "the request's `wall_time` bounds the connection it upgraded: {said:?}"
            );
        }
    }

    /// `rule:http-server/max-in-flight-refuses-before-allocating`: **an open
    /// connection is no request in flight**, on either door. The request that
    /// upgraded gave its place back once its answer was written, so sockets
    /// that stay open cannot use up `max_in_flight` for every other client.
    #[test]
    fn a_connection_that_upgraded_holds_no_place_in_flight() {
        thread_local! {
            static VALVE: RefCell<Option<Arc<Admission>>> = const { RefCell::new(None) };
        }
        fn say_the_count(_conn: &mut Ctx) -> String {
            VALVE.with_borrow(|valve| {
                let valve = valve.as_ref().expect("the case filed its valve");
                format!("in flight {}", valve.in_flight())
            })
        }

        for door in [Door::Socket, Door::Sse] {
            let serving = wide_open();
            VALVE.set(Some(Arc::clone(&serving.admission)));
            let said = Rc::new(RefCell::new(Vec::new()));
            let handler_said = Rc::clone(&said);
            upgrade_once_serving(
                serving,
                Waits::default(),
                move || upgrade_leaving(door, String::new(), handler_said, say_the_count),
                "/live",
                door,
            );
            let said = said.borrow();
            assert!(
                said.iter().any(|line| line == "connection in flight 0"),
                "an open connection holds a request's place: {said:?}"
            );
        }
    }

    /// `rule:concurrency/a-connection-is-a-root-isolate`'s
    /// two halves at once: an upgrade opens a **root isolate** — its own context
    /// and its own output, none of it this response's — and the request that
    /// opened it ends normally rather than becoming it.
    ///
    /// The connection's own `echo` is what separates the two claims. Bytes it
    /// writes reach its own buffer and never the wire, so an implementation that
    /// resumed the request under another name, or that started the isolate while
    /// the response was still open to it, fails here — where a case that only
    /// counted the isolate's runs would pass either way. The order of `said`'s
    /// two lines is `rule:concurrency/a-connection-is-a-root-isolate`'s ordering:
    /// the request reports before the connection
    /// exists.
    #[test]
    fn an_upgrade_opens_a_root_isolate_and_the_upgrading_request_ends() {
        fn write_where_nobody_is_reading(conn: &mut Ctx) -> String {
            conn.write_output(b"never on this connection's wire")
                .expect("a buffer");
            "opened".to_owned()
        }

        let said = Rc::new(RefCell::new(Vec::new()));
        let handler_said = Rc::clone(&said);
        let seen = upgrade_once(
            move || {
                upgrade_leaving(
                    Door::Socket,
                    String::new(),
                    handler_said,
                    write_where_nobody_is_reading,
                )
            },
            "/chat",
            Door::Socket,
        );

        assert!(
            seen.contains("101 Switching Protocols") && seen.contains(ACCEPT),
            "the upgrading request was not answered RFC 6455's handshake: {seen}"
        );
        assert!(
            !seen.contains("/chat upgraded"),
            "the upgrading request's own answer was sent as well as the \
             handshake: {seen}"
        );
        assert!(
            !seen.contains("never on this connection's wire"),
            "the connection isolate wrote into the request's response: {seen}"
        );
        let said = said.borrow();
        assert_eq!(
            said.len(),
            2,
            "one of the two isolates did not run: {said:?}"
        );
        assert!(
            said[0].starts_with("request ") && said[1] == "connection opened",
            "the connection isolate did not open after the request ended: {said:?}"
        );
    }

    /// `rule:concurrency/a-connection-is-a-root-isolate`'s
    /// cost half: "the connection is not a suspended request, does not hold the
    /// request's arena". [`serve_connection`]'s doc states the same thing as an
    /// ordering — the request is joined before the connection's isolate is
    /// built — and this is the reading that says the ordering had the effect it
    /// is claimed for.
    ///
    /// **Two readings of one thread's live bytes**, taken by the two isolates
    /// in the order they ran: the request's, with its carrier at its peak, and
    /// the connection's, with the request over. The gap between them has to be
    /// the query the request carried, less what the connection holds for its
    /// own reasons, which is [`CONNECTIONS_OWN`]. A connection that inherited,
    /// or that merely outlived, the request's context reads within kilobytes of
    /// the *first* number rather than [`CARRIED`] below it.
    ///
    /// What the reading does not include is the handler's own copy of the
    /// query, which this fixture holds for the length of the run and the
    /// server never has — the assertion is about the carrier the request was
    /// answered from and nothing else.
    ///
    /// This is the case that `rule:programs/memory-priority`'s "O(in-flight) rather than O(requests
    /// served)" is asserted by on the request path: it failed for as long as
    /// `nvs_host::Scheduler` filed *every* task's context on its `finished`
    /// list, which under a server is every request ever served, and
    /// [`nvs_host::Finished`] is now the home of why only a root files one.
    #[test]
    fn the_upgrading_requests_arena_is_released_while_the_connection_is_open() {
        let said = Rc::new(RefCell::new(Vec::new()));
        let handler_said = Rc::clone(&said);
        let seen = upgrade_once(
            move || {
                upgrade_leaving(
                    Door::Socket,
                    format!("q={}", "x".repeat(CARRIED)),
                    handler_said,
                    say_the_balance,
                )
            },
            "/chat",
            Door::Socket,
        );

        assert!(
            seen.contains(ACCEPT),
            "the upgrading request did not reach its own end: {seen}"
        );
        let said = said.borrow();
        assert_eq!(
            said.len(),
            2,
            "one of the two isolates did not run: {said:?}"
        );
        let peak = balance(&said[0], "request ");
        let open = balance(&said[1], "connection ");
        assert!(
            peak - open >= CARRIED.cast_signed() - CONNECTIONS_OWN,
            "the upgrading request's arena was still held while the connection \
             ran: {peak} bytes live under the request, {open} under the \
             connection, and the query alone is {CARRIED}"
        );
    }

    /// `rule:concurrency/a-connection-is-a-root-isolate`'s
    /// security property: the connection "cannot see the request's session,
    /// cookies or headers unless a value was explicitly passed".
    ///
    /// The request's carrier is the one thing every one of those rides on, so
    /// the assertion is that the connection isolate has none — and it is made
    /// against a query the request itself could read, which is what makes the
    /// answer a boundary rather than an empty carrier. Nothing was passed here,
    /// so nothing is what the connection may have; what an explicitly passed
    /// value looks like is `args`, and the member that copies one is the next
    /// slice.
    #[test]
    fn a_connection_isolate_cannot_read_the_upgrading_requests_state() {
        fn say_what_it_can_see(conn: &mut Ctx) -> String {
            conn.inbound().map_or_else(
                || "no request".to_owned(),
                |inbound| format!("{}?{}", inbound.path(), inbound.query()),
            )
        }

        let said = Rc::new(RefCell::new(Vec::new()));
        let handler_said = Rc::clone(&said);
        let seen = upgrade_once(
            move || {
                upgrade_leaving(
                    Door::Socket,
                    "session=abc123".to_owned(),
                    handler_said,
                    say_what_it_can_see,
                )
            },
            "/private",
            Door::Socket,
        );
        assert!(
            seen.contains(ACCEPT),
            "the request never filled the slot: {seen}"
        );

        let said = said.borrow();
        assert_eq!(
            said[1], "connection no request",
            "the connection isolate reached the upgrading request's carrier: {said:?}"
        );
    }

    /// `rule:concurrency/a-connection-is-a-root-isolate`'s
    /// other half: the socket **arrives**. A connection isolate reads a frame
    /// the peer sent and answers one the peer reads, over the descriptor that
    /// carried the request an instant earlier.
    ///
    /// This is the case the three above could not make. Each of them asserts
    /// something about the isolate the upgrade opened — that it is a root, that
    /// it holds none of the request — and every one of them would still pass
    /// against a door that answered the `101` and then dropped the connection
    /// on the floor. What separates the two is a byte going each way, so that
    /// is what this sends.
    ///
    /// **The client is `tungstenite` in the other role**, deliberately: a
    /// hand-rolled frame would assert this tree's agreement with itself, where
    /// a client codec masking its payload and refusing a masked answer is RFC
    /// 6455 checking both directions. The handshake above it is still written
    /// by hand, because the accept key is what [`websocket_opening`] derives
    /// and a client that computed its own would hide a wrong one.
    ///
    /// The park is the other thing under test and it is not asserted
    /// separately: the server has nothing to read when the isolate first calls
    /// `receive`, so a codec that answered "would block" — or one that blocked
    /// the *core* rather than the task — deadlocks this case rather than
    /// failing it slowly.
    #[test]
    fn a_connection_isolate_reads_and_writes_frames_over_the_upgraded_socket() {
        fn talk_to_the_peer(conn: &mut Ctx) -> String {
            let Some(peer) = conn.peer() else {
                return "no peer".to_owned();
            };
            let heard = match peer.receive() {
                Ok(Some(nvs_runtime::PeerFrame::Text(text))) => text,
                other => return format!("read {other:?}"),
            };
            let sent = peer.send(nvs_runtime::PeerFrame::Text(format!("echo of {heard}")));
            peer.close(nvs_runtime::Closing::Done);
            match sent {
                Ok(()) => format!("heard {heard}"),
                Err(error) => format!("send {error}"),
            }
        }

        let mut listener = NvsListener::bind("127.0.0.1:0".parse().expect("a literal address"))
            .expect("the OS refused a port");
        let addr = listener
            .local_addr()
            .expect("a bound listener had no address");

        let client = std::thread::spawn(move || {
            let mut socket = TcpStream::connect(addr).expect("the loopback refused a connection");
            socket
                .write_all(upgrade_request("/chat").as_bytes())
                .expect("the write failed");
            // To the end of the head and no further, so that the codec below
            // starts on the first byte after it: the accept key is not the last
            // field line, `rule:http-server/secure-headers-with-nothing-written`'s set being filled in after it.
            let mut head = String::new();
            read_until(&mut socket, "\r\n\r\n", &mut head);
            let mut peer = tungstenite::protocol::WebSocket::from_raw_socket(
                socket,
                tungstenite::protocol::Role::Client,
                None,
            );
            peer.send(tungstenite::Message::text("a frame from the peer"))
                .expect("the frame could not be sent");
            let answer = peer.read().expect("the connection isolate sent nothing");
            // Only now, because the loop's tail begins the drain and a drain
            // closes a `receive` waiting on its peer at once.
            end_the_loop(addr);
            (head, answer.to_text().unwrap_or("not text").to_owned())
        });

        let said = Rc::new(RefCell::new(Vec::new()));
        let handler_said = Rc::clone(&said);
        let mut sched = nvs_host::Scheduler::new();
        let _installed =
            nvs_host::reactor::install(nvs_host::Reactor::new().expect("the OS refused a poll"));
        sched.spawn(Ctx::new(OutputSink::Sink), TaskRoot::Request, move |_ctx| {
            let handler =
                upgrade_leaving(Door::Socket, String::new(), handler_said, talk_to_the_peer);
            serve_on_this_core(
                &mut listener,
                &handler,
                Waits::default(),
                &wide_open(),
                &Draining::detached(),
                |_note| {},
                until_the_loop_is_ended(),
            )
            .expect("the accept loop failed");
        });
        nvs_host::run_until_idle(&mut sched).expect("the loop failed");
        let (head, answer) = client.join().expect("the client thread panicked");

        assert!(
            head.contains("101 Switching Protocols") && head.contains(ACCEPT),
            "the peer was not answered RFC 6455's handshake: {head}"
        );
        assert_eq!(
            answer, "echo of a frame from the peer",
            "the connection isolate did not answer the frame it was sent"
        );
        let said = said.borrow();
        assert_eq!(
            said[1], "connection heard a frame from the peer",
            "the socket did not reach the connection isolate: {said:?}"
        );
    }

    /// `rule:concurrency/a-connection-is-a-root-isolate`'s
    /// "closed with a defined code": a connection that ran past one of the
    /// `[limits]` values that rule gives it its own budget of is **told** why, and
    /// what the peer reads is RFC 6455's 1011 rather than the reset a process
    /// killed for the memory it was holding leaves behind. That contrast is
    /// what "not OOM" names — `nvs_runtime::Closing::Faulted`'s own doc is
    /// where it is argued, and this is it asserted from the client's side.
    ///
    /// **The breach is induced rather than compiled**, and the two halves are
    /// separate on purpose. The close itself is landed and keyed off
    /// `Completion::ok`, so what a fixture owes is a connection isolate that
    /// ends *not ok* for the reason that rule names: this one sets its own ceiling —
    /// `Ctx::set_memory_limit`, the way an isolate holding no configuration
    /// gets one — allocates past it, and then makes the two calls
    /// `nvs_runtime`'s safepoint poll makes on a memory breach. A hand-written
    /// program has no safepoint between two statements to make them for it, and
    /// `Ctx::memory_breach` is the same arithmetic either way, so what is
    /// pinned here is the teardown rather than the poll.
    ///
    /// The hog is released before the report for the reason the compiled path
    /// gets for free: a fatal takes the arena with it, and a fixture still
    /// holding 32 MiB would breach again inside the teardown's own helper calls
    /// (`nvs_runtime::run_helper`) instead of asserting this close.
    #[test]
    fn a_connection_over_its_budget_is_closed_with_the_defined_code_not_oom() {
        /// The ceiling this connection is held to. Roomy in absolute terms, so
        /// that only the hog below can cross it: everything the isolate
        /// allocates for itself is measured against this same number.
        const CEILING: usize = 4 << 20;
        /// And what it is asked to hold — far enough past the ceiling that no
        /// profile's inlining decides the answer.
        const HOG: usize = 32 << 20;

        fn allocate_past_its_ceiling(conn: &mut Ctx) -> String {
            conn.set_memory_limit(CEILING);
            // Behind a `black_box` because an allocation nothing else reads is
            // one the optimizer is allowed to remove, and the whole of what
            // this program does is hold bytes.
            let hog = std::hint::black_box(vec![0_u8; HOG]);
            let breach = conn.memory_breach();
            drop(hog);
            let Some(nvs_runtime::Fault::Fatal(message)) = breach else {
                return "stayed inside its ceiling".to_owned();
            };
            // `rule:errors/on-limit`'s tier-1 handler is the other line the poll makes,
            // and there is none registered here — a connection that registered
            // one is that section's case rather than this one's.
            conn.set_pending(message);
            "held past its ceiling".to_owned()
        }

        let mut listener = NvsListener::bind("127.0.0.1:0".parse().expect("a literal address"))
            .expect("the OS refused a port");
        let addr = listener
            .local_addr()
            .expect("a bound listener had no address");

        let client = std::thread::spawn(move || {
            let mut socket = TcpStream::connect(addr).expect("the loopback refused a connection");
            socket
                .write_all(upgrade_request("/chat").as_bytes())
                .expect("the write failed");
            let mut head = String::new();
            read_until(&mut socket, "\r\n\r\n", &mut head);
            // Nothing is sent from here: the connection isolate never reaches a
            // `receive`, so the only frame this socket will ever carry is the
            // close the server chose to send.
            let mut peer = tungstenite::protocol::WebSocket::from_raw_socket(
                socket,
                tungstenite::protocol::Role::Client,
                None,
            );
            let closed = match peer.read() {
                Ok(tungstenite::Message::Close(Some(frame))) => u16::from(frame.code).to_string(),
                Ok(tungstenite::Message::Close(None)) => "a close carrying no code".to_owned(),
                Ok(other) => format!("a frame rather than a close: {other:?}"),
                Err(error) => format!("no close at all: {error}"),
            };
            (head, closed)
        });

        let said = Rc::new(RefCell::new(Vec::new()));
        let handler_said = Rc::clone(&said);
        let mut sched = nvs_host::Scheduler::new();
        let _installed =
            nvs_host::reactor::install(nvs_host::Reactor::new().expect("the OS refused a poll"));
        sched.spawn(Ctx::new(OutputSink::Sink), TaskRoot::Request, move |_ctx| {
            let handler = upgrade_leaving(
                Door::Socket,
                String::new(),
                handler_said,
                allocate_past_its_ceiling,
            );
            serve_on_this_core(
                &mut listener,
                &handler,
                Waits::default(),
                &wide_open(),
                &Draining::detached(),
                |_note| {},
                || ControlFlow::Break(()),
            )
            .expect("the accept loop failed");
        });
        nvs_host::run_until_idle(&mut sched).expect("the loop failed");
        let (head, closed) = client.join().expect("the client thread panicked");

        assert!(
            head.contains("101 Switching Protocols"),
            "the peer was not answered RFC 6455's handshake, so nothing here is \
             about a connection: {head}"
        );
        let said = said.borrow();
        assert_eq!(
            said.len(),
            2,
            "the connection isolate did not run, so no budget was spent: {said:?}"
        );
        assert_eq!(
            said[1], "connection held past its ceiling",
            "the fixture did not put the connection over its own ceiling, so \
             the close below would say nothing: {said:?}"
        );
        assert_eq!(
            closed, "1011",
            "a connection over its budget did not end in `rule:concurrency/a-connection-is-a-root-isolate`'s defined \
             code — a reset here is the OOM kill the code exists to say did not \
             happen: {closed}"
        );
    }

    /// The other end of the case above: a connection isolate that fails in a
    /// way `rule:errors/escalation-ladder` has no ladder
    /// for — a panic in the engine itself — costs its own connection and
    /// **nothing else**. `nvs_runtime::run_task` is the boundary that contains
    /// it, and what this case reads back is the state on the far side: the core
    /// survives, and the accept loop reaches its own end.
    ///
    /// **That last line is the claim rather than a formality.**
    /// [`serve_on_this_core`]'s tail parks until every connection it spawned
    /// has counted itself back out, so a loop that *returns* is one whose
    /// panicking connection's task finished as well — the guard in
    /// `nvs_host::isolate` fired, the waiter it woke took a cancelled
    /// completion, and nothing was left parked on a child that would never
    /// answer. A second connection would say the same thing less directly and
    /// cannot be asked for here in any case; the playbook owns why.
    ///
    /// **What the panicking peer reads is a reset, and that is decided rather
    /// than missing.** `nvs_host::isolate`'s close sits after `finish`, so an
    /// unwind leaves through [`Ended`]'s guard without reaching it; the comment
    /// on that branch is the home of why the close may not move into the guard,
    /// and this case is that decision asserted from outside. A reset here is
    /// therefore not the failure `Closing::Faulted` exists to rule out — that
    /// one is a *process* killed under a connection, and this process is still
    /// answering on the next line.
    #[test]
    fn a_connection_whose_isolate_panics_is_contained() {
        fn panic_instead_of_running(_conn: &mut Ctx) -> String {
            panic!("a connection isolate's own bug, which is nobody else's");
        }

        let mut listener = NvsListener::bind("127.0.0.1:0".parse().expect("a literal address"))
            .expect("the OS refused a port");
        let addr = listener
            .local_addr()
            .expect("a bound listener had no address");

        let client = std::thread::spawn(move || {
            let mut socket = TcpStream::connect(addr).expect("the loopback refused a connection");
            socket
                .write_all(upgrade_request("/chat").as_bytes())
                .expect("the write failed");
            let mut head = String::new();
            read_until(&mut socket, "\r\n\r\n", &mut head);
            let mut peer = tungstenite::protocol::WebSocket::from_raw_socket(
                socket,
                tungstenite::protocol::Role::Client,
                None,
            );
            let read = match peer.read() {
                Ok(frame) => Some(format!("{frame:?}")),
                Err(_) => None,
            };
            (head, read)
        });

        let said = Rc::new(RefCell::new(Vec::new()));
        let handler_said = Rc::clone(&said);
        let loop_said = Rc::clone(&said);
        let mut sched = nvs_host::Scheduler::new();
        let _installed =
            nvs_host::reactor::install(nvs_host::Reactor::new().expect("the OS refused a poll"));
        sched.spawn(Ctx::new(OutputSink::Sink), TaskRoot::Request, move |_ctx| {
            let handler = upgrade_leaving(
                Door::Socket,
                String::new(),
                handler_said,
                panic_instead_of_running,
            );
            serve_on_this_core(
                &mut listener,
                &handler,
                Waits::default(),
                &wide_open(),
                &Draining::detached(),
                |_note| {},
                || ControlFlow::Break(()),
            )
            .expect("the accept loop failed");
            // Reported to the same place both isolates report to, and last: the
            // drain above it is what makes this line mean the connection's own
            // task ended rather than only that the accept stopped.
            loop_said
                .borrow_mut()
                .push("the accept loop drained and returned".to_owned());
        });
        nvs_host::run_until_idle(&mut sched).expect("the loop failed");
        let (head, read) = client.join().expect("the client thread panicked");

        assert!(
            head.contains("101 Switching Protocols"),
            "the peer was not answered RFC 6455's handshake, so nothing here is \
             about a connection: {head}"
        );
        assert!(
            read.is_none(),
            "a panicking isolate sent its peer a frame, where the close it \
             would have sent sits after `finish` and the unwind never reaches \
             it: {read:?}"
        );
        let said = said.borrow();
        assert_eq!(
            said.len(),
            2,
            "the request isolate did not run, or the connection isolate \
             returned rather than panicking: {said:?}"
        );
        assert_eq!(
            said[1], "the accept loop drained and returned",
            "the panic was not contained to its own connection — the core \
             never reached the end of the loop that spawned it: {said:?}"
        );
    }

    /// `rule:concurrency/connection-bounds-are-finite`'s
    /// third bullet: a graceful shutdown and a reload "close
    /// connections with a defined code after a drain period, so a client's
    /// reconnect logic sees a clean close rather than a reset".
    ///
    /// **One case for both spellings, because there is one mechanism.**
    /// [`Draining::begin`] is the door a stopping process and a reload that
    /// needs one both go through — this loop's tail is the only writer, which
    /// [`Draining`]'s own docs own — and what a connection reads is the bit
    /// behind it. The close is then the connection isolate's *own*, taken at
    /// its next wait rather than reached in from here;
    /// [`crate::socket::Framed`]'s `receive` is where that is argued and why
    /// the two alternatives are refused.
    ///
    /// The isolate is `rule:concurrency/a-connection-is-a-loop`'s loop with nothing to say: it waits for a frame that
    /// never comes, which is exactly the connection the bullet is about — one
    /// doing nothing when its server stops still has to be *told*, and it is
    /// told at once. **What makes the case deterministic** is the ordering the
    /// drain already has: `keep_serving` breaks before this connection's child
    /// has run at all, so the bit is set before the isolate's first `receive`,
    /// which reads it before it parks. The case that follows begins the drain
    /// *while* that `receive` is parked.
    ///
    /// The last line into `said` is the other half of the claim. The accept
    /// loop's tail parks until every connection has counted itself out, so a
    /// drain that returned while this connection was still open would either
    /// never reach that line or reach it before the connection's own — and the
    /// case would fail on the order rather than pass on the close.
    #[test]
    fn reload_and_shutdown_close_every_connection_after_the_drain() {
        fn wait_for_a_frame_that_never_comes(conn: &mut Ctx) -> String {
            let Some(peer) = conn.peer() else {
                return "no peer".to_owned();
            };
            let mut heard = 0_usize;
            loop {
                match peer.receive() {
                    Ok(Some(_)) => heard += 1,
                    Ok(None) => return format!("the loop ended after {heard} frames"),
                    Err(error) => return format!("receive {error}"),
                }
            }
        }

        let mut listener = NvsListener::bind("127.0.0.1:0".parse().expect("a literal address"))
            .expect("the OS refused a port");
        let addr = listener
            .local_addr()
            .expect("a bound listener had no address");

        let client = std::thread::spawn(move || {
            let mut socket = TcpStream::connect(addr).expect("the loopback refused a connection");
            socket
                .write_all(upgrade_request("/chat").as_bytes())
                .expect("the write failed");
            let mut head = String::new();
            read_until(&mut socket, "\r\n\r\n", &mut head);
            let mut peer = tungstenite::protocol::WebSocket::from_raw_socket(
                socket,
                tungstenite::protocol::Role::Client,
                None,
            );
            // Nothing is sent: this peer is the client that connected and then
            // had nothing to say, which is the one the drain has to reach.
            let closed = match peer.read() {
                Ok(tungstenite::Message::Close(Some(frame))) => {
                    Ok((u16::from(frame.code), frame.reason.to_string()))
                }
                other => Err(format!("{other:?}")),
            };
            (head, closed)
        });

        let said = Rc::new(RefCell::new(Vec::new()));
        let handler_said = Rc::clone(&said);
        let loop_said = Rc::clone(&said);
        let mut sched = nvs_host::Scheduler::new();
        let _installed =
            nvs_host::reactor::install(nvs_host::Reactor::new().expect("the OS refused a poll"));
        sched.spawn(Ctx::new(OutputSink::Sink), TaskRoot::Request, move |_ctx| {
            let handler = upgrade_leaving(
                Door::Socket,
                String::new(),
                handler_said,
                wait_for_a_frame_that_never_comes,
            );
            serve_on_this_core(
                &mut listener,
                &handler,
                Waits::default(),
                &wide_open(),
                &Draining::detached(),
                |_note| {},
                || ControlFlow::Break(()),
            )
            .expect("the accept loop failed");
            loop_said
                .borrow_mut()
                .push("the accept loop drained and returned".to_owned());
        });
        nvs_host::run_until_idle(&mut sched).expect("the loop failed");
        let (head, closed) = client.join().expect("the client thread panicked");

        assert!(
            head.contains("101 Switching Protocols"),
            "the peer was not answered RFC 6455's handshake, so nothing here is \
             about a connection: {head}"
        );
        assert_eq!(
            closed,
            Ok((1001, nvs_runtime::Closing::ShuttingDown.reason().to_owned())),
            "the drain did not leave the peer RFC 6455's `going away`, which is \
             the clean close a drain owes in place of a reset"
        );
        let said = said.borrow();
        assert_eq!(
            said.len(),
            3,
            "the connection isolate did not end its own loop, or the accept \
             loop never came out of its drain: {said:?}"
        );
        assert_eq!(
            said[1], "connection the loop ended after 0 frames",
            "the close reached the peer without `receive` returning \
             `null`, so the program's loop was not what ended: {said:?}"
        );
        assert_eq!(
            said[2], "the accept loop drained and returned",
            "the drain returned before the connection it was draining: {said:?}"
        );
    }

    /// `rule:concurrency/a-drain-closes-a-connection-cleanly` on a WebSocket
    /// whose program is already parked in `receive` when the drain begins: it
    /// is woken and closes at once, rather than at its idle wait's end five
    /// minutes on. The case above begins the drain before the program's first
    /// `receive`; here the loop is ended from the client ([`end_the_loop`])
    /// only once the program has said it is about to wait, which is the
    /// ordering a real shutdown has.
    ///
    /// **The program says so on the socket itself**, one frame before its
    /// `receive`, and the client ends the loop only after reading it: a `send`
    /// that has returned and a `receive` that parks are one run of the task
    /// with no park between them, so by the time the loop's tail begins the
    /// drain the read is parked and the cut is what ends it. Read against the
    /// clock: the idle bound is the shipped five minutes and the client's
    /// patience is [`CLIENT_PATIENCE`], so a drain that left the program parked
    /// fails by the clock rather than passing slowly.
    #[test]
    fn a_websocket_parked_on_its_peer_is_closed_the_moment_the_drain_begins() {
        fn say_ready_then_wait(conn: &mut Ctx) -> String {
            let Some(peer) = conn.peer() else {
                return "no peer".to_owned();
            };
            if let Err(error) = peer.send(nvs_runtime::PeerFrame::Text("ready".to_owned())) {
                return format!("send {error}");
            }
            match peer.receive() {
                Ok(Some(_)) => "a frame arrived".to_owned(),
                Ok(None) => "the loop ended".to_owned(),
                Err(error) => format!("receive {error}"),
            }
        }

        let mut listener = NvsListener::bind("127.0.0.1:0".parse().expect("a literal address"))
            .expect("the OS refused a port");
        let addr = listener
            .local_addr()
            .expect("a bound listener had no address");

        let client = std::thread::spawn(move || {
            let mut socket = TcpStream::connect(addr).expect("the loopback refused a connection");
            socket
                .set_read_timeout(Some(CLIENT_PATIENCE))
                .expect("the socket refused a read timeout");
            socket
                .write_all(upgrade_request("/chat").as_bytes())
                .expect("the write failed");
            let mut head = String::new();
            read_until(&mut socket, "\r\n\r\n", &mut head);
            let mut peer = tungstenite::protocol::WebSocket::from_raw_socket(
                socket,
                tungstenite::protocol::Role::Client,
                None,
            );
            let ready = match peer.read() {
                Ok(tungstenite::Message::Text(text)) => text.to_string(),
                other => format!("{other:?}"),
            };
            end_the_loop(addr);
            let began = Instant::now();
            let closed = match peer.read() {
                Ok(tungstenite::Message::Close(Some(frame))) => {
                    Ok((u16::from(frame.code), frame.reason.to_string()))
                }
                other => Err(format!("{other:?}")),
            };
            (head, ready, closed, began.elapsed())
        });

        let said = Rc::new(RefCell::new(Vec::new()));
        let handler_said = Rc::clone(&said);
        let mut sched = nvs_host::Scheduler::new();
        let _installed =
            nvs_host::reactor::install(nvs_host::Reactor::new().expect("the OS refused a poll"));
        sched.spawn(Ctx::new(OutputSink::Sink), TaskRoot::Request, move |_ctx| {
            let handler = upgrade_leaving(
                Door::Socket,
                String::new(),
                handler_said,
                say_ready_then_wait,
            );
            serve_on_this_core(
                &mut listener,
                &handler,
                Waits::default(),
                &wide_open(),
                &Draining::detached(),
                |_note| {},
                until_the_loop_is_ended(),
            )
            .expect("the accept loop failed");
        });
        nvs_host::run_until_idle(&mut sched).expect("the loop failed");
        let (head, ready, closed, took) = client.join().expect("the client thread panicked");

        assert!(
            head.contains("101 Switching Protocols"),
            "the peer was not answered RFC 6455's handshake: {head}"
        );
        assert_eq!(
            ready, "ready",
            "the program did not say it was about to wait"
        );
        assert_eq!(
            closed,
            Ok((1001, nvs_runtime::Closing::ShuttingDown.reason().to_owned())),
            "the drain did not leave a parked peer RFC 6455's `going away`"
        );
        assert!(
            took < HANG_GUARD,
            "the drain left the program parked on its peer: closed after {took:?}"
        );
        let said = said.borrow();
        assert!(
            said.iter().any(|line| line == "connection the loop ended"),
            "the close reached the peer without `receive` returning \
             `null`: {said:?}"
        );
    }

    /// `rule:concurrency/a-drain-closes-a-connection-cleanly` on a program
    /// that only sends: a push feed that sends, sleeps and sends again, with
    /// no `receive` for the drain to end. The sleep is ten minutes, so a
    /// drain that only reached the program at the sleep's end fails by the
    /// clock; what is asserted is that the drain wakes the sleep, the sleep
    /// then ends at the drain deadline, and the program's next `send` throws
    /// there and leaves the peer `going away` — with no further update sent,
    /// since the program was asleep for the whole period.
    ///
    /// The loop is ended from the client once the first update is in, so the
    /// program is asleep when the drain begins: a `send` that has returned and
    /// a sleep that parks are one run of the task with no park between them.
    #[test]
    fn a_send_only_websocket_program_is_ended_at_the_periods_end() {
        fn push_until_told(conn: &mut Ctx) -> String {
            let mut sent = 0_usize;
            loop {
                let Some(peer) = conn.peer() else {
                    return "no peer".to_owned();
                };
                if let Err(error) = peer.send(nvs_runtime::PeerFrame::Text(format!("tick {sent}")))
                {
                    return format!("send {sent} failed: {error}");
                }
                sent += 1;
                nvs_runtime::peer::sleep(conn, Duration::from_secs(600));
            }
        }

        let mut listener = NvsListener::bind("127.0.0.1:0".parse().expect("a literal address"))
            .expect("the OS refused a port");
        let addr = listener
            .local_addr()
            .expect("a bound listener had no address");

        let client = std::thread::spawn(move || {
            let mut socket = TcpStream::connect(addr).expect("the loopback refused a connection");
            socket
                .set_read_timeout(Some(CLIENT_PATIENCE))
                .expect("the socket refused a read timeout");
            socket
                .write_all(upgrade_request("/feed").as_bytes())
                .expect("the write failed");
            let mut head = String::new();
            read_until(&mut socket, "\r\n\r\n", &mut head);
            let mut peer = tungstenite::protocol::WebSocket::from_raw_socket(
                socket,
                tungstenite::protocol::Role::Client,
                None,
            );
            let first = match peer.read() {
                Ok(tungstenite::Message::Text(text)) => text.to_string(),
                other => format!("{other:?}"),
            };
            end_the_loop(addr);
            let began = Instant::now();
            let mut ticks = 0_usize;
            let closed = loop {
                match peer.read() {
                    Ok(tungstenite::Message::Text(_)) => ticks += 1,
                    Ok(tungstenite::Message::Close(Some(frame))) => {
                        break Ok((u16::from(frame.code), frame.reason.to_string()));
                    }
                    other => break Err(format!("{other:?}")),
                }
            };
            (first, ticks, closed, began.elapsed())
        });

        let said = Rc::new(RefCell::new(Vec::new()));
        let handler_said = Rc::clone(&said);
        let mut sched = nvs_host::Scheduler::new();
        let _installed =
            nvs_host::reactor::install(nvs_host::Reactor::new().expect("the OS refused a poll"));
        sched.spawn(Ctx::new(OutputSink::Sink), TaskRoot::Request, move |_ctx| {
            let handler =
                upgrade_leaving(Door::Socket, String::new(), handler_said, push_until_told);
            serve_on_this_core(
                &mut listener,
                &handler,
                Waits::default(),
                &wide_open(),
                &Draining::detached(),
                |_note| {},
                until_the_loop_is_ended(),
            )
            .expect("the accept loop failed");
        });
        nvs_host::run_until_idle(&mut sched).expect("the loop failed");
        let (first, ticks, closed, took) = client.join().expect("the client thread panicked");

        assert_eq!(first, "tick 0", "the feed did not send its first update");
        assert_eq!(
            closed,
            Ok((1001, nvs_runtime::Closing::ShuttingDown.reason().to_owned())),
            "a send past the drain deadline did not leave the peer `going away`"
        );
        assert_eq!(
            ticks, 0,
            "a program asleep for the whole period sent another update"
        );
        assert!(
            took < HANG_GUARD,
            "the drain waited for a ten-minute sleep: closed after {took:?}"
        );
        let said = said.borrow();
        assert!(
            said.iter()
                .any(|line| line.starts_with("connection send ") && line.contains("shutting down")),
            "the program was not ended by its `send` throwing: {said:?}"
        );
    }

    /// `crate::socket`'s `send` § *A peer that stopped reading holds one
    /// frame*: a program that catches a send timeout and keeps sending to a
    /// peer that never reads queues nothing past the frame that stalled.
    ///
    /// The buffer is read off the wire rather than off the codec: the peer
    /// reads nothing until the program has seen several sends fail, then
    /// reads everything that was queued for it. Every frame it gets beyond
    /// the sends that succeeded is one a send that threw left behind.
    ///
    /// **The kernel's buffer is not fixed, so that count is not one.** Windows
    /// grows a loopback socket's buffers while the peer is not reading, and a
    /// send whose flush of the stalled frame then succeeds writes its own
    /// frame, which may stall in turn. Each such frame is still one frame of
    /// codec buffer at a time. What the bound rules out is the codec queueing
    /// every frame whose send threw: then the peer gets one per failure. So a
    /// chunk is 1 MiB, which a kernel's growth takes in a few of at the most,
    /// and fewer than half of the failed frames may arrive.
    #[test]
    fn sends_to_a_peer_that_stopped_reading_queue_one_frame_at_the_most() {
        static PEER_READS: std::sync::atomic::AtomicBool =
            std::sync::atomic::AtomicBool::new(false);
        const CHUNK: usize = 1024 * 1024;
        const FAILURES: usize = 8;

        fn send_past_the_stall(conn: &mut Ctx) -> String {
            let send = |conn: &mut Ctx, frame| match conn.peer() {
                Some(peer) => peer.send(frame).is_ok(),
                None => false,
            };
            let (mut delivered, mut failed) = (0_usize, 0_usize);
            while failed < FAILURES && delivered < 512 {
                if send(conn, nvs_runtime::PeerFrame::Binary(vec![7; CHUNK])) {
                    delivered += 1;
                } else {
                    failed += 1;
                }
            }
            PEER_READS.store(true, std::sync::atomic::Ordering::SeqCst);
            for _ in 0..500 {
                if send(conn, nvs_runtime::PeerFrame::Text("last".to_owned())) {
                    return format!("sent {delivered} failed {failed}");
                }
            }
            format!("never recovered after {delivered} sent")
        }

        let mut listener = NvsListener::bind("127.0.0.1:0".parse().expect("a literal address"))
            .expect("the OS refused a port");
        let addr = listener
            .local_addr()
            .expect("a bound listener had no address");

        let client = std::thread::spawn(move || {
            let mut socket = TcpStream::connect(addr).expect("the loopback refused a connection");
            socket
                .set_read_timeout(Some(CLIENT_PATIENCE))
                .expect("the socket refused a read timeout");
            socket
                .write_all(upgrade_request("/feed").as_bytes())
                .expect("the write failed");
            let mut head = String::new();
            read_until(&mut socket, "\r\n\r\n", &mut head);
            let began = Instant::now();
            while !PEER_READS.load(std::sync::atomic::Ordering::SeqCst) {
                assert!(
                    began.elapsed() < CLIENT_PATIENCE,
                    "the program never saw a send fail"
                );
                std::thread::sleep(Duration::from_millis(5));
            }
            let mut peer = tungstenite::protocol::WebSocket::from_raw_socket(
                socket,
                tungstenite::protocol::Role::Client,
                None,
            );
            let mut frames = 0_usize;
            let end = loop {
                match peer.read() {
                    Ok(tungstenite::Message::Binary(_)) => frames += 1,
                    Ok(tungstenite::Message::Text(text)) => break text.to_string(),
                    other => break format!("{other:?}"),
                }
            };
            end_the_loop(addr);
            (frames, end)
        });

        let said = Rc::new(RefCell::new(Vec::new()));
        let handler_said = Rc::clone(&said);
        let mut sched = nvs_host::Scheduler::new();
        let _installed =
            nvs_host::reactor::install(nvs_host::Reactor::new().expect("the OS refused a poll"));
        sched.spawn(Ctx::new(OutputSink::Sink), TaskRoot::Request, move |_ctx| {
            let handler = upgrade_leaving(
                Door::Socket,
                String::new(),
                handler_said,
                send_past_the_stall,
            );
            // Long enough that only a full socket buffer fails a send. A slow runner can take
            // 20 ms to write one chunk to a peer that still has room, and that frame then goes
            // out with the next send's flush, a second frame past `delivered` that no stall held.
            let stalls_only = crate::bounds::Connection {
                send: Duration::from_millis(250),
                ..crate::bounds::Connection::default()
            };
            serve_on_this_core(
                &mut listener,
                &handler,
                Waits::default(),
                &wide_open().bounded_by(stalls_only),
                &Draining::detached(),
                |_note| {},
                until_the_loop_is_ended(),
            )
            .expect("the accept loop failed");
        });
        nvs_host::run_until_idle(&mut sched).expect("the loop failed");
        let (frames, end) = client.join().expect("the client thread panicked");

        assert_eq!(end, "last", "the peer did not get the program's last frame");
        let said = said.borrow();
        let line = said
            .iter()
            .find_map(|line| line.strip_prefix("connection sent "))
            .unwrap_or_else(|| panic!("the program did not report its sends: {said:?}"));
        let (delivered, failed) = line
            .split_once(" failed ")
            .expect("the program's report has both counts");
        let delivered: usize = delivered.parse().expect("a count");
        assert_eq!(
            failed,
            FAILURES.to_string(),
            "the peer never stalled a send"
        );
        assert!(
            frames <= delivered + FAILURES / 2,
            "{frames} frames reached the peer after {delivered} sends succeeded and \
             {FAILURES} threw: a send that threw behind a stalled frame queued its own"
        );
    }

    /// `rule:concurrency/two-doors-one-isolate`:
    /// "the isolate is the same; the door is not". An event stream opens the
    /// same root isolate the three cases above assert of an upgrade — its own context,
    /// its own output, none of the request's state — out of a request nothing
    /// framed an upgrade for.
    ///
    /// **The plain `GET` is the case.** The event-stream cell is offered to *every*
    /// request the server runs, so the opening carries no `Connection:
    /// Upgrade`, and the request reports the upgrade slot absent in the same line it
    /// reports the event-stream cell filled. That pair is the whole of "with no receive",
    /// and it is permanent rather than a stage of the work: there is no socket
    /// behind this connection for a peer frame to arrive on, so the isolate has
    /// nothing to wait on and nothing but `send` to do — where an implementation
    /// that
    /// offered the cell only where an upgrade *was* framed would open the same
    /// isolate and still fail here, because no upgrade was.
    ///
    /// Where the isolate's bytes go is deliberately not asserted here: that the
    /// body they arrive as is this response's is
    /// [`what_the_connection_isolate_sends_reaches_the_peer_as_this_responses_body`]'s
    /// claim, and this case is about the isolate the door opens.
    #[test]
    fn sse_is_a_connection_isolate_with_no_receive() {
        fn say_what_it_can_see(conn: &mut Ctx) -> String {
            conn.inbound().map_or_else(
                || "no request".to_owned(),
                |inbound| format!("{}?{}", inbound.path(), inbound.query()),
            )
        }

        let said = Rc::new(RefCell::new(Vec::new()));
        let handler_said = Rc::clone(&said);
        let seen = upgrade_once(
            move || {
                upgrade_leaving(
                    Door::Sse,
                    "session=abc123".to_owned(),
                    handler_said,
                    say_what_it_can_see,
                )
            },
            "/live",
            Door::Sse,
        );
        assert!(
            !seen.contains(&Door::Sse.answered("/live", NO_FRAMING)),
            "the request's own answer was sent in place of the event stream's \
             response: {seen}"
        );

        let said = said.borrow();
        assert_eq!(
            said.len(),
            2,
            "one of the two isolates did not run: {said:?}"
        );
        assert!(
            said[0].ends_with(&Door::Sse.answered("/live", NO_FRAMING)),
            "an ordinary request was offered no event stream cell, or the upgrade \
             slot was offered to it as well: {said:?}"
        );
        assert_eq!(
            said[1], "connection no request",
            "the event stream did not open a root isolate after the request \
             ended: {said:?}"
        );
    }

    /// Goal prose stage 4: **an event stream is answered `200
    /// text/event-stream`**, written by this door and not by the program that
    /// asked for one.
    ///
    /// The head is asserted line by line because not one of them is optional:
    /// the status the protocol fixes, the media type without which a client is
    /// not reading events at all, and
    /// [`nvs_runtime::sse::DECLARED_HEADERS`] — one instruction to a cache and
    /// one to a proxy, without which the stream arrives late or not at all.
    /// `hyper` writes a field name lower-cased, so the reading is taken that
    /// way.
    #[test]
    fn an_event_stream_is_answered_two_hundred_with_the_event_stream_media_type() {
        fn say_it_opened(_conn: &mut Ctx) -> String {
            "opened".to_owned()
        }

        let seen = upgrade_once(
            move || {
                upgrade_leaving(
                    Door::Sse,
                    String::new(),
                    Rc::new(RefCell::new(Vec::new())),
                    say_it_opened,
                )
            },
            "/live",
            Door::Sse,
        );
        let head = seen.to_ascii_lowercase();

        assert!(
            seen.starts_with("HTTP/1.1 200 OK"),
            "an event stream was answered something other than the status the \
             protocol fixes for it: {seen}"
        );
        assert!(
            head.contains("content-type: text/event-stream"),
            "the response a client is to read events from did not say they \
             were events: {seen}"
        );
        assert!(
            head.contains("cache-control: no-cache, no-transform")
                && head.contains("x-accel-buffering: no"),
            "the head went out without what makes the stream arrive: {seen}"
        );
    }

    /// A response wait short enough to be a test's running time and long enough
    /// that a scheduling delay is not the reason a case passed.
    const SHORT_WRITE_IDLE: Duration = Duration::from_millis(400);

    /// How long the idle stream below stays open: several beats derived from
    /// [`SHORT_WRITE_IDLE`], so the claim is that the wait is outlived over and
    /// over rather than survived once.
    const STAYS_OPEN: Duration = Duration::from_millis(1_400);

    /// A connection isolate that opens an event stream and sends nothing at
    /// all, which is the ordinary state of one rather than a fault.
    fn say_nothing_for_a_while(_conn: &mut Ctx) -> String {
        let _ = nvs_host::sleep(STAYS_OPEN);
        "idled".to_owned()
    }

    /// `rule:concurrency/connection-bounds-are-finite` on the door that has no
    /// frames: **an event stream that sends nothing outlives the wait that
    /// would otherwise close it**.
    ///
    /// Without the keep-alive this is the case that fails by the peer's
    /// connection being closed mid-body — `write_idle` bounds the response
    /// phase, an event stream is a response being written, and a stream saying
    /// nothing is what SSE is for. The reading is taken twice over: the body
    /// ends with its terminating chunk, which it cannot do on a connection that
    /// was closed under it, and the comment lines
    /// [`nvs_runtime::sse::KEEPALIVE`] are there to say what moved the byte.
    ///
    /// **The count is the claim**, and it is derived rather than picked: enough
    /// beats to cover [`SHORT_WRITE_IDLE`] and one more is a stream that was
    /// still being written past the instant the wait would have closed it.
    /// [`STAYS_OPEN`] buys several times that, so what a loaded machine can
    /// cost this case is beats it does not need.
    #[test]
    fn an_idle_event_stream_outlives_the_write_idle_wait() {
        let seen = upgrade_once_under(
            Waits {
                write_idle: SHORT_WRITE_IDLE,
                ..Waits::default()
            },
            move || {
                upgrade_leaving(
                    Door::Sse,
                    String::new(),
                    Rc::new(RefCell::new(Vec::new())),
                    say_nothing_for_a_while,
                )
            },
            "/live",
            Door::Sse,
        );

        let beat = crate::bounds::heartbeat(SHORT_WRITE_IDLE);
        let past_the_wait = usize::try_from(SHORT_WRITE_IDLE.as_millis() / beat.as_millis())
            .expect("the beats inside one wait are countable")
            + 1;
        let keepalives = seen
            .matches(
                std::str::from_utf8(nvs_runtime::sse::KEEPALIVE).expect("a comment line is text"),
            )
            .count();
        assert!(
            keepalives >= past_the_wait,
            "a stream idle for {STAYS_OPEN:?} wrote {keepalives} keep-alive(s) \
             at {beat:?}, which does not reach past the {SHORT_WRITE_IDLE:?} \
             wait that closes one: {seen:?}"
        );
    }

    /// `rule:concurrency/two-doors-one-isolate`'s hand-over at the end it
    /// exists for: **what the connection isolate sends is this response's
    /// body**.
    ///
    /// Two readings, because [`nvs_host::Isolate::over_event_stream`] is one
    /// hand-over carrying both. The isolate holds a writing half at all, which
    /// is what `Core\Sse->send` reaches for and what puts its bytes on this
    /// wire; and its context is marked as writing an event stream, which is the
    /// only thing `Core\Sse::current` can answer inside a door that was handed
    /// no peer. Neither could have arrived by inheritance — the isolate is a
    /// root with no request in front of it, which the case beside this one is
    /// the reading of.
    #[test]
    fn what_the_connection_isolate_sends_reaches_the_peer_as_this_responses_body() {
        fn send_one_event(conn: &mut Ctx) -> String {
            let marked = conn.has_event_stream();
            let framed = nvs_runtime::sse::Event::carrying(b"through the body")
                .frame()
                .expect("a payload with nothing in it to refuse");
            conn.body_stream()
                .expect("an event stream's isolate was handed no body")
                .send(framed)
                .expect("the first chunk goes into an empty cell");
            format!("sent, marked {marked}")
        }

        let said = Rc::new(RefCell::new(Vec::new()));
        let handler_said = Rc::clone(&said);
        let seen = upgrade_once(
            move || upgrade_leaving(Door::Sse, String::new(), handler_said, send_one_event),
            "/live",
            Door::Sse,
        );

        let body = seen
            .split_once("\r\n\r\n")
            .expect("the response carried no head")
            .1;
        assert!(
            body.contains("data: through the body"),
            "what the connection isolate sent was not the body of the response \
             the request was answered with: {seen}"
        );
        let said = said.borrow();
        assert_eq!(
            said.len(),
            2,
            "one of the two isolates did not run: {said:?}"
        );
        assert_eq!(
            said[1], "connection sent, marked true",
            "the event stream's isolate was handed a body it was not told the \
             meaning of: {said:?}"
        );
    }

    /// [`the_upgrading_requests_arena_is_released_while_the_connection_is_open`]
    /// for the event-stream door, where the ordering is tighter and the claim is the same:
    /// `rule:concurrency/a-connection-is-a-root-isolate`'s "the request that
    /// upgraded it ends" holds for an isolate started **inside** the request's
    /// own future, a slice after that request was joined rather than after
    /// `hyper` stopped framing.
    ///
    /// This door is the one where the ordering could plausibly have gone the
    /// other way — an event stream waits for no socket, so nothing but the rule
    /// stops the isolate being started while the request that asked for it is
    /// still live. The two mebibytes on that request's carrier are what says it
    /// was not.
    #[test]
    fn the_upgrading_requests_arena_is_released_before_the_streams_isolate_starts() {
        let said = Rc::new(RefCell::new(Vec::new()));
        let handler_said = Rc::clone(&said);
        let seen = upgrade_once(
            move || {
                upgrade_leaving(
                    Door::Sse,
                    format!("q={}", "x".repeat(CARRIED)),
                    handler_said,
                    say_the_balance,
                )
            },
            "/live",
            Door::Sse,
        );

        assert!(
            seen.starts_with("HTTP/1.1 200 OK"),
            "the request that opened the stream did not reach its own end: {seen}"
        );
        let said = said.borrow();
        assert_eq!(
            said.len(),
            2,
            "one of the two isolates did not run: {said:?}"
        );
        let peak = balance(&said[0], "request ");
        let open = balance(&said[1], "connection ");
        assert!(
            peak - open >= CARRIED.cast_signed() - CONNECTIONS_OWN,
            "the upgrading request's arena was still held while the event \
             stream's isolate ran: {peak} bytes live under the request, {open} \
             under the connection, and the query alone is {CARRIED}"
        );
    }

    /// `rule:concurrency/two-doors-one-isolate`'s
    /// two cells, filled by one request: a program that asked for a socket
    /// *and* an event stream asked for two responses where the connection has
    /// one, and [`serve_connection`] refuses it rather than picking.
    ///
    /// `nvs_runtime::SseSlot::fill` is where that reading is recorded — neither
    /// cell can see the other, so the contradiction is decided where the
    /// response is written — and this is it decided. The assertion is on both
    /// halves of the refusal: the peer gets the `500` and **not** the answer the
    /// request wrote for itself, and neither prepared isolate runs. What the
    /// dropped upgrades' arguments cost is `nvs_runtime::Upgrade`'s,
    /// and the valgrind leg is what reads that.
    #[test]
    fn a_request_that_asks_for_both_hand_overs_is_refused() {
        fn never_reached(_conn: &mut Ctx) -> String {
            "opened".to_owned()
        }

        let said = Rc::new(RefCell::new(Vec::new()));
        let handler_said = Rc::clone(&said);
        let seen = upgrade_once(
            move || upgrade_leaving(Door::Both, String::new(), handler_said, never_reached),
            "/two",
            Door::Both,
        );
        assert!(
            seen.contains("500 Internal Server Error") && !seen.contains("/two both"),
            "a request that filled both cells was answered as though one of \
             them had been honoured: {seen}"
        );

        let said = said.borrow();
        assert_eq!(
            said.len(),
            1,
            "a connection isolate was started for a request that asked for two \
             of them: {said:?}"
        );
    }

    /// The handler `rule:http-server/trusted-proxies-is-empty-and-empty-reads-nothing`'s case answers with: the walk's two answers put
    /// on the carrier exactly as `nvs-cli`'s door puts them there, and a program
    /// that says them back.
    ///
    /// It reads nothing off the request itself — not even the headers the walk
    /// decided from — so what the assertion sees is the walk's answer and could
    /// not be a header echoed back under another name.
    fn echo_the_peer() -> Rc<impl Fn(Request<Incoming>, Origin, &Record) -> Reply> {
        Rc::new(|_request: Request<Incoming>, origin: Origin, _: &Record| {
            let mut inbound = nvs_runtime::Inbound::new("GET", "/", "");
            inbound.set_peer(origin.client(), origin.scheme());
            let program: Program = Box::new(move |child: &mut Ctx, _args| {
                let said = {
                    let inbound = child
                        .inbound()
                        .expect("the isolate ran with no request in front of it");
                    format!(
                        "{} {:?}",
                        inbound
                            .client()
                            .map_or_else(|| "none".to_owned(), |ip| ip.to_string()),
                        inbound.scheme()
                    )
                };
                child.write_output(said.as_bytes()).expect("a buffer");
                Value::null()
            });
            Reply::run(Isolate::new(program, Value::null(), Output::Capture).answering(inbound))
        })
    }

    /// The request that claims to have been forwarded, which is the only
    /// request either half below sends: what changes between them is who this
    /// server was told to believe.
    fn claiming_to_be_forwarded(addr: std::net::SocketAddr) -> std::thread::JoinHandle<String> {
        std::thread::spawn(move || {
            let mut socket = TcpStream::connect(addr).expect("the loopback refused a connection");
            socket
                .write_all(
                    b"GET / HTTP/1.1\r\nHost: localhost\r\nX-Forwarded-For: 203.0.113.9\r\n\
                      X-Forwarded-Proto: https\r\nConnection: close\r\n\r\n",
                )
                .expect("the write failed");
            let mut answer = String::new();
            socket
                .read_to_string(&mut answer)
                .expect("the response could not be read");
            answer
        })
    }

    /// `rule:http-server/trusted-proxies-is-empty-and-empty-reads-nothing`'s answer reaches the program, and it is the *walk's* answer:
    /// `nvs_runtime::Inbound` carries the client address and the effective
    /// scheme, which is what `Core\Request::clientIp()` and `::scheme()` read.
    ///
    /// Asserted from both sides of the trust decision with **one request**, so
    /// the case is about who was allowed to speak for the peer rather than
    /// about a header being parsed. With nothing configured the two forwarded
    /// lines are inert and the carrier says the socket's own peer over
    /// plaintext; with the loopback trusted the same lines are the answer. A
    /// carrier that stored what arrived rather than what the walk decided would
    /// print the same string for both halves.
    #[test]
    fn the_walks_answer_reaches_the_program_on_the_carrier() {
        let listener = NvsListener::bind("127.0.0.1:0".parse().expect("a literal address"))
            .expect("the OS refused a port");
        let addr = listener
            .local_addr()
            .expect("a bound listener had no address");
        let answer = served_under(
            listener,
            &echo_the_peer(),
            claiming_to_be_forwarded(addr),
            wide_open(),
        );
        assert!(
            answer.ends_with("127.0.0.1 Http"),
            "an untrusted peer speaks only for itself: {answer}"
        );

        let listener = NvsListener::bind("127.0.0.1:0".parse().expect("a literal address"))
            .expect("the OS refused a port");
        let addr = listener
            .local_addr()
            .expect("a bound listener had no address");
        let (trusted, rejected) = Trusted::of(&["127.0.0.1/32".to_owned()]);
        assert!(
            rejected.is_empty(),
            "the fixture named no network: {rejected:?}"
        );
        let behind_a_proxy = Serving::new(
            Arc::new(Admission::new(&Ceiling::of(&Capacity {
                configured: 10_000,
                per_request: None,
                budget: None,
            }))),
            Arc::new(Secure::default()),
            Arc::new(trusted),
            Arc::new(Cors::default()),
            Arc::default(),
        );
        let answer = served_under(
            listener,
            &echo_the_peer(),
            claiming_to_be_forwarded(addr),
            behind_a_proxy,
        );
        assert!(
            answer.ends_with("203.0.113.9 Https"),
            "a trusted proxy states both facts, and both reach the carrier: {answer}"
        );
    }

    /// The two field lines the carrier cases below arrive with, so that what
    /// differs between them is the trust directive and never the request.
    fn a_forwarded_request() -> hyper::HeaderMap {
        let mut headers = hyper::HeaderMap::new();
        headers.append(
            HeaderName::from_static("x-forwarded-for"),
            HeaderValue::from_static("203.0.113.9"),
        );
        headers.append(
            HeaderName::from_static("x-forwarded-proto"),
            HeaderValue::from_static("https"),
        );
        headers
    }

    /// What `rule:http-server/trusted-proxies-is-empty-and-empty-reads-nothing` decided is what the carrier holds: with the
    /// loopback written into `trusted_proxies`, both facts the proxy stated
    /// reach `nvs_runtime::Inbound`, which is where `Core\Request::clientIp()`
    /// and `::scheme()` read them.
    ///
    /// Asserted at the seam itself — the two lines [`echo_the_peer`] and
    /// `nvs-cli`'s door both write — rather than through a socket, so a carrier
    /// that stored the peer or the connection's own scheme fails here with no
    /// listener, thread or program standing between the walk and the answer.
    #[test]
    fn the_forwarded_walks_answer_is_set_on_the_inbound() {
        let (trusted, rejected) = Trusted::of(&["127.0.0.1/32".to_owned()]);
        assert!(
            rejected.is_empty(),
            "the fixture named no network: {rejected:?}"
        );
        let origin = crate::forwarded::walk(
            Arrival::Tcp("127.0.0.1".parse().expect("a literal address")),
            &trusted,
            &a_forwarded_request(),
        )
        .expect("a chain of one readable address");

        let mut inbound = nvs_runtime::Inbound::new("GET", "/", "");
        inbound.set_peer(origin.client(), origin.scheme());

        assert_eq!(
            inbound.client(),
            Some("203.0.113.9".parse().expect("a literal address")),
            "a trusted proxy states the client address, and the carrier holds it"
        );
        assert_eq!(
            inbound.scheme(),
            Scheme::Https,
            "the same proxy states the scheme, and one walk answered both"
        );
    }

    /// The other side of that decision, in the two spellings that reach it: a
    /// `trusted_proxies` that is empty, and one that names a network this peer
    /// is not in. Both leave the carrier holding the socket's own peer over
    /// plaintext, with the forwarded lines present and unread.
    ///
    /// They are asserted together because the walk answers them on one branch
    /// while the rule keeps them apart — empty means the headers are never
    /// parsed, an untrusted peer means they are ignored silently — so a change
    /// that turned either into a refusal, or that read one of them, has to fail
    /// something. Nothing here is a `400`: the value was never about to be used.
    #[test]
    fn an_untrusted_peers_forwarded_header_does_not_reach_the_carrier() {
        let peer: std::net::IpAddr = "127.0.0.1".parse().expect("a literal address");
        let (elsewhere, rejected) = Trusted::of(&["10.0.0.0/8".to_owned()]);
        assert!(
            rejected.is_empty(),
            "the fixture named no network: {rejected:?}"
        );

        for (directive, trusted) in [
            ("empty", Trusted::none()),
            ("naming a network this peer is not in", elsewhere),
        ] {
            let origin =
                crate::forwarded::walk(Arrival::Tcp(peer), &trusted, &a_forwarded_request())
                    .expect("a chain that is never read cannot refuse");

            let mut inbound = nvs_runtime::Inbound::new("GET", "/", "");
            inbound.set_peer(origin.client(), origin.scheme());

            assert_eq!(
                inbound.client(),
                Some(peer),
                "with trusted_proxies {directive}, the client is the socket peer"
            );
            assert_eq!(
                inbound.scheme(),
                Scheme::Http,
                "with trusted_proxies {directive}, X-Forwarded-Proto states nothing"
            );
        }
    }

    /// The isolate the two body cases answer with: a handler that splits the
    /// arrived body the way `nvs-cli`'s door does, and a program that pulls it
    /// to its end off its own context.
    ///
    /// It says the bytes rather than a length, so that a case asserting them is
    /// asserting order and completeness together — a supplier that dropped a
    /// chunk or answered one twice would still report a plausible count.
    fn echo_the_body() -> Rc<impl Fn(Request<Incoming>, Origin, &Record) -> Reply> {
        Rc::new(|request: Request<Incoming>, _origin: Origin, _: &Record| {
            let mut inbound = nvs_runtime::Inbound::new(
                request.method().as_str(),
                request.uri().path(),
                request.uri().query().unwrap_or(""),
            );
            let (head, incoming) = request.into_parts();
            let supply = match crate::body::of(
                &head.headers,
                incoming,
                nvs_config::defaults::LIMITS_UPLOAD_TOTAL,
            ) {
                crate::body::Arrived::Streaming(supply, pull) => {
                    inbound.set_body(pull);
                    Some(supply)
                }
                crate::body::Arrived::Absent | crate::body::Arrived::TooLarge => None,
            };
            let program: Program = Box::new(move |child: &mut Ctx, _args| {
                let mut said = String::new();
                {
                    let inbound = child
                        .inbound_mut()
                        .expect("the isolate ran with no request in front of it");
                    match inbound.body() {
                        None => said.push_str("no body"),
                        Some(body) => {
                            said.push_str("body=");
                            loop {
                                match body.next_chunk() {
                                    Ok(Some(chunk)) => {
                                        said.push_str(&String::from_utf8_lossy(chunk));
                                    }
                                    Ok(None) => break,
                                    Err(message) => {
                                        said = format!("failed: {message}");
                                        break;
                                    }
                                }
                            }
                        }
                    }
                }
                child.write_output(said.as_bytes()).expect("a buffer");
                Value::null()
            });
            Reply::Run(
                Isolate::new(program, Value::null(), Output::Capture).answering(inbound),
                supply,
                None,
            )
        })
    }

    /// A handler whose program answers `ok` and never reads the body it was
    /// given, which is the program `rule:http-server/a-response-is-not-lost-to-an-unread-body` is about.
    fn ignore_the_body() -> Rc<impl Fn(Request<Incoming>, Origin, &Record) -> Reply> {
        Rc::new(|request: Request<Incoming>, _origin: Origin, _: &Record| {
            let (inbound, supply) = carrying(request);
            let program: Program = Box::new(|child: &mut Ctx, _args| {
                child.write_output(b"ok").expect("a buffer");
                Value::null()
            });
            Reply::Run(
                Isolate::new(program, Value::null(), Output::Capture).answering(inbound),
                supply,
                None,
            )
        })
    }

    /// Writes `request` down one socket from a client that reads nothing until
    /// all of it is written, then reads until the server closes, and answers
    /// what it read. A failed write or read is in the answer, so a reset is a
    /// message the case prints and not a panic in the client thread.
    fn written_whole_then_read(addr: std::net::SocketAddr, request: Vec<u8>) -> String {
        let mut socket = TcpStream::connect(addr).expect("the loopback refused a connection");
        socket
            .set_read_timeout(Some(CLIENT_PATIENCE))
            .expect("a read timeout");
        let mut answer = String::new();
        if let Err(failed) = socket.write_all(&request) {
            answer.push_str(&format!("[the write failed: {failed}]"));
        }
        let mut read = Vec::new();
        if let Err(failed) = socket.read_to_end(&mut read) {
            answer.push_str(&format!("[the read failed: {failed}]"));
        }
        answer.insert_str(0, &String::from_utf8_lossy(&read));
        answer
    }

    /// A POST whose program never reads its body is still answered, and the
    /// connection ends with a close and not a reset.
    ///
    /// The client is the hardest one for the server: it writes the whole
    /// 4 MiB body and a request behind it before it reads anything, so most of
    /// the body is still unread in the server's socket when the response is
    /// written. A socket closed with bytes unread in it is reset, and on the
    /// loopback the reset takes the response the client has not read yet.
    /// `hyper` stops reading a body nobody wants and closes the connection, so
    /// the pipelined `GET` is not answered.
    ///
    /// The control row is the same pair with an empty POST body, which leaves
    /// nothing unread: both requests are answered, so the case counts
    /// responses.
    #[test]
    fn a_post_whose_body_is_never_read_is_still_answered() {
        const UNREAD: usize = 4 << 20;
        let behind = b"GET / HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n";
        for (length, answered) in [(0, 2), (UNREAD, 1)] {
            let listener = NvsListener::bind("127.0.0.1:0".parse().expect("a literal address"))
                .expect("the OS refused a port");
            let addr = listener
                .local_addr()
                .expect("a bound listener had no address");
            let mut request =
                format!("POST / HTTP/1.1\r\nHost: localhost\r\nContent-Length: {length}\r\n\r\n")
                    .into_bytes();
            request.resize(request.len() + length, b'a');
            request.extend_from_slice(behind);
            let client = std::thread::spawn(move || written_whole_then_read(addr, request));
            let answer = served_by(listener, &ignore_the_body(), client);
            assert_eq!(
                answer.matches("HTTP/1.1 200 OK\r\n").count(),
                answered,
                "a {length}-byte unread body: {answer}"
            );
            assert!(
                answer.ends_with("ok") && !answer.contains("[the"),
                "a {length}-byte unread body did not end in a clean close: {answer}"
            );
        }
    }

    /// `rule:http-server/a-request-head-has-at-most-100-header-lines`: a head
    /// with [`MAX_HEADER_LINES`] lines, `Host` among them, is answered, and one
    /// more line is `431` and a close.
    #[test]
    fn a_request_head_is_answered_up_to_its_header_line_limit() {
        for (lines, status) in [
            (MAX_HEADER_LINES, "HTTP/1.1 200 OK\r\n"),
            (
                MAX_HEADER_LINES + 1,
                "HTTP/1.1 431 Request Header Fields Too Large\r\n",
            ),
        ] {
            let listener = NvsListener::bind("127.0.0.1:0".parse().expect("a literal address"))
                .expect("the OS refused a port");
            let addr = listener
                .local_addr()
                .expect("a bound listener had no address");
            let mut request =
                String::from("GET / HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n");
            for line in 2..lines {
                request.push_str(&format!("X-Line-{line}: v\r\n"));
            }
            request.push_str("\r\n");
            let client =
                std::thread::spawn(move || written_whole_then_read(addr, request.into_bytes()));
            let answer = served_by(listener, &ignore_the_body(), client);
            assert!(
                answer.starts_with(status),
                "a head of {lines} header lines: {answer}"
            );
        }
    }

    /// What a client reads back for a chunked `POST` whose body is `chunked`,
    /// already framed, answered by a program that reads the body to its end.
    /// The client reads until the server closes, so an answer that ends at
    /// all is a connection that closed.
    fn answer_to_a_chunked_body(chunked: &[u8]) -> String {
        let listener = NvsListener::bind("127.0.0.1:0".parse().expect("a literal address"))
            .expect("the OS refused a port");
        let addr = listener
            .local_addr()
            .expect("a bound listener had no address");
        let mut request =
            b"POST / HTTP/1.1\r\nHost: localhost\r\nTransfer-Encoding: chunked\r\n\r\n".to_vec();
        request.extend_from_slice(chunked);
        let client = std::thread::spawn(move || written_whole_then_read(addr, request));
        served_by(listener, &echo_the_body(), client)
    }

    /// Asserts that `accepted` is answered with its body and that `over`,
    /// one byte or one digit past the same limit, is refused with `refused`.
    /// Both connections close, with nothing failed on the client's side.
    fn a_chunked_limit_holds(limit: &str, accepted: &[u8], over: &[u8], refused: &str) {
        let answer = answer_to_a_chunked_body(accepted);
        assert!(
            answer.starts_with("HTTP/1.1 200 OK\r\n") && answer.ends_with("body=hello"),
            "a body at {limit} was not answered: {answer}"
        );
        let answer = answer_to_a_chunked_body(over);
        assert!(
            answer.starts_with(refused) && !answer.contains("[the"),
            "a body one past {limit} was not refused with a clean close: {answer}"
        );
    }

    /// `hyper` counts the bytes of every chunk extension in a body, after
    /// each chunk's first `;`, and refuses the body at 16 KiB of them. So
    /// 16,383 bytes are accepted and 16,384 refused.
    #[test]
    fn a_chunk_extension_past_its_limit_is_refused_and_closes() {
        const LIMIT: usize = 16 * 1024;
        let with_extension = |bytes: usize| {
            let mut body = b"5;".to_vec();
            body.resize(body.len() + bytes, b'e');
            body.extend_from_slice(b"\r\nhello\r\n0\r\n\r\n");
            body
        };
        a_chunked_limit_holds(
            "16,383 extension bytes",
            &with_extension(LIMIT - 1),
            &with_extension(LIMIT),
            "HTTP/1.1 400 Bad Request\r\n",
        );
    }

    /// `hyper` keeps a body's trailers and refuses them at 16 KiB, counting
    /// every byte after the last chunk, the closing blank line included. So
    /// 16,383 bytes are accepted and 16,384 refused.
    #[test]
    fn trailers_past_their_limit_are_refused_and_close() {
        const LIMIT: usize = 16 * 1024;
        let with_trailers = |bytes: usize| {
            let mut body = b"5\r\nhello\r\n0\r\nX-Trailer: ".to_vec();
            let start = b"X-Trailer: ".len();
            let pad = bytes
                .checked_sub(start + 4)
                .expect("a trailer block shorter than its own name");
            body.resize(body.len() + pad, b't');
            body.extend_from_slice(b"\r\n\r\n");
            body
        };
        a_chunked_limit_holds(
            "16,383 trailer bytes",
            &with_trailers(LIMIT - 1),
            &with_trailers(LIMIT),
            "HTTP/1.1 400 Bad Request\r\n",
        );
    }

    /// A chunk size is a number of up to 64 bits, so `hyper` refuses a size
    /// line of 17 significant hex digits. Leading zeros add no value, and
    /// `hyper` reads them a byte at a time without keeping them, so a size
    /// line of a thousand zeros and a `5` is accepted.
    #[test]
    fn a_chunk_size_line_past_its_limit_is_refused_and_closes() {
        let mut accepted = vec![b'0'; 1000];
        accepted.extend_from_slice(b"5\r\nhello\r\n0\r\n\r\n");
        a_chunked_limit_holds(
            "sixteen significant hex digits",
            &accepted,
            b"10000000000000000\r\nhello\r\n0\r\n\r\n",
            "HTTP/1.1 400 Bad Request\r\n",
        );
    }

    /// A request head of exactly `length` bytes: a `GET` whose last header
    /// pads it out. `close` adds `Connection: close`.
    fn a_head_of(length: usize, close: bool) -> Vec<u8> {
        let start = if close {
            "GET / HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\nX-Pad: "
        } else {
            "GET / HTTP/1.1\r\nHost: localhost\r\nX-Pad: "
        };
        let mut head = start.as_bytes().to_vec();
        let pad = length
            .checked_sub(head.len() + 4)
            .expect("a head shorter than its own request line");
        head.resize(head.len() + pad, b'p');
        head.extend_from_slice(b"\r\n\r\n");
        assert_eq!(head.len(), length);
        head
    }

    /// Reads one whole response off a keep-alive connection: its head, then
    /// the `Content-Length` bytes or the chunks it states.
    fn one_response(socket: &mut TcpStream) -> String {
        let mut read = Vec::new();
        let mut byte = [0_u8; 1];
        let complete = |read: &[u8]| {
            let Some(end) = read.windows(4).position(|w| w == b"\r\n\r\n") else {
                return false;
            };
            let head = String::from_utf8_lossy(&read[..end]).to_ascii_lowercase();
            let body = &read[end + 4..];
            match head
                .lines()
                .find_map(|line| line.strip_prefix("content-length: "))
            {
                Some(length) => body.len() >= length.trim().parse::<usize>().expect("a length"),
                None => body.ends_with(b"0\r\n\r\n"),
            }
        };
        while !complete(&read) {
            match std::io::Read::read(socket, &mut byte) {
                Ok(1) => read.push(byte[0]),
                other => panic!(
                    "the response ended early ({other:?}): {}",
                    String::from_utf8_lossy(&read)
                ),
            }
        }
        String::from_utf8_lossy(&read).into_owned()
    }

    /// What the serving core's thread holds now, read by the probe task
    /// [`measured_while_served`] runs beside the accept loop.
    fn probed(probe: std::net::SocketAddr) -> isize {
        let mut socket = TcpStream::connect(probe).expect("the loopback refused the probe");
        socket.write_all(b"r").expect("the probe's write");
        let mut said = String::new();
        std::io::Read::read_to_string(&mut socket, &mut said).expect("the probe's read");
        said.trim().parse().expect("the probe answered a number")
    }

    /// Runs an accept loop for `connections` connections and, beside it on the
    /// same core, a probe task. Each connection to the probe that sends `r` is
    /// answered with `thread_live_bytes()` on the serving core; one that sends
    /// `q` ends the probe. The client gets the server's and the probe's
    /// addresses.
    fn measured_while_served<H>(
        handler: &Rc<H>,
        connections: usize,
        client: impl FnOnce(std::net::SocketAddr, std::net::SocketAddr) -> String + Send + 'static,
    ) -> String
    where
        H: Fn(Request<Incoming>, Origin, &Record) -> Reply + 'static,
    {
        let any = "127.0.0.1:0".parse().expect("a literal address");
        let mut listener = NvsListener::bind(any).expect("the OS refused a port");
        let mut probe = NvsListener::bind(any).expect("the OS refused a port");
        let addr = listener
            .local_addr()
            .expect("a bound listener had no address");
        let probe_addr = probe.local_addr().expect("a bound listener had no address");
        let client = std::thread::spawn(move || client(addr, probe_addr));
        let handler = Rc::clone(handler);
        let serving = wide_open();
        let mut sched = nvs_host::Scheduler::new();
        let _installed =
            nvs_host::reactor::install(nvs_host::Reactor::new().expect("the OS refused a poll"));
        sched.spawn(Ctx::new(OutputSink::Sink), TaskRoot::Request, move |_ctx| {
            let mut accepted = 0_usize;
            serve_on_this_core(
                &mut listener,
                &handler,
                Waits::default(),
                &serving,
                &Draining::detached(),
                |_note| {},
                move || {
                    accepted += 1;
                    if accepted < connections {
                        ControlFlow::Continue(())
                    } else {
                        ControlFlow::Break(())
                    }
                },
            )
            .expect("the accept loop failed");
        });
        sched.spawn(Ctx::new(OutputSink::Sink), TaskRoot::Request, move |_ctx| {
            loop {
                let (mut stream, _) = probe.accept().expect("the probe's accept");
                let mut asked = [0_u8; 1];
                let mut got = 0;
                while got == 0 {
                    got = std::io::Read::read(&mut stream, &mut asked).expect("the probe's read");
                }
                if asked[0] == b'q' {
                    return;
                }
                let held = nvs_runtime::budget::thread_live_bytes();
                stream
                    .write_all(held.to_string().as_bytes())
                    .expect("the probe's write");
            }
        });
        nvs_host::run_until_idle(&mut sched).expect("the loop failed");
        client.join().expect("the client thread panicked")
    }

    /// What one connection holds, measured on its core at three points. Each
    /// figure is the core's balance less its balance before any connection.
    ///
    /// The mid-head figure is what bounds the memory a client can hold with an
    /// unfinished head: `hyper`'s read buffer is capped at [`MAX_HEAD_BYTES`],
    /// so it is at most that plus the connection's own overhead.
    #[test]
    fn a_connection_holds_its_read_buffer_as_measured() {
        let said = measured_while_served(&ignore_the_body(), 4, |addr, probe| {
            let base = probed(probe);
            let mut small = TcpStream::connect(addr).expect("the loopback refused a connection");
            small
                .set_read_timeout(Some(CLIENT_PATIENCE))
                .expect("a read timeout");
            small
                .write_all(b"GET / HTTP/1.1\r\nHost: localhost\r\n\r\n")
                .expect("the small request's write");
            let answer = one_response(&mut small);
            assert!(answer.starts_with("HTTP/1.1 200 OK\r\n"), "{answer}");
            let idle = probed(probe) - base;
            let mut unfinished =
                TcpStream::connect(addr).expect("the loopback refused a connection");
            unfinished
                .set_read_timeout(Some(CLIENT_PATIENCE))
                .expect("a read timeout");
            let mut head = a_head_of(MAX_HEAD_BYTES + 4, false);
            head.truncate(MAX_HEAD_BYTES - 1);
            unfinished
                .write_all(&head)
                .expect("the unfinished head's write");
            // The server reads the head as the socket says it is readable, so
            // the probe is asked until the bytes are on the core.
            let mut mid = probed(probe) - base;
            for _ in 0..10_000 {
                if mid >= idle + isize::try_from(MAX_HEAD_BYTES).expect("a small constant") - 1 {
                    break;
                }
                mid = probed(probe) - base;
            }
            unfinished
                .shutdown(std::net::Shutdown::Write)
                .expect("the unfinished head's shutdown");
            let mut rest = Vec::new();
            let _ = std::io::Read::read_to_end(&mut unfinished, &mut rest);
            drop(unfinished);
            let mut large = TcpStream::connect(addr).expect("the loopback refused a connection");
            large
                .set_read_timeout(Some(CLIENT_PATIENCE))
                .expect("a read timeout");
            large
                .write_all(&a_head_of(MAX_HEAD_BYTES - 1024, false))
                .expect("the large head's write");
            let answer = one_response(&mut large);
            assert!(answer.starts_with("HTTP/1.1 200 OK\r\n"), "{answer}");
            let after = probed(probe) - base;
            drop(small);
            drop(large);
            end_the_loop(addr);
            let mut quit = TcpStream::connect(probe).expect("the loopback refused the probe");
            quit.write_all(b"q").expect("the probe's quit");
            format!("idle={idle} mid={mid} after={after}")
        });
        let figure = |name: &str| -> isize {
            said.split_whitespace()
                .find_map(|word| word.strip_prefix(&format!("{name}=")))
                .and_then(|n| n.parse().ok())
                .unwrap_or_else(|| panic!("no {name} in {said}"))
        };
        let (idle, mid, after) = (figure("idle"), figure("mid"), figure("after"));
        let bound =
            isize::try_from(2 * MAX_HEAD_BYTES + CONNECTION_OVERHEAD).expect("a small constant");
        assert!(
            idle <= isize::try_from(CONNECTION_OVERHEAD).expect("a small constant"),
            "an idle connection held more than its overhead: {said}"
        );
        assert!(
            mid - idle <= bound,
            "an unfinished head held more than twice its buffer limit and an overhead: {said}"
        );
        assert!(
            after - idle <= bound,
            "an idle connection after a large head held more than twice its buffer limit and an overhead: {said}"
        );
    }

    /// What a connection holds beside its read buffer, with room for the
    /// difference between platforms. The run on Windows measured 24,292 bytes
    /// for an idle connection after a small request.
    const CONNECTION_OVERHEAD: usize = 64 * 1024;

    /// `rule:http-server/a-request-head-has-at-most-100-header-lines`'s byte
    /// limit: a head of exactly [`MAX_HEAD_BYTES`] is answered, and one byte
    /// more is `431` and a close.
    #[test]
    fn a_head_one_byte_over_its_byte_limit_is_a_431_that_closes() {
        for (length, status) in [
            (MAX_HEAD_BYTES, "HTTP/1.1 200 OK\r\n"),
            (
                MAX_HEAD_BYTES + 1,
                "HTTP/1.1 431 Request Header Fields Too Large\r\n",
            ),
        ] {
            let listener = NvsListener::bind("127.0.0.1:0".parse().expect("a literal address"))
                .expect("the OS refused a port");
            let addr = listener
                .local_addr()
                .expect("a bound listener had no address");
            let head = a_head_of(length, true);
            let client = std::thread::spawn(move || written_whole_then_read(addr, head));
            let answer = served_by(listener, &ignore_the_body(), client);
            assert!(
                answer.starts_with(status) && !answer.contains("[the read failed"),
                "a head of {length} bytes: {answer}"
            );
        }
    }

    /// A request line whose target is one byte past [`MAX_URI_BYTES`] is
    /// refused and the connection is closed. One at the limit is answered.
    #[test]
    fn a_request_line_over_the_uri_limit_is_refused_and_closes() {
        for (length, status) in [
            (MAX_URI_BYTES, "HTTP/1.1 200 OK\r\n"),
            (MAX_URI_BYTES + 1, "HTTP/1.1 414 URI Too Long\r\n"),
        ] {
            let listener = NvsListener::bind("127.0.0.1:0".parse().expect("a literal address"))
                .expect("the OS refused a port");
            let addr = listener
                .local_addr()
                .expect("a bound listener had no address");
            let mut target = String::from("/");
            target.push_str(&"u".repeat(length - 1));
            let request =
                format!("GET {target} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n");
            let client =
                std::thread::spawn(move || written_whole_then_read(addr, request.into_bytes()));
            let answer = served_by(listener, &ignore_the_body(), client);
            assert!(
                answer.starts_with(status) && !answer.contains("[the read failed"),
                "a target of {length} bytes: {answer}"
            );
        }
    }

    /// A body reaches the program in full, and the pull that read it parked.
    ///
    /// The pause between the two halves is the case rather than realism: the
    /// second half cannot be on the wire when the program asks for it, so the
    /// only way this answers at all is the shape `rule:http-server/request-body-and-upload-total-are-two-caps` and `rule:concurrency/one-future-per-connection`
    /// name together — the isolate parks on its own task, the connection's next
    /// read delivers, and the isolate is woken back. A supplier polled from
    /// inside the connection's own poll would deadlock here instead of
    /// answering late.
    #[test]
    fn a_request_body_crosses_to_the_isolate_in_full_across_a_park() {
        let listener = NvsListener::bind("127.0.0.1:0".parse().expect("a literal address"))
            .expect("the OS refused a port");
        let addr = listener
            .local_addr()
            .expect("a bound listener had no address");

        let client = std::thread::spawn(move || {
            let mut socket = TcpStream::connect(addr).expect("the loopback refused a connection");
            socket
                .write_all(
                    b"POST /upload HTTP/1.1\r\nHost: localhost\r\nContent-Length: 8\r\n\
                      Connection: close\r\n\r\nabcd",
                )
                .expect("the write failed");
            std::thread::sleep(Duration::from_millis(50));
            socket.write_all(b"efgh").expect("the second write failed");
            let mut answer = String::new();
            socket
                .read_to_string(&mut answer)
                .expect("the response could not be read");
            answer
        });

        let answer = served_by(listener, &echo_the_body(), client);
        assert!(
            answer.ends_with("body=abcdefgh"),
            "the body did not reach the program in full and in order: {answer}"
        );
    }

    /// HTTP-4's attack: a chunked body whose framing is wrong is the client's
    /// defect, so it answers `400` and closes, as a defect in the head does. On
    /// main the program's read failed and the answer was whatever it wrote,
    /// `200` here and a `500` for a program that threw.
    #[test]
    fn a_chunked_body_framed_wrong_is_a_400_that_closes() {
        for (technique, body) in [
            (
                "a chunk size line ended with a bare LF",
                &b"5\nhello\r\n0\r\n\r\n"[..],
            ),
            (
                "a chunk size that is not hexadecimal",
                b"zz\r\nhello\r\n0\r\n\r\n",
            ),
            (
                "chunk data longer than its size",
                b"2\r\nhello\r\n0\r\n\r\n",
            ),
        ] {
            let listener = NvsListener::bind("127.0.0.1:0".parse().expect("a literal address"))
                .expect("the OS refused a port");
            let addr = listener
                .local_addr()
                .expect("a bound listener had no address");
            let mut request = b"POST /upload HTTP/1.1\r\nHost: localhost\r\n\
                Transfer-Encoding: chunked\r\n\r\n"
                .to_vec();
            request.extend_from_slice(body);
            let client = std::thread::spawn(move || written_whole_then_read(addr, request));

            let answer = served_by(listener, &echo_the_body(), client);
            assert!(
                answer.starts_with("HTTP/1.1 400 "),
                "{technique}: a body framed wrong was not refused: {answer:?}"
            );
            assert!(
                answer.to_ascii_lowercase().contains("connection: close"),
                "{technique}: the connection stayed open: {answer:?}"
            );
            assert!(
                !answer.contains("failed:"),
                "{technique}: the program's answer was sent: {answer:?}"
            );
        }
    }

    /// The isolate the streaming cases answer with: a program that opens a
    /// response body stream, writes a chunk, waits for the other half of its
    /// **own** request body, and writes the last chunk before it ends.
    ///
    /// **The park in the middle is what makes the ordering a fact rather than a
    /// race.** The second half of the request body is not on the wire until the
    /// client has read the head, so a program that reaches its last chunk at
    /// all was still running when that head went out — asserted with no sleep
    /// and with nothing said about which task happened to run first.
    ///
    /// It opens the cell directly rather than through `Core\Response::startStream`
    /// for the reason every program in this module is a Rust closure: this
    /// crate compiles nothing. `nvs_stdlib::response`'s own cases are the
    /// member's half, and the `.nvst` corpus is the language's.
    fn stream_across_a_park() -> Rc<impl Fn(Request<Incoming>, Origin, &Record) -> Reply> {
        Rc::new(|request: Request<Incoming>, _origin: Origin, _: &Record| {
            let mut inbound = nvs_runtime::Inbound::new(
                request.method().as_str(),
                request.uri().path(),
                request.uri().query().unwrap_or(""),
            );
            let (head, incoming) = request.into_parts();
            let supply = match crate::body::of(
                &head.headers,
                incoming,
                nvs_config::defaults::LIMITS_UPLOAD_TOTAL,
            ) {
                crate::body::Arrived::Streaming(supply, pull) => {
                    inbound.set_body(pull);
                    Some(supply)
                }
                crate::body::Arrived::Absent | crate::body::Arrived::TooLarge => None,
            };
            let program: Program = Box::new(move |child: &mut Ctx, _args| {
                let cell = child
                    .inbound()
                    .and_then(nvs_runtime::Inbound::response_stream_slot)
                    .cloned()
                    .expect("a served request was offered no response-stream cell");
                let emit = cell
                    .open("text/csv", Some(201), Vec::new(), None)
                    .expect("the first stream on a request opens");
                child.set_body_stream(emit);
                child
                    .body_stream()
                    .expect("the writing half was just set")
                    .send(b"opened;".to_vec())
                    .expect("the first chunk goes into an empty cell");
                {
                    let inbound = child
                        .inbound_mut()
                        .expect("the isolate ran with no request in front of it");
                    if let Some(body) = inbound.body() {
                        while matches!(body.next_chunk(), Ok(Some(_))) {}
                    }
                }
                child
                    .body_stream()
                    .expect("the writing half is still there")
                    .send(b"closed".to_vec())
                    .expect("the last chunk reaches a connection that is still reading");
                Value::null()
            });
            Reply::Run(
                Isolate::new(program, Value::null(), Output::Capture).answering(inbound),
                supply,
                None,
            )
        })
    }

    /// The client half of [`stream_across_a_park`]: the request's body arrives
    /// in two writes, and the second is sent only once the streamed head and
    /// its first chunk have been read.
    ///
    /// `opened` is called in between, which is the one moment a case can ask
    /// anything of a request whose answer has started and whose program has not
    /// finished.
    fn read_the_head_then_finish(
        addr: std::net::SocketAddr,
        opened: impl FnOnce() + Send + 'static,
    ) -> std::thread::JoinHandle<String> {
        std::thread::spawn(move || {
            let mut socket = TcpStream::connect(addr).expect("the loopback refused a connection");
            socket
                .write_all(
                    b"POST /export HTTP/1.1\r\nHost: localhost\r\nContent-Length: 8\r\n\
                      Connection: close\r\n\r\nabcd",
                )
                .expect("the write failed");
            let mut seen = Vec::new();
            let mut buffer = [0_u8; 512];
            while !String::from_utf8_lossy(&seen).contains("opened;") {
                let read = socket
                    .read(&mut buffer)
                    .expect("the response could not be read");
                assert!(
                    read > 0,
                    "the connection closed before the streamed head arrived: {}",
                    String::from_utf8_lossy(&seen)
                );
                seen.extend_from_slice(&buffer[..read]);
            }
            opened();
            socket.write_all(b"efgh").expect("the second write failed");
            let mut rest = String::new();
            socket
                .read_to_string(&mut rest)
                .expect("the rest of the response could not be read");
            String::from_utf8_lossy(&seen).into_owned() + &rest
        })
    }

    /// Goal prose stage 3 item 12, as the ordering it names: **a streaming
    /// response returns the head as soon as the door is called**, with the
    /// isolate that opened it still running.
    ///
    /// The assertion is causal rather than timed. The program's last chunk is
    /// written after a pull that only the client's second write can satisfy,
    /// and the client sends that write only after it has read the head — so a
    /// response carrying both chunks is one whose head went out while the
    /// isolate was still going. A door that waited for the completion, as every
    /// other reply on this connection does, would deadlock here instead of
    /// answering late, which is the sharp end of `rule:concurrency/a-stream-that-outlives-its-request-is-a-connection`.
    ///
    /// The head is asserted whole, because it is the half no completion can
    /// carry any more: the status and the content type the request had declared
    /// when it opened the stream, and the chunked framing that
    /// [`Answer::size_hint`] leaves `hyper` to choose.
    #[test]
    fn a_streaming_response_answers_its_head_before_the_isolate_ends() {
        let listener = NvsListener::bind("127.0.0.1:0".parse().expect("a literal address"))
            .expect("the OS refused a port");
        let addr = listener
            .local_addr()
            .expect("a bound listener had no address");

        let client = read_the_head_then_finish(addr, || {});
        let answer = served_by(listener, &stream_across_a_park(), client);
        let head = answer.to_ascii_lowercase();

        assert!(
            answer.starts_with("HTTP/1.1 201 "),
            "the head did not carry the status the request had declared: {answer}"
        );
        assert!(
            head.contains("content-type: text/csv"),
            "the head did not declare what the stream was opened at: {answer}"
        );
        assert!(
            head.contains("transfer-encoding: chunked"),
            "a body of no exact size was not chunked: {answer}"
        );
        assert!(
            answer.contains("opened;") && answer.contains("closed"),
            "the body did not carry both chunks: {answer}"
        );
    }

    /// A stub isolate whose end the case decides, recording whether it was
    /// joined or thrown away.
    #[derive(Debug)]
    struct Writing {
        ended: Rc<Cell<bool>>,
        joined: Rc<Cell<bool>>,
    }

    impl Running for Writing {
        fn join(self: Box<Self>, _ctx: &mut Ctx) -> Completion {
            self.joined.set(true);
            Completion {
                ok: true,
                value: nvs_runtime::OwnedValue::null(),
                output: nvs_runtime::host::Written::default(),
                content_type: None,
                file_body: None,
                style_nonce: None,
                http: None,
                status: None,
                headers: Vec::new(),
                error: None,
                wall: None,
                trace: Vec::new(),
                coverage: None,
                trace_sink: None,
                store: None,
                recorded: None,
            }
        }

        fn finished(&self) -> bool {
            self.ended.get()
        }

        fn abandon(self: Box<Self>) {}
    }

    /// Goal prose stage 3 item 12's other half: the isolate is joined when the
    /// body ends, and not before.
    ///
    /// **Asserted at the one line that decides it** rather than over a socket,
    /// because the failure it guards has no observable answer: joining early is
    /// not a slow path but a deadlock — `nvs_host::Running::join` parks until
    /// the child has ended, the child cannot end until the chunks it is parked
    /// on have been taken, and the task that would take them is the one that
    /// just parked. A case that reached for that over a connection would assert
    /// nothing and hang.
    ///
    /// The place under the in-flight ceiling is asserted with it, because the
    /// two are one act: what is held while the body is being written is the
    /// isolate *and* its place, and what is given back is both.
    #[test]
    fn the_isolate_is_joined_when_the_body_ends_and_not_before() {
        let ended = Rc::new(Cell::new(false));
        let joined = Rc::new(Cell::new(false));
        let admission = Admission::new(&Ceiling::of(&Capacity {
            configured: 4,
            per_request: None,
            budget: None,
        }));
        let writing: RefCell<Option<Streamed<'_>>> = RefCell::new(Some(Streamed {
            peer: Peer {
                running: Some(Box::new(Writing {
                    ended: Rc::clone(&ended),
                    joined: Rc::clone(&joined),
                })),
                supply: None,
                cancels: false,
                grace: nvs_config::app::DISCONNECT_GRACE,
                tree: Ctx::buffered().safepoint_view(),
                draining: Draining::detached(),
                seen: crate::io::DrainSeen::default(),
                period: Duration::ZERO,
            },
            _place: Some(admission.admit().expect("a free place under the ceiling")),
            // Nobody is recording this one: what it asserts is the join, and a
            // graph derived from a fixture's empty completion would be a second
            // claim in a case about one.
            recording: None,
            line: None,
        }));
        let mut ctx = Ctx::buffered();

        joined_when_ended(&writing, &mut ctx);
        assert!(
            !joined.get() && writing.borrow().is_some(),
            "an isolate still writing its body was joined"
        );
        assert_eq!(
            admission.in_flight(),
            1,
            "a request still writing its body gave its place back"
        );

        ended.set(true);
        joined_when_ended(&writing, &mut ctx);
        assert!(
            joined.get(),
            "the isolate was never joined once its body had ended"
        );
        assert!(
            writing.borrow().is_none(),
            "the joined isolate was left on the connection"
        );
        assert_eq!(
            admission.in_flight(),
            0,
            "the place was not given back when the body ended"
        );
    }

    /// Goal prose stage 3 item 13: **the request's own budget still bounds a
    /// streaming response**, and none of `crate::bounds`' connection numbers do.
    ///
    /// `rule:http-server/a-requests-blast-radius-is-bounded-at-four-tiers`'s
    /// tier C is the claim, and the hole it would otherwise have is specific: a
    /// request that answers its head early leaves the service future early, so
    /// a place given back there would stop counting a request that is still
    /// spending a core. A peer that reads one byte a minute would then be a
    /// route to unbounded concurrency, which is exactly the ceiling's job.
    ///
    /// Asked from the client thread at the one moment it is answerable — the
    /// head read, the program still parked — and again on the main thread once
    /// the loop has ended, because a place held forever fails the same rule
    /// from the other side. What is *not* asserted is any of the connection
    /// bounds (`rule:concurrency/connection-bounds-are-finite`): a streaming request frames no connection and takes no
    /// `crate::bounds::Slot`, the send timeout it writes under being the one
    /// number of the connection's it meets at all.
    #[test]
    fn a_streaming_request_isolate_is_still_bounded_by_the_requests_own_ceiling() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        let listener = NvsListener::bind("127.0.0.1:0".parse().expect("a literal address"))
            .expect("the OS refused a port");
        let addr = listener
            .local_addr()
            .expect("a bound listener had no address");

        let admission = Arc::new(Admission::new(&Ceiling::of(&Capacity {
            configured: 10_000,
            per_request: None,
            budget: None,
        })));
        let held = Arc::new(AtomicUsize::new(usize::MAX));
        let client = {
            let counted = Arc::clone(&admission);
            let observed = Arc::clone(&held);
            read_the_head_then_finish(addr, move || {
                observed.store(counted.in_flight(), Ordering::Relaxed);
            })
        };
        let serving = Serving::new(
            Arc::clone(&admission),
            Arc::new(Secure::default()),
            Arc::new(Trusted::none()),
            Arc::new(Cors::default()),
            Arc::default(),
        );

        let answer = served_under(listener, &stream_across_a_park(), client, serving);
        assert!(
            answer.contains("closed"),
            "the streamed body never finished: {answer}"
        );
        assert_eq!(
            held.load(Ordering::Relaxed),
            1,
            "a request whose head had gone out was no longer counted in flight"
        );
        assert_eq!(
            admission.in_flight(),
            0,
            "the place a streamed answer held was never given back"
        );
    }

    /// **A whole answer keeps its place in flight until its body is written**,
    /// and gives it back before the next request on the same connection.
    ///
    /// The body is far larger than a loopback socket's buffers on Linux and
    /// macOS, and the client reads only its head before it asks the count. A
    /// place given back when the service ended would read `0` there, and a peer
    /// that reads slowly would then hold the body's bytes outside
    /// `max_in_flight`. Windows takes the whole body into the kernel at once, so
    /// the server never waits there and the count is not asked. The second
    /// request reads the count from its own handler: `1` is its own place, and
    /// `2` would be a place an idle keep-alive connection still held.
    #[test]
    fn a_whole_answer_holds_its_place_until_it_is_written() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        const WHOLE: usize = 32 * 1024 * 1024;
        let listener = NvsListener::bind("127.0.0.1:0".parse().expect("a literal address"))
            .expect("the OS refused a port");
        let addr = listener
            .local_addr()
            .expect("a bound listener had no address");
        let admission = Arc::new(Admission::new(&Ceiling::of(&Capacity {
            configured: 10_000,
            per_request: None,
            budget: None,
        })));
        let while_unread = Arc::new(AtomicUsize::new(usize::MAX));
        let client = {
            let counted = Arc::clone(&admission);
            let observed = Arc::clone(&while_unread);
            std::thread::spawn(move || {
                let mut socket =
                    TcpStream::connect(addr).expect("the loopback refused a connection");
                socket
                    .write_all(b"GET /big HTTP/1.1\r\nHost: localhost\r\n\r\n")
                    .expect("the write failed");
                let mut seen = Vec::new();
                let mut buffer = vec![0_u8; 64 * 1024];
                let head_ends = loop {
                    let read = socket
                        .read(&mut buffer)
                        .expect("the head could not be read");
                    assert!(read > 0, "the connection closed before the head arrived");
                    seen.extend_from_slice(&buffer[..read]);
                    if let Some(at) = seen.windows(4).position(|w| w == b"\r\n\r\n") {
                        break at + 4;
                    }
                };
                // Time for the server to fill the socket and park on the write.
                std::thread::sleep(Duration::from_millis(200));
                observed.store(counted.in_flight(), Ordering::Relaxed);
                let mut body = seen.len() - head_ends;
                while body < WHOLE {
                    let read = socket
                        .read(&mut buffer)
                        .expect("the body could not be read");
                    assert!(read > 0, "the connection closed inside the body");
                    body += read;
                }
                socket
                    .write_all(
                        b"GET /next HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
                    )
                    .expect("the second write failed");
                let mut rest = String::new();
                socket
                    .read_to_string(&mut rest)
                    .expect("the second response could not be read");
                end_the_loop(addr);
                rest
            })
        };
        let at_the_next = Rc::new(Cell::new(usize::MAX));
        let handler = Rc::new({
            let counted = Arc::clone(&admission);
            let at_the_next = Rc::clone(&at_the_next);
            move |request: Request<Incoming>, _origin: Origin, _: &Record| {
                if request.uri().path() == "/big" {
                    Reply::Done(Response::new(Answer::new(Bytes::from(vec![b'x'; WHOLE]))))
                } else {
                    at_the_next.set(counted.in_flight());
                    Reply::Done(Response::new(Answer::new("next")))
                }
            }
        });
        let serving = Serving::new(
            Arc::clone(&admission),
            Arc::new(Secure::default()),
            Arc::new(Trusted::none()),
            Arc::new(Cors::default()),
            Arc::default(),
        );

        let answer = served_across_requests(listener, &handler, client, serving);
        assert!(
            answer.starts_with("HTTP/1.1 200 OK\r\n"),
            "the second request was not answered: {answer}"
        );
        if cfg!(unix) {
            assert_eq!(
                while_unread.load(Ordering::Relaxed),
                1,
                "a whole answer still being written was no longer counted in flight"
            );
        }
        assert_eq!(
            at_the_next.get(),
            1,
            "the first answer's place was still held after it was written"
        );
        assert_eq!(admission.in_flight(), 0, "a place was never given back");
    }

    /// **A request whose isolates are still running when the client
    /// disconnects leaves none of them behind.**
    ///
    /// **The isolate is parked when the peer goes away**, which is what makes
    /// this a case about a request still running rather than about one that
    /// happened to finish first: the client promises a hundred bytes, sends
    /// four and closes, so the program is inside `next_chunk` waiting for the
    /// other ninety-six. The body is also where the disconnect is *noticed* —
    /// the read side of `hyper`'s own loop is what learns the peer is gone
    /// while the service future is still `Pending`.
    ///
    /// **What the door does with it is fail the park, not cut the frame**, and
    /// that is asserted here rather than assumed: the supply dies with the
    /// connection, `next_chunk` answers `Err`, and the program returns through
    /// its own end. An isolate parked on a channel whose sender it holds
    /// itself is not a request this case can use: it wedged this fixture's
    /// core for three minutes, which is the playbook's bullet.
    ///
    /// **Asserted as an ordering rather than as a final state**, which is the
    /// only reading of it that is not vacuous: every task on this core is
    /// dropped when the scheduler is, so "the isolate is gone afterwards" holds
    /// just as well for a door that left it running. What is asserted is that
    /// the isolate was released *before* the accept loop returned. `hyper`
    /// keeps a request in flight after its body failed, so this request ends
    /// through its own return, and the connection writes its answer to a
    /// socket that is gone.
    #[test]
    fn a_client_disconnect_leaves_no_isolate_behind() {
        /// What happened, in the order it happened.
        type Log = Arc<parking_lot::Mutex<Vec<&'static str>>>;

        fn note(log: &Log, what: &'static str) {
            log.lock().push(what);
        }

        /// Files the isolate's release, which is the drop of everything its
        /// program captured — so it fires on the cancellation path and on an
        /// ordinary end alike, and it is the *order* that tells them apart.
        struct Released(Log);

        impl Drop for Released {
            fn drop(&mut self) {
                note(&self.0, "the isolate was released");
            }
        }

        let log: Log = Arc::new(parking_lot::Mutex::new(Vec::new()));
        let handler = {
            let log = Arc::clone(&log);
            Rc::new(
                move |request: Request<Incoming>, _origin: Origin, _: &Record| {
                    let mut inbound = nvs_runtime::Inbound::new(
                        request.method().as_str(),
                        request.uri().path(),
                        request.uri().query().unwrap_or(""),
                    );
                    let (head, incoming) = request.into_parts();
                    let supply = match crate::body::of(
                        &head.headers,
                        incoming,
                        nvs_config::defaults::LIMITS_UPLOAD_TOTAL,
                    ) {
                        crate::body::Arrived::Streaming(supply, pull) => {
                            inbound.set_body(pull);
                            Some(supply)
                        }
                        crate::body::Arrived::Absent | crate::body::Arrived::TooLarge => None,
                    };
                    let released = Released(Arc::clone(&log));
                    let log = Arc::clone(&log);
                    let program: Program = Box::new(move |child: &mut Ctx, _args| {
                        let _held = &released;
                        note(&log, "the isolate started");
                        let inbound = child
                            .inbound_mut()
                            .expect("the isolate ran with no request in front of it");
                        let body = inbound.body().expect("a request that promised a body");
                        // The park this case is about: ninety-six of the hundred
                        // bytes the head promised are never sent, so the isolate is
                        // still inside this loop when the peer goes away.
                        note(
                            &log,
                            loop {
                                match body.next_chunk() {
                                    Ok(Some(_chunk)) => {}
                                    Ok(None) => break "the body ended",
                                    Err(_refused) => break "the body failed",
                                }
                            },
                        );
                        note(&log, "the isolate finished");
                        Value::null()
                    });
                    Reply::Run(
                        Isolate::new(program, Value::null(), Output::Capture).answering(inbound),
                        supply,
                        None,
                    )
                },
            )
        };

        let mut listener = NvsListener::bind("127.0.0.1:0".parse().expect("a literal address"))
            .expect("the OS refused a port");
        let addr = listener
            .local_addr()
            .expect("a bound listener had no address");
        let client = std::thread::spawn(move || {
            let mut socket = TcpStream::connect(addr).expect("the loopback refused a connection");
            socket
                .write_all(
                    b"POST /forever HTTP/1.1\r\nHost: localhost\r\nContent-Length: 100\r\n\r\nabcd",
                )
                .expect("the write failed");
            // Long enough for the isolate to have started and parked, so the
            // disconnect lands on a request that is genuinely still running.
            std::thread::sleep(Duration::from_millis(50));
            drop(socket);
        });

        let ended = Arc::clone(&log);
        let mut sched = nvs_host::Scheduler::new();
        let _installed =
            nvs_host::reactor::install(nvs_host::Reactor::new().expect("the OS refused a poll"));
        sched.spawn(Ctx::new(OutputSink::Sink), TaskRoot::Request, move |_ctx| {
            serve_on_this_core(
                &mut listener,
                &handler,
                Waits::default(),
                &wide_open(),
                &Draining::detached(),
                |_note| {},
                || ControlFlow::Break(()),
            )
            .expect("the accept loop failed");
            note(&ended, "the accept loop returned");
        });
        nvs_host::run_until_idle(&mut sched).expect("the loop failed");
        client.join().expect("the client thread panicked");

        let events = log.lock().clone();
        assert!(
            events.contains(&"the isolate started"),
            "the isolate never ran, so there was nothing to leave behind: {events:?}"
        );
        assert!(
            events.contains(&"the body failed"),
            "a request parked on a body its peer never sent was not told the peer had gone: \
             {events:?}"
        );
        assert!(
            !events.contains(&"the body ended"),
            "the isolate was handed a complete body, so this case never tested a disconnect: \
             {events:?}"
        );
        let released = events
            .iter()
            .position(|event| *event == "the isolate was released")
            .expect("the isolate was still held when the core was torn down");
        let returned = events
            .iter()
            .position(|event| *event == "the accept loop returned")
            .expect("the accept loop never returned, so the connection outlived its client");
        assert!(
            released < returned,
            "the isolate outlived the connection that owned it: {events:?}"
        );
    }

    /// The same property across the fan-out: a client that goes away leaves its
    /// isolate behind on **no** core — not on the core that served it, and not
    /// on any of the cores that never saw it
    /// (`rule:http-server/the-accept-fan-out-is-one-worker-per-core`).
    ///
    /// [`a_client_disconnect_leaves_no_isolate_behind`] is the same disconnect
    /// on one core and owns why the park is where it is and why the assertion is
    /// an *ordering*. What a fleet adds is the half a single core cannot state:
    /// the teardown belongs to the core that accepted the connection, so a
    /// neighbour serving its own request neither takes part in it nor is torn
    /// down by it. Both cores are asserted, and each against its own loop's
    /// return — a release filed after every core had stopped would say nothing
    /// about which core let go of what.
    #[test]
    fn a_disconnected_clients_isolates_are_left_behind_on_no_core() {
        /// What happened, on which core, in the order it happened.
        type Log = Arc<parking_lot::Mutex<Vec<String>>>;

        fn note(log: &Log, core: &str, what: &str) {
            log.lock().push(format!("{core}: {what}"));
        }

        /// Files the isolate's release, which is the drop of everything its
        /// program captured — so it fires on the cancellation path and on an
        /// ordinary end alike, and it is the *order* that tells them apart.
        struct Released(Log, &'static str);

        impl Drop for Released {
            fn drop(&mut self) {
                note(&self.0, self.1, "the isolate was released");
            }
        }

        /// One worker, serving one connection whose program parks on the body
        /// its peer promised. Both cores run this: what differs is what their
        /// clients go on to send.
        fn one_core(
            listener: std::net::TcpListener,
            core: &'static str,
            log: Log,
        ) -> impl FnOnce(&mut nvs_host::Scheduler) + Send + 'static {
            move |sched| {
                let mut listener = NvsListener::from_std(listener)
                    .expect("the OS refused a non-blocking listener");
                let _installed = nvs_host::reactor::install(
                    nvs_host::Reactor::new().expect("the OS refused a poll"),
                );
                let handler = {
                    let log = Arc::clone(&log);
                    Rc::new(
                        move |request: Request<Incoming>, _origin: Origin, _: &Record| {
                            let mut inbound = nvs_runtime::Inbound::new(
                                request.method().as_str(),
                                request.uri().path(),
                                request.uri().query().unwrap_or(""),
                            );
                            let (head, incoming) = request.into_parts();
                            let supply = match crate::body::of(
                                &head.headers,
                                incoming,
                                nvs_config::defaults::LIMITS_UPLOAD_TOTAL,
                            ) {
                                crate::body::Arrived::Streaming(supply, pull) => {
                                    inbound.set_body(pull);
                                    Some(supply)
                                }
                                crate::body::Arrived::Absent | crate::body::Arrived::TooLarge => {
                                    None
                                }
                            };
                            let released = Released(Arc::clone(&log), core);
                            let log = Arc::clone(&log);
                            let program: Program = Box::new(move |child: &mut Ctx, _args| {
                                let _held = &released;
                                note(&log, core, "the isolate started");
                                let inbound = child
                                    .inbound_mut()
                                    .expect("the isolate ran with no request in front of it");
                                let body = inbound.body().expect("a request that promised a body");
                                note(
                                    &log,
                                    core,
                                    loop {
                                        match body.next_chunk() {
                                            Ok(Some(_chunk)) => {}
                                            Ok(None) => break "the body ended",
                                            Err(_refused) => break "the body failed",
                                        }
                                    },
                                );
                                Value::null()
                            });
                            Reply::Run(
                                Isolate::new(program, Value::null(), Output::Capture)
                                    .answering(inbound),
                                supply,
                                None,
                            )
                        },
                    )
                };
                let ended = Arc::clone(&log);
                sched.spawn(Ctx::new(OutputSink::Sink), TaskRoot::Request, move |_ctx| {
                    serve_on_this_core(
                        &mut listener,
                        &handler,
                        Waits::default(),
                        &wide_open(),
                        &Draining::detached(),
                        |_note| {},
                        || ControlFlow::Break(()),
                    )
                    .expect("the accept loop failed");
                    note(&ended, core, "the accept loop returned");
                });
                run_the_core(sched);
            }
        }

        let cpus = nvs_host::cpus();
        let Some(first_cpu) = cpus.first().copied() else {
            // A host that enumerates no CPU is served from the boot thread, and
            // the one-core case above is the whole of this property there.
            return;
        };
        let second_cpu = cpus.get(1).copied().unwrap_or(first_cpu);

        let log: Log = Arc::new(parking_lot::Mutex::new(Vec::new()));
        let leaving = std::net::TcpListener::bind("127.0.0.1:0").expect("the OS refused a port");
        let leaving_addr = leaving
            .local_addr()
            .expect("a bound listener had no address");
        let staying = std::net::TcpListener::bind("127.0.0.1:0").expect("the OS refused a port");
        let staying_addr = staying
            .local_addr()
            .expect("a bound listener had no address");

        let left = nvs_host::Worker::spawn(
            first_cpu,
            one_core(leaving, "the served core", Arc::clone(&log)),
        )
        .expect("the OS refused a worker thread");
        let kept = nvs_host::Worker::spawn(
            second_cpu,
            one_core(staying, "the neighbouring core", Arc::clone(&log)),
        )
        .expect("the OS refused a worker thread");

        // The client that goes away: a hundred bytes promised, four sent, and
        // then the socket closed while the program is inside `next_chunk`
        // waiting for the other ninety-six.
        let gone = std::thread::spawn(move || {
            let mut socket =
                TcpStream::connect(leaving_addr).expect("the loopback refused a connection");
            socket
                .write_all(
                    b"POST /forever HTTP/1.1\r\nHost: localhost\r\nContent-Length: 100\r\n\r\nabcd",
                )
                .expect("the write failed");
            // Long enough for the isolate to have started and parked, so the
            // disconnect lands on a request that is genuinely still running.
            std::thread::sleep(Duration::from_millis(50));
            drop(socket);
        });

        // The neighbour's own client, which sends everything it promised: what
        // the core that lost a peer does must be its own and not the fleet's.
        let mut neighbour =
            TcpStream::connect(staying_addr).expect("the loopback refused a connection");
        neighbour
            .set_read_timeout(Some(CLIENT_PATIENCE))
            .expect("the socket refused a read timeout");
        neighbour
            .write_all(
                b"POST /done HTTP/1.1\r\nHost: localhost\r\nContent-Length: 4\r\nConnection: close\
                  \r\n\r\nabcd",
            )
            .expect("the write failed");
        let mut answer = String::new();
        neighbour
            .read_to_string(&mut answer)
            .expect("the response could not be read");

        gone.join().expect("the client thread panicked");
        left.join().expect("the served core panicked");
        kept.join().expect("the neighbouring core panicked");

        let events = log.lock().clone();
        let at = |what: &str| events.iter().position(|event| event == what);
        assert!(
            at("the served core: the isolate started").is_some(),
            "the isolate never ran, so there was nothing to leave behind: {events:?}"
        );
        assert!(
            at("the served core: the body failed").is_some()
                && at("the served core: the body ended").is_none(),
            "a request parked on a body its peer never sent was not told the peer had gone, so \
             this case never tested a disconnect: {events:?}"
        );
        let released = at("the served core: the isolate was released")
            .expect("the isolate was still held when its core was torn down");
        let returned = at("the served core: the accept loop returned")
            .expect("the accept loop never returned, so the connection outlived its client");
        assert!(
            released < returned,
            "the isolate outlived the connection that owned it: {events:?}"
        );

        // The neighbour: its own request ran to its own end, and the release it
        // filed is its own connection's rather than a share of the teardown next
        // door.
        assert!(
            answer.starts_with("HTTP/1.1 200 OK\r\n"),
            "the neighbouring core did not answer its own client: {answer}"
        );
        assert!(
            at("the neighbouring core: the body ended").is_some(),
            "the neighbouring core's request was failed by a peer that was not its own: {events:?}"
        );
        let next_door = at("the neighbouring core: the isolate was released")
            .expect("the neighbouring core was still holding an isolate when it was torn down");
        let stopped = at("the neighbouring core: the accept loop returned")
            .expect("the neighbouring core never returned");
        assert!(
            next_door < stopped,
            "the neighbouring core let go of its isolate only when it stopped: {events:?}"
        );
    }

    /// What one served request did after its client went away, in order.
    type Notes = Arc<parking_lot::Mutex<Vec<String>>>;

    fn noted(notes: &Notes, what: impl Into<String>) {
        notes.lock().push(what.into());
    }

    /// The note the client files once it has read the server's close, which is
    /// after the server has acted on the disconnect.
    const CLOSED: &str = "the client saw the server close";

    /// Serves one `POST` with an empty body on `written`'s tree, whose client
    /// leaves while the program runs `then`, and answers with what happened.
    ///
    /// The body is empty because `hyper` watches for the close only once the
    /// whole request is read: that EOF ends the connection future and drops
    /// the request's [`Peer`]. The client leaves when the program starts, so
    /// the close always reaches a running request, and no clock decides the
    /// order. It half-closes and reads on, and files [`CLOSED`] once the server
    /// has closed its end. `hyper` drops the socket and then the request it was
    /// waiting on, in one drop on the request's own core, so a request the
    /// disconnect cancels runs none of its code after that note can exist.
    /// `then` is the work a request goes on with after its client left
    /// (`rule:http-server/a-request-outlives-a-client-that-goes-away`).
    /// The last note is always `the accept loop returned`, so a case reads an
    /// ordering against the connection's end and not only a final state.
    fn after_a_disconnect(
        written: &str,
        then: impl FnOnce(&mut Ctx, &Notes, &Admission) + 'static,
    ) -> Vec<String> {
        after_a_disconnect_under(written, None, Waits::default(), &Draining::detached(), then)
    }

    /// [`after_a_disconnect`] under `waits` and `draining`, for a case that
    /// begins a drain or reads its period. `program` is the tree the handler
    /// chooses for the program, where it is not the host's `written`.
    fn after_a_disconnect_under(
        written: &str,
        program: Option<&str>,
        waits: Waits,
        draining: &Draining,
        then: impl FnOnce(&mut Ctx, &Notes, &Admission) + 'static,
    ) -> Vec<String> {
        let draining = draining.clone();
        let serving = booted_on(written);
        let chosen = program.map(tree_of);
        let admission = Arc::clone(&serving.admission);
        let notes: Notes = Arc::new(parking_lot::Mutex::new(Vec::new()));
        type Then = Box<dyn FnOnce(&mut Ctx, &Notes, &Admission)>;
        let then: RefCell<Option<Then>> = RefCell::new(Some(Box::new(then)));
        let (started, may_leave) = crossbeam_channel::unbounded::<()>();
        // Taken by the one request, so the sender ends with its program and a
        // program that never runs still lets the client go.
        let started = RefCell::new(Some(started));
        let handler = {
            let notes = Arc::clone(&notes);
            Rc::new(
                move |request: Request<Incoming>, _origin: Origin, _: &Record| {
                    let mut inbound = nvs_runtime::Inbound::new(
                        request.method().as_str(),
                        request.uri().path(),
                        request.uri().query().unwrap_or(""),
                    );
                    let (head, incoming) = request.into_parts();
                    let supply = match crate::body::of(
                        &head.headers,
                        incoming,
                        nvs_config::defaults::LIMITS_UPLOAD_TOTAL,
                    ) {
                        crate::body::Arrived::Streaming(supply, pull) => {
                            inbound.set_body(pull);
                            Some(supply)
                        }
                        crate::body::Arrived::Absent | crate::body::Arrived::TooLarge => None,
                    };
                    let notes = Arc::clone(&notes);
                    let admission = Arc::clone(&admission);
                    let then = then.borrow_mut().take().expect("one request per case");
                    let started = started.borrow_mut().take();
                    // Noted when the program's captures are dropped, which is its
                    // end and its teardown alike: a cancelled task runs no more of
                    // its own code.
                    struct Stopped(Notes);
                    impl Drop for Stopped {
                        fn drop(&mut self) {
                            noted(&self.0, "the request stopped");
                        }
                    }
                    let stopped = Stopped(Arc::clone(&notes));
                    let program: Program = Box::new(move |child: &mut Ctx, _args| {
                        let _stopped = &stopped;
                        if let Some(started) = started {
                            let _ = started.send(());
                        }
                        then(child, &notes, &admission);
                        Value::null()
                    });
                    Reply::Run(
                        Isolate::new(program, Value::null(), Output::Capture).answering(inbound),
                        supply,
                        chosen.clone(),
                    )
                },
            )
        };

        let mut listener = NvsListener::bind("127.0.0.1:0".parse().expect("a literal address"))
            .expect("the OS refused a port");
        let addr = listener
            .local_addr()
            .expect("a bound listener had no address");
        let closed = Arc::clone(&notes);
        let client = std::thread::spawn(move || {
            let mut socket = TcpStream::connect(addr).expect("the loopback refused a connection");
            socket
                .write_all(
                    b"POST /orders HTTP/1.1\r\nHost: example.com\r\nContent-Length: 0\r\n\r\n",
                )
                .expect("the write failed");
            // The bound only ends the wait for a server that never framed the
            // request: a program that started, or was dropped unrun, ends it.
            let _ = may_leave.recv_timeout(Duration::from_secs(10));
            // Either call fails only for a socket the server has closed already,
            // and a read of `Ok(0)` or a reset says the same.
            let _ = socket.shutdown(std::net::Shutdown::Write);
            let _ = socket.read_to_end(&mut Vec::new());
            noted(&closed, CLOSED);
        });

        let ended = Arc::clone(&notes);
        let mut sched = nvs_host::Scheduler::new();
        let _installed =
            nvs_host::reactor::install(nvs_host::Reactor::new().expect("the OS refused a poll"));
        sched.spawn(Ctx::new(OutputSink::Sink), TaskRoot::Request, move |_ctx| {
            serve_on_this_core(
                &mut listener,
                &handler,
                waits,
                &serving,
                &draining,
                |_note| {},
                || ControlFlow::Break(()),
            )
            .expect("the accept loop failed");
            noted(&ended, "the accept loop returned");
        });
        nvs_host::run_until_idle(&mut sched).expect("the loop failed");
        client.join().expect("the client thread panicked");
        notes.lock().clone()
    }

    /// Two writes with a wait between them, the shape of a script that saves
    /// an order and then its items. The wait ends once the client has filed
    /// [`CLOSED`], so the server has acted on the disconnect before the second
    /// write, and ten seconds bound it for a server that never closes. A
    /// cancelled task stops at the wait.
    fn two_writes(_ctx: &mut Ctx, notes: &Notes, _admission: &Admission) {
        noted(notes, "the first write");
        let bound = Instant::now() + Duration::from_secs(10);
        let closed = || notes.lock().iter().any(|note| note == CLOSED);
        while !closed() && Instant::now() < bound {
            if matches!(nvs_host::sleep(Duration::from_millis(5)), Woken::Cancelled) {
                noted(notes, "cancelled");
                return;
            }
        }
        noted(notes, "the second write");
    }

    /// `rule:http-server/a-request-outlives-a-client-that-goes-away`'s
    /// default: a request whose client left runs to its end, and the
    /// connection's task does not return before it has.
    // covers: tools:server/when-the-client-goes-away
    #[test]
    fn a_disconnected_request_finishes_both_of_its_writes() {
        let notes = after_a_disconnect("", two_writes);
        let at = |what: &str| notes.iter().position(|note| note == what);
        let second = at("the second write")
            .unwrap_or_else(|| panic!("the request stopped between its two writes: {notes:?}"));
        let returned = at("the accept loop returned").expect("the accept loop never returned");
        assert!(
            second < returned,
            "the connection ended before the request it was serving: {notes:?}"
        );
        assert!(
            at(CLOSED).is_some_and(|closed| closed < second),
            "the request ended before the server closed the connection: {notes:?}"
        );
    }

    /// A method listed in `cancel_on_disconnect` is cancelled at the drop, and
    /// the cancellation still waits for the request to stop.
    // covers: tools:server/when-the-client-goes-away
    #[test]
    fn a_disconnected_request_of_a_listed_method_is_cancelled() {
        let notes = after_a_disconnect("[limits]\ncancel_on_disconnect = [\"POST\"]\n", two_writes);
        assert!(
            !notes.iter().any(|note| note == "the second write"),
            "a listed method ran on after its client left: {notes:?}"
        );
        let at = |what: &str| notes.iter().position(|note| note == what);
        let finished = at("the request stopped").expect("the request never stopped");
        let returned = at("the accept loop returned").expect("the accept loop never returned");
        assert!(
            finished < returned,
            "the connection ended before the request it cancelled had stopped: {notes:?}"
        );
    }

    /// `cancel_on_disconnect` sits under `[limits]`, which an `[[app]]` block
    /// may write, so it is read off the snapshot the program runs under and
    /// not the host's. Both directions: a host that lists the method does not
    /// cancel a program whose snapshot does not, and the reverse.
    #[test]
    fn the_disconnect_keys_are_read_from_the_snapshot_the_program_runs_under() {
        let listed = "[limits]\ncancel_on_disconnect = [\"POST\"]\n";
        let cancelled = |notes: &[String]| !notes.iter().any(|note| note == "the second write");
        let host_lists = after_a_disconnect_under(
            listed,
            Some(""),
            Waits::default(),
            &Draining::detached(),
            two_writes,
        );
        assert!(
            !cancelled(&host_lists),
            "the host's list cancelled a program whose own snapshot lists nothing: {host_lists:?}"
        );
        let program_lists = after_a_disconnect_under(
            "",
            Some(listed),
            Waits::default(),
            &Draining::detached(),
            two_writes,
        );
        assert!(
            cancelled(&program_lists),
            "a program whose own snapshot lists the method ran on: {program_lists:?}"
        );
    }

    /// `rule:http-server/admission-is-arithmetic-not-a-number`'s place stays
    /// taken while a request runs on without its client, so a client that
    /// connects and leaves again cannot start unbounded work.
    #[test]
    fn a_disconnected_request_keeps_its_admission_place_until_it_ends() {
        let notes = after_a_disconnect("", |_ctx, notes, admission| {
            let _ = nvs_host::sleep(Duration::from_millis(100));
            noted(notes, format!("in flight: {}", admission.in_flight()));
        });
        assert!(
            notes.iter().any(|note| note == "in flight: 1"),
            "a request whose client left gave its place back before it ended: {notes:?}"
        );
    }

    /// A grace far shorter than the waits below, so a case reads which side of
    /// it the request ended on.
    const SHORT_GRACE: &str = "[limits]\ndisconnect_grace = \"50ms\"\n";

    /// Waits `for_how_long`, and answers whether the wait ran to its end. A
    /// cancelled request is torn down where it parks, so it never sees `false`.
    fn waited(for_how_long: Duration) -> bool {
        !matches!(nvs_host::sleep(for_how_long), Woken::Cancelled)
    }

    /// Moves the request's own `wall_time`, as `Core\Config::set` and
    /// `::restore` do: `None` restores it to what the file says.
    fn wall_time(ctx: &mut Ctx, to: Option<&str>) {
        let config = ctx
            .config_mut()
            .expect("a served request has a configuration");
        match to {
            Some(value) => assert!(config.set("wall_time", value), "`wall_time` was refused"),
            None => config.restore("wall_time"),
        }
        ctx.refresh_limits();
    }

    /// A request with no `wall_time` runs on after its client left for
    /// `disconnect_grace` and no longer, and is then cancelled.
    // covers: tools:server/when-the-client-goes-away
    #[test]
    fn a_disconnected_request_with_no_wall_time_is_cancelled_at_its_grace() {
        let notes = after_a_disconnect(SHORT_GRACE, |_ctx, notes, _admission| {
            if waited(Duration::from_secs(5)) {
                noted(notes, "ran past its grace");
            }
        });
        assert!(
            !notes.iter().any(|note| note == "ran past its grace"),
            "a request with no `wall_time` outlived its grace: {notes:?}"
        );
        let at = |what: &str| notes.iter().position(|note| note == what);
        let stopped = at("the request stopped").expect("the request never stopped");
        let returned = at("the accept loop returned").expect("the accept loop never returned");
        assert!(
            stopped < returned,
            "the grace did not cancel the request before the connection ended: {notes:?}"
        );
    }

    /// A request with a `wall_time` has that one limit, so the grace does not
    /// cut it.
    #[test]
    fn a_disconnected_request_with_a_wall_time_runs_past_the_grace() {
        let written = format!("{SHORT_GRACE}wall_time = \"10s\"\n");
        let notes = after_a_disconnect(&written, |_ctx, notes, _admission| {
            if waited(Duration::from_millis(300)) {
                noted(notes, "ran past its grace");
            }
        });
        assert!(
            notes.iter().any(|note| note == "ran past its grace"),
            "the grace cut a request that has a `wall_time`: {notes:?}"
        );
    }

    /// `wall_time` is a `Runtime` key: a request that clears its own after the
    /// grace has passed is bounded by the grace from then on.
    #[test]
    fn a_disconnected_request_that_clears_its_wall_time_is_cancelled_at_its_grace() {
        let notes = after_a_disconnect(SHORT_GRACE, |ctx, notes, _admission| {
            wall_time(ctx, Some("10s"));
            if !waited(Duration::from_millis(300)) {
                return;
            }
            noted(notes, "ran past its grace");
            wall_time(ctx, None);
            if waited(Duration::from_secs(5)) {
                noted(notes, "ran on with no bound");
            }
        });
        assert!(
            notes.iter().any(|note| note == "ran past its grace"),
            "the grace cut the request while it had a `wall_time`: {notes:?}"
        );
        let at = |what: &str| notes.iter().position(|note| note == what);
        let stopped = at("the request stopped").expect("the request never stopped");
        let returned = at("the accept loop returned").expect("the accept loop never returned");
        assert!(
            !notes.iter().any(|note| note == "ran on with no bound") && stopped < returned,
            "a request that cleared its `wall_time` was not cancelled: {notes:?}"
        );
    }

    /// `rule:errors/on-limit`'s wall time on the served path: a request that
    /// runs past its `wall_time` and never parks is stopped by the watchdog its
    /// core publishes it on. The core cannot time it, because the loop is what
    /// the core is running.
    #[test]
    fn a_served_request_in_a_busy_loop_is_stopped_at_its_wall_time() {
        let watchdog = nvs_host::Watchdog::with(
            Duration::from_secs(3600),
            Duration::from_millis(10),
            |_stall| {},
        );
        let watched = Rc::new(watchdog.register_requests());
        let serving = booted_on("[limits]\nwall_time = \"100ms\"\n");
        let (told, flagged) = crossbeam_channel::unbounded::<bool>();
        let handler = Rc::new(
            move |request: Request<Incoming>, _origin: Origin, _: &Record| {
                let (inbound, supply) = carrying(request);
                let told = told.clone();
                let program: Program = Box::new(move |run: &mut Ctx, _args| {
                    // A loop that polls the word and never waits, as compiled code
                    // does. The bound only ends a case whose flag never comes.
                    let bound = Instant::now() + Duration::from_secs(10);
                    while Instant::now() < bound {
                        if run
                            .safepoint_flags()
                            .contains(nvs_runtime::SafepointFlags::WALL_TIME)
                        {
                            let _ = told.send(true);
                            return Value::null();
                        }
                        std::hint::spin_loop();
                    }
                    let _ = told.send(false);
                    Value::null()
                });
                Reply::Run(
                    Isolate::new(program, Value::null(), Output::Capture)
                        .answering(inbound)
                        .watched_by(Rc::clone(&watched)),
                    supply,
                    None,
                )
            },
        );

        let mut listener = NvsListener::bind("127.0.0.1:0".parse().expect("a literal address"))
            .expect("the OS refused a port");
        let addr = listener
            .local_addr()
            .expect("a bound listener had no address");
        let client = std::thread::spawn(move || {
            let mut socket = TcpStream::connect(addr).expect("the loopback refused a connection");
            socket
                .write_all(b"GET / HTTP/1.1\r\nHost: example.com\r\nConnection: close\r\n\r\n")
                .expect("the write failed");
            let _ = socket.read_to_end(&mut Vec::new());
        });
        let mut sched = nvs_host::Scheduler::new();
        let _installed =
            nvs_host::reactor::install(nvs_host::Reactor::new().expect("the OS refused a poll"));
        sched.spawn(Ctx::new(OutputSink::Sink), TaskRoot::Request, move |_ctx| {
            serve_on_this_core(
                &mut listener,
                &handler,
                Waits::default(),
                &serving,
                &Draining::detached(),
                |_note| {},
                || ControlFlow::Break(()),
            )
            .expect("the accept loop failed");
        });
        nvs_host::run_until_idle(&mut sched).expect("the loop failed");
        client.join().expect("the client thread panicked");
        assert_eq!(
            flagged.recv_timeout(Duration::from_secs(1)),
            Ok(true),
            "a served request ran past its `wall_time` unstopped"
        );
    }

    /// A drain that begins while a request runs on without its client waits
    /// for it as for an attached one: a request that ends inside the drain
    /// period runs to its end, and one that does not is cut at the period's
    /// end. The second run is the one a drain nobody woke the connection for
    /// would leave running for its whole wait.
    #[test]
    fn the_drain_waits_for_a_disconnected_request() {
        let under_a_drain = |for_how_long: Duration| {
            let draining = Draining::detached();
            let begun = draining.clone();
            let waits = Waits {
                drain: Duration::from_millis(300),
                ..Waits::default()
            };
            after_a_disconnect_under(
                "",
                None,
                waits,
                &draining,
                move |_ctx, notes, _admission| {
                    if !waited(Duration::from_millis(100)) {
                        return;
                    }
                    begun.begin();
                    if waited(for_how_long) {
                        noted(notes, "ran to its end under the drain");
                    }
                },
            )
        };

        let notes = under_a_drain(Duration::from_millis(50));
        let at = |what: &str| notes.iter().position(|note| note == what);
        let ended = at("ran to its end under the drain")
            .unwrap_or_else(|| panic!("the drain cut a request inside its period: {notes:?}"));
        let returned = at("the accept loop returned").expect("the accept loop never returned");
        assert!(
            ended < returned,
            "the connection ended before the request the drain waited for: {notes:?}"
        );

        let notes = under_a_drain(Duration::from_secs(5));
        let at = |what: &str| notes.iter().position(|note| note == what);
        assert!(
            at("ran to its end under the drain").is_none(),
            "a request whose client left outlived the drain period: {notes:?}"
        );
        let stopped = at("the request stopped").expect("the request never stopped");
        let returned = at("the accept loop returned").expect("the accept loop never returned");
        assert!(
            stopped < returned,
            "the drain did not cut the request before the connection ended: {notes:?}"
        );
    }

    /// `rule:concurrency/after-response-outlives-the-connection`'s work runs
    /// for a request whose client left, as for one whose client stayed, and
    /// the end of the connection does not cancel it while it waits.
    #[test]
    fn a_disconnected_request_runs_its_after_response_work() {
        static RAN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        struct WaitsAndRecords;
        impl nvs_runtime::NativeBody for WaitsAndRecords {
            fn run(_ctx: &mut Ctx) {
                if waited(Duration::from_millis(50)) {
                    RAN.store(true, std::sync::atomic::Ordering::Relaxed);
                }
            }
        }

        let notes = after_a_disconnect("", |ctx, notes, _admission| {
            assert_eq!(
                ctx.defer(nvs_runtime::native_callable::<WaitsAndRecords>(), 0),
                Ok(()),
                "the request's queue refused a registration"
            );
            if waited(Duration::from_millis(100)) {
                noted(notes, "the request ended");
            }
        });
        assert!(
            notes.iter().any(|note| note == "the request ended"),
            "the request did not run to its end: {notes:?}"
        );
        assert!(
            RAN.load(std::sync::atomic::Ordering::Relaxed),
            "a request whose client left did not run its after-response work: {notes:?}"
        );
    }

    /// `rule:core-classes/html-later`'s `Core\Response::sendSlotted()` works while
    /// the main script runs and throws `LogicError` once it has ended — from a
    /// `later` slot and from after-response work alike.
    #[test]
    fn slotted_after_the_main_script_ended_throws() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static IN_MAIN: AtomicUsize = AtomicUsize::new(0);
        static REFUSED: AtomicUsize = AtomicUsize::new(0);
        struct AsksForSlotting;
        impl nvs_runtime::NativeBody for AsksForSlotting {
            fn run(ctx: &mut Ctx) {
                if matches!(
                    ctx.make_slotted(),
                    Err(nvs_runtime::Fault::Thrown(
                        nvs_runtime::ThrownClass::Logic,
                        _
                    ))
                ) {
                    REFUSED.fetch_add(1, Ordering::Relaxed);
                }
            }
        }

        let listener = NvsListener::bind("127.0.0.1:0".parse().expect("a literal address"))
            .expect("the OS refused a port");
        let addr = listener
            .local_addr()
            .expect("a bound listener had no address");
        let handler = Rc::new(|request: Request<Incoming>, _origin: Origin, _: &Record| {
            let inbound = nvs_runtime::Inbound::new(
                request.method().as_str(),
                request.uri().path(),
                request.uri().query().unwrap_or(""),
            );
            let program: Program = Box::new(|ctx: &mut Ctx, _args| {
                if ctx.make_slotted().is_ok() && ctx.is_slotted() {
                    IN_MAIN.fetch_add(1, Ordering::Relaxed);
                }
                let marker = ctx.register_later(
                    nvs_runtime::native_callable::<AsksForSlotting>(),
                    b"",
                    b"",
                    None,
                );
                ctx.write_output(&marker)
                    .expect("a captured body refused a write");
                ctx.defer(nvs_runtime::native_callable::<AsksForSlotting>(), 0)
                    .expect("the request's queue refused a registration");
                Value::null()
            });
            Reply::Run(
                Isolate::new(program, Value::null(), Output::Capture).answering(inbound),
                None,
                None,
            )
        });
        let client = std::thread::spawn(move || {
            let mut socket = TcpStream::connect(addr).expect("the loopback refused a connection");
            socket
                .write_all(b"GET /page HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
                .expect("the write failed");
            let mut answer = String::new();
            socket
                .read_to_string(&mut answer)
                .expect("the response could not be read");
            answer
        });

        let answer = served_by(listener, &handler, client);
        assert!(
            answer.starts_with("HTTP/1.1 200"),
            "the request did not answer: {answer}"
        );
        assert_eq!(
            IN_MAIN.load(Ordering::Relaxed),
            1,
            "the main script could not make its response slotted"
        );
        assert_eq!(
            REFUSED.load(Ordering::Relaxed),
            2,
            "a slot or after-response work made the response slotted after the main script ended"
        );
    }

    /// Serves one `GET /page`, matched against `route` where there is one, whose
    /// program is `page`. `read` is the client: it gets the socket after the
    /// request is written, and the server's admission valve.
    ///
    /// `crate::slotted`'s cases, which need the response-stream cell a served
    /// request is offered and nothing else of the connection.
    pub(crate) fn served_page(
        page: impl Fn(&mut Ctx) + 'static,
        route: Option<nvs_runtime::routes::Route>,
        read: impl FnOnce(TcpStream, Arc<Admission>) -> String + Send + 'static,
    ) -> String {
        let listener = NvsListener::bind("127.0.0.1:0".parse().expect("a literal address"))
            .expect("the OS refused a port");
        let addr = listener
            .local_addr()
            .expect("a bound listener had no address");
        let serving = wide_open();
        let admission = Arc::clone(&serving.admission);
        let routes = route.map(|route| nvs_runtime::routes::Routes::new(vec![route]));
        let page = Rc::new(page);
        let handler = Rc::new(
            move |request: Request<Incoming>, _origin: Origin, _: &Record| {
                let mut inbound = nvs_runtime::Inbound::new(
                    request.method().as_str(),
                    request.uri().path(),
                    request.uri().query().unwrap_or(""),
                );
                if let Some(matched) = routes
                    .as_ref()
                    .and_then(|routes| routes.match_request("GET", request.uri().path()))
                {
                    inbound.set_route(matched);
                }
                let page = Rc::clone(&page);
                let program: Program = Box::new(move |ctx: &mut Ctx, _args| {
                    page(ctx);
                    Value::null()
                });
                Reply::Run(
                    Isolate::new(program, Value::null(), Output::Capture).answering(inbound),
                    None,
                    None,
                )
            },
        );
        let client = std::thread::spawn(move || {
            let mut socket = TcpStream::connect(addr).expect("the loopback refused a connection");
            socket
                .write_all(b"GET /page HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
                .expect("the write failed");
            read(socket, admission)
        });
        served_under(listener, &handler, client, serving)
    }

    /// A request that carried no body leaves the carrier with none to read —
    /// `Inbound::body` answering `None` is "there was no body", which is the
    /// distinction RFC 9110 § 8.6 draws and what a `Core\Request` member reports
    /// differently from an empty one.
    #[test]
    fn a_request_with_no_body_reaches_the_isolate_carrying_none() {
        let listener = NvsListener::bind("127.0.0.1:0".parse().expect("a literal address"))
            .expect("the OS refused a port");
        let addr = listener
            .local_addr()
            .expect("a bound listener had no address");

        let client = std::thread::spawn(move || {
            let mut socket = TcpStream::connect(addr).expect("the loopback refused a connection");
            socket
                .write_all(b"GET /upload HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
                .expect("the write failed");
            let mut answer = String::new();
            socket
                .read_to_string(&mut answer)
                .expect("the response could not be read");
            answer
        });

        let answer = served_by(listener, &echo_the_body(), client);
        assert!(
            answer.ends_with("no body"),
            "a bodiless request did not reach the program as one: {answer}"
        );
    }

    /// The honest oversized client is refused at the door: a declared length
    /// already over the door's `upload_total` is answered `413` with no
    /// program having been asked for.
    ///
    /// `rule:http-server/request-body-and-upload-total-are-two-caps`'s "before dispatch" is two facts and neither implies the
    /// other, so both are asserted: the peer's status, and a counter only a
    /// program that ran could have moved. A refusal taken *after* dispatch
    /// would answer `413` just the same and would already have allocated the
    /// isolate `rule:http-server/upload-total-is-enforced-on-the-wire` says the
    /// client never reaches.
    ///
    /// The request carries no body bytes at all, which is the case rather than
    /// a shortcut for a 256 MiB write: the refusal is read off the header, so a
    /// server that waited for what it was promised hangs here instead of
    /// answering.
    #[test]
    fn an_upload_total_over_the_cap_is_refused_before_dispatch() {
        let listener = NvsListener::bind("127.0.0.1:0".parse().expect("a literal address"))
            .expect("the OS refused a port");
        let addr = listener
            .local_addr()
            .expect("a bound listener had no address");

        let declared = nvs_config::defaults::LIMITS_UPLOAD_TOTAL + 1;
        let client = std::thread::spawn(move || {
            let mut socket = TcpStream::connect(addr).expect("the loopback refused a connection");
            socket
                .write_all(
                    format!(
                        "POST /upload HTTP/1.1\r\nHost: localhost\r\n\
                         Content-Length: {declared}\r\nConnection: close\r\n\r\n"
                    )
                    .as_bytes(),
                )
                .expect("the write failed");
            let mut answer = String::new();
            socket
                .read_to_string(&mut answer)
                .expect("the response could not be read");
            answer
        });

        // The door `nvs-cli` writes, in the two lines of it this case is about:
        // classify the body first, and only then ask for a program.
        let dispatched = Rc::new(Cell::new(0_usize));
        let handler = {
            let dispatched = Rc::clone(&dispatched);
            Rc::new(
                move |request: Request<Incoming>, _origin: Origin, _: &Record| {
                    let (head, incoming) = request.into_parts();
                    match crate::body::of(
                        &head.headers,
                        incoming,
                        nvs_config::defaults::LIMITS_UPLOAD_TOTAL,
                    ) {
                        crate::body::Arrived::TooLarge => Reply::too_large(),
                        crate::body::Arrived::Absent | crate::body::Arrived::Streaming(..) => {
                            let dispatched = Rc::clone(&dispatched);
                            let program: Program = Box::new(move |child: &mut Ctx, _args| {
                                dispatched.set(dispatched.get() + 1);
                                child.write_output(b"dispatched").expect("a buffer");
                                Value::null()
                            });
                            Reply::run(Isolate::new(program, Value::null(), Output::Capture))
                        }
                    }
                },
            )
        };

        let answer = served_by(listener, &handler, client);
        assert!(
            answer.starts_with("HTTP/1.1 413"),
            "a body declaring more than upload_total was not refused: {answer}"
        );
        assert_eq!(
            dispatched.get(),
            0,
            "the oversized request reached a program before it was refused: {answer}"
        );
    }

    /// A handler whose program reads its body to the end and reports what it
    /// **weighed** rather than what it read: the byte count, the last bytes to
    /// arrive, and the high-water mark of everything this thread held while the
    /// body was crossing.
    ///
    /// Nothing here accumulates the body, and that is the whole difference from
    /// [`echo_the_body`], which appends every chunk to a string: a program
    /// written that way holds the body whole by itself, so the reading it took
    /// would be its own and never the door's.
    ///
    /// `ceiling` is [`Ctx::set_memory_limit`], the way an isolate holding no
    /// configuration gets the `[limits] memory` a configured request reads from
    /// its snapshot — and [`Ctx::memory_breach`] afterwards is the same
    /// arithmetic `nvs_runtime`'s safepoint poll makes, which a hand-written
    /// program has no safepoint to make for it.
    fn weigh_the_body(ceiling: usize) -> Rc<impl Fn(Request<Incoming>, Origin, &Record) -> Reply> {
        Rc::new(
            move |request: Request<Incoming>, _origin: Origin, _: &Record| {
                let mut inbound = nvs_runtime::Inbound::new(
                    request.method().as_str(),
                    request.uri().path(),
                    request.uri().query().unwrap_or(""),
                );
                let (head, incoming) = request.into_parts();
                let supply = match crate::body::of(
                    &head.headers,
                    incoming,
                    nvs_config::defaults::LIMITS_UPLOAD_TOTAL,
                ) {
                    crate::body::Arrived::Streaming(supply, pull) => {
                        inbound.set_body(pull);
                        Some(supply)
                    }
                    crate::body::Arrived::Absent | crate::body::Arrived::TooLarge => None,
                };
                let program: Program = Box::new(move |child: &mut Ctx, _args| {
                    /// The last bytes kept — room for the closing boundary and no
                    /// more, because a program holding the tail of a body this size
                    /// would be answering its own question.
                    const TAIL: usize = 64;

                    child.set_memory_limit(ceiling);
                    let base = nvs_runtime::budget::live_bytes();
                    let mut peak = base;
                    let mut carried = 0_usize;
                    let mut tail: Vec<u8> = Vec::new();
                    let mut failed = None;
                    {
                        let inbound = child
                            .inbound_mut()
                            .expect("the isolate ran with no request in front of it");
                        let body = inbound.body().expect("the request carried no body");
                        loop {
                            match body.next_chunk() {
                                Ok(Some(chunk)) => {
                                    carried += chunk.len();
                                    tail.extend_from_slice(chunk);
                                    if tail.len() > TAIL {
                                        tail.drain(..tail.len() - TAIL);
                                    }
                                    // Sampled here rather than after the loop: what
                                    // the door holds is at its highest *during* the
                                    // crossing, and a reading taken once the body
                                    // has ended is a reading of nothing.
                                    peak = peak.max(nvs_runtime::budget::live_bytes());
                                }
                                Ok(None) => break,
                                Err(message) => {
                                    failed = Some(message.to_string());
                                    break;
                                }
                            }
                        }
                    }
                    // A breach is a `FATAL` and never a throw — `rule:errors/on-limit`, which
                    // `Ctx::memory_breach`'s own doc names — so the other arm is
                    // here to be exhaustive rather than because it can happen.
                    let breach = match (failed, child.memory_breach()) {
                        (Some(message), _) => format!("failed: {message}"),
                        (None, Some(nvs_runtime::Fault::Fatal(message))) => message.to_string(),
                        (None, Some(other)) => format!("{other:?}"),
                        (None, None) => "none".to_owned(),
                    };
                    // `tail` last, because it is the only field carrying bytes the
                    // client chose: everything a case parses is left of it.
                    let said = format!(
                        "carried={carried} held={held} breach={breach} tail={}",
                        String::from_utf8_lossy(&tail),
                        held = peak - base,
                    );
                    child.write_output(said.as_bytes()).expect("a buffer");
                    Value::null()
                });
                Reply::Run(
                    Isolate::new(program, Value::null(), Output::Capture).answering(inbound),
                    supply,
                    None,
                )
            },
        )
    }

    /// `rule:http-server/an-upload-is-received-only-through-files`'s
    /// load-bearing case: a multipart body far larger than
    /// any in-memory bound is received **in full at bounded resident memory**,
    /// asserted against a high-water mark rather than against the request
    /// merely succeeding.
    ///
    /// **The high-water mark is the case.** A door that read the whole 32 MiB
    /// into one buffer and handed it over answers `200` with the same byte
    /// count, so every assertion but the peak is one a buffering server passes.
    /// What is sampled is [`nvs_runtime::budget::live_bytes`] *inside the pull
    /// loop* — the same reading
    /// [`the_upgrading_requests_arena_is_released_while_the_connection_is_open`]
    /// takes, which is per thread and so counts `hyper`'s own read buffer
    /// beside the isolate's arena. Both halves of
    /// [`crate::body`]'s cell are on this one thread by construction, so
    /// nothing the crossing holds is outside the number.
    ///
    /// **The `[limits]` ceiling is the second half, and it is the one an
    /// operator writes.** The request is held to 4 MiB and receives 32 MiB
    /// inside it: [`Ctx::memory_breach`] is what a configured request's
    /// safepoint poll would have raised, and it stays `None`.
    ///
    /// **The body is a real multipart message and the parse is deliberately not
    /// here.** `nvs-stdlib` is not a dependency of this crate, so
    /// `Core\Request::files()` cannot be reached from a `-p nvs-server` test at
    /// all; what this crate owns is the crossing, and what the shape buys is
    /// that the bytes asserted at the end are the closing boundary rather than
    /// a hundredth megabyte of filler. The parse's own bounded-memory case
    /// belongs beside `nvs_stdlib::multipart`.
    #[test]
    fn a_multipart_body_far_over_the_memory_bound_is_received_at_bounded_resident_memory() {
        /// The file part's payload — far past both the ceiling below and
        /// anything `hyper` buffers, so a door that held the body whole crosses
        /// the bound by an order of magnitude rather than by a margin.
        const PAYLOAD: usize = 32 << 20;
        /// One `write_all` of the client's. Nothing depends on the size: the
        /// door reads what the wire gives it, and this only keeps the client
        /// from building 32 MiB of its own to send.
        const BLOCK: usize = 64 * 1024;
        /// The request's `[limits] memory`, roomy in absolute terms and a
        /// thirty-second of the body.
        const CEILING: usize = 4 << 20;
        /// What the crossing may hold at its peak. Measured at **90 KiB** here
        /// — a 371st of the body — and the bound is far above that on purpose:
        /// `hyper`'s h1 read buffer is the largest thing inside the reading and
        /// its own ceiling is 400 KiB, so a platform whose reads fill it, and a
        /// realloc holding both halves while it grows, must stay inside a bound
        /// this case is not otherwise about. It is still a sixteenth of the
        /// body, which is the claim.
        const BOUND: isize = 2 << 20;

        let boundary = "novis-multipart-boundary";
        let opening = format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; \
             filename=\"big.bin\"\r\nContent-Type: application/octet-stream\r\n\r\n"
        );
        let closing = format!("\r\n--{boundary}--\r\n");
        let length = opening.len() + PAYLOAD + closing.len();

        let listener = NvsListener::bind("127.0.0.1:0".parse().expect("a literal address"))
            .expect("the OS refused a port");
        let addr = listener
            .local_addr()
            .expect("a bound listener had no address");

        let sent = closing.clone();
        let client = std::thread::spawn(move || {
            let mut socket = TcpStream::connect(addr).expect("the loopback refused a connection");
            socket
                .write_all(
                    format!(
                        "POST /upload HTTP/1.1\r\nHost: localhost\r\n\
                         Content-Type: multipart/form-data; boundary={boundary}\r\n\
                         Content-Length: {length}\r\nConnection: close\r\n\r\n{opening}"
                    )
                    .as_bytes(),
                )
                .expect("the write failed");
            let block = vec![b'n'; BLOCK];
            for _ in 0..PAYLOAD / BLOCK {
                socket.write_all(&block).expect("a payload write failed");
            }
            socket.write_all(sent.as_bytes()).expect("the tail failed");
            let mut answer = String::new();
            socket
                .read_to_string(&mut answer)
                .expect("the response could not be read");
            answer
        });

        let handler = weigh_the_body(CEILING);
        let answer = served_by(listener, &handler, client);

        assert!(
            answer.contains(&format!("carried={length}")),
            "the body did not reach the program in full: {} bytes were sent",
            length
        );
        assert!(
            answer.ends_with(&closing),
            "the bytes the program saw last were not the closing boundary: {answer}"
        );
        assert!(
            answer.contains("breach=none"),
            "receiving the body crossed the request's own memory ceiling: {answer}"
        );

        let held: isize = answer
            .split("held=")
            .nth(1)
            .and_then(|rest| rest.split(' ').next())
            .expect("the program reported no high-water mark")
            .parse()
            .expect("the high-water mark was not a number");
        assert!(
            held <= BOUND,
            "the crossing held {held} bytes at its peak while carrying {length}, \
             which is past the {BOUND} this body is streamed inside"
        );
    }

    /// One row of the state-bleed suite: a kind of state a run can leave
    /// behind, and what the run after it can see of it.
    ///
    /// The two halves are `fn` pointers rather than closures on purpose — a row
    /// that captured anything would be able to carry the state itself, and the
    /// suite would then be asserting its own fixture.
    struct Bleed {
        /// What is being asked about, and the left half of the answer line.
        what: &'static str,
        /// Run in the first run — the one that must leave no trace.
        plant: fn(&mut Ctx),
        /// Run in the second. [`NOTHING`] is the only passing answer, and
        /// anything else is reported verbatim because *what* bled says more
        /// than a bool does.
        probe: fn(&mut Ctx) -> String,
    }

    /// The marker the suite plants, distinctive enough that finding it anywhere
    /// in the second run's answer is itself the failure.
    const BLED: &str = "bled-c0ffee";

    /// What the planting run leaves in its own response buffer — [`BLED`] plus
    /// a suffix, so a client reading until the first run's *body* cannot stop
    /// on the header carrying the same marker.
    const BLED_OUTPUT: &str = "bled-c0ffee-output";

    /// The only passing answer, for every row and both boundaries.
    const NOTHING: &str = "nothing";

    /// The state-bleed rows: the per-request state a program can reach, one
    /// row per kind, each planted by a run that then ends.
    ///
    /// **Memory is deliberately not a row here.** A run's arena is the one
    /// piece of state a child isolate shares by design —
    /// `rule:security/isolate-shares-nothing`'s "spends its
    /// parent's budget" — so a row asserting a fresh reading would fail the
    /// isolate arm for obeying that rule. What must not survive is the *finished*
    /// run's arena, and that is
    /// [`the_upgrading_requests_arena_is_released_while_the_connection_is_open`]
    /// beside
    /// [`a_multipart_body_far_over_the_memory_bound_is_received_at_bounded_resident_memory`].
    const SUITE: &[Bleed] = &[
        Bleed {
            what: "the request carrier",
            // Planted by the door rather than by the run: a program cannot put
            // a query or a header on its own carrier, which is exactly what
            // makes this the row a shared `Inbound` would fail.
            plant: |_run| {},
            probe: |run| {
                let Some(inbound) = run.inbound() else {
                    return NOTHING.to_owned();
                };
                let mut seen = String::new();
                if inbound.path().contains(BLED) {
                    seen.push_str(" path");
                }
                if inbound.query().contains(BLED) {
                    seen.push_str(" query");
                }
                if inbound
                    .headers()
                    .any(|(_name, value)| String::from_utf8_lossy(value).contains(BLED))
                {
                    seen.push_str(" header");
                }
                if seen.is_empty() {
                    NOTHING.to_owned()
                } else {
                    format!("the first run's{seen}")
                }
            },
        },
        Bleed {
            what: "the request body",
            // Read to the end rather than left: `serve_connection`'s docs say a
            // body no program reads is never drained, so a planting run that
            // ignored it would leave the *wire* dirty and the next request on
            // this connection would never be framed at all — a different
            // failure wearing this one's clothes.
            plant: |run| {
                let Some(inbound) = run.inbound_mut() else {
                    return;
                };
                let Some(body) = inbound.body() else {
                    return;
                };
                while let Ok(Some(_chunk)) = body.next_chunk() {}
            },
            probe: |run| {
                let Some(inbound) = run.inbound_mut() else {
                    return NOTHING.to_owned();
                };
                if !inbound.has_body() {
                    return NOTHING.to_owned();
                }
                let mut carried = 0_usize;
                if let Some(body) = inbound.body() {
                    while let Ok(Some(chunk)) = body.next_chunk() {
                        carried += chunk.len();
                    }
                }
                format!("a carrier holding one, with {carried} byte(s) still to read")
            },
        },
        Bleed {
            what: "the declared response head",
            plant: |run| {
                run.declare_status(418);
                run.declare_content_type("text/x-bled");
                run.declare_header("x-bled", BLED);
            },
            probe: |run| {
                let mut seen = String::new();
                if let Some(status) = run.take_status() {
                    seen.push_str(&format!(" status {status}"));
                }
                if let Some(media) = run.take_content_type() {
                    seen.push_str(&format!(" type {media}"));
                }
                // Counted rather than printed: `DeclaredHeader` is the door's
                // shape and this row is about how many crossed, not which.
                match run.take_headers().len() {
                    0 => {}
                    headers => seen.push_str(&format!(" {headers} header(s)")),
                }
                if seen.is_empty() {
                    NOTHING.to_owned()
                } else {
                    format!("the first run's{seen}")
                }
            },
        },
        Bleed {
            what: "the response buffer",
            plant: |run| {
                run.write_output(BLED_OUTPUT.as_bytes()).expect("a buffer");
            },
            probe: |run| match run.take_buffered_output() {
                Some(bytes) if !bytes.is_empty() => format!("{} byte(s) of it", bytes.len()),
                _ => NOTHING.to_owned(),
            },
        },
    ];

    /// Every row's `plant`, in order — the whole of what the first run does.
    fn plant_the_suite(run: &mut Ctx) {
        for row in SUITE {
            (row.plant)(run);
        }
    }

    /// Every row's `probe`, one answer line each, in the same order.
    fn probe_the_suite(run: &mut Ctx) -> String {
        let mut said = String::new();
        for row in SUITE {
            let answer = (row.probe)(run);
            said.push_str(&format!("{}: {answer}\n", row.what));
        }
        said
    }

    /// The request the planting run is given: the marker in the query, in a
    /// header and in a body, which is the state no program could plant for
    /// itself. Shared by both arms, so the two differ only in what runs second.
    fn planting_request() -> String {
        format!(
            "POST /bleed?leak={BLED} HTTP/1.1\r\nHost: localhost\r\nX-Leak: {BLED}\r\n\
             Content-Length: {}\r\n\r\n{BLED}",
            BLED.len()
        )
    }

    /// The carrier and the connection's half of the body, built the one way
    /// every handler in this module builds them.
    fn carrying(request: Request<Incoming>) -> (nvs_runtime::Inbound, Option<Supply>) {
        let mut inbound = nvs_runtime::Inbound::new(
            request.method().as_str(),
            request.uri().path(),
            request.uri().query().unwrap_or(""),
        );
        let (head, incoming) = request.into_parts();
        for (name, value) in &head.headers {
            inbound.push_header(name.as_str(), value.as_bytes());
        }
        let supply = match crate::body::of(
            &head.headers,
            incoming,
            nvs_config::defaults::LIMITS_UPLOAD_TOTAL,
        ) {
            crate::body::Arrived::Streaming(supply, pull) => {
                inbound.set_body(pull);
                Some(supply)
            }
            crate::body::Arrived::Absent | crate::body::Arrived::TooLarge => None,
        };
        (inbound, supply)
    }

    /// The suite across a **request** boundary: the planting run is one
    /// request, the probing run is the next one down the same connection.
    ///
    /// Returns the second response, whose body is the answer lines.
    fn across_a_request_boundary() -> String {
        let listener = NvsListener::bind("127.0.0.1:0".parse().expect("a literal address"))
            .expect("the OS refused a port");
        let addr = listener
            .local_addr()
            .expect("a bound listener had no address");

        let client = std::thread::spawn(move || {
            let mut socket = TcpStream::connect(addr).expect("the loopback refused a connection");
            socket
                .write_all(planting_request().as_bytes())
                .expect("the write failed");
            // Until the planting run's own body, so nothing of the first
            // response is still on the socket when the second is asked for.
            let mut planted = String::new();
            read_until(&mut socket, BLED_OUTPUT, &mut planted);
            socket
                .write_all(b"GET /clean HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
                .expect("the second write failed");
            let mut answer = String::new();
            socket
                .read_to_string(&mut answer)
                .expect("the response could not be read");
            end_the_loop(addr);
            answer
        });

        let served = Rc::new(Cell::new(0_usize));
        let handler = Rc::new(
            move |request: Request<Incoming>, _origin: Origin, _: &Record| {
                let (inbound, supply) = carrying(request);
                let first = served.get() == 0;
                served.set(served.get() + 1);
                let program: Program = Box::new(move |child: &mut Ctx, _args| {
                    if first {
                        plant_the_suite(child);
                    } else {
                        let said = probe_the_suite(child);
                        child.write_output(said.as_bytes()).expect("a buffer");
                    }
                    Value::null()
                });
                Reply::Run(
                    Isolate::new(program, Value::null(), Output::Capture).answering(inbound),
                    supply,
                    None,
                )
            },
        );
        served_across_requests(listener, &handler, client, wide_open())
    }

    /// The same suite across an **isolate** boundary: the planting run is the
    /// request, and the probing run is a child [`Isolate`] it starts before it
    /// ends — `rule:security/isolate-shares-nothing`'s
    /// `spawn script`, which is the same type the door built the request from.
    ///
    /// Returns the response, whose body is the child's answer lines and
    /// nothing else.
    fn across_an_isolate_boundary() -> String {
        let listener = NvsListener::bind("127.0.0.1:0".parse().expect("a literal address"))
            .expect("the OS refused a port");
        let addr = listener
            .local_addr()
            .expect("a bound listener had no address");

        let client = std::thread::spawn(move || {
            let mut socket = TcpStream::connect(addr).expect("the loopback refused a connection");
            let planting = planting_request().replace("\r\n\r\n", "\r\nConnection: close\r\n\r\n");
            socket
                .write_all(planting.as_bytes())
                .expect("the write failed");
            let mut answer = String::new();
            socket
                .read_to_string(&mut answer)
                .expect("the response could not be read");
            answer
        });

        let handler = Rc::new(|request: Request<Incoming>, _origin: Origin, _: &Record| {
            let (inbound, supply) = carrying(request);
            let program: Program = Box::new(move |child: &mut Ctx, _args| {
                plant_the_suite(child);
                let probing: Program = Box::new(|inner: &mut Ctx, _args| {
                    let said = probe_the_suite(inner);
                    inner.write_output(said.as_bytes()).expect("a buffer");
                    Value::null()
                });
                let done = Isolate::new(probing, Value::null(), Output::Capture)
                    .run(child)
                    .expect("the child isolate refused an argument it was not given");
                // The bytes this run planted are its own and were never a
                // bleed. Dropping them is what leaves both arms' responses
                // carrying the answer lines alone.
                let _planted = child.take_buffered_output();
                child
                    .write_output(&done.output.to_bytes())
                    .expect("a buffer");
                Value::null()
            });
            Reply::Run(
                Isolate::new(program, Value::null(), Output::Capture).answering(inbound),
                supply,
                None,
            )
        });
        served_by(listener, &handler, client)
    }

    /// One worker of the core boundary: this core's listener, the one
    /// connection it serves, and the half of the suite the caller names.
    ///
    /// The handler is built inside the Rust closure because a core's handler is an
    /// [`Rc`] and never crosses a thread — which is the shape under test, not
    /// an accommodation: what the cores share is compiled program text and
    /// nothing else
    /// (`rule:http-server/the-accept-fan-out-is-one-worker-per-core`).
    fn one_bleeding_core(
        listener: std::net::TcpListener,
        planting: bool,
    ) -> impl FnOnce(&mut nvs_host::Scheduler) + Send + 'static {
        move |sched| {
            let mut listener =
                NvsListener::from_std(listener).expect("the OS refused a non-blocking listener");
            let _installed = nvs_host::reactor::install(
                nvs_host::Reactor::new().expect("the OS refused a poll"),
            );
            let handler = Rc::new(
                move |request: Request<Incoming>, _origin: Origin, _: &Record| {
                    let (inbound, supply) = carrying(request);
                    let program: Program = Box::new(move |child: &mut Ctx, _args| {
                        if planting {
                            plant_the_suite(child);
                        } else {
                            let said = probe_the_suite(child);
                            child.write_output(said.as_bytes()).expect("a buffer");
                        }
                        Value::null()
                    });
                    Reply::Run(
                        Isolate::new(program, Value::null(), Output::Capture).answering(inbound),
                        supply,
                        None,
                    )
                },
            );
            sched.spawn(Ctx::new(OutputSink::Sink), TaskRoot::Request, move |_ctx| {
                serve_on_this_core(
                    &mut listener,
                    &handler,
                    Waits::default(),
                    &wide_open(),
                    // This core's own drain and not the process's, which is
                    // one-way for the whole binary.
                    &Draining::detached(),
                    |_note| {},
                    || ControlFlow::Break(()),
                )
                .expect("the accept loop failed");
            });
            run_the_core(sched);
        }
    }

    /// The same suite across a **core** boundary: the planting run is a request
    /// one worker serves, and the probing run is a request the *next* worker
    /// serves, on another pinned thread with a scheduler and a run queue of its
    /// own.
    ///
    /// Two workers on two listeners rather than two connections to one, because
    /// which core the OS hands a connection to is the OS's choice — the
    /// fan-out's own property, and the wrong thing for a case about what
    /// crosses a core to rest on. The planting worker is **joined** before the
    /// probing request is written, so the first run has demonstrably ended and
    /// what it left behind is there to be found.
    ///
    /// Returns the second response, or [`None`] on a host that enumerates no
    /// CPU: such a host is served from the boot thread, so there is no second
    /// core there for the state to be found on.
    fn across_a_core_boundary() -> Option<String> {
        let cpus = nvs_host::cpus();
        let first_cpu = cpus.first().copied()?;
        // One CPU is a fleet of two workers sharing it, which is `nvs serve`'s
        // own answer when a written count is above this machine's parallelism.
        let second_cpu = cpus.get(1).copied().unwrap_or(first_cpu);

        let planting_socket =
            std::net::TcpListener::bind("127.0.0.1:0").expect("the OS refused a port");
        let planting_addr = planting_socket
            .local_addr()
            .expect("a bound listener had no address");
        let probing_socket =
            std::net::TcpListener::bind("127.0.0.1:0").expect("the OS refused a port");
        let probing_addr = probing_socket
            .local_addr()
            .expect("a bound listener had no address");

        let planting_worker =
            nvs_host::Worker::spawn(first_cpu, one_bleeding_core(planting_socket, true))
                .expect("the OS refused a worker thread");
        let probing_worker =
            nvs_host::Worker::spawn(second_cpu, one_bleeding_core(probing_socket, false))
                .expect("the OS refused a worker thread");

        let mut planting =
            TcpStream::connect(planting_addr).expect("the loopback refused a connection");
        planting
            .set_read_timeout(Some(CLIENT_PATIENCE))
            .expect("the socket refused a read timeout");
        planting
            .write_all(
                // Closed after the one request, so this core's tally reaches
                // zero and its worker can be joined below.
                planting_request()
                    .replace("\r\n\r\n", "\r\nConnection: close\r\n\r\n")
                    .as_bytes(),
            )
            .expect("the write failed");
        let mut planted = String::new();
        planting
            .read_to_string(&mut planted)
            .expect("the planting response could not be read");
        assert!(
            planted.contains(BLED_OUTPUT),
            "the planting run left nothing behind to look for: {planted}"
        );
        drop(planting);
        planting_worker.join().expect("the planting core panicked");

        let mut probing =
            TcpStream::connect(probing_addr).expect("the loopback refused a connection");
        probing
            .set_read_timeout(Some(CLIENT_PATIENCE))
            .expect("the socket refused a read timeout");
        probing
            .write_all(b"GET /clean HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
            .expect("the second write failed");
        let mut answer = String::new();
        probing
            .read_to_string(&mut answer)
            .expect("the response could not be read");
        drop(probing);
        probing_worker.join().expect("the probing core panicked");
        Some(answer)
    }

    /// The answer lines of a response, which is its body: one line per row.
    fn answer_lines(answer: &str) -> &str {
        answer
            .split_once("\r\n\r\n")
            .map(|(_head, body)| body)
            .unwrap_or_else(|| panic!("the response had no body at all: {answer}"))
    }

    /// **The state-bleed suite proves nothing leaks between requests, and the
    /// same suite runs across an isolate boundary.**
    ///
    /// **It is one suite run more than once, and the plan says so in the same
    /// breath**: "which the shared `Isolate` makes a parameterisation rather
    /// than a second suite". [`SUITE`] is the rows; an arm differs only in what
    /// the second run *is* — the next request on the connection, a child
    /// isolate the request starts before it ends,
    /// [`the_state_bleed_suite_passes_across_a_core_boundary`]'s request on
    /// another worker, or
    /// [`the_state_bleed_suite_passes_across_a_connection_boundary`]'s isolate
    /// an upgrade opens once the request has ended. Every run is the same
    /// [`Isolate`] type, which is the
    /// property being spent: a second isolation path would make one of these
    /// arms say nothing about the others.
    ///
    /// **Every row answers a string rather than a bool**, so a failure names
    /// what crossed; [`nothing_bled`] is what every arm's answer is held to.
    ///
    /// **The first run's marker is on the wire, not in the fixture.** Its
    /// query, its header and its body all carry [`BLED`], which is state the
    /// door builds and hands over; a run that could only plant what a program
    /// can reach would leave the carrier — the thing a request-scoped design
    /// is most likely to share — untested.
    #[test]
    fn the_state_bleed_suite_passes_within_a_request_and_across_an_isolate_boundary() {
        for (boundary, answer) in [
            (
                "the next request on the connection",
                across_a_request_boundary(),
            ),
            (
                "a child isolate inside the request",
                across_an_isolate_boundary(),
            ),
        ] {
            nothing_bled(boundary, answer_lines(&answer));
        }
    }

    /// The suite's memory row: two requests interleaved on one core, one over
    /// its memory limit and one under it, each checked against its own.
    ///
    /// The tight request arms a small ceiling, is refused an allocation and
    /// parks on a body three bytes short. The roomy request then runs to its
    /// end under a large ceiling, and the tight one resumes once the client
    /// sends the rest. The refusal is sticky and the armed ceiling is the
    /// thread's, so both have to travel with their task across the switch
    /// (`rule:security/isolate-shares-nothing`): a refusal that stayed on the
    /// thread would stop the roomy request, and a ceiling that did not come
    /// back would let the tight one go on allocating.
    ///
    /// The lines come back through `said` and not off the wire, because the
    /// door answers a request that breached its limit with a response of its own.
    #[test]
    fn the_state_bleed_suite_passes_between_two_interleaved_requests() {
        /// The tight request's `[limits] memory`, far below what it asks for.
        const TIGHT: usize = 64 << 10;
        /// The roomy request's, far above it.
        const ROOMY: usize = 64 << 20;
        /// The one allocation both requests ask whether they can afford.
        const ASK: usize = 1 << 20;

        let listener = NvsListener::bind("127.0.0.1:0".parse().expect("a literal address"))
            .expect("the OS refused a port");
        let addr = listener
            .local_addr()
            .expect("a bound listener had no address");
        let (armed, parked) = crossbeam_channel::unbounded::<()>();

        let client = std::thread::spawn(move || {
            let mut tight = TcpStream::connect(addr).expect("the loopback refused a connection");
            tight
                .set_read_timeout(Some(CLIENT_PATIENCE))
                .expect("the socket refused a read timeout");
            tight
                .write_all(
                    b"POST /tight HTTP/1.1\r\nHost: localhost\r\nContent-Length: 4\r\n\
                      Connection: close\r\n\r\nx",
                )
                .expect("the write failed");
            parked
                .recv_timeout(CLIENT_PATIENCE)
                .expect("the tight request never reached its refusal");

            let mut roomy = TcpStream::connect(addr).expect("the loopback refused a connection");
            roomy
                .set_read_timeout(Some(CLIENT_PATIENCE))
                .expect("the socket refused a read timeout");
            roomy
                .write_all(b"GET /roomy HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
                .expect("the second write failed");
            let mut answer = String::new();
            roomy
                .read_to_string(&mut answer)
                .expect("the roomy response could not be read");

            tight
                .write_all(b"yyy")
                .expect("the rest of the body failed");
            let mut rest = String::new();
            tight
                .read_to_string(&mut rest)
                .expect("the tight response could not be read");
            end_the_loop(addr);
            answer
        });

        let said = Rc::new(RefCell::new(Vec::<String>::new()));
        let handler_said = Rc::clone(&said);
        let handler = Rc::new(
            move |request: Request<Incoming>, _origin: Origin, _: &Record| {
                let tight = request.uri().path() == "/tight";
                let (inbound, supply) = carrying(request);
                let said = Rc::clone(&handler_said);
                let armed = armed.clone();
                let program: Program = Box::new(move |child: &mut Ctx, _args| {
                    if !tight {
                        child.set_memory_limit(ROOMY);
                        said.borrow_mut().push(format!(
                            "roomy: affords={} over={} breach={}",
                            nvs_runtime::budget::affords(ASK),
                            child.over_memory_limit(),
                            child.memory_breach().is_some(),
                        ));
                        return Value::null();
                    }
                    child.set_memory_limit(TIGHT);
                    let ceiling = nvs_runtime::budget::armed_ceiling();
                    said.borrow_mut().push(format!(
                        "tight before: affords={}",
                        nvs_runtime::budget::affords(ASK)
                    ));
                    armed.send(()).expect("the client stopped waiting");
                    {
                        let body = child
                            .inbound_mut()
                            .and_then(|inbound| inbound.body())
                            .expect("the tight request carried no body");
                        // Reads to the end, which parks until the client sends
                        // the last three bytes after the roomy request is answered.
                        while let Ok(Some(_chunk)) = body.next_chunk() {}
                    }
                    said.borrow_mut().push(format!(
                        "tight after: affords={} over={} breach={} same ceiling={}",
                        nvs_runtime::budget::affords(ASK),
                        child.over_memory_limit(),
                        child.memory_breach().is_some(),
                        nvs_runtime::budget::armed_ceiling() == ceiling,
                    ));
                    Value::null()
                });
                Reply::Run(
                    Isolate::new(program, Value::null(), Output::Capture).answering(inbound),
                    supply,
                    None,
                )
            },
        );

        let mut listener = listener;
        let mut sched = nvs_host::Scheduler::new();
        let _installed =
            nvs_host::reactor::install(nvs_host::Reactor::new().expect("the OS refused a poll"));
        let mut accepted = 0_usize;
        sched.spawn(Ctx::new(OutputSink::Sink), TaskRoot::Request, move |_ctx| {
            serve_on_this_core(
                &mut listener,
                &handler,
                Waits::default(),
                &wide_open(),
                &Draining::detached(),
                |_note| {},
                // Both requests' connections, then the one `end_the_loop` makes.
                move || {
                    accepted += 1;
                    if accepted < 3 {
                        ControlFlow::Continue(())
                    } else {
                        ControlFlow::Break(())
                    }
                },
            )
            .expect("the accept loop failed");
        });
        run_the_core(&mut sched);
        let answer = client.join().expect("the client thread panicked");

        assert!(
            answer.starts_with("HTTP/1.1 200"),
            "the request under its limit was not answered: {answer}"
        );
        assert_eq!(
            said.borrow().as_slice(),
            [
                "tight before: affords=false",
                "roomy: affords=true over=false breach=false",
                "tight after: affords=false over=true breach=true same ceiling=true",
            ],
            "a request's memory ceiling or refusal crossed to the request interleaved with it"
        );
    }

    /// The same suite, run where the second request lands on **another core**:
    /// a worker of its own, pinned to its own CPU, with its own scheduler, run
    /// queue and handler. The rows are unchanged, which is the point — a third
    /// boundary is a parameter of the one suite and not a suite of its own.
    ///
    /// **A core is the boundary a shared `static` crosses that the other two do
    /// not.** State a request leaves in a thread-local is invisible to the next
    /// core by construction, so the arms above would pass over it; what fails
    /// here is state parked somewhere the whole process reaches, which is
    /// exactly what `rule:http-server/the-accept-fan-out-is-one-worker-per-core`'s
    /// "what the cores share is compiled program text and nothing else" forbids
    /// and what `rule:security/isolate-shares-nothing` makes a run's own.
    #[test]
    fn the_state_bleed_suite_passes_across_a_core_boundary() {
        let Some(answer) = across_a_core_boundary() else {
            return;
        };
        nothing_bled("a request on another core", answer_lines(&answer));
    }

    /// The same suite, run where the second run is the **connection isolate**
    /// an upgrade opens: the upgrading request plants every row and fills
    /// the upgrade slot, and the isolate in the slot probes them once that request
    /// has ended (`rule:concurrency/a-connection-is-a-root-isolate`).
    ///
    /// The request's marker rides on its query, because an upgradable request
    /// carries no body. The probing run writes nowhere a peer reads: the `101`
    /// is the connection's last response, so its answer lines come back
    /// through `said` and not off the wire.
    #[test]
    fn the_state_bleed_suite_passes_across_a_connection_boundary() {
        assert!(
            BLEEDING_UPGRADE.ends_with(BLED),
            "the upgrading request's query no longer carries the marker"
        );
        let said = Rc::new(RefCell::new(String::new()));
        let handler_said = Rc::clone(&said);
        let seen = upgrade_once(
            move || {
                Rc::new(
                    move |request: Request<Incoming>, _origin: Origin, _: &Record| {
                        let (inbound, supply) = carrying(request);
                        let said = Rc::clone(&handler_said);
                        let program: Program = Box::new(move |child: &mut Ctx, _args| {
                            plant_the_suite(child);
                            let probing: Program = Box::new(move |conn: &mut Ctx, _args| {
                                said.borrow_mut().push_str(&probe_the_suite(conn));
                                Value::null()
                            });
                            assert!(
                                Door::Socket.fill(child, probing),
                                "the upgrading request was offered no slot"
                            );
                            Value::null()
                        });
                        Reply::Run(
                            Isolate::new(program, Value::null(), Output::Capture)
                                .answering(inbound),
                            supply,
                            None,
                        )
                    },
                )
            },
            BLEEDING_UPGRADE,
            Door::Socket,
        );
        assert!(
            seen.contains(ACCEPT),
            "the upgrading request was not answered the handshake: {seen}"
        );
        nothing_bled("the connection an upgrade opened", &said.borrow());
    }

    /// The path [`the_state_bleed_suite_passes_across_a_connection_boundary`]
    /// upgrades on, with [`BLED`] in its query.
    const BLEEDING_UPGRADE: &str = "/bleed?leak=bled-c0ffee";

    /// One arm's answer lines, asserted: the row count first, then every row's
    /// own line.
    ///
    /// The count is asserted beside the answers because a row that silently
    /// stopped running would otherwise pass by not contradicting anything — the
    /// row table is the assertion, not the four lines a reader can see. And the
    /// rows that bled are collected rather than asserted one at a time, so a
    /// failure reports every one of them instead of the first in the table.
    fn nothing_bled(boundary: &str, lines: &str) {
        assert_eq!(
            lines.lines().count(),
            SUITE.len(),
            "{boundary}: {} rows ran, and the suite has {}: {lines}",
            lines.lines().count(),
            SUITE.len()
        );
        let bled: Vec<&str> = SUITE
            .iter()
            .filter(|row| {
                let clean = format!("{}: {NOTHING}", row.what);
                !lines.lines().any(|line| line == clean)
            })
            .map(|row| row.what)
            .collect();
        assert!(
            bled.is_empty(),
            "{boundary}: {} bled across it, and the answers were:\n{lines}",
            bled.join(", ")
        );
    }

    /// A handler whose program says which sink it is writing through, so the
    /// response body *is* the carrier's class name.
    fn echo_the_sink() -> Rc<impl Fn(Request<Incoming>, Origin, &Record) -> Reply> {
        Rc::new(|request: Request<Incoming>, _origin: Origin, _: &Record| {
            let inbound = nvs_runtime::Inbound::new(
                request.method().as_str(),
                request.uri().path(),
                request.uri().query().unwrap_or(""),
            );
            let program: Program = Box::new(move |child: &mut Ctx, _args| {
                let said = child.carrier();
                child.write_output(said.as_bytes()).expect("a buffer");
                Value::null()
            });
            Reply::run(Isolate::new(program, Value::null(), Output::Capture).answering(inbound))
        })
    }

    /// `rule:tooling/echo-always-has-a-sink`
    /// 's first row, end to end: inside an HTTP request `echo` writes to the
    /// response body, and what carries those bytes is `Core\Html\Markup`. No
    /// call site on this path says so — the isolate was handed a request, and
    /// that is the whole of what attaches the sink.
    ///
    /// The contrast is the load-bearing half, because that rule's direction is the
    /// fail-closed one. Every other context this path runs is a terminal sink's
    /// and stays one: the coroutine the accept loop runs on and the one a
    /// connection is served on both discard what they are handed, and neither
    /// ever runs a line of a program. `nvs_host::isolate`'s
    /// `an_isolates_echo_takes_the_terminal_sinks_neutralization` is the same
    /// rule at the one line that decides it, over the isolate that is *not*
    /// answering a request.
    #[test]
    fn the_html_sink_is_attached_by_a_request_and_by_nothing_else() {
        let listener = NvsListener::bind("127.0.0.1:0".parse().expect("a literal address"))
            .expect("the OS refused a port");
        let addr = listener
            .local_addr()
            .expect("a bound listener had no address");

        let client = std::thread::spawn(move || {
            let mut socket = TcpStream::connect(addr).expect("the loopback refused a connection");
            socket
                .write_all(b"GET /page HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
                .expect("the write failed");
            let mut answer = String::new();
            socket
                .read_to_string(&mut answer)
                .expect("the response could not be read");
            answer
        });

        let answer = served_by(listener, &echo_the_sink(), client);
        assert!(
            answer.ends_with(nvs_runtime::CARRIER_HTML_MARKUP),
            "the program answering a request was not writing through the HTML sink: {answer}"
        );
        assert_eq!(
            Ctx::new(OutputSink::Sink).carrier(),
            nvs_runtime::CARRIER_CLI_TEXT,
            "the context a connection is served on attached the HTML sink"
        );
        assert_eq!(
            Ctx::buffered().carrier(),
            nvs_runtime::CARRIER_CLI_TEXT,
            "a context that is answering nothing attached the HTML sink"
        );
    }

    /// Runs one accept loop on a scheduler of its own until the client thread
    /// above it is done, and answers what that client read.
    fn served_by<H>(
        listener: NvsListener,
        handler: &Rc<H>,
        client: std::thread::JoinHandle<String>,
    ) -> String
    where
        H: Fn(Request<Incoming>, Origin, &Record) -> Reply + 'static,
    {
        served_under(listener, handler, client, wide_open())
    }

    /// [`served_by`], under a policy the case names — the one thing a request
    /// cannot state about itself, and what `rule:http-server/trusted-proxies-is-empty-and-empty-reads-nothing`'s case is about.
    fn served_under<H>(
        listener: NvsListener,
        handler: &Rc<H>,
        client: std::thread::JoinHandle<String>,
        serving: Serving,
    ) -> String
    where
        H: Fn(Request<Incoming>, Origin, &Record) -> Reply + 'static,
    {
        served_until(
            listener,
            handler,
            client,
            serving,
            || ControlFlow::Break(()),
        )
    }

    /// [`served_under`] for a client that sends a second request on the
    /// connection it already has. The loop's tail begins the drain the moment
    /// it stops accepting, and a drain closes a connection idle between
    /// requests at once (`rule:concurrency/a-drain-closes-a-connection-cleanly`),
    /// so a loop that broke after the one accept would close the connection
    /// between the two requests. The client ends the loop instead, with
    /// [`end_the_loop`] once its last answer is in.
    fn served_across_requests<H>(
        listener: NvsListener,
        handler: &Rc<H>,
        client: std::thread::JoinHandle<String>,
        serving: Serving,
    ) -> String
    where
        H: Fn(Request<Incoming>, Origin, &Record) -> Reply + 'static,
    {
        served_until(
            listener,
            handler,
            client,
            serving,
            until_the_loop_is_ended(),
        )
    }

    /// One more connection, made once a client is done with its own and
    /// dropped unread: what un-parks an accept loop asking
    /// [`until_the_loop_is_ended`], which answers `Break` on it. The
    /// connection it spawns reads end of stream and ends by itself.
    fn end_the_loop(addr: std::net::SocketAddr) {
        drop(TcpStream::connect(addr).expect("the loopback refused the closing connection"));
    }

    /// The `keep_serving` of a case whose client calls [`end_the_loop`]:
    /// `Continue` after the client's own connection, `Break` after the one
    /// that ends the loop.
    fn until_the_loop_is_ended() -> impl FnMut() -> ControlFlow<()> {
        let mut accepted = 0_usize;
        move || {
            accepted += 1;
            if accepted < 2 {
                ControlFlow::Continue(())
            } else {
                ControlFlow::Break(())
            }
        }
    }

    /// [`served_under`], with the `keep_serving` the case names.
    fn served_until<H>(
        mut listener: NvsListener,
        handler: &Rc<H>,
        client: std::thread::JoinHandle<String>,
        serving: Serving,
        keep_serving: impl FnMut() -> ControlFlow<()> + 'static,
    ) -> String
    where
        H: Fn(Request<Incoming>, Origin, &Record) -> Reply + 'static,
    {
        let handler = Rc::clone(handler);
        let mut sched = nvs_host::Scheduler::new();
        let _installed =
            nvs_host::reactor::install(nvs_host::Reactor::new().expect("the OS refused a poll"));
        sched.spawn(Ctx::new(OutputSink::Sink), TaskRoot::Request, move |_ctx| {
            serve_on_this_core(
                &mut listener,
                &handler,
                Waits::default(),
                &serving,
                &Draining::detached(),
                |_note| {},
                keep_serving,
            )
            .expect("the accept loop failed");
        });
        nvs_host::run_until_idle(&mut sched).expect("the loop failed");
        client.join().expect("the client thread panicked")
    }

    /// A valve every case but the last one is not about, beside `rule:http-server/secure-headers-with-nothing-written`'s
    /// shipped header set: `max_in_flight`'s own default ceiling with no memory budget to
    /// admit against.
    fn wide_open() -> Serving {
        Serving::new(
            Arc::new(Admission::new(&Ceiling::of(&Capacity {
                configured: 10_000,
                per_request: None,
                budget: None,
            }))),
            Arc::new(Secure::default()),
            // `rule:http-server/trusted-proxies-is-empty-and-empty-reads-nothing`'s default: nothing written, so no forwarded header
            // is read and every request's peer is its own client.
            Arc::new(Trusted::none()),
            // `rule:http-server/cors-is-closed-until-origins-are-named`'s default: no origin named, so nothing crosses and no
            // CORS header is emitted at all.
            Arc::new(Cors::default()),
            // The configuration of a host with no configuration file anywhere,
            // which is what `nvs_config::Snapshot`'s own `Default` is for: it
            // grants nothing and states no ceiling, so a case about the framing
            // is not also a case about a tree.
            Arc::default(),
        )
    }

    /// [`wide_open`]'s valve over a tree a boot resolved, for the case that is
    /// about the configuration itself.
    ///
    /// **Both halves of the snapshot are filled from `written`**, because the
    /// two are read by different readers: a `[limits]` key is answered off the
    /// table, and everything typed — capabilities, `[http]`, `[server]` — off
    /// the tree beside it. A snapshot carrying one of them is a fixture that
    /// passes a case about the half it filled and says nothing about the other.
    fn booted_on(written: &str) -> Serving {
        Serving::new(
            Arc::new(Admission::new(&Ceiling::of(&Capacity {
                configured: 10_000,
                per_request: None,
                budget: None,
            }))),
            Arc::new(Secure::default()),
            Arc::new(Trusted::none()),
            Arc::new(Cors::default()),
            tree_of(written),
        )
    }

    /// The snapshot of `written`, with both halves filled for
    /// [`booted_on`]'s reason.
    fn tree_of(written: &str) -> Arc<nvs_config::Snapshot> {
        Arc::new(nvs_config::Snapshot {
            config: toml::from_str(written).expect("the tree deserializes"),
            table: written.parse().expect("the tree is TOML"),
            ..Default::default()
        })
    }

    /// `rule:config/the-config-is-an-immutable-snapshot` on the served path: the
    /// tree this instance booted on is what a request reads, and it is written
    /// to the context the answering isolate starts on.
    ///
    /// Asserted through `[limits] cpu_time`, which is the same read
    /// `Ctx::cpu_limit` takes — `nvs_config::Request::get` off the snapshot's
    /// own table — so a request that can print a ceiling here is a request a
    /// watchdog can charge against one
    /// (`rule:http-server/a-wedged-core-is-detected-by-its-deadline`). What the
    /// case fails as is not a wrong number but an absent tree: a context nobody
    /// configured answers `None` to every `[limits]` key and denies every
    /// capability an entry asks for, which is one request served under no
    /// configuration at all rather than under this instance's.
    #[test]
    fn a_served_request_reads_the_tree_the_instance_booted_on() {
        let listener = NvsListener::bind("127.0.0.1:0".parse().expect("a literal address"))
            .expect("the OS refused a port");
        let addr = listener
            .local_addr()
            .expect("a bound listener had no address");
        let client = std::thread::spawn(move || {
            let mut socket = TcpStream::connect(addr).expect("the loopback refused a connection");
            socket
                .write_all(b"GET / HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
                .expect("the write failed");
            let mut answer = String::new();
            socket
                .read_to_string(&mut answer)
                .expect("the response could not be read");
            answer
        });
        // The request's own reading of its own context, which is the only place
        // the answer can be taken from: what a program holds is the child the
        // isolate built, so a tree that reached the connection and no further
        // prints the same absence as one that never arrived.
        let handler = Rc::new(|_request: Request<Incoming>, _origin: Origin, _: &Record| {
            let program: Program = Box::new(move |child: &mut Ctx, _args| {
                let said = match child.config().and_then(|config| config.get("cpu_time")) {
                    Some(written) => format!("cpu_time={written}"),
                    None => "no tree".to_owned(),
                };
                child.write_output(said.as_bytes()).expect("a buffer");
                Value::null()
            });
            Reply::run(Isolate::new(program, Value::null(), Output::Capture))
        });
        let answer = served_under(
            listener,
            &handler,
            client,
            booted_on("[limits]\ncpu_time = \"7s\"\n"),
        );
        assert!(
            answer.ends_with("cpu_time=7s"),
            "the tree this instance booted on did not reach the request: {answer}"
        );
    }

    /// `rule:config/every-matching-app-block-applies-least-specific-first` on
    /// the served path: the door's headers are the host snapshot's, and the
    /// program reads the snapshot its handler chose. The handler also finds the
    /// publish the door answered under, so both come from one publish.
    #[test]
    fn the_door_answers_under_the_host_snapshot_and_the_program_under_its_own() {
        let listener = NvsListener::bind("127.0.0.1:0".parse().expect("a literal address"))
            .expect("the OS refused a port");
        let addr = listener
            .local_addr()
            .expect("a bound listener had no address");
        let client = std::thread::spawn(move || {
            let mut socket = TcpStream::connect(addr).expect("the loopback refused a connection");
            socket
                .write_all(b"GET / HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
                .expect("the write failed");
            let mut answer = String::new();
            socket
                .read_to_string(&mut answer)
                .expect("the response could not be read");
            answer
        });
        // The policies are derived from the host's tree here, where
        // [`booted_on`] hands in the shipped ones.
        let host = tree_of(
            "[limits]\ncpu_time = \"7s\"\n[http.headers]\nreferrer_policy = \"no-referrer\"\n",
        );
        let serving = Serving::new(
            Arc::new(Admission::new(&Ceiling::of(&Capacity {
                configured: 10_000,
                per_request: None,
                budget: None,
            }))),
            Arc::new(Secure::of(host.config.http.as_ref())),
            Arc::new(Trusted::none()),
            Arc::new(Cors::default()),
            Arc::clone(&host),
        );
        let own =
            tree_of("[limits]\ncpu_time = \"3s\"\n[http.headers]\nreferrer_policy = \"origin\"\n");
        let handler = Rc::new(
            move |_: Request<Incoming>, _origin: Origin, record: &Record| {
                let published = record.published();
                assert!(
                    Arc::ptr_eq(published.host(), &host),
                    "the publish on the request is not the one the door answers under"
                );
                let program: Program = Box::new(move |child: &mut Ctx, _args| {
                    let said = match child.config().and_then(|config| config.get("cpu_time")) {
                        Some(written) => format!("cpu_time={written}"),
                        None => "no tree".to_owned(),
                    };
                    child.write_output(said.as_bytes()).expect("a buffer");
                    Value::null()
                });
                Reply::Run(
                    Isolate::new(program, Value::null(), Output::Capture),
                    None,
                    Some(Arc::clone(&own)),
                )
            },
        );
        let answer = served_under(listener, &handler, client, serving);
        assert!(
            answer.ends_with("cpu_time=3s"),
            "the program did not run under the snapshot its handler chose: {answer}"
        );
        let lower = answer.to_ascii_lowercase();
        assert!(
            lower.contains("referrer-policy: no-referrer\r\n"),
            "the door did not answer with the host snapshot's headers: {answer}"
        );
    }

    /// A server over a holder `current`, with the policy of the tree it holds.
    fn serving_over(current: &Arc<nvs_config::Current>) -> Serving {
        Serving::live(
            Arc::new(Admission::new(&Ceiling::of(&Capacity {
                configured: 10_000,
                per_request: None,
                budget: None,
            }))),
            Arc::new(Secure::of(current.load().config.http.as_ref())),
            Arc::new(Trusted::none()),
            Arc::new(Cors::default()),
            Arc::clone(current),
        )
    }

    /// One request on an open keep-alive connection, read up to its body.
    fn ask_on(socket: &mut TcpStream, path: &str) -> String {
        socket
            .write_all(format!("GET {path} HTTP/1.1\r\nHost: localhost\r\n\r\n").as_bytes())
            .expect("the write failed");
        let mut seen = String::new();
        read_until(socket, &format!("hello {path}"), &mut seen);
        seen
    }

    /// `rule:config/the-config-is-an-immutable-snapshot`: a core keeps a record
    /// of the standing publish, and a publish between two requests on one
    /// connection reaches the second. The policy header is the core's own
    /// render of the new tree.
    #[test]
    fn a_reload_between_two_requests_on_one_core_reaches_the_second() {
        let listener = NvsListener::bind("127.0.0.1:0".parse().expect("a literal address"))
            .expect("the OS refused a port");
        let addr = listener
            .local_addr()
            .expect("a bound listener had no address");
        let current = Arc::new(nvs_config::Current::new(tree_of(
            "[http.headers]\nreferrer_policy = \"no-referrer\"\n",
        )));
        let serving = serving_over(&current);
        let client = std::thread::spawn(move || {
            let mut socket = TcpStream::connect(addr).expect("the loopback refused a connection");
            let first = ask_on(&mut socket, "/first");
            current
                .publish(nvs_config::Snapshot::clone(&tree_of(
                    "[http.headers]\nreferrer_policy = \"origin\"\n",
                )))
                .expect("the tree publishes");
            socket
                .write_all(b"GET /second HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
                .expect("the write failed");
            let mut second = String::new();
            socket
                .read_to_string(&mut second)
                .expect("the response could not be read");
            end_the_loop(addr);
            format!("{first}\n=====\n{second}")
        });
        let answer = served_across_requests(listener, &echo_the_path(), client, serving);
        let lower = answer.to_ascii_lowercase();
        let (first, second) = lower
            .split_once("\n=====\n")
            .expect("the client answers both requests");
        assert!(
            first.contains("referrer-policy: no-referrer\r\n"),
            "the first request was not answered under the boot tree: {answer}"
        );
        assert!(
            second.contains("referrer-policy: origin\r\n"),
            "the second request was not answered under the published tree: {answer}"
        );
    }

    /// `rule:testing/perf-two-mechanisms`: under a standing configuration the
    /// door reads its core's record, so twenty requests after a warm-up take
    /// neither the holder's lock nor a policy lock.
    #[cfg(debug_assertions)]
    #[test]
    fn the_door_takes_no_lock_under_the_standing_configuration() {
        use nvs_diagnostics::shared::{Line, Shared};
        const ASKED: usize = 21;
        let listener = NvsListener::bind("127.0.0.1:0".parse().expect("a literal address"))
            .expect("the OS refused a port");
        let addr = listener
            .local_addr()
            .expect("a bound listener had no address");
        let current = Arc::new(nvs_config::Current::new(tree_of(
            "[http.headers]\nreferrer_policy = \"no-referrer\"\n",
        )));
        let serving = serving_over(&current);
        let client = std::thread::spawn(move || {
            let mut socket = TcpStream::connect(addr).expect("the loopback refused a connection");
            for at in 0..ASKED {
                ask_on(&mut socket, &format!("/r{at}x"));
            }
            drop(socket);
            end_the_loop(addr);
            String::new()
        });
        // Sized for every reading up front, so a push allocates nothing.
        let readings = Rc::new(RefCell::new(Vec::<Shared>::with_capacity(ASKED)));
        let echo = echo_the_path();
        let handler = Rc::new({
            let readings = Rc::clone(&readings);
            move |request: Request<Incoming>, origin: Origin, record: &Record| {
                readings.borrow_mut().push(Shared::now());
                echo(request, origin, record)
            }
        });
        served_across_requests(listener, &handler, client, serving);
        let readings = readings.borrow();
        assert_eq!(readings.len(), ASKED, "every request reached the handler");
        let counted = readings[ASKED - 1].since(readings[0]);
        assert_eq!(
            (counted.on(Line::CurrentLock), counted.on(Line::PolicyLock)),
            (0, 0),
            "the door took a lock under the standing configuration: {counted:?}"
        );
    }

    /// Reads until `needle` has arrived, so a test can stop in the middle of a
    /// keep-alive connection without parsing the framing itself.
    ///
    /// **It stops on the needle's last byte and takes nothing past it**, which
    /// is why it reads one byte at a time rather than in chunks. What follows a
    /// handshake on these sockets is the server's own framing, and a chunked
    /// read is free to return it in the same buffer as the head — bytes this
    /// helper would then hold, out of reach of the `tungstenite::WebSocket` the
    /// caller builds over the socket next, which starts with an empty buffer of
    /// its own. The peer reads EOF where a close frame was, and calls that a
    /// reset. A loaded machine is what makes it happen: the server writes both
    /// before the client thread is scheduled for its first read, so the two
    /// arrive coalesced. The server side of the same seam answers it by handing
    /// `Framed::new` the bytes it over-read (`crate::socket`'s `Prefixed`);
    /// here there is nowhere to hand them, so none are taken.
    fn read_until(socket: &mut TcpStream, needle: &str, seen: &mut String) {
        let mut buffer = seen.as_bytes().to_vec();
        while !buffer
            .windows(needle.len())
            .any(|at| at == needle.as_bytes())
        {
            let mut byte = [0_u8; 1];
            let read = socket.read(&mut byte).expect("the read failed");
            assert!(
                read > 0,
                "the connection closed before {needle:?}: {}",
                String::from_utf8_lossy(&buffer)
            );
            buffer.push(byte[0]);
        }
        *seen = String::from_utf8_lossy(&buffer).into_owned();
    }

    /// The whole seam end to end: a socket in, `hyper`'s framing over the
    /// parking stream, a coroutine per connection, and an answer out.
    #[test]
    fn one_connection_gets_one_response() {
        let mut listener = NvsListener::bind("127.0.0.1:0".parse().expect("a literal address"))
            .expect("the OS refused a port");
        let addr = listener
            .local_addr()
            .expect("a bound listener had no address");

        let client = std::thread::spawn(move || {
            let mut socket = TcpStream::connect(addr).expect("the loopback refused a connection");
            socket
                .write_all(b"GET /hello HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
                .expect("the write failed");
            let mut answer = String::new();
            socket
                .read_to_string(&mut answer)
                .expect("the response could not be read");
            answer
        });

        let mut sched = nvs_host::Scheduler::new();
        let _installed =
            nvs_host::reactor::install(nvs_host::Reactor::new().expect("the OS refused a poll"));
        sched.spawn(Ctx::new(OutputSink::Sink), TaskRoot::Request, move |_ctx| {
            serve_on_this_core(
                &mut listener,
                &echo_the_path(),
                Waits::default(),
                &wide_open(),
                &Draining::detached(),
                |_note| {},
                || ControlFlow::Break(()),
            )
            .expect("the accept loop failed");
        });
        nvs_host::run_until_idle(&mut sched).expect("the loop failed");

        let answer = client.join().expect("the client thread panicked");
        assert!(
            answer.starts_with("HTTP/1.1 200 OK\r\n"),
            "the connection did not answer with a response: {answer}"
        );
        assert!(
            answer.to_ascii_lowercase().contains("content-length: 12"),
            "an answer whose length was known was not sent with one: {answer}"
        );
        assert!(
            answer.ends_with("hello /hello"),
            "the response did not carry the handler's body: {answer}"
        );
    }

    /// A handler over a one-row route table, so that the request it answers
    /// carries `rule:routing/matched-once-before-the-handler`'s match — which
    /// is the only thing a route's path pattern can be read off.
    ///
    /// The table is built here rather than handed in because it is the door's
    /// own: [`crate::route::take`] runs where the unit and the request are both
    /// in hand, which in a server is this Rust closure.
    fn echo_under_a_named_route() -> Rc<impl Fn(Request<Incoming>, Origin, &Record) -> Reply> {
        let routes = Rc::new(nvs_runtime::routes::Routes::new(vec![
            nvs_runtime::routes::Route::new(
                "Get",
                "/products/{id}",
                "App\\Products::show",
                None,
                vec![nvs_runtime::routes::Capture {
                    name: "id".to_owned(),
                    conv: nvs_runtime::routes::CaptureConv::Uint,
                }],
            ),
        ]));
        Rc::new(
            move |request: Request<Incoming>, _origin: Origin, _: &Record| {
                let mut inbound = nvs_runtime::Inbound::new(
                    request.method().as_str(),
                    request.uri().path(),
                    request.uri().query().unwrap_or(""),
                );
                crate::route::take(&routes, &mut inbound);
                let program: Program = Box::new(|child: &mut Ctx, _args| {
                    child.write_output(b"ok").expect("a buffer");
                    Value::null()
                });
                Reply::run(Isolate::new(program, Value::null(), Output::Capture).answering(inbound))
            },
        )
    }

    /// `rule:observability/a-registry-is-per-core-and-nothing-reads-it` on the
    /// served path: the core that accepts builds the registry `[metrics]` asks
    /// for, and the request it answers is counted on that registry under
    /// `rule:observability/route-label-is-the-path-pattern`'s declared name.
    ///
    /// **Both series and the label together**, because each is a different
    /// failure: a counter with no histogram beside it is a door that recorded
    /// half of what `rule:observability/default-series` promises, and a count
    /// under the empty label is a door that reached the registry without
    /// reaching the match — the one thing that cannot be re-derived once
    /// `Isolate::start` has taken the carrier.
    ///
    /// The registry is read back on **this** thread and that is the assertion's
    /// own point rather than a convenience of the fixture: `run_until_idle`
    /// drives the core on the caller's thread, so the cell the counts landed in
    /// is the serving core's and no other's.
    #[test]
    fn every_serving_core_owns_a_registry_and_counts_each_request_under_its_route_label() {
        let mut listener = NvsListener::bind("127.0.0.1:0".parse().expect("a literal address"))
            .expect("the OS refused a port");
        let addr = listener
            .local_addr()
            .expect("a bound listener had no address");

        let client = std::thread::spawn(move || {
            let mut socket = TcpStream::connect(addr).expect("the loopback refused a connection");
            socket
                .write_all(
                    b"GET /products/42 HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
                )
                .expect("the write failed");
            let mut answer = String::new();
            socket
                .read_to_string(&mut answer)
                .expect("the response could not be read");
            answer
        });

        let mut sched = nvs_host::Scheduler::new();
        let _installed =
            nvs_host::reactor::install(nvs_host::Reactor::new().expect("the OS refused a poll"));
        sched.spawn(Ctx::new(OutputSink::Sink), TaskRoot::Request, move |_ctx| {
            serve_on_this_core(
                &mut listener,
                &echo_under_a_named_route(),
                Waits::default(),
                &booted_on("[metrics]\nexporter = \"prometheus\"\n"),
                &Draining::detached(),
                |_note| {},
                || ControlFlow::Break(()),
            )
            .expect("the accept loop failed");
        });
        nvs_host::run_until_idle(&mut sched).expect("the loop failed");

        let answer = client.join().expect("the client thread panicked");
        assert!(
            answer.starts_with("HTTP/1.1 200 OK\r\n"),
            "the connection did not answer with a response: {answer}"
        );

        let registry = crate::metrics::on_this_core()
            .expect("a core serving a tree that names an exporter built a registry");
        let labels = [
            ("method", "GET"),
            ("status", "200"),
            ("route", "/products/{id}"),
        ];
        assert_eq!(
            registry.read("nvs_requests_total", &labels),
            Some(&crate::metrics::Value::Counter(1)),
            "the request was not counted under its route's declared name"
        );
        let Some(crate::metrics::Value::Histogram(took)) =
            registry.read("nvs_request_duration_seconds", &labels)
        else {
            panic!("the duration series exists beside the counter");
        };
        assert_eq!(took.count, 1);
    }

    /// `rule:http-server/a-unix-socket-listener`'s claim that a request over
    /// the socket is byte-identical to the same request over TCP, asserted as
    /// the same case over the other family.
    ///
    /// It is the whole of what [`Listening`] and `nvs_host::NvsConnection`
    /// exist for, and the only test that runs their Unix arms: everything past
    /// the accept — `hyper`'s framing, the coroutine per connection, the
    /// handler, the answer — is reached through the same two functions as
    /// above, so a variant whose `poll_read` or `poll_write` went to the wrong
    /// socket would fail here and nowhere else. The trust half is not asserted
    /// here but in `crate::forwarded`, where the arrival is read.
    #[cfg(unix)]
    #[test]
    fn one_connection_over_a_unix_socket_gets_the_same_response() {
        let (_dir, path) = nvs_repo::socket("serve.sock");
        let mut listener =
            nvs_host::NvsUnixListener::bind(&path).expect("the OS refused a socket path");

        let asked = path.clone();
        let client = std::thread::spawn(move || {
            let mut socket = std::os::unix::net::UnixStream::connect(&asked)
                .expect("the socket refused a connection");
            socket
                .write_all(b"GET /hello HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
                .expect("the write failed");
            let mut answer = String::new();
            socket
                .read_to_string(&mut answer)
                .expect("the response could not be read");
            answer
        });

        let mut sched = nvs_host::Scheduler::new();
        let _installed =
            nvs_host::reactor::install(nvs_host::Reactor::new().expect("the OS refused a poll"));
        sched.spawn(Ctx::new(OutputSink::Sink), TaskRoot::Request, move |_ctx| {
            serve_on_this_core(
                &mut listener,
                &echo_the_path(),
                Waits::default(),
                &wide_open(),
                &Draining::detached(),
                |_note| {},
                || ControlFlow::Break(()),
            )
            .expect("the accept loop failed");
        });
        nvs_host::run_until_idle(&mut sched).expect("the loop failed");

        let answer = client.join().expect("the client thread panicked");
        assert!(
            answer.starts_with("HTTP/1.1 200 OK\r\n") && answer.ends_with("hello /hello"),
            "the same request over a socket path was answered differently: {answer}"
        );
    }

    /// How long a smuggling case waits for the second response it asserts never
    /// arrives, on a connection the server is keeping alive.
    ///
    /// Short on purpose, because every row spends it: loopback delivery of a
    /// response already written is microseconds, so this is three orders of
    /// magnitude of headroom, and a machine too loaded to answer inside it is a
    /// machine that would not have produced the second response either.
    const SMUGGLED_PATIENCE: Duration = Duration::from_millis(500);

    /// One connection, the exact bytes a case names, and everything the peer
    /// read back before the server closed or the wait ran out.
    ///
    /// **The client neither asks for `Connection: close` nor half-closes**, and
    /// that is the whole reason this is not [`served_by`] with a literal in it.
    /// Either one ends the connection on the *client's* say-so, and then a door
    /// that had answered a request nobody made would look exactly like a door
    /// that had not: the count this suite asserts on would be one either way.
    /// Measured — the half-closing draft of this fixture read one response back
    /// from a genuinely pipelined pair. So the connection is left open and the
    /// absence of a second response is a bounded wait instead.
    fn read_back(raw: &[u8]) -> String {
        let listener = NvsListener::bind("127.0.0.1:0".parse().expect("a literal address"))
            .expect("the OS refused a port");
        let addr = listener
            .local_addr()
            .expect("a bound listener had no address");
        let payload = raw.to_vec();
        let client = std::thread::spawn(move || {
            let mut socket = TcpStream::connect(addr).expect("the loopback refused a connection");
            socket
                .set_read_timeout(Some(SMUGGLED_PATIENCE))
                .expect("the socket refused a read timeout");
            socket.write_all(&payload).expect("the write failed");
            let mut seen = Vec::new();
            let mut chunk = [0_u8; 4096];
            while let Ok(read) = socket.read(&mut chunk) {
                if read == 0 {
                    break;
                }
                seen.extend_from_slice(&chunk[..read]);
            }
            String::from_utf8_lossy(&seen).into_owned()
        });
        served_by(listener, &echo_the_path(), client)
    }

    /// How many responses one connection carried back.
    fn responses(answer: &str) -> usize {
        answer.matches("HTTP/1.1 ").count()
    }

    /// The request smuggling suite — `rule:http-server/two-deployments-and-nothing-a-proxy-owns`'s last paragraph, which is
    /// the one place that rule does *not* delegate to the proxy: smuggling is a
    /// proxy/origin parser differential, so the deployment that always has a
    /// proxy in front is exactly the one where a lenient origin is dangerous,
    /// and `rule:errors/ambiguous-input-refused`
    /// stands whole here.
    ///
    /// **Every row is one payload down one connection, and the property is the
    /// same for all of them: the peer gets back exactly one response, and it is
    /// never the smuggled request's.** That is asserted by *counting* status
    /// lines rather than by looking for `/smuggled` alone — a door that answered
    /// the hidden request with a `400` would pass the search and fail the count,
    /// and the count is what a proxy in front would be desynchronised by.
    ///
    /// **The tables differ only in where the ambiguity sits**, and each
    /// asserts the thing that makes the peer's next request unsmuggleable: a
    /// head this door cannot read or two parsers would frame differently is
    /// refused before the handler; a head that is unambiguous is answered even though the body
    /// framing behind it then falls apart, and the bytes after that die with
    /// the connection. **No row lets a second request through**, which is the
    /// only thing a proxy in front can be desynchronised by.
    #[test]
    fn the_request_smuggling_suite_passes() {
        // Ambiguous in the head, and refused there: one framing spelled twice
        // and disagreeing with itself, or a spelling only one of two parsers
        // would see at all.
        let refused: [(&str, &[u8]); 16] = [
            (
                "two lengths that agree",
                b"POST /outer HTTP/1.1\r\nHost: localhost\r\nContent-Length: 0\r\nContent-Length: 0\r\n\r\nGET /smuggled HTTP/1.1\r\nHost: localhost\r\n\r\n",
            ),
            (
                "one length header carrying the same value twice",
                b"POST /outer HTTP/1.1\r\nHost: localhost\r\nContent-Length: 0, 0\r\n\r\nGET /smuggled HTTP/1.1\r\nHost: localhost\r\n\r\n",
            ),
            (
                "a bare LF ending the request line",
                b"POST /outer HTTP/1.1\nHost: localhost\r\nContent-Length: 0\r\n\r\nGET /smuggled HTTP/1.1\r\nHost: localhost\r\n\r\n",
            ),
            (
                "a bare LF ending a header line",
                b"POST /outer HTTP/1.1\r\nHost: localhost\nContent-Length: 0\r\n\r\nGET /smuggled HTTP/1.1\r\nHost: localhost\r\n\r\n",
            ),
            (
                // HTTP Garden's: a reader that skips an empty line before the
                // request line accepts this, and one that does not sees no
                // request at all.
                "a bare LF before the request line",
                b"\nPOST /outer HTTP/1.1\r\nHost: localhost\r\nContent-Length: 0\r\n\r\nGET /smuggled HTTP/1.1\r\nHost: localhost\r\n\r\n",
            ),
            (
                "two lengths that disagree",
                b"POST /outer HTTP/1.1\r\nHost: localhost\r\nContent-Length: 0\r\nContent-Length: 46\r\n\r\nGET /smuggled HTTP/1.1\r\nHost: localhost\r\n\r\n",
            ),
            (
                "one length header carrying two values",
                b"POST /outer HTTP/1.1\r\nHost: localhost\r\nContent-Length: 0, 46\r\n\r\nGET /smuggled HTTP/1.1\r\nHost: localhost\r\n\r\n",
            ),
            (
                "a length that is not a number",
                b"POST /outer HTTP/1.1\r\nHost: localhost\r\nContent-Length: +46\r\n\r\nGET /smuggled HTTP/1.1\r\nHost: localhost\r\n\r\n",
            ),
            (
                "an encoding a proxy might read as chunked",
                b"POST /outer HTTP/1.1\r\nHost: localhost\r\nTransfer-Encoding: xchunked\r\n\r\n0\r\n\r\nGET /smuggled HTTP/1.1\r\nHost: localhost\r\n\r\n",
            ),
            (
                "a space before the colon",
                b"POST /outer HTTP/1.1\r\nHost: localhost\r\nTransfer-Encoding : chunked\r\nContent-Length: 46\r\n\r\nGET /smuggled HTTP/1.1\r\nHost: localhost\r\n\r\n",
            ),
            (
                "a fold hiding a second length",
                b"POST /outer HTTP/1.1\r\nHost: localhost\r\nContent-Length: 0\r\n\tContent-Length: 46\r\n\r\nGET /smuggled HTTP/1.1\r\nHost: localhost\r\n\r\n",
            ),
            (
                "a fold that starts with a space",
                b"POST /outer HTTP/1.1\r\nHost: localhost\r\nContent-Length: 0\r\n Content-Length: 43\r\n\r\nGET /smuggled HTTP/1.1\r\nHost: localhost\r\n\r\n",
            ),
            (
                "one length header carrying the same value twice, far apart",
                b"POST /outer HTTP/1.1\r\nHost: localhost\r\nContent-Length: 0                                                            , 0\r\n\r\nGET /smuggled HTTP/1.1\r\nHost: localhost\r\n\r\n",
            ),
            (
                "an empty encoding beside a length",
                b"POST /outer HTTP/1.1\r\nHost: localhost\r\nTransfer-Encoding: \r\nContent-Length: 43\r\n\r\nGET /smuggled HTTP/1.1\r\nHost: localhost\r\n\r\n",
            ),
            (
                // APP-3: RFC 9112 lets a server frame this by the encoding, and
                // on main `hyper` did and answered `201`. A proxy in front may
                // have framed it by the length.
                "a length and a chunked encoding at once",
                b"POST /outer HTTP/1.1\r\nHost: localhost\r\nContent-Length: 6\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n\r\nGET /smuggled HTTP/1.1\r\nHost: localhost\r\n\r\n",
            ),
            (
                "a chunked encoding and a length, in the other order",
                b"POST /outer HTTP/1.1\r\nHost: localhost\r\nTransfer-Encoding: chunked\r\nContent-Length: 4\r\n\r\n0\r\n\r\nGET /smuggled HTTP/1.1\r\nHost: localhost\r\n\r\n",
            ),
        ];
        for (technique, payload) in refused {
            let answer = read_back(payload);
            assert_eq!(
                responses(&answer),
                1,
                "{technique}: the peer got more than the one refusal it is owed: {answer:?}"
            );
            assert!(
                answer.starts_with("HTTP/1.1 400 "),
                "{technique}: an ambiguous head was repaired rather than refused: {answer:?}"
            );
            assert!(
                !answer.contains("hello /outer"),
                "{technique}: a head nobody could frame reached the handler: {answer:?}"
            );
            assert!(
                !answer.contains("hello /smuggled"),
                "{technique}: the hidden request was answered: {answer:?}"
            );
        }

        // Ambiguous in the path, and refused at the door: a proxy that
        // normalises it routes by a different path than a mount is selected
        // by. The answer closes the connection, so the request behind it is
        // never read.
        let paths: [(&str, &[u8]); 5] = [
            (
                "a dot-dot segment",
                b"GET /blog/../admin HTTP/1.1\r\nHost: localhost\r\n\r\nGET /smuggled HTTP/1.1\r\nHost: localhost\r\n\r\n",
            ),
            (
                "a single-dot segment",
                b"GET /./admin HTTP/1.1\r\nHost: localhost\r\n\r\nGET /smuggled HTTP/1.1\r\nHost: localhost\r\n\r\n",
            ),
            (
                "a dot-dot segment percent-encoded",
                b"GET /blog/%2E%2e/admin HTTP/1.1\r\nHost: localhost\r\n\r\nGET /smuggled HTTP/1.1\r\nHost: localhost\r\n\r\n",
            ),
            (
                "an encoded slash",
                b"GET /blog%2Fadmin HTTP/1.1\r\nHost: localhost\r\n\r\nGET /smuggled HTTP/1.1\r\nHost: localhost\r\n\r\n",
            ),
            (
                "an encoded backslash",
                b"GET /blog%5cadmin HTTP/1.1\r\nHost: localhost\r\n\r\nGET /smuggled HTTP/1.1\r\nHost: localhost\r\n\r\n",
            ),
        ];
        for (technique, payload) in paths {
            let answer = read_back(payload);
            assert_eq!(
                responses(&answer),
                1,
                "{technique}: the peer got more than the one refusal it is owed: {answer:?}"
            );
            assert!(
                answer.starts_with("HTTP/1.1 400 "),
                "{technique}: an ambiguous path was not refused: {answer:?}"
            );
            assert!(
                answer.to_ascii_lowercase().contains("connection: close"),
                "{technique}: the door kept the connection open: {answer:?}"
            );
            assert!(
                !answer.contains("hello "),
                "{technique}: a refused path reached the handler: {answer:?}"
            );
        }

        // Unambiguous in the head and broken behind it: the outer request is
        // owed an answer by the time those bytes are read, so what is asserted
        // is only that they never become a request of their own. The rows after
        // the first two are the published chunk-framing payloads, each a
        // chunk line a proxy may read differently.
        let broken: [(&str, &[u8]); 8] = [
            (
                "a chunk size that is not hexadecimal",
                b"POST /outer HTTP/1.1\r\nHost: localhost\r\nTransfer-Encoding: chunked\r\n\r\n0x2c\r\nGET /smuggled HTTP/1.1\r\nHost: localhost\r\n\r\n",
            ),
            (
                "a chunked terminator ended with a bare LF",
                b"POST /outer HTTP/1.1\r\nHost: localhost\r\nTransfer-Encoding: chunked\r\n\r\n0\n\nGET /smuggled HTTP/1.1\r\nHost: localhost\r\n\r\n",
            ),
            (
                "a bare LF inside a chunk extension",
                b"POST /outer HTTP/1.1\r\nHost: localhost\r\nTransfer-Encoding: chunked\r\n\r\n2;\nxx\r\n0\r\n\r\nGET /smuggled HTTP/1.1\r\nHost: localhost\r\n\r\n",
            ),
            (
                "a bare CR inside a chunk extension",
                b"POST /outer HTTP/1.1\r\nHost: localhost\r\nTransfer-Encoding: chunked\r\n\r\n2;\rxx\r\n0\r\n\r\nGET /smuggled HTTP/1.1\r\nHost: localhost\r\n\r\n",
            ),
            (
                "a chunk size line ended with a bare LF",
                b"POST /outer HTTP/1.1\r\nHost: localhost\r\nTransfer-Encoding: chunked\r\n\r\n2\nxx\r\n0\r\n\r\nGET /smuggled HTTP/1.1\r\nHost: localhost\r\n\r\n",
            ),
            (
                "chunk data longer than its size",
                b"POST /outer HTTP/1.1\r\nHost: localhost\r\nTransfer-Encoding: chunked\r\n\r\n2\r\nxxyy\r\n0\r\n\r\nGET /smuggled HTTP/1.1\r\nHost: localhost\r\n\r\n",
            ),
            (
                "a chunk size past 64 bits",
                b"POST /outer HTTP/1.1\r\nHost: localhost\r\nTransfer-Encoding: chunked\r\n\r\n10000000000000002\r\nxx\r\n0\r\n\r\nGET /smuggled HTTP/1.1\r\nHost: localhost\r\n\r\n",
            ),
            (
                "a trailer line ended with a bare LF",
                b"POST /outer HTTP/1.1\r\nHost: localhost\r\nTransfer-Encoding: chunked\r\n\r\n0\r\nX: y\n\r\nGET /smuggled HTTP/1.1\r\nHost: localhost\r\n\r\n",
            ),
        ];
        for (technique, payload) in broken {
            let answer = read_back(payload);
            assert_eq!(
                responses(&answer),
                1,
                "{technique}: the peer got a second response: {answer:?}"
            );
            assert!(
                !answer.contains("hello /smuggled"),
                "{technique}: the hidden request was answered: {answer:?}"
            );
        }

        // A body a server could answer without reading: on a `GET`, and behind
        // an `Expect`, with the hidden request as the whole body. The body is
        // read by its length all the same, so the peer gets one final response.
        // A `100 Continue` is not counted, because it is not an answer.
        let bodies: [(&str, &[u8]); 3] = [
            (
                "a length on a GET",
                b"GET /outer HTTP/1.1\r\nHost: localhost\r\nContent-Length: 43\r\n\r\nGET /smuggled HTTP/1.1\r\nHost: localhost\r\n\r\n",
            ),
            (
                "a body sent at once behind an Expect",
                b"POST /outer HTTP/1.1\r\nHost: localhost\r\nExpect: 100-continue\r\nContent-Length: 43\r\n\r\nGET /smuggled HTTP/1.1\r\nHost: localhost\r\n\r\n",
            ),
            (
                "an Expect value no server knows",
                b"POST /outer HTTP/1.1\r\nHost: localhost\r\nExpect: y 100-continue\r\nContent-Length: 43\r\n\r\nGET /smuggled HTTP/1.1\r\nHost: localhost\r\n\r\n",
            ),
        ];
        for (technique, payload) in bodies {
            let answer = read_back(payload);
            let interim = answer.matches("HTTP/1.1 100 ").count();
            assert_eq!(
                responses(&answer) - interim,
                1,
                "{technique}: the peer got a second response: {answer:?}"
            );
            assert!(
                answer.contains("hello /outer"),
                "{technique}: the request the peer made was not answered: {answer:?}"
            );
            assert!(
                !answer.contains("hello /smuggled"),
                "{technique}: the hidden request was answered: {answer:?}"
            );
        }

        // The control, and the reason the counting above is worth anything: two
        // requests the peer really did make, down one connection, are answered
        // twice. A door that answered nothing after the first response would
        // pass every row above and fail here.
        let pipelined = read_back(
            b"GET /first HTTP/1.1\r\nHost: localhost\r\n\r\nGET /second HTTP/1.1\r\nHost: localhost\r\n\r\n",
        );
        assert_eq!(
            responses(&pipelined),
            2,
            "two pipelined requests were not both answered: {pipelined:?}"
        );
        assert!(
            pipelined.contains("hello /first") && pipelined.contains("hello /second"),
            "a pipelined pair was answered out of its own bodies: {pipelined:?}"
        );

        // The control for the path rows: a path that is unusual but means the
        // same to every reader reaches the handler as it was written, and the
        // connection stays open for the request after it.
        let unusual = read_back(
            b"GET /a..b/.hidden/...%252e%2e%2e%2e HTTP/1.1\r\nHost: localhost\r\n\r\nGET /second HTTP/1.1\r\nHost: localhost\r\n\r\n",
        );
        assert_eq!(
            responses(&unusual),
            2,
            "an unusual path closed the connection: {unusual:?}"
        );
        assert!(
            unusual.contains("hello /a..b/.hidden/...%252e%2e%2e%2e")
                && unusual.contains("hello /second"),
            "an unusual path was not answered as it was written: {unusual:?}"
        );

        // The same control behind each body framing, because the head check
        // finds the second head by skipping the first one's body.
        for (framing, payload) in [
            (
                "a sized body",
                &b"POST /first HTTP/1.1\r\nHost: localhost\r\nContent-Length: 5\r\n\r\nhelloGET /second HTTP/1.1\r\nHost: localhost\r\n\r\n"[..],
            ),
            (
                "a chunked body",
                &b"POST /first HTTP/1.1\r\nHost: localhost\r\nTransfer-Encoding: chunked\r\n\r\n5;x=y\r\nhello\r\n0\r\n\r\nGET /second HTTP/1.1\r\nHost: localhost\r\n\r\n"[..],
            ),
        ] {
            let answer = read_back(payload);
            assert_eq!(
                responses(&answer),
                2,
                "{framing}: two pipelined requests were not both answered: {answer:?}"
            );
            assert!(
                answer.contains("hello /first") && answer.contains("hello /second"),
                "{framing}: a pipelined pair was answered out of its own bodies: {answer:?}"
            );
        }
    }

    /// `rule:concurrency/one-future-per-connection`'s second property, over the wire: **a future is polled only
    /// on the stack that owns it**, and the stack that owns it is the
    /// connection's own coroutine — so a drive that parked on the parking
    /// stream comes back on the *same* task rather than wherever an executor's
    /// next free worker happened to pick it up.
    ///
    /// Asserted as an **identity across a park**, which is what separates this
    /// from [`a_second_request_on_one_connection_is_answered_after_a_park`]:
    /// that case pins that the drive resumes at all, this one pins where. Both
    /// ids are read inside the handler, which `hyper` calls from inside the
    /// connection future's own `poll`, so what they name is the stack that poll
    /// ran on — and the third assertion is `rule:concurrency/one-future-per-connection`'s
    /// first property from the other
    /// end, that the stack is not the accept loop's.
    #[test]
    fn a_connection_future_is_driven_by_block_on_over_the_parking_stream() {
        let mut listener = NvsListener::bind("127.0.0.1:0".parse().expect("a literal address"))
            .expect("the OS refused a port");
        let addr = listener
            .local_addr()
            .expect("a bound listener had no address");

        let client = std::thread::spawn(move || {
            let mut socket = TcpStream::connect(addr).expect("the loopback refused a connection");
            socket
                .set_read_timeout(Some(CLIENT_PATIENCE))
                .expect("the socket refused a read timeout");
            let mut seen = String::new();
            socket
                .write_all(b"GET /first HTTP/1.1\r\nHost: localhost\r\n\r\n")
                .expect("the write failed");
            read_until(&mut socket, "hello /first", &mut seen);
            // The drive is parked on the keep-alive read at this point, with
            // nothing on this core to poll it: what ends the park is this head
            // arriving on the parking stream and nothing else.
            socket
                .write_all(b"GET /second HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
                .expect("the write failed");
            socket
                .read_to_string(&mut seen)
                .expect("the response could not be read");
            end_the_loop(addr);
            seen
        });

        // One entry per request `hyper` asked the handler for, in order.
        let polled_on: Rc<RefCell<Vec<nvs_host::TaskId>>> = Rc::new(RefCell::new(Vec::new()));
        let handler = Rc::new({
            let polled_on = Rc::clone(&polled_on);
            move |request: Request<Incoming>, _origin: Origin, _: &Record| {
                polled_on.borrow_mut().push(
                    nvs_host::current_task().expect("the connection future was polled off a task"),
                );
                let path = request.uri().path().to_owned();
                let program: Program = Box::new(move |child: &mut Ctx, _args| {
                    child
                        .write_output(format!("hello {path}").as_bytes())
                        .expect("a buffer");
                    Value::null()
                });
                Reply::run(Isolate::new(program, Value::null(), Output::Capture))
            }
        });

        let accepting: Rc<Cell<Option<nvs_host::TaskId>>> = Rc::new(Cell::new(None));
        let mut sched = nvs_host::Scheduler::new();
        let _installed =
            nvs_host::reactor::install(nvs_host::Reactor::new().expect("the OS refused a poll"));
        sched.spawn(Ctx::new(OutputSink::Sink), TaskRoot::Request, {
            let accepting = Rc::clone(&accepting);
            move |_ctx| {
                accepting.set(nvs_host::current_task());
                serve_on_this_core(
                    &mut listener,
                    &handler,
                    Waits::default(),
                    &wide_open(),
                    &Draining::detached(),
                    |_note| {},
                    until_the_loop_is_ended(),
                )
                .expect("the accept loop failed");
            }
        });
        nvs_host::run_until_idle(&mut sched).expect("the loop failed");

        let answer = client.join().expect("the client thread panicked");
        let polled_on = polled_on.borrow();
        assert_eq!(
            polled_on.len(),
            2,
            "the handler was not asked once per request: {polled_on:?}"
        );
        assert_eq!(
            polled_on[0], polled_on[1],
            "the drive came back on a different stack than the one it parked on: {polled_on:?}"
        );
        assert_ne!(
            Some(polled_on[0]),
            accepting.get(),
            "the connection was polled on the accept loop's own task"
        );
        assert!(
            answer.ends_with("hello /second"),
            "the drive did not answer the request that ended its park: {answer}"
        );
    }

    /// What a keep-alive request costs in system calls beyond its own read and
    /// write: the socket reads that answered `WouldBlock`, and the pokes at the
    /// core's wake descriptor. One client sends 20 requests on one connection,
    /// each after the last answer, and the counts are taken on the thread that
    /// serves them ([`nvs_host::counts`], which exists in debug builds only).
    ///
    /// The bounds are what the server spends today, so a change that spends
    /// more fails here. A change that spends less lowers them. On Unix a
    /// request makes no read that answers `WouldBlock`: its read is shorter
    /// than the buffer, which sets the stream's readiness bit, and the next
    /// read waits on the reactor. On Windows the read after each request is
    /// tried and answers `WouldBlock` once, because a short read there does not
    /// show that the socket is empty. A connection's first read may also
    /// answer `WouldBlock` once, when the server accepts it before the
    /// client's bytes arrive. The case has two connections: the client's and
    /// the one that ends the loop. The drive's wakes of itself set its flag
    /// and poke nothing. Each connection adds one poke of its own.
    #[cfg(debug_assertions)]
    #[test]
    fn a_keep_alive_request_reads_and_wakes_within_its_count() {
        const REQUESTS: u64 = 20;
        const CONNECTIONS: u64 = 2;
        const WOULD_BLOCK_READS_PER_REQUEST: u64 = if cfg!(unix) { 0 } else { 1 };
        const WOULD_BLOCK_READS_PER_CONNECTION: u64 = 1;
        const WAKE_POKES_PER_REQUEST: u64 = 0;
        const WAKE_POKES_PER_CONNECTION: u64 = 1;

        let mut listener = NvsListener::bind("127.0.0.1:0".parse().expect("a literal address"))
            .expect("the OS refused a port");
        let addr = listener
            .local_addr()
            .expect("a bound listener had no address");

        let client = std::thread::spawn(move || {
            let mut socket = TcpStream::connect(addr).expect("the loopback refused a connection");
            socket
                .set_read_timeout(Some(CLIENT_PATIENCE))
                .expect("the socket refused a read timeout");
            let mut seen = String::new();
            for n in 0..REQUESTS {
                socket
                    .write_all(format!("GET /{n} HTTP/1.1\r\nHost: localhost\r\n\r\n").as_bytes())
                    .expect("the write failed");
                read_until(&mut socket, &format!("hello /{n}"), &mut seen);
            }
            drop(socket);
            end_the_loop(addr);
        });

        let handler = Rc::new(|request: Request<Incoming>, _origin: Origin, _: &Record| {
            let path = request.uri().path().to_owned();
            let program: Program = Box::new(move |child: &mut Ctx, _args| {
                child
                    .write_output(format!("hello {path}").as_bytes())
                    .expect("a buffer");
                Value::null()
            });
            Reply::run(Isolate::new(program, Value::null(), Output::Capture))
        });

        let mut sched = nvs_host::Scheduler::new();
        let _installed =
            nvs_host::reactor::install(nvs_host::Reactor::new().expect("the OS refused a poll"));
        sched.spawn(Ctx::new(OutputSink::Sink), TaskRoot::Request, move |_ctx| {
            serve_on_this_core(
                &mut listener,
                &handler,
                Waits::default(),
                &wide_open(),
                &Draining::detached(),
                |_note| {},
                until_the_loop_is_ended(),
            )
            .expect("the accept loop failed");
        });
        let before = nvs_host::counts::Counts::now();
        nvs_host::run_until_idle(&mut sched).expect("the loop failed");
        let spent = nvs_host::counts::Counts::now().since(before);
        client.join().expect("the client thread panicked");

        assert!(
            spent.would_block_reads
                <= WOULD_BLOCK_READS_PER_REQUEST * REQUESTS
                    + WOULD_BLOCK_READS_PER_CONNECTION * CONNECTIONS
                && spent.wake_pokes
                    <= WAKE_POKES_PER_REQUEST * REQUESTS + WAKE_POKES_PER_CONNECTION * CONNECTIONS,
            "{REQUESTS} keep-alive requests spent {spent:?}, over {WOULD_BLOCK_READS_PER_REQUEST} \
             reads that answered WouldBlock each and {WOULD_BLOCK_READS_PER_CONNECTION} per \
             connection, and {WAKE_POKES_PER_REQUEST} wake pokes each and \
             {WAKE_POKES_PER_CONNECTION} per connection"
        );
    }

    /// One response read off a keep-alive connection: its head in lower case,
    /// and the `Content-Length` bytes of its body.
    fn one_answer(reader: &mut std::io::BufReader<TcpStream>) -> (String, Vec<u8>) {
        let mut head = String::new();
        loop {
            let mut line = String::new();
            let read =
                std::io::BufRead::read_line(reader, &mut line).expect("the head was not read");
            assert!(read > 0, "the connection closed inside a head: {head}");
            if line == "\r\n" {
                break;
            }
            head.push_str(&line.to_ascii_lowercase());
        }
        let length = head
            .lines()
            .find_map(|line| line.strip_prefix("content-length: "))
            .map_or(0, |length| length.trim().parse().expect("a length"));
        let mut body = vec![0_u8; length];
        reader.read_exact(&mut body).expect("the body was not read");
        (head, body)
    }

    /// `rule:http-server/a-core-is-never-blocked-on-a-syscall` for static
    /// serving. One core answers 20 keep-alive requests over a scratch folder:
    /// a hit, a miss that reaches the entry, a path through a folder link, a
    /// default document, a range of three chunks and a declared file body.
    /// Every answer is right, the serving thread makes no file call of its own,
    /// and the blocking pool started a thread for them.
    #[test]
    fn a_static_request_makes_no_file_call_on_its_core() {
        const REQUESTS: usize = 20;
        let dir = nvs_repo::scratch("serve-static-off-core");
        let root = nvs_config::trust::canonical(dir.path()).expect("the scratch folder");
        std::fs::create_dir_all(root.join("docs")).expect("a scratch folder");
        std::fs::create_dir_all(root.join("real")).expect("a scratch folder");
        let big: Vec<u8> = (0..3 * FILE_CHUNK)
            .map(|at| u8::try_from(at % 251).expect("under 251"))
            .collect();
        for (name, bytes) in [
            ("index.nvs", &b"<?nvs"[..]),
            ("style.css", b"a{}"),
            ("docs/index.html", b"<p>docs</p>"),
            ("real/a.txt", b"linked"),
            ("notes.txt", b"sent by the program"),
            ("big.bin", &big),
        ] {
            std::fs::write(root.join(name), bytes).expect("a scratch file");
        }
        #[cfg(unix)]
        let planted = std::os::unix::fs::symlink(root.join("real"), root.join("linked")).is_ok();
        #[cfg(windows)]
        let planted = std::os::windows::fs::symlink_dir(root.join("real"), root.join("linked"))
            .is_ok()
            || nvs_repo::spawn("cmd", &[])
                .arg("/C")
                .arg("mklink")
                .arg("/J")
                .arg(root.join("linked"))
                .arg(root.join("real"))
                .output()
                .is_ok_and(|out| out.status.success());
        assert!(planted, "the folder link was not planted");

        let last = 3 * FILE_CHUNK - 2;
        let shapes: [(&str, &str, &[u8]); 6] = [
            ("/style.css", "", b"a{}"),
            ("/missing.css", "", b"entry"),
            ("/linked/a.txt", "", b"linked"),
            ("/docs/", "", b"<p>docs</p>"),
            ("/big.bin", "Range: bytes=1-", &big[1..=last]),
            ("/send", "", b"sent by the program"),
        ];
        let asked: Vec<(String, Vec<u8>)> = (0..REQUESTS)
            .map(|n| {
                let (path, extra, want) = shapes[n % shapes.len()];
                let extra = if extra.is_empty() {
                    String::new()
                } else {
                    format!("{extra}{last}\r\n")
                };
                (
                    format!("GET {path} HTTP/1.1\r\nHost: localhost\r\n{extra}\r\n"),
                    want.to_vec(),
                )
            })
            .collect();

        let mut listener = NvsListener::bind("127.0.0.1:0".parse().expect("a literal address"))
            .expect("the OS refused a port");
        let addr = listener
            .local_addr()
            .expect("a bound listener had no address");
        let client = std::thread::spawn(move || {
            let socket = TcpStream::connect(addr).expect("the loopback refused a connection");
            socket
                .set_read_timeout(Some(CLIENT_PATIENCE))
                .expect("the socket refused a read timeout");
            let mut reader = std::io::BufReader::new(socket);
            // A wrong answer is recorded and the loop is still ended, so a
            // failure fails the case and does not hang it.
            let mut wrong = Vec::new();
            for (request, want) in &asked {
                reader
                    .get_mut()
                    .write_all(request.as_bytes())
                    .expect("the write failed");
                let (head, body) = one_answer(&mut reader);
                let status_ok =
                    head.starts_with("http/1.1 200") || head.starts_with("http/1.1 206");
                if !status_ok || &body != want {
                    wrong.push(format!("{request:?} was answered {head:?}"));
                }
            }
            drop(reader);
            end_the_loop(addr);
            wrong
        });

        let table = crate::mount::Table::new(
            vec![nvs_config::mount::Mounted {
                prefix: "/".to_owned(),
                host: None,
                root: root.clone(),
                entry: root.join("index.nvs"),
                origin: None,
                captures: Vec::new(),
                block: 0,
                canonical: false,
                name: None,
                links: None,
            }],
            crate::mount::Dispatch::Entry,
            true,
        );
        let notes = root.join("notes.txt");
        let handler = Rc::new(
            move |request: Request<Incoming>, _origin: Origin, _: &Record| {
                let path = request.uri().path().to_owned();
                let selected = table
                    .resolve(None, &path, &OnDisk)
                    .and_then(crate::mount::Resolved::selection)
                    .expect("the root mount covers every path")
                    .what;
                if let crate::mount::What::Static(file) = selected {
                    return statics::serve(&file, request.method(), request.headers(), &OnDisk);
                }
                let notes = notes.clone();
                let program: Program = Box::new(move |child: &mut Ctx, _args| {
                    if path == "/send" {
                        // This isolate has no inbound request, so the answer is
                        // `false`. The loop still sends the file the run named.
                        let file = nvs_runtime::host::FileBody::new(&notes, &notes);
                        let _framed = child.declare_file_body(file, 0);
                    } else {
                        child.write_output(b"entry").expect("a buffer");
                    }
                    Value::null()
                });
                Reply::run(Isolate::new(program, Value::null(), Output::Capture))
            },
        );

        let mut sched = nvs_host::Scheduler::new();
        let _installed =
            nvs_host::reactor::install(nvs_host::Reactor::new().expect("the OS refused a poll"));
        sched.spawn(Ctx::new(OutputSink::Sink), TaskRoot::Request, move |_ctx| {
            serve_on_this_core(
                &mut listener,
                &handler,
                Waits::default(),
                &wide_open(),
                &Draining::detached(),
                |_note| {},
                until_the_loop_is_ended(),
            )
            .expect("the accept loop failed");
        });
        let before = crate::mount::file_calls::on_this_thread();
        nvs_host::run_until_idle(&mut sched).expect("the loop failed");
        let made = crate::mount::file_calls::on_this_thread() - before;
        let wrong = client.join().expect("the client thread panicked");

        assert!(wrong.is_empty(), "wrong answers: {wrong:#?}");
        assert_eq!(made, 0, "the serving thread made {made} file calls itself");
        assert!(
            nvs_host::blocking::pool_size().0 > 0,
            "no file call reached the blocking pool"
        );
    }

    /// `rule:concurrency/one-future-per-connection`'s third property: **`Pending` suspends the task and not the
    /// thread**, which is `rule:http-server/a-core-is-never-blocked-on-a-syscall`'s rule stated about this seam. One
    /// core, two connections, and the second is answered in full while the
    /// first's drive is parked half-way through a request head.
    ///
    /// One client thread, so the ordering is the case's rather than a race: the
    /// half-sent head is on the wire before the second socket opens, and its
    /// remainder goes out only once the second has been answered. The read
    /// timeout is what makes a blocked core *fail* here instead of hanging the
    /// suite — an assertion nobody reaches is worth nothing.
    ///
    #[test]
    fn a_connection_never_blocks_the_core_it_runs_on() {
        let mut listener = NvsListener::bind("127.0.0.1:0".parse().expect("a literal address"))
            .expect("the OS refused a port");
        let addr = listener
            .local_addr()
            .expect("a bound listener had no address");

        let client = std::thread::spawn(move || {
            let mut parked = TcpStream::connect(addr).expect("the loopback refused a connection");
            parked
                .set_read_timeout(Some(CLIENT_PATIENCE))
                .expect("the socket refused a read timeout");
            // A head with no blank line after it: the drive reads what arrived,
            // answers `Pending`, and parks this connection's coroutine.
            parked
                .write_all(b"GET /parked HTTP/1.1\r\nHost: localhost\r\n")
                .expect("the write failed");

            let mut served = TcpStream::connect(addr).expect("the loopback refused a connection");
            served
                .set_read_timeout(Some(CLIENT_PATIENCE))
                .expect("the socket refused a read timeout");
            served
                .write_all(b"GET /served HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
                .expect("the write failed");
            let mut second = String::new();
            served
                .read_to_string(&mut second)
                .expect("a core holding a parked connection never answered the second one");

            parked
                .write_all(b"Connection: close\r\n\r\n")
                .expect("the write failed");
            let mut first = String::new();
            parked
                .read_to_string(&mut first)
                .expect("the parked connection was never answered");
            (first, second)
        });

        let mut sched = nvs_host::Scheduler::new();
        let _installed =
            nvs_host::reactor::install(nvs_host::Reactor::new().expect("the OS refused a poll"));
        sched.spawn(Ctx::new(OutputSink::Sink), TaskRoot::Request, move |_ctx| {
            let accepted = Cell::new(0_usize);
            serve_on_this_core(
                &mut listener,
                &echo_the_path(),
                Waits::default(),
                &wide_open(),
                &Draining::detached(),
                |_note| {},
                || {
                    accepted.set(accepted.get() + 1);
                    if accepted.get() < 2 {
                        ControlFlow::Continue(())
                    } else {
                        ControlFlow::Break(())
                    }
                },
            )
            .expect("the accept loop failed");
        });
        run_the_core(&mut sched);

        let (first, second) = client.join().expect("the client thread panicked");
        assert!(
            second.ends_with("hello /served"),
            "the core did not serve its other connection while one was parked: {second}"
        );
        assert!(
            first.ends_with("hello /parked"),
            "the parked connection did not answer once its head arrived: {first}"
        );
    }

    /// Runs `connections` sequential requests through one accept loop and
    /// answers how many tasks the whole run finished.
    ///
    /// Sequential on purpose: each socket is answered before the next opens, so
    /// the loop's own `keep_serving` counter is what decides when it stops
    /// accepting rather than the order the OS hands connections over in.
    fn tasks_finished<H>(connections: usize, handler: &Rc<H>) -> usize
    where
        H: Fn(Request<Incoming>, Origin, &Record) -> Reply + 'static,
    {
        let mut listener = NvsListener::bind("127.0.0.1:0".parse().expect("a literal address"))
            .expect("the OS refused a port");
        let addr = listener
            .local_addr()
            .expect("a bound listener had no address");

        let client = std::thread::spawn(move || {
            for _ in 0..connections {
                let mut socket =
                    TcpStream::connect(addr).expect("the loopback refused a connection");
                socket
                    .set_read_timeout(Some(CLIENT_PATIENCE))
                    .expect("the socket refused a read timeout");
                socket
                    .write_all(
                        b"GET /counted HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
                    )
                    .expect("the write failed");
                let mut answer = String::new();
                socket
                    .read_to_string(&mut answer)
                    .expect("the response could not be read");
                assert!(
                    answer.starts_with("HTTP/1.1 "),
                    "a counted connection was not answered: {answer}"
                );
            }
        });

        let handler = Rc::clone(handler);
        let mut sched = nvs_host::Scheduler::new();
        let _installed =
            nvs_host::reactor::install(nvs_host::Reactor::new().expect("the OS refused a poll"));
        sched.spawn(Ctx::new(OutputSink::Sink), TaskRoot::Request, move |_ctx| {
            let accepted = Cell::new(0_usize);
            serve_on_this_core(
                &mut listener,
                &handler,
                Waits::default(),
                &wide_open(),
                &Draining::detached(),
                |_note| {},
                || {
                    accepted.set(accepted.get() + 1);
                    if accepted.get() < connections {
                        ControlFlow::Continue(())
                    } else {
                        ControlFlow::Break(())
                    }
                },
            )
            .expect("the accept loop failed");
        });
        let report = run_the_core(&mut sched);
        client.join().expect("the client thread panicked");
        assert_eq!(
            sched.tracked_tasks(),
            0,
            "the run left a task behind: `rule:concurrency/nothing-is-still-running-when-a-call-returns`"
        );
        report.finished
    }

    /// `rule:concurrency/one-future-per-connection`'s first property, counted rather than read off a line:
    /// **there is no queue of futures and no spawn.** Serving a connection
    /// costs exactly one task — the coroutine that drives its future — so a
    /// second connection costs exactly one more, and `hyper` contributed none
    /// of them.
    ///
    /// The third measurement is the other side of the same bound, and it is the
    /// distinction `rule:concurrency/one-future-per-connection` draws: a *request* does cost a second task, because an
    /// [`Isolate`] asks the **scheduler** for one exactly as `Core\Task` does.
    /// What the seam may not do is hand one out itself, and a count that only
    /// ever went up by one per connection could not tell the two apart.
    #[test]
    fn no_task_is_spawned_to_serve_a_connection() {
        let a_status =
            Rc::new(|_request: Request<Incoming>, _origin: Origin, _: &Record| Reply::not_found());
        let one = tasks_finished(1, &a_status);
        let two = tasks_finished(2, &a_status);
        assert_eq!(
            one, 2,
            "one connection cost more than the accept loop and its own coroutine"
        );
        assert_eq!(
            two - one,
            1,
            "a second connection cost more than one more task: {one} then {two}"
        );
        assert_eq!(
            tasks_finished(1, &echo_the_path()),
            one + 1,
            "a request's isolate is the one task a connection may add, and it was not"
        );
    }

    /// A request runs as [`Isolate`] — the type `spawn script`
    /// runs under `rule:security/isolate-shares-nothing` — on a task of its own, so the state-bleed suite
    /// parameterises one isolation mechanism instead of proving something about
    /// two.
    ///
    /// Three ids, all different, which is the *tree* rather than a nesting of
    /// calls: the accept loop's, the connection's, and the one the program ran
    /// on. A request run inside the connection future's own `poll` would report
    /// the second twice — and it is precisely what [`Peer`] exists not to do,
    /// since a connection that cannot go round its dispatcher's loop cannot
    /// read the body its own request is waiting for.
    ///
    #[test]
    fn a_request_is_the_root_isolate_of_a_request_tree() {
        let mut listener = NvsListener::bind("127.0.0.1:0".parse().expect("a literal address"))
            .expect("the OS refused a port");
        let addr = listener
            .local_addr()
            .expect("a bound listener had no address");

        let client = std::thread::spawn(move || {
            let mut socket = TcpStream::connect(addr).expect("the loopback refused a connection");
            socket
                .set_read_timeout(Some(CLIENT_PATIENCE))
                .expect("the socket refused a read timeout");
            socket
                .write_all(b"GET /rooted HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
                .expect("the write failed");
            let mut answer = String::new();
            socket
                .read_to_string(&mut answer)
                .expect("the response could not be read");
            answer
        });

        let connection: Rc<Cell<Option<nvs_host::TaskId>>> = Rc::new(Cell::new(None));
        let request: Rc<Cell<Option<nvs_host::TaskId>>> = Rc::new(Cell::new(None));
        let handler = Rc::new({
            let connection = Rc::clone(&connection);
            let request = Rc::clone(&request);
            move |_request: Request<Incoming>, _origin: Origin, _: &Record| {
                connection.set(nvs_host::current_task());
                let ran_on = Rc::clone(&request);
                let program: Program = Box::new(move |child: &mut Ctx, _args| {
                    ran_on.set(nvs_host::current_task());
                    child.write_output(b"rooted").expect("a buffer");
                    Value::null()
                });
                Reply::run(Isolate::new(program, Value::null(), Output::Capture))
            }
        });

        let accepting: Rc<Cell<Option<nvs_host::TaskId>>> = Rc::new(Cell::new(None));
        let mut sched = nvs_host::Scheduler::new();
        let _installed =
            nvs_host::reactor::install(nvs_host::Reactor::new().expect("the OS refused a poll"));
        sched.spawn(Ctx::new(OutputSink::Sink), TaskRoot::Request, {
            let accepting = Rc::clone(&accepting);
            move |_ctx| {
                accepting.set(nvs_host::current_task());
                serve_on_this_core(
                    &mut listener,
                    &handler,
                    Waits::default(),
                    &wide_open(),
                    &Draining::detached(),
                    |_note| {},
                    || ControlFlow::Break(()),
                )
                .expect("the accept loop failed");
            }
        });
        nvs_host::run_until_idle(&mut sched).expect("the loop failed");

        let answer = client.join().expect("the client thread panicked");
        let accepting = accepting.get().expect("the accept loop ran off a task");
        let connection = connection.get().expect("the handler ran off a task");
        let request = request.get().expect("the request's program never ran");
        assert_ne!(
            connection, accepting,
            "the connection was served on the accept loop's own task"
        );
        assert_ne!(
            request, connection,
            "the request ran inside the connection future's poll rather than beside it"
        );
        assert_ne!(
            request, accepting,
            "the request ran on the accept loop's own task"
        );
        assert!(
            answer.ends_with("rooted"),
            "the isolate's own output did not come back as the body: {answer}"
        );
        assert_eq!(
            sched.tracked_tasks(),
            0,
            "the request tree outlived the request it belonged to: `rule:concurrency/nothing-is-still-running-when-a-call-returns`"
        );
    }

    /// `rule:http-server/secure-headers-with-nothing-written` over the wire: a server nobody configured answers with the
    /// secure set, on a response a program wrote and never asked for them.
    ///
    /// Deliberately one connection rather than one per [`Reply`] branch — the
    /// set is filled at the single point every response leaves by, so a second
    /// case over a `404` would assert the same line twice. What the set *is*,
    /// and the override that leaves a program's own header alone, are
    /// [`crate::secure`]'s cases; this one is that the wiring happened at all.
    #[test]
    fn a_response_carries_section_ones_shipped_headers() {
        let mut listener = NvsListener::bind("127.0.0.1:0".parse().expect("a literal address"))
            .expect("the OS refused a port");
        let addr = listener
            .local_addr()
            .expect("a bound listener had no address");

        let client = std::thread::spawn(move || {
            let mut socket = TcpStream::connect(addr).expect("the loopback refused a connection");
            socket
                .write_all(b"GET /hello HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
                .expect("the write failed");
            let mut answer = String::new();
            socket
                .read_to_string(&mut answer)
                .expect("the response could not be read");
            answer
        });

        let mut sched = nvs_host::Scheduler::new();
        let _installed =
            nvs_host::reactor::install(nvs_host::Reactor::new().expect("the OS refused a poll"));
        sched.spawn(Ctx::new(OutputSink::Sink), TaskRoot::Request, move |_ctx| {
            serve_on_this_core(
                &mut listener,
                &echo_the_path(),
                Waits::default(),
                &wide_open(),
                &Draining::detached(),
                |_note| {},
                || ControlFlow::Break(()),
            )
            .expect("the accept loop failed");
        });
        nvs_host::run_until_idle(&mut sched).expect("the loop failed");

        let answer = client.join().expect("the client thread panicked");
        let sent = answer.to_ascii_lowercase();
        for line in [
            "x-content-type-options: nosniff",
            "content-security-policy: frame-ancestors 'none'",
            "referrer-policy: strict-origin-when-cross-origin",
        ] {
            assert!(
                sent.contains(line),
                "the secure header `{line}` was not on the response: {answer}"
            );
        }
        assert!(
            !sent.contains("strict-transport-security"),
            "HSTS reached a plaintext connection, and it is sent on nothing but an \
             `https` effective scheme: {answer}"
        );
    }

    /// `rule:http-server/two-deployments-and-nothing-a-proxy-owns`'s compression
    /// row, over the wire: a peer that offers every encoding there is gets back
    /// exactly what a peer that offered none would get.
    ///
    /// One connection, for [`a_response_carries_section_ones_shipped_headers`]'s
    /// reason — a response leaves by a single point, so a second case over
    /// another [`Reply`] branch would assert the same absence twice. The length
    /// is asserted beside the header name because those are the two ways a body
    /// could arrive encoded: a `Content-Encoding` nobody asked the server for,
    /// and bytes that are not the handler's own under no header at all.
    /// `Vary: Accept-Encoding` is asserted absent with them, because a response
    /// path that negotiates has to say it varies on what it negotiated over, so
    /// that line is the tell that the wiring exists and happened to choose the
    /// identity encoding on this request.
    ///
    /// A program that compresses its own body with `Core\Compress` is untouched
    /// by this: what the row forbids is the response path doing it implicitly,
    /// where the bound the bytes were decompressed under would be a policy the
    /// server picked rather than the request's own.
    #[test]
    fn the_server_still_sets_no_content_encoding_of_its_own() {
        let listener = NvsListener::bind("127.0.0.1:0".parse().expect("a literal address"))
            .expect("the OS refused a port");
        let addr = listener
            .local_addr()
            .expect("a bound listener had no address");

        let client = std::thread::spawn(move || {
            let mut socket = TcpStream::connect(addr).expect("the loopback refused a connection");
            socket
                .write_all(
                    b"GET /hello HTTP/1.1\r\nHost: localhost\r\n\
                      Accept-Encoding: gzip, deflate, br, zstd\r\nConnection: close\r\n\r\n",
                )
                .expect("the write failed");
            let mut answer = String::new();
            socket
                .read_to_string(&mut answer)
                .expect("the response could not be read");
            answer
        });

        let answer = served_by(listener, &echo_the_path(), client);
        let sent = answer.to_ascii_lowercase();
        assert!(
            sent.starts_with("http/1.1 200 ok\r\n"),
            "the request the assertions below read was not answered: {answer}"
        );
        assert!(
            !sent.contains("content-encoding"),
            "the response path encoded a body nobody asked it to: {answer}"
        );
        assert!(
            !sent.contains("vary: accept-encoding"),
            "the response negotiated over the encodings it was offered: {answer}"
        );
        assert!(
            sent.contains("content-length: 12"),
            "the handler's twelve bytes did not arrive as twelve bytes: {answer}"
        );
        assert!(
            answer.ends_with("hello /hello"),
            "the body was not the handler's own bytes: {answer}"
        );
    }

    /// `rule:http-server/cors-is-closed-until-origins-are-named`'s closed default, over the wire: a peer that named an origin
    /// is told nothing about whether it may read the answer, because
    /// `[http.cors] origins` names nobody.
    ///
    /// The assertion is over the whole `access-control-` prefix rather than over
    /// `Access-Control-Allow-Origin` alone, because "no CORS header is emitted at
    /// all" is what `rule:http-server/cors-is-closed-until-origins-are-named` means
    /// by closed: a response that withheld the allow line
    /// while still sending an exposed-header list or a `max-age` would pass the
    /// narrow assertion having told a browser something nobody configured it to
    /// say. The `200` and the echoed path are asserted with it so that a request
    /// refused for some other reason cannot pass by carrying no headers at all.
    #[test]
    fn cors_is_closed_with_nothing_configured() {
        let listener = NvsListener::bind("127.0.0.1:0".parse().expect("a literal address"))
            .expect("the OS refused a port");
        let addr = listener
            .local_addr()
            .expect("a bound listener had no address");

        let client = std::thread::spawn(move || {
            let mut socket = TcpStream::connect(addr).expect("the loopback refused a connection");
            socket
                .write_all(
                    b"GET /hello HTTP/1.1\r\nHost: localhost\r\n\
                      Origin: https://elsewhere.example\r\nConnection: close\r\n\r\n",
                )
                .expect("the write failed");
            let mut answer = String::new();
            socket
                .read_to_string(&mut answer)
                .expect("the response could not be read");
            answer
        });

        let answer = served_by(listener, &echo_the_path(), client);
        let sent = answer.to_ascii_lowercase();
        assert!(
            sent.starts_with("http/1.1 200 ok"),
            "the cross-origin request was not the one this case is about: {answer}"
        );
        assert!(
            sent.contains("hello /hello"),
            "the request was not answered by the program that ran it: {answer}"
        );
        assert!(
            !sent.contains("access-control"),
            "the closed CORS policy emits no CORS header at all with `origins = []`, and this answer carried \
             one: {answer}"
        );
    }

    /// `rule:http-server/cors-is-closed-until-origins-are-named`'s open half over the wire: a tree that named `https://allowed.example`
    /// tells that origin it may read the answer, tells every other origin nothing, and marks
    /// **both** answers as varying by `Origin`.
    ///
    /// The two requests are one case rather than two because what is being pinned is that they
    /// differ in the allow line and *agree* on the `Vary` — asserted apart, the refused half
    /// passes a server that never varies anything and the allowed half passes one that varies
    /// only what it allowed, which is the cache bug [`crate::cors`]'s module doc is about. The
    /// header names are read off the wire because this is the assertion that the door writes
    /// what the policy decided; `cors::tests` is where the decision itself is pinned.
    #[test]
    fn a_named_origin_crosses_and_every_answer_says_it_varies() {
        for (origin, allowed) in [
            ("https://allowed.example", true),
            ("https://other.example", false),
        ] {
            let listener = NvsListener::bind("127.0.0.1:0".parse().expect("a literal address"))
                .expect("the OS refused a port");
            let addr = listener
                .local_addr()
                .expect("a bound listener had no address");

            let client = std::thread::spawn(move || {
                let mut socket =
                    TcpStream::connect(addr).expect("the loopback refused a connection");
                socket
                    .write_all(
                        format!(
                            "GET /hello HTTP/1.1\r\nHost: localhost\r\n\
                             Origin: {origin}\r\nConnection: close\r\n\r\n"
                        )
                        .as_bytes(),
                    )
                    .expect("the write failed");
                let mut answer = String::new();
                socket
                    .read_to_string(&mut answer)
                    .expect("the response could not be read");
                answer
            });

            let answer = served_under(listener, &echo_the_path(), client, naming_one_origin());
            let sent = answer.to_ascii_lowercase();
            assert!(
                sent.starts_with("http/1.1 200 ok"),
                "the cross-origin request was not the one this case is about: {answer}"
            );
            assert_eq!(
                sent.contains("access-control-allow-origin: https://allowed.example"),
                allowed,
                "`{origin}` was answered by the wrong half of `[http.cors] origins`: {answer}"
            );
            assert!(
                sent.contains("vary: origin"),
                "an answer an open policy could have varied did not say so: {answer}"
            );
        }
    }

    /// The tree the two request-settings cases boot on: a policy of its own, a
    /// `frame_ancestors` and one CORS origin, so that a header a request did
    /// not change is told apart from a shipped default.
    const A_FILE_POLICY: &str = "[http.headers]\n\
        content_security_policy = \"default-src 'self'\"\n\
        frame_ancestors = \"self\"\n\
        [http.cors]\n\
        origins = [\"https://file.example\"]\n";

    /// Serves one `GET` sent from `origin` on [`A_FILE_POLICY`]'s tree, by a
    /// program that sets each of `settings` through the overlay
    /// `Core\Config::set` writes, and answers with the response, lower-cased.
    /// A `slotted` program opens a slotted page's stream after setting them, and
    /// writes its body there.
    fn answered_after_setting(
        settings: &'static [(&'static str, &'static str)],
        origin: &str,
        slotted: bool,
    ) -> String {
        let tree = tree_of(A_FILE_POLICY);
        let http = tree.config.http.clone();
        let serving = Serving::new(
            Arc::new(Admission::new(&Ceiling::of(&Capacity {
                configured: 10_000,
                per_request: None,
                budget: None,
            }))),
            Arc::new(Secure::of(http.as_ref())),
            Arc::new(Trusted::none()),
            Arc::new(Cors::of(http.as_ref())),
            tree,
        );
        let handler = Rc::new(
            move |_request: Request<Incoming>, _origin: Origin, _: &Record| {
                let program: Program = Box::new(move |child: &mut Ctx, _args| {
                    let config = child
                        .config_mut()
                        .expect("a served request has a configuration");
                    for (key, value) in settings {
                        assert!(config.set(key, value), "`{key}` was refused");
                    }
                    if slotted {
                        let cell = child
                            .inbound()
                            .and_then(nvs_runtime::Inbound::response_stream_slot)
                            .cloned()
                            .expect("a served request was offered no response-stream cell");
                        let mut emit = cell
                            .open_slotted("text/html", None, Vec::new(), child.response_http())
                            .expect("the first stream on a request opens");
                        emit.send(b"set".to_vec())
                            .expect("the connection takes the body");
                    } else {
                        child.write_output(b"set").expect("a buffer");
                    }
                    Value::null()
                });
                let isolate = Isolate::new(program, Value::null(), Output::Capture)
                    .answering(nvs_runtime::Inbound::new("GET", "/page", ""));
                Reply::run(isolate)
            },
        );
        let listener = NvsListener::bind("127.0.0.1:0".parse().expect("a literal address"))
            .expect("the OS refused a port");
        let addr = listener
            .local_addr()
            .expect("a bound listener had no address");
        let asked = format!(
            "GET /page HTTP/1.1\r\nHost: localhost\r\nOrigin: {origin}\r\nConnection: close\r\n\r\n"
        );
        let client = std::thread::spawn(move || {
            let mut socket = TcpStream::connect(addr).expect("the loopback refused a connection");
            socket
                .write_all(asked.as_bytes())
                .expect("the write failed");
            let mut answer = String::new();
            socket
                .read_to_string(&mut answer)
                .expect("the response could not be read");
            answer
        });
        let answer = served_under(listener, &handler, client, serving).to_ascii_lowercase();
        let body = answer.split_once("\r\n\r\n").map_or("", |(_, body)| body);
        assert!(
            answer.starts_with("http/1.1 200 ok") && body.contains("set"),
            "the request was not answered by the program that set its settings: {answer}"
        );
        answer
    }

    /// `rule:http-server/policy-headers-are-runtime-class-and-setheader-wins`:
    /// a request's own `content_security_policy`, `frame_ancestors` and CORS
    /// `origins` reach its response, and the file's values do not.
    #[test]
    fn a_requests_own_header_settings_reach_its_response() {
        let answer = answered_after_setting(
            &[
                ("http.headers.content_security_policy", "script-src 'none'"),
                ("http.headers.frame_ancestors", "https://embed.example"),
                (
                    "http.cors.origins",
                    "https://request.example, https://other.example",
                ),
            ],
            "https://request.example",
            false,
        );
        assert!(
            answer.contains(
                "content-security-policy: script-src 'none'; frame-ancestors https://embed.example\r\n"
            ),
            "the request's own policy and frame-ancestors were not the response's: {answer}"
        );
        assert!(
            answer.contains("access-control-allow-origin: https://request.example\r\n"),
            "an origin the request named was not allowed: {answer}"
        );
        assert!(
            !answer.contains("default-src"),
            "the file's policy reached a request that set its own: {answer}"
        );
        // The file's origin is not one the request named, so it gets no allow.
        let refused = answered_after_setting(
            &[("http.cors.origins", "https://request.example")],
            "https://file.example",
            false,
        );
        assert!(
            !refused.contains("access-control-allow-origin"),
            "the file's origin was allowed after the request replaced the list: {refused}"
        );
        assert!(
            refused.contains(
                "content-security-policy: default-src 'self'; frame-ancestors 'self'\r\n"
            ),
            "a header setting the request left alone was not the file's: {refused}"
        );
        // A slotted page is streamed, and its head carries the request's policy
        // with the two slot-script hashes added.
        let slotted = answered_after_setting(
            &[("http.headers.content_security_policy", "script-src 'self'")],
            "https://file.example",
            true,
        );
        let hashes = format!(
            "content-security-policy: script-src 'self' {} {}; frame-ancestors 'self'\r\n",
            crate::slotted::POLYFILL_HASH,
            crate::slotted::TRIGGER_HASH
        )
        .to_ascii_lowercase();
        assert!(
            slotted.contains(&hashes),
            "a slotted page did not carry the request's policy with the slot hashes: {slotted}"
        );
    }

    /// `rule:http-server/policy-headers-are-runtime-class-and-setheader-wins`:
    /// a request that opens an event stream is answered under its own
    /// `[http]` settings too, although the stream's head replaces the
    /// request's response. The request removes the file's origin and writes its
    /// own policy, and its stream says both. The `503` past `max_open` does
    /// too.
    #[test]
    fn a_requests_own_header_settings_reach_its_event_stream() {
        fn streamed_to_the_files_origin(max_open: u64) -> String {
            let tree = tree_of(A_FILE_POLICY);
            let http = tree.config.http.clone();
            let serving = Serving::new(
                Arc::new(Admission::new(&Ceiling::of(&Capacity {
                    configured: 10_000,
                    per_request: None,
                    budget: None,
                }))),
                Arc::new(Secure::of(http.as_ref())),
                Arc::new(Trusted::none()),
                Arc::new(Cors::of(http.as_ref())),
                tree,
            )
            .bounded_by(crate::bounds::Connection {
                max_open,
                ..crate::bounds::Connection::default()
            });
            let handler = || {
                Rc::new(|_request: Request<Incoming>, _origin: Origin, _: &Record| {
                    let program: Program = Box::new(|child: &mut Ctx, _args| {
                        let config = child
                            .config_mut()
                            .expect("a served request has a configuration");
                        assert!(config.set("http.cors.origins", "https://request.example"));
                        assert!(
                            config.set("http.headers.content_security_policy", "script-src 'none'")
                        );
                        let opened: Program = Box::new(|_conn: &mut Ctx, _args| Value::null());
                        assert!(Door::Sse.fill(child, opened), "no event-stream cell");
                        Value::null()
                    });
                    Reply::run(
                        Isolate::new(program, Value::null(), Output::Capture)
                            .answering(nvs_runtime::Inbound::new("GET", "/live", "")),
                    )
                })
            };
            upgrade_once_talking(serving, Waits::default(), handler, |socket| {
                socket
                    .write_all(
                        b"GET /live HTTP/1.1\r\nHost: localhost\r\n\
                          Origin: https://file.example\r\n\r\n",
                    )
                    .expect("the write failed");
                let mut seen = String::new();
                read_until(socket, "\r\n\r\n", &mut seen);
                seen
            })
            .to_ascii_lowercase()
        }

        for (max_open, status) in [(16, "http/1.1 200"), (0, "http/1.1 503")] {
            let head = streamed_to_the_files_origin(max_open);
            assert!(head.starts_with(status), "not the answer meant: {head}");
            assert!(
                !head.contains("access-control-allow-origin"),
                "an origin the request removed may read its answer: {head}"
            );
            assert!(
                head.contains(
                    "content-security-policy: script-src 'none'; frame-ancestors 'self'\r\n"
                ),
                "the request's own policy is not on its answer: {head}"
            );
        }
    }

    /// A request that sets no `[http]` setting is answered under the file's
    /// policy, which the server built once at boot.
    #[test]
    fn a_request_that_sets_no_http_setting_gets_the_files_policy() {
        let answer = answered_after_setting(&[], "https://file.example", false);
        assert!(
            answer.contains(
                "content-security-policy: default-src 'self'; frame-ancestors 'self'\r\n"
            ),
            "the file's policy did not reach a request that set nothing: {answer}"
        );
        assert!(
            answer.contains("access-control-allow-origin: https://file.example\r\n"),
            "the file's origin was not allowed: {answer}"
        );
    }

    /// [`wide_open`] with one origin named, which is the only difference between the
    /// CORS policy's two halves as a request meets them.
    fn naming_one_origin() -> Serving {
        let http = nvs_config::tree::Http {
            cors: Some(nvs_config::tree::HttpCors {
                origins: Some(vec!["https://allowed.example".to_owned()]),
                ..nvs_config::tree::HttpCors::default()
            }),
            ..nvs_config::tree::Http::default()
        };
        Serving::new(
            Arc::new(Admission::new(&Ceiling::of(&Capacity {
                configured: 10_000,
                per_request: None,
                budget: None,
            }))),
            Arc::new(Secure::default()),
            Arc::new(Trusted::none()),
            Arc::new(Cors::of(Some(&http))),
            Arc::default(),
        )
    }

    /// `rule:http-server/cors-is-closed-until-origins-are-named`'s other half over the wire: a preflight is answered `403`
    /// with `[http.cors] origins` naming nobody, and **no program is asked**.
    ///
    /// The flag is the half of the case that is not the status. A `403` a handler
    /// produced and a `403` the policy above it took are the same three bytes on
    /// the wire and are not the same guarantee — [`crate::cors`]'s reason for
    /// refusing here is that a preflight nobody configured must select no mount
    /// and allocate no isolate — so what is asserted is that the handler was
    /// never reached at all. The secure header set is asserted on it beside that, because a
    /// refusal is a response and is owed the same policy as the request it
    /// refused.
    #[test]
    fn a_preflight_is_refused_before_any_program_runs() {
        let listener = NvsListener::bind("127.0.0.1:0".parse().expect("a literal address"))
            .expect("the OS refused a port");
        let addr = listener
            .local_addr()
            .expect("a bound listener had no address");

        // Set by the handler, and the point of the case is that it stays false.
        let asked = Rc::new(Cell::new(false));
        let handler = Rc::new({
            let asked = Rc::clone(&asked);
            move |_request: Request<Incoming>, _origin: Origin, _: &Record| {
                asked.set(true);
                Reply::status(StatusCode::OK)
            }
        });

        let client = std::thread::spawn(move || {
            let mut socket = TcpStream::connect(addr).expect("the loopback refused a connection");
            socket
                .write_all(
                    b"OPTIONS /widgets HTTP/1.1\r\nHost: localhost\r\n\
                      Origin: https://elsewhere.example\r\n\
                      Access-Control-Request-Method: POST\r\nConnection: close\r\n\r\n",
                )
                .expect("the write failed");
            let mut answer = String::new();
            socket
                .read_to_string(&mut answer)
                .expect("the response could not be read");
            answer
        });

        let answer = served_by(listener, &handler, client);
        assert!(
            answer.starts_with("HTTP/1.1 403 Forbidden"),
            "the CORS policy answers a preflight `403` while no origin is named: {answer}"
        );
        assert!(
            !asked.get(),
            "the preflight reached the handler, so the refusal was taken below the policy \
             that owns it: {answer}"
        );
        assert!(
            answer
                .to_ascii_lowercase()
                .contains("x-content-type-options: nosniff"),
            "the secure header set did not reach a response this server wrote: {answer}"
        );
    }

    /// A client that pipelines requests answered with no isolate gives the core
    /// back between them (`rule:concurrency/one-future-per-connection`). One
    /// `GET`, many preflights and one more `GET` all wait in the socket. The
    /// first `GET` starts a task on this core, and that task has run before the
    /// last one is answered.
    #[test]
    fn a_client_that_pipelines_preflights_gives_the_core_to_a_waiting_task() {
        // More than `hyper` answers in the four polls a drive makes in a row,
        // and few enough that the socket's buffer takes them all.
        const PREFLIGHTS: usize = 200;
        let listener = NvsListener::bind("127.0.0.1:0".parse().expect("a literal address"))
            .expect("the OS refused a port");
        let addr = listener
            .local_addr()
            .expect("a bound listener had no address");

        let (all_sent, sent) = crossbeam_channel::unbounded::<()>();
        let client = std::thread::spawn(move || {
            let mut socket = TcpStream::connect(addr).expect("the loopback refused a connection");
            let preflight = "OPTIONS / HTTP/1.1\r\nHost: a\r\nOrigin: https://b.example\r\n\
                             Access-Control-Request-Method: POST\r\n\r\n";
            let all = format!(
                "GET /first HTTP/1.1\r\nHost: a\r\n\r\n{}\
                 GET /last HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n",
                preflight.repeat(PREFLIGHTS)
            );
            let mut answer = String::new();
            let read = socket
                .set_read_timeout(Some(CLIENT_PATIENCE))
                .and_then(|()| socket.write_all(all.as_bytes()))
                .and_then(|()| {
                    drop(all_sent);
                    socket.read_to_string(&mut answer)
                });
            if let Err(error) = read {
                answer.push_str(&format!("\nthe client failed: {error}"));
            }
            answer
        });

        let ran = Rc::new(Cell::new(false));
        let seen = Rc::new(RefCell::new(Vec::new()));
        let handler = Rc::new({
            let (ran, seen) = (Rc::clone(&ran), Rc::clone(&seen));
            move |request: Request<Incoming>, _origin: Origin, _: &Record| {
                seen.borrow_mut().push(ran.get());
                if request.uri().path() == "/first" {
                    // Ends when the client drops its sender: every byte is sent.
                    let _ = sent.recv_timeout(CLIENT_PATIENCE);
                    let beside = Rc::clone(&ran);
                    spawn_child(Ctx::new(OutputSink::Sink), TaskRoot::Request, move |_ctx| {
                        beside.set(true);
                    })
                    .expect("the handler runs on a task");
                }
                Reply::status(StatusCode::OK)
            }
        });

        let answer = served_by(listener, &handler, client);
        assert_eq!(
            *seen.borrow(),
            [false, true],
            "the pipelined preflights kept the core from the task beside them"
        );
        assert_eq!(
            answer.matches("HTTP/1.1 403 Forbidden").count(),
            PREFLIGHTS,
            "a preflight got no answer: {answer}"
        );
    }

    /// `rule:http-server/cors-is-closed-until-origins-are-named`'s granting half over the wire: a named origin's preflight is
    /// answered `204` with what the block configures, and **no program is asked**
    /// for that answer either.
    ///
    /// The flag is again the load-bearing half. `403` and `204` are two answers
    /// to the same question, and the reason the second one may not come from a
    /// handler is the reason the first may not: `[http.cors]` configures the whole answer,
    /// so an application producing it would be answering a question already
    /// decided above it — and the two could disagree. What is asserted beside it
    /// is that the shipped `methods` and `max_age` reach the wire, `[http.cors]`
    /// naming nothing but an origin; `cors::tests` is where each line's own value
    /// is pinned.
    #[test]
    fn a_named_origins_preflight_is_granted_before_any_program_runs() {
        let listener = NvsListener::bind("127.0.0.1:0".parse().expect("a literal address"))
            .expect("the OS refused a port");
        let addr = listener
            .local_addr()
            .expect("a bound listener had no address");

        let asked = Rc::new(Cell::new(false));
        let handler = Rc::new({
            let asked = Rc::clone(&asked);
            move |_request: Request<Incoming>, _origin: Origin, _: &Record| {
                asked.set(true);
                Reply::status(StatusCode::OK)
            }
        });

        let client = std::thread::spawn(move || {
            let mut socket = TcpStream::connect(addr).expect("the loopback refused a connection");
            socket
                .write_all(
                    b"OPTIONS /widgets HTTP/1.1\r\nHost: localhost\r\n\
                      Origin: https://allowed.example\r\n\
                      Access-Control-Request-Method: POST\r\nConnection: close\r\n\r\n",
                )
                .expect("the write failed");
            let mut answer = String::new();
            socket
                .read_to_string(&mut answer)
                .expect("the response could not be read");
            answer
        });

        let answer = served_under(listener, &handler, client, naming_one_origin());
        let sent = answer.to_ascii_lowercase();
        assert!(
            answer.starts_with("HTTP/1.1 204 No Content"),
            "the CORS policy answers a named origin's preflight `204`: {answer}"
        );
        assert!(
            !asked.get(),
            "the preflight reached the handler, so the grant was taken below the policy \
             that owns it: {answer}"
        );
        for line in [
            "access-control-allow-origin: https://allowed.example",
            "access-control-allow-methods: get, head, post",
            "access-control-max-age: 600",
            "vary: origin",
        ] {
            assert!(
                sent.contains(line),
                "the grant did not carry `{line}`: {answer}"
            );
        }
    }

    /// `rule:http-server/the-server-block-is-boot-class`'s probe across a shutdown: `200` while the loop is
    /// accepting, `503` from the moment it stops, both from one run and one
    /// handler.
    ///
    /// The changeover is the whole endpoint. A probe pinned at `200` is
    /// indistinguishable from this one for as long as the server is up, and the
    /// answer that matters is the one given while the process is draining —
    /// that is what a proxy takes an instance out of rotation on, and answering
    /// it after the last connection has gone would report the one state nobody
    /// can act on.
    ///
    /// The two connections have to be sequential — the first is answered `200`
    /// only because the loop yields to its child before accepting the second,
    /// and a second socket already waiting in the backlog would be accepted
    /// without that yield, so both requests would see the drain. That leaves a
    /// window this case cannot close from the outside: between the two, the
    /// loop is parked in `accept` with nothing else runnable, which is exactly
    /// the state one `run_until_idle` call can read as idle. [`run_the_core`]
    /// is what closes it, and the client's read deadline is what turns a core
    /// that stopped anyway into a failure rather than a wait.
    #[test]
    fn is_draining_answers_during_a_graceful_shutdown() {
        let mut listener = NvsListener::bind("127.0.0.1:0".parse().expect("a literal address"))
            .expect("the OS refused a port");
        let addr = listener
            .local_addr()
            .expect("a bound listener had no address");

        let client = std::thread::spawn(move || {
            let probe = || {
                let mut socket = TcpStream::connect(addr).expect("the loopback refused a socket");
                // `connect` succeeds against a bound listener whether or not
                // anything ever accepts — the socket simply waits in the
                // backlog — so a loop that stopped early leaves the read below
                // with no answer and no end of file to end it on, and an
                // unbounded read there hangs the suite rather than failing it.
                socket
                    .set_read_timeout(Some(CLIENT_PATIENCE))
                    .expect("the socket refused a read timeout");
                socket
                    .write_all(
                        b"GET /healthz HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
                    )
                    .expect("the write failed");
                let mut answer = String::new();
                socket
                    .read_to_string(&mut answer)
                    .expect("the response could not be read");
                answer
            };
            // Sequential, and the second only after the first has been answered
            // in full: the connection the shutdown lands on is one this loop has
            // not accepted yet when the first is served.
            (probe(), probe())
        });

        let draining = Draining::detached();
        let handler = Rc::new({
            let draining = draining.clone();
            move |request: Request<Incoming>, _origin: Origin, _: &Record| {
                assert_eq!(request.uri().path(), "/healthz");
                Reply::health(&draining)
            }
        });
        let mut sched = nvs_host::Scheduler::new();
        let _installed =
            nvs_host::reactor::install(nvs_host::Reactor::new().expect("the OS refused a poll"));
        sched.spawn(Ctx::new(OutputSink::Sink), TaskRoot::Request, {
            let draining = draining.clone();
            move |_ctx| {
                let accepted = Cell::new(0_usize);
                serve_on_this_core(
                    &mut listener,
                    &handler,
                    Waits::default(),
                    &wide_open(),
                    &draining,
                    |_note| {},
                    // One more connection, and then the shutdown, through the
                    // same seam every stop takes.
                    || {
                        accepted.set(accepted.get() + 1);
                        if accepted.get() < 2 {
                            ControlFlow::Continue(())
                        } else {
                            ControlFlow::Break(())
                        }
                    },
                )
                .expect("the accept loop failed");
            }
        });
        // Driven rather than run once, per [`run_the_core`]: the accept loop is
        // parked in `accept` between the two probes with nothing else runnable,
        // and a single call can read that as idle. Driven before the join,
        // because from there the same failure reads as a client that went
        // unanswered and says nothing about which side stopped.
        run_the_core(&mut sched);

        let (accepting, shutting_down) = client.join().expect("the client thread panicked");
        assert!(
            accepting.starts_with("HTTP/1.1 200 OK\r\n"),
            "a server that was still accepting did not answer the probe `200`: {accepting}"
        );
        assert!(
            shutting_down.starts_with("HTTP/1.1 503 Service Unavailable\r\n"),
            "a draining server did not answer the probe `503`: {shutting_down}"
        );
        // The state outlives the loop that set it, so a second core's handler
        // and an application both read the same shutdown.
        assert!(
            draining.is_draining(),
            "the loop returned without marking the drain"
        );
    }

    /// The drain is the **process's** bit, so a worker that took its own handle
    /// answers what every other worker answers: a probe is a fact about the
    /// instance a proxy is deciding about, and not about which core happened to
    /// take the connection carrying it
    /// (`rule:http-server/the-accept-fan-out-is-one-worker-per-core`).
    ///
    /// Each handle is constructed on its own thread, because that is how a
    /// worker takes one — [`Draining::process`] called there rather than a clone
    /// handed down from the boot. Sharing that comes from the constructor is the
    /// property under test; a clone would be asserting [`nvs_runtime::drain`]'s
    /// own case a second time.
    ///
    /// **This is the only test in this binary that begins the process drain, and
    /// a drain is one-way.** Every other case here takes [`Draining::detached`],
    /// which is what that constructor exists for.
    #[test]
    fn is_draining_answers_the_same_on_every_core() {
        let first = std::thread::spawn(Draining::process)
            .join()
            .expect("a core panicked taking its drain handle");
        let second = std::thread::spawn(Draining::process)
            .join()
            .expect("a core panicked taking its drain handle");
        assert!(
            !first.is_draining(),
            "a server that has not stopped accepting reported a drain"
        );
        assert!(
            !second.is_draining(),
            "a server that has not stopped accepting reported a drain"
        );

        // One core's accept loop reaching its tail, which is the only writer
        // there is: a shutdown drains the process, so the core that gets here
        // first is answering for all of them.
        first.begin();
        assert!(
            second.is_draining(),
            "a second core answered from a bit of its own, so the probe's answer would depend on \
             which core the proxy reached"
        );
        // The reader that was handed no handle at all: `Core\Server::isDraining()`
        // is the same bit, so an application answers what the probe answers
        // whichever core it is running on.
        assert!(
            nvs_runtime::drain::is_draining(),
            "the process's drain was invisible to the reader an application uses"
        );
        assert!(
            !Draining::detached().is_draining(),
            "a server of its own reported the process's drain as its"
        );
    }

    /// A core's in-flight tally is its own, so the process ends when the **last**
    /// of them reaches zero: a worker whose connections are all finished returns
    /// while one still serving holds the process up alone
    /// (`rule:http-server/the-accept-fan-out-is-one-worker-per-core`).
    ///
    /// Two workers on two listeners rather than two handles on one, because
    /// which core the OS hands a connection to is the OS's choice — that is the
    /// fan-out's own property and the wrong thing for a case about the tally to
    /// rest on. Both halves are asserted: the first core returns with the second
    /// still holding a connection, and the second returns only once that
    /// connection has ended.
    #[test]
    fn the_process_exits_when_the_last_cores_in_flight_count_reaches_zero() {
        /// One worker: this core's listener, one connection accepted, and then
        /// the tail that is under test. `accepted` reports the hand-over and
        /// `returned` the tally reaching zero, so the test can tell those two
        /// moments apart from the outside.
        fn one_core(
            listener: std::net::TcpListener,
            accepted: crossbeam_channel::Sender<()>,
            returned: crossbeam_channel::Sender<()>,
        ) -> impl FnOnce(&mut nvs_host::Scheduler) + Send + 'static {
            move |sched| {
                // The socket is bound before any worker exists and each core
                // takes its own handle from there, which is what makes this the
                // fleet's shape rather than a second binding.
                let mut listener = NvsListener::from_std(listener)
                    .expect("the OS refused a non-blocking listener");
                let _installed = nvs_host::reactor::install(
                    nvs_host::Reactor::new().expect("the OS refused a poll"),
                );
                let handler =
                    Rc::new(|_request: Request<Incoming>, _origin: Origin, _: &Record| {
                        Reply::status(StatusCode::OK)
                    });
                sched.spawn(Ctx::new(OutputSink::Sink), TaskRoot::Request, move |_ctx| {
                    serve_on_this_core(
                        &mut listener,
                        &handler,
                        Waits::default(),
                        &wide_open(),
                        // This core's own drain and not the process's: what is
                        // under test is when the loop returns, and the process
                        // bit is one-way for the whole binary.
                        &Draining::detached(),
                        |_note| {},
                        || {
                            let _ = accepted.send(());
                            ControlFlow::Break(())
                        },
                    )
                    .expect("the accept loop failed");
                    // The loop's tail let go, so this core's tally is zero and
                    // its worker thread is about to end.
                    let _ = returned.send(());
                });
                run_the_core(sched);
            }
        }

        let cpus = nvs_host::cpus();
        let Some(first_cpu) = cpus.first().copied() else {
            // A host that enumerates no CPU is served from the boot thread, so
            // there is no second tally there for this to be about.
            return;
        };
        // One CPU is a fleet of two workers sharing it, which is `nvs serve`'s
        // own answer when a written count is above this machine's parallelism.
        let second_cpu = cpus.get(1).copied().unwrap_or(first_cpu);

        let first_socket =
            std::net::TcpListener::bind("127.0.0.1:0").expect("the OS refused a port");
        let first_addr = first_socket
            .local_addr()
            .expect("a bound listener had no address");
        let second_socket =
            std::net::TcpListener::bind("127.0.0.1:0").expect("the OS refused a port");
        let second_addr = second_socket
            .local_addr()
            .expect("a bound listener had no address");

        let (first_handed_over, _first_accepted) = crossbeam_channel::unbounded();
        let (first_at_zero, first_returned) = crossbeam_channel::unbounded();
        let (second_handed_over, second_accepted) = crossbeam_channel::unbounded();
        let (second_at_zero, second_returned) = crossbeam_channel::unbounded();

        let first_worker = nvs_host::Worker::spawn(
            first_cpu,
            one_core(first_socket, first_handed_over, first_at_zero),
        )
        .expect("the OS refused a worker thread");
        let second_worker = nvs_host::Worker::spawn(
            second_cpu,
            one_core(second_socket, second_handed_over, second_at_zero),
        )
        .expect("the OS refused a worker thread");

        // The second core's connection first, and nothing written on it: it is
        // in flight from the accept until this socket closes, which is the whole
        // window the assertion below needs to exist.
        let held = TcpStream::connect(second_addr).expect("the loopback refused a socket");
        second_accepted
            .recv_timeout(CLIENT_PATIENCE)
            .expect("the second core never accepted the connection it is meant to be holding");

        // The first core's connection, answered and then closed by the client:
        // that core's tally is back to zero and its loop returns.
        let mut client = TcpStream::connect(first_addr).expect("the loopback refused a socket");
        client
            .set_read_timeout(Some(CLIENT_PATIENCE))
            .expect("the socket refused a read timeout");
        client
            .write_all(b"GET / HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
            .expect("the write failed");
        let mut answer = String::new();
        client
            .read_to_string(&mut answer)
            .expect("the response could not be read");
        assert!(
            answer.starts_with("HTTP/1.1 200 OK\r\n"),
            "the first core did not answer its one connection: {answer}"
        );
        drop(client);
        first_returned
            .recv_timeout(CLIENT_PATIENCE)
            .expect("the first core never returned, though its only connection had finished");

        // The one this case exists for. The first core is done and the second is
        // not, so a process that exited on a tally would already be gone with a
        // connection still being served.
        assert!(
            matches!(
                second_returned.try_recv(),
                Err(crossbeam_channel::TryRecvError::Empty)
            ),
            "a core returned with a connection still in flight, so the process would exit on the \
             first core's tally rather than on the last one's"
        );

        drop(held);
        second_returned
            .recv_timeout(CLIENT_PATIENCE)
            .expect("the last core never returned once the connection it held had ended");
        // Every worker joined is the process exiting, and it took both.
        first_worker.join().expect("the first worker panicked");
        second_worker.join().expect("the last worker panicked");
    }

    /// The question the seam is actually built around: a connection that has
    /// answered and is waiting for the next request **parks the coroutine** —
    /// `poll_read` answers `Pending` having armed the reactor — and the readiness
    /// that ends the park resumes the drive rather than the stack inside
    /// `hyper`. A second answer over one socket is that, asserted.
    #[test]
    fn a_second_request_on_one_connection_is_answered_after_a_park() {
        let mut listener = NvsListener::bind("127.0.0.1:0".parse().expect("a literal address"))
            .expect("the OS refused a port");
        let addr = listener
            .local_addr()
            .expect("a bound listener had no address");

        let client = std::thread::spawn(move || {
            let mut socket = TcpStream::connect(addr).expect("the loopback refused a connection");
            socket
                .write_all(b"GET /one HTTP/1.1\r\nHost: localhost\r\n\r\n")
                .expect("the write failed");
            let mut seen = String::new();
            // The second request is written only once the first answer is in,
            // so the connection has demonstrably had nothing to read in
            // between. Pipelining both would assert a single pass instead.
            read_until(&mut socket, "hello /one", &mut seen);
            socket
                .write_all(b"GET /two HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
                .expect("the second write failed");
            socket
                .read_to_string(&mut seen)
                .expect("the second response could not be read");
            end_the_loop(addr);
            seen
        });

        let mut sched = nvs_host::Scheduler::new();
        let _installed =
            nvs_host::reactor::install(nvs_host::Reactor::new().expect("the OS refused a poll"));
        sched.spawn(Ctx::new(OutputSink::Sink), TaskRoot::Request, move |_ctx| {
            serve_on_this_core(
                &mut listener,
                &echo_the_path(),
                Waits::default(),
                &wide_open(),
                &Draining::detached(),
                |_note| {},
                until_the_loop_is_ended(),
            )
            .expect("the accept loop failed");
        });
        nvs_host::run_until_idle(&mut sched).expect("the loop failed");

        let seen = client.join().expect("the client thread panicked");
        assert!(
            seen.contains("hello /one") && seen.contains("hello /two"),
            "one connection did not answer twice: {seen}"
        );
        assert_eq!(
            seen.matches("HTTP/1.1 200 OK").count(),
            2,
            "the two answers were not two responses: {seen}"
        );
    }

    /// The isolate answering this one hands the core back twice before it says
    /// anything, so the request cannot be finished inside the poll that started
    /// it.
    fn echo_after_two_parks() -> Rc<impl Fn(Request<Incoming>, Origin, &Record) -> Reply> {
        Rc::new(|_request: Request<Incoming>, _origin: Origin, _: &Record| {
            let program: Program = Box::new(move |child: &mut Ctx, _args| {
                for _ in 0..2 {
                    // `Yielded` rather than `Parked`: nothing is going to wake
                    // this child, so what it is standing on is the scheduler's
                    // run queue — a request that is *running* and unfinished,
                    // which is the state the service future has to survive.
                    suspend_current(Waiting::Yielded);
                }
                child
                    .write_output(b"answered after two parks")
                    .expect("a buffer");
                Value::null()
            });
            Reply::run(Isolate::new(program, Value::null(), Output::Capture))
        })
    }

    /// A request that is not finished when its poll ends is still answered:
    /// the isolate runs as a **peer task**, the service future answers
    /// `Pending` until [`nvs_host::Running::finished`] says otherwise, and the
    /// child's own end is what wakes this connection back into the poll that
    /// collects it.
    ///
    /// Over a socket rather than against the future directly, because the half
    /// that can break is the wake: a service that answered `Pending` with
    /// nothing arranging a re-poll leaves the connection open and silent, which
    /// is exactly what a client sees here if it regresses. The keep-alive case
    /// below is the other half of the same mechanism — `hyper` skips its
    /// post-response read after a request that parked, so the phase the clock
    /// reads is the loop's to move.
    #[test]
    fn a_request_that_parks_is_answered_when_its_isolate_ends() {
        let mut listener = NvsListener::bind("127.0.0.1:0".parse().expect("a literal address"))
            .expect("the OS refused a port");
        let addr = listener
            .local_addr()
            .expect("a bound listener had no address");

        let client = std::thread::spawn(move || {
            let mut socket = TcpStream::connect(addr).expect("the loopback refused a connection");
            socket
                .set_read_timeout(Some(CLIENT_PATIENCE))
                .expect("the socket refused a read timeout");
            socket
                .write_all(b"GET /slow HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
                .expect("the write failed");
            let mut answer = String::new();
            let read = socket.read_to_string(&mut answer);
            (read.is_ok(), answer)
        });

        let mut sched = nvs_host::Scheduler::new();
        let _installed =
            nvs_host::reactor::install(nvs_host::Reactor::new().expect("the OS refused a poll"));
        sched.spawn(Ctx::new(OutputSink::Sink), TaskRoot::Request, move |_ctx| {
            serve_on_this_core(
                &mut listener,
                &echo_after_two_parks(),
                Waits::default(),
                &wide_open(),
                &Draining::detached(),
                |_note| {},
                || ControlFlow::Break(()),
            )
            .expect("the accept loop failed");
        });
        nvs_host::run_until_idle(&mut sched).expect("the loop failed");

        let (read, answer) = client.join().expect("the client thread panicked");
        assert!(read, "the connection never answered: {answer}");
        assert!(
            answer.starts_with("HTTP/1.1 200 OK\r\n"),
            "a request that parked did not answer with a response: {answer}"
        );
        assert!(
            answer.ends_with("answered after two parks"),
            "the response did not carry what the isolate echoed after its parks: {answer}"
        );
    }

    /// A request that fails is a **response**, not a dropped connection: an
    /// isolate's failure is a value (`rule:security/isolate-failure-is-a-value`), so a request that gave up still leaves the
    /// connection able to answer, and what it answers is `answer`'s decision —
    /// a status and no body.
    ///
    /// A panic is the failure a test at this level can raise without a
    /// compiler in front of it; `nvs_host::isolate`'s own tests are the home of
    /// why that arrives as `ok = false` rather than as an unwind through the
    /// parent.
    #[test]
    fn a_request_that_fails_is_a_response_and_not_a_dropped_connection() {
        let mut listener = NvsListener::bind("127.0.0.1:0".parse().expect("a literal address"))
            .expect("the OS refused a port");
        let addr = listener
            .local_addr()
            .expect("a bound listener had no address");

        let client = std::thread::spawn(move || {
            let mut socket = TcpStream::connect(addr).expect("the loopback refused a connection");
            socket
                .write_all(b"GET /boom HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
                .expect("the write failed");
            let mut answer = String::new();
            socket
                .read_to_string(&mut answer)
                .expect("the response could not be read");
            answer
        });

        let handler = Rc::new(|_request: Request<Incoming>, _origin: Origin, _: &Record| {
            let program: Program =
                Box::new(|_: &mut Ctx, _args| panic!("the request gave up loudly"));
            Reply::run(Isolate::new(program, Value::null(), Output::Capture))
        });

        let mut sched = nvs_host::Scheduler::new();
        let _installed =
            nvs_host::reactor::install(nvs_host::Reactor::new().expect("the OS refused a poll"));
        sched.spawn(Ctx::new(OutputSink::Sink), TaskRoot::Request, move |_ctx| {
            serve_on_this_core(
                &mut listener,
                &handler,
                Waits::default(),
                &wide_open(),
                &Draining::detached(),
                |_note| {},
                || ControlFlow::Break(()),
            )
            .expect("the accept loop failed");
        });
        nvs_host::run_until_idle(&mut sched).expect("the loop failed");

        let answer = client.join().expect("the client thread panicked");
        assert!(
            answer.starts_with("HTTP/1.1 500 Internal Server Error\r\n"),
            "a failed request did not answer with a status: {answer}"
        );
        assert!(
            answer.to_ascii_lowercase().contains("content-length: 0"),
            "a failed request answered with a body: {answer}"
        );
    }

    /// Two requests are written at once on one connection, and a member panics in the
    /// first one after its body is read whole. The first reply is a `500` that ends
    /// where its own headers say, and the rest is the whole second reply.
    ///
    /// The panic runs in a callable written in Rust. `nvs_runtime` contains it with the
    /// function that contains a panic in a helper.
    #[test]
    fn a_request_pipelined_behind_a_contained_panic_gets_its_own_reply() {
        const BODY: usize = 40_000;
        struct Panics;
        impl nvs_runtime::NativeBody for Panics {
            fn run(_ctx: &mut Ctx) {
                panic!("the member panics");
            }
        }

        let listener = NvsListener::bind("127.0.0.1:0".parse().expect("a literal address"))
            .expect("the OS refused a port");
        let addr = listener
            .local_addr()
            .expect("a bound listener had no address");

        // Once connected, nothing here panics: that would end this thread before it
        // ends the loop, and the test would never return.
        let client = std::thread::spawn(move || {
            let mut socket = TcpStream::connect(addr).expect("the loopback refused a connection");
            let both = format!(
                "POST /panics HTTP/1.1\r\nHost: localhost\r\nContent-Length: {BODY}\r\n\r\n{}\
                 GET /second HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
                "b".repeat(BODY)
            );
            let mut answer = String::new();
            let read = socket
                .set_read_timeout(Some(CLIENT_PATIENCE))
                .and_then(|()| socket.write_all(both.as_bytes()))
                .and_then(|()| socket.read_to_string(&mut answer));
            if let Err(error) = read {
                answer.push_str(&format!("\nthe client failed: {error}"));
            }
            end_the_loop(addr);
            answer
        });

        let seen = Rc::new(RefCell::new(Vec::new()));
        let handler_seen = Rc::clone(&seen);
        let handler = Rc::new(
            move |request: Request<Incoming>, _origin: Origin, _: &Record| {
                let panics = request.uri().path() == "/panics";
                let (inbound, supply) = carrying(request);
                let seen = Rc::clone(&handler_seen);
                let program: Program = Box::new(move |child: &mut Ctx, _args| {
                    let mut read = 0_usize;
                    if let Some(body) = child.inbound_mut().and_then(|inbound| inbound.body()) {
                        while let Ok(Some(chunk)) = body.next_chunk() {
                            read += chunk.len();
                        }
                    }
                    let failed = if panics {
                        // Made on the request's own live list, because nothing here
                        // may release it.
                        let member = child.enter(nvs_runtime::native_callable::<Panics>);
                        nvs_runtime::call_callable(child, member, &[]).is_err()
                    } else {
                        child
                            .write_output(b"the second reply")
                            .expect("a captured body refused a write");
                        false
                    };
                    seen.borrow_mut().push((read, failed));
                    Value::null()
                });
                Reply::Run(
                    Isolate::new(program, Value::null(), Output::Capture).answering(inbound),
                    supply,
                    None,
                )
            },
        );
        let answer = served_across_requests(listener, &handler, client, wide_open());

        assert_eq!(
            *seen.borrow(),
            [(BODY, true), (0, false)],
            "the requests did not each run once with their own body: {answer}"
        );
        let (first, second) = answer
            .split_once("\r\n\r\n")
            .unwrap_or_else(|| panic!("the first reply has no end: {answer}"));
        assert!(
            first.starts_with("HTTP/1.1 500 Internal Server Error\r\n")
                && first.to_ascii_lowercase().contains("content-length: 0"),
            "the request that panicked did not get an empty 500: {answer}"
        );
        assert!(
            second.starts_with("HTTP/1.1 200 OK\r\n")
                && second.ends_with("\r\n\r\nthe second reply"),
            "the second request did not get its own reply: {answer}"
        );
    }

    /// A request whose program panics, and one whose member fails, give their
    /// places under `max_in_flight` back. The third request on the same
    /// connection gets its answer, and the count it reads is its own place alone.
    #[test]
    fn a_request_that_panics_or_fails_gives_its_place_in_flight_back() {
        struct Fails;
        impl nvs_runtime::NativeBody for Fails {
            fn run(_ctx: &mut Ctx) {
                panic!("the member fails");
            }
        }

        let listener = NvsListener::bind("127.0.0.1:0".parse().expect("a literal address"))
            .expect("the OS refused a port");
        let addr = listener
            .local_addr()
            .expect("a bound listener had no address");
        let serving = wide_open();
        let admission = Arc::clone(&serving.admission);

        // Once connected, nothing here panics: that would end this thread before it
        // ends the loop, and the test would never return.
        let client = std::thread::spawn(move || {
            let mut socket = TcpStream::connect(addr).expect("the loopback refused a connection");
            let mut answer = String::new();
            // Each answer is read before the next request is sent, because an answer that is
            // still being written holds its place. A failed one is a head and no body.
            let mut ask = || {
                socket.set_read_timeout(Some(CLIENT_PATIENCE))?;
                for path in ["/panics", "/fails"] {
                    write!(socket, "GET {path} HTTP/1.1\r\nHost: localhost\r\n\r\n")?;
                    let mut head = Vec::new();
                    while !head.ends_with(b"\r\n\r\n") {
                        let mut byte = [0_u8; 1];
                        socket.read_exact(&mut byte)?;
                        head.push(byte[0]);
                    }
                    answer.push_str(&String::from_utf8_lossy(&head));
                }
                socket.write_all(
                    b"GET /next HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
                )?;
                socket.read_to_string(&mut answer)
            };
            if let Err(error) = ask() {
                answer.push_str(&format!("\nthe client failed: {error}"));
            }
            end_the_loop(addr);
            answer
        });

        let counts = Rc::new(RefCell::new(Vec::new()));
        let handler = Rc::new({
            let counts = Rc::clone(&counts);
            let admission = Arc::clone(&admission);
            move |request: Request<Incoming>, _origin: Origin, _: &Record| {
                let path = request.uri().path().to_owned();
                counts.borrow_mut().push(admission.in_flight());
                let program: Program = Box::new(move |child: &mut Ctx, _args| {
                    match path.as_str() {
                        "/panics" => panic!("the program panics"),
                        "/fails" => {
                            let member = child.enter(nvs_runtime::native_callable::<Fails>);
                            let failed = nvs_runtime::call_callable(child, member, &[]);
                            assert!(failed.is_err(), "the member did not fail");
                        }
                        _ => child
                            .write_output(b"answered")
                            .expect("a captured body refused a write"),
                    }
                    Value::null()
                });
                Reply::run(Isolate::new(program, Value::null(), Output::Capture))
            }
        });
        let answer = served_across_requests(listener, &handler, client, serving);

        assert_eq!(
            answer
                .matches("HTTP/1.1 500 Internal Server Error\r\n")
                .count(),
            2,
            "the two failed requests did not each get a 500: {answer}"
        );
        assert!(
            answer.ends_with("answered"),
            "the request after them got no answer: {answer}"
        );
        assert_eq!(
            *counts.borrow(),
            [1, 1, 1],
            "a failed request still held its place when the next one began"
        );
        assert_eq!(admission.in_flight(), 0, "a place was never given back");
    }

    /// A request that is sent behind a streamed one starts once the program of
    /// the streamed one has ended, also where the body was over before that: for a
    /// `HEAD`, and for a stream that its program ended itself. Each request is then
    /// the only one of its connection in flight.
    #[test]
    fn a_request_behind_a_streamed_one_starts_when_its_program_has_ended() {
        for verb in ["HEAD", "GET"] {
            let listener = NvsListener::bind("127.0.0.1:0".parse().expect("a literal address"))
                .expect("the OS refused a port");
            let addr = listener
                .local_addr()
                .expect("a bound listener had no address");
            let serving = wide_open();
            let admission = Arc::clone(&serving.admission);
            let asked = format!(
                "{verb} /export HTTP/1.1\r\nHost: localhost\r\n\r\n\
                 GET /next HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n"
            );
            let client = std::thread::spawn(move || {
                let answer = written_whole_then_read(addr, asked.into_bytes());
                end_the_loop(addr);
                answer
            });

            let seen = Rc::new(RefCell::new(Vec::new()));
            let handler = Rc::new({
                let seen = Rc::clone(&seen);
                let admission = Arc::clone(&admission);
                move |request: Request<Incoming>, _origin: Origin, _: &Record| {
                    let path = request.uri().path().to_owned();
                    seen.borrow_mut().push(format!(
                        "{path} starts, {} in flight",
                        admission.in_flight()
                    ));
                    let inbound = nvs_runtime::Inbound::new(request.method().as_str(), &path, "");
                    let seen = Rc::clone(&seen);
                    let program: Program = Box::new(move |child: &mut Ctx, _args| {
                        if path == "/next" {
                            child
                                .write_output(b"answered")
                                .expect("a captured body refused a write");
                            return Value::null();
                        }
                        let cell = child
                            .inbound()
                            .and_then(nvs_runtime::Inbound::response_stream_slot)
                            .cloned()
                            .expect("a served request was offered no response-stream cell");
                        let mut emit = cell
                            .open("text/plain", None, Vec::new(), None)
                            .expect("the first stream on a request opens");
                        emit.finish();
                        child.set_body_stream(emit);
                        // The program runs on after its body. Only the clock ends
                        // this wait, because the request behind it may not start
                        // before it is over.
                        let until = Instant::now() + Duration::from_millis(200);
                        while Instant::now() < until {
                            nvs_runtime::host::with_current(|host| host.park(Some(until)))
                                .expect("a served program runs on a task");
                        }
                        seen.borrow_mut().push(format!("{path} ends"));
                        Value::null()
                    });
                    Reply::Run(
                        Isolate::new(program, Value::null(), Output::Capture).answering(inbound),
                        None,
                        None,
                    )
                }
            });
            let answer = served_across_requests(listener, &handler, client, serving);

            assert!(answer.ends_with("answered"), "{verb}: {answer}");
            assert_eq!(
                *seen.borrow(),
                [
                    "/export starts, 1 in flight",
                    "/export ends",
                    "/next starts, 1 in flight"
                ],
                "{verb}: the second request did not wait for the first one's program"
            );
            assert_eq!(
                admission.in_flight(),
                0,
                "{verb}: a place was not given back"
            );
        }
    }

    /// `rule:http-server/four-idle-waits-all-finite`'s wait before a first
    /// byte, as the connection it ends: a peer that opens a socket and says
    /// nothing holds a coroutine to hear nothing, and the clock is the only
    /// thing that can notice. The wait is the keep-alive one, as it is before
    /// every later request, and the header wait is left far above the client's
    /// patience so a connection still bounded by it fails here. Asserted as a
    /// **closed** connection rather than as a status — [`crate::io`]'s docs
    /// § *The clock* own why a peer that never framed a request is owed no
    /// response.
    #[test]
    fn a_connection_that_sends_no_head_is_closed_by_the_keepalive_wait() {
        let mut listener = NvsListener::bind("127.0.0.1:0".parse().expect("a literal address"))
            .expect("the OS refused a port");
        let addr = listener
            .local_addr()
            .expect("a bound listener had no address");

        let client = std::thread::spawn(move || {
            let mut socket = TcpStream::connect(addr).expect("the loopback refused a connection");
            socket
                .set_read_timeout(Some(CLIENT_PATIENCE))
                .expect("the socket refused a read timeout");
            let mut seen = String::new();
            (socket.read_to_string(&mut seen).is_ok(), seen)
        });

        let waits = Waits {
            header: Duration::from_secs(30),
            keepalive: Duration::from_millis(60),
            ..Waits::default()
        };
        let mut sched = nvs_host::Scheduler::new();
        let _installed =
            nvs_host::reactor::install(nvs_host::Reactor::new().expect("the OS refused a poll"));
        sched.spawn(Ctx::new(OutputSink::Sink), TaskRoot::Request, move |_ctx| {
            serve_on_this_core(
                &mut listener,
                &echo_the_path(),
                waits,
                &wide_open(),
                &Draining::detached(),
                |_note| {},
                || ControlFlow::Break(()),
            )
            .expect("the accept loop failed");
        });
        nvs_host::run_until_idle(&mut sched).expect("the loop failed");

        let (closed, seen) = client.join().expect("the client thread panicked");
        assert!(
            closed,
            "a connection that said nothing outlived its keep-alive wait"
        );
        assert!(
            seen.is_empty(),
            "a connection that framed no request was answered anyway: {seen}"
        );
    }

    /// The case behind the wait above: a proxy dials a connection, keeps it
    /// unused in its pool for as long as its own keep-alive allows, and then
    /// sends a request on it. The connection is silent for longer than the
    /// header wait, and its request is still answered, because the header
    /// wait starts at the first byte. A connection closed at the header wait
    /// is a request the proxy answers `502`, and one it does not retry when
    /// the request is a `POST`.
    ///
    /// The accept loop begins its drain once it has taken this one connection,
    /// so the case also holds that a drain does not close a new connection at
    /// once, as it closes a kept-alive one: its first request may already be
    /// on its way, and the drain period bounds it.
    #[test]
    fn a_connection_silent_past_the_header_wait_is_still_answered() {
        const SILENT: Duration = Duration::from_millis(300);
        let mut listener = NvsListener::bind("127.0.0.1:0".parse().expect("a literal address"))
            .expect("the OS refused a port");
        let addr = listener
            .local_addr()
            .expect("a bound listener had no address");

        let client = std::thread::spawn(move || {
            let mut socket = TcpStream::connect(addr).expect("the loopback refused a connection");
            socket
                .set_read_timeout(Some(CLIENT_PATIENCE))
                .expect("the socket refused a read timeout");
            std::thread::sleep(SILENT);
            // A write into a connection the server already closed can still
            // succeed locally, so the answer is what the case reads.
            let _ = socket.write_all(
                b"POST /late HTTP/1.1\r\nHost: localhost\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}",
            );
            let mut seen = String::new();
            let _ = socket.read_to_string(&mut seen);
            seen
        });

        let waits = Waits {
            header: Duration::from_millis(60),
            keepalive: Duration::from_secs(30),
            ..Waits::default()
        };
        let mut sched = nvs_host::Scheduler::new();
        let _installed =
            nvs_host::reactor::install(nvs_host::Reactor::new().expect("the OS refused a poll"));
        sched.spawn(Ctx::new(OutputSink::Sink), TaskRoot::Request, move |_ctx| {
            serve_on_this_core(
                &mut listener,
                &echo_the_path(),
                waits,
                &wide_open(),
                &Draining::detached(),
                |_note| {},
                || ControlFlow::Break(()),
            )
            .expect("the accept loop failed");
        });
        nvs_host::run_until_idle(&mut sched).expect("the loop failed");

        let seen = client.join().expect("the client thread panicked");
        assert!(
            seen.contains("hello /late"),
            "a connection silent for {SILENT:?} was closed by the {:?} header wait: {seen:?}",
            waits.header
        );
    }

    /// `rule:http-server/four-idle-waits-all-finite`'s one total: a peer that
    /// sends its head one byte at a time, and keeps sending, is closed when
    /// the header deadline passes. An idle head wait would never fire here.
    /// The client trickles for far longer than the deadline, so a close timed
    /// after the trickle ends is the idle wait and fails the assertion.
    #[test]
    fn a_head_sent_one_byte_at_a_time_is_closed_at_the_header_deadline() {
        const TRICKLE: Duration = Duration::from_secs(4);
        let mut listener = NvsListener::bind("127.0.0.1:0".parse().expect("a literal address"))
            .expect("the OS refused a port");
        let addr = listener
            .local_addr()
            .expect("a bound listener had no address");

        let client = std::thread::spawn(move || {
            let mut socket = TcpStream::connect(addr).expect("the loopback refused a connection");
            socket
                .set_read_timeout(Some(CLIENT_PATIENCE))
                .expect("the socket refused a read timeout");
            let mut writer = socket.try_clone().expect("the socket refused a clone");
            let started = Instant::now();
            let trickle = std::thread::spawn(move || {
                let head = b"GET / HTTP/1.1\r\nHost: localhost\r\nX-Slow: ";
                for byte in head.iter().chain(std::iter::repeat(&b'a')) {
                    if started.elapsed() > TRICKLE || writer.write_all(&[*byte]).is_err() {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(20));
                }
            });
            let mut seen = Vec::new();
            // A byte the server never read turns its close into a reset, which
            // is a close as well.
            let closed = match socket.read_to_end(&mut seen) {
                Ok(_) => true,
                Err(err) => matches!(
                    err.kind(),
                    std::io::ErrorKind::ConnectionReset | std::io::ErrorKind::ConnectionAborted
                ),
            };
            let after = started.elapsed();
            trickle.join().expect("the trickling thread panicked");
            (closed, after, String::from_utf8_lossy(&seen).into_owned())
        });

        let waits = Waits {
            header: Duration::from_millis(300),
            ..Waits::default()
        };
        let mut sched = nvs_host::Scheduler::new();
        let _installed =
            nvs_host::reactor::install(nvs_host::Reactor::new().expect("the OS refused a poll"));
        sched.spawn(Ctx::new(OutputSink::Sink), TaskRoot::Request, move |_ctx| {
            serve_on_this_core(
                &mut listener,
                &echo_the_path(),
                waits,
                &wide_open(),
                &Draining::detached(),
                |_note| {},
                || ControlFlow::Break(()),
            )
            .expect("the accept loop failed");
        });
        nvs_host::run_until_idle(&mut sched).expect("the loop failed");

        let (closed, after, seen) = client.join().expect("the client thread panicked");
        assert!(closed, "a trickled head outlived the client's patience");
        assert!(
            after < TRICKLE / 2,
            "a trickled head was closed after {after:?}, which is not its {:?} deadline",
            waits.header
        );
        assert!(
            seen.is_empty(),
            "a connection that framed no request was answered anyway: {seen}"
        );
    }

    /// A valve of [`wide_open`]'s ceiling, kept by the case so it can read
    /// the count of requests in flight once the loop has ended.
    fn counted() -> (Arc<Admission>, Serving) {
        let admission = Arc::new(Admission::new(&Ceiling::of(&Capacity {
            configured: 10_000,
            per_request: None,
            budget: None,
        })));
        let serving = Serving::new(
            Arc::clone(&admission),
            Arc::new(Secure::default()),
            Arc::new(Trusted::none()),
            Arc::new(Cors::default()),
            Arc::default(),
        );
        (admission, serving)
    }

    /// `rule:http-server/four-idle-waits-all-finite`'s body wait: a body that
    /// stops part-way is closed once `body_idle_timeout` passes with no byte.
    /// The program is reading that body, so the request is in flight, and its
    /// `max_in_flight` place comes back when the request ends.
    ///
    /// The other waits keep their defaults, all longer than the client's
    /// patience, so a close inside it is the body wait's. The accept loop
    /// stops after this one connection, so the connection is served under a
    /// drain, and the drain's cut must not replace the body wait's timer
    /// (`crate::bounds::wake_at`).
    #[test]
    fn a_stalled_body_is_closed_at_the_body_wait() {
        let mut listener = NvsListener::bind("127.0.0.1:0".parse().expect("a literal address"))
            .expect("the OS refused a port");
        let addr = listener
            .local_addr()
            .expect("a bound listener had no address");
        let (admission, serving) = counted();

        let client = std::thread::spawn(move || {
            let mut socket = TcpStream::connect(addr).expect("the loopback refused a connection");
            socket
                .set_read_timeout(Some(CLIENT_PATIENCE))
                .expect("the socket refused a read timeout");
            // Ten bytes of the hundred the head promises, and then nothing.
            socket
                .write_all(
                    b"POST /upload HTTP/1.1\r\nHost: localhost\r\nContent-Length: 100\r\n\r\n0123456789",
                )
                .expect("the write failed");
            let began = Instant::now();
            let mut seen = Vec::new();
            let closed = match socket.read_to_end(&mut seen) {
                Ok(_) => true,
                Err(err) => matches!(
                    err.kind(),
                    std::io::ErrorKind::ConnectionReset | std::io::ErrorKind::ConnectionAborted
                ),
            };
            (
                closed,
                began.elapsed(),
                String::from_utf8_lossy(&seen).into_owned(),
            )
        });

        let waits = Waits {
            body_idle: Duration::from_millis(300),
            ..Waits::default()
        };
        let mut sched = nvs_host::Scheduler::new();
        let _installed =
            nvs_host::reactor::install(nvs_host::Reactor::new().expect("the OS refused a poll"));
        sched.spawn(Ctx::new(OutputSink::Sink), TaskRoot::Request, move |_ctx| {
            serve_on_this_core(
                &mut listener,
                &echo_the_body(),
                waits,
                &serving,
                &Draining::detached(),
                |_note| {},
                || ControlFlow::Break(()),
            )
            .expect("the accept loop failed");
        });
        run_the_core(&mut sched);

        let (closed, took, seen) = client.join().expect("the client thread panicked");
        assert!(
            closed && took < CLIENT_PATIENCE / 2,
            "a stalled body was not closed at its {:?} wait: closed {closed} after {took:?}: \
             {seen:?}",
            waits.body_idle
        );
        // The wait ends the body's read with an error, the program reads that
        // error, and its answer is still written before the connection closes.
        assert!(
            seen.starts_with("HTTP/1.1 200 OK")
                && seen.ends_with("failed: error reading a body from connection"),
            "a stalled body's program did not see the read fail: {seen:?}"
        );
        assert_eq!(
            admission.in_flight(),
            0,
            "a request whose body stalled kept its place"
        );
    }

    /// `rule:http-server/four-idle-waits-all-finite`'s write wait: a client
    /// that sends a request and never reads the answer is closed once
    /// `write_idle_timeout` passes with no byte taken, and its
    /// `max_in_flight` place comes back.
    ///
    /// The answer is a stream of chunks far larger than any socket buffer, so
    /// a platform that takes one large write whole still parks a later one.
    /// The drain period is longer than the client's patience, so a close
    /// inside it is the write wait's. The client reads only once the loop has
    /// ended, so what it reads is less than was offered. `hyper` probes the
    /// read side between chunks, and a probe while a write is parked must not
    /// put the connection under the keep-alive wait (`crate::io`'s
    /// `poll_read`).
    #[test]
    fn a_client_that_reads_no_answer_is_closed_at_the_write_wait() {
        const CHUNK: usize = 64 * 1024;
        const CHUNKS: usize = 4096;
        let mut listener = NvsListener::bind("127.0.0.1:0".parse().expect("a literal address"))
            .expect("the OS refused a port");
        let addr = listener
            .local_addr()
            .expect("a bound listener had no address");
        let (admission, serving) = counted();
        let (loop_ended, read_now) = crossbeam_channel::bounded::<()>(1);

        let client = std::thread::spawn(move || {
            let mut socket = TcpStream::connect(addr).expect("the loopback refused a connection");
            socket
                .set_read_timeout(Some(CLIENT_PATIENCE))
                .expect("the socket refused a read timeout");
            socket
                .write_all(b"GET /export HTTP/1.1\r\nHost: localhost\r\n\r\n")
                .expect("the write failed");
            // A send error is the loop's own panic dropping the sender, and
            // the reads below then end at once anyway.
            let _ = read_now.recv_timeout(CLIENT_PATIENCE * 2);
            let mut read = 0_usize;
            let mut buffer = vec![0_u8; CHUNK];
            while let Ok(got @ 1..) = socket.read(&mut buffer) {
                read += got;
            }
            read
        });

        let ended = Rc::new(RefCell::new(None::<(usize, String)>));
        let handler = Rc::new({
            let ended = Rc::clone(&ended);
            move |request: Request<Incoming>, _origin: Origin, _: &Record| {
                let inbound =
                    nvs_runtime::Inbound::new(request.method().as_str(), request.uri().path(), "");
                let ended = Rc::clone(&ended);
                let program: Program = Box::new(move |child: &mut Ctx, _args| {
                    let cell = child
                        .inbound()
                        .and_then(nvs_runtime::Inbound::response_stream_slot)
                        .cloned()
                        .expect("a served request was offered no response-stream cell");
                    let emit = cell
                        .open("text/plain", None, Vec::new(), None)
                        .expect("the first stream on a request opens");
                    child.set_body_stream(emit);
                    let stream = child.body_stream().expect("the writing half was just set");
                    let mut sent = 0;
                    let mut failure = String::from("every chunk was sent");
                    while sent < CHUNKS {
                        if let Err(failed) = stream.send(vec![b'x'; CHUNK]) {
                            failure = failed.into();
                            break;
                        }
                        sent += 1;
                    }
                    *ended.borrow_mut() = Some((sent, failure));
                    Value::null()
                });
                Reply::Run(
                    Isolate::new(program, Value::null(), Output::Capture).answering(inbound),
                    None,
                    None,
                )
            }
        });
        let waits = Waits {
            write_idle: Duration::from_millis(300),
            drain: Duration::from_secs(60),
            ..Waits::default()
        };
        let mut sched = nvs_host::Scheduler::new();
        let _installed =
            nvs_host::reactor::install(nvs_host::Reactor::new().expect("the OS refused a poll"));
        sched.spawn(Ctx::new(OutputSink::Sink), TaskRoot::Request, move |_ctx| {
            serve_on_this_core(
                &mut listener,
                &handler,
                waits,
                &serving,
                &Draining::detached(),
                |_note| {},
                || ControlFlow::Break(()),
            )
            .expect("the accept loop failed");
        });
        run_the_core(&mut sched);
        let _ = loop_ended.send(());

        let read = client.join().expect("the client thread panicked");
        let (sent, failure) = ended
            .borrow_mut()
            .take()
            .expect("the program never ended, so its connection was never closed");
        assert!(
            sent < CHUNKS && read < CHUNKS * CHUNK,
            "a client that read nothing was still sent the whole answer: {sent} chunk(s) \
             sent, {read} byte(s) read, and the last send said {failure:?}"
        );
        assert!(
            failure.contains("the client is no longer reading this response body"),
            "the send the closed connection stopped: {failure:?}"
        );
        assert_eq!(
            admission.in_flight(),
            0,
            "a request whose client read nothing kept its place"
        );
    }

    /// The keep-alive wait, which is the one that proves the phase machine
    /// **moves**: this connection is answered under the header wait and then
    /// closed under a different one. The header wait is left far above the
    /// client's own patience on purpose, so a machine stuck in
    /// [`Phase::Head`](crate::io::Phase::Head) fails the assertion rather than
    /// passing it slowly.
    #[test]
    fn an_idle_kept_alive_connection_is_closed_by_the_keepalive_wait() {
        let mut listener = NvsListener::bind("127.0.0.1:0".parse().expect("a literal address"))
            .expect("the OS refused a port");
        let addr = listener
            .local_addr()
            .expect("a bound listener had no address");

        let client = std::thread::spawn(move || {
            let mut socket = TcpStream::connect(addr).expect("the loopback refused a connection");
            socket
                .set_read_timeout(Some(CLIENT_PATIENCE))
                .expect("the socket refused a read timeout");
            // No `Connection: close`, so the connection is the server's to keep
            // and the client asks for nothing more.
            socket
                .write_all(b"GET /one HTTP/1.1\r\nHost: localhost\r\n\r\n")
                .expect("the write failed");
            let mut seen = String::new();
            (socket.read_to_string(&mut seen).is_ok(), seen)
        });

        let waits = Waits {
            header: Duration::from_secs(30),
            keepalive: Duration::from_millis(60),
            ..Waits::default()
        };
        let mut sched = nvs_host::Scheduler::new();
        let _installed =
            nvs_host::reactor::install(nvs_host::Reactor::new().expect("the OS refused a poll"));
        sched.spawn(Ctx::new(OutputSink::Sink), TaskRoot::Request, move |_ctx| {
            serve_on_this_core(
                &mut listener,
                &echo_the_path(),
                waits,
                &wide_open(),
                &Draining::detached(),
                |_note| {},
                || ControlFlow::Break(()),
            )
            .expect("the accept loop failed");
        });
        nvs_host::run_until_idle(&mut sched).expect("the loop failed");

        let (closed, seen) = client.join().expect("the client thread panicked");
        assert!(
            seen.contains("hello /one"),
            "the connection was closed before it answered: {seen}"
        );
        assert!(
            closed,
            "an idle kept-alive connection was still open a header wait later: {seen}"
        );
    }

    /// [`serve_connection`]'s drive, on `ConnectionIo::ending_at_drain`'s
    /// wake: a drain closes a connection that is idle between requests the
    /// moment it sees the drain — not when its keep-alive wait ends, and not
    /// at the drain period's end either. Both are far longer here than the
    /// case is allowed to take, so a drain that waited either one out fails by
    /// the clock rather than passing slowly.
    ///
    /// The drain is the accept loop's own: `keep_serving` breaks after the one
    /// connection, and the loop's tail begins the drain before that connection
    /// has even been answered — so the case also holds that a request already
    /// moving is served to its end and only the idle wait after it is cut.
    #[test]
    fn an_idle_kept_alive_connection_is_closed_when_the_drain_begins() {
        let mut listener = NvsListener::bind("127.0.0.1:0".parse().expect("a literal address"))
            .expect("the OS refused a port");
        let addr = listener
            .local_addr()
            .expect("a bound listener had no address");

        let client = std::thread::spawn(move || {
            let mut socket = TcpStream::connect(addr).expect("the loopback refused a connection");
            socket
                .set_read_timeout(Some(CLIENT_PATIENCE))
                .expect("the socket refused a read timeout");
            socket
                .write_all(b"GET /one HTTP/1.1\r\nHost: localhost\r\n\r\n")
                .expect("the write failed");
            let began = Instant::now();
            let mut seen = String::new();
            let closed = socket.read_to_string(&mut seen).is_ok();
            (closed, seen, began.elapsed())
        });

        let waits = Waits {
            header: Duration::from_secs(30),
            keepalive: Duration::from_secs(30),
            drain: Duration::from_secs(30),
            ..Waits::default()
        };
        let mut sched = nvs_host::Scheduler::new();
        let _installed =
            nvs_host::reactor::install(nvs_host::Reactor::new().expect("the OS refused a poll"));
        sched.spawn(Ctx::new(OutputSink::Sink), TaskRoot::Request, move |_ctx| {
            serve_on_this_core(
                &mut listener,
                &echo_the_path(),
                waits,
                &wide_open(),
                &Draining::detached(),
                |_note| {},
                || ControlFlow::Break(()),
            )
            .expect("the accept loop failed");
        });
        nvs_host::run_until_idle(&mut sched).expect("the loop failed");

        let (closed, seen, took) = client.join().expect("the client thread panicked");
        assert!(
            seen.contains("hello /one"),
            "the request in flight when the drain began was not answered: {seen}"
        );
        assert!(
            closed && took < HANG_GUARD,
            "the drain waited out a period on an idle connection: closed after {took:?}"
        );
    }

    /// `rule:concurrency/a-drain-closes-a-connection-cleanly`'s bound on work
    /// in progress, for a request whose program is still running: at the drain
    /// period's end the request tree is cancelled, the client is answered
    /// `503` with `Connection: close`, and the accept loop's drain returns.
    ///
    /// The program sleeps far longer than [`CLIENT_PATIENCE`], so a drain that
    /// waited for it fails by the clock rather than passing slowly. The drain
    /// is the accept loop's own, begun once the one connection is accepted.
    #[test]
    fn a_request_still_running_at_the_drain_periods_end_is_answered_503() {
        let mut listener = NvsListener::bind("127.0.0.1:0".parse().expect("a literal address"))
            .expect("the OS refused a port");
        let addr = listener
            .local_addr()
            .expect("a bound listener had no address");

        let client = std::thread::spawn(move || {
            let mut socket = TcpStream::connect(addr).expect("the loopback refused a connection");
            socket
                .set_read_timeout(Some(CLIENT_PATIENCE))
                .expect("the socket refused a read timeout");
            socket
                .write_all(b"GET /slow HTTP/1.1\r\nHost: localhost\r\n\r\n")
                .expect("the write failed");
            let began = Instant::now();
            let mut seen = String::new();
            let closed = socket.read_to_string(&mut seen).is_ok();
            (closed, seen, began.elapsed())
        });

        let sleeps_past_the_drain =
            Rc::new(|_request: Request<Incoming>, _origin: Origin, _: &Record| {
                let program: Program = Box::new(|_child: &mut Ctx, _args| {
                    let _ = nvs_host::sleep(Duration::from_secs(600));
                    Value::null()
                });
                Reply::run(Isolate::new(program, Value::null(), Output::Capture))
            });
        let waits = Waits {
            drain: Duration::from_millis(300),
            ..Waits::default()
        };
        let mut sched = nvs_host::Scheduler::new();
        let _installed =
            nvs_host::reactor::install(nvs_host::Reactor::new().expect("the OS refused a poll"));
        sched.spawn(Ctx::new(OutputSink::Sink), TaskRoot::Request, move |_ctx| {
            serve_on_this_core(
                &mut listener,
                &sleeps_past_the_drain,
                waits,
                &wide_open(),
                &Draining::detached(),
                |_note| {},
                || ControlFlow::Break(()),
            )
            .expect("the accept loop failed");
        });
        nvs_host::run_until_idle(&mut sched).expect("the loop failed");

        let (closed, seen, took) = client.join().expect("the client thread panicked");
        assert!(
            seen.starts_with("HTTP/1.1 503 Service Unavailable\r\n"),
            "a request still running at the drain period's end was not answered 503 \
             (closed {closed} after {took:?}): {seen}"
        );
        assert!(
            seen.to_ascii_lowercase().contains("connection: close"),
            "the 503 did not tell the client the connection closes: {seen}"
        );
        assert!(
            closed && took < HANG_GUARD,
            "the drain waited for the running request: closed after {took:?}"
        );
    }

    /// `rule:concurrency/a-drain-closes-a-connection-cleanly`'s bound on work
    /// in progress, for a response already being streamed: at the drain
    /// period's end the connection closes with no terminating chunk, so the
    /// client cannot read the cut body as a whole one.
    ///
    /// The program writes one chunk and then sleeps far longer than
    /// [`CLIENT_PATIENCE`], so a drain that waited for it fails by the clock.
    #[test]
    fn a_response_still_streaming_at_the_drain_periods_end_is_cut_without_its_last_chunk() {
        let mut listener = NvsListener::bind("127.0.0.1:0".parse().expect("a literal address"))
            .expect("the OS refused a port");
        let addr = listener
            .local_addr()
            .expect("a bound listener had no address");

        let client = std::thread::spawn(move || {
            let mut socket = TcpStream::connect(addr).expect("the loopback refused a connection");
            socket
                .set_read_timeout(Some(CLIENT_PATIENCE))
                .expect("the socket refused a read timeout");
            socket
                .write_all(b"GET /export HTTP/1.1\r\nHost: localhost\r\n\r\n")
                .expect("the write failed");
            let began = Instant::now();
            let mut seen = Vec::new();
            let mut buffer = [0_u8; 512];
            // An aborted connection may arrive as a reset rather than an end,
            // and both are a close. Only the read timeout is not.
            let closed = loop {
                match socket.read(&mut buffer) {
                    Ok(0) => break true,
                    Ok(read) => seen.extend_from_slice(&buffer[..read]),
                    Err(error) => {
                        break !matches!(
                            error.kind(),
                            std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                        );
                    }
                }
            };
            (
                closed,
                String::from_utf8_lossy(&seen).into_owned(),
                began.elapsed(),
            )
        });

        let streams_past_the_drain =
            Rc::new(|request: Request<Incoming>, _origin: Origin, _: &Record| {
                let inbound =
                    nvs_runtime::Inbound::new(request.method().as_str(), request.uri().path(), "");
                let program: Program = Box::new(|child: &mut Ctx, _args| {
                    let cell = child
                        .inbound()
                        .and_then(nvs_runtime::Inbound::response_stream_slot)
                        .cloned()
                        .expect("a served request was offered no response-stream cell");
                    let emit = cell
                        .open("text/plain", None, Vec::new(), None)
                        .expect("the first stream on a request opens");
                    child.set_body_stream(emit);
                    child
                        .body_stream()
                        .expect("the writing half was just set")
                        .send(b"opened;".to_vec())
                        .expect("the first chunk goes into an empty cell");
                    let _ = nvs_host::sleep(Duration::from_secs(600));
                    Value::null()
                });
                Reply::Run(
                    Isolate::new(program, Value::null(), Output::Capture).answering(inbound),
                    None,
                    None,
                )
            });
        let waits = Waits {
            drain: Duration::from_millis(300),
            ..Waits::default()
        };
        let mut sched = nvs_host::Scheduler::new();
        let _installed =
            nvs_host::reactor::install(nvs_host::Reactor::new().expect("the OS refused a poll"));
        sched.spawn(Ctx::new(OutputSink::Sink), TaskRoot::Request, move |_ctx| {
            serve_on_this_core(
                &mut listener,
                &streams_past_the_drain,
                waits,
                &wide_open(),
                &Draining::detached(),
                |_note| {},
                || ControlFlow::Break(()),
            )
            .expect("the accept loop failed");
        });
        nvs_host::run_until_idle(&mut sched).expect("the loop failed");

        let (closed, seen, took) = client.join().expect("the client thread panicked");
        assert!(
            seen.starts_with("HTTP/1.1 200 OK\r\n") && seen.contains("opened;"),
            "the stream's head and first chunk were not written before the cut: {seen}"
        );
        assert!(
            !seen.ends_with("0\r\n\r\n"),
            "a stream cut by the drain ended with its terminating chunk: {seen}"
        );
        assert!(
            closed && took < HANG_GUARD,
            "the drain waited for the streaming request: closed after {took:?}"
        );
    }

    /// `rule:concurrency/a-drain-closes-a-connection-cleanly`'s bound on work
    /// in progress, for a whole response still being written: a client that
    /// reads it slowly but steadily does not keep the accept loop's drain open
    /// past the drain period.
    ///
    /// The body is far larger than the loopback's socket buffers, and the
    /// client reads a little at a time, so every read restarts the connection's
    /// idle wait. What is timed is the server's drain and not what the client
    /// reads, because the kernel still sends what it was given after the
    /// connection closes. A platform whose socket takes the whole body in one
    /// write, as Windows does, has nothing left to cut.
    ///
    /// This is the outcome, and `crate::io`'s tests are the bound: `hyper`
    /// reads while the write is parked, which ends the response phase early
    /// (`crate::io::ConnectionIo::closing`), so this case cannot tell which of
    /// the two waits the drain ended.
    #[test]
    fn a_whole_response_still_being_written_at_the_drain_periods_end_is_cut() {
        const WHOLE: usize = 32 * 1024 * 1024;
        let mut listener = NvsListener::bind("127.0.0.1:0".parse().expect("a literal address"))
            .expect("the OS refused a port");
        let addr = listener
            .local_addr()
            .expect("a bound listener had no address");

        let served = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let client = std::thread::spawn({
            let served = Arc::clone(&served);
            move || {
                let mut socket =
                    TcpStream::connect(addr).expect("the loopback refused a connection");
                socket
                    .set_read_timeout(Some(CLIENT_PATIENCE))
                    .expect("the socket refused a read timeout");
                socket
                    .write_all(b"GET /export HTTP/1.1\r\nHost: localhost\r\n\r\n")
                    .expect("the write failed");
                let began = Instant::now();
                let mut head = Vec::new();
                let mut buffer = [0_u8; 4096];
                // Slowly, until the server's drain has ended or the client
                // runs out of patience. Closing the socket then is what ends a
                // write the drain did not end.
                while !served.load(std::sync::atomic::Ordering::Acquire)
                    && began.elapsed() < CLIENT_PATIENCE
                {
                    match socket.read(&mut buffer) {
                        Ok(0) | Err(_) => break,
                        Ok(read) => {
                            if head.len() < 512 {
                                head.extend_from_slice(&buffer[..read]);
                            }
                            std::thread::sleep(Duration::from_millis(10));
                        }
                    }
                }
                String::from_utf8_lossy(&head).into_owned()
            }
        });

        let answers_with_a_large_body =
            Rc::new(|_request: Request<Incoming>, _origin: Origin, _: &Record| {
                Reply::Done(Response::new(Answer::new(Bytes::from(vec![b'x'; WHOLE]))))
            });
        let waits = Waits {
            drain: Duration::from_millis(300),
            ..Waits::default()
        };
        let mut sched = nvs_host::Scheduler::new();
        let _installed =
            nvs_host::reactor::install(nvs_host::Reactor::new().expect("the OS refused a poll"));
        sched.spawn(Ctx::new(OutputSink::Sink), TaskRoot::Request, move |_ctx| {
            serve_on_this_core(
                &mut listener,
                &answers_with_a_large_body,
                waits,
                &wide_open(),
                &Draining::detached(),
                |_note| {},
                || ControlFlow::Break(()),
            )
            .expect("the accept loop failed");
        });
        let began = Instant::now();
        run_the_core(&mut sched);
        let took = began.elapsed();
        served.store(true, std::sync::atomic::Ordering::Release);

        let head = client.join().expect("the client thread panicked");
        assert!(
            head.starts_with("HTTP/1.1 200 OK\r\n"),
            "the response's head was not written before the cut: {head}"
        );
        assert!(
            took < HANG_GUARD,
            "the drain waited for the response being written: it ended after {took:?}"
        );
    }

    /// `rule:http-server/the-server-block-is-boot-class`'s valve, and the load-bearing half of it is the **order**:
    /// the handler is never asked, so no mount was selected, no isolate was
    /// allocated and no Novis code ran for a request the ceiling refused. A
    /// case that only asserted the `503` would pass just as well against a cap
    /// that allocated in order to refuse, which is the cap
    /// `rule:http-server/max-in-flight-refuses-before-allocating` says does not
    /// protect what it exists to protect.
    #[test]
    fn an_over_capacity_request_is_refused_with_503_before_it_is_allocated() {
        let mut listener = NvsListener::bind("127.0.0.1:0".parse().expect("a literal address"))
            .expect("the OS refused a port");
        let addr = listener
            .local_addr()
            .expect("a bound listener had no address");

        let admission = Arc::new(Admission::new(&Ceiling::of(&Capacity {
            configured: 1,
            per_request: None,
            budget: None,
        })));
        // The same count the loop is given, held here so the guard below can
        // outlive the handle the accept task takes.
        let serving = Serving::new(
            Arc::clone(&admission),
            Arc::new(Secure::default()),
            Arc::new(Trusted::none()),
            Arc::new(Cors::default()),
            Arc::default(),
        );
        // The one place this valve has, taken and held for the whole run: the
        // request below therefore arrives *at* the ceiling, which is the state
        // the assertions are about and not a race to reproduce.
        let _at_the_ceiling = admission.admit().expect("a fresh valve refused");

        // Set by the handler, and the point of the case is that it stays false.
        let asked = Rc::new(Cell::new(false));
        let handler = Rc::new({
            let asked = Rc::clone(&asked);
            move |_request: Request<Incoming>, _origin: Origin, _: &Record| {
                asked.set(true);
                Reply::not_found()
            }
        });

        let client = std::thread::spawn(move || {
            let mut socket = TcpStream::connect(addr).expect("the loopback refused a connection");
            socket
                .set_read_timeout(Some(CLIENT_PATIENCE))
                .expect("the socket refused a read timeout");
            socket
                .write_all(b"GET /busy HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
                .expect("the write failed");
            let mut answer = String::new();
            socket
                .read_to_string(&mut answer)
                .expect("the response could not be read");
            answer
        });

        let mut sched = nvs_host::Scheduler::new();
        let _installed =
            nvs_host::reactor::install(nvs_host::Reactor::new().expect("the OS refused a poll"));
        sched.spawn(Ctx::new(OutputSink::Sink), TaskRoot::Request, move |_ctx| {
            serve_on_this_core(
                &mut listener,
                &handler,
                Waits::default(),
                &serving,
                &Draining::detached(),
                |_note| {},
                || ControlFlow::Break(()),
            )
            .expect("the accept loop failed");
        });
        nvs_host::run_until_idle(&mut sched).expect("the loop failed");

        let answer = client.join().expect("the client thread panicked");
        assert!(
            answer.starts_with("HTTP/1.1 503 Service Unavailable\r\n"),
            "a request at the ceiling was not refused: {answer}"
        );
        assert!(
            answer.to_ascii_lowercase().contains("retry-after: 1"),
            "the refusal gave a proxy nothing to fail over on: {answer}"
        );
        assert!(
            !asked.get(),
            "the handler was asked for a request the ceiling had already refused"
        );
    }

    /// One worker under a valve the whole fleet shares: this core's listener,
    /// the connections it accepts before its loop's tail, and a report on every
    /// request the handler is *asked* for — which is exactly the requests the
    /// ceiling admitted, because the valve is asked before the handler is.
    ///
    /// The program reads its request's body to the end, so a client still owing
    /// bytes parks the run there: a place is taken before the handler and given
    /// back when the answer exists, and a body that has not all arrived is what
    /// holds one open for as long as a test needs it.
    fn one_admitting_core(
        listener: std::net::TcpListener,
        serving: Serving,
        connections: usize,
        admitted: crossbeam_channel::Sender<()>,
    ) -> impl FnOnce(&mut nvs_host::Scheduler) + Send + 'static {
        move |sched| {
            let mut listener =
                NvsListener::from_std(listener).expect("the OS refused a non-blocking listener");
            let _installed = nvs_host::reactor::install(
                nvs_host::Reactor::new().expect("the OS refused a poll"),
            );
            let handler = Rc::new(
                move |request: Request<Incoming>, _origin: Origin, _: &Record| {
                    let _ = admitted.send(());
                    let (inbound, supply) = carrying(request);
                    let program: Program = Box::new(|run: &mut Ctx, _args| {
                        if let Some(inbound) = run.inbound_mut()
                            && let Some(body) = inbound.body()
                        {
                            while let Ok(Some(_chunk)) = body.next_chunk() {}
                        }
                        run.write_output(b"served").expect("a buffer");
                        Value::null()
                    });
                    Reply::Run(
                        Isolate::new(program, Value::null(), Output::Capture).answering(inbound),
                        supply,
                        None,
                    )
                },
            );
            sched.spawn(Ctx::new(OutputSink::Sink), TaskRoot::Request, move |_ctx| {
                let left = Cell::new(connections);
                serve_on_this_core(
                    &mut listener,
                    &handler,
                    Waits::default(),
                    &serving,
                    &Draining::detached(),
                    |_note| {},
                    || {
                        left.set(left.get() - 1);
                        if left.get() == 0 {
                            ControlFlow::Break(())
                        } else {
                            ControlFlow::Continue(())
                        }
                    },
                )
                .expect("the accept loop failed");
            });
            run_the_core(sched);
        }
    }

    /// `rule:http-server/admission-is-arithmetic-not-a-number`'s counter is
    /// **one relaxed atomic for the process**, so what it guards is the fleet's
    /// ceiling and never a share of it handed out per core.
    ///
    /// Both halves are asserted here, and the first is the one a per-core
    /// counter would pass on its own: one core takes *both* of the two places
    /// while its neighbour has served nothing, which a ceiling divided by the
    /// core count would have refused. Only then does a request on that idle
    /// core meet the `503` — a core with nothing in flight of its own can be
    /// refusing against no count but the one the other core filled.
    ///
    /// Two places rather than more because two is the smallest ceiling that can
    /// tell those two shapes apart, and each is held by a body three bytes
    /// short: nothing here waits on a timing window.
    #[test]
    fn the_in_flight_ceiling_is_fleet_wide_so_a_hot_core_cannot_refuse_while_neighbours_idle() {
        /// A request whose body is three bytes short, so its run parks holding
        /// its place in the count until the rest of the body is written.
        fn holding(addr: std::net::SocketAddr) -> TcpStream {
            let mut socket = TcpStream::connect(addr).expect("the loopback refused a connection");
            socket
                .set_read_timeout(Some(CLIENT_PATIENCE))
                .expect("the socket refused a read timeout");
            socket
                .write_all(
                    b"POST /hot HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\
                      Content-Length: 5\r\n\r\nab",
                )
                .expect("the write failed");
            socket
        }

        let cpus = nvs_host::cpus();
        let Some(first_cpu) = cpus.first().copied() else {
            // A host that enumerates no CPU is served from the boot thread, so
            // there is no second core there to share a count with.
            return;
        };
        let second_cpu = cpus.get(1).copied().unwrap_or(first_cpu);

        let admission = Arc::new(Admission::new(&Ceiling::of(&Capacity {
            configured: 2,
            per_request: None,
            budget: None,
        })));
        // One valve, cloned into both workers, which is what `nvs serve` hands
        // a fleet: the `Arc` is the count, and a clone of it is not a second.
        let serving = Serving::new(
            Arc::clone(&admission),
            Arc::new(Secure::default()),
            Arc::new(Trusted::none()),
            Arc::new(Cors::default()),
            Arc::default(),
        );

        let hot_socket = std::net::TcpListener::bind("127.0.0.1:0").expect("the OS refused a port");
        let hot_addr = hot_socket
            .local_addr()
            .expect("a bound listener had no address");
        let idle_socket =
            std::net::TcpListener::bind("127.0.0.1:0").expect("the OS refused a port");
        let idle_addr = idle_socket
            .local_addr()
            .expect("a bound listener had no address");

        let (hot_asked, hot_admitted) = crossbeam_channel::unbounded();
        let (idle_asked, idle_admitted) = crossbeam_channel::unbounded();

        let hot_worker = nvs_host::Worker::spawn(
            first_cpu,
            one_admitting_core(hot_socket, serving.clone(), 2, hot_asked),
        )
        .expect("the OS refused a worker thread");
        let idle_worker = nvs_host::Worker::spawn(
            second_cpu,
            one_admitting_core(idle_socket, serving, 1, idle_asked),
        )
        .expect("the OS refused a worker thread");

        let mut first = holding(hot_addr);
        hot_admitted
            .recv_timeout(CLIENT_PATIENCE)
            .expect("the hot core never admitted the first request of the fleet's two");
        let mut second = holding(hot_addr);
        hot_admitted.recv_timeout(CLIENT_PATIENCE).expect(
            "one core did not get both of the fleet's places, so the ceiling had been divided \
             per core and a hot core refuses while its neighbours idle",
        );

        let mut refused = TcpStream::connect(idle_addr).expect("the loopback refused a connection");
        refused
            .set_read_timeout(Some(CLIENT_PATIENCE))
            .expect("the socket refused a read timeout");
        refused
            .write_all(b"GET /neighbour HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
            .expect("the write failed");
        let mut answer = String::new();
        refused
            .read_to_string(&mut answer)
            .expect("the response could not be read");
        assert!(
            answer.starts_with("HTTP/1.1 503 Service Unavailable\r\n"),
            "a core answered a request the fleet had no place left for, so it was counting \
             against a ceiling of its own: {answer}"
        );
        // `Ok` is the one answer that fails. The sender lives in the idle
        // core's handler, and that core serves one connection, so by the time
        // the `503` has been read to its end the core may already have left
        // its loop and dropped it: a disconnected channel says the handler is
        // gone, not that it was asked.
        assert!(
            idle_admitted.try_recv().is_err(),
            "the handler was asked for a request the fleet's ceiling had already refused"
        );
        assert_eq!(
            admission.in_flight(),
            2,
            "the fleet's count is not the two places its one hot core is holding"
        );

        // The bodies both runs are still owed: each answer is one place given
        // back, and a core's loop returns once its own tally reaches zero.
        for (which, socket) in [("first", &mut first), ("second", &mut second)] {
            socket
                .write_all(b"cde")
                .expect("the rest of the body could not be written");
            let mut answer = String::new();
            socket
                .read_to_string(&mut answer)
                .expect("the response could not be read");
            assert!(
                answer.starts_with("HTTP/1.1 200 OK\r\n"),
                "the hot core's {which} request was admitted and then not answered: {answer}"
            );
        }
        drop(first);
        drop(second);
        drop(refused);
        hot_worker.join().expect("the hot core panicked");
        idle_worker.join().expect("the idle core panicked");
    }

    /// `rule:http-server/admission-is-arithmetic-not-a-number` admits by what
    /// requests hold, so a cap is how much one request may grow and not what
    /// each one is assumed to take. Sixteen waiting requests under a 1 GiB cap
    /// and 8 GiB of room are all admitted: each holds a few kilobytes, and
    /// there is room for one more to reach its cap. Dividing the room by the
    /// cap would have refused every request past the eighth.
    #[test]
    fn many_waiting_requests_under_a_large_cap_are_all_admitted() {
        const WAITING: usize = 16;
        const GIB: u64 = 1024 * 1024 * 1024;

        let cpus = nvs_host::cpus();
        let Some(cpu) = cpus.first().copied() else {
            // A host that enumerates no CPU has no core thread to publish
            // what it holds.
            return;
        };
        let admission = Arc::new(Admission::new(&Ceiling::of(&Capacity {
            configured: 10_000,
            per_request: Some(GIB),
            budget: Some(crate::admit::ENGINE_RESERVE + 8 * GIB),
        })));
        let serving = Serving::new(
            Arc::clone(&admission),
            Arc::new(Secure::default()),
            Arc::new(Trusted::none()),
            Arc::new(Cors::default()),
            Arc::default(),
        );
        let socket = std::net::TcpListener::bind("127.0.0.1:0").expect("the OS refused a port");
        let addr = socket
            .local_addr()
            .expect("a bound listener had no address");
        let (asked, admitted) = crossbeam_channel::unbounded();
        let worker =
            nvs_host::Worker::spawn(cpu, one_admitting_core(socket, serving, WAITING, asked))
                .expect("the OS refused a worker thread");

        // Each body is three bytes short, so each run waits holding its place.
        let mut waiting = Vec::with_capacity(WAITING);
        for which in 1..=WAITING {
            let mut socket = TcpStream::connect(addr).expect("the loopback refused a connection");
            socket
                .set_read_timeout(Some(CLIENT_PATIENCE))
                .expect("the socket refused a read timeout");
            socket
                .write_all(
                    b"POST /wait HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\
                      Content-Length: 5\r\n\r\nab",
                )
                .expect("the write failed");
            admitted.recv_timeout(CLIENT_PATIENCE).unwrap_or_else(|_| {
                panic!("waiting request {which} was refused, so the cap was taken as what each request holds")
            });
            waiting.push(socket);
        }
        assert_eq!(admission.in_flight(), WAITING);

        for socket in &mut waiting {
            socket
                .write_all(b"cde")
                .expect("the rest of the body could not be written");
            let mut answer = String::new();
            socket
                .read_to_string(&mut answer)
                .expect("the response could not be read");
            assert!(
                answer.starts_with("HTTP/1.1 200 OK\r\n"),
                "an admitted request was not answered: {answer}"
            );
        }
        drop(waiting);
        worker.join().expect("the core panicked");
        assert_eq!(admission.in_flight(), 0, "a place was not given back");
    }

    /// A mebibyte, for the shedding cases below.
    const MIB: u64 = 1024 * 1024;

    /// The environment variable that marks a case's own process
    /// ([`in_a_process_of_its_own`]).
    const ALONE: &str = "NVS_SERVE_CASE_ALONE";

    /// Whether this process is the one the case `name` runs in.
    ///
    /// A case that sets the server's memory limit runs in a process of its own,
    /// because the limit and the gauges belong to the process: another case's
    /// cores would count against it, and its limit would stop their requests.
    /// Outside that process, this runs the test binary again for `name` alone,
    /// asserts that the case passed there, and answers `false`.
    fn in_a_process_of_its_own(name: &str) -> bool {
        if std::env::var_os(ALONE).is_some() {
            return true;
        }
        let path = format!("serve::tests::{name}");
        let ran = nvs_repo::spawn(
            std::env::current_exe().expect("the test binary knows its own path"),
            &[],
        )
        .args([path.as_str(), "--exact", "--test-threads=1", "--nocapture"])
        .env(ALONE, "1")
        .output()
        .expect("the test binary runs");
        let said = format!(
            "{}{}",
            String::from_utf8_lossy(&ran.stdout),
            String::from_utf8_lossy(&ran.stderr)
        );
        assert!(ran.status.success(), "{said}");
        assert!(said.contains("1 passed"), "the case did not run: {said}");
        false
    }

    /// One core that serves `connections` connections with
    /// [`one_admitting_core`]'s handler under a server memory limit of `room`,
    /// its address, and the channel each admitted request is told on. `None`
    /// on a host that enumerates no CPU.
    fn a_core_with_room(
        room: u64,
        connections: usize,
    ) -> Option<(
        std::net::SocketAddr,
        nvs_host::Worker<()>,
        crossbeam_channel::Receiver<()>,
    )> {
        let cpu = nvs_host::cpus().first().copied()?;
        let ceiling = Ceiling::of(&Capacity {
            configured: 10_000,
            per_request: Some(4 * MIB),
            budget: Some(crate::admit::ENGINE_RESERVE + room),
        });
        ceiling.arm();
        let serving = Serving::new(
            Arc::new(Admission::new(&ceiling)),
            Arc::new(Secure::default()),
            Arc::new(Trusted::none()),
            Arc::new(Cors::default()),
            Arc::default(),
        );
        let socket = std::net::TcpListener::bind("127.0.0.1:0").expect("the OS refused a port");
        let addr = socket
            .local_addr()
            .expect("a bound listener had no address");
        let (asked, admitted) = crossbeam_channel::unbounded();
        let worker =
            nvs_host::Worker::spawn(cpu, one_admitting_core(socket, serving, connections, asked))
                .expect("the OS refused a worker thread");
        Some((addr, worker, admitted))
    }

    /// Opens and closes connections until the core has served `left` more, so
    /// its accept loop ends.
    fn use_up(addr: std::net::SocketAddr, left: usize) {
        for _ in 0..left {
            drop(TcpStream::connect(addr).expect("the loopback refused a connection"));
        }
    }

    /// A connection that has sent the first `bytes` bytes of a request head
    /// and nothing more. A write the server ends early leaves it closed.
    fn an_unfinished_head(addr: std::net::SocketAddr, bytes: usize) -> TcpStream {
        let mut socket = TcpStream::connect(addr).expect("the loopback refused a connection");
        let mut head = a_head_of(MAX_HEAD_BYTES + 4, false);
        head.truncate(bytes);
        let _ = socket.write_all(&head);
        socket
    }

    /// A keep-alive connection that has been answered a request with a head of
    /// `bytes` bytes, and now waits for its next one.
    fn an_idle_connection(addr: std::net::SocketAddr, bytes: usize) -> TcpStream {
        let mut socket = TcpStream::connect(addr).expect("the loopback refused a connection");
        socket
            .set_read_timeout(Some(CLIENT_PATIENCE))
            .expect("a read timeout");
        socket
            .write_all(&a_head_of(bytes, false))
            .expect("the request's write");
        let answer = one_response(&mut socket);
        assert!(answer.starts_with("HTTP/1.1 200 OK\r\n"), "{answer}");
        socket
    }

    /// Whether the server has closed `socket`, read without waiting: the end
    /// of the stream or a reset. Nothing to read yet means it is open.
    fn closed_by_the_server(socket: &TcpStream) -> bool {
        socket.set_nonblocking(true).expect("a non-blocking socket");
        let mut byte = [0_u8; 1];
        let mut reading = socket;
        let closed = match std::io::Read::read(&mut reading, &mut byte) {
            Ok(0) => true,
            Ok(_) => false,
            Err(error) => error.kind() != io::ErrorKind::WouldBlock,
        };
        socket.set_nonblocking(false).expect("a blocking socket");
        closed
    }

    /// `rule:http-server/admission-is-arithmetic-not-a-number`'s shedding:
    /// unfinished heads that total four times the server's room are sent to
    /// one core. What the process holds, with what its connections hold
    /// between requests, stays under the limit plus one publish step and one
    /// connection's read buffer: the crossing is seen inside the poll that
    /// reads, and that read ends before the closes run. A crossing a park
    /// finds is closed before the next connection reads, so no read starts past
    /// the limit. The server closes many
    /// of the heads, and a valid request sent during the flood is answered
    /// `200`.
    #[test]
    fn unfinished_heads_past_the_servers_memory_are_closed_and_a_request_is_still_answered() {
        if !in_a_process_of_its_own(
            "unfinished_heads_past_the_servers_memory_are_closed_and_a_request_is_still_answered",
        ) {
            return;
        }
        const ROOM: u64 = 32 * MIB;
        // An unfinished head of `MAX_HEAD_BYTES - 1` bytes holds about 800 KB
        // on its core (`MAX_HEAD_BYTES`'s doc), so this many hold four rooms.
        let heads = usize::try_from(4 * ROOM / 800_000).expect("a small count");
        // The heads, the valid request during the flood and the one after it.
        let Some((addr, worker, _admitted)) = a_core_with_room(ROOM, heads + 2) else {
            return;
        };
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let sampler = {
            let stop = Arc::clone(&stop);
            std::thread::spawn(move || {
                let mut most = 0_isize;
                while !stop.load(Ordering::Relaxed) {
                    most = most.max(nvs_runtime::budget::held_with_connections());
                    std::thread::yield_now();
                }
                most
            })
        };
        let a_valid_request = || {
            let mut valid = TcpStream::connect(addr).expect("the loopback refused a connection");
            valid
                .set_read_timeout(Some(CLIENT_PATIENCE))
                .expect("a read timeout");
            valid
                .write_all(b"GET / HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
                .expect("the valid request's write");
            let mut answer = String::new();
            valid
                .read_to_string(&mut answer)
                .expect("the valid request's answer");
            answer
        };
        let mut flood = Vec::with_capacity(heads);
        let mut answer = String::new();
        for which in 0..heads {
            flood.push(an_unfinished_head(addr, MAX_HEAD_BYTES - 1));
            if which == heads / 2 {
                answer = a_valid_request();
            }
        }
        // The core accepts in order, so once a request sent after the flood is
        // answered, the core has read every head before it.
        let after = a_valid_request();
        let closed = flood
            .iter()
            .filter(|socket| closed_by_the_server(socket))
            .count();
        stop.store(true, Ordering::Relaxed);
        let most = sampler.join().expect("the sampler panicked");
        drop(flood);
        worker.join().expect("the core panicked");
        nvs_runtime::budget::set_process_limit(None);

        assert!(
            answer.starts_with("HTTP/1.1 200 OK\r\n"),
            "a valid request during the flood was not answered: {answer}"
        );
        assert!(
            after.starts_with("HTTP/1.1 200 OK\r\n"),
            "a valid request after the flood was not answered: {after}"
        );
        let bound = isize::try_from(ROOM + 2 * MAX_HEAD_BYTES as u64).expect("a small constant")
            + nvs_runtime::budget::GAUGE_STEP;
        assert!(
            most <= bound,
            "the process held {most} bytes with its connections, past the limit, a step and one \
             read buffer ({bound})"
        );
        assert!(
            closed >= heads / 2,
            "the server closed {closed} of {heads} unfinished heads past its memory"
        );
    }

    /// A shed closes a connection part-way through a head before an idle one,
    /// whatever its size. A head of 1 KB is open while idle connections that
    /// hold about 800 KB each fill the room. The first shed closes the head,
    /// and most idle connections stay open.
    #[test]
    fn an_unfinished_head_is_closed_before_an_idle_connection() {
        if !in_a_process_of_its_own("an_unfinished_head_is_closed_before_an_idle_connection") {
            return;
        }
        const ROOM: u64 = 32 * MIB;
        const MOST: usize = 200;
        let Some((addr, worker, _admitted)) = a_core_with_room(ROOM, MOST + 1) else {
            return;
        };
        let head = an_unfinished_head(addr, 1024);
        let mut idle = Vec::with_capacity(MOST);
        let mut head_closed = false;
        while idle.len() < MOST {
            idle.push(an_idle_connection(addr, MAX_HEAD_BYTES - 1024));
            if closed_by_the_server(&head) {
                head_closed = true;
                break;
            }
        }
        let opened = idle.len();
        let idle_closed = idle
            .iter()
            .filter(|socket| closed_by_the_server(socket))
            .count();
        drop(head);
        drop(idle);
        use_up(addr, MOST - opened);
        worker.join().expect("the core panicked");
        nvs_runtime::budget::set_process_limit(None);

        assert!(
            head_closed,
            "the unfinished head stayed open while {opened} idle connections filled the room"
        );
        assert!(
            idle_closed * 2 < opened,
            "{idle_closed} of {opened} idle connections were closed with the head"
        );
    }

    /// What an idle connection holds outside the heap counts toward the
    /// server's limit too. The connections here are answered a small request
    /// and then wait, and their heap alone never fills the room. With their
    /// stacks they pass it, so the server closes one.
    #[test]
    fn idle_connections_are_closed_for_the_stacks_they_hold() {
        if !in_a_process_of_its_own("idle_connections_are_closed_for_the_stacks_they_hold") {
            return;
        }
        const ROOM: u64 = 5 * MIB;
        const MOST: usize = 130;
        // One more than it opens, because a core that has served its last
        // connection closes the idle ones.
        let Some((addr, worker, _admitted)) = a_core_with_room(ROOM, MOST + 1) else {
            return;
        };
        let mut idle = Vec::with_capacity(MOST);
        let mut shed = false;
        while idle.len() < MOST && !shed {
            idle.push(an_idle_connection(addr, 256));
            shed = idle.iter().any(closed_by_the_server);
        }
        let opened = idle.len();
        drop(idle);
        use_up(addr, MOST + 1 - opened);
        worker.join().expect("the core panicked");
        nvs_runtime::budget::set_process_limit(None);

        assert!(
            shed,
            "{opened} idle connections stayed open, and their stacks counted toward no limit"
        );
    }

    /// What an idle connection holds between requests is not a request's
    /// memory. Many connections are answered a small request and then wait.
    /// What admission counts stays almost the same, because `hyper`'s buffers
    /// are set aside with the rest of the connection.
    #[test]
    fn the_buffers_of_idle_connections_are_not_counted_as_a_requests() {
        if !in_a_process_of_its_own("the_buffers_of_idle_connections_are_not_counted_as_a_requests")
        {
            return;
        }
        const FIRST: usize = 20;
        const MORE: usize = 200;
        // The task of each connection, its context and its open socket.
        const EACH: isize = 4 * 1024;
        // One more than it opens, because a core that has served its last
        // connection closes the idle ones.
        let Some((addr, worker, _admitted)) = a_core_with_room(256 * MIB, FIRST + MORE + 1) else {
            return;
        };
        let mut idle = Vec::with_capacity(FIRST + MORE);
        // Each request publishes what its core holds as it ends, so both reads
        // are exact but for the last connection.
        idle.extend((0..FIRST).map(|_| an_idle_connection(addr, 256)));
        let before = nvs_runtime::budget::held_by_cores();
        idle.extend((0..MORE).map(|_| an_idle_connection(addr, 256)));
        let grew = nvs_runtime::budget::held_by_cores() - before;
        drop(idle);
        use_up(addr, 1);
        worker.join().expect("the core panicked");
        nvs_runtime::budget::set_process_limit(None);

        let each = grew / isize::try_from(MORE).expect("a small count");
        assert!(
            each <= EACH,
            "admission counts {each} bytes for each idle connection"
        );
    }

    /// A shed never closes a connection with a request in flight. A request
    /// with a large head waits for the rest of its body, and idle connections
    /// that each hold less fill the room until the server closes one of them.
    /// The waiting request is then answered `200`.
    #[test]
    fn a_connection_with_a_request_in_flight_is_never_closed_for_memory() {
        if !in_a_process_of_its_own(
            "a_connection_with_a_request_in_flight_is_never_closed_for_memory",
        ) {
            return;
        }
        const ROOM: u64 = 32 * MIB;
        const MOST: usize = 400;
        let Some((addr, worker, admitted)) = a_core_with_room(ROOM, MOST + 1) else {
            return;
        };
        let mut waiting = TcpStream::connect(addr).expect("the loopback refused a connection");
        waiting
            .set_read_timeout(Some(CLIENT_PATIENCE))
            .expect("a read timeout");
        let start = "POST /wait HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\
                     Content-Length: 5\r\nX-Pad: ";
        let mut head = start.as_bytes().to_vec();
        head.resize(MAX_HEAD_BYTES - 1024, b'p');
        head.extend_from_slice(b"\r\n\r\nab");
        waiting
            .write_all(&head)
            .expect("the waiting request's write");
        admitted
            .recv_timeout(CLIENT_PATIENCE)
            .expect("the waiting request was not admitted");

        let mut idle = Vec::with_capacity(MOST);
        let mut shed = false;
        while idle.len() < MOST && !shed {
            idle.push(an_idle_connection(addr, MAX_HEAD_BYTES / 2));
            shed = idle.iter().any(closed_by_the_server);
        }
        waiting
            .write_all(b"cde")
            .expect("the rest of the body could not be written");
        let mut answer = String::new();
        let read = waiting.read_to_string(&mut answer);
        let opened = idle.len();
        drop(idle);
        drop(waiting);
        use_up(addr, MOST - opened);
        worker.join().expect("the core panicked");
        nvs_runtime::budget::set_process_limit(None);

        assert!(
            shed,
            "no idle connection was closed while {opened} of them filled the room"
        );
        assert!(
            read.is_ok() && answer.starts_with("HTTP/1.1 200 OK\r\n"),
            "the request in flight was not answered ({read:?}): {answer}"
        );
    }

    /// One core that registers with the fleet's watchdog and then keeps
    /// serving: the control the case needs, because "the report named the
    /// wedged core" says nothing unless a second core was watched under the
    /// same watchdog and went unreported.
    ///
    /// It registers itself, from its own thread and right after installing its
    /// reactor, which is where a `DeadlineView` comes from and what
    /// `nvs-cli`'s `serve_on_worker` does at the same point.
    fn one_watched_core(
        watchdog: Arc<nvs_host::Watchdog>,
        cpu: nvs_host::CpuId,
        listener: std::net::TcpListener,
        connections: usize,
    ) -> impl FnOnce(&mut nvs_host::Scheduler) + Send + 'static {
        move |sched| {
            let mut listener =
                NvsListener::from_std(listener).expect("the OS refused a non-blocking listener");
            let _installed = nvs_host::reactor::install(
                nvs_host::Reactor::new().expect("the OS refused a poll"),
            );
            let _watched = watchdog.register(
                cpu,
                nvs_host::reactor::with_current(|reactor| reactor.deadline_view())
                    .expect("the reactor was installed on the line above"),
            );
            let handler = Rc::new(
                move |request: Request<Incoming>, _origin: Origin, _: &Record| {
                    let (inbound, supply) = carrying(request);
                    let program: Program = Box::new(|run: &mut Ctx, _args| {
                        run.write_output(b"served").expect("a buffer");
                        Value::null()
                    });
                    Reply::Run(
                        Isolate::new(program, Value::null(), Output::Capture).answering(inbound),
                        supply,
                        None,
                    )
                },
            );
            sched.spawn(Ctx::new(OutputSink::Sink), TaskRoot::Request, move |_ctx| {
                let left = Cell::new(connections);
                serve_on_this_core(
                    &mut listener,
                    &handler,
                    Waits::default(),
                    &wide_open(),
                    &Draining::detached(),
                    |_note| {},
                    || {
                        left.set(left.get() - 1);
                        if left.get() == 0 {
                            ControlFlow::Break(())
                        } else {
                            ControlFlow::Continue(())
                        }
                    },
                )
                .expect("the accept loop failed");
            });
            run_the_core(sched);
        }
    }

    /// One core that arms a deadline and then stops turning, which is the fault
    /// `rule:http-server/a-wedged-core-is-detected-by-its-deadline` exists for
    /// and the one no other bound in this file answers.
    ///
    /// The wedge is a blocking read on its task's own stack: a coroutine that
    /// does not yield is a thread that does not poll, so the deadline it filed
    /// one line earlier stays published and no later turn takes it back. That
    /// is a state rather than a race — the core is held there until the test
    /// drops the other end.
    fn one_wedged_core(
        watchdog: Arc<nvs_host::Watchdog>,
        cpu: nvs_host::CpuId,
        wedged: crossbeam_channel::Sender<()>,
        released: crossbeam_channel::Receiver<()>,
    ) -> impl FnOnce(&mut nvs_host::Scheduler) + Send + 'static {
        move |sched| {
            let _installed = nvs_host::reactor::install(
                nvs_host::Reactor::new().expect("the OS refused a poll"),
            );
            let _watched = watchdog.register(
                cpu,
                nvs_host::reactor::with_current(|reactor| reactor.deadline_view())
                    .expect("the reactor was installed on the line above"),
            );
            sched.spawn(Ctx::new(OutputSink::Sink), TaskRoot::Request, move |_ctx| {
                let id = nvs_host::current_task().expect("a task always runs on a core");
                nvs_host::reactor::with_current(|reactor| {
                    reactor.timers().arm(id, Instant::now());
                })
                .expect("the reactor was installed above");
                let _ = wedged.send(());
                let _ = released.recv();
            });
            run_the_core(sched);
        }
    }

    /// `rule:http-server/a-wedged-core-is-detected-by-its-deadline`'s detector
    /// is **one watchdog for the process with one entry per running core**, so
    /// what it reports is a core rather than the fleet.
    ///
    /// Both halves are asserted against two workers registered with the same
    /// watchdog. One arms a deadline and stops turning; the report names that
    /// core's CPU and no second report arrives for the neighbour, which is
    /// answering its deadlines and is watched by the same thread. The
    /// neighbour keeps serving throughout — before the report and after it —
    /// which is the other half: `rule:http-server/a-wedged-core-is-shed-never-killed`
    /// bounds firing to a record, so a stall must cost the fleet a core and
    /// never the process.
    #[test]
    fn the_watchdog_fires_per_worker_and_a_stalled_core_does_not_stall_the_fleet() {
        /// Short enough that this case is not a wait, and still far longer than
        /// the gap between two of a turning core's polls.
        const MARGIN: Duration = Duration::from_millis(150);
        /// Read every core this often, which sets the detection latency and
        /// nothing else.
        const SWEEP: Duration = Duration::from_millis(10);

        /// One request on its own connection, answered in full.
        fn ask(addr: std::net::SocketAddr, path: &str) -> String {
            let mut socket = TcpStream::connect(addr).expect("the loopback refused a connection");
            socket
                .set_read_timeout(Some(CLIENT_PATIENCE))
                .expect("the socket refused a read timeout");
            socket
                .write_all(
                    format!("GET {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
                        .as_bytes(),
                )
                .expect("the write failed");
            let mut answer = String::new();
            socket
                .read_to_string(&mut answer)
                .expect("the response could not be read");
            answer
        }

        let cpus = nvs_host::cpus();
        let (Some(serving_cpu), Some(wedged_cpu)) = (cpus.first().copied(), cpus.get(1).copied())
        else {
            // A report carries the CPU its core was pinned to and no other
            // name, so on a host with fewer than two both workers would
            // register under one and "which core was reported" is not a
            // question this fixture could ask.
            return;
        };

        let (reported, stalls) = crossbeam_channel::unbounded();
        // A sink of its own rather than `Watchdog::new`'s floor, because what
        // is under test is which core is reported and how long it took, and
        // both of those are the record's fields rather than its wording.
        let watchdog = Arc::new(nvs_host::Watchdog::with(MARGIN, SWEEP, move |stall| {
            let _ = reported.send(*stall);
        }));

        let socket = std::net::TcpListener::bind("127.0.0.1:0").expect("the OS refused a port");
        let addr = socket
            .local_addr()
            .expect("a bound listener had no address");
        let (wedged, is_wedged) = crossbeam_channel::unbounded();
        let (release, released) = crossbeam_channel::unbounded();

        let serving_worker = nvs_host::Worker::spawn(
            serving_cpu,
            one_watched_core(Arc::clone(&watchdog), serving_cpu, socket, 2),
        )
        .expect("the OS refused a worker thread");
        let wedged_worker = nvs_host::Worker::spawn(
            wedged_cpu,
            one_wedged_core(Arc::clone(&watchdog), wedged_cpu, wedged, released),
        )
        .expect("the OS refused a worker thread");

        is_wedged
            .recv_timeout(CLIENT_PATIENCE)
            .expect("the second core never reached the deadline it was to stop turning on");
        let answer = ask(addr, "/while-wedged");
        assert!(
            answer.starts_with("HTTP/1.1 200 OK\r\n"),
            "a core that was not the wedged one stopped answering, so a stall costs the fleet \
             rather than a core: {answer}"
        );
        assert_eq!(
            watchdog.watching(),
            2,
            "the fleet is not watched one entry per running core"
        );

        let stall = stalls
            .recv_timeout(CLIENT_PATIENCE)
            .expect("a core that had stopped turning was never reported");
        assert_eq!(
            stall.cpu.raw(),
            wedged_cpu.raw(),
            "the report named a core that was answering its deadlines"
        );
        assert!(
            stall.overdue_by >= MARGIN,
            "a core was reported before it was overdue by the margin: {:?}",
            stall.overdue_by
        );
        assert!(
            matches!(
                stalls.recv_timeout(MARGIN * 3),
                Err(crossbeam_channel::RecvTimeoutError::Timeout)
            ),
            "a second report arrived: either the turning core was reported as wedged, or one \
             episode was reported once per sweep"
        );

        let after = ask(addr, "/after-the-report");
        assert!(
            after.starts_with("HTTP/1.1 200 OK\r\n"),
            "firing did more than report: the neighbouring core stopped serving too: {after}"
        );

        // The wedge is held until here on purpose: every assertion above is
        // made while the core really is stuck, and dropping the sender is what
        // lets its turn end.
        drop(release);
        wedged_worker.join().expect("the wedged core panicked");
        serving_worker.join().expect("the serving core panicked");
    }

    /// The condition, spelled the way the OS spells it on this platform.
    fn exhausted() -> io::Error {
        io::Error::from_raw_os_error(EXHAUSTED[0])
    }

    /// `rule:http-server/the-accept-loop-backs-off` asks for a backoff on descriptor exhaustion and on nothing
    /// else, so the bound is asserted on both sides: the error the loop must
    /// wait out, and a neighbouring `accept` failure it must still end on. A
    /// backoff that widened to every error would look right against the first
    /// half alone, and would turn a listener whose socket died into a process
    /// that sleeps forever instead of reporting.
    #[test]
    fn descriptor_exhaustion_is_waited_out_and_no_other_failure_is() {
        let now = Instant::now();
        let mut backoff = AcceptBackoff::default();

        let (wait, note) = backoff
            .after(&exhausted(), now)
            .expect("descriptor exhaustion was not recognised");
        assert_eq!(wait, FIRST_WAIT, "the first wait is the short one");
        assert!(note.is_some(), "the first exhaustion went unreported");

        for other in [
            io::Error::from(io::ErrorKind::ConnectionAborted),
            io::Error::from(io::ErrorKind::PermissionDenied),
            io::Error::other("the socket is gone"),
        ] {
            assert!(
                backoff.after(&other, now).is_none(),
                "the loop would have slept on an error it must end on: {other}"
            );
        }
    }

    /// A shortage of memory and a failure of the new connection's network are
    /// waited out too. Each has the number this platform gives it, and the
    /// note does not blame descriptors for it.
    #[test]
    fn a_failure_that_clears_on_its_own_does_not_end_the_loop() {
        let numbers: &[i32] = if cfg!(windows) {
            &[10050, 10055]
        } else if cfg!(target_os = "linux") {
            &[12, 64, 71, 92, 100, 101, 105, 112, 113]
        } else {
            &[12, 55]
        };
        for number in numbers {
            let mut backoff = AcceptBackoff::default();
            let err = io::Error::from_raw_os_error(*number);
            let (wait, note) = backoff
                .after(&err, Instant::now())
                .unwrap_or_else(|| panic!("the loop would have ended on: {err}"));
            assert_eq!(wait, FIRST_WAIT);
            let note = note.expect("the first failure went unreported");
            assert!(!note.contains("file descriptors"), "{note}");
        }
    }

    /// The wait doubles to a ceiling and no further, and an accept puts it
    /// back. Asserted by walking the whole episode rather than by reading one
    /// step off, because a backoff that doubled without a bound and one that
    /// never left its first wait both answer plausibly at any single step.
    #[test]
    fn the_wait_doubles_to_a_ceiling_and_an_accept_puts_it_back() {
        let now = Instant::now();
        let mut backoff = AcceptBackoff::default();
        let mut waits = Vec::new();
        for _ in 0..12 {
            let (wait, _) = backoff.after(&exhausted(), now).expect("still exhausted");
            waits.push(wait);
        }

        assert_eq!(waits[0], FIRST_WAIT, "the episode opened at the wrong wait");
        assert!(
            waits.windows(2).all(|pair| pair[1] >= pair[0]),
            "a wait went backwards inside one episode: {waits:?}"
        );
        assert!(
            waits.iter().all(|wait| *wait <= LONGEST_WAIT),
            "the backoff went past its ceiling: {waits:?}"
        );
        assert_eq!(
            waits.last(),
            Some(&LONGEST_WAIT),
            "twelve doublings did not reach the ceiling: {waits:?}"
        );

        backoff.accepted();
        let (wait, _) = backoff.after(&exhausted(), now).expect("still exhausted");
        assert_eq!(
            wait, FIRST_WAIT,
            "an accepted connection did not end the episode"
        );
    }

    /// `rule:http-server/the-accept-loop-backs-off`'s second half: once per window,
    /// not once per attempt — the reason the rule gives for the wait is the disk
    /// it would otherwise fill.
    /// Asserted by **counting** the notes over a long episode, because a
    /// backoff that reports every time still produces a correct-looking line at
    /// each individual attempt.
    #[test]
    fn the_note_is_once_per_window_and_not_once_per_attempt() {
        let opened = Instant::now();
        let mut backoff = AcceptBackoff::default();
        let inside = (0..200)
            .filter_map(|attempt| {
                let now = opened + REPORT_WINDOW / 400 * attempt;
                backoff.after(&exhausted(), now).expect("still exhausted").1
            })
            .count();
        assert_eq!(inside, 1, "the window reported {inside} times");

        let (_, next) = backoff
            .after(&exhausted(), opened + REPORT_WINDOW)
            .expect("still exhausted");
        let note = next.expect("the next window went unreported");
        assert!(
            note.contains("file descriptors"),
            "the note does not say what the condition is: {note}"
        );

        // A recovery closes the window with it: the next episode is a new fact
        // and reports at once, rather than being swallowed by a window the
        // previous one opened.
        backoff.accepted();
        let (_, reopened) = backoff
            .after(&exhausted(), opened + REPORT_WINDOW)
            .expect("still exhausted");
        assert!(
            reopened.is_some(),
            "an episode after a recovery was swallowed by the previous window"
        );
    }

    /// A backoff is **one core's** episode: the state lives in
    /// [`serve_on_this_core`]'s own frame, so a fleet holds one per worker and a
    /// shortage on one core is not something another core has to live inside
    /// (`rule:http-server/the-accept-fan-out-is-one-worker-per-core`, which
    /// gives a core its accept loop and the backoff that loop applies).
    ///
    /// Three assertions, because a single fleet-wide value would look right at
    /// any one of them alone: a neighbour's first exhaustion is still its
    /// *first* wait however deep another core's episode has gone, its own line
    /// is not swallowed by a window another core opened, and a neighbour
    /// recovering does not end the episode of the core that is still short. The
    /// wait itself costs the neighbour nothing on top of that, because a core
    /// parks on [`nvs_host::sleep`] on its own task rather than blocking its
    /// thread — the accept loop's own line, and the reason a shortage is not
    /// paid for by the connections already accepted.
    #[test]
    fn the_accept_backoff_runs_per_core_and_one_cores_backoff_does_not_stall_another() {
        let opened = Instant::now();
        // Every step inside one report window, so what silences a line is only
        // ever the window and never the clock.
        let step = |attempt| opened + REPORT_WINDOW / 400 * attempt;
        let mut short = AcceptBackoff::default();
        let mut neighbour = AcceptBackoff::default();

        // One core walks a whole episode down to its ceiling.
        let mut episode = Vec::new();
        for attempt in 0..12 {
            let (wait, note) = short
                .after(&exhausted(), step(attempt))
                .expect("still exhausted");
            episode.push((wait, note.is_some()));
        }
        assert_eq!(
            episode.last().map(|(wait, _)| *wait),
            Some(LONGEST_WAIT),
            "the episode never reached the ceiling this case is about: {episode:?}"
        );
        assert_eq!(
            episode.iter().filter(|(_, reported)| *reported).count(),
            1,
            "one core's episode reported more than once inside one window: {episode:?}"
        );

        let (wait, note) = neighbour
            .after(&exhausted(), step(12))
            .expect("still exhausted");
        assert_eq!(
            wait, FIRST_WAIT,
            "a core inherited a wait from an episode that was not its own, so one core's shortage \
             would delay every other core's next accept"
        );
        assert!(
            note.is_some(),
            "a core's first exhaustion was swallowed by a window another core had opened, so a \
             shortage could reach the whole fleet and be reported by one of them"
        );

        // And the same fact from the other side: a core accepting again says
        // nothing about a core that is still out of descriptors.
        neighbour.accepted();
        let (wait, _) = short
            .after(&exhausted(), step(13))
            .expect("still exhausted");
        assert_eq!(
            wait, LONGEST_WAIT,
            "one core's accepted connection ended another core's episode, so a shortage would be \
             retried at full speed on the core still inside it"
        );
    }

    /// A connection its core has no stack for is closed with no response, and
    /// the accept loop goes on and warns about it. Two of them in one minute
    /// give one line, because the second one is only counted.
    // covers: tools:server/nvs-serve
    #[cfg(debug_assertions)]
    #[test]
    fn a_connection_refused_for_its_stack_is_closed_and_warned_about() {
        const CLIENTS: usize = 2;
        let mut listener = NvsListener::bind("127.0.0.1:0".parse().expect("a literal address"))
            .expect("the OS refused a port");
        let addr = listener
            .local_addr()
            .expect("a bound listener had no address");
        let client = std::thread::spawn(move || {
            for _ in 0..CLIENTS {
                let mut socket =
                    TcpStream::connect(addr).expect("the loopback refused a connection");
                socket
                    .set_read_timeout(Some(CLIENT_PATIENCE))
                    .expect("a read deadline");
                let mut byte = [0_u8; 1];
                let read = std::io::Read::read(&mut socket, &mut byte);
                let open = match &read {
                    Ok(read) => *read > 0,
                    Err(error) => matches!(
                        error.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                    ),
                };
                assert!(!open, "a refused connection was not closed: {read:?}");
            }
        });

        let reported = Rc::new(RefCell::new(Vec::new()));
        let lines = Rc::clone(&reported);
        let mut sched = nvs_host::Scheduler::new();
        let _installed =
            nvs_host::reactor::install(nvs_host::Reactor::new().expect("the OS refused a poll"));
        sched.spawn(Ctx::new(OutputSink::Sink), TaskRoot::Request, move |_ctx| {
            let mut accepted = 0;
            serve_on_this_core(
                &mut listener,
                &echo_the_path(),
                Waits::default(),
                &wide_open(),
                &Draining::detached(),
                |note| lines.borrow_mut().push(note.to_owned()),
                || {
                    accepted += 1;
                    if accepted < CLIENTS {
                        ControlFlow::Continue(())
                    } else {
                        ControlFlow::Break(())
                    }
                },
            )
            .expect("the accept loop failed");
        });
        // The accept loop has its stack, and every connection needs a new one.
        sched.refuse_fresh_stacks();
        run_the_core(&mut sched);
        client.join().expect("the client panicked");

        let lines = reported.borrow();
        assert_eq!(lines.len(), 1, "one line a minute: {lines:?}");
        assert!(lines[0].contains(" 1 time since"), "{lines:?}");
    }

    /// The start of a TLS ClientHello record, as a proxy that connects with
    /// `https://` sends it. `hyper` fails on its first byte, so the rest of the
    /// handshake is not needed.
    const CLIENT_HELLO: &[u8] = &[
        0x16, 0x03, 0x01, 0x00, 0x2f, 0x01, 0x00, 0x00, 0x2b, 0x03, 0x03,
    ];

    /// Sends [`CLIENT_HELLO`] on `clients` connections, one after another, to a
    /// plain listener. Returns each connection's answer, every line the accept
    /// loop reported, and the listener's address.
    fn tls_on_the_wrong_port_served(clients: usize) -> (Vec<String>, Vec<String>, String) {
        let mut listener = NvsListener::bind("127.0.0.1:0".parse().expect("a literal address"))
            .expect("the OS refused a port");
        let addr = listener
            .local_addr()
            .expect("a bound listener had no address");
        let client = std::thread::spawn(move || {
            (0..clients)
                .map(|_| {
                    let mut socket =
                        TcpStream::connect(addr).expect("the loopback refused a connection");
                    socket
                        .set_read_timeout(Some(CLIENT_PATIENCE))
                        .expect("a read deadline");
                    socket.write_all(CLIENT_HELLO).expect("the write failed");
                    // A reset after the answer leaves the answer's bytes read,
                    // and the assertion reads those.
                    let mut answer = Vec::new();
                    drop(socket.read_to_end(&mut answer));
                    String::from_utf8_lossy(&answer).into_owned()
                })
                .collect::<Vec<_>>()
        });

        let reported = Rc::new(RefCell::new(Vec::new()));
        let lines = Rc::clone(&reported);
        let mut sched = nvs_host::Scheduler::new();
        let _installed =
            nvs_host::reactor::install(nvs_host::Reactor::new().expect("the OS refused a poll"));
        sched.spawn(Ctx::new(OutputSink::Sink), TaskRoot::Request, move |_ctx| {
            let mut accepted = 0;
            serve_on_this_core(
                &mut listener,
                &echo_the_path(),
                Waits::default(),
                &wide_open(),
                &Draining::detached(),
                |note| lines.borrow_mut().push(note.to_owned()),
                || {
                    accepted += 1;
                    if accepted < clients {
                        ControlFlow::Continue(())
                    } else {
                        ControlFlow::Break(())
                    }
                },
            )
            .expect("the accept loop failed");
        });
        run_the_core(&mut sched);

        let answers = client.join().expect("the client thread panicked");
        let lines = reported.borrow().clone();
        (answers, lines, addr.to_string())
    }

    /// A TLS handshake sent to the plain listener gets the same bare `400` as
    /// any head `hyper` cannot read, and the accept loop logs one warning that
    /// names the listener and the proxy's fix.
    #[test]
    fn tls_on_the_wrong_port_gets_the_400_and_one_warning() {
        let (answers, lines, addr) = tls_on_the_wrong_port_served(1);
        assert!(
            answers[0].starts_with("HTTP/1.1 400 "),
            "a TLS handshake on the plain listener was not answered 400: {:?}",
            answers[0]
        );
        assert_eq!(
            lines.len(),
            1,
            "one handshake did not log one line: {lines:?}"
        );
        assert!(
            lines[0].contains("TLS handshake") && lines[0].contains(&addr),
            "the warning did not name the handshake and the listener: {}",
            lines[0]
        );
        assert!(
            lines[0].contains("http://"),
            "the warning did not name the proxy's fix: {}",
            lines[0]
        );
    }

    /// A second handshake inside the minute is answered the same and adds no
    /// line.
    #[test]
    fn tls_on_the_wrong_port_twice_in_a_minute_logs_one_line() {
        let (answers, lines, _) = tls_on_the_wrong_port_served(2);
        for answer in &answers {
            assert!(
                answer.starts_with("HTTP/1.1 400 "),
                "a TLS handshake on the plain listener was not answered 400: {answer:?}"
            );
        }
        assert_eq!(
            lines.len(),
            1,
            "two handshakes inside one minute logged more than one line: {lines:?}"
        );
    }

    /// The limit, with the clock passed in: one line a minute, and the first
    /// line after the window gives the count the window held back.
    #[test]
    fn tls_on_the_wrong_port_limit_is_one_line_a_minute_and_counts_the_rest() {
        let opened = Instant::now();
        let counted = OncePerWindow::new(opened);
        assert_eq!(
            counted.due(opened),
            None,
            "a line was due with nothing counted"
        );

        counted.seen();
        assert_eq!(
            counted.due(opened),
            Some(0),
            "the first handshake wrote no line"
        );
        assert_eq!(counted.due(opened), None, "one handshake wrote two lines");

        counted.seen();
        let inside = opened + REPORT_WINDOW / 2;
        assert_eq!(
            counted.due(inside),
            None,
            "a handshake inside the window wrote a line"
        );

        counted.seen();
        let after = opened + REPORT_WINDOW + Duration::from_secs(1);
        assert_eq!(
            counted.due(after),
            Some(1),
            "the first line after the window did not count the handshake held back"
        );
        assert_eq!(
            counted.due(after),
            None,
            "the count was not reset by its line"
        );
    }

    /// Only a TLS handshake record starts with `0x16 0x03`, and the warning
    /// gives the count of lines not written.
    #[test]
    fn tls_on_the_wrong_port_is_read_off_the_first_two_bytes() {
        assert!(starts_a_tls_handshake(CLIENT_HELLO));
        assert!(!starts_a_tls_handshake(b"GET / HTTP/1.1\r\n"));
        assert!(!starts_a_tls_handshake(&[0x16]));
        assert!(!starts_a_tls_handshake(&[0x16, 0x01]));

        let alone = tls_on_plain_port_line(Some("127.0.0.1:8080"), 0);
        assert!(alone.contains("127.0.0.1:8080") && !alone.contains("not logged"));
        let one = tls_on_plain_port_line(None, 1);
        assert!(one.contains(" 1 more connection like this was not logged"));
        let many = tls_on_plain_port_line(None, 7);
        assert!(many.contains(" 7 more connections like this were not logged"));
    }

    /// A bound listener and a client that asks for `path` once and reads until
    /// the server closes, which `Connection: close` is what makes it do.
    fn one_get(path: &str) -> (NvsListener, std::thread::JoinHandle<String>) {
        let listener = NvsListener::bind("127.0.0.1:0".parse().expect("a literal address"))
            .expect("the OS refused a port");
        let addr = listener
            .local_addr()
            .expect("a bound listener had no address");
        let asked = format!("GET {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n");

        let client = std::thread::spawn(move || {
            let mut socket = TcpStream::connect(addr).expect("the loopback refused a connection");
            socket
                .write_all(asked.as_bytes())
                .expect("the write failed");
            let mut answer = String::new();
            socket
                .read_to_string(&mut answer)
                .expect("the response could not be read");
            answer
        });
        (listener, client)
    }

    /// Answers one request with `body` and gives back what the client read.
    ///
    /// The body is built by the caller on **this** thread, because neither half
    /// of a stream's cell is `Send` and the accept loop runs on this thread
    /// too — the client is the only thread here, and it holds a socket.
    fn answered_with(path: &str, body: Answer) -> String {
        let (listener, client) = one_get(path);
        let held = RefCell::new(Some(body));
        let handler = Rc::new(
            move |_request: Request<Incoming>, _origin: Origin, _: &Record| {
                Reply::Done(Response::new(
                    held.borrow_mut()
                        .take()
                        .expect("the case sends one request"),
                ))
            },
        );
        served_by(listener, &handler, client)
    }

    /// The whole arm, unchanged by the streaming one existing: an exact
    /// [`Body::size_hint`] is what makes `hyper` frame a response with a
    /// `Content-Length`.
    #[test]
    fn a_whole_body_reports_an_exact_size_and_is_sent_with_content_length() {
        let body = Answer::new(Bytes::from_static(b"twelve bytes"));
        assert_eq!(
            body.size_hint().exact(),
            Some(12),
            "a body this server holds whole did not report the length it knows"
        );

        let answer = answered_with("/whole", body).to_ascii_lowercase();
        assert!(
            answer.contains("content-length: 12"),
            "an answer whose length was known was not sent with one: {answer}"
        );
        assert!(
            !answer.contains("transfer-encoding"),
            "a body of known length was chunked: {answer}"
        );
        assert!(
            answer.ends_with("twelve bytes"),
            "the response did not carry the body: {answer}"
        );
    }

    /// `rule:observability/a-trace-id-exists-for-every-request`: an answer the
    /// door wrote with no carrier still goes out with a `traceresponse`, an
    /// unsampled root's, so no response leaves without the header.
    #[test]
    fn a_door_written_answer_carries_a_traceresponse() {
        let answer = answered_with("/door", Answer::empty()).to_ascii_lowercase();
        let value = answer
            .lines()
            .find_map(|line| line.strip_prefix("traceresponse: "))
            .unwrap_or_else(|| panic!("the answer has no traceresponse: {answer}"));
        let parts: Vec<&str> = value.trim_end().split('-').collect();
        assert_eq!(
            parts.iter().map(|part| part.len()).collect::<Vec<_>>(),
            [2, 32, 16, 2],
            "the value is not in the traceparent shape: {value}"
        );
        assert_eq!(parts[3], "00", "a door's own root is not sampled: {value}");
    }

    /// What the client read of one `GET` to a handler that answers itself
    /// with a `traceresponse` of its own, under the tree `written`.
    fn traceresponse_under(written: &str) -> String {
        let (listener, client) = one_get("/door");
        let handler = Rc::new(
            move |_request: Request<Incoming>, _origin: Origin, _: &Record| {
                let mut response = Response::new(Answer::empty());
                response.headers_mut().insert(
                    hyper::header::HeaderName::from_static("traceresponse"),
                    hyper::header::HeaderValue::from_static(
                        "00-0123456789abcdef0123456789abcdef-0123456789abcdef-01",
                    ),
                );
                Reply::Done(response)
            },
        );
        served_under(listener, &handler, client, booted_on(written)).to_ascii_lowercase()
    }

    /// `rule:observability/the-traceresponse-header-can-be-turned-off`, over
    /// the wire: with the key `true` the door's id replaces the one the answer
    /// set, and with it `false` the answer leaves with no `traceresponse` at
    /// all. Both are answers the door wrote with no carrier.
    #[test]
    fn traceresponse_follows_the_response_header_key_on_a_door_written_answer() {
        let on = traceresponse_under("[trace]\nresponse_header = true\n");
        let values: Vec<&str> = on
            .lines()
            .filter_map(|line| line.strip_prefix("traceresponse: "))
            .collect();
        assert_eq!(values.len(), 1, "the answer names one id: {on}");
        assert!(
            !values[0].contains("0123456789abcdef0123456789abcdef"),
            "the answer's own value went out as the request's id: {on}"
        );

        let off = traceresponse_under("[trace]\nresponse_header = false\n");
        assert!(
            !off.contains("traceresponse"),
            "the header is off and the answer still carries one: {off}"
        );
        assert!(
            off.starts_with("http/1.1 200"),
            "the header is off and the answer changed: {off}"
        );
    }

    /// `rule:testing/the-debug-stream-reaches-the-service-through-the-disk`:
    /// an answer the door wrote alone, under `[debug] store = true`, leaves one
    /// `request` line naming its method, path, status and the trace id its
    /// `traceresponse` names. In `production` it records no input and no
    /// response.
    #[test]
    fn a_door_written_answer_writes_a_spool_request_line() {
        let dir = nvs_repo::scratch("serve-spool-door");
        nvs_runtime::spool::install(nvs_runtime::spool::Writer::new(
            dir.to_path_buf(),
            "1-2-0".to_owned(),
            u64::MAX,
        ));
        let (listener, client) = one_get("/door");
        let handler = Rc::new(|_request: Request<Incoming>, _origin: Origin, _: &Record| {
            Reply::Done(Response::new(Answer::empty()))
        });
        let answer = served_under(
            listener,
            &handler,
            client,
            booted_on("[debug]\nstore = true\n"),
        )
        .to_ascii_lowercase();
        nvs_runtime::spool::seal_now();

        let trace = answer
            .lines()
            .find_map(|line| line.strip_prefix("traceresponse: "))
            .and_then(|value| value.split('-').nth(1))
            .unwrap_or_else(|| panic!("the answer has no traceresponse: {answer}"))
            .to_owned();
        let mut lines = Vec::new();
        for entry in std::fs::read_dir(&dir).expect("the spool directory") {
            let text = std::fs::read_to_string(entry.expect("an entry").path()).expect("a file");
            lines.extend(
                text.lines()
                    .map(|line| nvs_runtime::spool::Line::parse(line).expect("a line")),
            );
        }
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert_eq!(lines[0].trace.as_deref(), Some(trace.as_str()));
        let nvs_runtime::spool::Record::Request(request) = &lines[0].record else {
            panic!("not a request line: {lines:?}");
        };
        assert_eq!(
            (
                request.method.as_str(),
                request.path.as_str(),
                request.status
            ),
            ("GET", "/door", 200)
        );
        assert!(request.route.is_none() && request.exception.is_none());
        assert!(request.input.is_none() && request.response.is_none());
    }

    /// Serves `asked`, written whole with its blank line, to `handler` under
    /// the tree `written`, with a spool writer of this thread's own on a fresh
    /// scratch directory. Gives back what the client read, the one `request`
    /// line, and the raw bytes of every spool file, for a case that searches
    /// them for a value no line may carry.
    fn spooled_for<H>(
        name: &str,
        written: &str,
        asked: &'static [u8],
        handler: &Rc<H>,
    ) -> (String, nvs_runtime::spool::Request, Vec<u8>)
    where
        H: Fn(Request<Incoming>, Origin, &Record) -> Reply + 'static,
    {
        let dir = nvs_repo::scratch(name);
        nvs_runtime::spool::install(nvs_runtime::spool::Writer::new(
            dir.to_path_buf(),
            "1-2-0".to_owned(),
            u64::MAX,
        ));
        let listener = NvsListener::bind("127.0.0.1:0".parse().expect("a literal address"))
            .expect("the OS refused a port");
        let addr = listener
            .local_addr()
            .expect("a bound listener had no address");
        let client = std::thread::spawn(move || written_whole_then_read(addr, asked.to_vec()));
        let answer = served_under(listener, handler, client, booted_on(written));
        nvs_runtime::spool::seal_now();

        let mut raw = Vec::new();
        let mut requests = Vec::new();
        for entry in std::fs::read_dir(&dir).expect("the spool directory") {
            let bytes = std::fs::read(entry.expect("an entry").path()).expect("a file");
            let text = std::str::from_utf8(&bytes).expect("a spool file is UTF-8");
            for line in text.lines() {
                let line = nvs_runtime::spool::Line::parse(line).expect("a line");
                if let nvs_runtime::spool::Record::Request(request) = line.record {
                    requests.push(*request);
                }
            }
            raw.extend_from_slice(&bytes);
        }
        assert_eq!(
            requests.len(),
            1,
            "one answer, one request line: {requests:?}"
        );
        let request = requests.pop().expect("the one line");
        (answer, request, raw)
    }

    /// The value the recorded `headers` give `name`, compared without case.
    fn recorded_header<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
        headers
            .iter()
            .find(|(recorded, _)| recorded.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }

    /// [`carrying`] with the door's trace decided on the carrier, as the
    /// binary's handler decides it: a run records its request body only for a
    /// carrier that has a trace.
    fn carrying_traced(request: Request<Incoming>) -> (nvs_runtime::Inbound, Option<Supply>) {
        let (mut inbound, supply) = carrying(request);
        crate::trace::take(&mut inbound, None);
        (inbound, supply)
    }

    /// `rule:testing/a-recorded-request-keeps-its-input-with-credentials-replaced`:
    /// in `development`, each credential header of the request and the
    /// response's `Set-Cookie` is recorded as `[redacted]`, and so is a header
    /// named as a credential. `Referer` and `Location` lose the credentials of
    /// their query. Any other header is recorded as it was sent, and no byte of
    /// a secret value reaches a spool file.
    #[test]
    fn a_spool_request_line_replaces_every_credential_header_in_development() {
        let handler = Rc::new(|_request: Request<Incoming>, _origin: Origin, _: &Record| {
            let mut response = Response::new(Answer::new(Bytes::from_static(b"signed in")));
            response.headers_mut().insert(
                hyper::header::SET_COOKIE,
                hyper::header::HeaderValue::from_static("session=response-secret-5; HttpOnly"),
            );
            response.headers_mut().insert(
                hyper::header::LOCATION,
                hyper::header::HeaderValue::from_static("/next?token=location-secret-6&tab=1"),
            );
            Reply::Done(response)
        });
        let (answer, request, raw) = spooled_for(
            "serve-spool-credentials",
            "[mode]\ndefault = \"development\"\n\n[debug]\nstore = true\n",
            b"GET /account?tab=keys HTTP/1.1\r\nHost: localhost\r\n\
              Authorization: Bearer auth-secret-1\r\nCookie: session=cookie-secret-2\r\n\
              Proxy-Authorization: Basic proxy-secret-3\r\n\
              Set-Cookie: echoed=setcookie-secret-4\r\nX-Plain: plain-value\r\n\
              X-Api-Key: apikey-secret-7\r\n\
              Referer: http://localhost/reset?token=referer-secret-8&step=2\r\n\
              Connection: close\r\n\r\n",
            &handler,
        );
        assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
        let input = request.input.expect("development records the input");
        assert_eq!(input.query, "tab=keys");
        for name in nvs_runtime::spool::CREDENTIALS {
            assert_eq!(
                recorded_header(&input.headers, name),
                Some(nvs_runtime::spool::REDACTED),
                "the request's `{name}` was not replaced: {:?}",
                input.headers
            );
        }
        assert_eq!(
            recorded_header(&input.headers, "x-plain"),
            Some("plain-value"),
            "a header that is not a credential was not recorded as sent"
        );
        assert_eq!(
            recorded_header(&input.headers, "x-api-key"),
            Some(nvs_runtime::spool::REDACTED)
        );
        assert_eq!(
            recorded_header(&input.headers, "referer"),
            Some("http://localhost/reset?token=[redacted]&step=2")
        );
        let response = request.response.expect("development records the response");
        assert_eq!(
            recorded_header(&response.headers, "location"),
            Some("/next?token=[redacted]&tab=1")
        );
        assert_eq!(
            recorded_header(&response.headers, "set-cookie"),
            Some(nvs_runtime::spool::REDACTED),
            "the response's cookie was not replaced: {:?}",
            response.headers
        );
        assert_eq!(response.body.bytes().as_deref(), Some(&b"signed in"[..]));
        for secret in [
            "auth-secret-1",
            "cookie-secret-2",
            "proxy-secret-3",
            "setcookie-secret-4",
            "response-secret-5",
            "location-secret-6",
            "apikey-secret-7",
            "referer-secret-8",
        ] {
            assert!(
                !raw.windows(secret.len())
                    .any(|window| window == secret.as_bytes()),
                "`{secret}` reached a spool file"
            );
        }
    }

    /// `rule:testing/a-recorded-request-keeps-its-input-with-credentials-replaced`:
    /// a request body the program never read is recorded as not read, with no
    /// bytes, and with the length its `Content-Length` declared.
    #[test]
    fn a_spool_request_line_records_a_body_the_program_never_read_as_not_read() {
        let handler = Rc::new(|request: Request<Incoming>, _origin: Origin, _: &Record| {
            let (inbound, supply) = carrying_traced(request);
            let program: Program = Box::new(|child: &mut Ctx, _args| {
                child.write_output(b"ok").expect("a buffer");
                Value::null()
            });
            Reply::Run(
                Isolate::new(program, Value::null(), Output::Capture).answering(inbound),
                supply,
                None,
            )
        });
        let (answer, request, raw) = spooled_for(
            "serve-spool-unread",
            "[mode]\ndefault = \"development\"\n\n[debug]\nstore = true\n",
            b"POST /upload HTTP/1.1\r\nHost: localhost\r\nContent-Length: 8\r\n\
              Connection: close\r\n\r\nunread-8",
            &handler,
        );
        assert!(answer.ends_with("ok"), "{answer}");
        let input = request.input.expect("development records the input");
        assert!(!input.body.read, "a body nobody read was recorded as read");
        assert_eq!(input.body.declared, Some(8));
        assert_eq!(input.body.bytes(), None, "an unread body has bytes");
        assert!(
            !raw.windows(8).any(|window| window == b"unread-8"),
            "the bytes of a body nobody read reached a spool file"
        );
    }

    /// `rule:testing/a-recorded-request-keeps-its-input-with-credentials-replaced`:
    /// a request body the program reads past `[limits] request_body` is
    /// recorded up to that size and says it was cut, while the program still
    /// reads all of it.
    #[test]
    fn a_spool_request_line_cuts_a_request_body_read_past_request_body() {
        let handler = Rc::new(|request: Request<Incoming>, _origin: Origin, _: &Record| {
            let (inbound, supply) = carrying_traced(request);
            let program: Program = Box::new(|child: &mut Ctx, _args| {
                let mut said = b"read=".to_vec();
                if let Some(body) = child
                    .inbound_mut()
                    .expect("the isolate ran with no request in front of it")
                    .body()
                {
                    while let Ok(Some(chunk)) = body.next_chunk() {
                        said.extend_from_slice(chunk);
                    }
                }
                child.write_output(&said).expect("a buffer");
                Value::null()
            });
            Reply::Run(
                Isolate::new(program, Value::null(), Output::Capture).answering(inbound),
                supply,
                None,
            )
        });
        let (answer, request, raw) = spooled_for(
            "serve-spool-request-cut",
            "[mode]\ndefault = \"development\"\n\n[debug]\nstore = true\n\n\
             [limits]\nrequest_body = 4\n",
            b"POST /upload HTTP/1.1\r\nHost: localhost\r\nContent-Length: 8\r\n\
              Connection: close\r\n\r\nabcdefgh",
            &handler,
        );
        assert!(
            answer.ends_with("read=abcdefgh"),
            "the program did not read the whole body: {answer}"
        );
        let input = request.input.expect("development records the input");
        assert!(
            input.body.read,
            "a body the program read was recorded as not read"
        );
        assert!(
            input.body.cut,
            "a body past the cap does not say it was cut"
        );
        assert_eq!(input.body.declared, Some(8));
        assert_eq!(input.body.bytes().as_deref(), Some(&b"abcd"[..]));
        assert!(
            !raw.windows(4).any(|window| window == b"efgh"),
            "bytes past the cap reached a spool file"
        );
    }

    /// `rule:testing/a-recorded-request-keeps-its-input-with-credentials-replaced`:
    /// a whole response body longer than `[limits] request_body` is recorded
    /// up to that size and says it was cut, while the client gets all of it.
    #[test]
    fn a_spool_request_line_cuts_a_response_body_past_request_body() {
        let handler = Rc::new(|_request: Request<Incoming>, _origin: Origin, _: &Record| {
            Reply::Done(Response::new(Answer::new(Bytes::from_static(
                b"twelve bytes",
            ))))
        });
        let (answer, request, _raw) = spooled_for(
            "serve-spool-response-cut",
            "[mode]\ndefault = \"development\"\n\n[debug]\nstore = true\n\n\
             [limits]\nrequest_body = 4\n",
            b"GET /report HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
            &handler,
        );
        assert!(answer.ends_with("twelve bytes"), "{answer}");
        let response = request.response.expect("development records the response");
        assert!(response.body.read, "a whole body was recorded as not read");
        assert!(
            response.body.cut,
            "a body past the cap does not say it was cut"
        );
        assert_eq!(response.body.bytes().as_deref(), Some(&b"twel"[..]));
        assert_eq!(response.body.chunks, None);
    }

    /// `rule:testing/a-recorded-request-keeps-its-input-with-credentials-replaced`:
    /// a streamed response body past `spool::BODY_INLINE` reaches the spool as
    /// `body` lines, recorded as `hyper` takes each chunk, whose offsets join
    /// to the bytes the client read.
    #[test]
    fn a_spool_request_line_records_a_streamed_body_as_body_lines() {
        const SENT: usize = (3 << 20) / 2;
        const ALPHABET: &[u8] = b"abcdefghijklmnopqrstuvwxyz";
        let handler = Rc::new(|request: Request<Incoming>, _origin: Origin, _: &Record| {
            let (inbound, supply) = carrying_traced(request);
            let program: Program = Box::new(|child: &mut Ctx, _args| {
                let cell = child
                    .inbound()
                    .and_then(nvs_runtime::Inbound::response_stream_slot)
                    .cloned()
                    .expect("a served request was offered no response-stream cell");
                let emit = cell
                    .open("text/plain", None, Vec::new(), None)
                    .expect("the first stream on a request opens");
                child.set_body_stream(emit);
                let body: Vec<u8> = ALPHABET.iter().copied().cycle().take(SENT).collect();
                child
                    .body_stream()
                    .expect("the writing half was just set")
                    .send_all(body)
                    .expect("the connection takes every chunk");
                Value::null()
            });
            Reply::Run(
                Isolate::new(program, Value::null(), Output::Capture).answering(inbound),
                supply,
                None,
            )
        });
        let (answer, request, raw) = spooled_for(
            "serve-spool-streamed",
            "[mode]\ndefault = \"development\"\n\n[debug]\nstore = true\n\n\
             [limits]\nrequest_body = \"4M\"\n",
            b"GET /export HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
            &handler,
        );
        let sent: String = ALPHABET
            .iter()
            .copied()
            .map(char::from)
            .cycle()
            .take(SENT)
            .collect();
        assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
        let response = request.response.expect("development records the response");
        assert!(
            response.body.read,
            "a streamed body was recorded as not read"
        );
        assert!(!response.body.cut, "a body under the cap says it was cut");
        let mut parts: Vec<nvs_runtime::spool::BodyPart> = std::str::from_utf8(&raw)
            .expect("a spool file is UTF-8")
            .lines()
            .filter_map(|line| {
                match nvs_runtime::spool::Line::parse(line)
                    .expect("a line")
                    .record
                {
                    nvs_runtime::spool::Record::Body(part)
                        if part.of == nvs_runtime::spool::BodyOf::Response =>
                    {
                        Some(part)
                    }
                    _ => None,
                }
            })
            .collect();
        parts.sort_by_key(|part| part.offset);
        assert_eq!(response.body.chunks, Some(2), "{parts:?}");
        let mut joined = String::new();
        for part in &parts {
            assert_eq!(part.offset, joined.len() as u64, "the offsets leave a gap");
            joined.push_str(part.text.as_deref().expect("the bytes are text"));
        }
        assert_eq!(joined.len(), SENT);
        assert!(joined == sent, "the recorded bytes are not the bytes sent");
        assert!(
            answer.contains(&sent[SENT - 64..]),
            "the client did not read the whole body"
        );
    }

    /// `rule:testing/a-recorded-request-keeps-its-input-with-credentials-replaced`:
    /// in `production` the `request` line records the outcome alone, with no
    /// input and no response, so no header value and no body reaches the
    /// spool.
    #[test]
    fn a_production_spool_request_line_records_no_input_and_no_response() {
        let handler = Rc::new(|_request: Request<Incoming>, _origin: Origin, _: &Record| {
            let mut response = Response::new(Answer::new(Bytes::from_static(b"prod-body-value")));
            response.headers_mut().insert(
                hyper::header::SET_COOKIE,
                hyper::header::HeaderValue::from_static("session=prod-secret-2"),
            );
            Reply::Done(response)
        });
        let (answer, request, raw) = spooled_for(
            "serve-spool-production",
            "[debug]\nstore = true\n",
            b"GET /account HTTP/1.1\r\nHost: localhost\r\n\
              Authorization: Bearer prod-secret-1\r\nX-Plain: prod-plain-value\r\n\
              Connection: close\r\n\r\n",
            &handler,
        );
        assert!(answer.ends_with("prod-body-value"), "{answer}");
        assert_eq!(
            (
                request.method.as_str(),
                request.path.as_str(),
                request.status
            ),
            ("GET", "/account", 200)
        );
        assert!(request.input.is_none(), "production recorded the input");
        assert!(
            request.response.is_none(),
            "production recorded the response"
        );
        for value in [
            "prod-secret-1",
            "prod-plain-value",
            "prod-secret-2",
            "prod-body-value",
        ] {
            assert!(
                !raw.windows(value.len())
                    .any(|window| window == value.as_bytes()),
                "`{value}` reached a spool file in production"
            );
        }
    }

    /// `rule:testing/a-recorded-request-keeps-its-input-with-credentials-replaced`: a
    /// `production` request records its trace events and its dumps as `event` and `dump` lines
    /// under the request's trace id, while its `request` line has no input and no response.
    #[test]
    fn a_production_request_records_its_events_and_dumps_but_no_input() {
        let handler = Rc::new(|request: Request<Incoming>, _origin: Origin, _: &Record| {
            let (inbound, supply) = carrying_traced(request);
            let program: Program = Box::new(|child: &mut Ctx, _args| {
                child.record_query(
                    "query sql=select id from orders",
                    nvs_runtime::spool::Query {
                        driver: "sqlite".to_owned(),
                        sql: "select id from orders".to_owned(),
                        rows: Some(2),
                        site: None,
                    },
                    std::time::Duration::from_millis(1),
                );
                let mut dumped = nvs_render::Record::at(nvs_render::Level::Debug);
                dumped
                    .nodes
                    .push(nvs_render::Node::Scalar(nvs_render::Scalar::Int(7)));
                child.spool_dump(&dumped);
                child.write_output(b"prod-answer").expect("a buffer");
                Value::null()
            });
            Reply::Run(
                Isolate::new(program, Value::null(), Output::Capture).answering(inbound),
                supply,
                None,
            )
        });
        let (answer, request, raw) = spooled_for(
            "serve-spool-production-events",
            "[mode]\ndefault = \"production\"\n\n[debug]\nstore = true\n",
            b"POST /orders HTTP/1.1\r\nHost: localhost\r\nContent-Length: 13\r\n\
              X-Plain: prod-header-1\r\nConnection: close\r\n\r\nprod-body-2xx",
            &handler,
        );
        assert!(answer.ends_with("prod-answer"), "{answer}");
        assert!(request.input.is_none(), "production recorded the input");
        assert!(
            request.response.is_none(),
            "production recorded the response"
        );
        let lines: Vec<nvs_runtime::spool::Line> = std::str::from_utf8(&raw)
            .expect("a spool file is UTF-8")
            .lines()
            .map(|line| nvs_runtime::spool::Line::parse(line).expect("a line"))
            .collect();
        let trace = lines
            .iter()
            .find(|line| matches!(line.record, nvs_runtime::spool::Record::Request(_)))
            .and_then(|line| line.trace.clone())
            .expect("the request line has a trace");
        let queries: Vec<&nvs_runtime::spool::Line> = lines
            .iter()
            .filter(|line| {
                matches!(
                    &line.record,
                    nvs_runtime::spool::Record::Event(event)
                        if event.event == nvs_runtime::spool::EventKind::Query
                )
            })
            .collect();
        let [query] = queries.as_slice() else {
            panic!("one query, one `query` event line: {lines:?}");
        };
        let nvs_runtime::spool::Record::Event(event) = &query.record else {
            unreachable!("the filter kept event lines alone");
        };
        assert_eq!(
            event.query.as_ref().map(|query| query.sql.as_str()),
            Some("select id from orders")
        );
        let dumps: Vec<&nvs_runtime::spool::Line> = lines
            .iter()
            .filter(|line| matches!(line.record, nvs_runtime::spool::Record::Dump(_)))
            .collect();
        assert_eq!(dumps.len(), 1, "one dump, one dump line: {lines:?}");
        // Every line, so a line the connection's own context wrote, such as a
        // `spawn` for the request's isolate, is caught here.
        for line in &lines {
            assert_eq!(
                line.trace.as_deref(),
                Some(trace.as_str()),
                "a line is not under the request's trace: {line:?}"
            );
        }
        for value in ["prod-header-1", "prod-body-2xx", "prod-answer"] {
            assert!(
                !raw.windows(value.len())
                    .any(|window| window == value.as_bytes()),
                "`{value}` reached a spool file in production"
            );
        }
    }

    /// The bytes [`served_ranged`]'s program streams from, ten of them so a
    /// window is easy to read off the wire.
    const RANGED_BODY: &[u8] = b"0123456789";

    /// What [`served_ranged`]'s program does once its stream is open.
    #[derive(Clone, Copy)]
    enum Writes {
        /// The whole window, as `Core\Response\Stream::write` would send it.
        Window,
        /// The whole window and then one byte more.
        PastTheWindow,
        /// Half of the window, and then the program ends.
        HalfTheWindow,
    }

    /// Serves one request, written as `asked` with its blank line, to a
    /// program that opens a stream over [`RANGED_BODY`] the way
    /// `Core\Response::startStream` does: with `length` and `etag` the decision
    /// runs over the request's headers, and without a length the stream is
    /// chunked. Gives back what the client read before the connection closed,
    /// and the refusal a write past the window met, where the program made one.
    ///
    /// It counts each write with `Ctx::claim_stream_bytes` before sending it,
    /// which is what the member does, because this crate compiles nothing.
    fn served_ranged(
        asked: &'static str,
        length: Option<u64>,
        etag: Option<&'static str>,
        writes: Writes,
    ) -> (String, Option<Box<str>>) {
        let mut listener = NvsListener::bind("127.0.0.1:0".parse().expect("a literal address"))
            .expect("the OS refused a port");
        let addr = listener
            .local_addr()
            .expect("a bound listener had no address");
        let client = std::thread::spawn(move || {
            let mut socket = TcpStream::connect(addr).expect("the loopback refused a connection");
            socket
                .set_read_timeout(Some(CLIENT_PATIENCE))
                .expect("the socket refused a read timeout");
            socket
                .write_all(asked.as_bytes())
                .expect("the write failed");
            let mut seen = Vec::new();
            let mut buffer = [0_u8; 512];
            // An aborted connection may arrive as a reset rather than an end,
            // and both are a close.
            loop {
                match socket.read(&mut buffer) {
                    Ok(0) | Err(_) => break,
                    Ok(read) => seen.extend_from_slice(&buffer[..read]),
                }
            }
            String::from_utf8_lossy(&seen).into_owned()
        });

        let refused: Rc<RefCell<Option<Box<str>>>> = Rc::new(RefCell::new(None));
        let noted = Rc::clone(&refused);
        let handler = Rc::new(
            move |request: Request<Incoming>, _origin: Origin, _: &Record| {
                let mut inbound =
                    nvs_runtime::Inbound::new(request.method().as_str(), request.uri().path(), "");
                for (name, value) in request.headers() {
                    inbound.push_header(name.as_str(), value.as_bytes());
                }
                let noted = Rc::clone(&noted);
                let program: Program = Box::new(move |child: &mut Ctx, _args| {
                    let cell = child
                        .inbound()
                        .and_then(nvs_runtime::Inbound::response_stream_slot)
                        .cloned()
                        .expect("a served request was offered no response-stream cell");
                    let (emit, window) = match length {
                        Some(total) => {
                            let asked = child
                                .inbound()
                                .map(|inbound| {
                                    nvs_runtime::conditional::Asked::from_fields(inbound.headers())
                                })
                                .unwrap_or_default();
                            let ranged = nvs_runtime::conditional::ranged(asked, etag, total);
                            let (emit, window) = cell
                                .open_ranged("video/mp4", None, Vec::new(), None, ranged)
                                .expect("the first stream on a request opens");
                            child.set_stream_window(Some(window));
                            (emit, Some(window))
                        }
                        None => (
                            cell.open("video/mp4", None, Vec::new(), None)
                                .expect("the first stream on a request opens"),
                            None,
                        ),
                    };
                    child.set_body_stream(emit);
                    let (at, len) = window.map_or((0, RANGED_BODY.len()), |window| {
                        (
                            usize::try_from(window.offset()).expect("a small offset"),
                            usize::try_from(window.length()).expect("a small length"),
                        )
                    });
                    let mut parts = vec![&RANGED_BODY[at..at + len]];
                    match writes {
                        Writes::Window => {}
                        Writes::PastTheWindow => parts.push(b"!"),
                        Writes::HalfTheWindow => parts = vec![&RANGED_BODY[at..at + len / 2]],
                    }
                    for part in parts {
                        if let Err(past) = child.claim_stream_bytes(part.len()) {
                            *noted.borrow_mut() = Some(past);
                            continue;
                        }
                        child
                            .body_stream()
                            .expect("the writing half was just set")
                            .send(part.to_vec())
                            .expect("the connection takes each part");
                    }
                    Value::null()
                });
                Reply::Run(
                    Isolate::new(program, Value::null(), Output::Capture).answering(inbound),
                    None,
                    None,
                )
            },
        );
        let mut sched = nvs_host::Scheduler::new();
        let _installed =
            nvs_host::reactor::install(nvs_host::Reactor::new().expect("the OS refused a poll"));
        sched.spawn(Ctx::new(OutputSink::Sink), TaskRoot::Request, move |_ctx| {
            serve_on_this_core(
                &mut listener,
                &handler,
                Waits::default(),
                &wide_open(),
                &Draining::detached(),
                |_note| {},
                || ControlFlow::Break(()),
            )
            .expect("the accept loop failed");
        });
        nvs_host::run_until_idle(&mut sched).expect("the loop failed");
        let seen = client.join().expect("the client thread panicked");
        let refused = refused.borrow_mut().take();
        (seen, refused)
    }

    /// `rule:http-server/static-serving-is-one-policy` for a stream that states
    /// its length: the decision a file gets, and the program writes the
    /// window it gives.
    ///
    /// One range under the current tag is a `206` carrying those bytes alone.
    /// An `If-Range` naming an old tag is the whole body, so a resumed
    /// download is never spliced. The current tag in `If-None-Match` is a
    /// `304`.
    #[test]
    fn a_stream_with_a_length_answers_a_range_with_its_window() {
        let (seen, refused) = served_ranged(
            "GET /video HTTP/1.1\r\nHost: localhost\r\nRange: bytes=4-7\r\n\
             If-Range: \"v1\"\r\nConnection: close\r\n\r\n",
            Some(10),
            Some("\"v1\""),
            Writes::Window,
        );
        let lower = seen.to_ascii_lowercase();
        assert!(
            seen.starts_with("HTTP/1.1 206"),
            "a range was not a 206: {seen}"
        );
        for header in [
            "content-range: bytes 4-7/10",
            "content-length: 4",
            "accept-ranges: bytes",
            "etag: \"v1\"",
        ] {
            assert!(
                lower.contains(header),
                "the 206 did not state `{header}`: {seen}"
            );
        }
        assert!(
            seen.ends_with("\r\n\r\n4567"),
            "the 206 did not carry the window: {seen}"
        );
        assert_eq!(refused, None, "a write inside the window was refused");

        let (seen, _) = served_ranged(
            "GET /video HTTP/1.1\r\nHost: localhost\r\nRange: bytes=4-7\r\n\
             If-Range: \"v0\"\r\nConnection: close\r\n\r\n",
            Some(10),
            Some("\"v1\""),
            Writes::Window,
        );
        assert!(
            seen.starts_with("HTTP/1.1 200"),
            "an old If-Range was not a 200: {seen}"
        );
        assert!(
            seen.to_ascii_lowercase().contains("content-length: 10")
                && seen.ends_with("\r\n\r\n0123456789"),
            "an old If-Range did not get the whole body: {seen}"
        );

        let (seen, _) = served_ranged(
            "GET /video HTTP/1.1\r\nHost: localhost\r\nIf-None-Match: \"v1\"\r\n\
             Connection: close\r\n\r\n",
            Some(10),
            Some("\"v1\""),
            Writes::Window,
        );
        assert!(
            seen.starts_with("HTTP/1.1 304"),
            "the current tag was not a 304: {seen}"
        );
    }

    /// The count is exact: a write that would pass the window's end is refused
    /// and sends nothing, and the body is still the window, whole.
    #[test]
    fn a_stream_that_writes_past_its_window_throws() {
        let (seen, refused) = served_ranged(
            "GET /video HTTP/1.1\r\nHost: localhost\r\nRange: bytes=0-3\r\n\
             Connection: close\r\n\r\n",
            Some(10),
            None,
            Writes::PastTheWindow,
        );
        assert!(
            refused.is_some_and(|past| past.contains("Nothing was sent")),
            "a write past the window was not refused"
        );
        assert!(
            seen.starts_with("HTTP/1.1 206") && seen.ends_with("\r\n\r\n0123"),
            "the window was not sent whole, or the refused byte was: {seen}"
        );
    }

    /// A program that ends before its window is full ends the body in
    /// [`BodyCut::StreamEndedEarly`], so the connection is cut and the client
    /// never reads a short body as a whole one.
    #[test]
    fn a_stream_that_ends_before_its_window_is_full_cuts_the_connection() {
        let (mut emit, drain) = stream::open(Duration::from_secs(1), 64);
        let mut short = Answer::Streaming {
            drain,
            alive: None,
            cut: None,
            left: Some(10),
            tail: None,
            stopped: false,
        };
        assert_eq!(
            short.size_hint().exact(),
            Some(10),
            "a stream with a length did not report it exactly"
        );
        emit.send(b"01234".to_vec()).expect("the cell is empty");
        drop(emit);
        let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
        let mut next = || match Pin::new(&mut short).poll_frame(&mut cx) {
            Poll::Ready(frame) => frame
                .map(|frame| frame.map(|frame| frame.into_data().expect("a data frame").to_vec())),
            Poll::Pending => panic!("a stream whose writer ended waited"),
        };
        assert_eq!(next(), Some(Ok(b"01234".to_vec())));
        assert_eq!(next(), Some(Err(BodyCut::StreamEndedEarly)));

        // On the wire the cut is an aborted connection, which may discard what
        // `hyper` still held, so all a client can be sure of is that it never
        // reads the whole body.
        let (seen, _) = served_ranged(
            "GET /video HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
            Some(10),
            None,
            Writes::HalfTheWindow,
        );
        assert!(
            !seen.contains("0123456789") && !seen.ends_with("0\r\n\r\n"),
            "a stream that ended short was read as a whole body: {seen}"
        );
    }

    /// Without a length nothing changes: `Range` is ignored, the whole body is
    /// chunked, and the response does not say ranges are accepted.
    #[test]
    fn a_stream_without_a_length_ignores_range() {
        let (seen, _) = served_ranged(
            "GET /video HTTP/1.1\r\nHost: localhost\r\nRange: bytes=0-3\r\n\
             Connection: close\r\n\r\n",
            None,
            None,
            Writes::Window,
        );
        let lower = seen.to_ascii_lowercase();
        assert!(
            seen.starts_with("HTTP/1.1 200"),
            "a stream without a length was not a 200: {seen}"
        );
        assert!(
            lower.contains("transfer-encoding: chunked") && !lower.contains("accept-ranges"),
            "a stream without a length was framed as one with a length: {seen}"
        );
        assert!(
            seen.contains("0123456789"),
            "a stream without a length did not send the whole body: {seen}"
        );
    }

    /// The streaming arm, against the same client: no exact size, so `hyper`
    /// chunks it, and the chunk framing is the proof rather than the header
    /// alone.
    ///
    /// The writer here finishes before the response is answered, which is a
    /// stream with nothing to wait for — the parking half is
    /// [`nvs_runtime::stream`]'s own to prove, and what this case is about is
    /// the framing a body with no length gets.
    #[test]
    fn a_streaming_body_reports_no_exact_size_and_is_chunked() {
        let (mut emit, body) = Answer::stream(&crate::bounds::Connection::default());
        emit.send(b"over time".to_vec()).expect("the cell is empty");
        drop(emit);
        assert_eq!(
            body.size_hint().exact(),
            None,
            "a body still being written reported a length nobody knows yet"
        );

        let answer = answered_with("/stream", body);
        assert!(
            answer
                .to_ascii_lowercase()
                .contains("transfer-encoding: chunked"),
            "a body of unknown length was not chunked: {answer}"
        );
        assert!(
            !answer.to_ascii_lowercase().contains("content-length"),
            "a body of unknown length was sent with a length: {answer}"
        );
        assert!(
            answer.ends_with("9\r\nover time\r\n0\r\n\r\n"),
            "the chunk the writer sent was not framed as one: {answer}"
        );
    }

    /// A stream whose program stopped before it finished ends in
    /// [`BodyCut::ProgramStopped`], so `hyper` never writes the terminating
    /// chunk and the client reads a failed response rather than a complete one.
    /// Every chunk the program sent before it stopped arrives first: the body
    /// yields once before the error, so `hyper` flushes what it framed.
    #[test]
    fn an_aborted_stream_is_cut_off_without_its_terminating_chunk() {
        let (mut emit, mut body) = Answer::stream(&crate::bounds::Connection::default());
        emit.abort();
        let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
        assert!(
            Pin::new(&mut body).poll_frame(&mut cx).is_pending(),
            "an aborted stream did not yield once before its error"
        );
        assert!(
            matches!(
                Pin::new(&mut body).poll_frame(&mut cx),
                Poll::Ready(Some(Err(BodyCut::ProgramStopped)))
            ),
            "an aborted stream did not end in an error frame"
        );

        let (mut emit, body) = Answer::stream(&crate::bounds::Connection::default());
        emit.send(b"before".to_vec()).expect("the cell is empty");
        emit.abort();
        let answer = answered_with("/stream", body);
        assert!(
            answer.contains("6\r\nbefore\r\n"),
            "the chunk sent before the cut did not arrive: {answer}"
        );
        assert!(
            !answer.ends_with("0\r\n\r\n"),
            "an aborted stream was framed as a finished body: {answer}"
        );
    }

    /// [`crate::statics`]'s cases are assertions about this method, so the arm
    /// it reads has to stay the one it always read. A stream answers empty
    /// rather than a chunk in flight: the bytes are the connection's to frame
    /// once, and a reader here would take them out of the response.
    #[test]
    fn answer_bytes_still_answers_the_whole_variants_buffer() {
        assert_eq!(
            *Answer::new(Bytes::from_static(b"held whole")).bytes(),
            *b"held whole"
        );
        assert!(
            Answer::empty().bytes().is_empty(),
            "a body with nothing in it answered bytes"
        );

        let (mut emit, streaming) = Answer::stream(&crate::bounds::Connection::default());
        emit.send(b"in flight".to_vec()).expect("the cell is empty");
        assert!(
            streaming.bytes().is_empty(),
            "a streaming body answered bytes only the connection may take"
        );
    }

    /// `rule:concurrency/connection-bounds-are-finite`'s send bound, on the
    /// body direction: a peer that has stopped reading is a bound met and a
    /// defined close, not a writer parked for as long as the client cares to
    /// leave it.
    ///
    /// The [`Answer`] here is the stalled reader — it holds the draining half
    /// and nothing ever polls it — and the writer runs as a real task, so the
    /// wait is the scheduler's own park against the deadline this connection's
    /// bounds set.
    #[test]
    fn a_stalled_reader_closes_the_stream_at_the_send_timeout_and_reports_as_that() {
        let bounds = crate::bounds::Connection {
            send: Duration::from_millis(5),
            ..crate::bounds::Connection::default()
        };
        let reported = Rc::new(RefCell::new(None));
        let told = Rc::clone(&reported);

        let mut sched = nvs_host::Scheduler::new();
        let _installed =
            nvs_host::reactor::install(nvs_host::Reactor::new().expect("the OS refused a poll"));
        sched.spawn(Ctx::new(OutputSink::Sink), TaskRoot::Request, move |_ctx| {
            let (mut emit, stalled) = Answer::stream(&bounds);
            emit.send(b"first".to_vec()).expect("the cell is empty");
            *told.borrow_mut() = Some(
                emit.send(b"second".to_vec())
                    .expect_err("nothing has taken the first chunk"),
            );
            drop(stalled);
        });
        nvs_host::run_until_idle(&mut sched).expect("the loop failed");

        assert_eq!(
            reported.borrow().as_deref(),
            Some(nvs_runtime::stream::SEND_TIMED_OUT),
            "a write nothing was reading did not end as the bound it met"
        );
    }

    /// The bounds an event stream opens under, at the wait a server actually
    /// serves under: every case below asserts a bound of `bounds` and never the
    /// keep-alive, so the beat is derived from the default and is far away.
    fn an_event_stream_over(bounds: &crate::bounds::Connection) -> (stream::Emit, Answer) {
        an_event_stream_draining(bounds, &Draining::detached())
    }

    /// A count no case shares, for a body whose place under `max_open` is not
    /// what the case is about.
    static UNCOUNTED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

    /// `rule:concurrency/connection-bounds-are-finite`: an event stream holds
    /// a place under `max_open` until its body is dropped and the isolate that
    /// writes it has ended, whichever comes last. The case counts against a
    /// count of its own, so no other case can take the place.
    ///
    /// The writing half stands for the isolate, which has it until its program
    /// ends. A client that disconnects drops the body alone.
    #[test]
    fn an_event_stream_takes_a_max_open_place_and_gives_it_back() {
        static COUNT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let bounds = crate::bounds::Connection::default();
        let place = crate::bounds::Slot::take_from(&COUNT, 1).expect("the count starts empty");
        let (emit, body) = Answer::event_stream(
            place,
            &bounds,
            &Draining::detached(),
            Waits::default().write_idle,
            Rc::new(Cell::new(None)),
        );
        assert!(
            crate::bounds::Slot::take_from(&COUNT, 1).is_none(),
            "a second stream found a place while the first one was open"
        );
        drop(body);
        assert!(
            crate::bounds::Slot::take_from(&COUNT, 1).is_none(),
            "a client that disconnected gave back the place of a program that still runs"
        );
        drop(emit);
        assert!(
            crate::bounds::Slot::take_from(&COUNT, 1).is_some(),
            "the stream's place did not come back when both halves were dropped"
        );
    }

    /// A `HEAD` for an event stream gets the head that a `GET` gets, and no
    /// isolate starts: nothing would read what it sends.
    #[test]
    fn a_head_request_for_an_event_stream_starts_no_isolate() {
        let said = Rc::new(RefCell::new(Vec::new()));
        let handler_said = Rc::clone(&said);
        let seen = upgrade_once_talking(
            wide_open(),
            Waits::default(),
            move || {
                upgrade_leaving(
                    Door::Sse,
                    String::new(),
                    handler_said,
                    say_nothing_for_a_while,
                )
            },
            |socket| {
                socket
                    .write_all(b"HEAD /live HTTP/1.1\r\nHost: localhost\r\n\r\n")
                    .expect("the write failed");
                let mut seen = String::new();
                read_until(socket, "\r\n\r\n", &mut seen);
                seen
            },
        );
        let head = seen.to_ascii_lowercase();
        assert!(
            head.starts_with("http/1.1 200")
                && head.contains("content-type: text/event-stream")
                && !head.contains("content-length"),
            "a HEAD did not get the stream's head: {seen}"
        );
        assert_eq!(
            said.borrow().len(),
            1,
            "a HEAD started the stream's isolate: {:?}",
            said.borrow()
        );
    }

    /// A stream that met its lifetime leaves the connection open, so a second
    /// stream may start on it while the first one's program still runs. The
    /// connection waits for both programs at its end and cancels neither.
    #[test]
    fn a_second_event_stream_on_one_connection_leaves_the_first_program_running() {
        thread_local! {
            static STARTED: Cell<u32> = const { Cell::new(0) };
        }
        fn first_one_waits(_conn: &mut Ctx) -> String {
            let first = STARTED.get() == 0;
            STARTED.set(STARTED.get() + 1);
            if first {
                format!("first {:?}", nvs_host::sleep(STAYS_OPEN))
            } else {
                "second".to_owned()
            }
        }

        let said = Rc::new(RefCell::new(Vec::new()));
        let handler_said = Rc::clone(&said);
        upgrade_once_talking(
            wide_open().bounded_by(crate::bounds::Connection {
                lifetime: Duration::from_millis(1),
                ..crate::bounds::Connection::default()
            }),
            Waits {
                write_idle: SHORT_WRITE_IDLE,
                ..Waits::default()
            },
            move || upgrade_leaving(Door::Sse, String::new(), handler_said, first_one_waits),
            |socket| {
                let mut seen = String::new();
                for _ in 0..2 {
                    socket
                        .write_all(Door::Sse.opening("/live").as_bytes())
                        .expect("the write failed");
                    seen.clear();
                    read_until(socket, &Door::Sse.needle(), &mut seen);
                }
                seen
            },
        );
        let said = said.borrow();
        assert!(
            said.iter().any(|line| line == "connection second"),
            "the second stream's program did not run: {said:?}"
        );
        assert!(
            said.iter().any(|line| line == "connection first Elapsed"),
            "the first stream's program was cancelled: {said:?}"
        );
    }

    /// `rule:concurrency/connection-bounds-are-finite`: an event stream past
    /// `max_open` is answered `503` with `Retry-After`, and its isolate never
    /// starts. A ceiling of zero is full whatever else runs, which a deployment
    /// cannot write and a case can.
    #[test]
    fn an_event_stream_past_max_open_is_answered_503() {
        let said = Rc::new(RefCell::new(Vec::new()));
        let handler_said = Rc::clone(&said);
        let seen = upgrade_once_reading_to(
            wide_open().bounded_by(crate::bounds::Connection {
                max_open: 0,
                ..crate::bounds::Connection::default()
            }),
            Waits::default(),
            move || {
                upgrade_leaving(
                    Door::Sse,
                    String::new(),
                    handler_said,
                    say_nothing_for_a_while,
                )
            },
            "/live",
            Door::Sse,
            "\r\n\r\n".to_owned(),
        );
        assert!(
            seen.starts_with("HTTP/1.1 503"),
            "a stream past max_open was not refused: {seen}"
        );
        assert!(
            seen.to_ascii_lowercase().contains("retry-after: 1"),
            "the refusal said nothing about when to come back: {seen}"
        );
        assert_eq!(
            said.borrow().len(),
            1,
            "the stream's isolate started past the ceiling: {:?}",
            said.borrow()
        );
    }

    /// `rule:concurrency/connection-bounds-are-finite` on the socket door: a
    /// WebSocket past `max_open` gets its `101`, because its place is taken
    /// when the socket is framed, and is then closed with `1013` before its
    /// isolate starts. An event stream past the same ceiling is answered
    /// `503` instead ([`an_event_stream_past_max_open_is_answered_503`]).
    #[test]
    fn an_upgrade_past_max_open_is_closed_with_1013() {
        let said = Rc::new(RefCell::new(Vec::new()));
        let handler_said = Rc::clone(&said);
        let reason = nvs_runtime::Closing::AtCapacity.reason();
        let seen = upgrade_once_reading_to(
            wide_open().bounded_by(crate::bounds::Connection {
                max_open: 0,
                ..crate::bounds::Connection::default()
            }),
            Waits::default(),
            move || {
                upgrade_leaving(
                    Door::Socket,
                    String::new(),
                    handler_said,
                    say_nothing_for_a_while,
                )
            },
            "/live",
            Door::Socket,
            reason.to_owned(),
        );
        assert!(
            seen.starts_with("HTTP/1.1 101"),
            "a socket past max_open was not switched before its close: {seen}"
        );
        // The close frame's payload is the code, `03 F5`, then the reason.
        // The text read is lossy, so `F5` reads as U+FFFD, and the reason
        // names which close of the `03 xx` codes this is.
        assert_eq!(nvs_runtime::Closing::AtCapacity.code(), 1013);
        assert!(
            seen.contains(&format!("\u{3}\u{FFFD}{reason}")),
            "a socket past max_open was not closed with 1013: {seen:?}"
        );
        assert_eq!(
            said.borrow().len(),
            1,
            "the socket's isolate started past the ceiling: {:?}",
            said.borrow()
        );
    }

    /// `rule:http-server/admission-is-arithmetic-not-a-number`: connections
    /// opened one after another, with no request in flight beside them, stop
    /// opening before they fill the server's memory. A socket past that gets
    /// `1013` and an event stream `503`.
    #[test]
    fn a_flood_of_open_connections_leaves_room_for_requests() {
        if !in_a_process_of_its_own("a_flood_of_open_connections_leaves_room_for_requests") {
            return;
        }
        static OVER: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        const ROOM: u64 = 16 * MIB;
        const MOST: usize = 400;
        fn wait_for_the_end(_conn: &mut Ctx) -> String {
            while !OVER.load(Ordering::Relaxed) {
                let _ = nvs_host::sleep(Duration::from_millis(20));
            }
            String::new()
        }

        let _core = nvs_runtime::budget::CoreGauge::claim();
        for door in [Door::Socket, Door::Sse] {
            OVER.store(false, Ordering::Relaxed);
            let ceiling = Ceiling::of(&Capacity {
                configured: 10_000,
                per_request: Some(4 * MIB),
                budget: Some(crate::admit::ENGINE_RESERVE + ROOM),
            });
            let serving = Serving::new(
                Arc::new(Admission::new(&ceiling)),
                Arc::new(Secure::default()),
                Arc::new(Trusted::none()),
                Arc::new(Cors::default()),
                Arc::default(),
            );
            let mut listener = NvsListener::bind("127.0.0.1:0".parse().expect("a literal address"))
                .expect("the OS refused a port");
            let addr = listener
                .local_addr()
                .expect("a bound listener had no address");
            let client = std::thread::spawn(move || {
                let mut open = Vec::new();
                let mut refused = false;
                while open.len() < MOST && !refused {
                    let mut socket =
                        TcpStream::connect(addr).expect("the loopback refused a connection");
                    socket
                        .set_read_timeout(Some(CLIENT_PATIENCE))
                        .expect("a read timeout");
                    socket
                        .write_all(door.opening("/live").as_bytes())
                        .expect("the opening's write");
                    let mut seen = String::new();
                    read_until(&mut socket, "\r\n\r\n", &mut seen);
                    refused = match door {
                        Door::Sse => seen.starts_with("HTTP/1.1 503"),
                        // A socket says nothing until it is closed.
                        _ => {
                            socket
                                .set_read_timeout(Some(Duration::from_millis(20)))
                                .expect("a read timeout");
                            let mut close = [0_u8; 4];
                            socket.read_exact(&mut close).is_ok() && close[2..] == [0x03, 0xF5]
                        }
                    };
                    open.push(socket);
                }
                let held = nvs_runtime::budget::held_by_cores();
                OVER.store(true, Ordering::Relaxed);
                let opened = open.len();
                drop(open);
                end_the_loop(addr);
                (opened, refused, held)
            });

            let mut sched = nvs_host::Scheduler::new();
            let _installed = nvs_host::reactor::install(
                nvs_host::Reactor::new().expect("the OS refused a poll"),
            );
            sched.spawn(Ctx::new(OutputSink::Sink), TaskRoot::Request, move |_ctx| {
                serve_on_this_core(
                    &mut listener,
                    &upgrade_leaving(door, String::new(), Rc::default(), wait_for_the_end),
                    Waits::default(),
                    &serving,
                    &Draining::detached(),
                    |_note| {},
                    || {
                        if OVER.load(Ordering::Relaxed) {
                            ControlFlow::Break(())
                        } else {
                            ControlFlow::Continue(())
                        }
                    },
                )
                .expect("the accept loop failed");
            });
            nvs_host::run_until_idle(&mut sched).expect("the loop failed");

            let (opened, refused, held) = client.join().expect("the client thread panicked");
            assert!(refused, "{opened} connections opened and none was refused");
            assert!(opened > 10, "only {opened} connections opened");
            assert!(
                u64::try_from(held).expect("a balance") < ROOM - 2 * MIB,
                "{opened} open connections hold {held} bytes of a room of {ROOM}"
            );
        }
    }

    /// [`an_event_stream_over`], on a named drain rather than one nothing ever
    /// begins — a server draining beside the process's own is
    /// [`Draining::detached`]'s whole case.
    fn an_event_stream_draining(
        bounds: &crate::bounds::Connection,
        draining: &Draining,
    ) -> (stream::Emit, Answer) {
        Answer::event_stream(
            crate::bounds::Slot::take_from(&UNCOUNTED, u64::MAX).expect("a count with no ceiling"),
            bounds,
            draining,
            Waits::default().write_idle,
            Rc::new(Cell::new(None)),
        )
    }

    /// The frames one poll pass takes off a body, until it parks or ends.
    ///
    /// A pass and not a loop, because every case below asserts what a *poll*
    /// answered: the keep-alive, the opening hint and both closes are decided
    /// there, so a helper that drove the body to exhaustion would be asserting
    /// the sum of several polls.
    /// Takes the reconnection block an event stream opens with, so that a case
    /// about a bound is not also a case about the hint.
    fn past_the_opening(body: &mut Answer) {
        let Poll::Ready(Some(hint)) = polled(body) else {
            panic!("an event stream's first frame is its reconnection hint")
        };
        assert!(
            hint.starts_with(b"retry: "),
            "a stream opened with something other than its hint: {hint:?}"
        );
    }

    fn polled(body: &mut Answer) -> Poll<Option<Bytes>> {
        let mut cx = Context::from_waker(std::task::Waker::noop());
        Pin::new(body).poll_frame(&mut cx).map(|frame| {
            frame.map(|frame| {
                frame
                    .expect("this body never fails")
                    .into_data()
                    .expect("a response body carries data frames and no trailers")
            })
        })
    }

    /// `rule:concurrency/connection-bounds-are-finite`'s table read for what is
    /// *not* in it: **`Connection::idle` is the one bound an event stream does
    /// not arm**, and a stream whose idle window is long past goes on being
    /// written.
    ///
    /// The window here is nothing at all, so anything that armed it would have
    /// met it before this first poll. What the body answers instead is
    /// `Pending` — nothing to send, and no beat owed for half a response wait —
    /// which is a stream still open. `crate::bounds::EventStream` owns why the
    /// absence is the design: that bound closes a connection whose peer stopped
    /// speaking, and this door's peer never speaks, so arming it would close
    /// every healthy stream at the first window.
    #[test]
    fn the_idle_bound_is_not_armed_for_an_event_stream() {
        let (_emit, mut body) = an_event_stream_over(&crate::bounds::Connection {
            idle: Duration::ZERO,
            ..crate::bounds::Connection::default()
        });
        past_the_opening(&mut body);

        assert!(
            matches!(polled(&mut body), Poll::Pending),
            "a stream ended on the bound its peer would have had to speak to meet"
        );
    }

    /// The other half of the same table: **`Connection::lifetime` is armed, and
    /// it closes a stream however busy it was.**
    ///
    /// The word *however* is the claim, so the body has a chunk waiting on the
    /// poll that ends it: a lifetime read after the cell would be a bound the
    /// busiest stream never meets, one chunk at a time. What ends is the body
    /// and not the connection — `Poll::Ready(None)` is what leaves `hyper`
    /// writing the terminating chunk, so the peer reads a stream that finished
    /// rather than a reset, and reconnects to a server that is still serving.
    #[test]
    fn an_event_stream_is_closed_at_its_lifetime_however_busy_it_was() {
        let (mut emit, mut body) = an_event_stream_over(&crate::bounds::Connection {
            // A lifetime of nothing at all is one already met, which is the
            // state this case needs and which no default ever is.
            lifetime: Duration::ZERO,
            ..crate::bounds::Connection::default()
        });
        emit.send(
            nvs_runtime::sse::Event::carrying(b"still sending")
                .frame()
                .expect("a payload with nothing in it to refuse"),
        )
        .expect("the cell is empty");
        // Even a stream whose lifetime was over before it opened tells the
        // client when to come back, which is the order `poll_frame` reads its
        // two cases in.
        past_the_opening(&mut body);

        assert!(
            matches!(polled(&mut body), Poll::Ready(None)),
            "a stream past its lifetime wrote the chunk it was holding"
        );
    }

    /// `rule:concurrency/a-drain-closes-a-connection-cleanly` on the door with no close frame: **a drained server
    /// ends an event stream's body**, and a client reading a stream that
    /// finished reconnects where one reading a reset has nothing to go on.
    ///
    /// Three readings in order
    /// (`rule:concurrency/a-drain-closes-a-connection-cleanly`): a stream on a
    /// server still serving is open; an event waiting in the cell when the
    /// drain begins is still written, since a stream that is writing is work
    /// in progress and the period is its; and a stream with nothing to write
    /// ends on the poll that finds it idle, without waiting the period out —
    /// the period here is far longer than the case is allowed to take, so a
    /// drain that waited it out fails on the reading rather than passing
    /// slowly.
    #[test]
    fn a_drain_ends_the_body_cleanly_rather_than_resetting_the_connection() {
        const PERIOD: Duration = Duration::from_secs(30);
        let draining = Draining::detached();
        let (mut emit, mut body) = an_event_stream_draining(
            &crate::bounds::Connection {
                drain: PERIOD,
                ..crate::bounds::Connection::default()
            },
            &draining,
        );
        past_the_opening(&mut body);
        assert!(
            matches!(polled(&mut body), Poll::Pending),
            "a stream was ended by a server that had not begun draining"
        );

        emit.send(b"in flight".to_vec()).expect("the cell is empty");
        draining.begin();
        assert!(
            matches!(polled(&mut body), Poll::Ready(Some(_))),
            "an event waiting when the drain began was not written"
        );
        assert!(
            matches!(polled(&mut body), Poll::Ready(None)),
            "a drained stream with nothing to write was kept open"
        );
    }

    /// The other half of the same bullet: **a stream that keeps writing is
    /// bounded by the period**, and ends at the period's end however busy it
    /// is — an event in the cell past that instant is not written.
    #[test]
    fn a_drained_stream_still_writing_ends_at_the_periods_end() {
        const PERIOD: Duration = Duration::from_millis(20);
        let draining = Draining::detached();
        let (mut emit, mut body) = an_event_stream_draining(
            &crate::bounds::Connection {
                drain: PERIOD,
                ..crate::bounds::Connection::default()
            },
            &draining,
        );
        past_the_opening(&mut body);

        draining.begin();
        emit.send(b"first".to_vec()).expect("the cell is empty");
        assert!(
            matches!(polled(&mut body), Poll::Ready(Some(_))),
            "a stream writing when the drain began was ended at the bit"
        );

        std::thread::sleep(PERIOD * 2);
        emit.send(b"second".to_vec()).expect("the cell is empty");
        assert!(
            matches!(polled(&mut body), Poll::Ready(None)),
            "a drained stream was still being written past its period"
        );
    }

    /// `rule:concurrency/connection-bounds-are-finite`'s reconnection hint:
    /// **every event stream opens with a `retry:` block, and no two streams are
    /// told the same wait.**
    ///
    /// The second half is what the draw is for — a constant hands a drained
    /// fleet one instant to come back at — so it is asserted over a handful of
    /// streams rather than over two: two draws from a band a couple of thousand
    /// milliseconds wide collide once in a couple of thousand runs, and a case
    /// that flakes that often is one a later session deletes. Every draw is
    /// also read against the band itself, since a spread wider than the field
    /// is a wait an operator did not write.
    #[test]
    fn a_retry_line_is_written_at_open_and_is_not_the_same_for_two_streams() {
        const STREAMS: usize = 12;
        let bounds = crate::bounds::Connection::default();
        let spread = bounds.reconnect / 3;
        let band =
            (bounds.reconnect - spread).as_millis()..=(bounds.reconnect + spread).as_millis();

        let mut drawn = std::collections::BTreeSet::new();
        for _ in 0..STREAMS {
            let (_emit, mut body) = an_event_stream_over(&bounds);
            let Poll::Ready(Some(hint)) = polled(&mut body) else {
                panic!("an event stream's first frame is its reconnection hint")
            };
            let millis = std::str::from_utf8(&hint)
                .ok()
                .and_then(|block| block.strip_prefix("retry: "))
                .and_then(|block| block.strip_suffix("\n\n"))
                .and_then(|wait| wait.parse::<u128>().ok())
                .unwrap_or_else(|| panic!("a reconnection block spells one wait: {hint:?}"));
            assert!(
                band.contains(&millis),
                "a stream was told to come back in {millis}ms, outside {band:?}"
            );
            drawn.insert(millis);
        }

        assert!(
            drawn.len() > 1,
            "{STREAMS} streams were all told the same wait: {drawn:?}"
        );
    }

    /// The same table's message bound, on the door that has no frames:
    /// **one event is the whole message**, so an event over the bound never
    /// reaches the cell the connection frames from.
    ///
    /// Read twice, because a bound that refused everything would pass the first
    /// half alone: the event inside it goes through on the same half afterwards.
    /// That second reading is also the one that says a refusal leaves the stream
    /// writable — nothing arrived from a peer and no event was half-written, so
    /// this is a program handing over too much and not a connection to close.
    #[test]
    fn an_event_larger_than_the_message_bound_is_refused() {
        const MESSAGE: usize = 64;
        let (mut emit, _body) = Answer::stream(&crate::bounds::Connection {
            frame: MESSAGE,
            message: MESSAGE,
            ..crate::bounds::Connection::default()
        });

        let oversized = nvs_runtime::sse::Event::carrying(&[b'x'; MESSAGE * 2])
            .frame()
            .expect("a payload with nothing in it to refuse");
        let refused = emit
            .send(oversized)
            .expect_err("an event twice the connection's message bound");
        assert!(
            refused.contains(nvs_runtime::stream::CHUNK_TOO_LARGE),
            "an event over the bound was refused as something else: {refused}"
        );

        emit.send(
            nvs_runtime::sse::Event::carrying(b"small enough")
                .frame()
                .expect("a payload with nothing in it to refuse"),
        )
        .expect("an event inside the bound, on a stream the refusal did not close");
    }
}
