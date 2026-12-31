//! The backend of an `ftps` and an `ftp` block: one FTP control connection, and a data connection
//! per listing or transfer (`rule:core-classes/file-transfer`). FTP is a line protocol, so it is
//! written here by hand, as SMTP is in `mail/smtp.rs`.
//!
//! **The sign-in.** `tls = "implicit"` starts TLS on the first byte. `explicit` sends `AUTH TLS`
//! and upgrades before the sign-in, then `PBSZ 0` and `PROT P`, so every data connection is TLS
//! too. Both verify the certificate through [`NvsTls`] with the block's policy. Plain `ftp` signs
//! in as `anonymous`, and the boot refuses a password on it. Then `FEAT` is read once,
//! `OPTS UTF8 ON` is sent when it is offered, and `TYPE I` is sent once: no command this backend
//! sends changes the type again.
//!
//! **The end of a TLS data connection is its `close_notify`.** FTP sends no length, so a download or
//! a listing that ends without it throws `IOError` ([`CUT`]). An upload does not need the server's:
//! the last reply says what the server received.
//!
//! **Every data connection resumes the control connection's TLS session.** vsftpd's
//! `require_ssl_reuse` and `FileZilla` Server refuse one that does not. The connection holds one
//! [`Resuming`] configuration for its control and data connections, and no other connection
//! shares its sessions. An upload sends `close_notify` and reads to the end, so the server's
//! session tickets for the next data connection are read.
//!
//! **Passive mode, `EPSV` first, then `PASV`.** The address in a `PASV` reply is ignored: the data
//! connection goes to the control connection's address with the reply's port. A reply that names
//! another host is how FTP bounce and server-side request forgery work. Active mode is declined.
//!
//! **Paths.** A judged path is joined to `root` on the client and sent whole, and no `CWD` is ever
//! sent. A path starting with `-` is sent as `./-…`, so a server does not read it as an option of
//! `LIST`. `MLSD` and `MLST` are used when `FEAT` names `MLST`. Otherwise `LIST` is parsed
//! ([`list`]), and `metadata` lists the parent folder and adds `SIZE` and `MDTM` where offered.
//!
//! **A transfer holds the control connection until it ends.** A download or an upload waits for
//! its last reply on the control connection. A call on the connection while a download is still
//! being read closes the control connection and opens a new one, signed in again, and reading the
//! old download further throws `IOError`. So does a download or upload dropped before its end. A
//! control connection whose socket failed is opened again by the next call too.
//!
//! **Bounds:** a reply line at most [`REPLY_LINE`], a whole reply at most [`REPLY_MAX`] and
//! [`REPLY_LINES`] lines, a listing line at most [`LISTING_LINE`]. Every wait ends at the block's
//! `timeout` after the call began.
//!
//! **What it spends:** per connection, one socket, the [`Resuming`] configuration and its sessions,
//! a line buffer up to [`REPLY_LINE`], and for FTPS one `rustls` client session. One FTPS
//! connection measured 28 KiB once signed in. A download adds a second socket, a second `rustls`
//! session for FTPS, and one chunk of [`CHUNK`] bytes: 100 KiB measured while one chunk is held.
//! `the_memory_of_a_connection_and_a_transfer_is_bounded` holds both under 48 and 128 KiB. A
//! listing holds its lines until they are parsed.

mod list;
#[cfg(test)]
pub(super) mod tests;

use std::cell::RefCell;
use std::io::{Read, Write};
use std::net::SocketAddr;
use std::rc::Rc;
use std::time::{Duration, Instant, SystemTime};

use nvs_config::file_transfer::{FtpsTls, Protocol};
use nvs_config::tree::FileTransferBlock;
use nvs_host::net::NvsTcp;
use nvs_host::tls::{CallPolicy, NvsTls, Resuming};
use nvs_runtime::{Ctx, Fault, SERVER_TEXT_BYTES, server_text};

use super::{CHUNK, Download, Item, Kind, Transport, Upload, WriteMode, io, joined};

/// The longest reply line: 8 KiB. RFC 959 sets no bound, and a real reply line is under 200 bytes.
pub(crate) const REPLY_LINE: usize = 8 << 10;

/// The longest whole reply, every line of a multi-line reply together: 1 MiB. `FEAT` and `HELP`
/// are the longest a server sends, a few kilobytes.
pub(crate) const REPLY_MAX: usize = 1 << 20;

/// The most lines of one reply: 4,096. [`REPLY_MAX`] counts the text alone, and an empty line has
/// none while its entry in the list still takes memory. `FEAT` and `HELP` send under 100 lines.
///
/// Under Miri it is 256, so that a test which reads the most lines ends in time there.
pub(crate) const REPLY_LINES: usize = if cfg!(miri) { 256 } else { 4096 };

/// The longest listing line: 64 KiB. A listing line is a name and its facts, and a name on any
/// file system is at most a few kilobytes.
pub(crate) const LISTING_LINE: usize = 64 << 10;

/// The password an anonymous sign-in sends, as browsers and `curl` send one.
const ANONYMOUS_PASSWORD: &str = "anonymous@";

/// Why a read failed at the end of a TLS connection that sent no `close_notify`.
const CUT: &str = "the TLS connection ended without the closing message `close_notify`, so the end \
                   of the data may be missing";

/// What a block said about its server, once [`Ftp::open`] read it.
#[derive(Clone)]
pub(super) struct Server {
    /// `<name>` in `[file_transfer.<name>]`, which a message names.
    pub(super) name: String,
    /// `host`, as written. The certificate is checked against it.
    pub(super) host: String,
    /// The address `host` resolved to, with the block's port. Every data connection goes to its
    /// IP address.
    pub(super) address: SocketAddr,
    /// How TLS starts, `None` for plain FTP.
    pub(super) tls: Option<FtpsTls>,
    /// Whose certificates the connection believes, as `[imap]`'s `trust` is.
    pub(super) trust: CallPolicy,
    pub(super) user: String,
    pub(super) password: String,
    /// `root` without a trailing `/`, or empty for the folder the sign-in starts in.
    pub(super) root: String,
    /// How long one call may wait on the server.
    pub(super) timeout: Duration,
}

impl std::fmt::Debug for Server {
    /// The block and the host. The password is never printed.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Server")
            .field("name", &self.name)
            .field("host", &self.host)
            .field("address", &self.address)
            .field("tls", &self.tls)
            .finish_non_exhaustive()
    }
}

/// A socket, plain or TLS. `Secured` is about a kilobyte wider, once per connection.
#[allow(clippy::large_enum_variant)]
#[derive(Debug)]
enum Wire {
    Plain(NvsTcp),
    Secured(NvsTls),
}

impl Wire {
    fn set_deadline(&mut self, until: Instant) {
        match self {
            Self::Plain(stream) => stream.set_deadline(Some(until)),
            Self::Secured(stream) => stream.set_deadline(Some(until)),
        }
    }
}

impl Read for Wire {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        match self {
            Self::Plain(stream) => stream.read(buf),
            // Only `close_notify` says that the data is whole. Anyone on the network can end the TCP
            // connection early, and the server's `226` says what it sent and not what arrived.
            Self::Secured(stream) => stream.read(buf).map_err(|err| {
                if err.kind() == std::io::ErrorKind::UnexpectedEof {
                    std::io::Error::new(err.kind(), CUT)
                } else {
                    err
                }
            }),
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

/// The lines of a stream, each at most a bound long.
#[derive(Debug, Default)]
struct Lines {
    /// Bytes read past the last line.
    held: Vec<u8>,
}

impl Lines {
    /// The next line of `from` without its CR LF, `None` at the end of the stream. A last line
    /// with no LF is a line.
    fn next(&mut self, from: &mut impl Read, bound: usize) -> std::io::Result<Option<Vec<u8>>> {
        let mut searched = 0;
        loop {
            if let Some(at) = self.held[searched..].iter().position(|byte| *byte == b'\n') {
                if searched + at > bound + 1 {
                    return Err(too_long(bound));
                }
                let mut line: Vec<u8> = self.held.drain(..=searched + at).collect();
                line.pop();
                if line.last() == Some(&b'\r') {
                    line.pop();
                }
                // The check above lets a CR through; this one holds the line itself to `bound`.
                if line.len() > bound {
                    return Err(too_long(bound));
                }
                return Ok(Some(line));
            }
            searched = self.held.len();
            if self.held.len() > bound + 1 {
                return Err(too_long(bound));
            }
            let mut buffer = [0_u8; 4096];
            match from.read(&mut buffer) {
                Ok(0) if self.held.is_empty() => return Ok(None),
                Ok(0) if self.held.len() > bound => return Err(too_long(bound)),
                Ok(0) => return Ok(Some(std::mem::take(&mut self.held))),
                Ok(read) => self.held.extend_from_slice(&buffer[..read]),
                Err(err) if err.kind() == std::io::ErrorKind::Interrupted => {}
                Err(err) => return Err(err),
            }
        }
    }
}

/// The error of a line longer than `bound` bytes, its CR LF left out.
fn too_long(bound: usize) -> std::io::Error {
    std::io::Error::new(
        std::io::ErrorKind::InvalidData,
        format!("the server sent a line longer than {bound} bytes"),
    )
}

/// One reply: its code and its lines, the code taken off the first and the last.
#[derive(Debug)]
struct Reply {
    code: u16,
    /// Every line as the server wrote it, lossily decoded.
    lines: Vec<String>,
}

impl Reply {
    /// The text after the code, every line joined with a space, for a message, which shows
    /// at most [`SERVER_TEXT_BYTES`] of it.
    fn text(&self) -> String {
        let mut text = String::new();
        for line in &self.lines {
            let line = line.get(4..).unwrap_or_default().trim();
            if line.is_empty() {
                continue;
            }
            if !text.is_empty() {
                text.push(' ');
            }
            text.push_str(line);
            if text.len() > SERVER_TEXT_BYTES {
                return server_text(&text).to_string();
            }
        }
        text
    }

    const fn ok(&self) -> bool {
        self.code >= 200 && self.code < 300
    }
}

/// Why [`read_reply`] read no reply.
#[derive(Debug)]
enum ReplyError {
    /// The stream ended before a reply.
    Closed,
    /// The stream failed, or sent a line longer than [`REPLY_LINE`].
    Read(std::io::Error),
    /// The reply's lines together are longer than [`REPLY_MAX`].
    TooLong,
    /// The reply has more than [`REPLY_LINES`] lines.
    TooManyLines,
    /// The first line does not start with a three-digit code; it is the line, lossily decoded.
    NoCode(String),
}

/// The next reply of `from`, its lines bounded by [`REPLY_LINE`] and the whole by [`REPLY_MAX`]
/// and [`REPLY_LINES`].
///
/// A reply whose first line has `-` after its code goes on to the line that starts with the same
/// code and a space, or with the code alone.
fn read_reply(lines: &mut Lines, from: &mut impl Read) -> Result<Reply, ReplyError> {
    let mut read = Vec::new();
    let mut total = 0_usize;
    let mut code = None;
    loop {
        let line = match lines.next(from, REPLY_LINE) {
            Ok(Some(line)) => line,
            Ok(None) => return Err(ReplyError::Closed),
            Err(why) => return Err(ReplyError::Read(why)),
        };
        total += line.len();
        if total > REPLY_MAX {
            return Err(ReplyError::TooLong);
        }
        if read.len() == REPLY_LINES {
            return Err(ReplyError::TooManyLines);
        }
        let text = String::from_utf8_lossy(&line).into_owned();
        let starts = text
            .get(..3)
            .filter(|digits| digits.bytes().all(|byte| byte.is_ascii_digit()))
            .and_then(|digits| digits.parse::<u16>().ok());
        match code {
            None => {
                let Some(first) = starts else {
                    return Err(ReplyError::NoCode(text));
                };
                let more = text.as_bytes().get(3) == Some(&b'-');
                read.push(text);
                if !more {
                    return Ok(Reply {
                        code: first,
                        lines: read,
                    });
                }
                code = Some(first);
            }
            Some(first) => {
                let last = starts == Some(first)
                    && (text.len() == 3 || text.as_bytes().get(3) == Some(&b' '));
                read.push(text);
                if last {
                    return Ok(Reply {
                        code: first,
                        lines: read,
                    });
                }
            }
        }
    }
}

/// Every reply in `bytes`, read one after another as the control connection reads them, each as
/// its code and its lines. The `bool` is whether the reading stopped at the end of `bytes`, and
/// not at an error. Only `crate::fuzz` calls it.
pub(crate) fn replies_in(bytes: &[u8]) -> (Vec<(u16, Vec<String>)>, bool) {
    let mut from = bytes;
    let mut lines = Lines::default();
    let mut out = Vec::new();
    loop {
        match read_reply(&mut lines, &mut from) {
            Ok(reply) => out.push((reply.code, reply.lines)),
            Err(ReplyError::Closed) => return (out, true),
            Err(_) => return (out, false),
        }
    }
}

/// What [`listing_in`] reads.
pub(crate) struct ReadListing {
    /// The lines, as a data connection's reader cuts them.
    pub(crate) lines: Vec<Vec<u8>>,
    /// The items [`list::listing`] reads from them as a `LIST` reply.
    pub(crate) items: Vec<Item>,
    /// The lines [`list::listing`] skipped.
    pub(crate) skipped: usize,
    /// The items [`list::fact_line`] reads from them as an `MLSD` reply.
    pub(crate) facts: Vec<Item>,
}

/// What a listing in `bytes` reads as, with the clock at `now`, in both the `LIST` and the `MLSD`
/// forms. `None` where a line is longer than [`LISTING_LINE`]. Only `crate::fuzz` calls it.
pub(crate) fn listing_in(bytes: &[u8], now: SystemTime) -> Option<ReadListing> {
    let mut from = bytes;
    let mut reader = Lines::default();
    let mut lines = Vec::new();
    while let Some(line) = reader.next(&mut from, LISTING_LINE).ok()? {
        lines.push(line);
    }
    let read = list::listing(&lines, now);
    let facts = lines
        .iter()
        .filter_map(|line| list::fact_line(line))
        .collect();
    Some(ReadListing {
        lines,
        items: read.items,
        skipped: read.skipped,
        facts,
    })
}

/// What `FEAT` said the server offers.
#[derive(Debug, Default, Clone, Copy)]
struct Features {
    /// `MLST`, which RFC 3659 says means `MLSD` too.
    mlst: bool,
    size: bool,
    mdtm: bool,
    mfmt: bool,
    utf8: bool,
}

/// One open, signed-in control connection.
#[derive(Debug)]
struct Session {
    wire: Wire,
    lines: Lines,
    features: Features,
    /// `false` once `EPSV` was refused, so the next data connection asks `PASV` first.
    epsv: bool,
    /// The configuration every TLS connection of this one shares, `None` for plain FTP.
    resuming: Option<Resuming>,
    /// Set when the socket failed or the replies went out of step: the next call opens again.
    broken: bool,
}

impl Session {
    /// The connected, secured and signed-in control connection. Every wait ends at `until`.
    ///
    /// # Errors
    ///
    /// A catchable `IOError` for a socket that does not open, a handshake that does not complete,
    /// a greeting that is not `220`, an `AUTH TLS` the server does not accept, and a sign-in it refuses.
    fn open(server: &Server, until: Instant, member: &str) -> Result<Self, Fault> {
        let budget = until.saturating_duration_since(Instant::now());
        let mut stream = NvsTcp::connect_timeout(server.address, budget).map_err(|why| {
            io(format!(
                "{member} could not reach {} at {}: {why}",
                server.host, server.address
            ))
        })?;
        stream.set_deadline(Some(until));
        let resuming = match server.tls {
            Some(_) => Some(Resuming::for_policy(&server.trust).map_err(|why| {
                io(format!(
                    "{member}: the TLS settings of `[file_transfer.{}]` do not build: {why}",
                    server.name
                ))
            })?),
            None => None,
        };
        let wire = match (&server.tls, &resuming) {
            (Some(FtpsTls::Implicit), Some(resuming)) => {
                Wire::Secured(handshake(stream, server, resuming, member)?)
            }
            _ => Wire::Plain(stream),
        };
        let mut session = Self {
            wire,
            lines: Lines::default(),
            features: Features::default(),
            epsv: true,
            resuming,
            broken: false,
        };
        let mut greeting = session.reply(member)?;
        // `120` says the server is not ready yet, and `220` follows it.
        while greeting.code == 120 {
            greeting = session.reply(member)?;
        }
        if greeting.code != 220 {
            return Err(refused("connect", "", &greeting, member));
        }
        if server.tls == Some(FtpsTls::Explicit) {
            let reply = session.command("AUTH TLS", member)?;
            if reply.code != 234 {
                let block = format!("file_transfer.{}", server.name);
                let fix = crate::tls_fix::Settings::Block {
                    block: &block,
                    address: "host",
                    mode: Some("tls"),
                };
                let upgrade = nvs_host::tls::Upgrade::Ftp {
                    reply: format!("{} {}", reply.code, reply.text()),
                };
                return Err(io(crate::tls_fix::upgrade_failed(
                    member,
                    &server.host,
                    server.address.port(),
                    upgrade,
                    fix,
                )));
            }
            // Bytes sent after the server agreed and before the handshake would be read as if
            // the secured server had sent them, so any is an error.
            if !session.lines.held.is_empty() {
                return Err(io(format!(
                    "{member}: the server sent {} more byte(s) after agreeing to `AUTH TLS`",
                    session.lines.held.len()
                )));
            }
            let (Wire::Plain(plain), Some(resuming)) = (session.wire, &session.resuming) else {
                return Err(Fault::fatal(format!(
                    "{member}: the connection is already secured"
                )));
            };
            session.wire = Wire::Secured(handshake(plain, server, resuming, member)?);
        }
        if server.tls.is_some() {
            session.expect("PBSZ 0", "", &[200], member)?;
            session.expect("PROT P", "", &[200], member)?;
        }
        session.sign_in(server, member)?;
        session.feat(member)?;
        if session.features.utf8 {
            // A server that refuses it still reads the names as it did before.
            session.command("OPTS UTF8 ON", member)?;
        }
        session.expect("TYPE I", "", &[200], member)?;
        Ok(session)
    }

    fn set_deadline(&mut self, until: Instant) {
        self.wire.set_deadline(until);
    }

    /// `USER`, then `PASS` when the server asks for it.
    fn sign_in(&mut self, server: &Server, member: &str) -> Result<(), Fault> {
        let user = self.command(&format!("USER {}", server.user), member)?;
        let done = match user.code {
            230 => user,
            331 => self.command(&format!("PASS {}", server.password), member)?,
            _ => return Err(refused_sign_in(server, &user, member)),
        };
        if matches!(done.code, 202 | 230) {
            Ok(())
        } else {
            Err(refused_sign_in(server, &done, member))
        }
    }

    /// `FEAT`, read into [`Features`]. A server without `FEAT` offers none of them.
    fn feat(&mut self, member: &str) -> Result<(), Fault> {
        let reply = self.command("FEAT", member)?;
        if reply.code != 211 {
            return Ok(());
        }
        let count = reply.lines.len();
        for line in reply.lines.iter().take(count.saturating_sub(1)).skip(1) {
            let word = line.split_whitespace().next().unwrap_or_default();
            match word.to_ascii_uppercase().as_str() {
                "MLST" => self.features.mlst = true,
                "SIZE" => self.features.size = true,
                "MDTM" => self.features.mdtm = true,
                "MFMT" => self.features.mfmt = true,
                "UTF8" => self.features.utf8 = true,
                _ => {}
            }
        }
        Ok(())
    }

    /// The fault of a socket that failed, which marks the connection [`Self::broken`].
    fn failed(&mut self, what: &str, why: &std::io::Error, member: &str) -> Fault {
        self.broken = true;
        if why.kind() == std::io::ErrorKind::TimedOut {
            io(format!(
                "{member}: the server did not answer {what} within the block's `timeout`"
            ))
        } else {
            io(format!("{member}: {what} failed: {why}"))
        }
    }

    /// The next reply, bounded as [`read_reply`] says. Every error marks the connection
    /// [`Self::broken`].
    fn reply(&mut self, member: &str) -> Result<Reply, Fault> {
        match read_reply(&mut self.lines, &mut self.wire) {
            Ok(reply) => Ok(reply),
            Err(ReplyError::Read(why)) => Err(self.failed("reading a reply", &why, member)),
            Err(ReplyError::Closed) => {
                self.broken = true;
                Err(io(format!(
                    "{member}: the server closed the connection before it replied"
                )))
            }
            Err(ReplyError::TooLong) => {
                self.broken = true;
                Err(io(format!(
                    "{member}: the server sent a reply longer than {REPLY_MAX} bytes"
                )))
            }
            Err(ReplyError::TooManyLines) => {
                self.broken = true;
                Err(io(format!(
                    "{member}: the server sent a reply with more than {REPLY_LINES} lines"
                )))
            }
            Err(ReplyError::NoCode(text)) => {
                self.broken = true;
                Err(io(format!(
                    "{member}: the server sent a reply with no code: {:?}",
                    super::shown(&text)
                )))
            }
        }
    }

    /// Sends `line` and reads its reply.
    fn command(&mut self, line: &str, member: &str) -> Result<Reply, Fault> {
        // Every path was judged, and the block's words were checked at boot: no line break
        // reaches here. This keeps a second command from ever being written.
        if line.contains(['\r', '\n', '\0']) {
            return Err(Fault::fatal(format!(
                "{member}: an FTP command with a line break reached the wire"
            )));
        }
        let mut bytes = Vec::with_capacity(line.len() + 2);
        bytes.extend_from_slice(line.as_bytes());
        bytes.extend_from_slice(b"\r\n");
        if let Err(why) = self.wire.write_all(&bytes).and_then(|()| self.wire.flush()) {
            let verb = line.split(' ').next().unwrap_or(line).to_owned();
            return Err(self.failed(&format!("sending `{verb}`"), &why, member));
        }
        self.reply(member)
    }

    /// Sends `line` and checks its reply's code is one of `codes`.
    fn expect(
        &mut self,
        line: &str,
        path: &str,
        codes: &[u16],
        member: &str,
    ) -> Result<Reply, Fault> {
        let reply = self.command(line, member)?;
        if codes.contains(&reply.code) {
            Ok(reply)
        } else {
            Err(refused(
                line.split(' ').next().unwrap_or(line),
                path,
                &reply,
                member,
            ))
        }
    }
}

/// The `IOError` of a sign-in the server refused. The password is not in it.
fn refused_sign_in(server: &Server, reply: &Reply, member: &str) -> Fault {
    io(format!(
        "{member}: {} refused the sign-in of `[file_transfer.{}]` as `{}`: {} {}",
        server.host,
        server.name,
        server.user,
        reply.code,
        reply.text()
    ))
}

/// The `IOError` of a reply that refused `verb` for `path`.
fn refused(verb: &str, path: &str, reply: &Reply, member: &str) -> Fault {
    let about = if path.is_empty() {
        String::new()
    } else {
        format!(" for {}", super::shown(path))
    };
    io(format!(
        "{member}: the server refused `{verb}`{about}: {} {}",
        reply.code,
        reply.text()
    ))
}

impl Session {
    /// A passive data connection: `EPSV`, else `PASV`, to the control connection's address.
    fn passive(&mut self, server: &Server, until: Instant, member: &str) -> Result<NvsTcp, Fault> {
        let mut port = None;
        if self.epsv {
            let reply = self.command("EPSV", member)?;
            if reply.code == 229 {
                port = epsv_port(&reply.text());
            } else {
                self.epsv = false;
            }
        }
        if port.is_none() {
            let reply = self.expect("PASV", "", &[227], member)?;
            port = pasv_port(&reply.text());
        }
        let Some(port) = port else {
            self.broken = true;
            return Err(io(format!(
                "{member}: the server's passive reply has no port that can be read"
            )));
        };
        // The reply's address is never used: see this module's doc.
        let address = SocketAddr::new(server.address.ip(), port);
        let budget = until.saturating_duration_since(Instant::now());
        let mut stream = NvsTcp::connect_timeout(address, budget).map_err(|why| {
            io(format!(
                "{member} could not open a data connection to {address}: {why}"
            ))
        })?;
        stream.set_deadline(Some(until));
        Ok(stream)
    }

    /// A data connection for `command`, which starts the transfer, after `REST offset` when the
    /// offset is not zero. `Ok(Err(reply))` is the reply that refused the command.
    fn transfer(
        &mut self,
        server: &Server,
        command: &str,
        offset: u64,
        until: Instant,
        member: &str,
    ) -> Result<Result<Wire, Reply>, Fault> {
        let data = self.passive(server, until, member)?;
        if offset > 0 {
            let reply = self.command(&format!("REST {offset}"), member)?;
            if reply.code != 350 {
                return Err(refused("REST", "", &reply, member));
            }
        }
        let reply = self.command(command, member)?;
        if !matches!(reply.code, 125 | 150) {
            return Ok(Err(reply));
        }
        // The server starts the handshake after its `150`, so the client starts it here.
        match &self.resuming {
            None => Ok(Ok(Wire::Plain(data))),
            Some(resuming) => match handshake(data, server, resuming, member) {
                Ok(secured) => Ok(Ok(Wire::Secured(secured))),
                Err(fault) => {
                    self.broken = true;
                    Err(fault)
                }
            },
        }
    }

    /// The end of a transfer: its last reply, `226` or `250`.
    fn finished(&mut self, path: &str, member: &str) -> Result<(), Fault> {
        let reply = self.reply(member)?;
        if matches!(reply.code, 226 | 250) {
            Ok(())
        } else {
            Err(refused("transfer", path, &reply, member))
        }
    }

    /// The server's refusal behind `why`, a failed read of a data connection.
    ///
    /// A server that refuses an open data connection, such as one whose TLS session does not resume
    /// the control connection's, closes it and says why in its next reply. That reply is the error
    /// then. A `226` changes nothing: only `close_notify` says that the data is whole. The wait for
    /// the reply ends at the control connection's deadline, which the caller has set.
    fn refusal_behind(&mut self, why: &std::io::Error, path: &str, member: &str) -> Option<Fault> {
        use std::io::ErrorKind::{ConnectionAborted, ConnectionReset, UnexpectedEof};

        if !matches!(
            why.kind(),
            UnexpectedEof | ConnectionReset | ConnectionAborted
        ) {
            return None;
        }
        let reply = self.reply(member).ok()?;
        (reply.code >= 400).then(|| refused("transfer", path, &reply, member))
    }

    /// Gives `each` every line of the listing `command` sends, `Ok(Err(reply))` when it was refused.
    ///
    /// What `each` keeps is checked against the request's memory limit after every line
    /// ([`super::listing_fits`]). A listing stopped there leaves its last reply unread, so the
    /// session is broken and the next call opens a new one.
    fn listed(
        &mut self,
        server: &Server,
        command: &str,
        path: &str,
        until: Instant,
        member: &str,
        mut each: impl FnMut(&[u8]) -> Result<(), Fault>,
    ) -> Result<Result<(), Reply>, Fault> {
        let mut data = match self.transfer(server, command, 0, until, member)? {
            Ok(data) => data,
            Err(reply) => return Ok(Err(reply)),
        };
        let mut lines = Lines::default();
        loop {
            match lines.next(&mut data, LISTING_LINE) {
                Ok(Some(line)) => {
                    if let Err(full) = each(&line).and_then(|()| super::listing_fits(member)) {
                        self.broken = true;
                        return Err(full);
                    }
                }
                Ok(None) => break,
                Err(why) => {
                    let refusal = self.refusal_behind(&why, path, member);
                    let failed = self.failed("reading a listing", &why, member);
                    return Err(refusal.unwrap_or(failed));
                }
            }
        }
        drop(data);
        self.finished(path, member)?;
        Ok(Ok(()))
    }
}

/// A TLS session over `stream`, verified against the block's host, resuming an earlier session
/// of `resuming` where the server agrees.
fn handshake(
    stream: NvsTcp,
    server: &Server,
    resuming: &Resuming,
    member: &str,
) -> Result<NvsTls, Fault> {
    let name = server.host.as_str();
    let port = stream.peer_addr().map_or(0, |at| at.port());
    NvsTls::over_resuming(stream, name, resuming).map_err(|why| {
        let block = format!("file_transfer.{}", server.name);
        let fix = crate::tls_fix::Settings::Block {
            block: &block,
            address: "host",
            mode: Some("tls"),
        };
        io(crate::tls_fix::handshake_failed(
            member, name, port, &why, fix,
        ))
    })
}

/// The port of an `EPSV` reply's text: `Entering Extended Passive Mode (|||6446|)`.
fn epsv_port(text: &str) -> Option<u16> {
    let inner = text.split_once('(')?.1.split_once(')')?.0;
    let delimiter = inner.chars().next()?;
    let port = inner.split(delimiter).nth(3)?;
    port.parse::<u16>().ok().filter(|port| *port != 0)
}

/// The port of a `PASV` reply's text: the last two of the six numbers in
/// `Entering Passive Mode (h1,h2,h3,h4,p1,p2)`. The four address numbers are read and not used.
fn pasv_port(text: &str) -> Option<u16> {
    let start = text.find(|character: char| character.is_ascii_digit())?;
    let numbers: Vec<u16> = text[start..]
        .split(|character: char| !character.is_ascii_digit())
        .filter(|part| !part.is_empty())
        .take(6)
        .map(str::parse::<u16>)
        .collect::<Result<_, _>>()
        .ok()?;
    let [_, _, _, _, high, low] = numbers.as_slice() else {
        return None;
    };
    if *high > 255 || *low > 255 {
        return None;
    }
    Some(high * 256 + low).filter(|port| *port != 0)
}

/// The control connection and what it takes to open it again.
#[derive(Debug)]
struct Control {
    server: Server,
    /// `None` after a failure or an unfinished transfer: the next call opens it again.
    session: Option<Session>,
    /// The transfer whose data connection is open, `0` for none.
    transfer: u64,
    /// The number of the last transfer that began.
    transfers: u64,
}

impl Control {
    /// The signed-in session, opened again when it failed or a transfer was left unfinished,
    /// with every wait bounded by the block's `timeout` from now.
    fn ready(&mut self, member: &str) -> Result<(&mut Session, &Server, Instant), Fault> {
        let until = Instant::now() + self.server.timeout;
        if self.transfer != 0 {
            // The server is still in the middle of that transfer, so its next reply belongs to it.
            self.transfer = 0;
            self.session = None;
        }
        if self.session.as_ref().is_some_and(|session| session.broken) {
            self.session = None;
        }
        if self.session.is_none() {
            self.session = Some(Session::open(&self.server, until, member)?);
        }
        let Some(session) = self.session.as_mut() else {
            return Err(Fault::fatal(format!(
                "{member}: the FTP connection did not open"
            )));
        };
        session.set_deadline(until);
        Ok((session, &self.server, until))
    }

    /// `path` joined to `root`, as a command sends it.
    fn remote(&self, path: &str) -> String {
        remote(&self.server.root, path)
    }

    /// Ends the transfer `id` when it is still the open one. `keep` says whether the session is
    /// still in step with the server.
    fn end(&mut self, id: u64, keep: bool) {
        if self.transfer == id {
            self.transfer = 0;
            if !keep {
                self.session = None;
            }
        }
    }
}

/// `path` joined to `root`. A result starting with `-` gets `./` in front of it.
fn remote(root: &str, path: &str) -> String {
    let whole = match (root, path) {
        ("", path) => path.to_owned(),
        (root, "") => root.to_owned(),
        ("/", path) => format!("/{path}"),
        (root, path) => format!("{root}/{path}"),
    };
    if whole.starts_with('-') {
        format!("./{whole}")
    } else {
        whole
    }
}

/// The folder above `path` and `path`'s last part.
fn split_last(path: &str) -> (&str, &str) {
    path.rsplit_once('/').unwrap_or(("", path))
}

/// The backend of an `ftps` or `ftp` block.
pub(super) struct Ftp {
    control: Rc<RefCell<Control>>,
}

impl std::fmt::Debug for Ftp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Ftp").finish_non_exhaustive()
    }
}

impl Ftp {
    /// The connection the block `endpoint` describes, signed in.
    ///
    /// # Errors
    ///
    /// A catchable `RuntimeError` for a block with no `host`, and [`Session::open`]'s `IOError`s.
    pub(super) fn open(
        ctx: &Ctx,
        endpoint: &str,
        block: &FileTransferBlock,
        protocol: Protocol,
        member: &str,
    ) -> Result<Self, Fault> {
        let tls = match protocol {
            Protocol::Ftps(tls) => Some(tls),
            _ => None,
        };
        let Some(host) = block.host.clone() else {
            return Err(Fault::thrown(format!(
                "{member}: `[file_transfer.{endpoint}]` sets no `host`, so there is no server to \
                 connect to"
            )));
        };
        let timeout = nvs_config::file_transfer::timeout_for(
            endpoint,
            block,
            &std::collections::BTreeMap::new(),
        )
        .unwrap_or(nvs_config::defaults::FILE_TRANSFER_TIMEOUT);
        let until = Instant::now() + timeout;
        let lookup_until = ctx
            .off_core_deadline()
            .map_or(until, |wall| until.min(wall));
        // The operator wrote this host, so it is resolved with no address policy in front of it,
        // as an `[imap.<name>]` host is.
        let address = nvs_runtime::capability::resolve_host(&host, member, Some(lookup_until))
            .map(|address| SocketAddr::new(address, nvs_config::file_transfer::port_of(block)))
            .map_err(|_| {
                io(format!(
                    "{member} could not resolve {host}, which `[file_transfer.{endpoint}]` names"
                ))
            })?;
        let mut trust = nvs_db::sql::block_policy(&nvs_db::sql::BlockTls {
            ca_file: None,
            pin: block.tls_pin.as_ref(),
            verify_host: block.tls_verify_host,
            verify: block.tls_verify,
            min_version: block.tls_min_version.as_deref(),
        });
        trust.bundle = block.tls_ca_file.as_ref().map(std::path::PathBuf::from);
        let server = Server {
            name: endpoint.to_owned(),
            host,
            address,
            tls,
            trust,
            user: block.user.clone().unwrap_or_else(|| "anonymous".to_owned()),
            password: block
                .password
                .clone()
                .unwrap_or_else(|| ANONYMOUS_PASSWORD.to_owned()),
            root: root_of(block.root.as_deref().unwrap_or_default()),
            timeout,
        };
        Self::over(server, member)
    }

    /// The connection to `server`, signed in.
    pub(super) fn over(server: Server, member: &str) -> Result<Self, Fault> {
        for (key, text) in [
            ("user", &server.user),
            ("password", &server.password),
            ("root", &server.root),
        ] {
            if text.contains(['\r', '\n', '\0']) {
                return Err(Fault::thrown(format!(
                    "{member}: `[file_transfer.{}] {key}` has a NUL, CR or LF character, which \
                     would end an FTP command",
                    server.name
                )));
            }
        }
        let mut control = Control {
            server,
            session: None,
            transfer: 0,
            transfers: 0,
        };
        control.ready(member)?;
        Ok(Self {
            control: Rc::new(RefCell::new(control)),
        })
    }

    /// Runs `run` over the ready session.
    fn with<R>(
        &self,
        member: &str,
        run: impl FnOnce(&mut Session, &Server, Instant, &dyn Fn(&str) -> String) -> Result<R, Fault>,
    ) -> Result<R, Fault> {
        let mut control = self.control.borrow_mut();
        let root = control.server.root.clone();
        let (session, server, until) = control.ready(member)?;
        run(session, server, until, &|path| remote(&root, path))
    }

    /// Begins a transfer of `path` with `verb`, from `offset`: the data connection and the
    /// transfer's number.
    fn begin(
        &self,
        verb: &str,
        path: &str,
        offset: u64,
        member: &str,
    ) -> Result<(Wire, u64), Fault> {
        let mut control = self.control.borrow_mut();
        let command = format!("{verb} {}", control.remote(path));
        let (session, server, until) = control.ready(member)?;
        let server = server.clone();
        let data = match session.transfer(&server, &command, offset, until, member)? {
            Ok(data) => data,
            Err(reply) if reply.code == 550 && verb == "RETR" => {
                return Err(io(format!(
                    "{member}: nothing exists at {}, or it is not a file: {} {}",
                    super::shown(path),
                    reply.code,
                    reply.text()
                )));
            }
            Err(reply) => return Err(refused(verb, path, &reply, member)),
        };
        control.transfers += 1;
        control.transfer = control.transfers;
        Ok((data, control.transfers))
    }
}

/// `root` without a trailing `/`, but `/` itself kept.
fn root_of(root: &str) -> String {
    let trimmed = root.trim_end_matches('/');
    if trimmed.is_empty() && root.starts_with('/') {
        "/".to_owned()
    } else {
        trimmed.to_owned()
    }
}

impl Ftp {
    /// The listing of `folder`, `None` when the server refused it.
    ///
    /// Each line is read into its item as it arrives, so no line is kept. Past the request's memory
    /// limit the fault is the limit's `FATAL`.
    fn listing(&self, ctx: &Ctx, folder: &str, member: &str) -> Result<Option<Vec<Item>>, Fault> {
        self.with(member, |session, server, until, remote| {
            let target = remote(folder);
            let verb = if session.features.mlst {
                "MLSD"
            } else {
                "LIST"
            };
            let command = if target.is_empty() {
                verb.to_owned()
            } else {
                format!("{verb} {target}")
            };
            let mut read = list::Listing::default();
            let (mlst, now) = (session.features.mlst, SystemTime::now());
            let listed = session.listed(server, &command, folder, until, member, |line| {
                // A byte that is not UTF-8 is three bytes in a name.
                super::room_for_item(&read.items, line.len().saturating_mul(3), member)?;
                if mlst {
                    read.items.extend(list::fact_line(line));
                } else {
                    read.line(line, now);
                }
                Ok(())
            })?;
            match listed {
                Ok(()) => Ok(Some(read.items)),
                Err(reply) if reply.code == 550 || reply.code == 450 => Ok(None),
                Err(reply) => Err(refused(verb, folder, &reply, member)),
            }
        })
        .map_err(|fault| ctx.memory_breach().unwrap_or(fault))
    }
}

impl Transport for Ftp {
    /// No download or upload holds the control connection, no data connection is open, no reply
    /// byte is unread, and the session did not fail.
    fn is_poolable(&self) -> bool {
        Rc::strong_count(&self.control) == 1
            && self.control.try_borrow().is_ok_and(|control| {
                control.transfer == 0
                    && control
                        .session
                        .as_ref()
                        .is_some_and(|session| !session.broken && session.lines.held.is_empty())
            })
    }

    /// `TYPE I` again, over the kept session, never a new one.
    fn reset(&mut self, ctx: &mut Ctx, member: &str) -> Result<(), Fault> {
        let mut control = self.control.borrow_mut();
        let until = Instant::now() + control.server.timeout;
        let until = ctx
            .off_core_deadline()
            .map_or(until, |wall| until.min(wall));
        let Some(session) = control.session.as_mut().filter(|session| !session.broken) else {
            return Err(io(format!("{member}: the kept FTP connection is closed")));
        };
        session.set_deadline(until);
        session.expect("TYPE I", "", &[200], member).map(drop)
    }

    fn list(&mut self, ctx: &mut Ctx, folder: &str, member: &str) -> Result<Vec<Item>, Fault> {
        self.listing(ctx, folder, member)?.ok_or_else(|| {
            io(format!(
                "{member}: the folder {} does not exist on the server",
                super::shown(folder)
            ))
        })
    }

    fn stat(&mut self, ctx: &mut Ctx, path: &str, member: &str) -> Result<Option<Item>, Fault> {
        let (folder, name) = split_last(path);
        if path.is_empty() {
            return Ok(Some(Item {
                name: String::new(),
                kind: Kind::Directory,
                size: None,
                modified: None,
                permissions: None,
            }));
        }
        let features = self.with(member, |session, _, _, _| Ok(session.features))?;
        if features.mlst {
            return self.with(member, |session, _, _, remote| {
                let reply = session.command(&format!("MLST {}", remote(path)), member)?;
                match reply.code {
                    250 => Ok(reply
                        .lines
                        .iter()
                        .skip(1)
                        .find(|line| line.starts_with(' '))
                        .and_then(|line| list::fact_line(line.as_bytes()))
                        .map(|mut item| {
                            name.clone_into(&mut item.name);
                            item
                        })),
                    450 | 550 => Ok(None),
                    _ => Err(refused("MLST", path, &reply, member)),
                }
            });
        }
        let Some(items) = self.listing(ctx, folder, member)? else {
            return Ok(None);
        };
        let Some(mut item) = items.into_iter().find(|item| item.name == name) else {
            return Ok(None);
        };
        if item.kind == Kind::File && (features.size || features.mdtm) {
            self.with(member, |session, _, _, remote| {
                let target = remote(path);
                if features.size {
                    let reply = session.command(&format!("SIZE {target}"), member)?;
                    if reply.code == 213 {
                        item.size = reply.text().trim().parse().ok().or(item.size);
                    }
                }
                if features.mdtm {
                    let reply = session.command(&format!("MDTM {target}"), member)?;
                    if reply.code == 213 {
                        item.modified = list::timestamp(reply.text().trim()).or(item.modified);
                    }
                }
                Ok(())
            })?;
        }
        Ok(Some(item))
    }

    fn read_from(
        &mut self,
        _ctx: &mut Ctx,
        path: &str,
        offset: u64,
        member: &str,
    ) -> Result<Box<dyn Download>, Fault> {
        let (data, id) = self.begin("RETR", path, offset, member)?;
        Ok(Box::new(FtpDownload {
            control: Rc::clone(&self.control),
            id,
            data: Some(data),
            ended: false,
            path: path.to_owned(),
        }))
    }

    fn write_to(
        &mut self,
        _ctx: &mut Ctx,
        path: &str,
        mode: WriteMode,
        member: &str,
    ) -> Result<Box<dyn Upload>, Fault> {
        let verb = match mode {
            WriteMode::New | WriteMode::Replace => "STOR",
            WriteMode::Append => "APPE",
        };
        let (data, id) = self.begin(verb, path, 0, member)?;
        Ok(Box::new(FtpUpload {
            control: Rc::clone(&self.control),
            id,
            data: Some(data),
            path: path.to_owned(),
        }))
    }

    fn rename(&mut self, ctx: &mut Ctx, from: &str, to: &str, member: &str) -> Result<(), Fault> {
        let rename = |ftp: &Self| {
            ftp.with(member, |session, _, _, remote| {
                session.expect(&format!("RNFR {}", remote(from)), from, &[350], member)?;
                let reply = session.command(&format!("RNTO {}", remote(to)), member)?;
                Ok(if reply.ok() { None } else { Some(reply) })
            })
        };
        let Some(first) = rename(self)? else {
            return Ok(());
        };
        // A server on Windows does not rename over a file, so the file at `to` is removed first.
        if self
            .stat(ctx, to, member)?
            .is_some_and(|item| item.kind == Kind::File)
        {
            self.remove(ctx, to, member)?;
            if rename(self)?.is_none() {
                return Ok(());
            }
        }
        Err(refused("RNTO", to, &first, member))
    }

    fn remove(&mut self, _ctx: &mut Ctx, path: &str, member: &str) -> Result<(), Fault> {
        self.with(member, |session, _, _, remote| {
            session.expect(&format!("DELE {}", remote(path)), path, &[250], member)?;
            Ok(())
        })
    }

    fn make_directory(&mut self, ctx: &mut Ctx, path: &str, member: &str) -> Result<(), Fault> {
        let made = |ftp: &Self, at: &str| {
            ftp.with(member, |session, _, _, remote| {
                session.command(&format!("MKD {}", remote(at)), member)
            })
        };
        // One round trip where every folder above it exists.
        if made(self, path)?.code == 257 {
            return Ok(());
        }
        let mut at = String::new();
        for part in path.split('/') {
            at = joined(&at, part);
            let reply = made(self, &at)?;
            if reply.code == 257 {
                continue;
            }
            // A folder that is there already is what was asked for.
            if self
                .stat(ctx, &at, member)?
                .is_some_and(|item| item.kind == Kind::Directory)
            {
                continue;
            }
            return Err(refused("MKD", &at, &reply, member));
        }
        Ok(())
    }

    fn remove_directory(&mut self, _ctx: &mut Ctx, path: &str, member: &str) -> Result<(), Fault> {
        self.with(member, |session, _, _, remote| {
            session.expect(&format!("RMD {}", remote(path)), path, &[250], member)?;
            Ok(())
        })
    }

    fn set_permissions(
        &mut self,
        _ctx: &mut Ctx,
        path: &str,
        mode: u32,
        member: &str,
    ) -> Result<(), Fault> {
        self.with(member, |session, _, _, remote| {
            let reply = session.command(
                &format!("SITE CHMOD {:o} {}", mode & 0o7777, remote(path)),
                member,
            )?;
            if reply.ok() {
                Ok(())
            } else if matches!(reply.code, 500 | 502 | 504) {
                Err(io(format!(
                    "{member}: the server does not support `SITE CHMOD`, so it cannot set \
                     permissions: {} {}",
                    reply.code,
                    reply.text()
                )))
            } else {
                Err(refused("SITE CHMOD", path, &reply, member))
            }
        })
    }

    fn set_modified(
        &mut self,
        _ctx: &mut Ctx,
        path: &str,
        at: SystemTime,
        member: &str,
    ) -> Result<(), Fault> {
        self.with(member, |session, _, _, remote| {
            if !session.features.mfmt {
                return Err(io(format!(
                    "{member}: the server does not support `MFMT`, so it cannot set the \
                     modified time of {}",
                    super::shown(path)
                )));
            }
            let command = format!("MFMT {} {}", list::written_time(at), remote(path));
            let reply = session.command(&command, member)?;
            if reply.ok() {
                Ok(())
            } else {
                Err(refused("MFMT", path, &reply, member))
            }
        })
    }
}

/// One `RETR` whose data connection is open.
struct FtpDownload {
    control: Rc<RefCell<Control>>,
    /// The transfer's number in [`Control::transfer`].
    id: u64,
    /// The data connection, `None` once the transfer ended.
    data: Option<Wire>,
    /// Set when the data connection reached its end with bytes still to give.
    ended: bool,
    path: String,
}

impl std::fmt::Debug for FtpDownload {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FtpDownload")
            .field("id", &self.id)
            .field("path", &self.path)
            .finish_non_exhaustive()
    }
}

/// The `IOError` of a transfer that another call on its connection ended.
fn overtaken(path: &str, member: &str) -> Fault {
    io(format!(
        "{member}: another call on this connection ended the transfer of {}. Read a download to \
         its end before the next call, or open a second connection.",
        super::shown(path)
    ))
}

impl Download for FtpDownload {
    fn next(&mut self, _ctx: &mut Ctx, member: &str) -> Result<Option<Vec<u8>>, Fault> {
        let mut control = self.control.borrow_mut();
        let Some(data) = self.data.as_mut() else {
            return Ok(None);
        };
        if control.transfer != self.id {
            return Err(overtaken(&self.path, member));
        }
        let until = Instant::now() + control.server.timeout;
        data.set_deadline(until);
        let mut chunk = vec![0_u8; CHUNK];
        let mut filled = 0;
        while !self.ended && filled < CHUNK {
            match data.read(&mut chunk[filled..]) {
                Ok(0) => self.ended = true,
                Ok(read) => filled += read,
                Err(err) if err.kind() == std::io::ErrorKind::Interrupted => {}
                Err(err) => {
                    let refusal = control.session.as_mut().and_then(|session| {
                        session.set_deadline(until);
                        session.refusal_behind(&err, &self.path, member)
                    });
                    control.end(self.id, false);
                    return Err(refusal.unwrap_or_else(|| {
                        io(format!(
                            "{member}: reading {} failed: {err}",
                            super::shown(&self.path)
                        ))
                    }));
                }
            }
        }
        if filled > 0 {
            chunk.truncate(filled);
            return Ok(Some(chunk));
        }
        self.data = None;
        control.end(self.id, true);
        let Some(session) = control.session.as_mut() else {
            return Err(overtaken(&self.path, member));
        };
        session.set_deadline(until);
        session.finished(&self.path, member)?;
        Ok(None)
    }
}

impl Drop for FtpDownload {
    /// A download dropped before its end leaves the server mid-transfer, so the control
    /// connection is closed, and the next call opens a new one.
    fn drop(&mut self) {
        if self.data.is_some()
            && let Ok(mut control) = self.control.try_borrow_mut()
        {
            control.end(self.id, false);
        }
    }
}

/// One `STOR` or `APPE` whose data connection is open.
struct FtpUpload {
    control: Rc<RefCell<Control>>,
    id: u64,
    data: Option<Wire>,
    path: String,
}

impl Upload for FtpUpload {
    fn write(&mut self, _ctx: &mut Ctx, bytes: &[u8], member: &str) -> Result<(), Fault> {
        let mut control = self.control.borrow_mut();
        let Some(data) = self.data.as_mut() else {
            return Err(overtaken(&self.path, member));
        };
        if control.transfer != self.id {
            return Err(overtaken(&self.path, member));
        }
        data.set_deadline(Instant::now() + control.server.timeout);
        if let Err(err) = data.write_all(bytes) {
            self.data = None;
            control.end(self.id, false);
            return Err(io(format!(
                "{member}: writing {} failed: {err}",
                super::shown(&self.path)
            )));
        }
        Ok(())
    }

    fn finish(mut self: Box<Self>, _ctx: &mut Ctx, member: &str) -> Result<(), Fault> {
        let control = Rc::clone(&self.control);
        let mut control = control.borrow_mut();
        let Some(mut data) = self.data.take() else {
            return Err(overtaken(&self.path, member));
        };
        if control.transfer != self.id {
            return Err(overtaken(&self.path, member));
        }
        let until = Instant::now() + control.server.timeout;
        data.set_deadline(until);
        let closed = match &mut data {
            Wire::Plain(_) => Ok(()),
            // `close_notify` says every byte was sent. Reading to the end then reads the
            // server's own `close_notify` and the session tickets the next data connection needs.
            Wire::Secured(secured) => secured.close_notify().and_then(|()| drain(secured)),
        };
        drop(data);
        if let Err(err) = closed {
            control.end(self.id, false);
            return Err(io(format!(
                "{member}: ending the upload of {} failed: {err}",
                super::shown(&self.path)
            )));
        }
        control.end(self.id, true);
        let Some(session) = control.session.as_mut() else {
            return Err(overtaken(&self.path, member));
        };
        session.set_deadline(until);
        session.finished(&self.path, member)
    }
}

impl Drop for FtpUpload {
    /// An upload dropped before its end, as [`FtpDownload`]'s drop.
    fn drop(&mut self) {
        if self.data.is_some()
            && let Ok(mut control) = self.control.try_borrow_mut()
        {
            control.end(self.id, false);
        }
    }
}

/// Reads `stream` to its end and keeps nothing: at most [`CHUNK`] bytes, since a server sends
/// nothing on an upload's data connection. So an end with no `close_notify` loses nothing here.
fn drain(stream: &mut NvsTls) -> std::io::Result<()> {
    let mut buffer = [0_u8; 4096];
    let mut total = 0;
    loop {
        match stream.read(&mut buffer) {
            Ok(0) => return Ok(()),
            Err(err) if err.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(()),
            Ok(read) => {
                total += read;
                if total > CHUNK {
                    return Ok(());
                }
            }
            Err(err) if err.kind() == std::io::ErrorKind::Interrupted => {}
            Err(err) => return Err(err),
        }
    }
}
