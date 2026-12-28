//! The backend of a `directory` block: a local folder that replaces the server, for tests,
//! examples and local work (`rule:core-classes/file-transfer`).
//!
//! Every member reads and changes the folder through a door of [`nvs_runtime::capability`]
//! (`rule:security/capability-check-at-the-door`), as `Core\IO` does. So each read asks `fs.read`
//! for its own path, each change asks `fs.write`, and every file is opened beneath its folder
//! (`rule:security/writes-open-beneath-a-handle`), so a link inside the folder cannot lead out of
//! it. `open` asks `fs.read` for the folder itself, and the folder must exist.
//!
//! **A path is judged twice.** [`super::judge`] judged it as every backend's path is. Here each
//! part is also refused when it is `.`, or has a `\` or a `:`, since Windows reads those as a
//! separator or a drive, and the same block behaves the same way on every system. Then each part
//! is joined to the folder as one name.
//!
//! **A link is reported and never followed.** A listing reads each name's kind without following
//! a link, so a link is an entry whose `isLink()` is `true`, with no size, time or permissions,
//! and `walk` does not enter it. `metadata` and `exists` read the kind from the listing of the
//! parent folder, so a link there is reported the same way. A link whose target the program may
//! not read is left out of the listing, as `Core\IO::list` leaves it out, so `exists` is `false`
//! for it. That costs one listing of the parent folder per `metadata` or `exists` call.
//!
//! **What differs from a server.** A listing comes in name order, because the door sorts it. The
//! permissions are `null` on Windows, which has no Unix permission bits, and `setPermissions` on
//! Windows sets the file read-only when the owner's write bit is clear. `setPermissions` and
//! `setModifiedAt` change a file and not a folder.
//!
//! What it spends: the folder's path, and nothing between calls. A listing reads the attributes of
//! each name, one `stat` per name. The files are read with blocking calls, because a directory
//! block serves tests and local work and never a server's requests in production.

use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use nvs_config::capability::Scope;
use nvs_runtime::{Ctx, Fault};

use super::{CHUNK, Download, Item, Kind, Transport, Upload, WriteMode, io};

/// The folder of a `directory` block.
#[derive(Clone, Debug)]
pub(super) struct Directory {
    /// The folder, absolute: the boot made it absolute against the file that wrote it.
    root: PathBuf,
}

impl Directory {
    /// The folder `root` of the block `endpoint`, once `fs.read` grants it and it exists.
    ///
    /// # Errors
    ///
    /// A catchable `RuntimeError` when `fs.read` does not grant the folder, and an `IOError`
    /// when it is not a folder that exists.
    pub(super) fn open(
        ctx: &Ctx,
        root: PathBuf,
        endpoint: &str,
        member: &str,
    ) -> Result<Self, Fault> {
        nvs_runtime::capability::require(ctx, nvs_config::Cap::FsRead, Scope::Path(&root), member)?;
        let found = nvs_runtime::capability::metadata_if_present(ctx, &root, member)?;
        if !found.is_some_and(|found| found.is_dir()) {
            return Err(io(format!(
                "{member}: the directory {} of `[file_transfer.{endpoint}]` does not exist",
                root.display()
            )));
        }
        Ok(Self { root })
    }

    /// The file `path` names below the folder, each part checked once more.
    ///
    /// # Errors
    ///
    /// A catchable `RuntimeError` for a part that is `.`, or has a `\` or a `:`.
    fn at(&self, path: &str, member: &str) -> Result<PathBuf, Fault> {
        let mut at = self.root.clone();
        if path.is_empty() {
            return Ok(at);
        }
        for part in path.split('/') {
            if part == "." || part.contains(['\\', ':']) {
                return Err(Fault::thrown(format!(
                    "{member}: the path {path:?} is not allowed: a `directory` block does not \
                     allow a `.` part, or a part with `\\` or `:`"
                )));
            }
            at.push(part);
        }
        Ok(at)
    }
}

/// The [`Item`] of `metadata`, named `name`.
fn item_of(name: String, metadata: &nvs_runtime::capability::Metadata) -> Item {
    let kind = metadata.file_type();
    let kind = if kind.is_symlink() {
        Kind::Link
    } else if kind.is_dir() {
        Kind::Directory
    } else if kind.is_file() {
        Kind::File
    } else {
        Kind::Other
    };
    Item {
        name,
        kind,
        size: (kind == Kind::File).then_some(metadata.len()),
        modified: metadata.modified().ok(),
        permissions: nvs_runtime::capability::mode_of(metadata),
    }
}

/// The [`Item`] of a link named `name`: a link is not followed, so nothing about its target is read.
fn link_item(name: String) -> Item {
    Item {
        name,
        kind: Kind::Link,
        size: None,
        modified: None,
        permissions: None,
    }
}

/// The last part of `path`, as an item's name.
fn name_of(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// The items of the folder `at`, whose listing is `names`.
///
/// The deadline is read once per name, because each name costs one `stat` and the size of the
/// folder may be a visitor's choice. Cost: one relaxed load per name.
///
/// # Errors
///
/// The door's for a name it cannot read, the memory limit's `FATAL` and the deadline's.
fn items_of(
    ctx: &Ctx,
    at: &Path,
    names: Vec<nvs_runtime::capability::Entry>,
    member: &str,
) -> Result<Vec<Item>, Fault> {
    nvs_runtime::affordable(names.len().checked_mul(size_of::<Item>()), member)?;
    let mut items = Vec::with_capacity(names.len());
    for entry in names {
        nvs_runtime::poll_deadline(ctx, member)?;
        // A name that is no UTF-8 may grow threefold.
        super::room_for_item(&items, entry.name.len().saturating_mul(3), member)?;
        if entry.kind == nvs_runtime::capability::Kind::Link {
            items.push(link_item(entry.name.to_string_lossy().into_owned()));
            continue;
        }
        let path = at.join(&entry.name);
        // A name removed since the listing was read is left out, as a server's listing
        // would not have it.
        if let Some(metadata) = nvs_runtime::capability::metadata_if_present(ctx, &path, member)? {
            items.push(item_of(
                entry.name.to_string_lossy().into_owned(),
                &metadata,
            ));
        }
    }
    Ok(items)
}

impl Transport for Directory {
    fn list(&mut self, ctx: &mut Ctx, folder: &str, member: &str) -> Result<Vec<Item>, Fault> {
        let at = self.at(folder, member)?;
        let names = nvs_runtime::capability::read_dir(ctx, &at, member)?;
        items_of(ctx, &at, names, member)
    }

    fn stat(&mut self, ctx: &mut Ctx, path: &str, member: &str) -> Result<Option<Item>, Fault> {
        let at = self.at(path, member)?;
        if let (Some(parent), false) = (at.parent(), path.is_empty()) {
            let name = at.file_name().unwrap_or_default();
            // A parent that is missing or not a folder has no entry of that name.
            let folder = nvs_runtime::capability::metadata_if_present(ctx, parent, member)?;
            if !folder.is_some_and(|folder| folder.is_dir()) {
                return Ok(None);
            }
            let listed = nvs_runtime::capability::read_dir(ctx, parent, member)?;
            match listed.iter().find(|entry| entry.name == name) {
                None => return Ok(None),
                Some(entry) if entry.kind == nvs_runtime::capability::Kind::Link => {
                    return Ok(Some(link_item(name_of(&at))));
                }
                Some(_) => {}
            }
        }
        Ok(
            nvs_runtime::capability::metadata_if_present(ctx, &at, member)?
                .map(|metadata| item_of(name_of(&at), &metadata)),
        )
    }

    fn read_from(
        &mut self,
        ctx: &mut Ctx,
        path: &str,
        offset: u64,
        member: &str,
    ) -> Result<Box<dyn Download>, Fault> {
        let at = self.at(path, member)?;
        let mut file = nvs_runtime::capability::open_read(ctx, &at, member)?;
        if offset > 0 {
            file.seek(SeekFrom::Start(offset))
                .map_err(|err| nvs_runtime::capability::io_failure(member, &at, &err))?;
        }
        Ok(Box::new(FileDownload { file, path: at }))
    }

    fn write_to(
        &mut self,
        ctx: &mut Ctx,
        path: &str,
        mode: WriteMode,
        member: &str,
    ) -> Result<Box<dyn Upload>, Fault> {
        let at = self.at(path, member)?;
        let file = match mode {
            WriteMode::New => nvs_runtime::capability::create(ctx, &at, false, member)?,
            WriteMode::Replace => nvs_runtime::capability::create(ctx, &at, true, member)?,
            WriteMode::Append => nvs_runtime::capability::open(
                ctx,
                &at,
                nvs_runtime::capability::Access::Append,
                member,
            )?,
        };
        Ok(Box::new(FileUpload { file, path: at }))
    }

    fn rename(&mut self, ctx: &mut Ctx, from: &str, to: &str, member: &str) -> Result<(), Fault> {
        let (from, to) = (self.at(from, member)?, self.at(to, member)?);
        nvs_runtime::capability::rename(ctx, &from, &to, member)
    }

    fn remove(&mut self, ctx: &mut Ctx, path: &str, member: &str) -> Result<(), Fault> {
        nvs_runtime::capability::remove_file(ctx, &self.at(path, member)?, member)
    }

    fn make_directory(&mut self, ctx: &mut Ctx, path: &str, member: &str) -> Result<(), Fault> {
        nvs_runtime::capability::create_dir(ctx, &self.at(path, member)?, member)
    }

    fn remove_directory(&mut self, ctx: &mut Ctx, path: &str, member: &str) -> Result<(), Fault> {
        nvs_runtime::capability::remove_dir(ctx, &self.at(path, member)?, member)
    }

    fn set_permissions(
        &mut self,
        ctx: &mut Ctx,
        path: &str,
        mode: u32,
        member: &str,
    ) -> Result<(), Fault> {
        let at = self.at(path, member)?;
        nvs_runtime::capability::set_attributes(ctx, &at, Some(mode), None, member)
    }

    fn set_modified(
        &mut self,
        ctx: &mut Ctx,
        path: &str,
        at: SystemTime,
        member: &str,
    ) -> Result<(), Fault> {
        let file = self.at(path, member)?;
        nvs_runtime::capability::set_attributes(ctx, &file, None, Some(at), member)
    }
}

/// A download of one file, read through the descriptor the door opened.
#[derive(Debug)]
struct FileDownload {
    file: nvs_runtime::capability::File,
    /// The file, as an error names it.
    path: PathBuf,
}

impl Download for FileDownload {
    /// The deadline is read once per chunk, because a file has no socket whose wait would read it.
    fn next(&mut self, ctx: &mut Ctx, member: &str) -> Result<Option<Vec<u8>>, Fault> {
        nvs_runtime::poll_deadline(ctx, member)?;
        let mut chunk = vec![0_u8; CHUNK];
        let mut filled = 0;
        while filled < CHUNK {
            match self.file.read(&mut chunk[filled..]) {
                Ok(0) => break,
                Ok(read) => filled += read,
                Err(err) if err.kind() == std::io::ErrorKind::Interrupted => {}
                Err(err) => {
                    return Err(nvs_runtime::capability::io_failure(
                        member, &self.path, &err,
                    ));
                }
            }
        }
        if filled == 0 {
            return Ok(None);
        }
        chunk.truncate(filled);
        Ok(Some(chunk))
    }
}

/// An upload to one file, written through the descriptor the door opened.
struct FileUpload {
    file: nvs_runtime::capability::File,
    /// The file, as an error names it.
    path: PathBuf,
}

impl Upload for FileUpload {
    fn write(&mut self, _ctx: &mut Ctx, bytes: &[u8], member: &str) -> Result<(), Fault> {
        self.file
            .write_all(bytes)
            .map_err(|err| nvs_runtime::capability::io_failure(member, &self.path, &err))
    }

    fn finish(mut self: Box<Self>, _ctx: &mut Ctx, member: &str) -> Result<(), Fault> {
        self.file
            .flush()
            .map_err(|err| nvs_runtime::capability::io_failure(member, &self.path, &err))
    }
}

#[cfg(test)]
mod tests {
    /// The names are read before the deadline here, so only the walk over them can stop.
    // covers: Core\FileTransfer\Connection::list
    #[cfg_attr(miri, ignore = "reads a directory, which Miri does not emulate")]
    #[test]
    fn the_items_of_a_directory_block_stop_at_an_expired_deadline() {
        const MEMBER: &str = "Core\\FileTransfer\\Connection::list";
        let dir = nvs_repo::scratch("directory-block-deadline");
        std::fs::write(dir.path().join("a.txt"), b"").expect("a file");
        let mut ctx = nvs_runtime::Ctx::buffered();
        ctx.set_config(crate::tests::granting(
            "[capabilities.fs]\nread = true\nwrite = []\n",
        ));
        let names = || nvs_runtime::capability::read_dir(&ctx, dir.path(), MEMBER);
        let (first, second) = (names().expect("a listing"), names().expect("a listing"));
        let items = super::items_of(&ctx, dir.path(), first, MEMBER);
        assert_eq!(items.expect("the items").len(), 1);
        ctx.expire_deadline();
        match super::items_of(&ctx, dir.path(), second, MEMBER) {
            Err(nvs_runtime::Fault::Fatal(message)) => {
                assert!(message.contains(MEMBER), "{message}");
            }
            other => panic!(
                "the listing ended with {:?}",
                other.map(|items| items.len())
            ),
        }
    }
}
