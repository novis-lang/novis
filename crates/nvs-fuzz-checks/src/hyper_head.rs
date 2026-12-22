use std::io::{Read as _, Write as _};
use std::net::{Ipv4Addr, Shutdown, SocketAddr, TcpStream};
use std::ops::ControlFlow;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use nvs_config::{Capacity, Waits};
use nvs_host::{Isolate, NvsListener, Output, Program};
use nvs_runtime::{Ctx, OutputSink, TaskRoot, Value};
use nvs_server::admit::Ceiling;
use nvs_server::heads::Scanner;
use nvs_server::serve::{MAX_HEAD_BYTES, MAX_HEADER_LINES, MAX_URI_BYTES};
use nvs_server::{
    Admission, Arrived, Cors, Draining, Incoming, Origin, Record, Reply, Request, Secure, Serving,
    Trusted,
};

/// How long the client waits for the server to answer or close. A hang guard:
/// every input ends at the client's end of stream or at one of [`WAITS`] long
/// before it.
const PATIENCE: Duration = Duration::from_secs(60);

/// The server's waits for this target. Short, so that a connection the client
/// leaves open ends soon after its last answer. A wait only chooses which
/// answer an input gets, and the check holds for each of them.
const WAITS: Waits = Waits {
    header: Duration::from_millis(250),
    body_idle: Duration::from_millis(250),
    write_idle: Duration::from_secs(10),
    keepalive: Duration::from_millis(10),
    drain: Duration::from_secs(1),
};

/// `hyper`'s head parser, driven the way the server drives it: the input is
/// written down one loopback connection that `nvs_server::serve_on_this_core`
/// accepts and hands to `serve_connection`, and the client reads until the
/// server closes.
///
/// The first input byte chooses how the client ends. An even byte ends its
/// writing after the rest, which reaches the server's end-of-stream paths: a
/// cut body, an unfinished head. `hyper` closes at that end without writing an
/// answer still being made, so an odd byte leaves the connection open and the
/// server's [`WAITS`] end it.
///
/// Each input is answered or closed. What comes back is nothing, or starts
/// with a status line: `HTTP/1.0` for a request of that version, `HTTP/1.1`
/// for any other. A first answer of `2xx` means the first head
/// was one the wire limits let through: `httparse`, the reader `hyper` uses,
/// reads it whole, inside [`MAX_HEAD_BYTES`], with at most
/// [`MAX_HEADER_LINES`] headers and a target of at most [`MAX_URI_BYTES`],
/// and the smuggling scanner beside `hyper` does not refuse it.
///
/// The program behind the server reads the body to its end, so a chunked
/// body's limits are reached too. A real socket and not an in-memory stream:
/// `nvs_server::ConnectionIo` is concrete over `nvs_host::NvsConnection`, which
/// has no in-memory kind. Each input costs one loopback connection, which is
/// what bounds a search's rate.
pub fn hyper_head(data: &[u8]) {
    let Some((&how, data)) = data.split_first() else {
        return;
    };
    let answer = served(data, how % 2 == 0);
    let Some(status) = status_of(&answer) else {
        assert!(
            answer.is_empty(),
            "an answer with no status line: {:?}",
            String::from_utf8_lossy(&answer[..answer.len().min(200)])
        );
        return;
    };
    if !(200..300).contains(&status) {
        return;
    }
    let mut headers = vec![httparse::EMPTY_HEADER; 2 * MAX_HEADER_LINES];
    let mut request = httparse::Request::new(&mut headers);
    let Ok(httparse::Status::Complete(end)) = request.parse(data) else {
        panic!("answered {status} for a first head httparse does not read whole");
    };
    assert!(
        end <= MAX_HEAD_BYTES,
        "answered {status} for a head of {end} bytes"
    );
    let lines = request.headers.len();
    assert!(
        lines <= MAX_HEADER_LINES,
        "answered {status} for {lines} header lines"
    );
    let target = request.path.map_or(0, str::len);
    assert!(
        target <= MAX_URI_BYTES,
        "answered {status} for a target of {target} bytes"
    );
    let mut scanner = Scanner::default();
    scanner.feed(data);
    assert!(
        !scanner.heads().refused(0),
        "answered {status} for a head the scanner refuses"
    );
}

/// The three digits of the first status line in `answer`, or `None` where it
/// does not start with one.
fn status_of(answer: &[u8]) -> Option<u16> {
    let rest = answer
        .strip_prefix(b"HTTP/1.1 ")
        .or_else(|| answer.strip_prefix(b"HTTP/1.0 "))?;
    let digits = rest.get(..3)?;
    if rest.get(3) != Some(&b' ') || !digits.iter().all(u8::is_ascii_digit) {
        return None;
    }
    std::str::from_utf8(digits).ok()?.parse().ok()
}

/// The loopback address of the next input's server. A closed connection keeps
/// its server's port for a minute, and a search serves more inputs in that time
/// than one address has free ports. On Linux all of `127.0.0.0/8` is loopback
/// and each address has ports of its own, so the inputs of one process take
/// turns on 254 addresses, and the process id chooses which. Elsewhere only
/// `127.0.0.1` is sure to exist, and no search runs there.
fn loopback() -> Ipv4Addr {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    if !cfg!(target_os = "linux") {
        return Ipv4Addr::LOCALHOST;
    }
    let [_, _, high, low] = std::process::id().to_be_bytes();
    let turn = NEXT.fetch_add(1, Ordering::Relaxed) % 254 + 1;
    Ipv4Addr::new(127, high, low, turn.to_be_bytes()[3])
}

/// What a client that writes `data`, ends its writing where `half_close`, and
/// reads to the close reads back from one connection the server accepts.
fn served(data: &[u8], half_close: bool) -> Vec<u8> {
    let mut listener =
        NvsListener::bind(SocketAddr::from((loopback(), 0))).expect("the OS refused a port");
    let addr = listener
        .local_addr()
        .expect("a bound listener had no address");
    let sent = data.to_vec();
    let client = std::thread::spawn(move || written_then_read(addr, &sent, half_close));
    let handler = Rc::new(reads_the_body);
    let mut sched = nvs_host::Scheduler::new();
    let _installed =
        nvs_host::reactor::install(nvs_host::Reactor::new().expect("the OS refused a poll"));
    sched.spawn(Ctx::new(OutputSink::Sink), TaskRoot::Request, move |_ctx| {
        let serving = wide_open();
        nvs_server::serve_on_this_core(
            &mut listener,
            &handler,
            WAITS,
            &serving,
            &Draining::detached(),
            |_note| {},
            || ControlFlow::Break(()),
        )
        .expect("the accept loop failed");
    });
    nvs_host::run_until_idle(&mut sched).expect("the loop failed");
    client.join().expect("the client thread panicked")
}

/// Writes `data`, ends the writing where `half_close`, and reads until the
/// server closes. A failed write is a server that closed early, and the read
/// still returns what it answered.
fn written_then_read(addr: SocketAddr, data: &[u8], half_close: bool) -> Vec<u8> {
    let mut socket = TcpStream::connect(addr).expect("the loopback refused a connection");
    socket
        .set_read_timeout(Some(PATIENCE))
        .expect("a read timeout");
    if socket.write_all(data).is_ok() && half_close {
        // A server that already closed has ended the connection, which the
        // read below sees.
        let _ = socket.shutdown(Shutdown::Write);
    }
    let mut read = Vec::new();
    match socket.read_to_end(&mut read) {
        Ok(_) => {}
        Err(why) if why.kind() == std::io::ErrorKind::WouldBlock => {
            panic!("the server neither answered nor closed in {PATIENCE:?}")
        }
        Err(why) if why.kind() == std::io::ErrorKind::TimedOut => {
            panic!("the server neither answered nor closed in {PATIENCE:?}")
        }
        // A reset after the answer: what was read is still the answer.
        Err(_) => {}
    }
    read
}

/// A handler whose program reads the request body to its end and answers
/// `ok`.
fn reads_the_body(request: Request<Incoming>, _origin: Origin, _: &Record) -> Reply {
    let mut inbound = nvs_runtime::Inbound::new(
        request.method().as_str(),
        request.uri().path(),
        request.uri().query().unwrap_or(""),
    );
    let (head, incoming) = request.into_parts();
    for (name, value) in &head.headers {
        inbound.push_header(name.as_str(), value.as_bytes());
    }
    let supply = match nvs_server::body::of(
        &head.headers,
        incoming,
        nvs_config::defaults::LIMITS_UPLOAD_TOTAL,
    ) {
        Arrived::Streaming(supply, pull) => {
            inbound.set_body(pull);
            Some(supply)
        }
        Arrived::Absent | Arrived::TooLarge => None,
    };
    let program: Program = Box::new(|child: &mut Ctx, _args| {
        if let Some(body) = child.inbound_mut().and_then(|inbound| inbound.body()) {
            while let Ok(Some(_)) = body.next_chunk() {}
        }
        child.write_output(b"ok").expect("a buffer");
        Value::null()
    });
    Reply::Run(
        Isolate::new(program, Value::null(), Output::Capture).answering(inbound),
        supply,
        None,
    )
}

/// The server's defaults: no memory budget, the shipped secure headers, no
/// trusted proxy, closed CORS and a configuration that grants nothing.
fn wide_open() -> Serving {
    Serving::new(
        Arc::new(Admission::new(&Ceiling::of(&Capacity {
            configured: 10_000,
            per_request: None,
            budget: None,
        }))),
        Arc::new(Secure::default()),
        Arc::new(Trusted::none()),
        Arc::new(Cors::default()),
        Arc::default(),
    )
}
