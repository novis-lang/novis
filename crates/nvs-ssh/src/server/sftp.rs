//! The test server's SFTP side: version 3 over a folder on the local disk, fed the bytes of the
//! `sftp` subsystem a [`super::Session`] gives as [`crate::ChannelEvent::Data`].
//!
//! Every path is read below the folder, and the folder is `/` and the sign-in folder at once. A
//! path with a `..` part is refused with `SSH_FX_PERMISSION_DENIED`. `SSH_FXP_RENAME` fails when
//! the target exists, as OpenSSH's does, and [`crate::sftp::POSIX_RENAME`] replaces it.
//! [`SftpServer::without_posix_rename`] makes a server that does not offer the extension.
//!
//! It counts the requests it read ([`SftpServer::requests`]), so a test checks what reached the
//! wire. A reply to a request is sent before the next request is read, in order, as OpenSSH's
//! server does.

use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use crate::Error;
use crate::sftp::{
    Attrs, FSYNC, FXP_CLOSE, FXP_EXTENDED, FXP_FSTAT, FXP_INIT, FXP_LSTAT, FXP_MKDIR, FXP_OPEN,
    FXP_OPENDIR, FXP_READ, FXP_READDIR, FXP_REALPATH, FXP_REMOVE, FXP_RENAME, FXP_RMDIR,
    FXP_SETSTAT, FXP_STAT, FXP_VERSION, FXP_WRITE, Framer, MAX_MESSAGE, Name, Names, POSIX_RENAME,
    Reply, TYPE_DIRECTORY, TYPE_FILE, TYPE_LINK, framed, open, status,
};
use crate::wire::{Reader, Writer};

enum Handle {
    File(File),
    /// A folder's names, and how many more `SSH_FXP_READDIR` requests give them.
    Folder(Names, usize),
}

/// An SFTP server over the folder `root`.
pub struct SftpServer {
    root: PathBuf,
    framer: Framer,
    handles: HashMap<Vec<u8>, Handle>,
    next_handle: u64,
    posix_rename: bool,
    /// How many times a listing gives the names of its folder.
    listed: usize,
    /// How many names of one byte a listing has, in place of its folder's own.
    short_names: Option<usize>,
    /// How many bytes a handle has at least.
    handle_length: usize,
    /// The reads kept until this many wait, and the length of the error text each then gets.
    late_reads: Option<(usize, usize)>,
    /// The ids of the reads kept.
    kept_reads: Vec<u32>,
    requests: HashMap<u8, usize>,
}

impl std::fmt::Debug for SftpServer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SftpServer")
            .field("root", &self.root)
            .field("handles", &self.handles.len())
            .finish_non_exhaustive()
    }
}

impl SftpServer {
    /// A server over `root` that offers both extensions.
    pub fn new(root: &Path) -> Self {
        Self {
            root: root.to_path_buf(),
            framer: Framer::default(),
            handles: HashMap::new(),
            next_handle: 0,
            posix_rename: true,
            listed: 1,
            short_names: None,
            handle_length: 0,
            late_reads: None,
            kept_reads: Vec::new(),
            requests: HashMap::new(),
        }
    }

    /// The same server without [`POSIX_RENAME`].
    #[must_use]
    pub fn without_posix_rename(mut self) -> Self {
        self.posix_rename = false;
        self
    }

    /// The same server with listings that give every name `times` times, for a client that must
    /// stop a listing with no end.
    #[must_use]
    pub fn with_repeated_names(mut self, times: usize) -> Self {
        self.listed = times;
        self
    }

    /// The same server with listings of `count` names of one byte and no attributes, for the most
    /// names a reply can have.
    #[must_use]
    pub fn with_short_names(mut self, count: usize) -> Self {
        self.short_names = Some(count);
        self
    }

    /// The same server with handles of at least `length` bytes, for a client that must refuse one
    /// longer than the protocol allows.
    #[must_use]
    pub fn with_long_handles(mut self, length: usize) -> Self {
        self.handle_length = length;
        self
    }

    /// The same server that keeps every read until `count` of them wait, and then refuses each with
    /// a text of `text` bytes, the newest read first. So a client that waits for the oldest one has
    /// all the others by then.
    #[must_use]
    pub fn with_late_reads(mut self, count: usize, text: usize) -> Self {
        self.late_reads = Some((count, text));
        self
    }

    /// How many requests of message type `kind` it read, such as [`crate::sftp`]'s `SSH_FXP_READ`
    /// (5).
    pub fn requests(&self, kind: u8) -> usize {
        self.requests.get(&kind).copied().unwrap_or(0)
    }

    /// The number of handles open now.
    pub fn open_handles(&self) -> usize {
        self.handles.len()
    }

    /// Reads bytes the client sent, and gives the bytes of every reply.
    ///
    /// # Errors
    ///
    /// A message the framer refuses, or one too short for its fields.
    pub fn feed(&mut self, bytes: &[u8]) -> Result<Vec<u8>, Error> {
        self.framer.feed(bytes);
        let mut out = Vec::new();
        while let Some(message) = self.framer.next_message()? {
            *self.requests.entry(message[0]).or_default() += 1;
            if message[0] == FXP_INIT {
                let mut w = Writer::new();
                w.uint32(0).byte(FXP_VERSION).uint32(3);
                if self.posix_rename {
                    w.string(POSIX_RENAME.as_bytes()).string(b"1");
                }
                w.string(FSYNC.as_bytes()).string(b"1");
                out.extend(framed(w.0));
                continue;
            }
            let mut r = Reader::new(&message[1..]);
            let id = r.uint32()?;
            if let Some((count, text)) = self.late_reads
                && message[0] == FXP_READ
            {
                self.kept_reads.push(id);
                if self.kept_reads.len() == count {
                    let refused = Reply::Status {
                        code: status::FAILURE,
                        message: "a".repeat(text),
                    };
                    for id in self.kept_reads.drain(..).rev() {
                        out.extend(refused.encode(id));
                    }
                }
                continue;
            }
            let reply = self.answer(message[0], &mut r)?;
            out.extend(reply.encode(id));
        }
        Ok(out)
    }

    fn answer(&mut self, kind: u8, r: &mut Reader<'_>) -> Result<Reply, Error> {
        Ok(match kind {
            FXP_OPEN => {
                let path = r.string()?;
                let flags = r.uint32()?;
                let Some(path) = self.local(path) else {
                    return Ok(denied());
                };
                let mut options = OpenOptions::new();
                options
                    .read(flags & open::READ != 0)
                    .write(flags & open::WRITE != 0)
                    .append(flags & open::APPEND != 0)
                    .truncate(flags & open::TRUNCATE != 0);
                if flags & open::CREATE != 0 {
                    if flags & open::EXCLUSIVE != 0 {
                        options.create_new(true);
                    } else {
                        options.create(true);
                    }
                }
                match options.open(&path) {
                    Ok(file) => Reply::Handle(self.file_handle(Handle::File(file))),
                    Err(err) => failed(&err),
                }
            }
            FXP_CLOSE => match self.handles.remove(r.string()?) {
                Some(_) => ok(),
                None => bad_handle(),
            },
            FXP_READ => {
                let handle = r.string()?;
                let offset = r.uint64()?;
                let length = (r.uint32()? as usize).min(MAX_MESSAGE - 64);
                let Some(Handle::File(file)) = self.handles.get_mut(handle) else {
                    return Ok(bad_handle());
                };
                let mut data = vec![0_u8; length];
                let mut filled = 0;
                if let Err(err) = file.seek(SeekFrom::Start(offset)) {
                    return Ok(failed(&err));
                }
                while filled < length {
                    match file.read(&mut data[filled..]) {
                        Ok(0) => break,
                        Ok(read) => filled += read,
                        Err(err) => return Ok(failed(&err)),
                    }
                }
                if filled == 0 {
                    return Ok(Reply::Status {
                        code: status::EOF,
                        message: "end of file".into(),
                    });
                }
                data.truncate(filled);
                Reply::Data(data)
            }
            FXP_WRITE => {
                let handle = r.string()?;
                let offset = r.uint64()?;
                let data = r.string()?;
                let Some(Handle::File(file)) = self.handles.get_mut(handle) else {
                    return Ok(bad_handle());
                };
                let written = file
                    .seek(SeekFrom::Start(offset))
                    .and_then(|_| file.write_all(data));
                match written {
                    Ok(()) => ok(),
                    Err(err) => failed(&err),
                }
            }
            FXP_LSTAT | FXP_STAT => {
                let Some(path) = self.local(r.string()?) else {
                    return Ok(denied());
                };
                let read = if kind == FXP_LSTAT {
                    std::fs::symlink_metadata(&path)
                } else {
                    std::fs::metadata(&path)
                };
                match read {
                    Ok(meta) => Reply::Attrs(attrs_of(&meta)),
                    Err(err) => failed(&err),
                }
            }
            FXP_FSTAT => match self.handles.get(r.string()?) {
                Some(Handle::File(file)) => match file.metadata() {
                    Ok(meta) => Reply::Attrs(attrs_of(&meta)),
                    Err(err) => failed(&err),
                },
                _ => bad_handle(),
            },
            FXP_SETSTAT => {
                let Some(path) = self.local(r.string()?) else {
                    return Ok(denied());
                };
                let attrs = Attrs::decode(r)?;
                match set_attrs(&path, &attrs) {
                    Ok(()) => ok(),
                    Err(err) => failed(&err),
                }
            }
            FXP_OPENDIR => {
                let Some(path) = self.local(r.string()?) else {
                    return Ok(denied());
                };
                let names = match self.short_names {
                    Some(count) => Ok(vec![
                        Name {
                            filename: b"a".to_vec(),
                            longname: Vec::new(),
                            attrs: Attrs::default(),
                        };
                        count
                    ]),
                    None => names_in(&path),
                };
                match names {
                    Ok(names) => {
                        let folder = Handle::Folder(Names::of(&names), self.listed);
                        Reply::Handle(self.file_handle(folder))
                    }
                    Err(err) => failed(&err),
                }
            }
            FXP_READDIR => match self.handles.get_mut(r.string()?) {
                Some(Handle::Folder(names, left)) if *left > 0 => {
                    *left -= 1;
                    Reply::Name(names.clone())
                }
                Some(Handle::Folder(..)) => Reply::Status {
                    code: status::EOF,
                    message: "no more names".into(),
                },
                _ => bad_handle(),
            },
            FXP_REMOVE => self.on_path(r, |path| std::fs::remove_file(path))?,
            FXP_MKDIR => self.on_path(r, |path| std::fs::create_dir(path))?,
            FXP_RMDIR => self.on_path(r, |path| std::fs::remove_dir(path))?,
            FXP_REALPATH => {
                let path = String::from_utf8_lossy(r.string()?).into_owned();
                let mut parts: Vec<&str> = Vec::new();
                for part in path.split('/') {
                    match part {
                        "" | "." => {}
                        ".." => {
                            parts.pop();
                        }
                        part => parts.push(part),
                    }
                }
                let real = format!("/{}", parts.join("/"));
                Reply::Name(Names::of(&[Name {
                    filename: real.clone().into_bytes(),
                    longname: real.into_bytes(),
                    attrs: Attrs::default(),
                }]))
            }
            FXP_RENAME => {
                let (Some(from), Some(to)) = (self.local(r.string()?), self.local(r.string()?))
                else {
                    return Ok(denied());
                };
                if to.exists() {
                    return Ok(Reply::Status {
                        code: status::FAILURE,
                        message: "the target exists".into(),
                    });
                }
                match std::fs::rename(from, to) {
                    Ok(()) => ok(),
                    Err(err) => failed(&err),
                }
            }
            FXP_EXTENDED => {
                let name = r.string()?;
                if name == POSIX_RENAME.as_bytes() && self.posix_rename {
                    let (Some(from), Some(to)) = (self.local(r.string()?), self.local(r.string()?))
                    else {
                        return Ok(denied());
                    };
                    match std::fs::rename(from, to) {
                        Ok(()) => ok(),
                        Err(err) => failed(&err),
                    }
                } else if name == FSYNC.as_bytes() {
                    match self.handles.get(r.string()?) {
                        Some(Handle::File(file)) => match file.sync_all() {
                            Ok(()) => ok(),
                            Err(err) => failed(&err),
                        },
                        _ => bad_handle(),
                    }
                } else {
                    unsupported()
                }
            }
            _ => unsupported(),
        })
    }

    fn on_path(
        &self,
        r: &mut Reader<'_>,
        run: impl FnOnce(&Path) -> std::io::Result<()>,
    ) -> Result<Reply, Error> {
        let Some(path) = self.local(r.string()?) else {
            return Ok(denied());
        };
        Ok(match run(&path) {
            Ok(()) => ok(),
            Err(err) => failed(&err),
        })
    }

    fn file_handle(&mut self, handle: Handle) -> Vec<u8> {
        self.next_handle += 1;
        let mut name = format!("h{}", self.next_handle).into_bytes();
        name.resize(name.len().max(self.handle_length), b'.');
        self.handles.insert(name.clone(), handle);
        name
    }

    /// `path` below the root, `None` for one with a `..` part or that is not UTF-8.
    fn local(&self, path: &[u8]) -> Option<PathBuf> {
        let path = std::str::from_utf8(path).ok()?;
        let mut local = self.root.clone();
        for part in path.split('/') {
            match part {
                "" | "." => {}
                ".." => return None,
                part => local.push(part),
            }
        }
        Some(local)
    }
}

fn ok() -> Reply {
    Reply::Status {
        code: status::OK,
        message: "Success".into(),
    }
}

fn denied() -> Reply {
    Reply::Status {
        code: status::PERMISSION_DENIED,
        message: "the path leaves the folder".into(),
    }
}

fn bad_handle() -> Reply {
    Reply::Status {
        code: status::FAILURE,
        message: "no such handle".into(),
    }
}

fn unsupported() -> Reply {
    Reply::Status {
        code: status::OP_UNSUPPORTED,
        message: "not supported".into(),
    }
}

fn failed(err: &std::io::Error) -> Reply {
    let code = match err.kind() {
        std::io::ErrorKind::NotFound => status::NO_SUCH_FILE,
        std::io::ErrorKind::PermissionDenied => status::PERMISSION_DENIED,
        _ => status::FAILURE,
    };
    Reply::Status {
        code,
        message: err.to_string(),
    }
}

fn attrs_of(meta: &std::fs::Metadata) -> Attrs {
    let kind = if meta.file_type().is_symlink() {
        TYPE_LINK
    } else if meta.is_dir() {
        TYPE_DIRECTORY
    } else {
        TYPE_FILE
    };
    let mode = mode_of(meta) & 0o7777;
    let seconds = |at: std::io::Result<SystemTime>| {
        at.ok()
            .and_then(|at| at.duration_since(SystemTime::UNIX_EPOCH).ok())
            .map_or(0, |since| {
                u32::try_from(since.as_secs()).unwrap_or(u32::MAX)
            })
    };
    Attrs {
        size: Some(meta.len()),
        owner: Some((1000, 1000)),
        permissions: Some(kind | mode),
        times: Some((seconds(meta.accessed()), seconds(meta.modified()))),
    }
}

#[cfg(unix)]
fn mode_of(meta: &std::fs::Metadata) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    meta.permissions().mode()
}

#[cfg(not(unix))]
fn mode_of(meta: &std::fs::Metadata) -> u32 {
    match (meta.is_dir(), meta.permissions().readonly()) {
        (true, _) => 0o755,
        (false, true) => 0o444,
        (false, false) => 0o644,
    }
}

fn set_attrs(path: &Path, attrs: &Attrs) -> std::io::Result<()> {
    if let Some(mode) = attrs.permissions {
        set_mode(path, mode & 0o7777)?;
    }
    if let Some((_, mtime)) = attrs.times {
        let file = OpenOptions::new().write(true).open(path)?;
        file.set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(u64::from(mtime)))?;
    }
    Ok(())
}

#[cfg(unix)]
fn set_mode(path: &Path, mode: u32) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
}

#[cfg(not(unix))]
fn set_mode(path: &Path, mode: u32) -> std::io::Result<()> {
    let mut permissions = std::fs::metadata(path)?.permissions();
    permissions.set_readonly(mode & 0o200 == 0);
    std::fs::set_permissions(path, permissions)
}

fn names_in(path: &Path) -> std::io::Result<Vec<Name>> {
    let mut names = Vec::new();
    for entry in std::fs::read_dir(path)? {
        let entry = entry?;
        let meta = std::fs::symlink_metadata(entry.path())?;
        let filename = entry
            .file_name()
            .to_string_lossy()
            .into_owned()
            .into_bytes();
        names.push(Name {
            longname: filename.clone(),
            filename,
            attrs: attrs_of(&meta),
        });
    }
    // OpenSSH sends `.` and `..` first, and a client leaves them out.
    for dot in [&b"."[..], b".."] {
        names.insert(
            0,
            Name {
                filename: dot.to_vec(),
                longname: dot.to_vec(),
                attrs: Attrs {
                    permissions: Some(TYPE_DIRECTORY | 0o755),
                    ..Attrs::default()
                },
            },
        );
    }
    Ok(names)
}
