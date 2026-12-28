//! The beneath walk (`rule:security/writes-open-beneath-a-handle`) for an extension's
//! `wasi:filesystem` alone.
//!
//! The WASI layer in `nvs-ext` has already resolved each path and checked it against the
//! instance's preopens, so nothing here checks a grant. Each call refuses the folders no program
//! uses, whatever a preopen covers ([`crate::reserved`]): the compile cache and the reload
//! endpoint. It then opens the resolved path one level at a time, and a level that became a link
//! after the check fails the call. Every `Core\IO` door goes through [`crate::capability`]
//! instead, which checks the grant first.
//!
//! A refused call gives `PermissionDenied`, which a guest reads as `access`.
//!
//! **Cost:** the comparison of [`crate::reserved`] per call, and per entry of a listing.

use std::fs::{File, Metadata};
use std::io;
use std::path::Path;

use crate::{beneath, reserved};

pub use crate::beneath::{Entry, Kind, Open};

/// The error for a path inside a reserved folder.
fn usable(path: &Path) -> io::Result<()> {
    reserved::holding(path).map_or(Ok(()), |folder| Err(refusal(folder.name)))
}

/// [`usable`] for a call that moves, replaces or removes the name itself.
fn changeable(path: &Path) -> io::Result<()> {
    usable(path)?;
    reserved::on_the_way(path).map_or(Ok(()), |folder| Err(refusal(folder.name)))
}

fn refusal(name: &str) -> io::Error {
    io::Error::new(
        io::ErrorKind::PermissionDenied,
        format!("no program or extension can use {name}"),
    )
}

/// Opens the file at the resolved `path` as `how` says.
///
/// # Errors
///
/// `PermissionDenied` for a reserved folder, or the walk's error.
pub fn open_with(path: &Path, how: Open) -> io::Result<File> {
    usable(path)?;
    beneath::open_with(path, how)
}

/// Creates the one folder `path` names.
///
/// # Errors
///
/// As [`open_with`].
pub fn create_dir(path: &Path) -> io::Result<()> {
    usable(path)?;
    beneath::create_dir(path)
}

/// Moves the name `from` to the name `to`.
///
/// # Errors
///
/// As [`open_with`], and `PermissionDenied` where either name leads to a reserved folder.
pub fn rename(from: &Path, to: &Path) -> io::Result<()> {
    changeable(from)?;
    changeable(to)?;
    beneath::rename(from, to)
}

/// Removes the file or link `path` names.
///
/// # Errors
///
/// As [`rename`], for its one name.
pub fn remove_file(path: &Path) -> io::Result<()> {
    changeable(path)?;
    beneath::remove_file(path)
}

/// Removes the empty folder `path` names.
///
/// # Errors
///
/// As [`rename`], for its one name.
pub fn remove_dir(path: &Path) -> io::Result<()> {
    changeable(path)?;
    beneath::remove_dir(path)
}

/// Reads the metadata of what `path` names, which is not a link.
///
/// # Errors
///
/// As [`open_with`].
pub fn metadata(path: &Path) -> io::Result<Metadata> {
    usable(path)?;
    beneath::metadata(path)
}

/// Reads the metadata of the entry `path` names, a link as the link.
///
/// # Errors
///
/// As [`open_with`].
pub fn entry_metadata(path: &Path) -> io::Result<Metadata> {
    usable(path)?;
    beneath::entry_metadata(path)
}

/// Lists the folder at `path`, without the reserved folders in it.
///
/// No epoch tick reaches a guest inside a host call, so `stopped` is called once per entry as the
/// folder is read and once more as the entry is compared. The listing ends at the first `true`.
///
/// # Errors
///
/// As [`open_with`], and `Interrupted` when `stopped` returned `true`.
pub fn list(path: &Path, stopped: &dyn Fn() -> bool) -> io::Result<Vec<Entry>> {
    usable(path)?;
    let mut entries = beneath::list(path, stopped)?;
    let mut ended = false;
    entries.retain(|entry| {
        ended = ended || stopped();
        !ended && reserved::holding(&path.join(&entry.name)).is_none()
    });
    if ended {
        return Err(beneath::ListingStopped.into());
    }
    Ok(entries)
}
