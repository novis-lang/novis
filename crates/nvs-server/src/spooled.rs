//! `rule:testing/the-debug-stream-reaches-the-service-through-the-disk`'s `request` line, written
//! at the door, where every answer the server counts is complete.
//!
//! # Which gate an answer is under
//!
//! A request that ran a program is recorded under the gate its isolate read where it finished
//! ([`nvs_runtime::host::Completion::store`]), so a request whose own `Core\Config::set` turned
//! `[debug] store` off is not recorded. An answer the door wrote alone, and a run whose completion
//! never came back, is recorded under the snapshot it answered under. A streamed answer's line is
//! written where its isolate is joined, once the body has ended ([`Pending`]), so it carries the
//! status the head went out with and the gate the program ended under. The health probe is not
//! recorded, as the access log does not write it.
//!
//! # What `development` adds
//!
//! The request's input and its response
//! (`rule:testing/a-recorded-request-keeps-its-input-with-credentials-replaced`). The head is
//! copied at the door ([`head`]) where the host's snapshot has the store on in `development`, which
//! an `[[app]]` block cannot change. The body is recorded as the program pulls it
//! (`crate::body::Supply::record`), so a body the program never read is recorded as not read. The
//! response is read off the answer the door counts ([`response`]): its headers and the bytes of a
//! whole body. A file it sent is not read again. The four credential headers are replaced in both.
//! The query string is held as it was sent and loses its credentials when the line is written
//! ([`Held`]).
//! A streamed body is recorded as `hyper` takes each chunk ([`Tail`]). The isolate can be joined
//! before `hyper` has taken the last one, so the line is written by whichever of the join and the
//! body's end comes second.
//!
//! # Why a request was refused
//!
//! `rule:testing/a-refused-request-names-its-cause`. The door's own refusal carries its cause on
//! the answer ([`crate::Reply::refused`]), a refusal it left on the carrier for a program comes
//! back with the program's ending, and an uncaught capability denial is read off the exception.
//! The line names the first of the three it finds.
//!
//! **What it spends:** with `[debug] store` off, one read of the resolved configuration per request
//! where the door copies the head, and one more per answer the door wrote alone. With it on, one `request` line built
//! and written per answer, one boxed [`Ran`] per answer a program ran (its memory peak and limit,
//! its handler's name and the body bytes read, carried from the isolate's end to the line), and per streamed answer its method, path and route held until its body
//! ends. In `development`, per request, a copy of its head and the recorded body bytes, at most
//! `spool::BODY_CHUNK` of them held at once for each of the request and the response.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use hyper::HeaderMap;
use hyper::header::CONTENT_LENGTH;
use nvs_runtime::host::Completion;
use nvs_runtime::spool::{self, BodyOf, Recorder, Store};

use crate::serve::Answer;

/// What the door knows about how the answer it counts ended.
#[derive(Debug)]
pub enum Ending {
    /// The door wrote the answer alone, or the program's completion never came back, so the gate
    /// is read off the snapshot the answer was written under.
    Door,
    /// The program ended, with what its line records, or `None` where it ended with the store
    /// off. Boxed because an `Ending` is held across the handler's wait, on the connection's
    /// stack, and only a recorded request pays for the box.
    Ran(Option<Box<Ran>>),
    /// The head went out while the program still writes the body, so the line waits for the join.
    Later,
}

impl Ending {
    /// How `done` ended: its gate, and under it its failure, its coverage and what its context
    /// knew as it finished.
    #[must_use]
    pub fn of(done: &Completion) -> Self {
        Self::Ran(done.store.map(|store| {
            Box::new(Ran {
                store,
                coverage: coverage(done),
                outcome: Outcome {
                    exception: done.error.as_ref().map(spool::Exception::of),
                    finished: done.recorded.clone(),
                    bytes_in: None,
                },
            })
        }))
    }

    /// Records `bytes`, the request body bytes the server read, on a recorded run.
    pub fn read(&mut self, bytes: Option<u64>) {
        if let Self::Ran(Some(ran)) = self {
            ran.outcome.bytes_in = bytes;
        }
    }

    /// The gate the line is written under and what it records, with the coverage line written
    /// under that gate first. `under` is the gate of an answer the door wrote alone.
    pub fn settled(
        self,
        under: impl FnOnce() -> Option<Store>,
        trace: &nvs_runtime::TraceContext,
    ) -> (Option<Store>, Outcome) {
        match self {
            Self::Ran(Some(ran)) => {
                let Ran {
                    store,
                    coverage,
                    outcome,
                } = *ran;
                covered(Some(store), trace, coverage);
                (Some(store), outcome)
            }
            Self::Ran(None) => (None, Outcome::default()),
            Self::Door | Self::Later => (under(), Outcome::default()),
        }
    }
}

/// A recorded program's ending: its gate, the lines it ran, and what its line records.
#[derive(Debug)]
pub struct Ran {
    /// The gate it ended under.
    pub store: Store,
    /// The lines it ran, where its host counted them.
    pub coverage: Option<spool::Coverage>,
    /// What its `request` line records of it.
    pub outcome: Outcome,
}

/// What a `request` line records of the program that ran, beside what the door knows.
#[derive(Debug, Default)]
pub struct Outcome {
    /// The exception the request did not catch.
    pub exception: Option<spool::Exception>,
    /// Its memory peak and limit and its handler.
    pub finished: Option<spool::Finished>,
    /// The request body bytes the server read.
    pub bytes_in: Option<u64>,
}

/// The lines `done` ran, where its host located its table: a development server whose `[debug]
/// mode` names `coverage`. `None` for every other request, which has no table.
#[must_use]
pub fn coverage(done: &Completion) -> Option<spool::Coverage> {
    let hits = done.coverage.as_deref()?;
    hits.lines()?;
    Some(spool::Coverage {
        span: None,
        files: hits
            .line_counts()
            .into_iter()
            .map(|(file, lines)| (file.to_owned(), lines))
            .collect(),
        elided: false,
    })
}

/// Writes the `coverage` line of the request `trace` names, under `store`. Writes nothing where
/// the store is off.
pub fn covered(
    store: Option<Store>,
    trace: &nvs_runtime::TraceContext,
    coverage: Option<spool::Coverage>,
) {
    let (Some(store), Some(mut coverage)) = (store, coverage) else {
        return;
    };
    coverage.span = Some(trace.span_id_hex());
    spool::record_under(store, trace, spool::Record::Coverage(coverage));
}

/// What a `request` line says about one answer.
#[derive(Debug)]
pub struct Answered<'a> {
    /// The request method.
    pub method: &'a str,
    /// The path, without the query.
    pub path: &'a str,
    /// The route pattern that matched, when one did.
    pub route: Option<&'a str>,
    /// The status the answer went out with.
    pub status: u16,
    /// How long the request ran.
    pub took: Duration,
    /// Why the door refused the request, where it left a cause on the answer it wrote.
    pub refused: Option<spool::Refused>,
    /// What the line records of the program that ran.
    pub outcome: Outcome,
    /// The response body bytes, where their length is known as the head goes out.
    pub bytes_out: Option<u64>,
    /// The request's input, copied where the store is on in `development`.
    pub input: Option<Held>,
    /// The response's headers and body, recorded where the store is on in `development`.
    pub response: Option<spool::Response>,
}

/// A request's input until its line is written. Its query string is still as the client sent it,
/// because the program can read a `secret` value out of it until the request ends.
#[derive(Debug)]
pub struct Held {
    input: spool::Input,
    /// The `secret` values the program read out of the query, once a program runs.
    query: Option<Rc<spool::RecordedQuery>>,
}

impl Held {
    /// Follows `request`, whose program may read `secret` values out of the query.
    pub fn follow(&mut self, request: &nvs_runtime::Inbound) {
        self.query = Some(request.head().record_query());
    }

    /// The input as the line records it: the query string without its credentials.
    fn written(mut self) -> spool::Input {
        self.input.query = self.query.unwrap_or_default().written(&self.input.query);
        self.input
    }
}

/// The input of a request with `query` and `headers`, before its body is read: each header in the
/// order the server read it, the values of one name together, with the credentials replaced.
#[must_use]
pub fn head(query: Option<&str>, headers: &HeaderMap) -> Held {
    let declared = headers
        .get(CONTENT_LENGTH)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.trim().parse::<u64>().ok());
    Held {
        input: spool::Input {
            query: query.unwrap_or_default().to_owned(),
            headers: headers
                .iter()
                .map(|(name, value)| spool::header(name.as_str(), value.as_bytes()))
                .collect(),
            body: spool::Body {
                declared,
                ..spool::Body::default()
            },
        },
        query: None,
    }
}

/// Puts the body `recorded` holds into `input`. A body nobody recorded stays not read.
/// Its credential fields are replaced as its `Content-Type` says it is written.
pub fn read_into(input: Option<&mut Held>, recorded: Option<Recorder>) {
    if let (Some(Held { input, .. }), Some(mut recorded)) = (input, recorded) {
        let content_type = input
            .headers
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case("content-type"))
            .map(|(_, value)| value.as_str());
        recorded.check_credentials(content_type);
        input.body = recorded.finish(input.body.declared);
    }
}

/// The most bytes of a response's header names and values that a `request` line has.
///
/// No memory limit counts the line, and a program may write headers as long as its own limit
/// allows. This is more than the head of a request may have (`crate::serve::MAX_HEAD_BYTES`).
const RESPONSE_HEADERS_MAX: usize = 512 << 10;

/// `headers` as a `request` line records them, at most [`RESPONSE_HEADERS_MAX`] bytes. A value
/// that does not fit is written as its size, and a header whose name does not fit is left out.
fn recorded_headers(headers: &HeaderMap) -> Vec<(String, String)> {
    let mut room = RESPONSE_HEADERS_MAX;
    let mut recorded = Vec::new();
    for (name, value) in headers {
        let whole = name.as_str().len().saturating_add(value.len());
        let line = if whole <= room {
            spool::header(name.as_str(), value.as_bytes())
        } else {
            let elided = format!("[elided: {} bytes]", value.len());
            if name.as_str().len().saturating_add(elided.len()) > room {
                continue;
            }
            (name.as_str().to_owned(), elided)
        };
        // A redacted value or one with replaced bytes may be longer than what arrived.
        room = room.saturating_sub(line.0.len().saturating_add(line.1.len()));
        recorded.push(line);
    }
    recorded
}

/// The response `headers` and `body` as a `request` line records them, under `store` in `trace`.
/// A body longer than `spool::BODY_INLINE` is written as `body` lines here. A file is recorded as
/// not read, and a streamed body is filled in by its [`Tail`].
#[must_use]
pub fn response(
    headers: &HeaderMap,
    body: &Answer,
    store: Store,
    trace: nvs_runtime::TraceContext,
) -> spool::Response {
    let body = match body {
        Answer::Whole { .. } if !store.keeps(nvs_config::capture::Keeps::BODIES) => {
            spool::Body::default()
        }
        Answer::Whole { head, rest } => {
            let mut recorder = Recorder::new(BodyOf::Response, store, trace);
            for chunk in head.iter().chain(rest) {
                recorder.push(chunk);
            }
            recorder.finish(None)
        }
        Answer::File { .. } | Answer::Streaming { .. } => spool::Body::default(),
    };
    spool::Response {
        headers: recorded_headers(headers),
        body,
    }
}

/// The gate an answer the door wrote alone is under: `[debug] store` as `under` resolves it. The
/// snapshot's flag is tested first, so a request with the store off builds no `Request`.
#[must_use]
pub fn door_store(
    under: &Arc<nvs_config::Snapshot>,
    granted: Option<nvs_config::capture::Grant>,
) -> Option<Store> {
    if !under.debug_store() && granted.is_none() {
        return None;
    }
    let mut request = nvs_config::Request::new(Arc::clone(under));
    if let Some(grant) = granted {
        request.set_capture(grant);
    }
    Store::of(&request)
}

/// The capture the door matches a request to, by its headers and the share of requests
/// (`rule:testing/a-capture-is-armed-for-a-window`). With nothing armed it reads one atomic number,
/// and the clock is read only once something is.
#[must_use]
pub fn door_capture(headers: &HeaderMap) -> Option<nvs_config::capture::Grant> {
    if !nvs_config::capture::any_armed() {
        return None;
    }
    nvs_config::capture::at_door(Instant::now(), |name| {
        headers.get(name).map(hyper::header::HeaderValue::as_bytes)
    })
}

/// The capture a request is matched to once its route is known: one armed for the pattern the
/// request matched. With nothing armed it reads one atomic number, and a request that matched no
/// route reads nothing more.
#[must_use]
pub fn route_capture(inbound: &nvs_runtime::Inbound) -> Option<nvs_config::capture::Grant> {
    if !nvs_config::capture::any_armed() {
        return None;
    }
    nvs_config::capture::at_route(Instant::now(), inbound.route()?.pattern())
}

/// `recorded` as `store` keeps it: its headers where it keeps `headers`, and its body where it
/// keeps `bodies`. A `development` record keeps both.
fn kept<T>(
    recorded: Option<T>,
    store: Store,
    parts: impl FnOnce(&mut T) -> (&mut Vec<(String, String)>, &mut spool::Body),
) -> Option<T> {
    use nvs_config::capture::Keeps;
    let mut recorded = recorded.filter(|_| store.keeps_input())?;
    let (headers, body) = parts(&mut recorded);
    if !store.keeps(Keeps::HEADERS) {
        headers.clear();
    }
    if !store.keeps(Keeps::BODIES) {
        *body = spool::Body {
            declared: body.declared,
            ..spool::Body::default()
        };
    }
    Some(recorded)
}

/// Writes the `request` line for `answered` in `trace`, under `store`. Writes nothing where the
/// store is off.
pub fn request(store: Option<Store>, trace: &nvs_runtime::TraceContext, answered: Answered<'_>) {
    let Some(store) = store else {
        return;
    };
    let duration_us = micros(answered.took);
    let now_us = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, micros);
    let Outcome {
        exception,
        finished,
        bytes_in,
    } = answered.outcome;
    // The door's own answer first, then a refusal it left on the carrier for the program, then a
    // capability the program threw and did not catch.
    let refused = answered
        .refused
        .or_else(|| finished.as_ref().and_then(|finished| finished.refused))
        .or_else(|| {
            exception
                .as_ref()
                .and_then(|thrown| spool::Refused::thrown(&thrown.class, &thrown.message))
        });
    // A panic or a limit that stopped the program goes in before the line, as its events do.
    if let Some(finished) = finished.as_ref() {
        spool::faulted(
            store,
            finished,
            exception.as_ref().map(|thrown| thrown.message.as_str()),
        );
    }
    let (memory_peak, memory_limit, handler) = finished.map_or((None, None, None), |finished| {
        (
            Some(finished.memory_peak),
            finished.memory_limit,
            finished.handler,
        )
    });
    let line = spool::Request {
        span: Some(trace.span_id_hex()),
        start_us: now_us.saturating_sub(duration_us),
        duration_us,
        method: answered.method.to_owned(),
        route: answered.route.map(str::to_owned),
        path: answered.path.to_owned(),
        status: answered.status,
        memory_peak,
        memory_limit,
        handler,
        bytes_in,
        bytes_out: answered.bytes_out,
        exception,
        input: kept(answered.input.map(Held::written), store, |input| {
            (&mut input.headers, &mut input.body)
        }),
        response: kept(answered.response, store, |response| {
            (&mut response.headers, &mut response.body)
        }),
        refused,
        capture: store.capture.map(|grant| grant.id),
    };
    spool::record_under(store, trace, spool::Record::Request(Box::new(line)));
}

/// A streamed answer's `request` line, held from the head until the body ends. Made only where the
/// snapshot has `[debug] store` on, because a request can turn the key off and never on.
#[derive(Debug)]
pub struct Pending {
    method: Box<str>,
    path: Box<str>,
    route: Option<Box<str>>,
    status: u16,
    refused: Option<spool::Refused>,
    bytes_out: Option<u64>,
    began: Instant,
    trace: nvs_runtime::TraceContext,
    under: Store,
    input: Option<Held>,
    response: Option<spool::Response>,
    tail: Option<Rc<RefCell<Tailing>>>,
}

impl Pending {
    /// The line for an answer whose head went out with `status`, or `None` where `under` has the
    /// store off. `tail` records the response body, where the line records one.
    #[must_use]
    pub fn of(
        answered: Answered<'_>,
        began: Instant,
        trace: nvs_runtime::TraceContext,
        under: Option<Store>,
        tail: Option<&Tail>,
    ) -> Option<Self> {
        Some(Self {
            method: answered.method.into(),
            path: answered.path.into(),
            route: answered.route.map(Box::from),
            status: answered.status,
            refused: answered.refused,
            bytes_out: answered.bytes_out,
            began,
            trace,
            under: under?,
            input: answered.input,
            response: answered.response,
            tail: tail.map(|tail| Rc::clone(&tail.0)),
        })
    }

    /// Writes the line under the gate `done` ended with, or the snapshot's where the completion
    /// never came back, with the request body `recorded` holds and the `read` bytes the server
    /// read of it. Where `hyper` has not taken the whole response body yet, its [`Tail`] writes
    /// the line when the body ends.
    pub fn written(
        mut self,
        done: Option<&Completion>,
        recorded: Option<Recorder>,
        read: Option<u64>,
    ) {
        read_into(self.input.as_mut(), recorded);
        let mut ending = done.map_or(Ending::Door, Ending::of);
        ending.read(read);
        let under = self.under;
        let (store, outcome) = ending.settled(|| Some(under), &self.trace);
        let Some(tail) = self.tail.take() else {
            self.write(store, outcome);
            return;
        };
        let mut tailing = tail.borrow_mut();
        match tailing.body.take() {
            Some(body) => {
                drop(tailing);
                self.write_with(body, store, outcome);
            }
            None => tailing.line = Some((self, store, outcome)),
        }
    }

    /// Writes the line with `body` as the response body.
    fn write_with(mut self, body: spool::Body, store: Option<Store>, outcome: Outcome) {
        if let Some(response) = self.response.as_mut() {
            response.body = body;
        }
        self.write(store, outcome);
    }

    /// Writes the line under `store`, with `outcome`. The duration runs to now.
    fn write(self, store: Option<Store>, outcome: Outcome) {
        request(
            store,
            &self.trace,
            Answered {
                method: &self.method,
                path: &self.path,
                route: self.route.as_deref(),
                status: self.status,
                took: self.began.elapsed(),
                refused: self.refused,
                outcome,
                bytes_out: self.bytes_out,
                input: self.input,
                response: self.response,
            },
        );
    }
}

/// A streamed response's body, recorded as `hyper` takes each chunk. It is on the
/// `Answer::Streaming` it records, so the body has ended once that answer is dropped.
#[derive(Debug)]
pub struct Tail(Rc<RefCell<Tailing>>);

/// What a streamed body's [`Tail`] and its [`Pending`] line share.
#[derive(Debug)]
struct Tailing {
    /// The body's bytes so far, until the body ends.
    recorder: Option<Recorder>,
    /// The body as the line records it, from its end until the join.
    body: Option<spool::Body>,
    /// The line and the gate it is written under, from the join until the body ends.
    line: Option<(Pending, Option<Store>, Outcome)>,
}

impl Tail {
    /// A recording of a response body sent under `store` in `trace`.
    #[must_use]
    pub fn new(store: Store, trace: nvs_runtime::TraceContext) -> Self {
        Self(Rc::new(RefCell::new(Tailing {
            recorder: Some(Recorder::new(BodyOf::Response, store, trace)),
            body: None,
            line: None,
        })))
    }

    /// Records `bytes`, the next chunk `hyper` takes.
    pub fn push(&self, bytes: &[u8]) {
        if let Some(recorder) = self.0.borrow_mut().recorder.as_mut() {
            recorder.push(bytes);
        }
    }

    /// Ends the body, and writes the line where the join has already happened. A second call does
    /// nothing.
    pub fn ended(&self) {
        let mut tailing = self.0.borrow_mut();
        let Some(recorder) = tailing.recorder.take() else {
            return;
        };
        let body = recorder.finish(None);
        match tailing.line.take() {
            Some((line, store, outcome)) => {
                drop(tailing);
                line.write_with(body, store, outcome);
            }
            None => tailing.body = Some(body),
        }
    }
}

impl Drop for Tail {
    fn drop(&mut self) {
        self.ended();
    }
}

fn micros(span: Duration) -> u64 {
    u64::try_from(span.as_micros()).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use hyper::HeaderMap;
    use hyper::header::{HeaderName, HeaderValue};
    use nvs_runtime::spool::Store;

    use super::response;
    use crate::serve::Answer;

    /// The line of a response has at most a bounded number of header bytes, because no memory
    /// limit counts them. A value that does not fit says its size, and a short one after it is
    /// whole.
    #[test]
    fn a_recorded_response_has_a_bounded_number_of_header_bytes() {
        let mut headers = HeaderMap::new();
        let long = HeaderValue::from_str(&"v".repeat(4 << 20)).expect("a header value");
        headers.insert("x-long", long);
        headers.insert("x-short", HeaderValue::from_static("short"));
        for at in 0..200 {
            let name = format!("{}{at}", "n".repeat(8 << 10));
            let name = HeaderName::from_bytes(name.as_bytes()).expect("a header name");
            headers.insert(name, HeaderValue::from_static("1"));
        }
        let store = Store {
            spool_max: u64::MAX,
            development: true,
            body_max: 1024,
            capture: None,
        };
        let body = Answer::Whole {
            head: None,
            rest: std::collections::VecDeque::new(),
        };
        let trace = nvs_runtime::TraceContext::started();
        let recorded = response(&headers, &body, store, trace).headers;
        let bytes: usize = recorded
            .iter()
            .map(|(name, value)| name.len() + value.len())
            .sum();
        assert!(bytes <= 512 << 10, "{bytes} bytes of headers are recorded");
        let of = |name: &str| {
            recorded
                .iter()
                .find(|(one, _)| one == name)
                .map(|(_, value)| value.as_str())
        };
        assert_eq!(of("x-long"), Some("[elided: 4194304 bytes]"));
        assert_eq!(of("x-short"), Some("short"));
    }
}
