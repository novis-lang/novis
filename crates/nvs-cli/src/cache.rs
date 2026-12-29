//! `rule:packaging/an-artifact-is-one-immutable-content-addressed-file`'s on-disk artifact cache: one immutable, content-addressed file per compiled unit,
//! and the writer that publishes one by a single atomic rename.
//!
//! The layout is `<cache_dir>/<key[0..2]>/<key[2..]>.nvsc`, where the key is
//! [`nvs_config::cache::artifact_key`]'s `BLAKE3(content_hash ‖ env_hash)` spelled as 64 lowercase
//! hex characters. The fan-out exists so that a directory listing stays small enough for the
//! platform to walk cheaply; nothing reads it on the hit path, and eviction below is the only caller
//! that ever will.
//!
//! **The environment is in the address, not only in the header.** An artifact built for another
//! target, another CPU-feature set, another compiler build or another `[[extension]]` set is a path
//! this process never looks up, so it costs one failed `open` rather than an open-then-reject
//! (`rule:config/the-extension-set-is-in-every-unit-key` owns the digest; this module only carries it).
//!
//! # The header
//!
//! `rule:packaging/an-artifact-is-a-relocatable-object-behind-a-self-describing-header` owns it:
//!
//! ```text
//! magic "NVSC" | format_version: u16 | env_hash: [u8; 32] | payload_len: u64 | checksum: [u8; 32]
//! ```
//!
//! 78 bytes, then the payload. The two integers are little-endian and nothing negotiates that,
//! because `env_hash` already covers the target triple: a host that would read them the other way
//! round derives a different `env_hash`, so it looks for a different path and never opens this file.
//! `env_hash` is repeated in the header even though it is folded into the path, as defence in
//! depth against a `BLAKE3` collision or a file placed there by hand rather than written here.
//!
//! # The write path
//!
//! `rule:packaging/a-writer-publishes-by-one-atomic-rename-and-never-a-lock` owns it.
//!
//! Write header and payload to `.tmp-<random>` **in the shard directory the final name lives in**,
//! close it, then one `rename` onto the final path. Same directory so the rename cannot cross a
//! filesystem and degrade into a copy. **No lock file, ever, and no `fsync` of the file or the
//! directory**: a crash can leave the final name over a short or empty file, which fails its length
//! or checksum check, is deleted and recompiled, which is a cache miss and not a defect. A sync would
//! make a first run wait on the disk for a durability nothing reads. If the final path already exists when the rename would
//! happen, another writer has already published byte-identical content — the key *is* the content
//! hash — so this writer discards its own temp file instead. There is nothing to reconcile because
//! there is nothing that could differ.
//!
//! **A failure to write is not an error anyone hears about.**
//! `rule:packaging/a-bad-cache-entry-is-a-miss-never-an-error` covers the writer as well as the
//! reader: the caller drops an [`Err`] and the next process
//! recompiles. [`store`](Cache::store) still returns one so a test can assert on it, and so that a
//! caller which wants to log a persistently unwritable cache directory can.
//!
//! Cost: one BLAKE3 pass over the payload, one `create_dir_all` on a shard's first write, one
//! write and one `rename`, all on a path where a real compile has just happened. A warm hit pays
//! none of it.
//!
//! # The read path
//!
//! Open the file and read its size. A file larger than the cap is a miss, and nothing of it is
//! read. Otherwise read the whole file into a heap buffer, then check magic, `format_version`
//! and `env_hash` against what this process expects, check `payload_len` against the buffer's own
//! length, and hash the payload
//! (`rule:packaging/an-artifact-is-verified-whole-before-a-page-is-executable`). Every failure is a
//! cache miss, and none of them is visible to the script being run: a bad entry is exactly as
//! invisible as a cold cache (`rule:packaging/a-bad-cache-entry-is-a-miss-never-an-error`), so
//! nothing here returns a diagnostic, panics or throws.
//!
//! **The file is read, never mapped** (`rule:packaging/the-artifact-cache-is-read-not-mapped`). A
//! file truncated or replaced under a mapping raises `SIGBUS` in the reader, which nothing
//! in-process contains; a buffer the read filled is this process's own, so nothing done to the file
//! after the read can reach it. That is also why this crate needs no `unsafe` to read the cache.
//!
//! **Verification is a property of the type, not of a caller's discipline.** [`Cache::load`] hands
//! back a [`Verified`], which is constructed on exactly one code path — the far side of the
//! checksum comparison — and holds the buffer privately. A caller cannot reach the bytes without
//! going through it, so the step that would make those pages executable cannot be reached from
//! unverified bytes even by mistake.
//!
//! **Which failures also delete the file.** A checksum mismatch does, as
//! `rule:packaging/a-bad-cache-entry-is-a-miss-never-an-error` decides: the key is the content
//! hash, so a file at that path whose contents hash differently can only be corrupt or tampered
//! and can never become a second valid version. A `payload_len` that
//! disagrees with the file's length is treated the same way, one step earlier — that field exists to catch
//! a truncation before the checksum does, the entry is corrupt on the same argument, and leaving it
//! costs a re-open on every future run. A file shorter than a header, or whose header is all zero
//! bytes, is deleted too: that is what a crash leaves, since the writer does not sync, and no build
//! writes it. Left in place it would keep the key cold forever, because a writer never replaces a
//! final path that exists. A wrong magic, `format_version` or `env_hash` is *not*
//! deleted: each of them means "not this process's file" rather than "broken", and deleting on them
//! would let one build of the compiler evict another's entries out of a shared cache directory.
//!
//! Cost of a hit: one read of the whole file into a heap buffer, which is one copy of the unit per
//! process for as long as the [`Verified`] lives, and one BLAKE3 pass over the payload. The placer
//! below adds one more pass, and
//! `rule:packaging/an-artifact-is-verified-whole-before-a-page-is-executable` is where that trade
//! is argued.
//!
//! # The placer
//!
//! A stored program is not an object file: it is a list of source-file entries, each holding the
//! relocatable code of its functions, and `per_file`'s module doc gives the format. Its placer is
//! the half that makes that code runnable. It maps one private, anonymous, writable region, copies
//! every function and each literal into it once, writes every relocation against the addresses
//! this process supplies, and only then calls `make_exec`. That call consumes the `MmapMut` which
//! was the one writable view of those pages, so the one-way W^X transition of
//! `rule:packaging/an-artifact-is-verified-whole-before-a-page-is-executable` is a move here
//! rather than a rule someone has to remember.
//!
//! **The pages that run are never the file's.** [`Cache::load`]'s buffer is never written after
//! the read and exists only to be hashed and copied out of.
//!
//! **A call to a runtime symbol goes through a stub beside the code.** The stub is [`LANDING_LEN`]
//! bytes inside the same mapping: [`JUMP_THROUGH_NEXT_EIGHT`] (or its aarch64 form) and the
//! symbol's full address behind it. So every displacement the placer writes names a target inside
//! its own mapping, whatever distance the host image sits at. [`write_le`] and [`write_branch26`]
//! write a resolved value into its field, and a value too wide for it is a miss.
//!
//! **Both architectures.** [`HOST_ARCH`] names x86-64 and aarch64, which between them are every
//! platform of CI's build matrix. [`HOST_PUBLISHES`] says whether this host stores code at all.
//!
//! Every failure is an [`Unloadable`], and every variant of that is a cache miss on
//! `rule:packaging/a-bad-cache-entry-is-a-miss-never-an-error`'s terms: an
//! unresolvable name says the artifact was written against a runtime this process no longer
//! matches, which is "not mine" rather than "broken", so nothing is deleted and nothing is
//! reported.
//!
//! # The directory check
//!
//! [`Cache::new`] refuses a cache directory another local account can write, once, before anything
//! is read out of it, through [`nvs_config::trust`] — `rule:config/ownership-is-the-trust-boundary`'s boundary, and the one
//! implementation of it. `rule:packaging/the-checksum-proves-integrity-and-ownership-proves-trust`
//! says why no checksum can stand in for this: a principal who can write
//! the directory computes a perfectly valid header over payload bytes of their own choosing, so a
//! checksum answers "is this the file I wrote" and never "should I trust whoever wrote it".
//!
//! **The check is the constructor's**, so a `Cache` value is itself the evidence that the root
//! passed — the discipline [`Verified`] holds on the read path, one level up.
//!
//! **What is inside the root is judged where it is used**, because repairing a root that was open
//! does not change what another account put there meanwhile. Each shard folder is judged once per
//! `Cache` value, before the first payload read from it or written to it, and each artifact at
//! each [`load`](Cache::load), through the handle its bytes are read from. An artifact that fails
//! is deleted and is a miss. A shard that fails is emptied of artifacts and deleted, and the next
//! store makes a private one. One this account cannot delete is not used, and one `warning:` per
//! process names it.
//!
//! Two details are settled here. A directory that does not exist yet is checked at the nearest
//! ancestor that does ([`existing_root`]), because that is the shallowest directory an attacker
//! would have to write in order to fill the slot the first [`store`](Cache::store) will create —
//! `rule:config/ownership-is-the-trust-boundary`'s own answer for an absent `optional` include. And the configured spelling is
//! kept rather than the canonical path the check hands back: there is no path *comparison* here to
//! protect, unlike the config tree's cycle test, and an absent directory has no canonical spelling
//! at all, so one rule covers both.
//!
//! A refusal is the caller's to report, and it never stops the process: [`from_config`] answers
//! [`None`], so the run compiles every unit, the fallback every miss already takes. A
//! `file_cache_dir` somebody wrote and the check refused is named in one `warning:` per process,
//! because the "invisible to the script" discipline of
//! `rule:packaging/a-bad-cache-entry-is-a-miss-never-an-error` is about a bad *entry*, and a
//! directory an operator chose that breaches the boundary is theirs to fix. A refused default
//! directory prints nothing: nobody chose it.
//!
//! # Eviction
//!
//! A content-addressed entry never needs invalidating for correctness — only for growth — so the
//! whole of eviction is a size question, and
//! `rule:packaging/eviction-rides-the-cold-miss-at-a-probability` hangs it off the *miss*: after a
//! store, with a configured probability, walk the directory and, if it is over its cap, delete
//! oldest-by-`mtime` entries down to a floor below that cap. [`Cache::store`] is the only caller,
//! [`gc`](Cache::gc) is the same walk without the roll — `nvs cache gc`, as
//! `rule:packaging/nvs-cache-gc-and-clear-are-the-deterministic-escape` names it — and nothing on
//! the read path calls either. **A warm hit performs no directory walk, checks no size and pays
//! nothing beyond the read, verify and load above**, and that is the whole cost of a warm start.
//!
//! The roll is PHP's `session.gc_probability`/`gc_divisor` shape deliberately, and the floor is
//! hysteresis: evicting to exactly the cap leaves the next miss's roll finding work again, so a
//! cache hovering at the boundary would walk on nearly every one. No rule fixes the defaults:
//! [`Eviction`] states them with their reasons.
//!
//! Every producer of a unit is wired. [`unit_for_kept`] is the compile site's whole decision,
//! and one module calls it: `crate::back_end`, which `nvs run`, `nvs test` and `script.rs`'s
//! [`Compiler`](crate::script::Compiler) compile through. The compiler is the one a `spawn
//! script` isolate and the server both resolve through. Each command resolves the configuration snapshot
//! *above* its compile, because both halves of the key are configuration — that ordering is the
//! wiring, and [`from_config`] is the only place it is read.
//!
//! `rule:packaging/nvs-build-compile-appends-the-program-to-a-copy-of-the-host` is not the other half of
//! this. A bundle carries *source*, not precompiled artifacts
//! (`rule:packaging/a-bundle-carries-source-not-artifacts`), and feeds into this cache rather than
//! out of it, so there is no already-produced payload for the cache to ship over.
//!
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime};

use memmap2::Mmap;
use nvs_config::cache::{Digest, EnvHash, artifact_key, content_hash, env_hash};
use nvs_config::trust::{self, Untrusted};
use object::Architecture;
use rand::TryRng;
use rand::rngs::SysRng;

mod per_file;

pub(crate) use per_file::{manifest, record};

pub(crate) use per_file::{Built, Kept, Pending, Source, Work, mappings};

/// The header's magic, the first four bytes of every artifact.
pub(crate) const MAGIC: [u8; 4] = *b"NVSC";

/// The header's `format_version`. A file carrying any other value is a cache miss, never an
/// error, so this is bumped rather than migrated whenever the payload's meaning changes.
pub(crate) const FORMAT_VERSION: u16 = 1;

/// The header's length in bytes: magic 4, version 2, `env_hash` 32, `payload_len` 8, checksum 32.
pub(crate) const HEADER_LEN: usize = 4 + 2 + 32 + 8 + 32;

/// The extension every published artifact carries, the `.nvsc` of the module doc's layout.
pub(crate) const EXTENSION: &str = "nvsc";

/// The module doc's header, as the fields a reader checks rather than as bytes.
///
/// `env_hash` and `checksum` are raw arrays and not [`Digest`]s: every use of them is a byte-wise
/// comparison against what this process expects, which is all a header check is, and a decoder
/// that had to build a typed digest first would need a constructor whose only caller is a file it
/// has not verified yet.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Header {
    /// The header's `format_version`, as written. A reader compares it to [`FORMAT_VERSION`].
    pub(crate) format_version: u16,
    /// `rule:config/the-extension-set-is-in-every-unit-key`'s environment digest, repeated from the path as defence in depth.
    ///
    pub(crate) env_hash: [u8; 32],
    /// The payload's length in bytes, so a truncated file is caught before its checksum is.
    pub(crate) payload_len: u64,
    /// `BLAKE3` over the payload bytes alone — never over the header.
    pub(crate) checksum: [u8; 32],
}

impl Header {
    /// The header `payload` gets when it is published under `env`.
    #[must_use]
    pub(crate) fn for_payload(env: EnvHash, payload: &[u8]) -> Self {
        Self {
            format_version: FORMAT_VERSION,
            env_hash: *env.digest().as_bytes(),
            payload_len: u64::try_from(payload.len()).expect("a payload's length fits a u64"),
            checksum: *blake3::hash(payload).as_bytes(),
        }
    }

    /// The header's on-disk bytes, magic included.
    #[must_use]
    pub(crate) fn encode(&self) -> [u8; HEADER_LEN] {
        let mut out = [0_u8; HEADER_LEN];
        out[0..4].copy_from_slice(&MAGIC);
        out[4..6].copy_from_slice(&self.format_version.to_le_bytes());
        out[6..38].copy_from_slice(&self.env_hash);
        out[38..46].copy_from_slice(&self.payload_len.to_le_bytes());
        out[46..78].copy_from_slice(&self.checksum);
        out
    }

    /// The header at the front of `bytes`, or [`None`] when there is not one there.
    ///
    /// The magic is checked here rather than by the caller because it is the one field with no
    /// typed home: everything else this returns is compared against what the process expects, and a
    /// `Header` that got past this function is one whose four bytes said `NVSC`.
    #[must_use]
    pub(crate) fn decode(bytes: &[u8]) -> Option<Self> {
        let head: &[u8; HEADER_LEN] = bytes.get(..HEADER_LEN)?.try_into().ok()?;
        if head[0..4] != MAGIC {
            return None;
        }
        Some(Self {
            format_version: u16::from_le_bytes([head[4], head[5]]),
            env_hash: head[6..38].try_into().expect("32 bytes of env_hash"),
            payload_len: u64::from_le_bytes(
                head[38..46].try_into().expect("8 bytes of payload_len"),
            ),
            checksum: head[46..78].try_into().expect("32 bytes of checksum"),
        })
    }
}

/// Why [`Cache::load`] is not returning an artifact — and, where the file is corrupt, why it is
/// taking that file with it.
///
/// The module doc's read path owns which mismatch is which and why the split is where it is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Miss {
    /// Not this process's file: absent, or headed for another format version or environment.
    Foreign,
    /// This process's file, and broken. It can never become valid, so it is deleted.
    Corrupt,
}

/// One artifact that passed every check of the read path, held in a buffer of this process's own.
///
/// This type is the whole of "verified before a single page is executable": it is constructed on
/// exactly one code path, the far side of the checksum comparison in [`Cache::load`], and it owns
/// the bytes privately, so there is no way to reach an artifact's bytes without having verified
/// them. Nothing ever hands out a mutable view of the buffer, and no page of it is ever executable:
/// the placer copies the code into a mapping of its own.
///
/// **Costs** one copy of the whole file per loaded unit, freed with this value.
#[derive(Debug)]
pub(crate) struct Verified {
    /// The whole file, header included, as one read returned it.
    bytes: Box<[u8]>,
    /// The decoded header, already checked against this process.
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "`load` decodes the header to check it, and only this module's tests read it back"
        )
    )]
    header: Header,
}

/// A verified artifact lends its payload, so a reader takes the bytes without a copy.
impl AsRef<[u8]> for Verified {
    fn as_ref(&self) -> &[u8] {
        self.payload()
    }
}

impl Verified {
    /// The artifact's payload — the bytes the header's checksum covers, and nothing else.
    #[must_use]
    pub(crate) fn payload(&self) -> &[u8] {
        &self.bytes[HEADER_LEN..]
    }

    /// The artifact's header, as it was read.
    #[cfg(test)]
    #[must_use]
    pub(crate) fn header(&self) -> Header {
        self.header
    }
}

/// The architecture the placer writes stubs for, or [`Architecture::Unknown`] on a host where it
/// writes none. `x86-64` and `aarch64` are the two, which between them are every platform of CI's
/// build matrix.
#[cfg(target_arch = "x86_64")]
const HOST_ARCH: Architecture = Architecture::X86_64;
#[cfg(target_arch = "aarch64")]
const HOST_ARCH: Architecture = Architecture::Aarch64;
#[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
const HOST_ARCH: Architecture = Architecture::Unknown;

/// Whether the writer publishes anything on this host — [`HOST_ARCH`]'s question asked of the
/// *host* rather than of a file, because an artifact no loader will ever read is a second
/// Cranelift walk every cold run pays for nothing.
///
/// `aarch64` publishes through ELF and Mach-O, which is every host that platform table names it
/// on. A COFF `aarch64` host is not on it and the object backend has no aarch64 relocation spelled
/// for COFF at all, so the artifact there is one that could never be written rather than one this
/// loader declines to read: such a host compiles every run, exactly as an architecture with no
/// backend does.
#[cfg(any(target_arch = "x86_64", all(target_arch = "aarch64", not(windows))))]
const HOST_PUBLISHES: bool = true;
#[cfg(not(any(target_arch = "x86_64", all(target_arch = "aarch64", not(windows)))))]
const HOST_PUBLISHES: bool = false;

/// x86-64's `jmp qword ptr [rip + 0]`, whose eight-byte operand follows it — a stub's whole body
/// there, and the reason no call the placer writes can be out of range.
const JUMP_THROUGH_NEXT_EIGHT: [u8; 6] = [0xFF, 0x25, 0x00, 0x00, 0x00, 0x00];

/// aarch64's spelling of that jump: `ldr x16, #8` then `br x16`, so the eight bytes the branch
/// reads again follow the instructions that read them. `x16` is the procedure-call standard's
/// first scratch register, reserved for exactly this — a linker's own veneer uses it, and no
/// callee may assume anything about it.
const LOAD_NEXT_EIGHT_AND_BRANCH: [u8; 8] = [0x50, 0x00, 0x00, 0x58, 0x00, 0x02, 0x1F, 0xD6];

/// Bytes reserved for one stub, and the alignment it gets. Sixteen on both architectures: x86-64's
/// stub needs fourteen and aarch64's exactly sixteen.
const LANDING_LEN: usize = 16;

/// The instructions a stub opens with here, with the eight bytes holding the address they jump
/// through immediately behind them — which is what both spellings above are chosen for, so the
/// placer writes the address at one offset it derives rather than at one it has to know per
/// architecture.
fn stub_body(arch: Architecture) -> Result<&'static [u8], Unloadable> {
    match arch {
        Architecture::X86_64 => Ok(&JUMP_THROUGH_NEXT_EIGHT),
        Architecture::Aarch64 => Ok(&LOAD_NEXT_EIGHT_AND_BRANCH),
        arch => Err(Unloadable::Unrepresentable(format!("a stub for {arch:?}"))),
    }
}

/// Why a verified artifact still could not be made runnable in this process.
///
/// **Every one of these is a cache miss**, never a diagnostic and never a throw —
/// `rule:packaging/a-bad-cache-entry-is-a-miss-never-an-error` puts an unresolvable symbol on
/// exactly the footing of a wrong `env_hash`: it says the file was written against a runtime
/// this process no longer matches, which is "not this process's file" rather than "broken", so
/// nothing here deletes anything either. They are distinguished at all so a test can name the
/// wall it hit.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) enum Unloadable {
    /// The stored code is malformed: an offset or a length points outside what was placed.
    Unreadable,
    /// A symbol the code leaves undefined has no address in this process.
    Unresolved(String),
    /// A relocation whose form this loader cannot represent. A `format_version` bump is what
    /// would stop an older file reaching this at all.
    Unrepresentable(String),
    /// The payload defines no entry frame, so there is nothing for a run to enter.
    NoEntry,
    /// The mapping could not be made, or could not be made executable.
    Mapping(String),
}

/// Writes a resolved relocation value into its field, or refuses because it does not fit.
///
/// A value too wide for its field is [`Unloadable::Unrepresentable`] and therefore a miss — never
/// a truncation, which would be an address that is merely wrong.
fn write_le(field: &mut [u8], value: i64) -> Result<(), Unloadable> {
    let too_wide = || Unloadable::Unrepresentable(format!("{value} in {} bytes", field.len()));
    match field.len() {
        8 => field.copy_from_slice(&value.to_le_bytes()),
        4 => field.copy_from_slice(&i32::try_from(value).map_err(|_| too_wide())?.to_le_bytes()),
        2 => field.copy_from_slice(&i16::try_from(value).map_err(|_| too_wide())?.to_le_bytes()),
        1 => field.copy_from_slice(&i8::try_from(value).map_err(|_| too_wide())?.to_le_bytes()),
        _ => return Err(too_wide()),
    }
    Ok(())
}

/// The four bytes of `field` as the one aarch64 instruction they are.
fn instruction(field: &[u8]) -> Result<u32, Unloadable> {
    let word: [u8; 4] = field.try_into().map_err(|_| Unloadable::Unreadable)?;
    Ok(u32::from_le_bytes(word))
}

/// Writes a resolved displacement into `B`/`BL`'s 26-bit immediate, which counts instructions.
///
/// The reach is ±128 MiB, and every call the placer writes names a target inside its own mapping
/// — the program's own code, or a stub beside it — so the range is a bound on how
/// large a unit may be rather than a constraint on where the host image sits.
fn write_branch26(field: &mut [u8], displacement: i64) -> Result<(), Unloadable> {
    let word = instruction(field)?;
    let out_of_reach = || Unloadable::Unrepresentable(format!("{displacement} in a 26-bit branch"));
    if displacement % 4 != 0 {
        return Err(out_of_reach());
    }
    let immediate = i32::try_from(displacement / 4).map_err(|_| out_of_reach())?;
    if !(-(1 << 25)..(1 << 25)).contains(&immediate) {
        return Err(out_of_reach());
    }
    let patched = (word & 0xFC00_0000) | (immediate.cast_unsigned() & 0x03FF_FFFF);
    field.copy_from_slice(&patched.to_le_bytes());
    Ok(())
}

/// One artifact's payload, placed, relocated and executable — the end state of the read path.
///
/// The pages are the placer's own mapping and never the file's: a call to a far-away helper needs
/// a stub placed beside the code, which no file's bytes have room for. The file is read into
/// [`Verified`]'s buffer only to be hashed and copied out of, and nothing writes to that buffer,
/// so no patch can reach the bytes that were hashed.
#[derive(Debug)]
pub(crate) struct Loaded {
    /// The mappings, each `PROT_READ | PROT_EXEC` since the placer returned and never writable
    /// again — the `MmapMut` that was the only writable view is consumed by `make_exec`.
    code: Code,
    /// Where each function of the program is, which this type's [`nvs_codegen::Placed`] impl
    /// answers from.
    functions: Addresses,
    /// The version's call table, for code placed per source file
    /// ([`nvs_codegen::compile_pieces_placed`]). `None` for one mapping.
    calls: Option<std::sync::Arc<[usize]>>,
    /// The bytes this placement mapped: all of [`Self::code`] for one mapping, and the files
    /// placed anew for code placed per source file.
    placed: usize,
    /// The source files whose code this placement mapped: every file with a function for one
    /// mapping, and the files placed anew for code placed per source file.
    placed_files: usize,
    /// The functions this placement mapped whose code this compile did not build: every function
    /// for one mapping, and for code placed per source file the functions of the files placed
    /// anew that `place_files`' `built` does not name. A kept file is not placed again, so its
    /// functions are not counted.
    reused: usize,
}

/// The code of one [`Loaded`]: the whole program in one mapping, or one mapping per source file,
/// each shared with every other version of the program whose code of that file is the same.
#[derive(Debug)]
pub(crate) enum Code {
    One(Mmap),
    Files(Box<[std::sync::Arc<per_file::FileCode>]>),
}

/// Where a [`Loaded`]'s functions are.
#[derive(Debug)]
pub(crate) enum Addresses {
    /// For [`Code::One`]: each function's offset in the mapping, by its index in the program.
    /// **Costs** one word per function, for the life of the loaded artifact.
    ByIndex(Box<[Option<usize>]>),
    /// For [`Code::Files`]: the slot of each name in the call table, shared with the program's
    /// placement. A function's row in the table is its address, so a version builds no map of
    /// its own.
    Table(std::sync::Arc<rustc_hash::FxHashMap<String, usize>>),
}

impl Loaded {
    /// The bytes this placement mapped: the code, literals and stubs it placed.
    pub(crate) const fn placed(&self) -> usize {
        self.placed
    }

    /// The source files whose code this placement mapped.
    pub(crate) const fn placed_files(&self) -> usize {
        self.placed_files
    }

    /// The functions this placement mapped from code this compile did not build.
    pub(crate) const fn reused(&self) -> usize {
        self.reused
    }

    /// The bytes of code this version runs, placed now or shared.
    pub(crate) fn code(&self) -> usize {
        match &self.code {
            Code::One(pages) => pages.len(),
            Code::Files(files) => files.iter().map(|file| file.len()).sum(),
        }
    }
}

/// The loader's last step, binding, from this side: the addresses this loader placed, by the names
/// `nvs-codegen` emitted them under.
///
/// `nvs_codegen::Descriptors::bind` derives the symbol a method's code was emitted under and asks
/// this for it, and `Descriptors::into_unit` asks again for every function the unit defines. An
/// absent name is skipped there rather than being an error, which is why this answers [`None`] and
/// not an [`Unloadable`].
#[expect(
    unsafe_code,
    reason = "a unit calls these addresses unchecked, so the loader promises what is at each"
)]
// SAFETY: the placer lays out the pieces of one program and records each offset or table slot under
// the index or the symbol of the function it placed there. A piece is this compile's own output or
// comes from an entry that was verified whole. `per_file` gives the value only to the descriptors
// the pieces were placed against. `code` keeps every mapping, and nothing writes one after
// `make_executable`. A class shared with the last unit has its code in one of those mappings, which
// `shared_still_placed` compares before the unit is made.
unsafe impl nvs_codegen::Placed for Loaded {
    fn address_of(&self, index: usize, label: &str) -> Option<*const u8> {
        match (&self.functions, &self.code, &self.calls) {
            (Addresses::ByIndex(offsets), Code::One(pages), _) => {
                let offset = (*offsets.get(index)?)?;
                Some(pages.as_ptr().wrapping_add(offset))
            }
            (Addresses::Table(slots), Code::Files(_), Some(table)) => {
                let slot = nvs_codegen::with_table_function_symbol(label, |symbol| {
                    slots.get(symbol).copied()
                })?;
                let address = *table.get(slot)?;
                (address != 0).then(|| std::ptr::with_exposed_provenance(address))
            }
            _ => None,
        }
    }

    fn calls(&self) -> Option<std::sync::Arc<[usize]>> {
        self.calls.clone()
    }
}

/// What [`Cache::store`] did — the write path's two outcomes, and neither is a failure.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Stored {
    /// This writer published the entry.
    Written,
    /// The entry was already there when the rename would have happened, so this writer discarded
    /// its own temp file. By construction the two are byte-identical.
    AlreadyPresent,
}

/// One published artifact as a walk finds it: its `mtime`, its length and its path.
type Artifact = (SystemTime, u64, PathBuf);

/// What one walk of [`Cache::gc`] or [`Cache::clear`] removed, and what it could not.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Swept {
    /// The artifacts deleted.
    pub(crate) removed: u64,
    /// Their bytes.
    pub(crate) freed: u64,
    /// The artifacts the walk tried to delete and the platform kept. On Windows that is routinely
    /// a file another process has open; the next walk finds it again.
    pub(crate) skipped: u64,
}

impl Swept {
    /// Delete the artifact at `path` and count it, as removed or as skipped. `true` when it went.
    fn remove(&mut self, path: &Path, len: u64) -> bool {
        if fs::remove_file(path).is_ok() {
            self.removed += 1;
            self.freed += len;
            true
        } else {
            self.skipped += 1;
            false
        }
    }
}

/// One cache directory, and the environment every artifact in it was compiled against.
///
/// Holding `env` here rather than passing it per call is what keeps the header's `env_hash` and
/// the key's from being able to disagree inside one process.
#[derive(Clone, Debug)]
pub(crate) struct Cache {
    dir: PathBuf,
    env: EnvHash,
    eviction: Eviction,
    /// The account every shard and artifact is judged for, which is this process's own.
    account: trust::Account,
    /// One bit per shard folder that passed the check. A shard that failed has none, so it is
    /// judged again. **Memory:** 32 bytes per cache, which its clones share.
    private_shards: Arc<[AtomicU64; 4]>,
}

/// Eviction's hysteresis floor, as a percentage of the cap: a walk that evicts anything evicts down to
/// here rather than to the cap itself, so a cache sitting at the boundary does not find work on
/// every subsequent miss. A fifth of the cap is one walk's worth of headroom — small enough that
/// the cache stays near its configured size, large enough that the walks stay rare.
const GC_FLOOR_PERCENT: u64 = 80;

/// How old an entry's modification time may be before a [`Cache::load`] moves it to now.
/// Eviction takes the oldest time first, so an entry read every day is not evicted before one
/// written yesterday and never read. **Cost:** at most one open and one metadata write per entry
/// per day, on a compile's read and never on a request.
const READ_KEEPS_FOR: Duration = Duration::from_secs(24 * 60 * 60);

/// How old a `.tmp-` file must be before [`Cache::gc`] and [`Cache::clear`] delete it. A younger
/// one may belong to a compile that is still writing it. An older one is what a writer that
/// stopped between its write and its rename left behind, and nothing reads it.
const TEMP_LIVES_FOR: Duration = Duration::from_secs(60 * 60);

/// The growth policy of `rule:packaging/eviction-rides-the-cold-miss-at-a-probability`: the size
/// the cache is kept near, and how often a miss checks.
///
/// These are `opcache.file_cache_max_size` and the
/// `opcache.file_cache_gc_probability`/`opcache.file_cache_gc_divisor` pair, which
/// [`nvs_config::tree::Opcache`] holds (`rule:config/opcache-file-cache-directives-are-system`).
/// No rule fixes their defaults, and [`Eviction::default`] is where they are decided.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Eviction {
    /// The cap in bytes. A walk finding the cache over this deletes down to [`GC_FLOOR_PERCENT`]
    /// of it; between two walks the cache may sit above it, which is the trade eviction accepts.
    pub(crate) max_size: u64,
    /// The numerator of the chance that one store walks.
    pub(crate) probability: u32,
    /// Its denominator. A zero on either side never walks, which is what a test wanting to observe
    /// the directory growing past the cap asks for.
    pub(crate) divisor: u32,
}

impl Default for Eviction {
    /// 256 MiB, walked on one store in a hundred.
    ///
    /// The cap is sized for the artifacts of every application on one host rather than for one of
    /// them: an artifact is tens of kilobytes, so this is thousands of compiled units, and a host
    /// that overruns it loses only the oldest of them to a recompile. The rate is PHP's own
    /// `session.gc_probability`/`gc_divisor` spelling, and one in a hundred is chosen against the
    /// walk's cost rather than against the clock — the walk is one `readdir` per shard on a path
    /// where a real compile has just happened, so a hundredth of that is unmeasurable, while a
    /// rarer roll would let the overshoot grow for no saving worth having.
    fn default() -> Self {
        Self {
            max_size: nvs_config::defaults::OPCACHE_FILE_CACHE_MAX_SIZE,
            probability: nvs_config::defaults::OPCACHE_FILE_CACHE_GC_PROBABILITY,
            divisor: nvs_config::defaults::OPCACHE_FILE_CACHE_GC_DIVISOR,
        }
    }
}

/// The nearest ancestor of `dir` that exists, which is `dir` itself once it does.
///
/// The directory check runs once at process start, and the cache directory is usually created by
/// the first [`store`](Cache::store) rather than by an operator, so at that moment there is often
/// nothing to examine. `rule:config/ownership-is-the-trust-boundary` answers the same question for an absent `optional` include and this
/// takes its answer whole: the check falls on the directory that would hold the thing, and walks up
/// while that one does not exist either, because the promise is only as strong as the shallowest
/// directory an attacker would have to write in order to keep it.
pub(crate) fn existing_root(dir: &Path) -> &Path {
    let mut candidate = dir;
    while !candidate.exists() {
        match candidate.parent() {
            // A relative path runs out of components at the empty path, which names the working
            // directory: ask about that rather than about nothing.
            Some(parent) if parent.as_os_str().is_empty() => return Path::new("."),
            Some(parent) => candidate = parent,
            // An absolute path whose own root is absent: let the check say so about that root.
            None => break,
        }
    }
    candidate
}

impl Cache {
    /// The cache rooted at `dir` — `opcache.file_cache_dir`, which [`nvs_config::tree::Opcache`]
    /// holds and `rule:config/opcache-file-cache-directives-are-system` makes the only spelling
    /// of — for artifacts compiled against `env`, once the ownership check of
    /// `rule:packaging/the-checksum-proves-integrity-and-ownership-proves-trust` has passed on that
    /// directory.
    ///
    /// It neither creates nor canonicalizes it: the first [`store`](Self::store) creates it, and
    /// the module doc says why the configured spelling is the one kept.
    ///
    /// # Errors
    ///
    /// [`Untrusted`], when the directory — or, while it does not exist yet, the nearest ancestor
    /// that does — is owned by another account or writable by anyone but its owner. There is no
    /// second answer for a caller to get wrong: without this, there is no `Cache` at all.
    pub(crate) fn new(dir: impl Into<PathBuf>, env: EnvHash) -> Result<Self, Untrusted> {
        let dir = dir.into();
        trust::check(existing_root(&dir))?;
        Ok(Self {
            dir,
            env,
            eviction: Eviction::default(),
            account: trust::Account::current()?,
            private_shards: Arc::default(),
        })
    }

    /// Whether `shard`, the folder of `key`, is a folder only this account can write. One that is
    /// not is deleted with its artifacts, and the answer is still `false`: the caller's read is a
    /// miss, and a store makes the folder again.
    ///
    /// **Cost:** one atomic load for a shard that passed before, and one check for the first use.
    fn shard_is_private(&self, key: Digest, shard: &Path) -> bool {
        let first = key.as_bytes()[0];
        let word = &self.private_shards[usize::from(first >> 6)];
        let bit = 1_u64 << (first & 63);
        // The bit publishes no other memory, so no ordering is needed.
        if word.load(Ordering::Relaxed) & bit != 0 {
            return true;
        }
        // Not `is_dir`, which follows a link: a store makes a folder, so a link is not its work,
        // and what is behind one is not this cache's to empty.
        let is_folder = fs::symlink_metadata(shard).is_ok_and(|meta| meta.is_dir());
        let why = if is_folder {
            match trust::check_alone_as(shard, &self.account) {
                Ok(_) => {
                    word.fetch_or(bit, Ordering::Relaxed);
                    return true;
                }
                Err(why) => why.message().to_owned(),
            }
        } else {
            format!("`{}` is not a folder", shard.display())
        };
        if !(is_folder && delete_shard(shard)) {
            static REPORTED: std::sync::Once = std::sync::Once::new();
            REPORTED.call_once(|| eprintln!("{}", refused_shard_warning(shard, &why)));
        }
        false
    }

    /// Makes `shard`, the folder of `key`, where it is missing, and makes it again where another
    /// account could write it.
    ///
    /// # Errors
    ///
    /// The create's error, or that the folder is not private and could not be deleted.
    fn prepare_shard(&self, key: Digest, shard: &Path) -> io::Result<()> {
        for _ in 0..2 {
            // Private, as `run/` is: a configured `file_cache_dir` outside the data folder does
            // not inherit its mode, and a compiled unit is code every program of this process
            // runs.
            nvs_config::data::create_private_root(shard)?;
            if self.shard_is_private(key, shard) {
                return Ok(());
            }
        }
        Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "another account can write the shard folder",
        ))
    }

    /// The same cache under a different eviction policy —`[opcache]`'s own keys, once a caller reads
    /// them out of the configuration rather than taking [`Eviction::default`].
    #[must_use]
    pub(crate) fn with_eviction(mut self, eviction: Eviction) -> Self {
        self.eviction = eviction;
        self
    }

    /// The root this cache writes under.
    #[must_use]
    pub(crate) fn dir(&self) -> &Path {
        &self.dir
    }

    /// The environment every artifact under [`dir`](Self::dir) is keyed and headed with.
    #[must_use]
    pub(crate) fn env(&self) -> EnvHash {
        self.env
    }

    /// Keys and heads every artifact read or written from now on with `env`. A reload that
    /// changes the `[[extension]]` array calls it, so the next compile misses the artifacts
    /// written under the old set.
    pub(crate) fn rekey(&mut self, env: EnvHash) {
        self.env = env;
    }

    /// The path for `key` in the module doc's layout:`<dir>/<key[0..2]>/<key[2..]>.nvsc`.
    #[must_use]
    ///
    /// **Cost:** one allocation, the path at its exact length. Every record a check loads or
    /// writes builds one.
    pub(crate) fn path(&self, key: Digest) -> PathBuf {
        const DIGITS: &[u8; 16] = b"0123456789abcdef";
        let mut pairs = [[0u8; 2]; 32];
        for (pair, byte) in pairs.iter_mut().zip(key.as_bytes()) {
            *pair = [
                DIGITS[usize::from(byte >> 4)],
                DIGITS[usize::from(byte & 0x0f)],
            ];
        }
        let hex = std::str::from_utf8(pairs.as_flattened()).expect("hex digits are ASCII");
        let (shard, rest) = hex.split_at(2);
        // Two separators, the shard, the name, its dot and its extension.
        let mut path = PathBuf::with_capacity(
            self.dir.as_os_str().len() + 2 + hex.len() + 1 + EXTENSION.len(),
        );
        path.as_mut_os_string().push(self.dir.as_os_str());
        path.push(shard);
        path.push(rest);
        path.as_mut_os_string().push(".");
        path.as_mut_os_string().push(EXTENSION);
        path
    }

    /// The read path: the artifact published under `key`, verified whole, or [`None`].
    ///
    /// [`None`] covers every failure this can have — a missing file, a foreign one, a corrupt one,
    /// an unreadable directory — because
    /// `rule:packaging/a-bad-cache-entry-is-a-miss-never-an-error` makes a bad cache entry exactly
    /// as invisible to the running script as a cold cache is. Nothing here reports, and the
    /// caller's next move is the compile it would have done anyway.
    ///
    /// The file is read whole into a buffer this process owns, and the file is closed before the
    /// first check runs, so nothing done to the file after this returns can reach the bytes it
    /// verified (`rule:packaging/the-artifact-cache-is-read-not-mapped`).
    ///
    /// **The size comes first.** A file larger than the cap (`opcache.file_cache_max_size`) is a
    /// miss before a byte of it is read, so a planted or runaway file costs one `stat`, never its
    /// size in memory. It is not deleted: a process under a larger cap may have written it, and
    /// eviction takes it first.
    ///
    /// **Then who can write it**, the shard and the file, as the module doc's *The directory check*
    /// says. The file is judged through the handle its bytes come from, so no rename between the
    /// two can pass one file and read another.
    ///
    /// **A verified entry whose modification time is older than [`READ_KEEPS_FOR`] gets now**, so
    /// eviction's oldest-first order is the order of last use.
    pub(crate) fn load(&self, key: Digest) -> Option<Verified> {
        nvs_diagnostics::work::count(nvs_diagnostics::work::Kind::StoreRead);
        let path = self.path(key);
        let mut file = fs::File::open(&path).ok()?;
        let meta = file.metadata().ok()?;
        if meta.len() > self.eviction.max_size {
            return None;
        }
        let shard = path
            .parent()
            .expect("a shard path always has the cache root above it");
        if !self.shard_is_private(key, shard) {
            return None;
        }
        if trust::check_open(&file, &meta, &path, &self.account).is_err() {
            drop(file);
            drop(fs::remove_file(&path));
            return None;
        }
        let mut bytes = Vec::with_capacity(usize::try_from(meta.len()).ok()?);
        io::Read::read_to_end(&mut file, &mut bytes).ok()?;
        drop(file);
        let bytes = bytes.into_boxed_slice();

        match Self::verify(self.env, &bytes) {
            Ok(header) => {
                keep(&path, meta.modified().ok());
                Some(Verified { bytes, header })
            }
            Err(Miss::Foreign) => None,
            Err(Miss::Corrupt) => {
                drop(fs::remove_file(&path));
                None
            }
        }
    }

    /// The read path's checks over an artifact's bytes, cheapest first, hash last.
    fn verify(env: EnvHash, bytes: &[u8]) -> Result<Header, Miss> {
        // What a crash leaves under a final name, since the writer does not sync: a file shorter
        // than a header, or one whose blocks were never written and read as zeros. No build of
        // the compiler writes either, so neither is another build's file.
        let head = bytes.get(..HEADER_LEN).ok_or(Miss::Corrupt)?;
        if head.iter().all(|&byte| byte == 0) {
            return Err(Miss::Corrupt);
        }
        let header = Header::decode(bytes).ok_or(Miss::Foreign)?;
        if header.format_version != FORMAT_VERSION || header.env_hash != *env.digest().as_bytes() {
            return Err(Miss::Foreign);
        }
        let payload = &bytes[HEADER_LEN..];
        let read = u64::try_from(payload.len()).expect("a buffer's length fits a u64");
        if header.payload_len != read {
            return Err(Miss::Corrupt);
        }
        if *blake3::hash(payload).as_bytes() != header.checksum {
            return Err(Miss::Corrupt);
        }
        Ok(header)
    }

    /// The write path: publish `payload` under `key` by one atomic rename, with no lock file.
    ///
    /// # Errors
    ///
    /// The underlying [`io::Error`] when the shard directory cannot be created, the temp file
    /// cannot be written, or the rename fails for a reason other than the final path
    /// having appeared underneath it. Every one of them means "there is no cache entry", which the
    /// next process handles as an ordinary miss; the module doc says why nothing escalates.
    ///
    /// A store does not roll for eviction. The caller that ends a compile's writes rolls once
    /// ([`roll`](Self::roll)), so a compile that stores a hundred files rolls once.
    pub(crate) fn store(&self, key: Digest, payload: &[u8]) -> io::Result<Stored> {
        let _store = crate::steps::start(crate::steps::Step::Store);
        nvs_diagnostics::work::count(nvs_diagnostics::work::Kind::StoreWrite);
        self.publish(key, payload)
    }

    /// The write itself: [`store`](Self::store), by the name a compile's own writes use.
    fn publish(&self, key: Digest, payload: &[u8]) -> io::Result<Stored> {
        let published = self.path(key);
        let shard = published
            .parent()
            .expect("a shard path always has the cache root above it");
        self.prepare_shard(key, shard)?;

        let temp = temp_path(shard)?;
        if let Err(err) = self.write_temp(&temp, payload) {
            drop(fs::remove_file(&temp));
            return Err(err);
        }

        // The existence check, immediately before the rename rather than at entry: a race that
        // both writers pass replaces one identical file with another, which is why this race is resolved
        // rather than coordinated.
        if published.exists() {
            drop(fs::remove_file(&temp));
            return Ok(Stored::AlreadyPresent);
        }
        match fs::rename(&temp, &published) {
            Ok(()) => Ok(Stored::Written),
            Err(err) => {
                drop(fs::remove_file(&temp));
                // Windows refuses a rename onto a path another process holds open, so the loser of
                // a race arrives here rather than at the branch above. The entry it wanted is on
                // disk either way.
                if published.exists() {
                    Ok(Stored::AlreadyPresent)
                } else {
                    Err(err)
                }
            }
        }
    }

    /// The write that replaces a file whose key does not name all of its content: a program's
    /// hint ([`per_file`]), and a lowered part ([`record`]), whose key covers the file and not
    /// the callees it was lowered against. It is the same temp file and the same rename, onto a
    /// path that may exist. A reader sees the old file or the new one whole. A hint is only a
    /// suggestion of which pieces to reuse, and a start checks what each part assumed.
    ///
    /// # Errors
    ///
    /// The [`io::Error`] of the shard, the temp file or the rename. Windows refuses a rename onto
    /// a file another process has open, and the file then stays the old one.
    pub(crate) fn replace(&self, key: Digest, payload: &[u8]) -> io::Result<()> {
        let _store = crate::steps::start(crate::steps::Step::Store);
        nvs_diagnostics::work::count(nvs_diagnostics::work::Kind::StoreWrite);
        let published = self.path(key);
        let shard = published
            .parent()
            .expect("a shard path always has the cache root above it");
        self.prepare_shard(key, shard)?;
        let temp = temp_path(shard)?;
        let written = self
            .write_temp(&temp, payload)
            .and_then(|()| fs::rename(&temp, &published));
        if written.is_err() {
            drop(fs::remove_file(&temp));
        }
        written
    }

    /// Eviction's probabilistic half: roll `probability` against `divisor`, and walk only on a hit.
    ///
    /// The caller that ends a compile's writes calls it once, after its last write: a compile
    /// that wrote its code ([`per_file::Pending`]'s writer's caller), and a server once a unit's
    /// records and code are written after its swap. A roll before the last write could walk while
    /// a compile's entries are written and its list is not, and delete those entries. Only a
    /// miss writes, and a miss has just paid for a real compile, so a walk is invisible against
    /// it; the warm-hit path never comes near it.
    ///
    /// Whatever the walk found is dropped. A cache directory that cannot be read is not a failure
    /// the caller hears about — the entries it published are on disk either way, and the module
    /// doc says why nothing in here escalates.
    pub(crate) fn roll(&self) {
        let Eviction {
            probability,
            divisor,
            ..
        } = self.eviction;
        if probability == 0 || divisor == 0 {
            return;
        }
        // The modulo's bias over a `u64` is immaterial against a divisor an operator writes by
        // hand: this decides how often a directory is walked, not anything a caller can observe.
        // The roll comes from the operating system, as [`temp_name`]'s does, and a roll the
        // system cannot make walks nothing.
        let Ok(roll) = SysRng.try_next_u64() else {
            return;
        };
        if u64::from(probability) <= roll % u64::from(divisor) {
            return;
        }
        drop(self.gc());
    }

    /// Eviction's walk: delete oldest-by-`mtime` artifacts until the cache is under the hysteresis
    /// floor, and answer what that removed.
    ///
    /// This is the deterministic half of eviction — what `nvs cache gc` calls, and what
    /// [`roll`](Self::roll) calls with a probability in front of it. **Nothing on the read
    /// path calls it**: eviction buys the warm-hit cost by putting every size question here.
    ///
    /// Only `.nvsc` files count toward the cap. A `.tmp-` file younger than [`TEMP_LIVES_FOR`]
    /// may belong to a writer that still has it open, so it is neither counted nor deleted:
    /// counting it would let a burst of concurrent writes evict published entries, and deleting
    /// it would break that writer's rename. An older one is deleted, whatever the cap.
    ///
    /// # Errors
    ///
    /// Whatever reading the cache directory said. A directory that does not exist yet is an empty
    /// cache, and no error.
    pub(crate) fn gc(&self) -> io::Result<Swept> {
        let (mut total, mut artifacts, temps) = self.artifacts()?;
        let mut swept = Swept::default();
        for (_, len, path) in temps {
            swept.remove(&path, len);
        }
        self.sweep_unnamed(&mut artifacts, &mut total, &mut swept);
        if total <= self.eviction.max_size {
            return Ok(swept);
        }

        // Oldest first, which is the only order eviction names.
        artifacts.sort_unstable_by_key(|(modified, _, _)| *modified);
        let floor = self.eviction.max_size / 100 * GC_FLOOR_PERCENT;
        for (_, len, path) in artifacts {
            if total <= floor {
                break;
            }
            if swept.remove(&path, len) {
                total -= len;
            }
        }
        Ok(swept)
    }

    /// Deletes every source-file entry no program list names, whatever the cap, and takes each
    /// one it deleted out of `artifacts` and `total`.
    ///
    /// Every list is read, whatever environment wrote it, so one build of the compiler never
    /// deletes another's entries from a shared directory. A list is read without its checksum:
    /// a corrupt list can only name fewer entries, which costs a recompile of those files.
    ///
    /// A process that is still writing its entries has not written its list yet, so a walk at
    /// that moment deletes them. The list it then writes names a missing entry, which is a miss on
    /// the next run and recompiles that one file.
    ///
    /// **Cost:** the first bytes of every artifact, and every list whole, on the walk the roll
    /// already makes. A list is 36 bytes per source file.
    fn sweep_unnamed(&self, artifacts: &mut Vec<Artifact>, total: &mut u64, swept: &mut Swept) {
        let mut lists = Vec::new();
        let mut entries = Vec::new();
        for (index, (_, _, path)) in artifacts.iter().enumerate() {
            let Ok(mut file) = fs::File::open(path) else {
                continue;
            };
            let mut head = [0; HEADER_LEN + 4];
            if io::Read::read_exact(&mut file, &mut head).is_err() {
                continue;
            }
            match per_file::Kind::of(&head[HEADER_LEN..]) {
                Some(per_file::Kind::List) => {
                    if let Ok(bytes) = fs::read(path) {
                        lists.push(bytes);
                    }
                }
                Some(per_file::Kind::Entry) => entries.push(index),
                _ => {}
            }
        }
        if entries.is_empty() {
            return;
        }
        let named =
            per_file::named_entries(lists.iter().filter_map(|bytes| bytes.get(HEADER_LEN..)));
        let mut removed = Vec::new();
        for index in entries {
            let (_, len, path) = &artifacts[index];
            let named = key_of(path).is_some_and(|key| named.contains(&key));
            if !named && swept.remove(path, *len) {
                *total -= len;
                removed.push(index);
            }
        }
        for index in removed.into_iter().rev() {
            artifacts.swap_remove(index);
        }
    }

    /// `nvs cache clear`: delete every artifact, whatever the cap, and answer what that removed.
    ///
    /// The same walk as [`gc`](Self::gc) with no size question, so it deletes the same `.tmp-`
    /// files and leaves the young ones alone for the same reason.
    ///
    /// # Errors
    ///
    /// Whatever reading the cache directory said, as for [`gc`](Self::gc).
    pub(crate) fn clear(&self) -> io::Result<Swept> {
        let (_, artifacts, temps) = self.artifacts()?;
        let mut swept = Swept::default();
        for (_, len, path) in artifacts.into_iter().chain(temps) {
            swept.remove(&path, len);
        }
        Ok(swept)
    }

    /// Every published artifact under the root with its `mtime` and length, and their total, and
    /// every `.tmp-` file older than [`TEMP_LIVES_FOR`].
    fn artifacts(&self) -> io::Result<(u64, Vec<Artifact>, Vec<Artifact>)> {
        let mut total = 0;
        let mut artifacts = Vec::new();
        let mut temps = Vec::new();
        let shards = match fs::read_dir(&self.dir) {
            Ok(shards) => shards,
            Err(err) if err.kind() == io::ErrorKind::NotFound => {
                return Ok((0, artifacts, temps));
            }
            Err(err) => return Err(err),
        };
        let now = SystemTime::now();
        for shard in shards {
            let shard = shard?.path();
            if !shard.is_dir() {
                continue;
            }
            for entry in fs::read_dir(&shard)? {
                let entry = entry?;
                if entry.file_name().to_string_lossy().starts_with(".tmp-") {
                    let meta = entry.metadata()?;
                    let modified = meta.modified()?;
                    if now
                        .duration_since(modified)
                        .is_ok_and(|age| age > TEMP_LIVES_FOR)
                    {
                        temps.push((modified, meta.len(), entry.path()));
                    }
                    continue;
                }
                if entry.path().extension().is_none_or(|ext| ext != EXTENSION) {
                    continue;
                }
                let meta = entry.metadata()?;
                total += meta.len();
                artifacts.push((meta.modified()?, meta.len(), entry.path()));
            }
        }
        Ok((total, artifacts, temps))
    }

    /// The temp file, header then payload, written and closed and never synced: the module doc's
    /// write path says what a crash costs. On Unix it is `0600` from the moment it exists, so the
    /// umask cannot let another account read it; on Windows it inherits the shard's DACL.
    fn write_temp(&self, temp: &Path, payload: &[u8]) -> io::Result<()> {
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut file = options.open(temp)?;
        file.write_all(&Header::for_payload(self.env, payload).encode())?;
        file.write_all(payload)
    }
}

/// Deletes the artifacts and the temp files in `shard`, and then the folder. `true` when it went.
/// Any other file in it is not this cache's, so it stays, and the folder with it.
fn delete_shard(shard: &Path) -> bool {
    for entry in fs::read_dir(shard).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.extension().is_some_and(|ext| ext == EXTENSION)
            || entry.file_name().to_string_lossy().starts_with(".tmp-")
        {
            drop(fs::remove_file(path));
        }
    }
    fs::remove_dir(shard).is_ok()
}

/// The line a process prints once for a shard folder it does not use and could not delete.
fn refused_shard_warning(shard: &Path, why: &str) -> String {
    format!(
        "warning: a folder of the compile cache is not used, so some programs are compiled again \
         on each start: {why}\n  \
         help: delete `{}`. Novis creates it again.",
        shard.display()
    )
}

/// Moves the modification time of the verified entry at `path` to now, when `modified` is older
/// than [`READ_KEEPS_FOR`]. A file this process cannot open for writing keeps its time, which
/// costs it its place in eviction's order and nothing else.
fn keep(path: &Path, modified: Option<SystemTime>) {
    let now = SystemTime::now();
    if modified.is_some_and(|modified| {
        now.duration_since(modified)
            .is_ok_and(|age| age > READ_KEEPS_FOR)
    }) && let Ok(file) = fs::File::options().write(true).open(path)
    {
        drop(file.set_modified(now));
    }
}

/// A temp file's path in `shard`: a name of `.tmp-` and 128 random bits, so two writers, in
/// this process or another, never open the same temp file. The name is written on the stack and
/// the path is one allocation of exactly its length.
///
/// The bits come from the operating system's generator ([`SysRng`]), which keeps no state.
/// `rand::rng()` keeps a generator per thread, 336 bytes made on the thread's first draw and
/// freed only when the thread ends. A store runs on a long-lived thread, such as a program's
/// compile thread, so the first store there left 336 bytes at every later rest of the server.
/// Cost: one system call per store, beside the file write the store makes anyway.
///
/// # Errors
///
/// The generator's error, where the operating system cannot give random bytes.
fn temp_path(shard: &Path) -> io::Result<PathBuf> {
    const PREFIX: &[u8] = b".tmp-";
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut bits = [0_u8; 16];
    SysRng.try_fill_bytes(&mut bits).map_err(io::Error::other)?;
    let value = u128::from_le_bytes(bits);
    let mut name = [0_u8; PREFIX.len() + 32];
    name[..PREFIX.len()].copy_from_slice(PREFIX);
    for (at, byte) in name[PREFIX.len()..].iter_mut().enumerate() {
        let shift = 4 * (31 - at);
        *byte = HEX[usize::try_from((value >> shift) & 0xf).expect("a nibble fits a usize")];
    }
    let name = std::str::from_utf8(&name).expect("the name is ASCII");
    // The separator `push` adds is one byte.
    let mut temp = PathBuf::with_capacity(shard.as_os_str().len() + 1 + name.len());
    temp.push(shard);
    temp.push(name);
    Ok(temp)
}

/// The key an artifact at `path` is stored under, read back from its shard and its file name
/// ([`Cache::path`]'s layout). `None` for a path that layout never writes.
fn key_of(path: &Path) -> Option<Digest> {
    let shard = path.parent()?.file_name()?.to_str()?;
    let rest = path.file_stem()?.to_str()?;
    let hex = format!("{shard}{rest}");
    if hex.len() != 64 {
        return None;
    }
    let mut bytes = [0_u8; 32];
    for (byte, pair) in bytes.iter_mut().zip(hex.as_bytes().chunks(2)) {
        *byte = u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok()?;
    }
    Some(Digest::from_bytes(bytes))
}

/// The key's content hash for a whole **program**: every file the entry point's `require`/`autoload`
/// graph reached, in the order `nvs_hir::resolve_program` handed them back.
///
/// A unit is that graph and not one file (`front_end`'s own doc), so a key over the entry file
/// alone would answer a stale artifact for a program whose `require`d file was the one edited —
/// the read path's verification cannot catch that, because such a payload is this toolchain's and its
/// checksum is correct. Each file goes in as its name, its text's hash and its folder, the name
/// and folder behind their lengths, so no two file sets can hash alike by running together. The
/// text goes in as [`nvs_diagnostics::SourceFile::text_hash`], which every other reader of the
/// round shares, so the digest hashes no text of its own. A file *renamed* moves the key,
/// because a diagnostic's path and a throw's frame name it. A file *moved* moves the key too: a
/// relative path given as a string literal compiles to an absolute path joined to the file's
/// folder (`rule:programs/relative-paths-resolve-from-their-file`), so the folder is a compile
/// input like the text. The folder is [`nvs_types::paths::base_folder`]'s, the exact one the join
/// used — inside a bundled executable, the folder beside it.
///
/// **`grants` is in it too**, the `[grants]` lines and `[[restrict]]` entries the program was
/// checked against ([`nvs_config::grants::Grants::digest`]). A `Core\Cap::has` compiles to the
/// capabilities its namespace holds, and a use an entry forbids does not compile, so the same
/// files under another table are another unit.
pub(crate) fn program_digest(
    files: &[nvs_types::ProgramFile<'_>],
    grants: &nvs_config::grants::Grants,
) -> Digest {
    let mut bytes = Vec::new();
    for file in files {
        let folder = nvs_types::paths::base_folder(file.src).unwrap_or_default();
        for part in [file.src.name(), folder.as_str()] {
            bytes.extend_from_slice(&u64::try_from(part.len()).unwrap_or(u64::MAX).to_le_bytes());
            bytes.extend_from_slice(part.as_bytes());
        }
        // Fixed length, so it needs no length in front of it.
        bytes.extend_from_slice(&file.src.text_hash());
    }
    // Fixed length, after every length-prefixed file, so no file set hashes alike with it.
    bytes.extend_from_slice(&grants.digest());
    content_hash(&bytes)
}

/// [`program_digest`] for the unit `nvs test` compiles, which lowers the test code `nvs run` and
/// `nvs build` leave out (`rule:testing/tests-never-reach-a-build`). One program is two units, so it
/// has two keys, and neither command loads the other one's artifact.
pub(crate) fn test_program_digest(
    files: &[nvs_types::ProgramFile<'_>],
    grants: &nvs_config::grants::Grants,
) -> Digest {
    let mut bytes = b"nvs test\0".to_vec();
    bytes.extend_from_slice(program_digest(files, grants).as_bytes());
    content_hash(&bytes)
}

/// Each file's own content hash, in the same order — what `rule:programs/no-runtime-autoload`'s program id combines, where
/// [`program_digest`] folds the same graph into the one digest a cache key needs.
///
/// The two read the same files and are deliberately not the same value. A cache key hashes each
/// file's *name* as well as its text, because a rename is observable in a diagnostic and in a
/// throw's frame; an id is a fact about the code that runs, and `nvs_config::cache::program_id`
/// states it as the unit content hashes alone. Both walk `nvs_hir::resolve_program`'s order.
pub(crate) fn unit_digests(files: &[nvs_types::ProgramFile<'_>]) -> Vec<Digest> {
    let _hash = crate::steps::start(crate::steps::Step::Hash);
    files
        .iter()
        .map(|file| Digest::from_bytes(file.src.text_hash()))
        .collect()
}

/// The key [`unit_for_kept`] reads and writes a compiled unit under: [`artifact_key`] over `env` and a
/// content half that is `BLAKE3(source ‖ level)`.
///
/// The level is Cranelift's optimisation level (`rule:testing/probes-on-is-a-tested-configuration`),
/// so a unit compiled at one level is never loaded at the other. It is in the content half and not
/// in `env` because `env` is also `Core\Program::id()`'s, and a program's identity does not change
/// with the level.
pub(crate) fn unit_key(source: Digest, env: EnvHash, level: nvs_codegen::OptLevel) -> Digest {
    let mut keyed = source.as_bytes().to_vec();
    keyed.extend_from_slice(level.name().as_bytes());
    artifact_key(content_hash(&keyed), env)
}

/// Which half of `rule:packaging/an-artifact-is-one-immutable-content-addressed-file` this run's unit came out of.
///
/// Nothing a script can observe turns on this — a miss is exactly as invisible as a cold cache
/// (`rule:packaging/a-bad-cache-entry-is-a-miss-never-an-error`) — so it exists for the tests that
/// have to tell the two paths apart, and for a caller that wants to say which one ran.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Provenance {
    /// A cold compile: this process walked Cranelift itself, and published what it built if it
    /// could.
    Compiled,
    /// The read path end to end: a payload this process verified, placed, relocated, protected
    /// and bound.
    Loaded,
}

/// The unit for `program` — out of `cache` when it holds a usable artifact for `source`, and out
/// of Cranelift when it does not. [`unit_for_counted`] without the count. Only the tests call
/// it: every command compiles through `crate::back_end`.
///
/// # Errors
///
/// Only [`nvs_codegen::CodegenError`], and only from a cold compile.
#[cfg(test)]
pub(crate) fn unit_for(
    program: &nvs_ir::Program,
    source: impl Into<Source>,
    cache: Option<&Cache>,
) -> Result<(nvs_codegen::Unit, Provenance), nvs_codegen::CodegenError> {
    unit_for_counted(program, source.into(), cache).map(|(unit, provenance, _)| (unit, provenance))
}

/// The unit for `program`, and how many functions this call compiled and reused, with its
/// store writes made: [`unit_for_kept`] for a test that keeps nothing.
///
/// # Errors
///
/// [`unit_for_kept`]'s.
#[cfg(test)]
pub(crate) fn unit_for_counted(
    program: &nvs_ir::Program,
    source: Source,
    cache: Option<&Cache>,
) -> Result<(nvs_codegen::Unit, Provenance, Work), nvs_codegen::CodegenError> {
    let per_file = PLACE_PER_FILE.load(std::sync::atomic::Ordering::Relaxed);
    unit_for_kept(program, source, cache, None, per_file).map(|built| {
        let mut work = built.work;
        // Written here, before the unit runs: this caller swaps nothing in.
        work.written = built.pending.map_or(0, |pending| {
            let written = pending.write();
            cache.inspect(|cache| cache.roll());
            written
        });
        (built.unit, built.provenance, work)
    })
}

/// Whether [`unit_for_kept`] reads and writes the store's code for `program`. The comment at its
/// one call says why each switch keeps a program out.
fn stores_pieces(program: &nvs_ir::Program) -> bool {
    unstored(program).is_none()
}

/// Why the store does not keep `program`'s code, as one word, or `None` where it does
/// ([`stores_pieces`]): `host` for a host whose code the store cannot keep, `type-checks`,
/// `debug`, `mutant`, `no-in-place` or `no-cheaper-forms`.
fn unstored(program: &nvs_ir::Program) -> Option<&'static str> {
    if !HOST_PUBLISHES {
        Some("host")
    } else if nvs_codegen::is_checking_types() {
        Some("type-checks")
    } else if program.is_debug() {
        Some("debug")
    } else if program.mutant_switch {
        Some("mutant")
    } else if !program.in_place {
        Some("no-in-place")
    } else if !program.cheaper_forms {
        Some("no-cheaper-forms")
    } else {
        None
    }
}

/// Why [`listed_key`] gives no key for `program`, as one word: [`unstored`]'s, or `per-file`
/// under per-file placement. `None` where it gives one. `--count` prints it when a start writes
/// no manifest.
pub(crate) fn unlisted(program: &nvs_ir::Program) -> Option<&'static str> {
    unstored(program).or_else(|| {
        PLACE_PER_FILE
            .load(std::sync::atomic::Ordering::Relaxed)
            .then_some("per-file")
    })
}

/// The key [`unit_for_kept`] keeps `program`'s list under in `cache`, for a program whose
/// source is `source`. `None` for a program whose code the store does not keep
/// ([`stores_pieces`]), so a program's manifest names no unit a later start cannot load.
pub(crate) fn listed_key(
    program: &nvs_ir::Program,
    source: Source,
    cache: &Cache,
) -> Option<Digest> {
    (stores_pieces(program) && !PLACE_PER_FILE.load(std::sync::atomic::Ordering::Relaxed))
        .then(|| unit_key(source.digest, cache.env(), nvs_codegen::opt_level()))
}

/// The unit the store lists under `key`, placed for `view`, a program's load view
/// (`nvs_ir::Program::load_view`), with what the load did. `None` where any part is missing or
/// fails its check, and under per-file placement, whose code [`listed_key`] does not name.
pub(crate) fn listed_unit(
    view: &nvs_ir::Program,
    cache: &Cache,
    key: Digest,
) -> Option<(nvs_codegen::Unit, Work)> {
    if PLACE_PER_FILE.load(std::sync::atomic::Ordering::Relaxed) {
        return None;
    }
    per_file::warm_list(view, cache, key, false).map(|(unit, work, _)| (unit, work))
}

/// The unit for `program`, and how many functions this call compiled and reused.
/// `rule:packaging/an-artifact-is-verified-whole-before-a-page-is-executable` and
/// `rule:packaging/a-writer-publishes-by-one-atomic-rename-and-never-a-lock`, at the one call
/// site every command reaches (`crate::back_end`). [`per_file`]'s module doc owns the store this
/// reads and writes.
///
/// Every piece `kept` holds is reused before the disk is read. With `keep`, the code is placed
/// per source file with a call table, and the pieces of the unit built come back for the
/// caller to hold until the next compile (`[opcache] incremental`). The store writes come back
/// unmade, as [`Built::pending`], for the caller to make at the time its settings name.
///
/// **Every way this can fail to use the cache is a compile and nothing else.** No cache at all
/// (the directory is absent, unwritable, or another account's — [`from_config`] answers [`None`]
/// for each), no list under the key, a header from another toolchain, a checksum that does not
/// match, a symbol this process cannot resolve: each falls through to a compile, and none of them
/// reaches the script.
///
/// **A cold compile generates each function once.** Every function is compiled through the
/// object backend into a piece, and the unit that runs is those pieces placed, with or without a
/// store. Only a debug unit, a mutation run's schema, a host with no loader and a program whose
/// pieces cannot be compiled or placed are compiled through the JIT, and the count says so.
///
/// # Errors
///
/// Only [`nvs_codegen::CodegenError`], and only from the cold compile: the cache contributes no
/// error of its own, which is `rule:packaging/a-bad-cache-entry-is-a-miss-never-an-error` stated
/// in the signature.
pub(crate) fn unit_for_kept(
    program: &nvs_ir::Program,
    source: Source,
    cache: Option<&Cache>,
    kept: Option<&Kept>,
    keep: bool,
) -> Result<Built, nvs_codegen::CodegenError> {
    let whole = |before: usize| {
        crate::steps::timed(crate::steps::Step::Codegen, || {
            nvs_codegen::compile(program)
        })
        .map(|unit| Built {
            unit,
            provenance: Provenance::Compiled,
            work: Work {
                emitted: before + program.functions.len(),
                compiled: before + program.functions.len(),
                descriptors: program.classes.len(),
                ..Work::default()
            },
            kept: None,
            pending: None,
        })
    };
    // A checked process neither reads nor writes an artifact: the key does not cover the checked
    // build's tests, so a hit would run the other build's code and a write would hand this build's
    // code to every later run (`nvs_codegen::compile_checked_types`). A program lowered under the
    // debug switch is the same case: the key does not cover the switch either
    // (`rule:testing/a-debugged-program-is-compiled-with-a-debug-switch`), and so is a mutation
    // run's schema (`nvs_ir::lower::lower_schema`). A program lowered with in-place changes or
    // the cheaper forms switched off (`nvs_ir::lower::without_in_place`,
    // `nvs_ir::lower::without_cheaper_forms`) is under another environment, which the process's
    // switches join (`nvs_config::cache::set_lowering`), and it is still kept out, because
    // only the differential checks run it. A host [`HOST_PUBLISHES`] says no for has no loader.
    // Kept code is subject to the same filter: it was built under the key, which covers none of
    // these switches.
    //
    // Every other compile goes through pieces and placement, as production's does, so a
    // placement fault shows under the type checks and the differential builds too. A compile
    // with no store reads and writes nothing. A program the store does not keep reads, writes
    // and keeps nothing either, and is placed as one mapping with direct calls. Only a debug unit and a mutation run's schema are compiled whole: their stop
    // sites and their mutant switch exist only in a unit the JIT built
    // (`nvs_codegen::compile_pieces_placed`), and the debugger reads them (`script::debug_unit`).
    if !HOST_PUBLISHES || program.is_debug() || program.mutant_switch {
        return whole(0);
    }
    let pieces = stores_pieces(program);
    let (cache, kept) = if pieces { (cache, kept) } else { (None, None) };
    let keep = keep && pieces;
    let level = nvs_codegen::opt_level();
    let source = placed_source(source, keep);
    let store = cache.map(|cache| per_file::Store {
        cache,
        key: unit_key(source.digest, cache.env(), level),
        hint: per_file::hint_key(source.name, cache.env(), level),
    });
    if let Some(store) = store
        && let Some((unit, work, kept)) = crate::steps::timed(crate::steps::Step::Warm, || {
            per_file::warm_list(program, store.cache, store.key, keep)
        })
    {
        return Ok(Built {
            unit,
            provenance: Provenance::Loaded,
            work,
            kept,
            pending: None,
        });
    }
    match per_file::compile_and_store(program, store, kept, keep) {
        Ok(built) => Ok(built),
        Err(before) => whole(before),
    }
}

/// The source [`unit_for_kept`] keys a unit's list and hint on. A kept unit's code is placed
/// per source file and reaches the program's functions through a call table
/// ([`per_file::place_files`]), so with `keep` its list and its hint are keyed apart: a
/// production run never loads code that calls through a table.
fn placed_source(source: Source, keep: bool) -> Source {
    if !keep {
        return source;
    }
    let apart = |digest: Digest| {
        let mut keyed = b"nvs placed per file\0".to_vec();
        keyed.extend_from_slice(digest.as_bytes());
        content_hash(&keyed)
    };
    Source {
        digest: apart(source.digest),
        name: apart(source.name),
    }
}

/// The key [`unit_for_kept`] lists `program`'s code under in `cache`, for a program whose source
/// is `source`, placed per source file with `keep`. `None` for a program whose code the store
/// does not keep ([`stores_pieces`]), so a server's manifest names no unit a later start cannot
/// load.
pub(crate) fn kept_key(
    program: &nvs_ir::Program,
    source: Source,
    cache: &Cache,
    keep: bool,
) -> Option<Digest> {
    stores_pieces(program).then(|| {
        unit_key(
            placed_source(source, keep).digest,
            cache.env(),
            nvs_codegen::opt_level(),
        )
    })
}

/// The unit the store lists under `key`, placed for `view`, a program's load view, as
/// [`unit_for_kept`] places it: per source file with `keep`, and then with its code and each
/// function's stored record kept for the next compile. `None` where any part is missing or
/// fails its check.
pub(crate) fn kept_unit(
    view: &nvs_ir::Program,
    cache: &Cache,
    key: Digest,
    keep: bool,
) -> Option<(nvs_codegen::Unit, Work, Option<Kept>)> {
    per_file::warm_list(view, cache, key, keep)
}

/// The source a run's unit is keyed on: [`program_digest`], and the program's name for its hint.
pub(crate) fn program_source(
    files: &[nvs_types::ProgramFile<'_>],
    grants: &nvs_config::grants::Grants,
) -> Source {
    let _hash = crate::steps::start(crate::steps::Step::Hash);
    Source {
        digest: program_digest(files, grants),
        name: per_file::program_name("run", files),
    }
}

/// [`program_source`] for the unit `nvs test` compiles, keyed on [`test_program_digest`].
pub(crate) fn test_program_source(
    files: &[nvs_types::ProgramFile<'_>],
    grants: &nvs_config::grants::Grants,
) -> Source {
    Source {
        digest: test_program_digest(files, grants),
        name: per_file::program_name("test", files),
    }
}

/// The read path in one expression: the program list under `key`, every entry it names verified,
/// placed, relocated, protected, bound and assembled — or [`None`] at the first step that says this
/// is not this process's file.
#[cfg(test)]
fn warm_hit(program: &nvs_ir::Program, cache: &Cache, key: Digest) -> Option<nvs_codegen::Unit> {
    per_file::warm_list(program, cache, key, false).map(|(unit, _, _)| unit)
}

/// "This process's own addresses", which the loader resolves every undefined symbol against, in
/// full.
///
/// Every runtime and `Core` helper by the address this process really calls it at — the same
/// tables `nvs-codegen`'s JIT resolves through — and every `nvs_class_desc_*` out of
/// `descriptors`, which holds one per class the program declared and one per `Core` class a
/// folded constant can name.
///
/// **Costs** one map of every exported helper name, built per warm hit and dropped with the
/// relocation. That is once per unit loaded, against a walk of the payload's relocations that is
/// itself proportional to the unit, so it is a constant factor on a path that has just skipped a
/// compile. Measured on a one-line program: 1,242 names in 123 allocations. A table shared by the
/// process was declined, because it is under the 5% of a start's allocations a change must save.
fn this_process(descriptors: &nvs_codegen::Descriptors) -> ThisProcess<'_> {
    ThisProcess {
        table: nvs_runtime::symbols()
            .into_iter()
            .chain(nvs_stdlib::symbols())
            .collect(),
        descriptors,
    }
}

/// [`this_process`]'s table: every helper by its address, then the unit's descriptors.
struct ThisProcess<'a> {
    table: rustc_hash::FxHashMap<&'static str, *const u8>,
    descriptors: &'a nvs_codegen::Descriptors,
}

impl ThisProcess<'_> {
    /// The address `name` has in this process, or `None` for a name nothing here defines.
    fn resolve(&self, name: &str) -> Option<*const u8> {
        self.table
            .get(name)
            .copied()
            .or_else(|| self.descriptors.resolve(name))
    }

    /// Whether `name` is a runtime or `Core` helper, whose address is the same for the whole
    /// life of the process. A descriptor's is the unit's, and moves with each compile.
    fn fixed(&self, name: &str) -> bool {
        self.table.contains_key(name)
    }
}

/// The `[opcache]` file-cache directives (`rule:config/opcache-file-cache-directives-are-system`),
/// resolved into the cache a run consults — or [`None`] for a run that consults none.
///
/// [`None`] is `opcache.file_cache = false`, [`NO_FILE_CACHE`] in the environment, a build that
/// cannot identify itself, a host with no cache root to default to, and a directory the ownership
/// check refuses. A
/// run without a cache is a run that compiles, which is the fallback every miss in this module
/// already takes, so none of them stops anything.
///
/// **One of them is reported: a `file_cache_dir` somebody wrote and the check refused.** The default
/// directory is nobody's decision and its refusal is nobody's to act on, but an operator who named
/// a directory asked for a cache there, and a server that silently compiles every unit on every
/// start is that answer withheld. It is one `warning:` line per process however many callers
/// resolve a cache, and never a refusal to start.
///
/// The build question is asked here rather than beside the default directory, because it is the one
/// case `rule:config/the-extension-set-is-in-every-unit-key`'s key does not separate and a
/// *configured* `file_cache_dir` is exactly as exposed to it as the default one.
pub(crate) fn from_config(config: &nvs_config::Config) -> Option<Cache> {
    placed(config).unwrap_or_else(|(written, why)| {
        static REPORTED: std::sync::Once = std::sync::Once::new();
        REPORTED.call_once(|| eprintln!("{}", refused_dir_warning(&written, &why)));
        None
    })
}

/// [`from_config`]'s answer with its one reported case left to the caller: the written
/// `file_cache_dir` and why the ownership check refused it. A reload reports that case
/// differently from a boot, because a reload keeps the cache already in use (`crate::reload`).
///
/// # Errors
///
/// A `file_cache_dir` somebody wrote, and the ownership check's reason for refusing it.
pub(crate) fn placed(config: &nvs_config::Config) -> Result<Option<Cache>, (String, Untrusted)> {
    placed_unless(config, std::env::var_os(NO_FILE_CACHE).as_deref())
}

/// The environment variable that turns the artifact cache off for one process, whatever the
/// configuration says: nothing is looked up and nothing is written, so every unit is compiled.
///
/// It disables on **presence**, whatever it is set to, as `NOVIS_NO_INIT` does. What sets it is a
/// run that must compile from cold and must write nothing outside its own tree — recording which
/// parts of the compiler a program reaches, where a cache hit would skip the code generator — and
/// such a run cannot edit the `nvs.toml` of each program it starts.
pub(crate) const NO_FILE_CACHE: &str = "NOVIS_NO_FILE_CACHE";

/// Whether `nvs run` places every unit per source file, with its calls through a call
/// table, as a development server places its units under `[opcache] incremental`
/// ([`per_file::place_files`]). `NOVIS_PLACE_PER_FILE` turns it on once, before any command
/// compiles ([`place_every_unit_per_file`]), and nothing turns it off.
///
/// It exists for one check: a conformance pass runs every case in that layout
/// (`rule:testing/probes-on-is-a-tested-configuration`), so a context that runs program code
/// without its request's call table fails there and not only on a development server. **Request
/// path:** nothing, because it is read once per compile. Its units are keyed apart from one
/// mapping's, as a kept unit's are.
static PLACE_PER_FILE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether [`PLACE_PER_FILE`] is on.
pub(crate) fn places_per_file() -> bool {
    PLACE_PER_FILE.load(std::sync::atomic::Ordering::Relaxed)
}

/// Turns [`PLACE_PER_FILE`] on for the rest of this process.
pub(crate) fn place_every_unit_per_file() {
    PLACE_PER_FILE.store(true, std::sync::atomic::Ordering::Relaxed);
}

/// [`placed`], with the value of [`NO_FILE_CACHE`] handed in.
fn placed_unless(
    config: &nvs_config::Config,
    switched_off: Option<&std::ffi::OsStr>,
) -> Result<Option<Cache>, (String, Untrusted)> {
    let opcache = config.opcache.as_ref();
    if switched_off.is_some() || opcache.and_then(|opcache| opcache.file_cache) == Some(false) {
        return Ok(None);
    }
    if !nvs_config::cache::build_is_identified() {
        return Ok(None);
    }
    let written = opcache.and_then(|opcache| opcache.file_cache_dir.as_deref());
    let dir = match written {
        Some(written) => PathBuf::from(written),
        None => match default_dir() {
            Some(dir) => dir,
            None => return Ok(None),
        },
    };
    let placed = Cache::new(
        dir,
        env_hash(config, &nvs_config::grants::Grants::default()),
    );
    // Every command that runs a program makes its cache here first, so no program runs before its
    // folder is reserved. The default folder is reserved with the data folder.
    if let (Ok(cache), Some(_)) = (&placed, written) {
        nvs_runtime::capability::reserve_compile_cache(&cache.dir);
    }
    match placed {
        Ok(cache) => Ok(Some(cache.with_eviction(eviction_of(opcache)))),
        Err(why) => match written {
            Some(written) => Err((written.to_owned(), why)),
            None => Ok(None),
        },
    }
}

/// Whether `now` places the artifact cache anywhere `was` does not: another `file_cache`,
/// `file_cache_dir` or eviction policy. A reload that moves none of them keeps the cache it has.
pub(crate) fn placement_moved(was: &nvs_config::Config, now: &nvs_config::Config) -> bool {
    let keys = |config: &nvs_config::Config| {
        config.opcache.as_ref().map(|opcache| {
            (
                opcache.file_cache,
                opcache.file_cache_dir.clone(),
                opcache.file_cache_max_size.clone(),
                opcache.file_cache_gc_probability,
                opcache.file_cache_gc_divisor,
            )
        })
    };
    keys(was) != keys(now)
}

/// The line [`from_config`] prints for a written `file_cache_dir` the ownership check refused.
///
/// It says what the run does instead, because "not used" alone reads as harmless and the cost is
/// a compile of every unit on every start. A breach carries the remedy; a directory that could
/// not be examined carries only what the reader said, since the remedy answers a DACL or a mode
/// that was read.
fn refused_dir_warning(written: &str, why: &Untrusted) -> String {
    let head = format!(
        "warning: `[opcache] file_cache_dir = \"{written}\"` is not used, so every program is \
         compiled again on each start: {}",
        why.message()
    );
    match why {
        Untrusted::Breach { help, .. } => format!(
            "{head}\n  \
             note: the ownership check covers the cache directory and the directory that \
             contains it\n  \
             help: {help}\n  \
             help: then run `nvs cache clear`. Another account may have changed files in the \
             directory.",
        ),
        Untrusted::Unreadable(_) => head,
    }
}

/// The default `opcache.file_cache_dir`: `cache/` in this process's data folder
/// ([`nvs_config::data::current`]), which Novis creates private to the account running it.
///
/// `None` when there is no data folder to use — the binary's own path could not be read, or the
/// startup `prepare` found the folder unusable — and a run with no directory has no cache. An
/// operator wanting another location writes `opcache.file_cache_dir`, which is `System`-class for
/// the reason `rule:config/opcache-file-cache-directives-are-system` gives.
///
/// **One directory, not one per compiler build.** `rule:config/the-extension-set-is-in-every-unit-key`'s
/// `env_hash` names the running executable, so a rebuilt compiler addresses none of the artifacts
/// its predecessor emitted however they are filed — and a directory per build would instead leave
/// each dead build's artifacts in a directory of their own, outside the one eviction budget
/// [`eviction_of`] reads and with nothing that ever reclaims them.
fn default_dir() -> Option<PathBuf> {
    nvs_config::data::current().map(nvs_config::data::Folder::cache)
}

/// The eviction policy as `[opcache]` writes it, with [`Eviction::default`] for every key it leaves out.
///
/// A value that spells nothing readable is left at the default rather than refused, which is the
/// treatment `nvs_config::cache::Revalidation::from_config` already gives `[opcache]`'s other
/// keys — the block's refusals are one decision and this is not the place to make a second.
fn eviction_of(opcache: Option<&nvs_config::tree::Opcache>) -> Eviction {
    let mut eviction = Eviction::default();
    let Some(opcache) = opcache else {
        return eviction;
    };
    if let Some(written) = opcache.file_cache_max_size.as_ref()
        && let Ok(nvs_config::value::Quantity::Bytes(bytes)) = nvs_config::value::Quantity::parse(
            "opcache.file_cache_max_size",
            nvs_config::value::Unit::Bytes,
            written,
        )
    {
        eviction.max_size = bytes;
    }
    if let Some(probability) = opcache.file_cache_gc_probability {
        eviction.probability = probability;
    }
    if let Some(divisor) = opcache.file_cache_gc_divisor {
        eviction.divisor = divisor;
    }
    eviction
}

#[cfg(test)]
mod tests {
    //! These are the bin target's unit tests and not `tests/cache.rs`, because `nvs-cli` has no
    //! library target for an integration test to link against — `tests/meta.rs` and
    //! `tests/openapi.rs` drive the built binary instead, which is the right shape for a command's
    //! output and the wrong one for a module with no command in front of it yet.

    use std::collections::BTreeSet;
    use std::fs::File;
    use std::time::{Duration, SystemTime};

    use nvs_config::Config;
    use nvs_config::cache::{artifact_key, content_hash, env_hash};

    use super::*;
    use crate::testing::open_to_the_world;

    /// A directory of this test's own, locked to this account, because
    /// `rule:packaging/the-checksum-proves-integrity-and-ownership-proves-trust`'s check reads the
    /// cache directory *and its parent*, and a cache in a directory others can write is refused
    /// before any test's own subject is reached.
    fn scratch(name: &str) -> nvs_repo::Scratch {
        nvs_repo::scratch_private(name)
    }

    /// The environment this test process compiles for, with no extensions configured.
    fn env() -> EnvHash {
        env_hash(&Config::default(), &nvs_config::grants::Grants::default())
    }

    #[test]
    fn a_temp_path_is_a_random_hex_name_in_its_shard_at_its_exact_length() {
        let shard = Path::new("root").join("ab");
        let first = temp_path(&shard).expect("the generator gives bytes");
        let second = temp_path(&shard).expect("the generator gives bytes");
        assert_eq!(first.parent(), Some(shard.as_path()));
        let name = first
            .file_name()
            .and_then(|name| name.to_str())
            .expect("the name is text");
        let hex = name.strip_prefix(".tmp-").expect("the name starts `.tmp-`");
        assert_eq!(hex.len(), 32);
        assert!(
            hex.bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        );
        assert_ne!(first, second, "two temp paths never share a name");
        assert_eq!(first.capacity(), first.as_os_str().len());
    }

    /// Every name directly inside `dir`, sorted.
    fn entries(dir: &Path) -> BTreeSet<String> {
        fs::read_dir(dir)
            .expect("the directory is readable")
            .map(|entry| {
                entry
                    .expect("the entry is readable")
                    .file_name()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect()
    }

    /// Backdate `path` by `seconds`, which is the only way a case can say which entry is oldest:
    /// eviction goes by `mtime` and files written in one loop differ by microseconds.
    fn age(path: &Path, seconds: u64) {
        File::options()
            .write(true)
            .open(path)
            .expect("the artifact is writable by the account that wrote it")
            .set_modified(SystemTime::now() - Duration::from_secs(seconds))
            .expect("the filesystem records a modification time");
    }

    /// What every file under the cache root occupies, which is the quantity eviction's cap is about.
    fn total_size(dir: &Path) -> u64 {
        let mut total = 0;
        for shard in fs::read_dir(dir).expect("the cache root is readable") {
            let shard = shard.expect("the entry is readable").path();
            if !shard.is_dir() {
                continue;
            }
            for entry in fs::read_dir(&shard).expect("a shard is readable") {
                total += entry
                    .expect("the entry is readable")
                    .metadata()
                    .expect("an artifact reports its length")
                    .len();
            }
        }
        total
    }

    /// `rule:packaging/eviction-rides-the-cold-miss-at-a-probability`: eviction rides on the end of a compile's writes and on nothing else, it is the roll that decides
    /// whether it happens at all, and it deletes oldest-first down to a floor under the cap. The
    /// half that is a performance property rather than a policy one is the middle assertion: a
    /// warm hit over a cache that is *already* over its cap walks nothing.
    #[test]
    fn eviction_is_piggybacked_and_off_the_request_path() {
        let dir = scratch("eviction");
        let cap = 4 * 1024;
        let always = Eviction {
            max_size: cap,
            probability: 1,
            divisor: 1,
        };
        let never = Eviction {
            probability: 0,
            ..always
        };

        // Entries of a kilobyte each under a cache that never walks, oldest first. The directory
        // ends well over its cap, which is what makes the assertions below measurements of the
        // roll rather than of the writes.
        let cold = Cache::new(dir.path(), env())
            .expect("a scratch directory of this test's own")
            .with_eviction(never);
        let mut keys = Vec::new();
        for unit in 0..6u8 {
            let payload = vec![unit; 1024];
            let key = artifact_key(content_hash(&payload), cold.env());
            cold.store(key, &payload).expect("writable");
            age(&cold.path(key), u64::from(60 - unit));
            keys.push(key);
        }
        assert!(
            total_size(&dir) > cap,
            "a store that does not roll never evicts, whatever the directory holds",
        );

        // A hit is not a miss. Eviction hangs the roll off the end of a compile's writes alone, so
        // this cannot evict however the roll would have gone — and this cache's roll always fires.
        let hot = Cache::new(dir.path(), env())
            .expect("a scratch directory of this test's own")
            .with_eviction(always);
        let over = total_size(&dir);
        assert!(
            hot.load(keys[0]).is_some(),
            "the oldest entry is there to be hit"
        );
        assert_eq!(
            total_size(&dir),
            over,
            "a warm hit walks nothing, checks no size and deletes nothing",
        );

        // One miss later: the roll fires, the walk finds the cache over its cap, and the oldest
        // entries go — to the floor rather than to the cap, so the next store does not find work
        // again immediately.
        let payload = vec![0xEE; 1024];
        let fresh = artifact_key(content_hash(&payload), hot.env());
        hot.store(fresh, &payload).expect("writable");
        hot.roll();

        let left = total_size(&dir);
        assert!(
            left <= cap / 100 * GC_FLOOR_PERCENT,
            "the walk evicts past the cap to the hysteresis floor: {left} bytes left",
        );
        assert!(
            hot.path(fresh).exists() && !hot.path(keys[0]).exists(),
            "oldest-by-mtime goes first, and the entry this very store published stays",
        );
        assert!(
            hot.load(*keys.last().expect("six keys")).is_some(),
            "and it stops at the floor rather than clearing the cache",
        );

        drop(fs::remove_dir_all(&dir));
    }

    /// The default cache is `cache/` in the data folder, and the data folder beside the binary is
    /// checked without the binary's directory. The cache's own check examines `cache/` and its
    /// parent, the private data folder, so a binary's directory other accounts can change does
    /// not cost the default folder its cache.
    #[test]
    fn the_default_cache_passes_when_the_binary_directory_is_open_to_others() {
        let root = nvs_repo::scratch_private("default-cache");
        let bin = root.join("bin");
        fs::create_dir(&bin).expect("the binary's directory");
        open_to_the_world(&bin);
        let data = bin.join(nvs_config::data::NAME);
        nvs_config::data::create_private_root(&data.join("cache")).expect("the data folder");

        Cache::new(data.join("cache"), env())
            .expect("the check stops at the private data folder above the cache");
    }

    /// `rule:packaging/the-checksum-proves-integrity-and-ownership-proves-trust`, which is `rule:config/ownership-is-the-trust-boundary` applied to `opcache.file_cache_dir`: a directory another local
    /// account can write is refused once, at construction, rather than entry by entry — that
    /// principal can compute a valid header and checksum over bytes of their own choosing, so
    /// there is nothing per entry that could catch them.
    // covers: tools:cli/the-compile-cache
    #[test]
    fn a_world_writable_cache_directory_is_refused() {
        let root = scratch("trust");
        let dir = root.join("artifacts");
        fs::create_dir_all(&dir).expect("a cache directory to open up");

        Cache::new(&dir, env()).expect("a directory this account owns is inside the boundary");
        Cache::new(root.join("not-yet"), env())
            .expect("one the first store creates is checked at its ancestor");

        open_to_the_world(&dir);

        let why = Cache::new(&dir, env())
            .expect_err("any local account could drop a valid-looking artifact in here");
        assert!(
            matches!(why, Untrusted::Breach { .. }),
            "the directory was examined and refused, not merely unreadable: {why:?}",
        );
        assert!(
            why.message().contains("artifacts"),
            "the refusal names the directory it is about: {}",
            why.message(),
        );
        assert!(
            Cache::new(dir.join("shard"), env()).is_err(),
            "a directory that does not exist yet takes the answer of the ancestor that would hold \
             it, which is the only place that promise can be kept",
        );

        let warning = refused_dir_warning("artifacts", &why);
        assert!(
            warning.starts_with("warning:") && warning.contains("file_cache_dir"),
            "a written directory that is refused is said so, naming the key: {warning}",
        );
        assert!(
            warning.contains("compiled again") && warning.contains("help:"),
            "with what the run does instead and what to do about it: {warning}",
        );

        drop(fs::remove_dir_all(&root));
    }

    /// The check of the cache directory does not see what is inside it. An account that wrote there
    /// while it was open leaves a shard or a file that the repair of the directory does not touch,
    /// so both are judged before a payload is used, and the next store makes a private one.
    // covers: tools:cli/the-compile-cache
    #[test]
    fn a_shard_or_an_artifact_others_can_write_is_never_loaded() {
        let root = scratch("planted");
        let payload = b"; a planted unit".as_slice();
        // A new value each time, as a new process has: a shard that passed is not judged again.
        let open = || Cache::new(root.path(), env()).expect("the cache directory is private");
        let key = artifact_key(content_hash(payload), env());

        open().store(key, payload).expect("writable");
        assert!(open().load(key).is_some(), "a private shard and artifact");

        let artifact = open().path(key);
        open_to_the_world(artifact.parent().expect("an artifact has a shard"));
        assert!(
            open().load(key).is_none(),
            "any account can write the shard"
        );
        assert_eq!(
            open().store(key, payload).expect("the shard is made again"),
            Stored::Written,
        );
        assert!(open().load(key).is_some(), "the new shard is private");

        open_to_the_world(&artifact);
        assert!(open().load(key).is_none(), "any account can write the file");
        assert_eq!(
            open().store(key, payload).expect("the file is gone"),
            Stored::Written,
        );
        assert!(open().load(key).is_some(), "the new file is private");
    }

    /// The typed tree `text` deserializes to, or the [`Diagnostic`] refusing it — the two answers
    /// the pair of cases below are about, both being claims about which key an operator writes.
    ///
    /// [`Diagnostic`]: nvs_diagnostics::Diagnostic
    fn parsed(text: &str) -> Result<Config, nvs_diagnostics::Diagnostic> {
        let mut sources = nvs_diagnostics::SourceMap::new();
        nvs_config::file::parse::<Config>(&mut sources, "nvs.toml", text).1
    }

    /// `NOVIS_NO_FILE_CACHE` turns off a cache the configuration places, and its absence leaves
    /// that cache where the configuration put it.
    #[test]
    fn the_environment_switch_turns_a_configured_cache_off() {
        let root = scratch("switched-off");
        let dir = root.join("artifacts");
        let written = format!("[opcache]\nfile_cache_dir = '{}'\n", dir.display());
        let config = parsed(&written).expect("the configuration parses");

        let off = placed_unless(&config, Some(std::ffi::OsStr::new("1")));
        assert!(matches!(off, Ok(None)), "the switch leaves no cache");
        let empty = placed_unless(&config, Some(std::ffi::OsStr::new("")));
        assert!(
            matches!(empty, Ok(None)),
            "an empty value is still presence"
        );
        let on = placed_unless(&config, None).expect("a directory this account owns");
        assert_eq!(on.map(|cache| cache.dir().to_path_buf()), Some(dir));

        drop(fs::remove_dir_all(&root));
    }

    /// `rule:config/opcache-file-cache-directives-are-system`: `opcache.file_cache_dir` is where the artifact cache lives and
    /// [`from_config`] reads that key alone. The path arrives through the parser rather than a
    /// struct literal so the case covers the whole chain — the text an operator writes, the field
    /// the tree documents, and the root [`Cache::dir`] hands back.
    // covers: tools:cli/the-compile-cache
    #[test]
    fn the_configured_cache_directory_is_read_from_the_key_the_tree_documents() {
        let root = scratch("configured");
        let dir = root.join("artifacts");
        // A TOML literal string, since a Windows path is mostly backslashes.
        let written = format!("[opcache]\nfile_cache_dir = '{}'\n", dir.display());

        let config = parsed(&written).expect("the key the tree documents is the key it parses");
        let cache =
            from_config(&config).expect("a directory this account owns passes the ownership check");

        assert_eq!(
            cache.dir(),
            dir,
            "the written path is the cache root itself, not a per-build directory under it",
        );

        drop(fs::remove_dir_all(&root));
    }

    /// `rule:config/opcache-file-cache-directives-are-system`: `[cache] dir` is not a field of the
    /// typed tree, so a file carrying it is refused as a directive that does not exist rather than
    /// parsed and ignored. Ignoring it would leave an operator who wrote it believing the cache had
    /// moved while the process kept writing where it always had.
    // covers: tools:cli/the-compile-cache
    #[test]
    fn a_cache_directory_written_in_the_retired_spelling_is_reported_not_ignored() {
        let refusal = parsed("[cache]\ndir = '/srv/novis/artifacts'\n")
            .expect_err("`dir` is no longer a field of `[cache]`, which denies an unknown key");

        assert_eq!(
            refusal.code,
            Some(nvs_diagnostics::code::E_BAD_DIRECTIVE),
            "a key that does not exist is `E0601`: {}",
            refusal.message,
        );
        assert!(
            refusal.message.contains("dir"),
            "the refusal names the key that has to move: {}",
            refusal.message,
        );
        assert!(
            refusal.notes.iter().any(|note| note.contains("[cache]")),
            "and the block holding it, which is where an operator looks: {:?}",
            refusal.notes,
        );
        assert!(
            parsed("[opcache]\nfile_cache_dir = '/srv/novis/artifacts'\n").is_ok(),
            "the spelling that survives takes the same path in the same file",
        );
    }

    /// `rule:packaging/an-artifact-is-one-immutable-content-addressed-file` and `rule:packaging/an-artifact-is-a-relocatable-object-behind-a-self-describing-header`: the address is the content, the layout is a two-character fan-out, and a
    /// published file is never rewritten in place.
    /// A configured cache folder outside the data folder still gets private shards and artifacts:
    /// each shard folder is `0700` and each artifact `0600`, whatever the umask lets through.
    #[cfg(unix)]
    #[test]
    fn a_shard_and_its_artifact_are_private() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = scratch("private");
        let cache = Cache::new(dir.path(), env()).expect("a scratch directory of this test's own");
        let payload = b"; a private unit".as_slice();
        let key = artifact_key(content_hash(payload), cache.env());
        assert_eq!(
            cache.store(key, payload).expect("writable"),
            Stored::Written
        );
        let artifact = cache.path(key);
        let shard = artifact.parent().expect("an artifact has a shard");
        let mode = |path: &Path| {
            fs::metadata(path)
                .expect("the path exists")
                .permissions()
                .mode()
                & 0o777
        };
        assert_eq!(mode(shard), 0o700, "the shard folder's mode");
        assert_eq!(mode(&artifact), 0o600, "the artifact's mode");
    }

    // covers: tools:cli/the-compile-cache
    #[test]
    fn the_cache_is_a_fan_out_of_immutable_content_addressed_files() {
        let dir = scratch("fanout");
        let cache = Cache::new(dir.path(), env()).expect("a scratch directory of this test's own");
        assert_eq!(
            cache.dir(),
            dir.path(),
            "the root is `opcache.file_cache_dir` and nothing under it"
        );

        let first = b"; the first unit's payload".as_slice();
        let second = b"; a second, different unit".as_slice();
        let first_key = artifact_key(content_hash(first), cache.env());
        let second_key = artifact_key(content_hash(second), cache.env());

        assert_eq!(
            cache.store(first_key, first).expect("writable"),
            Stored::Written
        );
        assert_eq!(
            cache.store(second_key, second).expect("writable"),
            Stored::Written
        );

        // The layout: `<dir>/<key[0..2]>/<key[2..]>.nvsc`, and the shard is the key's own first byte.
        for (key, payload) in [(first_key, first), (second_key, second)] {
            let hex = key.to_string();
            let path = cache.path(key);
            assert_eq!(
                path,
                dir.join(&hex[..2]).join(format!("{}.nvsc", &hex[2..])),
                "the path is the key, fanned out at two characters"
            );
            assert_eq!(hex.len(), 64, "a BLAKE3 key is 64 hex characters");

            // The file shape: header then payload, and the header's own fields.
            let bytes = fs::read(&path).expect("the published file is readable");
            assert_eq!(bytes.len(), HEADER_LEN + payload.len());
            assert_eq!(&bytes[..4], &MAGIC);
            assert_eq!(&bytes[HEADER_LEN..], payload);
            assert_eq!(
                Header::for_payload(cache.env(), payload)
                    .encode()
                    .as_slice(),
                &bytes[..HEADER_LEN],
                "the header is the module doc's field order, little-endian"
            );
        }

        // Content-addressed: the same bytes under the same environment are the same file, and
        // different bytes are a different one.
        assert_ne!(cache.path(first_key), cache.path(second_key));
        assert_eq!(artifact_key(content_hash(first), cache.env()), first_key);

        // Immutable: a second store of the same key publishes nothing and leaves the bytes alone.
        let before = fs::read(cache.path(first_key)).expect("readable");
        assert_eq!(
            cache.store(first_key, first).expect("writable"),
            Stored::AlreadyPresent
        );
        assert_eq!(
            fs::read(cache.path(first_key)).expect("readable"),
            before,
            "a published artifact is never rewritten"
        );

        // The fan-out is directories, one per distinct leading byte, and nothing else is at the
        // root — no index, no manifest.
        let shards = entries(&dir);
        assert!(shards.iter().all(|name| name.len() == 2), "{shards:?}");
        assert!(
            shards.contains(&first_key.to_string()[..2])
                && shards.contains(&second_key.to_string()[..2])
        );

        drop(fs::remove_dir_all(&dir));
    }

    /// `rule:packaging/a-writer-publishes-by-one-atomic-rename-and-never-a-lock`: concurrent writers of one key resolve by rename. Exactly one file exists
    /// afterwards, it holds the right bytes, and no lock file and no temp file were left behind.
    #[test]
    fn a_concurrent_write_resolves_by_rename_with_no_lock_file() {
        let dir = scratch("concurrent");
        let cache = Cache::new(dir.path(), env()).expect("a scratch directory of this test's own");
        let payload = b"; the unit eight threads all compiled at once".as_slice();
        let key = artifact_key(content_hash(payload), cache.env());

        let outcomes: Vec<Stored> = std::thread::scope(|scope| {
            let handles: Vec<_> = (0..8)
                .map(|_| scope.spawn(|| cache.store(key, payload).expect("writable")))
                .collect();
            handles
                .into_iter()
                .map(|handle| handle.join().expect("no writer panics"))
                .collect()
        });

        assert!(
            outcomes.contains(&Stored::Written),
            "one writer published it: {outcomes:?}"
        );

        // The claim: the shard holds the artifact and nothing else. A lock file would be a second
        // entry here, and so would any temp file a writer failed to discard.
        let shard = cache
            .path(key)
            .parent()
            .expect("the shard is under the root")
            .to_path_buf();
        let left = entries(&shard);
        assert_eq!(
            left,
            BTreeSet::from([format!("{}.nvsc", &key.to_string()[2..])]),
            "no lock file, no leftover temp file"
        );

        let bytes = fs::read(cache.path(key)).expect("the published file is readable");
        assert_eq!(&bytes[HEADER_LEN..], payload);
        assert_eq!(
            &bytes[..HEADER_LEN],
            Header::for_payload(cache.env(), payload)
                .encode()
                .as_slice()
        );

        drop(fs::remove_dir_all(&dir));
    }

    /// `rule:packaging/an-artifact-is-verified-whole-before-a-page-is-executable`: an artifact is checked over its whole length before [`Cache::load`] will hand
    /// back the handle a mapper would take, and the check is the byte-exact one.
    ///
    /// What is assertable today is the ordering and the coverage, which is what the rule's claim
    /// reduces to: a [`Verified`] exists on exactly one path, so any input that fails any check
    /// produces no handle at all, and *every* byte position of the payload is covered — a flip in
    /// the first byte, the last byte or the middle is caught alike, which is what distinguishes a
    /// whole-payload hash from a prefix check that would pass a doctored tail. That the `mprotect`
    /// on the far side of it is reached only through a [`Verified`] is
    /// the claim of `per_file`'s `a_placed_page_is_executable_and_never_writable`, and
    /// this case stops at the handle on purpose: its payload is bytes no loader could place.
    #[test]
    fn an_artifact_is_verified_whole_before_any_page_is_executable() {
        let dir = scratch("verify");
        let cache = Cache::new(dir.path(), env()).expect("a scratch directory of this test's own");
        let payload = b"; a compiled unit's payload, long enough to have a middle".as_slice();
        let key = artifact_key(content_hash(payload), cache.env());

        assert!(
            cache.load(key).is_none(),
            "a cold cache is a miss and not an error"
        );
        cache.store(key, payload).expect("writable");

        let hit = cache.load(key).expect("a published artifact verifies");
        assert_eq!(hit.payload(), payload, "the payload is the bytes stored");
        assert_eq!(hit.header(), Header::for_payload(cache.env(), payload));
        drop(hit);

        // Whole, not prefixed: every position is inside the hash, including the last one.
        let path = cache.path(key);
        let good = fs::read(&path).expect("readable");
        for at in [
            HEADER_LEN,
            HEADER_LEN + payload.len() / 2,
            HEADER_LEN + payload.len() - 1,
        ] {
            let mut doctored = good.clone();
            doctored[at] ^= 0x01;
            fs::write(&path, &doctored).expect("writable");
            assert!(
                cache.load(key).is_none(),
                "a flipped byte at {at} is not a hit"
            );
            assert!(
                !path.exists(),
                "a corrupt entry is deleted, never left to be re-read"
            );
        }

        // A truncated payload is caught by `payload_len`, one step before the checksum.
        fs::create_dir_all(path.parent().expect("a shard")).expect("writable");
        fs::write(&path, &good[..good.len() - 1]).expect("writable");
        assert!(cache.load(key).is_none(), "a truncated artifact is a miss");
        assert!(!path.exists(), "and it is deleted too");

        // What a crash can leave, since the writer does not sync: a partial header, an empty
        // file and a header of zeros. Each is a miss, and each is deleted, so the next run's
        // write can publish under the name.
        let zeros = vec![0_u8; good.len()];
        for (label, torn) in [
            ("a partial header", &good[..HEADER_LEN / 2]),
            ("an empty file", &good[..0]),
            ("a header of zeros", &zeros[..]),
        ] {
            fs::create_dir_all(path.parent().expect("a shard")).expect("writable");
            fs::write(&path, torn).expect("writable");
            assert!(cache.load(key).is_none(), "{label} is a miss");
            assert!(!path.exists(), "{label} is deleted");
        }

        drop(fs::remove_dir_all(&dir));
    }

    /// `rule:packaging/an-artifact-is-verified-whole-before-a-page-is-executable`: a tampered artifact is rejected, silently, and the file goes with it — while a
    /// file that is merely *foreign* is left alone.
    ///
    /// The foreign cases are the ones `rule:packaging/a-bad-cache-entry-is-a-miss-never-an-error`
    /// calls a cache miss rather than corruption: a wrong
    /// magic, a wrong `format_version` and a wrong `env_hash`. Deleting on those would let one build
    /// of the compiler evict another's entries out of a shared cache directory, which the module doc
    /// states as the reason the split is where it is.
    #[test]
    fn a_tampered_artifact_is_rejected() {
        let dir = scratch("tampered");
        let cache = Cache::new(dir.path(), env()).expect("a scratch directory of this test's own");
        let payload = b"; the unit an attacker would like to replace".as_slice();
        let key = artifact_key(content_hash(payload), cache.env());
        cache.store(key, payload).expect("writable");

        let path = cache.path(key);
        let good = fs::read(&path).expect("readable");

        // Tampered: the payload is not what the header says it is. Nothing is returned, nothing is
        // reported, and the entry is gone.
        let mut swapped = good.clone();
        let chosen = vec![b'x'; payload.len()];
        swapped[HEADER_LEN..].copy_from_slice(&chosen);
        assert_eq!(swapped.len(), good.len(), "the same length, other bytes");
        fs::write(&path, &swapped).expect("writable");
        assert!(cache.load(key).is_none(), "a tampered payload is rejected");
        assert!(!path.exists(), "and the entry is deleted");

        // Foreign in each way the header can be: each is a miss, and each file survives.
        for (label, doctor) in [("magic", 0_usize), ("format_version", 4), ("env_hash", 6)] {
            let mut foreign = good.clone();
            foreign[doctor] ^= 0xff;
            fs::create_dir_all(path.parent().expect("a shard")).expect("writable");
            fs::write(&path, &foreign).expect("writable");
            assert!(cache.load(key).is_none(), "a wrong {label} is a miss");
            assert!(
                path.exists(),
                "a wrong {label} means `not mine`, not `broken` — the file stays"
            );
        }

        // And the real entry still verifies once it is back.
        fs::write(&path, &good).expect("writable");
        assert_eq!(
            cache.load(key).expect("the original verifies").payload(),
            payload
        );

        drop(fs::remove_dir_all(&dir));
    }

    /// `rule:packaging/an-artifact-is-verified-whole-before-a-page-is-executable`: a stored record
    /// with any byte changed, and one with bytes added, removed or repeated, is never loaded.
    #[test]
    fn changed_bytes_of_a_stored_record_are_never_loaded() {
        let dir = scratch("changed-bytes");
        let cache = Cache::new(dir.path(), env()).expect("a scratch directory of this test's own");
        let payload = b"; a compiled unit's payload, long enough to have a middle".as_slice();
        let key = artifact_key(content_hash(payload), cache.env());
        cache.store(key, payload).expect("writable");
        let path = cache.path(key);
        let good = fs::read(&path).expect("readable");

        let mut changed = nvs_repo::Changed::new(4);
        let one_byte: Vec<Vec<u8>> = (0..good.len())
            .map(|at| {
                let mut bytes = good.clone();
                bytes[at] ^= 1 << changed.below(8);
                bytes
            })
            .collect();
        let more = (0..1000).map(|_| changed.of(&good));
        for (round, bytes) in one_byte.into_iter().chain(more).enumerate() {
            fs::write(&path, &bytes).expect("writable");
            assert!(cache.load(key).is_none(), "round {round}: {bytes:?}");
        }

        fs::write(&path, &good).expect("writable");
        let hit = cache.load(key).expect("the original verifies");
        assert_eq!(hit.payload(), payload);
    }

    /// `rule:packaging/an-artifact-is-a-relocatable-object-behind-a-self-describing-header`: what a writer publishes is the object `nvs_codegen::compile_object` wrote,
    /// and the name the loader will resolve a descriptor against is derived on *this* side of
    /// the crate boundary, from the class's label alone.
    ///
    /// The two halves are one case because neither says much alone. A round trip over bytes is
    /// already pinned by [`an_artifact_is_verified_whole_before_any_page_is_executable`], and the
    /// spelling of the symbol is `nvs-codegen`'s own unit test. What is new is that they meet: the
    /// artifact this crate stored carries, *undefined*, exactly the name
    /// [`nvs_codegen::class_desc_symbol`] mints for a class the program declared — which is the
    /// whole of what a warm hit has to resolve before a page of it may run.
    #[test]
    fn a_published_artifact_is_the_object_the_compiler_wrote() {
        use object::{Object, ObjectSymbol};

        let dir = scratch("payload");
        let source = dir.join("program.nvs");
        fs::write(
            &source,
            "<?nvs\nclass Widget { public int $n = 1; }\nWidget $w = new Widget();\necho $w->n;\n",
        )
        .expect("a scratch directory of this test's own is writable");

        let checked = crate::front_end(&source).expect("a program with no error diagnostics");
        let program = nvs_ir::lower::lower_program_reusing(
            nvs_ir::lower::ENTRY_SCRIPT_LABEL,
            &checked.program_files(),
            &checked.exprs,
            &checked.interner,
            &checked.enums,
            &checked.layouts,
            nvs_ir::lower::Tests::Omit,
            None,
        )
        .expect("with nothing reusable, every file is lowered")
        .0;
        let payload = nvs_codegen::compile_object(&program).expect("a host-format object");

        let cache = Cache::new(dir.join("cache"), env()).expect("a directory of this test's own");
        let key = artifact_key(content_hash(&payload), cache.env());
        assert_eq!(
            cache.store(key, &payload).expect("writable"),
            Stored::Written
        );

        let hit = cache.load(key).expect("a published artifact verifies");
        assert_eq!(
            hit.payload(),
            payload.as_slice(),
            "a payload is published and read back byte for byte — nothing here transforms it"
        );

        let artifact = object::File::parse(hit.payload()).expect("a relocatable object");
        // Mach-O prefixes every linker-visible name with `_` and ELF and COFF do not, so what the
        // symbol table holds is the object format's spelling of the name
        // `nvs_codegen::class_desc_symbol` mints rather than that name itself. Deriving it from
        // the artifact's own format is what keeps this a claim about the *symbol* on every host.
        let minted = nvs_codegen::class_desc_symbol("Widget");
        let wanted = match artifact.format() {
            object::BinaryFormat::MachO => format!("_{minted}"),
            _ => minted,
        };
        let descriptor = artifact
            .symbols()
            .find(|symbol| symbol.name() == Ok(wanted.as_str()))
            .unwrap_or_else(|| {
                panic!("the artifact names no `{wanted}`, so nothing would relocate a descriptor")
            });
        assert!(
            descriptor.is_undefined(),
            "`{wanted}` is defined by the artifact, so it carries an address from the compiling \
             process instead of a relocation"
        );

        drop(fs::remove_dir_all(&dir));
    }

    /// A real compiled payload for the program at `source`, written through the object backend:
    /// bytes a test stores, damages and reads back, which nothing here runs.
    fn unit_of(source: &Path) -> Vec<u8> {
        let checked = crate::front_end(source).expect("a program with no error diagnostics");
        let program = nvs_ir::lower::lower_program_reusing(
            nvs_ir::lower::ENTRY_SCRIPT_LABEL,
            &checked.program_files(),
            &checked.exprs,
            &checked.interner,
            &checked.enums,
            &checked.layouts,
            nvs_ir::lower::Tests::Omit,
            None,
        )
        .expect("with nothing reusable, every file is lowered")
        .0;
        nvs_codegen::compile_object(&program).expect("a host-format object")
    }

    /// The environment that `rule:config/the-extension-set-is-in-every-unit-key`'s digest would call
    /// another toolchain's.
    ///
    /// Its `[[extension]]` array is the only contribution to that digest a test in this process
    /// can move — the triple, the CPU feature bitset and the compiler build are all read off the
    /// running binary — and moving it is enough, because the digest folds them all into one value.
    fn other_toolchain() -> EnvHash {
        let config: Config =
            toml::from_str("[[extension]]\npath = \"an-extension-this-one-lacks\"")
                .expect("a tree carrying one extension");
        env_hash(&config, &nvs_config::grants::Grants::default())
    }

    /// A compile with no store places its pieces as one mapping and writes nothing, as
    /// production's compile places them. A program the store does not keep is placed the same
    /// way with a store open, keeps nothing although `keep` is passed, and writes nothing there.
    #[test]
    #[cfg(any(target_arch = "x86_64", all(target_arch = "aarch64", not(windows))))]
    fn a_compile_with_no_store_places_its_pieces_and_writes_nothing() {
        let dir = scratch("no-store");
        let source = dir.join("program.nvs");
        fs::write(
            &source,
            "<?nvs\nclass Sums {\n    \
             public static function one(): int { return 1; }\n}\n\n\
             echo Sums::one() + 2;\n",
        )
        .expect("a scratch directory of this test's own is writable");
        let (program, digest) = lowered(&source);
        let Built {
            unit,
            provenance,
            work,
            kept,
            pending,
        } = unit_for_kept(&program, digest.into(), None, None, false).expect("it compiles");
        assert_eq!(ran(&unit), "3");
        assert_eq!(provenance, Provenance::Compiled);
        assert!(
            work.placed > 0,
            "the pieces are placed, not a JIT unit: {work:?}"
        );
        assert!(
            kept.is_none() && pending.is_none(),
            "nothing kept and nothing to write"
        );

        let store = dir.join("cache");
        let cache = Cache::new(store.clone(), env()).expect("a directory of this test's own");
        let (mut unstored, digest) = lowered(&source);
        unstored.in_place = false;
        let Built {
            unit,
            work,
            kept,
            pending,
            ..
        } = unit_for_kept(&unstored, digest.into(), Some(&cache), None, true).expect("it compiles");
        assert_eq!(ran(&unit), "3");
        assert!(
            work.placed > 0,
            "the pieces are placed, not a JIT unit: {work:?}"
        );
        assert!(
            kept.is_none() && pending.is_none(),
            "nothing kept and nothing to write"
        );
        let mut written = 0;
        let mut dirs = vec![store];
        while let Some(at) = dirs.pop() {
            for entry in fs::read_dir(&at).into_iter().flatten().flatten() {
                if entry.path().is_dir() {
                    dirs.push(entry.path());
                } else {
                    written += 1;
                }
            }
        }
        assert_eq!(
            written, 0,
            "a program the store does not keep writes no file"
        );
    }

    /// The whole front end over `source`, lowered, beside the key's content hash of the program it
    /// turned out to be — exactly what a run holds at the moment it decides whether to consult
    /// the cache, and in the same order.
    fn lowered(source: &Path) -> (nvs_ir::Program, Digest) {
        let checked = crate::front_end(source).expect("a program with no error diagnostics");
        let files = checked.program_files();
        let digest = program_digest(&files, &checked.grants);
        let program = nvs_ir::lower::lower_program_reusing(
            nvs_ir::lower::ENTRY_SCRIPT_LABEL,
            &files,
            &checked.exprs,
            &checked.interner,
            &checked.enums,
            &checked.layouts,
            nvs_ir::lower::Tests::Omit,
            None,
        )
        .expect("with nothing reusable, every file is lowered")
        .0;
        (program, digest)
    }

    /// Runs a unit's entry frame on a context it armed, and hands back what it echoed.
    fn ran(unit: &nvs_codegen::Unit) -> String {
        let mut ctx = nvs_runtime::Ctx::buffered();
        unit.install_in(&mut ctx);
        unit.script()
            .expect("a compiled program has an entry frame")
            .call(&mut ctx)
            .expect("the entry frame ran to completion");
        String::from_utf8(
            ctx.take_buffered_output()
                .expect("a context this test made buffered"),
        )
        .expect("the script echoed UTF-8")
    }

    /// The read path and the write path as a run performs them: the second run of one program
    /// reads what the first published, and compiles nothing.
    ///
    /// This is the decision [`unit_for`] exists to make, and [`Provenance`] is how a test sees it
    /// — nothing a script can observe distinguishes the two paths
    /// (`rule:packaging/a-bad-cache-entry-is-a-miss-never-an-error`). Both
    /// runs are asserted to print the same thing as well, because "did not compile it" is only
    /// worth anything beside "and ran the same program".
    #[test]
    // A warm hit needs a host the placer writes stubs for; see `HOST_ARCH`.
    #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
    fn a_second_run_of_the_same_program_does_not_compile_it() {
        let dir = scratch("second-run");
        let source = dir.join("program.nvs");
        fs::write(
            &source,
            "<?nvs\nclass Greeter {\n    \
             public static function greet(): string { return \"hi\"; }\n}\n\n\
             echo Greeter::greet(), 41 + 1;\n",
        )
        .expect("a scratch directory of this test's own is writable");
        let (program, digest) = lowered(&source);
        let cache = Cache::new(dir.join("cache"), env()).expect("a directory of this test's own");

        let (cold, first) =
            unit_for(&program, digest, Some(&cache)).expect("a program that compiles");
        assert_eq!(
            first,
            Provenance::Compiled,
            "an empty cache holds nothing under this key"
        );
        assert_eq!(ran(&cold), "hi42");

        let (warm, second) =
            unit_for(&program, digest, Some(&cache)).expect("a program that compiles");
        assert_eq!(
            second,
            Provenance::Loaded,
            "the second run reads the artifact the first one published"
        );
        assert_eq!(ran(&warm), "hi42", "and runs the same program");

        drop(fs::remove_dir_all(&dir));
    }

    /// `[opcache] incremental`'s kept code, with no disk cache at all: the first compile keeps
    /// every function's code, and a compile after a body edit compiles that one function and
    /// reuses the rest from memory. Without `keep`, nothing comes back to hold.
    #[test]
    // A warm hit needs a host the placer writes stubs for; see `HOST_ARCH`.
    #[cfg(any(target_arch = "x86_64", all(target_arch = "aarch64", not(windows))))]
    fn kept_code_is_reused_before_the_disk_and_a_body_edit_compiles_one_function() {
        let dir = scratch("kept");
        let source = dir.join("program.nvs");
        let text = |n: u32| {
            format!(
                "<?nvs\nclass Sums {{\n    \
                 public static function one(): int {{ return {n}; }}\n    \
                 public static function two(): int {{ return 2; }}\n    \
                 public static function three(): int {{ return 3; }}\n}}\n\n\
                 echo Sums::one() + Sums::two() + Sums::three();\n"
            )
        };
        fs::write(&source, text(1)).expect("a scratch directory of this test's own is writable");
        let (program, digest) = lowered(&source);

        let Built {
            unit, work, kept, ..
        } = unit_for_kept(&program, digest.into(), None, None, true).expect("it compiles");
        assert_eq!(ran(&unit), "6");
        assert_eq!(work.reused, 0, "nothing was kept before the first compile");
        let kept = kept.expect("`keep` returns the unit's code");
        assert_eq!(kept.len(), program.functions.len(), "every function's code");

        fs::write(&source, text(10)).expect("writable");
        let (edited, digest) = lowered(&source);
        let Built {
            unit,
            provenance,
            work,
            kept: again,
            ..
        } = unit_for_kept(&edited, digest.into(), None, Some(&kept), true).expect("it compiles");
        assert_eq!(ran(&unit), "15", "the edited body runs");
        assert_eq!(provenance, Provenance::Compiled);
        // Code is placed per source file. The edited file is placed again, and its other
        // functions are reused from memory. A function with no statement belongs to no file, and
        // its mapping is shared whole, so it is not counted as reused.
        let in_file = edited
            .functions
            .iter()
            .filter(|function| !function.stmt_spans.is_empty())
            .count();
        assert!(
            in_file > 1,
            "the edited file has more than the edited function"
        );
        assert_eq!(
            (work.compiled, work.reused, work.written),
            (1, in_file - 1, 0),
            "a body edit compiles its own function, and the rest of its file comes from memory"
        );
        assert!(
            again.is_some(),
            "the new unit's code replaces what was kept"
        );

        let Built { kept: none, .. } =
            unit_for_kept(&edited, digest.into(), None, Some(&kept), false).expect("it compiles");
        assert!(none.is_none(), "without `keep` nothing is held");

        drop(fs::remove_dir_all(&dir));
    }

    /// A unit loaded from the cache has the same copy table as the unit the
    /// first run compiled. The rows are read off the IR the front end lowers
    /// on every run, so the second run lowers the program again, as a new
    /// process does.
    #[test]
    #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
    fn the_copy_table_survives_the_compile_cache() {
        let dir = scratch("copy-table");
        let source = dir.join("program.nvs");
        fs::write(
            &source,
            "<?nvs\narray<int> $a = [1, 2];\n\
             array<int> $b = Core\\Arr::append($a, 3);\n\
             echo Core\\Arr::count($a), Core\\Arr::count($b);\n",
        )
        .expect("a scratch directory of this test's own is writable");
        let cache = Cache::new(dir.join("cache"), env()).expect("a directory of this test's own");
        let (program, digest) = lowered(&source);
        let (cold, first) =
            unit_for(&program, digest, Some(&cache)).expect("a program that compiles");
        assert_eq!(first, Provenance::Compiled);
        assert!(
            cold.copies()
                .iter()
                .any(|copy| copy.reason == nvs_ir::copies::Reason::StillUsed),
            "the append keeps a copy of `$a`, which is read again: {:?}",
            cold.copies()
        );

        let (again, digest) = lowered(&source);
        let (warm, second) =
            unit_for(&again, digest, Some(&cache)).expect("a program that compiles");
        assert_eq!(second, Provenance::Loaded);
        assert_eq!(warm.copies(), cold.copies());
        assert_eq!(ran(&warm), "23");

        drop(fs::remove_dir_all(&dir));
    }

    /// A program lowered under the debug switch is compiled even where the cache holds the same
    /// source's artifact, because the key does not cover the switch
    /// (`rule:testing/a-debugged-program-is-compiled-with-a-debug-switch`).
    #[test]
    #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
    fn a_debug_program_is_compiled_beside_a_cached_artifact_of_the_same_source() {
        let dir = scratch("debug-switch");
        let source = dir.join("program.nvs");
        fs::write(&source, "<?nvs\nint $n = 6;\necho $n * 7;\n")
            .expect("a scratch directory of this test's own is writable");
        let cache = Cache::new(dir.join("cache"), env()).expect("a directory of this test's own");
        let (program, digest) = lowered(&source);
        unit_for(&program, digest, Some(&cache)).expect("a program that compiles");

        let (debug, debug_digest) = nvs_ir::lower::with_debug_slots(|| lowered(&source));
        assert_eq!(debug_digest, digest, "the same source has the same key");
        let (unit, provenance) =
            unit_for(&debug, digest, Some(&cache)).expect("a program that compiles");
        assert_eq!(provenance, Provenance::Compiled);
        assert!(unit.debug_sites().is_some(), "the unit is the debug one");
        assert_eq!(ran(&unit), "42");

        drop(fs::remove_dir_all(&dir));
    }

    /// A unit compiled at one optimisation level is never loaded at the other, which is what lets
    /// `nvs test --opt-level` keep the cache on (`rule:testing/probes-on-is-a-tested-configuration`).
    ///
    /// The level is process-wide, so this test does not switch it: it publishes at this process's
    /// level through [`unit_for`] and then reads under each level's key.
    #[test]
    #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
    fn a_unit_cached_at_one_level_is_not_loaded_at_the_other() {
        use nvs_codegen::OptLevel;

        let dir = scratch("opt-level");
        let source = dir.join("program.nvs");
        fs::write(&source, "<?nvs\necho 6 * 7;\n")
            .expect("a scratch directory of this test's own is writable");
        let (program, digest) = lowered(&source);
        let cache = Cache::new(dir.join("cache"), env()).expect("a directory of this test's own");

        let (_, provenance) =
            unit_for(&program, digest, Some(&cache)).expect("a program that compiles");
        assert_eq!(provenance, Provenance::Compiled);

        let here = nvs_codegen::opt_level();
        let other = match here {
            OptLevel::None => OptLevel::Speed,
            OptLevel::Speed => OptLevel::None,
        };
        assert_ne!(
            unit_key(digest, cache.env(), here),
            unit_key(digest, cache.env(), other),
            "the two levels key the same source apart"
        );
        assert!(
            warm_hit(&program, &cache, unit_key(digest, cache.env(), here)).is_some(),
            "the unit is there at the level it was compiled at"
        );
        assert!(
            warm_hit(&program, &cache, unit_key(digest, cache.env(), other)).is_none(),
            "and the other level finds nothing"
        );

        drop(fs::remove_dir_all(&dir));
    }

    /// The goal's standing decision, pinned: `nvs run` keeps working with no cache to consult and
    /// with one it can never write.
    ///
    /// The first half is a run that was handed no [`Cache`] at all — what [`from_config`] answers
    /// for `file_cache = false`, for a host with no cache root, and for a directory the ownership
    /// check refuses.
    /// The second is a cache whose directory can never be created, because its parent is a regular
    /// file: every store fails, so every run is a miss, and the only thing that reaches the caller
    /// is the unit it asked for.
    #[test]
    fn an_absent_or_unwritable_cache_directory_is_a_miss_and_the_run_succeeds() {
        let dir = scratch("no-cache");
        let source = dir.join("program.nvs");
        fs::write(&source, "<?nvs\necho 6 * 7;\n")
            .expect("a scratch directory of this test's own is writable");
        let (program, digest) = lowered(&source);

        let (unit, provenance) = unit_for(&program, digest, None).expect("a program that compiles");
        assert_eq!(provenance, Provenance::Compiled);
        assert_eq!(
            ran(&unit),
            "42",
            "a run with no cache is a run that compiles"
        );

        let blocked = dir.join("a-file");
        fs::write(&blocked, "not a directory").expect("the scratch directory is writable");
        let cache =
            Cache::new(blocked.join("cache"), env()).expect("a path under this test's own file");
        for _ in 0..2 {
            let (unit, provenance) =
                unit_for(&program, digest, Some(&cache)).expect("a program that compiles");
            assert_eq!(
                provenance,
                Provenance::Compiled,
                "a cache that cannot be written is a miss on every run, not on the first only"
            );
            assert_eq!(ran(&unit), "42", "and the run succeeds regardless");
        }
        assert!(
            !blocked.join("cache").exists(),
            "nothing was published, and nothing was reported either"
        );

        drop(fs::remove_dir_all(&dir));
    }

    /// The artifact key is the program's content, so editing the program moves it — the artifact under
    /// the old key is not consulted, and cannot be.
    ///
    /// [`program_digest`] is what makes that true, and this asserts the whole loop rather than the
    /// digest alone: the unedited program is a hit *first*, so the miss below is the edit's doing
    /// and not an empty cache's, and the edited program is a hit on the run after it.
    #[test]
    // A warm hit needs a host the placer writes stubs for; see `HOST_ARCH`.
    #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
    fn an_edited_source_file_is_a_miss_on_the_next_run() {
        let dir = scratch("edited");
        let source = dir.join("program.nvs");
        fs::write(&source, "<?nvs\necho 1 + 1;\n")
            .expect("a scratch directory of this test's own is writable");
        let cache = Cache::new(dir.join("cache"), env()).expect("a directory of this test's own");

        let (program, digest) = lowered(&source);
        let (unit, provenance) =
            unit_for(&program, digest, Some(&cache)).expect("a program that compiles");
        assert_eq!(provenance, Provenance::Compiled);
        assert_eq!(ran(&unit), "2");
        assert_eq!(
            unit_for(&program, digest, Some(&cache))
                .expect("a program that compiles")
                .1,
            Provenance::Loaded,
            "the unedited program is a hit, which is what makes the miss below the edit's doing"
        );

        fs::write(&source, "<?nvs\necho 1 + 2;\n").expect("the same file, edited");
        let (edited, moved) = lowered(&source);
        assert_ne!(moved, digest, "an edited program hashes to another key");
        let (unit, provenance) =
            unit_for(&edited, moved, Some(&cache)).expect("a program that compiles");
        assert_eq!(
            provenance,
            Provenance::Compiled,
            "no artifact stands under the key the edit moved to"
        );
        assert_eq!(ran(&unit), "3", "and what runs is the edited program");
        assert_eq!(
            unit_for(&edited, moved, Some(&cache))
                .expect("a program that compiles")
                .1,
            Provenance::Loaded,
            "the recompile published under the new key, so the run after it is a hit"
        );

        drop(fs::remove_dir_all(&dir));
    }

    /// `rule:packaging/an-artifact-is-verified-whole-before-a-page-is-executable`: a payload whose checksum fails is a miss, and the run that asked for it sees
    /// no error at all.
    ///
    /// [`a_tampered_artifact_is_rejected`] pins the same rule over bytes a test invented. What is
    /// new here is the far end of it: this payload is a real compiled unit, so a reader that
    /// checked the header and then relocated would have had something runnable to hand back, and
    /// only the ordering stops it. The recompile afterwards is the "not an error" half — a corrupt
    /// entry costs one compile and nothing a script can observe.
    #[test]
    fn a_payload_whose_checksum_fails_is_a_miss_and_not_an_error() {
        let dir = scratch("checksum");
        let source = dir.join("program.nvs");
        fs::write(&source, "<?nvs\necho 7;\n")
            .expect("a scratch directory of this test's own is writable");
        let payload = unit_of(&source);
        let cache = Cache::new(dir.join("cache"), env()).expect("a directory of this test's own");
        let key = artifact_key(content_hash(&payload), cache.env());
        cache.store(key, &payload).expect("writable");

        // One flipped bit inside the object's own bytes — a header check cannot see it, and the
        // file is exactly as long and exactly as well-formed as it was.
        let path = cache.path(key);
        let mut doctored = fs::read(&path).expect("readable");
        doctored[HEADER_LEN + payload.len() / 2] ^= 0x01;
        fs::write(&path, &doctored).expect("writable");
        assert!(
            cache.load(key).is_none(),
            "a payload whose checksum fails never becomes a `Verified`"
        );
        assert!(
            !path.exists(),
            "and the read path deletes it: at this key it can only be corrupt"
        );

        // The compile the caller would have done anyway, and its result is read back whole.
        assert_eq!(
            cache.store(key, &payload).expect("writable"),
            Stored::Written
        );
        let republished = cache.load(key).expect("the republished artifact verifies");
        assert_eq!(
            republished.payload(),
            payload.as_slice(),
            "a miss cost one recompile, no more"
        );

        drop(fs::remove_dir_all(&dir));
    }

    /// `rule:packaging/the-artifact-cache-is-read-not-mapped`: a loaded unit's bytes are a copy of
    /// this process's own. The file is rewritten in place after the load, at the same length, and
    /// the payload still reads as it was. A mapping would show the new bytes on every platform: a
    /// write to a mapped file reaches the mapping's pages.
    #[test]
    fn a_cached_unit_is_read_into_memory_and_never_mapped() {
        let dir = scratch("read-not-mapped");
        let payload = b"a payload this case never runs, only reads back".to_vec();
        let cache = Cache::new(dir.join("cache"), env()).expect("a directory of this test's own");
        let key = artifact_key(content_hash(&payload), cache.env());
        cache.store(key, &payload).expect("writable");

        let verified = cache.load(key).expect("the published artifact verifies");
        let path = cache.path(key);
        let length = fs::metadata(&path).expect("the artifact exists").len();
        let mut file = File::options()
            .write(true)
            .open(&path)
            .expect("the account that wrote the artifact can rewrite it");
        file.write_all(&vec![0xAA; usize::try_from(length).expect("a small file")])
            .expect("a file with no mapping over it takes a write");
        drop(file);

        assert_eq!(
            verified.payload(),
            payload.as_slice(),
            "the loaded bytes are the ones that were verified, whatever the file says now"
        );
        assert!(
            cache.load(key).is_none(),
            "and the rewritten file is a miss of its own"
        );

        drop(fs::remove_dir_all(&dir));
    }

    /// `rule:packaging/the-artifact-cache-is-read-not-mapped`: truncating the file after its load
    /// cannot reach the unit. Over a mapping this is the `SIGBUS` the rule exists to prevent on
    /// Unix, and a refused truncation on Windows; over a read it is nothing at all.
    #[test]
    fn truncating_a_cached_file_after_its_load_leaves_the_loaded_unit_whole() {
        let dir = scratch("truncated-after-load");
        let source = dir.join("program.nvs");
        fs::write(&source, "<?nvs\necho 7;\n")
            .expect("a scratch directory of this test's own is writable");
        let payload = unit_of(&source);
        let cache = Cache::new(dir.join("cache"), env()).expect("a directory of this test's own");
        let key = artifact_key(content_hash(&payload), cache.env());
        cache.store(key, &payload).expect("writable");

        let verified = cache.load(key).expect("the published artifact verifies");
        File::options()
            .write(true)
            .open(cache.path(key))
            .expect("the account that wrote the artifact can open it")
            .set_len(0)
            .expect("a file with no mapping over it can be truncated");

        assert_eq!(
            verified.payload(),
            payload.as_slice(),
            "the truncation reached nothing"
        );

        drop(fs::remove_dir_all(&dir));
    }

    /// `rule:packaging/an-artifact-is-a-relocatable-object-behind-a-self-describing-header`: an artifact another toolchain wrote is a miss, and the environment is in the
    /// *address* rather than only in the header.
    ///
    /// Both halves, because the rule keeps both on purpose. The address is what makes a foreign
    /// artifact cost one failed `open` instead of an open-then-reject; the header is the defence
    /// in depth for a file that reached this key's path some other way, and being foreign rather
    /// than broken it survives being read.
    ///
    /// **This is `rule:expressions/preparation-preserves-behaviour`'s cache bullet too**, which
    /// therefore owes no test of its own. A prepared pattern or format plan has no address here:
    /// the cache holds one file per compiled unit, and what preparation stores rides in that
    /// unit's code as a leading constant of the call (`nvs_ir::prepared_code`). So the compiler
    /// build a prepared entry came from is in the key exactly as the payload's is, and a foreign
    /// one misses on both checks below rather than being read as a mismatch.
    #[test]
    fn a_payload_written_by_a_different_toolchain_is_a_miss() {
        let dir = scratch("toolchain");
        let source = dir.join("program.nvs");
        fs::write(&source, "<?nvs\necho 9;\n")
            .expect("a scratch directory of this test's own is writable");
        let payload = unit_of(&source);

        let theirs =
            Cache::new(dir.join("cache"), other_toolchain()).expect("a directory of this test's");
        let ours = Cache::new(dir.join("cache"), env()).expect("the same directory, this process");
        let their_key = artifact_key(content_hash(&payload), theirs.env());
        let our_key = artifact_key(content_hash(&payload), ours.env());
        assert_ne!(
            their_key, our_key,
            "one payload, two environments, two addresses, which is why the environment is in the key"
        );
        theirs.store(their_key, &payload).expect("writable");
        assert!(
            ours.load(our_key).is_none(),
            "a foreign artifact costs one failed open and is never read"
        );

        // Placed at this process's own address by hand, the header's repeated `env_hash` is what
        // catches it — and it stays, because `not mine` is not `broken`.
        let ours_path = ours.path(our_key);
        fs::create_dir_all(ours_path.parent().expect("a shard")).expect("writable");
        fs::copy(theirs.path(their_key), &ours_path).expect("writable");
        assert!(
            ours.load(our_key).is_none(),
            "the header's `env_hash` is the second, independent check"
        );
        assert!(
            ours_path.exists(),
            "a foreign artifact is never deleted: one build must not evict another's entries"
        );

        // And nothing here damaged the entry for the toolchain that wrote it.
        let still = theirs
            .load(their_key)
            .expect("the artifact still verifies for its own environment");
        assert_eq!(still.payload(), payload.as_slice());

        drop(fs::remove_dir_all(&dir));
    }

    /// `rule:packaging/a-warm-hit-skips-codegen-not-the-front-end`'s warm-versus-cold margin — the measurement that says this cache
    /// is worth having, and the one that would say it is not.
    ///
    /// **The front end is inside neither arm.** [`lowered`] runs parse, check and lower once, above
    /// both, which is the rule's own accounting: a warm hit pays for them in full and only codegen comes
    /// off the disk. So the margin below is codegen against place-relocate-bind and nothing else,
    /// and reading it as a whole-run speedup would be reading it wrong — a real run's parse and
    /// check sit on top of both numbers alike.
    ///
    /// The cold arm is a *whole* cold run and carries the writer's publish with it: the second Cranelift
    /// walk [`unit_for`]'s doc names, the temp file and the rename. That is what a
    /// first run of a program actually costs, and pricing the cold arm at less than it would
    /// flatter the cache.
    ///
    /// **The artifact's first open is inside neither arm either.** On a host with an on-access
    /// scanner, as a default Windows install has, the first open of a freshly written file waits
    /// for the scan, and that wait can exceed the loader's own work and grows with whatever else
    /// the scanner is reading, such as a release binary that was just linked. It is paid once per
    /// published file, never by a later run's warm hit, so the test opens the file once between
    /// the arms and times neither.
    ///
    /// The margin is read off the **best pair** of runs rather than off each arm's own fastest,
    /// because the two halves of a pair are measured microseconds apart and so meet the same
    /// machine: a minimum taken over the whole sweep is free to pair a cold arm measured while the
    /// box was idle with a warm arm that waited on a disk something else was writing. Neither arm
    /// can be measured faster than the work it did, so the best pair is still a lower bound on the
    /// ratio; what it buys is that one stalled sample decides nothing, which is what a guard that
    /// shares its machine with a release build needs. A slow *disk* moves the ratio the safe way:
    /// the write is in the cold arm.
    ///
    /// **The ratio has the two bounds of `rule:testing/perf-two-mechanisms`.** What is asserted is
    /// "codegen dominates place and relocate", not a benchmark's own number. The soft bound, `4`,
    /// is written well under the ratio a development machine prints, and a run under it prints a
    /// warning: the loader may have grown expensive enough to reopen the file format, which is what
    /// `rule:packaging/a-warm-hit-skips-codegen-not-the-front-end` asks this test to detect. The hard bound, `1.5`, is just over a warm start
    /// that costs what a cold one does, a cache no longer worth having, and a ratio under it fails
    /// after three attempts.
    ///
    /// **Skipped in the debug profile**, for the reason `benches/abi-probe`'s guards are: a cost
    /// margin holds only on an idle machine, and `nv verify` runs this binary beside every
    /// other test binary in the workspace. CI's `Warm-start and core-scaling margins` step runs it
    /// under `--release` on all three runners, and both margins hold there by a wider factor than
    /// here.
    #[test]
    // A warm hit needs a host the placer writes stubs for; see `HOST_ARCH`.
    #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
    #[cfg_attr(
        debug_assertions,
        ignore = "a cost margin needs an idle machine; the driver's release slot is one"
    )]
    fn a_warm_start_is_faster_than_a_cold_one_by_the_margin_this_test_names() {
        use std::time::{Duration, Instant};

        let _alone = crate::testing::measuring_alone();

        /// The factors a warm start must clear: under `soft`, the file format is owed a look, and
        /// under `hard` the cache is not worth having.
        const MARGIN: crate::testing::Margin = crate::testing::Margin {
            soft: 4.0,
            hard: 1.5,
        };
        /// Sample pairs. The best of nine clears the margin with room to spare on an idle
        /// machine, and nine pairs stall together only on a machine nothing can measure.
        const RUNS: u32 = 9;

        let dir = scratch("warm-margin");
        let source = dir.join("program.nvs");
        // Enough functions that Cranelift's own walk is the bulk of a cold compile — one class of
        // four methods is a rounding error against process startup, and would measure that instead.
        let mut text = String::from("<?nvs\n");
        for class in 0..40 {
            text.push_str(&format!("class C{class} {{\n"));
            for method in 0..4 {
                text.push_str(&format!(
                    "    public static function m{method}(int $n): int \
                     {{ return $n * {method} + {class} + $n; }}\n"
                ));
            }
            text.push_str("}\n");
        }
        text.push_str("echo C39::m3(2);\n");
        fs::write(&source, &text).expect("a scratch directory of this test's own is writable");
        let (program, digest) = lowered(&source);

        let mut attempt = 0;
        crate::testing::judge_margin(
            "a cold start over a warm one",
            MARGIN,
            "A warm start that costs what a cold one does is a cache that is not worth having, \
             and reopens the file format.",
            None,
            || {
                attempt += 1;
                let mut best: Option<(Duration, Duration)> = None;
                for run in 0..RUNS {
                    // A cache of this sample's own, so every cold arm is a genuinely empty one and the
                    // directory it publishes into is not one another sample, or another attempt, already
                    // filled.
                    let cache = Cache::new(dir.join(format!("cache-{attempt}-{run}")), env())
                        .expect("a directory of this test's own");

                    let at = Instant::now();
                    let (built, provenance) =
                        unit_for(&program, digest, Some(&cache)).expect("a program that compiles");
                    let cold = at.elapsed();
                    assert_eq!(
                        provenance,
                        Provenance::Compiled,
                        "an empty cache holds nothing under this key"
                    );

                    // The first open of a file written a moment ago is the host's to price, not the
                    // loader's: an on-access scanner reads it whole, once per file, so a real warm start
                    // opening an artifact an earlier run published never meets it.
                    drop(
                        File::open(cache.path(unit_key(
                            digest,
                            cache.env(),
                            nvs_codegen::opt_level(),
                        )))
                        .expect("the cold arm published this artifact"),
                    );

                    let at = Instant::now();
                    let (loaded, provenance) =
                        unit_for(&program, digest, Some(&cache)).expect("a program that compiles");
                    let warm = at.elapsed();
                    assert_eq!(
                        provenance,
                        Provenance::Loaded,
                        "the artifact the cold arm published is under the same key"
                    );

                    // A cross-product rather than a division, so a warm arm that lands on zero
                    // nanoseconds is still a pair this loop can rank.
                    let better = match best {
                        Some((held_cold, held_warm)) => {
                            cold.as_nanos() * held_warm.as_nanos()
                                > held_cold.as_nanos() * warm.as_nanos()
                        }
                        None => true,
                    };
                    if better {
                        best = Some((cold, warm));
                    }

                    // Once, and only for the work's sake: a margin over two arms that ran different
                    // programs — or no program — would measure nothing.
                    if attempt == 1 && run == 0 {
                        assert_eq!(ran(&built), "47");
                        assert_eq!(ran(&loaded), "47", "and the warm arm is the same program");
                    }
                }

                let (cold, warm) = best.expect("one pair per run, and there is at least one run");
                // A warm arm of zero nanoseconds is an infinite ratio, which clears both bounds.
                (
                    cold.as_secs_f64() / warm.as_secs_f64(),
                    format!(" (cold {cold:?}, warm {warm:?}, the best of {RUNS} pairs)"),
                )
            },
        );

        drop(fs::remove_dir_all(&dir));
    }

    /// One instruction, written back the way an assembler would have written it.
    ///
    /// Every case below is stated as the encoding of the instruction it produces, because that is
    /// the claim: a bit range put in the wrong place still writes a plausible word, and only the
    /// whole word compared against what the mnemonic assembles to says which one it is.
    fn assembled(word: u32) -> String {
        format!("{word:#010x}")
    }

    /// [`write_branch26`] puts a call's displacement in `B`/`BL`'s immediate, in instructions, and
    /// leaves the opcode alone.
    ///
    /// Asserted here rather than left to an aarch64 host for [`linkage_name`]'s reason — this
    /// tree's own tests place x86-64 payloads, so nothing else in the suite would notice the field
    /// being written a bit out of place — and the range checks are the half no payload exercises
    /// at all: a unit large enough to need one would take minutes to compile.
    #[test]
    fn an_aarch64_branch_carries_its_displacement_in_instructions() {
        // `bl #0`, and the same instruction reaching forward a kilobyte: 0x400 bytes is 0x100
        // instructions, and nothing outside the low 26 bits moves.
        let mut field = 0x9400_0000_u32.to_le_bytes();
        write_branch26(&mut field, 0x400).expect("a kilobyte is well inside ±128 MiB");
        assert_eq!(
            assembled(u32::from_le_bytes(field)),
            assembled(0x9400_0100),
            "`bl #1024`"
        );

        // Backwards, which is where a field written as an unsigned number goes wrong: -8 bytes is
        // -2 instructions, and the immediate is the low 26 bits of it.
        let mut field = 0x9400_0000_u32.to_le_bytes();
        write_branch26(&mut field, -8).expect("two instructions back is in reach");
        assert_eq!(
            assembled(u32::from_le_bytes(field)),
            assembled(0x97FF_FFFE),
            "`bl #-8`"
        );

        // An unconditional `b` is the same field under a different opcode, and keeps it.
        let mut field = 0x1400_0000_u32.to_le_bytes();
        write_branch26(&mut field, 0x400).expect("in reach");
        assert_eq!(
            assembled(u32::from_le_bytes(field)),
            assembled(0x1400_0100),
            "`b #1024`"
        );

        // Neither a displacement that is not a whole number of instructions nor one past ±128 MiB
        // is written narrowed: both are misses, which is what every refusal in this module is.
        let mut field = 0x9400_0000_u32.to_le_bytes();
        assert!(matches!(
            write_branch26(&mut field, 6),
            Err(Unloadable::Unrepresentable(_))
        ));
        assert!(matches!(
            write_branch26(&mut field, 1 << 27),
            Err(Unloadable::Unrepresentable(_))
        ));
        assert_eq!(
            u32::from_le_bytes(field),
            0x9400_0000,
            "a refused relocation leaves the instruction as it found it"
        );
    }

    /// A stub is the same two facts on both architectures: a jump through the eight
    /// bytes immediately behind it, inside [`LANDING_LEN`].
    #[test]
    fn a_stub_jumps_through_the_eight_bytes_behind_it() {
        for arch in [Architecture::X86_64, Architecture::Aarch64] {
            let body = stub_body(arch).expect("both architectures this loader relocates for");
            assert!(
                body.len() + 8 <= LANDING_LEN,
                "{arch:?}'s stub and the address it reads fit in one landing"
            );
        }
        assert_eq!(
            stub_body(Architecture::X86_64).expect("x86-64"),
            &JUMP_THROUGH_NEXT_EIGHT
        );
        // `ldr x16, #8` then `br x16`: the literal offset is counted from the load, which sits at
        // the stub's own start, so the address lands exactly where the body ends.
        let body = stub_body(Architecture::Aarch64).expect("aarch64");
        assert_eq!(
            assembled(instruction(&body[..4]).expect("one instruction")),
            assembled(0x5800_0050),
            "`ldr x16, #8`"
        );
        assert_eq!(
            assembled(instruction(&body[4..]).expect("one instruction")),
            assembled(0xD61F_0200),
            "`br x16`"
        );
        assert_eq!(body.len(), 8, "and the address follows immediately");

        assert!(matches!(
            stub_body(Architecture::Riscv64),
            Err(Unloadable::Unrepresentable(_))
        ));
    }
}
