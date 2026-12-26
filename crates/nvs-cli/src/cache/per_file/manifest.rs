//! A program's manifest: every input one start of it read, so a later start of the same program
//! with nothing changed parses, checks and lowers no file
//! (`rule:packaging/a-warm-hit-skips-codegen-not-the-front-end`).
//!
//! It is one more payload in the store, behind the store's header and checksum, and it opens
//! with the magic `NVSM`:
//!
//! ```text
//! manifest = "NVSM" | FORMAT: u32 | unit: [u8; 32] | id: str
//!          | reads: u32 | read* | listed: u32 | listing*
//!          | tables: bytes | program: bytes
//! read     = path: str | 0                   (looked for, and not there)
//!          | path: str | 1 digest: [u8; 32]  (a source file: its text is in the source map)
//!          | path: str | 2 digest: [u8; 32]  (another file the start read, such as a package.toml)
//!          | name: str | 3 digest: [u8; 32]  (a source file a component carries)
//!          | path: str | 4                   (looked for, and a folder there)
//!          | path: str | 5 found: str        (a path through a link, and where it led)
//! listing  = dir: str | 0 | 1 digest: [u8; 32]   (nothing to list, or the digest of its names)
//! str, bytes = len: u32 | the bytes
//! ```
//!
//! **Its key** is the entry's canonical path, the command kind and the store's environment,
//! which covers the configuration, the extension set and this build of `nvs`
//! (`rule:config/the-extension-set-is-in-every-unit-key`). The key is not the content, so a
//! start that misses replaces the manifest under the same key by one rename, as the hint is
//! replaced. One manifest exists per entry, command kind and configuration.
//!
//! **A manifest holds** the compiled unit's key, the program id, every read, and two sections
//! its callers encode: `tables`, the runtime tables and the warnings, written by
//! `nvs_types::record`'s codec over the source files in read order; and `program`, the load view
//! of the lowered program, which the unit's loader reads in place of a lowering.
//!
//! **A check reads and hashes every file the manifest names** ([`Manifest::check`]). It never
//! trusts a size or a modification time: on Windows the clock is coarse, so a same-size edit
//! within one tick would otherwise run old code. The texts it read become the run's source map.
//! A source file a component carries has no path on disk: the manifest names it by its name in
//! the source map. The check hashes the text this binary carries under that name for a built-in
//! component, and for an `[[extension]]` entry's the text the extension set of the start that
//! checks carries (`crate::extensions::carried_source`). That set is passed in and read
//! afresh by every start, so an edit to an extension's source, a removed extension or another
//! pin misses (`carried:<name>`). An entry with no pin puts only its path into the store's
//! environment, so the key alone never vouches for the text.
//! A path that led through a symbolic link or a junction is resolved again and must lead to the
//! same path. The other reads name the paths it led to, so a deploy that points a `current` link
//! at another release changes none of them. Cost: one resolve per such path, and nothing for a
//! program without links.
//! Any difference is a miss. A payload that does not decode is a miss too
//! (`rule:packaging/a-bad-cache-entry-is-a-miss-never-an-error`), and the next start that
//! writes a manifest replaces it.
//!
//! **Cost on disk:** a few KB per entry, command kind and configuration, removed by the store's
//! eviction like any entry. **Cost of a check:** one read and one BLAKE3 pass per file the start
//! read, and one listing per scanned folder. Nothing is kept in memory but the texts, which a
//! cold start holds as its source map anyway.

use std::collections::HashMap;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use nvs_config::cache::{Digest, EnvHash, artifact_key, content_hash};

use super::{Reader, Writer};

/// The magic a manifest's payload opens with.
pub(crate) const MAGIC: [u8; 4] = *b"NVSM";

/// The version of the manifest's format. It moves with every change to the layout above, or to
/// what either section holds.
const FORMAT: u32 = 5;

/// The key the manifest of the program whose entry is `entry`, started as `kind` from `start`
/// under the `[regex] backtracking` policy `backtracking`, is stored under in a store of
/// environment `env`. `kind` is `run`, `test`, `build` or `serve`, and `start` is the working
/// directory and the entry as the command line gave it (`crate::whole::start_of`).
///
/// **The policy is in the key because a hit skips the check.** A check record is stored under
/// one environment whatever the policy, and the pass over its pattern sites gives the policy's
/// verdict on every start that checks (`nvs_types::intrinsics::judge_operator`). A manifest hit
/// runs no pass, so it is keyed on the policy its start checked under. Cost: one byte of the
/// key's input.
///
/// **The optimisation level is in the key**, as it is in the key of the unit the manifest names.
/// A hit loads that unit, so without the level a start under `NOVIS_OPT_LEVEL` would run the
/// code of the other level. The level is read here and not passed in, so no caller can leave it
/// out. Cost: one byte of the key's input, and one more manifest on disk for a program that is
/// started at both levels.
///
/// **Each way of starting a program has its own manifest.** A start from another working
/// directory, or with the entry written another way, cannot take a manifest another start wrote.
/// With one manifest per entry, two callers that start the same program differently overwrote
/// each other's manifest, and every start of both missed. What it spends: one manifest on disk
/// per way a program has been started.
pub(crate) fn key(
    entry: &Path,
    kind: &str,
    start: Option<&(String, String)>,
    env: EnvHash,
    backtracking: nvs_types::Backtracking,
) -> Digest {
    let mut keyed = b"nvs manifest\0".to_vec();
    keyed.extend_from_slice(kind.as_bytes());
    keyed.push(0);
    keyed.push(backtracking as u8);
    keyed.push(u8::from(
        nvs_codegen::opt_level() == nvs_codegen::OptLevel::None,
    ));
    keyed.extend_from_slice(entry.as_os_str().as_encoded_bytes());
    if let Some((cwd, typed)) = start {
        for part in [cwd, typed] {
            keyed.push(0);
            keyed.extend_from_slice(part.as_bytes());
        }
    }
    artifact_key(content_hash(&keyed), env)
}

/// What one start found at a path it read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Seen {
    /// Nothing: a probed miss, or a `require` target that was not there.
    Absent,
    /// A source file of the program, with the digest of its text.
    Source(Digest),
    /// Another file the start read, with the digest of its bytes.
    File(Digest),
    /// A source file a built-in component or an `[[extension]]` entry carries, with the digest
    /// of its text. The read's path is the file's name in the source map, not a path on disk.
    Carried(Digest),
    /// A folder, where the start looked for one: a path after the `*` of an `autoload` path,
    /// such as `packages/Shop/src` for `./packages/*/src`. What the folder holds is read by
    /// other reads, so only that it is a folder is checked.
    Folder,
    /// A path that led through a link, with the canonical path it led to.
    Link(PathBuf),
}

/// One path the start read, and what it found there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Read {
    pub(crate) path: PathBuf,
    pub(crate) seen: Seen,
}

/// One folder a discovery scan listed, and the digest of the names it held, or `None` where
/// there was nothing to list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Listed {
    pub(crate) dir: PathBuf,
    pub(crate) names: Option<Digest>,
}

impl Listed {
    /// The entry for a folder whose scan found `names`.
    pub(crate) fn of(dir: PathBuf, names: Option<&[String]>) -> Self {
        Self {
            dir,
            names: names.map(names_digest),
        }
    }
}

/// The digest of a folder's listed names, in the order the scan gives them.
fn names_digest(names: &[String]) -> Digest {
    let mut bytes = b"nvs listing\0".to_vec();
    for name in names {
        bytes.extend_from_slice(&u64::try_from(name.len()).unwrap_or(u64::MAX).to_le_bytes());
        bytes.extend_from_slice(name.as_bytes());
    }
    content_hash(&bytes)
}

/// A program's manifest, decoded.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Manifest {
    /// The key of the compiled unit the start ran.
    pub(crate) unit: [u8; 32],
    /// The program id the start gave `Core\Program::id()`.
    pub(crate) id: String,
    /// Every path the start read, in order. The source files are in the order of the program's
    /// source map, the entry first.
    pub(crate) reads: Vec<Read>,
    /// Every folder a discovery scan listed.
    pub(crate) listed: Vec<Listed>,
    /// The runtime tables and the warnings, in `nvs_types::record`'s format over the source
    /// files in [`Self::reads`]' order.
    pub(crate) tables: Vec<u8>,
    /// The lowered program's load view, which the unit's loader reads.
    pub(crate) program: Vec<u8>,
}

/// Each source file a check found unchanged: its path, or `None` for a file a component
/// carries, and its text.
pub(crate) type Sources = Vec<(Option<PathBuf>, String)>;

/// What a check that found every read unchanged gives back ([`Manifest::check`]).
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Checked {
    /// Each source file, in read order.
    pub(crate) sources: Sources,
    /// By path, the stamp each file and listed folder had just before the check read it, taken
    /// on the open handle. A stamp at or after the moment the check began is left out, since a
    /// write in the same tick of the clock may keep it. So a running server's first look
    /// compares stamps and reads no file, and a write after the read always moves the stamp.
    /// **Memory:** one path and one stamp per file, until the server's trace takes them.
    pub(crate) stamps: HashMap<PathBuf, nvs_diagnostics::Stamp>,
}

/// Why a start did not take its manifest. `--count` prints it after `whole=miss` as `why=`,
/// so a person whose start misses can say which read moved
/// (`rule:packaging/a-warm-hit-skips-codegen-not-the-front-end`).
///
/// **What it costs:** nothing on a hit. A miss carries the one path that moved, and its text is
/// formatted only under `--count`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Miss {
    /// The store has no manifest under the start's key, or it deleted one that failed its
    /// checksum.
    None,
    /// The store has a file under the key that it does not read: one larger than the store's
    /// size cap, or one another build wrote.
    Unread,
    /// A manifest, its tables or its load view that does not decode.
    Decode,
    /// A source file whose text moved, or that is gone or not UTF-8.
    Changed(PathBuf),
    /// A source file a component carries, by its name in the source map, whose text moved, or
    /// that no component of the start's set carries now: an edited or removed extension.
    Carried(PathBuf),
    /// A configuration file whose bytes moved, or that is gone.
    Config(PathBuf),
    /// Another file the start read whose bytes moved, or that is gone, or a folder the start
    /// found that is no longer a folder.
    File(PathBuf),
    /// A path the start looked for and did not find, which now exists.
    Probe(PathBuf),
    /// A folder a discovery scan listed whose names moved.
    Listed(PathBuf),
    /// A path that led through a link and leads to another path now, or to none.
    Link(PathBuf),
    /// A source file longer than a source map holds.
    Long(PathBuf),
    /// The manifest names its files another way: another working directory or entry as
    /// written, or another number of files than its tables.
    Start,
    /// The unit the manifest names, which the store no longer lists.
    Unit,
}

impl std::fmt::Display for Miss {
    /// `none`, `unread`, `decode`, `start` or `unit`, or the cause and the path that moved, as
    /// `changed:<path>`. A path under the working directory is printed relative to it.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (cause, path) = match self {
            Self::None => return f.write_str("none"),
            Self::Unread => return f.write_str("unread"),
            Self::Decode => return f.write_str("decode"),
            Self::Start => return f.write_str("start"),
            Self::Unit => return f.write_str("unit"),
            Self::Changed(path) => ("changed", path),
            Self::Carried(name) => ("carried", name),
            Self::Config(path) => ("config", path),
            Self::File(path) => ("file", path),
            Self::Probe(path) => ("probe", path),
            Self::Listed(path) => ("listed", path),
            Self::Link(path) => ("link", path),
            Self::Long(path) => ("long", path),
        };
        write!(f, "{cause}:{}", shown(path))
    }
}

/// `path` as a person reads it: relative to the working directory where it is under it, and
/// whole otherwise. Both are canonical, so a path the start resolved strips the same prefix.
pub(crate) fn shown(path: &Path) -> String {
    let cwd = std::env::current_dir()
        .ok()
        .map(|cwd| nvs_diagnostics::canonical_key(&cwd));
    cwd.as_deref()
        .and_then(|cwd| path.strip_prefix(cwd).ok())
        .unwrap_or(path)
        .display()
        .to_string()
}

impl Manifest {
    /// The payload of this manifest, or `None` for a length past a `u32` or a path that is not
    /// UTF-8. Such a manifest is not stored, and the next start takes the per-file path.
    pub(crate) fn encode(&self) -> Option<Vec<u8>> {
        let mut out = Writer(MAGIC.to_vec());
        out.0.extend_from_slice(&FORMAT.to_le_bytes());
        out.0.extend_from_slice(&self.unit);
        out.bytes(self.id.as_bytes())?;
        out.u32(self.reads.len())?;
        for read in &self.reads {
            out.bytes(read.path.to_str()?.as_bytes())?;
            match &read.seen {
                Seen::Absent => out.0.push(0),
                Seen::Source(digest) => {
                    out.0.push(1);
                    out.0.extend_from_slice(digest.as_bytes());
                }
                Seen::File(digest) => {
                    out.0.push(2);
                    out.0.extend_from_slice(digest.as_bytes());
                }
                Seen::Carried(digest) => {
                    out.0.push(3);
                    out.0.extend_from_slice(digest.as_bytes());
                }
                Seen::Folder => out.0.push(4),
                Seen::Link(found) => {
                    out.0.push(5);
                    out.bytes(found.to_str()?.as_bytes())?;
                }
            }
        }
        out.u32(self.listed.len())?;
        for listed in &self.listed {
            out.bytes(listed.dir.to_str()?.as_bytes())?;
            match &listed.names {
                None => out.0.push(0),
                Some(digest) => {
                    out.0.push(1);
                    out.0.extend_from_slice(digest.as_bytes());
                }
            }
        }
        out.bytes(&self.tables)?;
        out.bytes(&self.program)?;
        Some(out.0)
    }

    /// The manifest [`Self::encode`] wrote, or `None` for any other payload, another format, or
    /// a payload that is short, long or has a tag it does not know.
    pub(crate) fn decode(payload: &[u8]) -> Option<Self> {
        let mut input = Reader { bytes: payload };
        (input.take(4)? == MAGIC).then_some(())?;
        (input.u32()? == FORMAT).then_some(())?;
        let unit = input.digest()?;
        let id = input.string()?;
        let count = input.count(4 + 1)?;
        let mut reads = Vec::with_capacity(count);
        for _ in 0..count {
            let path = PathBuf::from(input.string()?);
            let seen = match input.u8()? {
                0 => Seen::Absent,
                1 => Seen::Source(Digest::from_bytes(input.digest()?)),
                2 => Seen::File(Digest::from_bytes(input.digest()?)),
                3 => Seen::Carried(Digest::from_bytes(input.digest()?)),
                4 => Seen::Folder,
                5 => Seen::Link(PathBuf::from(input.string()?)),
                _ => return None,
            };
            reads.push(Read { path, seen });
        }
        let count = input.count(4 + 1)?;
        let mut listed = Vec::with_capacity(count);
        for _ in 0..count {
            let dir = PathBuf::from(input.string()?);
            let names = match input.u8()? {
                0 => None,
                1 => Some(Digest::from_bytes(input.digest()?)),
                _ => return None,
            };
            listed.push(Listed { dir, names });
        }
        let tables = input.bytes()?.to_vec();
        let program = input.bytes()?.to_vec();
        input.end()?;
        Some(Self {
            unit,
            id,
            reads,
            listed,
            tables,
            program,
        })
    }

    /// Whether every read still finds what it found: each source file and other file has the
    /// same digest, each absent path is still absent, and each listed folder lists the same
    /// names. On a hit, each source file's path and text, in read order. At the first
    /// difference, the read that moved ([`Miss`]); a source file that is not UTF-8 is one.
    /// A carried file's text is the one the built-in components or `extensions`, the checking
    /// start's `[[extension]]` set, carry under its name.
    ///
    /// Every file is read and hashed whole. A size or a modification time is never trusted.
    /// Each file's stamp is taken on the open handle before its read, and a listed folder's
    /// before its listing ([`Checked::stamps`]). The stamps decide nothing here.
    pub(crate) fn check<M: std::borrow::Borrow<nvs_ext::manifest::Manifest>>(
        &self,
        extensions: &[M],
    ) -> Result<Checked, Miss> {
        let began = SystemTime::now();
        let mut sources = Vec::new();
        let mut stamps = HashMap::new();
        for read in &self.reads {
            match &read.seen {
                Seen::Absent => {
                    if nvs_diagnostics::work::lstat(&read.path).is_ok() {
                        return Err(Miss::Probe(read.path.clone()));
                    }
                }
                Seen::Source(digest) => match read_stamped(&read.path, began, &mut stamps)
                    .and_then(|bytes| String::from_utf8(bytes).ok())
                {
                    Some(text) if content_hash(text.as_bytes()) == *digest => {
                        sources.push((Some(read.path.clone()), text));
                    }
                    _ => return Err(Miss::Changed(read.path.clone())),
                },
                Seen::Carried(digest) => {
                    match read
                        .path
                        .to_str()
                        .and_then(|name| crate::extensions::carried_source(name, extensions))
                    {
                        Some(text) if content_hash(text.as_bytes()) == *digest => {
                            sources.push((None, text.to_string()));
                        }
                        _ => return Err(Miss::Carried(read.path.clone())),
                    }
                }
                Seen::Folder => {
                    if !nvs_diagnostics::work::stat(&read.path).is_ok_and(|meta| meta.is_dir()) {
                        return Err(Miss::File(read.path.clone()));
                    }
                }
                Seen::Link(found) => {
                    let link = nvs_diagnostics::Link {
                        written: read.path.clone(),
                        found: found.clone(),
                    };
                    if !link.holds() {
                        return Err(Miss::Link(link.written));
                    }
                }
                Seen::File(digest) => {
                    if !read_stamped(&read.path, began, &mut stamps)
                        .is_some_and(|bytes| content_hash(&bytes) == *digest)
                    {
                        let path = read.path.clone();
                        let config = path.extension().is_some_and(|ext| ext == "toml");
                        return Err(if config {
                            Miss::Config(path)
                        } else {
                            Miss::File(path)
                        });
                    }
                }
            }
        }
        for listed in &self.listed {
            if let Ok(meta) = nvs_diagnostics::work::stat(&listed.dir)
                && let Some(stamp) = vouching(&meta, began)
            {
                stamps.insert(listed.dir.clone(), stamp);
            }
            let now = nvs_hir::autoload::listed_names(&listed.dir);
            if now.as_deref().map(names_digest) != listed.names {
                return Err(Miss::Listed(listed.dir.clone()));
            }
        }
        Ok(Checked { sources, stamps })
    }
}

/// The bytes of the file at `path`, read through one handle. The stamp the handle gives before
/// the read goes into `stamps`, where it can vouch for a read that began at `began`.
fn read_stamped(
    path: &Path,
    began: SystemTime,
    stamps: &mut HashMap<PathBuf, nvs_diagnostics::Stamp>,
) -> Option<Vec<u8>> {
    let mut file = std::fs::File::open(path).ok()?;
    let stamp = file.metadata().ok().and_then(|meta| vouching(&meta, began));
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).ok()?;
    if let Some(stamp) = stamp {
        stamps.insert(path.to_path_buf(), stamp);
    }
    Some(bytes)
}

/// The stamp `meta` gives, where it is older than `began`. A file modified at or after that
/// moment may change again within the same tick and keep its stamp.
fn vouching(meta: &std::fs::Metadata, began: SystemTime) -> Option<nvs_diagnostics::Stamp> {
    nvs_diagnostics::Stamp::of_metadata(meta).filter(|stamp| stamp.modified() < began)
}

/// The manifest the store has under `key`. A miss where the store has none, or one that fails
/// its checksum (which the store deletes), or a file it does not read, or a payload that does
/// not decode.
pub(crate) fn load(cache: &super::Cache, key: Digest) -> Result<Manifest, Miss> {
    let Some(found) = cache.load(key) else {
        // Only a miss looks again, to tell a file the store did not read from none.
        return Err(if nvs_diagnostics::work::stat(&cache.path(key)).is_ok() {
            Miss::Unread
        } else {
            Miss::None
        });
    };
    Manifest::decode(found.payload()).ok_or(Miss::Decode)
}

/// Writes `manifest` over whatever the store has under `key`, by one rename. A manifest that
/// does not encode, or a write that fails, leaves the store as it was, and the next start takes
/// the per-file path (`rule:packaging/a-bad-cache-entry-is-a-miss-never-an-error`). Which of the
/// two happened comes back for `--count` to print.
pub(crate) fn write(
    cache: &super::Cache,
    key: Digest,
    manifest: &Manifest,
) -> Result<(), Unwritten> {
    let payload = manifest.encode().ok_or(Unwritten::Encode)?;
    cache.replace(key, &payload).map_err(|_| Unwritten::Store)
}

/// Why a start wrote no manifest. With `--count`, a start prints it on a line of its own,
/// `compile: no manifest written: <why>`, so the first start of a program says why the next
/// one will miss.
///
/// **What it costs:** nothing on a start that writes its manifest. Its text is formatted only
/// under `--count`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Unwritten {
    /// The check reported an error.
    Error,
    /// A source file with no path on disk, by its display name.
    NoPath(String),
    /// A configuration file whose text the start does not have in hand.
    Config,
    /// A path an autoload probe found that the start could not read.
    Probe(PathBuf),
    /// Tables, a load view or a manifest the codec cannot write.
    Encode,
    /// The store's write failed.
    Store,
    /// A program whose code the store does not keep, and why (`cache::unlisted`).
    NotStored(&'static str),
    /// A start that neither reads nor writes a manifest, and why.
    NotWhole(&'static str),
}

impl std::fmt::Display for Unwritten {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Error => f.write_str("error"),
            Self::NoPath(name) => write!(f, "no-path:{name}"),
            Self::Config => f.write_str("config"),
            Self::Probe(path) => write!(f, "probe:{}", shown(path)),
            Self::Encode => f.write_str("encode"),
            Self::Store => f.write_str("store"),
            Self::NotStored(why) => write!(f, "not-stored:{why}"),
            Self::NotWhole(why) => write!(f, "not-whole:{why}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use nvs_types::Backtracking;

    /// A start with no `[[extension]]` entry.
    const NONE: &[nvs_ext::manifest::Manifest] = &[];

    fn env() -> EnvHash {
        nvs_config::cache::env_hash(
            &nvs_config::Config::default(),
            &nvs_config::grants::Grants::default(),
        )
    }

    fn manifest(dir: &Path) -> Manifest {
        let source = dir.join("app.nvs");
        let other = dir.join("package.toml");
        std::fs::write(&source, "<?nvs\necho 1;\n").expect("written");
        std::fs::write(&other, "[grants]\n").expect("written");
        std::fs::create_dir_all(dir.join("Shop")).expect("written");
        Manifest {
            unit: [7; 32],
            id: "abc".to_owned(),
            reads: vec![
                Read {
                    path: source,
                    seen: Seen::Source(content_hash(b"<?nvs\necho 1;\n")),
                },
                Read {
                    path: dir.join("Over").join("Probe.nvs"),
                    seen: Seen::Absent,
                },
                Read {
                    path: other,
                    seen: Seen::File(content_hash(b"[grants]\n")),
                },
                Read {
                    path: dir.join("Shop"),
                    seen: Seen::Folder,
                },
            ],
            listed: vec![Listed::of(
                dir.join("Shop"),
                nvs_hir::autoload::listed_names(&dir.join("Shop")).as_deref(),
            )],
            tables: vec![1, 2, 3],
            program: vec![4, 5],
        }
    }

    #[test]
    fn a_manifest_decodes_to_what_was_encoded_and_nothing_else_does() {
        let dir = nvs_repo::scratch_private("manifest-round-trip");
        let mut written = manifest(&dir);
        written.reads.push(Read {
            path: PathBuf::from("Novis\\Intl\\Icu:Collator.nvs"),
            seen: Seen::Carried(content_hash(b"<?nvs\n")),
        });
        let payload = written.encode().expect("the manifest encodes");
        assert_eq!(Manifest::decode(&payload), Some(written));
        assert_eq!(Manifest::decode(&payload[..payload.len() - 1]), None);
        let mut longer = payload.clone();
        longer.push(0);
        assert_eq!(Manifest::decode(&longer), None);
        assert_eq!(
            Manifest::decode(&super::super::encode_hint(Digest::from_bytes([0; 32]))),
            None
        );
    }

    #[test]
    fn every_kind_of_change_fails_the_check() {
        let dir = nvs_repo::scratch_private("manifest-check");
        let written = manifest(&dir);
        let sources = written.check(NONE).expect("nothing changed");
        assert_eq!(sources.sources.len(), 1);
        assert_eq!(sources.sources[0].1, "<?nvs\necho 1;\n");
        // A same-size edit.
        std::fs::write(dir.join("app.nvs"), "<?nvs\necho 2;\n").expect("written");
        assert_eq!(written.check(NONE), Err(Miss::Changed(dir.join("app.nvs"))));
        let written = manifest(&dir);
        // A file where a probe found none.
        std::fs::create_dir_all(dir.join("Over")).expect("written");
        std::fs::write(dir.join("Over").join("Probe.nvs"), "<?nvs\n").expect("written");
        assert_eq!(
            written.check(NONE),
            Err(Miss::Probe(dir.join("Over").join("Probe.nvs")))
        );
        std::fs::remove_file(dir.join("Over").join("Probe.nvs")).expect("removed");
        assert!(written.check(NONE).is_ok());
        // Another file's bytes.
        std::fs::write(dir.join("package.toml"), "[grants]\nx = 1\n").expect("written");
        assert_eq!(
            written.check(NONE),
            Err(Miss::Config(dir.join("package.toml")))
        );
        let written = manifest(&dir);
        // A new file in a listed folder.
        std::fs::write(dir.join("Shop").join("New.nvs"), "<?nvs\n").expect("written");
        assert_eq!(written.check(NONE), Err(Miss::Listed(dir.join("Shop"))));
        // A folder that is gone.
        std::fs::remove_dir_all(dir.join("Shop")).expect("removed");
        std::fs::write(dir.join("Shop"), "").expect("written");
        assert_eq!(written.check(NONE), Err(Miss::File(dir.join("Shop"))));
        std::fs::remove_file(dir.join("Shop")).expect("removed");
    }

    /// The manifest of an `[[extension]]` entry for the class `Shop\Geo`, which carries
    /// `Geo/Units.nvs` as `text`.
    fn geo(text: &str) -> nvs_ext::manifest::Manifest {
        let mut manifest = nvs_ext::manifest::Manifest::parse(
            br#"{"manifest": 1, "world": "1.0.0", "class": "Shop\\Geo", "interface": "shop:geo/api", "methods": []}"#,
        )
        .expect("the manifest parses");
        manifest.source = vec![nvs_ext::source::SourceFile {
            path: "Geo/Units.nvs".to_owned(),
            text: text.into(),
        }];
        manifest
    }

    /// A file an `[[extension]]` entry carries is checked against the extension set of the start
    /// that checks: the same text hits, and other text or no such extension is a miss that
    /// names the file.
    #[test]
    fn a_file_an_extension_carries_is_checked_against_the_checking_start_s_set() {
        let dir = nvs_repo::scratch_private("manifest-carried");
        let mut written = manifest(&dir);
        let name = PathBuf::from("Shop\\Geo:Geo/Units.nvs");
        let text = "<?nvs\nnamespace Shop\\Geo;\n";
        written.reads.push(Read {
            path: name.clone(),
            seen: Seen::Carried(content_hash(text.as_bytes())),
        });
        let sources = written.check(&[geo(text)]).expect("the same text");
        assert_eq!(sources.sources.last(), Some(&(None, text.to_owned())));
        assert_eq!(
            written.check(&[geo("<?nvs\nnamespace Shop\\Geo;\n\n")]),
            Err(Miss::Carried(name.clone()))
        );
        assert_eq!(written.check(NONE), Err(Miss::Carried(name)));
    }

    #[test]
    fn a_manifest_is_replaced_under_its_key_and_a_damaged_one_is_a_miss() {
        let dir = nvs_repo::scratch_private("manifest-store");
        let cache = super::super::Cache::new(dir.join("store"), env())
            .expect("a scratch directory of this test's own");
        let at = key(
            &dir.join("app.nvs"),
            "run",
            None,
            env(),
            Backtracking::Allow,
        );
        assert_eq!(load(&cache, at), Err(Miss::None));
        let first = manifest(&dir);
        write(&cache, at, &first).expect("the store takes the manifest");
        assert_eq!(load(&cache, at).as_ref(), Ok(&first));
        let second = Manifest {
            id: "def".to_owned(),
            ..first
        };
        write(&cache, at, &second).expect("the store takes the manifest");
        assert_eq!(load(&cache, at), Ok(second));
        // The last byte of the payload is the program section's; flipping it fails the checksum.
        let path = cache.path(at);
        let mut bytes = std::fs::read(&path).expect("the manifest was written");
        if let Some(last) = bytes.last_mut() {
            *last ^= 1;
        }
        std::fs::write(&path, bytes).expect("written");
        assert_eq!(load(&cache, at), Err(Miss::None));
        assert!(
            !path.exists(),
            "a manifest that fails its checksum is deleted"
        );
    }

    #[test]
    fn the_key_names_the_entry_the_command_kind_the_start_and_the_policy() {
        let key = |entry: &Path, kind: &str, start: Option<&(String, String)>, env: EnvHash| {
            key(entry, kind, start, env, Backtracking::Allow)
        };
        let env = env();
        let entry = Path::new("/app/app.nvs");
        // A manifest hit skips the check, so a start under another policy has its own manifest.
        assert_ne!(
            key(entry, "run", None, env),
            super::key(entry, "run", None, env, Backtracking::Deny)
        );
        assert_ne!(
            super::key(entry, "run", None, env, Backtracking::Warn),
            super::key(entry, "run", None, env, Backtracking::Deny)
        );
        assert_ne!(key(entry, "run", None, env), key(entry, "test", None, env));
        assert_ne!(
            key(entry, "run", None, env),
            key(Path::new("/app/b.nvs"), "run", None, env)
        );
        let start = |cwd: &str, typed: &str| (cwd.to_owned(), typed.to_owned());
        let plain = start("/app", "app.nvs");
        let dotted = start("/app", "./app.nvs");
        let elsewhere = start("/", "app/app.nvs");
        assert_ne!(
            key(entry, "run", Some(&plain), env),
            key(entry, "run", Some(&dotted), env)
        );
        assert_ne!(
            key(entry, "run", Some(&plain), env),
            key(entry, "run", Some(&elsewhere), env)
        );
        assert_eq!(
            key(entry, "run", Some(&plain), env),
            key(entry, "run", Some(&start("/app", "app.nvs")), env)
        );
    }
}
