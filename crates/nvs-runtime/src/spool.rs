//! The debug spool: the files a run with `[debug] store` on writes its debug records to, and the one
//! line type `nvs debug` reads them back with
//! (`rule:testing/the-debug-stream-reaches-the-service-through-the-disk`).
//!
//! # One type for both sides
//!
//! [`Line`] is what the writer serializes and what the ingester deserializes, so the two cannot come
//! to disagree about a field. A field added later is optional on read (`#[serde(default)]`), so an
//! older spool still ingests, and an unknown field is ignored, so a newer one does too. The rule's
//! § *What a line is* states the fields per kind, and
//! `crates/nvs-cli/tests/fixtures/debug/one-of-each.spool` is one line of each, which this module's
//! test writes and the ingester's tests read.
//!
//! # One writer per thread, shaped like the log file target
//!
//! A [`Writer`] is one thread's, so it takes no lock: a core's thread under `nvs serve`, and the one
//! thread of `nvs run` and `nvs test`. It opens `<writer>.<n>.open` on its first record and never
//! before, appends one line per record through a buffer, and renames the file to
//! `<writer>.<n>.spool` at [`SEAL_BYTES`] or [`SEAL_AFTER`] after its first record. A sealed file is
//! never opened for writing again. A line is at most [`LINE_MAX`]: a longer record is written with
//! its tree or its bodies elided ([`Record::elide`]), and one still too long is counted as dropped.
//!
//! **The writer arms no timer.** [`Writer::deadline`] is when its open file is due, every append
//! seals a file past it first, and the caller that owns the thread's loop calls [`seal_due`] when
//! that time comes. That caller names a wake with [`on_open`], which runs each time the thread's
//! writer opens a file, so the caller parks with no deadline while the writer is idle. An idle writer
//! has no open file and no deadline. A file nobody sealed is read by the ingester once it is a minute
//! old ([`UNSEALED_AFTER`]).
//!
//! **Its share of `[debug] spool_max` is kept before each write.** The cap is split evenly between
//! the process's writers ([`set_writers`]), and a writer past its share deletes its own oldest sealed
//! file and then writes a `dropped` line with what it deleted. It counts only its own files, so the
//! cap needs no directory scan. A file the ingester already deleted is not counted as dropped.
//!
//! # The server's own lines
//!
//! A running server's own log lines, such as its start, a reload, a compile error or a lease it
//! lost, are `log` lines with no trace id and a [`LogSource`] ([`server_log`]). They go through one
//! writer the whole process shares behind a lock, sealed after each call, because they come from
//! many threads and rarely. A line written before the server read `[debug] store` waits in a buffer
//! of at most [`SERVER_WAITING_MAX`] lines until [`open_server_log`]. The [`Schedule`] and
//! [`Queue`] snapshots go through the same writer ([`server_record`]).
//!
//! # A run's tests and its output
//!
//! `nvs test` writes one [`Test`] line per test under its run's trace id, and `nvs run` and
//! `nvs test` keep the newest [`OUTPUT_MAX`] bytes they write to the terminal in `development`
//! ([`keep_output`]). [`run_in`] writes them as one `body` line of [`BodyOf::Output`] before the
//! run's own line (`rule:testing/a-run-records-its-tests-and-its-output`).
//!
//! # The gate
//!
//! [`record`] writes nothing unless `[debug] store` is in force for the request
//! (`rule:testing/writing-a-debug-record-to-disk-is-its-own-gate`), and with it off it costs one
//! read of the resolved configuration. The spool directory is prepared and checked once per process
//! ([`nvs_config::data::Folder::prepare_spool`]); a directory that fails the check gets a warning
//! once and no record. A server reads that check at start through [`prepare`] and writes the
//! warning to its log.
//!
//! **What it spends:** per writer with an open file, one write buffer and one descriptor; per writer,
//! one entry per sealed file it has not evicted. On disk, at most `spool_max` per process. Nothing is
//! queued. Per recorded response body in flight, a [`Recorder`] holds at most [`BODY_CHUNK`]
//! bytes. Per recorded request body in flight, it holds the bytes the program read, up to
//! `[limits] request_body`, so a `secret` field the decoder found is replaced before any byte of
//! the body is written ([`Recorder::redact`]). A body with credential fields has one replaced copy
//! beside it while it is written.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use nvs_config::data::SpoolUnusable;
use serde::{Deserialize, Serialize};

use crate::Ctx;
use crate::budget::Detached;

mod connection;
pub mod credentials;
mod fault;

pub use connection::{
    CloseCause, Connecting, Connection, ConnectionFrame, ConnectionOf, ConnectionPhase, FRAME_MAX,
    FrameWay, SAMPLE_MAX,
};
pub use fault::{FAULT_MESSAGE_MAX, FaultCause, fault_line, fault_message};

/// The size at which a writer seals its open file.
pub const SEAL_BYTES: u64 = 4 << 20;
/// How long after its first record a writer's open file is sealed. It is the delay between a dump
/// and the viewer showing it.
pub const SEAL_AFTER: Duration = Duration::from_millis(250);
/// The longest line a writer writes, its newline included.
pub const LINE_MAX: usize = 4 << 20;
/// How long an unsealed file goes untouched before the ingester reads it as sealed: past any live
/// writer's [`SEAL_AFTER`].
pub const UNSEALED_AFTER: Duration = Duration::from_secs(60);
/// The extension of a file a writer is still writing.
pub const OPEN: &str = "open";
/// The extension of a sealed file, the only one the ingester reads before [`UNSEALED_AFTER`].
pub const SEALED: &str = "spool";
/// What a recorded credential is replaced with
/// (`rule:testing/a-recorded-request-keeps-its-input-with-credentials-replaced`).
pub const REDACTED: &str = "[redacted]";
/// The headers whose values are replaced with [`REDACTED`] before a record is written, in the
/// lower case a header name is compared in.
pub const CREDENTIALS: [&str; 4] = [
    "authorization",
    "cookie",
    "set-cookie",
    "proxy-authorization",
];
/// The headers whose value is an address, in the lower case a header name is compared in. The
/// query string of such an address is recorded as the request's own is.
pub const ADDRESSES: [&str; 3] = ["referer", "location", "content-location"];
/// The longest recorded body written inside its `request` line. A longer one is written as `body`
/// lines.
pub const BODY_INLINE: usize = 64 << 10;
/// The most bytes of a body one `body` line carries, and the most a response's [`Recorder`] holds.
pub const BODY_CHUNK: usize = 1 << 20;
/// Room kept for the `dropped` line an eviction writes, so it never needs a second eviction.
const DROPPED_ROOM: u64 = 256;

/// One line of a spool file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Line {
    /// The writer's id: the process id, the process's start in Unix milliseconds, and the thread's
    /// index, joined by `-`. With [`Line::seq`] it is the ingester's dedupe key.
    pub writer: String,
    /// This line's number among its writer's lines, from `0`.
    pub seq: u64,
    /// The request's trace id as 32 hex digits. Every line has one but `dropped` and a server's own
    /// `log` line ([`server_log`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trace: Option<String>,
    /// When the line was written, in Unix microseconds.
    pub at_us: u64,
    /// The line's `kind` and the fields of that kind.
    #[serde(flatten)]
    pub record: Record,
}

impl Line {
    /// Reads one line of a spool file, without its newline.
    ///
    /// # Errors
    ///
    /// When `text` is not JSON, or not a line of a kind this build knows.
    pub fn parse(text: &str) -> serde_json::Result<Self> {
        serde_json::from_str(text)
    }
}

/// What a line records, tagged by its `kind`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Record {
    /// A request's outcome, and in `development` its input and its response. Boxed, because it is
    /// many times the size of every other kind.
    Request(Box<Request>),
    /// A trace event (`rule:observability/trace-events-carry-a-kind`). Boxed, because its
    /// outcome fields make it several times the size of a dump or a log line.
    Event(Box<Event>),
    /// A `Core\Debug::dump` record's bounded tree (`rule:errors/record-transformations`).
    Dump(Dump),
    /// A log record the request wrote.
    Log(Log),
    /// A part of a recorded body too long for its `request` line ([`BODY_INLINE`]).
    Body(BodyPart),
    /// What this writer's share of the cap deleted since its last `dropped` line.
    Dropped(Dropped),
    /// A profile the request started with `Core\Debug::startProfile`.
    Profile(Profile),
    /// A trace file the request started with `Core\Debug::startTrace`.
    Trace(Trace),
    /// The lines a request ran, on a development server whose `[debug] mode` names `coverage`.
    Coverage(Coverage),
    /// The copies a recorded request made, by copy site.
    Copies(Copies),
    /// A scheduled job, a queue job or a command run, recorded as a request is
    /// (`rule:testing/a-run-is-recorded-like-a-request`). Boxed, because its exception makes it
    /// several times the size of a dump or a log line.
    Run(Box<Run>),
    /// A message a `capture = true` block kept. Boxed, because it carries the message's bodies.
    Mail(Box<Mail>),
    /// One test of an `nvs test` run, under the run's trace id
    /// (`rule:testing/a-run-records-its-tests-and-its-output`).
    Test(Test),
    /// The `[[schedule]]` entries of a running server, a snapshot with no trace id.
    Schedule(Schedule),
    /// The queues' counts and dead-letter jobs, a snapshot with no trace id.
    Queue(Queue),
    /// A WebSocket or event stream connection's open or close, under the upgrading request's
    /// trace id ([`Connecting`]). Boxed, because its close carries a sample of frames.
    Connection(Box<Connection>),
}

impl Record {
    /// Writes each file the record names under the process's working directory relative to it:
    /// an exception's site, its frames and its chain's, and the call site of a dump, a profile and
    /// a trace. A request's program is
    /// compiled from a path relative to that directory, and a scheduled or queued script from an
    /// absolute one, so this is what makes a run's sites read as a request's do. A file outside
    /// the directory, and one already relative, is left as it is. Costs one root test per file,
    /// and only where `[debug] store` is on.
    pub fn anchor_files(&mut self) {
        let exception = match self {
            Self::Request(request) => request.exception.as_mut(),
            Self::Run(run) => run.exception.as_mut(),
            Self::Dump(dump) => {
                anchor(&mut dump.file);
                None
            }
            Self::Profile(profile) => {
                anchor(&mut profile.file);
                None
            }
            Self::Trace(trace) => {
                anchor(&mut trace.file);
                None
            }
            Self::Test(test) => {
                anchor(&mut test.file);
                None
            }
            _ => None,
        };
        let Some(exception) = exception else {
            return;
        };
        anchor(&mut exception.file);
        let frames = |frames: &mut Vec<Frame>| {
            for file in frames.iter_mut().filter_map(|frame| frame.file.as_mut()) {
                anchor(file);
            }
        };
        frames(&mut exception.stack.frames);
        for link in &mut exception.stack.previous {
            if let Some(file) = link.file.as_mut() {
                anchor(file);
            }
            frames(&mut link.frames);
        }
    }

    /// Removes what can make a record long: a dump's tree, a log record's fields, and a request's
    /// recorded bodies. Each says so, with `elided` or `cut`.
    pub fn elide(&mut self) {
        match self {
            Self::Request(request) => {
                if let Some(input) = &mut request.input {
                    input.body.elide();
                }
                if let Some(response) = &mut request.response {
                    response.body.elide();
                }
            }
            Self::Dump(dump) => {
                dump.tree = serde_json::Value::Null;
                dump.elided = true;
            }
            Self::Log(log) => {
                log.fields = serde_json::Map::new();
                log.elided = true;
            }
            Self::Coverage(coverage) => {
                coverage.files = std::collections::BTreeMap::new();
                coverage.elided = true;
            }
            Self::Copies(copies) => {
                copies.sites = Vec::new();
                copies.elided = true;
            }
            Self::Mail(mail) => {
                mail.text = String::new();
                mail.html_written = None;
                mail.html = None;
                for part in &mut mail.attachments {
                    part.base64 = String::new();
                }
                mail.elided = true;
            }
            // The counts and the cause stay, and the sample goes.
            Self::Connection(connection) => connection.frames = Vec::new(),
            // A `body` line is at most [`BODY_CHUNK`] of bytes, so it is never too long.
            Self::Event(_)
            | Self::Body(_)
            | Self::Dropped(_)
            | Self::Profile(_)
            | Self::Trace(_)
            | Self::Run(_)
            | Self::Test(_) => {}
            // Each is bounded by what the configuration names, and a message by its cut.
            Self::Schedule(_) | Self::Queue(_) => {}
        }
    }
}

/// `kind: "request"`: what the index's `requests` row is made of, and its `inputs` row in
/// `development`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Request {
    /// The span id the server drew for the request, as 16 hex digits: the third part of its
    /// `traceresponse`. With the line's trace id it names the request, because an inbound
    /// `traceparent` can give two requests one trace id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub span: Option<String>,
    /// When the request started, in Unix microseconds.
    pub start_us: u64,
    /// How long it ran, in microseconds.
    pub duration_us: u64,
    /// The request method.
    pub method: String,
    /// The route pattern that matched, when one did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub route: Option<String>,
    /// The path, without the query.
    pub path: String,
    /// The response status.
    pub status: u16,
    /// The highest the request's memory was, in bytes, where a program ran.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory_peak: Option<u64>,
    /// The request's memory ceiling, `[limits] memory` in bytes, where it had one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory_limit: Option<u64>,
    /// The matched route's handler, `Class::method`, where a route matched and a program ran.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handler: Option<String>,
    /// The request body bytes the server read, where a program ran.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bytes_in: Option<u64>,
    /// The response body bytes, where their length was known as the head went out: every
    /// answer but a streamed one, which the access line counts the same way.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bytes_out: Option<u64>,
    /// The exception the request did not catch, when there was one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exception: Option<Exception>,
    /// The request's query, headers and body, recorded in `development`, and under an armed
    /// capture the headers and the body it keeps.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input: Option<Input>,
    /// The response's headers and body, recorded as the input is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub response: Option<Response>,
    /// Why the request was refused, where it was: the door's own check, or a capability the
    /// program was not granted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refused: Option<Refused>,
    /// The id of the armed capture the request was recorded under, where one matched it
    /// (`rule:testing/a-capture-is-armed-for-a-window`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capture: Option<u64>,
}

/// Why a request was refused (`rule:testing/a-refused-request-names-its-cause`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Refused {
    /// The CSRF check refused an unsafe verb: `403`.
    Csrf,
    /// The CORS policy refused a preflight: `403`.
    Origin,
    /// The body was over `[limits] upload_total` or the request body cap: `413`.
    BodyLimit,
    /// No mount covers the request, or the static file it names is not there: `404`.
    NotFound,
    /// The `Host` is not one the server answers for: `400` or a development server's `421`.
    Host,
    /// The server was at `max_in_flight` or `max_open`: `503`.
    Capacity,
    /// The verb is not one of the eight HTTP methods Novis knows: `501`.
    Method,
    /// The request head could not be read, or its path has a dot segment: `400`.
    /// A head longer than its limit: `431`.
    Malformed,
    /// The program threw a capability it was not granted, and did not catch it.
    Capability,
}

impl Refused {
    /// Every cause, in the order the viewer lists them.
    pub const ALL: [Self; 9] = [
        Self::Csrf,
        Self::Origin,
        Self::BodyLimit,
        Self::NotFound,
        Self::Host,
        Self::Capacity,
        Self::Method,
        Self::Malformed,
        Self::Capability,
    ];

    /// The cause's name, as a line writes it.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Csrf => "csrf",
            Self::Origin => "origin",
            Self::BodyLimit => "body_limit",
            Self::NotFound => "not_found",
            Self::Host => "host",
            Self::Capacity => "capacity",
            Self::Method => "method",
            Self::Malformed => "malformed",
            Self::Capability => "capability",
        }
    }

    /// The cause a refusal the door left on a request's carrier names, or `None` for a request
    /// that runs a second time after a limit stopped it, which is a failure and not a refusal.
    #[must_use]
    pub const fn of(refusal: crate::routes::Refusal) -> Option<Self> {
        match refusal {
            crate::routes::Refusal::UnknownMethod => Some(Self::Method),
            crate::routes::Refusal::Csrf => Some(Self::Csrf),
            crate::routes::Refusal::BodyTooLarge => Some(Self::BodyLimit),
            crate::routes::Refusal::Limit => None,
        }
    }

    /// The cause an uncaught `class` with `message` names: a capability denial is a
    /// `RuntimeError` whose message [`crate::capability::is_denial`] knows.
    #[must_use]
    pub fn thrown(class: &str, message: &str) -> Option<Self> {
        (class == "RuntimeError" && crate::capability::is_denial(message))
            .then_some(Self::Capability)
    }
}

/// Which kind of work a [`Run`] was.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunOf {
    /// A `[[schedule]]` entry's job.
    Schedule,
    /// One attempt at a `Core\Queue` job.
    Queue,
    /// `nvs run` or `nvs test`.
    Command,
}

impl RunOf {
    /// The name a line and the index write.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Schedule => "schedule",
            Self::Queue => "queue",
            Self::Command => "command",
        }
    }
}

/// How a [`Run`] ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunOutcome {
    /// It finished.
    Ok,
    /// It threw, exited non-zero or was stopped by a limit.
    Failed,
    /// A signal or a shutdown stopped it.
    Cancelled,
}

impl RunOutcome {
    /// The name a line and the index write.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
        }
    }
}

/// `kind: "run"`: what the index's `runs` row is made of
/// (`rule:testing/a-run-is-recorded-like-a-request`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Run {
    /// Which kind of work it was.
    pub of: RunOf,
    /// The schedule's name, the queue job's script, or the command (`run` or `test`) and its
    /// script.
    pub name: String,
    /// When it started, in Unix microseconds.
    pub start_us: u64,
    /// How long it ran, in microseconds.
    pub duration_us: u64,
    /// How it ended.
    pub outcome: RunOutcome,
    /// The highest its memory was, in bytes, where its context reported it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory_peak: Option<u64>,
    /// Its memory ceiling in bytes, where it had one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory_limit: Option<u64>,
    /// The exception it did not catch, when there was one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exception: Option<Exception>,
    /// How many bytes the run wrote to the terminal, where its output was kept: `nvs run` and
    /// `nvs test` in `development`. One `body` line of [`BodyOf::Output`] carries the newest
    /// [`OUTPUT_MAX`] of them ([`keep_output`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<u64>,
}

/// How one test of an `nvs test` run came out.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TestOutcome {
    /// It passed.
    Passed,
    /// It failed, or it called `exit`.
    Failed,
    /// It was skipped, and its message is the reason.
    Skipped,
    /// It failed and then passed within its retries. It is not counted as passed.
    Flaky,
}

impl TestOutcome {
    /// Every outcome, in the order the viewer lists them.
    pub const ALL: [Self; 4] = [Self::Passed, Self::Failed, Self::Skipped, Self::Flaky];

    /// The name a line and the index write.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Passed => "passed",
            Self::Failed => "failed",
            Self::Skipped => "skipped",
            Self::Flaky => "flaky",
        }
    }
}

/// The most bytes of a test's failure message its `test` line keeps.
pub const TEST_MESSAGE_MAX: usize = 4 << 10;

/// `kind: "test"`: one test of an `nvs test` run, written under the run's trace id when the suite
/// returns (`rule:testing/a-run-records-its-tests-and-its-output`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Test {
    /// The test's class.
    pub class: String,
    /// The test's method.
    pub name: String,
    /// The file the method is declared in.
    pub file: String,
    /// The line it is declared on.
    pub line: u32,
    /// How it came out.
    pub outcome: TestOutcome,
    /// How long it ran, in microseconds, with its retries.
    pub duration_us: u64,
    /// Why it failed, or why it was skipped, at most [`TEST_MESSAGE_MAX`] bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

impl Test {
    /// `message` cut to [`TEST_MESSAGE_MAX`] bytes at a character boundary.
    #[must_use]
    pub fn message(message: &str) -> String {
        let mut end = message.len().min(TEST_MESSAGE_MAX);
        while !message.is_char_boundary(end) {
            end -= 1;
        }
        message[..end].to_owned()
    }
}

/// `kind: "schedule"`: every `[[schedule]]` entry of a running server, whether it armed, when it
/// runs next and how its last fire went (`rule:testing/the-schedule-and-the-queues-are-snapshots`).
/// The server writes it at its start, at each reload that changes the roster, and after each fire,
/// with no trace id. The index keeps the newest one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Schedule {
    /// Every entry, in the order the configuration writes them.
    pub entries: Vec<ScheduleEntry>,
}

/// One `[[schedule]]` entry in a [`Schedule`] snapshot.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScheduleEntry {
    /// The entry's `name`, or `entry <n>` where it writes none, as the scheduler names it.
    pub name: String,
    /// The entry's `script`, as written. Empty where it writes none.
    pub script: String,
    /// The `cron` expression, where the entry runs on a minute.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cron: Option<String>,
    /// The server event `on` names, where the entry runs on one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on: Option<String>,
    /// The entry's `timezone`, where it writes one. A `cron` entry with none runs in UTC.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timezone: Option<String>,
    /// Whether the entry is `scope = "fleet"`.
    #[serde(default)]
    pub fleet: bool,
    /// Whether this server armed the entry.
    pub armed: bool,
    /// Why the entry is not armed, where it is not: the scheduler's own note.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// When the entry runs next, in Unix microseconds, where it is an armed `cron` entry with a
    /// next minute.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_us: Option<u64>,
    /// The entry's last fire since this server started, where it fired.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last: Option<ScheduleFire>,
}

/// How one fire of a scheduled entry went.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScheduleFire {
    /// When the fire ended, or when it was not started, in Unix microseconds.
    pub at_us: u64,
    /// How it went.
    pub outcome: FireOutcome,
    /// What it threw, or why it did not start, cut to [`TEST_MESSAGE_MAX`] bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

/// How one fire of a scheduled entry went.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FireOutcome {
    /// The script ran and returned.
    Ran,
    /// The script threw, or ended with no result.
    Failed,
    /// The script was not started: its configuration did not fold, or it did not compile.
    NotStarted,
}

impl FireOutcome {
    /// Every outcome, in the order the viewer lists them.
    pub const ALL: [Self; 3] = [Self::Ran, Self::Failed, Self::NotStarted];

    /// The name a line writes.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ran => "ran",
            Self::Failed => "failed",
            Self::NotStarted => "not_started",
        }
    }
}

/// The most dead-letter jobs a [`QueueState`] lists: the newest.
pub const QUEUE_DEAD_MAX: usize = 20;

/// `kind: "queue"`: each queue's counts and its newest dead-letter jobs, written by a running
/// server's queue worker at most once a minute, and only when a count changed
/// (`rule:testing/the-schedule-and-the-queues-are-snapshots`). It has no trace id, and the index
/// keeps the newest one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Queue {
    /// The `[db.<name>]` block the queue tables are in.
    pub connection: String,
    /// Each queue that has a job or a dead-letter job, by name.
    pub queues: Vec<QueueState>,
}

/// One queue in a [`Queue`] snapshot.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueueState {
    /// The queue's name.
    pub name: String,
    /// The jobs waiting to run, due or not.
    pub pending: u64,
    /// The waiting jobs whose time has come.
    pub due: u64,
    /// The waiting jobs that failed at least once and wait for a retry.
    pub failed: u64,
    /// The jobs in the dead-letter table.
    pub dead: u64,
    /// The newest [`QUEUE_DEAD_MAX`] dead-letter jobs, newest first.
    #[serde(default)]
    pub dead_jobs: Vec<DeadJob>,
}

/// One dead-letter job in a [`QueueState`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeadJob {
    /// The job's id.
    pub id: i64,
    /// The job's script.
    pub job: String,
    /// When it was moved to the dead-letter table, in Unix microseconds.
    pub at_us: u64,
    /// How many times it ran.
    pub attempts: u64,
    /// The first line of its last error, cut to [`TEST_MESSAGE_MAX`] bytes.
    pub error: String,
}

/// The first line of `text`, cut to [`TEST_MESSAGE_MAX`] bytes at a character boundary.
#[must_use]
pub fn first_line(text: &str) -> String {
    Test::message(text.lines().next().unwrap_or(""))
}

/// An exception a request did not catch.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Exception {
    /// Its class.
    pub class: String,
    /// Its message.
    pub message: String,
    /// The file that threw it.
    pub file: String,
    /// The line that threw it.
    pub line: u32,
    /// Its stack and its `previous` chain, where the line has them
    /// (`rule:testing/a-recorded-exception-keeps-its-frames-and-never-a-value`).
    #[serde(flatten)]
    pub stack: Stack,
}

impl Exception {
    /// The uncaught exception `failure` names, with the frames and the chain the isolate copied
    /// under the gate. A failure that names no site is recorded with an empty file and line `0`.
    /// The message is cut as [`crate::floor::bounded`] cuts it, because this runs after the
    /// request, where no memory limit counts the copy.
    #[must_use]
    pub fn of(failure: &crate::host::Failure) -> Self {
        let (file, line) = failure.site().unwrap_or(("", 0));
        Self {
            class: failure.class.clone(),
            message: crate::floor::bounded(failure.message.as_bytes()).into_owned(),
            file: file.to_owned(),
            line,
            stack: failure.stack.as_deref().cloned().unwrap_or_default(),
        }
    }
}

/// The most frames one exception or one link of its chain keeps: the innermost ones.
pub const FRAMES_MAX: usize = 64;

/// The most links of a `previous` chain a recorded exception keeps: the nearest ones.
pub const PREVIOUS_MAX: usize = 8;

/// An uncaught exception's frames and its `previous` chain, each bounded, and never a value
/// (`rule:testing/a-recorded-exception-keeps-its-frames-and-never-a-value`). Every field is
/// optional on read, so an exception written before it had them still reads, with none.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stack {
    /// The backtrace, innermost first, at most [`FRAMES_MAX`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub frames: Vec<Frame>,
    /// Whether the backtrace had more frames than [`FRAMES_MAX`].
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub frames_cut: bool,
    /// The `previous` chain, the nearest cause first, at most [`PREVIOUS_MAX`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub previous: Vec<Link>,
    /// Whether the chain had more links than [`PREVIOUS_MAX`].
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub previous_cut: bool,
}

impl Stack {
    /// `frames`, kept to the innermost [`FRAMES_MAX`], and whether any were cut.
    #[must_use]
    pub fn bounded(mut frames: Vec<Frame>) -> (Vec<Frame>, bool) {
        let cut = frames.len() > FRAMES_MAX;
        frames.truncate(FRAMES_MAX);
        (frames, cut)
    }
}

/// One frame of a recorded stack: the function it ran and its site, never an argument.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Frame {
    /// `Class::method`, or a script's own label.
    pub function: String,
    /// The file, where the frame names one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    /// The one-based line, where the frame names one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<u32>,
}

/// One link of a `previous` chain: the cause's class, message, throw site and frames.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Link {
    /// Its class.
    pub class: String,
    /// Its message.
    pub message: String,
    /// The file that threw it, where its raise named a site.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    /// The line that threw it, on the same terms.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<u32>,
    /// Its backtrace, innermost first, at most [`FRAMES_MAX`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub frames: Vec<Frame>,
    /// Whether its backtrace had more frames than [`FRAMES_MAX`].
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub frames_cut: bool,
}

/// A request's input as the program saw it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Input {
    /// The query string, without the `?`, credentials replaced with [`REDACTED`]
    /// ([`credentials::redacted_query`]).
    pub query: String,
    /// Each header as a name and a value, in the order they arrived, credentials replaced with
    /// [`REDACTED`].
    pub headers: Vec<(String, String)>,
    /// The body bytes the program read.
    pub body: Body,
}

/// The most `secret` values that one recorded body, or one recorded query string, has replaced.
///
/// A client writes a value in a few bytes, and the replacement is made after the request, where no
/// memory limit counts. So text with more of them is left out of the record whole.
///
/// Under Miri it is 64, because reading 4,096 values takes longer there than one test may run.
pub const SECRETS_MAX: usize = if cfg!(miri) { 64 } else { 4096 };

/// Whether `kept` has at most [`SECRETS_MAX`] entries, once those of one range count as one.
/// Two readers of one body name the same ranges. `range` is the start and the end of an entry.
fn within_secrets_max<T>(kept: &mut Vec<T>, range: impl Fn(&T) -> (usize, usize)) -> bool {
    if kept.len() > SECRETS_MAX {
        kept.sort_by_key(&range);
        kept.dedup_by_key(|entry| range(entry));
    }
    kept.len() <= SECRETS_MAX
}

/// The `secret` values of a query string that a door records, as byte ranges of it.
///
/// The door makes one on the request's head (`Head::record_query`) and keeps a handle.
/// `Core\Request::queryParametersAs` adds the ranges a `secret` property takes, and the door reads
/// them when it writes the line. So a request that was cancelled, and one whose answer streams,
/// lose their `secret` values too.
///
/// **What it spends:** one small allocation per recorded request, and one range per `secret` value
/// each call reads, at most [`SECRETS_MAX`] between two calls.
#[derive(Debug, Default)]
pub struct RecordedQuery {
    spans: RefCell<Vec<std::ops::Range<usize>>>,
    /// Whether the line has no byte of the query.
    withheld: std::cell::Cell<bool>,
}

impl RecordedQuery {
    /// Replaces each of `spans`, byte ranges of the query string, when the line is written. With
    /// more than [`SECRETS_MAX`] ranges, the query is withheld.
    pub fn redact(&self, spans: Vec<std::ops::Range<usize>>) {
        if self.withheld.get() {
            return;
        }
        let mut kept = self.spans.borrow_mut();
        kept.extend(spans);
        if !within_secrets_max(&mut kept, |span| (span.start, span.end)) {
            *kept = Vec::new();
            self.withheld.set(true);
        }
    }

    /// Leaves the query out of the line, which has [`REDACTED`] in its place.
    pub fn withhold(&self) {
        self.withheld.set(true);
    }

    /// `query` as the line records it.
    #[must_use]
    pub fn written(&self, query: &str) -> String {
        if self.withheld.get() {
            return REDACTED.to_owned();
        }
        credentials::redacted_query(query, &self.spans.borrow())
    }
}

/// A request's response.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Response {
    /// Each header as a name and a value, `Set-Cookie` replaced with [`REDACTED`].
    pub headers: Vec<(String, String)>,
    /// The body the program wrote, up to `[limits] request_body`.
    pub body: Body,
}

/// A recorded body: its bytes as text when they are UTF-8, and as base64 when they are not.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Body {
    /// Whether the program read the body. A request body the program never read is `false`, and a
    /// replay sends none.
    pub read: bool,
    /// The length the request declared, when it declared one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub declared: Option<u64>,
    /// The bytes, when they are UTF-8.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// The bytes as standard base64, when they are not UTF-8.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base64: Option<String>,
    /// Whether the bytes stop short of the body: at the cap, or by [`Record::elide`].
    #[serde(default)]
    pub cut: bool,
    /// How many `body` lines carry the bytes, for a body longer than [`BODY_INLINE`]. Such a body
    /// has no [`Body::text`] and no [`Body::base64`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chunks: Option<u64>,
    /// Whether the bytes were left out, because a `secret` field in them could not be found to be
    /// replaced (`rule:testing/a-recorded-request-keeps-its-input-with-credentials-replaced`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub withheld: bool,
    /// The credential fields whose values were replaced with [`REDACTED`], by name, at most
    /// [`credentials::LISTED_MAX`] ([`credentials`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub replaced: Vec<String>,
    /// Whether the body is kept as it arrived because it is not JSON or a form, so a credential
    /// in it was not looked for.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unchecked: bool,
}

impl Body {
    /// A body that was read, holding `bytes`.
    #[must_use]
    pub fn of(bytes: &[u8], cut: bool) -> Self {
        let (text, base64) = encoded(bytes);
        Self {
            read: true,
            declared: None,
            text,
            base64,
            cut,
            chunks: None,
            withheld: false,
            replaced: Vec::new(),
            unchecked: false,
        }
    }

    /// The recorded bytes, decoded; `None` for a body never read and for base64 that does not
    /// decode.
    #[must_use]
    pub fn bytes(&self) -> Option<Vec<u8>> {
        match (&self.text, &self.base64) {
            (Some(text), _) => Some(text.as_bytes().to_vec()),
            (None, Some(base64)) => base64::engine::general_purpose::STANDARD
                .decode(base64)
                .ok(),
            (None, None) => self.read.then(Vec::new),
        }
    }

    fn elide(&mut self) {
        let had = self.text.is_some() || self.base64.is_some();
        self.text = None;
        self.base64 = None;
        self.cut |= had;
    }
}

/// `bytes` as a line writes them: as text when they are UTF-8, and as base64 when they are not.
fn encoded(bytes: &[u8]) -> (Option<String>, Option<String>) {
    match std::str::from_utf8(bytes) {
        Ok(text) => (Some(text.to_owned()), None),
        Err(_) => (
            None,
            Some(base64::engine::general_purpose::STANDARD.encode(bytes)),
        ),
    }
}

/// Which body a [`BodyPart`] is of.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BodyOf {
    /// The request's, as the program read it.
    Request,
    /// The response's, as the program wrote it.
    Response,
    /// A run's terminal output, its newest [`OUTPUT_MAX`] bytes ([`keep_output`]).
    Output,
}

impl BodyOf {
    /// The name a line and the index write.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Request => "request",
            Self::Response => "response",
            Self::Output => "output",
        }
    }
}

/// `kind: "body"`: the bytes of a recorded body from [`BodyPart::offset`] on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BodyPart {
    /// Which body the bytes are of.
    pub of: BodyOf,
    /// Where the bytes start in the body.
    pub offset: u64,
    /// The bytes, when they are UTF-8.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// The bytes as standard base64, when they are not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base64: Option<String>,
}

/// One body as it is recorded, cut at `[limits] request_body`
/// (`rule:testing/a-recorded-request-keeps-its-input-with-credentials-replaced`).
///
/// A response's bytes are held up to [`BODY_CHUNK`], and each full chunk is written as a `body`
/// line. A request's bytes are held until [`Recorder::finish`], because `jsonAs` and `postAs`
/// find a `secret` field only once the program has read the whole body. Each range
/// [`Recorder::redact`] names is replaced there, before any byte is written.
///
/// **What it spends:** per recorded response body in flight, at most [`BODY_CHUNK`] bytes. Per
/// recorded request body in flight, at most `[limits] request_body` bytes, and only in
/// `development`. A buffering reader holds the same bytes on the request already.
#[derive(Debug)]
pub struct Recorder {
    of: BodyOf,
    store: Store,
    trace: crate::TraceContext,
    held: Vec<u8>,
    /// The bytes already written as `body` lines.
    written: u64,
    chunks: u64,
    read: bool,
    cut: bool,
    /// The byte ranges of a request body to replace, each with its replacement.
    redactions: Vec<(std::ops::Range<usize>, &'static [u8])>,
    /// Whether the bytes are left out of the record ([`Recorder::withhold`]).
    withheld: bool,
    /// How a request body's credential fields are found ([`Recorder::check_credentials`]).
    form: credentials::Form,
}

impl Recorder {
    /// A recorder of the `of` body of the request in `trace`, under `store`.
    #[must_use]
    pub fn new(of: BodyOf, store: Store, trace: crate::TraceContext) -> Self {
        Self {
            of,
            store,
            trace,
            held: Vec::new(),
            written: 0,
            chunks: 0,
            read: false,
            cut: false,
            redactions: Vec::new(),
            withheld: false,
            form: credentials::Form::Other,
        }
    }

    /// Records `bytes`, the next ones of the body, up to the cap. An empty `bytes` records that
    /// the body was read.
    pub fn push(&mut self, bytes: &[u8]) {
        self.read = true;
        let taken = self.written + u64::try_from(self.held.len()).unwrap_or(u64::MAX);
        let room = usize::try_from(self.store.body_max.saturating_sub(taken)).unwrap_or(usize::MAX);
        if bytes.len() > room {
            self.cut = true;
        }
        let mut rest = &bytes[..bytes.len().min(room)];
        if self.of == BodyOf::Request {
            self.held.extend_from_slice(rest);
            return;
        }
        while !rest.is_empty() {
            let take = rest.len().min(BODY_CHUNK - self.held.len());
            self.held.extend_from_slice(&rest[..take]);
            rest = &rest[take..];
            if self.held.len() == BODY_CHUNK {
                self.flush();
            }
        }
    }

    /// Replaces each of `spans`, byte ranges of the request body, with `with` when the body is
    /// written. A range past the bytes recorded is cut to them, so a value the cap cut in two is
    /// replaced as well. Ranges that overlap are replaced once. With more than [`SECRETS_MAX`]
    /// ranges, the body is withheld.
    pub fn redact(&mut self, spans: &[std::ops::Range<usize>], with: &'static [u8]) {
        if self.withheld {
            return;
        }
        self.redactions
            .extend(spans.iter().map(|span| (span.clone(), with)));
        if !within_secrets_max(&mut self.redactions, |(span, _)| (span.start, span.end)) {
            self.redactions = Vec::new();
            self.withheld = true;
        }
    }

    /// Reads a request body's credential fields as `content_type` says it is written, when
    /// [`Recorder::finish`] writes it. A body never given one is kept and marked unchecked.
    pub fn check_credentials(&mut self, content_type: Option<&str>) {
        self.form = credentials::Form::of(content_type);
    }

    /// Leaves the bytes out of the record. The body is still recorded as read.
    pub const fn withhold(&mut self) {
        self.withheld = true;
    }

    /// The body as its `request` line records it, with `declared` as the length the request
    /// declared. A body longer than [`BODY_INLINE`] writes its last `body` lines here.
    #[must_use]
    pub fn finish(mut self, declared: Option<u64>) -> Body {
        if !self.read {
            return Body {
                declared,
                ..Body::default()
            };
        }
        if self.withheld {
            return Body {
                read: true,
                declared,
                cut: self.cut,
                withheld: true,
                ..Body::default()
            };
        }
        // A request body is held whole until here, so no byte of a credential was written yet.
        self.replace_redactions();
        let (replaced, unchecked) = self.replace_credentials();
        if self.chunks == 0 && self.held.len() <= BODY_INLINE {
            return Body {
                declared,
                replaced,
                unchecked,
                ..Body::of(&self.held, self.cut)
            };
        }
        self.flush();
        Body {
            read: true,
            declared,
            text: None,
            base64: None,
            cut: self.cut,
            chunks: Some(self.chunks),
            withheld: false,
            replaced,
            unchecked,
        }
    }

    /// Replaces each credential field of a request body with [`REDACTED`], quoted in JSON, and
    /// gives the names it replaced and whether the body was not checked. A response body is
    /// neither, because it is written as the program writes it.
    fn replace_credentials(&mut self) -> (Vec<String>, bool) {
        if self.of != BodyOf::Request || self.held.is_empty() {
            return (Vec::new(), false);
        }
        let with: &'static [u8] = if self.form == credentials::Form::Json {
            b"\"[redacted]\""
        } else {
            REDACTED.as_bytes()
        };
        // The first pass counts, and the second one writes into a block of that size. No limit
        // counts the memory here, so the fields are never put into a list.
        let mut names: Vec<String> = Vec::new();
        let mut length = self.held.len();
        let checked = credentials::find(&self.form, &self.held, |span, name| {
            length = length + with.len() - span.len();
            if names.len() < credentials::LISTED_MAX && !names.iter().any(|one| one == name) {
                names.push(name.to_owned());
            }
        });
        if names.is_empty() {
            return (names, !checked);
        }
        let mut out = Vec::with_capacity(length);
        let mut at = 0;
        credentials::find(&self.form, &self.held, |span, _| {
            out.extend_from_slice(&self.held[at..span.start]);
            out.extend_from_slice(with);
            at = span.end;
        });
        out.extend_from_slice(&self.held[at..]);
        self.held = out;
        (names, false)
    }

    /// Writes the held bytes as `body` lines of at most [`BODY_CHUNK`] bytes each.
    fn flush(&mut self) {
        let held = std::mem::take(&mut self.held);
        for bytes in held.chunks(BODY_CHUNK) {
            let (text, base64) = encoded(bytes);
            let part = BodyPart {
                of: self.of,
                offset: self.written,
                text,
                base64,
            };
            record_under(self.store, &self.trace, Record::Body(part));
            self.written += u64::try_from(bytes.len()).unwrap_or(u64::MAX);
            self.chunks += 1;
        }
    }

    /// Replaces each range [`Recorder::redact`] named in the held bytes, in order.
    fn replace_redactions(&mut self) {
        if self.redactions.is_empty() {
            return;
        }
        let mut spans = std::mem::take(&mut self.redactions);
        spans.sort_by_key(|(span, _)| span.start);
        let held = std::mem::take(&mut self.held);
        let mut out = Vec::with_capacity(held.len());
        let mut at = 0;
        for (span, with) in spans {
            if span.start >= held.len() {
                break;
            }
            let end = span.end.min(held.len());
            if span.start < at {
                // It overlaps a range already replaced, so its bytes are part of that one.
                at = at.max(end);
                continue;
            }
            out.extend_from_slice(&held[at..span.start]);
            out.extend_from_slice(with);
            at = end.max(span.start);
        }
        out.extend_from_slice(&held[at..]);
        self.held = out;
    }
}

/// `kind: "event"`: one trace event, the index's `events` row.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Event {
    /// Which of `rule:observability/trace-events-carry-a-kind`'s kinds it is.
    pub event: EventKind,
    /// What it is of, as the routine that filed it rendered it.
    pub label: String,
    /// When it started, in Unix microseconds.
    pub start_us: u64,
    /// When it ended, in Unix microseconds.
    pub end_us: u64,
    /// A `call` exit's checked-return status.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<i32>,
    /// A `query` event's own fields, when its driver passed them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub query: Option<Query>,
    /// What an `http`, `cache`, `session` or `file` event was of: the host and path, the key or
    /// the file path, which the editor's lens counts repeats of. Of a long key or path it is the
    /// start. Never a value the call sent or read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    /// The call of an `http`, `cache`, `session` or `file` event, when the compiler numbered it
    /// and the host gave the context the program's site table. A `query` event's is its
    /// [`Query::site`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub site: Option<QuerySite>,
    /// What the call came to, where its kind has an outcome: named fields, never text to parse.
    #[serde(flatten)]
    pub outcome: Outcome,
}

/// An event's outcome (`rule:testing/the-debug-stream-reaches-the-service-through-the-disk`'s
/// `event` row): each field is optional, and a kind sets only its own. Never a value the call
/// sent or read, and never a process's arguments, because a trace is a `secret` sink.
///
/// **What it spends:** nothing on a request nobody records. The member that filed the event
/// builds it only once [`crate::Ctx::records_spans`] is true. A spawn's `command`, and a queue
/// event's `queue` and `job`, are its only strings, freed with the spool line.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Outcome {
    /// A `cache` read: whether the store had the entry.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hit: Option<bool>,
    /// A `cache` event: which store the call reached.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tier: Option<CacheTier>,
    /// An `http` event: the reply's status.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub http_status: Option<u16>,
    /// An `http` event: the reply body's bytes, where the call read the whole body.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bytes_in: Option<u64>,
    /// An `http` event: the request body's bytes, where the call sent one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bytes_out: Option<u64>,
    /// A `file` event: the bytes the call read or wrote.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bytes: Option<u64>,
    /// A process `spawn`: the program's file name, without its directory or its arguments.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    /// A process `spawn`: the exit code the program's `wait()` read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit: Option<i64>,
    /// A `mail` event: the number of addresses the message went to, `cc` and `bcc` included.
    /// Never an address.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recipients: Option<u64>,
    /// A `mail` event: whether the send returned without an error.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ok: Option<bool>,
    /// A `queue` event: the queue the job was pushed to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub queue: Option<String>,
    /// A `queue` event: the job's script, as `Core\Queue::push` named it. Never its arguments.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub job: Option<String>,
    /// A `queue` event: how long after the push the job is due, where the push named a `runAt`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delay_ms: Option<u64>,
    /// An outbound event (`http`, `mail`, `cache` and `queue`): what the call reached, which the
    /// viewer's Outbound page groups by. An `http` call's host and port, a mail block's name, a
    /// cache store (`memory` or `shared`), or a queue's name. Never a path, a key or a value.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub peer: Option<String>,
    /// The class of the error the call threw, such as `IOError`, and `None` for a call that
    /// returned. An `http` call that got any reply returned, whatever its status.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// A `fault` event: what stopped the request, or what failed in it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cause: Option<FaultCause>,
    /// A `fault` event: the message the request's error has, at most [`FAULT_MESSAGE_MAX`]
    /// bytes. A TLS failure's is the message that says who can fix it, and how.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

impl Outcome {
    /// Whether no field is set, which a line records as no outcome at all.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// The store a `cache` event reached, as [`Outcome::tier`] records it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CacheTier {
    /// `Core\Cache::memory()`, this process's own store.
    Memory,
    /// `Core\Cache::shared()`, the Redis store `[cache.shared] url` names.
    Redis,
}

impl Event {
    /// `event` as a line records it: its clock readings as Unix microseconds.
    #[must_use]
    pub fn of(event: &crate::TraceEvent) -> Self {
        let micros = |reading| crate::unix_nanos(reading) / 1_000;
        Self {
            event: event.kind.into(),
            label: event.callee.clone(),
            start_us: micros(event.start),
            end_us: micros(event.end),
            status: event.status,
            query: None,
            target: None,
            site: None,
            outcome: Outcome::default(),
        }
    }
}

/// [`crate::TraceKind`], spelled as the rule spells it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventKind {
    /// A call site's entry or exit.
    Call,
    /// A cycle-collector pause.
    Gc,
    /// A spawned child.
    Spawn,
    /// One database statement.
    Query,
    /// One outbound HTTP call.
    Http,
    /// One cache store read or write.
    Cache,
    /// One session read or write.
    Session,
    /// One file a `Core\IO` member opened.
    File,
    /// One `Core\Mail::send` call.
    Mail,
    /// One `Core\Queue::push` call.
    Queue,
    /// One `Core\Ldap` call.
    Ldap,
    /// One `Core\Imap` call.
    Imap,
    /// One `Core\FileTransfer` call.
    FileTransfer,
    /// One `Core\RateLimit::consume` call that reached the shared store.
    Redis,
    /// One `Core\Db\Connection::runTransaction` call.
    Transaction,
    /// One `Core\Db\Schema` apply.
    Migration,
    /// A panic or a limit that stopped the request, or a TLS connection that failed in it. The
    /// spool's own kind, with no [`crate::TraceKind`] (`fault.rs`).
    Fault,
}

impl From<crate::TraceKind> for EventKind {
    fn from(kind: crate::TraceKind) -> Self {
        match kind {
            crate::TraceKind::Call => Self::Call,
            crate::TraceKind::Gc => Self::Gc,
            crate::TraceKind::Spawn => Self::Spawn,
            crate::TraceKind::Query => Self::Query,
            crate::TraceKind::Http => Self::Http,
            crate::TraceKind::Cache => Self::Cache,
            crate::TraceKind::Session => Self::Session,
            crate::TraceKind::File => Self::File,
            crate::TraceKind::Mail => Self::Mail,
            crate::TraceKind::Queue => Self::Queue,
            crate::TraceKind::Ldap => Self::Ldap,
            crate::TraceKind::Imap => Self::Imap,
            crate::TraceKind::FileTransfer => Self::FileTransfer,
            crate::TraceKind::Redis => Self::Redis,
            crate::TraceKind::Transaction => Self::Transaction,
            crate::TraceKind::Migration => Self::Migration,
        }
    }
}

/// A `query` event's fields: never a bound parameter value, because a trace is a `secret` sink.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Query {
    /// The driver, such as `sqlite`.
    pub driver: String,
    /// The SQL text, truncated as the span truncates it.
    pub sql: String,
    /// The rows returned or affected.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rows: Option<u64>,
    /// The call that sent the statement, when the compiler numbered it and the host gave the context
    /// the program's site table (`rule:observability/a-query-span-names-its-call-site`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub site: Option<QuerySite>,
}

/// Where a `query` event's statement was sent from: one row of the program's query site table
/// ([`crate::QuerySites`]).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuerySite {
    /// The file the call is in, as the program named it.
    pub file: String,
    /// The 1-based line the call starts on.
    pub line: u32,
    /// The BLAKE3 hash of the file's text when the program was compiled, in lowercase hex. A
    /// reader whose file on disk hashes otherwise is reading another text of it.
    pub hash: String,
}

/// `kind: "dump"`: one `Core\Debug::dump` record.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Dump {
    /// The file that called `dump`.
    pub file: String,
    /// The line that called it.
    pub line: u32,
    /// The bounded tree, as the dump's JSON rendering. `null` when [`Dump::elided`]. In
    /// `production` it is [`withheld_tree`]'s `$withheld` node: each value's type and size, and
    /// no byte of the value.
    pub tree: serde_json::Value,
    /// Whether the tree was removed to keep the line under [`LINE_MAX`].
    #[serde(default)]
    pub elided: bool,
    /// Whether the value was left out because the request ran in `production`
    /// (`rule:testing/a-recorded-request-keeps-its-input-with-credentials-replaced`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub withheld: bool,
}

/// The tree a `production` dump records in place of its values: one `{type, size}` object per
/// dumped value, under a `$withheld` key the viewer's value tree draws. `size` is a string's or
/// a `bytes` value's length in bytes and an array's entry count, and is absent for every other
/// type. No byte of a value is in it, so a dump on a server keeps no secret by accident.
#[must_use]
pub fn withheld_tree(nodes: &[nvs_render::Node]) -> serde_json::Value {
    use nvs_render::{Node, Scalar};
    let shapes = nodes
        .iter()
        .map(|node| {
            let (kind, size): (String, Option<usize>) = match node {
                Node::Scalar(Scalar::Null) => ("null".into(), None),
                Node::Scalar(Scalar::Bool(_)) => ("bool".into(), None),
                Node::Scalar(Scalar::Int(_)) => ("int".into(), None),
                Node::Scalar(Scalar::Uint(_)) => ("uint".into(), None),
                Node::Scalar(Scalar::Float(_)) => ("float".into(), None),
                Node::Scalar(Scalar::Decimal(_)) => ("decimal".into(), None),
                Node::Scalar(Scalar::Str { bytes, .. }) => ("string".into(), Some(*bytes)),
                Node::Scalar(Scalar::Bytes(bytes)) => ("bytes".into(), Some(bytes.len())),
                Node::Sequence(items) => ("array".into(), Some(items.len())),
                Node::Map(entries) => ("array".into(), Some(entries.len())),
                Node::Object { class, .. } => (class.clone(), None),
                Node::EnumCase { enum_name, .. } => (enum_name.clone(), None),
                Node::Class { name } => (format!("class<{name}>"), None),
                Node::Callable { .. } => ("callable".into(), None),
                Node::Redacted => ("secret".into(), None),
                Node::Elided(_) | Node::Cycle { .. } | Node::Span { .. } | Node::Frame { .. } => {
                    ("value".into(), None)
                }
            };
            let mut shape = serde_json::Map::new();
            shape.insert("type".into(), serde_json::Value::String(kind));
            if let Some(size) = size {
                shape.insert("size".into(), serde_json::Value::from(size));
            }
            serde_json::Value::Object(shape)
        })
        .collect::<Vec<_>>();
    serde_json::json!({ "$withheld": shapes })
}

/// The most bytes that [`withheld_tree`] of `nodes` takes, for the memory limit.
#[must_use]
pub fn withheld_len(nodes: &[nvs_render::Node]) -> usize {
    use nvs_render::Node;
    // `{"type":"","size":18446744073709551615},` and a type's name of `Novis`.
    const SHAPE: usize = 64;
    nodes
        .iter()
        .map(|node| {
            let name = match node {
                Node::Object { class, .. } => class.len(),
                Node::EnumCase { enum_name, .. } => enum_name.len(),
                Node::Class { name } => name.len(),
                _ => 0,
            };
            // The list of the values is copied into its place, so there are two of it for a moment.
            nvs_render::json::object_len(2)
                .saturating_add(size_of::<serde_json::Value>().saturating_mul(2))
                .saturating_add(name.saturating_add(SHAPE))
        })
        .fold(1024, usize::saturating_add)
}

/// `kind: "log"`: one log record the request wrote.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Log {
    /// The level, such as `info`.
    pub level: String,
    /// The message.
    pub message: String,
    /// The record's own fields.
    #[serde(default)]
    pub fields: serde_json::Map<String, serde_json::Value>,
    /// Whether the fields were removed to keep the line under [`LINE_MAX`].
    #[serde(default)]
    pub elided: bool,
    /// What part of the server wrote the line, for a line the server wrote about itself
    /// ([`server_log`]). `None` for a line a program wrote.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<LogSource>,
}

/// What part of a running server wrote one of its own log lines.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LogSource {
    /// The start: the configuration read, the mounts, the components, the sockets.
    Start,
    /// A configuration reload, and each key it could not apply.
    Reload,
    /// A compile error or warning, at start, on a reload or on an edit.
    Compile,
    /// The scheduler: an entry armed or not, a scheduled run's outcome.
    Schedule,
    /// The queue workers and the queue's storage.
    Queue,
    /// A fleet lease taken, renewed or lost.
    Lease,
    /// A sign-in to the debug viewer with its token, which `nvs debug` writes itself.
    Viewer,
    /// A connection to the remote debug service with a listed key, which `nvs debug` writes
    /// itself with the key's name.
    Remote,
}

impl LogSource {
    /// Every source, in the order the viewer lists them.
    pub const ALL: [Self; 8] = [
        Self::Start,
        Self::Reload,
        Self::Compile,
        Self::Schedule,
        Self::Queue,
        Self::Lease,
        Self::Viewer,
        Self::Remote,
    ];

    /// The source's name, as a line writes it.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::Reload => "reload",
            Self::Compile => "compile",
            Self::Schedule => "schedule",
            Self::Queue => "queue",
            Self::Lease => "lease",
            Self::Viewer => "viewer",
            Self::Remote => "remote",
        }
    }
}

/// `kind: "profile"`: the file a request's `Core\Debug::startProfile` writes. The line is written
/// at the start, so the file is complete once the request, or its `stopProfile`, has ended.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Profile {
    /// The file's absolute path, as the program's working directory resolved it.
    pub path: String,
    /// The file that called `startProfile`. Empty in a line an older build wrote.
    #[serde(default)]
    pub file: String,
    /// The line that called it. `0` in a line an older build wrote.
    #[serde(default)]
    pub line: u32,
}

/// `kind: "trace"`: the trace file a request's `Core\Debug::startTrace` writes, with the call site
/// that started it. The line is written once, when the file is created.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Trace {
    /// The file's absolute path, as the program's working directory resolved it.
    pub path: String,
    /// The file that called `startTrace`.
    pub file: String,
    /// The line that called it.
    pub line: u32,
}

/// `kind: "coverage"`: each line one request ran, by file, with its count — what
/// `Core\Debug::coverage` gives inside the request. Written once, when the request ends.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Coverage {
    /// The span id the server drew for the request, as its `request` line has it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub span: Option<String>,
    /// File path to line to count, for the lines that ran. A line no statement ran on is absent.
    #[serde(deserialize_with = "line_counts")]
    pub files: std::collections::BTreeMap<String, std::collections::BTreeMap<u32, u64>>,
    /// Whether `files` was removed because the line was too long.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub elided: bool,
}

/// `kind: "copies"`: each copy site at which one recorded request copied a value, with how many
/// copies it made there and how much they copied. Written once, when the request ends, and only
/// when it copied at a site its program's table locates ([`crate::Ctx::take_copies`]).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Copies {
    /// The span id the server drew for the request, as its `request` line has it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub span: Option<String>,
    /// The sites that copied, the most units copied first.
    #[serde(default)]
    pub sites: Vec<CopyCount>,
    /// Whether `sites` was removed because the line was too long.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub elided: bool,
}

/// One copy site's counts in a [`Copies`] record.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CopyCount {
    /// The file the copy is made in, as the program named it.
    pub file: String,
    /// The 1-based line the statement that copies starts on.
    pub line: u32,
    /// The BLAKE3 hash of the file's text when the program was compiled, in lowercase hex.
    pub hash: String,
    /// Why the compiler kept the copy, such as `still_used`.
    pub reason: String,
    /// How many copies the request made at the site.
    pub copies: u64,
    /// How large the values they made are: entries for an array, bytes for a string or `bytes`.
    pub units: u64,
}

/// Reads [`Coverage::files`]. A line number is a JSON key, so it is a string. [`Record`] is tagged
/// by `kind`, and serde reads a tagged line through a buffer that does not parse a string key as a
/// `u32`, so each key is parsed here.
fn line_counts<'de, D: serde::Deserializer<'de>>(
    from: D,
) -> Result<std::collections::BTreeMap<String, std::collections::BTreeMap<u32, u64>>, D::Error> {
    let files =
        std::collections::BTreeMap::<String, std::collections::BTreeMap<String, u64>>::deserialize(
            from,
        )?;
    files
        .into_iter()
        .map(|(file, lines)| {
            let lines = lines
                .into_iter()
                .map(|(line, count)| {
                    line.parse::<u32>().map(|line| (line, count)).map_err(|_| {
                        serde::de::Error::custom(format!("`{line}` is not a line number"))
                    })
                })
                .collect::<Result<_, D::Error>>()?;
            Ok((file, lines))
        })
        .collect()
}

/// `kind: "mail"`: one message a `[mail.<name>] capture = true` block kept, whole, for the
/// viewer's Mail page. A block that sends writes only its `mail` event, never this: a sent
/// message can carry a password-reset link, and its content must not land on disk.
///
/// **What it spends:** per kept message, its text, its HTML twice (as written and as sent) and
/// its attachments as base64, up to [`LINE_MAX`]. A longer one is written with its bodies and
/// attachment bytes elided ([`Record::elide`]).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mail {
    /// The `[mail.<name>]` block named.
    pub endpoint: String,
    /// The `Message-ID`, without angle brackets.
    pub message_id: String,
    /// The block's `from`.
    pub from: String,
    /// The display name `From:` carries.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_name: Option<String>,
    /// The `to` addresses, in order.
    pub to: Vec<String>,
    /// The `cc` addresses, in order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cc: Vec<String>,
    /// The `bcc` addresses, in order. No header names them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bcc: Vec<String>,
    /// The `Reply-To` address.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_to: Option<String>,
    /// The subject.
    pub subject: String,
    /// The plain-text part.
    pub text: String,
    /// The HTML as the program wrote it, for an HTML body.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub html_written: Option<String>,
    /// The HTML as sent, its CSS inlined, for an HTML body.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub html: Option<String>,
    /// The CSS rules left in a `<style>` element after inlining.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub kept_css: Vec<String>,
    /// The kept rules that matched no element.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unused_css: Vec<String>,
    /// The attachments, in order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<MailPart>,
    /// The `In-Reply-To` message id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub in_reply_to: Option<String>,
    /// The `References` message ids, in order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub references: Vec<String>,
    /// The `List-Unsubscribe` URL.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unsubscribe: Option<String>,
    /// Whether the message carries `Auto-Submitted: auto-generated`.
    pub auto_submitted: bool,
    /// The `bounceTag` the envelope sender carries.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bounce_tag: Option<String>,
    /// Whether the bodies and the attachment bytes were removed to fit [`LINE_MAX`].
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub elided: bool,
}

/// One attachment of a [`Mail`] line.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MailPart {
    /// The file name.
    pub name: String,
    /// The media type.
    #[serde(rename = "type")]
    pub media_type: String,
    /// The Content-ID, without angle brackets, for an inline attachment.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_id: Option<String>,
    /// The size in bytes.
    pub size: u64,
    /// The bytes as standard base64, empty when the line was elided.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub base64: String,
}

/// `kind: "dropped"`: what a writer's share of the cap deleted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Dropped {
    /// The records lost: the lines of the files deleted, and each record too long to write.
    pub records: u64,
    /// The files deleted.
    pub files: u64,
}

/// A clock reading for [`Writer::append`]: the wall clock a line is stamped with, and the monotonic
/// clock its file's seal is timed on.
#[derive(Clone, Copy, Debug)]
pub struct Now {
    /// Unix microseconds.
    pub unix_us: u64,
    /// The same moment on the monotonic clock.
    pub instant: Instant,
}

impl Now {
    /// The current time.
    #[must_use]
    pub fn read() -> Self {
        Self {
            unix_us: unix_micros(SystemTime::now()),
            instant: Instant::now(),
        }
    }
}

/// `at` in Unix microseconds, `0` before the epoch.
#[must_use]
pub fn unix_micros(at: SystemTime) -> u64 {
    at.duration_since(UNIX_EPOCH).map_or(0, |since| {
        u64::try_from(since.as_micros()).unwrap_or(u64::MAX)
    })
}

/// One thread's spool files. See the module doc.
///
/// A writer outlives the requests that record through it, so its open file, its buffer and its list
/// of sealed files are allocated and freed under [`Detached`]. A request is charged for the record it
/// makes, and it is freed before [`Writer::append`] returns. The line goes straight into the file's
/// buffer, so its length costs the request no memory.
#[derive(Debug)]
pub struct Writer {
    dir: PathBuf,
    id: String,
    /// This writer's share of `[debug] spool_max`.
    share: u64,
    /// The number the next file opened takes.
    next_file: u64,
    /// The number the next line takes.
    seq: u64,
    open: Option<OpenFile>,
    /// This writer's sealed files not yet evicted, oldest first.
    sealed: VecDeque<Written>,
    /// The bytes of [`Writer::sealed`].
    held: u64,
    /// What the cap deleted since the last `dropped` line.
    lost: Dropped,
}

#[derive(Debug)]
struct OpenFile {
    path: PathBuf,
    out: BufWriter<File>,
    bytes: u64,
    lines: u64,
    opened: Instant,
}

#[derive(Debug)]
struct Written {
    path: PathBuf,
    bytes: u64,
    lines: u64,
}

impl Writer {
    /// A writer named `id` that writes into `dir`, a directory that exists and passed the ownership
    /// check, and keeps to `share` bytes. It opens nothing until its first record.
    #[must_use]
    pub fn new(dir: PathBuf, id: String, share: u64) -> Self {
        Self {
            dir,
            id,
            share,
            next_file: 0,
            seq: 0,
            open: None,
            sealed: VecDeque::new(),
            held: 0,
            lost: Dropped::default(),
        }
    }

    /// The writer's id, the `<writer>` of its file names.
    #[must_use]
    pub fn id(&self) -> &str {
        &self.id
    }

    /// Sets this writer's share of the cap, which a reload of `[debug] spool_max` changes. The next
    /// append keeps to it.
    pub fn set_share(&mut self, share: u64) {
        self.share = share;
    }

    /// When the open file is due to be sealed; `None` while no file is open.
    #[must_use]
    pub fn deadline(&self) -> Option<Instant> {
        self.open.as_ref().map(|open| open.opened + SEAL_AFTER)
    }

    /// Writes one line for `record`, stamped with `trace` and `now`. A file past its deadline is
    /// sealed first, the share is kept before the write, and a file that reaches [`SEAL_BYTES`] is
    /// sealed after it.
    ///
    /// # Errors
    ///
    /// The error of the create, the write or the rename that failed. A failed rename leaves the
    /// file as `.open`, and the ingester reads it after [`UNSEALED_AFTER`].
    pub fn append(
        &mut self,
        trace: Option<&str>,
        mut record: Record,
        now: Now,
    ) -> std::io::Result<()> {
        self.seal_if_due(now.instant)?;
        let line_max = u64::try_from(LINE_MAX).unwrap_or(u64::MAX);
        let mut length = self.length(trace, &record, now)?;
        if length > line_max {
            record.elide();
            length = self.length(trace, &record, now)?;
        }
        if length > line_max {
            self.lost.records += 1;
            return Ok(());
        }
        self.make_room(length.saturating_add(DROPPED_ROOM))?;
        if self.used().saturating_add(length) > self.share {
            self.lost.records += 1;
            return Ok(());
        }
        if self.lost != Dropped::default() {
            let lost = std::mem::take(&mut self.lost);
            self.write(None, &Record::Dropped(lost), now)?;
        }
        self.write(trace, &record, now)
    }

    /// Seals the open file when `now` is past its [`deadline`](Self::deadline).
    ///
    /// # Errors
    ///
    /// The flush's or the rename's error.
    pub fn seal_if_due(&mut self, now: Instant) -> std::io::Result<()> {
        if self.deadline().is_some_and(|due| due <= now) {
            self.seal()?;
        }
        Ok(())
    }

    /// Seals the open file now, if there is one.
    ///
    /// # Errors
    ///
    /// The flush's or the rename's error. The file is counted against the share either way.
    pub fn seal(&mut self) -> std::io::Result<()> {
        let Some(open) = self.open.take() else {
            return Ok(());
        };
        let _process = Detached::begin();
        let OpenFile {
            path,
            out,
            bytes,
            lines,
            ..
        } = open;
        // Closed before the rename, which Windows refuses for a file this process still has open.
        let flushed = out.into_inner().map(drop).map_err(|err| err.into_error());
        let sealed = path.with_extension(SEALED);
        let renamed = flushed.and_then(|()| std::fs::rename(&path, &sealed));
        self.held += bytes;
        self.sealed.push_back(Written {
            path: if renamed.is_ok() { sealed } else { path },
            bytes,
            lines,
        });
        renamed
    }

    fn used(&self) -> u64 {
        self.held + self.open.as_ref().map_or(0, |open| open.bytes)
    }

    /// Deletes this writer's oldest files until `need` more bytes fit in its share.
    fn make_room(&mut self, need: u64) -> std::io::Result<()> {
        let _process = Detached::begin();
        while self.used().saturating_add(need) > self.share {
            if let Some(oldest) = self.sealed.pop_front() {
                self.held -= oldest.bytes;
                match std::fs::remove_file(&oldest.path) {
                    Ok(()) => {
                        self.lost.files += 1;
                        self.lost.records += oldest.lines;
                    }
                    // The ingester read it and deleted it, so nothing was lost.
                    Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                    // Counted as gone, so a file that cannot be deleted never stops the writer.
                    Err(_) => {}
                }
            } else if self.open.as_ref().is_some_and(|open| open.bytes > 0) {
                self.seal()?;
            } else {
                break;
            }
        }
        Ok(())
    }

    /// The bytes of the line [`Self::write`] writes for `record`. No text is built to count them.
    fn length(&self, trace: Option<&str>, record: &Record, now: Now) -> std::io::Result<u64> {
        let mut counted = Counted::over(std::io::sink());
        write_line(&mut counted, (&self.id, self.seq), trace, record, now)?;
        Ok(counted.bytes)
    }

    /// Writes the line of `record` into the open file's buffer.
    fn write(&mut self, trace: Option<&str>, record: &Record, now: Now) -> std::io::Result<()> {
        if self.open.is_none() {
            self.open = Some(self.create(now.instant)?);
        }
        let open = self.open.as_mut().expect("opened above");
        let mut counted = Counted::over(&mut open.out);
        let written = write_line(&mut counted, (&self.id, self.seq), trace, record, now);
        // The part of a line before a failed write takes room in the file too.
        open.bytes += counted.bytes;
        written?;
        open.lines += 1;
        self.seq += 1;
        if open.bytes >= SEAL_BYTES {
            self.seal()?;
        }
        Ok(())
    }

    fn create(&mut self, now: Instant) -> std::io::Result<OpenFile> {
        let _process = Detached::begin();
        let path = self
            .dir
            .join(format!("{}.{}.{OPEN}", self.id, self.next_file));
        self.next_file += 1;
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let file = options.open(&path)?;
        Ok(OpenFile {
            path,
            out: BufWriter::new(file),
            bytes: 0,
            lines: 0,
            opened: now,
        })
    }
}

/// Counts the bytes that reach `out`.
struct Counted<W> {
    out: W,
    bytes: u64,
}

impl<W: Write> Counted<W> {
    fn over(out: W) -> Self {
        Self { out, bytes: 0 }
    }
}

impl<W: Write> Write for Counted<W> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        let taken = self.out.write(bytes)?;
        self.bytes += u64::try_from(taken).unwrap_or(u64::MAX);
        Ok(taken)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.out.flush()
    }
}

/// Writes one line and its line end to `out`, for the writer's id and the line's number in `from`.
/// It never makes the line as one text, so a long record costs its request no second copy.
fn write_line(
    out: &mut impl Write,
    from: (&str, u64),
    trace: Option<&str>,
    record: &Record,
    now: Now,
) -> std::io::Result<()> {
    #[derive(Serialize)]
    struct Borrowed<'a> {
        writer: &'a str,
        seq: u64,
        #[serde(skip_serializing_if = "Option::is_none")]
        trace: Option<&'a str>,
        at_us: u64,
        #[serde(flatten)]
        record: &'a Record,
    }
    let (writer, seq) = from;
    let line = Borrowed {
        writer,
        seq,
        trace,
        at_us: now.unix_us,
        record,
    };
    serde_json::to_writer(&mut *out, &line)?;
    out.write_all(b"\n")
}

impl Drop for Writer {
    fn drop(&mut self) {
        let _ = self.seal();
    }
}

thread_local! {
    /// This thread's writer, made on its first record.
    static WRITER: RefCell<Option<Writer>> = const { RefCell::new(None) };
    /// What runs when this thread's writer opens a file: the wake of the task that seals it.
    static ON_OPEN: RefCell<Option<Box<dyn Fn()>>> = const { RefCell::new(None) };
}

/// How many writers share `[debug] spool_max`: one per core under `nvs serve`, set before the cores
/// start, and one otherwise.
static WRITERS: AtomicU64 = AtomicU64::new(1);
/// The index the next thread's writer takes.
static NEXT_THREAD: AtomicU32 = AtomicU32::new(0);
/// Whether a write failure has been reported, so a lasting one is printed once.
static REPORTED: AtomicBool = AtomicBool::new(false);

/// Sets how many writers split `[debug] spool_max` evenly.
pub fn set_writers(count: usize) {
    WRITERS.store(u64::try_from(count.max(1)).unwrap_or(1), Ordering::Relaxed);
}

/// Names what runs each time this thread's writer opens a file, and returns the one it replaces. The
/// task that calls [`seal_due`] on this thread names its own wake here, so it can park with no
/// deadline while no file is open.
pub fn on_open(wake: Option<Box<dyn Fn()>>) -> Option<Box<dyn Fn()>> {
    ON_OPEN.replace(wake)
}

/// Makes `writer` this thread's writer, for a caller that names its own directory, and answers the
/// one it replaces.
pub fn install(writer: Writer) -> Option<Writer> {
    WRITER.with_borrow_mut(|slot| slot.replace(writer))
}

/// `[debug] store` as one request has it, read where its configuration is and carried to a caller
/// that holds no request context, such as the server's door on a
/// [`Completion`](crate::host::Completion).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Store {
    /// `[debug] spool_max`, the cap the process's writers split.
    pub spool_max: u64,
    /// Whether the request ran in `development`, which is when its input and its response are
    /// recorded (`rule:testing/a-recorded-request-keeps-its-input-with-credentials-replaced`).
    pub development: bool,
    /// `[limits] request_body`, where a recorded body is cut.
    pub body_max: u64,
    /// The armed capture the request matched, which adds what it keeps to a `production` record
    /// and names its id on the `request` line (`rule:testing/a-capture-is-armed-for-a-window`).
    pub capture: Option<nvs_config::capture::Grant>,
}

impl Store {
    /// The gate `config` is under, or `None` when `[debug] store` is off for it. Off costs the one
    /// read [`nvs_config::Request::debug_store`] makes.
    #[must_use]
    pub fn of(config: &nvs_config::Request) -> Option<Self> {
        if !config.debug_store() {
            return None;
        }
        let body_max = match config.limit("request_body", nvs_config::Unit::Bytes) {
            nvs_config::Reading::Read(nvs_config::Quantity::Bytes(bytes)) if bytes > 0 => bytes,
            _ => nvs_config::defaults::LIMITS_REQUEST_BODY,
        };
        Some(Self {
            spool_max: config.debug_spool_max(),
            development: config.mode() == nvs_config::mode::DEVELOPMENT,
            body_max,
            capture: config.capture(),
        })
    }

    /// Whether the record keeps `what`: everything in `development`, and otherwise only what the
    /// capture the request matched keeps.
    #[must_use]
    pub fn keeps(&self, what: nvs_config::capture::Keeps) -> bool {
        self.development || self.capture.is_some_and(|grant| grant.keeps.contains(what))
    }

    /// Whether the record keeps the request's or the response's head or body.
    #[must_use]
    pub fn keeps_input(&self) -> bool {
        use nvs_config::capture::Keeps;
        self.keeps(Keeps::HEADERS) || self.keeps(Keeps::BODIES)
    }
}

/// What a finished request's context knows that its `request` line records, read where it
/// finished and carried to the door that writes the line on a
/// [`Completion`](crate::host::Completion), only while [`Store`] is on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finished {
    /// The highest the request's memory was, in bytes (`Ctx::memory_peak`).
    pub memory_peak: u64,
    /// The ceiling the operator wrote, `[limits] memory` in bytes, or `None` where it had none.
    pub memory_limit: Option<u64>,
    /// The matched route's handler, `Class::method`, or `None` where no route matched.
    pub handler: Option<String>,
    /// The trace the child ran in, which every line it wrote carries: a `run` line joins its
    /// events with it ([`run`]).
    pub trace: crate::TraceContext,
    /// The refusal the door left on the request's carrier, where it left one.
    pub refused: Option<Refused>,
    /// The panic or the limit that stopped it, where one did ([`FaultCause::of`]).
    pub fault: Option<FaultCause>,
}

impl Finished {
    /// What `ctx` knows as it finishes. The limit is the ceiling the operator wrote, so the fatal
    /// reserve is added back.
    #[must_use]
    pub fn read(ctx: &Ctx) -> Self {
        Self {
            memory_peak: ctx.memory_peak() as u64,
            memory_limit: (ctx.memory_limit() != 0)
                .then(|| ctx.memory_limit().saturating_add(ctx.fatal_reserve()) as u64),
            handler: ctx
                .inbound()
                .and_then(crate::Inbound::route)
                .map(|matched| matched.route().handler().to_owned()),
            trace: *ctx.trace_context(),
            refused: ctx
                .inbound()
                .and_then(crate::Inbound::refusal)
                .and_then(Refused::of),
            fault: FaultCause::of(ctx),
        }
    }
}

/// Writes the `fault` event of a request or run that `finished` describes and that ended with
/// `message`, under `store`, where a panic or a limit stopped it. Written before the `request` or
/// `run` line, so the index counts it with the request's other events.
pub fn faulted(store: Store, finished: &Finished, message: Option<&str>) {
    if let (Some(cause), Some(message)) = (finished.fault, message) {
        let line = fault_line(cause, message, unix_micros(SystemTime::now()));
        record_under(store, &finished.trace, line);
    }
}

impl Exception {
    /// The uncaught `thrown`, with its frames and its chain, for a run that holds the throw
    /// itself rather than a [`Failure`](crate::host::Failure).
    #[must_use]
    pub fn thrown(thrown: &crate::Thrown) -> Self {
        let location = thrown.location();
        let (file, line) = location
            .rsplit_once(':')
            .and_then(|(file, line)| Some((file.to_owned(), line.parse().ok()?)))
            .unwrap_or_default();
        Self {
            class: thrown.class_name(),
            message: thrown.report_message(),
            file,
            line,
            stack: thrown.stack(),
        }
    }
}

/// Writes the `run` line for a run that `ctx` ran in the caller's own frame, as `nvs run` does,
/// when `[debug] store` is on for it as it ends. `name` and `exception` are called only then.
pub fn run_in(
    ctx: &Ctx,
    of: RunOf,
    name: impl FnOnce() -> String,
    started: SystemTime,
    outcome: RunOutcome,
    exception: Option<Exception>,
) {
    let Some(store) = ctx.config().and_then(Store::of) else {
        return;
    };
    let finished = Finished::read(ctx);
    let start_us = unix_micros(started);
    // The kept output goes first, so its `body` line is in before the run's row is.
    let output = take_output().map(|(bytes, total)| {
        let offset = total.saturating_sub(u64::try_from(bytes.len()).unwrap_or(u64::MAX));
        let (text, base64) = encoded(&bytes);
        let part = BodyPart {
            of: BodyOf::Output,
            offset,
            text,
            base64,
        };
        record_under(store, &finished.trace, Record::Body(part));
        total
    });
    faulted(
        store,
        &finished,
        exception.as_ref().map(|thrown| thrown.message.as_str()),
    );
    let line = Run {
        of,
        name: name(),
        start_us,
        duration_us: unix_micros(SystemTime::now()).saturating_sub(start_us),
        outcome,
        memory_peak: Some(finished.memory_peak),
        memory_limit: finished.memory_limit,
        exception,
        output,
    };
    record_under(store, &finished.trace, Record::Run(Box::new(line)));
}

/// The most bytes of a run's terminal output its record keeps: the newest ones.
pub const OUTPUT_MAX: usize = 64 << 10;

/// Whether [`keep_output`] armed the keeper, read on every terminal write.
static OUTPUT_ARMED: AtomicBool = AtomicBool::new(false);

/// The newest [`OUTPUT_MAX`] bytes the process wrote to the terminal, and how many it wrote in all.
static OUTPUT: parking_lot::Mutex<(VecDeque<u8>, u64)> =
    parking_lot::Mutex::new((VecDeque::new(), 0));

/// Keeps the newest [`OUTPUT_MAX`] bytes this process writes to its terminal, for `nvs run` and
/// `nvs test`, when `ctx` runs in `development` with `[debug] store` on
/// (`rule:testing/a-run-records-its-tests-and-its-output`). [`run_in`] writes them as the run's
/// output. A server never calls it, so a request's output is never kept here.
///
/// **What it spends:** while armed, at most [`OUTPUT_MAX`] bytes per process. Unarmed, one
/// relaxed load per write to the terminal.
pub fn keep_output(ctx: &Ctx) {
    if ctx
        .config()
        .and_then(Store::of)
        .is_some_and(|store| store.development)
    {
        OUTPUT_ARMED.store(true, Ordering::Relaxed);
    }
}

/// Keeps `bytes`, written to the terminal, when [`keep_output`] armed the keeper.
#[inline]
pub(crate) fn kept(bytes: &[u8]) {
    if !OUTPUT_ARMED.load(Ordering::Relaxed) || bytes.is_empty() {
        return;
    }
    let mut output = OUTPUT.lock();
    let (tail, total) = &mut *output;
    *total = total.saturating_add(u64::try_from(bytes.len()).unwrap_or(u64::MAX));
    let bytes = &bytes[bytes.len().saturating_sub(OUTPUT_MAX)..];
    let over = (tail.len() + bytes.len()).saturating_sub(OUTPUT_MAX);
    tail.drain(..over);
    tail.extend(bytes);
}

/// The kept bytes and the total the terminal was written, and disarms the keeper. `None` when it
/// was never armed. A cut that fell inside a UTF-8 character starts at the next one.
fn take_output() -> Option<(Vec<u8>, u64)> {
    if !OUTPUT_ARMED.swap(false, Ordering::Relaxed) {
        return None;
    }
    let mut output = OUTPUT.lock();
    let (tail, total) = std::mem::take(&mut *output);
    let mut bytes = Vec::from(tail);
    if total > u64::try_from(bytes.len()).unwrap_or(u64::MAX) {
        let skip = bytes
            .iter()
            .take(3)
            .take_while(|byte| (0x80..0xC0).contains(*byte))
            .count();
        bytes.drain(..skip);
    }
    Some((bytes, total))
}

/// Writes the `run` line for a run of kind `of` that ended with `completion` and started at
/// `started`, when `[debug] store` was on for it as it ended
/// (`rule:testing/a-run-is-recorded-like-a-request`). `name` is called only then, so a run
/// nobody records builds no name. A run its task's cancellation stopped is `cancelled`.
pub fn run(
    completion: &crate::host::Completion,
    of: RunOf,
    name: impl FnOnce() -> String,
    started: SystemTime,
    cancelled: bool,
) {
    let (Some(store), Some(finished)) = (completion.store, completion.recorded.as_ref()) else {
        return;
    };
    let outcome = if cancelled {
        RunOutcome::Cancelled
    } else if completion.ok {
        RunOutcome::Ok
    } else {
        RunOutcome::Failed
    };
    if !cancelled {
        faulted(
            store,
            finished,
            completion
                .error
                .as_ref()
                .map(|failure| failure.message.as_str()),
        );
    }
    let start_us = unix_micros(started);
    let line = Run {
        of,
        name: name(),
        start_us,
        duration_us: unix_micros(SystemTime::now()).saturating_sub(start_us),
        outcome,
        memory_peak: Some(finished.memory_peak),
        memory_limit: finished.memory_limit,
        exception: completion
            .error
            .as_ref()
            .filter(|_| !cancelled)
            .map(Exception::of),
        output: None,
    };
    record_under(store, &finished.trace, Record::Run(Box::new(line)));
}

/// One header as a record writes it: its value replaced with [`REDACTED`] when its name is one of
/// the [`CREDENTIALS`] or ends in a credential's name ([`credentials::names_header`]), and read as
/// UTF-8 with each invalid byte replaced. The address in one of [`ADDRESSES`] loses the
/// credentials of its query string.
#[must_use]
pub fn header(name: &str, value: &[u8]) -> (String, String) {
    let is_one_of = |names: &[&str]| names.iter().any(|one| name.eq_ignore_ascii_case(one));
    let value = if is_one_of(&CREDENTIALS) || credentials::names_header(name) {
        REDACTED.to_owned()
    } else {
        let value = String::from_utf8_lossy(value);
        if is_one_of(&ADDRESSES) {
            credentials::redacted_address(&value)
        } else {
            value.into_owned()
        }
    };
    (name.to_owned(), value)
}

/// Writes `record` for the request `ctx` runs, when `[debug] store` is in force for it. A failure
/// is printed once per process and never reaches the request.
pub fn record(ctx: &Ctx, record: Record) {
    if let Some(store) = ctx.config().and_then(Store::of) {
        record_under(store, ctx.trace_context(), record);
    }
}

/// Writes `record` for the request in `trace`, under the gate [`Store::of`] read for it, for a
/// caller that holds no request context. A failure is printed once per process.
pub fn record_under(store: Store, trace: &crate::TraceContext, mut record: Record) {
    record.anchor_files();
    let share = store.spool_max / WRITERS.load(Ordering::Relaxed).max(1);
    let trace = trace.trace_id_hex();
    with_writer(|writer| {
        writer.set_share(share);
        writer.append(Some(&trace), record, Now::read())
    });
}

/// The process's working directory as read and as resolved, read once: the directories
/// [`anchor`] writes a recorded file relative to.
fn working_dirs() -> &'static [PathBuf] {
    static DIRS: OnceLock<Vec<PathBuf>> = OnceLock::new();
    DIRS.get_or_init(|| {
        let _process = Detached::begin();
        let Ok(read) = std::env::current_dir() else {
            return Vec::new();
        };
        let mut dirs = vec![read];
        if let Ok(resolved) = dirs[0].canonicalize()
            && resolved != dirs[0]
        {
            dirs.push(resolved);
        }
        dirs
    })
}

/// Rewrites an absolute `file` under the working directory relative to it, with `/` between its
/// parts as a request's program names them.
fn anchor(file: &mut String) {
    let path = Path::new(file.as_str());
    if !path.has_root() {
        return;
    }
    let Some(rest) = working_dirs()
        .iter()
        .find_map(|dir| path.strip_prefix(dir).ok())
    else {
        return;
    };
    let parts: Vec<_> = rest
        .components()
        .map(|part| part.as_os_str().to_string_lossy())
        .collect();
    if !parts.is_empty() {
        *file = parts.join("/");
    }
}

/// Seals this thread's open file if it is due, and answers when the next one is due. The caller
/// that owns the thread's loop calls it at the time the last answer named.
pub fn seal_due() -> Option<Instant> {
    let now = Instant::now();
    WRITER.with_borrow_mut(|slot| {
        let writer = slot.as_mut()?;
        if let Err(err) = writer.seal_if_due(now) {
            report(&err);
        }
        writer.deadline()
    })
}

/// Seals this thread's open file now: where a run ends, since a thread's local values are not
/// dropped at process exit.
pub fn seal_now() {
    WRITER.with_borrow_mut(|slot| {
        if let Some(writer) = slot.as_mut()
            && let Err(err) = writer.seal()
        {
            report(&err);
        }
    });
}

fn with_writer(write: impl FnOnce(&mut Writer) -> std::io::Result<()>) {
    let opened = WRITER.with_borrow_mut(|slot| {
        if slot.is_none() {
            let _process = Detached::begin();
            let Some(dir) = spool_dir() else {
                return false;
            };
            *slot = Some(Writer::new(dir.to_path_buf(), writer_id(), u64::MAX));
        }
        let Some(writer) = slot.as_mut() else {
            return false;
        };
        let was_open = writer.deadline();
        if let Err(err) = write(writer) {
            report(&err);
        }
        let now_open = writer.deadline();
        now_open.is_some() && now_open != was_open
    });
    // Run once the writer is no longer borrowed, so the wake may call [`seal_due`] at once.
    if opened {
        ON_OPEN.with_borrow(|wake| {
            if let Some(wake) = wake {
                wake();
            }
        });
    }
}

/// What preparing the process's spool found, once per process: the directory, `None` where there is
/// no data folder, or why the spool cannot be used.
fn prepared() -> &'static Result<Option<PathBuf>, SpoolUnusable> {
    static PREPARED: OnceLock<Result<Option<PathBuf>, SpoolUnusable>> = OnceLock::new();
    PREPARED.get_or_init(|| {
        nvs_config::data::current().map_or(Ok(None), |folder| folder.prepare_spool().map(Some))
    })
}

/// Whether why the spool cannot be used has been told once, here or by the caller of [`prepare`].
static TOLD: AtomicBool = AtomicBool::new(false);

/// Prepares the process's spool now, and answers why it cannot be used. A server where
/// `[debug] store` is on calls this at start and writes the answer to its log, because a service's
/// standard error goes nowhere. The first record then prints nothing more. The answer is kept for
/// the life of the process, so a repaired folder is used from the next start.
///
/// # Errors
///
/// Why the spool cannot be used. Nothing is recorded in this process.
pub fn prepare() -> Result<(), &'static SpoolUnusable> {
    match prepared() {
        Ok(_) => Ok(()),
        Err(unusable) => {
            TOLD.store(true, Ordering::Relaxed);
            Err(unusable)
        }
    }
}

/// The process's spool directory, prepared and checked on first use; `None` when it cannot be
/// used, after one warning unless [`prepare`]'s caller has already reported it.
fn spool_dir() -> Option<&'static Path> {
    match prepared() {
        Ok(dir) => dir.as_deref(),
        Err(unusable) => {
            if !TOLD.swap(true, Ordering::Relaxed) {
                let _ = writeln!(std::io::stderr(), "{}", unusable.warning());
            }
            None
        }
    }
}

/// `<pid>-<start>-<thread>`, which a restarted process never repeats.
fn writer_id() -> String {
    static STARTED: OnceLock<u64> = OnceLock::new();
    let started = *STARTED.get_or_init(|| unix_micros(SystemTime::now()) / 1_000);
    let thread = NEXT_THREAD.fetch_add(1, Ordering::Relaxed);
    format!("{}-{started}-{thread}", std::process::id())
}

fn report(err: &std::io::Error) {
    if !REPORTED.swap(true, Ordering::Relaxed) {
        // A write to `stderr` that fails is ignored, as the floor's own is.
        let _ = writeln!(
            std::io::stderr(),
            "warning: a debug record could not be written to the spool: {err}"
        );
    }
}

/// The most of the server's own lines kept before its spool opens ([`open_server_log`]). An older
/// line is dropped for a newer one, and the count dropped is written as a `dropped` line.
pub const SERVER_WAITING_MAX: usize = 256;

/// The server's own lines: waiting for the spool to open, written to it, or not recorded.
enum ServerLog {
    /// The records written before the spool opened, each with its time, and the count dropped.
    Waiting {
        lines: VecDeque<(u64, Record)>,
        lost: u64,
    },
    /// The writer the server's own lines go to, shared by every thread that writes one.
    Open(Writer),
    /// `[debug] store` is off, so no line is kept.
    Off,
}

static SERVER_LOG: parking_lot::Mutex<ServerLog> = parking_lot::Mutex::new(ServerLog::Waiting {
    lines: VecDeque::new(),
    lost: 0,
});

/// Writes one of the server's own log lines, from `source`, to the spool: a line with no trace id
/// that the Logs page shows as the server's. Before [`open_server_log`] the line waits in a buffer
/// of at most [`SERVER_WAITING_MAX`] lines, and where `[debug] store` is off it is not kept. The
/// caller prints the line to standard error as well.
///
/// The line is sealed at once, so it reaches the viewer with no timer on the writing thread. The
/// server writes these lines at its start, its reloads and its failures, not per request, so a file
/// per call is a few files per event. Spends: at most [`SERVER_WAITING_MAX`] lines until the spool
/// opens, then one lock and one small file per call, and nothing where the store is off.
pub fn server_log(
    source: LogSource,
    level: &str,
    message: &str,
    fields: serde_json::Map<String, serde_json::Value>,
) {
    let log = Log {
        level: level.to_owned(),
        message: message.to_owned(),
        fields,
        elided: false,
        source: Some(source),
    };
    server_record(Record::Log(log));
}

/// Writes one record the server wrote about itself, with no trace id, through the writer its own
/// log lines go to ([`server_log`]): a [`Schedule`] or a [`Queue`] snapshot. It waits, and is
/// dropped, as a log line is. Spends what [`server_log`] spends, per call.
pub fn server_record(record: Record) {
    if let Err(err) = SERVER_LOG.lock().push(record, Now::read()) {
        report(&err);
    }
}

/// Whether the server's own records are written to an open spool now. A caller that must do work
/// to build a record, such as a database read, asks this first, so it does no work where
/// `[debug] store` is off or the spool is not open yet.
#[must_use]
pub fn server_records_open() -> bool {
    matches!(*SERVER_LOG.lock(), ServerLog::Open(_))
}

/// Opens the server's own lines to the spool under `store`, and writes the lines that waited for
/// it. With `None`, where `[debug] store` is off, the waiting lines are dropped and later ones are
/// not kept. The server calls it at start and on each reload, so a reload that turns the store on
/// or off is followed, and one that changes `[debug] spool_max` moves this writer's share.
pub fn open_server_log(store: Option<Store>) {
    let mut state = SERVER_LOG.lock();
    let Some(store) = store else {
        *state = ServerLog::Off;
        return;
    };
    let share = store.spool_max / WRITERS.load(Ordering::Relaxed).max(1);
    if let ServerLog::Open(writer) = &mut *state {
        writer.set_share(share);
        return;
    }
    let Some(dir) = spool_dir() else {
        *state = ServerLog::Off;
        return;
    };
    if let Err(err) = state.open(Writer::new(dir.to_path_buf(), writer_id(), share)) {
        report(&err);
    }
}

impl ServerLog {
    /// Keeps `record` until the spool opens, writes and seals it once it has, and drops it where
    /// the store is off.
    fn push(&mut self, record: Record, now: Now) -> std::io::Result<()> {
        match self {
            Self::Waiting { lines, lost } => {
                if lines.len() >= SERVER_WAITING_MAX {
                    lines.pop_front();
                    *lost += 1;
                }
                lines.push_back((now.unix_us, record));
                Ok(())
            }
            Self::Open(writer) => {
                writer.append(None, record, now)?;
                writer.seal()
            }
            Self::Off => Ok(()),
        }
    }

    /// Writes the waiting lines through `writer`, after a `dropped` line with the count the buffer
    /// lost, seals them, and keeps `writer` for the lines to come. Every line is written at the
    /// one instant the clock is read, so a slow machine never passes [`SEAL_AFTER`] between two of
    /// them and splits the batch into a file per line.
    fn open(&mut self, mut writer: Writer) -> std::io::Result<()> {
        let waiting = std::mem::replace(self, Self::Off);
        let mut written = Ok(());
        if let Self::Waiting { lines, lost } = waiting {
            writer.lost.records += lost;
            let instant = Instant::now();
            written = lines.into_iter().try_for_each(|(unix_us, record)| {
                writer.append(None, record, Now { unix_us, instant })
            });
            written = written.and_then(|()| writer.seal());
        }
        *self = Self::Open(writer);
        written
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use super::{
        BODY_CHUNK, BODY_INLINE, Body, BodyOf, BodyPart, CacheTier, Copies, CopyCount, Coverage,
        Dropped, Dump, Event, EventKind, Exception, Frame, Input, Line, Link, Log, Mail, MailPart,
        Now, Outcome, Query, Record, Recorder, Request, Response, Run, RunOf, RunOutcome,
        SEAL_AFTER, Stack, Store, Writer,
    };

    const TRACE: &str = "4bf92f3577b34da6a3ce929d0e0e4736";

    /// An uncaught capability denial names the cause `capability`, and no other throw does.
    #[test]
    fn refusal_cause_capability() {
        let denied = "Core\\Mail::send needs the capability `mail.send` for shop, which is not \
                      granted\nhelp: add `send = [\"shop\"]` under `[capabilities.mail]` in nvs.toml";
        assert_eq!(
            super::Refused::thrown("RuntimeError", denied),
            Some(super::Refused::Capability)
        );
        assert_eq!(super::Refused::thrown("Shop\\OutOfStock", denied), None);
        assert_eq!(
            super::Refused::thrown("RuntimeError", "item 7 is out of stock"),
            None
        );
    }

    /// The line of a failed request has the start of a long message, because no memory limit
    /// counts it. A denial that was cut in its first line still names the cause `capability`.
    #[test]
    fn a_recorded_exception_has_the_start_of_a_long_message() {
        let of = |message: String| {
            Exception::of(&crate::host::Failure {
                class: "RuntimeError".to_owned(),
                message,
                limit: None,
                location: "app.nvs:3".to_owned(),
                stack: None,
                retry: None,
            })
        };
        let long = of("m".repeat(4 << 20));
        assert!(
            long.message.len() < crate::floor::MESSAGE_MAX + 64,
            "{} bytes of the message are recorded",
            long.message.len()
        );
        assert!(long.message.ends_with(" bytes]"));
        assert_eq!(of("short".to_owned()).message, "short");

        let path = "p".repeat(20 << 10);
        let denied = of(format!(
            "Core\\IO::read needs the capability `fs.read` for {path}, which is not granted\n\
             help: add it"
        ));
        assert_eq!(
            super::Refused::thrown(&denied.class, &denied.message),
            Some(super::Refused::Capability)
        );
    }

    /// A refusal the door left on the carrier for a program names its cause, and the second run
    /// after a limit names none.
    #[test]
    fn refusal_cause_left_on_the_carrier() {
        use crate::routes::Refusal;
        for (refusal, cause) in [
            (Refusal::Csrf, Some(super::Refused::Csrf)),
            (Refusal::BodyTooLarge, Some(super::Refused::BodyLimit)),
            (Refusal::UnknownMethod, Some(super::Refused::Method)),
            (Refusal::Limit, None),
        ] {
            assert_eq!(super::Refused::of(refusal), cause, "{refusal:?}");
        }
        let names: Vec<&str> = super::Refused::ALL.iter().map(|c| c.name()).collect();
        for cause in super::Refused::ALL {
            let line = serde_json::to_string(&cause).expect("a cause serializes");
            assert_eq!(line, format!("\"{}\"", cause.name()));
        }
        assert_eq!(names.len(), 9);
    }

    /// A clock reading `ms` milliseconds after `base`, on both clocks.
    fn at(base: Instant, ms: u64) -> Now {
        Now {
            unix_us: 1_700_000_000_000_000 + ms * 1_000,
            instant: base + Duration::from_millis(ms),
        }
    }

    fn log(message: &str) -> Record {
        Record::Log(Log {
            level: "info".to_owned(),
            message: message.to_owned(),
            fields: serde_json::Map::new(),
            elided: false,
            source: None,
        })
    }

    /// Every file in `dir`, by name.
    fn files(dir: &Path) -> Vec<PathBuf> {
        let mut found: Vec<PathBuf> = std::fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect();
        found.sort();
        found
    }

    fn lines(path: &Path) -> Vec<Line> {
        std::fs::read_to_string(path)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    fn name(path: &Path) -> String {
        path.file_name().unwrap().to_string_lossy().into_owned()
    }

    /// The server's lines written before the spool opens wait, at most [`SERVER_WAITING_MAX`] of
    /// them, and reach the spool with no trace id when it opens, after a `dropped` line with the
    /// count the buffer lost. A line written after that is sealed at once.
    #[test]
    fn server_log_reaches_the_spool_after_waiting_and_counts_what_it_dropped() {
        use super::{LogSource, SERVER_WAITING_MAX, ServerLog};
        let dir = nvs_repo::scratch("spool-server-log");
        let base = Instant::now();
        let line = |n: usize| Log {
            level: "warn".to_owned(),
            message: format!("line {n}"),
            fields: serde_json::Map::new(),
            elided: false,
            source: Some(LogSource::Reload),
        };
        let mut state = ServerLog::Waiting {
            lines: std::collections::VecDeque::new(),
            lost: 0,
        };
        let more = 2;
        for n in 0..SERVER_WAITING_MAX + more {
            state.push(Record::Log(line(n)), at(base, 0)).unwrap();
        }
        assert!(
            files(&dir).is_empty(),
            "nothing is written before the spool opens"
        );

        state
            .open(Writer::new(dir.to_path_buf(), "1-2-9".to_owned(), u64::MAX))
            .unwrap();
        let sealed = files(&dir);
        assert_eq!(sealed.len(), 1, "{sealed:?}");
        let written = lines(&sealed[0]);
        assert_eq!(written.len(), SERVER_WAITING_MAX + 1);
        assert_eq!(
            written[0].record,
            Record::Dropped(Dropped {
                records: u64::try_from(more).unwrap(),
                files: 0
            })
        );
        assert!(written.iter().all(|line| line.trace.is_none()));
        let Record::Log(first) = &written[1].record else {
            panic!("the first waiting line is a log line: {:?}", written[1]);
        };
        assert_eq!(
            first.message,
            format!("line {more}"),
            "the oldest lines were dropped"
        );
        assert_eq!(first.source, Some(LogSource::Reload));

        state.push(Record::Log(line(0)), at(base, 1)).unwrap();
        assert_eq!(
            files(&dir).len(),
            2,
            "a line after the open is sealed at once"
        );
    }

    #[test]
    fn two_writers_never_share_a_file() {
        let dir = nvs_repo::scratch("spool-two-writers");
        let base = Instant::now();
        let mut first = Writer::new(dir.to_path_buf(), "1-2-0".to_owned(), u64::MAX);
        let mut second = Writer::new(dir.to_path_buf(), "1-2-1".to_owned(), u64::MAX);
        for ms in 0..3 {
            first
                .append(Some(TRACE), log("first"), at(base, ms))
                .unwrap();
            second
                .append(Some(TRACE), log("second"), at(base, ms))
                .unwrap();
        }
        first.seal().unwrap();
        second.seal().unwrap();

        let found = files(&dir);
        assert_eq!(
            found.iter().map(|path| name(path)).collect::<Vec<_>>(),
            ["1-2-0.0.spool", "1-2-1.0.spool"]
        );
        for path in &found {
            let writer = name(path).split('.').next().unwrap().to_owned();
            let read = lines(path);
            assert_eq!(read.len(), 3, "{}", path.display());
            assert!(read.iter().all(|line| line.writer == writer));
            assert_eq!(
                read.iter().map(|line| line.seq).collect::<Vec<_>>(),
                [0, 1, 2]
            );
        }
    }

    #[test]
    fn a_sealed_file_is_never_written_again() {
        let dir = nvs_repo::scratch("spool-sealed");
        let base = Instant::now();
        let mut writer = Writer::new(dir.to_path_buf(), "1-2-0".to_owned(), u64::MAX);
        assert_eq!(
            writer.deadline(),
            None,
            "a writer with no record has no file"
        );
        assert!(files(&dir).is_empty());

        writer.append(Some(TRACE), log("one"), at(base, 0)).unwrap();
        assert_eq!(writer.deadline(), Some(base + SEAL_AFTER));
        assert_eq!(name(&files(&dir)[0]), "1-2-0.0.open");
        let late = u64::try_from(SEAL_AFTER.as_millis()).unwrap();
        writer.seal_if_due(base + SEAL_AFTER).unwrap();
        let sealed = dir.join("1-2-0.0.spool");
        let before = std::fs::read(&sealed).unwrap();

        writer
            .append(Some(TRACE), log("two"), at(base, late + 1))
            .unwrap();
        writer.seal().unwrap();
        assert_eq!(
            std::fs::read(&sealed).unwrap(),
            before,
            "the sealed file is unchanged"
        );
        let second = lines(&dir.join("1-2-0.1.spool"));
        assert_eq!(second.len(), 1);
        assert_eq!(second[0].seq, 1);
    }

    #[test]
    fn the_cap_evicts_oldest_first_and_counts_what_it_dropped() {
        let dir = nvs_repo::scratch("spool-cap");
        let base = Instant::now();
        let probe = Writer::new(dir.to_path_buf(), "1-2-0".to_owned(), u64::MAX);
        let one = probe.length(Some(TRACE), &log("0"), at(base, 0)).unwrap();
        drop(probe);
        // Room for three files of one line each, and the `dropped` line's reserve.
        let mut writer = Writer::new(dir.to_path_buf(), "1-2-0".to_owned(), 3 * one + 256);
        let step = u64::try_from(SEAL_AFTER.as_millis()).unwrap();
        for index in 0..5 {
            // Each record lands past the last file's deadline, so each file holds one line.
            writer
                .append(Some(TRACE), log(&index.to_string()), at(base, index * step))
                .unwrap();
        }
        writer.seal().unwrap();

        let names: Vec<String> = files(&dir).iter().map(|path| name(path)).collect();
        assert!(
            !names.contains(&"1-2-0.0.spool".to_owned()),
            "the oldest file is evicted first: {names:?}"
        );
        let all: Vec<Line> = files(&dir).iter().flat_map(|path| lines(path)).collect();
        let dropped: Dropped = all
            .iter()
            .filter_map(|line| match line.record {
                Record::Dropped(dropped) => Some(dropped),
                _ => None,
            })
            .fold(Dropped::default(), |sum, each| Dropped {
                records: sum.records + each.records,
                files: sum.files + each.files,
            });
        let kept = all
            .iter()
            .filter(|line| matches!(line.record, Record::Log(_)))
            .count();
        assert_eq!(
            u64::try_from(kept).unwrap() + dropped.records,
            5,
            "every record is either kept or counted as dropped: {all:?}"
        );
        assert_eq!(
            dropped.files, dropped.records,
            "one record per evicted file"
        );
        assert!(dropped.files >= 1);
        assert!(all.iter().all(|line| match line.record {
            Record::Dropped(_) => line.trace.is_none(),
            _ => line.trace.as_deref() == Some(TRACE),
        }));
    }

    #[test]
    fn a_file_the_ingester_deleted_is_not_counted_as_dropped() {
        let dir = nvs_repo::scratch("spool-ingested");
        let base = Instant::now();
        let probe = Writer::new(dir.to_path_buf(), "1-2-0".to_owned(), u64::MAX);
        let one = probe.length(Some(TRACE), &log("0"), at(base, 0)).unwrap();
        drop(probe);
        let mut writer = Writer::new(dir.to_path_buf(), "1-2-0".to_owned(), one + 256);
        writer.append(Some(TRACE), log("0"), at(base, 0)).unwrap();
        writer.seal().unwrap();
        std::fs::remove_file(dir.join("1-2-0.0.spool")).unwrap();
        writer.append(Some(TRACE), log("1"), at(base, 1)).unwrap();
        writer.seal().unwrap();

        let all = lines(&dir.join("1-2-0.1.spool"));
        assert_eq!(all.len(), 1, "no `dropped` line: {all:?}");
    }

    #[cfg_attr(
        miri,
        ignore = "it renders a record of `LINE_MAX` bytes, which Miri takes more than five minutes to do"
    )]
    #[test]
    fn a_record_too_long_for_a_line_is_written_elided() {
        let dir = nvs_repo::scratch("spool-elided");
        let mut writer = Writer::new(dir.to_path_buf(), "1-2-0".to_owned(), u64::MAX);
        let tree = serde_json::Value::String("x".repeat(super::LINE_MAX));
        writer
            .append(
                Some(TRACE),
                Record::Dump(Dump {
                    file: "app.nvs".to_owned(),
                    line: 3,
                    tree,
                    elided: false,
                    withheld: false,
                }),
                Now::read(),
            )
            .unwrap();
        writer.seal().unwrap();

        let all = lines(&files(&dir)[0]);
        let Record::Dump(dump) = &all[0].record else {
            panic!("a dump: {all:?}");
        };
        assert!(dump.elided);
        assert_eq!(dump.tree, serde_json::Value::Null);
    }

    fn snapshot_of(written: &str) -> Arc<nvs_config::Snapshot> {
        let table: toml::Table = written.parse().expect("the case writes valid TOML");
        Arc::new(nvs_config::Snapshot {
            config: table
                .clone()
                .try_into()
                .expect("the case writes a block this tree has"),
            table,
            ..nvs_config::Snapshot::default()
        })
    }

    #[test]
    fn with_the_gate_off_no_file_is_created() {
        let dir = nvs_repo::scratch("spool-gate");
        super::install(Writer::new(dir.to_path_buf(), "1-2-0".to_owned(), u64::MAX));

        let mut ctx = crate::Ctx::buffered();
        super::record(&ctx, log("no configuration"));
        ctx.set_config(snapshot_of(""));
        super::record(&ctx, log("store unset"));
        ctx.set_config(snapshot_of("[debug]\nstore = false\n"));
        super::record(&ctx, log("store off"));
        super::seal_now();
        assert!(files(&dir).is_empty(), "{:?}", files(&dir));

        ctx.set_config(snapshot_of("[debug]\nstore = true\n"));
        super::record(&ctx, log("store on"));
        super::seal_now();
        assert_eq!(files(&dir).len(), 1);
        drop(super::WRITER.with_borrow_mut(Option::take));
    }

    /// A record sets its writer's share from the written `[debug] spool_max`, split between the
    /// process's writers, so a changed cap is kept from the next record on.
    // covers: directive:debug.spool_max
    #[test]
    fn a_record_keeps_its_writer_to_the_written_cap() {
        let dir = nvs_repo::scratch("spool-written-cap");
        super::install(Writer::new(dir.to_path_buf(), "1-2-0".to_owned(), u64::MAX));
        let mut ctx = crate::Ctx::buffered();
        for (written, cap) in [("8M", 8_u64 << 20), ("4M", 4 << 20)] {
            ctx.set_config(snapshot_of(&format!(
                "[debug]\nstore = true\nspool_max = \"{written}\"\n"
            )));
            super::record(&ctx, log(written));
            let share = super::WRITER
                .with_borrow(|slot| slot.as_ref().expect("the writer this case installed").share);
            assert_eq!(
                share,
                cap / super::WRITERS.load(super::Ordering::Relaxed).max(1),
                "for {written}"
            );
        }
        drop(super::WRITER.with_borrow_mut(Option::take));
    }

    /// The writer's open file, its buffer and its list of sealed files outlive the request that
    /// records, so none of their bytes is charged to it, and an eviction credits it with none.
    #[test]
    fn a_request_is_charged_for_nothing_the_writer_keeps() {
        let dir = nvs_repo::scratch("spool-charge");
        super::install(Writer::new(dir.to_path_buf(), "1-2-0".to_owned(), u64::MAX));
        let mut ctx = crate::Ctx::buffered();
        ctx.set_config(snapshot_of("[debug]\nstore = true\n"));

        let before = crate::budget::live_bytes();
        super::record(&ctx, log("opens the file"));
        assert_eq!(crate::budget::live_bytes(), before, "a file is open");
        super::seal_now();
        assert_eq!(crate::budget::live_bytes(), before, "a file is sealed");
        super::WRITER.with_borrow_mut(|slot| {
            let writer = slot.as_mut().expect("the writer this case installed");
            writer.set_share(0);
            writer.make_room(1).expect("the sealed file is deleted");
            assert!(writer.sealed.is_empty(), "{:?}", writer.sealed);
        });
        assert_eq!(crate::budget::live_bytes(), before, "a file is evicted");
        drop(super::WRITER.with_borrow_mut(Option::take));
    }

    /// The sealing task parks with no deadline, so the wake it names runs each time a file opens,
    /// and only then. `record` reads the real clock, so a slow run may pass [`SEAL_AFTER`] between
    /// two records and open a second file: the wakes are counted against the files opened. For the
    /// same reason the open file is read from the writer's deadline, never through `seal_due`,
    /// which seals a file older than [`SEAL_AFTER`], as every file is under Miri.
    #[test]
    fn the_wake_runs_when_a_file_opens_and_not_on_each_record() {
        let dir = nvs_repo::scratch("spool-wake");
        super::install(Writer::new(dir.to_path_buf(), "1-2-0".to_owned(), u64::MAX));
        let woken = std::rc::Rc::new(std::cell::Cell::new(0));
        let previous = super::on_open(Some(Box::new({
            let woken = std::rc::Rc::clone(&woken);
            move || woken.set(woken.get() + 1)
        })));

        let mut ctx = crate::Ctx::buffered();
        ctx.set_config(snapshot_of("[debug]\nstore = true\n"));
        super::record(&ctx, log("first"));
        super::record(&ctx, log("second"));
        let opened = files(&dir).len();
        assert_eq!(woken.get(), opened, "{:?}", files(&dir));
        let deadline = super::WRITER.with_borrow(|slot| slot.as_ref().and_then(Writer::deadline));
        assert!(deadline.is_some(), "a file is open");

        super::seal_now();
        assert_eq!(super::seal_due(), None);
        super::record(&ctx, log("third"));
        assert_eq!(woken.get(), opened + 1, "{:?}", files(&dir));

        super::seal_now();
        super::on_open(previous);
        drop(super::WRITER.with_borrow_mut(Option::take));
    }

    /// With the gate on a request files its span events whatever the head draw said, and with it
    /// off only the draw decides.
    #[test]
    fn with_the_gate_on_a_request_records_its_spans_unsampled() {
        let mut ctx = crate::Ctx::buffered();
        assert!(
            !ctx.trace_context().sampled(),
            "a fresh context is not sampled"
        );
        ctx.set_config(snapshot_of("[debug]\nstore = false\n"));
        assert!(!ctx.records_spans());
        ctx.set_config(snapshot_of("[debug]\nstore = true\n"));
        assert!(ctx.records_spans());
    }

    /// One line of each kind, as `crates/nvs-cli/tests/fixtures/debug/one-of-each.spool` holds them.
    fn one_of_each() -> Vec<Record> {
        let request = Record::Request(Box::new(Request {
            span: Some("00f067aa0ba902b7".to_owned()),
            start_us: 1_700_000_000_000_000,
            duration_us: 1_250,
            method: "POST".to_owned(),
            route: Some("/orders/{id}".to_owned()),
            path: "/orders/7".to_owned(),
            status: 500,
            memory_peak: Some(1_048_576),
            memory_limit: Some(134_217_728),
            handler: Some("Shop\\Orders::create".to_owned()),
            bytes_in: Some(34),
            bytes_out: Some(3),
            refused: None,
            capture: None,
            exception: Some(Exception {
                class: "Shop\\OutOfStock".to_owned(),
                message: "item 7 is out of stock".to_owned(),
                file: "src/Shop/Orders.nvs".to_owned(),
                line: 42,
                stack: Stack {
                    frames: vec![
                        Frame {
                            function: "Shop\\Stock::take".to_owned(),
                            file: Some("src/Shop/Stock.nvs".to_owned()),
                            line: Some(18),
                        },
                        Frame {
                            function: "Shop\\Orders::create".to_owned(),
                            file: Some("src/Shop/Orders.nvs".to_owned()),
                            line: Some(42),
                        },
                    ],
                    frames_cut: false,
                    previous: vec![Link {
                        class: "Shop\\StockError".to_owned(),
                        message: "no row for item 7".to_owned(),
                        file: Some("src/Shop/Stock.nvs".to_owned()),
                        line: Some(11),
                        frames: vec![Frame {
                            function: "Shop\\Stock::row".to_owned(),
                            file: Some("src/Shop/Stock.nvs".to_owned()),
                            line: Some(11),
                        }],
                        frames_cut: false,
                    }],
                    previous_cut: false,
                },
            }),
            input: Some(Input {
                query: "page=2".to_owned(),
                headers: vec![
                    ("Content-Type".to_owned(), "application/json".to_owned()),
                    ("Authorization".to_owned(), super::REDACTED.to_owned()),
                ],
                body: Body {
                    declared: Some(34),
                    ..Body::of(br#"{"item":7,"password":"[redacted]"}"#, false)
                },
            }),
            response: Some(Response {
                headers: vec![("Content-Type".to_owned(), "text/plain".to_owned())],
                body: Body {
                    read: true,
                    chunks: Some(1),
                    ..Body::default()
                },
            }),
        }));
        let body = Record::Body(BodyPart {
            of: BodyOf::Response,
            offset: 0,
            text: None,
            base64: Some("/wAB".to_owned()),
        });
        let event = Record::Event(Box::new(Event {
            event: EventKind::Query,
            label: "sqlite main SELECT * FROM items WHERE id = ?".to_owned(),
            start_us: 1_700_000_000_000_100,
            end_us: 1_700_000_000_000_400,
            status: None,
            query: Some(Query {
                driver: "sqlite".to_owned(),
                sql: "SELECT * FROM items WHERE id = ?".to_owned(),
                rows: Some(1),
                site: Some(super::QuerySite {
                    file: "src/Shop/Orders.nvs".to_owned(),
                    line: 12,
                    hash: "af1349b9f5f9a1a6a0404dea36dcc9499bcb25c9adc112b7cc9a93cae41f3262"
                        .to_owned(),
                }),
            }),
            target: None,
            site: None,
            outcome: Outcome::default(),
        }));
        let cache = Record::Event(Box::new(Event {
            event: EventKind::Cache,
            label: "Core\\Cache\\Store::get".to_owned(),
            start_us: 1_700_000_000_000_450,
            end_us: 1_700_000_000_000_460,
            status: None,
            query: None,
            target: Some("item:7".to_owned()),
            site: Some(super::QuerySite {
                file: "src/Shop/Orders.nvs".to_owned(),
                line: 14,
                hash: "af1349b9f5f9a1a6a0404dea36dcc9499bcb25c9adc112b7cc9a93cae41f3262".to_owned(),
            }),
            outcome: Outcome {
                hit: Some(true),
                tier: Some(CacheTier::Memory),
                ..Outcome::default()
            },
        }));
        let dump = Record::Dump(Dump {
            file: "src/Shop/Orders.nvs".to_owned(),
            line: 40,
            tree: serde_json::json!({"class": "Shop\\Item", "fields": {"id": 7, "stock": 0}}),
            elided: false,
            withheld: false,
        });
        let mut fields = serde_json::Map::new();
        fields.insert("item".to_owned(), serde_json::json!(7));
        let log = Record::Log(Log {
            level: "warning".to_owned(),
            message: "stock is empty".to_owned(),
            fields,
            elided: false,
            source: None,
        });
        let coverage = Record::Coverage(Coverage {
            span: Some("00f067aa0ba902b7".to_owned()),
            files: [(
                "src/Shop/Orders.nvs".to_owned(),
                [(40, 1), (42, 1)].into_iter().collect(),
            )]
            .into_iter()
            .collect(),
            elided: false,
        });
        let copies = Record::Copies(Copies {
            span: Some("00f067aa0ba902b7".to_owned()),
            sites: vec![CopyCount {
                file: "src/Shop/Orders.nvs".to_owned(),
                line: 44,
                hash: "af1349b9f5f9a1a6a0404dea36dcc9499bcb25c9adc112b7cc9a93cae41f3262".to_owned(),
                reason: "still_used".to_owned(),
                copies: 2,
                units: 6,
            }],
            elided: false,
        });
        let mail = Record::Event(Box::new(Event {
            event: EventKind::Mail,
            label: "Core\\Mail::send".to_owned(),
            start_us: 1_700_000_000_000_500,
            end_us: 1_700_000_000_000_900,
            status: None,
            query: None,
            target: None,
            site: None,
            outcome: Outcome {
                recipients: Some(2),
                ok: Some(true),
                ..Outcome::default()
            },
        }));
        let queue = Record::Event(Box::new(Event {
            event: EventKind::Queue,
            label: "Core\\Queue::push".to_owned(),
            start_us: 1_700_000_000_000_950,
            end_us: 1_700_000_000_000_990,
            status: None,
            query: None,
            target: None,
            site: None,
            outcome: Outcome {
                queue: Some("mail".to_owned()),
                job: Some("jobs/receipt.nvs".to_owned()),
                delay_ms: Some(60_000),
                ..Outcome::default()
            },
        }));
        let run = Record::Run(Box::new(Run {
            of: RunOf::Queue,
            name: "jobs/receipt.nvs".to_owned(),
            start_us: 1_700_000_060_000_000,
            duration_us: 8_400,
            outcome: RunOutcome::Failed,
            memory_peak: Some(524_288),
            memory_limit: Some(67_108_864),
            exception: Some(Exception {
                class: "Shop\\MailDown".to_owned(),
                message: "the mail server did not answer".to_owned(),
                file: "jobs/receipt.nvs".to_owned(),
                line: 9,
                stack: Stack {
                    frames: vec![Frame {
                        function: "{main}".to_owned(),
                        file: Some("jobs/receipt.nvs".to_owned()),
                        line: Some(9),
                    }],
                    ..Stack::default()
                },
            }),
            output: None,
        }));
        let captured = Record::Mail(Box::new(Mail {
            endpoint: "outbox".to_owned(),
            message_id: "5f0c2a9e4b7d41e3a8c6d2f1e0b9a7c3@example.com".to_owned(),
            from: "noreply@example.com".to_owned(),
            from_name: Some("Shop".to_owned()),
            to: vec!["ada@example.com".to_owned()],
            bcc: vec!["archive@example.com".to_owned()],
            subject: "Your receipt".to_owned(),
            text: "Thank you.\n".to_owned(),
            html_written: Some(
                "<style>p { color: #333 } .dark { color: #fff }</style><p>Thank you.</p>"
                    .to_owned(),
            ),
            html: Some(
                "<style>.dark { color: #fff; }</style><p style=\"color: #333\">Thank you.</p>"
                    .to_owned(),
            ),
            kept_css: vec![".dark { color: #fff; }".to_owned()],
            unused_css: vec![".dark { color: #fff; }".to_owned()],
            attachments: vec![MailPart {
                name: "receipt.csv".to_owned(),
                media_type: "text/csv".to_owned(),
                content_id: None,
                size: 10,
                base64: "ZGF5LHRvdGFsCg==".to_owned(),
            }],
            in_reply_to: Some("0a@example.com".to_owned()),
            auto_submitted: true,
            ..Mail::default()
        }));
        let dropped = Record::Dropped(Dropped {
            records: 3,
            files: 1,
        });
        let profile = Record::Profile(super::Profile {
            path: "/srv/shop/orders.speedscope.json".to_owned(),
            file: "src/Shop/Orders.nvs".to_owned(),
            line: 12,
        });
        let trace = Record::Trace(super::Trace {
            path: "/srv/shop/orders.trace.jsonl".to_owned(),
            file: "src/Shop/Orders.nvs".to_owned(),
            line: 13,
        });
        let test = Record::Test(super::Test {
            class: "Shop\\OrdersTest".to_owned(),
            name: "totalIncludesTax".to_owned(),
            file: "tests/OrdersTest.nvs".to_owned(),
            line: 8,
            outcome: super::TestOutcome::Failed,
            duration_us: 1_250,
            message: Some("expected 119, got 100".to_owned()),
        });
        let schedule = Record::Schedule(super::Schedule {
            entries: vec![
                super::ScheduleEntry {
                    name: "send-receipts".to_owned(),
                    script: "jobs/receipts.nvs".to_owned(),
                    cron: Some("*/5 * * * *".to_owned()),
                    on: None,
                    timezone: Some("Europe/Vienna".to_owned()),
                    fleet: false,
                    armed: true,
                    reason: None,
                    next_us: Some(1_700_000_300_000_000),
                    last: Some(super::ScheduleFire {
                        at_us: 1_700_000_000_000_000,
                        outcome: super::FireOutcome::NotStarted,
                        message: Some("jobs/receipts.nvs does not compile".to_owned()),
                    }),
                },
                super::ScheduleEntry {
                    name: "nightly-report".to_owned(),
                    script: "jobs/report.nvs".to_owned(),
                    cron: Some("0 3 * * *".to_owned()),
                    on: None,
                    timezone: None,
                    fleet: true,
                    armed: false,
                    reason: Some("its lease needs a shared store".to_owned()),
                    next_us: None,
                    last: None,
                },
            ],
        });
        let queues = Record::Queue(super::Queue {
            connection: "main".to_owned(),
            queues: vec![super::QueueState {
                name: "mail".to_owned(),
                pending: 4,
                due: 3,
                failed: 1,
                dead: 1,
                dead_jobs: vec![super::DeadJob {
                    id: 17,
                    job: "jobs/send.nvs".to_owned(),
                    at_us: 1_700_000_100_000_000,
                    attempts: 5,
                    error: "Shop\\MailDown: down".to_owned(),
                }],
            }],
        });
        vec![
            body, request, event, cache, dump, log, coverage, copies, mail, queue, run, captured,
            profile, trace, test, schedule, queues, dropped,
        ]
    }

    /// A scheduled run's script is compiled from an absolute path, and its exception, frames,
    /// chain and dumps are recorded relative to the working directory, as a request's are. A file
    /// already relative, and one outside the directory, is left as it is.
    #[test]
    #[cfg_attr(miri, ignore = "Miri's isolation refuses the working directory")]
    fn a_runs_files_are_written_relative_to_the_working_directory() {
        // The directory `anchor` writes relative to, as the process read it.
        let cwd = super::working_dirs()
            .first()
            .cloned()
            .expect("the working directory");
        let inside = cwd
            .join("jobs")
            .join("receipt.nvs")
            .to_string_lossy()
            .into_owned();
        // The root of the working directory's own path: absolute, and outside the directory.
        let outside = cwd
            .ancestors()
            .last()
            .expect("an absolute path has a root")
            .join("elsewhere")
            .join("elsewhere.nvs")
            .to_string_lossy()
            .into_owned();
        let frame = |file: &str| Frame {
            function: "{main}".to_owned(),
            file: Some(file.to_owned()),
            line: Some(9),
        };
        let mut run = Record::Run(Box::new(Run {
            of: RunOf::Schedule,
            name: "send-receipts".to_owned(),
            start_us: 1,
            duration_us: 1,
            outcome: RunOutcome::Failed,
            memory_peak: None,
            memory_limit: None,
            output: None,
            exception: Some(Exception {
                class: "Shop\\MailDown".to_owned(),
                message: "down".to_owned(),
                file: inside.clone(),
                line: 9,
                stack: Stack {
                    frames: vec![frame(&inside), frame("src/Mail.nvs"), frame(&outside)],
                    previous: vec![Link {
                        class: "Shop\\Timeout".to_owned(),
                        message: "slow".to_owned(),
                        file: Some(inside.clone()),
                        line: Some(4),
                        frames: vec![frame(&inside)],
                        frames_cut: false,
                    }],
                    ..Stack::default()
                },
            }),
        }));
        run.anchor_files();
        let Record::Run(run) = run else {
            unreachable!("the record is a run")
        };
        let exception = run.exception.expect("the exception");
        assert_eq!(exception.file, "jobs/receipt.nvs");
        let files: Vec<_> = exception
            .stack
            .frames
            .iter()
            .map(|frame| frame.file.as_deref())
            .collect();
        let relative_outside = outside.starts_with(cwd.to_string_lossy().as_ref());
        if !relative_outside {
            assert_eq!(
                files,
                [
                    Some("jobs/receipt.nvs"),
                    Some("src/Mail.nvs"),
                    Some(outside.as_str())
                ]
            );
        }
        let link = &exception.stack.previous[0];
        assert_eq!(link.file.as_deref(), Some("jobs/receipt.nvs"));
        assert_eq!(link.frames[0].file.as_deref(), Some("jobs/receipt.nvs"));
        let mut dump = Record::Dump(Dump {
            file: inside,
            line: 3,
            tree: serde_json::Value::Null,
            elided: false,
            withheld: false,
        });
        dump.anchor_files();
        let Record::Dump(dump) = dump else {
            unreachable!("the record is a dump")
        };
        assert_eq!(dump.file, "jobs/receipt.nvs");
    }

    /// The sample spool the ingester's tests read is exactly what this writer writes, and every line
    /// of it reads back as the record it was written from.
    #[test]
    fn the_sample_spool_is_what_the_writer_writes() {
        let dir = nvs_repo::scratch("spool-sample");
        let base = Instant::now();
        let mut writer = Writer::new(
            dir.to_path_buf(),
            "4242-1700000000000-0".to_owned(),
            u64::MAX,
        );
        for (index, record) in one_of_each().into_iter().enumerate() {
            let trace = (!matches!(
                record,
                Record::Dropped(_) | Record::Schedule(_) | Record::Queue(_)
            ))
            .then_some(TRACE);
            writer
                .append(trace, record, at(base, u64::try_from(index).unwrap()))
                .unwrap();
        }
        writer.seal().unwrap();
        let written = std::fs::read_to_string(dir.join("4242-1700000000000-0.0.spool")).unwrap();

        let sample = nvs_repo::path("crates/nvs-cli/tests/fixtures/debug/one-of-each.spool");
        let committed = std::fs::read_to_string(&sample).unwrap_or_default();
        if committed != written {
            std::fs::create_dir_all(sample.parent().unwrap()).unwrap();
            std::fs::write(&sample, &written).unwrap();
            panic!(
                "{} was not what the writer writes, and is rewritten; review it and commit it",
                sample.display()
            );
        }
        let read: Vec<Record> = written
            .lines()
            .map(|line| serde_json::from_str::<Line>(line).unwrap().record)
            .collect();
        assert_eq!(read, one_of_each());
    }

    /// The output keeper keeps the newest [`OUTPUT_MAX`] bytes and counts them all, a cut inside a
    /// character starts at the next one, and an unarmed keeper keeps nothing. It is the one test
    /// that arms the process's keeper.
    #[test]
    fn test_results_recorded_output_keeps_its_newest_bytes() {
        use super::OUTPUT_MAX;
        use std::sync::atomic::Ordering;
        super::kept(b"before it is armed");
        assert_eq!(
            super::take_output(),
            None,
            "an unarmed keeper keeps nothing"
        );

        super::OUTPUT_ARMED.store(true, Ordering::Relaxed);
        // `é` is two bytes, so a cut at an odd count of them falls inside one.
        let first = "é".repeat(OUTPUT_MAX / 2);
        super::kept(first.as_bytes());
        super::kept(b"x");
        super::kept(b"the newest line\n");
        let (bytes, total) = super::take_output().expect("the armed keeper's bytes");
        assert_eq!(total, u64::try_from(OUTPUT_MAX + 17).unwrap());
        assert!(bytes.len() <= OUTPUT_MAX && bytes.len() >= OUTPUT_MAX - 3);
        let text = std::str::from_utf8(&bytes).expect("the cut starts at a character");
        assert!(text.ends_with("éxthe newest line\n"));
        assert_eq!(super::take_output(), None, "taking the output disarms it");
    }

    /// A request body's redacted ranges are replaced once each when it is written, a range past
    /// the cap is cut to it, and a withheld body is recorded as read with no bytes.
    #[test]
    fn a_request_recorder_replaces_each_redacted_range_or_withholds_the_bytes() {
        let store = |body_max| Store {
            spool_max: u64::MAX,
            development: true,
            body_max,
            capture: None,
        };
        let trace = crate::TraceContext::started();
        let sent = br#"{"a":"s1","b":"s2"}"#;

        let mut whole = Recorder::new(BodyOf::Request, store(64), trace);
        whole.check_credentials(Some("application/json"));
        whole.push(sent);
        whole.redact(&[5..9, 6..7], b"\"[redacted]\"");
        whole.redact(&[14..18, 5..9, 6..8], b"\"[redacted]\"");
        assert_eq!(
            whole.finish(None),
            Body::of(br#"{"a":"[redacted]","b":"[redacted]"}"#, false)
        );

        let mut cut = Recorder::new(BodyOf::Request, store(16), trace);
        cut.check_credentials(Some("application/json"));
        cut.push(sent);
        cut.redact(&[14..18, 15..16], b"\"[redacted]\"");
        assert_eq!(
            cut.finish(None),
            Body::of(br#"{"a":"s1","b":"[redacted]""#, true),
            "a value the cap cut in two is replaced"
        );

        let mut withheld = Recorder::new(BodyOf::Request, store(64), trace);
        withheld.push(sent);
        withheld.withhold();
        assert_eq!(
            withheld.finish(Some(19)),
            Body {
                read: true,
                declared: Some(19),
                withheld: true,
                ..Body::default()
            }
        );
    }

    /// A body and a query string have at most [`super::SECRETS_MAX`] values replaced, and one more
    /// withholds them. The same ranges named by many calls count once.
    #[cfg_attr(miri, ignore = "it replaces 4,096 values many times")]
    #[test]
    fn a_record_with_more_secret_values_than_the_bound_is_withheld() {
        let store = Store {
            spool_max: u64::MAX,
            development: true,
            body_max: 1 << 20,
            capture: None,
        };
        let sent = "p=v&".repeat(super::SECRETS_MAX + 1);
        let spans: Vec<std::ops::Range<usize>> = (0..=super::SECRETS_MAX)
            .map(|at| at * 4 + 2..at * 4 + 3)
            .collect();
        let (last, most) = spans.split_last().expect("a range");
        let written = |more: bool| {
            let mut recorder =
                Recorder::new(BodyOf::Request, store, crate::TraceContext::started());
            let query = super::RecordedQuery::default();
            recorder.push(sent.as_bytes());
            for _ in 0..3 {
                recorder.redact(most, b"x");
                query.redact(most.to_vec());
            }
            if more {
                recorder.redact(std::slice::from_ref(last), b"x");
                query.redact(vec![last.clone()]);
                recorder.redact(most, b"x");
                assert_eq!(
                    recorder.redactions.capacity(),
                    0,
                    "a withheld body keeps ranges"
                );
            }
            (recorder.finish(None), query.written(&sent))
        };
        let (body, query) = written(false);
        assert!(!body.withheld, "the same ranges count more than once");
        assert_eq!(query.matches(super::REDACTED).count(), super::SECRETS_MAX);
        let (body, query) = written(true);
        assert!(body.withheld && body.text.is_none() && body.chunks.is_none());
        assert_eq!(query, super::REDACTED);
    }

    /// `rule:testing/a-recorded-request-keeps-its-input-with-credentials-replaced`: a JSON body's
    /// and a form's credential fields are replaced before a byte is written and listed by name,
    /// a value the cap cut is replaced too, and a plain-text body is kept and marked unchecked.
    #[test]
    fn production_record_keeps_no_secret_a_recorded_body_replaces_its_credential_fields() {
        let store = |body_max| Store {
            spool_max: u64::MAX,
            development: true,
            body_max,
            capture: None,
        };
        let trace = crate::TraceContext::started();
        let recorded = |content_type: Option<&str>, sent: &[u8], body_max: u64| {
            let mut recorder = Recorder::new(BodyOf::Request, store(body_max), trace);
            recorder.check_credentials(content_type);
            recorder.push(sent);
            recorder.finish(None)
        };

        let json = recorded(
            Some("application/json"),
            br#"{"user":"ada","Password":"hunter2","api":{"token":"t0k"}}"#,
            1024,
        );
        assert_eq!(
            json.text.as_deref(),
            Some(r#"{"user":"ada","Password":"[redacted]","api":{"token":"[redacted]"}}"#)
        );
        assert_eq!(json.replaced, ["Password", "token"]);
        assert!(!json.unchecked);

        let form = recorded(
            Some("application/x-www-form-urlencoded"),
            b"user=ada&passwd=hunter2&secret=s3",
            1024,
        );
        assert_eq!(
            form.text.as_deref(),
            Some("user=ada&passwd=[redacted]&secret=[redacted]")
        );
        assert_eq!(form.replaced, ["passwd", "secret"]);

        let cut = recorded(Some("application/json"), br#"{"password":"hunter2"}"#, 16);
        assert_eq!(cut.text.as_deref(), Some(r#"{"password":"[redacted]""#));
        assert!(
            cut.cut,
            "the cap cut the value, and the part kept is replaced"
        );

        let plain = recorded(Some("text/plain"), b"password=hunter2", 1024);
        assert_eq!(plain.text.as_deref(), Some("password=hunter2"));
        assert!(plain.unchecked && plain.replaced.is_empty());

        let mut response = Recorder::new(BodyOf::Response, store(1024), trace);
        response.push(br#"{"token":"t"}"#);
        let response = response.finish(None);
        assert!(!response.unchecked && response.replaced.is_empty());
    }

    /// The replacement of a body's credential fields holds the body and its replaced copy, also
    /// where every field is a credential. It runs after the request, where no memory limit counts.
    #[test]
    fn a_body_of_credential_fields_is_replaced_in_its_own_size() {
        const FIELDS: usize = if cfg!(miri) { 200 } else { 20_000 };
        let store = Store {
            spool_max: u64::MAX,
            development: true,
            body_max: u64::MAX,
            capture: None,
        };
        for (content_type, field, replaced) in [
            (
                "application/x-www-form-urlencoded",
                "token=x&",
                "token=[redacted]&",
            ),
            (
                "application/json",
                "\"token\":1,",
                "\"token\":\"[redacted]\",",
            ),
        ] {
            let mut recorder =
                Recorder::new(BodyOf::Request, store, crate::TraceContext::started());
            recorder.check_credentials(Some(content_type));
            recorder.push(field.repeat(FIELDS).as_bytes());
            let written = replaced.repeat(FIELDS);
            let enclosing = crate::budget::rebase_peak();
            let before = crate::budget::live_bytes();
            let (names, unchecked) = recorder.replace_credentials();
            let peak = crate::budget::peak_bytes() - before;
            crate::budget::publish_peak(enclosing);
            assert_eq!(names, ["token"]);
            assert!(!unchecked);
            assert!(recorder.held == written.as_bytes(), "{content_type}");
            let bound = isize::try_from(written.len() + 1024).unwrap();
            assert!(peak <= bound, "{content_type}: {peak} bytes, past {bound}");
        }
    }

    /// A body up to [`BODY_INLINE`] stays in its `request` line. A longer one is written as `body`
    /// lines of at most [`BODY_CHUNK`], and the whole stops at the cap and says so.
    #[cfg_attr(
        miri,
        ignore = "it renders two `BODY_CHUNK` lines, which Miri takes more than five minutes to do"
    )]
    #[test]
    fn a_long_body_is_written_as_body_lines_and_cut_at_the_cap() {
        let dir = nvs_repo::scratch("spool-body-lines");
        super::install(Writer::new(dir.to_path_buf(), "1-2-0".to_owned(), u64::MAX));
        let store = Store {
            spool_max: u64::MAX,
            development: true,
            body_max: u64::try_from(BODY_CHUNK + 10).unwrap(),
            capture: None,
        };
        let trace = crate::TraceContext::started();

        let mut short = Recorder::new(BodyOf::Request, store, trace);
        short.push(&[b'a'; BODY_INLINE]);
        assert_eq!(
            short.finish(None),
            Body {
                unchecked: true,
                ..Body::of(&[b'a'; BODY_INLINE], false)
            },
            "a body of `BODY_INLINE` bytes is written inline, and a request body that is not              JSON or a form is unchecked"
        );

        let mut long = Recorder::new(BodyOf::Response, store, trace);
        long.push(&vec![b'b'; BODY_CHUNK - 5]);
        long.push(&[b'c'; 20]);
        let body = long.finish(None);
        assert_eq!(body.chunks, Some(2));
        assert!(body.cut, "the body passed the cap");
        assert_eq!((body.text, body.base64), (None, None));
        super::seal_now();

        let parts: Vec<BodyPart> = files(&dir)
            .iter()
            .flat_map(|path| lines(path))
            .filter_map(|line| match line.record {
                Record::Body(part) => Some(part),
                _ => None,
            })
            .collect();
        assert_eq!(
            parts.iter().map(|part| part.offset).collect::<Vec<_>>(),
            [0, u64::try_from(BODY_CHUNK).unwrap()]
        );
        let mut joined = String::new();
        for part in &parts {
            assert_eq!(part.of, BodyOf::Response);
            joined.push_str(part.text.as_deref().unwrap());
        }
        assert_eq!(joined.len(), BODY_CHUNK + 10, "the bytes stop at the cap");
        assert!(joined.ends_with(&"c".repeat(15)));
        drop(super::WRITER.with_borrow_mut(Option::take));
    }

    #[test]
    fn a_body_reads_back_as_its_bytes() {
        assert_eq!(Body::of(b"text", false).bytes(), Some(b"text".to_vec()));
        assert_eq!(Body::of(&[0xff, 0], false).bytes(), Some(vec![0xff, 0]));
        assert_eq!(Body::default().bytes(), None, "a body never read");
    }

    use super::{
        CloseCause, Connecting, Connection, ConnectionOf, ConnectionPhase, FRAME_MAX, FrameWay,
        SAMPLE_MAX,
    };

    /// A [`Connecting`] under a fresh writer of this thread's, in `development` or not.
    fn connecting(name: &str, development: bool) -> (Connecting, nvs_repo::Scratch) {
        let dir = nvs_repo::scratch(name);
        super::install(Writer::new(dir.to_path_buf(), "1-2-0".to_owned(), u64::MAX));
        let store = Store {
            spool_max: u64::MAX,
            development,
            body_max: 1 << 20,
            capture: None,
        };
        let trace = crate::TraceContext::started();
        let open = Connecting::open(store, trace, ConnectionOf::Websocket, "/live".to_owned());
        (open, dir)
    }

    /// The connection lines of `all`, in order.
    fn connection_lines(all: &[Line]) -> Vec<&Connection> {
        all.iter()
            .filter_map(|line| match &line.record {
                Record::Connection(connection) => Some(&**connection),
                _ => None,
            })
            .collect()
    }

    /// A connection writes its `open` line as it starts and its `close` line when its context
    /// drops it, under the upgrading request's trace and span. One nobody noted a cause for, such
    /// as one the scheduler unwound, closes with `cancelled`.
    #[test]
    fn connection_record_writes_its_open_and_its_close_under_the_request() {
        let (open, dir) = connecting("spool-connection-open", true);
        let span = open.line().span.clone();
        let mut ctx = crate::Ctx::buffered();
        ctx.record_connection(open);
        ctx.connection_frame(FrameWay::In, b"hello");
        ctx.connection_frame(FrameWay::Out, b"world");
        drop(ctx);

        let all = sealed_lines(&dir);
        let lines = connection_lines(&all);
        let [open, close] = lines.as_slice() else {
            panic!("an open and a close line: {all:?}");
        };
        assert_eq!(open.phase, ConnectionPhase::Open);
        assert_eq!((open.frames_in, open.cause), (0, None));
        assert_eq!(close.phase, ConnectionPhase::Close);
        assert_eq!(close.route, "/live");
        assert_eq!(close.span, span);
        assert!(span.is_some(), "the request's span names it");
        assert_eq!((close.frames_in, close.frames_out), (1, 1));
        assert_eq!(close.cause, Some(CloseCause::Cancelled));
        assert_eq!(close.frames[0].text.as_deref(), Some("hello"));
        assert_eq!(close.frames[1].way, FrameWay::Out);
        assert_eq!(all[0].trace, all[1].trace, "one trace for both lines");
    }

    /// The first cause noted is the one the close line has: the client's close outlasts the
    /// handler's return that follows it. An error's message is cut to its first line.
    #[test]
    fn connection_record_keeps_the_first_cause_and_its_message() {
        let (mut peer, dir) = connecting("spool-connection-cause", false);
        peer.closing(CloseCause::Peer, None);
        peer.closing(CloseCause::Returned, None);
        drop(peer);
        let (mut failed, other) = connecting("spool-connection-error", false);
        failed.closing(
            CloseCause::Error,
            Some("the total is wrong\n  at report.nvs:4"),
        );
        drop(failed);

        let all = sealed_lines(&dir);
        let close = connection_lines(&all)[1];
        assert_eq!(close.cause, Some(CloseCause::Peer));
        let all = sealed_lines(&other);
        let close = connection_lines(&all)[1];
        assert_eq!(close.cause, Some(CloseCause::Error));
        assert_eq!(close.message.as_deref(), Some("the total is wrong"));
    }

    /// The sample keeps the first [`SAMPLE_MAX`] frames each way, each cut to [`FRAME_MAX`]
    /// bytes, and counts every frame. Production keeps the counts and no frame.
    #[test]
    fn connection_record_sample_stops_at_its_bound_and_production_keeps_no_frame() {
        let (mut open, dir) = connecting("spool-connection-sample", true);
        let long = vec![b'x'; FRAME_MAX * 2];
        for _ in 0..SAMPLE_MAX + 8 {
            open.frame(FrameWay::In, &long);
            open.frame(FrameWay::Out, b"ok");
        }
        drop(open);
        let (mut quiet, production) = connecting("spool-connection-production", false);
        quiet.frame(FrameWay::In, b"secret");
        drop(quiet);

        let all = sealed_lines(&dir);
        let close = connection_lines(&all)[1];
        let total = u64::try_from(SAMPLE_MAX + 8).unwrap();
        assert_eq!((close.frames_in, close.frames_out), (total, total));
        assert_eq!(close.frames.len(), 2 * SAMPLE_MAX);
        let first = &close.frames[0];
        assert_eq!(first.text.as_ref().map(String::len), Some(FRAME_MAX));
        assert!(first.cut);
        assert_eq!(first.size, u64::try_from(FRAME_MAX * 2).unwrap());
        let all = sealed_lines(&production);
        let close = connection_lines(&all)[1];
        assert_eq!(close.frames_in, 1);
        assert!(close.frames.is_empty(), "production keeps no frame");
    }

    /// A context under `written`, carrying the trace [`TRACE`] names, with a writer of this
    /// thread's own on a fresh scratch directory. The test keeps the directory until it ends.
    fn storing(name: &str, written: &str) -> (crate::Ctx, nvs_repo::Scratch) {
        let dir = nvs_repo::scratch(name);
        super::install(Writer::new(dir.to_path_buf(), "1-2-0".to_owned(), u64::MAX));
        let mut ctx = crate::Ctx::buffered();
        ctx.set_diagnostic_sink(crate::OutputSink::Buffer(Vec::new()));
        ctx.set_config(snapshot_of(written));
        ctx.set_trace_context(crate::trace_context::TraceContext::continuing(
            Some(&format!("00-{TRACE}-00f067aa0ba902b7-01")),
            1.0,
        ));
        (ctx, dir)
    }

    /// Every line this thread's writer wrote to `dir`, once its file is sealed. The writer is
    /// taken out of the thread, so a later case on it starts with none.
    fn sealed_lines(dir: &Path) -> Vec<Line> {
        super::seal_now();
        drop(super::WRITER.with_borrow_mut(Option::take));
        files(dir).iter().flat_map(|path| lines(path)).collect()
    }

    /// `rule:testing/the-debug-stream-reaches-the-service-through-the-disk`: a log record past
    /// `[log] level` is one `log` line with its level, its message and its fields, under the trace
    /// id of the request that wrote it. A record below the level writes no line.
    #[test]
    fn a_written_log_record_is_one_log_line_under_the_requests_trace() {
        let (mut ctx, dir) = storing(
            "spool-log-line",
            "[debug]\nstore = true\n\n[log]\nlevel = \"Info\"\n",
        );
        let mut quiet = nvs_render::Record::at(nvs_render::Level::Debug);
        quiet.envelope.message = Some(nvs_render::Rendered::new("below the level"));
        ctx.write_log_record(&quiet).expect("a buffer never fails");
        let mut record = nvs_render::Record::at(nvs_render::Level::Warn);
        record.envelope.message = Some(nvs_render::Rendered::new("an order was paid twice"));
        record.envelope.fields = vec![(
            "order".to_owned(),
            nvs_render::Node::Scalar(nvs_render::Scalar::Int(7)),
        )];
        ctx.write_log_record(&record).expect("a buffer never fails");

        let all = sealed_lines(&dir);
        let [line] = all.as_slice() else {
            panic!("one record past the level, one line: {all:?}");
        };
        assert_eq!(line.trace.as_deref(), Some(TRACE));
        let Record::Log(log) = &line.record else {
            panic!("not a log line: {line:?}");
        };
        assert_eq!(
            (log.level.as_str(), log.message.as_str()),
            ("warn", "an order was paid twice")
        );
        assert_eq!(log.fields.get("order"), Some(&serde_json::json!(7)));
        assert!(!log.elided);
    }

    /// `rule:errors/a-repeat-is-bounded-at-the-sink-that-suffers`: a repeat is one line in the log
    /// target and one spool line for each occurrence, from a program's write and from the engine
    /// floor. So a request finds its own record whatever another request wrote just before it.
    #[test]
    fn a_repeat_the_log_target_holds_back_is_still_a_spool_line() {
        let (mut ctx, dir) = storing("spool-repeat", "[debug]\nstore = true\n");
        let mut written = crate::floor::note(nvs_render::Level::Warn, "the queue is full");
        let failed = crate::floor::note(nvs_render::Level::Error, "the store said no");
        for _ in 0..2 {
            ctx.write_bounded_record(&mut written)
                .expect("a buffer never fails");
            crate::floor::report(&mut ctx, &failed);
        }

        let messages: Vec<_> = sealed_lines(&dir)
            .into_iter()
            .map(|line| match line.record {
                Record::Log(log) => log.message,
                other => panic!("not a log line: {other:?}"),
            })
            .collect();
        assert_eq!(
            messages,
            [
                "the queue is full",
                "the store said no",
                "the queue is full",
                "the store said no"
            ]
        );
    }

    /// `rule:testing/the-debug-stream-reaches-the-service-through-the-disk`: a filed `query`
    /// event is one `event` line whose `query` has the driver, the SQL and the rows the span
    /// recorded, under the request's trace id.
    #[test]
    fn a_filed_query_event_is_an_event_line_with_its_driver_sql_and_rows() {
        let (mut ctx, dir) = storing("spool-query-event", "[debug]\nstore = true\n");
        let query = Query {
            driver: "postgres".to_owned(),
            sql: "select id from orders where shop = $1".to_owned(),
            rows: Some(3),
            site: None,
        };
        ctx.record_query(
            "query sql=select id from orders where shop = $1",
            query.clone(),
            Duration::from_millis(2),
        );

        let all = sealed_lines(&dir);
        let [line] = all.as_slice() else {
            panic!("one filed event, one line: {all:?}");
        };
        assert_eq!(line.trace.as_deref(), Some(TRACE));
        let Record::Event(event) = &line.record else {
            panic!("not an event line: {line:?}");
        };
        assert_eq!(event.event, EventKind::Query);
        assert_eq!(event.query.as_ref(), Some(&query));
        assert!(event.start_us <= event.end_us);
        assert_eq!(ctx.trace().len(), 1, "the event is in the trace as well");
    }

    /// `rule:observability/a-query-span-names-its-call-site`: an `http`, `cache`, `session` or
    /// `file` event filed with a site id is one `event` line with its kind, its target and the
    /// row the program's site table gives the id.
    fn a_site_event_line(name: &str, kind: crate::TraceKind, want: EventKind) {
        let (mut ctx, dir) = storing(name, "[debug]\nstore = true\n");
        let mut sites = crate::QuerySites::new();
        sites.push("shop.nvs", 4, "aa");
        sites.push("shop.nvs", 9, "aa");
        ctx.set_query_sites(std::sync::Arc::new(sites));
        ctx.record_site_event(
            kind,
            "Core\\Example::member",
            Duration::from_millis(1),
            Some("orders/7".to_owned()),
            2,
            Outcome {
                bytes: Some(12),
                ..Outcome::default()
            },
        );
        ctx.record_site_event(
            kind,
            "Core\\Example::member",
            Duration::ZERO,
            None,
            0,
            Outcome::default(),
        );

        let all = sealed_lines(&dir);
        let [named, unnamed] = all.as_slice() else {
            panic!("two filed events, two lines: {all:?}");
        };
        let (Record::Event(named), Record::Event(unnamed)) = (&named.record, &unnamed.record)
        else {
            panic!("not event lines: {all:?}");
        };
        assert_eq!(named.event, want);
        assert_eq!(named.target.as_deref(), Some("orders/7"));
        let site = named.site.as_ref().expect("id 2 names a site");
        assert_eq!((site.file.as_str(), site.line), ("shop.nvs", 9));
        assert_eq!(unnamed.site, None, "the zero id names no site");
        assert_eq!(unnamed.target, None);
        assert_eq!(
            named.outcome.bytes,
            Some(12),
            "the outcome reaches the line"
        );
        assert!(unnamed.outcome.is_empty());
        assert_eq!(ctx.trace().len(), 2, "both events are in the trace as well");
    }

    /// An `http` event names its call site and its host and path.
    #[test]
    fn an_http_event_line_names_its_site() {
        a_site_event_line("spool-http-site", crate::TraceKind::Http, EventKind::Http);
    }

    /// A `cache` event names its call site and its key.
    #[test]
    fn a_cache_event_line_names_its_site() {
        a_site_event_line(
            "spool-cache-site",
            crate::TraceKind::Cache,
            EventKind::Cache,
        );
    }

    /// A `session` event names its call site and its key.
    #[test]
    fn a_session_event_line_names_its_site() {
        a_site_event_line(
            "spool-session-site",
            crate::TraceKind::Session,
            EventKind::Session,
        );
    }

    /// A `file` event names its call site and its path.
    #[test]
    fn a_file_event_line_names_its_site() {
        a_site_event_line("spool-file-site", crate::TraceKind::File, EventKind::File);
    }
}
