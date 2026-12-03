//! The viewer's JSON API over the index
//! (`rule:testing/the-viewer-shows-the-stream-and-hands-off-every-artifact`).
//!
//! **One read connection, and every list is a page.** The listener's site holds one [`Api`], and
//! every connection thread takes its connection in turn: a page is one indexed query, so the wait
//! is short, and the index has one reader beside its writer. The index is in write-ahead mode, so
//! that reader never waits on the ingester and the ingester never waits on it.
//!
//! **The watermark says when, the cursor says where.** `/api/events` pushes the last committed
//! batch. `GET /api/requests` reads the watermark and the page in one read transaction, so the
//! number it gives is the batch the page is complete up to. The newest page has no cursor;
//! `before=<id>` is the page older than a row the viewer has, and `since=<batch>` is what arrived
//! after a watermark the viewer had. A request's id only rises (the index module's *The viewer's
//! cursor*), so neither moves a row the viewer already shows.
//!
//! **A filter is a bound parameter, and a filtered page reads a bounded range.** `method`,
//! `status` (a code, or a class such as `5xx`), `route`, `min_us`, `min_memory` (a memory peak in
//! bytes), `threw` and `refused` (a cause such as `csrf`, or `any`) each add one predicate. A page with any of them reads at most [`FILTER_SCAN`] ids below its cursor, so a
//! filter that matches few requests never walks the whole index in one API request: the page
//! can hold fewer rows than its limit, and `older` then names the floor it stopped at. A row
//! carries its time by event kind and its repeat count, which the index keeps at ingest, and the
//! memory peak and limit, the handler and the body sizes its `request` line recorded.
//! The summary, the routes, the statements and the health are [`super::summary`].
//!
//! **One request is its trace id and span id.** `GET /api/request?trace=&span=` gives the row,
//! its uncaught exception, and its trace events, dumps and log lines in time order. The records
//! are keyed by trace id alone, so when an inbound `traceparent` gives several requests one trace
//! id, a request's records are those its writer wrote between the previous request of that trace
//! and its own `request` line, and a tailed log line is the request's when it falls inside the
//! request's time. Two such requests in flight at once on one thread cannot be told apart, and
//! each shows both: that is the price of needing no schema change and no new spool field. A value
//! tree is passed through as the index stores it, as a `RawValue`.
//!
//! **A request's answer carries its recorded input**, so compare diffs two answers in the browser
//! and needs no route of its own. `input` is the query, the headers, and the request and response
//! bodies with their `read`, `cut` and `withheld` flags, a body as text when it is UTF-8 and as
//! base64 otherwise. A body too long for its `request` line is put together from its `body` parts
//! with the same writer-and-sequence split, and a missing part makes it `cut`.
//!
//! **A profile is downloaded by its row.** A request's answer lists the files its
//! `Core\Debug::startProfile` calls named, and `GET /api/profile?id=` sends the file one row names,
//! as an attachment of at most [`PROFILE_MAX`] bytes. The page names a row and never a path, so it
//! reads only a file a program wrote under its `debug.profile` grant. It costs one spool line per
//! started profile, written off the request's answer, and the file in this process's memory while
//! it is sent.
//!
//! **A request's copies are listed by site, the most copied first.** The answer names each site
//! where the compiler kept a copy and the request made one: its file, its line, how many copies and
//! how many entries or bytes they copied, and the help of the site's reason. It is at most
//! [`COPIES_MAX`] sites, read on the `copies_trace` index.
//!
//! **A request's coverage is its own path.** A request's answer says whether its server counted
//! the lines it ran, and [`super::source`] serves those counts and the files they name.
//!
//! **The stream, the search and the settings are their own modules.** `GET /api/stream` is
//! [`super::stream`], `GET /api/search` is [`super::search`], `GET /api/exceptions` is
//! [`super::exceptions`], `GET /api/debug`, `GET /api/debug/sites` and `GET /api/debug/count`
//! are [`super::calls`], and
//! `GET` and `PUT /api/settings` are [`mod@super::settings`]. All but the settings read through
//! this connection.
//!
//! **Discarding the index closes this connection first.** `POST /api/index/discard` drops the
//! connection, asks the ingest loop to discard and create the file, and waits for it, all while it
//! holds the connection's lock. A file another handle has open cannot be deleted on Windows, and no
//! API request opens the old file again in between. The next API request opens the new one.
//!
//! **What it spends:** one SQLite connection and its page cache for the service, and one page of
//! at most [`PAGE_MAX`] rows per API request while it is written out. One request's answer is at
//! most [`EVENTS_MAX`] events, [`DUMPS_MAX`] dumps, [`LOGS_MAX`] log lines and [`PROFILES_MAX`]
//! profiles, and `cut` says which list stopped there. A profile download holds its file in memory
//! while it is sent.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError, mpsc};
use std::time::Duration;

use hyper::StatusCode;
use nvs_runtime::spool;
use rusqlite::{Connection, OpenFlags, OptionalExtension as _, ToSql, params};
use serde::Serialize;
use serde_json::value::RawValue;

use super::Signal;

/// The rows in a page when the viewer names no `limit`.
pub(super) const PAGE_DEFAULT: i64 = 100;

/// How long `POST /api/index/discard` waits for the ingest loop. The loop may be in a pass, which
/// reads at most 16 MiB per source.
const REBUILD_WAIT: Duration = Duration::from_secs(60);

/// The most rows in one page.
pub(crate) const PAGE_MAX: i64 = 500;

/// The most profiles in one request's answer.
const PROFILES_MAX: i64 = 100;

/// The largest profile `GET /api/profile` sends. A larger one is opened from its path.
pub(super) const PROFILE_MAX: u64 = 256 << 20;

/// The most trace events in one request's answer.
const EVENTS_MAX: i64 = 5_000;

/// The most dumps in one request's answer. A dump's line can be the spool's longest.
const DUMPS_MAX: i64 = 200;

/// The most log lines in one request's answer.
const LOGS_MAX: i64 = 1_000;

/// The most copy sites in one request's answer.
const COPIES_MAX: i64 = 200;

/// The most connection lines in one request's answer. A request upgrades at most once, which is
/// two lines, so this bound is never reached by a request a server recorded.
const CONNECTIONS_MAX: i64 = 16;

/// The index, opened for reading, and the way to the ingest loop.
pub(crate) struct Api {
    path: PathBuf,
    /// `None` while the index is discarded, and until the next API request opens it again.
    db: Mutex<Option<Connection>>,
    signal: mpsc::Sender<Signal>,
    /// The folder `GET /api/source` reads under ([`super::source::root`]).
    root: Option<PathBuf>,
}

/// One page of `GET /api/requests`.
#[derive(Serialize)]
struct Page {
    /// The last batch this page is complete up to.
    watermark: i64,
    /// The requests, newest first.
    requests: Vec<Row>,
    /// The `before` that gives the next older page, or `None` when this page has the oldest.
    older: Option<i64>,
}

/// One request in the list: the columns the rule names for the main view.
#[derive(Serialize)]
pub(super) struct Row {
    pub(super) id: i64,
    batch: i64,
    pub(super) trace: String,
    pub(super) span: Option<String>,
    pub(super) start_us: i64,
    duration_us: i64,
    method: String,
    route: Option<String>,
    path: String,
    status: i64,
    queries: i64,
    dumps: i64,
    logs: i64,
    exception: Option<Threw>,
    /// The summed durations of its events by kind, in microseconds.
    time_us: TimeByKind,
    /// The most times one statement text ran at one call site in it.
    repeats: i64,
    /// The highest its memory was, and its ceiling, in bytes, where the line recorded them.
    memory_peak: Option<i64>,
    memory_limit: Option<i64>,
    /// The matched route's handler, `Class::method`, where the line recorded one.
    handler: Option<String>,
    /// The request body bytes the server read, and the response body bytes, where recorded.
    bytes_in: Option<i64>,
    bytes_out: Option<i64>,
    /// Why the request was refused, such as `csrf`, where it was.
    refused: Option<String>,
}

/// A request's summed event durations by kind, in microseconds, which the index keeps at ingest
/// (`super::index`'s *What the triggers keep*). Events of one kind can overlap, so a sum may pass
/// the request's duration.
#[derive(Serialize)]
pub(super) struct TimeByKind {
    query: i64,
    http: i64,
    cache: i64,
    session: i64,
    file: i64,
    gc: i64,
    spawn: i64,
}

/// The exception a request or a run did not catch: its class and the site of its `throw`.
#[derive(Serialize)]
pub(super) struct Threw {
    class: String,
    file: String,
    line: i64,
}

/// `GET /api/request`: one request and everything it recorded, each list in time order.
#[derive(Serialize)]
struct Detail {
    /// The last batch this answer is complete up to.
    watermark: i64,
    request: Row,
    /// The exception it did not catch, with its message.
    exception: Option<Exception>,
    events: Vec<Event>,
    dumps: Vec<Dump>,
    logs: Vec<Log>,
    profiles: Vec<ProfileFile>,
    /// The sites where it copied a value the compiler could not change in place, the most entries
    /// or bytes first.
    copies: Vec<CopySite>,
    /// The `open` and `close` lines of the WebSocket or event stream connection it upgraded to,
    /// in time order.
    connections: Vec<ConnectionLine>,
    /// The lines it ran, when its server counted them: `GET /api/coverage?id=` reads them.
    coverage: Option<Covered>,
    /// What it was sent and what it answered, when a development server recorded them.
    input: Option<Input>,
    /// Which lists stopped at their most rows.
    cut: Cut,
}

/// A request's recorded input and response, as compare sets them side by side.
#[derive(Serialize)]
struct Input {
    query: String,
    /// `[name, value]` pairs in the order they arrived, a redacted value replaced.
    headers: Box<RawValue>,
    body: Recorded,
    /// The response's headers, or `None` when the line has no response.
    response_headers: Option<Box<RawValue>>,
    response_body: Option<Recorded>,
}

/// A recorded body: its bytes as text when they are UTF-8, as base64 otherwise.
#[derive(Default, Serialize)]
struct Recorded {
    text: Option<String>,
    base64: Option<String>,
    /// Whether the program read it. A body nobody read has no bytes.
    read: bool,
    /// Whether it stopped at the spool's body cap, or a part of it is not in the index.
    cut: bool,
    /// Whether it was not recorded because it has a secret.
    withheld: bool,
    /// The credential fields whose values the record replaced with `[redacted]`, by name.
    replaced: Vec<String>,
    /// Whether it is kept as it arrived because it is not JSON or a form, so a credential in it
    /// was not looked for.
    unchecked: bool,
}

/// A profile file the request's `Core\Debug::startProfile` named.
#[derive(Serialize)]
pub(super) struct ProfileFile {
    id: i64,
    at_us: i64,
    path: String,
}

/// One line of a connection a request upgraded to: its `open`, or its `close` with the counts,
/// the cause and, in development, the sample of frames.
#[derive(Serialize)]
pub(super) struct ConnectionLine {
    id: i64,
    at_us: i64,
    /// `websocket` or `event_stream`.
    of: String,
    route: String,
    /// `open` or `close`.
    phase: String,
    start_us: i64,
    duration_us: i64,
    frames_in: i64,
    frames_out: i64,
    /// Why it closed: `peer`, `returned`, `error`, `limit` or `cancelled`.
    cause: Option<String>,
    message: Option<String>,
    /// The kept frames, `[{way, at_us, size, text | base64, cut}]`, or `None` where none was kept.
    frames: Option<Box<RawValue>>,
}

/// A site where a request copied a value, with what it copied and why the compiler kept the copy.
#[derive(Serialize)]
pub(super) struct CopySite {
    id: i64,
    file: String,
    line: i64,
    /// The BLAKE3 of the file's text when the program was compiled.
    hash: String,
    /// The reason's snake-case name.
    reason: String,
    /// The reason's help, or `None` for a reason this build does not know.
    help: Option<&'static str>,
    /// How many times the site copied.
    copies: i64,
    /// The entries or bytes those copies copied.
    units: i64,
}

/// That a request has coverage, and the row that holds it.
#[derive(Serialize)]
pub(super) struct Covered {
    id: i64,
    /// How many files it ran lines of.
    files: i64,
    /// Whether the spool line was too long, so no line is listed.
    elided: bool,
}

/// An uncaught exception: its class, its message, the site of its `throw`, and its frames and
/// `previous` chain where the line had them.
#[derive(Serialize)]
pub(super) struct Exception {
    class: String,
    message: String,
    file: String,
    line: i64,
    #[serde(flatten)]
    stack: Stack,
}

/// An exception's frames and its `previous` chain, in the spool's shape.
pub(crate) type Stack = nvs_runtime::spool::Stack;

/// The stack an `exceptions` row keeps in the four columns from `at`: `frames`, `frames_cut`,
/// `previous` and `previous_cut`. A JSON column that does not parse reads as none.
pub(crate) fn stack(row: &rusqlite::Row<'_>, at: usize) -> rusqlite::Result<Stack> {
    fn parsed<T: serde::de::DeserializeOwned + Default>(text: Option<String>) -> T {
        text.and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }
    Ok(Stack {
        frames: parsed(row.get(at)?),
        frames_cut: row.get(at + 1)?,
        previous: parsed(row.get(at + 2)?),
        previous_cut: row.get(at + 3)?,
    })
}

/// One trace event: a call, a query, a spawn, a garbage-collection pause or an outbound call.
#[derive(Serialize)]
pub(super) struct Event {
    id: i64,
    kind: String,
    label: String,
    start_us: i64,
    end_us: i64,
    /// A call's checked-return status.
    status: Option<i64>,
    query: Option<EventQuery>,
    /// What an `http`, `cache`, `session` or `file` event was of: the host and path, the key or
    /// the file path.
    target: Option<String>,
    /// The event's outcome fields, as the spool line carried them: `hit` and `tier`,
    /// `http_status`, `bytes_in` and `bytes_out`, `bytes`, or `command` and `exit`.
    outcome: Option<Box<RawValue>>,
    /// What an outbound call reached: a host and port, a mail block, a cache store or a queue.
    /// Left out where the event has none.
    #[serde(skip_serializing_if = "Option::is_none")]
    peer: Option<String>,
    /// The class of the error an outbound call threw. Left out where the call returned.
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

/// A `query` event's driver, SQL, rows and call site.
#[derive(Serialize)]
struct EventQuery {
    driver: String,
    sql: String,
    rows: Option<i64>,
    site: Option<QuerySite>,
}

/// The call that sent a `query` event's statement: its file, its line, and the hash of the file's
/// text when the program was compiled.
#[derive(Serialize)]
struct QuerySite {
    file: String,
    line: i64,
    hash: String,
}

/// One `Core\Debug::dump`: its site and its value tree in the JSON rendering.
#[derive(Serialize)]
pub(super) struct Dump {
    id: i64,
    at_us: i64,
    file: String,
    line: i64,
    tree: Box<RawValue>,
    elided: bool,
}

/// One log line the request wrote.
#[derive(Serialize)]
pub(super) struct Log {
    id: i64,
    at_us: i64,
    level: String,
    message: String,
    fields: Box<RawValue>,
    elided: bool,
    lossy: bool,
}

/// Whether each list of a [`Detail`] stopped at its most rows.
#[derive(Default, Serialize)]
struct Cut {
    events: bool,
    dumps: bool,
    logs: bool,
    profiles: bool,
    copies: bool,
}

/// What `GET /api/request` was asked for: a trace id, and the span id when the trace has several.
#[derive(Debug)]
pub(super) struct Key {
    pub(super) trace: String,
    pub(super) span: Option<String>,
}

/// Why `GET /api/request` names no one request.
enum Missing {
    None,
    Several,
}

/// What `GET /api/requests` was asked for.
#[derive(Default)]
struct Filter {
    before: Option<i64>,
    since: Option<i64>,
    trace: Option<String>,
    span: Option<String>,
    limit: Option<i64>,
    method: Option<String>,
    status: Option<StatusFilter>,
    route: Option<String>,
    min_us: Option<i64>,
    min_memory: Option<i64>,
    threw: Option<bool>,
    refused: Option<RefusedFilter>,
}

/// The `refused` filter: one cause, or `any` for every refused request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RefusedFilter {
    Any,
    Cause(spool::Refused),
}

/// `value` as a `refused` filter: a cause's name, or `any`.
pub(super) fn refused(value: &str) -> Result<Option<spool::Refused>, String> {
    if value == "any" {
        return Ok(None);
    }
    spool::Refused::ALL
        .into_iter()
        .find(|cause| cause.name() == value)
        .map(Some)
        .ok_or_else(|| {
            let names: Vec<&str> = spool::Refused::ALL
                .iter()
                .map(|cause| cause.name())
                .collect();
            format!("`refused` must be `any` or one of {}.", names.join(", "))
        })
}

/// The `status` filter: one code, or a class such as `5xx`, which is the codes from 500 to 599.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StatusFilter {
    Code(i64),
    Class(i64),
}

impl StatusFilter {
    /// The lowest and the highest code it keeps.
    const fn range(self) -> (i64, i64) {
        match self {
            Self::Code(code) => (code, code),
            Self::Class(class) => (class * 100, class * 100 + 99),
        }
    }
}

/// How many request ids one filtered page reads at most. A page of a filter by method, status,
/// route, duration or exception reads the requests newest first and stops here, and its `older`
/// cursor goes on below the last id it read, so a filter that matches few rows never reads the
/// whole index in one API request.
pub(super) const FILTER_SCAN: i64 = 20_000;

impl Api {
    /// Opens the index at `path` for reading. The ingester has created it already, and `signal`
    /// reaches its loop.
    ///
    /// # Errors
    ///
    /// When SQLite cannot open the file.
    pub(crate) fn open(path: &Path, signal: mpsc::Sender<Signal>) -> rusqlite::Result<Self> {
        let db = connect(path)?;
        Ok(Self {
            path: path.to_owned(),
            db: Mutex::new(Some(db)),
            signal,
            root: super::source::root(),
        })
    }

    /// The folder `GET /api/source` reads under, or `None` when it cannot be read.
    pub(super) fn root(&self) -> Option<&Path> {
        self.root.as_deref()
    }

    /// Runs `read` on the connection, opening it first when a discard closed it.
    pub(super) fn read<T>(
        &self,
        read: impl FnOnce(&mut Connection) -> rusqlite::Result<T>,
    ) -> rusqlite::Result<T> {
        let mut db = self.db.lock().unwrap_or_else(PoisonError::into_inner);
        if db.is_none() {
            *db = Some(connect(&self.path)?);
        }
        match db.as_mut() {
            Some(db) => read(db),
            None => Err(rusqlite::Error::InvalidQuery),
        }
    }

    /// `GET /api/requests` with `query`: the status and the JSON body.
    pub(crate) fn requests(&self, query: Option<&str>) -> (StatusCode, Vec<u8>) {
        let filter = match Filter::parse(query.unwrap_or_default()) {
            Ok(filter) => filter,
            Err(message) => return error(StatusCode::BAD_REQUEST, &message),
        };
        answer(self.read(|db| page(db, &filter)))
    }

    /// `GET /api/request` with `query`: the status and the JSON body.
    pub(crate) fn request(&self, query: Option<&str>) -> (StatusCode, Vec<u8>) {
        let key = match Key::parse(query.unwrap_or_default()) {
            Ok(key) => key,
            Err(message) => return error(StatusCode::BAD_REQUEST, &message),
        };
        match self.read(|db| detail(db, &key)) {
            Ok(Ok(detail)) => answer(Ok(detail)),
            Ok(Err(Missing::None)) => error(
                StatusCode::NOT_FOUND,
                "No request in the index has this trace id and span id.",
            ),
            Ok(Err(Missing::Several)) => error(
                StatusCode::BAD_REQUEST,
                "Several requests have this trace id. Add `span` to choose one.",
            ),
            Err(err) => answer::<()>(Err(err)),
        }
    }

    /// `GET /api/profile?id=`: the file name and the bytes of the profile the row names, or the
    /// status and JSON body of an error.
    pub(crate) fn profile(
        &self,
        query: Option<&str>,
    ) -> Result<(String, Vec<u8>), (StatusCode, Vec<u8>)> {
        let id = match query.unwrap_or_default().split_once('=') {
            Some(("id", value)) if !value.contains('&') => number("id", value),
            _ => Err("`id` is the one key, and it is required.".to_owned()),
        }
        .map_err(|message| error(StatusCode::BAD_REQUEST, &message))?;
        let path: Option<String> = self
            .read(|db| {
                db.query_row("SELECT path FROM profiles WHERE id = ?1", [id], |row| {
                    row.get(0)
                })
                .optional()
            })
            .map_err(|err| answer::<()>(Err(err)))?;
        let Some(path) = path else {
            return Err(error(
                StatusCode::NOT_FOUND,
                "No profile in the index has this id.",
            ));
        };
        let unreadable = |err: std::io::Error| {
            error(
                StatusCode::NOT_FOUND,
                &format!("The profile `{path}` cannot be read: {err}"),
            )
        };
        let size = std::fs::metadata(&path).map_err(unreadable)?.len();
        if size > PROFILE_MAX {
            return Err(error(
                StatusCode::PAYLOAD_TOO_LARGE,
                &format!("The profile `{path}` is larger than 256 MiB. Open it from disk."),
            ));
        }
        let bytes = std::fs::read(&path).map_err(unreadable)?;
        let name = Path::new(&path)
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        Ok((name, bytes))
    }

    /// `POST /api/index/discard`: the module doc's *Discarding the index closes this connection
    /// first*. The body is `{"watermark": <the new index's first batch>}`.
    pub(crate) fn discard(&self) -> (StatusCode, Vec<u8>) {
        let mut db = self.db.lock().unwrap_or_else(PoisonError::into_inner);
        *db = None;
        let (reply, done) = mpsc::channel();
        if self.signal.send(Signal::Discard(reply)).is_err() {
            return error(
                StatusCode::SERVICE_UNAVAILABLE,
                "The service is stopping, so the index cannot be discarded.",
            );
        }
        match done.recv_timeout(REBUILD_WAIT) {
            Ok(Ok(watermark)) => (
                StatusCode::OK,
                serde_json::json!({ "watermark": watermark })
                    .to_string()
                    .into_bytes(),
            ),
            Ok(Err(message)) => error(StatusCode::SERVICE_UNAVAILABLE, &message),
            Err(_) => error(
                StatusCode::SERVICE_UNAVAILABLE,
                "The service did not discard the index in time.",
            ),
        }
    }
}

/// A read-only connection to the index at `path`.
fn connect(path: &Path) -> rusqlite::Result<Connection> {
    let db = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    db.busy_timeout(Duration::from_secs(1))?;
    Ok(db)
}

/// The status and JSON body of a read: `200` with the value, or `503` when the index failed.
pub(super) fn answer<T: Serialize>(read: rusqlite::Result<T>) -> (StatusCode, Vec<u8>) {
    match read {
        Ok(value) => match serde_json::to_vec(&value) {
            Ok(body) => (StatusCode::OK, body),
            Err(err) => error(StatusCode::INTERNAL_SERVER_ERROR, &err.to_string()),
        },
        Err(err) => error(
            StatusCode::SERVICE_UNAVAILABLE,
            &format!("The index cannot be read: {err}"),
        ),
    }
}

impl Key {
    /// Reads `trace`, which is required, and `span`. Any other key is an error.
    pub(super) fn parse(query: &str) -> Result<Self, String> {
        let (mut trace, mut span) = (None, None);
        for pair in query.split('&').filter(|pair| !pair.is_empty()) {
            let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
            match key {
                "trace" => trace = Some(hex(key, value, 32)?),
                "span" => span = Some(hex(key, value, 16)?),
                _ => return Err(format!("`{key}` is not a key of one request.")),
            }
        }
        let trace = trace.ok_or("`trace` is required.")?;
        Ok(Self { trace, span })
    }
}

impl Filter {
    /// Whether it filters by a column the page reads only through [`FILTER_SCAN`].
    const fn scans(&self) -> bool {
        self.method.is_some()
            || self.status.is_some()
            || self.route.is_some()
            || self.min_us.is_some()
            || self.min_memory.is_some()
            || self.threw.is_some()
            || self.refused.is_some()
    }

    /// Reads `before`, `since`, `trace`, `span`, `limit`, `method`, `status`, `route`, `min_us`,
    /// `min_memory`, `threw` and `refused`. Any other key is an error, so a viewer that sends one
    /// finds out.
    fn parse(query: &str) -> Result<Self, String> {
        let mut filter = Self::default();
        for pair in query.split('&').filter(|pair| !pair.is_empty()) {
            let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
            match key {
                "before" => filter.before = Some(number(key, value)?),
                "since" => filter.since = Some(number(key, value)?),
                "limit" => {
                    let limit = number(key, value)?;
                    if !(1..=PAGE_MAX).contains(&limit) {
                        return Err(format!("`limit` must be from 1 to {PAGE_MAX}."));
                    }
                    filter.limit = Some(limit);
                }
                "trace" => filter.trace = Some(hex(key, value, 32)?),
                "span" => filter.span = Some(hex(key, value, 16)?),
                "method" => {
                    if !(1..=16).contains(&value.len())
                        || !value.bytes().all(|b| b.is_ascii_uppercase())
                    {
                        return Err("`method` must be an HTTP method in capitals.".to_owned());
                    }
                    filter.method = Some(value.to_owned());
                }
                "status" => filter.status = Some(status(value)?),
                "route" => filter.route = Some(super::search::decode(key, value)?),
                "min_us" => filter.min_us = Some(number(key, value)?),
                "min_memory" => filter.min_memory = Some(number(key, value)?),
                "threw" => {
                    filter.threw = Some(match value {
                        "true" => true,
                        "false" => false,
                        _ => return Err("`threw` must be `true` or `false`.".to_owned()),
                    });
                }
                "refused" => {
                    filter.refused =
                        Some(refused(value)?.map_or(RefusedFilter::Any, RefusedFilter::Cause));
                }
                _ => return Err(format!("`{key}` is not a filter of this list.")),
            }
        }
        Ok(filter)
    }
}

/// `value` as a `status` filter: a code from 100 to 599, or a class from `1xx` to `5xx`.
fn status(value: &str) -> Result<StatusFilter, String> {
    const WRONG: &str = "`status` must be a code from 100 to 599, or a class such as `5xx`.";
    if let [class @ b'1'..=b'5', b'x', b'x'] = value.as_bytes() {
        return Ok(StatusFilter::Class(i64::from(class - b'0')));
    }
    match value.parse::<i64>() {
        Ok(code) if (100..=599).contains(&code) => Ok(StatusFilter::Code(code)),
        _ => Err(WRONG.to_owned()),
    }
}

/// `value` as a whole number that is not negative.
pub(super) fn number(key: &str, value: &str) -> Result<i64, String> {
    value
        .parse::<i64>()
        .ok()
        .filter(|number| *number >= 0)
        .ok_or_else(|| format!("`{key}` must be a whole number."))
}

/// `value` when it is `digits` lower-case hex digits.
pub(super) fn hex(key: &str, value: &str, digits: usize) -> Result<String, String> {
    if value.len() == digits
        && value
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    {
        Ok(value.to_owned())
    } else {
        Err(format!("`{key}` must be {digits} lower-case hex digits."))
    }
}

/// The page `filter` names, read with the watermark in one transaction.
fn page(db: &mut Connection, filter: &Filter) -> rusqlite::Result<Page> {
    let limit = filter.limit.unwrap_or(PAGE_DEFAULT);
    let mut wheres = Vec::new();
    let mut values: Vec<&dyn ToSql> = Vec::new();
    if let Some(before) = &filter.before {
        wheres.push("r.id < ?");
        values.push(before);
    }
    if let Some(since) = &filter.since {
        wheres.push("r.batch > ?");
        values.push(since);
    }
    if let Some(trace) = &filter.trace {
        wheres.push("r.trace = ?");
        values.push(trace);
    }
    if let Some(span) = &filter.span {
        wheres.push("r.span = ?");
        values.push(span);
    }
    if let Some(method) = &filter.method {
        wheres.push("r.method = ?");
        values.push(method);
    }
    let codes = filter.status.map(StatusFilter::range);
    if let Some((low, high)) = &codes {
        wheres.push("r.status BETWEEN ? AND ?");
        values.push(low);
        values.push(high);
    }
    if let Some(route) = &filter.route {
        wheres.push("r.route = ?");
        values.push(route);
    }
    if let Some(min_us) = &filter.min_us {
        wheres.push("r.duration_us >= ?");
        values.push(min_us);
    }
    if let Some(min_memory) = &filter.min_memory {
        wheres.push("r.memory_peak >= ?");
        values.push(min_memory);
    }
    match filter.threw {
        Some(true) => wheres.push("r.exception_group IS NOT NULL"),
        Some(false) => wheres.push("r.exception_group IS NULL"),
        None => {}
    }
    let cause = match filter.refused {
        Some(RefusedFilter::Cause(cause)) => Some(cause.name()),
        Some(RefusedFilter::Any) | None => None,
    };
    if let Some(cause) = &cause {
        wheres.push("r.refused = ?");
        values.push(cause);
    } else if filter.refused == Some(RefusedFilter::Any) {
        wheres.push("r.refused IS NOT NULL");
    }
    let tx = db.transaction()?;
    // A filtered page reads at most `FILTER_SCAN` ids below its cursor, and the oldest id says
    // whether any request lies below that floor. On a `since` page the oldest id is the oldest
    // that arrived after it, so the page says it was cut only when what arrived passed the floor,
    // and a filtered list that follows is not sent back to its newest page on every batch.
    let (floor, oldest) = if filter.scans() {
        let (newest, oldest): (Option<i64>, Option<i64>) = match &filter.since {
            Some(since) => tx.query_row(
                "SELECT (SELECT max(id) FROM requests), min(id) FROM requests WHERE batch > ?",
                [since],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )?,
            None => tx.query_row("SELECT max(id), min(id) FROM requests", [], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })?,
        };
        let top = filter
            .before
            .unwrap_or_else(|| newest.unwrap_or(0).saturating_add(1));
        (Some(top.saturating_sub(FILTER_SCAN)), oldest)
    } else {
        (None, None)
    };
    if let Some(floor) = &floor {
        wheres.push("r.id >= ?");
        values.push(floor);
    }
    // One row past the page says whether an older page exists.
    let fetched = limit + 1;
    values.push(&fetched);
    let sql = format!(
        "SELECT {ROW} FROM requests r LEFT JOIN exception_groups g ON g.id = r.exception_group \
         {} ORDER BY r.id DESC LIMIT ?",
        if wheres.is_empty() {
            String::new()
        } else {
            format!("WHERE {}", wheres.join(" AND "))
        }
    );
    let watermark = watermark(&tx)?;
    let mut requests = {
        let mut statement = tx.prepare_cached(&sql)?;
        statement
            .query_map(values.as_slice(), row)?
            .collect::<rusqlite::Result<Vec<_>>>()?
    };
    tx.commit()?;
    let full = usize::try_from(limit).unwrap_or(usize::MAX);
    let older = if requests.len() > full {
        requests.truncate(full);
        Some(requests.last().map_or(0, |row| row.id))
    } else {
        floor.filter(|floor| oldest.is_some_and(|oldest| oldest < *floor))
    };
    Ok(Page {
        watermark,
        requests,
        older,
    })
}

/// The columns [`row`] reads, over `requests r` joined to its `exception_groups g`.
pub(super) const ROW: &str = "r.id, r.batch, r.trace, r.span, r.start_us, r.duration_us, r.method, r.route, \
                   r.path, r.status, r.queries, r.dumps, r.logs, g.class, g.file, g.line, \
                   r.db_us, r.http_us, r.cache_us, r.session_us, r.file_us, r.gc_us, r.spawn_us, \
                   r.repeats, r.memory_peak, r.memory_limit, r.handler, r.bytes_in, r.bytes_out, \
                   r.refused";

/// How many columns [`ROW`] names, so a query that selects more after it knows their positions.
pub(super) const ROW_LEN: usize = 30;

/// One [`Row`] from the columns [`ROW`] names, in its order.
pub(super) fn row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Row> {
    Ok(Row {
        id: row.get(0)?,
        batch: row.get(1)?,
        trace: row.get(2)?,
        span: row.get(3)?,
        start_us: row.get(4)?,
        duration_us: row.get(5)?,
        method: row.get(6)?,
        route: row.get(7)?,
        path: row.get(8)?,
        status: row.get(9)?,
        queries: row.get(10)?,
        dumps: row.get(11)?,
        logs: row.get(12)?,
        exception: threw(row, 13)?,
        time_us: time_by_kind(row, 16)?,
        repeats: row.get(23)?,
        memory_peak: row.get(24)?,
        memory_limit: row.get(25)?,
        handler: row.get(26)?,
        bytes_in: row.get(27)?,
        bytes_out: row.get(28)?,
        refused: row.get(29)?,
    })
}

/// The uncaught exception's group in the three columns from `at`, `class`, `file` and `line`, or
/// `None` where the class is null.
pub(super) fn threw(row: &rusqlite::Row<'_>, at: usize) -> rusqlite::Result<Option<Threw>> {
    let Some(class) = row.get::<_, Option<String>>(at)? else {
        return Ok(None);
    };
    Ok(Some(Threw {
        class,
        file: row.get(at + 1)?,
        line: row.get(at + 2)?,
    }))
}

/// The summed durations in the seven columns from `at`, in the order `db_us`, `http_us`,
/// `cache_us`, `session_us`, `file_us`, `gc_us` and `spawn_us`.
pub(super) fn time_by_kind(row: &rusqlite::Row<'_>, at: usize) -> rusqlite::Result<TimeByKind> {
    Ok(TimeByKind {
        query: row.get(at)?,
        http: row.get(at + 1)?,
        cache: row.get(at + 2)?,
        session: row.get(at + 3)?,
        file: row.get(at + 4)?,
        gc: row.get(at + 5)?,
        spawn: row.get(at + 6)?,
    })
}

/// Which records of a trace a page reads: every one, or only those `writer` wrote after the
/// sequence number `after` and before `before`.
#[derive(Clone, Copy)]
pub(super) struct Records<'a> {
    pub(super) trace: &'a str,
    pub(super) writer: Option<&'a str>,
    pub(super) after: i64,
    pub(super) before: i64,
}

impl<'a> Records<'a> {
    /// Every record of `trace`.
    pub(super) const fn all(trace: &'a str) -> Self {
        Self {
            trace,
            writer: None,
            after: 0,
            before: 0,
        }
    }
}

/// The uncaught exception of request `request`, or of run `run`, read from its `exceptions` row.
pub(super) fn exception(
    tx: &rusqlite::Transaction<'_>,
    trace: &str,
    request: Option<i64>,
    run: Option<i64>,
) -> rusqlite::Result<Option<Exception>> {
    tx.query_row(
        "SELECT class, message, file, line, frames, frames_cut, previous, previous_cut \
         FROM exceptions WHERE trace = ?1 AND (request = ?2 OR run = ?3)",
        params![trace, request, run],
        |row| {
            Ok(Exception {
                class: row.get(0)?,
                message: row.get(1)?,
                file: row.get(2)?,
                line: row.get(3)?,
                stack: stack(row, 4)?,
            })
        },
    )
    .optional()
}

/// The trace events `of` names in time order, at most [`EVENTS_MAX`], and whether that cut any.
///
/// Two events that start in the same microsecond come longest first, so an event that encloses
/// another, such as a transaction and its `BEGIN`, comes before it on every clock.
pub(super) fn events(
    tx: &rusqlite::Transaction<'_>,
    of: Records<'_>,
) -> rusqlite::Result<(Vec<Event>, bool)> {
    let mut statement = tx.prepare_cached(
        "SELECT id, kind, label, start_us, end_us, status, driver, sql, rows, site_file, \
         site_line, site_hash, target, outcome, peer, error FROM events \
         WHERE trace = ?1 AND (?2 IS NULL OR (writer = ?2 AND seq > ?3 AND seq < ?4)) \
         ORDER BY start_us, end_us DESC, id LIMIT ?5",
    )?;
    let mut events = statement
        .query_map(
            params![of.trace, of.writer, of.after, of.before, EVENTS_MAX + 1],
            |row| {
                let driver: Option<String> = row.get(6)?;
                let site = match row.get::<_, Option<String>>(9)? {
                    Some(file) => Some(QuerySite {
                        file,
                        line: row.get::<_, Option<i64>>(10)?.unwrap_or_default(),
                        hash: row.get::<_, Option<String>>(11)?.unwrap_or_default(),
                    }),
                    None => None,
                };
                Ok(Event {
                    id: row.get(0)?,
                    kind: row.get(1)?,
                    label: row.get(2)?,
                    start_us: row.get(3)?,
                    end_us: row.get(4)?,
                    status: row.get(5)?,
                    query: match driver {
                        Some(driver) => Some(EventQuery {
                            driver,
                            sql: row.get::<_, Option<String>>(7)?.unwrap_or_default(),
                            rows: row.get(8)?,
                            site,
                        }),
                        None => None,
                    },
                    target: row.get(12)?,
                    outcome: row
                        .get::<_, Option<String>>(13)?
                        .and_then(|text| RawValue::from_string(text).ok()),
                    peer: row.get(14)?,
                    error: row.get(15)?,
                })
            },
        )?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let cut = keep(&mut events, EVENTS_MAX);
    Ok((events, cut))
}

/// The dumps `of` names in time order, at most [`DUMPS_MAX`], and whether that cut any.
pub(super) fn dumps(
    tx: &rusqlite::Transaction<'_>,
    of: Records<'_>,
) -> rusqlite::Result<(Vec<Dump>, bool)> {
    let mut statement = tx.prepare_cached(
        "SELECT id, at_us, file, line, tree, elided FROM dumps \
         WHERE trace = ?1 AND (?2 IS NULL OR (writer = ?2 AND seq > ?3 AND seq < ?4)) \
         ORDER BY at_us, id LIMIT ?5",
    )?;
    let mut dumps = statement
        .query_map(
            params![of.trace, of.writer, of.after, of.before, DUMPS_MAX + 1],
            |row| {
                Ok(Dump {
                    id: row.get(0)?,
                    at_us: row.get(1)?,
                    file: row.get(2)?,
                    line: row.get(3)?,
                    tree: tree(&row.get::<_, String>(4)?),
                    elided: row.get(5)?,
                })
            },
        )?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let cut = keep(&mut dumps, DUMPS_MAX);
    Ok((dumps, cut))
}

/// The log lines `of` names, and the tailed lines of its trace from `from_us` to `to_us`, in time
/// order, at most [`LOGS_MAX`], and whether that cut any.
pub(super) fn logs(
    tx: &rusqlite::Transaction<'_>,
    of: Records<'_>,
    from_us: i64,
    to_us: i64,
) -> rusqlite::Result<(Vec<Log>, bool)> {
    let mut statement = tx.prepare_cached(
        "SELECT id, at_us, level, message, fields, elided, lossy FROM logs \
         WHERE trace = ?1 AND (?2 IS NULL OR (writer = ?2 AND seq > ?3 AND seq < ?4) \
         OR (writer IS NULL AND at_us BETWEEN ?5 AND ?6)) \
         ORDER BY at_us, id LIMIT ?7",
    )?;
    let mut logs = statement
        .query_map(
            params![
                of.trace,
                of.writer,
                of.after,
                of.before,
                from_us,
                to_us,
                LOGS_MAX + 1
            ],
            |row| {
                Ok(Log {
                    id: row.get(0)?,
                    at_us: row.get(1)?,
                    level: row.get(2)?,
                    message: row.get(3)?,
                    fields: tree(&row.get::<_, String>(4)?),
                    elided: row.get(5)?,
                    lossy: row.get(6)?,
                })
            },
        )?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let cut = keep(&mut logs, LOGS_MAX);
    Ok((logs, cut))
}

/// The last committed batch.
pub(super) fn watermark(tx: &rusqlite::Transaction<'_>) -> rusqlite::Result<i64> {
    tx.query_row(
        "SELECT value FROM meta WHERE key = 'watermark'",
        [],
        |row| row.get(0),
    )
}

/// The request `key` names and everything it recorded, read with the watermark in one
/// transaction, or why the key names no one request.
fn detail(db: &mut Connection, key: &Key) -> rusqlite::Result<Result<Detail, Missing>> {
    let tx = db.transaction()?;
    let watermark = watermark(&tx)?;
    let mut found = {
        let mut statement = tx.prepare_cached(&format!(
            "SELECT {ROW}, r.writer, r.seq FROM requests r \
             LEFT JOIN exception_groups g ON g.id = r.exception_group \
             WHERE r.trace = ?1 AND (?2 IS NULL OR r.span = ?2) ORDER BY r.id DESC LIMIT 2"
        ))?;
        statement
            .query_map(params![key.trace, key.span], |found| {
                Ok((
                    row(found)?,
                    found.get::<_, String>(ROW_LEN)?,
                    found.get::<_, i64>(ROW_LEN + 1)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?
    };
    if found.is_empty() {
        return Ok(Err(Missing::None));
    }
    if found.len() > 1 && key.span.is_none() {
        return Ok(Err(Missing::Several));
    }
    let (request, writer, seq) = found.swap_remove(0);
    let input = input(&tx, request.id, &key.trace, &writer, seq)?;
    let exception = exception(&tx, &key.trace, Some(request.id), None)?;
    let shared: i64 = tx.query_row(
        "SELECT count(*) FROM requests WHERE trace = ?1",
        [&key.trace],
        |row| row.get(0),
    )?;
    // A trace id that names one request owns every record of the trace. When several share it,
    // a request's records are the ones its writer wrote after the previous request of that trace
    // and before this one's own line, and a tailed log line is the one inside its time.
    let (writer, after) = if shared > 1 {
        let after: Option<i64> = tx.query_row(
            "SELECT max(seq) FROM requests WHERE trace = ?1 AND writer = ?2 AND seq < ?3",
            params![key.trace, writer, seq],
            |row| row.get(0),
        )?;
        (Some(writer), after.unwrap_or(-1))
    } else {
        (None, 0)
    };
    let (before, from_us, to_us) = (
        seq,
        request.start_us,
        request.start_us + request.duration_us,
    );
    let mut cut = Cut::default();
    let of = Records {
        trace: &key.trace,
        writer: writer.as_deref(),
        after,
        before,
    };
    let (events, events_cut) = events(&tx, of)?;
    let (dumps, dumps_cut) = dumps(&tx, of)?;
    let (logs, logs_cut) = logs(&tx, of, from_us, to_us)?;
    (cut.events, cut.dumps, cut.logs) = (events_cut, dumps_cut, logs_cut);
    let (profiles, profiles_cut) = profiles(&tx, of)?;
    let (copies, copies_cut) = copies(&tx, &key.trace, request.span.as_deref())?;
    (cut.profiles, cut.copies) = (profiles_cut, copies_cut);
    let connections = connections(&tx, &key.trace, request.span.as_deref())?;
    let coverage = coverage(&tx, &key.trace, request.span.as_deref())?;
    tx.commit()?;
    Ok(Ok(Detail {
        watermark,
        request,
        exception,
        events,
        dumps,
        logs,
        profiles,
        copies,
        connections,
        coverage,
        input,
        cut,
    }))
}

/// The input and response the request with row `id` recorded, or `None` when its line had no
/// input. A body longer than the line holds is put together from the parts its `writer` wrote
/// after the previous request of `trace` and before this one's line at `seq`.
fn input(
    tx: &rusqlite::Transaction<'_>,
    id: i64,
    trace: &str,
    writer: &str,
    seq: i64,
) -> rusqlite::Result<Option<Input>> {
    type Flags = (Option<bool>, Option<bool>, Option<i64>, Option<bool>);
    let flags = |row: &rusqlite::Row<'_>, at: usize| -> rusqlite::Result<Flags> {
        Ok((
            row.get(at)?,
            row.get(at + 1)?,
            row.get(at + 2)?,
            row.get(at + 3)?,
        ))
    };
    let found = tx
        .query_row(
            "SELECT query, headers, body, body_read, body_cut, body_chunks, body_withheld, \
             response_headers, response_body, response_read, response_cut, response_chunks, \
             response_withheld, body_replaced, body_unchecked FROM inputs WHERE request = ?1",
            [id],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, Option<Vec<u8>>>(2)?,
                    flags(row, 3)?,
                    row.get::<_, Option<String>>(7)?,
                    row.get::<_, Option<Vec<u8>>>(8)?,
                    flags(row, 9)?,
                    row.get::<_, Option<String>>(13)?,
                    row.get::<_, bool>(14)?,
                ))
            },
        )
        .optional()?;
    let Some((
        query,
        headers,
        body,
        flags,
        response_headers,
        response_body,
        response_flags,
        replaced,
        unchecked,
    )) = found
    else {
        return Ok(None);
    };
    let mut parts = tx.prepare_cached(
        "SELECT bytes FROM body_parts WHERE trace = ?1 AND of = ?2 AND writer = ?3 AND seq < ?4 \
         AND seq > coalesce((SELECT max(seq) FROM requests WHERE trace = ?1 AND writer = ?3 \
         AND seq < ?4), -1) ORDER BY offset",
    )?;
    let mut recorded = |of: &str, inline: Option<Vec<u8>>, flags: Flags| {
        let (read, cut, chunks, withheld) = flags;
        let mut body = Recorded {
            read: read == Some(true),
            cut: cut == Some(true),
            withheld: withheld == Some(true),
            ..Recorded::default()
        };
        if !body.read || body.withheld {
            return Ok::<_, rusqlite::Error>(body);
        }
        let bytes = match chunks {
            Some(chunks) => {
                let found = parts
                    .query_map(params![trace, of, writer, seq], |row| {
                        row.get::<_, Vec<u8>>(0)
                    })?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                body.cut |= i64::try_from(found.len()).ok() != Some(chunks);
                found.concat()
            }
            None => inline.unwrap_or_default(),
        };
        match String::from_utf8(bytes) {
            Ok(text) => body.text = Some(text),
            Err(err) => {
                use base64::Engine as _;
                body.base64 =
                    Some(base64::engine::general_purpose::STANDARD.encode(err.as_bytes()));
            }
        }
        Ok(body)
    };
    let mut body = recorded("request", body, flags)?;
    body.replaced = replaced
        .and_then(|replaced| serde_json::from_str(&replaced).ok())
        .unwrap_or_default();
    body.unchecked = unchecked;
    let response_body = match response_flags.0 {
        Some(_) => Some(recorded("response", response_body, response_flags)?),
        None => None,
    };
    Ok(Some(Input {
        query,
        headers: tree(&headers),
        body,
        response_headers: response_headers.as_deref().map(tree),
        response_body,
    }))
}

/// The profile files `of` names, at most [`PROFILES_MAX`] in time order, and whether that cut any.
pub(super) fn profiles(
    tx: &rusqlite::Transaction<'_>,
    of: Records<'_>,
) -> rusqlite::Result<(Vec<ProfileFile>, bool)> {
    let mut statement = tx.prepare_cached(
        "SELECT id, at_us, path FROM profiles \
         WHERE trace = ?1 AND (?2 IS NULL OR (writer = ?2 AND seq > ?3 AND seq < ?4)) \
         ORDER BY at_us, id LIMIT ?5",
    )?;
    let mut profiles = statement
        .query_map(
            params![of.trace, of.writer, of.after, of.before, PROFILES_MAX + 1],
            |row| {
                Ok(ProfileFile {
                    id: row.get(0)?,
                    at_us: row.get(1)?,
                    path: row.get(2)?,
                })
            },
        )?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let cut = keep(&mut profiles, PROFILES_MAX);
    Ok((profiles, cut))
}

/// The copy sites of `trace`, of its span `span` when there is one, at most [`COPIES_MAX`] with
/// the most entries or bytes first, and whether that cut any. The copies line carries the span
/// id, and the isolate writes it when it finishes, so it is found by span, as coverage is.
pub(super) fn copies(
    tx: &rusqlite::Transaction<'_>,
    trace: &str,
    span: Option<&str>,
) -> rusqlite::Result<(Vec<CopySite>, bool)> {
    let mut statement = tx.prepare_cached(
        "SELECT id, file, line, hash, reason, copies, units FROM copies \
         WHERE trace = ?1 AND (?2 IS NULL OR span = ?2) \
         ORDER BY units DESC, copies DESC, id LIMIT ?3",
    )?;
    let mut copies = statement
        .query_map(params![trace, span, COPIES_MAX + 1], |row| {
            let reason: String = row.get(4)?;
            Ok(CopySite {
                id: row.get(0)?,
                file: row.get(1)?,
                line: row.get(2)?,
                hash: row.get(3)?,
                help: nvs_ir::copies::Reason::from_name(&reason).map(nvs_ir::copies::Reason::help),
                reason,
                copies: row.get(5)?,
                units: row.get(6)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let cut = keep(&mut copies, COPIES_MAX);
    Ok((copies, cut))
}

/// The connection lines of `trace`, of its span `span` when there is one, at most
/// [`CONNECTIONS_MAX`] in time order. The connection writes them after the request's own line, so
/// they are found by span, as copies are.
fn connections(
    tx: &rusqlite::Transaction<'_>,
    trace: &str,
    span: Option<&str>,
) -> rusqlite::Result<Vec<ConnectionLine>> {
    let mut statement = tx.prepare_cached(
        "SELECT id, at_us, of, route, phase, start_us, duration_us, frames_in, frames_out, \
         cause, message, frames FROM connections \
         WHERE trace = ?1 AND (?2 IS NULL OR span = ?2) ORDER BY at_us, id LIMIT ?3",
    )?;
    statement
        .query_map(params![trace, span, CONNECTIONS_MAX], |row| {
            Ok(ConnectionLine {
                id: row.get(0)?,
                at_us: row.get(1)?,
                of: row.get(2)?,
                route: row.get(3)?,
                phase: row.get(4)?,
                start_us: row.get(5)?,
                duration_us: row.get(6)?,
                frames_in: row.get(7)?,
                frames_out: row.get(8)?,
                cause: row.get(9)?,
                message: row.get(10)?,
                frames: row.get::<_, Option<String>>(11)?.as_deref().map(tree),
            })
        })?
        .collect()
}

/// The first coverage row of `trace`, of its span `span` when there is one. A streamed answer
/// writes its coverage line after its `request` line, so it is found by span rather than by the
/// writer's sequence.
pub(super) fn coverage(
    tx: &rusqlite::Transaction<'_>,
    trace: &str,
    span: Option<&str>,
) -> rusqlite::Result<Option<Covered>> {
    tx.query_row(
        "SELECT id, (SELECT count(*) FROM json_each(files)), elided FROM coverage \
         WHERE trace = ?1 AND (?2 IS NULL OR span = ?2) ORDER BY id LIMIT 1",
        params![trace, span],
        |row| {
            Ok(Covered {
                id: row.get(0)?,
                files: row.get(1)?,
                elided: row.get(2)?,
            })
        },
    )
    .optional()
}

/// Truncates `rows`, read with one row past `max`, to `max`, and says whether that cut any.
fn keep<T>(rows: &mut Vec<T>, max: i64) -> bool {
    let max = usize::try_from(max).unwrap_or(usize::MAX);
    let over = rows.len() > max;
    rows.truncate(max);
    over
}

/// A value tree the index has as JSON text, written into the answer as it is. A tree the ingester
/// wrote is always JSON, so text that is not is given as a string.
pub(super) fn tree(text: &str) -> Box<RawValue> {
    match serde_json::from_str::<&RawValue>(text) {
        Ok(raw) => raw.to_owned(),
        Err(_) => {
            serde_json::value::to_raw_value(text).unwrap_or_else(|_| RawValue::NULL.to_owned())
        }
    }
}

/// A JSON error body with `message`.
pub(super) fn error(status: StatusCode, message: &str) -> (StatusCode, Vec<u8>) {
    let body = serde_json::json!({ "error": message });
    (status, body.to_string().into_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_filter_reads_its_keys_and_names_a_wrong_one() {
        let filter =
            Filter::parse("before=40&since=3&limit=20&trace=4bf92f3577b34da6a3ce929d0e0e4736")
                .expect("a valid filter");
        assert_eq!(filter.before, Some(40));
        assert_eq!(filter.since, Some(3));
        assert_eq!(filter.limit, Some(20));
        assert!(filter.trace.is_some());
        assert!(Filter::parse("").is_ok());
        assert!(Filter::parse("limit=0").is_err());
        assert!(Filter::parse("limit=501").is_err());
        assert!(Filter::parse("before=-1").is_err());
        assert!(Filter::parse("span=00F067AA0BA902B7").is_err());
        assert!(Filter::parse("order=asc").is_err());
    }

    #[test]
    fn a_request_key_needs_its_trace_id() {
        let key = Key::parse("trace=4bf92f3577b34da6a3ce929d0e0e4736&span=00f067aa0ba902b7")
            .expect("a valid key");
        assert_eq!(key.span.as_deref(), Some("00f067aa0ba902b7"));
        assert!(Key::parse("span=00f067aa0ba902b7").is_err());
        assert!(Key::parse("trace=4bf92f3577b34da6a3ce929d0e0e4736&limit=3").is_err());
    }

    /// An index of `requests` rows named `name`, each in its own batch, one in ten of which threw,
    /// and the scratch folder that deletes it once dropped.
    fn index_of(name: &str, requests: i64) -> (nvs_repo::Scratch, PathBuf) {
        let dir = nvs_repo::scratch(&format!("debug-page-{name}-{requests}"));
        let path = dir.join("index.sqlite");
        drop(super::super::index::Index::open(&path).expect("the index is created"));
        let mut writer = Connection::open(&path).expect("the index opens for writing");
        let tx = writer.transaction().expect("a write transaction");
        tx.execute(
            "INSERT INTO exception_groups (id, class, file, line, count, first_us, last_us) \
             VALUES (1, 'RuntimeError', '/app/main.nvs', 7, 1, 0, 0)",
            [],
        )
        .expect("the group is written");
        for n in 0..requests {
            tx.execute(
                "INSERT INTO requests (writer, seq, batch, trace, span, start_us, duration_us, \
                 method, route, path, status, exception_group) \
                 VALUES ('w', ?1, ?1, printf('%032x', ?1), printf('%016x', ?1), ?1, 10, 'GET', \
                 '/items', '/items', 200, ?2)",
                params![n, (n % 10 == 0).then_some(1)],
            )
            .expect("the request is written");
        }
        tx.commit().expect("the requests are committed");
        drop(writer);
        (dir, path)
    }

    /// The SQLite virtual-machine steps of reading the newest page of an index of `requests` rows.
    fn newest_page_steps(requests: i64) -> u64 {
        let (_dir, path) = index_of("steps", requests);
        let mut db = connect(&path).expect("the index opens for reading");
        let steps = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
        let counted = std::sync::Arc::clone(&steps);
        db.progress_handler(
            1,
            Some(move || {
                counted.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                false
            }),
        )
        .expect("the progress handler is set");
        let filter = Filter::parse("").expect("an empty filter");
        let read = page(&mut db, &filter).expect("the newest page is read");
        assert_eq!(read.requests.len(), 100);
        steps.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// `rule:testing/the-viewer-shows-the-stream-and-hands-off-every-artifact`: the viewer is fast
    /// at any size of index. The newest page reads the same number of SQLite steps from an index
    /// of 1000 requests as from one of 20000, so its cost does not grow with the index. This is
    /// the viewer's perf proof (`data/proofs/skip/tools/cli/the-debug-viewer.json`).
    // covers: tools:cli/the-debug-viewer
    #[test]
    fn the_newest_page_reads_the_same_steps_at_any_index_size() {
        let small = newest_page_steps(1_000);
        let large = newest_page_steps(20_000);
        assert!(small > 0, "the progress handler counted no step");
        assert_eq!(
            small, large,
            "the newest page's SQLite steps grew with the index"
        );
    }

    /// A filtered `since` page says it was cut only when what arrived after `since` passed the
    /// scan's floor. Otherwise a filtered list that follows new requests would load its newest
    /// page again on every batch of an index larger than one scan.
    #[test]
    fn a_filtered_since_page_is_cut_only_when_what_arrived_passes_the_floor() {
        let total = FILTER_SCAN + 500;
        let (_dir, path) = index_of("since", total);
        let mut db = connect(&path).expect("the index opens for reading");
        let since = total - 10;
        let recent = Filter::parse(&format!("since={since}&threw=false")).expect("a valid filter");
        let read = page(&mut db, &recent).expect("the since page is read");
        assert_eq!(
            read.requests.len(),
            9,
            "the nine new requests that did not throw"
        );
        assert_eq!(
            read.older, None,
            "nothing that arrived lies below the floor"
        );
        // Every request took 10 µs, so these pages match none and are never full.
        let none = |since: i64| {
            Filter::parse(&format!("since={since}&min_us=11")).expect("a valid filter")
        };
        let read = page(&mut db, &none(since)).expect("the since page is read");
        assert_eq!((read.requests.len(), read.older), (0, None));
        let read = page(&mut db, &none(0)).expect("the since page is read");
        assert!(read.requests.is_empty());
        assert!(
            read.older.is_some(),
            "what arrived since batch 0 passes the floor"
        );
    }
}
