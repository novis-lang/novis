//! `nvs debug`'s listener: the viewer's page, its two files and its API, served to that page and
//! to nothing else (`rule:testing/the-viewer-shows-the-stream-and-hands-off-every-artifact`).
//!
//! **One thread per connection, and every read and write blocks it.** `nvs debug` has no core and
//! no reactor, so `hyper` is driven by [`nvs_host::block_on()`], which parks the thread off a core,
//! over a transport whose every poll is a blocking call. `half_close` is on, so `hyper` never reads
//! while it writes a response: an event stream waits on the watermark and never on the browser.
//! A request arrives whole within [`IDLE`] and so does a TLS handshake ([`Timed`]), and a write
//! waits at most [`STALLED`]. So a tab that went away ends its thread, and a client that sends one
//! byte at a time cannot keep it. Past [`MAX_CONNECTIONS`] a new connection is closed at once. A thread per open
//! connection is the price, bought for no scheduler in `nvs debug` and no `Pending` path to get
//! right.
//!
//! **A connection answers one request and closes.** This listener has no
//! `nvs_server::heads::Scanner`, so a proxy in front may read the end of a request elsewhere than
//! `hyper` does. With no second request on a connection, the bytes after the first one get no answer,
//! and no answer reaches another client of the proxy. It costs a browser one connection per request,
//! and off loopback a TLS handshake each. Every client in this crate sends `Connection: close`.
//!
//! **Who is served.** On loopback, a `Host` must name a loopback address or `localhost` with the
//! bound port, or `[debug] url`'s host and port, which turns away a page that rebinds its own name
//! to this address. An `Origin` equal to `[debug] url`'s is the page's own too, because a proxy
//! that rewrites `Host` leaves the browser sending it. Off loopback the
//! name a browser uses is not known here, because a published port and a container's name change
//! it, so the token alone decides. On every bind the token is needed: [`super::secure`] loads it,
//! and off loopback the TLS configuration too. The link carries the token once, and from then on
//! an `HttpOnly`, `SameSite=Strict` cookie does. Off loopback it is the session cookie
//! `__Host-nvs-debug`, `Secure`. On loopback it is named by the token's hash
//! ([`nvs_config::viewer::loopback_cookie`]) and lasts 400 days, renewed on each page it admits,
//! so one sign-in covers every local service of one person on every port, and a service with
//! another token keeps a cookie of its own. Another local account or a page that reaches the
//! port has no token, so it reads no request data. Everywhere, an `Origin` that is sent must be the page's own, a
//! request that changes something needs that `Origin` and a JSON body, and every response carries
//! [`CSP`], `nosniff`, `no-referrer` and `no-store`.
//!
//! **An editor frames the page under `/embed/<token>/`.** A framed page is cross-site to its frame,
//! so its browser neither keeps nor sends the `SameSite=Strict` cookie. Under that prefix the token
//! is the path's next segment, compared in constant time before any route, and no cookie is read or
//! set. The page, its two files and every `/api/` route are served there, the page naming its files
//! under the prefix. Only an admitted response under the prefix carries [`CSP_EMBED`], whose
//! `frame-ancestors` is `vscode-webview:` and `vscode-file://vscode-app`; every other one, a wrong
//! token's `401` included, keeps `'none'`. The browser checks every ancestor, and the desktop
//! editor's own window, around its webview, is `vscode-file://vscode-app`, which no web page can be. The token in the path spends nothing new: `no-referrer` keeps it out of every request
//! the page makes, nothing here logs a path, and the page's own script can already read all the
//! token opens.
//!
//! **The watermark is pushed, never the records**
//! (`rule:testing/the-ingester-runs-whether-or-not-anyone-is-looking`). The ingest loop publishes the last committed batch into a [`Watermark`],
//! and each `/api/events` stream sends the newest number it has not sent yet. A tab that does not
//! read blocks its own thread's write and nothing else, and a number it missed is replaced by the
//! next one, so nothing buffers.
//!
//! **A body is read only once the checks pass.** A `PUT` or `POST` body is read up to
//! [`settings::BODY_MAX`] after the host, the origin and the token are admitted. A longer body is a
//! `413`. `POST /api/replay` sends to the [`super::Target`] the service was given, never to an
//! address in its body ([`replay`]).
//!
//! **`GET /api/service` names this service** to `nvs debug list` ([`super::list`]): the data
//! folder and the project, behind the token like every other route, and only on the viewer's
//! listener. It carries no request data.
//!
//! **A link with `?once=` signs in with a code** ([`super::sign_in`]). `POST /api/sign-in-code`
//! makes one for the account of the connection that asks, or answers `null` where the kernel names
//! none. `nvs debug open` puts it in a browser's arguments, where the token would be readable.
//!
//! **A taken port names the service on it.** When the bind fails and a live entry lists that
//! address, the error names that service's project and data folder.
//!
//! **A request may name a server** (`rule:testing/the-project-lists-its-debug-servers`). On the
//! viewer's listener, `GET /api/servers` lists the servers the developer reaches, and an `/api/`
//! route whose query has `remote=` or `group=` is sent there by [`super::remote`] once every
//! check above passed. A remote listener has no server list and sends nothing on.
//!
//! **A wrong connection on the TLS port is named**
//! (`rule:security/a-failed-tls-connection-names-its-fix`). The first byte is peeked: an ASCII
//! letter cannot start a TLS record, so it is plain HTTP, and it gets a plain-text `400` that names
//! the `https://` address. The handshake then runs before `hyper` does, and one that fails writes a
//! line to standard error with the client's address and the cause. [`Throttle`] writes at most one
//! such line a minute, and the next line counts the ones it did not write.
//!
//! **A remote connection is a developer's own `nvs debug`, and its key is its identity**
//! (`rule:testing/a-server-is-reached-by-listed-keys-only`). [`start_remote`] binds
//! `[debug.remote] listen` beside the viewer's listener, with [`super::secure::remote_config`]:
//! TLS 1.3, and a client certificate whose Ed25519 key `[debug.remote] keys` lists. The key is
//! checked inside the handshake, so a client with no listed key ends there and `hyper` never reads
//! a byte from it. A connection that passes writes a `remote` log record with its key's name
//! ([`super::secure::Remote::Connected`]). No `Host`, token or cookie is read on it, an `Origin` is refused
//! because no browser is the client, and only the `GET` and `HEAD` routes under `/api/` answer,
//! the viewer's own settings file left out, with the capture routes of [`super::captures`], which
//! arm under the key's name. Plain HTTP gets no answer, and nothing it is sent names
//! Novis. A thread checks the configuration files every [`crate::reload::CHECK`], and a reload that
//! removes a key ends the connections open with it ([`super::secure::Gate::replace`]).
//!
//! **What it spends:** a thread per open connection, at most [`MAX_CONNECTIONS`], each with its
//! connection's buffers and the stack `std` gives a thread, and while a settings body is read, that
//! body. One [`Watermark`], one [`Api`] and one [`Throttle`], two counters, for the service. The two
//! embedded files are sent from the binary's read-only data. With `[debug.remote]`, the same
//! again for its listener and a second read connection to the index, one entry per open remote
//! connection in its [`super::secure::Gate`], and one thread that takes the configuration files'
//! stamps every two seconds.

use std::convert::Infallible;
use std::io::{self, Read, Write};
use std::net::{IpAddr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::task::{Context, Poll};
use std::time::{Duration, Instant};

use hyper::body::{Bytes, Frame, Incoming, SizeHint};
use hyper::header::{self, HeaderMap, HeaderValue};
use hyper::rt::ReadBufCursor;
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{Method, Request, Response, StatusCode};
use parking_lot::{Condvar, Mutex};

use super::api::Api;
use super::captures::Captures;
use super::remote::{Aim, Answer, Servers};
use super::secure::Remote::{Connected, Refused};
use super::secure::{Entered, Gate, Listed, Secure};
use super::settings::{self, Store};
use super::sign_in::{Codes, Ends};
use super::{Signal, Target};
use super::{
    calls, exceptions, faults, mails, replay, runs, search, snapshots, source, stream, summary,
    to_test,
};
use crate::viewer;

/// The most connections served at once. A browser opens at most six to one address, so this covers
/// several tabs, and a thread each is a bound the service can afford.
pub(crate) const MAX_CONNECTIONS: usize = 64;

/// How long all reads between two writes may take together: the wait for a request on an idle
/// connection, its head and its body. A TLS handshake has as long.
const IDLE: Duration = Duration::from_secs(60);

/// How long a write waits on a browser that does not read.
const STALLED: Duration = Duration::from_secs(30);

/// How often an event stream with nothing new sends a comment, which is how a closed tab is found.
const KEEP_ALIVE: Duration = Duration::from_secs(15);

/// The least time between two failed handshakes written to standard error.
const LOG_EVERY: Duration = Duration::from_secs(60);

/// How long the `400` to plain HTTP on the TLS port waits for the browser to close, so the rest
/// of its request is read and the close does not reset the answer away.
const LINGER: Duration = Duration::from_secs(2);

/// The page, the same for every view path: the app mounts into `#app` and routes on the path.
pub(crate) const PAGE: &str = "<!doctype html>\n<html lang=\"en\">\n<head><meta charset=\"utf-8\">\
<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\"><title>Novis debug</title>\
<link rel=\"stylesheet\" href=\"/viewer.css\"></head>\n<body><div id=\"app\"></div>\
<script type=\"module\" src=\"/viewer.js\"></script></body>\n</html>\n";

/// The policy every response carries: no inline script, no inline style, no `eval` and no other
/// origin.
pub(crate) const CSP: &str = "default-src 'none'; script-src 'self'; style-src 'self'; \
img-src 'self' data:; font-src 'self'; connect-src 'self'; base-uri 'none'; form-action 'none'; \
frame-ancestors 'none'";

/// [`CSP`] for a response under the embed prefix whose token was admitted: the same policy, and
/// only an editor's webview, inside the desktop editor's own window, may frame it.
pub(crate) const CSP_EMBED: &str = "default-src 'none'; script-src 'self'; style-src 'self'; \
img-src 'self' data:; font-src 'self'; connect-src 'self'; base-uri 'none'; form-action 'none'; \
frame-ancestors vscode-webview: vscode-file://vscode-app";

// The start of every path an editor frames: `/embed/<token>/` and then the path the viewer would
// have without it.
use nvs_config::viewer::{EMBED, PublicUrl};

/// [`PAGE`] with `base` in front of the paths of its two files.
fn page(base: &str) -> String {
    PAGE.replace("\"/viewer.", &format!("\"{base}/viewer."))
}

/// The address and files `[debug]` names, with `--listen` already applied.
pub(crate) struct Listen {
    /// `[debug] listen`, as written.
    pub(crate) addr: String,
    /// `[debug] tls_cert_file`.
    pub(crate) cert: Option<std::path::PathBuf>,
    /// `[debug] tls_key_file`.
    pub(crate) key: Option<std::path::PathBuf>,
    /// `[debug] token_file`.
    pub(crate) token: Option<std::path::PathBuf>,
    /// `[debug] url`, the address a browser opens, read.
    pub(crate) url: Option<PublicUrl>,
}

/// Binds `listen`, starts the thread that accepts on it, and answers what it bound. The error is
/// the message to print. `signal` reaches the ingest loop, for `POST /api/index/discard`, and
/// `target` is where `POST /api/replay` sends. `data` and `project` are the canonical data folder
/// and the working directory, which `GET /api/service` answers.
pub(crate) fn start(
    listen: &Listen,
    snapshot: &nvs_config::Snapshot,
    folder: &nvs_config::data::Folder,
    (data, project): (&std::path::Path, &std::path::Path),
    watermark: Arc<Watermark>,
    signal: crossbeam_channel::Sender<Signal>,
    target: Target,
) -> Result<Started, String> {
    let wanted: SocketAddr = listen.addr.parse().map_err(|_| {
        format!(
            "`[debug] listen` is `{}`, and it must be an IP address and a port, \
             such as `127.0.0.1:8137`",
            listen.addr
        )
    })?;
    let socket = TcpListener::bind(wanted).map_err(|err| taken(wanted, &err))?;
    let addr = socket.local_addr().map_err(|err| err.to_string())?;
    let index = folder.debug_index();
    let api = Api::open(&index, signal)
        .map_err(|err| format!("the debug viewer cannot read `{}`: {err}", index.display()))?;
    let secure = Secure::load(listen, folder, addr)?;
    super::secure::open_sign_in_log();
    let origin = listen
        .url
        .as_ref()
        .map_or_else(|| nvs_config::viewer::origin(addr), PublicUrl::origin);
    let (link, _) = nvs_config::viewer::links_at(&origin, secure.token());
    let token_file = secure.token_file().to_path_buf();
    let service = service_body(data, project);
    let embed_page = Bytes::from(page(&format!("{EMBED}{}", secure.token())));
    let site = Arc::new(Site {
        addr,
        access: Access::Viewer(secure),
        embed_page,
        watermark,
        api,
        settings: Store::new(folder.viewer_settings()),
        target,
        handshakes: Throttle::new(Instant::now()),
        refusals: Throttle::new(Instant::now()),
        captures: Captures::new(folder.run()),
        servers: Some(Servers::new(snapshot)),
        service: Some(service),
        codes: Codes::default(),
        public: listen.url.clone(),
    });
    std::thread::Builder::new()
        .name("nvs-debug-accept".to_owned())
        .spawn(move || accept(&socket, &site))
        .map_err(|err| format!("the debug viewer cannot start: {err}"))?;
    Ok(Started {
        addr,
        link,
        token_file,
        url: listen.url.as_ref().map(PublicUrl::origin),
    })
}

/// What [`start`] bound: the address, the link to print, the file the token was read from and
/// `[debug] url`'s origin.
pub(crate) struct Started {
    pub(crate) addr: SocketAddr,
    pub(crate) link: String,
    pub(crate) token_file: std::path::PathBuf,
    pub(crate) url: Option<String>,
}

/// The body of `GET /api/service`: the data folder and the project this service runs for, which
/// `nvs debug list` compares with the entry it checks.
fn service_body(data: &std::path::Path, project: &std::path::Path) -> Bytes {
    let body = serde_json::json!({
        "data": data.to_string_lossy(),
        "project": project.to_string_lossy(),
    });
    Bytes::from(body.to_string())
}

/// Why `wanted` cannot be bound: `err`, and the running service an entry lists at that address,
/// when one does.
fn taken(wanted: SocketAddr, err: &io::Error) -> String {
    let running = nvs_config::viewer::services()
        .map(|dir| nvs_config::viewer::live(&dir))
        .unwrap_or_default()
        .into_iter()
        .find(|entry| same_socket(entry.listen, wanted));
    match running {
        Some(entry) => format!(
            "the debug viewer cannot listen on `{wanted}`: {err}. The `nvs debug` of the project \
             `{}` uses this address, with the data folder `{}`. Stop that `nvs debug`, or set \
             another address with `[debug] listen` or `--listen`.",
            entry.project.display(),
            entry.data.display()
        ),
        None => format!(
            "the debug viewer cannot listen on `{wanted}`: {err}. \
             Set another address with `[debug] listen` or `--listen`."
        ),
    }
}

/// Whether a socket bound to `bound` takes the port `wanted` asks for: the same port, and the same
/// address or an unspecified one on either side.
fn same_socket(bound: SocketAddr, wanted: SocketAddr) -> bool {
    bound.port() == wanted.port()
        && (bound.ip() == wanted.ip()
            || bound.ip().is_unspecified()
            || wanted.ip().is_unspecified())
}

/// `[debug.remote]` as the service reads it, and the files its keys are reloaded from.
pub(crate) struct Remote {
    /// `[debug.remote] listen`, an IP address and a port.
    pub(crate) addr: String,
    /// `[debug.remote] keys`, read.
    pub(crate) keys: Vec<Listed>,
    /// `[debug] tls_cert_file` and `tls_key_file`, which the remote service presents too.
    pub(crate) cert: Option<std::path::PathBuf>,
    pub(crate) key: Option<std::path::PathBuf>,
    /// The `--config` roots the service was given, read again at a reload.
    pub(crate) config: Vec<std::path::PathBuf>,
    /// Every file the configuration was read from or probed, and the roots.
    pub(crate) files: Vec<std::path::PathBuf>,
}

/// `[debug.remote]` of `snapshot`, read with the `--config` roots `config`. `None` where the
/// block is not written.
pub(crate) fn remote(
    snapshot: &nvs_config::Snapshot,
    config: &[std::path::PathBuf],
) -> Option<Remote> {
    let debug = snapshot.config.debug.as_ref()?;
    let block = debug
        .remote
        .as_ref()
        .filter(|block| nvs_config::debug_remote::written(block))?;
    let addr = block.listen.clone()?;
    Some(Remote {
        addr,
        keys: super::secure::listed(block),
        cert: debug.tls_cert_file.as_ref().map(std::path::PathBuf::from),
        key: debug.tls_key_file.as_ref().map(std::path::PathBuf::from),
        config: config.to_vec(),
        files: watched(config, snapshot),
    })
}

/// The roots `config`, and every file `snapshot` was read from or probed.
fn watched(
    config: &[std::path::PathBuf],
    snapshot: &nvs_config::Snapshot,
) -> Vec<std::path::PathBuf> {
    config
        .iter()
        .chain(&snapshot.files)
        .chain(&snapshot.probed)
        .cloned()
        .collect()
}

/// Binds `[debug.remote] listen`, starts the thread that accepts on it and the one that reloads
/// its keys, and answers the bound address and the certificate's `fingerprint = "..."` line. The
/// error is the message to print. `watermark`, `signal` and `target` are the viewer's.
pub(crate) fn start_remote(
    remote: Remote,
    folder: &nvs_config::data::Folder,
    watermark: Arc<Watermark>,
    signal: crossbeam_channel::Sender<Signal>,
    target: Target,
) -> Result<(SocketAddr, String), String> {
    let wanted: SocketAddr = remote.addr.parse().map_err(|_| {
        format!(
            "`[debug.remote] listen` is `{}`, and it must be an IP address and a port, such as \
             `0.0.0.0:9443`",
            remote.addr
        )
    })?;
    let (cert, key) =
        super::secure::remote_files(remote.cert.as_deref(), remote.key.as_deref(), folder)?;
    let gate = Arc::new(Gate::new(remote.keys));
    let tls = super::secure::remote_config(&cert, &key, Arc::clone(&gate))?;
    let fingerprint = super::secure::fingerprint_line(&cert)?;
    let socket = TcpListener::bind(wanted).map_err(|err| {
        format!(
            "the remote debug service cannot listen on `{wanted}`: {err}. \
             Set another address with `[debug.remote] listen`."
        )
    })?;
    let addr = socket.local_addr().map_err(|err| err.to_string())?;
    let index = folder.debug_index();
    let api = Api::open(&index, signal).map_err(|err| {
        format!(
            "the remote debug service cannot read `{}`: {err}",
            index.display()
        )
    })?;
    super::secure::open_sign_in_log();
    let site = Arc::new(Site {
        addr,
        access: Access::Remote {
            tls,
            gate: Arc::clone(&gate),
        },
        embed_page: Bytes::new(),
        watermark,
        api,
        settings: Store::new(folder.viewer_settings()),
        target,
        handshakes: Throttle::new(Instant::now()),
        refusals: Throttle::new(Instant::now()),
        captures: Captures::new(folder.run()),
        servers: None,
        service: None,
        codes: Codes::default(),
        public: None,
    });
    std::thread::Builder::new()
        .name("nvs-debug-remote".to_owned())
        .spawn(move || accept(&socket, &site))
        .map_err(|err| format!("the remote debug service cannot start: {err}"))?;
    reload_keys(gate, remote.config, remote.files);
    Ok((addr, fingerprint))
}

/// Starts the thread that takes the stamp of every file in `files` each
/// [`crate::reload::CHECK`]. A stamp that moved and then held for one more check reads the
/// configuration with the roots `config` again, and its keys replace `gate`'s. A configuration
/// that does not read prints its diagnostic and keeps the keys in force. A block that is gone
/// lists no key, so every connection ends.
fn reload_keys(gate: Arc<Gate>, config: Vec<std::path::PathBuf>, files: Vec<std::path::PathBuf>) {
    let stamps = |files: &[std::path::PathBuf]| {
        files
            .iter()
            .map(|path| crate::reload::stamp(path))
            .collect::<Vec<_>>()
    };
    let mut files = files;
    let mut seen = stamps(&files);
    let _ = std::thread::Builder::new()
        .name("nvs-debug-keys".to_owned())
        .spawn(move || {
            let mut moved = None;
            loop {
                std::thread::sleep(crate::reload::CHECK);
                let now = stamps(&files);
                if now == seen {
                    moved = None;
                    continue;
                }
                if moved.as_ref() != Some(&now) {
                    moved = Some(now);
                    continue;
                }
                moved = None;
                seen = now;
                let Ok(snapshot) = super::snapshot(&config) else {
                    continue;
                };
                let keys = snapshot
                    .config
                    .debug
                    .as_ref()
                    .and_then(|debug| debug.remote.as_ref())
                    .map(super::secure::listed)
                    .unwrap_or_default();
                files = watched(&config, &snapshot);
                seen = stamps(&files);
                gate.replace(keys);
            }
        });
}

/// Accepts until the process ends, a thread per connection.
fn accept(socket: &TcpListener, site: &Arc<Site>) {
    let open = Arc::new(AtomicUsize::new(0));
    for stream in socket.incoming() {
        let stream = match stream {
            Ok(stream) => stream,
            Err(err) => {
                // A reset before the accept is the peer's. Running out of descriptors is the
                // process's, and the pause keeps this loop from spinning until some are free.
                if err.kind() != io::ErrorKind::ConnectionAborted {
                    std::thread::sleep(Duration::from_millis(100));
                }
                continue;
            }
        };
        if open.fetch_add(1, Ordering::SeqCst) >= MAX_CONNECTIONS {
            open.fetch_sub(1, Ordering::SeqCst);
            continue;
        }
        let slot = Slot(Arc::clone(&open));
        let site = Arc::clone(site);
        // A thread that cannot start drops the closure, and with it the slot.
        let _ = std::thread::Builder::new()
            .name("nvs-debug-viewer".to_owned())
            .spawn(move || {
                let _slot = slot;
                connection(stream, &site);
            });
    }
}

/// One of [`MAX_CONNECTIONS`], given back when the connection's thread ends.
struct Slot(Arc<AtomicUsize>);

impl Drop for Slot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Serves the one request of a connection, until its response ends or a wait runs out.
fn connection(stream: TcpStream, site: &Site) {
    if stream.set_read_timeout(Some(IDLE)).is_err()
        || stream.set_write_timeout(Some(STALLED)).is_err()
    {
        return;
    }
    let _ = stream.set_nodelay(true);
    let peer = stream.peer_addr().ok();
    let ends = Ends {
        peer,
        here: stream.local_addr().ok(),
    };
    let stream = Timed {
        stream,
        until: Some(Instant::now() + IDLE),
    };
    let (transport, entered) = match &site.access {
        Access::Viewer(secure) => match secure.tls() {
            None => (Transport::Plain(stream), None),
            Some(tls) => match handshake(stream, tls, site) {
                Some(transport) => (transport, None),
                None => return,
            },
        },
        Access::Remote { tls, gate } => match remote_handshake(stream, tls, gate, site, peer) {
            Some((transport, entered)) => (transport, Some(entered)),
            None => return,
        },
    };
    let key = entered
        .as_ref()
        .map_or(super::captures::LOCAL, |entered| entered.name.as_str());
    let service = service_fn(|request: Request<Incoming>| async move {
        Ok::<_, Infallible>(site.answer(request, ends, key).await)
    });
    let _ = nvs_host::block_on(
        http1::Builder::new()
            .half_close(true)
            .keep_alive(false)
            .serve_connection(Blocking(transport), service),
    );
}

/// The TLS transport over `stream` once its handshake has finished, or `None` when the
/// connection ends here.
///
/// A first byte that is an ASCII letter cannot start a TLS record (`0x16`), so it is plain HTTP
/// on the TLS port: it gets [`wrong_port`]'s `400`, and the connection closes. A handshake that
/// fails writes one line to standard error, at most one each [`LOG_EVERY`] ([`Throttle`]).
fn handshake(mut stream: Timed, tls: Arc<rustls::ServerConfig>, site: &Site) -> Option<Transport> {
    let mut first = [0u8; 1];
    if stream.stream.peek(&mut first).ok()? == 0 {
        return None;
    }
    if first[0] != 0x16 && first[0].is_ascii_alphabetic() {
        let origin = nvs_config::viewer::origin(site.addr);
        // The head that already arrived is read before the answer, and the rest after it, so
        // the close is not a reset that loses the answer.
        let mut scratch = [0u8; 8 * 1024];
        let _ = stream.read(&mut scratch);
        let _ = stream.write_all(wrong_port(&origin).as_bytes());
        let _ = stream.stream.shutdown(Shutdown::Write);
        stream.until = Some(Instant::now() + LINGER);
        let mut drained = 0;
        while drained < 64 * 1024 {
            match stream.read(&mut scratch) {
                Ok(0) | Err(_) => break,
                Ok(read) => drained += read,
            }
        }
        return None;
    }
    let mut conn = rustls::ServerConnection::new(tls).ok()?;
    while conn.is_handshaking() {
        if let Err(err) = conn.complete_io(&mut stream) {
            if let Some(skipped) = site.handshakes.admit(Instant::now()) {
                let origin = nvs_config::viewer::origin(site.addr);
                eprintln!(
                    "{}",
                    failed_handshake(stream.stream.peer_addr().ok(), &err, &origin, skipped)
                );
            }
            return None;
        }
    }
    Some(Transport::Tls(Box::new(rustls::StreamOwned::new(
        conn, stream,
    ))))
}

/// The TLS transport of a remote connection once its handshake has passed its key, and its entry
/// in `gate`, or `None` when the connection ends here. Nothing is answered to plain HTTP, and a
/// failed handshake writes one line to standard error, at most one each [`LOG_EVERY`]. The key is
/// read again from the certificate the verifier passed, and a key removed since is not entered.
fn remote_handshake(
    mut stream: Timed,
    tls: &Arc<rustls::ServerConfig>,
    gate: &Arc<Gate>,
    site: &Site,
    peer: Option<SocketAddr>,
) -> Option<(Transport, Ended)> {
    let sweep = stream.stream.try_clone().ok()?;
    let mut conn = rustls::ServerConnection::new(Arc::clone(tls)).ok()?;
    while conn.is_handshaking() {
        if let Err(err) = conn.complete_io(&mut stream) {
            let presented = super::secure::presented();
            if let Some(skipped) = site.handshakes.admit(Instant::now()) {
                eprintln!("{}", failed_remote(peer, &err, skipped));
            }
            if let Some(key) = presented
                && let Some(skipped) = site.refusals.admit(Instant::now())
            {
                super::secure::remote_log(&Refused(&key, skipped), peer);
            }
            return None;
        }
    }
    let key = conn
        .peer_certificates()
        .and_then(|chain| chain.first())
        .and_then(super::secure::client_key)?;
    let (entered, name) = gate.enter(key, sweep)?;
    super::secure::remote_log(&Connected(&name), peer);
    Some((
        Transport::Tls(Box::new(rustls::StreamOwned::new(conn, stream))),
        Ended {
            _entered: entered,
            name,
            peer,
        },
    ))
}

/// An open remote connection: its entry in the [`Gate`], and the name its end is logged with.
struct Ended {
    _entered: Entered,
    name: String,
    peer: Option<SocketAddr>,
}

impl Drop for Ended {
    fn drop(&mut self) {
        super::secure::remote_log(&super::secure::Remote::Ended(&self.name), self.peer);
    }
}

/// The line standard error gets for a remote handshake from `peer` that ended with `err`.
/// `skipped` counts the failed handshakes [`Throttle`] did not write.
fn failed_remote(peer: Option<SocketAddr>, err: &io::Error, skipped: u64) -> String {
    let from = peer.map_or_else(|| "a client".to_owned(), |peer| peer.to_string());
    let refused = err
        .get_ref()
        .and_then(|inner| inner.downcast_ref::<rustls::Error>())
        .is_some_and(|error| {
            matches!(
                error,
                rustls::Error::General(_) | rustls::Error::NoCertificatesPresented
            )
        });
    let cause = if refused {
        "The client did not present a key that `[debug.remote] keys` lists.".to_owned()
    } else {
        format!("The error is: {err}.")
    };
    format!(
        "warning: a TLS connection from {from} to the remote debug service failed. \
         {cause}{}",
        not_written(skipped)
    )
}

/// The note on a failed handshake's line that counts the `skipped` lines before it.
fn not_written(skipped: u64) -> String {
    match skipped {
        0 => String::new(),
        1 => " 1 earlier failed connection was not written here. \
               This message appears at most once a minute."
            .to_owned(),
        n => format!(
            " {n} earlier failed connections were not written here. \
             This message appears at most once a minute."
        ),
    }
}

/// The plain-text `400` that plain HTTP on the TLS port gets: the viewer's `https://` address.
fn wrong_port(origin: &str) -> String {
    let body = format!(
        "This port serves the Novis debug viewer over HTTPS, and this request used plain HTTP.\n\
         Open this address in your browser: {origin}/\n"
    );
    format!(
        "HTTP/1.1 400 Bad Request\r\nContent-Type: text/plain; charset=utf-8\r\n\
         Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

/// The line standard error gets for a handshake from `peer` that ended with `err`. `origin` is
/// the viewer's address, and `skipped` the failed handshakes [`Throttle`] did not write.
fn failed_handshake(
    peer: Option<SocketAddr>,
    err: &io::Error,
    origin: &str,
    skipped: u64,
) -> String {
    let from = peer.map_or_else(|| "a client".to_owned(), |peer| peer.to_string());
    let fix = "To fix it, set `[debug] tls_cert_file` and `tls_key_file` to a certificate \
               the browser trusts.";
    let alert = err
        .get_ref()
        .and_then(|inner| inner.downcast_ref::<rustls::Error>())
        .and_then(|error| match error {
            rustls::Error::AlertReceived(alert) => Some(*alert),
            _ => None,
        });
    let cause = match alert {
        Some(
            rustls::AlertDescription::BadCertificate
            | rustls::AlertDescription::UnknownCA
            | rustls::AlertDescription::CertificateUnknown,
        ) => format!("The browser does not trust the viewer's certificate. {fix}"),
        _ if matches!(
            err.kind(),
            io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
        ) =>
        {
            format!(
                "The client sent nothing more for {} seconds, so the viewer closed the connection.",
                IDLE.as_secs()
            )
        }
        // A socket closed under the handshake is a plain `io` error and carries no rustls error,
        // so `diagnosis()` does not read it.
        _ => match nvs_host::tls::diagnosis(err).or_else(|| {
            matches!(
                err.kind(),
                io::ErrorKind::UnexpectedEof
                    | io::ErrorKind::ConnectionReset
                    | io::ErrorKind::ConnectionAborted
            )
            .then_some(nvs_host::tls::Diagnosis::ClosedDuringHandshake)
        }) {
            Some(nvs_host::tls::Diagnosis::ClosedDuringHandshake) => format!(
                "The client closed the connection during the handshake. A browser does this \
                 when it does not trust the viewer's certificate. {fix}"
            ),
            Some(nvs_host::tls::Diagnosis::NotTls) => {
                format!("The client sent data that is not TLS. The viewer is at {origin}/.")
            }
            Some(nvs_host::tls::Diagnosis::VersionNotAccepted { .. }) => {
                "The client supports no TLS version the viewer accepts. The viewer accepts \
                 TLS 1.2 and TLS 1.3, so update the client."
                    .to_owned()
            }
            Some(nvs_host::tls::Diagnosis::NoCommonCipher) => {
                "The client and the viewer have no cipher in common. Update the client.".to_owned()
            }
            _ => format!("The error is: {err}."),
        },
    };
    format!(
        "warning: a TLS connection from {from} to the debug viewer failed. {cause}{}",
        not_written(skipped)
    )
}

/// At most one line each [`LOG_EVERY`], and the count of the lines not written since the last
/// one. Two numbers for a listener's life, whatever the traffic.
struct Throttle {
    /// The time the seconds below count from.
    start: Instant,
    /// One more than the second since `start` of the last line written, and `0` before the first.
    last: AtomicU64,
    /// The lines not written since the last one.
    skipped: AtomicU64,
}

impl Throttle {
    fn new(start: Instant) -> Self {
        Self {
            start,
            last: AtomicU64::new(0),
            skipped: AtomicU64::new(0),
        }
    }

    /// The count of lines not written since the last one when a line may be written at `now`,
    /// and `None` when it may not, which counts it.
    fn admit(&self, now: Instant) -> Option<u64> {
        let at = now.saturating_duration_since(self.start).as_secs() + 1;
        let last = self.last.load(Ordering::Acquire);
        let due = last == 0 || at >= last + LOG_EVERY.as_secs();
        if !due
            || self
                .last
                .compare_exchange(last, at, Ordering::AcqRel, Ordering::Acquire)
                .is_err()
        {
            self.skipped.fetch_add(1, Ordering::AcqRel);
            return None;
        }
        Some(self.skipped.swap(0, Ordering::AcqRel))
    }
}

/// Who a listener admits: a browser with the token, or a developer's `nvs debug` whose key `gate`
/// lists.
enum Access {
    Viewer(Secure),
    Remote {
        tls: Arc<rustls::ServerConfig>,
        gate: Arc<Gate>,
    },
}

impl Access {
    /// The TLS configuration, which the viewer has off loopback and a remote listener always.
    fn tls(&self) -> Option<Arc<rustls::ServerConfig>> {
        match self {
            Self::Viewer(secure) => secure.tls(),
            Self::Remote { tls, .. } => Some(Arc::clone(tls)),
        }
    }
}

/// What every connection shares: the bound address, who is admitted, the watermark, the
/// index's read connection, the settings file, the replay target and the failed-handshake
/// [`Throttle`].
struct Site {
    addr: SocketAddr,
    access: Access,
    /// The page served under the embed prefix, its two files under the prefix too.
    embed_page: Bytes,
    watermark: Arc<Watermark>,
    api: Api,
    settings: Store,
    target: Target,
    handshakes: Throttle,
    /// How often a handshake that presented an unlisted key is logged, which a remote
    /// listener alone counts.
    refusals: Throttle,
    /// The capture routes, over the data folder's `run/`.
    captures: Captures,
    /// The servers the viewer's listener sends a request to. `None` on a remote listener, which
    /// never sends one on.
    servers: Option<Servers>,
    /// The body of `GET /api/service`. `None` on a remote listener, which does not answer it.
    service: Option<Bytes>,
    /// The codes that sign a browser in once. A remote listener makes and takes none.
    codes: Codes,
    /// `[debug] url`, whose host and origin are admitted beside the bound address's. `None` on a
    /// remote listener and where the key is unset.
    public: Option<PublicUrl>,
}

impl Site {
    /// The response to `request` on the connection `ends`, with the headers every response
    /// carries. `key` is the name of a remote connection's key, or [`super::captures::LOCAL`] on
    /// the viewer's listener, and a capture is armed under it.
    async fn answer(&self, request: Request<Incoming>, ends: Ends, key: &str) -> Response<Body> {
        let (parts, incoming) = request.into_parts();
        let request = Request::from_parts(parts, ());
        let mut embedded = false;
        let mut renew = false;
        let mut response = match self.admit(&request, ends) {
            Admission::Refused(refused) => refused,
            Admission::Route(admitted) => {
                embedded = admitted.embedded;
                renew = admitted.renew;
                if matches!(*request.method(), Method::PUT | Method::POST) {
                    match read_body(incoming, settings::BODY_MAX).await {
                        Some(body) => self.route(&request, admitted, &body, ends, key),
                        None => text(
                            StatusCode::PAYLOAD_TOO_LARGE,
                            "The body is too large, or it ended early.",
                        ),
                    }
                } else {
                    self.route(&request, admitted, &[], ends, key)
                }
            }
        };
        if renew {
            self.renew(&mut response);
        }
        let headers = response.headers_mut();
        let csp = if embedded { CSP_EMBED } else { CSP };
        for (name, value) in [
            (header::CONTENT_SECURITY_POLICY, csp),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (header::REFERRER_POLICY, "no-referrer"),
            (header::CACHE_CONTROL, "no-store"),
            (
                header::HeaderName::from_static("cross-origin-resource-policy"),
                "same-origin",
            ),
        ] {
            headers.insert(name, HeaderValue::from_static(value));
        }
        response
    }

    /// Sets the loopback cookie again on a page `response`, so it lasts another 400 days from the
    /// last page the browser opened. A script, a style or an error answer renews nothing.
    fn renew(&self, response: &mut Response<Body>) {
        let Access::Viewer(secure) = &self.access else {
            return;
        };
        let page = response.status() == StatusCode::OK
            && response
                .headers()
                .get(header::CONTENT_TYPE)
                .and_then(|value| value.to_str().ok())
                .is_some_and(|value| value.starts_with("text/html"));
        if let (true, Ok(cookie)) = (
            page,
            HeaderValue::from_str(&secure.set_cookie(secure.token())),
        ) {
            response.headers_mut().insert(header::SET_COOKIE, cookie);
        }
    }

    /// The checks in the module doc's order: the path to route `request` on, or the response that
    /// turns it away. Under the embed prefix the token is the path's segment after it, and no
    /// cookie is read or set, because a framed page is cross-site and its browser sends none.
    /// A token or a code that sets the cookie is a sign-in, and the browser's address is logged with
    /// it ([`super::secure::signed_in`]).
    fn admit<'r>(&self, request: &'r Request<()>, ends: Ends) -> Admission<'r> {
        let secure = match &self.access {
            Access::Viewer(secure) => secure,
            Access::Remote { .. } => return remote_admit(request),
        };
        let headers = request.headers();
        let Some(host) = single(headers, &header::HOST) else {
            return Admission::Refused(text(
                StatusCode::BAD_REQUEST,
                "The request needs one `Host` header.",
            ));
        };
        if !self.admits_host(host) {
            return Admission::Refused(text(
                StatusCode::MISDIRECTED_REQUEST,
                "This host name is not allowed. Open the address that `nvs debug` printed.",
            ));
        }
        let changing = !matches!(*request.method(), Method::GET | Method::HEAD);
        match single(headers, &header::ORIGIN) {
            Some(origin) if !self.is_own_origin(origin, host) => {
                return Admission::Refused(text(
                    StatusCode::FORBIDDEN,
                    "This origin is not allowed.",
                ));
            }
            None if changing || headers.contains_key(header::ORIGIN) => {
                return Admission::Refused(text(
                    StatusCode::FORBIDDEN,
                    "A request that changes something needs one `Origin` header.",
                ));
            }
            _ => {}
        }
        if changing && !is_json(headers) {
            return Admission::Refused(text(
                StatusCode::UNSUPPORTED_MEDIA_TYPE,
                "A request that changes something needs a JSON body.",
            ));
        }
        let path = request.uri().path();
        if let Some((token, rest)) = embedded(path) {
            return if secure.admits(token) {
                Admission::Route(Admitted {
                    path: rest,
                    embedded: true,
                    renew: false,
                })
            } else {
                Admission::Refused(text(StatusCode::UNAUTHORIZED, "This token is not valid."))
            };
        }
        if let Some(code) = parameter(request.uri().query(), "once=") {
            return Admission::Refused(if self.codes.take(code, ends.account(), Instant::now()) {
                super::secure::signed_in(ends.peer, single(headers, &header::USER_AGENT));
                admitted(path, &secure.set_cookie(secure.token()))
            } else {
                text(
                    StatusCode::UNAUTHORIZED,
                    "This link does not work here. It works once, within one minute, for the \
                         user account that ran `nvs debug open`. Run `nvs debug open` again. If \
                         that does not help, open the link that `nvs debug link` prints.",
                )
            });
        }
        if let Some(token) = parameter(request.uri().query(), "token=") {
            return Admission::Refused(if secure.admits(token) {
                super::secure::signed_in(ends.peer, single(headers, &header::USER_AGENT));
                admitted(path, &secure.set_cookie(token))
            } else {
                text(StatusCode::UNAUTHORIZED, "This token is not valid.")
            });
        }
        if !cookie_token(headers, secure.cookie()).is_some_and(|token| secure.admits(token)) {
            return Admission::Refused(text(
                StatusCode::UNAUTHORIZED,
                "Run `nvs debug open` to open the viewer and sign in.",
            ));
        }
        Admission::Route(Admitted {
            path,
            embedded: false,
            renew: secure.renews()
                && *request.method() == Method::GET
                && !path.starts_with("/api/"),
        })
    }

    /// The route of an admitted `request`, with its `body`, from the connection `ends` of `key`.
    fn route(
        &self,
        request: &Request<()>,
        admitted: Admitted<'_>,
        body: &[u8],
        ends: Ends,
        key: &str,
    ) -> Response<Body> {
        let path = admitted.path;
        let query = request.uri().query();
        let reads = matches!(*request.method(), Method::GET | Method::HEAD);
        let method = request.method();
        if let Some(servers) = &self.servers
            && path.starts_with("/api/")
        {
            if path == "/api/servers" && reads {
                return api(servers.list(&self.settings));
            }
            if path == "/api/sign-in-code" && *method == Method::POST {
                let code = ends
                    .account()
                    .map(|account| self.codes.make(account, Instant::now()));
                let body = serde_json::json!({ "code": code }).to_string();
                return api((StatusCode::OK, body.into_bytes()));
            }
            if path == "/api/service"
                && reads
                && let Some(body) = &self.service
            {
                return with(
                    StatusCode::OK,
                    "application/json",
                    Body::Bytes(Some(body.clone())),
                );
            }
            match Aim::of(query) {
                Ok(Aim::Local) => {}
                Ok(aim) => {
                    return forwarded(servers.send(
                        &self.settings,
                        &aim,
                        method,
                        path,
                        query,
                        body,
                    ));
                }
                Err(message) => return api(super::api::error(StatusCode::BAD_REQUEST, &message)),
            }
        }
        match path {
            "/viewer.js" if reads => file(viewer::JS, "text/javascript; charset=utf-8"),
            "/viewer.css" if reads => file(viewer::CSS, "text/css; charset=utf-8"),
            "/api/events" if *method == Method::GET => events(Arc::clone(&self.watermark)),
            "/api/requests" if reads => api(self.api.requests(query)),
            "/api/request" if reads => api(self.api.request(query)),
            "/api/runs" if reads => api(runs::runs(&self.api, query)),
            "/api/run" if reads => api(runs::run(&self.api, query)),
            "/api/schedule" if reads => api(snapshots::schedule(&self.api, query)),
            "/api/queues" if reads => api(snapshots::queues(&self.api, query)),
            "/api/mails" if reads => api(mails::mails(&self.api, query)),
            "/api/mail" if reads => api(mails::mail(&self.api, query)),
            "/api/profile" if reads => match self.api.profile(query) {
                Ok((name, bytes)) => attachment(&name, bytes),
                Err(failed) => api(failed),
            },
            "/api/coverage" if reads => api(source::coverage(&self.api, query)),
            "/api/coverage/summary" if reads => api(summary::coverage(&self.api, query)),
            "/api/source" if reads => api(source::source(&self.api, query)),
            "/api/stream" if reads => api(stream::stream(&self.api, query)),
            "/api/quarantine" if reads => api(stream::quarantine(&self.api)),
            "/api/search" if reads => api(search::search(&self.api, query)),
            "/api/exceptions" if reads => api(exceptions::exceptions(&self.api, query)),
            "/api/faults" if reads => api(faults::faults(&self.api, query)),
            "/api/debug" if reads => api(calls::records(&self.api, query)),
            "/api/debug/sites" if reads => api(calls::sites(&self.api, query)),
            "/api/debug/count" if reads => api(calls::count(&self.api, query)),
            "/api/summary" if reads => api(summary::summary(&self.api, query)),
            "/api/routes" if reads => api(summary::routes(&self.api, query)),
            "/api/statements" if reads => api(summary::statements(&self.api, query)),
            "/api/outbound" if reads => api(summary::outbound(&self.api, query)),
            "/api/copies" if reads => api(summary::copies(&self.api, query)),
            "/api/health" if reads => api(summary::health(
                &self.api,
                query,
                self.target.get().is_some(),
            )),
            "/api/settings" if reads => api(self.settings.get()),
            "/api/sign-ins" if reads => api(super::secure::sign_ins(&self.api, query)),
            "/api/settings" if *method == Method::PUT => api(self.settings.put(body)),
            "/api/index/discard" if *method == Method::POST => api(self.api.discard()),
            "/api/replay" if reads => api(replay::target(self.target.get().copied())),
            "/api/to-test" if reads => api(to_test::api(&self.api, query)),
            "/api/replay" if *method == Method::POST => {
                api(replay::replay(&self.api, self.target.get().copied(), body))
            }
            "/api/captures" if reads => api(self.captures.list()),
            "/api/captures" if *method == Method::POST => api(self.captures.arm(key, body)),
            _ if *method == Method::DELETE && path.starts_with(CAPTURE_PREFIX) => {
                api(self.captures.disarm(&path[CAPTURE_PREFIX.len()..]))
            }
            _ if path.starts_with("/api/") => json(
                StatusCode::NOT_FOUND,
                "{\"error\":\"There is no such API path.\"}",
            ),
            _ if reads && admitted.embedded => with(
                StatusCode::OK,
                "text/html; charset=utf-8",
                Body::Bytes(Some(self.embed_page.clone())),
            ),
            _ if reads => file(PAGE.as_bytes(), "text/html; charset=utf-8"),
            _ => {
                let mut response = text(
                    StatusCode::METHOD_NOT_ALLOWED,
                    "This path takes `GET` and `HEAD`.",
                );
                response
                    .headers_mut()
                    .insert(header::ALLOW, HeaderValue::from_static("GET, HEAD"));
                response
            }
        }
    }

    /// Whether `host` may name this listener: anything well formed off loopback, where the token
    /// decides, and on loopback a loopback name with the bound port or `[debug] url`'s host and
    /// port.
    fn admits_host(&self, host: &str) -> bool {
        let Some((name, port)) = split_host(host) else {
            return false;
        };
        if self.access.tls().is_some() {
            return true;
        }
        if self
            .public
            .as_ref()
            .is_some_and(|url| url.names(name, port))
        {
            return true;
        }
        let port = port.unwrap_or(80);
        port == self.addr.port()
            && (name.eq_ignore_ascii_case("localhost")
                || name.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback()))
    }

    /// Whether `origin` is the page's own: this listener's scheme and the `Host` already admitted,
    /// or `[debug] url`'s origin, which a proxy that rewrites `Host` leaves the browser sending.
    fn is_own_origin(&self, origin: &str, host: &str) -> bool {
        if self
            .public
            .as_ref()
            .is_some_and(|url| origin.eq_ignore_ascii_case(&url.origin()))
        {
            return true;
        }
        let scheme = if self.access.tls().is_some() {
            "https://"
        } else {
            "http://"
        };
        origin
            .strip_prefix(scheme)
            .is_some_and(|rest| rest.eq_ignore_ascii_case(host))
    }
}

/// The paths a remote connection does not reach under `/api/`: the viewer's own settings file.
const LOCAL_ONLY: [&str; 1] = ["/api/settings"];

/// The path under which `DELETE` names one capture.
const CAPTURE_PREFIX: &str = "/api/captures/";

/// [`Site::admit`] for a remote connection, whose key the handshake already checked: a `GET` or
/// `HEAD` under `/api/` with no `Origin`, a `POST` of a JSON body to `/api/captures` and a
/// `DELETE` under it, and no other request.
fn remote_admit(request: &Request<()>) -> Admission<'_> {
    if request.headers().contains_key(header::ORIGIN) {
        return Admission::Refused(text(StatusCode::FORBIDDEN, "This origin is not allowed."));
    }
    let path = request.uri().path();
    let method = request.method();
    if *method == Method::POST && path == "/api/captures" && !is_json(request.headers()) {
        return Admission::Refused(text(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "A request that changes something needs a JSON body.",
        ));
    }
    let reads = matches!(*method, Method::GET | Method::HEAD);
    let captures = (*method == Method::POST && path == "/api/captures")
        || (*method == Method::DELETE && path.starts_with(CAPTURE_PREFIX));
    if !(reads || captures) || !path.starts_with("/api/") || LOCAL_ONLY.contains(&path) {
        return Admission::Refused(json(
            StatusCode::NOT_FOUND,
            "{\"error\":\"There is no such API path.\"}",
        ));
    }
    Admission::Route(Admitted {
        path,
        embedded: false,
        renew: false,
    })
}

/// What [`Site::admit`] decides: the route, or the response that turns the request away.
enum Admission<'r> {
    Route(Admitted<'r>),
    Refused(Response<Body>),
}

/// What an admitted request is routed on: its path, without the embed prefix when it had one.
#[derive(Clone, Copy)]
struct Admitted<'r> {
    path: &'r str,
    embedded: bool,
    /// Admitted by a loopback cookie on a `GET` that is not an API call: an HTML answer renews it.
    renew: bool,
}

/// The response that passes `answer` on, with its type and its attachment name where it has them.
fn forwarded(answer: Answer) -> Response<Body> {
    let mut response = Response::new(Body::Bytes(Some(Bytes::from(answer.body))));
    *response.status_mut() = answer.status;
    let headers = response.headers_mut();
    if let Some(content_type) = answer.content_type {
        headers.insert(header::CONTENT_TYPE, content_type);
    }
    if let Some(disposition) = answer.disposition {
        headers.insert(header::CONTENT_DISPOSITION, disposition);
    }
    response
}

/// The token segment of a path under [`EMBED`] and the path after it, which is `/` when nothing
/// follows the token. `None` for a path outside the prefix.
fn embedded(path: &str) -> Option<(&str, &str)> {
    let after = path.strip_prefix(EMBED)?;
    Some(match after.find('/') {
        Some(end) => (&after[..end], &after[end..]),
        None => (after, "/"),
    })
}

/// The one value of `name` as text, or `None` when it is absent, repeated or not text.
fn single<'a>(headers: &'a HeaderMap, name: &header::HeaderName) -> Option<&'a str> {
    let mut values = headers.get_all(name).iter();
    let value = values.next()?;
    if values.next().is_some() {
        return None;
    }
    value.to_str().ok()
}

/// A `Host` value's name and port. The name of an IPv6 address keeps no brackets.
fn split_host(host: &str) -> Option<(&str, Option<u16>)> {
    let (name, port) = if let Some(rest) = host.strip_prefix('[') {
        let (name, after) = rest.split_once(']')?;
        match after {
            "" => (name, None),
            _ => (name, Some(after.strip_prefix(':')?)),
        }
    } else {
        match host.split_once(':') {
            Some((name, port)) => (name, Some(port)),
            None => (host, None),
        }
    };
    if name.is_empty()
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b':'))
    {
        return None;
    }
    let port = match port {
        Some(port) => Some(port.parse::<u16>().ok()?),
        None => None,
    };
    Some((name, port))
}

/// Whether the body is declared JSON.
fn is_json(headers: &HeaderMap) -> bool {
    single(headers, &header::CONTENT_TYPE).is_some_and(|value| {
        value
            .split(';')
            .next()
            .is_some_and(|media| media.trim().eq_ignore_ascii_case("application/json"))
    })
}

/// The value of a query's parameter, whose name and `=` are `name`.
fn parameter<'q>(query: Option<&'q str>, name: &str) -> Option<&'q str> {
    query?.split('&').find_map(|pair| pair.strip_prefix(name))
}

/// The token the cookie named `name` carries.
fn cookie_token<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(';'))
        .find_map(|pair| pair.trim().strip_prefix(name)?.strip_prefix('='))
}

/// The link's token accepted: `cookie` set, and the browser sent to the same path without it.
fn admitted(path: &str, cookie: &str) -> Response<Body> {
    let mut response = text(StatusCode::SEE_OTHER, "The token is accepted.");
    let headers = response.headers_mut();
    if let (Ok(location), Ok(cookie)) = (HeaderValue::from_str(path), HeaderValue::from_str(cookie))
    {
        headers.insert(header::LOCATION, location);
        headers.insert(header::SET_COOKIE, cookie);
    }
    response
}

/// An API answer as a JSON response.
fn api((status, body): (StatusCode, Vec<u8>)) -> Response<Body> {
    with(
        status,
        "application/json",
        Body::Bytes(Some(Bytes::from(body))),
    )
}

/// A file the browser saves as `name`, with every byte of the name outside `[A-Za-z0-9._-]`
/// replaced by `_`, so the header needs no quoting.
fn attachment(name: &str, bytes: Vec<u8>) -> Response<Body> {
    let name: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let mut response = with(
        StatusCode::OK,
        "application/json",
        Body::Bytes(Some(Bytes::from(bytes))),
    );
    if let Ok(value) = HeaderValue::from_str(&format!("attachment; filename=\"{name}\"")) {
        response
            .headers_mut()
            .insert(header::CONTENT_DISPOSITION, value);
    }
    response
}

/// The body of a request, or `None` when it is longer than `max` bytes or fails partway.
async fn read_body(mut incoming: Incoming, max: usize) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    while let Some(frame) =
        std::future::poll_fn(|cx| hyper::body::Body::poll_frame(Pin::new(&mut incoming), cx)).await
    {
        if let Ok(data) = frame.ok()?.into_data() {
            if bytes.len() + data.len() > max {
                return None;
            }
            bytes.extend_from_slice(&data);
        }
    }
    Some(bytes)
}

fn file(bytes: &'static [u8], content_type: &'static str) -> Response<Body> {
    with(
        StatusCode::OK,
        content_type,
        Body::Bytes(Some(Bytes::from_static(bytes))),
    )
}

fn text(status: StatusCode, message: &'static str) -> Response<Body> {
    with(
        status,
        "text/plain; charset=utf-8",
        Body::Bytes(Some(Bytes::from_static(message.as_bytes()))),
    )
}

fn json(status: StatusCode, body: &'static str) -> Response<Body> {
    with(
        status,
        "application/json",
        Body::Bytes(Some(Bytes::from_static(body.as_bytes()))),
    )
}

/// The event stream of the watermark.
fn events(watermark: Arc<Watermark>) -> Response<Body> {
    with(
        StatusCode::OK,
        "text/event-stream",
        Body::Events(Events {
            watermark,
            seen: None,
            sent: false,
        }),
    )
}

fn with(status: StatusCode, content_type: &'static str, body: Body) -> Response<Body> {
    let mut response = Response::new(body);
    *response.status_mut() = status;
    response
        .headers_mut()
        .insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
    response
}

/// The number of the last committed batch, published by the ingest loop and read by every event
/// stream.
pub(crate) struct Watermark {
    batch: Mutex<i64>,
    raised: Condvar,
}

impl Watermark {
    pub(crate) fn new(batch: i64) -> Arc<Self> {
        Arc::new(Self {
            batch: Mutex::new(batch),
            raised: Condvar::new(),
        })
    }

    /// Publishes `batch` and wakes every stream when it changed. A new index starts again at `0`,
    /// so any change counts, not only a rise.
    pub(crate) fn publish(&self, batch: i64) {
        let mut current = self.batch.lock();
        if *current != batch {
            *current = batch;
            self.raised.notify_all();
        }
    }

    /// The batch once it is not `seen`, waiting at most `wait`. `None` when the wait ran out.
    fn after(&self, seen: Option<i64>, wait: Duration) -> Option<i64> {
        let mut current = self.batch.lock();
        self.raised
            .wait_while_for(&mut current, |batch| Some(*batch) == seen, wait);
        (Some(*current) != seen).then_some(*current)
    }
}

/// A response body: bytes sent once, or the watermark's event stream.
enum Body {
    Bytes(Option<Bytes>),
    Events(Events),
}

/// One tab's event stream: the last number it was sent.
struct Events {
    watermark: Arc<Watermark>,
    seen: Option<i64>,
    /// Whether the last poll gave an event. The poll after it returns `Pending` once, so `hyper`
    /// flushes the event before the stream waits for the next one.
    sent: bool,
}

impl hyper::body::Body for Body {
    type Data = Bytes;
    type Error = Infallible;

    fn poll_frame(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Infallible>>> {
        match self.get_mut() {
            Body::Bytes(bytes) => Poll::Ready(bytes.take().map(|bytes| Ok(Frame::data(bytes)))),
            Body::Events(events) => {
                if std::mem::take(&mut events.sent) {
                    cx.waker().wake_by_ref();
                    return Poll::Pending;
                }
                events.sent = true;
                // The thread is this connection's alone, so the wait holds up nothing else.
                let event = match events.watermark.after(events.seen, KEEP_ALIVE) {
                    Some(batch) => {
                        events.seen = Some(batch);
                        Bytes::from(format!("data: {batch}\n\n"))
                    }
                    None => Bytes::from_static(b": keep-alive\n\n"),
                };
                Poll::Ready(Some(Ok(Frame::data(event))))
            }
        }
    }

    fn is_end_stream(&self) -> bool {
        matches!(self, Body::Bytes(None))
    }

    fn size_hint(&self) -> SizeHint {
        match self {
            Body::Bytes(bytes) => {
                SizeHint::with_exact(bytes.as_ref().map_or(0, |b| b.len() as u64))
            }
            Body::Events(_) => SizeHint::default(),
        }
    }
}

/// A socket whose reads all end at one instant. A timeout for each read alone would start again
/// with every byte, so a client that sends one byte at a time would keep its connection for ever.
/// It is under the TLS session, because one read of a record is many reads of the socket.
struct Timed {
    stream: TcpStream,
    /// When the reads end. `None` until [`Blocking`] starts to read the next request.
    until: Option<Instant>,
}

impl Read for Timed {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if let Some(until) = self.until {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(io::ErrorKind::TimedOut.into());
            }
            // Windows rounds a timeout down to whole milliseconds, and zero there is no timeout.
            self.stream
                .set_read_timeout(Some(left.max(Duration::from_millis(1))))?;
        }
        self.stream.read(buf)
    }
}

impl Write for Timed {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.stream.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.stream.flush()
    }
}

/// An accepted connection, in the clear on loopback and over TLS off it.
enum Transport {
    Plain(Timed),
    Tls(Box<rustls::StreamOwned<rustls::ServerConnection, Timed>>),
}

impl Transport {
    /// When the reads of the socket below end.
    fn until(&mut self) -> &mut Option<Instant> {
        match self {
            Transport::Plain(stream) => &mut stream.until,
            Transport::Tls(stream) => &mut stream.sock.until,
        }
    }
}

impl Read for Transport {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self {
            Transport::Plain(stream) => stream.read(buf),
            Transport::Tls(stream) => stream.read(buf),
        }
    }
}

impl Write for Transport {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self {
            Transport::Plain(stream) => stream.write(buf),
            Transport::Tls(stream) => stream.write(buf),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self {
            Transport::Plain(stream) => stream.flush(),
            Transport::Tls(stream) => stream.flush(),
        }
    }
}

/// [`Transport`] as the two traits `hyper` drives, where every poll is the blocking call and is
/// therefore never `Pending`. The read is a copy through zeroed scratch, because this crate forbids
/// the `unsafe` that filling `hyper`'s cursor directly would take.
///
/// `hyper` never reads while it writes a response here, so the reads between two writes are one
/// request. The first of them starts its [`IDLE`], and a write ends it. A TLS session's own writes,
/// such as the answer to a key update, do not pass here, so a client cannot start it again.
struct Blocking(Transport);

impl hyper::rt::Read for Blocking {
    fn poll_read(
        self: Pin<&mut Self>,
        _cx: &mut Context<'_>,
        mut buf: ReadBufCursor<'_>,
    ) -> Poll<io::Result<()>> {
        let mut scratch = [0u8; 8 * 1024];
        let room = buf.remaining().min(scratch.len());
        let transport = &mut self.get_mut().0;
        transport
            .until()
            .get_or_insert_with(|| Instant::now() + IDLE);
        Poll::Ready(transport.read(&mut scratch[..room]).map(|read| {
            buf.put_slice(&scratch[..read]);
        }))
    }
}

impl hyper::rt::Write for Blocking {
    fn poll_write(
        self: Pin<&mut Self>,
        _cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        let transport = &mut self.get_mut().0;
        *transport.until() = None;
        Poll::Ready(transport.write(buf))
    }

    fn poll_flush(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(self.get_mut().0.flush())
    }

    fn poll_shutdown(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(match &mut self.get_mut().0 {
            Transport::Plain(stream) => stream.stream.shutdown(Shutdown::Write),
            Transport::Tls(stream) => {
                stream.conn.send_close_notify();
                stream.flush()
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The reads of one request share one end, however many bytes each brings, and a response
    /// starts the next request's own. A read past the end fails also where bytes wait.
    #[test]
    fn a_request_sent_a_byte_at_a_time_does_not_move_its_deadline() {
        use hyper::rt::{Read as _, Write as _};

        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("a loopback port");
        let mut client =
            TcpStream::connect(listener.local_addr().expect("its address")).expect("a client");
        let (stream, _) = listener.accept().expect("the client's connection");
        let mut served = Blocking(Transport::Plain(Timed {
            stream,
            until: None,
        }));
        let mut cx = Context::from_waker(std::task::Waker::noop());
        let read = |served: &mut Blocking, cx: &mut Context<'_>| {
            let mut byte = [0u8; 1];
            let mut buf = hyper::rt::ReadBuf::new(&mut byte);
            Pin::new(served).poll_read(cx, buf.unfilled())
        };

        client.write_all(b"GET").expect("three bytes");
        assert!(matches!(read(&mut served, &mut cx), Poll::Ready(Ok(()))));
        let until = *served.0.until();
        assert!(until.is_some(), "the first read starts the request's time");
        assert!(matches!(read(&mut served, &mut cx), Poll::Ready(Ok(()))));
        assert_eq!(*served.0.until(), until, "a later read does not move it");

        *served.0.until() = Some(Instant::now());
        let Poll::Ready(Err(late)) = read(&mut served, &mut cx) else {
            panic!("a read past the end fails, although a byte waits");
        };
        assert_eq!(late.kind(), io::ErrorKind::TimedOut);

        let wrote = Pin::new(&mut served).poll_write(&mut cx, b"x");
        assert!(matches!(wrote, Poll::Ready(Ok(1))));
        assert!(matches!(read(&mut served, &mut cx), Poll::Ready(Ok(()))));
    }

    #[test]
    fn a_host_splits_into_its_name_and_port() {
        assert_eq!(
            split_host("127.0.0.1:8137"),
            Some(("127.0.0.1", Some(8137)))
        );
        assert_eq!(split_host("[::1]:8137"), Some(("::1", Some(8137))));
        assert_eq!(split_host("localhost"), Some(("localhost", None)));
        assert_eq!(split_host("evil.example/x:1"), None);
        assert_eq!(split_host("localhost:99999"), None);
        assert_eq!(split_host(""), None);
    }

    #[test]
    fn the_token_is_read_from_the_query_and_the_cookie() {
        assert_eq!(parameter(Some("a=1&token=abc"), "token="), Some("abc"));
        assert_eq!(parameter(None, "token="), None);
        let mut headers = HeaderMap::new();
        headers.insert(
            header::COOKIE,
            HeaderValue::from_static("x=1; __Host-nvs-debug=abc"),
        );
        assert_eq!(cookie_token(&headers, "__Host-nvs-debug"), Some("abc"));
        assert_eq!(cookie_token(&headers, "nvs-debug-8137"), None);
    }

    #[test]
    fn an_embed_path_splits_into_its_token_and_the_viewer_path() {
        assert_eq!(
            embedded("/embed/abc/api/requests"),
            Some(("abc", "/api/requests"))
        );
        assert_eq!(embedded("/embed/abc/"), Some(("abc", "/")));
        assert_eq!(embedded("/embed/abc"), Some(("abc", "/")));
        assert_eq!(embedded("/embed/"), Some(("", "/")));
        assert_eq!(embedded("/embed"), None);
        assert_eq!(embedded("/requests/x"), None);
        assert!(page("/embed/abc").contains("href=\"/embed/abc/viewer.css\""));
        assert!(page("/embed/abc").contains("src=\"/embed/abc/viewer.js\""));
    }

    #[test]
    fn tls_on_the_wrong_port_gets_a_400_that_names_the_https_address() {
        let answer = wrong_port("https://localhost:8137");
        let (head, body) = answer.split_once("\r\n\r\n").expect("a head and a body");
        assert!(head.starts_with("HTTP/1.1 400 Bad Request\r\n"), "{head}");
        assert!(
            head.contains("Content-Type: text/plain; charset=utf-8"),
            "{head}"
        );
        assert!(
            head.contains(&format!("Content-Length: {}", body.len())),
            "{head}"
        );
        assert!(head.contains("Connection: close"), "{head}");
        assert!(body.contains("https://localhost:8137/"), "{body}");
    }

    #[test]
    fn tls_on_the_wrong_port_writes_one_failed_handshake_a_minute() {
        let start = Instant::now();
        let throttle = Throttle::new(start);
        assert_eq!(throttle.admit(start), Some(0));
        assert_eq!(throttle.admit(start + Duration::from_secs(1)), None);
        assert_eq!(throttle.admit(start + Duration::from_secs(59)), None);
        assert_eq!(throttle.admit(start + LOG_EVERY), Some(2));
        assert_eq!(throttle.admit(start + LOG_EVERY * 2), Some(0));
    }

    #[test]
    fn tls_on_the_wrong_port_a_failed_handshake_names_the_client_and_the_fix() {
        let peer = Some(SocketAddr::from(([192, 0, 2, 7], 50_000)));
        let origin = "https://localhost:8137";
        let untrusted = io::Error::new(
            io::ErrorKind::InvalidData,
            rustls::Error::AlertReceived(rustls::AlertDescription::UnknownCA),
        );
        let line = failed_handshake(peer, &untrusted, origin, 0);
        assert!(line.contains("192.0.2.7:50000"), "{line}");
        assert!(line.contains("does not trust"), "{line}");
        assert!(line.contains("`[debug] tls_cert_file`"), "{line}");
        assert!(!line.contains("not written"), "{line}");

        let closed = io::Error::from(io::ErrorKind::UnexpectedEof);
        let line = failed_handshake(peer, &closed, origin, 3);
        assert!(line.contains("closed the connection"), "{line}");
        assert!(line.contains("3 earlier failed connections"), "{line}");

        let garbage = io::Error::new(
            io::ErrorKind::InvalidData,
            rustls::Error::InvalidMessage(rustls::InvalidMessage::InvalidContentType),
        );
        let line = failed_handshake(None, &garbage, origin, 1);
        assert!(line.contains("not TLS"), "{line}");
        assert!(line.contains("https://localhost:8137/"), "{line}");
        assert!(line.contains("1 earlier failed connection was"), "{line}");

        let idle = io::Error::from(io::ErrorKind::TimedOut);
        assert!(failed_handshake(peer, &idle, origin, 0).contains("60 seconds"));
    }
}
