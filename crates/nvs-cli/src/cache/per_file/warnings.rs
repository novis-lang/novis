//! `nvs check`'s copy and form warnings of one program, kept in the store
//! (`rule:packaging/a-warm-hit-skips-codegen-not-the-front-end`).
//!
//! ```text
//! warnings "NVSW" | record   (nvs_types::record's format over the program's files, in order)
//! record   = copies: Diagnostic* | forms: Diagnostic* | rest: Diagnostic*
//! ```
//!
//! The warnings come from the lowering of the whole program: the ownership pass reads the
//! callees' bodies across files, so no file's part of them is its own. So they are kept per
//! program, under [`key`]: every file's canonical path and text, in the program's order, the hash
//! of every row, and the check's configuration digest. A check whose key finds them lowers no
//! file and needs no file's expression facts. Any edit moves the key, and the check lowers the
//! whole program again, one file at a time (`nvs_ir::lower::warnings_by_file`), and stores the
//! warnings again. The `nvs-lsp` graph keeps them in memory
//! under the same inputs (`Graph::copy_warnings`).
//!
//! **What it spends:** on disk, one entry per program and configuration, about the size of its
//! warnings, removed by the store's eviction. On the check, one hash of every file's text.

use nvs_config::cache::{Digest, EnvHash, artifact_key, content_hash};
use nvs_diagnostics::{Diagnostic, SourceFile, SourceId};
use nvs_types::record::Codec;

use super::super::Cache;

/// The magic the payload opens with, after the store's header.
pub(crate) const MAGIC: [u8; 4] = *b"NVSW";

/// The copy and form warnings of a program, in the order `nvs check` reports them.
#[derive(Debug, Clone, Default)]
pub(crate) struct Warnings {
    /// The copies an easy edit removes.
    pub(crate) copies: Vec<Diagnostic>,
    /// The cheaper forms, which `nvs check --fix` reads alone.
    pub(crate) forms: Vec<Diagnostic>,
    /// The values read twice and the hand-written cuts.
    pub(crate) rest: Vec<Diagnostic>,
}

/// The key of the warnings of the program of `files`, in its order, checked under the
/// configuration digest `base` with every row hashing to `rows`. `None` where a file has no
/// canonical path, since such a file is not on disk for a later check to read.
pub(crate) fn key(
    files: &[&SourceFile],
    base: &[u8],
    rows: &[u8; 32],
    env: EnvHash,
) -> Option<Digest> {
    let mut keyed = b"nvs check warnings\0".to_vec();
    keyed.extend_from_slice(base);
    keyed.extend_from_slice(rows);
    for file in files {
        let path = file.canonical()?;
        let path = path.to_string_lossy();
        keyed.extend_from_slice(&(path.len() as u64).to_le_bytes());
        keyed.extend_from_slice(path.as_bytes());
        keyed.extend_from_slice(content_hash(file.text().as_bytes()).as_bytes());
    }
    Some(artifact_key(content_hash(&keyed), env))
}

/// The warnings under `key`, with each file given its id in `files`, the program's order.
/// `None` where there are none, or they do not decode: a miss.
pub(crate) fn load(cache: &Cache, key: Digest, files: &[SourceId]) -> Option<Warnings> {
    let verified = cache.load(key)?;
    let payload = verified.payload().strip_prefix(&MAGIC)?;
    let mut interner = nvs_types::TypeInterner::default();
    nvs_types::record::decode_with(payload, &mut interner, files, |r| {
        Some(Warnings {
            copies: Codec::take(r)?,
            forms: Codec::take(r)?,
            rest: Codec::take(r)?,
        })
    })
}

/// Stores `warnings` under `key`, over `files` in the program's order. A failure to encode or
/// to write is dropped: the next check computes them again.
pub(crate) fn store(cache: &Cache, key: Digest, files: &[SourceId], warnings: &Warnings) {
    let interner = nvs_types::TypeInterner::default();
    let Some(record) = nvs_types::record::encode_with(&interner, files, |w| {
        warnings.copies.put(w);
        warnings.forms.put(w);
        warnings.rest.put(w);
    }) else {
        return;
    };
    let mut payload = MAGIC.to_vec();
    payload.extend_from_slice(&record);
    drop(cache.store(key, &payload));
}
