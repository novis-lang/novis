//! A source file's record in the data folder's store: what its last check proved, so a new
//! process starts from it (`rule:packaging/a-warm-hit-skips-codegen-not-the-front-end`).
//!
//! The format, its key and when a record is a miss are `nvs_lsp::records`'s, which `nvs lsp`
//! reads and writes too. This module is the store under them: [`Cache`] is a
//! [`nvs_lsp::Store`], and the key the record format gives is stored under the cache's
//! environment, so a record names its build. A record that fails its checksum or names another
//! environment is a miss. The key covers the file's text and not what its check read, so a
//! record whose reads moved is a miss under a key the store still has. A file is checked again
//! only then, and its new record replaces the stored one ([`Cache::replace`]).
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
//! canonical path in order. An edit to a file's text moves that file's lowering key and not
//! the program part's key, so the next process finds the part the last compile wrote. Both
//! are records of the same shape with no reads, and the output is the part
//! `nvs_ir::lower::Reusable` encodes. A compile with nothing kept in memory takes every part it
//! finds ([`reusable`]): each file's under its key now, and the part each file had under the
//! key the program part names, which the link reads for a file lowered now. It lowers each file
//! that has no part under its key now. A compile writes the part of each file it lowered, and
//! the program's part, after the swap ([`prepare_parts`]). Each of those writes replaces the
//! file the store has under its key ([`Cache::replace`]), and a part reused unchanged is not
//! written. A file's key does not cover the callee summaries its functions were lowered
//! against, so a file lowered again after its callee's body moved gets the same key and a new
//! part. The program part names the last lowering of those paths for the same reason.
//!
//! **Cost of a warm start:** one store read and one decode per file, and no lowering. **Memory:**
//! the encoded part of each file the compile lowered, from the compile until the write.

use std::path::Path;

use nvs_config::cache::{Digest, EnvHash, artifact_key, content_hash};
use nvs_diagnostics::{SourceFile, SourceId};
use nvs_lsp::records::{Record, decode, encode};
use rustc_hash::{FxHashMap, FxHashSet};

use crate::cache::Cache;

/// The key a record's own `key` is stored under in a store of environment `env`.
fn stored_key(key: &[u8; 32], env: EnvHash) -> Digest {
    artifact_key(content_hash(key), env)
}

impl nvs_lsp::Store for Cache {
    fn load(&self, key: &[u8; 32]) -> Option<Vec<u8>> {
        Some(
            Self::load(self, stored_key(key, self.env()))?
                .payload()
                .to_vec(),
        )
    }

    /// Replaces what the store has under `key`. A file's record is written only after the file
    /// was checked again, which it is only when the stored record was missing or a miss.
    fn store(&self, key: &[u8; 32], payload: &[u8]) {
        drop(Self::replace(self, stored_key(key, self.env()), payload));
    }
}

/// Seeds `session` with the record of each of `files` that has no output yet, checked under
/// the front-end key `front`. Every miss is silent, and its file is checked. Returns how many
/// records it decoded.
pub(crate) fn seed(
    session: &mut nvs_lsp::Session,
    cache: &Cache,
    files: &[&SourceFile],
    front: &[u8; 32],
) -> usize {
    nvs_lsp::records::seed(session, cache, files, front)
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

    /// The store these records are written to.
    pub(crate) fn cache(&self) -> &Cache {
        &self.cache
    }

    /// Writes each record over the one the store has under the same key. Neither key covers
    /// everything its record depends on: a check record's key does not cover what the check
    /// read, and a lowered part's key does not cover the callee summaries it was lowered
    /// against. A record is written only for a file checked or lowered again, so the stored
    /// one is stale. A write that fails leaves the old record, which the next process finds
    /// stale by its reads or its digests, and that file is checked or lowered then.
    pub(crate) fn write(self) {
        for (key, payload) in &self.payloads {
            drop(self.cache.replace(*key, payload));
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
    if session.rechecked().is_empty() {
        return None;
    }
    let env = cache.env();
    let payloads = nvs_lsp::records::prepare(session, files, front)
        .into_iter()
        .map(|(key, payload)| (stored_key(&key, env), payload))
        .collect();
    Some(Records {
        cache: cache.clone(),
        payloads,
    })
}

/// The key the lowered part of the file whose lowering key is `lowering` is stored under.
pub(crate) fn part_key(lowering: &[u8; 32], env: EnvHash) -> Digest {
    let mut keyed = b"nvs lowered part\0".to_vec();
    keyed.extend_from_slice(lowering);
    artifact_key(content_hash(&keyed), env)
}

/// The key the lowered part of a whole program is stored under: every file's canonical path,
/// in order. A program whose files or order moved finds none, and an edit to a file's text
/// finds the part the last compile wrote. The part names each file's lowering key, and
/// [`nvs_ir::lower::Reusable`] reuses a file only under its key now.
pub(crate) fn program_key(files: &[PartFile<'_>], env: EnvHash) -> Digest {
    let mut keyed = b"nvs lowered program paths\0".to_vec();
    for (_, path) in files {
        let bytes = path.as_os_str().as_encoded_bytes();
        keyed.extend_from_slice(&bytes.len().to_le_bytes());
        keyed.extend_from_slice(bytes);
    }
    artifact_key(content_hash(&keyed), env)
}

/// One program file for a lowered part: its id in this process and its canonical path.
pub(crate) type PartFile<'a> = (SourceId, &'a Path);

/// The lowered parts the store keeps for a program whose files have the lowering keys `keys`
/// and are `files`, in order: each file's part under its key now, and each part the program
/// part's order names that is not among them. `None` where the program's own part is missing
/// or does not decode. A file whose part is missing is lowered.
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
    let found = cache.load(program_key(files, cache.env()))?;
    let record = decode(found.payload())?;
    let mut reusable = nvs_ir::lower::Reusable::from_program(record.output, &named(&record)?)?;
    // A file whose key moved is lowered, and the link reads the part it had.
    let now: FxHashSet<&[u8; 32]> = keys.iter().collect();
    let before: Vec<[u8; 32]> = reusable
        .order()
        .iter()
        .filter(|key| !now.contains(key))
        .copied()
        .collect();
    for key in keys.iter().chain(&before) {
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
/// key in `keys` `owed` names, and the program's own part. Each replaces the part the store has
/// under its key, which an earlier lowering may have written against other callees. A part that
/// does not encode is left out, and the next process lowers that file.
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
        records.payloads.push((program_key(files, env), payload));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_record_payload_is_the_store_s_record_kind() {
        let payload = encode(&[[1; 32]], &[Path::new("/srv/app/a.nvs")], b"output")
            .expect("a small record encodes");
        assert_eq!(
            super::super::Kind::of(&payload),
            Some(super::super::Kind::Record)
        );
    }
}
