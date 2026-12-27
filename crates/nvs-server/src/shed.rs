//! `rule:http-server/admission-is-arithmetic-not-a-number`'s shedding: once the
//! memory every core holds, plus what their connections hold between requests,
//! has passed the server's limit, the core that crossed it closes its own
//! connections between requests until they have freed the excess.
//!
//! Admission leaves a connection's bytes between requests out, so idle
//! connections never refuse a valid request. Nothing else bounds what they hold
//! together: a client can open connections and send part of a head on each, and
//! every one keeps `hyper`'s read buffer. So the runtime's gauge compares the
//! two sums with the limit on each publish that grew either, and records the
//! excess on the core that crossed it (`nvs_runtime::budget::take_shed`). This
//! module is the other half: each core keeps a list of its connections, and
//! [`shed_if_due`] closes them in this order.
//!
//! 1. A connection part-way through a request head, largest first. A head has
//!    no honest reason to wait, and it is what a flood of unfinished heads holds.
//! 2. An idle keep-alive connection, largest first.
//!
//! **A connection with a request in flight is never closed here.** Its tree is
//! counted as a request's, so it reads `None` ([`nvs_runtime::Ctx::held_between_requests`]),
//! and the request is stopped by the limit's own path when it grows. A closed
//! connection gets no response, as a head past `header_timeout` gets none.
//!
//! **A connection's figure is its heap and what it takes outside it.** The stack and the
//! kernel's memory of a connection are in no balance, so each one counts
//! [`nvs_runtime::budget::CONNECTION_OUTSIDE_HEAP`] more, toward the limit while it is listed
//! here and as freed once it closes. While a WebSocket or an event stream runs on the connection,
//! nothing here closes it, so admission counts the figure too ([`Listed::runs_a_program`]).
//!
//! **Each core sheds only its own connections.** A connection never leaves the
//! core that accepted it (`rule:concurrency/a-wake-never-moves-a-task`), so the
//! list is a thread-local and nothing here is shared. A core whose connections
//! hold nothing frees nothing, and the next crossing on another core sheds
//! there. The excess is taken on the next connection turn or accept on the core,
//! so it lags the publish that recorded it by one turn. A connection turn that
//! takes it and chooses others to close reads nothing on that turn: it waits
//! behind them ([`Listed::wait_for_the_closes`]), because one head read on top
//! of the excess adds a whole read buffer before any close runs.
//!
//! **What it spends**, per `rule:programs/memory-priority`: one [`Entry`] of
//! about ten words per open connection, allocated as the connection starts and freed
//! as it ends, and one pointer for it in its core's list. That is O(open
//! connections), and the list's spare room is given back once it is a quarter
//! full. Each connection turn pays one thread-local read for the excess, and
//! after its poll, the connection's figure ([`nvs_runtime::Ctx::held_between_requests`])
//! and three cell writes. A shed reads each of the core's connections once, and pays a
//! logarithmic step for each one it closes.

use std::cell::{Cell, RefCell};
use std::cmp::Reverse;
use std::collections::BinaryHeap;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

/// One open connection on this core, as its last turn left it.
#[derive(Debug)]
struct Entry {
    /// Where this entry stands in [`WAITING`].
    at: Cell<usize>,
    /// What the connection holds between requests, its stack included, or `None`
    /// while a request is in flight on it. `0` while a child of its tree runs.
    held: Cell<Option<isize>>,
    /// Whether the connection has read part of a request head.
    in_head: Cell<bool>,
    /// The bytes a shed counted this connection as freeing, or `0` while it is
    /// not being closed.
    closing: Cell<isize>,
    /// Whether a WebSocket or an event stream runs on the connection.
    runs: Cell<bool>,
    /// The wake of the connection's task, which a shed fires so it closes. The
    /// task runs as the running turn ends, ahead of every task already ready
    /// ([`nvs_host::Wake::wake_next`]): a ready connection that has not run
    /// yet may read a whole head on its turn, and the close frees bytes first.
    wake: Option<nvs_host::Wake>,
}

thread_local! {
    /// This core's open connections.
    static WAITING: RefCell<Vec<Rc<Entry>>> = const { RefCell::new(Vec::new()) };
    /// What the connections a shed chose and that have not closed yet will free.
    /// A crossing recorded before they close is met by them first.
    static CLOSING: Cell<isize> = const { Cell::new(0) };
}

/// A connection's place in its core's list, for as long as the connection is
/// open. Dropping it takes the place back.
#[derive(Debug)]
pub(crate) struct Listed<'a> {
    entry: Rc<Entry>,
    /// Where a shed that this connection's end starts counts what it closes.
    counted: &'a Shed,
}

impl<'a> Listed<'a> {
    /// Lists a new connection on this core, with no figure until its first turn.
    /// It is called on the connection's own task, whose wake it keeps. A shed
    /// this connection's end starts is counted in `counted`.
    pub(crate) fn new(counted: &'a Shed) -> Self {
        let entry = Rc::new(Entry {
            at: Cell::new(0),
            held: Cell::new(None),
            in_head: Cell::new(false),
            closing: Cell::new(0),
            runs: Cell::new(false),
            wake: nvs_host::Wake::current(),
        });
        WAITING.with(|waiting| {
            let mut waiting = waiting.borrow_mut();
            entry.at.set(waiting.len());
            waiting.push(Rc::clone(&entry));
        });
        nvs_runtime::budget::open_connection();
        Self { entry, counted }
    }

    /// Records what the connection holds after a turn: `held` on the heap between
    /// requests, or `None` with a request in flight, and whether a head is part-read.
    pub(crate) fn note(&self, held: Option<isize>, in_head: bool) {
        // A connection whose tree still runs a child reads `0`, and is never closed.
        self.entry.held.set(held.map(|held| match held {
            1.. => held.saturating_add(nvs_runtime::budget::CONNECTION_OUTSIDE_HEAP),
            _ => 0,
        }));
        self.entry.in_head.set(in_head);
    }

    /// Records whether a WebSocket or an event stream runs on the connection now. While one does,
    /// what the connection takes outside the heap counts for admission. The end of the connection
    /// takes it back.
    pub(crate) fn runs_a_program(&self, runs: bool) {
        if self.entry.runs.replace(runs) != runs {
            nvs_runtime::budget::connection_runs_a_program(runs);
        }
    }

    /// Takes the connection out of the choice once its drive has ended, so a
    /// shed neither counts it nor wakes a task that waits on something else.
    pub(crate) fn leave(&self) {
        self.entry.held.set(None);
    }

    /// Queues this connection's task behind every task that is ready, and
    /// behind the connections a shed just woke to close, so they free their
    /// bytes before it reads. Returns `false` where the connection has no task
    /// to wake, and then it reads at once.
    ///
    /// The wake goes through the scheduler and not the drive's own waker: the
    /// drive polls again at once after a wake of its own waker, without giving
    /// the core up.
    pub(crate) fn wait_for_the_closes(&self) -> bool {
        self.entry.wake.as_ref().is_some_and(|wake| {
            wake.wake();
            true
        })
    }

    /// Whether a shed chose this connection, which then closes with no response.
    pub(crate) fn closing(&self) -> bool {
        self.entry.closing.get() > 0
    }
}

impl Drop for Listed<'_> {
    /// Takes the connection's place back. A connection a shed closed then
    /// checks the limit again: the publish that recorded the excess may be the
    /// last one, and the connections chosen with this one may not have freed
    /// enough.
    fn drop(&mut self) {
        self.runs_a_program(false);
        nvs_runtime::budget::close_connection();
        let freed = self.entry.closing.replace(0);
        if freed > 0 {
            CLOSING.with(|closing| closing.set((closing.get() - freed).max(0)));
        }
        self.leave_the_list();
        if freed > 0 {
            let left = nvs_runtime::budget::held_past_the_limit() - CLOSING.with(Cell::get);
            if left > 0 {
                shed(left, self.counted);
            }
        }
    }
}

impl Listed<'_> {
    /// Takes this entry out of its core's list, and gives the list's spare
    /// room back once it is a quarter full.
    fn leave_the_list(&self) {
        WAITING.with(|waiting| {
            let mut waiting = waiting.borrow_mut();
            let at = self.entry.at.get();
            if waiting
                .get(at)
                .is_some_and(|listed| Rc::ptr_eq(listed, &self.entry))
            {
                waiting.swap_remove(at);
                if let Some(moved) = waiting.get(at) {
                    moved.at.set(at);
                }
            }
            if waiting.capacity() > 64 && waiting.len() * 4 < waiting.capacity() {
                let keep = waiting.len() * 2;
                waiting.shrink_to(keep);
            }
        });
    }
}

/// Closes this core's connections between requests where the runtime recorded
/// that the process is past the server's limit, and counts them in `counted`
/// for the warning. One thread-local read when nothing is recorded.
///
/// Returns whether it chose a connection to close. Those connections run
/// before every task that was ready, so a connection that reads next waits one
/// turn and reads after they have freed their bytes.
pub(crate) fn shed_if_due(counted: &Shed) -> bool {
    let excess = nvs_runtime::budget::take_shed();
    if excess <= 0 {
        return false;
    }
    let left = excess - CLOSING.with(Cell::get);
    left > 0 && shed(left, counted)
}

/// Closes this core's connections between requests until their figures reach
/// `left` bytes, in [`chosen`]'s order, and counts them in `counted`. Returns
/// whether it chose any.
fn shed(left: isize, counted: &Shed) -> bool {
    let chosen = WAITING.with(|waiting| chosen(&waiting.borrow(), left));
    let any = !chosen.is_empty();
    for entry in chosen {
        let freed = entry.held.get().unwrap_or(0);
        entry.closing.set(freed);
        CLOSING.with(|closing| closing.set(closing.get() + freed));
        counted.seen(freed);
        if let Some(wake) = &entry.wake {
            wake.wake_next();
        }
    }
    any
}

/// The connections to close to free `left` bytes: every one with a part-read
/// head before any idle one, each group largest first, until their figures
/// reach `left`. A connection with a request in flight, one that holds nothing
/// and one already closing are never chosen.
///
/// A heap and not a sort, because most sheds close one connection of many.
fn chosen(waiting: &[Rc<Entry>], left: isize) -> Vec<Rc<Entry>> {
    let mut open: BinaryHeap<(bool, isize, Reverse<usize>)> = waiting
        .iter()
        .enumerate()
        .filter(|(_, entry)| entry.closing.get() == 0)
        .filter_map(|(at, entry)| {
            let held = entry.held.get().filter(|held| *held > 0)?;
            Some((entry.in_head.get(), held, Reverse(at)))
        })
        .collect();
    let mut freed = 0_isize;
    let mut chosen = Vec::new();
    while freed < left {
        let Some((_, held, Reverse(at))) = open.pop() else {
            break;
        };
        freed = freed.saturating_add(held);
        chosen.push(Rc::clone(&waiting[at]));
    }
    chosen
}

/// The value of [`Shed`]'s `written_at` before its first line.
const NEVER_WRITTEN: u64 = u64::MAX;

/// The connections shed on one core, and the limit of one warning a minute
/// about them: `crate::serve`'s `OncePerWindow` with a byte count beside it.
///
/// [`shed_if_due`] counts each connection it closes. The accept loop calls
/// [`Self::due`] on its next pass and writes the line. A line is due when none
/// was written in the last `REPORT_WINDOW`, and it gives every connection and
/// byte counted since the last line.
///
/// What it spends: three atomics and one `Instant` per listener on each core,
/// and one atomic load per pass of the accept loop.
#[derive(Debug)]
pub(crate) struct Shed {
    /// The instant `written_at` counts from.
    since: Instant,
    /// When the last line was written, in milliseconds after `since`, or
    /// [`NEVER_WRITTEN`].
    written_at: AtomicU64,
    /// The connections closed since the last line.
    closed: AtomicU64,
    /// What those connections held, in bytes.
    bytes: AtomicU64,
}

impl Shed {
    /// Nothing counted and no line written yet.
    pub(crate) fn new(since: Instant) -> Self {
        Self {
            since,
            written_at: AtomicU64::new(NEVER_WRITTEN),
            closed: AtomicU64::new(0),
            bytes: AtomicU64::new(0),
        }
    }

    /// Counts one closed connection that held `bytes`.
    fn seen(&self, bytes: isize) {
        self.closed.fetch_add(1, Ordering::Relaxed);
        self.bytes
            .fetch_add(u64::try_from(bytes).unwrap_or(0), Ordering::Relaxed);
    }

    /// `Some((connections, bytes))` when a line is due at `now`, with what it
    /// covers. `None` when nothing is counted, or a line was written less than
    /// `window` before `now`.
    pub(crate) fn due(&self, now: Instant, window: std::time::Duration) -> Option<(u64, u64)> {
        if self.closed.load(Ordering::Relaxed) == 0 {
            return None;
        }
        let at = u64::try_from(now.saturating_duration_since(self.since).as_millis())
            .unwrap_or(NEVER_WRITTEN - 1);
        let last = self.written_at.load(Ordering::Relaxed);
        let window = u64::try_from(window.as_millis()).unwrap_or(u64::MAX);
        if last != NEVER_WRITTEN && at.saturating_sub(last) < window {
            return None;
        }
        self.written_at.store(at, Ordering::Relaxed);
        let closed = self.closed.swap(0, Ordering::Relaxed);
        let bytes = self.bytes.swap(0, Ordering::Relaxed);
        Some((closed, bytes))
    }
}

/// The warning for `closed` connections that together held `bytes`, closed
/// because the server's memory was full.
pub(crate) fn line(closed: u64, bytes: u64) -> String {
    let connections = if closed == 1 {
        "1 connection that had no request running".to_owned()
    } else {
        format!("{closed} connections that had no request running")
    };
    format!(
        "The server's memory is full. Novis closed {connections}. Together they held {bytes} bytes. \
         Check how many connections the proxy in front of Novis keeps open."
    )
}
