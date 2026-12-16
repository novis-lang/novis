//! A source file's record: what its last check proved, kept in a store so a process with no
//! analysis state starts from it (`rule:packaging/a-warm-hit-skips-codegen-not-the-front-end`).
//!
//! ```text
//! record = "NVSR" | reads: u32 | read: [u8; 32]* | files: u32 | path: str* | uses: bytes
//!          | output: bytes | facts: bytes
//! str, bytes = len: u32 | the bytes
//! ```
//!
//! Every integer is little-endian. `read` is the hash of each read the file's check recorded, in
//! `crate::file_key`'s order, and the hashes name every file by its canonical path, so they hold
//! in any process. `path` is the canonical path of each file the output names, in the order
//! [`FileOutput::encode_parts`] numbered them: the file alone where its output names no other,
//! else every file of the program. `uses`, `output` and `facts` are the three parts of the
//! encoded check output: what the check looked up and failed to find, every other field with
//! the expression table's program rows, and the table's per-span facts.
//!
//! **The output is decoded on demand.** [`seed`] decodes the reads and `uses`, which are all the
//! graph compares, and keeps `output` and `facts` encoded beside them. The graph decodes them
//! only where no
//! read moved (`Graph::check`), so a file checked again costs no decode of its expression
//! table, and a file no request loads is never decoded. Cost: the encoded output of each seeded
//! file, until the next request that loads the file decodes or drops it.
//!
//! **The key** is `BLAKE3("nvs file record" ‖ canonical path ‖ text digest ‖ front-end key)`
//! ([`key`]). The front-end key is the digest of what every file of the check shares: for
//! `nvs check` the extension set, the restrictions, the operator's capabilities and the
//! backtracking policy, and for the editor the extension set and the restrictions. No key holds
//! the namespace grants: a record keeps each place a grant decides, and the grant pass decides
//! them on every start (`nvs_types::check::check_program_partial`). A [`Store`] adds its own environment.
//!
//! **A record is a miss, never an error**, where the store has none, it does not decode, or it
//! names a file this process did not load. The file is then checked as a cold process checks it.
//! A record found is not trusted further than its reads: the graph compares them as it compares
//! any output's it kept, and checks the file again where one moved.
//!
//! The one home of this format. `nvs check` and `nvs serve` read and write it through the data
//! folder's store, and so does `nvs lsp`, which hands the server that store
//! ([`crate::serve_with`]). The editor writes the record of each file its server-thread analyses
//! checked when the short or the long idle frees that file's output, and reads them back after
//! the long idle (`crate::Documents::long_idle`).

use std::path::{Path, PathBuf};

use nvs_diagnostics::{SourceFile, SourceId};
use nvs_types::partial::FileOutput;
use rustc_hash::{FxHashMap, FxHashSet};

use crate::Session;

/// A parsed file's canonical path and text digest, which name its record.
type FileKey = (PathBuf, [u8; 32]);

/// The magic a record opens with.
pub const MAGIC: [u8; 4] = *b"NVSR";

/// Where records are kept between analyses. `nvs lsp`, `nvs check` and `nvs serve` keep them in
/// the data folder's store. A store that fails a read or a write loses a record, and the next
/// analysis checks that file again.
pub trait Store: Send + Sync + std::fmt::Debug {
    /// The payload stored under `key`, or `None`.
    fn load(&self, key: &[u8; 32]) -> Option<Vec<u8>>;
    /// Stores `payload` under `key`, over any payload already there. A record is stored only
    /// for a file checked again, so a record under the same key is stale.
    fn store(&self, key: &[u8; 32], payload: &[u8]);
}

/// The key of the record of the file at the canonical `path`, with text digest `text`, checked
/// under the front-end key `front`.
#[must_use]
pub fn key(path: &Path, text: &[u8; 32], front: &[u8; 32]) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"nvs file record\0");
    let path = path.as_os_str().as_encoded_bytes();
    hasher.update(&u64::try_from(path.len()).unwrap_or(u64::MAX).to_le_bytes());
    hasher.update(path);
    hasher.update(text);
    hasher.update(front);
    *hasher.finalize().as_bytes()
}

/// A record, decoded as far as its paths: both parts of the output stay encoded until the
/// reader maps the paths to its own ids.
#[derive(Debug)]
pub struct Record<'a> {
    /// The hash of each read the file's check recorded.
    pub reads: Vec<[u8; 32]>,
    /// The canonical path of each file the output names.
    pub paths: Vec<PathBuf>,
    /// The output's first part: what its check looked up and failed to find.
    pub uses: &'a [u8],
    /// The output's second part: every other field, with the expression table's program rows.
    pub output: &'a [u8],
    /// The output's third part: the expression table's per-span facts.
    pub facts: &'a [u8],
}

/// The payload of a record whose output [`FileOutput::encode_parts`] wrote as `uses`, `output`
/// and `facts`, or `None` for a path that is not UTF-8 or a length past `u32`. Another payload
/// in the same shape, such as a file's lowered part, gives an empty `uses` and `facts`.
#[must_use]
pub fn encode(
    reads: &[[u8; 32]],
    paths: &[&Path],
    uses: &[u8],
    output: &[u8],
    facts: &[u8],
) -> Option<Vec<u8>> {
    fn len(out: &mut Vec<u8>, value: usize) -> Option<()> {
        out.extend_from_slice(&u32::try_from(value).ok()?.to_le_bytes());
        Some(())
    }
    // The payload's exact size, so it is built in one allocation: the magic, each count and
    // length, and the bytes each one counts.
    const WORD: usize = 4;
    let size = MAGIC.len()
        + WORD
        + reads.len() * 32
        + WORD
        + paths
            .iter()
            .map(|path| WORD + path.as_os_str().len())
            .sum::<usize>()
        + 3 * WORD
        + uses.len()
        + output.len()
        + facts.len();
    let mut out = Vec::with_capacity(size);
    out.extend_from_slice(&MAGIC);
    len(&mut out, reads.len())?;
    for read in reads {
        out.extend_from_slice(read);
    }
    len(&mut out, paths.len())?;
    for path in paths {
        let path = path.to_str()?.as_bytes();
        len(&mut out, path.len())?;
        out.extend_from_slice(path);
    }
    for part in [uses, output, facts] {
        len(&mut out, part.len())?;
        out.extend_from_slice(part);
    }
    Some(out)
}

/// A record's payload, or `None` for one [`encode`] did not write whole.
#[must_use]
pub fn decode(payload: &[u8]) -> Option<Record<'_>> {
    let mut r = Reader(payload);
    (r.take(4)? == MAGIC).then_some(())?;
    let count = r.len()?;
    // A forged count never reserves more memory than the payload has bytes.
    let mut reads = Vec::with_capacity(count.min(payload.len() / 32));
    for _ in 0..count {
        reads.push(r.take(32)?.try_into().ok()?);
    }
    let count = r.len()?;
    let mut paths = Vec::with_capacity(count.min(payload.len() / 4));
    for _ in 0..count {
        let at = r.len()?;
        paths.push(PathBuf::from(std::str::from_utf8(r.take(at)?).ok()?));
    }
    let at = r.len()?;
    let uses = r.take(at)?;
    let at = r.len()?;
    let output = r.take(at)?;
    let at = r.len()?;
    let facts = r.take(at)?;
    r.0.is_empty().then_some(Record {
        reads,
        paths,
        uses,
        output,
        facts,
    })
}

/// The bytes of a record not read yet. Every read past the end is `None`.
struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        if n > self.0.len() {
            return None;
        }
        let (head, rest) = self.0.split_at(n);
        self.0 = rest;
        Some(head)
    }

    fn len(&mut self) -> Option<usize> {
        usize::try_from(u32::from_le_bytes(self.take(4)?.try_into().ok()?)).ok()
    }
}

/// Seeds `session` with the record of each of `files` that has no output yet, checked under
/// the front-end key `front`. Each output stays encoded until a request finds that none of its
/// reads moved, and [`Session::decoded`] counts those. Every miss is silent, and its file is
/// checked. Returns how many records it kept.
pub fn seed(
    session: &mut Session,
    store: &dyn Store,
    files: &[&SourceFile],
    front: &[u8; 32],
) -> usize {
    let mut kept = 0;
    let keys: Vec<(SourceId, Option<FileKey>)> = files
        .iter()
        .map(|src| (src.id(), session.file_key(src)))
        .collect();
    let ids: FxHashMap<&Path, SourceId> = keys
        .iter()
        .filter_map(|(id, key)| Some((key.as_ref()?.0.as_path(), *id)))
        .collect();
    for (id, file) in &keys {
        let Some((path, text)) = file else { continue };
        if session.has_output(*id) {
            continue;
        }
        let Some(found) = store.load(&key(path, text, front)) else {
            continue;
        };
        let Some(record) = decode(&found) else {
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
        let Some(uses) = FileOutput::decode_uses(record.uses) else {
            continue;
        };
        session.seed(
            *id,
            record.reads,
            uses,
            [record.output.to_vec(), record.facts.to_vec()],
            named,
        );
        kept += 1;
    }
    kept
}

/// The record of each file `session`'s last check checked again, among `files`, checked under
/// the front-end key `front`, with the key each is stored under. A record that does not encode
/// is left out, and the next process checks that file. Each record the check kept is taken
/// from `session` ([`Session::take_kept_record`]).
#[must_use]
pub fn prepare(
    session: &mut Session,
    files: &[&SourceFile],
    front: &[u8; 32],
) -> Vec<([u8; 32], Vec<u8>)> {
    let mut payloads = Vec::new();
    prepare_each(session, files, front, |key, payload| {
        payloads.push((key, payload));
    });
    payloads
}

/// Gives `put` each record [`prepare`] returns, one at a time. A record the check kept is taken
/// from `session` and freed once `put` has it, so a caller that writes each one as it comes
/// never holds a second copy of every record.
pub fn prepare_each(
    session: &mut Session,
    files: &[&SourceFile],
    front: &[u8; 32],
    mut put: impl FnMut([u8; 32], Vec<u8>),
) {
    if session.rechecked().is_empty() {
        return;
    }
    let rechecked: FxHashSet<SourceId> = session.rechecked().iter().copied().collect();
    let keys: Vec<(SourceId, PathBuf, [u8; 32])> = files
        .iter()
        .filter_map(|src| {
            let (path, text) = session.file_key(src)?;
            Some((src.id(), path, text))
        })
        .collect();
    let ids: Vec<SourceId> = keys.iter().map(|(id, _, _)| *id).collect();
    let paths: Vec<&Path> = keys.iter().map(|(_, path, _)| path.as_path()).collect();
    for (at, (id, path, text)) in keys.iter().enumerate() {
        if !rechecked.contains(id) {
            continue;
        }
        // A record the check encoded as the walk ended is written as it is. It names the
        // files this function would name, unless a file of the program has no path, and then
        // it is left out.
        if let Some((reads, parts, named)) = session.take_kept_record(*id) {
            let payload = if named == [*id] {
                encode(
                    reads,
                    &[paths[at]],
                    &parts.uses,
                    &parts.output,
                    &parts.facts,
                )
            } else if named == ids.as_slice() {
                encode(reads, &paths, &parts.uses, &parts.output, &parts.facts)
            } else {
                None
            };
            if let Some(payload) = payload {
                put(key(path, text, front), payload);
            }
            continue;
        }
        let Some((reads, output, interner)) = session.recorded(*id) else {
            continue;
        };
        // Most outputs name their own file alone, so their record names one path and stays
        // valid when another file leaves the program.
        let payload = match output.encode_parts(interner, &[*id]) {
            Some(own) => encode(reads, &[paths[at]], &own.uses, &own.output, &own.facts),
            None => output
                .encode_parts(interner, &ids)
                .and_then(|all| encode(reads, &paths, &all.uses, &all.output, &all.facts)),
        };
        if let Some(payload) = payload {
            put(key(path, text, front), payload);
        }
    }
}

/// The record of the file `id`, at the canonical `path`, when its output names no other file,
/// with the key it is stored under. `None` where the session keeps no current output of it, or
/// the output names another file.
pub(crate) fn of_file(
    session: &Session,
    id: SourceId,
    path: &Path,
    text: &[u8; 32],
    front: &[u8; 32],
) -> Option<([u8; 32], Vec<u8>)> {
    if let Some((reads, parts, named)) = session.kept_record(id) {
        let payload = (named == [id])
            .then(|| encode(reads, &[path], &parts.uses, &parts.output, &parts.facts))??;
        return Some((key(path, text, front), payload));
    }
    let (reads, output, interner) = session.recorded(id)?;
    let own = output.encode_parts(interner, &[id])?;
    let payload = encode(reads, &[path], &own.uses, &own.output, &own.facts)?;
    Some((key(path, text, front), payload))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_record_payload_reads_back_and_a_cut_one_is_a_miss() {
        let reads = [[1; 32], [2; 32]];
        let paths = [Path::new("/srv/app/a.nvs"), Path::new("/srv/app/b.nvs")];
        let payload =
            encode(&reads, &paths, b"uses", b"output", b"facts").expect("a small record encodes");
        let record = decode(&payload).expect("the record decodes");
        assert_eq!(record.reads, reads);
        assert_eq!(record.paths, paths);
        assert_eq!(record.uses, b"uses");
        assert_eq!(record.output, b"output");
        assert_eq!(record.facts, b"facts");
        assert!(decode(&payload[..payload.len() - 1]).is_none());
    }
}
