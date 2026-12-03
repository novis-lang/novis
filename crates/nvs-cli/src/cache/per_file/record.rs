//! A source file's record: what its last check proved, kept in the store so a new process
//! starts from it (`rule:packaging/a-warm-hit-skips-codegen-not-the-front-end`).
//!
//! ```text
//! record = "NVSR" | reads: u32 | read: [u8; 32]* | files: u32 | path: str* | output: bytes
//! ```
//!
//! `read` is the hash of each read the file's check recorded, in `nvs_lsp`'s order, and the
//! hashes name every file by its canonical path, so they hold in any process. `path` is the
//! canonical path of each file the output names, in the order [`FileOutput::encode`] numbered
//! them: the file alone where its output names no other, else every file of the program.
//! `output` is the encoded check output.
//!
//! **The key** is `BLAKE3("nvs file record" ‖ canonical path ‖ text digest ‖ front-end key)`
//! with the environment, so a process that has parsed a file finds its record without a hint.
//! The front-end key is the digest of the extension set, the grants and the backtracking policy
//! the check read.
//!
//! **A record is a miss, never an error**, where it fails its checksum, names another
//! environment, does not decode, or names a file this process did not load. The file is then
//! checked as a cold process checks it. A record found is not trusted further than its reads:
//! the graph compares them as it compares any output's it kept, and checks the file again where
//! one moved.
//!
//! **Cost of a warm start:** one store read and one decode per file, and no check. **Cost of a
//! cold one:** one encode and one store write per file checked. Nothing is kept in memory after
//! the call but the outputs the graph keeps anyway.
//!
//! **A server writes its records after the swap.** [`prepare`] encodes them where the session is
//! in hand, and [`Records::write`] publishes them once the unit serves, as the code's own store
//! writes are made (`super::Pending`). **Memory:** the encoded record of each file the compile
//! checked, from the compile until the write. One edit's files, never per request.
//!
//! # A file's lowered part
//!
//! A server keeps each file's lowered part under [`part_key`], the file's lowering key, which
//! covers its text, its canonical path and every row of the program. The program's own part,
//! each file's key in order and the lent bodies, is under [`program_key`], over every file's
//! lowering key. Both are records of the same shape with no reads, and the output is the part
//! `nvs_ir::lower::Reusable` encodes. A compile with nothing kept in memory takes every part it
//! finds ([`reusable`]), and lowers each file that has none. A compile writes the part of each
//! file it lowered, and the program's part, after the swap ([`prepare_parts`]).
//!
//! **Cost of a warm start:** one store read and one decode per file, and no lowering. **Memory:**
//! the encoded part of each file the compile lowered, from the compile until the write.

use std::path::{Path, PathBuf};

use nvs_config::cache::{Digest, EnvHash, artifact_key, content_hash};
use nvs_diagnostics::{SourceFile, SourceId};
use nvs_types::partial::FileOutput;
use rustc_hash::FxHashMap;

/// A parsed file's canonical path and text digest, which name its record.
type FileKey = (PathBuf, [u8; 32]);

use super::{RECORD_MAGIC, Reader, Writer};
use crate::cache::Cache;

/// The key the record of the file at the canonical `path`, with text digest `text`, checked
/// under the front-end key `front`, is stored under.
pub(crate) fn key(path: &Path, text: &[u8; 32], front: &[u8; 32], env: EnvHash) -> Digest {
    let mut keyed = b"nvs file record\0".to_vec();
    let path = path.as_os_str().as_encoded_bytes();
    keyed.extend_from_slice(&u64::try_from(path.len()).unwrap_or(u64::MAX).to_le_bytes());
    keyed.extend_from_slice(path);
    keyed.extend_from_slice(text);
    keyed.extend_from_slice(front);
    artifact_key(content_hash(&keyed), env)
}

/// A record, decoded as far as its paths: the output stays encoded until the reader maps the
/// paths to its own ids.
struct Record<'a> {
    reads: Vec<[u8; 32]>,
    paths: Vec<PathBuf>,
    output: &'a [u8],
}

/// The payload of a record.
fn encode(reads: &[[u8; 32]], paths: &[&Path], output: &[u8]) -> Option<Vec<u8>> {
    let mut w = Writer(RECORD_MAGIC.to_vec());
    w.u32(reads.len())?;
    for read in reads {
        w.0.extend_from_slice(read);
    }
    w.u32(paths.len())?;
    for path in paths {
        w.bytes(path.to_str()?.as_bytes())?;
    }
    w.bytes(output)?;
    Some(w.0)
}

/// A record's payload, or `None` for one this module did not write whole.
fn decode(payload: &[u8]) -> Option<Record<'_>> {
    let mut r = Reader { bytes: payload };
    (r.take(4)? == RECORD_MAGIC).then_some(())?;
    let count = r.count(32)?;
    let mut reads = Vec::with_capacity(count);
    for _ in 0..count {
        reads.push(r.digest()?);
    }
    let count = r.count(4)?;
    let mut paths = Vec::with_capacity(count);
    for _ in 0..count {
        paths.push(PathBuf::from(r.string()?));
    }
    let output = r.bytes()?;
    r.end()?;
    Some(Record {
        reads,
        paths,
        output,
    })
}

/// Seeds `session` with the record of each of `files` that has no output yet, checked under
/// the front-end key `front`. Every miss is silent, and its file is checked.
pub(crate) fn seed(
    session: &mut nvs_lsp::Session,
    cache: &Cache,
    files: &[&SourceFile],
    front: &[u8; 32],
) {
    let keys: Vec<(SourceId, Option<FileKey>)> = files
        .iter()
        .map(|src| (src.id(), session.file_key(src)))
        .collect();
    let ids: FxHashMap<&Path, SourceId> = keys
        .iter()
        .filter_map(|(id, key)| Some((key.as_ref()?.0.as_path(), *id)))
        .collect();
    for (id, key) in &keys {
        let Some((path, text)) = key else { continue };
        if session.has_output(*id) {
            continue;
        }
        let Some(found) = cache.load(key_of(path, text, front, cache)) else {
            continue;
        };
        let Some(record) = decode(found.payload()) else {
            continue;
        };
        let Some(named) = record
            .paths
            .iter()
            .map(|path| ids.get(path.as_path()).copied())
            .collect::<Option<Vec<SourceId>>>()
        else {
            continue;
        };
        session.seed(*id, record.reads, |interner| {
            FileOutput::decode(record.output, interner, &named)
        });
    }
}

/// The records one check owes the store, encoded and not yet written.
pub(crate) struct Records {
    cache: Cache,
    payloads: Vec<(Digest, Vec<u8>)>,
}

impl std::fmt::Debug for Records {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Records")
            .field("payloads", &self.payloads.len())
            .finish_non_exhaustive()
    }
}

impl Records {
    /// No records yet, for `cache`.
    pub(crate) fn new(cache: &Cache) -> Self {
        Self {
            cache: cache.clone(),
            payloads: Vec::new(),
        }
    }

    /// Writes each record. A write that fails is a record the next process does not find, and
    /// that file is checked then.
    pub(crate) fn write(self) {
        for (key, payload) in &self.payloads {
            drop(self.cache.store(*key, payload));
        }
    }
}

/// The record of each file `session`'s last check checked again, among `files`, checked under
/// the front-end key `front`, encoded for `cache`. A record that does not encode is left out,
/// and the next process checks that file. `None` where the check checked no file.
pub(crate) fn prepare(
    session: &nvs_lsp::Session,
    cache: &Cache,
    files: &[&SourceFile],
    front: &[u8; 32],
) -> Option<Records> {
    let rechecked = session.rechecked();
    if rechecked.is_empty() {
        return None;
    }
    let keys: Vec<(SourceId, PathBuf, [u8; 32])> = files
        .iter()
        .filter_map(|src| {
            let (path, text) = session.file_key(src)?;
            Some((src.id(), path, text))
        })
        .collect();
    let ids: Vec<SourceId> = keys.iter().map(|(id, _, _)| *id).collect();
    let paths: Vec<&Path> = keys.iter().map(|(_, path, _)| path.as_path()).collect();
    let mut payloads = Vec::new();
    for (at, (id, path, text)) in keys.iter().enumerate() {
        if !rechecked.contains(id) {
            continue;
        }
        let Some((reads, output, interner)) = session.recorded(*id) else {
            continue;
        };
        // Most outputs name their own file alone, so their record names one path and stays
        // valid when another file leaves the program.
        let payload = match output.encode(interner, &[*id]) {
            Some(own) => encode(reads, &[paths[at]], &own),
            None => output
                .encode(interner, &ids)
                .and_then(|all| encode(reads, &paths, &all)),
        };
        if let Some(payload) = payload {
            payloads.push((key_of(path, text, front, cache), payload));
        }
    }
    Some(Records {
        cache: cache.clone(),
        payloads,
    })
}

/// [`key`] under `cache`'s environment.
fn key_of(path: &Path, text: &[u8; 32], front: &[u8; 32], cache: &Cache) -> Digest {
    key(path, text, front, cache.env())
}

/// The key the lowered part of the file whose lowering key is `lowering` is stored under.
pub(crate) fn part_key(lowering: &[u8; 32], env: EnvHash) -> Digest {
    let mut keyed = b"nvs lowered part\0".to_vec();
    keyed.extend_from_slice(lowering);
    artifact_key(content_hash(&keyed), env)
}

/// The key the lowered part of a whole program is stored under: every file's lowering key, in
/// order, so a program whose files or order moved finds none.
pub(crate) fn program_key(keys: &[[u8; 32]], env: EnvHash) -> Digest {
    let mut keyed = b"nvs lowered program\0".to_vec();
    for key in keys {
        keyed.extend_from_slice(key);
    }
    artifact_key(content_hash(&keyed), env)
}

/// One program file for a lowered part: its id in this process and its canonical path.
pub(crate) type PartFile<'a> = (SourceId, &'a Path);

/// The lowered parts the store keeps for a program whose files have the lowering keys `keys`
/// and are `files`, in order. `None` where the program's own part is missing or does not
/// decode. A file whose part is missing is lowered.
pub(crate) fn reusable(
    cache: &Cache,
    keys: &[[u8; 32]],
    files: &[PartFile<'_>],
) -> Option<nvs_ir::lower::Reusable> {
    let ids: FxHashMap<&Path, SourceId> = files.iter().map(|(id, path)| (*path, *id)).collect();
    let named = |record: &Record<'_>| -> Option<Vec<SourceId>> {
        record
            .paths
            .iter()
            .map(|path| ids.get(path.as_path()).copied())
            .collect()
    };
    let found = cache.load(program_key(keys, cache.env()))?;
    let record = decode(found.payload())?;
    let mut reusable = nvs_ir::lower::Reusable::from_program(record.output, &named(&record)?)?;
    for key in keys {
        let Some(found) = cache.load(part_key(key, cache.env())) else {
            continue;
        };
        let Some(record) = decode(found.payload()) else {
            continue;
        };
        if let Some(named) = named(&record) {
            reusable.add_file(*key, record.output, &named);
        }
    }
    Some(reusable)
}

/// Adds to `records` the lowered part `reusable` keeps for each file of `files` whose lowering
/// key in `keys` `owed` names, and the program's own part. A part that does not encode is left
/// out, and the next process lowers that file.
pub(crate) fn prepare_parts(
    records: &mut Records,
    reusable: &nvs_ir::lower::Reusable,
    keys: &[[u8; 32]],
    files: &[PartFile<'_>],
    owed: impl Fn(&[u8; 32]) -> bool,
) {
    let env = records.cache.env();
    let ids: Vec<SourceId> = files.iter().map(|(id, _)| *id).collect();
    let paths: Vec<&Path> = files.iter().map(|(_, path)| *path).collect();
    for (key, (id, path)) in keys.iter().zip(files) {
        if !owed(key) {
            continue;
        }
        // A part names its own file alone where it can, so it holds when another file moves.
        let payload = match reusable.encode_file(key, &[*id]) {
            Some(own) => encode(&[], &[*path], &own),
            None => reusable
                .encode_file(key, &ids)
                .and_then(|all| encode(&[], &paths, &all)),
        };
        if let Some(payload) = payload {
            records.payloads.push((part_key(key, env), payload));
        }
    }
    if let Some(payload) = reusable
        .encode_program(&ids)
        .and_then(|program| encode(&[], &paths, &program))
    {
        records.payloads.push((program_key(keys, env), payload));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_record_payload_reads_back_and_a_cut_one_is_a_miss() {
        let reads = [[1; 32], [2; 32]];
        let paths = [Path::new("/srv/app/a.nvs"), Path::new("/srv/app/b.nvs")];
        let payload = encode(&reads, &paths, b"output").expect("a small record encodes");
        let record = decode(&payload).expect("the record decodes");
        assert_eq!(record.reads, reads);
        assert_eq!(record.paths, paths);
        assert_eq!(record.output, b"output");
        assert!(decode(&payload[..payload.len() - 1]).is_none());
        assert_eq!(
            super::super::Kind::of(&payload),
            Some(super::super::Kind::Record)
        );
    }
}
