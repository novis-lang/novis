//! The FTP backend against an in-process FTP server on a loopback port: explicit and implicit
//! FTPS, anonymous plain FTP, the passive address, the TLS session every data connection resumes,
//! the reply bound, and the three listing forms.
//!
//! The fake server keeps its files in memory and records every command it read, so a test checks
//! what reached the wire. It serves a fixed number of control connections and then ends. With
//! `require_reuse`, it refuses a data connection whose TLS session is not resumed, as vsftpd's
//! `require_ssl_reuse` does.

use parking_lot::{Mutex, MutexGuard};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use nvs_config::file_transfer::FtpsTls;
use nvs_runtime::{Ctx, Fault, NvsStr, OutputSink, Value};

use super::super::{Held, Item, Kind, Transport, WriteMode, send, with_transport};
use super::{Ftp, Server, epsv_port, list, pasv_port, remote};
use crate::mail::localhost;

const MEMBER: &str = r"Core\FileTransfer\Connection::list";
const WRITE: &str = r"Core\FileTransfer\Connection::write";

/// A stream the fake server reads and writes, plain or TLS.
trait Duplex: Read + Write {}
impl<T: Read + Write> Duplex for T {}

/// One file the fake keeps.
#[derive(Clone, Debug)]
struct File {
    bytes: Vec<u8>,
    /// `YYYYMMDDHHMMSS`, in UTC.
    modified: String,
    mode: u32,
}

/// The fake's files and folders, and every command it read.
#[derive(Debug, Default)]
pub(in crate::file_transfer) struct State {
    files: BTreeMap<String, File>,
    folders: BTreeSet<String>,
    pub(in crate::file_transfer) heard: Vec<String>,
    /// How many data connections resumed the control connection's TLS session.
    resumed: usize,
    /// Whether the server ends at its next control connection.
    stopped: bool,
}

/// What the fake server does.
pub(in crate::file_transfer) struct Fake {
    tls: Option<FtpsTls>,
    certificate: Option<Arc<rustls::ServerConfig>>,
    /// The lines `FEAT` lists.
    features: &'static [&'static str],
    epsv: bool,
    /// The address a `PASV` reply names.
    pasv_host: [u8; 4],
    require_reuse: bool,
    /// The whole greeting, without its last CR LF.
    greeting: String,
    /// The user and password it takes, `None` for any password with `anonymous`.
    account: Option<(&'static str, &'static str)>,
    /// How many control connections it serves.
    connections: usize,
    /// How many files every listing names after the fake's own, for a listing longer than the
    /// request's memory limit.
    flood: usize,
    /// Whether an `MLST` reply names no size.
    unsized_files: bool,
    /// Whether a TLS data connection ends with no `close_notify`, as one that an attacker cut does.
    cuts: bool,
    /// What it sends in one write with its agreement to `AUTH TLS`, from its CR LF on.
    injected: &'static str,
}

impl Default for Fake {
    fn default() -> Self {
        Self {
            tls: None,
            certificate: None,
            features: &[],
            epsv: true,
            pasv_host: [127, 0, 0, 1],
            require_reuse: false,
            greeting: "220 fake ready".to_owned(),
            account: None,
            connections: 1,
            flood: 0,
            unsized_files: false,
            cuts: false,
            injected: "",
        }
    }
}

/// The features of a server with `MLST`, as ProFTPD and Pure-FTPd offer them.
const MODERN: &[&str] = &[
    "MLST type*;size*;modify*;UNIX.mode*;",
    "SIZE",
    "MDTM",
    "MFMT",
    "UTF8",
];

/// The features vsftpd offers: no `MLST` and no `MFMT`.
const CLASSIC: &[&str] = &["SIZE", "MDTM", "UTF8"];

pub(in crate::file_transfer) fn locked(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state.lock()
}

/// Serves `fake` on a loopback port: its address, its state and the thread.
fn serve(fake: Fake) -> (SocketAddr, Arc<Mutex<State>>, std::thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a loopback port");
    let address = listener.local_addr().expect("its address");
    let state = Arc::new(Mutex::new(State::default()));
    let shared = Arc::clone(&state);
    let thread = std::thread::spawn(move || {
        for _ in 0..fake.connections {
            let Ok((socket, _)) = listener.accept() else {
                return;
            };
            if locked(&shared).stopped {
                return;
            }
            converse(&fake, socket, &shared);
        }
    });
    (address, state, thread)
}

/// `socket` with a TLS server session over it, its handshake done. `None` when it failed.
fn secured(
    socket: TcpStream,
    config: &Arc<rustls::ServerConfig>,
) -> Option<rustls::StreamOwned<rustls::ServerConnection, TcpStream>> {
    let mut conn = rustls::ServerConnection::new(Arc::clone(config)).ok()?;
    let mut socket = socket;
    while conn.is_handshaking() {
        match conn.complete_io(&mut socket) {
            Ok((0, 0)) | Err(_) => return None,
            Ok(_) => {}
        }
    }
    Some(rustls::StreamOwned::new(conn, socket))
}

fn say(wire: &mut dyn Duplex, line: &str) -> Option<()> {
    wire.write_all(format!("{line}\r\n").as_bytes()).ok()?;
    wire.flush().ok()
}

fn hear(wire: &mut dyn Duplex) -> Option<String> {
    let mut line = Vec::new();
    let mut byte = [0_u8; 1];
    loop {
        match wire.read(&mut byte) {
            Ok(1) if byte[0] == b'\n' => break,
            Ok(1) => line.push(byte[0]),
            _ => return None,
        }
    }
    if line.last() == Some(&b'\r') {
        line.pop();
    }
    Some(String::from_utf8_lossy(&line).into_owned())
}

/// A path as the fake keys it: without a leading `/` or `./`.
fn key_of(path: &str) -> String {
    let path = path.trim_start_matches('/');
    path.strip_prefix("./").unwrap_or(path).to_owned()
}

/// The folder above `path`, empty for the root.
fn parent_of(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(folder, _)| folder)
}

/// The `MLSD` facts of a file or a folder.
fn facts(name: &str, file: Option<&File>) -> String {
    match file {
        Some(file) => format!(
            "type=file;size={};modify={};UNIX.mode={:04o}; {name}",
            file.bytes.len(),
            file.modified,
            file.mode
        ),
        None => format!("type=dir;modify=20240102030405;UNIX.mode=0755; {name}"),
    }
}

/// The `ls -l` line of a file or a folder.
fn unix_line(name: &str, file: Option<&File>) -> String {
    match file {
        Some(file) => format!(
            "-rw-r--r--    1 1000     1000     {:>8} Jan 02  2024 {name}",
            file.bytes.len()
        ),
        None => format!("drwxr-xr-x    2 1000     1000         4096 Jan 02  2024 {name}"),
    }
}

/// The control connection's state between commands.
struct Conversation<'f> {
    fake: &'f Fake,
    state: &'f Mutex<State>,
    /// The listener of the last `EPSV` or `PASV`.
    passive: Option<TcpListener>,
    /// `PROT P` was sent.
    protected: bool,
    rest: usize,
    rename_from: Option<String>,
}

impl Conversation<'_> {
    /// The data connection of the last passive command, TLS when `PROT P` was sent. `None` when
    /// it did not resume the session and the fake requires that.
    fn data(&mut self) -> Option<Box<dyn Duplex>> {
        let listener = self.passive.take()?;
        let (socket, _) = listener.accept().ok()?;
        drop(socket.set_read_timeout(Some(Duration::from_secs(10))));
        if !self.protected {
            return Some(Box::new(socket));
        }
        let config = self.fake.certificate.as_ref()?;
        let stream = secured(socket, config)?;
        let resumed = stream.conn.handshake_kind() == Some(rustls::HandshakeKind::Resumed);
        if resumed {
            locked(self.state).resumed += 1;
        } else if self.fake.require_reuse {
            return None;
        }
        Some(Box::new(Closing {
            stream,
            says_so: !self.fake.cuts,
        }))
    }

    /// Sends `body` over a data connection, between `150` and `226`.
    fn send_data(&mut self, wire: &mut dyn Duplex, body: &[u8]) -> Option<()> {
        say(wire, "150 Opening BINARY mode data connection")?;
        let Some(mut data) = self.data() else {
            return say(wire, "425 Data connection must reuse the TLS session");
        };
        data.write_all(body).ok()?;
        data.flush().ok()?;
        drop(data);
        say(wire, "226 Transfer complete")
    }

    /// Reads a data connection to its end, between `150` and `226`.
    fn read_data(&mut self, wire: &mut dyn Duplex) -> Option<Vec<u8>> {
        say(wire, "150 Ok to send data")?;
        let Some(mut data) = self.data() else {
            say(wire, "425 Data connection must reuse the TLS session")?;
            return None;
        };
        let mut body = Vec::new();
        data.read_to_end(&mut body).ok()?;
        drop(data);
        say(wire, "226 Transfer complete")?;
        Some(body)
    }

    /// The reply to one command, `None` to end the conversation.
    #[allow(clippy::too_many_lines)]
    fn answer(&mut self, wire: &mut dyn Duplex, line: &str) -> Option<()> {
        let (verb, argument) = line.split_once(' ').unwrap_or((line, ""));
        let verb = verb.to_ascii_uppercase();
        let path = key_of(argument);
        let (file, folder) = {
            let state = locked(self.state);
            (
                state.files.get(&path).cloned(),
                path.is_empty() || state.folders.contains(&path),
            )
        };
        match verb.as_str() {
            "PBSZ" => say(wire, "200 PBSZ=0"),
            "PROT" => {
                self.protected = argument == "P";
                say(wire, "200 Protection level set")
            }
            "USER" => say(wire, "331 Please specify the password"),
            "PASS" => {
                let user = locked(self.state)
                    .heard
                    .iter()
                    .rev()
                    .find_map(|heard| heard.strip_prefix("USER ").map(str::to_owned))
                    .unwrap_or_default();
                let accepted = match self.fake.account {
                    Some((name, password)) => user == name && argument == password,
                    None => user == "anonymous",
                };
                if accepted {
                    say(wire, "230 Login successful")
                } else {
                    say(wire, "530 Login incorrect")
                }
            }
            "FEAT" => {
                say(wire, "211-Features:")?;
                for feature in self.fake.features {
                    say(wire, &format!(" {feature}"))?;
                }
                say(wire, "211 End")
            }
            "OPTS" | "TYPE" => say(wire, "200 Ok"),
            "EPSV" if self.fake.epsv => {
                let listener = TcpListener::bind("127.0.0.1:0").ok()?;
                let port = listener.local_addr().ok()?.port();
                self.passive = Some(listener);
                say(
                    wire,
                    &format!("229 Entering Extended Passive Mode (|||{port}|)"),
                )
            }
            "PASV" => {
                let listener = TcpListener::bind("127.0.0.1:0").ok()?;
                let port = listener.local_addr().ok()?.port();
                self.passive = Some(listener);
                let [a, b, c, d] = self.fake.pasv_host;
                say(
                    wire,
                    &format!(
                        "227 Entering Passive Mode ({a},{b},{c},{d},{},{})",
                        port >> 8,
                        port & 0xff
                    ),
                )
            }
            "REST" => {
                self.rest = argument.parse().ok()?;
                say(wire, "350 Restart position accepted")
            }
            "RETR" => {
                let rest = std::mem::take(&mut self.rest);
                match file {
                    Some(file) => self.send_data(wire, file.bytes.get(rest..).unwrap_or_default()),
                    None => say(wire, "550 Failed to open file"),
                }
            }
            "STOR" | "APPE" => {
                if !locked(self.state).folders.contains(parent_of(&path))
                    && !parent_of(&path).is_empty()
                {
                    return say(wire, "553 Could not create file");
                }
                let body = self.read_data(wire)?;
                let mut state = locked(self.state);
                let entry = state.files.entry(path).or_insert_with(|| File {
                    bytes: Vec::new(),
                    modified: "20240102030405".to_owned(),
                    mode: 0o644,
                });
                if verb == "STOR" {
                    entry.bytes.clear();
                }
                entry.bytes.extend_from_slice(&body);
                Some(())
            }
            "MLSD" | "LIST" if folder => {
                let listing: Vec<String> = {
                    let state = locked(self.state);
                    let prefix = if path.is_empty() {
                        String::new()
                    } else {
                        format!("{path}/")
                    };
                    let below = |key: &&String| {
                        key.strip_prefix(&prefix)
                            .is_some_and(|rest| !rest.contains('/'))
                    };
                    let mut lines: Vec<String> = Vec::new();
                    if verb == "MLSD" {
                        lines.push("type=cdir;modify=20240102030405; .".to_owned());
                    }
                    for key in state.folders.iter().filter(below) {
                        let name = &key[prefix.len()..];
                        lines.push(if verb == "MLSD" {
                            facts(name, None)
                        } else {
                            unix_line(name, None)
                        });
                    }
                    for (key, file) in state.files.iter().filter(|(key, _)| below(key)) {
                        let name = &key[prefix.len()..];
                        lines.push(if verb == "MLSD" {
                            facts(name, Some(file))
                        } else {
                            unix_line(name, Some(file))
                        });
                    }
                    lines
                };
                let mut body: String = listing.iter().map(|line| format!("{line}\r\n")).collect();
                for number in 0..self.fake.flood {
                    body.push_str(&if verb == "MLSD" {
                        format!("type=file;size=1; {number:032}\r\n")
                    } else {
                        format!("-rw-r--r-- 1 1000 1000 1 Jan 02  2024 {number:032}\r\n")
                    });
                }
                self.send_data(wire, body.as_bytes())
            }
            "MLSD" | "LIST" => say(wire, "550 Failed to open directory"),
            "MLST" => match (file, folder) {
                (Some(file), _) => {
                    say(wire, &format!("250-Listing {argument}"))?;
                    let mut facts = facts(argument, Some(&file));
                    if self.fake.unsized_files {
                        facts = facts.replacen("size=", "x.length=", 1);
                    }
                    say(wire, &format!(" {facts}"))?;
                    say(wire, "250 End")
                }
                (None, true) => {
                    say(wire, &format!("250-Listing {argument}"))?;
                    say(wire, &format!(" {}", facts(argument, None)))?;
                    say(wire, "250 End")
                }
                (None, false) => say(wire, "550 No such file"),
            },
            "SIZE" => match file {
                Some(file) => say(wire, &format!("213 {}", file.bytes.len())),
                None => say(wire, "550 Could not get file size"),
            },
            "MDTM" => match file {
                Some(file) => say(wire, &format!("213 {}", file.modified)),
                None => say(wire, "550 Could not get file modification time"),
            },
            "RNFR" if file.is_some() || folder => {
                self.rename_from = Some(path);
                say(wire, "350 Ready for RNTO")
            }
            "RNFR" => say(wire, "550 RNFR command failed"),
            "RNTO" => {
                let Some(from) = self.rename_from.take() else {
                    return say(wire, "503 RNFR required first");
                };
                let mut state = locked(self.state);
                match state.files.remove(&from) {
                    Some(moved) => {
                        state.files.insert(path, moved);
                        drop(state);
                        say(wire, "250 Rename successful")
                    }
                    None => {
                        drop(state);
                        say(wire, "550 Rename failed")
                    }
                }
            }
            "DELE" => {
                let removed = locked(self.state).files.remove(&path).is_some();
                say(
                    wire,
                    if removed {
                        "250 Delete operation successful"
                    } else {
                        "550 Delete operation failed"
                    },
                )
            }
            "MKD" => {
                let mut state = locked(self.state);
                let parent = parent_of(&path).to_owned();
                let made = !folder
                    && file.is_none()
                    && (parent.is_empty() || state.folders.contains(&parent));
                if made {
                    state.folders.insert(path.clone());
                }
                drop(state);
                if made {
                    say(wire, &format!("257 \"/{path}\" created"))
                } else {
                    say(wire, "550 Create directory operation failed")
                }
            }
            "RMD" => {
                let mut state = locked(self.state);
                let prefix = format!("{path}/");
                let empty = !state.files.keys().any(|key| key.starts_with(&prefix))
                    && !state.folders.iter().any(|key| key.starts_with(&prefix));
                let removed = empty && state.folders.remove(&path);
                drop(state);
                say(
                    wire,
                    if removed {
                        "250 Remove directory operation successful"
                    } else {
                        "550 Remove directory operation failed"
                    },
                )
            }
            "SITE" => {
                let mut words = argument.splitn(3, ' ');
                let (command, mode, target) = (words.next()?, words.next()?, words.next()?);
                let mut state = locked(self.state);
                match (
                    command.eq_ignore_ascii_case("CHMOD"),
                    state.files.get_mut(&key_of(target)),
                ) {
                    (true, Some(file)) => {
                        file.mode = u32::from_str_radix(mode, 8).ok()?;
                        drop(state);
                        say(wire, "200 SITE CHMOD command ok")
                    }
                    _ => {
                        drop(state);
                        say(wire, "550 SITE CHMOD command failed")
                    }
                }
            }
            "MFMT" if self.fake.features.contains(&"MFMT") => {
                let (time, target) = argument.split_once(' ')?;
                let mut state = locked(self.state);
                match state.files.get_mut(&key_of(target)) {
                    Some(file) => {
                        time.clone_into(&mut file.modified);
                        drop(state);
                        say(wire, &format!("213 Modify={time}; {target}"))
                    }
                    None => {
                        drop(state);
                        say(wire, "550 No such file")
                    }
                }
            }
            "QUIT" => {
                say(wire, "221 Goodbye")?;
                None
            }
            _ => say(wire, "502 Command not implemented"),
        }
    }
}

/// A TLS data connection that sends `close_notify` when it is dropped, unless `says_so` is `false`.
struct Closing {
    stream: rustls::StreamOwned<rustls::ServerConnection, TcpStream>,
    says_so: bool,
}

impl Read for Closing {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.stream.read(buf)
    }
}

impl Write for Closing {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.stream.write(buf)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.stream.flush()
    }
}

impl Drop for Closing {
    fn drop(&mut self) {
        if self.says_so {
            self.stream.conn.send_close_notify();
            drop(self.stream.conn.complete_io(&mut self.stream.sock));
        }
    }
}

/// The fake's control connection, plain until `AUTH TLS` or from the first byte.
#[allow(clippy::large_enum_variant)]
enum Wire {
    Plain(TcpStream),
    Secured(rustls::StreamOwned<rustls::ServerConnection, TcpStream>),
}

impl Read for Wire {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        match self {
            Self::Plain(stream) => stream.read(buf),
            Self::Secured(stream) => stream.read(buf),
        }
    }
}

impl Write for Wire {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        match self {
            Self::Plain(stream) => stream.write(buf),
            Self::Secured(stream) => stream.write(buf),
        }
    }

    fn flush(&mut self) -> std::io::Result<()> {
        match self {
            Self::Plain(stream) => stream.flush(),
            Self::Secured(stream) => stream.flush(),
        }
    }
}

/// One control connection over `socket`.
fn converse(fake: &Fake, socket: TcpStream, state: &Mutex<State>) {
    drop(socket.set_nonblocking(false));
    drop(socket.set_read_timeout(Some(Duration::from_secs(10))));
    let mut wire = match (fake.tls, &fake.certificate) {
        (Some(FtpsTls::Implicit), Some(config)) => match secured(socket, config) {
            Some(stream) => Wire::Secured(stream),
            None => return,
        },
        _ => Wire::Plain(socket),
    };
    if say(&mut wire, &fake.greeting).is_none() {
        return;
    }
    let mut conversation = Conversation {
        fake,
        state,
        passive: None,
        protected: false,
        rest: 0,
        rename_from: None,
    };
    while let Some(line) = hear(&mut wire) {
        locked(state).heard.push(line.clone());
        // A fake with no certificate offers no TLS, and answers `AUTH TLS` as an unknown command.
        if line == "AUTH TLS" && fake.certificate.is_some() {
            let (Wire::Plain(plain), Some(config)) = (wire, fake.certificate.as_ref()) else {
                return;
            };
            let mut plain = plain;
            if say(
                &mut plain,
                &format!("234 Proceed with negotiation{}", fake.injected),
            )
            .is_none()
            {
                return;
            }
            wire = match secured(plain, config) {
                Some(stream) => Wire::Secured(stream),
                None => return,
            };
            continue;
        }
        if conversation.answer(&mut wire, &line).is_none() {
            return;
        }
    }
}

/// A server block for the fake at `address`.
fn server(address: SocketAddr, tls: Option<FtpsTls>, ca: Option<std::path::PathBuf>) -> Server {
    let trust = nvs_host::tls::CallPolicy {
        bundle: ca,
        ..nvs_host::tls::CallPolicy::default()
    };
    let (user, password) = if tls.is_some() {
        ("ada", "hunter2")
    } else {
        ("anonymous", super::ANONYMOUS_PASSWORD)
    };
    Server {
        name: "partner".to_owned(),
        host: "localhost".to_owned(),
        address,
        tls,
        trust,
        user: user.to_owned(),
        password: password.to_owned(),
        root: String::new(),
        timeout: Duration::from_secs(10),
    }
}

/// The fake for `tls`, with a certificate the block trusts, and the block that reaches it.
pub(in crate::file_transfer) fn started(
    mut fake: Fake,
    tls: Option<FtpsTls>,
) -> (
    Server,
    Arc<Mutex<State>>,
    std::thread::JoinHandle<()>,
    Option<nvs_repo::Scratch>,
) {
    fake.tls = tls;
    let mut dir = None;
    let mut ca = None;
    if tls.is_some() {
        let (certificate, scratch, path) = localhost();
        fake.certificate = Some(certificate);
        fake.account = Some(("ada", "hunter2"));
        dir = Some(scratch);
        ca = Some(path);
    }
    let (address, state, thread) = serve(fake);
    (server(address, tls, ca), state, thread, dir)
}

/// `ftp` filed on a new request, and the key it is held under.
fn filed(ftp: Ftp) -> (Ctx, u64) {
    let mut ctx = Ctx::new(OutputSink::Sink);
    let held = Held {
        transport: Some(Box::new(ftp)),
    };
    let key = ctx.hold_open_connection(None, None, Box::new(held));
    (ctx, key)
}

/// Runs `run` over the backend filed under `key`.
fn on<R>(
    ctx: &mut Ctx,
    key: u64,
    run: impl FnOnce(&mut dyn Transport, &mut Ctx) -> Result<R, Fault>,
) -> Result<R, Fault> {
    with_transport(ctx, key, MEMBER, run)
}

/// The whole content of `path`, read from `offset`.
fn read(ctx: &mut Ctx, key: u64, path: &str, offset: u64) -> Result<Vec<u8>, Fault> {
    let mut download = on(ctx, key, |transport, ctx| {
        transport.read_from(ctx, path, offset, MEMBER)
    })?;
    let mut whole = Vec::new();
    while let Some(chunk) = download.next(ctx, MEMBER)? {
        whole.extend_from_slice(&chunk);
    }
    Ok(whole)
}

/// `content` sent to `path` through [`send`], as `write` and `append` send it. The bytes value is
/// released once the call returns, since `send` only reads it.
fn sent(
    ctx: &mut Ctx,
    key: u64,
    path: &str,
    content: &[u8],
    mode: WriteMode,
    atomic: bool,
) -> Result<u64, Fault> {
    let content = Value::bytes(NvsStr::new(content));
    let written = send(ctx, key, path, content, mode, atomic, WRITE);
    #[expect(
        unsafe_code,
        reason = "the test owns the one reference it built, and `send` only reads it"
    )]
    drop(unsafe { nvs_runtime::OwnedValue::from_raw(content) });
    written
}

fn said(fault: &Fault) -> String {
    format!("{fault:?}")
}

fn names(items: &[Item]) -> Vec<&str> {
    items.iter().map(|item| item.name.as_str()).collect()
}

/// Every member over the connection filed under `key`. `mfmt` says whether the server sets a
/// modified time.
fn every_member(ctx: &mut Ctx, key: u64, state: &Mutex<State>, mfmt: bool) {
    on(ctx, key, |t, ctx| t.make_directory(ctx, "out/2024", MEMBER)).expect("makeDirectory");
    // A folder that exists already is what was asked for.
    on(ctx, key, |t, ctx| t.make_directory(ctx, "out", MEMBER)).expect("makeDirectory again");
    assert!(locked(state).folders.contains("out/2024"));

    let written = sent(
        ctx,
        key,
        "out/2024/report.csv",
        b"a,b\n1,2\n",
        WriteMode::Replace,
        true,
    )
    .expect("an atomic write");
    assert_eq!(written, 8);
    {
        let state = locked(state);
        assert_eq!(state.files["out/2024/report.csv"].bytes, b"a,b\n1,2\n");
        // The part file was renamed over the file, so it is gone.
        assert_eq!(state.files.len(), 1, "{:?}", state.files.keys());
        assert!(
            state.heard.iter().any(
                |line| line.starts_with("STOR out/2024/report.csv.") && line.ends_with(".part")
            )
        );
    }
    sent(
        ctx,
        key,
        "out/2024/report.csv",
        b"3,4\n",
        WriteMode::Append,
        false,
    )
    .expect("an append");
    assert_eq!(
        read(ctx, key, "out/2024/report.csv", 0).expect("a read"),
        b"a,b\n1,2\n3,4\n"
    );
    assert_eq!(
        read(ctx, key, "out/2024/report.csv", 4).expect("a resumed read"),
        b"1,2\n3,4\n"
    );

    let listed = on(ctx, key, |t, ctx| t.list(ctx, "out/2024", MEMBER)).expect("a listing");
    assert_eq!(names(&listed), ["report.csv"]);
    assert_eq!(listed[0].kind, Kind::File);
    assert_eq!(listed[0].size, Some(12));
    let root = on(ctx, key, |t, ctx| t.list(ctx, "", MEMBER)).expect("the root");
    assert_eq!(names(&root), ["out"]);
    assert_eq!(root[0].kind, Kind::Directory);

    let item = on(ctx, key, |t, ctx| {
        t.stat(ctx, "out/2024/report.csv", MEMBER)
    })
    .expect("metadata")
    .expect("the file exists");
    assert_eq!(
        (item.name.as_str(), item.kind, item.size),
        ("report.csv", Kind::File, Some(12))
    );
    assert_eq!(item.modified, list::timestamp("20240102030405"));
    let folder = on(ctx, key, |t, ctx| t.stat(ctx, "out/2024", MEMBER))
        .expect("metadata")
        .expect("the folder exists");
    assert_eq!(folder.kind, Kind::Directory);
    assert!(
        on(ctx, key, |t, ctx| t.stat(ctx, "out/missing.csv", MEMBER))
            .expect("metadata")
            .is_none()
    );
    let missing = read(ctx, key, "out/missing.csv", 0).expect_err("a missing file");
    assert!(
        said(&missing).contains("nothing exists"),
        "{}",
        said(&missing)
    );

    on(ctx, key, |t, ctx| {
        t.set_permissions(ctx, "out/2024/report.csv", 0o600, MEMBER)
    })
    .expect("setPermissions");
    assert_eq!(locked(state).files["out/2024/report.csv"].mode, 0o600);
    assert!(
        locked(state)
            .heard
            .iter()
            .any(|line| line == "SITE CHMOD 600 out/2024/report.csv")
    );
    let at = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
    let modified = on(ctx, key, |t, ctx| {
        t.set_modified(ctx, "out/2024/report.csv", at, MEMBER)
    });
    if mfmt {
        modified.expect("setModifiedAt");
        assert_eq!(
            locked(state).files["out/2024/report.csv"].modified,
            "20231114221320"
        );
    } else {
        let fault = modified.expect_err("a server with no MFMT");
        assert!(said(&fault).contains("`MFMT`"), "{}", said(&fault));
    }

    on(ctx, key, |t, ctx| {
        t.rename(ctx, "out/2024/report.csv", "out/final.csv", MEMBER)
    })
    .expect("move");
    assert!(locked(state).files.contains_key("out/final.csv"));
    on(ctx, key, |t, ctx| t.remove(ctx, "out/final.csv", MEMBER)).expect("remove");
    on(ctx, key, |t, ctx| {
        t.remove_directory(ctx, "out/2024", MEMBER)
    })
    .expect("removeDirectory");
    on(ctx, key, |t, ctx| t.remove_directory(ctx, "out", MEMBER)).expect("removeDirectory");
    let state = locked(state);
    assert!(
        state.files.is_empty() && state.folders.is_empty(),
        "{state:?}"
    );
}

/// Ends the request, then waits for the fake. Ending the request drops the connection, which
/// closes its socket and ends the fake's conversation.
fn finish(ctx: Ctx, thread: std::thread::JoinHandle<()>) {
    drop(ctx);
    thread.join().expect("the fake server");
}

/// `tls = "explicit"` sends `AUTH TLS` before anything else, then `PBSZ 0` and `PROT P` before
/// the sign-in, and every member works. Every data connection resumes the control connection's
/// TLS session, and the fake refuses one that does not.
#[cfg_attr(
    miri,
    ignore = "`ring` runs C and assembly, which Miri cannot interpret"
)]
#[test]
fn every_member_works_over_explicit_ftps() {
    let fake = Fake {
        features: MODERN,
        require_reuse: true,
        ..Fake::default()
    };
    let (block, state, thread, _dir) = started(fake, Some(FtpsTls::Explicit));
    let ftp = Ftp::over(block, MEMBER).expect("the connection opens");
    let (mut ctx, key) = filed(ftp);
    every_member(&mut ctx, key, &state, true);
    finish(ctx, thread);
    let state = locked(&state);
    assert_eq!(
        state.heard[..4],
        ["AUTH TLS", "PBSZ 0", "PROT P", "USER ada"]
    );
    assert!(state.resumed > 5, "{}", state.resumed);
}

/// A server that answers `AUTH TLS` with an error names both fixes: the server's operator turns
/// on TLS, or this host's block uses implicit TLS on port 990. Nothing after `AUTH TLS` is sent.
// covers: Core\FileTransfer::open
#[cfg_attr(miri, ignore = "Miri cannot open a socket")]
#[test]
fn ftp_no_tls_offered_names_both_fixes() {
    let (address, state, thread) = serve(Fake::default());
    let block = server(address, Some(FtpsTls::Explicit), None);
    let Err(Fault::Thrown(_, said)) = Ftp::over(block, MEMBER) else {
        panic!("a server without TLS was given the password");
    };
    thread.join().expect("the fake server");
    assert_eq!(
        said,
        "Core\\FileTransfer\\Connection::list: the TLS connection to `localhost` failed. The \
         server answered `AUTH TLS`, the command that starts TLS, with `502 Command not \
         implemented`. The server's operator can turn on TLS for FTP. Otherwise, set \
         `[file_transfer.partner] tls` to `\"implicit\"` in this host's `nvs.toml`. Then set \
         `[file_transfer.partner] port` to the server's TLS port, usually 990."
    );
    assert_eq!(locked(&state).heard, ["AUTH TLS"]);
}

/// Bytes that arrive with the agreement to `AUTH TLS` are not encrypted, so an attacker on the
/// network may have written them. The sign-in stops before the handshake.
// covers: Core\FileTransfer::open
#[cfg_attr(
    miri,
    ignore = "`ring` runs C and assembly, which Miri cannot interpret"
)]
#[test]
fn a_reply_sent_with_the_agreement_to_auth_tls_is_an_error() {
    let fake = Fake {
        injected: "\r\n200 injected",
        ..Fake::default()
    };
    let (block, state, thread, _dir) = started(fake, Some(FtpsTls::Explicit));
    let fault = Ftp::over(block, MEMBER).expect_err("a reply from before the handshake");
    assert!(said(&fault).contains("more byte(s)"), "{}", said(&fault));
    thread.join().expect("the fake server");
    assert_eq!(locked(&state).heard, ["AUTH TLS"]);
}

/// `tls = "implicit"` starts TLS on the first byte and sends no `AUTH TLS`.
#[cfg_attr(
    miri,
    ignore = "`ring` runs C and assembly, which Miri cannot interpret"
)]
#[test]
fn every_member_works_over_implicit_ftps() {
    let fake = Fake {
        features: MODERN,
        require_reuse: true,
        ..Fake::default()
    };
    let (block, state, thread, _dir) = started(fake, Some(FtpsTls::Implicit));
    let ftp = Ftp::over(block, MEMBER).expect("the connection opens");
    let (mut ctx, key) = filed(ftp);
    every_member(&mut ctx, key, &state, true);
    finish(ctx, thread);
    let state = locked(&state);
    assert_eq!(state.heard[..3], ["PBSZ 0", "PROT P", "USER ada"]);
    assert!(state.resumed > 5, "{}", state.resumed);
}

/// Plain FTP signs in as `anonymous`. With no `MLST`, as on vsftpd, a listing is `LIST` in the
/// Unix form, `metadata` adds `SIZE` and `MDTM`, and `setModifiedAt` throws, naming `MFMT`.
#[test]
fn every_member_works_over_anonymous_ftp() {
    let (block, state, thread, _dir) = started(
        Fake {
            features: CLASSIC,
            ..Fake::default()
        },
        None,
    );
    let ftp = Ftp::over(block, MEMBER).expect("the connection opens");
    let (mut ctx, key) = filed(ftp);
    every_member(&mut ctx, key, &state, false);
    finish(ctx, thread);
    let state = locked(&state);
    assert_eq!(state.heard[..2], ["USER anonymous", "PASS anonymous@"]);
    assert!(state.heard.iter().any(|line| line == "LIST out/2024"));
    assert!(
        state
            .heard
            .iter()
            .any(|line| line == "SIZE out/2024/report.csv")
    );
    assert!(!state.heard.iter().any(|line| line.starts_with("MLS")));
}

/// A `PASV` reply that names another address is not connected to: the data connection goes to
/// the control connection's address, with the reply's port.
#[test]
fn a_pasv_address_is_never_connected_to() {
    let fake = Fake {
        epsv: false,
        // An address in a range kept for documentation, which nothing answers.
        pasv_host: [203, 0, 113, 9],
        ..Fake::default()
    };
    let (block, state, thread, _dir) = started(fake, None);
    let ftp = Ftp::over(block, MEMBER).expect("the connection opens");
    let (mut ctx, key) = filed(ftp);
    let listed = on(&mut ctx, key, |t, ctx| t.list(ctx, "", MEMBER)).expect("a listing");
    assert!(listed.is_empty());
    on(&mut ctx, key, |t, ctx| t.list(ctx, "", MEMBER)).expect("a second listing");
    finish(ctx, thread);
    let state = locked(&state);
    // `EPSV` was refused once, and the second listing asks `PASV` alone.
    assert_eq!(state.heard.iter().filter(|line| *line == "EPSV").count(), 1);
    assert_eq!(state.heard.iter().filter(|line| *line == "PASV").count(), 2);
}

/// A server that names a folder `..` in its listing does not lead a walk out of the folder, and a
/// name with a `/` or an empty one is no name either.
// covers: Core\FileTransfer\Connection::walk
#[test]
fn a_listed_name_that_leaves_its_folder_is_left_out() {
    let fake = Fake {
        features: MODERN,
        ..Fake::default()
    };
    let (block, state, thread, _dir) = started(fake, None);
    locked(&state)
        .folders
        .extend(["..".to_owned(), "in".to_owned()]);
    let ftp = Ftp::over(block, MEMBER).expect("the connection opens");
    let (mut ctx, key) = filed(ftp);
    // 1. The backend reads the name as the server sent it.
    let sent = on(&mut ctx, key, |t, ctx| t.list(ctx, "", MEMBER)).expect("a listing");
    assert_eq!(names(&sent), ["..", "in"]);
    // 2. What `list` and `walk` read has no such name.
    let listed = super::super::listing(&mut ctx, key, "", true, MEMBER).expect("a listing");
    assert_eq!(names(&listed), ["in"]);
    for name in ["", ".", "..", "a/b", "../a", "/"] {
        assert!(!super::super::is_item_name(name), "{name:?}");
    }
    for name in ["a", "...", "-a", "a b", ".hidden"] {
        assert!(super::super::is_item_name(name), "{name:?}");
    }
    finish(ctx, thread);
}

/// A listing longer than the request's memory limit stops while it arrives, in both forms and also
/// where `metadata` reads the parent folder. The request holds at most about its limit, and the
/// stopped connection is not kept for another request.
// covers: Core\FileTransfer\Connection::list
#[cfg_attr(
    miri,
    ignore = "it sends many megabytes, and the block's `timeout` ends first"
)]
#[test]
fn a_listing_stops_at_the_memory_limit_while_it_arrives() {
    const LIMIT: usize = 2 << 20;
    for (features, by_metadata) in [(MODERN, false), (CLASSIC, false), (CLASSIC, true)] {
        let fake = Fake {
            features,
            flood: 200_000,
            ..Fake::default()
        };
        let (block, _state, thread, _dir) = started(fake, None);
        let mut ctx = Ctx::new(OutputSink::Sink);
        ctx.set_memory_limit(LIMIT);
        let mut ftp = Ftp::over(block, MEMBER).expect("the connection opens");
        let read = if by_metadata {
            ftp.stat(&mut ctx, "report.csv", MEMBER).map(drop)
        } else {
            ftp.list(&mut ctx, "", MEMBER).map(drop)
        };
        assert!(
            ctx.memory_peak() < 2 * LIMIT,
            "the request held {} bytes under a limit of {LIMIT}",
            ctx.memory_peak()
        );
        let fault = read.expect_err("a listing past the limit was read whole");
        assert!(said(&fault).contains("memory limit"), "{fault:?}");
        assert!(
            !ftp.is_poolable(),
            "a connection with an unread reply was kept"
        );
        drop(ftp);
        drop(ctx);
        thread.join().expect("the fake server");
    }
}

/// A listing asks the memory limit for the list its items grow into, and `readBytes` for the bytes
/// of a file whose size the server does not say. So neither goes past the limit at a growth.
// covers: Core\FileTransfer\Connection::list, Core\FileTransfer\Connection::readBytes
#[cfg_attr(
    miri,
    ignore = "it sends many megabytes, and the block's `timeout` ends first"
)]
#[test]
fn a_listing_and_a_file_of_no_known_size_ask_before_they_grow() {
    let past = [true, false].map(|listing| {
        let fake = Fake {
            features: MODERN,
            flood: if listing { 150_000 } else { 0 },
            unsized_files: true,
            // One for each limit of the search, which tries fewer in a sanitizer build.
            connections: usize::MAX,
            ..Fake::default()
        };
        let (address, state, thread) = serve(fake);
        locked(&state).files.insert(
            "big.bin".to_owned(),
            File {
                bytes: vec![7; 20 << 20],
                modified: "20240102030405".to_owned(),
                mode: 0o644,
            },
        );
        let most = crate::tests::limit::most_past_the_limit_in(|ctx| {
            let mut ftp = Ftp::over(server(address, None, None), MEMBER).expect("it opens");
            if listing {
                drop(ftp.list(ctx, "", MEMBER));
                return;
            }
            let held = Held {
                transport: Some(Box::new(ftp)),
            };
            let key = ctx.hold_open_connection(None, None, Box::new(held));
            let read = super::super::read_bytes(ctx, key, "big.bin");
            let fault = read.expect_err("20 MiB do not fit in 16 MiB");
            assert!(said(&fault).contains("readStream"), "{fault:?}");
        });
        locked(&state).stopped = true;
        drop(TcpStream::connect(address).expect("the server waits for a connection"));
        thread.join().expect("the fake server");
        most
    });
    assert!(
        past.iter().all(|past| *past < 256 << 10),
        "bytes past the limit for a listing and a file: {past:?}"
    );
}

/// A TLS data connection that ends with no `close_notify` may have lost its tail to an attacker on
/// the network, also where the server's `226` says that it sent everything. So a download and both
/// listing forms throw `IOError`, and the next call works over a new connection. An upload is
/// complete, because the server's reply says what the server received.
// covers: Core\FileTransfer\Connection::readStream, Core\FileTransfer\Connection::list
#[cfg_attr(
    miri,
    ignore = "`ring` runs C and assembly, which Miri cannot interpret"
)]
#[test]
fn a_transfer_cut_without_close_notify_is_an_error() {
    for features in [MODERN, CLASSIC] {
        let fake = Fake {
            features,
            cuts: true,
            // Each error closes the control connection, so the next call opens another.
            connections: 3,
            ..Fake::default()
        };
        let (block, state, thread, _dir) = started(fake, Some(FtpsTls::Explicit));
        locked(&state).files.insert(
            "a.txt".to_owned(),
            File {
                bytes: b"hello".to_vec(),
                modified: "20240102030405".to_owned(),
                mode: 0o644,
            },
        );
        let ftp = Ftp::over(block, MEMBER).expect("the connection opens");
        let (mut ctx, key) = filed(ftp);
        let cut = read(&mut ctx, key, "a.txt", 0).expect_err("a download with no end");
        assert!(said(&cut).contains("close_notify"), "{}", said(&cut));
        let cut = on(&mut ctx, key, |transport, ctx| {
            transport.list(ctx, "", MEMBER)
        })
        .expect_err("a listing with no end");
        assert!(said(&cut).contains("close_notify"), "{}", said(&cut));
        sent(&mut ctx, key, "b.txt", b"up", WriteMode::Replace, false).expect("the upload");
        finish(ctx, thread);
        assert_eq!(locked(&state).files["b.txt"].bytes, b"up");
    }
}

/// A data connection that does not resume the control connection's TLS session is refused by a
/// server that requires it, and the read throws `IOError`.
#[cfg_attr(
    miri,
    ignore = "`ring` runs C and assembly, which Miri cannot interpret"
)]
#[test]
fn a_data_connection_that_does_not_resume_is_refused() {
    let fake = Fake {
        features: MODERN,
        require_reuse: true,
        ..Fake::default()
    };
    let (block, state, thread, _dir) = started(fake, Some(FtpsTls::Implicit));
    locked(&state).files.insert(
        "a.txt".to_owned(),
        File {
            bytes: b"hello".to_vec(),
            modified: "20240102030405".to_owned(),
            mode: 0o644,
        },
    );
    let trust = block.trust.clone();
    let ftp = Ftp::over(block, MEMBER).expect("the connection opens");
    {
        // A store with no session: the data connection's handshake is a new one.
        let mut control = ftp.control.borrow_mut();
        let session = control.session.as_mut().expect("the session");
        session.resuming = Some(nvs_host::tls::Resuming::for_policy(&trust).expect("a config"));
    }
    let (mut ctx, key) = filed(ftp);
    let fault = read(&mut ctx, key, "a.txt", 0).expect_err("a refused data connection");
    assert!(said(&fault).contains("425"), "{}", said(&fault));
    finish(ctx, thread);
    assert_eq!(locked(&state).resumed, 0);
}

/// A reply line longer than 8 KiB is an `IOError`, and nothing is sent after it.
#[test]
fn a_reply_line_past_its_bound_is_an_error() {
    let fake = Fake {
        greeting: "x".repeat(super::REPLY_LINE + 1),
        ..Fake::default()
    };
    let (block, state, thread, _dir) = started(fake, None);
    let fault = Ftp::over(block, MEMBER).expect_err("a greeting past the bound");
    assert!(
        said(&fault).contains("longer than 8192 bytes"),
        "{}",
        said(&fault)
    );
    thread.join().expect("the fake server");
    assert!(locked(&state).heard.is_empty());
}

/// A reply may have [`super::REPLY_LINES`] lines and no more, also where the lines are empty.
#[test]
fn a_reply_of_many_empty_lines_is_an_error() {
    let read = |empty: usize| {
        let text = format!("220-a\r\n{}220 b\r\n", "\r\n".repeat(empty));
        super::read_reply(&mut super::Lines::default(), &mut text.as_bytes())
    };
    let most = read(super::REPLY_LINES - 2).expect("a reply with the most lines");
    assert_eq!(most.lines.len(), super::REPLY_LINES);
    let refused = read(super::REPLY_LINES - 1);
    assert!(
        matches!(refused, Err(super::ReplyError::TooManyLines)),
        "a reply with one line more was read"
    );
}

/// A greeting with too many lines is an `IOError` that says so, and nothing is sent after it.
#[test]
fn a_greeting_of_many_empty_lines_is_an_error() {
    let fake = Fake {
        greeting: format!("220-a\r\n{}220 b", "\r\n".repeat(super::REPLY_LINES)),
        ..Fake::default()
    };
    let (block, state, thread, _dir) = started(fake, None);
    let fault = Ftp::over(block, MEMBER).expect_err("a greeting past the bound");
    assert!(
        said(&fault).contains(&format!("more than {} lines", super::REPLY_LINES)),
        "{}",
        said(&fault)
    );
    thread.join().expect("the fake server");
    assert!(locked(&state).heard.is_empty());
}

/// A message shows the start of a reply and copies no more of it.
#[test]
fn a_long_reply_is_cut_in_a_message() {
    let reply = super::Reply {
        code: 550,
        lines: vec![format!("550-{}", "\u{20ac}".repeat(2000)); 100],
    };
    let text = reply.text();
    assert!(text.len() <= nvs_runtime::SERVER_TEXT_BYTES + '…'.len_utf8());
    assert!(text.ends_with('…'));
}

/// A call on the connection while a download is still being read ends the download, and the
/// connection signs in again for the call. Reading the old download further throws `IOError`.
#[test]
fn a_call_during_a_download_ends_it() {
    let fake = Fake {
        features: CLASSIC,
        connections: 2,
        ..Fake::default()
    };
    let (block, state, thread, _dir) = started(fake, None);
    locked(&state).files.insert(
        "big.bin".to_owned(),
        File {
            bytes: vec![7; 3 * super::CHUNK],
            modified: "20240102030405".to_owned(),
            mode: 0o644,
        },
    );
    let ftp = Ftp::over(block, MEMBER).expect("the connection opens");
    let (mut ctx, key) = filed(ftp);
    let mut download = on(&mut ctx, key, |t, ctx| {
        t.read_from(ctx, "big.bin", 0, MEMBER)
    })
    .expect("a download");
    assert_eq!(
        download
            .next(&mut ctx, MEMBER)
            .expect("a chunk")
            .map(|chunk| chunk.len()),
        Some(super::CHUNK)
    );
    let found = on(&mut ctx, key, |t, ctx| t.stat(ctx, "big.bin", MEMBER)).expect("metadata");
    assert_eq!(
        found.and_then(|item| item.size),
        Some(3 * super::CHUNK as u64)
    );
    let fault = download
        .next(&mut ctx, MEMBER)
        .expect_err("an ended download");
    assert!(said(&fault).contains("another call"), "{}", said(&fault));
    drop(download);
    finish(ctx, thread);
    let state = locked(&state);
    assert_eq!(
        state
            .heard
            .iter()
            .filter(|line| *line == "USER anonymous")
            .count(),
        2
    );
}

/// What one FTPS connection and one transfer hold, on the thread that holds them.
#[cfg_attr(
    miri,
    ignore = "`ring` runs C and assembly, which Miri cannot interpret"
)]
#[test]
fn the_memory_of_a_connection_and_a_transfer_is_bounded() {
    let fake = Fake {
        features: MODERN,
        ..Fake::default()
    };
    let (block, state, thread, _dir) = started(fake, Some(FtpsTls::Implicit));
    locked(&state).files.insert(
        "big.bin".to_owned(),
        File {
            bytes: vec![7; 4 * super::CHUNK],
            modified: "20240102030405".to_owned(),
            mode: 0o644,
        },
    );
    let mut ctx = Ctx::new(OutputSink::Sink);
    let before = nvs_runtime::budget::thread_live_bytes();
    let mut ftp = Ftp::over(block, MEMBER).expect("the connection opens");
    let connection = nvs_runtime::budget::thread_live_bytes() - before;
    let mut download = ftp
        .read_from(&mut ctx, "big.bin", 0, MEMBER)
        .expect("a download");
    let chunk = download
        .next(&mut ctx, MEMBER)
        .expect("a chunk")
        .expect("bytes");
    let transfer = nvs_runtime::budget::thread_live_bytes() - before - connection;
    drop(chunk);
    while download.next(&mut ctx, MEMBER).expect("a chunk").is_some() {}
    drop(download);
    drop(ftp);
    drop(ctx);
    thread.join().expect("the fake server");
    // The figures in `rule:core-classes/file-transfer` § *What it spends*.
    assert!(
        connection < 48 << 10,
        "one FTPS connection holds {connection} bytes"
    );
    assert!(
        transfer < 128 << 10,
        "one FTPS transfer holds {transfer} bytes"
    );
}

/// Each listing form, with odd names: spaces, a name starting with `-`, a byte that is not UTF-8,
/// a link, a listing without the group column, and a line in no form.
// covers: Core\FileTransfer\Entry::name, Core\FileTransfer\Entry::isFile, Core\FileTransfer\Entry::isDirectory, Core\FileTransfer\Entry::isLink, Core\FileTransfer\Entry::size, Core\FileTransfer\Entry::modifiedAt, Core\FileTransfer\Entry::permissions
#[test]
fn every_listing_form_is_parsed() {
    let now = list::timestamp("20240601000000").expect("a time");
    let lines: Vec<Vec<u8>> = [
        &b"total 24"[..],
        b"drwxr-xr-x    2 ftp      ftp          4096 Jan 02  2024 a folder",
        b"-rw-r--r--    1 ftp      ftp            12 May 30 13:45 -dash.txt",
        b"-rw-r--r--    1 ftp      ftp             3 Dec 31 23:59 two  spaces ",
        b"lrwxrwxrwx    1 ftp      ftp             7 Jan 02  2024 latest -> 2024/x",
        b"-rwsr-x--T    1 owner          5 Feb 03  2023 nogroup",
        b"-rw-r--r--    1 ftp      ftp             1 Jan 02  2024 caf\xe9",
        b"drwxr-xr-x    2 ftp      ftp          4096 Jan 02  2024 .",
        b"this is not a listing line",
        b"01-02-24  03:04PM       <DIR>          Windows Folder",
        b"12-31-1999  12:00AM                 1234 old file.txt",
    ]
    .iter()
    .map(|line| line.to_vec())
    .collect();
    let read = list::listing(&lines, now);
    assert_eq!(read.skipped, 1);
    assert_eq!(
        names(&read.items),
        [
            "a folder",
            "-dash.txt",
            "two  spaces ",
            "latest",
            "nogroup",
            "caf\u{fffd}",
            "Windows Folder",
            "old file.txt"
        ]
    );
    let kinds: Vec<Kind> = read.items.iter().map(|item| item.kind).collect();
    assert_eq!(
        kinds,
        [
            Kind::Directory,
            Kind::File,
            Kind::File,
            Kind::Link,
            Kind::File,
            Kind::File,
            Kind::Directory,
            Kind::File
        ]
    );
    assert_eq!(read.items[0].permissions, Some(0o755));
    assert_eq!(read.items[1].size, Some(12));
    // A time with no year is in the last twelve months: May 30 is this year, Dec 31 last year.
    assert_eq!(read.items[1].modified, list::timestamp("20240530134500"));
    assert_eq!(read.items[2].modified, list::timestamp("20231231235900"));
    assert_eq!(read.items[4].permissions, Some(0o5750));
    assert_eq!(read.items[4].size, Some(5));
    assert_eq!(read.items[6].modified, list::timestamp("20240102150400"));
    assert_eq!(read.items[7].size, Some(1234));
    assert_eq!(read.items[7].modified, list::timestamp("19991231000000"));

    let fact =
        list::fact_line(b"type=file;size=42;modify=20240102030405.250;UNIX.mode=0640; a b.txt")
            .expect("a fact line");
    assert_eq!(
        (fact.name.as_str(), fact.kind, fact.size, fact.permissions),
        ("a b.txt", Kind::File, Some(42), Some(0o640))
    );
    assert_eq!(
        fact.modified,
        list::timestamp("20240102030405").map(|at| at + Duration::from_millis(250))
    );
    assert!(list::fact_line(b"type=cdir;modify=20240102030405; .").is_none());
    let link =
        list::fact_line(b"type=OS.unix=slink:/x;modify=20240102030405; latest").expect("a link");
    assert_eq!(link.kind, Kind::Link);
    assert_eq!(
        list::written_time(SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000)),
        "20231114221320"
    );
}

/// The passive replies, and the path a command sends.
#[test]
fn passive_replies_and_paths_are_read() {
    assert_eq!(
        epsv_port("Entering Extended Passive Mode (|||6446|)"),
        Some(6446)
    );
    assert_eq!(
        epsv_port("Entering Extended Passive Mode (!!!21!)"),
        Some(21)
    );
    assert_eq!(epsv_port("no port"), None);
    assert_eq!(
        pasv_port("Entering Passive Mode (10,0,0,1,195,80)."),
        Some(50000)
    );
    assert_eq!(pasv_port("Entering Passive Mode (10,0,0,1,300,80)"), None);
    assert_eq!(pasv_port("=10,0,0,1,0,21"), Some(21));
    assert_eq!(remote("", "a/b"), "a/b");
    assert_eq!(remote("", "-x"), "./-x");
    assert_eq!(remote("/srv", "a"), "/srv/a");
    assert_eq!(remote("/srv", ""), "/srv");
    assert_eq!(remote("/", "a"), "/a");
    assert_eq!(remote("in", "a"), "in/a");
}
