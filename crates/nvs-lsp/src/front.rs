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
//! The child sees its channel close at its next stop point and ends. Once its
//! standard output has ended, the front waits for the process, and kills it if
//! it has not ended within [`KILL_AFTER`]. Then it ends every progress the
//! child began, answers every request still waiting with `ContentModified`,
//! starts the next generation and sends it [`Mirror::replay`]. The answer to the
//! replayed `initialize` is dropped, because the editor already has one from
//! the same build. A message from the editor while this happens waits in a
//! queue, in order, and goes to the new child after the replay. Only one child
//! runs at a time.
//!
//! **What the front answers itself.** A child's `client/registerCapability`
//! whose ids the editor accepted already gets a success answer from the front,
//! because an editor fails a second registration with the same id. The
//! editor's answer to a request an ended child sent is dropped.
//!
//! **What it costs.** One more process and one more pipe hop each way. The
//! front's heap is the mirror and the queue of a replacement, both O(open
//! documents), and nothing that grows with the work.

pub(crate) mod mirror;
pub(crate) mod wire;

use std::collections::{HashMap, HashSet, VecDeque};
use std::io::{self, BufReader, BufWriter};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, Sender};
use serde_json::json;

use self::mirror::{Mirror, Registration, message};
use self::wire::{Header, Id, Kind};
use crate::server::ServerError;

/// How long the front waits for a child whose standard input it closed before
/// it kills the child. The pipe is the first way a child ends, and this is the
/// second.
const KILL_AFTER: Duration = Duration::from_secs(2);

/// The notification that replaces the child now. A test hook, honoured only in
/// a debug build.
const TEST_REPLACE: &str = "nvs/test/replace";

/// `ContentModified`, the answer to a request a child ended before answering.
const CONTENT_MODIFIED: i64 = -32801;

/// What a reader thread sends the front.
enum Event {
    /// The editor sent this message.
    Editor(Vec<u8>),
    /// The editor's standard input ended.
    EditorEnded,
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
}

impl Reason {
    fn describe(self) -> &'static str {
        match self {
            Self::Test => "a test asked for it",
            Self::Crash => "the analysis process ended unexpectedly",
        }
    }
}

/// The child that runs now.
struct Running {
    process: Child,
    /// Its standard input. `None` once the front closed it.
    stdin: Option<BufWriter<ChildStdin>>,
    generation: u64,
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
}

/// Runs `nvs lsp`'s front on this process's standard input and output until
/// the editor sends `exit` or its input ends.
///
/// # Errors
///
/// When the first child cannot be started, or the editor's output fails.
pub fn run() -> Result<(), ServerError> {
    let (events, received) = crossbeam_channel::unbounded();
    let editor = events.clone();
    std::thread::Builder::new()
        .name("nvs-lsp-front-editor".to_owned())
        .spawn(move || read_editor(&editor))?;
    let child = spawn(1, &events)?;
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
    };
    front.serve(&received)
}

/// Reads the editor's messages until its input ends.
fn read_editor(events: &Sender<Event>) {
    let mut input = BufReader::new(io::stdin().lock());
    while let Ok(Some(body)) = wire::read(&mut input) {
        if events.send(Event::Editor(body)).is_err() {
            return;
        }
    }
    let _ = events.send(Event::EditorEnded);
}

/// Starts the child of `generation`, and the thread that reads its output.
fn spawn(generation: u64, events: &Sender<Event>) -> Result<Running, ServerError> {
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
        .name(format!("nvs-lsp-front-child-{generation}"))
        .spawn(move || {
            let mut input = BufReader::new(stdout);
            while let Ok(Some(body)) = wire::read(&mut input) {
                if events.send(Event::Child(generation, body)).is_err() {
                    return;
                }
            }
            let _ = events.send(Event::ChildEnded(generation));
        })?;
    Ok(Running {
        process,
        stdin,
        generation,
    })
}

impl Front {
    /// Handles every event until the front ends.
    fn serve(&mut self, events: &Receiver<Event>) -> Result<(), ServerError> {
        while let Ok(event) = events.recv() {
            match event {
                Event::Editor(body) => {
                    if matches!(self.state, State::Ending(_)) {
                        self.queue.push_back(body);
                    } else {
                        self.editor_sent(body)?;
                    }
                }
                Event::EditorEnded => {
                    self.state = State::Exiting;
                    self.child.stdin = None;
                }
                Event::Child(generation, body) if generation == self.child.generation => {
                    self.child_sent(&body)?;
                }
                Event::Child(..) => {}
                Event::ChildEnded(generation) if generation == self.child.generation => {
                    self.wait_child();
                    match self.state {
                        State::Exiting => return Ok(()),
                        State::Ending(reason) => self.start_next(reason)?,
                        State::Running if self.shutdown => {
                            // A child that ends between `shutdown` and `exit`
                            // is not replaced. The front ends at `exit`.
                            self.state = State::Exiting;
                        }
                        State::Running => self.start_next(Reason::Crash)?,
                    }
                }
                Event::ChildEnded(_) => {}
            }
        }
        Ok(())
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
        self.mirror.editor_sent(&header, &body);
        match header.kind() {
            Kind::Request => {
                if let Some(id) = &header.id {
                    self.in_flight.insert(id.clone());
                }
                if header.is("shutdown") {
                    self.shutdown = true;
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
                    self.child.stdin = None;
                    return Ok(());
                }
            }
        }
        self.send_child(&body);
        Ok(())
    }

    /// Forwards one message from the running child to the editor, or answers
    /// it.
    fn child_sent(&mut self, body: &[u8]) -> Result<(), ServerError> {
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
            Kind::Notification => {
                self.mirror.child_sent(&header, body);
                self.send_editor(body)
            }
        }
    }

    /// Starts the planned replacement once no request from the editor is in
    /// flight.
    fn replace_when_quiet(&mut self) -> Result<(), ServerError> {
        if self.in_flight.is_empty()
            && self.state == State::Running
            && let Some(reason) = self.planned.take()
        {
            self.replace(reason);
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
        self.child.stdin = None;
    }

    /// Waits for the child whose output ended, and kills it if it has not
    /// ended within [`KILL_AFTER`].
    fn wait_child(&mut self) {
        self.child.stdin = None;
        let deadline = Instant::now() + KILL_AFTER;
        loop {
            match self.child.process.try_wait() {
                Ok(Some(_)) | Err(_) => return,
                Ok(None) if Instant::now() >= deadline => {
                    let _ = self.child.process.kill();
                    let _ = self.child.process.wait();
                    return;
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(5)),
            }
        }
    }

    /// Starts the next child after the last one ended for `reason`, replays
    /// the editor's state to it, and sends it the messages that waited.
    fn start_next(&mut self, reason: Reason) -> Result<(), ServerError> {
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
        let generation = self.child.generation + 1;
        self.child = spawn(generation, &self.events)?;
        self.state = State::Running;
        self.swallow = self.mirror.initialize_id().cloned();
        for body in self.mirror.replay() {
            self.send_child(&body);
        }
        for (id, body) in self.mirror.refreshes(generation) {
            self.own.insert(id);
            self.send_editor(&body)?;
        }
        self.log(&format!(
            "nvs lsp: the analysis process was replaced, because {}. It is generation {generation}.",
            reason.describe()
        ))?;
        while let Some(body) = self.queue.pop_front() {
            if matches!(self.state, State::Ending(_)) {
                self.queue.push_front(body);
                break;
            }
            self.editor_sent(body)?;
        }
        Ok(())
    }

    /// Writes `body` to the child. A child whose input is closed or gone
    /// drops it, and its end arrives as [`Event::ChildEnded`].
    fn send_child(&mut self, body: &[u8]) {
        if let Some(stdin) = self.child.stdin.as_mut()
            && wire::write(stdin, body).is_err()
        {
            self.child.stdin = None;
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
