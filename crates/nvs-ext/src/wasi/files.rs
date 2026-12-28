//! `wasi:filesystem` over an instance's preopens: the roots of its effective set
//! (`rule:security/extension-grants-are-an-intersection`), each a directory descriptor named by its
//! canonical absolute path.
//!
//! **A path a guest writes is resolved one name at a time** under the directory it is relative
//! to, and refused the moment a step leaves that directory's root
//! (`rule:security/path-scope-canonicalise-then-prefix`). Each name is canonicalised by
//! [`nvs_config::capability::resolved`], the one implementation the rule allows, so a link is
//! followed to its target and that target is what the prefix check compares; a link planted under
//! a root does not carry the root's grant out of it. `..` pops a name off a path that is already
//! canonical, so it is the physical parent. A step that is still a link after resolution leads
//! nowhere, and is refused rather than followed: opening it to create a file would create its
//! target, wherever that is. An absolute path is refused, and so is a name with a `\` or a NUL in
//! it, and on Windows one with a `:`.
//!
//! **The length and the time of that walk are bounded.** A path longer than any system opens
//! ([`PATH_BYTES`]) answers `name-too-long` before it is split. A name below a folder that is not
//! there is added with no system call, and each other name asks the request's limits first, because
//! no epoch tick reaches a guest inside a host call. A spent request answers `interrupted`, and the
//! next tick ends the guest.
//!
//! The last name of a path an operation acts on itself — `unlink-file-at`, `remove-directory-at`,
//! `rename-at`, `create-directory-at` and `stat-at` without `symlink-follow` — is not resolved, so
//! removing a link removes the link. A root itself is never removed or renamed.
//!
//! **A `read` root is read-only.** Every call that would write under it — opening for writing,
//! creating or truncating a file, making, removing or renaming an entry — answers `read-only`. A
//! descriptor opened without `write` answers `bad-descriptor` to a write.
//!
//! Decisions `rule:security/extension-grants-are-an-intersection` leaves to this module, under
//! the priority ordering:
//!
//! - **Links are never made or read.** `symlink-at`, `link-at` and `readlink-at` answer
//!   `not-permitted`: a guest that could make a link could aim it outside its root, and the check
//!   above would refuse it on every use anyway. `set-times` and `set-times-at` answer the same.
//! - **A file is opened beneath a handle, as a `Core\IO` door opens one**
//!   (`rule:security/writes-open-beneath-a-handle`). Opening a file, `create-directory-at`,
//!   `rename-at`, `unlink-file-at`, `remove-directory-at`, `stat-at`, `stat` of a directory and
//!   `read-directory` hand the checked path to a [`Budget`] method each, and the server walks it
//!   one level at a time, so a folder replaced by a link after the check fails the call.
//! - **Every call runs to its end on the request's core**, as a `Core\IO` call does, and a read
//!   returns at most [`PERMIT`] bytes at once.
//!
//! - **An open file counts against its request.** Each open asks [`Budget::claim_file`] first, and a
//!   request that may have no more files open answers `quota`. The process has one table of
//!   descriptors for all requests, so the cap of the resource table alone would let one guest fill
//!   it.
//!
//! Cost: a few paths per descriptor and one open file per file descriptor, freed when the guest
//! drops it or the instance goes. A directory listing is read whole when the guest asks for it, and
//! kept until the guest drops its stream.

use std::collections::hash_map::DefaultHasher;
use std::fs::{self, File, Metadata};
use std::hash::{Hash, Hasher};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use nvs_config::capability::PATH_BYTES;
use nvs_config::resolve::{Disk, Files};
use wasmtime::component::Resource;
use wasmtime_wasi_io::async_trait;
use wasmtime_wasi_io::bytes::Bytes;
use wasmtime_wasi_io::poll::Pollable;
use wasmtime_wasi_io::streams::{
    DynInputStream, DynOutputStream, InputStream, OutputStream, StreamError, StreamResult,
};

use super::bindings::wasi::clocks::wall_clock::Datetime;
use super::bindings::wasi::filesystem::{preopens, types};
use super::{Context, PERMIT};
use crate::call::{Budget, FileOpen, FileSlot, ListedKind};
use crate::grants::Effective;

use types::{
    Advice, DescriptorFlags, DescriptorStat, DescriptorType, DirectoryEntry, ErrorCode,
    MetadataHashValue, NewTimestamp, OpenFlags, PathFlags,
};

/// One root a guest may open: its canonical path, and whether it may write under it.
#[derive(Debug)]
pub(crate) struct Root {
    path: PathBuf,
    writable: bool,
}

/// `reach`'s roots, each `read` root read-only and each `write` root read-write.
pub(super) fn roots(reach: &Effective) -> Vec<Arc<Root>> {
    let read = reach.read.iter().map(|path| (path, false));
    let write = reach.write.iter().map(|path| (path, true));
    read.chain(write)
        .map(|(path, writable)| {
            Arc::new(Root {
                path: path.clone(),
                writable,
            })
        })
        .collect()
}

/// An open file and its place in what the request may have open. A descriptor and each stream made
/// from it share one, so the place goes back when the last of them is dropped.
#[derive(Debug)]
struct Opened {
    file: File,
    _slot: FileSlot,
}

/// A descriptor a guest holds: a directory or an open file, under the root it was reached from.
#[derive(Debug)]
#[allow(
    unreachable_pub,
    reason = "`bindgen!` re-exports it as `wasi:filesystem/types.descriptor`, which a type only the crate sees cannot be"
)]
pub struct Descriptor {
    root: Arc<Root>,
    path: PathBuf,
    flags: DescriptorFlags,
    file: Option<Arc<Opened>>,
}

/// A directory's entries, read when the guest asked for them, in name order.
#[derive(Debug)]
#[allow(
    unreachable_pub,
    reason = "`bindgen!` re-exports it as `wasi:filesystem/types.directory-entry-stream`, as `Descriptor`"
)]
pub struct Entries(std::vec::IntoIter<DirectoryEntry>);

/// What a descriptor call answers.
type Answer<T> = wasmtime::Result<Result<T, ErrorCode>>;

/// How the last name of a path is treated.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Last {
    /// Resolved like every other name.
    Follow,
    /// Kept as written, because the operation acts on that entry itself.
    Keep,
}

impl Descriptor {
    /// The directory `path` under `root`.
    fn dir(root: Arc<Root>, path: PathBuf) -> Self {
        let flags = if root.writable {
            DescriptorFlags::READ | DescriptorFlags::MUTATE_DIRECTORY
        } else {
            DescriptorFlags::READ
        };
        Self {
            root,
            path,
            flags,
            file: None,
        }
    }

    /// The open file, or `bad-descriptor` for a directory or a file not opened as `need` asks.
    fn file(&self, need: DescriptorFlags) -> Result<&File, ErrorCode> {
        match &self.file {
            Some(opened) if self.flags.contains(need) => Ok(&opened.file),
            Some(_) => Err(ErrorCode::BadDescriptor),
            None => Err(ErrorCode::IsDirectory),
        }
    }

    /// `read-only` unless this descriptor's root may be written under.
    fn writable(&self) -> Result<(), ErrorCode> {
        if self.root.writable {
            Ok(())
        } else {
            Err(ErrorCode::ReadOnly)
        }
    }

    /// The open file's metadata, or the directory's read by `budget` beneath a handle.
    fn metadata(&self, budget: &dyn Budget) -> io::Result<Metadata> {
        match &self.file {
            Some(opened) => opened.file.metadata(),
            None => budget.metadata(&self.path, true),
        }
    }

    /// Where `path`, written relative to this directory, leads. The module's documentation says
    /// how the walk is bounded.
    fn reach(&self, budget: &dyn Budget, path: &str, last: Last) -> Result<PathBuf, ErrorCode> {
        if self.file.is_some() {
            return Err(ErrorCode::NotDirectory);
        }
        if path.len() > PATH_BYTES {
            return Err(ErrorCode::NameTooLong);
        }
        if path.is_empty() {
            return Err(ErrorCode::NoEntry);
        }
        if path.starts_with('/') {
            return Err(ErrorCode::NotPermitted);
        }
        let written = path
            .split('/')
            .filter(|name| !name.is_empty() && *name != ".");
        if written.clone().any(refused_name) {
            return Err(ErrorCode::Invalid);
        }
        let mut names = written.peekable();
        let mut at = self.path.clone();
        // How many of the last names of `at` are not there. Nothing is below a missing one, so no
        // link can be either.
        let mut missing = 0_usize;
        while let Some(name) = names.next() {
            if name == ".." {
                at.pop();
                missing = missing.saturating_sub(1);
            } else if missing > 0 {
                at.push(name);
                missing += 1;
            } else if last == Last::Keep && names.peek().is_none() {
                at.push(name);
                break;
            } else {
                if budget.cpu_spent() || budget.memory_spent() {
                    return Err(ErrorCode::Interrupted);
                }
                at = step(&at.join(name))?;
                missing = usize::from(Disk.missing(&at));
            }
            if !at.starts_with(&self.root.path) {
                return Err(ErrorCode::NotPermitted);
            }
        }
        Ok(at)
    }

    /// Where `path` leads, for an operation that changes the entry it names: under a root that
    /// may be written, and never the root itself.
    fn reach_entry(&self, budget: &dyn Budget, path: &str) -> Result<PathBuf, ErrorCode> {
        self.writable()?;
        let at = self.reach(budget, path, Last::Keep)?;
        if at == self.root.path {
            return Err(ErrorCode::NotPermitted);
        }
        Ok(at)
    }

    /// The file or directory `path` names, opened as `how` and `flags` ask. `budget` opens a
    /// file beneath a handle.
    fn open(
        &self,
        budget: &dyn Budget,
        path: &str,
        how: OpenFlags,
        flags: DescriptorFlags,
    ) -> Result<Self, ErrorCode> {
        let creates = how.intersects(OpenFlags::CREATE | OpenFlags::TRUNCATE);
        let writes = flags.contains(DescriptorFlags::WRITE);
        if creates || writes || flags.contains(DescriptorFlags::MUTATE_DIRECTORY) {
            self.writable()?;
        }
        let at = self.reach(budget, path, Last::Follow)?;
        match fs::metadata(&at) {
            Ok(meta) if meta.is_dir() => {
                if how.contains(OpenFlags::CREATE | OpenFlags::EXCLUSIVE) {
                    return Err(ErrorCode::Exist);
                }
                if writes {
                    return Err(ErrorCode::IsDirectory);
                }
                Ok(Self::dir(Arc::clone(&self.root), at))
            }
            Ok(_) if how.contains(OpenFlags::DIRECTORY) => Err(ErrorCode::NotDirectory),
            Err(err) if how.contains(OpenFlags::DIRECTORY) => Err(code(&err)),
            _ => {
                let opening = FileOpen {
                    read: true,
                    write: writes || creates,
                    create: how.contains(OpenFlags::CREATE),
                    exclusive: how.contains(OpenFlags::CREATE | OpenFlags::EXCLUSIVE),
                    truncate: how.contains(OpenFlags::TRUNCATE),
                };
                let slot = budget.claim_file().ok_or(ErrorCode::Quota)?;
                let file = budget.open_file(&at, opening).map_err(|err| code(&err))?;
                let kept = DescriptorFlags::READ | DescriptorFlags::WRITE;
                Ok(Self {
                    root: Arc::clone(&self.root),
                    path: at,
                    flags: (flags & kept) | DescriptorFlags::READ,
                    file: Some(Arc::new(Opened { file, _slot: slot })),
                })
            }
        }
    }
}

/// A name no path a guest writes may hold, on every platform: a `\`, a NUL or a `:`, a Windows
/// device name, and a name Windows reads as another
/// (`nvs_config::capability::alias_component`). Each is refused by its text, before the walk
/// asks the file system about it, the same as a door refuses it.
fn refused_name(name: &str) -> bool {
    name.contains(['\\', '\0', ':'])
        || nvs_config::capability::is_reserved_device(name)
        || nvs_config::capability::alias_component(name).is_some()
}

/// `path` canonicalised, or its deepest existing ancestor canonicalised with the rest re-appended.
/// A result that is a link is one that leads nowhere, and is refused.
fn step(path: &Path) -> Result<PathBuf, ErrorCode> {
    let at = nvs_config::capability::resolved(path, &Disk).ok_or(ErrorCode::NoEntry)?;
    if fs::symlink_metadata(&at).is_ok_and(|meta| meta.file_type().is_symlink()) {
        return Err(ErrorCode::NotPermitted);
    }
    Ok(at)
}

/// The WASI error an operating-system error is.
fn code(err: &io::Error) -> ErrorCode {
    match err.kind() {
        io::ErrorKind::NotFound => ErrorCode::NoEntry,
        io::ErrorKind::PermissionDenied => ErrorCode::Access,
        io::ErrorKind::AlreadyExists => ErrorCode::Exist,
        io::ErrorKind::NotADirectory => ErrorCode::NotDirectory,
        io::ErrorKind::IsADirectory => ErrorCode::IsDirectory,
        io::ErrorKind::DirectoryNotEmpty => ErrorCode::NotEmpty,
        io::ErrorKind::InvalidInput | io::ErrorKind::InvalidFilename => ErrorCode::Invalid,
        io::ErrorKind::ReadOnlyFilesystem => ErrorCode::ReadOnly,
        io::ErrorKind::StorageFull => ErrorCode::InsufficientSpace,
        io::ErrorKind::Unsupported => ErrorCode::Unsupported,
        io::ErrorKind::Interrupted => ErrorCode::Interrupted,
        _ => ErrorCode::Io,
    }
}

fn kind(kind: fs::FileType) -> DescriptorType {
    if kind.is_dir() {
        DescriptorType::Directory
    } else if kind.is_file() {
        DescriptorType::RegularFile
    } else if kind.is_symlink() {
        DescriptorType::SymbolicLink
    } else {
        DescriptorType::Unknown
    }
}

fn datetime(time: io::Result<SystemTime>) -> Option<Datetime> {
    let since = time.ok()?.duration_since(UNIX_EPOCH).ok()?;
    Some(Datetime {
        seconds: since.as_secs(),
        nanoseconds: since.subsec_nanos(),
    })
}

fn stat(meta: &Metadata) -> DescriptorStat {
    DescriptorStat {
        type_: kind(meta.file_type()),
        link_count: 1,
        size: meta.len(),
        data_access_timestamp: datetime(meta.accessed()),
        data_modification_timestamp: datetime(meta.modified()),
        status_change_timestamp: None,
    }
}

/// A value that is the same for one file while it is unchanged: its path, size and modification
/// time hashed.
fn hash(path: &Path, meta: &Metadata) -> MetadataHashValue {
    let mut lower = DefaultHasher::new();
    path.hash(&mut lower);
    meta.len().hash(&mut lower);
    meta.modified().ok().hash(&mut lower);
    let lower = lower.finish();
    let mut upper = DefaultHasher::new();
    lower.hash(&mut upper);
    path.hash(&mut upper);
    MetadataHashValue {
        lower,
        upper: upper.finish(),
    }
}

#[cfg(unix)]
fn read_at(file: &File, out: &mut [u8], offset: u64) -> io::Result<usize> {
    std::os::unix::fs::FileExt::read_at(file, out, offset)
}

#[cfg(windows)]
fn read_at(file: &File, out: &mut [u8], offset: u64) -> io::Result<usize> {
    std::os::windows::fs::FileExt::seek_read(file, out, offset)
}

#[cfg(unix)]
fn write_at(file: &File, bytes: &[u8], offset: u64) -> io::Result<usize> {
    std::os::unix::fs::FileExt::write_at(file, bytes, offset)
}

#[cfg(windows)]
fn write_at(file: &File, bytes: &[u8], offset: u64) -> io::Result<usize> {
    std::os::windows::fs::FileExt::seek_write(file, bytes, offset)
}

/// Writes all of `bytes` at `offset`.
fn write_all_at(file: &File, mut bytes: &[u8], mut offset: u64) -> io::Result<()> {
    while !bytes.is_empty() {
        match write_at(file, bytes, offset)? {
            0 => return Err(io::ErrorKind::WriteZero.into()),
            written => {
                bytes = &bytes[written..];
                offset += written as u64;
            }
        }
    }
    Ok(())
}

/// At most `len` bytes of `file` from `offset`, and whether the read reached its end.
fn read_some(file: &File, len: u64, offset: u64) -> io::Result<(Vec<u8>, bool)> {
    let len = usize::try_from(len).unwrap_or(usize::MAX).min(PERMIT);
    let mut out = vec![0; len];
    let read = read_at(file, &mut out, offset)?;
    out.truncate(read);
    Ok((out, read < len))
}

/// A file read from `offset` on.
struct Reader {
    opened: Arc<Opened>,
    offset: u64,
}

#[async_trait]
impl Pollable for Reader {
    async fn ready(&mut self) {}
}

impl InputStream for Reader {
    fn read(&mut self, size: usize) -> StreamResult<Bytes> {
        let (bytes, _) = read_some(&self.opened.file, size as u64, self.offset)
            .map_err(|err| StreamError::LastOperationFailed(err.into()))?;
        if bytes.is_empty() && size > 0 {
            return Err(StreamError::Closed);
        }
        self.offset += bytes.len() as u64;
        Ok(Bytes::from(bytes))
    }
}

/// A file written from `offset` on, or at its end each time for `None`.
struct Writer {
    opened: Arc<Opened>,
    offset: Option<u64>,
}

#[async_trait]
impl Pollable for Writer {
    async fn ready(&mut self) {}
}

impl OutputStream for Writer {
    fn write(&mut self, bytes: Bytes) -> StreamResult<()> {
        let failed = |err: io::Error| StreamError::LastOperationFailed(err.into());
        let offset = match self.offset {
            Some(offset) => offset,
            None => self.opened.file.metadata().map_err(failed)?.len(),
        };
        write_all_at(&self.opened.file, &bytes, offset).map_err(failed)?;
        if let Some(offset) = &mut self.offset {
            *offset += bytes.len() as u64;
        }
        Ok(())
    }

    fn flush(&mut self) -> StreamResult<()> {
        Ok(())
    }

    fn check_write(&mut self) -> StreamResult<usize> {
        Ok(PERMIT)
    }
}

impl preopens::Host for Context {
    fn get_directories(&mut self) -> wasmtime::Result<Vec<(Resource<Descriptor>, String)>> {
        let mut out = Vec::new();
        for root in &self.preopens {
            if !fs::metadata(&root.path).is_ok_and(|meta| meta.is_dir()) {
                continue;
            }
            let name = root.path.to_string_lossy().into_owned();
            let dir = Descriptor::dir(Arc::clone(root), root.path.clone());
            out.push((self.table.push(dir)?, name));
        }
        Ok(out)
    }
}

impl types::Host for Context {
    fn filesystem_error_code(
        &mut self,
        err: Resource<wasmtime_wasi_io::streams::Error>,
    ) -> wasmtime::Result<Option<ErrorCode>> {
        Ok(self.table.get(&err)?.downcast_ref::<io::Error>().map(code))
    }
}

impl Context {
    fn descriptor(&self, fd: &Resource<Descriptor>) -> wasmtime::Result<&Descriptor> {
        Ok(self.table.get(fd)?)
    }

    /// `fd`'s open file, as [`Descriptor::file`] checks it, shared so a stream can keep it.
    fn shared(
        &self,
        fd: &Resource<Descriptor>,
        need: DescriptorFlags,
    ) -> wasmtime::Result<Result<Arc<Opened>, ErrorCode>> {
        let descriptor = self.descriptor(fd)?;
        Ok(descriptor
            .file(need)
            .map(|_| Arc::clone(descriptor.file.as_ref().expect("checked by `file`"))))
    }

    fn push_input(&mut self, stream: Reader) -> Answer<Resource<DynInputStream>> {
        let stream: DynInputStream = Box::new(stream);
        Ok(Ok(self.table.push(stream)?))
    }

    fn push_output(&mut self, stream: Writer) -> Answer<Resource<DynOutputStream>> {
        let stream: DynOutputStream = Box::new(stream);
        Ok(Ok(self.table.push(stream)?))
    }
}

/// `$answer`'s error, returned as the call's `error-code`.
macro_rules! check {
    ($answer:expr) => {
        match $answer {
            Ok(value) => value,
            Err(err) => return Ok(Err(err)),
        }
    };
}

impl types::HostDescriptor for Context {
    fn read_via_stream(
        &mut self,
        fd: Resource<Descriptor>,
        offset: u64,
    ) -> Answer<Resource<DynInputStream>> {
        let opened = check!(self.shared(&fd, DescriptorFlags::READ)?);
        self.push_input(Reader { opened, offset })
    }

    fn write_via_stream(
        &mut self,
        fd: Resource<Descriptor>,
        offset: u64,
    ) -> Answer<Resource<DynOutputStream>> {
        let opened = check!(self.shared(&fd, DescriptorFlags::WRITE)?);
        self.push_output(Writer {
            opened,
            offset: Some(offset),
        })
    }

    fn append_via_stream(&mut self, fd: Resource<Descriptor>) -> Answer<Resource<DynOutputStream>> {
        let opened = check!(self.shared(&fd, DescriptorFlags::WRITE)?);
        self.push_output(Writer {
            opened,
            offset: None,
        })
    }

    fn advise(&mut self, fd: Resource<Descriptor>, _: u64, _: u64, _: Advice) -> Answer<()> {
        check!(self.descriptor(&fd)?.file(DescriptorFlags::empty()));
        Ok(Ok(()))
    }

    fn sync_data(&mut self, fd: Resource<Descriptor>) -> Answer<()> {
        let descriptor = self.descriptor(&fd)?;
        Ok(match &descriptor.file {
            Some(opened) => opened.file.sync_data().map_err(|err| code(&err)),
            None => Ok(()),
        })
    }

    fn get_flags(&mut self, fd: Resource<Descriptor>) -> Answer<DescriptorFlags> {
        Ok(Ok(self.descriptor(&fd)?.flags))
    }

    fn get_type(&mut self, fd: Resource<Descriptor>) -> Answer<DescriptorType> {
        let descriptor = self.descriptor(&fd)?;
        Ok(descriptor
            .metadata(&*self.budget)
            .map(|meta| kind(meta.file_type()))
            .map_err(|err| code(&err)))
    }

    fn set_size(&mut self, fd: Resource<Descriptor>, size: u64) -> Answer<()> {
        let file = check!(self.descriptor(&fd)?.file(DescriptorFlags::WRITE));
        Ok(file.set_len(size).map_err(|err| code(&err)))
    }

    fn set_times(
        &mut self,
        _: Resource<Descriptor>,
        _: NewTimestamp,
        _: NewTimestamp,
    ) -> Answer<()> {
        Ok(Err(ErrorCode::NotPermitted))
    }

    fn read(&mut self, fd: Resource<Descriptor>, len: u64, offset: u64) -> Answer<(Vec<u8>, bool)> {
        let file = check!(self.descriptor(&fd)?.file(DescriptorFlags::READ));
        Ok(read_some(file, len, offset).map_err(|err| code(&err)))
    }

    fn write(&mut self, fd: Resource<Descriptor>, bytes: Vec<u8>, offset: u64) -> Answer<u64> {
        let file = check!(self.descriptor(&fd)?.file(DescriptorFlags::WRITE));
        Ok(write_all_at(file, &bytes, offset)
            .map(|()| bytes.len() as u64)
            .map_err(|err| code(&err)))
    }

    fn read_directory(&mut self, fd: Resource<Descriptor>) -> Answer<Resource<Entries>> {
        let descriptor = self.descriptor(&fd)?;
        if descriptor.file.is_some() {
            return Ok(Err(ErrorCode::NotDirectory));
        }
        let listing = check!(
            self.budget
                .read_dir(&descriptor.path)
                .map_err(|err| code(&err))
        );
        // The guest's list is a second one beside the host's, so it is asked for before it is made.
        let room = listing.len().saturating_mul(size_of::<DirectoryEntry>());
        if self.budget.left().is_some_and(|left| left < room as u64) {
            return Ok(Err(ErrorCode::InsufficientMemory));
        }
        let mut entries = Vec::with_capacity(listing.len());
        for entry in listing {
            let Ok(name) = entry.name.into_string() else {
                continue;
            };
            let type_ = match entry.kind {
                ListedKind::Dir => DescriptorType::Directory,
                ListedKind::File => DescriptorType::RegularFile,
                ListedKind::Link => DescriptorType::SymbolicLink,
                ListedKind::Other => DescriptorType::Unknown,
            };
            entries.push(DirectoryEntry { type_, name });
        }
        entries.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(Ok(self.table.push(Entries(entries.into_iter()))?))
    }

    fn sync(&mut self, fd: Resource<Descriptor>) -> Answer<()> {
        let descriptor = self.descriptor(&fd)?;
        Ok(match &descriptor.file {
            Some(opened) => opened.file.sync_all().map_err(|err| code(&err)),
            None => Ok(()),
        })
    }

    fn create_directory_at(&mut self, fd: Resource<Descriptor>, path: String) -> Answer<()> {
        let at = check!(self.descriptor(&fd)?.reach_entry(&*self.budget, &path));
        Ok(self.budget.create_dir(&at).map_err(|err| code(&err)))
    }

    fn stat(&mut self, fd: Resource<Descriptor>) -> Answer<DescriptorStat> {
        let descriptor = self.descriptor(&fd)?;
        Ok(descriptor
            .metadata(&*self.budget)
            .map(|meta| stat(&meta))
            .map_err(|err| code(&err)))
    }

    fn stat_at(
        &mut self,
        fd: Resource<Descriptor>,
        flags: PathFlags,
        path: String,
    ) -> Answer<DescriptorStat> {
        let descriptor = self.descriptor(&fd)?;
        let follow = flags.contains(PathFlags::SYMLINK_FOLLOW);
        let last = if follow { Last::Follow } else { Last::Keep };
        let at = check!(descriptor.reach(&*self.budget, &path, last));
        Ok(self
            .budget
            .metadata(&at, follow)
            .map(|meta| stat(&meta))
            .map_err(|err| code(&err)))
    }

    fn set_times_at(
        &mut self,
        _: Resource<Descriptor>,
        _: PathFlags,
        _: String,
        _: NewTimestamp,
        _: NewTimestamp,
    ) -> Answer<()> {
        Ok(Err(ErrorCode::NotPermitted))
    }

    fn link_at(
        &mut self,
        _: Resource<Descriptor>,
        _: PathFlags,
        _: String,
        _: Resource<Descriptor>,
        _: String,
    ) -> Answer<()> {
        Ok(Err(ErrorCode::NotPermitted))
    }

    fn open_at(
        &mut self,
        fd: Resource<Descriptor>,
        _: PathFlags,
        path: String,
        how: OpenFlags,
        flags: DescriptorFlags,
    ) -> Answer<Resource<Descriptor>> {
        let opened = check!(self.descriptor(&fd)?.open(&*self.budget, &path, how, flags));
        Ok(Ok(self.table.push(opened)?))
    }

    fn readlink_at(&mut self, _: Resource<Descriptor>, _: String) -> Answer<String> {
        Ok(Err(ErrorCode::NotPermitted))
    }

    fn remove_directory_at(&mut self, fd: Resource<Descriptor>, path: String) -> Answer<()> {
        let at = check!(self.descriptor(&fd)?.reach_entry(&*self.budget, &path));
        Ok(self.budget.remove_dir(&at).map_err(|err| code(&err)))
    }

    fn rename_at(
        &mut self,
        fd: Resource<Descriptor>,
        from: String,
        to_fd: Resource<Descriptor>,
        to: String,
    ) -> Answer<()> {
        let from = check!(self.descriptor(&fd)?.reach_entry(&*self.budget, &from));
        let to = check!(self.descriptor(&to_fd)?.reach_entry(&*self.budget, &to));
        Ok(self.budget.rename(&from, &to).map_err(|err| code(&err)))
    }

    fn symlink_at(&mut self, _: Resource<Descriptor>, _: String, _: String) -> Answer<()> {
        Ok(Err(ErrorCode::NotPermitted))
    }

    fn unlink_file_at(&mut self, fd: Resource<Descriptor>, path: String) -> Answer<()> {
        let at = check!(self.descriptor(&fd)?.reach_entry(&*self.budget, &path));
        Ok(self.budget.remove_file(&at).map_err(|err| code(&err)))
    }

    fn is_same_object(
        &mut self,
        a: Resource<Descriptor>,
        b: Resource<Descriptor>,
    ) -> wasmtime::Result<bool> {
        Ok(self.descriptor(&a)?.path == self.descriptor(&b)?.path)
    }

    fn metadata_hash(&mut self, fd: Resource<Descriptor>) -> Answer<MetadataHashValue> {
        let descriptor = self.descriptor(&fd)?;
        Ok(descriptor
            .metadata(&*self.budget)
            .map(|meta| hash(&descriptor.path, &meta))
            .map_err(|err| code(&err)))
    }

    fn metadata_hash_at(
        &mut self,
        fd: Resource<Descriptor>,
        flags: PathFlags,
        path: String,
    ) -> Answer<MetadataHashValue> {
        let descriptor = self.descriptor(&fd)?;
        let follow = flags.contains(PathFlags::SYMLINK_FOLLOW);
        let last = if follow { Last::Follow } else { Last::Keep };
        let at = check!(descriptor.reach(&*self.budget, &path, last));
        Ok(self
            .budget
            .metadata(&at, follow)
            .map(|meta| hash(&at, &meta))
            .map_err(|err| code(&err)))
    }

    fn drop(&mut self, fd: Resource<Descriptor>) -> wasmtime::Result<()> {
        self.table.delete(fd)?;
        Ok(())
    }
}

impl types::HostDirectoryEntryStream for Context {
    fn read_directory_entry(
        &mut self,
        entries: Resource<Entries>,
    ) -> Answer<Option<DirectoryEntry>> {
        Ok(Ok(self.table.get_mut(&entries)?.0.next()))
    }

    fn drop(&mut self, entries: Resource<Entries>) -> wasmtime::Result<()> {
        self.table.delete(entries)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::time::Duration;

    use nvs_config::capability::PATH_BYTES;
    use nvs_config::resolve::Disk;

    use super::{Descriptor, ErrorCode, Last, Root, refused_name};
    use crate::call::Meter;

    /// EXT-10's names: a guest's path component that is a device, a stream, a trailing dot or
    /// space, or an 8.3 short name is refused by its text on every platform, as a door refuses it.
    #[test]
    fn a_guest_name_windows_reads_as_another_is_refused_on_every_platform() {
        for name in [
            "CON",
            "nul.txt",
            "COM1",
            "LPT1.log",
            "a.txt:x",
            "a.txt.",
            "a.txt ",
            "PROBE~1.TXT",
            "a\\b",
        ] {
            assert!(refused_name(name), "`{name}` is refused");
        }
        for name in ["a.txt", "..", ".hidden", "notes~", "console"] {
            assert!(!refused_name(name), "`{name}` is a name");
        }
    }

    /// A directory descriptor of this crate's folder, whose root may be written under.
    fn here() -> Descriptor {
        let path = nvs_config::capability::resolved(Path::new("."), &Disk).expect("it resolves");
        let root = Root {
            path: path.clone(),
            writable: true,
        };
        Descriptor::dir(Arc::new(root), path)
    }

    /// A budget whose deadline no test reaches.
    fn meter() -> Meter {
        Meter::new(Duration::from_secs(3600), None)
    }

    /// The path, or the name of the error.
    fn led(at: Result<PathBuf, ErrorCode>) -> Result<PathBuf, &'static str> {
        at.map_err(|err| err.name())
    }

    #[test]
    fn a_long_path_of_a_guest_is_refused_before_it_is_split() {
        let meter = meter();
        // A step would answer `interrupted`.
        meter.set_memory_spent(true);
        for path in [
            "a".repeat(PATH_BYTES + 1),
            "a/".repeat(PATH_BYTES / 2 + 1),
            "../".repeat(PATH_BYTES),
        ] {
            for last in [Last::Follow, Last::Keep] {
                let at = here().reach(&meter, &path, last);
                assert_eq!(led(at), Err("name-too-long"));
            }
        }
    }

    /// The names below a folder that is not there cost no system call. The meter counts the steps,
    /// because each one asks it first.
    #[test]
    fn the_names_below_a_missing_folder_are_not_looked_up() {
        let meter = meter();
        meter.set_memory_spent_after(1);
        let names = PATH_BYTES / 2;
        let at = here().reach(&meter, &"q/".repeat(names), Last::Follow);
        let count = led(at).map(|at| at.components().count());
        assert_eq!(count, Ok(here().path.components().count() + names));
    }

    /// After a `..` returns to a folder that is there, the next name is a step again, so a link is
    /// resolved.
    #[test]
    fn a_name_after_a_climb_out_of_a_missing_folder_is_looked_up() {
        let meter = meter();
        meter.set_memory_spent_after(2);
        let at = here().reach(&meter, "q/r/../../src", Last::Follow);
        assert_eq!(led(at), Ok(here().path.join("src")));
        meter.set_memory_spent_after(1);
        let at = here().reach(&meter, "q/r/../../src", Last::Follow);
        assert_eq!(led(at), Err("interrupted"));
    }

    #[test]
    fn a_path_of_a_guest_stops_at_the_cpu_deadline() {
        let meter = Meter::new(Duration::ZERO, None);
        let path = "src/../".repeat(PATH_BYTES / 7);
        let at = here().reach(&meter, &path, Last::Follow);
        assert_eq!(led(at), Err("interrupted"));
    }
}
