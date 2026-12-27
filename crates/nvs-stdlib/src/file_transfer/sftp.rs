//! The backend of an `sftp` block: one SSH connection running the `sftp` subsystem, driven over
//! the host's parking stream (`rule:core-classes/file-transfer`, its client
//! `rule:core-classes/ssh-client`).
//!
//! **The connection.** [`nvs_ssh::Client`] is sans-I/O: this file writes its output to an
//! [`NvsTcp`] and feeds it what the socket reads, so every wait parks on the runtime's own
//! reactor. The host key is checked against the block's `host_key` fingerprints, or against the
//! keys `known_hosts_file` names for the host, read again for each new connection so a removed
//! line takes effect at once. The sign-in uses the block's `key_file`, `password` or both.
//! `SSH_FXP_INIT` is queued with the client, so it goes out as soon as the subsystem opens.
//!
//! **Paths.** A judged path is joined to `root` on the client and sent whole. With no `root`, a
//! path is relative to the folder the sign-in starts in, as the server resolves it. A listing
//! leaves out `.` and `..`, and `metadata` reads a link itself (`SSH_FXP_LSTAT`), never its target.
//!
//! **Pipelining.** A download keeps up to [`DEPTH`] reads of [`READ_LENGTH`] bytes in flight, and
//! an upload as many writes, as OpenSSH's `sftp` does. So a transfer waits for one round trip per
//! [`DEPTH`] requests, not one per request. [`Wire::waits`] counts those waits: a wait counts
//! when the reply it waits for belongs to a request sent after the previous counted wait began.
//! The count is the length of the chain of round trips, whatever the network does with the bytes.
//! A short read ends the requests after it, and reading goes on from where it stopped.
//!
//! **Calls share the connection.** SFTP runs many requests on one connection at once, so a call
//! made while a download is being read does not end it. A download or upload dropped before its
//! end sends `SSH_FXP_CLOSE` for its handle, and the replies still on their way are read and
//! thrown away. A connection whose socket or protocol failed is opened again by the next call, and
//! a transfer begun on the old one throws `IOError`.
//!
//! **`move`** uses `posix-rename@openssh.com` when the server offers it, which replaces the target.
//! Without it, `SSH_FXP_RENAME` is sent, and when that fails the target is removed and the rename
//! sent once more. `setModifiedAt` sets the access time to the same instant, because
//! `SSH_FXP_SETSTAT` sets both times together.
//!
//! **The request's deadline** is checked before each step of a transfer, and every wait ends at
//! the block's `timeout` after the step began, or at the request's wall deadline when that is
//! sooner.
//!
//! **What it spends:** per connection, one socket, the SSH client (its cipher state, at most one
//! unfinished packet and the channel's window of received data) and one read buffer of
//! [`READ_BUFFER`] bytes. A transfer adds its pipeline: up to [`DEPTH`] × [`READ_LENGTH`] bytes,
//! 2 MiB, in replies read and not yet taken, and one chunk of [`CHUNK`] bytes.
//! `the_memory_of_a_connection_and_a_transfer_is_bounded` measures both.

#[cfg(test)]
pub(super) mod tests;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::io::{Read, Write};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant, SystemTime};

use nvs_config::tree::FileTransferBlock;
use nvs_host::net::NvsTcp;
use nvs_runtime::{Ctx, Fault};
use nvs_ssh::sftp::{self, Attrs, READ_LENGTH, Reply, Request, status};
use nvs_ssh::{ChannelEvent, Client, Config, Credentials, HostKeys, PrivateKey};

use super::{CHUNK, Download, Item, Kind, Transport, Upload, WriteMode, io, joined};

/// The requests a transfer keeps in flight: 64, as OpenSSH's `sftp` does. With [`READ_LENGTH`]
/// that is 2 MiB, the channel's whole window.
pub(super) const DEPTH: usize = 64;

/// The bytes one socket read takes: 32 KiB, one channel packet.
const READ_BUFFER: usize = 32 << 10;

/// What a block said about its server, once [`Sftp::open`] read it.
#[derive(Clone)]
pub(super) struct Server {
    /// `<name>` in `[file_transfer.<name>]`, which a message names.
    pub(super) name: String,
    /// `host`, as written. A `known_hosts_file` is searched for it.
    pub(super) host: String,
    /// The address `host` resolved to, with the block's port.
    pub(super) address: SocketAddr,
    pub(super) user: String,
    pub(super) password: Option<String>,
    /// The private key file, read again for each new connection.
    pub(super) key_file: Option<PathBuf>,
    pub(super) key_passphrase: Option<String>,
    /// The `host_key` fingerprints.
    pub(super) pins: Vec<String>,
    pub(super) known_hosts_file: Option<PathBuf>,
    /// `root` without a trailing `/`, or empty for the folder the sign-in starts in.
    pub(super) root: String,
    /// How long one call may wait on the server.
    pub(super) timeout: Duration,
}

impl std::fmt::Debug for Server {
    /// The block and the host. No secret is printed.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Server")
            .field("name", &self.name)
            .field("host", &self.host)
            .field("address", &self.address)
            .finish_non_exhaustive()
    }
}

impl Server {
    /// The host keys a new connection accepts.
    fn host_keys(&self, member: &str) -> Result<HostKeys, Fault> {
        let Some(path) = &self.known_hosts_file else {
            return Ok(HostKeys {
                fingerprints: self.pins.clone(),
                ..HostKeys::default()
            });
        };
        use nvs_config::file_transfer::{KnownHostsError, known_hosts_in_file};
        let found = known_hosts_in_file(path, &self.host, self.address.port()).map_err(|why| {
            io(match why {
                KnownHostsError::Unreadable(why) => format!(
                    "{member} could not read `[file_transfer.{}] known_hosts_file`: {why}",
                    self.name
                ),
                KnownHostsError::Invalid(why) => format!(
                    "{member}: `[file_transfer.{}] known_hosts_file`: {why}",
                    self.name
                ),
            })
        })?;
        Ok(HostKeys {
            fingerprints: Vec::new(),
            keys: found.keys.into_iter().map(|key| key.blob).collect(),
            revoked: found.revoked.into_iter().map(|key| key.blob).collect(),
        })
    }

    /// The credentials a new connection signs in with.
    fn credentials(&self, member: &str) -> Result<Credentials, Fault> {
        let key = match &self.key_file {
            None => None,
            Some(path) => {
                let text = nvs_config::file_transfer::key_file_bytes(path).map_err(|why| {
                    io(format!(
                        "{member} could not read `[file_transfer.{}] key_file`: {why}",
                        self.name
                    ))
                })?;
                let passphrase = self.key_passphrase.as_deref().map(str::as_bytes);
                Some(PrivateKey::from_file(&text, passphrase).map_err(|why| {
                    io(format!(
                        "{member}: `[file_transfer.{}] key_file` cannot be used: {why}",
                        self.name
                    ))
                })?)
            }
        };
        Ok(Credentials {
            user: self.user.clone(),
            password: self.password.clone(),
            key,
        })
    }
}

/// One signed-in SSH connection with its SFTP session.
struct Wire {
    socket: NvsTcp,
    client: Client,
    session: sftp::Session,
    /// For each request without a reply, the value of [`Wire::waits`] when it was sent.
    sent_in: HashMap<u32, u64>,
    /// Replies read that nobody took yet.
    arrived: HashMap<u32, Reply>,
    /// Requests whose replies are thrown away when they arrive.
    ignored: HashSet<u32>,
    /// The round trips waited for ([`Wire::wait`]).
    waits: u64,
    /// Set when the socket or the protocol failed: the next call opens a new connection.
    broken: bool,
    buffer: Box<[u8]>,
}

impl std::fmt::Debug for Wire {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Wire")
            .field("client", &self.client)
            .field("waits", &self.waits)
            .finish_non_exhaustive()
    }
}

impl Wire {
    /// The connection to `server`, signed in, with the subsystem's version exchange done.
    ///
    /// # Errors
    ///
    /// A catchable `IOError` for a socket that does not open, a host key that is not pinned, a
    /// sign-in the server refuses, and a server with no `sftp` subsystem.
    fn open(server: &Server, until: Instant, member: &str) -> Result<Self, Fault> {
        let host_keys = server.host_keys(member)?;
        let credentials = server.credentials(member)?;
        let budget = until.saturating_duration_since(Instant::now());
        let mut socket = NvsTcp::connect_timeout(server.address, budget).map_err(|why| {
            io(format!(
                "{member} could not reach {} at {}: {why}",
                server.host, server.address
            ))
        })?;
        socket.set_deadline(Some(until));
        let mut client = Client::new(Config::default(), host_keys, credentials);
        let session = sftp::Session::new();
        // The client keeps it until the subsystem runs.
        client
            .send(&session.init())
            .map_err(|why| ssh_failed(server, &why, member))?;
        let mut wire = Self {
            socket,
            client,
            session,
            sent_in: HashMap::new(),
            arrived: HashMap::new(),
            ignored: HashSet::new(),
            waits: 0,
            broken: false,
            buffer: vec![0_u8; READ_BUFFER].into_boxed_slice(),
        };
        while !wire.session.is_ready() {
            wire.read_once(member).map_err(|fault| match fault {
                Failure::Ssh(why) => ssh_failed(server, &why, member),
                Failure::Fault(fault) => fault,
            })?;
        }
        Ok(wire)
    }

    /// Writes what the client has to send.
    fn flush(&mut self, member: &str) -> Result<(), Fault> {
        while self.client.has_output() {
            let out = self.client.take_output();
            if let Err(why) = self.socket.write_all(&out) {
                self.broken = true;
                return Err(io(format!(
                    "{member}: sending to the SFTP server failed: {why}"
                )));
            }
        }
        Ok(())
    }

    /// Sends what waits, reads the socket once, and files every reply it held.
    fn read_once(&mut self, member: &str) -> Result<(), Failure> {
        self.flush(member)?;
        let read = loop {
            match self.socket.read(&mut self.buffer) {
                Err(err) if err.kind() == std::io::ErrorKind::Interrupted => {}
                other => break other,
            }
        };
        let read = match read {
            Ok(0) => {
                self.broken = true;
                return Err(Failure::Fault(io(format!(
                    "{member}: the SFTP server closed the connection"
                ))));
            }
            Ok(read) => read,
            Err(why) => {
                self.broken = true;
                return Err(Failure::Fault(io(format!(
                    "{member}: reading from the SFTP server failed: {why}"
                ))));
            }
        };
        let fed = self.client.feed(&self.buffer[..read]);
        // A failed `feed` queued `SSH_MSG_DISCONNECT`; the server may as well read it.
        if let Err(why) = fed {
            self.broken = true;
            let _ = self.flush(member);
            return Err(Failure::Ssh(why));
        }
        while let Some(event) = self.client.next_event() {
            match event {
                ChannelEvent::Open => {}
                ChannelEvent::Data(data) => {
                    if let Err(why) = self.session.feed(&data) {
                        self.broken = true;
                        self.client.close();
                        let _ = self.flush(member);
                        return Err(Failure::Ssh(why));
                    }
                }
                ChannelEvent::Eof | ChannelEvent::Closed => {
                    self.broken = true;
                    return Err(Failure::Fault(io(format!(
                        "{member}: the SFTP server ended the session"
                    ))));
                }
            }
        }
        while let Some((id, reply)) = self.session.next_reply() {
            self.sent_in.remove(&id);
            if !self.ignored.remove(&id) {
                self.arrived.insert(id, reply);
            }
        }
        Ok(())
    }

    /// Sends `request`, and gives the id its reply names. It goes out with the next flush.
    fn send(&mut self, request: &Request<'_>, member: &str) -> Result<u32, Fault> {
        let (id, bytes) = self.session.request(request);
        self.client.send(&bytes).map_err(|why| {
            self.broken = true;
            io(format!("{member}: the SFTP session failed: {why}"))
        })?;
        self.sent_in.insert(id, self.waits);
        Ok(id)
    }

    /// The reply to request `id`, read from the socket as it arrives.
    ///
    /// The server chooses the order of its replies, so every other one may arrive first and is kept
    /// until somebody takes it. Each read of the socket therefore asks the request's memory limit.
    ///
    /// # Errors
    ///
    /// The `FATAL` of that limit, which leaves the connection in step, and an `IOError` for a
    /// session that failed.
    fn wait(&mut self, id: u32, member: &str) -> Result<Reply, Fault> {
        if let Some(reply) = self.arrived.remove(&id) {
            return Ok(reply);
        }
        if self.sent_in.get(&id) == Some(&self.waits) {
            self.waits += 1;
        }
        loop {
            nvs_runtime::affordable(Some(READ_BUFFER), member)?;
            self.read_once(member).map_err(|failure| match failure {
                Failure::Ssh(why) => io(format!("{member}: the SFTP session failed: {why}")),
                Failure::Fault(fault) => fault,
            })?;
            if let Some(reply) = self.arrived.remove(&id) {
                return Ok(reply);
            }
        }
    }

    /// Sends `request` and waits for its reply: one round trip.
    fn call(&mut self, request: &Request<'_>, member: &str) -> Result<Reply, Fault> {
        let id = self.send(request, member)?;
        self.wait(id, member)
    }

    /// Throws away the reply to request `id`, now or when it arrives.
    fn forget(&mut self, id: u32) {
        if self.arrived.remove(&id).is_none() && self.sent_in.contains_key(&id) {
            self.ignored.insert(id);
        }
    }

    /// Sends what waits and reads every reply still on its way, then throws away every reply
    /// nobody took. A kept connection starts the next request with nothing of the last one.
    fn settle(&mut self, member: &str) -> Result<(), Fault> {
        while !self.sent_in.is_empty() {
            self.read_once(member).map_err(|failure| match failure {
                Failure::Ssh(why) => io(format!("{member}: the SFTP session failed: {why}")),
                Failure::Fault(fault) => fault,
            })?;
        }
        self.flush(member)?;
        self.arrived.clear();
        self.ignored.clear();
        Ok(())
    }

    /// Sends `SSH_FXP_CLOSE` for `handle` and throws its reply away.
    fn close_quietly(&mut self, handle: &[u8], member: &str) {
        if let Ok(id) = self.send(&Request::Close(handle), member) {
            self.forget(id);
        }
    }
}

/// Why [`Wire::read_once`] stopped: the SSH layer's own error, or a fault already worded.
enum Failure {
    Ssh(nvs_ssh::Error),
    Fault(Fault),
}

impl From<Fault> for Failure {
    fn from(fault: Fault) -> Self {
        Self::Fault(fault)
    }
}

/// The `IOError` of a connection that did not open, naming the key that would fix it.
fn ssh_failed(server: &Server, why: &nvs_ssh::Error, member: &str) -> Fault {
    let fix = match why {
        nvs_ssh::Error::HostKey(_) => format!(
            " Check `host_key` or `known_hosts_file` in `[file_transfer.{}]`.",
            server.name
        ),
        nvs_ssh::Error::Auth(_) => format!(
            " Check `user`, `password` and `key_file` in `[file_transfer.{}]`.",
            server.name
        ),
        _ => String::new(),
    };
    io(format!(
        "{member} could not open an SFTP session with {}: {why}.{fix}",
        server.host
    ))
}

/// The connection and what every transfer on it shares.
struct Link {
    server: Server,
    wire: Option<Wire>,
    /// How many connections were opened. A transfer keeps the number its handle belongs to.
    epoch: u64,
}

impl Link {
    /// The signed-in connection, opened again when it failed, with every wait bounded by the
    /// block's `timeout` from now, or by the request's wall deadline when that is sooner.
    fn ready(&mut self, ctx: &Ctx, member: &str) -> Result<&mut Wire, Fault> {
        let until = self.until(ctx);
        if self.wire.as_ref().is_some_and(|wire| wire.broken) {
            self.wire = None;
        }
        if self.wire.is_none() {
            self.wire = Some(Wire::open(&self.server, until, member)?);
            self.epoch += 1;
        }
        let Some(wire) = self.wire.as_mut() else {
            return Err(Fault::fatal(format!(
                "{member}: the SFTP connection did not open"
            )));
        };
        wire.socket.set_deadline(Some(until));
        Ok(wire)
    }

    /// The connection a transfer of `epoch` began on, with its deadline set.
    fn current(
        &mut self,
        ctx: &Ctx,
        epoch: u64,
        path: &str,
        member: &str,
    ) -> Result<&mut Wire, Fault> {
        let until = self.until(ctx);
        match self.wire.as_mut() {
            Some(wire) if self.epoch == epoch && !wire.broken => {
                wire.socket.set_deadline(Some(until));
                Ok(wire)
            }
            _ => Err(io(format!(
                "{member}: the SFTP connection failed during the transfer of {}",
                super::shown(path)
            ))),
        }
    }

    fn until(&self, ctx: &Ctx) -> Instant {
        let until = Instant::now() + self.server.timeout;
        ctx.off_core_deadline()
            .map_or(until, |wall| until.min(wall))
    }

    /// `path` joined to `root`, as a request sends it.
    fn remote(&self, path: &str) -> Vec<u8> {
        remote(&self.server.root, path).into_bytes()
    }
}

/// `path` joined to `root`; `.` for the sign-in folder itself.
fn remote(root: &str, path: &str) -> String {
    match (root, path) {
        ("", "") => ".".to_owned(),
        ("", path) => path.to_owned(),
        (root, "") => root.to_owned(),
        ("/", path) => format!("/{path}"),
        (root, path) => format!("{root}/{path}"),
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

/// Fails the request unless the request's deadline is still ahead.
fn poll_deadline(ctx: &mut Ctx) -> Result<(), Fault> {
    if ctx.deadline_expired() {
        return Err(ctx.wall_time_breach());
    }
    Ok(())
}

/// The fault of a reply that is not what `verb` on `path` needed.
fn refused(verb: &str, path: &str, reply: &Reply, member: &str) -> Fault {
    match reply {
        Reply::Status { code, .. } if *code == status::NO_SUCH_FILE => io(format!(
            "{member}: nothing exists at {}",
            super::shown(path)
        )),
        Reply::Status { code, message } if *code == status::OP_UNSUPPORTED => io(format!(
            "{member}: the SFTP server does not support `{verb}`: {}",
            nvs_runtime::server_text(message)
        )),
        Reply::Status { code, message } => io(format!(
            "{member}: the SFTP server refused `{verb}` on {}: {} (status {code})",
            super::shown(path),
            nvs_runtime::server_text(message)
        )),
        other => io(format!(
            "{member}: the SFTP server answered `{verb}` on {} with an unexpected reply: {}",
            super::shown(path),
            reply_kind(other)
        )),
    }
}

fn reply_kind(reply: &Reply) -> &'static str {
    match reply {
        Reply::Status { .. } => "a status",
        Reply::Handle(_) => "a handle",
        Reply::Data(_) => "data",
        Reply::Name(_) => "names",
        Reply::Attrs(_) => "attributes",
        Reply::Extended(_) => "an extension's reply",
    }
}

/// `Ok` for a reply of status `OK`, else [`refused`]'s fault.
fn expect_ok(verb: &str, path: &str, reply: &Reply, member: &str) -> Result<(), Fault> {
    match reply {
        Reply::Status { code, .. } if *code == status::OK => Ok(()),
        other => Err(refused(verb, path, other, member)),
    }
}

/// The [`Item`] of `name` with `attrs`.
fn item_of(name: String, attrs: &Attrs) -> Item {
    let kind = match attrs.kind() {
        Some(sftp::TYPE_FILE) => Kind::File,
        Some(sftp::TYPE_DIRECTORY) => Kind::Directory,
        Some(sftp::TYPE_LINK) => Kind::Link,
        Some(_) => Kind::Other,
        // A server that sends no permissions says nothing about the type; a size says a file.
        None if attrs.size.is_some() => Kind::File,
        None => Kind::Other,
    };
    Item {
        name,
        kind,
        size: attrs.size,
        modified: attrs
            .times
            .map(|(_, mtime)| SystemTime::UNIX_EPOCH + Duration::from_secs(u64::from(mtime))),
        permissions: attrs.permissions.map(|mode| mode & 0o7777),
    }
}

/// The backend of an `sftp` block.
pub(super) struct Sftp {
    link: Rc<RefCell<Link>>,
}

impl std::fmt::Debug for Sftp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Sftp").finish_non_exhaustive()
    }
}

impl Sftp {
    /// The connection the block `endpoint` describes, signed in.
    ///
    /// # Errors
    ///
    /// A catchable `RuntimeError` for a block with no `host` or `user`, and [`Wire::open`]'s
    /// `IOError`s.
    pub(super) fn open(
        ctx: &Ctx,
        endpoint: &str,
        block: &FileTransferBlock,
        member: &str,
    ) -> Result<Self, Fault> {
        let missing = |key: &str| {
            Fault::thrown(format!(
                "{member}: `[file_transfer.{endpoint}]` sets no `{key}`, so there is no SFTP \
                 server to sign in to"
            ))
        };
        let host = block.host.clone().ok_or_else(|| missing("host"))?;
        let user = block.user.clone().ok_or_else(|| missing("user"))?;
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
        let server = Server {
            name: endpoint.to_owned(),
            host,
            address,
            user,
            password: block.password.clone(),
            key_file: block.key_file.as_ref().map(PathBuf::from),
            key_passphrase: block.key_passphrase.clone(),
            pins: nvs_config::file_transfer::host_keys_of(block)
                .into_iter()
                .map(str::to_owned)
                .collect(),
            known_hosts_file: block.known_hosts_file.as_ref().map(PathBuf::from),
            root: root_of(block.root.as_deref().unwrap_or_default()),
            timeout,
        };
        Self::over(ctx, server, member)
    }

    /// The connection to `server`, signed in.
    pub(super) fn over(ctx: &Ctx, server: Server, member: &str) -> Result<Self, Fault> {
        let mut link = Link {
            server,
            wire: None,
            epoch: 0,
        };
        link.ready(ctx, member)?;
        Ok(Self {
            link: Rc::new(RefCell::new(link)),
        })
    }

    /// The round trips this connection waited for, for the tests' counts.
    #[cfg(test)]
    fn waits(&self) -> u64 {
        self.link
            .borrow()
            .wire
            .as_ref()
            .map_or(0, |wire| wire.waits)
    }

    /// Runs `run` over the ready connection, with `remote` joining a path to the root.
    fn with<R>(
        &self,
        ctx: &Ctx,
        member: &str,
        run: impl FnOnce(&mut Wire, &dyn Fn(&str) -> Vec<u8>) -> Result<R, Fault>,
    ) -> Result<R, Fault> {
        let mut link = self.link.borrow_mut();
        let root = link.server.root.clone();
        let wire = link.ready(ctx, member)?;
        run(wire, &|path| remote(&root, path).into_bytes())
    }

    /// Opens `path` with `flags`: its handle, and the connection's number.
    fn open_file(
        &self,
        ctx: &Ctx,
        path: &str,
        flags: u32,
        member: &str,
    ) -> Result<(Vec<u8>, u64), Fault> {
        let mut link = self.link.borrow_mut();
        let target = link.remote(path);
        let wire = link.ready(ctx, member)?;
        let reply = wire.call(
            &Request::Open {
                path: &target,
                flags,
                attrs: Attrs::default(),
            },
            member,
        )?;
        let Reply::Handle(handle) = reply else {
            return Err(refused("SSH_FXP_OPEN", path, &reply, member));
        };
        Ok((handle, link.epoch))
    }

    /// A rename of `from` to `to`, by `SSH_FXP_RENAME`: the reply.
    fn plain_rename(&self, ctx: &Ctx, from: &str, to: &str, member: &str) -> Result<Reply, Fault> {
        self.with(ctx, member, |wire, remote| {
            wire.call(
                &Request::Rename {
                    from: &remote(from),
                    to: &remote(to),
                },
                member,
            )
        })
    }
}

impl Transport for Sftp {
    /// No download or upload holds the connection, every request without a reply is one whose
    /// reply is thrown away (a `CLOSE`), and the connection did not fail. A release does no I/O,
    /// so [`Self::reset`] reads those replies.
    fn is_poolable(&self) -> bool {
        Rc::strong_count(&self.link) == 1
            && self.link.try_borrow().is_ok_and(|link| {
                link.wire.as_ref().is_some_and(|wire| {
                    !wire.broken && wire.sent_in.keys().all(|id| wire.ignored.contains(id))
                })
            })
    }

    /// Reads the replies the last request threw away ([`Wire::settle`]), then sends
    /// `SSH_FXP_STAT` of `.` over the kept connection, never a new one. Any reply shows the
    /// connection is open and in step.
    fn reset(&mut self, ctx: &mut Ctx, member: &str) -> Result<(), Fault> {
        let mut link = self.link.borrow_mut();
        let until = link.until(ctx);
        let Some(wire) = link.wire.as_mut().filter(|wire| !wire.broken) else {
            return Err(io(format!("{member}: the kept SFTP connection is closed")));
        };
        wire.socket.set_deadline(Some(until));
        wire.settle(member)?;
        wire.call(&Request::Stat(b"."), member).map(drop)
    }

    /// Each name is checked against the request's memory limit before it is kept
    /// ([`super::room_for_item`]). A listing stopped there closes its handle, and its fault is the
    /// limit's `FATAL`.
    fn list(&mut self, ctx: &mut Ctx, folder: &str, member: &str) -> Result<Vec<Item>, Fault> {
        self.with(ctx, member, |wire, remote| {
            let reply = wire.call(&Request::Opendir(&remote(folder)), member)?;
            let Reply::Handle(handle) = reply else {
                return Err(refused("SSH_FXP_OPENDIR", folder, &reply, member));
            };
            let mut items = Vec::new();
            let listed = loop {
                match wire.call(&Request::Readdir(&handle), member) {
                    Ok(Reply::Name(names)) => {
                        let kept = names
                            .iter()
                            .filter(|(name, _)| *name != b"." && *name != b"..")
                            .try_for_each(|(name, attrs)| {
                                // A byte that is no UTF-8 becomes three.
                                super::room_for_item(&items, name.len() * 3, member)?;
                                let text = String::from_utf8_lossy(name).into_owned();
                                items.push(item_of(text, &attrs));
                                Ok(())
                            });
                        if let Err(full) = kept {
                            break Err(full);
                        }
                    }
                    Ok(Reply::Status { code, .. }) if code == status::EOF => break Ok(()),
                    Ok(other) => break Err(refused("SSH_FXP_READDIR", folder, &other, member)),
                    Err(fault) => break Err(fault),
                }
            };
            wire.close_quietly(&handle, member);
            listed.map(|()| items)
        })
        .map_err(|fault| ctx.memory_breach().unwrap_or(fault))
    }

    fn stat(&mut self, ctx: &mut Ctx, path: &str, member: &str) -> Result<Option<Item>, Fault> {
        self.with(ctx, member, |wire, remote| {
            match wire.call(&Request::Lstat(&remote(path)), member)? {
                Reply::Attrs(attrs) => {
                    let name = path.rsplit('/').next().unwrap_or(path).to_owned();
                    Ok(Some(item_of(name, &attrs)))
                }
                Reply::Status { code, .. } if code == status::NO_SUCH_FILE => Ok(None),
                other => Err(refused("SSH_FXP_LSTAT", path, &other, member)),
            }
        })
    }

    fn read_from(
        &mut self,
        ctx: &mut Ctx,
        path: &str,
        offset: u64,
        member: &str,
    ) -> Result<Box<dyn Download>, Fault> {
        let (handle, epoch) = self.open_file(ctx, path, sftp::open::READ, member)?;
        Ok(Box::new(SftpDownload {
            link: Rc::clone(&self.link),
            epoch,
            handle: Some(handle),
            path: path.to_owned(),
            next_offset: offset,
            in_flight: VecDeque::new(),
            ended: false,
        }))
    }

    fn write_to(
        &mut self,
        ctx: &mut Ctx,
        path: &str,
        mode: WriteMode,
        member: &str,
    ) -> Result<Box<dyn Upload>, Fault> {
        use sftp::open::{APPEND, CREATE, EXCLUSIVE, TRUNCATE, WRITE};
        let flags = match mode {
            WriteMode::New => WRITE | CREATE | EXCLUSIVE,
            WriteMode::Replace => WRITE | CREATE | TRUNCATE,
            WriteMode::Append => WRITE | CREATE | APPEND,
        };
        let (handle, epoch) = self.open_file(ctx, path, flags, member)?;
        // Some servers ignore `APPEND`, so each write names the end of the file as its offset.
        let offset = if mode == WriteMode::Append {
            let mut link = self.link.borrow_mut();
            let wire = link.current(ctx, epoch, path, member)?;
            match wire.call(&Request::Fstat(&handle), member)? {
                Reply::Attrs(Attrs {
                    size: Some(size), ..
                }) => size,
                other => {
                    wire.close_quietly(&handle, member);
                    return Err(refused("SSH_FXP_FSTAT", path, &other, member));
                }
            }
        } else {
            0
        };
        Ok(Box::new(SftpUpload {
            link: Rc::clone(&self.link),
            epoch,
            handle: Some(handle),
            path: path.to_owned(),
            offset,
            in_flight: VecDeque::new(),
        }))
    }

    fn rename(&mut self, ctx: &mut Ctx, from: &str, to: &str, member: &str) -> Result<(), Fault> {
        let posix = self.with(ctx, member, |wire, remote| {
            if !wire.session.has_extension(sftp::POSIX_RENAME) {
                return Ok(None);
            }
            let reply = wire.call(
                &Request::PosixRename {
                    from: &remote(from),
                    to: &remote(to),
                },
                member,
            )?;
            Ok(Some(reply))
        })?;
        if let Some(reply) = posix {
            return expect_ok(sftp::POSIX_RENAME, from, &reply, member);
        }
        let first = self.plain_rename(ctx, from, to, member)?;
        if expect_ok("SSH_FXP_RENAME", from, &first, member).is_ok() {
            return Ok(());
        }
        // SFTP version 3 does not rename over a file, so the file at `to` is removed first.
        if self
            .stat(ctx, to, member)?
            .is_some_and(|item| item.kind == Kind::File)
        {
            self.remove(ctx, to, member)?;
            let second = self.plain_rename(ctx, from, to, member)?;
            return expect_ok("SSH_FXP_RENAME", from, &second, member);
        }
        Err(refused("SSH_FXP_RENAME", from, &first, member))
    }

    fn remove(&mut self, ctx: &mut Ctx, path: &str, member: &str) -> Result<(), Fault> {
        self.with(ctx, member, |wire, remote| {
            let reply = wire.call(&Request::Remove(&remote(path)), member)?;
            expect_ok("SSH_FXP_REMOVE", path, &reply, member)
        })
    }

    fn make_directory(&mut self, ctx: &mut Ctx, path: &str, member: &str) -> Result<(), Fault> {
        let made = |sftp: &Self, ctx: &Ctx, at: &str| {
            sftp.with(ctx, member, |wire, remote| {
                wire.call(&Request::Mkdir(&remote(at)), member)
            })
        };
        let is_ok =
            |reply: &Reply| matches!(reply, Reply::Status { code, .. } if *code == status::OK);
        // One round trip where every folder above it exists.
        if is_ok(&made(self, ctx, path)?) {
            return Ok(());
        }
        let mut at = String::new();
        for part in path.split('/') {
            at = joined(&at, part);
            let reply = made(self, ctx, &at)?;
            if is_ok(&reply) {
                continue;
            }
            // A folder that is there already is what was asked for.
            if self
                .stat(ctx, &at, member)?
                .is_some_and(|item| item.kind == Kind::Directory)
            {
                continue;
            }
            return Err(refused("SSH_FXP_MKDIR", &at, &reply, member));
        }
        Ok(())
    }

    fn remove_directory(&mut self, ctx: &mut Ctx, path: &str, member: &str) -> Result<(), Fault> {
        self.with(ctx, member, |wire, remote| {
            let reply = wire.call(&Request::Rmdir(&remote(path)), member)?;
            expect_ok("SSH_FXP_RMDIR", path, &reply, member)
        })
    }

    fn set_permissions(
        &mut self,
        ctx: &mut Ctx,
        path: &str,
        mode: u32,
        member: &str,
    ) -> Result<(), Fault> {
        self.with(ctx, member, |wire, remote| {
            let attrs = Attrs {
                permissions: Some(mode & 0o7777),
                ..Attrs::default()
            };
            let reply = wire.call(
                &Request::Setstat {
                    path: &remote(path),
                    attrs,
                },
                member,
            )?;
            expect_ok("SSH_FXP_SETSTAT", path, &reply, member)
        })
    }

    fn set_modified(
        &mut self,
        ctx: &mut Ctx,
        path: &str,
        at: SystemTime,
        member: &str,
    ) -> Result<(), Fault> {
        let seconds = at
            .duration_since(SystemTime::UNIX_EPOCH)
            .ok()
            .and_then(|since| u32::try_from(since.as_secs()).ok())
            .ok_or_else(|| {
                io(format!(
                    "{member}: SFTP version 3 sets times from 1970 to 2106 only, in whole seconds"
                ))
            })?;
        self.with(ctx, member, |wire, remote| {
            let attrs = Attrs {
                times: Some((seconds, seconds)),
                ..Attrs::default()
            };
            let reply = wire.call(
                &Request::Setstat {
                    path: &remote(path),
                    attrs,
                },
                member,
            )?;
            expect_ok("SSH_FXP_SETSTAT", path, &reply, member)
        })
    }
}

/// One download: an open handle and the reads in flight on it.
struct SftpDownload {
    link: Rc<RefCell<Link>>,
    /// The connection the handle belongs to ([`Link::epoch`]).
    epoch: u64,
    /// `None` once the download ended and its handle was closed.
    handle: Option<Vec<u8>>,
    path: String,
    /// Where the next read request starts.
    next_offset: u64,
    /// The reads sent and not yet taken, oldest first: their ids and offsets.
    in_flight: VecDeque<(u32, u64)>,
    /// Set once the server said the file ends: no more reads are sent.
    ended: bool,
}

impl std::fmt::Debug for SftpDownload {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SftpDownload")
            .field("path", &self.path)
            .field("next_offset", &self.next_offset)
            .finish_non_exhaustive()
    }
}

impl SftpDownload {
    /// Closes the handle and throws away every reply still on its way.
    fn end(&mut self, wire: &mut Wire, member: &str) {
        for (id, _) in self.in_flight.drain(..) {
            wire.forget(id);
        }
        if let Some(handle) = self.handle.take() {
            wire.close_quietly(&handle, member);
        }
    }
}

impl Download for SftpDownload {
    fn next(&mut self, ctx: &mut Ctx, member: &str) -> Result<Option<Vec<u8>>, Fault> {
        if self.handle.is_none() {
            return Ok(None);
        }
        poll_deadline(ctx)?;
        let link = Rc::clone(&self.link);
        let mut link = link.borrow_mut();
        let wire = link.current(ctx, self.epoch, &self.path, member)?;
        let mut chunk = Vec::with_capacity(CHUNK);
        while chunk.len() < CHUNK {
            while !self.ended && self.in_flight.len() < DEPTH {
                let Some(handle) = self.handle.as_deref() else {
                    break;
                };
                let id = wire.send(
                    &Request::Read {
                        handle,
                        offset: self.next_offset,
                        length: READ_LENGTH,
                    },
                    member,
                )?;
                self.in_flight.push_back((id, self.next_offset));
                self.next_offset += u64::from(READ_LENGTH);
            }
            let Some((id, offset)) = self.in_flight.pop_front() else {
                break;
            };
            match wire.wait(id, member)? {
                Reply::Data(data) if data.len() <= READ_LENGTH as usize => {
                    let got = data.len();
                    chunk.extend_from_slice(&data);
                    if got < READ_LENGTH as usize {
                        // Every later read asked past what this one gave, so they are sent again.
                        for (later, _) in self.in_flight.drain(..) {
                            wire.forget(later);
                        }
                        self.next_offset = offset + u64::try_from(got).unwrap_or(u64::MAX);
                    }
                }
                Reply::Status { code, .. } if code == status::EOF => {
                    self.ended = true;
                    for (later, _) in self.in_flight.drain(..) {
                        wire.forget(later);
                    }
                    break;
                }
                Reply::Data(data) => {
                    wire.broken = true;
                    return Err(io(format!(
                        "{member}: the SFTP server sent {} bytes for a read of {READ_LENGTH}",
                        data.len()
                    )));
                }
                other => {
                    self.end(wire, member);
                    return Err(refused("SSH_FXP_READ", &self.path, &other, member));
                }
            }
        }
        if chunk.is_empty() {
            self.end(wire, member);
            wire.flush(member)?;
            return Ok(None);
        }
        Ok(Some(chunk))
    }
}

impl Drop for SftpDownload {
    /// A download dropped before its end closes its handle when the connection is still the one
    /// it began on. The close goes out with the connection's next request.
    fn drop(&mut self) {
        if self.handle.is_none() {
            return;
        }
        let link = Rc::clone(&self.link);
        let Ok(mut link) = link.try_borrow_mut() else {
            return;
        };
        let epoch = link.epoch;
        if let Some(wire) = link.wire.as_mut()
            && epoch == self.epoch
            && !wire.broken
        {
            self.end(wire, "SFTP");
        }
    }
}

/// One upload: an open handle and the writes in flight on it.
struct SftpUpload {
    link: Rc<RefCell<Link>>,
    epoch: u64,
    /// `None` once the upload ended.
    handle: Option<Vec<u8>>,
    path: String,
    /// Where the next write goes.
    offset: u64,
    /// The writes sent whose replies were not yet read, oldest first.
    in_flight: VecDeque<u32>,
}

impl SftpUpload {
    /// Reads the reply to the oldest write, which must be `OK`.
    fn settle_oldest(&mut self, wire: &mut Wire, member: &str) -> Result<(), Fault> {
        let Some(id) = self.in_flight.pop_front() else {
            return Ok(());
        };
        let reply = wire.wait(id, member)?;
        if let Err(fault) = expect_ok("SSH_FXP_WRITE", &self.path, &reply, member) {
            self.abandon(wire, member);
            return Err(fault);
        }
        Ok(())
    }

    /// Closes the handle and throws away every reply still on its way.
    fn abandon(&mut self, wire: &mut Wire, member: &str) {
        for id in self.in_flight.drain(..) {
            wire.forget(id);
        }
        if let Some(handle) = self.handle.take() {
            wire.close_quietly(&handle, member);
        }
    }
}

impl Upload for SftpUpload {
    fn write(&mut self, ctx: &mut Ctx, bytes: &[u8], member: &str) -> Result<(), Fault> {
        poll_deadline(ctx)?;
        let link = Rc::clone(&self.link);
        let mut link = link.borrow_mut();
        let wire = link.current(ctx, self.epoch, &self.path, member)?;
        for piece in bytes.chunks(READ_LENGTH as usize) {
            while self.in_flight.len() >= DEPTH {
                self.settle_oldest(wire, member)?;
            }
            let Some(handle) = self.handle.as_deref() else {
                return Err(io(format!(
                    "{member}: the upload of {} already ended",
                    super::shown(&self.path)
                )));
            };
            let id = wire.send(
                &Request::Write {
                    handle,
                    offset: self.offset,
                    data: piece,
                },
                member,
            )?;
            self.in_flight.push_back(id);
            self.offset += u64::try_from(piece.len()).unwrap_or(u64::MAX);
        }
        // The writes go out now, while the program reads its next chunk.
        wire.flush(member)
    }

    fn finish(mut self: Box<Self>, ctx: &mut Ctx, member: &str) -> Result<(), Fault> {
        poll_deadline(ctx)?;
        let link = Rc::clone(&self.link);
        let mut link = link.borrow_mut();
        let wire = link.current(ctx, self.epoch, &self.path, member)?;
        let Some(handle) = self.handle.take() else {
            return Err(io(format!(
                "{member}: the upload of {} already ended",
                super::shown(&self.path)
            )));
        };
        // The close follows the last write, so the server answers both in one round trip.
        let close = wire.send(&Request::Close(&handle), member)?;
        while !self.in_flight.is_empty() {
            if let Err(fault) = self.settle_oldest(wire, member) {
                wire.forget(close);
                return Err(fault);
            }
        }
        let reply = wire.wait(close, member)?;
        expect_ok("SSH_FXP_CLOSE", &self.path, &reply, member)
    }
}

impl Drop for SftpUpload {
    /// An upload dropped before its end, as [`SftpDownload`]'s drop.
    fn drop(&mut self) {
        if self.handle.is_none() {
            return;
        }
        let link = Rc::clone(&self.link);
        let Ok(mut link) = link.try_borrow_mut() else {
            return;
        };
        let epoch = link.epoch;
        if let Some(wire) = link.wire.as_mut()
            && epoch == self.epoch
            && !wire.broken
        {
            self.abandon(wire, "SFTP");
        }
    }
}
