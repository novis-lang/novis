//! `Core\Hash` and `Core\Hash::Digest`: one member per *question* a program
//! asks about a digest, with the algorithm as an argument rather than as part
//! of the member's name.
//!
//! PHP spells this surface eight ways — `hash`, `md5`, `sha1`, `crc32`,
//! `openssl_digest`, `hash_hmac`, `hash_equals`, `hash_init`/`update`/`final`
//! — and the first five differ only in which algorithm they hard-code and
//! whether the result comes back as hex, as raw octets, or as an `int`.
//! Collapsing them costs a program one argument and buys it the property that
//! *changing algorithm is an edit to a value, not to a call*.
//!
//! # `Hash\Stream` accumulates, and what that spends
//!
//! The incremental form — `hash_init`/`hash_update`/`hash_final`, and PHP's
//! `HashContext` — is [`STREAM`], with the
//! surface a program writes settled here and the *internals* deliberately not.
//!
//! **It holds the chunks, not a compression state.** A `Core` instance's slots
//! hold values Novis already holds ([`crate::instance`]), so the running state of
//! a `sha2::Sha256` cannot live in one: it is a native object with no Novis
//! spelling, and an instance has no destructor to free it with — the same wall
//! [`crate::identity_store`] met and answered the same way. So `update` retains
//! its argument into an array slot and `finish` hashes the concatenation in one
//! pass. `digest 0.11`'s `SerializableState` can write the state of a
//! `sha2` hasher out as fixed-size octets, and that is the route to a
//! fixed-size slot when this class takes one.
//!
//! **What it spends is a reference to each chunk, held until `finish`** — no
//! copy, since a retained `NvsStr` is the caller's own buffer, but a program
//! that streams a file to keep its memory flat does not get that here: the
//! footprint is the total fed, charged to the request, and released at `finish`
//! or when the stream itself is. A file, a part or a body stream does not need
//! this class: `of` and `hmac` take it directly and read it one chunk at a
//! time. That is memory footprint spent to buy
//! simplicity, and it is *observably* `hash_init`/`update`/`final` either way —
//! which is what keeps the choice cheap to reverse. When a runtime tag owns a
//! native object with a release hook, this class's three slots become that
//! object and no written program changes.
//!
//! **`finish` closes the stream**, and `update` after it throws rather than
//! restarting. Nothing in the accumulating implementation needs that rule — the
//! chunks are still there — and it is written anyway, because a real context is
//! consumed by its own finalization and a program allowed to depend on the
//! looser behaviour would be the thing that made the swap above expensive.
//!
//! # The result is `bytes`, never hex
//!
//! `of` and `hmac` answer `bytes`, and there is no `raw_output` flag beside
//! them. PHP's default is the hex *string* with the raw octets behind a
//! boolean, which is how `hash_equals(md5($a), md5($b))` became the shape
//! everybody writes: the value that leaves the hash is already text, so it is
//! already the thing that gets compared, logged and concatenated. Here the
//! digest is the 32 octets it actually is, and `Core\Encoding::toHex`
//! ([`crate::encoding`]) is the one place a spelling is chosen — the same
//! seam `rule:types/bytes` draws everywhere else, and the reason `Core\Encoding` exists
//! as a class rather than as members on `Core\Str`.
//!
//! A `crc32` is four octets, big-endian, so `toHex` of it reads as PHP's
//! `hash("crc32b", …)` does. PHP's own `crc32()` answers an `int` instead, and
//! that difference is deliberate: a checksum that is sometimes an integer and
//! sometimes a string is exactly the per-algorithm special case this member
//! exists to remove.
//!
//! # `secret`, and the spelling that arrived for it
//!
//! `hmac`'s key parameter is `secret bytes $key`
//! (`rule:security/secret-qualifier`),
//! and for a long time [`crate::registry::CoreTy`] had no qualifier to carry
//! that with — a row stated an atom, not a qualified type.
//! [`CoreTy::SecretBlob`] is that spelling, added for [`crate::crypto`]'s key
//! parameters, and the row below now writes it: the key is a `secret bytes`
//! the checker keeps out of a sink, and nothing about how it is read or held
//! here changed. A caller handing a plain `bytes` key is unaffected, because
//! `nvs_types`' assignment relation widens onto a qualifier bit and never off
//! one.
//!
//! # Why these dependencies
//!
//! `rule:packaging/a-c-dependency-answers-two-questions` asks
//! two questions, and both land on "take the audited implementation" here —
//! the opposite of the answer [`crate::encoding`]'s hex pair got, and worth
//! reading beside it.
//!
//! Attacker-controlled data reaches every one of these members, so that rule's
//! second question applies and wants a demonstrable verification record. Each
//! algorithm is an external specification with published test vectors and a
//! decade of cryptanalysis attached, so a hand-written one would be a
//! reimplementation that is *only* as good as its own test suite — which is
//! the case where a dependency is strictly the safer trade. The RustCrypto
//! family (`sha2`, `sha1`, `md-5`, `hmac`) is pure Rust with no build script
//! and no C, so the rule's confine-to-wasm branch never opens; it verifies against
//! each algorithm's own NIST or RFC vectors, and one `digest` trait set drives
//! all five hashes *and* the HMAC construction, so [`DIGEST`] dispatches over
//! one shape rather than five hand-fitted APIs. `crc32fast` is not from that
//! family and not a hash at all — it is the checksum `Core\Hash` keeps for
//! interop.
//!
//! `subtle` is the one that looks like it should not be a dependency, and is
//! the one that most needs to be. [`nvs_core_hash_equals`] is three lines in
//! any language; the difficulty is that an optimiser is entitled to turn the
//! obvious loop back into an early exit, which is the entire bug a
//! constant-time comparison exists to avoid, and nothing in the source says
//! otherwise. `subtle`'s whole purpose is the optimisation barrier that stops
//! that, maintained by people who track what each compiler version does with
//! it.
//!
//! **What this spends:** one digest state on the stack per call — a couple of
//! kilobytes at the largest, which is BLAKE3's chunk stack; every other
//! algorithm here is 200-odd bytes — released before the member returns, plus
//! one `bytes` allocation of the digest's own width (4 to 64 octets), charged
//! to the request that asked for it. Nothing is held between calls. Binary
//! size is the other side of the roster: each algorithm carries its own round
//! constants and tables, so the binary grows by each digest a protocol may name.
//!
//! # Which algorithms `Digest` names
//!
//! `Digest` leaves out the table hashes (`xxh*`, `murmur3*`, `fnv1*`,
//! `adler32`, `joaat`), because an enum that also has `Sha512` would invite one
//! where a strong digest is needed, and the dead algorithms (`md2`, `md4`,
//! `ripemd*`, `whirlpool`, `tiger*`, `snefru*`, `gost*`, `haval*`), because
//! nothing current uses them. `Sha3` and `Crc32c` are in: SHA-3 uses the same
//! traits as the SHA-2 family, and CRC32C is the checksum object stores send.

use nvs_runtime::{Fault, NvsArray, NvsStr, ObjHeader, Value};
use sha2::Digest as _;
use subtle::ConstantTimeEq as _;

use crate::registry::{
    CaseDoc, ClassDoc, CoreClass, CoreEnum, CoreMethod, CoreTy, EnumDoc, ErrorDoc, MethodDoc,
    ParamDoc, Qual, TextOrigin,
};

// ============================================================================
// Registration — this class's rows, its enum, and where its symbols live
// ============================================================================

/// `Core\Hash`'s fully-qualified name, written once so the registry row and
/// every message quoting it cannot drift apart.
pub(crate) const NAME: &str = r"Core\Hash";

/// `Core\Hash::Digest`'s fully-qualified name, for [`DIGEST`] and for the case types
/// [`STRONG`] is built out of.
pub(crate) const DIGEST_NAME: &str = r"Core\Hash::Digest";

/// `Core\Hash::Digest` — **every** algorithm, the two broken ones included.
///
/// The first six were ordered weakest first, which made [`STRONG`] a
/// contiguous tail. That stopped being true when the roster grew: the
/// ordinals below are ABI (see the paragraph after next), so a case is
/// *appended* and never inserted, and `Crc32c` and `Blake3` sit at the end
/// outside [`STRONG`] with ten strong cases in front of them. **The subset
/// is the list in [`STRONG`], never a range**, and nothing may read it as one.
///
/// `Crc32`, `Md5` and `Sha1` are here because interop genuinely needs them: a
/// legacy database column, an ETag, a package manifest and a third party's
/// signature scheme all name one, and a language that refuses to compute them
/// does not stop anyone using them — it makes the program shell out or
/// hand-roll one, which is worse in every direction that matters. What the
/// type system does instead is refuse them *where the choice is security*,
/// which is [`STRONG`].
///
/// The integers are each case's own constant, written out rather than
/// auto-incremented, per [`CoreEnum::cases`]. They are ABI, in the sense that
/// [`digest_kind`] reads them back out of an argument slot: reordering this
/// list is a behaviour change, not a cosmetic one.
pub(crate) const DIGEST: CoreEnum = CoreEnum {
    name: DIGEST_NAME,
    cases: &[
        ("Crc32", 0),
        ("Md5", 1),
        ("Sha1", 2),
        ("Sha256", 3),
        ("Sha384", 4),
        ("Sha512", 5),
        ("Sha224", 6),
        ("Sha512_224", 7),
        ("Sha512_256", 8),
        ("Sha3_224", 9),
        ("Sha3_256", 10),
        ("Sha3_384", 11),
        ("Sha3_512", 12),
        ("Crc32c", 13),
        ("Blake3", 14),
    ],
    doc: Some(&DIGEST_DOC),
};

/// [`DIGEST`]'s reference card — `rule:core-api/reference-card`, and the home of the
/// roster's notes.
const DIGEST_DOC: EnumDoc = EnumDoc {
    short: "The algorithm a `Core\\Hash` method computes. It includes checksums and the two \
            broken digests that other systems still use, and BLAKE3. `StrongDigest` is the ten \
            SHA-2 and SHA-3 cases, which `Core\\Hash::hmac` accepts.",
    cases: &[
        CaseDoc {
            name: "Crc32",
            desc: "CRC-32/ISO-HDLC, a 4-byte checksum. It detects accidental corruption only.",
        },
        CaseDoc {
            name: "Md5",
            desc: "MD5, 16 bytes. It has been broken since 2004. Use it only to work with \
                   other systems.",
        },
        CaseDoc {
            name: "Sha1",
            desc: "SHA-1, 20 bytes. It has been broken since 2017. Use it only to work with \
                   other systems.",
        },
        CaseDoc {
            name: "Sha256",
            desc: "SHA-256, 32 bytes. This is the usual choice. It is a `StrongDigest`.",
        },
        CaseDoc {
            name: "Sha384",
            desc: "SHA-384, 48 bytes. It is a `StrongDigest`.",
        },
        CaseDoc {
            name: "Sha512",
            desc: "SHA-512, 64 bytes. It is faster than SHA-256 on 64-bit hardware. It is a \
                   `StrongDigest`.",
        },
        CaseDoc {
            name: "Sha224",
            desc: "SHA-224, 28 bytes. It is a `StrongDigest`.",
        },
        CaseDoc {
            name: "Sha512_224",
            desc: "SHA-512/224, 28 bytes. It is SHA-512 cut to 28 bytes, with its own starting \
                   values (FIPS 180-4 § 5.3.6). It is a `StrongDigest`.",
        },
        CaseDoc {
            name: "Sha512_256",
            desc: "SHA-512/256, 32 bytes. It has the speed of SHA-512 and the length of SHA-256. \
                   It is safe against length-extension attacks. It is a `StrongDigest`.",
        },
        CaseDoc {
            name: "Sha3_224",
            desc: "SHA3-224, 28 bytes. SHA-3 (FIPS 202) uses the Keccak design, which is \
                   different from SHA-2. It is a `StrongDigest`.",
        },
        CaseDoc {
            name: "Sha3_256",
            desc: "SHA3-256, 32 bytes. It is a `StrongDigest`.",
        },
        CaseDoc {
            name: "Sha3_384",
            desc: "SHA3-384, 48 bytes. It is a `StrongDigest`.",
        },
        CaseDoc {
            name: "Sha3_512",
            desc: "SHA3-512, 64 bytes. It is a `StrongDigest`.",
        },
        CaseDoc {
            name: "Crc32c",
            desc: "CRC-32C/Castagnoli, 4 bytes. S3 and GCS use this checksum for stored \
                   objects.",
        },
        CaseDoc {
            name: "Blake3",
            desc: "BLAKE3, 32 bytes, and the fastest here. It is not a `StrongDigest`, because \
                   it has its own keyed mode and does not use HMAC.",
        },
    ],
};

/// `StrongDigest` — the closed subset [`nvs_core_hash_hmac`]
/// declares, so `Hash::hmac($m, $k, Digest::Md5)` does not compile.
///
/// A **union of case types** (`rule:types/enum-case-type`) rather than a second enum, which is the whole reason
/// [`CoreTy::EnumCase`] exists: `Core\StrongDigest::Sha256` would be a
/// different type from `Core\Hash::Digest::Sha256`, so no single value could be
/// passed to both `of` and `hmac` and every program holding a configured
/// algorithm would need two of them.
///
/// **`Sha1` is deliberately outside it, and that costs something.** HMAC-SHA1
/// has no practical break — the construction does not need collision
/// resistance, which is the property SHA-1 lost — so this is not the same
/// judgement as excluding `Md5` or `Crc32`, and it does shut out OAuth 1.0a
/// and other legacy signature schemes that name it. It is excluded anyway
/// because the alternative is a type called `StrongDigest` whose cases a
/// reader has to already know the cryptanalysis of, and because security is
/// not traded for reach. If a real integration needs it, the fix
/// is to add the case here: **widening a union is backward compatible**, so
/// this is the direction that can be undone, and the other one is not.
///
/// **`Blake3` is outside it too, and for a different reason than `Sha1`.**
/// HMAC-BLAKE3 is a construction nobody uses: BLAKE3 is keyed natively, so
/// wrapping it in RFC 2104's two padded blocks is slower than the primitive's
/// own keyed mode and interoperates with nothing. Admitting it here would be
/// offering a spelling whose only property is that it type-checks, so it waits
/// for a keyed member designed as one rather than being bent into `hmac`.
/// `Crc32c` is outside for `Crc32`'s reason: it is a checksum.
const STRONG: &[CoreTy] = &[
    CoreTy::EnumCase(DIGEST_NAME, "Sha224"),
    CoreTy::EnumCase(DIGEST_NAME, "Sha256"),
    CoreTy::EnumCase(DIGEST_NAME, "Sha384"),
    CoreTy::EnumCase(DIGEST_NAME, "Sha512"),
    CoreTy::EnumCase(DIGEST_NAME, "Sha512_224"),
    CoreTy::EnumCase(DIGEST_NAME, "Sha512_256"),
    CoreTy::EnumCase(DIGEST_NAME, "Sha3_224"),
    CoreTy::EnumCase(DIGEST_NAME, "Sha3_256"),
    CoreTy::EnumCase(DIGEST_NAME, "Sha3_384"),
    CoreTy::EnumCase(DIGEST_NAME, "Sha3_512"),
];

/// `bytes|string` — what `$stream->update` takes, the two in-memory arms of
/// [`SOURCE`], and the reason no hashing member has a text-flavoured twin.
///
/// Total in one direction and free (`rule:types/conversion`): a `string` is valid UTF-8 and therefore already a valid byte
/// sequence, so [`data_of`] and [`octets_of`] read the same buffer either tag
/// points at without copying or validating anything.
///
/// Both arms are [`Qual::Neutral`], as the data parameter is for all three
/// members: hashing reads the bytes and executes none of them, so a `tainted`
/// argument is accepted, and a digest carries no mark. A webhook's signature
/// is an HMAC over the request's own body, which is `tainted`.
const DATA: &[CoreTy] = &[CoreTy::Blob(Qual::Neutral), CoreTy::Text(Qual::Neutral)];

/// What `of` and `hmac` take: [`DATA`], or any source of bytes
/// (`rule:core-api/a-member-takes-the-source-the-program-holds`). A file, a
/// part, a body stream or a walk of chunks is read in pieces, so a hash of a
/// large file holds one chunk, never the file.
const SOURCE: &[CoreTy] = &[
    CoreTy::Alias(
        r"Core\Bytes::Source",
        &CoreTy::Union(&[
            CoreTy::Blob(Qual::Neutral),
            CoreTy::Instance(crate::io::FILE_NAME),
            CoreTy::Instance(crate::request::PART_NAME),
            CoreTy::Instance(crate::request::BODY_STREAM_NAME),
        ]),
    ),
    CoreTy::Text(Qual::Neutral),
    CoreTy::Alias(
        r"Core\Bytes::Chunks",
        &CoreTy::Iterated(&CoreTy::TaintedBytes),
    ),
];

/// What `Core\Hash::of`'s messages name.
const OF: &str = r"Core\Hash::of";

/// What `Core\Hash::hmac`'s messages name.
const HMAC: &str = r"Core\Hash::hmac";

/// The name a stream's `finish` reports a stop under.
const FINISH: &str = r"Core\Hash\Stream::finish";

/// `Core\Hash`'s class card — `rule:core-api/reference-card`.
const CARD: ClassDoc = ClassDoc {
    short: "Computes hashes and HMAC signatures of text or bytes, and compares two of them \
            safely. You choose the algorithm as an argument.",
};

/// `Core\Hash\Stream`'s class card — `rule:core-api/reference-card`.
const STREAM_CARD: ClassDoc = ClassDoc {
    short: "Computes a hash from data that arrives in pieces. You add each piece in order, and \
            then read the hash once at the end.",
};

/// `Core\Hash`'s registry rows — `of`/`hmac`/`equals`.
// rank: 350
pub(crate) const CLASS: CoreClass = CoreClass {
    name: NAME,
    doc: Some(&CARD),
    methods: &[
        CoreMethod {
            name: "of",
            names: &["data", "digest"],
            params: &[CoreTy::Union(SOURCE), CoreTy::Enum(DIGEST_NAME)],
            defaults: &[],
            return_ty: CoreTy::Bytes,
            text: TextOrigin::Clean(
                "A digest is a fixed-length number, and it carries no text of its input.",
            ),
            symbol: "nvs_core_hash_of",
            doc: Some(&OF_DOC),
        },
        CoreMethod {
            name: "hmac",
            names: &["data", "key", "digest"],
            params: &[
                CoreTy::Union(SOURCE),
                crate::keyring::KEY,
                CoreTy::Union(STRONG),
            ],
            defaults: &[],
            return_ty: CoreTy::Bytes,
            text: TextOrigin::Clean(
                "A digest is a fixed-length number, and it carries no text of its input.",
            ),
            symbol: "nvs_core_hash_hmac",
            doc: Some(&HMAC_DOC),
        },
        CoreMethod {
            name: "equals",
            names: &["a", "b"],
            params: &[CoreTy::Blob(Qual::Neutral), CoreTy::Blob(Qual::Neutral)],
            defaults: &[],
            return_ty: CoreTy::Bool,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_hash_equals",
            doc: Some(&EQUALS_DOC),
        },
        CoreMethod {
            name: "stream",
            names: &["digest"],
            params: &[CoreTy::Enum(DIGEST_NAME)],
            defaults: &[],
            return_ty: CoreTy::Instance(STREAM_NAME),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_hash_stream",
            doc: Some(&STREAM_DOC),
        },
    ],
    instance: &[],
    slots: &[],
    constants: &[],
};

/// `Core\Hash::of`'s reference card — `rule:core-api/reference-card`.
const OF_DOC: MethodDoc = MethodDoc {
    short: "Computes the digest of `$data` with the algorithm `$digest`. The result is raw \
            bytes. It is not hexadecimal text and not an `int`.",
    params: &[
        ParamDoc {
            name: "data",
            desc: "The data to hash: `bytes`, a `string`, an open `Core\\IO\\File`, an uploaded \
                   file, the request body, or the pieces of a loop. A `string` is read as its \
                   UTF-8 bytes. A file is read one piece at a time, so a large file is never \
                   held in memory.",
            shape: &[],
        },
        ParamDoc {
            name: "digest",
            desc: "The algorithm. Every `Core\\Hash::Digest` case is allowed, also the broken \
                   ones.",
            shape: &[],
        },
    ],
    ret: "The digest as `bytes`, with the length of the chosen algorithm. Every algorithm \
          accepts any input, also an empty one.",
    errors: &[],
};

/// `Core\Hash::hmac`'s reference card — `rule:core-api/reference-card`.
const HMAC_DOC: MethodDoc = MethodDoc {
    short: "Computes the HMAC of RFC 2104 for `$data`, with `$key` and the algorithm `$digest`. \
            The result is raw bytes. Only a `StrongDigest` is allowed, so `Digest::Md5` or \
            `Digest::Sha1` does not compile.",
    params: &[
        ParamDoc {
            name: "data",
            desc: "The data to sign: `bytes`, a `string`, an open `Core\\IO\\File`, an uploaded \
                   file, the request body, or the pieces of a loop. A `string` is read as its \
                   UTF-8 bytes. A file is read one piece at a time.",
            shape: &[],
        },
        ParamDoc {
            name: "key",
            desc: "The secret key, of any length. A long key is hashed first, and a short key \
                   is padded with zero bytes, as RFC 2104 § 2 says.",
            shape: &[],
        },
        ParamDoc {
            name: "digest",
            desc: "The algorithm, one of the ten SHA-2 and SHA-3 `Core\\Hash::Digest` cases.",
            shape: &[],
        },
    ],
    ret: "The MAC as `bytes`, with the length of the chosen algorithm.",
    errors: &[],
};

/// `Core\Hash::equals`'s reference card — `rule:core-api/reference-card`.
const EQUALS_DOC: MethodDoc = MethodDoc {
    short: "Compares two digests in constant time. For two values of the same length, the time \
            does not depend on where they first differ.",
    params: &[
        ParamDoc {
            name: "a",
            desc: "One digest.",
            shape: &[],
        },
        ParamDoc {
            name: "b",
            desc: "The other digest.",
            shape: &[],
        },
    ],
    ret: "`true` when the two have the same bytes, and `false` otherwise. Two values of \
          different lengths return `false` at once. The length of a digest is not a secret.",
    errors: &[],
};

/// `Core\Hash::stream`'s reference card — `rule:core-api/reference-card`.
const STREAM_DOC: MethodDoc = MethodDoc {
    short: "Starts a digest with the algorithm `$digest` that you feed in parts. It returns a \
            `Core\\Hash\\Stream`. Call `update` to add data and `finish` to get the digest.",
    params: &[ParamDoc {
        name: "digest",
        desc: "The algorithm, any `Core\\Hash::Digest` case.",
        shape: &[],
    }],
    ret: "A new, open stream with no data in it yet.",
    errors: &[],
};

/// [`STREAM`]'s name, written once — see [`NAME`].
pub(crate) const STREAM_NAME: &str = r"Core\Hash\Stream";

/// `Core\Hash\Stream` — the incremental digest, and the one *mutable* `Core`
/// instance outside `Core\ObjectMap`, `Core\ObjectSet` and `Core\Heap`.
///
/// Three slots and two members. `digest` is the [`DIGEST`] case the stream was
/// opened with, as the integer the enum already is; `chunks` is every buffer
/// `update` has been handed, in order; `open` is `false` once `finish` has
/// answered. This module's own docs say why the state is the chunks rather
/// than a compression context, and what that spends.
// rank: 360
pub(crate) const STREAM: CoreClass = CoreClass {
    name: STREAM_NAME,
    doc: Some(&STREAM_CARD),
    methods: &[],
    instance: &[
        CoreMethod {
            name: "update",
            names: &["data"],
            params: &[CoreTy::Union(DATA)],
            defaults: &[],
            return_ty: CoreTy::Void,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_hash_stream_update",
            doc: Some(&STREAM_UPDATE_DOC),
        },
        CoreMethod {
            name: "finish",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Bytes,
            text: TextOrigin::Clean(
                "A digest is a fixed-length number, and it carries no text of its input.",
            ),
            symbol: "nvs_core_hash_stream_finish",
            doc: Some(&STREAM_FINISH_DOC),
        },
    ],
    slots: &["digest", "chunks", "open"],
    constants: &[],
};

/// `$stream->update`'s reference card — `rule:core-api/reference-card`.
const STREAM_UPDATE_DOC: MethodDoc = MethodDoc {
    short: "Adds `$data` to the stream. `finish` computes the digest of all parts in the order \
            they were added.",
    params: &[ParamDoc {
        name: "data",
        desc: "The next part of the data. A `string` is read as its UTF-8 bytes.",
        shape: &[],
    }],
    ret: "Nothing. The stream keeps a reference to `$data` until `finish`.",
    errors: &[ErrorDoc {
        error: "RuntimeError",
        desc: "The stream is already finished. A digest cannot change, so open a new \
               stream.",
    }],
};

/// `$stream->finish`'s reference card — `rule:core-api/reference-card`.
const STREAM_FINISH_DOC: MethodDoc = MethodDoc {
    short: "Closes the stream and returns the digest of everything added with `update`. The \
            result is the same as `Core\\Hash::of` on all the parts joined together.",
    params: &[],
    ret: "The digest as `bytes`. After this call the stream is finished, and its data is \
          freed.",
    errors: &[ErrorDoc {
        error: "RuntimeError",
        desc: "The stream is already finished. A second call to `finish` throws this error.",
    }],
};

/// [`STREAM`]'s `digest` slot, by index.
const DIGEST_SLOT: usize = 0;

/// [`STREAM`]'s `chunks` slot, by index.
const CHUNKS_SLOT: usize = 1;

/// [`STREAM`]'s `open` slot, by index.
const OPEN_SLOT: usize = 2;

/// The address of one of *this* module's symbols, or `None` for a symbol that
/// belongs to another domain. See [`crate::symbols`].
pub(crate) fn address(symbol: &str) -> Option<nvs_runtime::Entry> {
    Some(nvs_runtime::Entry::borrowed(match symbol {
        "nvs_core_hash_of" => (nvs_core_hash_of as *const ()).cast(),
        "nvs_core_hash_hmac" => (nvs_core_hash_hmac as *const ()).cast(),
        "nvs_core_hash_equals" => (nvs_core_hash_equals as *const ()).cast(),
        "nvs_core_hash_stream" => (nvs_core_hash_stream as *const ()).cast(),
        "nvs_core_hash_stream_update" => (nvs_core_hash_stream_update as *const ()).cast(),
        "nvs_core_hash_stream_finish" => (nvs_core_hash_stream_finish as *const ()).cast(),
        _ => return None,
    }))
}

// ============================================================================
// Reading arguments
// ============================================================================

/// One case of [`DIGEST`], decoded from the integer an argument slot carries.
///
/// A Rust mirror of the source-visible enum rather than a reuse of it, because
/// the two answer different questions: [`DIGEST`] is what the *checker* reads,
/// and this is what dispatch matches on. The `match` in [`digest_kind`] is the
/// one place they are tied together, so a case added to one without the other
/// fails to compile here rather than at a call.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum DigestKind {
    /// CRC-32/ISO-HDLC, PHP's `crc32b` — a checksum, not a hash. Detects
    /// accidental corruption and nothing an adversary does.
    Crc32,
    /// MD5 — collision-broken since 2004. Interop only.
    Md5,
    /// SHA-1 — collision-broken since 2017 (SHAttered). Interop only.
    Sha1,
    /// SHA-256, the default a program should reach for.
    Sha256,
    /// SHA-384 — SHA-512 truncated, with different initial state.
    Sha384,
    /// SHA-512, faster than SHA-256 on 64-bit hardware.
    Sha512,
    /// SHA-224 — SHA-256 truncated, with different initial state.
    Sha224,
    /// SHA-512/224 — SHA-512 truncated, with its own IV per FIPS 180-4 § 5.3.6.
    Sha512_224,
    /// SHA-512/256 — the same, at 256 bits. Faster than SHA-256 on 64-bit
    /// hardware and structurally immune to length extension, which is why it
    /// is the one addition here worth reaching for on purpose.
    Sha512_256,
    /// SHA3-224 — FIPS 202's Keccak sponge, an independent construction from
    /// SHA-2 rather than a wider one.
    Sha3_224,
    /// SHA3-256.
    Sha3_256,
    /// SHA3-384.
    Sha3_384,
    /// SHA3-512.
    Sha3_512,
    /// CRC-32C, the Castagnoli polynomial — what S3 and GCS stamp objects
    /// with. A checksum, like [`DigestKind::Crc32`], and not a hash.
    Crc32c,
    /// BLAKE3 — the fastest of these by a wide margin, and the one algorithm
    /// on this roster PHP cannot compute at all. Extendable-output; the 32
    /// octets [`digest_of`] answers are its default length.
    Blake3,
}

/// The [`DIGEST`] case an integer names, or `None` for anything that is no
/// case.
///
/// Separate from [`digest_kind`] because a stream reads its algorithm back out
/// of a *slot* rather than out of an argument, and the ordinals are the same
/// ordinals: [`STREAM`] stores what its opening argument decoded from.
fn kind_of(ordinal: Option<i64>) -> Option<DigestKind> {
    Some(match ordinal? {
        0 => DigestKind::Crc32,
        1 => DigestKind::Md5,
        2 => DigestKind::Sha1,
        3 => DigestKind::Sha256,
        4 => DigestKind::Sha384,
        5 => DigestKind::Sha512,
        6 => DigestKind::Sha224,
        7 => DigestKind::Sha512_224,
        8 => DigestKind::Sha512_256,
        9 => DigestKind::Sha3_224,
        10 => DigestKind::Sha3_256,
        11 => DigestKind::Sha3_384,
        12 => DigestKind::Sha3_512,
        13 => DigestKind::Crc32c,
        14 => DigestKind::Blake3,
        _ => return None,
    })
}

/// The `Core\Hash::Digest` case in slot `index`, or the `FATAL` a value that is no
/// case is.
///
/// # Errors
///
/// A [`Fault::fatal`] naming the member: `nvs_types` already checked the
/// declared type and compiled code wrote the integer, so anything else here is
/// a runtime-contract violation rather than something a program can cause —
/// the same treatment [`crate::math`] gives its `RoundMode` option.
fn digest_kind(args: &[Value], index: usize, member: &str) -> Result<DigestKind, Fault> {
    match kind_of(args[index].as_int()) {
        Some(kind) => Ok(kind),
        None => Err(Fault::fatal(format!(
            "Core\\Hash::{member} expected a `Core\\Hash::Digest` case, got tag {} value {:?}",
            args[index].tag_byte(),
            args[index].as_int()
        ))),
    }
}

/// The octets of a `bytes` or `string` argument, which `of` and `hmac` hash
/// where they are. `None` for every other source.
fn octets_of(value: &Value) -> Option<&[u8]> {
    value.as_bytes().or_else(|| value.as_str_bytes())
}

/// The `bytes|string` in slot `index` as the octets `$stream->update` keeps —
/// see [`DATA`] for why one reader covers both tags.
///
/// # Errors
///
/// A [`Fault::fatal`], for [`digest_kind`]'s reason.
fn data_of<'a>(args: &'a [Value], index: usize, member: &str) -> Result<&'a [u8], Fault> {
    args[index]
        .as_bytes()
        .or_else(|| args[index].as_str_bytes())
        .ok_or_else(|| {
            Fault::fatal(format!(
                "Core\\Hash::{member} expected a `bytes` or a `string`, got tag {}",
                args[index].tag_byte()
            ))
        })
}

/// The `bytes` in slot `index`, for [`digest_kind`]'s reason.
fn bytes_of<'a>(args: &'a [Value], index: usize, member: &str) -> Result<&'a [u8], Fault> {
    args[index].as_bytes().ok_or_else(|| {
        Fault::fatal(format!(
            "Core\\Hash::{member} expected a `bytes`, got tag {}",
            args[index].tag_byte()
        ))
    })
}

// ============================================================================
// The algorithms
// ============================================================================

/// One digest's octets, held inline: the widest of [`DIGEST`]'s fifteen is 64
/// octets, so no digest or MAC needs the heap before the one [`NvsStr`] a
/// member returns it in. That keeps `of` and `hmac` at one allocation per call.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Octets {
    buf: [u8; 64],
    len: usize,
}

impl Octets {
    /// `octets`, copied in. Every caller hands over a digest of at most 64
    /// octets, which the slice index enforces.
    fn of(octets: &[u8]) -> Self {
        let mut buf = [0_u8; 64];
        buf[..octets.len()].copy_from_slice(octets);
        Self {
            buf,
            len: octets.len(),
        }
    }
}

impl std::ops::Deref for Octets {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        &self.buf[..self.len]
    }
}

/// `data` under `kind`, as the digest's own octets.
///
/// Total: there is no input any of these fifteen refuses, and none of them has
/// a size limit short of the address space. The members feed a [`Running`]
/// through [`fed`] instead, which polls the deadline, so only the tests' vector
/// checks call this.
#[cfg(test)]
fn digest_of(kind: DigestKind, data: &[u8]) -> Octets {
    let mut running = Running::new(kind);
    running.update(data);
    running.finish()
}

/// How many bytes a member feeds a digest between two steps of
/// [`nvs_runtime::bounded_loop`].
///
/// `rule:http-server/time-is-bounded-inside-a-helper`: a digest costs more per
/// byte than a copy, so a member feeds its input in pieces and the loop polls
/// the deadline every [`nvs_runtime::DEADLINE_POLL_BATCH`] pieces — once per
/// MiB. The slowest row, SHA-3-512, hashes a MiB in a few milliseconds, well
/// inside the poll gap the CPU limit needs. Cost: one decrement per 4 KiB.
const PIECE: usize = 4096;

/// Feeds `data` to `update` in pieces of [`PIECE`] bytes, polling the
/// request's deadline between them.
///
/// # Errors
///
/// The deadline's [`Fault::Fatal`], naming `member`.
fn fed(
    ctx: &mut nvs_runtime::Ctx,
    member: &str,
    data: &[u8],
    update: &mut dyn FnMut(&[u8]),
) -> Result<(), Fault> {
    nvs_runtime::bounded_loop(ctx, member, data.chunks(PIECE), |_, piece| {
        update(piece);
        Ok(())
    })
}

/// One of [`DIGEST`]'s fifteen algorithms part-way through its input — the one
/// table from a [`DigestKind`] to the crate that computes it.
///
/// [`digest_of`] feeds it once, and [`nvs_core_hash_stream_finish`] feeds it
/// each retained chunk in turn, so a stream's `finish` holds no copy of what it
/// was fed: the footprint of a stream is its chunks, never its chunks twice.
/// The state lives on the Rust stack for the length of one call and nowhere
/// else, which is why this is not the native object a `Hash\Stream` slot would
/// need — this module's own docs say why that is out of reach.
#[expect(
    clippy::large_enum_variant,
    reason = "one lives on the stack for one call and is never stored or moved \
              in bulk, and boxing BLAKE3's arm would cost `of` an allocation"
)]
enum Running {
    /// CRC-32/ISO-HDLC.
    Crc32(crc32fast::Hasher),
    /// MD5.
    Md5(md5::Md5),
    /// SHA-1.
    Sha1(sha1::Sha1),
    /// SHA-256.
    Sha256(sha2::Sha256),
    /// SHA-384.
    Sha384(sha2::Sha384),
    /// SHA-512.
    Sha512(sha2::Sha512),
    /// SHA-224.
    Sha224(sha2::Sha224),
    /// SHA-512/224.
    Sha512_224(sha2::Sha512_224),
    /// SHA-512/256.
    Sha512_256(sha2::Sha512_256),
    /// SHA3-224.
    Sha3_224(sha3::Sha3_224),
    /// SHA3-256.
    Sha3_256(sha3::Sha3_256),
    /// SHA3-384.
    Sha3_384(sha3::Sha3_384),
    /// SHA3-512.
    Sha3_512(sha3::Sha3_512),
    /// CRC-32C, as the running checksum `crc32c_append` extends.
    Crc32c(u32),
    /// BLAKE3, whose hasher is some two kilobytes of chunk stack. Held inline,
    /// so that `Core\Hash::of` stays at one allocation per call.
    Blake3(blake3::Hasher),
}

impl Running {
    /// A fresh state for `kind`, fed nothing yet.
    fn new(kind: DigestKind) -> Self {
        match kind {
            DigestKind::Crc32 => Self::Crc32(crc32fast::Hasher::new()),
            DigestKind::Md5 => Self::Md5(md5::Md5::new()),
            DigestKind::Sha1 => Self::Sha1(sha1::Sha1::new()),
            DigestKind::Sha256 => Self::Sha256(sha2::Sha256::new()),
            DigestKind::Sha384 => Self::Sha384(sha2::Sha384::new()),
            DigestKind::Sha512 => Self::Sha512(sha2::Sha512::new()),
            DigestKind::Sha224 => Self::Sha224(sha2::Sha224::new()),
            DigestKind::Sha512_224 => Self::Sha512_224(sha2::Sha512_224::new()),
            DigestKind::Sha512_256 => Self::Sha512_256(sha2::Sha512_256::new()),
            DigestKind::Sha3_224 => Self::Sha3_224(sha3::Sha3_224::new()),
            DigestKind::Sha3_256 => Self::Sha3_256(sha3::Sha3_256::new()),
            DigestKind::Sha3_384 => Self::Sha3_384(sha3::Sha3_384::new()),
            DigestKind::Sha3_512 => Self::Sha3_512(sha3::Sha3_512::new()),
            DigestKind::Crc32c => Self::Crc32c(0),
            DigestKind::Blake3 => Self::Blake3(blake3::Hasher::new()),
        }
    }

    /// Feeds `data` after everything fed before it.
    fn update(&mut self, data: &[u8]) {
        match self {
            Self::Crc32(hasher) => hasher.update(data),
            Self::Md5(hasher) => hasher.update(data),
            Self::Sha1(hasher) => hasher.update(data),
            Self::Sha256(hasher) => hasher.update(data),
            Self::Sha384(hasher) => hasher.update(data),
            Self::Sha512(hasher) => hasher.update(data),
            Self::Sha224(hasher) => hasher.update(data),
            Self::Sha512_224(hasher) => hasher.update(data),
            Self::Sha512_256(hasher) => hasher.update(data),
            Self::Sha3_224(hasher) => hasher.update(data),
            Self::Sha3_256(hasher) => hasher.update(data),
            Self::Sha3_384(hasher) => hasher.update(data),
            Self::Sha3_512(hasher) => hasher.update(data),
            Self::Crc32c(crc) => *crc = crc32c::crc32c_append(*crc, data),
            Self::Blake3(hasher) => {
                hasher.update(data);
            }
        }
    }

    /// The digest of everything fed, as its own octets.
    fn finish(self) -> Octets {
        match self {
            // Big-endian, so that `toHex` of the result reads the way PHP's
            // `hash("crc32b", …)` prints it — see this module's own docs.
            Self::Crc32(hasher) => Octets::of(&hasher.finalize().to_be_bytes()),
            Self::Md5(hasher) => Octets::of(&hasher.finalize()),
            Self::Sha1(hasher) => Octets::of(&hasher.finalize()),
            Self::Sha256(hasher) => Octets::of(&hasher.finalize()),
            Self::Sha384(hasher) => Octets::of(&hasher.finalize()),
            Self::Sha512(hasher) => Octets::of(&hasher.finalize()),
            Self::Sha224(hasher) => Octets::of(&hasher.finalize()),
            Self::Sha512_224(hasher) => Octets::of(&hasher.finalize()),
            Self::Sha512_256(hasher) => Octets::of(&hasher.finalize()),
            Self::Sha3_224(hasher) => Octets::of(&hasher.finalize()),
            Self::Sha3_256(hasher) => Octets::of(&hasher.finalize()),
            Self::Sha3_384(hasher) => Octets::of(&hasher.finalize()),
            Self::Sha3_512(hasher) => Octets::of(&hasher.finalize()),
            // Big-endian for `Crc32`'s reason, and the same four octets wide,
            // so the two checksums differ in polynomial and in nothing else a
            // program can see.
            Self::Crc32c(crc) => Octets::of(&crc.to_be_bytes()),
            // Not through `digest`: BLAKE3 implements those traits only
            // under its `traits-preview` feature, and its own hasher is the
            // whole API this needs. Its extendable output is taken at the
            // default 32 octets, which is what every other implementation calls
            // "the" BLAKE3 hash.
            Self::Blake3(hasher) => Octets::of(hasher.finalize().as_bytes()),
        }
    }
}

/// RFC 2104's HMAC of `data` under `key` and `kind`.
///
/// `None` for a `kind` outside [`STRONG`], which the checker has already
/// refused — the arm exists because [`digest_kind`] answers over the whole
/// enum and this is the one place the subset is enforced twice. Belt and
/// braces on purpose: the type is the guarantee a *program* gets, and this is
/// the guarantee the runtime keeps if a future caller reaches the helper by
/// another route.
fn hmac_of(kind: DigestKind, key: &[u8], data: &[u8]) -> Option<Octets> {
    hmac_fed(kind, key, &mut |update| {
        update(data);
        Ok(())
    })
    .unwrap_or(None)
}

/// What [`hmac_fed`] is given: it calls its argument once per piece of input.
type Feed<'f> = &'f mut dyn FnMut(&mut dyn FnMut(&[u8])) -> Result<(), Fault>;

/// [`hmac_of`] over input that `feed` hands to the MAC one piece at a time,
/// for a source read in chunks.
///
/// # Errors
///
/// Whatever `feed` returns, which stops the MAC.
fn hmac_fed(kind: DigestKind, key: &[u8], feed: Feed<'_>) -> Result<Option<Octets>, Fault> {
    use hmac::{KeyInit as _, Mac as _};

    /// One algorithm's HMAC, written once, over the MAC type to build. A macro
    /// rather than a generic function because the bound set of `hmac`'s types
    /// is a dozen `typenum` obligations about block sizes, none of which says
    /// anything a reader of this module needs to know, and every instantiation
    /// is named in the `match` below anyway.
    ///
    /// `sha2` goes through `hmac::Hmac`, which needs the `EagerHash` trait.
    /// `sha3` 0.12 does not implement it, so the four Keccak cases go through
    /// `hmac::SimpleHmac`, the same RFC 2104 construction over the plain
    /// `Digest` trait. `hmac_matches_rfc_4231_and_refuses_a_weak_digest`
    /// checks both against fixed vectors.
    ///
    /// `new_from_slice` is infallible for HMAC, whose key may be any length at
    /// all: RFC 2104 § 2 hashes a long one down and zero-pads a short one.
    macro_rules! mac {
        ($mac:ty) => {{
            let mut mac = <$mac>::new_from_slice(key)
                .expect("HMAC accepts a key of any length (RFC 2104 § 2)");
            feed(&mut |piece| mac.update(piece))?;
            Octets::of(&mac.finalize().into_bytes())
        }};
    }

    Ok(Some(match kind {
        DigestKind::Sha224 => mac!(hmac::Hmac<sha2::Sha224>),
        DigestKind::Sha256 => mac!(hmac::Hmac<sha2::Sha256>),
        DigestKind::Sha384 => mac!(hmac::Hmac<sha2::Sha384>),
        DigestKind::Sha512 => mac!(hmac::Hmac<sha2::Sha512>),
        DigestKind::Sha512_224 => mac!(hmac::Hmac<sha2::Sha512_224>),
        DigestKind::Sha512_256 => mac!(hmac::Hmac<sha2::Sha512_256>),
        DigestKind::Sha3_224 => mac!(hmac::SimpleHmac<sha3::Sha3_224>),
        DigestKind::Sha3_256 => mac!(hmac::SimpleHmac<sha3::Sha3_256>),
        DigestKind::Sha3_384 => mac!(hmac::SimpleHmac<sha3::Sha3_384>),
        DigestKind::Sha3_512 => mac!(hmac::SimpleHmac<sha3::Sha3_512>),
        DigestKind::Crc32
        | DigestKind::Md5
        | DigestKind::Sha1
        | DigestKind::Crc32c
        | DigestKind::Blake3 => return Ok(None),
    }))
}

/// HMAC-SHA-1 of `data` under `key` — the one algorithm [`hmac_of`] refuses,
/// reachable here by exactly one caller.
///
/// [`crate::totp`] needs it and no `Core\Hash` member offers it: RFC 6238's
/// interoperable algorithm is SHA-1, and an authenticator that quietly ignores
/// a stronger one produces codes that never verify. That module's own doc is
/// the home of why that is the right trade for a one-time code and wrong for a
/// digest a program chooses.
///
/// It lives here rather than there for [`crate::crypto::cipher`]'s reason:
/// there is one HMAC in `nvs-stdlib`, and a second `hmac::Hmac` construction in
/// another module would be a second set of decisions about key handling. What
/// is *not* offered is a `DigestKind::Sha1` route through [`hmac_of`] — the
/// strong set stays closed, so the exception is one named function with one
/// caller rather than a hole in the enum.
pub(crate) fn hmac_sha1(key: &[u8], data: &[u8]) -> [u8; 20] {
    use hmac::{KeyInit as _, Mac as _};

    let mut mac = <hmac::Hmac<sha1::Sha1>>::new_from_slice(key)
        .expect("HMAC accepts a key of any length (RFC 2104 § 2)");
    mac.update(data);
    mac.finalize().into_bytes().into()
}

/// HMAC-SHA-256 of `data` under `key`, as the fixed size it always is.
///
/// [`crate::jwt`] needs one algorithm and only one — `rule:security/algorithm-comes-from-the-key`'s "the
/// algorithm comes from the key, never from the token" is a statement about a
/// *closed* choice, and a member that could be handed a [`DigestKind`] would
/// have re-opened it one call site later. So this is the strong set's entry
/// point narrowed to the single row JWS calls `HS256`, and it goes through
/// [`hmac_of`] rather than constructing a second `hmac::Hmac`: unlike
/// [`hmac_sha1`], which exists because the strong set deliberately refuses its
/// algorithm, nothing here is an exception to anything.
///
/// The `expect` is the enum's own guarantee restated at a call that has already
/// chosen: `DigestKind::Sha256` is in [`STRONG`], so the `None` arm belongs to
/// the digests this function does not name.
pub(crate) fn hmac_sha256(key: &[u8], data: &[u8]) -> [u8; 32] {
    let mac = hmac_of(DigestKind::Sha256, key, data)
        .expect("SHA-256 is in the strong set, which is what `hmac_of` answers for");
    let mut tag = [0_u8; 32];
    tag.copy_from_slice(&mac);
    tag
}

// ============================================================================
// The members
// ============================================================================

nvs_runtime::nvs_helper! {
    /// `Core\Hash::of(Core\Bytes::Source|string|Core\Bytes::Chunks $data, Digest $digest): bytes`
    /// — a file, a part, a body stream or chunks read forward in pieces — replacing
    /// `hash`, `md5`, `sha1`, `crc32` and `openssl_digest` at once.
    ///
    /// Total. Every one of [`DIGEST`]'s fifteen accepts every input, so there is
    /// nothing here to throw: PHP's `hash()` returning `false` for an
    /// unknown algorithm name has no analogue, because the algorithm is a
    /// closed enum rather than a string the caller might misspell — which is
    /// the single largest reason this member takes one.
    fn nvs_core_hash_of(ctx, args: [2]) {
        let kind = digest_kind(args, 1, "of")?;
        let mut running = Running::new(kind);
        // `bytes` and a `string` are hashed where they are, with no source.
        if let Some(data) = octets_of(&args[0]) {
            fed(ctx, OF, data, &mut |piece| running.update(piece))?;
            return Ok(Value::bytes(NvsStr::new(&running.finish())));
        }
        crate::byte_source::for_each_chunk(ctx, args[0], OF, |ctx, piece| {
            fed(ctx, OF, piece, &mut |part| running.update(part))
        })?;
        Ok(Value::bytes(NvsStr::new(&running.finish())))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Hash::hmac(Core\Bytes::Source|string|Core\Bytes::Chunks $data, secret bytes $key, StrongDigest $digest): bytes`
    /// — the data read forward in pieces as `of` reads it — replacing `hash_hmac`, minus its `raw_output` flag and minus every
    /// algorithm that has no business authenticating anything ([`STRONG`]).
    ///
    /// The key is read and never held: it is borrowed out of the argument
    /// slot, mixed into the two padded blocks RFC 2104 describes, and gone
    /// when the helper returns. See this module's docs for what `secret` on
    /// that parameter does not yet buy.
    fn nvs_core_hash_hmac(ctx, args: [3]) {
        let key = bytes_of(args, 1, "hmac")?;
        let kind = digest_kind(args, 2, "hmac")?;
        let source = args[0];
        // Unreachable from source: parameter 2 is `CoreTy::Union(STRONG)`, so a
        // weak case is `E0401: expected 'Core\Hash::Digest::Sha256|Core\Hash::Digest::
        // Sha384|Core\Hash::Digest::Sha512', found 'Core\Hash::Digest'` — probed with
        // `Core\Hash::Digest::Md5` and with a `mixed` binding. `hmac_of`'s own docs
        // own why the subset is then enforced a second time here.
        let mac = if let Some(data) = octets_of(&args[0]) {
            hmac_fed(kind, key, &mut |update| fed(ctx, HMAC, data, update))?
        } else {
            hmac_fed(kind, key, &mut |update| {
                crate::byte_source::for_each_chunk(ctx, source, HMAC, |ctx, piece| {
                    fed(ctx, HMAC, piece, update)
                })
            })?
        };
        // Unreachable from source: a weak digest is `E0401`, as the comment
        // above the two paths says.
        let mac = mac.ok_or_else(|| {
            Fault::fatal(format!(
                "Core\\Hash::hmac reached with `Core\\Hash::Digest::{kind:?}`, which is not a \
                 `StrongDigest`"
            ))
        })?;
        Ok(Value::bytes(NvsStr::new(&mac)))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Hash::equals(bytes $a, bytes $b): bool` — replacing
    /// `hash_equals`, and **constant-time in the contents**.
    ///
    /// "Constant-time" here means what it means in `hash_equals`: the running
    /// time does not depend on *where* two equal-length operands first differ,
    /// so an attacker holding one of them cannot recover the other a byte at a
    /// time by timing the comparison. It does not hide the lengths — a length
    /// mismatch answers `false` immediately, exactly as PHP does, because a
    /// digest's length is a property of the algorithm and never a secret.
    ///
    /// `subtle::ConstantTimeEq`, not a hand-written loop: this module's docs
    /// say why three lines are a dependency.
    ///
    /// Takes `bytes` on both sides and no `string`, unlike the two members
    /// above. That is the point of the type: the operands of this comparison
    /// are digests, and a call that reached for it with two `string`s is
    /// comparing something else — probably hex, where a constant-time
    /// comparison of the *spelling* is not the guarantee the caller wanted.
    fn nvs_core_hash_equals(_ctx, args: [2]) {
        let left = bytes_of(args, 0, "equals")?;
        let right = bytes_of(args, 1, "equals")?;
        Ok(Value::bool(bool::from(left.ct_eq(right))))
    }
}

// ============================================================================
// `Core\Hash\Stream` — the incremental form
// ============================================================================

/// The receiver of one of [`STREAM`]'s instance members, with the stream's
/// algorithm read back out of it.
///
/// The two are decoded together because neither member has anything to do
/// without both, and because reading the `digest` slot is where a receiver
/// that is not one of this class's shows up.
///
/// # Errors
///
/// A [`Fault::fatal`] for a receiver that is no object or whose `digest` slot
/// holds no [`DIGEST`] ordinal — compiled code can produce neither — and a
/// [`Fault::thrown`] for a stream [`nvs_core_hash_stream_finish`] has already
/// closed, which is the one of the three a program causes.
fn open_stream(value: Value, member: &str) -> Result<(*mut ObjHeader, DigestKind), Fault> {
    let receiver = crate::instance::receiver(value, &STREAM, member)?;
    let kind = kind_of(crate::instance::slot(receiver, DIGEST_SLOT).as_int()).ok_or_else(|| {
        Fault::fatal(format!(
            "Core\\Hash\\Stream::{member} received a stream whose `digest` slot is not one \
             `Core\\Hash::stream` wrote"
        ))
    })?;
    if crate::instance::slot(receiver, OPEN_SLOT).as_bool() != Some(true) {
        return Err(Fault::thrown(format!(
            "Core\\Hash\\Stream::{member}(): this stream is finished — a digest is final, so open \
             a new stream with Core\\Hash::stream rather than reusing this one"
        )));
    }
    Ok((receiver, kind))
}

nvs_runtime::nvs_helper! {
    /// `Core\Hash::stream(Digest $digest): Hash\Stream` — replacing
    /// `hash_init`, and the whole of `HashContext`.
    ///
    /// Takes the same `Core\Hash::Digest` [`nvs_core_hash_of`] does, including the
    /// three broken ones: an incremental checksum over a file being copied is
    /// exactly the interop case `Crc32`, `Md5` and `Sha1` are kept for.
    fn nvs_core_hash_stream(_ctx, args: [1]) {
        // The ordinal rather than the decoded kind, since a slot holds values
        // Novis holds — but decoded first, so a bad one is refused here rather
        // than at whichever `update` happens to read it back.
        let _kind = digest_kind(args, 0, "stream")?;
        Ok(crate::instance::build(
            &STREAM,
            [
                args[0],
                Value::array(NvsArray::new()),
                Value::bool(true),
            ],
        ))
    }
}

nvs_runtime::nvs_helper! {
    /// `$stream->update(bytes|string $data): void` — replacing `hash_update`.
    ///
    /// **Retains its argument rather than copying it.** The buffer is
    /// immutable-until-copied, so holding a reference to the caller's own is
    /// both the cheap reading and the correct one; this module's docs own what
    /// holding every chunk until `finish` spends and why the alternative is not
    /// available.
    fn nvs_core_hash_stream_update(_ctx, args: [2]) {
        let (receiver, _) = open_stream(args[0], "update")?;
        // Refused before the retain, so a `mixed` that reached here leaves the
        // stream exactly as it found it.
        let _ = data_of(args, 1, "update")?;
        #[expect(
            unsafe_code,
            reason = "the chunk array takes over a reference of its own, and \
                      the argument's belongs to the caller"
        )]
        unsafe {
            args[1].retain();
        }
        crate::identity_store::edit(receiver, CHUNKS_SLOT, &STREAM, "update", |chunks| {
            chunks.append(args[1]);
        })?;
        Ok(Value::null())
    }
}

nvs_runtime::nvs_helper! {
    /// `$stream->finish(): bytes` — replacing `hash_final`, and answering the
    /// same octets [`nvs_core_hash_of`] would over the concatenation.
    ///
    /// **Closes the stream and releases its chunks.** A second `finish`, and
    /// any `update` after this one, throws — the rule this module's docs
    /// explain is written for the implementation this class will have rather
    /// than for the one it has.
    fn nvs_core_hash_stream_finish(ctx, args: [1]) {
        let (receiver, kind) = open_stream(args[0], "finish")?;

        // Each chunk is fed where it lies, so `finish` copies nothing and the
        // same buffer handed to `update` many times is still held once.
        let mut running = Running::new(kind);
        {
            let chunks = crate::identity_store::borrow(receiver, CHUNKS_SLOT, &STREAM, "finish")?;
            let mut from = 0_usize;
            while let Some(slot) = chunks.next_slot(from) {
                let held = chunks
                    .value_at(slot)
                    .expect("next_slot only names live entries");
                // `update` is the only writer of `CHUNKS_SLOT` and its one
                // parameter is `CoreTy::Union(DATA)` — `bytes|string` — so the
                // guard below is unreachable from source with no diagnostic to
                // name: a chunk carries `Tag::Bytes` or `Tag::Str`, the pair
                // answers for both, and no spelling puts a third tag here.
                let octets = held
                    .as_bytes()
                    .or_else(|| held.as_str_bytes())
                    .ok_or_else(|| {
                        Fault::fatal(format!(
                            "Core\\Hash\\Stream::finish found tag {} among its chunks, which \
                             only `update` writes",
                            held.tag_byte()
                        ))
                    })?;
                fed(ctx, FINISH, octets, &mut |piece| running.update(piece))?;
                from = slot + 1;
            }
        }

        let out = running.finish();
        crate::instance::set_slot(receiver, OPEN_SLOT, Value::bool(false));
        crate::identity_store::replace(receiver, CHUNKS_SLOT);
        Ok(Value::bytes(NvsStr::new(&out)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each algorithm against a published vector for it, in hex — the check
    /// that dispatch reaches what its case names, which no `.nvst` case can
    /// make for all fifteen without pinning the same constants twice.
    // covers: Core\Hash::of
    #[test]
    fn every_digest_matches_its_published_vector() {
        fn hex(octets: &[u8]) -> String {
            octets.iter().map(|b| format!("{b:02x}")).collect()
        }

        // "abc", the vector every one of these specifications uses.
        let abc = b"abc";
        assert_eq!(hex(&digest_of(DigestKind::Crc32, abc)), "352441c2");
        assert_eq!(
            hex(&digest_of(DigestKind::Md5, abc)),
            "900150983cd24fb0d6963f7d28e17f72"
        );
        assert_eq!(
            hex(&digest_of(DigestKind::Sha1, abc)),
            "a9993e364706816aba3e25717850c26c9cd0d89d"
        );
        assert_eq!(
            hex(&digest_of(DigestKind::Sha256, abc)),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            hex(&digest_of(DigestKind::Sha384, abc)),
            "cb00753f45a35e8bb5a03d699ac65007272c32ab0eded1631a8b605a43ff5bed\
             8086072ba1e7cc2358baeca134c825a7"
        );
        assert_eq!(
            hex(&digest_of(DigestKind::Sha512, abc)),
            "ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a\
             2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f"
        );
        assert_eq!(
            hex(&digest_of(DigestKind::Sha224, abc)),
            "23097d223405d8228642a477bda255b32aadbce4bda0b3f7e36c9da7"
        );
        assert_eq!(
            hex(&digest_of(DigestKind::Sha512_224, abc)),
            "4634270f707b6a54daae7530460842e20e37ed265ceee9a43e8924aa"
        );
        assert_eq!(
            hex(&digest_of(DigestKind::Sha512_256, abc)),
            "53048e2681941ef99b2e29b76b4c7dabe4c2d0c634fc6d46e0e2f13107e7af23"
        );
        assert_eq!(
            hex(&digest_of(DigestKind::Sha3_224, abc)),
            "e642824c3f8cf24ad09234ee7d3c766fc9a3a5168d0c94ad73b46fdf"
        );
        assert_eq!(
            hex(&digest_of(DigestKind::Sha3_256, abc)),
            "3a985da74fe225b2045c172d6bd390bd855f086e3e9d525b46bfe24511431532"
        );
        assert_eq!(
            hex(&digest_of(DigestKind::Sha3_384, abc)),
            "ec01498288516fc926459f58e2c6ad8df9b473cb0fc08c2596da7cf0e49be4b2\
             98d88cea927ac7f539f1edf228376d25"
        );
        assert_eq!(
            hex(&digest_of(DigestKind::Sha3_512, abc)),
            "b751850b1a57168a5693cd924b6b096e08f621827444f70d884f5d0240d2712e\
             10e116e9192af3c91a7ec57647e3934057340b4cf408d5a56592f8274eec53f0"
        );
        assert_eq!(hex(&digest_of(DigestKind::Crc32c, abc)), "364b3fb7");
        assert_eq!(
            hex(&digest_of(DigestKind::Blake3, abc)),
            "6437b3ac38465133ffb63b75273a8db548c558465d79db03fd359c6cd5bd9d85"
        );
    }

    /// The two checksums differ in polynomial and in nothing else observable —
    /// four octets each, big-endian, and never equal for a subject either one
    /// would be reached for.
    #[test]
    fn the_two_checksums_are_the_same_shape_and_different_answers() {
        for subject in [&b""[..], &b"abc"[..], &b"123456789"[..]] {
            let (iso, castagnoli) = (
                digest_of(DigestKind::Crc32, subject),
                digest_of(DigestKind::Crc32c, subject),
            );
            assert_eq!(iso.len(), 4);
            assert_eq!(castagnoli.len(), 4);
            assert_eq!(iso == castagnoli, subject.is_empty());
        }
    }

    /// RFC 4231's test case 2 — the one with an ASCII key short enough to read
    /// — for each of [`STRONG`]'s ten, and `None` for everything else.
    ///
    /// That RFC publishes SHA-224, SHA-256, SHA-384 and SHA-512 only; the
    /// other six are the same message and key through PHP 8.5's `hash_hmac`,
    /// which reproduces all four of the RFC's own on this machine and is
    /// therefore an oracle for the six it extends to.
    // covers: Core\Hash::hmac
    #[test]
    fn hmac_matches_rfc_4231_and_refuses_a_weak_digest() {
        let (key, data) = (&b"Jefe"[..], &b"what do ya want for nothing?"[..]);
        let hex =
            |octets: Octets| -> String { octets.iter().map(|b| format!("{b:02x}")).collect() };

        assert_eq!(
            hex(hmac_of(DigestKind::Sha256, key, data).unwrap()),
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
        assert_eq!(
            hex(hmac_of(DigestKind::Sha384, key, data).unwrap()),
            "af45d2e376484031617f78d2b58a6b1b9c7ef464f5a01b47e42ec3736322445e\
             8e2240ca5e69e2c78b3239ecfab21649"
        );
        assert_eq!(
            hex(hmac_of(DigestKind::Sha512, key, data).unwrap()),
            "164b7a7bfcf819e2e395fbe73b56e0a387bd64222e831fd610270cd7ea250554\
             9758bf75c05a994a6d034f65f8f0e6fdcaeab1a34d4a6b4b636e070a38bce737"
        );

        assert_eq!(
            hex(hmac_of(DigestKind::Sha224, key, data).unwrap()),
            "a30e01098bc6dbbf45690f3a7e9e6d0f8bbea2a39e6148008fd05e44"
        );
        assert_eq!(
            hex(hmac_of(DigestKind::Sha512_224, key, data).unwrap()),
            "4a530b31a79ebcce36916546317c45f247d83241dfb818fd37254bde"
        );
        assert_eq!(
            hex(hmac_of(DigestKind::Sha512_256, key, data).unwrap()),
            "6df7b24630d5ccb2ee335407081a87188c221489768fa2020513b2d593359456"
        );
        assert_eq!(
            hex(hmac_of(DigestKind::Sha3_224, key, data).unwrap()),
            "7fdb8dd88bd2f60d1b798634ad386811c2cfc85bfaf5d52bbace5e66"
        );
        assert_eq!(
            hex(hmac_of(DigestKind::Sha3_256, key, data).unwrap()),
            "c7d4072e788877ae3596bbb0da73b887c9171f93095b294ae857fbe2645e1ba5"
        );
        assert_eq!(
            hex(hmac_of(DigestKind::Sha3_384, key, data).unwrap()),
            "f1101f8cbf9766fd6764d2ed61903f21ca9b18f57cf3e1a23ca13508a93243ce\
             48c045dc007f26a21b3f5e0e9df4c20a"
        );
        assert_eq!(
            hex(hmac_of(DigestKind::Sha3_512, key, data).unwrap()),
            "5a4bfeab6166427c7a3647b747292b8384537cdb89afb3bf5665e4c5e709350b\
             287baec921fd7ca0ee7a0c31d022a95e1fc92ba9d77df883960275beb4e62024"
        );

        for weak in [
            DigestKind::Crc32,
            DigestKind::Md5,
            DigestKind::Sha1,
            DigestKind::Crc32c,
            DigestKind::Blake3,
        ] {
            assert!(hmac_of(weak, key, data).is_none(), "{weak:?} is not strong");
        }
    }

    /// [`STRONG`] and [`hmac_of`] name the same cases, which is the pair
    /// that would otherwise drift: the union is what a program is refused by
    /// and the `match` is what the runtime is refused by, and a case added to
    /// one alone is either surface with no implementation or an implementation
    /// nothing can reach.
    #[test]
    fn the_strong_subset_and_its_dispatch_agree() {
        let named: Vec<&str> = STRONG
            .iter()
            .map(|ty| match ty {
                CoreTy::EnumCase(enum_name, case) => {
                    assert_eq!(*enum_name, DIGEST_NAME);
                    *case
                }
                other => panic!("`STRONG` holds {other:?}, which is not an enum case type"),
            })
            .collect();

        for (case, value) in DIGEST.cases {
            let kind = digest_kind(&[Value::int(*value)], 0, "test").expect("a declared case");
            assert_eq!(
                hmac_of(kind, b"k", b"d").is_some(),
                named.contains(case),
                "`Core\\Hash::Digest::{case}` is in `STRONG` xor its HMAC dispatch"
            );
        }
    }

    /// The member answers by content and length: a length mismatch is `false`
    /// rather than a panic or a partial compare — see [`nvs_core_hash_equals`]
    /// for why the lengths are not hidden — and a difference in the last octet
    /// counts as much as one in the first.
    // covers: Core\Hash::equals
    #[test]
    fn equality_is_by_content_and_length() {
        let mut ctx = nvs_runtime::Ctx::buffered();
        let long = [0x5a_u8; 4096];
        let mut last_differs = long;
        last_differs[4095] = 0x5b;
        let table: [(&[u8], &[u8], bool); 7] = [
            (b"abc", b"abc", true),
            (b"abc", b"abd", false),
            (b"abc", b"ab", false),
            (b"", b"", true),
            (b"", b"\x00", false),
            (&long, &long, true),
            (&long, &last_differs, false),
        ];

        let mut agreed = 0_usize;
        for (left, right, want) in table {
            let args = [
                Value::bytes(NvsStr::new(left)),
                Value::bytes(NvsStr::new(right)),
            ];
            let answer = nvs_runtime::call(nvs_core_hash_equals::HELPER, &mut ctx, &args)
                .expect("`equals` is total over two `bytes`")
                .as_bool();
            assert_eq!(answer, Some(want), "{left:?} against {right:?}");
            agreed += 1;
            for value in args {
                #[expect(
                    unsafe_code,
                    reason = "this test owns the one reference it built for each \
                              operand, and `equals` borrowed rather than consumed it"
                )]
                unsafe {
                    value.release();
                }
            }
        }
        assert_eq!(agreed, table.len());
    }

    /// Gives back the one reference this test built for each of `values`.
    fn released(values: impl IntoIterator<Item = Value>) {
        for value in values {
            #[expect(
                unsafe_code,
                reason = "every caller built the value itself and hands over its \
                          only reference; the members it was passed to borrowed it"
            )]
            unsafe {
                value.release();
            }
        }
    }

    /// A stream opened under `ordinal` — the integer a `Core\Hash::Digest` case
    /// arrives as.
    fn opened(ctx: &mut nvs_runtime::Ctx, ordinal: i64) -> Value {
        nvs_runtime::call(nvs_core_hash_stream::HELPER, ctx, &[Value::int(ordinal)])
            .expect("every `Core\\Hash::Digest` case opens a stream")
    }

    /// The digest `finish` answers for `stream`, as octets.
    fn finished(ctx: &mut nvs_runtime::Ctx, stream: Value) -> Vec<u8> {
        let digest = nvs_runtime::call(nvs_core_hash_stream_finish::HELPER, ctx, &[stream])
            .expect("an open stream finishes");
        let octets = digest
            .as_bytes()
            .expect("`finish` answers `bytes`")
            .to_vec();
        released([digest]);
        octets
    }

    /// `rule:http-server/time-is-bounded-inside-a-helper`: every digest feeds
    /// its input in pieces and polls between them. Under an expired deadline,
    /// `of` of each of the fifteen cases, `hmac` of each strong one and a
    /// stream's `finish` are the deadline's FATAL, naming the member.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "hashes 2 MiB with every digest, which Miri runs for minutes"
    )]
    fn every_digest_stops_at_an_expired_deadline() {
        let large = Value::bytes(NvsStr::new(&vec![
            7_u8;
            PIECE
                * nvs_runtime::DEADLINE_POLL_BATCH
                * 2
        ]));
        let key = Value::bytes(NvsStr::new(b"key"));
        let stopped = |result: Result<Value, i32>, member: &str, label: &str| {
            assert_eq!(
                result.map(|_| ()),
                Err(nvs_runtime::FATAL),
                "{member} under {label}"
            );
        };
        let mut hmac_count = 0_usize;
        for ordinal in 0..=14 {
            let kind = kind_of(Some(ordinal)).expect("0..=14 are the fifteen cases");
            let label = format!("{kind:?}");
            let mut ctx = nvs_runtime::Ctx::buffered();
            ctx.expire_deadline();
            stopped(
                nvs_runtime::call(
                    nvs_core_hash_of::HELPER,
                    &mut ctx,
                    &[large, Value::int(ordinal)],
                ),
                OF,
                &label,
            );
            if hmac_of(kind, b"k", b"d").is_some() {
                hmac_count += 1;
                stopped(
                    nvs_runtime::call(
                        nvs_core_hash_hmac::HELPER,
                        &mut ctx,
                        &[large, key, Value::int(ordinal)],
                    ),
                    HMAC,
                    &label,
                );
            }
            let mut open = nvs_runtime::Ctx::buffered();
            let stream = opened(&mut open, ordinal);
            nvs_runtime::call(
                nvs_core_hash_stream_update::HELPER,
                &mut open,
                &[stream, large],
            )
            .expect("an open stream takes a chunk");
            open.expire_deadline();
            stopped(
                nvs_runtime::call(nvs_core_hash_stream_finish::HELPER, &mut open, &[stream]),
                FINISH,
                &label,
            );
            released([stream]);
        }
        assert!(hmac_count > 0, "the strong set is not empty");
        released([large, key]);
    }

    /// Every one of the fifteen cases opens a stream, and one fed nothing
    /// finishes as that algorithm's digest of the empty input — so the stream
    /// and `of` share one algorithm table, and none of them needs a first chunk.
    // covers: Core\Hash::stream
    #[test]
    fn every_digest_opens_a_stream_that_finishes_as_the_empty_digest() {
        let mut ctx = nvs_runtime::Ctx::buffered();
        let mut opened_count = 0_usize;
        for ordinal in 0..=14 {
            let kind = kind_of(Some(ordinal)).expect("0..=14 are the fifteen cases");
            let stream = opened(&mut ctx, ordinal);
            assert_eq!(
                finished(&mut ctx, stream),
                &*digest_of(kind, b""),
                "{kind:?}"
            );
            released([stream]);
            opened_count += 1;
        }
        assert_eq!(opened_count, 15);
        assert!(
            nvs_runtime::call(nvs_core_hash_stream::HELPER, &mut ctx, &[Value::int(15)]).is_err(),
            "an ordinal that is no case is refused when the stream opens"
        );
    }

    /// However the input is cut — one chunk, one octet at a time, empty chunks
    /// between, the same buffer twice — the stream answers what `of` answers
    /// over the whole, under every algorithm. Under Miri only the buffer fed
    /// twice runs, because every digest is slow there.
    // covers: Core\Hash\Stream::update
    #[test]
    fn updates_agree_with_one_digest_over_the_concatenation() {
        let mut ctx = nvs_runtime::Ctx::buffered();
        let text: &[u8] = b"The quick brown fox jumps over the lazy dog";
        let cuts: [&[&[u8]]; 4] = [
            &[text],
            &[&text[..4], b"", &text[4..20], b"", &text[20..]],
            &[&text[..1], &text[1..2], &text[2..3], &text[3..]],
            &[&text[..0], text],
        ];
        let cuts = if cfg!(miri) { &cuts[..0] } else { &cuts[..] };
        for ordinal in 0..=14 {
            let kind = kind_of(Some(ordinal)).expect("0..=14 are the fifteen cases");
            for &chunks in cuts {
                let stream = opened(&mut ctx, ordinal);
                for chunk in chunks {
                    let data = Value::bytes(NvsStr::new(chunk));
                    nvs_runtime::call(
                        nvs_core_hash_stream_update::HELPER,
                        &mut ctx,
                        &[stream, data],
                    )
                    .expect("an open stream takes any `bytes`");
                    released([data]);
                }
                assert_eq!(
                    finished(&mut ctx, stream),
                    &*digest_of(kind, text),
                    "{kind:?}"
                );
                released([stream]);
            }

            // One buffer fed twice is the text twice, held once.
            let stream = opened(&mut ctx, ordinal);
            let data = Value::bytes(NvsStr::new(text));
            for _ in 0..2 {
                nvs_runtime::call(
                    nvs_core_hash_stream_update::HELPER,
                    &mut ctx,
                    &[stream, data],
                )
                .expect("an open stream takes any `bytes`");
            }
            released([data]);
            let twice = [text, text].concat();
            assert_eq!(
                finished(&mut ctx, stream),
                &*digest_of(kind, &twice),
                "{kind:?}"
            );
            released([stream]);
        }
    }

    /// `finish` closes the stream: a second `finish` and a later `update` both
    /// throw, and neither changes the digest the first `finish` answered.
    // covers: Core\Hash\Stream::finish
    #[test]
    fn finish_closes_the_stream_and_what_follows_it_throws() {
        let mut ctx = nvs_runtime::Ctx::buffered();
        let stream = opened(&mut ctx, 3);
        let data = Value::bytes(NvsStr::new(b"abc"));
        nvs_runtime::call(
            nvs_core_hash_stream_update::HELPER,
            &mut ctx,
            &[stream, data],
        )
        .expect("an open stream takes any `bytes`");
        assert_eq!(
            finished(&mut ctx, stream),
            &*digest_of(DigestKind::Sha256, b"abc")
        );

        assert!(
            nvs_runtime::call(nvs_core_hash_stream_finish::HELPER, &mut ctx, &[stream]).is_err()
        );
        let again = ctx.take_pending().expect("a second `finish` throws");
        assert!(again.contains("this stream is finished"), "{again}");

        assert!(
            nvs_runtime::call(
                nvs_core_hash_stream_update::HELPER,
                &mut ctx,
                &[stream, data]
            )
            .is_err()
        );
        let late = ctx
            .take_pending()
            .expect("an `update` after `finish` throws");
        assert!(late.contains("this stream is finished"), "{late}");
        released([data, stream]);
    }

    /// `of` and `hmac` read an open file from its start, one chunk at a time,
    /// wherever the program's position was, and leave it at the end. The file
    /// is several chunks long, so the digest is built from many pieces.
    #[test]
    fn hash_of_a_file_reads_it_in_pieces() {
        use std::io::{Seek, SeekFrom};

        let chunk = crate::byte_source::READ_CHUNK;
        let content: Vec<u8> = (0..2 * chunk + 5)
            .map(|at| u8::try_from(at % 251).unwrap_or(0))
            .collect();
        let dir = nvs_repo::scratch("hash-of-a-file");
        let path = dir.join("data.bin");
        std::fs::write(&path, &content).expect("the case writes");
        let mut ctx = nvs_runtime::Ctx::new(nvs_runtime::OutputSink::Sink);
        let mut file = std::fs::File::open(&path).expect("the case opens its file");
        file.seek(SeekFrom::Start(9))
            .expect("the case moves the position");
        let key = ctx.hold_open_file(file);
        let handle = crate::io::file_handle(
            key,
            Value::text("data.bin"),
            nvs_runtime::capability::Access::Read,
        );

        let digest =
            nvs_runtime::call(nvs_core_hash_of::HELPER, &mut ctx, &[handle, Value::int(3)])
                .expect("an open file is a source");
        assert_eq!(
            digest.as_bytes().expect("a digest is bytes"),
            &*digest_of(DigestKind::Sha256, &content),
            "the whole file is hashed, from its first byte"
        );
        assert_eq!(
            ctx.open_file_mut(key)
                .expect("the handle is open")
                .expect("nothing was read ahead")
                .stream_position()
                .expect("a regular file has a position"),
            content.len() as u64,
            "a forward read leaves the position at the end"
        );

        let key_bytes = Value::bytes(NvsStr::new(b"key"));
        let mac = nvs_runtime::call(
            nvs_core_hash_hmac::HELPER,
            &mut ctx,
            &[handle, key_bytes, Value::int(3)],
        )
        .expect("an open file is a source");
        assert_eq!(
            mac.as_bytes().expect("a MAC is bytes"),
            &*hmac_of(DigestKind::Sha256, b"key", &content).expect("SHA-256 is strong"),
        );
        released([digest, mac, key_bytes, handle]);
    }

    /// `of` reads an upload part forward, and its digest is the digest of the
    /// part's bytes.
    ///
    /// No case can reach this: a `.nvst` program answers no request.
    #[test]
    fn hash_of_a_part_equals_hash_of_its_bytes() {
        use crate::request::tests::{Chunks, UPLOAD, dropped, next_part, saving};
        let mut arriving = saving(Chunks::of(UPLOAD));
        let files = nvs_runtime::call(
            crate::request::nvs_core_request_files::HELPER,
            &mut arriving,
            &[],
        )
        .expect("a request that declared a multipart body can be walked");
        let part = next_part(&mut arriving, files).expect("the body carries two file parts");

        let digest = nvs_runtime::call(
            nvs_core_hash_of::HELPER,
            &mut arriving,
            &[part, Value::int(3)],
        )
        .expect("a fresh part is a source");
        assert_eq!(
            digest.as_bytes().expect("a digest is bytes"),
            &*digest_of(DigestKind::Sha256, b"%PDF-1.4 and the rest of it"),
        );
        released([digest]);
        dropped(part);
        dropped(files);
    }
}
