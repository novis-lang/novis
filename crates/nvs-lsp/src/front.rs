//! `nvs lsp`'s front: the process the editor starts, which runs the analysis
//! in a child of the same binary and can replace that child
//! (`rule:ide/the-analysis-runs-in-a-child-the-front-replaces`).
//!
//! The front owns the editor's standard input and output. The child is
//! `nvs lsp --analysis --generation <n>`, started from
//! [`std::env::current_exe`], so it is always the same build as the front. The
//! child's standard input and output are pipes to the front, and its standard
//! error is the front's, so a panic message still reaches the editor's log.
//!
//! **Threads.** One thread reads the editor's messages and one reads each
//! child's. Both send what they read to this thread, which does every write:
//! to the child's standard input and to the editor's standard output
//! (`rule:ide/stdout-belongs-to-the-protocol`). A message is forwarded as the
//! bytes it arrived as ([`wire`]). The front reads only its `id`, its `method`
//! and a progress token.
//!
//! **A replacement.** [`Front::replace`] closes the child's standard input.
//! The child sees its channel close at its next stop point and ends. The front
//! kills a child still running [`KILL_AFTER`] after it closed the input,
//! whether or not its standard output has ended. Then it ends every progress the
//! child began, answers every request still waiting with `ContentModified`,
//! starts the next generation and sends it [`Mirror::replay`]. The answer to the
//! replayed `initialize` is dropped, because the editor already has one from
//! the same build. A message from the editor while this happens waits in a
//! queue, in order, and goes to the new child after the replay. Only one child
//! runs at a time.
//!
//! **When it replaces the child.** Three triggers, and nothing else:
//!
//! - **The long idle after editor work.** The child sends
//!   [`child::LONG_IDLE`] after its own long idle. The front replaces it only
//!   when the editor sent work since this child's replay ended
//!   ([`Front::editor_work`]). Otherwise every child would start the next one
//!   10 minutes later.
//! - **Over the ceiling at rest.** The child sends [`child::OVER_CEILING`]. The
//!   front replaces it once no request is in flight, and at most
//!   [`CEILINGS_PER_HOUR`] times in an hour. A third one in the hour is logged
//!   as an error instead, because a project whose resting memory really is
//!   that large would be replaced in a loop.
//! - **A crash.** The child ended with no `exit` from the editor. The front
//!   starts the next one at once. After [`CRASHES`] crashes within
//!   [`CRASH_WINDOW`], it starts none until the editor sends an edit
//!   ([`STARTS`]) while the window has room, because the input that crashes
//!   the analysis is usually still open. An edit in a full window changes
//!   only the mirror. Until a child starts, every request gets
//!   `RequestFailed`.
//!
//! **What stops it.** A child that cannot be started stops the front as a
//! full crash window does, and fills that window. A child whose first message
//! is not [`child::BUILD`] with the front's own build stamp is another build,
//! because the binary was replaced: the front drops all it sends, ends it,
//! asks the editor for a restart, and starts no child again. The front itself
//! ends with a failure on a message over [`wire::CAP`].
//!
//! Every replacement sends the editor one `window/logMessage`: the reason, the
//! ended child's last live heap at rest, the new generation and its process
//! id. When the editor's `initialize` asked for `count.work`, the front also
//! logs its own live heap once it is at rest after the replacement
//! ([`AT_REST`]), so a test and `bun nv lsp-start` read both processes.
//!
//! **What the front answers itself.** A child's `client/registerCapability`
//! whose ids the editor accepted already gets a success answer from the front,
//! because an editor fails a second registration with the same id. The
//! editor's answer to a request an ended child sent is dropped.
//!
//! **What it costs.** One more process and one more pipe hop each way. The
//! front's heap is the mirror and the queue of a replacement, both O(open
//! documents), and nothing that grows with the work.

pub(crate) mod child;
pub(crate) mod mirror;
pub(crate) mod wire;

pub use self::child::TEST_CHILD;

use std::collections::{HashMap, HashSet, VecDeque};
use std::io::{self, BufReader, BufWriter};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, RecvTimeoutError, Sender};
use serde_json::json;

use self::mirror::{Mirror, Registration, message};
use self::wire::{Header, Id, Kind};
use crate::server::ServerError;

/// How long after it closed a child's standard input the front kills the child
/// if it has not ended. The pipe is the first way a child ends, and this is the
/// second. The deadline starts when the front closes the input, so a child
/// that runs on with its output open is ended too.
const KILL_AFTER: Duration = Duration::from_secs(2);

/// The notification that replaces the child now. A test hook, honoured only in
/// a debug build.
const TEST_REPLACE: &str = "nvs/test/replace";

/// The notification that empties the crash window, as if [`CRASH_WINDOW`] had
/// passed since the last crash. A test hook, honoured only in a debug build.
const TEST_WINDOW: &str = "nvs/test/windowPassed";

/// `ContentModified`, the answer to a request a child ended before answering.
const CONTENT_MODIFIED: i64 = -32801;

/// `RequestFailed`, the answer to a request while no child runs.
const REQUEST_FAILED: i64 = -32803;

/// How many ceiling replacements the front does in [`CEILING_WINDOW`].
const CEILINGS_PER_HOUR: usize = 2;

/// The window [`CEILINGS_PER_HOUR`] counts in.
const CEILING_WINDOW: Duration = Duration::from_secs(60 * 60);

/// How many crashes within [`CRASH_WINDOW`] stop the front starting children
/// until the next edit.
const CRASHES: usize = 3;

/// The window [`CRASHES`] counts in.
const CRASH_WINDOW: Duration = Duration::from_secs(3 * 60);

/// The editor's notifications that start a child after [`CRASHES`] crashes.
const STARTS: [&str; 3] = [
    "textDocument/didChange",
    "textDocument/didSave",
    "workspace/didChangeWatchedFiles",
];

/// The editor's messages that are not work: the start, and the idle clock a
/// test moves.
const NOT_WORK: [&str; 3] = ["initialize", "initialized", crate::server::IDLE];

/// How the line starts that the front logs with its own live heap, once at
/// rest after each replacement, when the editor asked for `count.work`
/// (`Front::rest`). `<bytes>; generation <n>` follows.
pub const AT_REST: &str = "nvs lsp front at rest; live ";

/// What the editor is told when the front stopped starting children.
const STOPPED: &str = "The Novis analysis stopped because it failed 3 times in 3 minutes. \
                       An edit starts it again once 3 minutes have passed since the first \
                       failure.";

/// What the editor is told when a child is another build than the front.
const UPDATED: &str = "The `nvs` program was updated while the editor was open. \
                       Restart the language server to use the new version.";

/// What a reader thread sends the front.
enum Event {
    /// The editor sent this message.
    Editor(Vec<u8>),
    /// The editor's standard input ended.
    EditorEnded,
    /// The editor sent a message the front does not read, for this reason.
    /// The front ends with a failure.
    EditorFailed(String),
    /// The child of this generation sent this message.
    Child(u64, Vec<u8>),
    /// The standard output of the child of this generation ended.
    ChildEnded(u64),
}

/// Why the front replaces its child.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reason {
    /// The test hook asked for it.
    Test,
    /// The child ended with no `exit` from the editor.
    Crash,
    /// The child's long idle came after editor work.
    LongIdle,
    /// The child's live heap at rest went over `ceiling` bytes.
    OverCeiling { ceiling: u64 },
    /// The editor sent an edit while no child ran.
    Edit,
}

impl Reason {
    fn describe(self) -> String {
        match self {
            Self::Test => "a test asked for it".to_owned(),
            Self::Crash => "the analysis process ended unexpectedly".to_owned(),
            Self::LongIdle => "it was idle for 10 minutes after editor work".to_owned(),
            Self::OverCeiling { ceiling } => {
                format!("its memory at rest went over its limit of {ceiling} bytes")
            }
            Self::Edit => "an edit came after the analysis had stopped".to_owned(),
        }
    }
}

/// The child that runs now.
struct Running {
    /// The process. `None` when it could not be started.
    process: Option<Child>,
    /// Its standard input. `None` once the front closed it.
    stdin: Option<BufWriter<ChildStdin>>,
    generation: u64,
    /// Whether the process ended and was waited for.
    ended: bool,
    /// Its live heap at its last rest, as it reported it.
    live: Option<u64>,
    /// When the front closed its standard input.
    closed: Option<Instant>,
    /// What its first message said about its build.
    build: Build,
}

/// What a child's first message, [`child::BUILD`], said.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Build {
    /// It has not arrived.
    Unread,
    /// The child is the front's build.
    Same,
    /// The child is another build. Every message it sends is dropped.
    Other,
}

impl Running {
    /// The place of a child of `generation` that could not be started.
    fn none(generation: u64) -> Self {
        Self {
            process: None,
            stdin: None,
            generation,
            ended: true,
            live: None,
            closed: None,
            build: Build::Other,
        }
    }

    /// Closes the child's standard input, and starts [`KILL_AFTER`].
    fn close_input(&mut self) {
        self.stdin = None;
        if self.closed.is_none() {
            self.closed = Some(Instant::now());
        }
    }

    /// When the front kills the child: [`KILL_AFTER`] after it closed its
    /// input, while it has not ended.
    fn deadline(&self) -> Option<Instant> {
        if self.ended {
            return None;
        }
        self.closed.map(|at| at + KILL_AFTER)
    }

    /// Kills the child and waits for it.
    fn kill(&mut self) {
        if let Some(process) = self.process.as_mut() {
            let _ = process.kill();
            let _ = process.wait();
        }
        self.ended = true;
    }
}

/// What the front is doing with its child.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    /// The child runs and gets every message.
    Running,
    /// The front closed the child's input for this reason and waits for it to
    /// end. The editor's messages wait in the queue.
    Ending(Reason),
    /// The editor sent `exit`, or its input ended. The front ends once the
    /// child has.
    Exiting,
    /// The child crashed [`CRASHES`] times within [`CRASH_WINDOW`], could not
    /// start, or was another build. No child runs until the editor sends an
    /// edit ([`STARTS`]) while the crash window has room, and never after
    /// another build.
    Stopped,
}

/// The front's whole state. Only the front's thread touches it.
struct Front {
    events: Sender<Event>,
    out: BufWriter<io::Stdout>,
    child: Running,
    state: State,
    mirror: Mirror,
    /// The editor's requests the running child has not answered.
    in_flight: HashSet<Id>,
    /// The child's requests the editor has not answered, by the generation of
    /// the child that sent each.
    asked: HashMap<Id, u64>,
    /// The front's own requests to the editor, whose answers are dropped.
    own: HashSet<Id>,
    /// The id of the replayed `initialize`, whose answer is dropped.
    swallow: Option<Id>,
    /// Whether the first child's `initialize` answer was read.
    answered: bool,
    /// The editor's messages that wait for a replacement to finish.
    queue: VecDeque<Vec<u8>>,
    /// A planned replacement that waits until no request is in flight.
    planned: Option<Reason>,
    /// Whether the editor sent `shutdown`. No replacement starts after it.
    shutdown: bool,
    /// Whether the editor sent work since the running child's replay ended,
    /// or since the first child started.
    editor_work: bool,
    /// When each ceiling replacement within [`CEILING_WINDOW`] was decided.
    ceilings: VecDeque<Instant>,
    /// When each crash within [`CRASH_WINDOW`] happened.
    crashes: VecDeque<Instant>,
    /// Whether the front logs its own live heap once it is at rest after a
    /// replacement ([`Self::rest`]).
    heap_due: bool,
    /// Whether the running child came to rest since it started.
    child_rested: bool,
    /// When a child last could not be started. It fills the crash window.
    failed: Option<Instant>,
    /// The front's own build stamp, read when it started.
    stamp: Option<String>,
    /// Whether a child was another build. No child starts after it.
    updated: bool,
    /// Why the front is [`State::Stopped`], as a request is told.
    stopped: String,
}

/// Runs `nvs lsp`'s front on this process's standard input and output until
/// the editor sends `exit` or its input ends.
///
/// # Errors
///
/// When the editor's output fails, or the editor sends a message over
/// [`wire::CAP`].
pub fn run() -> Result<(), ServerError> {
    // Read before anything else, so a binary replaced from here on is another
    // build.
    let stamp = child::stamp();
    park_once();
    let (events, received) = crossbeam_channel::unbounded();
    let editor = events.clone();
    std::thread::Builder::new()
        .name("nvs-lsp-front-editor".to_owned())
        .spawn(move || read_editor(&editor))?;
    let (child, failure) = match spawn(1, &events) {
        Ok(child) => (child, None),
        Err(error) => (Running::none(1), Some(error)),
    };
    let mut front = Front {
        events,
        out: BufWriter::new(io::stdout()),
        child,
        state: State::Running,
        mirror: Mirror::default(),
        in_flight: HashSet::new(),
        asked: HashMap::new(),
        own: HashSet::new(),
        swallow: None,
        answered: false,
        queue: VecDeque::new(),
        planned: None,
        shutdown: false,
        editor_work: false,
        ceilings: VecDeque::new(),
        crashes: VecDeque::new(),
        heap_due: false,
        child_rested: false,
        failed: None,
        stamp,
        updated: false,
        stopped: STOPPED.to_owned(),
    };
    if let Some(error) = failure {
        front.start_failed(&error)?;
    }
    front.serve(&received)
}

/// Parks this thread once, for no time, so `parking_lot` makes its
/// process-wide state now: its table of parked threads, and on Windows the
/// parker backend. Both are made once, by the first thread that waits on a
/// contended lock, and never freed. Without this, the first contention on the
/// channel's waker lock makes them, in whichever replacement it falls, and the
/// front's live heap steps once by their size between two rests
/// (`the_front_grows_nothing_over_ten_replacements`). **What it spends:**
/// nothing more than the first contention would, made at start.
fn park_once() {
    let lock = parking_lot::Mutex::new(());
    let mut guard = lock.lock();
    let _ = parking_lot::Condvar::new().wait_for(&mut guard, Duration::ZERO);
}

/// Reads the editor's messages until its input ends, or until a message the
/// front does not read.
fn read_editor(events: &Sender<Event>) {
    let mut input = BufReader::new(io::stdin().lock());
    loop {
        match wire::read(&mut input) {
            Ok(Some(body)) => {
                if events.send(Event::Editor(body)).is_err() {
                    return;
                }
            }
            Ok(None) => break,
            Err(error) => {
                if let Some(too_long) = wire::too_long(&error) {
                    let _ = events.send(Event::EditorFailed(too_long.to_string()));
                    return;
                }
                break;
            }
        }
    }
    let _ = events.send(Event::EditorEnded);
}

/// Starts the child of `generation`, and the thread that reads its output.
fn spawn(generation: u64, events: &Sender<Event>) -> Result<Running, ServerError> {
    if child::Hook::of(generation) == Some(child::Hook::CannotStart) {
        return Err("the test hook `cannot-start` stops this start".into());
    }
    let mut command = Command::new(std::env::current_exe()?);
    // The child keeps its records in the data folder this process resolved,
    // so a replacement reads back what the ended child saved.
    if let Some(folder) = nvs_config::data::current() {
        command.arg("--data").arg(folder.root());
    }
    command
        .args(["lsp", "--analysis", "--generation", &generation.to_string()])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        // `CREATE_NO_WINDOW`: an editor runs the front with no console, and
        // the child must not open one.
        command.creation_flags(0x0800_0000);
    }
    let mut process = command.spawn()?;
    let stdin = process.stdin.take().map(BufWriter::new);
    let stdout = process
        .stdout
        .take()
        .ok_or("the analysis process has no standard output")?;
    let events = events.clone();
    std::thread::Builder::new()
        // One name for every generation, so the thread's name takes the same
        // bytes in each and the front's heap compares across replacements.
        .name("nvs-lsp-front-child".to_owned())
        .spawn(move || {
            let mut input = BufReader::new(stdout);
            while let Ok(Some(body)) = wire::read(&mut input) {
                if events.send(Event::Child(generation, body)).is_err() {
                    return;
                }
            }
            // The buffer is freed before the front hears of the end, so the
            // front's heap at its next rest no longer has it.
            drop(input);
            let _ = events.send(Event::ChildEnded(generation));
        })?;
    Ok(Running {
        process: Some(process),
        stdin,
        generation,
        ended: false,
        live: None,
        closed: None,
        build: Build::Unread,
    })
}

impl Front {
    /// Handles every event until the front ends.
    fn serve(&mut self, events: &Receiver<Event>) -> Result<(), ServerError> {
        loop {
            let event = match self.child.deadline() {
                Some(at) => match events.recv_deadline(at) {
                    Ok(event) => Some(event),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => return Ok(()),
                },
                None => match events.recv() {
                    Ok(event) => Some(event),
                    Err(_) => return Ok(()),
                },
            };
            let Some(event) = event else {
                // The child still runs [`KILL_AFTER`] after its input closed.
                self.child.kill();
                if self.state != State::Exiting {
                    self.log(
                        "nvs lsp: the analysis process did not end 2 s after its input closed, \
                         so it was stopped.",
                    )?;
                }
                if self.child_ended()? {
                    return Ok(());
                }
                self.rest(events)?;
                continue;
            };
            match event {
                Event::Editor(body) => {
                    if matches!(self.state, State::Ending(_)) {
                        self.queue.push_back(body);
                    } else {
                        self.editor_sent(body)?;
                    }
                    if self.state == State::Exiting && self.child.ended {
                        return Ok(());
                    }
                }
                Event::EditorEnded => {
                    self.state = State::Exiting;
                    self.child.close_input();
                    if self.child.ended {
                        return Ok(());
                    }
                }
                Event::EditorFailed(reason) => {
                    self.child.close_input();
                    return Err(reason.into());
                }
                Event::Child(generation, body) if generation == self.child.generation => {
                    self.child_sent(&body)?;
                }
                Event::Child(..) => {}
                Event::ChildEnded(generation)
                    if generation == self.child.generation && !self.child.ended =>
                {
                    self.wait_child();
                    if self.child_ended()? {
                        return Ok(());
                    }
                }
                Event::ChildEnded(_) => {}
            }
            self.rest(events)?;
        }
    }

    /// Goes on after the running child ended, as the state says. `true` when
    /// the front ends.
    fn child_ended(&mut self) -> Result<bool, ServerError> {
        match self.state {
            State::Exiting => return Ok(true),
            State::Ending(reason) => self.start_next(reason)?,
            State::Running if self.shutdown => {
                // A child that ends between `shutdown` and `exit` is not
                // replaced. The front ends at `exit`.
                self.state = State::Exiting;
            }
            State::Running => self.crashed()?,
            State::Stopped => {}
        }
        Ok(false)
    }

    /// Logs [`AT_REST`] with the front's own live heap, once per replacement,
    /// when the editor asked for `count.work`. It waits until the front is at
    /// rest: the new child came to rest, no message waits, and no request or
    /// answer is outstanding in either direction. Then the front holds only
    /// what it keeps, so two of these lines compare to the byte.
    fn rest(&mut self, events: &Receiver<Event>) -> Result<(), ServerError> {
        if !self.heap_due
            || !self.child_rested
            || self.state != State::Running
            || !self.queue.is_empty()
            || !self.in_flight.is_empty()
            || !self.asked.is_empty()
            || !self.own.is_empty()
            || !events.is_empty()
        {
            return Ok(());
        }
        self.heap_due = false;
        crate::server::dump_blocks("front-blocks");
        let live = nvs_runtime::budget::process_live_bytes();
        self.log(&format!(
            "{AT_REST}{live}; generation {}",
            self.child.generation
        ))
    }

    /// Forwards one message from the editor to the child.
    fn editor_sent(&mut self, body: Vec<u8>) -> Result<(), ServerError> {
        let Ok(header) = Header::of(&body) else {
            self.send_child(&body);
            return Ok(());
        };
        if cfg!(debug_assertions) && header.kind() == Kind::Notification && header.is(TEST_REPLACE)
        {
            self.planned = Some(Reason::Test);
            return self.replace_when_quiet();
        }
        if cfg!(debug_assertions) && header.kind() == Kind::Notification && header.is(TEST_WINDOW) {
            self.crashes.clear();
            self.failed = None;
            return Ok(());
        }
        // While the crash window is full, an edit only changes the mirror,
        // and the next start replays it.
        if self.state == State::Stopped
            && header.kind() == Kind::Notification
            && STARTS.iter().any(|method| header.is(method))
            && !self.updated
            && self.room()
        {
            // The edit goes to the new child after the replay, as a message
            // that waited during a replacement does.
            self.queue.push_back(body);
            return self.start_next(Reason::Edit);
        }
        if header.kind() != Kind::Response && !NOT_WORK.iter().any(|method| header.is(method)) {
            self.editor_work = true;
        }
        self.mirror.editor_sent(&header, &body);
        match header.kind() {
            Kind::Request => {
                if header.is("shutdown") {
                    self.shutdown = true;
                }
                if self.state == State::Stopped {
                    return self.refuse(&header);
                }
                if let Some(id) = &header.id {
                    self.in_flight.insert(id.clone());
                }
            }
            Kind::Response => {
                let Some(id) = &header.id else {
                    return Ok(());
                };
                if self.own.remove(id) {
                    return Ok(());
                }
                // An answer to a request an ended child sent has nobody to
                // read it.
                match self.asked.remove(id) {
                    Some(generation) if generation == self.child.generation => {}
                    _ => return Ok(()),
                }
            }
            Kind::Notification => {
                if header.is("exit") {
                    self.state = State::Exiting;
                    self.send_child(&body);
                    self.child.close_input();
                    return Ok(());
                }
            }
        }
        self.send_child(&body);
        if header.kind() == Kind::Response {
            // The child's last open request may be the one a planned
            // replacement waited for.
            return self.replace_when_quiet();
        }
        Ok(())
    }

    /// Forwards one message from the running child to the editor, or answers
    /// it.
    fn child_sent(&mut self, body: &[u8]) -> Result<(), ServerError> {
        match self.child.build {
            Build::Unread => return self.first_sent(body),
            Build::Other => return Ok(()),
            Build::Same => {}
        }
        let Ok(header) = Header::of(body) else {
            return self.send_editor(body);
        };
        match header.kind() {
            Kind::Response => {
                let Some(id) = &header.id else {
                    return self.send_editor(body);
                };
                if !self.answered && self.mirror.initialize_id() == Some(id) {
                    self.answered = true;
                    self.mirror.initialize_answered(body);
                }
                if self.swallow.as_ref() == Some(id) {
                    self.swallow = None;
                    return Ok(());
                }
                self.in_flight.remove(id);
                self.send_editor(body)?;
                self.replace_when_quiet()
            }
            Kind::Request => {
                if self.mirror.child_sent(&header, body) == Registration::Answer {
                    if let Some(id) = &header.id {
                        let answer = message(&json!({"jsonrpc": "2.0", "id": id, "result": null}));
                        self.send_child(&answer);
                    }
                    return Ok(());
                }
                if let Some(id) = &header.id {
                    self.asked.insert(id.clone(), self.child.generation);
                }
                self.send_editor(body)
            }
            Kind::Notification if header.is(child::RESTED) => {
                self.child.live = live_of(body);
                self.child_rested = true;
                Ok(())
            }
            Kind::Notification if header.is(child::LONG_IDLE) => {
                self.child.live = live_of(body);
                self.long_idle()
            }
            Kind::Notification if header.is(child::OVER_CEILING) => {
                self.child.live = live_of(body);
                self.over_ceiling(body)
            }
            Kind::Notification => {
                self.mirror.child_sent(&header, body);
                self.send_editor(body)
            }
        }
    }

    /// The child's long idle ended: replace it when the editor sent work since
    /// it started, and keep it otherwise.
    fn long_idle(&mut self) -> Result<(), ServerError> {
        if !self.editor_work {
            return self.log(
                "nvs lsp: the analysis process was idle for 10 minutes and keeps running, \
                 because the editor sent no work since it started.",
            );
        }
        self.planned = Some(Reason::LongIdle);
        self.replace_when_quiet()
    }

    /// The child came to rest over its ceiling: replace it, unless it is the
    /// third time within [`CEILING_WINDOW`].
    fn over_ceiling(&mut self, body: &[u8]) -> Result<(), ServerError> {
        let ceiling = figure(body, "ceiling").unwrap_or(0);
        let now = Instant::now();
        while self
            .ceilings
            .front()
            .is_some_and(|at| now.duration_since(*at) >= CEILING_WINDOW)
        {
            self.ceilings.pop_front();
        }
        if self.ceilings.len() >= CEILINGS_PER_HOUR {
            let live = self.child.live.unwrap_or(0);
            return self.send_editor(&message(&json!({
                "jsonrpc": "2.0",
                "method": "window/logMessage",
                "params": {
                    "type": 1,
                    "message": format!(
                        "nvs lsp: the analysis process uses {live} bytes at rest. Its limit is \
                         {ceiling} bytes. It was replaced {CEILINGS_PER_HOUR} times in the last \
                         hour for this reason, so it is not replaced again."
                    ),
                },
            })));
        }
        self.ceilings.push_back(now);
        self.planned = Some(Reason::OverCeiling { ceiling });
        self.replace_when_quiet()
    }

    /// The running child ended with no `exit` from the editor: start the next
    /// one, or stop after [`CRASHES`] crashes within [`CRASH_WINDOW`].
    fn crashed(&mut self) -> Result<(), ServerError> {
        let now = Instant::now();
        self.forget_old_crashes(now);
        self.crashes.push_back(now);
        if self.crashes.len() < CRASHES {
            return self.start_next(Reason::Crash);
        }
        self.end_child_state()?;
        self.state = State::Stopped;
        STOPPED.clone_into(&mut self.stopped);
        self.log(&format!(
            "nvs lsp: the analysis process ended unexpectedly {CRASHES} times in 3 minutes, \
             so no new one starts until the next edit. {}",
            live_line(self.child.live)
        ))?;
        self.send_editor(&message(&json!({
            "jsonrpc": "2.0",
            "method": "window/showMessage",
            "params": { "type": 1, "message": STOPPED },
        })))
    }

    /// Answers a request from the editor while no child runs: `shutdown` with
    /// success, and every other one with `RequestFailed`.
    fn refuse(&mut self, header: &Header<'_>) -> Result<(), ServerError> {
        let Some(id) = &header.id else {
            return Ok(());
        };
        let answer = if header.is("shutdown") {
            json!({ "jsonrpc": "2.0", "id": id, "result": null })
        } else {
            json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": { "code": REQUEST_FAILED, "message": self.stopped },
            })
        };
        self.send_editor(&message(&answer))
    }

    /// Drops every crash older than [`CRASH_WINDOW`].
    fn forget_old_crashes(&mut self, now: Instant) {
        while self
            .crashes
            .front()
            .is_some_and(|at| now.duration_since(*at) >= CRASH_WINDOW)
        {
            self.crashes.pop_front();
        }
    }

    /// Whether the crash window has room for one more start: fewer than
    /// [`CRASHES`] crashes in it, and no failed start.
    fn room(&mut self) -> bool {
        let now = Instant::now();
        self.forget_old_crashes(now);
        self.crashes.len() < CRASHES
            && self
                .failed
                .is_none_or(|at| now.duration_since(at) >= CRASH_WINDOW)
    }

    /// Starts the planned replacement once no request is open in either
    /// direction: none from the editor in flight, and none the running child
    /// sent that the editor has not answered.
    fn replace_when_quiet(&mut self) -> Result<(), ServerError> {
        let generation = self.child.generation;
        if self.in_flight.is_empty()
            && !self.asked.values().any(|asker| *asker == generation)
            && self.state == State::Running
            && let Some(reason) = self.planned.take()
        {
            self.replace(reason);
        }
        Ok(())
    }

    /// Reads the running child's first message, which is its build stamp
    /// ([`child::BUILD`]). A child of another build is ended, and no child
    /// starts after it: the front does not speak to another build.
    fn first_sent(&mut self, body: &[u8]) -> Result<(), ServerError> {
        let stamp = Header::of(body)
            .ok()
            .filter(|header| header.kind() == Kind::Notification && header.is(child::BUILD))
            .and_then(|_| serde_json::from_slice::<serde_json::Value>(body).ok())
            .map(|value| value["params"]["stamp"].as_str().map(str::to_owned));
        if stamp.as_ref() == Some(&self.stamp) {
            self.child.build = Build::Same;
            return Ok(());
        }
        self.child.build = Build::Other;
        self.child.close_input();
        self.end_child_state()?;
        self.state = State::Stopped;
        self.updated = true;
        self.planned = None;
        UPDATED.clone_into(&mut self.stopped);
        self.log(
            "nvs lsp: the analysis process is another build of nvs than this one, so it was \
             stopped, and no new one starts.",
        )?;
        self.send_editor(&message(&json!({
            "jsonrpc": "2.0",
            "method": "window/showMessage",
            "params": { "type": 2, "message": UPDATED },
        })))
    }

    /// The child of the running generation could not be started: stop, tell
    /// the editor once it has sent `initialize`, and answer what waited.
    fn start_failed(&mut self, error: &ServerError) -> Result<(), ServerError> {
        self.failed = Some(Instant::now());
        self.state = State::Stopped;
        self.planned = None;
        self.stopped = format!(
            "The Novis analysis could not start: {error}. An edit tries again 3 minutes later."
        );
        // Before `initialize` the editor reads only its answer, which is
        // `self.stopped`.
        if self.mirror.initialize_id().is_some() {
            let text = format!("nvs lsp: {}", self.stopped);
            self.log(&text)?;
            let shown = message(&json!({
                "jsonrpc": "2.0",
                "method": "window/showMessage",
                "params": { "type": 1, "message": self.stopped },
            }));
            self.send_editor(&shown)?;
        }
        // The crash window is full, so an edit here only changes the mirror,
        // and a request is answered with `self.stopped`.
        while let Some(body) = self.queue.pop_front() {
            self.editor_sent(body)?;
        }
        Ok(())
    }

    /// Ends the running child for `reason`. The next one starts once its
    /// output has ended ([`Self::start_next`]).
    fn replace(&mut self, reason: Reason) {
        if self.shutdown {
            return;
        }
        self.state = State::Ending(reason);
        self.child.close_input();
    }

    /// Waits for the child whose output ended, and kills it if it has not
    /// ended by its deadline: [`KILL_AFTER`] after its input closed, or after
    /// now when the front did not close it.
    fn wait_child(&mut self) {
        self.child.close_input();
        self.child.ended = true;
        let deadline = self.child.closed.unwrap_or_else(Instant::now) + KILL_AFTER;
        let Some(process) = self.child.process.as_mut() else {
            return;
        };
        loop {
            match process.try_wait() {
                Ok(Some(_)) | Err(_) => return,
                Ok(None) if Instant::now() >= deadline => {
                    let _ = process.kill();
                    let _ = process.wait();
                    return;
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(5)),
            }
        }
    }

    /// Starts the next child after the last one ended for `reason`, replays
    /// the editor's state to it, and sends it the messages that waited.
    fn start_next(&mut self, reason: Reason) -> Result<(), ServerError> {
        self.end_child_state()?;
        let ended = live_line(self.child.live);
        let generation = self.child.generation + 1;
        match spawn(generation, &self.events) {
            Ok(child) => self.child = child,
            Err(error) => {
                self.child = Running::none(generation);
                return self.start_failed(&error);
            }
        }
        self.state = State::Running;
        self.planned = None;
        self.child_rested = false;
        self.heap_due = self.mirror.counting();
        self.swallow = self.mirror.initialize_id().cloned();
        for body in self.mirror.replay() {
            self.send_child(&body);
        }
        for (id, body) in self.mirror.refreshes(generation) {
            self.own.insert(id);
            self.send_editor(&body)?;
        }
        self.log(&format!(
            "nvs lsp: the analysis process was replaced, because {}. {ended} \
             It is generation {generation}. Its process id is {}.",
            reason.describe(),
            self.child.process.as_ref().map_or(0, Child::id)
        ))?;
        // What waited during the replacement came after the replay, and so
        // does every message from here on.
        self.editor_work = false;
        while let Some(body) = self.queue.pop_front() {
            if matches!(self.state, State::Ending(_)) {
                self.queue.push_front(body);
                break;
            }
            self.editor_sent(body)?;
        }
        Ok(())
    }

    /// Ends every progress the ended child began, and answers every request it
    /// did not answer with `ContentModified`.
    fn end_child_state(&mut self) -> Result<(), ServerError> {
        for end in self.mirror.end_progress() {
            self.send_editor(&end)?;
        }
        for id in std::mem::take(&mut self.in_flight) {
            let answer = message(&json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": {
                    "code": CONTENT_MODIFIED,
                    "message": "the analysis restarted before it answered this request",
                },
            }));
            self.send_editor(&answer)?;
        }
        Ok(())
    }

    /// Writes `body` to the child. A child whose input is closed or gone
    /// drops it, and its end arrives as [`Event::ChildEnded`].
    fn send_child(&mut self, body: &[u8]) {
        if let Some(stdin) = self.child.stdin.as_mut()
            && wire::write(stdin, body).is_err()
        {
            self.child.close_input();
        }
    }

    /// Writes `body` to the editor.
    fn send_editor(&mut self, body: &[u8]) -> Result<(), ServerError> {
        wire::write(&mut self.out, body)?;
        Ok(())
    }

    /// Sends the editor one `window/logMessage` at the `Log` level.
    fn log(&mut self, text: &str) -> Result<(), ServerError> {
        let body = message(&json!({
            "jsonrpc": "2.0",
            "method": "window/logMessage",
            "params": { "type": 4, "message": text },
        }));
        self.send_editor(&body)
    }
}

/// The `live` figure of a child's notification.
fn live_of(body: &[u8]) -> Option<u64> {
    figure(body, "live")
}

/// The whole number `params.<name>` of a child's notification.
fn figure(body: &[u8], name: &str) -> Option<u64> {
    let value: serde_json::Value = serde_json::from_slice(body).ok()?;
    value.get("params")?.get(name)?.as_u64()
}

/// The sentence of a replacement's log line about the ended child's heap.
fn live_line(live: Option<u64>) -> String {
    match live {
        Some(live) => format!("Its live heap was {live} bytes at its last rest."),
        None => "It had not come to rest, so its live heap was not measured.".to_owned(),
    }
}
