use std::collections::BTreeSet;

use nvs_stdlib::fuzz::{self, ZIP_MAX_FOLDERS, ZipEntry};

/// How many bytes of a local header come before the entry's name.
const LOCAL_HEADER: usize = 30;

/// What one step of the input's total-output limit is worth, in bytes. The
/// largest limit is then several of the reader's 64 KiB blocks.
const LIMIT_STEP: usize = 4;

/// `Core\Zip`'s reader must not panic on any bytes, and an archive it accepts
/// must hold these properties. Each one is something an attacker could use:
///
/// - No name is empty, starts with a separator or a drive, has a `..`, `.` or
///   empty folder with either separator, or has a control character. Such a name
///   writes outside the destination, is a second name for another entry's file,
///   or forges a line of a log.
/// - No name nests more than [`ZIP_MAX_FOLDERS`] folders. Each folder costs a
///   walk of every folder above it.
/// - No name occurs twice. A check that looks at one entry and a reader that
///   takes the other would disagree about the content.
/// - No entry begins inside another one, by the sizes the directory gives.
///   Entries that share one compressed block give far more output than the
///   archive's size times the ratio.
/// - The entries that are read have no more compressed bytes together than the
///   archive has.
/// - An entry's output is at most its compressed size times the ratio, and the
///   output of all entries together is at most the byte limit. These two stop a
///   decompression bomb.
/// - An entry that is read matches its CRC-32, so a changed entry is never given
///   as the original.
/// - A second read of the same bytes gives the same result.
///
/// The first two bytes are the byte limit in steps of four bytes, big-endian.
/// The third byte is the ratio. The rest is the archive.
pub fn zip_read(data: &[u8]) {
    let Some((&[high, low, ratio], archive)) = data.split_first_chunk::<3>() else {
        return;
    };
    let bytes = usize::from(u16::from_be_bytes([high, low])) * LIMIT_STEP;
    let read = || fuzz::zip_read(archive, bytes as u64, u64::from(ratio));
    let entries = read();
    assert_eq!(read(), entries, "a second read gives another result");
    let Some(entries) = entries else {
        return;
    };

    let mut names = BTreeSet::new();
    for entry in &entries {
        assert_name(&entry.name);
        assert!(
            names.insert(entry.name.as_str()),
            "{:?} occurs twice",
            entry.name
        );
    }
    assert_no_overlap(&entries, archive.len());

    let mut output = 0;
    let mut input = 0;
    for entry in &entries {
        let Some(content) = &entry.data else {
            continue;
        };
        assert!(
            content.len() <= entry.compressed.saturating_mul(usize::from(ratio)),
            "{:?} has {} bytes from {} compressed ones at a ratio of {ratio}",
            entry.name,
            content.len(),
            entry.compressed
        );
        assert_eq!(
            crc32(content),
            entry.crc,
            "{:?} does not match its CRC-32",
            entry.name
        );
        output += content.len();
        input += entry.compressed;
    }
    assert!(
        output <= bytes,
        "{output} bytes of output under a limit of {bytes}"
    );
    assert!(
        input <= archive.len(),
        "{input} compressed bytes were read from an archive of {}",
        archive.len()
    );
}

/// Asserts that `name` stays inside a destination folder and is the only way to
/// write its path with its separators. One separator at the end is allowed. A
/// `/` there makes the name a folder, so its last part counts as one too.
fn assert_name(name: &str) {
    assert!(!name.is_empty(), "an entry has an empty name");
    assert!(
        !name.starts_with(['/', '\\']),
        "{name:?} starts with a separator"
    );
    let raw = name.as_bytes();
    assert!(
        !(raw[0].is_ascii_alphabetic() && raw.get(1) == Some(&b':')),
        "{name:?} starts with a drive"
    );
    assert!(
        !name
            .chars()
            .any(|ch| matches!(ch, '\0'..='\u{1F}' | '\u{7F}'..='\u{9F}')),
        "{name:?} has a control character"
    );

    let mut parts: Vec<&str> = name.split(['/', '\\']).collect();
    if parts.last() == Some(&"") {
        parts.pop();
    }
    for part in &parts {
        assert!(
            !matches!(*part, "" | "." | ".."),
            "{name:?} has the part {part:?}"
        );
    }
    let folders = if name.ends_with('/') {
        parts.len()
    } else {
        parts.len() - 1
    };
    assert!(
        folders <= ZIP_MAX_FOLDERS,
        "{name:?} nests {folders} folders"
    );
}

/// Asserts that no entry begins inside another one. An entry covers its local
/// header, its name and its compressed bytes.
///
/// An entry that begins past the archive's end covers no byte of it and is left
/// out. The reader's sums stop at the largest `u64`, so two such entries at that
/// offset are not an overlap to the reader. For every other entry a sum that
/// stops at the largest `usize` still ends after the archive does.
fn assert_no_overlap(entries: &[ZipEntry], archive: usize) {
    let mut spans: Vec<(usize, usize, &str)> = entries
        .iter()
        .filter_map(|entry| {
            let start = usize::try_from(entry.at).ok().filter(|at| *at < archive)?;
            let end = start
                .saturating_add(LOCAL_HEADER + entry.name.len())
                .saturating_add(entry.compressed);
            Some((start, end, entry.name.as_str()))
        })
        .collect();
    spans.sort_unstable();
    let mut covered = 0;
    for (start, end, name) in spans {
        assert!(
            start >= covered,
            "{name:?} begins at {start}, inside an entry that ends at {covered}"
        );
        covered = end;
    }
}

/// The CRC-32 a zip archive records, computed one bit at a time.
fn crc32(content: &[u8]) -> u32 {
    let mut sum = u32::MAX;
    for byte in content {
        sum ^= u32::from(*byte);
        for _ in 0..8 {
            let carry = sum & 1;
            sum >>= 1;
            if carry == 1 {
                sum ^= 0xEDB8_8320;
            }
        }
    }
    !sum
}
