//! `rule:http-server/the-accept-fan-out-is-one-worker-per-core`'s fair share,
//! on four real cores that each accept on their own handle of one listening
//! socket, as `nvs serve` runs them.
//!
//! Each core's handler answers with that core's index, so a test reads which
//! core took a connection from the body and never from a clock. A client holds
//! its connection open after the answer, so the connection stays in its core's
//! load until the test closes it.
//!
//! A test cannot pick which core a connection lands on, so the cases that need
//! one core to take every connection wedge the others. A request for `/wedge`
//! files a deadline that is already due and blocks its core's thread until the
//! test releases it, which is the fault
//! `rule:http-server/a-wedged-core-is-detected-by-its-deadline` reports. A
//! wedged core accepts nothing, so the connections that follow land on the
//! cores still turning.

use std::io::{Read as _, Write as _};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::ops::ControlFlow;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use nvs_config::Capacity;
use nvs_host::{Shed, Watchdog, Worker};
use nvs_runtime::{Ctx, OutputSink, TaskRoot};
use nvs_server::{
    Admission, Answer, Ceiling, Cors, Draining, Incoming, Origin, Record, Reply, Request, Secure,
    Serving, Trusted,
};

/// The cores every case serves on, as `[server] workers = 4` starts them.
const CORES: usize = 4;

/// How long a client waits for an answer before the case fails. A connection
/// that waits this long is a connection no core accepted. It is a hang guard
/// and decides nothing else.
const PATIENCE: Duration = Duration::from_secs(20);

/// How long a core's due deadline stays behind before the watchdog reports
/// the core wedged. Only a wedged core leaves a deadline behind, because a
/// core that turns takes each one as it falls due.
const MARGIN: Duration = Duration::from_millis(200);

/// How often the watchdog reads the cores.
const SWEEP: Duration = Duration::from_millis(20);

/// A core blocked in its handler, and what ends the block.
struct Wedge {
    /// The index of the blocked core.
    core: usize,
    /// The connection whose request blocked it.
    stream: TcpStream,
    /// Dropped, it lets the handler return.
    release: Sender<()>,
}

impl Wedge {
    /// Lets the core turn again and reads its answer. The connection stays
    /// open, so it stays in the core's load.
    fn release(self) -> TcpStream {
        let Self {
            core,
            mut stream,
            release,
        } = self;
        drop(release);
        assert_eq!(
            answer(&mut stream),
            core,
            "a wedged request was answered by another core"
        );
        stream
    }
}

/// The watchdog of a fleet that sheds wedged cores, as `nvs serve` builds it.
struct Watched {
    /// Held so the watchdog's thread runs while the fleet does.
    _watchdog: Arc<Watchdog>,
    shed: Shed,
}

/// Four cores serving one listener, and the drain that stops them.
struct Fleet {
    addr: SocketAddr,
    draining: Draining,
    cores: Vec<Worker<()>>,
    /// Each wedged handler sends its core and its release here.
    wedges: Receiver<(usize, Sender<()>)>,
    watched: Option<Watched>,
}

impl Fleet {
    /// Starts [`CORES`] cores with no watchdog, so a wedged core stays in the
    /// count the share divides by. `None` on a host that names no CPU.
    fn start() -> Option<Self> {
        Self::start_with(None)
    }

    /// Starts [`CORES`] cores under one watchdog, whose report takes a wedged
    /// core out of the count the share divides by.
    fn watched() -> Option<Self> {
        Self::start_with(Some(Arc::new(Watchdog::with(MARGIN, SWEEP, |_stall| {}))))
    }

    fn start_with(watchdog: Option<Arc<Watchdog>>) -> Option<Self> {
        let cpus = nvs_host::cpus();
        if cpus.is_empty() {
            return None;
        }
        let listener = TcpListener::bind("127.0.0.1:0").expect("the OS refused a port");
        let addr = listener
            .local_addr()
            .expect("a bound listener had no address");
        let admission = Arc::new(Admission::new(&Ceiling::of(&Capacity {
            configured: 10_000,
            per_request: None,
            budget: None,
        })));
        if let Some(watchdog) = &watchdog {
            admission.subscribe(watchdog.shed());
        }
        let serving = Serving::new(
            admission,
            Arc::new(Secure::default()),
            Arc::new(Trusted::none()),
            Arc::new(Cors::default()),
            Arc::default(),
        )
        .sharing(CORES);
        let draining = Draining::detached();
        let (wedged, wedges) = channel();
        let cores = (0..CORES)
            .map(|core| {
                let cpu = cpus[core % cpus.len()];
                let handle = listener.try_clone().expect("the listener refused a clone");
                let serving = serving.clone();
                let draining = draining.clone();
                let wedged = wedged.clone();
                let watchdog = watchdog.clone();
                Worker::spawn(cpu, move |sched| {
                    let mut listener = nvs_host::NvsListener::from_std(handle)
                        .expect("the OS refused a non-blocking listener");
                    let _installed = nvs_host::reactor::install(
                        nvs_host::Reactor::new().expect("the OS refused a poll"),
                    );
                    let _registered = watchdog.map(|watchdog| {
                        watchdog.register(
                            cpu,
                            nvs_host::reactor::with_current(|reactor| reactor.deadline_view())
                                .expect("the reactor was installed on the line above"),
                        )
                    });
                    let handler =
                        Rc::new(move |request: Request<Incoming>, _: Origin, _: &Record| {
                            if request.uri().path() == "/wedge" {
                                wedge_this_core(core, &wedged);
                            }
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
            wedges,
            watched: watchdog.map(|watchdog| Watched {
                shed: watchdog.shed(),
                _watchdog: watchdog,
            }),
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

    /// Wedges the core that accepts one new connection.
    fn wedge(&self) -> Wedge {
        let mut stream = self.connect();
        send(&mut stream, "/wedge");
        let (core, release) = self
            .wedges
            .recv_timeout(PATIENCE)
            .expect("no core took the request that wedges it");
        Wedge {
            core,
            stream,
            release,
        }
    }

    /// Waits until the watchdog's last sweep found `count` cores wedged.
    fn await_wedged(&self, count: usize) {
        let shed = &self
            .watched
            .as_ref()
            .expect("only a watched fleet reports wedged cores")
            .shed;
        let started = Instant::now();
        while shed.wedged() != count {
            assert!(
                started.elapsed() < PATIENCE,
                "the watchdog reported {} wedged cores, not {count}",
                shed.wedged()
            );
            std::thread::sleep(SWEEP);
        }
    }

    /// Closes every connection, drains the cores and waits for each to end.
    /// Every wedge is released first.
    fn stop(self, held: Vec<TcpStream>) {
        drop(held);
        self.draining.begin();
        for core in self.cores {
            core.join().expect("a core panicked");
        }
    }
}

/// Files a deadline that is due now and blocks this core's thread until the
/// test drops the release. A blocked thread polls nothing, so the deadline
/// stays behind and the watchdog reports the core.
fn wedge_this_core(core: usize, wedged: &Sender<(usize, Sender<()>)>) {
    let task = nvs_host::current_task().expect("a handler always runs in a task");
    nvs_host::reactor::with_current(|reactor| reactor.timers().arm(task, Instant::now()))
        .expect("every core installs a reactor");
    let (release, released) = channel();
    wedged
        .send((core, release))
        .expect("the test stopped waiting for the wedge");
    // The test drops the sender to release the core, so the error is the
    // release.
    let _ = released.recv();
}

/// Sends one request for `path` on `stream`.
fn send(stream: &mut TcpStream, path: &str) {
    stream
        .write_all(format!("GET {path} HTTP/1.1\r\nHost: localhost\r\n\r\n").as_bytes())
        .expect("the request could not be written");
}

/// Reads one answer on `stream` and returns the index of the core that gave
/// it. The connection stays open.
fn answer(stream: &mut TcpStream) -> usize {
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

/// Sends one request on `stream`, keeps the connection open, and returns the
/// index of the core that answered.
fn served_by(stream: &mut TcpStream) -> usize {
    send(stream, "/");
    answer(stream)
}

/// Opens one connection, waits for its answer, and returns it with the core
/// that gave it.
fn one_more(fleet: &Fleet) -> (TcpStream, usize) {
    let mut stream = fleet.connect();
    let core = served_by(&mut stream);
    (stream, core)
}

/// How many of `served` each core took.
fn per_core(served: &[usize]) -> [usize; CORES] {
    let mut counts = [0; CORES];
    for &core in served {
        counts[core] += 1;
    }
    counts
}

/// Wedges three cores of a watched fleet, so the fourth is the only live one,
/// and returns the wedges.
fn wedge_all_but_one(fleet: &Fleet) -> Vec<Wedge> {
    let wedges: Vec<Wedge> = (0..CORES - 1).map(|_| fleet.wedge()).collect();
    let mut cores: Vec<usize> = wedges.iter().map(|wedge| wedge.core).collect();
    cores.sort_unstable();
    cores.dedup();
    assert_eq!(cores.len(), CORES - 1, "one core took two wedges");
    wedges
}

/// The core no wedge is on.
fn the_free_core(wedges: &[Wedge]) -> usize {
    (0..CORES)
        .find(|core| wedges.iter().all(|wedge| wedge.core != *core))
        .expect("every core was wedged")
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

/// A core over its share takes no new connection while the other cores can,
/// and a core over its share that no other core can help takes the next
/// connection once one of its own ends.
#[test]
fn a_core_over_its_share_accepts_nothing_until_one_of_its_connections_ends() {
    // With three cores wedged, the free core is the only live one and takes
    // four connections. Released, the wedged cores hold one each, so the free
    // core holds 4 of 7 against a share of 2. The next six connections raise
    // the share to 3 and no further, so none of them is the free core's.
    let Some(fleet) = Fleet::watched() else {
        return;
    };
    let wedges = wedge_all_but_one(&fleet);
    let free = the_free_core(&wedges);
    fleet.await_wedged(CORES - 1);
    let mut held: Vec<TcpStream> = Vec::new();
    for _ in 0..4 {
        let (stream, core) = one_more(&fleet);
        assert_eq!(core, free, "a wedged core accepted a connection");
        held.push(stream);
    }
    held.extend(wedges.into_iter().map(Wedge::release));
    fleet.await_wedged(0);
    let mut later = Vec::new();
    for _ in 0..6 {
        let (stream, core) = one_more(&fleet);
        later.push(core);
        held.push(stream);
    }
    fleet.stop(held);
    assert!(
        !later.contains(&free),
        "core {free} held 4 of 7 connections and still accepted: {later:?}"
    );

    // With no watchdog the wedged cores stay in the count. The free core
    // takes three connections, 3 of 6 against a share of 2, and the fourth
    // can only be answered once one of the free core's connections ends.
    let Some(fleet) = Fleet::start() else {
        return;
    };
    let wedges = wedge_all_but_one(&fleet);
    let free = the_free_core(&wedges);
    let mut own: Vec<TcpStream> = Vec::new();
    for _ in 0..3 {
        let (stream, core) = one_more(&fleet);
        assert_eq!(core, free, "a wedged core accepted a connection");
        own.push(stream);
    }
    let mut waiting = fleet.connect();
    send(&mut waiting, "/");
    drop(own.remove(0));
    let core = answer(&mut waiting);
    own.push(waiting);
    own.extend(wedges.into_iter().map(Wedge::release));
    fleet.stop(own);
    assert_eq!(
        core, free,
        "the connection waiting on the free core was answered by a wedged one"
    );
}

/// A wedged core accepts nothing, and the cores still turning share every new
/// connection between them.
#[test]
fn a_wedged_core_leaves_its_connections_to_the_others() {
    // Fifteen connections on three live cores and one held by the wedged core
    // give a share of 6. No live core takes more than 7, so each of the three
    // takes at least one.
    let Some(fleet) = Fleet::watched() else {
        return;
    };
    let wedge = fleet.wedge();
    let wedged = wedge.core;
    fleet.await_wedged(1);
    let mut held: Vec<TcpStream> = (0..15).map(|_| fleet.connect()).collect();
    let served: Vec<usize> = held.iter_mut().map(served_by).collect();
    let counts = per_core(&served);
    held.push(wedge.release());
    fleet.stop(held);
    assert_eq!(
        counts[wedged], 0,
        "the wedged core {wedged} accepted connections: {counts:?}"
    );
    assert!(
        (0..CORES)
            .filter(|&core| core != wedged)
            .all(|core| (1..=7).contains(&counts[core])),
        "15 connections did not spread over the 3 live cores: {counts:?}"
    );
}

/// While one core is over its share and another is under it, every new
/// connection is answered, and by the core under its share.
#[test]
fn a_connection_waits_for_no_core_while_another_is_under_its_share() {
    // The free core takes eight connections while it is the only live core.
    // With one wedge released, two cores are live: the free core holds 8 of
    // 11 against a share of 6. Four more connections at once raise the share
    // to 7, so the released core takes all four.
    let Some(fleet) = Fleet::watched() else {
        return;
    };
    let mut wedges = wedge_all_but_one(&fleet);
    let free = the_free_core(&wedges);
    fleet.await_wedged(CORES - 1);
    let mut held: Vec<TcpStream> = Vec::new();
    for _ in 0..8 {
        let (stream, core) = one_more(&fleet);
        assert_eq!(core, free, "a wedged core accepted a connection");
        held.push(stream);
    }
    let released = wedges.remove(0);
    let under = released.core;
    held.push(released.release());
    fleet.await_wedged(CORES - 2);
    let mut burst: Vec<TcpStream> = (0..4).map(|_| fleet.connect()).collect();
    let served: Vec<usize> = burst.iter_mut().map(served_by).collect();
    held.extend(burst);
    held.extend(wedges.into_iter().map(Wedge::release));
    fleet.stop(held);
    assert!(
        served.iter().all(|&core| core == under),
        "core {under} was under its share and core {free} over it, \
         and the burst went to {served:?}"
    );
}
