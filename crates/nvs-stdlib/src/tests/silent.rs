//! A server on loopback that accepts a connection and sends nothing, for the tests of the
//! limits a block writes on its waits: `timeout`, and its pool's `max` and `acquire`.
//!
//! Each test gives a door, the function that opens its block, and the configuration text for
//! the port the server has. The door runs in a request of an [`nvs_host::Scheduler`], where its
//! waits park as they do in a server.

use std::cell::RefCell;
use std::io::Read as _;
use std::net::TcpListener;
use std::rc::Rc;
use std::time::{Duration, Instant};

use nvs_runtime::{Ctx, Fault};

/// Opens a block and returns the text of the error it got.
pub(crate) type Door = fn(&mut Ctx) -> String;

/// The `timeout` a case of [`ends_at_its_timeout`] writes, as the configuration spells it. It is
/// long enough that a loaded machine connects within it.
pub(crate) const TIMEOUT: &str = "500ms";

/// How long the server of [`refused_at_the_max`] waits to be told that the test is over. A door
/// that holds the slot writes a longer `timeout`, so it does not end first.
const PATIENCE: Duration = Duration::from_secs(20);

/// The text of the error in `result`.
pub(crate) fn refusal<T>(result: Result<T, Fault>) -> String {
    match result {
        Ok(_) => panic!("a server that sends nothing opened a connection"),
        Err(Fault::Thrown(_, message) | Fault::ThrownWithSlots(_, message, _)) => {
            message.to_string()
        }
        Err(other) => panic!("a silent server is an error a program can catch: {other:?}"),
    }
}

fn bound() -> (TcpListener, u16) {
    // The process's TLS client is built once, and a session before that would build another one.
    crate::tests::outbound_client();
    let listener = TcpListener::bind("127.0.0.1:0").expect("the OS refused a port");
    let port = listener
        .local_addr()
        .expect("a bound listener has an address")
        .port();
    (listener, port)
}

/// Runs `doors` requests that each go through `door` at once on one core, calls `ended` after
/// each one ends, and returns their errors in the order they ended.
fn requests(
    doors: usize,
    door: Door,
    written: &str,
    ended: impl Fn() + Clone + 'static,
) -> Vec<String> {
    let config = crate::tests::granting(written);
    let mut sched = nvs_host::Scheduler::new();
    let _installed =
        nvs_host::reactor::install(nvs_host::Reactor::new().expect("the OS refused a poll"));
    let errors = Rc::new(RefCell::new(Vec::new()));
    for _ in 0..doors {
        let errors = Rc::clone(&errors);
        let ended = ended.clone();
        let mut ctx = Ctx::buffered();
        ctx.set_config(std::sync::Arc::clone(&config));
        sched.spawn(ctx, nvs_runtime::TaskRoot::Request, move |ctx| {
            // The door parks, so nothing is borrowed until it returned.
            let error = door(ctx);
            errors.borrow_mut().push(error);
            ended();
        });
    }
    nvs_host::run_until_idle(&mut sched).expect("the loop failed");
    errors.take()
}

/// Two requests open a block whose pool has `max = 1` and a short `acquire`. The one with the
/// slot waits on the server, so the other one is refused at its `acquire`.
///
/// The server closes its connection once a request has ended, and no clock decides the order.
pub(crate) fn refused_at_the_max(door: Door, written: impl FnOnce(u16) -> String) {
    let (listener, port) = bound();
    let (close, closed) = crossbeam_channel::unbounded::<()>();
    let server = std::thread::spawn(move || {
        let connection = listener.accept().expect("no connect arrived");
        let told = closed.recv_timeout(PATIENCE).is_ok();
        drop(connection);
        told
    });
    let errors = requests(2, door, &written(port), move || {
        // The server is gone when the second request ends.
        let _ = close.send(());
    });

    assert_eq!(errors.len(), 2, "every request ran to its end");
    let full = |error: &String| error.contains("`max` of 1") && error.contains("before `acquire`");
    assert!(full(&errors[0]), "not refused at the pool: {errors:?}");
    assert!(!full(&errors[1]), "nobody had the slot: {errors:?}");
    assert!(server.join().expect("the server thread"), "{errors:?}");
}

/// One request opens a block with `timeout = `[`TIMEOUT`], and it ends at that limit while the
/// server still waits. The server closes the connection after `patience`, which is shorter than
/// the block's default `timeout`, so a limit that was not read fails the test.
pub(crate) fn ends_at_its_timeout(
    patience: Duration,
    door: Door,
    written: impl FnOnce(u16) -> String,
) {
    let (listener, port) = bound();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("no connect arrived");
        stream
            .set_read_timeout(Some(patience))
            .expect("a connected stream takes a read timeout");
        let mut sink = [0_u8; 1024];
        loop {
            match stream.read(&mut sink) {
                Ok(read) if read > 0 => {}
                // Windows and Unix name a passed read timeout differently. Every other end is
                // the client's.
                ended => {
                    return !matches!(
                        ended.map_err(|err| err.kind()),
                        Err(std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock)
                    );
                }
            }
        }
    });
    let began = Instant::now();
    let errors = requests(1, door, &written(port), || {});
    let took = began.elapsed();

    assert_eq!(errors.len(), 1, "the request ran to its end");
    assert!(
        took >= Duration::from_millis(500),
        "ended after {took:?}, before its limit: {errors:?}"
    );
    assert!(
        server.join().expect("the server thread"),
        "the request waited for the server and not for its own limit: {errors:?}"
    );
}
