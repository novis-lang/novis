//! SFTP protocol version 3 (draft-ietf-secsh-filexfer-02), the version OpenSSH and every hosted
//! service speak: its messages, its attributes, and the client's end of a session over the bytes
//! of the `sftp` subsystem (`rule:core-classes/ssh-client`).
//!
//! **Sans-I/O, as the transport is.** [`Session::request`] gives the bytes of one request and its
//! id, which the caller sends with [`crate::Client::send`]. [`Session::feed`] reads the bytes a
//! [`crate::ChannelEvent::Data`] carried. A message may span several of those, and one may hold
//! several messages, so [`Framer`] keeps what is not yet a whole message.
//!
//! **Every reply names a request this session sent and has not yet had a reply to.** A reply
//! with any other id is a protocol error, and the connection ends: a server that answers a
//! request twice, or one it never got, cannot be trusted with the next answer either.
//!
//! **Bounds.** A message longer than [`MAX_MESSAGE`] is refused when its length is read, before
//! a buffer is made for it. A request the caller builds never comes near it: a read asks for at
//! most [`READ_LENGTH`] bytes, and a write sends at most that many.
//!
//! **The two extensions**, `posix-rename@openssh.com` and `fsync@openssh.com`, are read from the
//! server's `SSH_FXP_VERSION` ([`Session::has_extension`]). A caller uses each only when the
//! server named it.
//!
//! **What it spends:** per session, the bytes of at most one unfinished message
//! ([`MAX_MESSAGE`]), the replies read and not yet taken, and one entry per request in flight.

use std::collections::{HashSet, VecDeque};

use crate::Error;
use crate::wire::{Reader, Writer};

/// The largest SFTP message read: 256 KiB, as the SSH packet bound and OpenSSH's own
/// `SFTP_MAX_MSG_LENGTH` are.
pub const MAX_MESSAGE: usize = 256 * 1024;

/// The most bytes one read asks for and one write sends: 32 KiB, as OpenSSH's `sftp` does, and
/// the largest every server takes.
pub const READ_LENGTH: u32 = 32 * 1024;

/// The most bytes a handle may have, as the draft of SFTP version 3 says. Every request on an open
/// file carries its handle, and many are sent before a reply is read, so a longer one would be copied
/// once per request.
pub const MAX_HANDLE: usize = 256;

/// The protocol version this client speaks.
pub const VERSION: u32 = 3;

/// `posix-rename@openssh.com`: a rename that replaces the target, as `rename(2)` does.
pub const POSIX_RENAME: &str = "posix-rename@openssh.com";

/// `fsync@openssh.com`: the server writes an open file to its disk before it replies.
pub const FSYNC: &str = "fsync@openssh.com";

/// The extensions a session remembers.
const EXTENSIONS: [&str; 2] = [POSIX_RENAME, FSYNC];

pub(crate) const FXP_INIT: u8 = 1;
pub(crate) const FXP_VERSION: u8 = 2;
pub(crate) const FXP_OPEN: u8 = 3;
pub(crate) const FXP_CLOSE: u8 = 4;
pub(crate) const FXP_READ: u8 = 5;
pub(crate) const FXP_WRITE: u8 = 6;
pub(crate) const FXP_LSTAT: u8 = 7;
pub(crate) const FXP_FSTAT: u8 = 8;
pub(crate) const FXP_SETSTAT: u8 = 9;
pub(crate) const FXP_OPENDIR: u8 = 11;
pub(crate) const FXP_READDIR: u8 = 12;
pub(crate) const FXP_REMOVE: u8 = 13;
pub(crate) const FXP_MKDIR: u8 = 14;
pub(crate) const FXP_RMDIR: u8 = 15;
pub(crate) const FXP_REALPATH: u8 = 16;
pub(crate) const FXP_STAT: u8 = 17;
pub(crate) const FXP_RENAME: u8 = 18;
pub(crate) const FXP_STATUS: u8 = 101;
pub(crate) const FXP_HANDLE: u8 = 102;
pub(crate) const FXP_DATA: u8 = 103;
pub(crate) const FXP_NAME: u8 = 104;
pub(crate) const FXP_ATTRS: u8 = 105;
pub(crate) const FXP_EXTENDED: u8 = 200;
pub(crate) const FXP_EXTENDED_REPLY: u8 = 201;

/// The status codes of `SSH_FXP_STATUS`.
pub mod status {
    /// The request succeeded.
    pub const OK: u32 = 0;
    /// A read or a directory read is past the end.
    pub const EOF: u32 = 1;
    /// Nothing exists at the path.
    pub const NO_SUCH_FILE: u32 = 2;
    /// The account may not do this.
    pub const PERMISSION_DENIED: u32 = 3;
    /// Any other failure.
    pub const FAILURE: u32 = 4;
    /// The request is malformed.
    pub const BAD_MESSAGE: u32 = 5;
    /// The server does not support the request.
    pub const OP_UNSUPPORTED: u32 = 8;
}

/// The flags of `SSH_FXP_OPEN`.
pub mod open {
    /// Open for reading.
    pub const READ: u32 = 0x01;
    /// Open for writing.
    pub const WRITE: u32 = 0x02;
    /// Every write goes to the end of the file.
    pub const APPEND: u32 = 0x04;
    /// Create the file when it does not exist.
    pub const CREATE: u32 = 0x08;
    /// Empty the file when it exists.
    pub const TRUNCATE: u32 = 0x10;
    /// Fail when the file exists. Only with [`CREATE`].
    pub const EXCLUSIVE: u32 = 0x20;
}

const ATTR_SIZE: u32 = 0x01;
const ATTR_UIDGID: u32 = 0x02;
const ATTR_PERMISSIONS: u32 = 0x04;
const ATTR_ACMODTIME: u32 = 0x08;
const ATTR_EXTENDED: u32 = 0x8000_0000;

/// The type bits of a permission word, as `stat(2)`'s `st_mode` has them.
pub const TYPE_MASK: u32 = 0o170_000;
/// The type bits of a regular file.
pub const TYPE_FILE: u32 = 0o100_000;
/// The type bits of a folder.
pub const TYPE_DIRECTORY: u32 = 0o040_000;
/// The type bits of a symbolic link.
pub const TYPE_LINK: u32 = 0o120_000;

/// The attributes of a file, each `None` when the message did not carry it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Attrs {
    /// The size in bytes.
    pub size: Option<u64>,
    /// The owner and the group, by number.
    pub owner: Option<(u32, u32)>,
    /// The permission word, with the type bits ([`TYPE_MASK`]) where the server sends them.
    pub permissions: Option<u32>,
    /// The access and modified times, in seconds since 1970.
    pub times: Option<(u32, u32)>,
}

impl Attrs {
    pub(crate) fn encode(&self, w: &mut Writer) {
        let mut flags = 0;
        if self.size.is_some() {
            flags |= ATTR_SIZE;
        }
        if self.owner.is_some() {
            flags |= ATTR_UIDGID;
        }
        if self.permissions.is_some() {
            flags |= ATTR_PERMISSIONS;
        }
        if self.times.is_some() {
            flags |= ATTR_ACMODTIME;
        }
        w.uint32(flags);
        if let Some(size) = self.size {
            w.uint64(size);
        }
        if let Some((uid, gid)) = self.owner {
            w.uint32(uid).uint32(gid);
        }
        if let Some(mode) = self.permissions {
            w.uint32(mode);
        }
        if let Some((atime, mtime)) = self.times {
            w.uint32(atime).uint32(mtime);
        }
    }

    pub(crate) fn decode(r: &mut Reader<'_>) -> Result<Self, Error> {
        let flags = r.uint32()?;
        let mut attrs = Self::default();
        if flags & ATTR_SIZE != 0 {
            attrs.size = Some(r.uint64()?);
        }
        if flags & ATTR_UIDGID != 0 {
            attrs.owner = Some((r.uint32()?, r.uint32()?));
        }
        if flags & ATTR_PERMISSIONS != 0 {
            attrs.permissions = Some(r.uint32()?);
        }
        if flags & ATTR_ACMODTIME != 0 {
            attrs.times = Some((r.uint32()?, r.uint32()?));
        }
        if flags & ATTR_EXTENDED != 0 {
            for _ in 0..r.uint32()? {
                r.string()?;
                r.string()?;
            }
        }
        Ok(attrs)
    }

    /// The type bits of [`Attrs::permissions`], `None` when the server sent no permissions.
    pub fn kind(&self) -> Option<u32> {
        self.permissions.map(|mode| mode & TYPE_MASK)
    }
}

/// One request a client sends. Every path is bytes, as the protocol has it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request<'a> {
    /// `SSH_FXP_OPEN`: a file, with [`open`]'s flags and the attributes a new file gets.
    Open {
        /// The path.
        path: &'a [u8],
        /// [`open`]'s flags.
        flags: u32,
        /// The attributes a created file gets.
        attrs: Attrs,
    },
    /// `SSH_FXP_CLOSE`: ends a handle.
    Close(&'a [u8]),
    /// `SSH_FXP_READ`: at most `length` bytes at `offset`.
    Read {
        /// The file's handle.
        handle: &'a [u8],
        /// Where the read starts.
        offset: u64,
        /// The most bytes it gives.
        length: u32,
    },
    /// `SSH_FXP_WRITE`: `data` at `offset`.
    Write {
        /// The file's handle.
        handle: &'a [u8],
        /// Where the write starts.
        offset: u64,
        /// The bytes.
        data: &'a [u8],
    },
    /// `SSH_FXP_LSTAT`: the attributes of a path, a link itself where it is one.
    Lstat(&'a [u8]),
    /// `SSH_FXP_STAT`: the attributes of a path, following a link.
    Stat(&'a [u8]),
    /// `SSH_FXP_FSTAT`: the attributes of an open handle.
    Fstat(&'a [u8]),
    /// `SSH_FXP_SETSTAT`: sets the attributes `attrs` carries.
    Setstat {
        /// The path.
        path: &'a [u8],
        /// What changes.
        attrs: Attrs,
    },
    /// `SSH_FXP_OPENDIR`: a folder's handle, for [`Request::Readdir`].
    Opendir(&'a [u8]),
    /// `SSH_FXP_READDIR`: the folder's next names.
    Readdir(&'a [u8]),
    /// `SSH_FXP_REMOVE`: removes a file.
    Remove(&'a [u8]),
    /// `SSH_FXP_MKDIR`: makes one folder.
    Mkdir(&'a [u8]),
    /// `SSH_FXP_RMDIR`: removes an empty folder.
    Rmdir(&'a [u8]),
    /// `SSH_FXP_REALPATH`: the absolute form of a path.
    Realpath(&'a [u8]),
    /// `SSH_FXP_RENAME`: fails when `to` exists, on most servers.
    Rename {
        /// The old path.
        from: &'a [u8],
        /// The new path.
        to: &'a [u8],
    },
    /// [`POSIX_RENAME`]: replaces `to` when it exists.
    PosixRename {
        /// The old path.
        from: &'a [u8],
        /// The new path.
        to: &'a [u8],
    },
    /// [`FSYNC`]: writes the open file to the server's disk.
    Fsync(&'a [u8]),
}

impl Request<'_> {
    /// The whole message, its length first, with request id `id`.
    pub fn encode(&self, id: u32) -> Vec<u8> {
        let mut w = Writer::new();
        w.uint32(0);
        match self {
            Self::Open { path, flags, attrs } => {
                w.byte(FXP_OPEN).uint32(id).string(path).uint32(*flags);
                attrs.encode(&mut w);
            }
            Self::Close(handle) => {
                w.byte(FXP_CLOSE).uint32(id).string(handle);
            }
            Self::Read {
                handle,
                offset,
                length,
            } => {
                w.byte(FXP_READ)
                    .uint32(id)
                    .string(handle)
                    .uint64(*offset)
                    .uint32(*length);
            }
            Self::Write {
                handle,
                offset,
                data,
            } => {
                w.byte(FXP_WRITE)
                    .uint32(id)
                    .string(handle)
                    .uint64(*offset)
                    .string(data);
            }
            Self::Lstat(path) => {
                w.byte(FXP_LSTAT).uint32(id).string(path);
            }
            Self::Stat(path) => {
                w.byte(FXP_STAT).uint32(id).string(path);
            }
            Self::Fstat(handle) => {
                w.byte(FXP_FSTAT).uint32(id).string(handle);
            }
            Self::Setstat { path, attrs } => {
                w.byte(FXP_SETSTAT).uint32(id).string(path);
                attrs.encode(&mut w);
            }
            Self::Opendir(path) => {
                w.byte(FXP_OPENDIR).uint32(id).string(path);
            }
            Self::Readdir(handle) => {
                w.byte(FXP_READDIR).uint32(id).string(handle);
            }
            Self::Remove(path) => {
                w.byte(FXP_REMOVE).uint32(id).string(path);
            }
            Self::Mkdir(path) => {
                w.byte(FXP_MKDIR).uint32(id).string(path);
                Attrs::default().encode(&mut w);
            }
            Self::Rmdir(path) => {
                w.byte(FXP_RMDIR).uint32(id).string(path);
            }
            Self::Realpath(path) => {
                w.byte(FXP_REALPATH).uint32(id).string(path);
            }
            Self::Rename { from, to } => {
                w.byte(FXP_RENAME).uint32(id).string(from).string(to);
            }
            Self::PosixRename { from, to } => {
                w.byte(FXP_EXTENDED)
                    .uint32(id)
                    .string(POSIX_RENAME.as_bytes())
                    .string(from)
                    .string(to);
            }
            Self::Fsync(handle) => {
                w.byte(FXP_EXTENDED)
                    .uint32(id)
                    .string(FSYNC.as_bytes())
                    .string(handle);
            }
        }
        framed(w.0)
    }
}

/// `message`, whose first four bytes are a placeholder, with its length written there.
pub(crate) fn framed(mut message: Vec<u8>) -> Vec<u8> {
    let len = u32::try_from(message.len() - 4).unwrap_or(u32::MAX);
    message[..4].copy_from_slice(&len.to_be_bytes());
    message
}

/// One name of an `SSH_FXP_NAME` reply, as a server writes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Name {
    /// The name, without its folder, as the server sent it.
    pub filename: Vec<u8>,
    /// The `ls -l` line the server wrote for it, which no caller should parse.
    pub longname: Vec<u8>,
    /// Its attributes.
    pub attrs: Attrs,
}

/// The names of an `SSH_FXP_NAME` reply, kept as the bytes the server sent.
///
/// A name with no attributes takes 12 bytes on the wire and several times that once it is read. So
/// [`Names::iter`] reads one at a time, and the caller decides what it keeps. Every name was read
/// once as the reply arrived, so a malformed one already ended the session.
///
/// **What it spends:** the bytes of the reply, at most [`MAX_MESSAGE`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Names {
    count: u32,
    bytes: Vec<u8>,
}

impl Names {
    /// The reply that carries `names`. The test server writes its listings with this.
    pub fn of(names: &[Name]) -> Self {
        let mut w = Writer::new();
        for name in names {
            w.string(&name.filename).string(&name.longname);
            name.attrs.encode(&mut w);
        }
        Self {
            count: u32::try_from(names.len()).unwrap_or(u32::MAX),
            bytes: w.0,
        }
    }

    /// Reads the count and checks every name after it, and copies their bytes once.
    fn decode(r: &mut Reader<'_>) -> Result<Self, Error> {
        let count = r.uint32()?;
        let all = r.rest();
        let mut each = Reader::new(all);
        for _ in 0..count {
            Self::next(&mut each)?;
        }
        Ok(Self {
            count,
            bytes: all[..all.len() - each.left()].to_vec(),
        })
    }

    /// The next name without its folder, and its attributes. The `ls -l` line between the two is
    /// passed over, because no caller should parse it.
    fn next<'a>(r: &mut Reader<'a>) -> Result<(&'a [u8], Attrs), Error> {
        let filename = r.string()?;
        r.string()?;
        Ok((filename, Attrs::decode(r)?))
    }

    /// Each name without its folder, as the server sent it, with its attributes.
    pub fn iter(&self) -> impl Iterator<Item = (&[u8], Attrs)> {
        let mut r = Reader::new(&self.bytes);
        (0..self.count).map_while(move |_| Self::next(&mut r).ok())
    }
}

/// One reply the server sent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reply {
    /// `SSH_FXP_STATUS`: a [`status`] code and the server's text.
    Status {
        /// The [`status`] code.
        code: u32,
        /// The server's text, which may be empty.
        message: String,
    },
    /// `SSH_FXP_HANDLE`: an open file or folder.
    Handle(Vec<u8>),
    /// `SSH_FXP_DATA`: the bytes of a read.
    Data(Vec<u8>),
    /// `SSH_FXP_NAME`: names of a folder, or a real path.
    Name(Names),
    /// `SSH_FXP_ATTRS`: the attributes of a path or handle.
    Attrs(Attrs),
    /// `SSH_FXP_EXTENDED_REPLY`: the data of an extension's reply.
    Extended(Vec<u8>),
}

impl Reply {
    /// The whole message, its length first, with request id `id`. The test server writes its
    /// replies with this.
    pub fn encode(&self, id: u32) -> Vec<u8> {
        let mut w = Writer::new();
        w.uint32(0);
        match self {
            Self::Status { code, message } => {
                w.byte(FXP_STATUS)
                    .uint32(id)
                    .uint32(*code)
                    .string(message.as_bytes())
                    .string(b"en");
            }
            Self::Handle(handle) => {
                w.byte(FXP_HANDLE).uint32(id).string(handle);
            }
            Self::Data(data) => {
                w.byte(FXP_DATA).uint32(id).string(data);
            }
            Self::Name(names) => {
                w.byte(FXP_NAME)
                    .uint32(id)
                    .uint32(names.count)
                    .raw(&names.bytes);
            }
            Self::Attrs(attrs) => {
                w.byte(FXP_ATTRS).uint32(id);
                attrs.encode(&mut w);
            }
            Self::Extended(data) => {
                w.byte(FXP_EXTENDED_REPLY).uint32(id).raw(data);
            }
        }
        framed(w.0)
    }

    /// Reads one reply message, its type first, and gives its request id with it.
    fn decode(message: &[u8]) -> Result<(u32, Self), Error> {
        let mut r = Reader::new(&message[1..]);
        let id = r.uint32()?;
        let reply = match message[0] {
            FXP_STATUS => {
                let code = r.uint32()?;
                // A version 3 server may end the message after the code.
                let message = r
                    .string()
                    .map(|text| String::from_utf8_lossy(text).into_owned())
                    .unwrap_or_default();
                Self::Status { code, message }
            }
            FXP_HANDLE => {
                let handle = r.string()?;
                if handle.len() > MAX_HANDLE {
                    return Err(Error::Protocol(format!(
                        "an SFTP handle of {} bytes, and the most is {MAX_HANDLE}",
                        handle.len()
                    )));
                }
                Self::Handle(handle.to_vec())
            }
            FXP_DATA => Self::Data(r.string()?.to_vec()),
            FXP_NAME => Self::Name(Names::decode(&mut r)?),
            FXP_ATTRS => Self::Attrs(Attrs::decode(&mut r)?),
            FXP_EXTENDED_REPLY => Self::Extended(r.rest().to_vec()),
            other => {
                return Err(Error::Protocol(format!(
                    "an SFTP reply of unknown type {other}"
                )));
            }
        };
        Ok((id, reply))
    }
}

/// Cuts the bytes of the subsystem into whole messages.
#[derive(Debug, Default)]
pub struct Framer {
    buffer: Vec<u8>,
    /// How far [`Framer::next_message`] has read into `buffer`.
    start: usize,
}

impl Framer {
    /// Adds bytes the peer sent.
    pub fn feed(&mut self, bytes: &[u8]) {
        if self.start > 0 && self.start == self.buffer.len() {
            self.buffer.clear();
            self.start = 0;
        }
        self.buffer.extend_from_slice(bytes);
    }

    /// The next whole message, without its length, or `None` until one has arrived.
    ///
    /// # Errors
    ///
    /// A message that is empty or longer than [`MAX_MESSAGE`].
    pub fn next_message(&mut self) -> Result<Option<Vec<u8>>, Error> {
        let rest = &self.buffer[self.start..];
        if rest.len() < 4 {
            self.compact();
            return Ok(None);
        }
        let len = u32::from_be_bytes([rest[0], rest[1], rest[2], rest[3]]) as usize;
        if len == 0 || len > MAX_MESSAGE {
            return Err(Error::Protocol(format!(
                "an SFTP message of {len} bytes, and the most is {MAX_MESSAGE}"
            )));
        }
        if rest.len() < 4 + len {
            self.compact();
            return Ok(None);
        }
        let message = rest[4..4 + len].to_vec();
        self.start += 4 + len;
        Ok(Some(message))
    }

    /// Moves the unread bytes to the front, so the buffer holds at most one message.
    fn compact(&mut self) {
        if self.start > 0 {
            self.buffer.drain(..self.start);
            self.start = 0;
        }
    }

    /// The bytes held that are not yet a whole message.
    pub fn held(&self) -> usize {
        self.buffer.len() - self.start
    }
}

/// The client's end of one SFTP session: the version exchange, the request ids, and the replies.
#[derive(Debug, Default)]
pub struct Session {
    framer: Framer,
    /// Which of [`EXTENSIONS`] the server named, once its `SSH_FXP_VERSION` arrived. Any other
    /// name is passed over, because the session may stay in a pool. The version is always
    /// [`VERSION`]: any other is refused.
    extensions: Option<[bool; EXTENSIONS.len()]>,
    next_id: u32,
    /// The requests sent that have no reply yet.
    waiting: HashSet<u32>,
    replies: VecDeque<(u32, Reply)>,
}

impl Session {
    /// A session that has sent nothing yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// `SSH_FXP_INIT`, the first message a client sends.
    pub fn init(&self) -> Vec<u8> {
        let mut w = Writer::new();
        w.uint32(0).byte(FXP_INIT).uint32(VERSION);
        framed(w.0)
    }

    /// Whether the server's `SSH_FXP_VERSION` arrived.
    pub fn is_ready(&self) -> bool {
        self.extensions.is_some()
    }

    /// Whether `extension` is one of [`EXTENSIONS`] and the server named it in its
    /// `SSH_FXP_VERSION`.
    pub fn has_extension(&self, extension: &str) -> bool {
        self.extensions.is_some_and(|named| {
            EXTENSIONS
                .iter()
                .zip(named)
                .any(|(known, named)| named && *known == extension)
        })
    }

    /// The bytes of `request` and the id its reply will name.
    pub fn request(&mut self, request: &Request<'_>) -> (u32, Vec<u8>) {
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1);
        self.waiting.insert(id);
        (id, request.encode(id))
    }

    /// The number of requests sent that have no reply yet.
    pub fn in_flight(&self) -> usize {
        self.waiting.len()
    }

    /// Reads bytes of the subsystem.
    ///
    /// # Errors
    ///
    /// A message over [`MAX_MESSAGE`], a handle over [`MAX_HANDLE`], a malformed message, a version other than 3, and a reply that
    /// names a request id that has no reply waiting. Each ends the session.
    pub fn feed(&mut self, bytes: &[u8]) -> Result<(), Error> {
        self.framer.feed(bytes);
        while let Some(message) = self.framer.next_message()? {
            if message[0] == FXP_VERSION {
                self.on_version(&message)?;
                continue;
            }
            if self.extensions.is_none() {
                return Err(Error::Protocol(
                    "the SFTP server replied before it sent its version".into(),
                ));
            }
            let (id, reply) = Reply::decode(&message)?;
            if !self.waiting.remove(&id) {
                return Err(Error::Protocol(format!(
                    "the SFTP server replied to request {id}, which has no reply waiting"
                )));
            }
            self.replies.push_back((id, reply));
        }
        Ok(())
    }

    fn on_version(&mut self, message: &[u8]) -> Result<(), Error> {
        if self.extensions.is_some() {
            return Err(Error::Protocol(
                "the SFTP server sent its version twice".into(),
            ));
        }
        let mut r = Reader::new(&message[1..]);
        let version = r.uint32()?;
        if version != VERSION {
            return Err(Error::Protocol(format!(
                "the SFTP server speaks version {version}, and this client speaks {VERSION}"
            )));
        }
        let mut extensions = [false; EXTENSIONS.len()];
        while !r.is_empty() {
            let name = r.string()?;
            r.string()?;
            for (known, named) in EXTENSIONS.iter().zip(&mut extensions) {
                *named |= known.as_bytes() == name;
            }
        }
        self.extensions = Some(extensions);
        Ok(())
    }

    /// The oldest reply not yet taken, with the id of its request.
    pub fn next_reply(&mut self) -> Option<(u32, Reply)> {
        self.replies.pop_front()
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Attrs, FXP_VERSION, Framer, MAX_HANDLE, MAX_MESSAGE, Name, Names, Reply, Request, Session,
        framed, open,
    };
    use crate::wire::Writer;

    fn version(extensions: &[&str]) -> Vec<u8> {
        let mut w = Writer::new();
        w.uint32(0).byte(FXP_VERSION).uint32(3);
        for name in extensions {
            w.string(name.as_bytes()).string(b"1");
        }
        framed(w.0)
    }

    fn ready() -> Session {
        let mut session = Session::new();
        session.feed(&version(&[super::POSIX_RENAME])).unwrap();
        session
    }

    #[test]
    fn a_reply_split_anywhere_and_two_in_one_piece_both_arrive() {
        let mut session = ready();
        assert!(session.has_extension(super::POSIX_RENAME));
        assert!(!session.has_extension(super::FSYNC));
        let (first, _) = session.request(&Request::Stat(b"a"));
        let (second, _) = session.request(&Request::Close(b"h"));
        let mut bytes = Reply::Attrs(Attrs {
            size: Some(5),
            permissions: Some(0o100_644),
            ..Attrs::default()
        })
        .encode(first);
        bytes.extend(
            Reply::Status {
                code: 0,
                message: String::new(),
            }
            .encode(second),
        );
        for byte in &bytes {
            session.feed(std::slice::from_ref(byte)).unwrap();
        }
        let (id, reply) = session.next_reply().unwrap();
        assert_eq!(id, first);
        assert!(matches!(reply, Reply::Attrs(Attrs { size: Some(5), .. })));
        assert_eq!(session.next_reply().unwrap().0, second);
        assert_eq!(session.in_flight(), 0);
    }

    /// A listing reply gives each name with its attributes, and one that ends inside a name is
    /// refused as it arrives.
    #[test]
    fn the_names_of_a_reply_are_read_one_at_a_time() {
        let sized = Attrs {
            size: Some(5),
            ..Attrs::default()
        };
        let names = Names::of(&[
            Name {
                filename: b"a".to_vec(),
                longname: b"-rw a".to_vec(),
                attrs: sized.clone(),
            },
            Name {
                filename: Vec::new(),
                longname: Vec::new(),
                attrs: Attrs::default(),
            },
        ]);
        let mut session = ready();
        let (id, _) = session.request(&Request::Readdir(b"h"));
        session
            .feed(&Reply::Name(names.clone()).encode(id))
            .unwrap();
        let (_, reply) = session.next_reply().unwrap();
        let Reply::Name(read) = reply else {
            panic!("not a listing: {reply:?}");
        };
        assert_eq!(read, names);
        let read: Vec<_> = read.iter().collect();
        assert_eq!(read, [(&b"a"[..], sized), (&b""[..], Attrs::default())]);

        let mut cut = names;
        cut.count += 1;
        let (id, _) = session.request(&Request::Readdir(b"h"));
        assert!(session.feed(&Reply::Name(cut).encode(id)).is_err());
    }

    #[test]
    fn a_reply_to_a_request_that_has_no_reply_waiting_is_refused() {
        let mut session = ready();
        let (id, _) = session.request(&Request::Stat(b"a"));
        let ok = Reply::Status {
            code: 0,
            message: String::new(),
        };
        let stray = session.feed(&ok.encode(id + 7)).unwrap_err();
        assert!(stray.to_string().contains("no reply waiting"), "{stray}");
        let mut session = ready();
        let (id, _) = session.request(&Request::Stat(b"a"));
        session.feed(&ok.encode(id)).unwrap();
        assert!(
            session.feed(&ok.encode(id)).is_err(),
            "a second reply to one request"
        );
    }

    #[test]
    fn a_handle_past_the_bound_is_refused() {
        let read = |length: usize| {
            let mut session = ready();
            let (id, _) = session.request(&Request::Opendir(b"a"));
            let sent = Reply::Handle(vec![b'h'; length]);
            session.feed(&sent.encode(id))?;
            Ok::<_, crate::Error>(session.next_reply() == Some((id, sent)))
        };
        assert_eq!(read(MAX_HANDLE), Ok(true));
        let refused = read(MAX_HANDLE + 1).unwrap_err().to_string();
        assert!(refused.contains("handle of 257 bytes"), "{refused}");
    }

    #[test]
    fn a_message_past_the_bound_is_refused_from_its_length() {
        let mut framer = Framer::default();
        let len = u32::try_from(MAX_MESSAGE + 1).unwrap();
        framer.feed(&len.to_be_bytes());
        assert!(framer.next_message().is_err());
        assert_eq!(framer.held(), 4, "no buffer was made for the body");
    }

    #[test]
    fn a_request_encodes_its_length_type_and_id() {
        let open = Request::Open {
            path: b"x",
            flags: open::WRITE | open::CREATE,
            attrs: Attrs::default(),
        }
        .encode(9);
        assert_eq!(
            &open[..4],
            &u32::try_from(open.len() - 4).unwrap().to_be_bytes()
        );
        assert_eq!(open[4], super::FXP_OPEN);
        assert_eq!(&open[5..9], &9_u32.to_be_bytes());
    }

    #[test]
    fn a_version_other_than_three_is_refused() {
        let mut w = Writer::new();
        w.uint32(0).byte(FXP_VERSION).uint32(6);
        assert!(Session::new().feed(&framed(w.0)).is_err());
    }
}
