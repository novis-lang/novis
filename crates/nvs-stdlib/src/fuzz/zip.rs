//! The door to the reader of a zip archive, which is private to `crate::zip`.
//! This module is that one's child, so it reads the archive the way
//! `Core\Zip::entries` and `Core\Zip::read` do, with no wider visibility.

use nvs_runtime::Ctx;

use super::{Archive, Bound, Budget, directory};
use crate::fuzz::verdict;

/// The most folders one entry's name may nest.
pub const ZIP_MAX_FOLDERS: usize = super::MAX_FOLDERS;

/// One entry of an archive [`zip_read`] accepted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ZipEntry {
    /// The entry's name.
    pub name: String,
    /// How many compressed octets the directory gives it.
    pub compressed: usize,
    /// Where its local header begins.
    pub at: u64,
    /// The CRC-32 the directory gives it.
    pub crc: u32,
    /// What it decompressed to, or `None` where the reader refused it.
    pub data: Option<Vec<u8>>,
}

/// The entries of `archive`, or `None` where the reader refuses the archive.
/// Every entry is read under one budget of `bytes` octets in total and `ratio`
/// times its compressed size.
///
/// # Panics
///
/// On a `FATAL`, which is a bug.
#[must_use]
pub fn zip_read(archive: &[u8], bytes: u64, ratio: u64) -> Option<Vec<ZipEntry>> {
    let mut ctx = Ctx::buffered();
    let mut archive = Archive::slice(archive, "zip_read");
    let entries = verdict(directory(&mut ctx, &mut archive))?;
    let mut budget = Budget::new(Bound { bytes, ratio });
    Some(
        entries
            .iter()
            .map(|entry| ZipEntry {
                name: entry.name.clone(),
                compressed: entry.compressed,
                at: entry.at,
                crc: entry.crc,
                data: verdict(budget.read_from(&mut ctx, &mut archive, entry)),
            })
            .collect(),
    )
}
