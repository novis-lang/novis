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

use std::path::{Path, PathBuf};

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

    /// Replaces what the store has under `key`: a record's list, or a record under its reads
    /// digest, which is the same bytes whoever writes it (`nvs_lsp::records::put`).
    fn store(&self, key: &[u8; 32], payload: &[u8]) {
        drop(Self::replace(self, stored_key(key, self.env()), payload));
    }
}

/// Seeds `session` with the record of each of `files` that has no output yet, checked under
/// the front-end key `front`. Every miss is silent, and its file is checked. The check decodes a
/// record's output only where none of its reads moved (`nvs_lsp::Session::decoded`).
pub(crate) fn seed(
    session: &mut nvs_lsp::Session,
    cache: &Cache,
    files: &[&SourceFile],
    front: &nvs_lsp::records::Front,
) {
    nvs_lsp::records::seed(session, cache, files, front);
}

/// The records one check owes the store, encoded and not yet written.
pub(crate) struct Records {
    cache: Cache,
    /// Each check record, under the key `nvs_lsp::records::key` gave it.
    checked: Vec<([u8; 32], Vec<u8>)>,
    /// Each lowered part, under the store's key.
    payloads: Vec<(Digest, Vec<u8>)>,
}

impl std::fmt::Debug for Records {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Records")
            .field("checked", &self.checked.len())
            .field("payloads", &self.payloads.len())
            .finish_non_exhaustive()
    }
}

impl Records {
    /// No records yet, for `cache`.
    pub(crate) fn new(cache: &Cache) -> Self {
        Self {
            cache: cache.clone(),
            checked: Vec::new(),
            payloads: Vec::new(),
        }
    }

    /// The store these records are written to.
    pub(crate) fn cache(&self) -> &Cache {
        &self.cache
    }

    /// Writes each record. A check record is stored under its key and its reads digest, and
    /// heads its key's list (`nvs_lsp::records::put`), so it replaces no record another
    /// program wrote with other reads. A lowered part replaces the one the store has under the
    /// same key, which does not cover the callee summaries it was lowered against: a part is
    /// written only for a file lowered again, so the stored one is stale. A write that fails
    /// leaves the old record, which the next process finds stale by its reads or its digests,
    /// and that file is checked or lowered then.
    pub(crate) fn write(self) {
        for (key, payload) in &self.checked {
            nvs_lsp::records::put(&self.cache, key, payload);
        }
        for (key, payload) in &self.payloads {
            drop(self.cache.replace(*key, payload));
        }
    }
}

/// The record of each file `session`'s last check checked again, among `files`, checked under
/// the front-end key `front`, encoded for `cache`. A record that does not encode is left out,
/// and the next process checks that file. `None` where the check checked no file.
pub(crate) fn prepare(
    session: &mut nvs_lsp::Session,
    cache: &Cache,
    files: &[&SourceFile],
    front: &nvs_lsp::records::Front,
) -> Option<Records> {
    if session.rechecked().is_empty() {
        return None;
    }
    Some(Records {
        cache: cache.clone(),
        checked: nvs_lsp::records::prepare(session, files, front),
        payloads: Vec::new(),
    })
}

/// Writes one record to `cache` under the key `nvs_lsp::records::key` gave it, as [`prepare`]'s
/// records are written. A one-shot check calls it as each file's walk ends
/// ([`nvs_lsp::graph::RecordWriter`]), so the record is freed before the next file is walked.
pub(crate) fn write(cache: &Cache, key: &[u8; 32], payload: &[u8]) {
    nvs_lsp::records::put(cache, key, payload);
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
/// [`nvs_ir::lower::Reusable`] reuses a file only under its key now. A program lowered with its
/// test code, or for `nvs check`, is keyed apart, as [`lowering_keys`] keys each file.
pub(crate) fn program_key(files: &[PartFile<'_>], env: EnvHash, lowers: Lowers) -> Digest {
    let mut keyed = lowers.marker().to_vec();
    keyed.extend_from_slice(b"nvs lowered program paths\0");
    for (_, path) in files {
        let bytes = path.as_os_str().as_encoded_bytes();
        keyed.extend_from_slice(&bytes.len().to_le_bytes());
        keyed.extend_from_slice(bytes);
    }
    artifact_key(content_hash(&keyed), env)
}

/// The path a lowered part names `src` by: its canonical path, or for a file a built-in component
/// or one of `extensions` carries, which has no path on disk, its name in the source map. That
/// name is relative and a canonical path is not, so the two never meet, and it is the same in
/// every process (`crate::extensions::carried_source`). The part's key holds the file's text
/// digest too, so another extension's text under the same name has another key. `None` for any
/// other file with no path, whose part is not stored. `extensions` is the start's
/// `[[extension]]` set, the one its program was checked against.
pub(crate) fn part_path<M: std::borrow::Borrow<nvs_ext::manifest::Manifest>>(
    src: &nvs_diagnostics::SourceFile,
    extensions: &[M],
) -> Option<PathBuf> {
    if let Some(path) = src.canonical() {
        return Some(path.into_owned());
    }
    crate::extensions::carried_source(src.name(), extensions)
        .is_some_and(|text| *text == *src.text())
        .then(|| PathBuf::from(src.name()))
}

/// The key of each file's lowered part, one per file of `files` in order: BLAKE3 over `rows`,
/// the hash of every row of the program, the environment, the file's grant digest
/// (`nvs_types::grant_digests`), the file's path from `canonical` ([`part_path`]), its text
/// digest from `texts` and whether it is the entry file. The grant digest covers the line
/// each namespace the file declares matches, the restrictions, the `optional` lists and the
/// packages' file sets, so an edit to one `[grants]` line lowers again only the files under
/// it. A file's lowering reads its own text, those rows and those grants alone, so a file
/// under the same key lowers to the same IR (`nvs_ir::lower::reuse`), and the key holds in
/// another process. A file with no such path is named by its id, which holds in this process
/// alone.
///
/// Every key hashes [`Lowers::marker`] first. A part with test code is then never read by a
/// lowering without it, or the other way round (`rule:testing/tests-never-reach-a-build`), and
/// `nvs check`'s parts are never read by a lowering that emits. Cost: a program run, tested and
/// checked keeps three parts per file on disk.
pub(crate) fn lowering_keys(
    rows: [u8; 32],
    env: EnvHash,
    grants: &nvs_config::grants::Grants,
    files: &[nvs_types::ProgramFile<'_>],
    texts: &[Digest],
    canonical: &[Option<PathBuf>],
    lowers: Lowers,
) -> Vec<[u8; 32]> {
    let _hash = crate::steps::start(crate::steps::Step::Hash);
    let granted = nvs_types::grant_digests(files, grants);
    files
        .iter()
        .zip(texts)
        .zip(canonical)
        .zip(&granted)
        .enumerate()
        .map(|(at, (((file, text), path), granted))| {
            let mut hasher = blake3::Hasher::new();
            hasher.update(lowers.marker());
            hasher.update(b"nvs lowered part\0");
            hasher.update(&rows);
            hasher.update(env.digest().as_bytes());
            // A `Core\Cap::has` lowers to the capabilities its namespace holds, an optional
            // capability to a guard, and a `[[restrict]]` entry decides whether a use compiles.
            hasher.update(granted);
            match path {
                Some(path) => {
                    let path = path.as_os_str().as_encoded_bytes();
                    hasher.update(&[1]);
                    hasher.update(&u64::try_from(path.len()).unwrap_or(u64::MAX).to_le_bytes());
                    hasher.update(path);
                }
                None => {
                    hasher.update(&[0]);
                    hasher.update(
                        &u64::try_from(file.src.id().index())
                            .unwrap_or(u64::MAX)
                            .to_le_bytes(),
                    );
                }
            }
            hasher.update(text.as_bytes());
            hasher.update(&[u8::from(at == 0)]);
            *hasher.finalize().as_bytes()
        })
        .collect()
}

/// Which lowering a lowered part is of, so each is keyed apart from the others.
///
/// **A lowering whose code is placed per file is keyed apart from one placed in one mapping.**
/// A part takes each function's IR digest from the code records of its compile, and the two
/// placements compile and list their code apart (`crate::cache::kept_key`). Under one key, a
/// development server under `[opcache] incremental` and `nvs run` each found the other's parts,
/// failed their stubs, lowered every file and replaced every part. The command kind is not in
/// the key: `nvs run`, `nvs build` and a production server lower alike, so they share parts.
/// **Cost on disk:** a program run and served in development keeps two parts per file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Lowers {
    /// A lowering that emits code placed in one mapping, with no test code: `nvs run`, a
    /// production server and a build.
    #[default]
    Run,
    /// A lowering that emits code placed per file, with no test code: a development server
    /// under `[opcache] incremental`.
    Placed,
    /// A lowering with its test code, placed in one mapping: `nvs test`.
    Test,
    /// A lowering with its test code, placed per file: `nvs test --watch`.
    TestPlaced,
    /// `nvs check`'s lowering for its warnings, which emits nothing. Its stubs carry
    /// [`nvs_ir::Function::check_digest`], never the code generator's digest, so a lowering
    /// that emits never reads its parts.
    Check,
}

impl Lowers {
    /// The lowering of a command that emits code, with test code or without, and placed per
    /// file where `placed`.
    pub(crate) const fn emitting(tests: nvs_ir::lower::Tests, placed: bool) -> Self {
        match (tests, placed) {
            (nvs_ir::lower::Tests::Lower, false) => Self::Test,
            (nvs_ir::lower::Tests::Lower, true) => Self::TestPlaced,
            (nvs_ir::lower::Tests::Omit, false) => Self::Run,
            (nvs_ir::lower::Tests::Omit, true) => Self::Placed,
        }
    }

    /// The bytes every key over this lowering starts with: `nvs test\0`, as the test unit's key
    /// (`crate::cache::test_program_digest`), `nvs check\0`, `nvs placed\0` after the test
    /// marker for code placed per file, and none for a run, whose keys are the ones they were
    /// before the others existed.
    const fn marker(self) -> &'static [u8] {
        match self {
            Self::Run => b"",
            Self::Placed => b"nvs placed\0",
            Self::Test => b"nvs test\0",
            Self::TestPlaced => b"nvs test\0nvs placed\0",
            Self::Check => b"nvs check\0",
        }
    }
}

/// The lowered parts a check found in the store before the lowering, with each file's key. The
/// check decodes the expression facts only of the files these do not hold
/// ([`wanted`](Self::wanted)), and the lowering reads exactly these parts, so no file it
/// lowers lacks its facts. **Cost:** what the store gave, held from the check to the lowering,
/// which reads it anyway.
#[derive(Debug)]
pub(crate) struct Found {
    keys: Vec<[u8; 32]>,
    reusable: nvs_ir::lower::Reusable,
}

impl Found {
    /// The parts `cache` has for `files` under the rows hash `rows` and `grants`, as
    /// the back end would load them. `None` where a file has no [`part_path`] or the
    /// program's own part is missing, and then every file is lowered.
    pub(crate) fn load(
        rows: [u8; 32],
        cache: &Cache,
        grants: &nvs_config::grants::Grants,
        files: &[nvs_types::ProgramFile<'_>],
        canonical: &[Option<PathBuf>],
        lowers: Lowers,
    ) -> Option<Self> {
        let part_files: Vec<(SourceId, PathBuf)> = files
            .iter()
            .zip(canonical)
            .map(|(file, path)| Some((file.src.id(), path.clone()?)))
            .collect::<Option<_>>()?;
        let texts = crate::cache::unit_digests(files);
        let keys = lowering_keys(rows, cache.env(), grants, files, &texts, canonical, lowers);
        let reusable = reusable(cache, &keys, &borrowed(&part_files), lowers)?;
        Some(Self { keys, reusable })
    }

    /// The id of each of `files` whose part these do not hold: the files a lowering from them
    /// lowers.
    pub(crate) fn wanted(
        &self,
        files: &[nvs_types::ProgramFile<'_>],
    ) -> rustc_hash::FxHashSet<SourceId> {
        files
            .iter()
            .zip(&self.keys)
            .filter(|(_, key)| !self.reusable.holds(key))
            .map(|(file, _)| file.src.id())
            .collect()
    }

    /// The parts these hold, where a lowering under `keys` may read them: only under the keys
    /// they were found with, since a file they hold may lack its facts.
    pub(crate) fn reusable_under(self, keys: &[[u8; 32]]) -> Option<nvs_ir::lower::Reusable> {
        (self.keys == keys).then_some(self.reusable)
    }
}

/// The lowered part of each file of `program`, for a compile that keeps nothing in memory, as
/// `nvs run`'s does. `keys` is each file's lowering key, in order, and `listed` the key of the
/// program list the compile stored its code under. The store keeps each function's code record
/// beside that list, and a part takes each function's IR digest from it. `None` where the
/// records are missing, and then no part is written.
///
/// **Why the emit may still need a stub's instructions.** It does not need every stub's. The
/// code generator emits a function again only where its code record does not hold: its IR
/// digest or a read declaration moved, or the store has no record for it. A stub's IR digest
/// is the one its part was lowered with, and the lowering key covers every row the reads
/// answer from, so a stub's record holds whenever the store kept the records the last compile
/// wrote beside its list. Where it does not, the compile fails with
/// [`nvs_codegen::CodegenError::NotLowered`], and the back end lowers every file once more.
pub(crate) fn listed(
    program: &nvs_ir::Program,
    cache: &Cache,
    listed: Digest,
    keys: &[[u8; 32]],
) -> Option<nvs_ir::lower::Reusable> {
    let records = cache
        .load(super::records_key(listed, cache.env()))
        .and_then(|found| super::decode_records(found.payload()))?;
    Some(program.reusable(keys, |name| records.get(name).map(|record| record.ir)))
}

/// `files` as [`PartFile`]s.
fn borrowed(files: &[(SourceId, PathBuf)]) -> Vec<PartFile<'_>> {
    files
        .iter()
        .map(|(id, path)| (*id, path.as_path()))
        .collect()
}

/// One program file for a lowered part: its id in this process and its canonical path.
pub(crate) type PartFile<'a> = (SourceId, &'a Path);

/// The lowered parts the store keeps for a program whose files have the lowering keys `keys`
/// and are `files`, in order: each file's part under its key now, and each part the program
/// part's order names that is not among them. `None` where the program's own part is missing
/// or does not decode. A file whose part is missing is lowered. `lowers` is the lowering `keys`
/// were computed for.
pub(crate) fn reusable(
    cache: &Cache,
    keys: &[[u8; 32]],
    files: &[PartFile<'_>],
    lowers: Lowers,
) -> Option<nvs_ir::lower::Reusable> {
    let ids: FxHashMap<&Path, SourceId> = files.iter().map(|(id, path)| (*path, *id)).collect();
    let named = |record: &Record<'_>| -> Option<Vec<SourceId>> {
        record
            .paths
            .iter()
            .map(|path| ids.get(path.as_path()).copied())
            .collect()
    };
    let found = cache.load(program_key(files, cache.env(), lowers))?;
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
/// does not encode is left out, and the next process lowers that file. `lowers` is the lowering
/// `keys` were computed for.
pub(crate) fn prepare_parts(
    records: &mut Records,
    reusable: &nvs_ir::lower::Reusable,
    keys: &[[u8; 32]],
    files: &[PartFile<'_>],
    lowers: Lowers,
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
            Some(own) => encode(&[], &[*path], &[], &own, &[]),
            None => reusable
                .encode_file(key, &ids)
                .and_then(|all| encode(&[], &paths, &[], &all, &[])),
        };
        if let Some(payload) = payload {
            records.payloads.push((part_key(key, env), payload));
        }
    }
    if let Some(payload) = reusable
        .encode_program(&ids)
        .and_then(|program| encode(&[], &paths, &[], &program, &[]))
    {
        records
            .payloads
            .push((program_key(files, env, lowers), payload));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_record_payload_is_the_store_s_record_kind() {
        let payload = encode(
            &[[1; 32]],
            &[Path::new("/srv/app/a.nvs")],
            b"",
            b"output",
            b"",
        )
        .expect("a small record encodes");
        assert_eq!(
            super::super::Kind::of(&payload),
            Some(super::super::Kind::Record)
        );
    }

    /// `rule:testing/tests-never-reach-a-build`: under the test switch every file's lowering key
    /// and the program part's key differ from a run's, and a run's keys are what they were.
    #[test]
    fn a_test_part_is_keyed_apart_from_a_run_part() {
        let mut map = nvs_diagnostics::SourceMap::new();
        let entry = map.add("main.nvs", "<?nvs\necho 1;\n");
        let lib = map.add("lib.nvs", "<?nvs\nfinal class Cart {}\n");
        let files: Vec<nvs_types::ProgramFile<'_>> = [entry, lib]
            .iter()
            .map(|id| nvs_types::ProgramFile {
                src: map.file(*id),
                stmts: &[],
            })
            .collect();
        let grants = nvs_config::grants::Grants::default();
        let env = nvs_config::cache::env_hash(&nvs_config::Config::default(), &grants);
        let texts = crate::cache::unit_digests(&files);
        let canonical = [
            Some(PathBuf::from("/srv/app/main.nvs")),
            Some(PathBuf::from("/srv/app/lib.nvs")),
        ];
        let keys = |tests| lowering_keys([5; 32], env, &grants, &files, &texts, &canonical, tests);
        let run = keys(Lowers::Run);
        let test = keys(Lowers::Test);
        let check = keys(Lowers::Check);
        let placed = keys(Lowers::Placed);
        let test_placed = keys(Lowers::TestPlaced);
        assert_eq!(run.len(), 2);
        for at in 0..run.len() {
            let all = [run[at], test[at], check[at], placed[at], test_placed[at]];
            for (n, key) in all.iter().enumerate() {
                assert!(
                    !all[n + 1..].contains(key),
                    "each lowering's part of a file has its own key"
                );
            }
        }
        assert_eq!(run, keys(Lowers::Run), "a run's key does not move");

        // A run's key is the one it was before the switch: the marker is empty for a run.
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"nvs lowered part\0");
        hasher.update(&[5; 32]);
        hasher.update(env.digest().as_bytes());
        // A file that declares no namespace reads no line.
        hasher.update(&grants.file_digest([]));
        hasher.update(&[1]);
        let path = b"/srv/app/main.nvs";
        hasher.update(
            &u64::try_from(path.len())
                .expect("a short path")
                .to_le_bytes(),
        );
        hasher.update(path);
        hasher.update(texts[0].as_bytes());
        hasher.update(&[1]);
        assert_eq!(run[0], *hasher.finalize().as_bytes());

        let paths = [
            (entry, Path::new("/srv/app/main.nvs")),
            (lib, Path::new("/srv/app/lib.nvs")),
        ];
        assert_ne!(
            program_key(&paths, env, Lowers::Run),
            program_key(&paths, env, Lowers::Test),
            "the program's test part has its own key"
        );
        assert_ne!(
            program_key(&paths, env, Lowers::Run),
            program_key(&paths, env, Lowers::Check),
            "the program's check part has its own key"
        );
        assert_ne!(
            program_key(&paths, env, Lowers::Run),
            program_key(&paths, env, Lowers::Placed),
            "the program's part placed per file has its own key"
        );
    }
}
