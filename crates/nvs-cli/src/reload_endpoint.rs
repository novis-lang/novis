//! The reload endpoint of a running `nvs serve`: [`nvs_host::endpoint::Endpoint`], opened in the
//! data folder's `run/` before `READY=1` and removed when the process ends
//! (`rule:config/a-reload-command-checks-now-and-waits`).
//!
//! [`open`] first removes every endpoint in `run/` that nobody listens at, which is what a process
//! leaves behind when it was killed before its drain ended. Then it binds this process's own,
//! named `serve-<pid>-<start>`, and starts one thread that accepts on it. An endpoint that cannot
//! be opened is one warning, and the server serves without it: `nvs reload` does not reach that
//! process, and the timed check still does.
//!
//! **A Unix socket path has a length limit**, 108 bytes on Linux and 104 on macOS. A data folder
//! whose `run/` path is longer gets no endpoint and the warning names the path. A shorter
//! `--data` is the fix, and no second place for the socket exists to keep track of.
//!
//! **The wire is one line each way.** A connection sends [`REQUEST`], `reload 1\n`, and nothing
//! after it. The endpoint reads at most [`LINE`] bytes, and closes any other request without a
//! reply. A reload runs the configuration check ([`crate::reload::Process::reload_now`]) and then
//! checks every loaded program ([`crate::script::Compiler::revalidate_now`]), and the reply is one
//! JSON line once each program it checked serves its new unit or has failed. The store writes
//! follow the reply:
//!
//! ```text
//! {"config":"applied","restart":[],"programs":1,"failed":1,
//!  "refusals":[{"kind":"program","entry":"/srv/app/index.nvs","file":"/srv/app/lib.nvs","line":3,"message":"..."}]}
//! ```
//!
//! `config` is `applied`, `refused` or `unchanged`. `programs` counts the programs that serve a
//! new unit, and `failed` the programs that do not compile. Each refusal has its `kind`
//! (`configuration` or `program`), the program's `entry`, and the `file`, `line` and `message`
//! of its first error; `line` is `null` where the error has no place in a file. The reply carries
//! the error text because only the serving account or an administrator can connect, and both
//! can read the log already. A draining process replies [`STOPPING`], and a check that panics
//! replies [`PANICKED`], a refusal of kind `server`, so every request read in full gets a line.
//!
//! **A capture is armed on the same wire** (`rule:testing/a-capture-is-armed-for-a-window`).
//! The server's own `nvs debug` sends one of three more lines, each answered at once with one JSON
//! line ([`capture`]):
//!
//! - `capture 1 <json>\n` arms a [`nvs_config::capture::Arm`] under the ceiling the running
//!   `[debug.remote]` writes. The reply is `{"id":3}`, or `{"refused":"...","limit":"allow"}`
//!   with `limit` the key that limits it, `max_window`, or `null`. A server with no
//!   `[debug.remote]` refuses every arm.
//! - `disarm 1 <id>\n` ends a capture early: `{"ended":true}`, or `false` where it was not armed.
//! - `captures 1\n` lists the armed captures and takes the ended ones, so the service logs each
//!   end once: `{"armed":[...],"ended":[...],"ceiling":{...}}`. `ceiling` is what the running
//!   `[debug.remote]` lets a capture record, `allow` and `max_window_seconds`, or `null`.
//!
//! Only the serving account reaches the endpoint, so nothing a request sends arms a capture.
//!
//! **A `heap 1\n` line reads the live heap** (`rule:programs/memory-comes-back-to-its-baseline`).
//! The reply is `{"live":N,"passing":P,"code":C,"units":U,"compiling":K,"rests":R,"ticks":T}`: the
//! bytes the whole process has allocated and not freed, exact to the byte, whether a pass of the
//! compile check ran while they were read, the bytes of code its mapped units have, how many units
//! those are, how many compiles run now, how many passes of the compile check freed state and ended
//! their last collect, and how many passes the schedule ticker made ([`heap`]). The zero-growth
//! tests compare two readings of a server at rest.
//!
//! **An `idle 1 <seconds>\n` line moves the idle clock** (`rule:programs/memory-comes-back-to-its-baseline`),
//! in a server started with the hidden `--probe` flag alone ([`answer_probes`]). Any other server
//! closes it without a reply, as it closes any unknown line, so a release server's idle clock
//! moves with time alone. The switch is a start-time flag and not a cargo feature, because the
//! tests run one binary and need a server with the switch and one without. The same switch
//! answers `hold 1\n`, which holds the reload check until its connection closes ([`hold`]), so a
//! test fills the waiting slots below without a clock.
//! It moves the process's idle clock forward by that many seconds and wakes every core, so a
//! test or a probe reaches the short idle without waiting for it
//! ([`nvs_host::worker::skip_idle`]). The reply comes once every serving core read the moved
//! clock, or after [`PEER_DEADLINE`]: `{"cores":4,"answered":4,"resting":4}`, with `resting` the
//! cores that ran no work for the short idle and handed their cached blocks back ([`idle`]).
//! It also wakes the compile check, whose next pass reads the moved clock for the long idle and
//! the programs nobody used (`crate::script::watch`). The reply does not wait for that pass: the
//! check writes a `program unloaded` record for each program it unloads.
//!
//! **Two reloads at once share one check.** A reply only comes from a check that began after the
//! reload arrived, because an earlier one may have read the files before the caller wrote them.
//! A reload that arrives while a reload's check runs takes its own look first: each compile of
//! a disk that moved since stops at its next unit, and a compile of the disk it sees goes on
//! ([`crate::script::Compiler::stop_moved`]). The next check starts once that one ends, and every
//! reload that arrived meanwhile shares that check and its reply ([`Rounds`]). It joins what the
//! first check compiled, so a compile of the disk the caller sees is paid once. The first check
//! may have swapped a program already, so the reply that ends the chain counts that swap too
//! ([`Carried::after`]). A timed
//! check runs beside a reload: the configuration half waits on the one reload lock, and a program
//! both compile is compiled once and waited behind.
//!
//! Each connection is answered on a thread of its own, and at most [`CONNECTIONS`] are answered
//! at once. **At most [`WAITING`] of them wait in a reload**, because a reload's check has no
//! deadline. A reload over that count is answered [`BUSY`] at once, so the other slots stay free
//! for the lines that are answered at once. **One deadline bounds what the peer controls** ([`Deadline`]): the request must
//! arrive within [`PEER_DEADLINE`] of the accept, and the reply must be written within as long
//! again. The check between them has no deadline, because it waits for compiles. A peer past the
//! deadline is cut off by a [`nvs_host::endpoint::Breaker`], on Unix and on Windows alike. An
//! error from the accept is logged and the accept goes on.
//!
//! **Every reload's check runs on one thread** ([`Checker`]), and the answer's thread waits for
//! its reply. The check compiles every loaded program, and its units must sit on the heap of a
//! thread that does not end, or the allocator cannot return the pages they leave behind.
//!
//! Cost: two threads per process, one blocked in its accept and one waiting for a check, one
//! socket or pipe instance, and two short threads per connection while it is answered: the
//! answer and its deadline, and one counter of the waiting reloads. Nothing on the request path. Each short thread hands its allocator's
//! cached blocks back before it ends (`nvs_runtime::budget::run_then_release_pooled_blocks`). The
//! accept thread keeps the handle of each answer thread until it ends, room for [`CONNECTIONS`]
//! made at the start, and an answer ends only once its deadline's thread ended. A `heap 1` line
//! waits for every other answer thread to end before it reads, so a reading never includes the
//! threads of the connection before it. One reading runs at a time, and a second one is answered
//! [`BUSY`] at once, because two that wait for each other never end. A deadline's thread has started before its answer goes
//! on ([`Deadline::start`]), so a reading never runs beside a thread that is still starting.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use nvs_host::endpoint::{self, Breaker, Connection, Endpoint};
use parking_lot::{Condvar, Mutex};

use crate::reload::{Configured, Process};
use crate::script::Rechecked;

/// The most a request to the endpoint may send: a `capture 1` line with its scope, and room to
/// spare. It is read into the answer's own stack.
pub(crate) const LINE: usize = 4096;

/// The start of a line that arms a capture, before its JSON.
pub(crate) const CAPTURE: &[u8] = b"capture 1 ";

/// The start of a line that ends a capture, before its id.
pub(crate) const DISARM: &[u8] = b"disarm 1 ";

/// The line that lists the captures.
pub(crate) const CAPTURES: &[u8] = b"captures 1\n";

/// The one request the endpoint answers.
pub(crate) const REQUEST: &[u8] = b"reload 1\n";

/// The line that reads the process's live heap.
pub(crate) const HEAP: &[u8] = b"heap 1\n";

/// The start of a line that moves the idle clock, before its seconds.
pub(crate) const IDLE: &[u8] = b"idle 1 ";

/// The line that holds the reload check until its connection closes, in a server that answers
/// the probe lines alone ([`hold`]).
pub(crate) const HOLD: &[u8] = b"hold 1\n";

/// The reply to [`HOLD`] once the check thread is held.
const HELD: &str = "{\"held\":true}\n";

/// The line that dumps every live block, in a build with the `blocks` feature alone.
const BLOCKS: &[u8] = b"blocks 1\n";

/// How many connections are answered at once. A connection over it is closed at once.
const CONNECTIONS: usize = 16;

/// How many of the [`CONNECTIONS`] may wait in a reload at once. A reload over it is answered
/// [`BUSY`] at once, so the other lines always find a free slot.
const WAITING: usize = 8;

/// The reply of a reload that found [`WAITING`] reloads waiting already, which checked nothing,
/// and of a [`HEAP`] line that found another one running, which read nothing.
pub(crate) const BUSY: &str = "{\"busy\":true}\n";

/// Whether this process answers the probe lines, set once at the start ([`answer_probes`]).
static PROBES: AtomicBool = AtomicBool::new(false);

/// Makes this process answer the `idle 1` and `hold 1` lines. `nvs serve --probe` calls it before the endpoint
/// opens. A server started without it answers the line as any unknown line: it closes the
/// connection without a reply.
pub(crate) fn answer_probes() {
    PROBES.store(true, Ordering::Release);
}

/// How long a peer has to send its request, and again to take the reply.
const PEER_DEADLINE: Duration = Duration::from_secs(5);

/// How often a deadline that passed cuts the connection again, until its answer ends. On Windows
/// a cut ends only the read or write that waits at that moment.
const RECUT: Duration = Duration::from_millis(50);

/// The reply of a process that is draining: it checked nothing.
pub(crate) const STOPPING: &str = "{\"stopping\":true}\n";

/// The reply of a check that panicked. The panic itself is in the server's log.
const PANICKED: &str = "{\"config\":\"error\",\"restart\":[],\"programs\":0,\"failed\":0,\
    \"refusals\":[{\"kind\":\"server\",\"entry\":null,\"file\":null,\"line\":null,\
    \"message\":\"the server stopped its check with an internal error. Its log has the details.\"}]}\n";

/// This process's endpoint, removed when the value is dropped.
pub(crate) struct Opened {
    endpoint: Arc<Endpoint>,
}

impl Drop for Opened {
    fn drop(&mut self) {
        if let Err(err) = self.endpoint.remove() {
            eprintln!(
                "warning: the reload endpoint `{}` was not removed: {err}",
                self.endpoint.path().display()
            );
        }
    }
}

/// Opens this process's endpoint in the data folder's `run/`, answering for `process`, or warns
/// once and returns `None`. A process with no usable data folder has no endpoint and warns
/// nothing more: the data folder's own warning was printed at the start.
pub(crate) fn open(process: &Arc<Process>) -> Option<Opened> {
    let folder = nvs_config::data::current()?;
    let run = folder.run();
    match bind(&run, process) {
        Ok(endpoint) => Some(Opened { endpoint }),
        Err(err) => {
            eprintln!(
                "warning: `nvs reload` cannot reach this server, because its endpoint in `{}` \
                 could not be opened: {err}",
                run.display()
            );
            None
        }
    }
}

/// Removes the stale endpoints in `run`, binds this process's own and starts its thread.
fn bind(run: &Path, process: &Arc<Process>) -> std::io::Result<Arc<Endpoint>> {
    nvs_config::data::create_private_root(run)?;
    // Each live endpoint reached here closes this connection at once, and each stale one is
    // removed.
    drop(endpoint::reach_all(run)?);
    let start_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_millis());
    let path = run.join(endpoint::name(std::process::id(), start_ms));
    let endpoint = Arc::new(Endpoint::bind(&path)?);
    let accepting = Arc::clone(&endpoint);
    let server = Arc::new(Server {
        process: Arc::clone(process),
        checker: Checker::start(Arc::clone(process))?,
        rounds: Rounds::default(),
        open: AtomicUsize::new(0),
        waiting: AtomicUsize::new(0),
        reading: AtomicUsize::new(0),
        answering: Mutex::new(Vec::with_capacity(CONNECTIONS)),
    });
    std::thread::Builder::new()
        .name("nvs-reload".to_owned())
        .spawn(move || accept(&accepting, &server))?;
    Ok(endpoint)
}

/// What the endpoint's threads share.
struct Server {
    process: Arc<Process>,
    /// The thread every reload's check runs on.
    checker: Checker,
    rounds: Rounds,
    /// The connections being answered now.
    open: AtomicUsize,
    /// The connections waiting in a reload now, at most [`WAITING`].
    waiting: AtomicUsize,
    /// The `heap 1` readings running now, at most one ([`read_alone`]).
    reading: AtomicUsize,
    /// The handles of the answer threads that may not have ended yet. The accept drops the ended
    /// ones before it adds one, and a `heap 1` line joins every other one ([`others_ended`]).
    answering: Mutex<Vec<JoinHandle<()>>>,
}

/// Accepts for as long as the process runs, and answers each connection on a thread of its own.
/// An accept error is logged and the accept goes on, after [`RECUT`] so a lasting error cannot
/// spin. The same error twice in a row is logged once.
fn accept(endpoint: &Endpoint, server: &Arc<Server>) {
    let mut last_error = None;
    loop {
        let connection = match endpoint.accept() {
            Ok(connection) => {
                last_error = None;
                connection
            }
            Err(err) => {
                let text = err.to_string();
                if last_error.as_ref() != Some(&text) {
                    eprintln!(
                        "warning: the reload endpoint `{}` could not accept a connection: {text}",
                        endpoint.path().display()
                    );
                    last_error = Some(text);
                }
                std::thread::sleep(RECUT);
                continue;
            }
        };
        if server.open.fetch_add(1, Ordering::AcqRel) >= CONNECTIONS {
            server.open.fetch_sub(1, Ordering::AcqRel);
            continue;
        }
        let answering = Arc::clone(server);
        let spawned = std::thread::Builder::new()
            .name("nvs-reload-answer".to_owned())
            .spawn(move || {
                nvs_runtime::budget::run_then_release_pooled_blocks(|| {
                    let _open = Slot(&answering.open);
                    answer(&answering, connection);
                });
            });
        match spawned {
            Ok(handle) => {
                let mut answering = server.answering.lock();
                answering.retain(|thread| !thread.is_finished());
                answering.push(handle);
            }
            Err(_) => {
                server.open.fetch_sub(1, Ordering::AcqRel);
            }
        }
    }
}

/// Reads one request from `connection` and writes the reply of the check it shares, each under
/// the [`Deadline`]. Anything but [`REQUEST`] is closed without a reply, and so is a connection
/// whose deadline cannot be set.
fn answer(server: &Server, mut connection: Connection) {
    let Some(deadline) = connection.breaker().ok().and_then(Deadline::start) else {
        return;
    };
    deadline.set(Some(Instant::now() + PEER_DEADLINE));
    let Some(line) = read_line(&mut connection) else {
        return;
    };
    let reply = if line == REQUEST {
        if let Some(_slot) = Slot::take(&server.waiting, WAITING) {
            deadline.set(None);
            let compiler = server.process.compiler();
            server
                .rounds
                .shared(|| compiler.stop_moved(), || server.checker.check())
        } else {
            Arc::from(BUSY)
        }
    } else if line == HEAP {
        // The slot is free again before the reply is written, so a peer that read one reply
        // always gets a reading for its next line.
        read_alone(&server.reading, &server.answering, heap)
            .map_or_else(|| Arc::from(BUSY), Arc::from)
    } else if cfg!(feature = "blocks") && line == BLOCKS {
        // Resolving the traced blocks' backtraces can take longer than the peer deadline.
        deadline.set(None);
        Arc::from(blocks())
    } else if line == HOLD && PROBES.load(Ordering::Acquire) {
        hold(server, connection, &deadline);
        return;
    } else if let Some(seconds) = line
        .strip_prefix(IDLE)
        .filter(|_| PROBES.load(Ordering::Acquire))
    {
        let Some(reply) = idle(seconds) else {
            return;
        };
        // The compile check reads the moved clock in the pass this starts.
        server.process.compiler().wake_watch();
        Arc::from(reply)
    } else {
        let Some(reply) = capture(&server.process, &line, Instant::now()) else {
            return;
        };
        Arc::from(reply)
    };
    deadline.set(Some(Instant::now() + PEER_DEADLINE));
    drop(
        connection
            .write_all(reply.as_bytes())
            .and_then(|()| connection.flush()),
    );
}

/// Answers a [`HOLD`] line: holds the check thread, replies [`HELD`], and lets the thread go once
/// the peer closes the connection. Every reload that arrives meanwhile waits, so a test can fill
/// the waiting slots without a clock. The peer controls how long it holds, and only the serving
/// account reaches the endpoint, of a server started with the probe switch.
fn hold(server: &Server, mut connection: Connection, deadline: &Deadline) {
    let Some(_release) = server.checker.hold() else {
        return;
    };
    let written = connection
        .write_all(HELD.as_bytes())
        .and_then(|()| connection.flush());
    if written.is_err() {
        return;
    }
    deadline.set(None);
    let mut buf = [0_u8; 64];
    while connection.read(&mut buf).is_ok_and(|read| read > 0) {}
}

/// One slot of a counter, given back when it is dropped, also when the work in it panics.
struct Slot<'a>(&'a AtomicUsize);

impl<'a> Slot<'a> {
    /// Takes a slot from `counter`, or `None` where all `most` are taken.
    fn take(counter: &'a AtomicUsize, most: usize) -> Option<Self> {
        counter
            .try_update(Ordering::AcqRel, Ordering::Acquire, |taken| {
                (taken < most).then_some(taken + 1)
            })
            .ok()
            .map(|_| Self(counter))
    }
}

impl Drop for Slot<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

/// What `read` returns once every other answer thread has ended, or `None` where another reading
/// runs. Two readings would each wait for the other's thread, so only one may wait at a time.
fn read_alone<T>(
    reading: &AtomicUsize,
    answering: &Mutex<Vec<JoinHandle<()>>>,
    read: impl FnOnce() -> T,
) -> Option<T> {
    let _slot = Slot::take(reading, 1)?;
    others_ended(answering);
    Some(read())
}

/// Waits until every answer thread but this one has ended. A thread that ended frees its own
/// memory, such as its handle and its name, so a reading taken after this one counts no thread
/// of an earlier connection. The list keeps its room, so two readings count the same list.
fn others_ended(answering: &Mutex<Vec<JoinHandle<()>>>) {
    let me = std::thread::current().id();
    loop {
        let other = {
            let mut answering = answering.lock();
            let found = answering
                .iter()
                .position(|thread| thread.thread().id() != me);
            found.map(|at| answering.swap_remove(at))
        };
        let Some(other) = other else {
            return;
        };
        drop(other.join());
    }
}

/// The deadline of one connection: a thread that cuts the connection once the time set passes,
/// and again every [`RECUT`] until the answer ends. Dropping it ends the thread and waits for it.
struct Deadline {
    shared: Arc<(Mutex<Watch>, Condvar)>,
    thread: Option<JoinHandle<()>>,
}

/// What the deadline's thread waits for.
enum Watch {
    /// The thread has not run yet. It sets [`Watch::Paused`] once it runs.
    Starting,
    /// The connection is cut at this moment.
    Until(Instant),
    /// The check runs, and nothing is cut.
    Paused,
    /// The answer ended.
    Done,
}

impl Deadline {
    /// Starts the deadline's thread, paused, or `None` where the thread cannot start. It returns
    /// once the thread runs, so what the platform and `std` make for a new thread exists by then.
    /// A `heap 1` reading taken beside a thread still starting counted that state or not by
    /// chance, 1203 bytes on Linux. Cost: one wake of the answer's thread per connection.
    fn start(breaker: Breaker) -> Option<Self> {
        let shared = Arc::new((Mutex::new(Watch::Starting), Condvar::new()));
        let watching = Arc::clone(&shared);
        let thread = std::thread::Builder::new()
            .name("nvs-reload-deadline".to_owned())
            .spawn(move || {
                nvs_runtime::budget::run_then_release_pooled_blocks(|| watch(&watching, &breaker));
            })
            .ok()?;
        let (state, changed) = &*shared;
        let mut watch = state.lock();
        while matches!(*watch, Watch::Starting) {
            changed.wait(&mut watch);
        }
        drop(watch);
        Some(Self {
            shared,
            thread: Some(thread),
        })
    }

    /// Cuts the connection at `at`, or never with `None`.
    fn set(&self, at: Option<Instant>) {
        let (state, changed) = &*self.shared;
        *state.lock() = at.map_or(Watch::Paused, Watch::Until);
        changed.notify_one();
    }
}

impl Drop for Deadline {
    fn drop(&mut self) {
        let (state, changed) = &*self.shared;
        *state.lock() = Watch::Done;
        changed.notify_one();
        // The answer's thread ends after this one, so joining the answer's thread waits for
        // both.
        if let Some(thread) = self.thread.take() {
            drop(thread.join());
        }
    }
}

/// The deadline's thread: waits for the time set and cuts the connection with `breaker` once it
/// passed, until the answer ends.
fn watch(shared: &(Mutex<Watch>, Condvar), breaker: &Breaker) {
    let (state, changed) = shared;
    let mut watch = state.lock();
    if matches!(*watch, Watch::Starting) {
        *watch = Watch::Paused;
        changed.notify_all();
    }
    loop {
        let wait = match *watch {
            Watch::Done => return,
            Watch::Starting | Watch::Paused => None,
            Watch::Until(at) => {
                let now = Instant::now();
                if now >= at {
                    breaker.break_now();
                    Some(RECUT)
                } else {
                    Some(at - now)
                }
            }
        };
        match wait {
            None => changed.wait(&mut watch),
            Some(wait) => {
                changed.wait_for(&mut watch, wait);
            }
        }
    }
}

/// The bytes up to and including the first newline, or `None` where the connection closes first,
/// sends more than [`LINE`] bytes before one, or sends anything after it.
fn read_line(connection: &mut impl Read) -> Option<Vec<u8>> {
    let mut buf = [0_u8; LINE];
    let mut len = 0;
    while len < LINE {
        let read = connection.read(&mut buf[len..]).ok()?;
        if read == 0 {
            return None;
        }
        len += read;
        if let Some(end) = buf[..len].iter().position(|byte| *byte == b'\n') {
            return (end + 1 == len).then(|| buf[..len].to_vec());
        }
    }
    None
}

/// The reply to a `heap 1` line:
/// `{"live":N,"passing":P,"code":C,"units":U,"compiling":K,"rests":R,"ticks":T}`, with `N` the
/// bytes the whole process has allocated and not freed
/// ([`nvs_runtime::budget::process_live_bytes`]). `P` is `true` where a pass of the compile check
/// ran while `N` was read (`crate::script::beside_a_pass`). Such an `N` includes memory the pass
/// frees before it ends, so a reader that compares readings asks again. `C` is the bytes of code
/// the `U` compiled units still mapped have,which are outside that heap ([`nvs_codegen::mapped_jit_bytes`]), `K` the
/// compiles running now, and `R` the compile check's passes that freed state and ended their last
/// collect (`crate::script::idle_passes`). A reading with `K` above zero includes a compile's
/// memory, such as a scheduled job's program compiled as the job fires. A reader that moved the
/// idle clock waits until `R` moves before it reads the process's memory. `T` counts the passes
/// of the schedule ticker ([`nvs_server::ticker_passes`]). An idle server with no `[[schedule]]`
/// entry makes none.
///
/// The reading is taken while this answer runs, once every other connection's threads ended
/// ([`others_ended`]). It includes this connection's own buffers and its deadline thread, which
/// has started already ([`Deadline::start`]). Those are the same size at every reading, so two
/// readings of a process at rest differ by exactly what the process gained or freed in between.
///
/// **On Unix, `std` keeps one entry per live thread in a B-tree** (its stack-overflow handler's
/// thread map, about 544 bytes a leaf and 640 bytes an inner node, with the thread's name). At
/// up to 10 threads the tree is one leaf, and at 12 to 16 it is two leaves under one node. At 11,
/// or at 17 and more, the node count depends on which thread ended last, and two readings of
/// the same process at rest can differ by 1184 bytes. A reading here counts the process's
/// threads, this answer and its deadline, so a server whose other threads number 10 to 14 reads
/// 12 to 16.
fn heap() -> String {
    let (live, passing) = crate::script::beside_a_pass(nvs_runtime::budget::process_live_bytes);
    format!(
        "{{\"live\":{live},\"passing\":{passing},\"code\":{},\"units\":{},\"compiling\":{},\
         \"rests\":{},\"ticks\":{}}}\n",
        nvs_codegen::mapped_jit_bytes(),
        nvs_codegen::mapped_jit_units(),
        crate::script::compiles_in_flight(),
        crate::script::idle_passes(),
        nvs_server::ticker_passes()
    )
}

/// The reply to a `blocks 1` line in a build with the `blocks` feature: every live block is
/// written to the next `blocks-<n>.txt` under `NVS_BLOCKS_DIR` (`nvs_runtime::blocks::dump`),
/// and the reply is `{"blocks":N,"path":P}`, or `{"error":E}` where the file cannot be written.
#[cfg(feature = "blocks")]
fn blocks() -> String {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static NEXT: AtomicUsize = AtomicUsize::new(1);
    let dir = std::env::var_os("NVS_BLOCKS_DIR").map_or_else(std::env::temp_dir, PathBuf::from);
    let path = dir.join(format!(
        "blocks-{}.txt",
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let reply = match nvs_runtime::blocks::dump(&path) {
        Ok(count) => serde_json::json!({ "blocks": count, "path": path.display().to_string() }),
        Err(err) => serde_json::json!({ "error": err.to_string() }),
    };
    format!("{reply}\n")
}

/// A build without the `blocks` feature never reads a `blocks 1` line.
#[cfg(not(feature = "blocks"))]
fn blocks() -> String {
    String::new()
}

/// The reply to an `idle 1 <seconds>` line, given the bytes after `idle 1 `, or `None` where they
/// are not a whole number of seconds and a newline: the idle clock moved forward by `seconds`, and
/// what the serving cores read of it ([`nvs_host::worker::Rested`]).
fn idle(seconds: &[u8]) -> Option<String> {
    let seconds = std::str::from_utf8(seconds.strip_suffix(b"\n")?)
        .ok()?
        .parse::<u32>()
        .ok()?;
    let rested =
        nvs_host::worker::skip_idle(Duration::from_secs(u64::from(seconds)), PEER_DEADLINE);
    Some(format!(
        "{{\"cores\":{},\"answered\":{},\"resting\":{}}}\n",
        rested.cores, rested.answered, rested.resting
    ))
}

/// The reply to a `capture 1`, `disarm 1` or `captures 1` line at `now`, or `None` for any other
/// line, which is closed without a reply.
fn capture(process: &Process, line: &[u8], now: Instant) -> Option<String> {
    use nvs_config::capture;
    let reply = if let Some(json) = line.strip_prefix(CAPTURE) {
        let arm = serde_json::from_slice::<capture::Arm>(json);
        match (arm, process.debug_remote()) {
            (Err(err), _) => refused(None, &format!("the capture is not valid: {err}")),
            (Ok(_), None) => refused(
                None,
                "this server has no `[debug.remote]` block, so a capture cannot be armed",
            ),
            (Ok(arm), Some(remote)) => {
                match capture::arm(arm, capture::Ceiling::of(&remote), now) {
                    Ok(id) => serde_json::json!({ "id": id }),
                    Err(refusal) => refused(refusal.limit, &refusal.message),
                }
            }
        }
    } else if let Some(id) = line.strip_prefix(DISARM) {
        let id = std::str::from_utf8(id)
            .ok()?
            .trim_end()
            .parse::<u64>()
            .ok()?;
        serde_json::json!({ "ended": capture::disarm(id) })
    } else if line == CAPTURES {
        let armed: Vec<_> = capture::armed(now)
            .iter()
            .map(|armed| {
                serde_json::json!({
                    "id": armed.id,
                    "key": armed.key,
                    "scope": armed.scope.describe(),
                    "records": armed.keeps.names(),
                    "seconds_left": armed.ends.saturating_duration_since(now).as_secs(),
                    "remaining": armed.remaining(),
                })
            })
            .collect();
        let ended: Vec<_> = capture::take_ended()
            .into_iter()
            .map(|ended| {
                serde_json::json!({
                    "id": ended.id,
                    "key": ended.key,
                    "scope": ended.scope,
                    "end": ended.end.name(),
                })
            })
            .collect();
        let ceiling = process.debug_remote().map(|remote| {
            let ceiling = capture::Ceiling::of(&remote);
            serde_json::json!({
                "allow": ceiling.allow.names(),
                "max_window_seconds": ceiling.max_window.as_secs(),
            })
        });
        serde_json::json!({ "armed": armed, "ended": ended, "ceiling": ceiling })
    } else {
        return None;
    };
    Some(format!("{reply}\n"))
}

/// The reply to an arm that was refused, naming the `[debug.remote]` key that limits it.
fn refused(limit: Option<&str>, message: &str) -> serde_json::Value {
    serde_json::json!({ "refused": message, "limit": limit })
}

/// The one thread a reload's check runs on, for as long as the process runs.
///
/// A check compiles every loaded program, and the new units outlive it. Under mimalloc a block
/// belongs to the heap of the thread that allocated it. When that thread ends, its pages that
/// still hold a live block are abandoned, and `budget::return_freed_memory` on another thread
/// does not return them. A check on each answer's own short thread left the units of every
/// reload on such pages. On this thread they stay on one heap, and the collect after each
/// compile (`Compiler::take`) returns the pages the replaced units freed.
///
/// **The thread collects again when another thread frees what it compiled.** The long idle
/// frees every program's kept front end and code on the watch thread, and the pages that held
/// them stay on this thread's heap until this thread collects. So the thread registers with
/// `nvs_host::quiet::on_collect`, and each `collect_everywhere` sends it [`Job::Collect`].
/// Measured on Windows with `bun nv serve-mem --copies 16 --rest`, rests after the long idle
/// held up to 307 MB private above a floor of about 85 MB without it.
///
/// **The channel has all its room from the start** ([`JOBS`]). An unbounded one allocates a block
/// of 1248 bytes at its first message and at every 31st after it, so the live heap at rest
/// stepped at the first long idle.
///
/// Cost: one more thread per process, blocked on its channel between reloads, room for [`JOBS`]
/// messages, and one pass over its heap per long idle.
struct Checker {
    /// Each check sends the sender of its reply.
    jobs: crossbeam_channel::Sender<Job>,
    /// Sends [`Job::Collect`] while the checker lives.
    _collects: nvs_host::quiet::CollectWatch,
}

/// How many messages wait for the check thread at most. [`Rounds`] runs one check at a time, and
/// the long idle sends one collect, so the room is never full outside a test that holds the thread.
const JOBS: usize = 4;

/// One message to the check thread.
enum Job {
    /// Check the process, and send what was found to this sender.
    Check(crossbeam_channel::Sender<Checked>),
    /// Give back the pages frees on other threads left empty on this thread's heap.
    Collect,
    /// Say so on the first sender, then wait until the second one is dropped ([`HOLD`]).
    Hold(
        crossbeam_channel::Sender<()>,
        crossbeam_channel::Receiver<()>,
    ),
}

impl Checker {
    /// Starts the thread, which checks `process` once per check it is sent.
    fn start(process: Arc<Process>) -> std::io::Result<Self> {
        let (jobs, received) = crossbeam_channel::bounded::<Job>(JOBS);
        std::thread::Builder::new()
            .name("nvs-reload-check".to_owned())
            .spawn(move || {
                nvs_runtime::budget::run_then_release_pooled_blocks(|| {
                    for job in received {
                        let reply = match job {
                            Job::Check(reply) => reply,
                            Job::Collect => {
                                nvs_host::quiet::collect_here();
                                continue;
                            }
                            Job::Hold(held, until) => {
                                let _ = held.send(());
                                let _ = until.recv();
                                continue;
                            }
                        };
                        // A panic in a check is that check's failure, and the thread goes on.
                        let checked =
                            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                                check(&process)
                            }))
                            .unwrap_or(Checked::Line(PANICKED));
                        drop(reply.send(checked));
                    }
                });
            })?;
        let collects = jobs.clone();
        // The wake runs under a lock, so it never waits for room. Where there is none, a collect
        // or a check is already on its way, and each of them collects this thread's heap.
        let _collects = nvs_host::quiet::on_collect(move || drop(collects.try_send(Job::Collect)));
        Ok(Self { jobs, _collects })
    }

    /// Runs one check on the thread and returns what it found. A thread that is gone replies
    /// [`PANICKED`].
    fn check(&self) -> Checked {
        let (reply, received) = crossbeam_channel::unbounded();
        if self.jobs.send(Job::Check(reply)).is_err() {
            return Checked::Line(PANICKED);
        }
        received.recv().unwrap_or(Checked::Line(PANICKED))
    }

    /// Holds the thread until the sender returned is dropped, or `None` where the thread is gone.
    /// It returns once the thread is held, so every check sent after it waits.
    fn hold(&self) -> Option<crossbeam_channel::Sender<()>> {
        let (held, is_held) = crossbeam_channel::unbounded();
        let (release, until) = crossbeam_channel::unbounded();
        self.jobs.send(Job::Hold(held, until)).ok()?;
        is_held.recv().ok()?;
        Some(release)
    }
}

/// What one check found, before it is a reply line.
#[derive(Debug)]
enum Checked {
    /// A fixed reply: [`STOPPING`] or [`PANICKED`].
    Line(&'static str),
    /// The configuration, then each loaded program that moved.
    Ran {
        configured: Configured,
        programs: Vec<Rechecked>,
    },
}

/// A check's result that [`Rounds::shared`] can carry past a stopped check.
trait Carried: Sized {
    /// The result of a check that panicked.
    fn panicked() -> Self;
    /// This check's result with what the check `stopped` before it changed and this one did not
    /// report again.
    #[must_use]
    fn after(self, stopped: Self) -> Self;
    /// The reply line.
    fn line(self) -> Arc<str>;
}

impl Carried for Checked {
    fn panicked() -> Self {
        Self::Line(PANICKED)
    }

    /// A stopped check may have swapped a program or applied a configuration already, and the
    /// next check then finds nothing new there. So the reply that ends the chain counts each
    /// such swap and keeps the applied configuration. Where both checks report a program, or
    /// the later one changed or refused the configuration, the later one is the reply.
    fn after(self, stopped: Self) -> Self {
        let (configured, mut programs, before, earlier) = match (self, stopped) {
            (
                Self::Ran {
                    configured,
                    programs,
                },
                Self::Ran {
                    configured: before,
                    programs: earlier,
                },
            ) => (configured, programs, before, earlier),
            // A fixed reply on either side carries nothing: the later result is the reply.
            (later, _) => return later,
        };
        let configured = match (configured, before) {
            (Configured::Unchanged, applied @ Configured::Applied { .. }) => applied,
            (Configured::Applied { mut restart }, Configured::Applied { restart: earlier }) => {
                for key in earlier {
                    if !restart.contains(&key) {
                        restart.push(key);
                    }
                }
                Configured::Applied { restart }
            }
            (later, _) => later,
        };
        for program in earlier {
            if let Rechecked::Swapped { entry, .. } = &program
                && !programs.iter().any(|later| entry_of(later) == entry)
            {
                programs.push(program);
            }
        }
        Self::Ran {
            configured,
            programs,
        }
    }

    fn line(self) -> Arc<str> {
        match self {
            Self::Line(line) => Arc::from(line),
            Self::Ran {
                configured,
                programs,
            } => Arc::from(reply(&configured, &programs)),
        }
    }
}

/// The entry file a program's result names.
fn entry_of(program: &Rechecked) -> &PathBuf {
    match program {
        Rechecked::Swapped { entry, .. } | Rechecked::Failed { entry, .. } => entry,
    }
}

/// One reload: the configuration, then every loaded program. A process that is draining replies
/// [`STOPPING`].
fn check(process: &Process) -> Checked {
    let Some(configured) = process.reload_now() else {
        return Checked::Line(STOPPING);
    };
    let programs = process.compiler().revalidate_now();
    let swapped = programs
        .iter()
        .filter(|program| matches!(program, Rechecked::Swapped { .. }))
        .count();
    process.reloaded(&configured, swapped, programs.len() - swapped);
    Checked::Ran {
        configured,
        programs,
    }
}

/// The reply line of one reload, ending in a newline.
fn reply(configured: &Configured, programs: &[Rechecked]) -> String {
    let mut refusals = Vec::new();
    let (config, restart) = match configured {
        Configured::Unchanged => ("unchanged", &[][..]),
        Configured::Applied { restart } => ("applied", &restart[..]),
        Configured::Refused { message, at } => {
            refusals.push(refusal("configuration", None, message, at.as_ref()));
            ("refused", &[][..])
        }
    };
    let mut swapped = 0_usize;
    let mut failed = 0_usize;
    for program in programs {
        match program {
            Rechecked::Swapped { .. } => swapped += 1,
            Rechecked::Failed {
                entry,
                message,
                first,
            } => {
                failed += 1;
                refusals.push(refusal("program", Some(entry), message, first.as_ref()));
            }
        }
    }
    let mut line = serde_json::json!({
        "config": config,
        "restart": restart,
        "programs": swapped,
        "failed": failed,
        "refusals": refusals,
    })
    .to_string();
    line.push('\n');
    line
}

/// One refusal of the reply. A program's error with no place in a file names its entry file.
fn refusal(
    kind: &str,
    entry: Option<&PathBuf>,
    message: &str,
    at: Option<&crate::Located>,
) -> serde_json::Value {
    let entry = entry.map(|path| path.display().to_string());
    let placed = at.filter(|at| !at.file.is_empty());
    serde_json::json!({
        "kind": kind,
        "entry": entry,
        "file": placed.map_or_else(|| entry.clone(), |at| Some(at.file.clone())),
        "line": placed.map(|at| at.line),
        "message": at.map_or(message, |at| at.message.as_str()),
    })
}

/// The reloads' checks, numbered, so a reload is answered only by a check that began after it
/// arrived and every reload waiting for the next check shares it.
#[derive(Default)]
struct Rounds {
    state: Mutex<Round>,
    finished: Condvar,
}

/// Where the checks stand.
#[derive(Default)]
struct Round {
    /// The number of the last check that began.
    started: u64,
    /// Whether that check is still running.
    running: bool,
    /// The number of the last check that ended, and its reply.
    finished: u64,
    reply: Arc<str>,
    /// How many reloads wait for a check to end.
    waiting: usize,
    /// How many reloads have arrived, ever. A check during which it moved is stopped.
    arrived: u64,
}

impl Rounds {
    /// The reply of the first check that begins after this call and runs to its end: `run` on
    /// this thread, where no check is running and nobody began that one yet, and otherwise the
    /// reply of the check this call waits for. A later check's reply also began after this call,
    /// so it answers too. A check that panics replies [`PANICKED`].
    ///
    /// A reload that arrives while a check runs first calls `stop`, its own look at the disk: a
    /// compile of that check that read a disk which moved since stops at its next unit, and a
    /// compile of the disk the look sees goes on. `run` then runs again as the next check, which
    /// joins what the first one compiled. Every reload waiting, the one that started it
    /// included, takes the reply of the check that ends. That reply carries what each earlier
    /// check changed and the next did not report again ([`Carried::after`]): an earlier check may
    /// have swapped a program already, and the next check then finds nothing new there.
    fn shared<T: Carried>(&self, stop: impl Fn(), run: impl Fn() -> T) -> Arc<str> {
        let mut round = self.state.lock();
        round.arrived += 1;
        let mine = round.started + 1;
        if round.running {
            // Outside the lock: the look `stat`s every loaded file.
            drop(round);
            stop();
            round = self.state.lock();
        }
        loop {
            if round.finished >= mine {
                return round.reply.clone();
            }
            if !round.running && round.started < mine {
                round.running = true;
                let mut number = mine;
                let mut stopped: Option<T> = None;
                loop {
                    round.started = number;
                    let seen = round.arrived;
                    drop(round);
                    // A panic in a check is that check's failure, replied as one, and ends no
                    // waiter.
                    let checked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(&run))
                        .unwrap_or_else(|_| T::panicked());
                    let checked = match stopped.take() {
                        Some(stopped) => checked.after(stopped),
                        None => checked,
                    };
                    round = self.state.lock();
                    if round.arrived != seen {
                        // Every reload that arrived meanwhile waits for a number above this
                        // check's, and the next check takes it.
                        number = round.started + 1;
                        stopped = Some(checked);
                        continue;
                    }
                    let reply = checked.line();
                    round.running = false;
                    round.finished = number;
                    round.reply.clone_from(&reply);
                    drop(round);
                    self.finished.notify_all();
                    return reply;
                }
            }
            round.waiting += 1;
            self.finished.wait(&mut round);
            round.waiting -= 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A test's check replies a line, and a stopped check's line reaches nobody.
    impl Carried for String {
        fn panicked() -> Self {
            PANICKED.to_owned()
        }

        fn after(self, _stopped: Self) -> Self {
            self
        }

        fn line(self) -> Arc<str> {
            Arc::from(self)
        }
    }

    fn swapped(entry: &str) -> Rechecked {
        Rechecked::Swapped {
            files: nvs_diagnostics::work::FileWork::default(),
            placed_files: 1,
            entry: PathBuf::from(entry),
            program: nvs_config::cache::Digest::from_bytes([1; 32]),
            checked: 1,
            lowered: 3,
            emitted: 3,
            compiled: 1,
            reused: 0,
            descriptors: 0,
            placed: 4096,
            code: 4096,
            shared: 0,
            written: 1,
            probed: 0,
            held: 0,
            units: 1,
            traces: 1,
            traced: 0,
            interner: 0,
            settled: 0,
            rebuilds: 0,
            editing: 0,
        }
    }

    /// A stopped check that swapped a program leaves nothing new for the next check there, so
    /// the reply that ends the chain counts that swap, and keeps the configuration it applied.
    #[test]
    fn the_reply_that_ends_a_chain_counts_what_a_stopped_check_swapped() {
        let stopped = Checked::Ran {
            configured: Configured::Applied {
                restart: vec!["server.workers".to_owned()],
            },
            programs: vec![swapped("a.nvs"), swapped("b.nvs")],
        };
        let next = Checked::Ran {
            configured: Configured::Unchanged,
            programs: vec![Rechecked::Failed {
                entry: PathBuf::from("b.nvs"),
                message: "`b.nvs` could not be compiled".to_owned(),
                first: None,
            }],
        };
        let line = next.after(stopped).line();
        let doc: serde_json::Value = serde_json::from_str(&line).expect("the reply is JSON");
        assert_eq!(doc["config"], "applied", "{doc}");
        assert_eq!(doc["restart"][0], "server.workers", "{doc}");
        assert_eq!(
            doc["programs"], 1,
            "a.nvs, swapped by the stopped check: {doc}"
        );
        assert_eq!(doc["failed"], 1, "b.nvs, as the next check found it: {doc}");
        let stopping = Checked::Line(STOPPING).after(Checked::Ran {
            configured: Configured::Unchanged,
            programs: vec![swapped("a.nvs")],
        });
        assert_eq!(&*stopping.line(), STOPPING);
    }

    #[test]
    fn a_request_is_one_line_of_at_most_line_bytes() {
        let read = |bytes: &[u8]| read_line(&mut &bytes[..]);
        assert_eq!(read(b"reload 1\n").as_deref(), Some(REQUEST));
        assert_eq!(read(b"reload 1"), None, "no newline before the end");
        assert_eq!(read(b"reload 1\nmore"), None, "bytes after the line");
        assert_eq!(read(&[b'x'; LINE + 10]), None, "longer than the line");
    }

    /// Two `heap 1` lines at once both end: one reads, and the other is told that it cannot.
    /// A reading that starts after the other one ended reads too.
    #[test]
    fn two_heap_readings_at_once_never_wait_for_each_other() {
        let shared = Arc::new((AtomicUsize::new(0), Mutex::new(Vec::new())));
        let (ended, results) = crossbeam_channel::unbounded();
        let both = Arc::new(std::sync::Barrier::new(3));
        for _ in 0..2 {
            let thread = {
                let (shared, both, ended) = (Arc::clone(&shared), Arc::clone(&both), ended.clone());
                std::thread::spawn(move || {
                    both.wait();
                    let read = read_alone(&shared.0, &shared.1, || ());
                    ended.send(read.is_some()).expect("the test waits");
                })
            };
            shared.1.lock().push(thread);
        }
        // Both handles are in the list before either thread looks at it.
        both.wait();
        let next = || {
            results
                .recv_timeout(Duration::from_secs(60))
                .expect("a reading that waits for the other one never ends")
        };
        let (first, second) = (next(), next());
        assert!(first || second, "one of the two reads");
        assert_eq!(shared.0.load(Ordering::Acquire), 0, "the slot is free");
    }

    /// A reload that arrives while a check runs first takes its own look, which stops each
    /// compile of a disk that moved, because the check may have read the files before the
    /// caller wrote them. The next check starts once the first ends, and every reload replies
    /// from it, the one whose check ran first included. The first check's reply reaches nobody.
    #[test]
    fn reloads_that_arrive_during_a_check_look_first_and_share_the_next_one() {
        let rounds = Arc::new(Rounds::default());
        let looks = Arc::new(AtomicUsize::new(0));
        let (began, first_running) = crossbeam_channel::unbounded();
        let (release, hold) = crossbeam_channel::unbounded::<()>();
        let checks = Arc::new(AtomicUsize::new(0));
        let first = {
            let rounds = Arc::clone(&rounds);
            let checks = Arc::clone(&checks);
            std::thread::spawn(move || {
                rounds.shared(
                    || panic!("no check runs before the first"),
                    || {
                        if checks.fetch_add(1, Ordering::SeqCst) == 0 {
                            began.send(()).expect("the test waits");
                            hold.recv().expect("the test releases the check");
                            "stopped".to_owned()
                        } else {
                            "next".to_owned()
                        }
                    },
                )
            })
        };
        first_running.recv().expect("the first check began");
        let waiters: Vec<_> = (0..3)
            .map(|_| {
                let rounds = Arc::clone(&rounds);
                let checks = Arc::clone(&checks);
                let looks = Arc::clone(&looks);
                std::thread::spawn(move || {
                    rounds.shared(
                        || {
                            looks.fetch_add(1, Ordering::SeqCst);
                        },
                        || {
                            checks.fetch_add(1, Ordering::SeqCst);
                            "next".to_owned()
                        },
                    )
                })
            })
            .collect();
        // The test waits on the round's state, not on time, until all three wait behind the
        // running check.
        while rounds.state.lock().waiting < 3 {
            std::thread::yield_now();
        }
        release.send(()).expect("the first check waits");
        let replies: Vec<String> = std::iter::once(first)
            .chain(waiters)
            .map(|reload| reload.join().expect("no panic").to_string())
            .collect();
        assert_eq!(
            replies, ["next"; 4],
            "a reload replied from the check that began before it"
        );
        assert_eq!(
            looks.load(Ordering::SeqCst),
            3,
            "each reload that arrived during the check took its own look"
        );
        assert_eq!(
            checks.load(Ordering::SeqCst),
            2,
            "one check ran first and the four reloads shared the next one"
        );
    }

    /// A check that panics replies as a refused server, and the next check runs as usual.
    #[test]
    fn a_check_that_panics_is_a_reply() {
        let rounds = Rounds::default();
        let reply = rounds.shared(|| (), || -> String { panic!("a check failed") });
        let doc: serde_json::Value = serde_json::from_str(&reply).expect("the reply is JSON");
        assert_eq!(doc["config"], "error");
        assert_eq!(doc["refusals"][0]["kind"], "server");
        assert_eq!(&*rounds.shared(|| (), || "next".to_owned()), "next");
        let stopping: serde_json::Value = serde_json::from_str(STOPPING).expect("JSON");
        assert_eq!(stopping["stopping"], true);
    }

    #[test]
    fn a_reply_counts_swaps_and_failures_and_names_each_refusal() {
        let line = reply(
            &Configured::Applied {
                restart: vec!["server.workers".to_owned()],
            },
            &[
                Rechecked::Swapped {
                    files: nvs_diagnostics::work::FileWork::default(),
                    placed_files: 1,
                    entry: PathBuf::from("a.nvs"),
                    program: nvs_config::cache::Digest::from_bytes([1; 32]),
                    checked: 1,
                    lowered: 3,
                    emitted: 3,
                    compiled: 1,
                    reused: 2,
                    descriptors: 0,
                    placed: 4096,
                    code: 4096,
                    shared: 0,
                    written: 1,
                    probed: 0,
                    held: 0,
                    units: 1,
                    traces: 1,
                    traced: 0,
                    interner: 0,
                    settled: 0,
                    rebuilds: 0,
                    editing: 0,
                },
                Rechecked::Failed {
                    entry: PathBuf::from("b.nvs"),
                    message: "`b.nvs` could not be compiled; see the errors above".to_owned(),
                    first: Some(crate::Located {
                        file: "lib.nvs".to_owned(),
                        line: 3,
                        message: "unexpected `;`".to_owned(),
                    }),
                },
            ],
        );
        assert!(line.ends_with('\n') && line.matches('\n').count() == 1);
        let doc: serde_json::Value = serde_json::from_str(&line).expect("the reply is JSON");
        assert_eq!(doc["config"], "applied");
        assert_eq!(doc["restart"][0], "server.workers");
        assert_eq!(doc["programs"], 1);
        assert_eq!(doc["failed"], 1);
        let refusal = &doc["refusals"][0];
        assert_eq!(refusal["kind"], "program");
        assert_eq!(refusal["entry"], "b.nvs");
        assert_eq!(refusal["file"], "lib.nvs");
        assert_eq!(refusal["line"], 3);
        assert_eq!(refusal["message"], "unexpected `;`");
    }
}
