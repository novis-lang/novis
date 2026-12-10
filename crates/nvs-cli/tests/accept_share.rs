//! `rule:http-server/the-accept-fan-out-is-one-worker-per-core`'s fair share,
//! on four real cores that each accept on their own handle of one listening
//! socket, as `nvs serve` runs them.
//!
//! Each core's handler answers with that core's index, so a test reads which
//! core took a connection from the body and never from a clock. A client holds
//! its connection open after the answer, so the connection stays in its core's
//! load until the test closes it.

use std::io::{Read as _, Write as _};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::ops::ControlFlow;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use nvs_config::Capacity;
use nvs_host::Worker;
use nvs_runtime::{Ctx, OutputSink, TaskRoot};
use nvs_server::{
    Admission, Answer, Ceiling, Cors, Draining, Incoming, Origin, Record, Reply, Request, Secure,
    Serving, Trusted,
};

/// The cores every case serves on, as `[server] workers = 4` starts them.
const CORES: usize = 4;

/// How long a client waits for an answer before the case fails. A connection
/// that waits this long is a connection no core accepted.
const PATIENCE: Duration = Duration::from_secs(20);

/// Four cores serving one listener, and the drain that stops them.
struct Fleet {
    addr: SocketAddr,
    draining: Draining,
    cores: Vec<Worker<()>>,
}

impl Fleet {
    /// Starts [`CORES`] cores, each with its own handle on one listener and
    /// one share of the process's load. `None` on a host that names no CPU.
    fn start() -> Option<Self> {
        let cpus = nvs_host::cpus();
        if cpus.is_empty() {
            return None;
        }
        let listener = TcpListener::bind("127.0.0.1:0").expect("the OS refused a port");
        let addr = listener
            .local_addr()
            .expect("a bound listener had no address");
        let serving = Serving::new(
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
        .sharing(CORES);
        let draining = Draining::detached();
        let cores = (0..CORES)
            .map(|core| {
                let handle = listener.try_clone().expect("the listener refused a clone");
                let serving = serving.clone();
                let draining = draining.clone();
                Worker::spawn(cpus[core % cpus.len()], move |sched| {
                    let mut listener = nvs_host::NvsListener::from_std(handle)
                        .expect("the OS refused a non-blocking listener");
                    let _installed = nvs_host::reactor::install(
                        nvs_host::Reactor::new().expect("the OS refused a poll"),
                    );
                    let handler = Rc::new(move |_: Request<Incoming>, _: Origin, _: &Record| {
                        Reply::Done(hyper::Response::new(Answer::new(core.to_string())))
                    });
                    sched.spawn(Ctx::new(OutputSink::Sink), TaskRoot::Request, move |_ctx| {
                        nvs_server::serve_on_this_core(
                            &mut listener,
                            &handler,
                            nvs_config::Waits::default(),
                            &serving,
                            &draining,
                            |_note| {},
                            || ControlFlow::Continue(()),
                        )
                        .expect("the accept loop failed");
                    });
                    loop {
                        let turn = nvs_host::run_until_idle(sched).expect("the core failed");
                        if turn.parked == 0 {
                            break;
                        }
                    }
                })
                .expect("the OS refused a worker thread")
            })
            .collect();
        Some(Self {
            addr,
            draining,
            cores,
        })
    }

    /// A connection that has sent nothing yet.
    fn connect(&self) -> TcpStream {
        let stream = TcpStream::connect(self.addr).expect("the loopback refused a connection");
        stream
            .set_read_timeout(Some(PATIENCE))
            .expect("the socket refused a read timeout");
        stream
    }

    /// Closes every connection, drains the cores and waits for each to end.
    fn stop(self, held: Vec<TcpStream>) {
        drop(held);
        self.draining.begin();
        for core in self.cores {
            core.join().expect("a core panicked");
        }
    }
}

/// Sends one request on `stream`, keeps the connection open, and returns the
/// index of the core that answered.
fn served_by(stream: &mut TcpStream) -> usize {
    stream
        .write_all(b"GET / HTTP/1.1\r\nHost: localhost\r\n\r\n")
        .expect("the request could not be written");
    let mut read = Vec::new();
    let mut buffer = [0_u8; 512];
    loop {
        let got = stream
            .read(&mut buffer)
            .expect("no core answered: the connection waited for an accept");
        assert!(got > 0, "the server closed the connection: {read:?}");
        read.extend_from_slice(&buffer[..got]);
        let text = String::from_utf8_lossy(&read);
        if let Some((head, body)) = text.split_once("\r\n\r\n") {
            let length: usize = head
                .lines()
                .find_map(|line| {
                    let (name, value) = line.split_once(':')?;
                    name.eq_ignore_ascii_case("content-length")
                        .then(|| value.trim().parse().ok())?
                })
                .expect("the answer had no length");
            if body.len() >= length {
                return body[..length].parse().expect("the body was no core index");
            }
        }
    }
}

/// How many of `served` each core took.
fn per_core(served: &[usize]) -> [usize; CORES] {
    let mut counts = [0; CORES];
    for &core in served {
        counts[core] += 1;
    }
    counts
}

/// Sixteen connections that arrive together land on every core, and no core
/// takes more than its share and one more.
#[test]
fn a_burst_of_concurrent_connections_spreads_over_every_core() {
    let Some(fleet) = Fleet::start() else {
        return;
    };
    let mut held: Vec<TcpStream> = (0..16).map(|_| fleet.connect()).collect();
    let served: Vec<usize> = held.iter_mut().map(served_by).collect();
    let counts = per_core(&served);
    fleet.stop(held);
    assert!(
        counts.iter().all(|&count| (1..=5).contains(&count)),
        "a burst of 16 did not spread over the 4 cores: {counts:?}"
    );
}

/// Requests one after another on one connection stay on the core that took it.
#[test]
fn one_connection_at_a_time_stays_on_one_core() {
    let Some(fleet) = Fleet::start() else {
        return;
    };
    let mut stream = fleet.connect();
    let served: Vec<usize> = (0..8).map(|_| served_by(&mut stream)).collect();
    fleet.stop(vec![stream]);
    assert!(
        served.iter().all(|&core| core == served[0]),
        "requests on one connection moved between cores: {served:?}"
    );
}
