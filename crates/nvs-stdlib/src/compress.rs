//! `Core\Compress` — the codec class, and the decompression bound that
//! cannot be switched off (`rule:core-classes/decompression-bound`). A level
//! a program names is the codec's own number in the codec's own range
//! (`rule:core-classes/a-compression-level-is-the-codec-s-own-number`), and a
//! call that names none runs at the level each encoder ran at before the
//! parameter existed: deflate's 6, brotli's quality 5 and `ruzstd`'s
//! `Fastest`. Brotli's window is 22 bits at every level.
//!
//! **What a level spends** (`rule:programs/memory-priority`), per call and
//! charged to the request, measured as the request's peak while 4 MiB of text
//! is compressed, less the output: deflate 1 about 1.5 MB and deflate 9 about
//! 0.9 MB, most of it the output buffer's growth. Brotli 5 about 30 MB, which
//! grows with the input until the 4 MiB window is full (12 MB at 256 KiB).
//! Brotli 11 about 72 to 77 MB at every input size, because its matcher's
//! tables are sized by the window and not by the input. That is the
//! program's choice per call, and a request whose `[limits] memory` is below
//! it fails at the limit like any other allocation.
//! `the_encoder_peaks_at_brotli_5_and_11_and_deflate_1_and_9_stay_under_the_recorded_figures`
//! holds each figure.
//!
//! **Why this is Tier 0 rather than a sandboxed component.** What a compressed
//! input can do to a server is *policy*, and policy must be non-optional
//! (`rule:core-api/tier-roster`). A sandboxed decoder would get a memory cap for
//! free and the ratio rule not at all, and PHP's shape — `$max_length`,
//! optional, defaulted to unlimited — is the one this class exists to replace.
//!
//! **One API, five codec cases, no name-as-string.** `Core\Compress::Codec` is a closed
//! enum for the reason `Core\Crypto` has no cipher-name-as-string: a misspelled
//! algorithm is a compile error rather than a run-time answer of `false`. Raw
//! deflate, zlib and gzip differ only in which header wraps one deflate stream,
//! and each is a case of its own, so a class that merged two of them would
//! leave one format with no way to be written.
//!
//! **Whole buffer, and two streams beside it.** This is `Core\Xml`'s precedent
//! applied deliberately rather than by omission: a materialising member and a
//! streaming one answer different questions, so they are two surfaces stated as
//! two and never one member with a mode. [`CLASS`]'s first pair is the
//! whole-buffer group, which is every row of the migration table's *whole
//! buffer* group. Each of the two also takes a source the program holds — a
//! file, a part, a body stream or a walk of chunks — and reads it forward one
//! chunk at a time, so a large file is passed straight in and never held whole
//! as input. [`COMPRESSOR`] and [`DECOMPRESSOR`] are the incremental one, for
//! data the program makes one piece at a time —
//! `deflate_init`/`deflate_add` and `inflate_init`/`inflate_add` — and the
//! section below is what they are and what they cost.
//!
//! **What this spends** (`rule:programs/memory-priority`): the output buffer,
//! and nothing else that outlives the call. Every decoder here is driven as a
//! `Read`, so the bound is applied *while* the output grows rather than to a
//! buffer already allocated — the difference between refusing a bomb and
//! surviving one. The compressors hold their own window, which is the codec's
//! own constant and never a function of the input's size.
//!
//! **Nothing in the response path compresses implicitly**, and that is a shape
//! rather than a gap. Compression in either direction is on the closed list of
//! what a proxy does earlier and better
//! (`rule:http-server/two-deployments-and-nothing-a-proxy-owns`), so a program
//! that wants a compressed body compresses it with these members and sets its
//! own header. The server negotiates no `Content-Encoding` and offers no output
//! handler for one to be registered against, which
//! `the_server_still_sets_no_content_encoding_of_its_own` pins.
//!
//! # The incremental surface, and why it is two classes
//!
//! `Core\Compress\Compressor` and `Core\Compress\Decompressor` carry the same
//! two members — `add` and `finish` — and differ in the one thing a program can
//! observe: what `finish` answers. A decompressor's octets are whatever the
//! frame said they were, so its `finish` answers `tainted bytes` as
//! `rule:security/tainted-sources` has every other object-shaped reader of
//! untrusted octets do; a compressor's are the program's own in another shape,
//! so its `finish` answers `bytes`. One class would have to declare one return
//! type for both, and an instance carries no qualifier for the two members to
//! pass one between them. Both readings of that single type are worse than
//! spending a class name: plain `bytes` launders a hostile archive, and `tainted
//! bytes` would leave a program that compresses its own data with
//! `Core\Taint::assertTrusted` as its only spelling, since `bytes` has no
//! checked `as` conversion to launder through
//! (`rule:security/taint-propagation`).
//!
//! **A compressed frame is not an injection payload**, which is why the
//! compressing half is not tainted by its input the way
//! [`nvs_core_compress_compress`] is. The octets a sink could misread are
//! recovered only by a decompression, and that answers `tainted` again — so the
//! qualifier is carried where it can be acted on rather than on a frame no sink
//! reads as text.
//!
//! **A stream holds its chunks, not a codec state.** This is [`crate::hash`]'s
//! wall and it is answered the same way: a `Core` instance's slots hold values
//! Novis already holds ([`crate::instance`]), a `flate2` or brotli coder is a
//! native object with no Novis spelling, and an instance has no destructor to
//! free one with. So `add` retains its argument into an array slot and `finish`
//! runs the backend once over the concatenation. PHP's `$flush_mode` therefore
//! has no spelling here, and that is a property of this shape rather than an
//! omission: every one of its constants means *emit what you have now*, and
//! nothing is emitted before `finish`.
//!
//! **The bound is the stream's, applied once over the whole of it.** A
//! decompressor resolves [`Bound`] when it is opened — the ask against the
//! operator's ceiling, exactly as [`nvs_core_compress_decompress`] does — keeps
//! the two resolved numbers in its own slots, and `finish` measures the total
//! output against `min(total input × ratio, bytes)`. A bound charged per `add`
//! would not be a bound: ten chunks would each be given the whole ceiling, so a
//! stream would decompress ten times what one call may
//! (`rule:core-classes/decompression-bound`).
//!
//! **What a stream spends** (`rule:programs/memory-priority`): one reference per
//! chunk `add` was handed, held until `finish` — no copy, since a retained
//! `NvsStr` is the caller's own buffer — plus, for the length of `finish`, one
//! concatenation of all of them, which is the input a second time. So a program
//! that streams to keep its footprint flat does not get that here: the cost is
//! the total fed, charged to the request's `[limits] memory` and released at
//! `finish` or with the request. That is memory footprint spent to buy
//! simplicity, and it is observably `deflate_add`/`inflate_add` either way,
//! which is what keeps the choice cheap to reverse — when a runtime tag owns a
//! native object with a release hook, these slots become that object and no
//! written program changes.

use std::cell::Cell;
use std::io::Read;

use nvs_runtime::budget::{ByteWriter, affords, affords_growth};
use nvs_runtime::{Ctx, Fault, NvsArray, NvsStr, ObjHeader, OwnedValue, ThrownClass, Value};

use crate::registry::{
    CaseDoc, ClassDoc, Const, CoreClass, CoreEnum, CoreMethod, CoreTy, EnumDoc, ErrorDoc,
    MethodDoc, ParamDoc, Qual, TextOrigin,
};

// ============================================================================
// Registration — this class's rows, its enum, and where its symbols live
// ============================================================================

/// `Core\Compress`'s fully-qualified name, written once so the registry row and
/// every message quoting it cannot drift apart.
pub(crate) const NAME: &str = r"Core\Compress";

/// `Core\Compress::Codec`'s fully-qualified name, for [`CODEC`] and for the parameter
/// that takes one.
pub(crate) const CODEC_NAME: &str = r"Core\Compress::Codec";

/// The format a `Core\Compress` member reads or writes.
///
/// **Five cases and not four**, because the migration table's `gzencode`,
/// `gzcompress` and `gzdeflate` rows name three distinct byte formats over one
/// deflate stream: a gzip header, a zlib header, and no header. A class
/// carrying "deflate" once would have to pick which of the last two it meant
/// and leave the other unwritable, which is how PHP ended up with three
/// function names for one algorithm.
///
/// The integers are each case's own constant, per [`CoreEnum::cases`], and they
/// are ABI: [`codec_of`] reads them back out of an argument slot, so a case is
/// appended and never inserted.
pub(crate) const CODEC: CoreEnum = CoreEnum {
    name: CODEC_NAME,
    cases: &[
        ("Gzip", 0),
        ("Zlib", 1),
        ("Deflate", 2),
        ("Brotli", 3),
        ("Zstd", 4),
    ],
    doc: Some(&CODEC_DOC),
};

/// [`CODEC`]'s reference card — `rule:core-api/reference-card`.
const CODEC_DOC: EnumDoc = EnumDoc {
    short: "The format a `Core\\Compress` method reads or writes. The first three are one \
            deflate stream under three different headers. The last two are the other two \
            `Content-Encoding` formats in use.",
    cases: &[
        CaseDoc {
            name: "Gzip",
            desc: "RFC 1952: a deflate stream under a gzip header. This is \
                   `Content-Encoding: gzip`.",
        },
        CaseDoc {
            name: "Zlib",
            desc: "RFC 1950: the same stream under a zlib header. In HTTP, this is what \
                   `Content-Encoding: deflate` means.",
        },
        CaseDoc {
            name: "Deflate",
            desc: "RFC 1951: the stream with no header at all.",
        },
        CaseDoc {
            name: "Brotli",
            desc: "RFC 7932, `Content-Encoding: br`.",
        },
        CaseDoc {
            name: "Zstd",
            desc: "RFC 8878, `Content-Encoding: zstd`.",
        },
    ],
};

/// `bytes|string` — what `$compressor->add` takes, and the two arms
/// [`nvs_core_compress_compress`] reads where they are, for [`crate::hash`]'s
/// reason: a `string` is valid UTF-8 and therefore already a valid byte
/// sequence, so one reader covers both tags without copying.
///
/// `decompress` deliberately does **not** take the `string` arm. Its subject is a
/// compressed frame, which is never text, and admitting `string` there would
/// invite a program to hand it a `string` it had already lost the octets of.
///
/// Both spellings are [`Qual::Contagious`], which is the honest classification
/// on both members: compressing changes the octets' shape and nothing about
/// where they came from, so a `tainted` input answers a `tainted` frame
/// (`rule:security/taint-propagation`).
const DATA: &[CoreTy] = &[
    CoreTy::Blob(Qual::Contagious),
    CoreTy::Text(Qual::Contagious),
];

/// A source of bytes, as both whole-buffer members take it
/// (`rule:core-api/a-member-takes-the-source-the-program-holds`). Each arm is
/// [`Qual::Contagious`] for [`DATA`]'s reason, so a part, a body stream or a
/// walk of tainted chunks gives a `tainted` result, and a file a plain one.
const SOURCE: CoreTy = CoreTy::Alias(
    r"Core\Bytes::Source",
    &CoreTy::Union(&[
        CoreTy::Blob(Qual::Contagious),
        CoreTy::Instance(crate::io::FILE_NAME),
        CoreTy::Instance(crate::request::PART_NAME),
        CoreTy::Instance(crate::request::BODY_STREAM_NAME),
    ]),
);

/// A walk of chunks, which both whole-buffer members read forward.
const CHUNKS: CoreTy = CoreTy::Alias(
    r"Core\Bytes::Chunks",
    &CoreTy::Iterated(&CoreTy::TaintedBytes),
);

/// What `compress` takes: a `string` stays an arm beside every source.
const COMPRESS_DATA: &[CoreTy] = &[SOURCE, CoreTy::Text(Qual::Contagious), CHUNKS];

/// What `decompress` takes.
const DECOMPRESS_DATA: &[CoreTy] = &[SOURCE, CHUNKS];

/// `Core\Compress`'s class card — `rule:core-api/reference-card`.
const CARD: ClassDoc = ClassDoc {
    short: "Compresses and decompresses data in a format you choose from `Core\\Compress::Codec`, such as \
            gzip. Decompression always has a size limit, so a small input cannot fill the \
            server's memory.",
};

/// `Core\Compress\Compressor`'s class card — `rule:core-api/reference-card`.
const COMPRESSOR_CARD: ClassDoc = ClassDoc {
    short: "Compresses data that arrives in pieces. You add each piece, and `finish` returns the \
            compressed data.",
};

/// `Core\Compress\Decompressor`'s class card — `rule:core-api/reference-card`.
const DECOMPRESSOR_CARD: ClassDoc = ClassDoc {
    short: "Decompresses data that arrives in pieces. The whole result has a size limit, so a \
            small input cannot fill the server's memory.",
};

/// `Core\Compress`'s registry rows — the whole-buffer pair.
///
/// The codec class, ranked beside `Core\Html`. Tier 0 for a reason that is
/// not the other three's: `rule:core-classes/decompression-bound`'s bound is
/// policy, and a policy a program can decline is not one — see
/// [`crate::compress`].
// rank: 1090
pub(crate) const CLASS: CoreClass = CoreClass {
    properties: &[],
    name: NAME,
    doc: Some(&CARD),
    methods: &[
        CoreMethod {
            name: "compress",
            names: &["data", "codec", "level"],
            params: &[
                CoreTy::Union(COMPRESS_DATA),
                CoreTy::Enum(CODEC_NAME),
                CoreTy::Nullable(&CoreTy::Uint),
            ],
            defaults: &[Const::Null],
            return_ty: CoreTy::Bytes,
            text: TextOrigin::Derived,
            symbol: "nvs_core_compress_compress",
            doc: Some(&COMPRESS_DOC),
        },
        CoreMethod {
            name: "decompress",
            names: &["data", "codec", "maxBytes", "maxRatio"],
            params: &[
                CoreTy::Union(DECOMPRESS_DATA),
                CoreTy::Enum(CODEC_NAME),
                CoreTy::Uint,
                CoreTy::Uint,
            ],
            defaults: &[
                Const::Uint(DEFAULT_MAX_BYTES),
                Const::Uint(DEFAULT_MAX_RATIO),
            ],
            return_ty: CoreTy::Bytes,
            text: TextOrigin::Derived,
            symbol: "nvs_core_compress_decompress",
            doc: Some(&DECOMPRESS_DOC),
        },
        CoreMethod {
            name: "compressor",
            names: &["codec", "level"],
            params: &[CoreTy::Enum(CODEC_NAME), CoreTy::Nullable(&CoreTy::Uint)],
            defaults: &[Const::Null],
            return_ty: CoreTy::Instance(COMPRESSOR_NAME),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_compress_compressor",
            doc: Some(&COMPRESSOR_DOC),
        },
        CoreMethod {
            name: "decompressor",
            names: &["codec", "maxBytes", "maxRatio"],
            params: &[CoreTy::Enum(CODEC_NAME), CoreTy::Uint, CoreTy::Uint],
            defaults: &[
                Const::Uint(DEFAULT_MAX_BYTES),
                Const::Uint(DEFAULT_MAX_RATIO),
            ],
            return_ty: CoreTy::Instance(DECOMPRESSOR_NAME),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_compress_decompressor",
            doc: Some(&DECOMPRESSOR_DOC),
        },
    ],
    instance: &[],
    slots: &[],
    constants: &[],
};

/// `Core\Compress::compress`'s reference card — `rule:core-api/reference-card`.
const COMPRESS_DOC: MethodDoc = MethodDoc {
    short: "Compresses `$data` in the format `$codec`. The format is a case of \
            `Core\\Compress::Codec`.",
    params: &[
        ParamDoc {
            name: "data",
            desc: "The data to compress: `bytes`, a `string`, an open `Core\\IO\\File`, an \
                   uploaded file, the request body, or the pieces of a loop. A `string` is read \
                   as its UTF-8 bytes.",
            shape: &[],
        },
        ParamDoc {
            name: "codec",
            desc: "The format to write. Use `Core\\Compress::Codec::Gzip` when you send the result \
                   over a network.",
            shape: &[],
        },
        LEVEL_PARAM,
    ],
    ret: "The compressed data, as `bytes`. There is no size limit on the output. Compressed \
          data is never much larger than the input.",
    errors: &[LEVEL_ERROR],
};

/// The `$level` parameter of `compress` and `compressor`, written once for both
/// cards — `rule:core-classes/a-compression-level-is-the-codec-s-own-number`.
const LEVEL_PARAM: ParamDoc = ParamDoc {
    name: "level",
    desc: "The compression level, as the codec's own tools number it. `Gzip`, `Zlib` and \
           `Deflate` take `0` to `9`, as in `gzip -9`. `Brotli` takes `0` to `11`. `Zstd` takes \
           `1`. A higher level makes smaller output and takes longer. `null` uses the default: \
           `6` for `Gzip`, `Zlib` and `Deflate`, `5` for `Brotli` and `1` for `Zstd`.",
    shape: &[],
};

/// The error a level outside its codec's range throws, for both cards.
const LEVEL_ERROR: ErrorDoc = ErrorDoc {
    error: "RuntimeError",
    desc: "`$level` is outside the range of `$codec`. The message names the range.",
};

/// `Core\Compress::decompress`'s reference card — `rule:core-api/reference-card`.
const DECOMPRESS_DOC: MethodDoc = MethodDoc {
    short: "Decompresses `$data` from the format `$codec`. **The output has a size limit that \
            cannot be switched off.**",
    params: &[
        ParamDoc {
            name: "data",
            desc: "The compressed data: `bytes`, an open `Core\\IO\\File`, an uploaded file, the \
                   request body, or the pieces of a loop. If `$data` is `tainted`, the result is \
                   `tainted` too. Decompressing does not make data safe to use. A source that is \
                   not `bytes` is checked against `$maxRatio` while it is read, so a small upload \
                   that would decompress to a lot stops early.",
            shape: &[],
        },
        ParamDoc {
            name: "codec",
            desc: "The format `$data` is in. The method does not detect the format. Data in \
                   another format throws an error.",
            shape: &[],
        },
        ParamDoc {
            name: "maxBytes",
            desc: "The most output this call produces, in bytes. It can be lower than \
                   `[limits] max_decompressed`, but not higher. `0` means zero bytes. It does \
                   not mean no limit.",
            shape: &[],
        },
        ParamDoc {
            name: "maxRatio",
            desc: "The most bytes of output for each byte of input. This is the second part of \
                   the size limit. A compression bomb is small data that decompresses to a huge \
                   size. With a limit in bytes alone, a small request can still reach that limit.",
            shape: &[],
        },
    ],
    ret: "The decompressed bytes. The result is never cut short. If the output would go over \
          either limit, the method throws an error and returns no partial result.",
    errors: &[ErrorDoc {
        error: "ParseError",
        desc: "`$data` is not valid data in the format `$codec`, or the output would go over \
               either limit. It is never an `IOError`. A hostile archive and a full disk are \
               different problems.",
    }],
};

/// `Core\Compress::compressor`'s reference card — `rule:core-api/reference-card`.
const COMPRESSOR_DOC: MethodDoc = MethodDoc {
    short: "Starts a compression in the format `$codec` that you feed in parts. It returns a \
            `Core\\Compress\\Compressor`. Call `add` to add data and `finish` to get the result.",
    params: &[
        ParamDoc {
            name: "codec",
            desc: "The format to write, any `Core\\Compress::Codec` case. All data you add is \
                   written in this one format.",
            shape: &[],
        },
        LEVEL_PARAM,
    ],
    ret: "A new, open stream with no data in it yet. `finish` compresses at the level you give \
          here.",
    errors: &[LEVEL_ERROR],
};

/// `Core\Compress::decompressor`'s reference card — `rule:core-api/reference-card`.
const DECOMPRESSOR_DOC: MethodDoc = MethodDoc {
    short: "Starts a decompression from the format `$codec` that you feed in parts. It returns a \
            `Core\\Compress\\Decompressor`. Call `add` to add data and `finish` to get the \
            result. **It has the same size limit as `decompress`, which cannot be switched \
            off.**",
    params: &[
        ParamDoc {
            name: "codec",
            desc: "The format the parts are in. The method does not detect the format. Data in \
                   another format throws an error.",
            shape: &[],
        },
        ParamDoc {
            name: "maxBytes",
            desc: "The most output the whole stream produces, in bytes. It is checked against \
                   `[limits] max_decompressed` when the stream starts. The limit counts all parts \
                   together. It is not a limit for each `add`.",
            shape: &[],
        },
        ParamDoc {
            name: "maxRatio",
            desc: "The most bytes of output for each byte added to the stream. This is the second \
                   part of the size limit. It is measured against all the data that `add` received.",
            shape: &[],
        },
    ],
    ret: "A new, open stream with no data in it yet. It has the size limit it is checked against.",
    errors: &[],
};

/// [`COMPRESSOR`]'s name, written once — see [`NAME`].
pub(crate) const COMPRESSOR_NAME: &str = r"Core\Compress\Compressor";

/// The incremental compressing half — `deflate_init` and `deflate_add`.
///
/// Four slots and two members. `codec` is the [`CODEC`] case the stream was
/// opened with, as the integer the enum already is; `chunks` is every buffer
/// `add` has been handed, in order; `open` is `false` once `finish` has
/// answered; `level` is the level `finish` compresses at, resolved when the
/// stream was opened. This module's own docs say why the state is the chunks rather than
/// a coder, why this is a class of its own beside [`DECOMPRESSOR`], and what
/// either one spends.
///
/// The incremental pair, beside the class whose two openers answer them.
/// Two classes rather than one because an instance carries no qualifier:
/// `rule:security/tainted-sources` makes the decompressing half's `finish`
/// answer `tainted bytes` and the compressing half's answer `bytes`, which
/// one class would have to collapse — [`crate::compress`] is the argument.
// rank: 1100
pub(crate) const COMPRESSOR: CoreClass = CoreClass {
    properties: &[],
    name: COMPRESSOR_NAME,
    doc: Some(&COMPRESSOR_CARD),
    methods: &[],
    instance: &[
        CoreMethod {
            name: "add",
            names: &["data"],
            params: &[CoreTy::Union(DATA)],
            defaults: &[],
            return_ty: CoreTy::Void,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_compress_compressor_add",
            doc: Some(&COMPRESSOR_ADD_DOC),
        },
        CoreMethod {
            name: "finish",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Bytes,
            text: TextOrigin::Derived,
            symbol: "nvs_core_compress_compressor_finish",
            doc: Some(&COMPRESSOR_FINISH_DOC),
        },
    ],
    slots: &["codec", "chunks", "open", "level"],
    constants: &[],
};

/// `$compressor->add`'s reference card — `rule:core-api/reference-card`.
const COMPRESSOR_ADD_DOC: MethodDoc = MethodDoc {
    short: "Adds `$data` to the stream. `finish` compresses all parts in the order they were \
            added.",
    params: &[ParamDoc {
        name: "data",
        desc: "The next bytes. A `string` is read as its UTF-8 bytes.",
        shape: &[],
    }],
    ret: "Nothing. `finish` returns all the compressed data at once.",
    errors: &[ErrorDoc {
        error: "RuntimeError",
        desc: "The stream is already finished. Its result is complete, so start a new stream.",
    }],
};

/// `$compressor->finish`'s reference card — `rule:core-api/reference-card`.
const COMPRESSOR_FINISH_DOC: MethodDoc = MethodDoc {
    short: "Closes the stream and returns the compressed form of all the data that `add` \
            received. The bytes are the same as when you join all the parts and pass them to \
            `Core\\Compress::compress`.",
    params: &[],
    ret: "The compressed data, as `bytes`. After the call, the stream is finished and its parts \
          are freed. The result is not `tainted` (data from outside your program), because `add` \
          does not accept a `tainted` value.",
    errors: &[ErrorDoc {
        error: "RuntimeError",
        desc: "The stream is already finished. A second `finish` throws this error and returns \
               nothing.",
    }],
};

/// [`DECOMPRESSOR`]'s name, written once — see [`NAME`].
pub(crate) const DECOMPRESSOR_NAME: &str = r"Core\Compress\Decompressor";

/// The incremental decompressing half — `inflate_init` and `inflate_add`.
///
/// [`COMPRESSOR`]'s first three slots and two more: `maxBytes` and `maxRatio` are the
/// [`Bound`] this stream was opened under, already resolved against the
/// operator's ceiling, so `finish` measures the whole stream against the numbers
/// the opening fixed and no later configuration read can raise them.
// rank: 1110
pub(crate) const DECOMPRESSOR: CoreClass = CoreClass {
    properties: &[],
    name: DECOMPRESSOR_NAME,
    doc: Some(&DECOMPRESSOR_CARD),
    methods: &[],
    instance: &[
        CoreMethod {
            name: "add",
            names: &["data"],
            params: &[CoreTy::Blob(Qual::Contagious)],
            defaults: &[],
            return_ty: CoreTy::Void,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_compress_decompressor_add",
            doc: Some(&DECOMPRESSOR_ADD_DOC),
        },
        CoreMethod {
            name: "finish",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::TaintedBytes,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_compress_decompressor_finish",
            doc: Some(&DECOMPRESSOR_FINISH_DOC),
        },
    ],
    slots: &["codec", "chunks", "open", "maxBytes", "maxRatio"],
    constants: &[],
};

/// `$decompressor->add`'s reference card — `rule:core-api/reference-card`.
const DECOMPRESSOR_ADD_DOC: MethodDoc = MethodDoc {
    short: "Adds `$data` to the stream. `finish` decompresses all parts in the order they were \
            added, with the size limit the stream started with.",
    params: &[ParamDoc {
        name: "data",
        desc: "The next bytes of the compressed data. Nothing is decompressed yet, so this call \
               never throws a size error. `finish` checks the size limit for the whole stream.",
        shape: &[],
    }],
    ret: "Nothing. The size limit counts the whole stream, not each call.",
    errors: &[ErrorDoc {
        error: "RuntimeError",
        desc: "The stream is already finished. Its data cannot change, so start a new stream.",
    }],
};

/// `$decompressor->finish`'s reference card — `rule:core-api/reference-card`. The result is
/// `tainted` as `rule:security/tainted-sources` reads every other source of untrusted octets.
const DECOMPRESSOR_FINISH_DOC: MethodDoc = MethodDoc {
    short: "Closes the stream and returns all the data that `add` received, decompressed. The \
            result is the same bytes `Core\\Compress::decompress` returns for all the parts \
            joined, with the same size limit.",
    params: &[],
    ret: "The decompressed data as `tainted bytes`. The result is never cut short. After the \
          call, the stream is finished and its parts are freed. The bytes are `tainted` because \
          they come from input the program does not control.",
    errors: &[
        ErrorDoc {
            error: "ParseError",
            desc: "The parts are not valid data in the stream's format, or the output would go \
                   over either limit the stream started with. The limit counts all parts together.",
        },
        ErrorDoc {
            error: "RuntimeError",
            desc: "The stream is already finished. This is also true after a `finish` that threw \
                   an error.",
        },
    ],
};

/// The address of one of *this* module's symbols, or `None` for a symbol that
/// belongs to another domain. See [`crate::address_of`].
pub(crate) fn address(symbol: &str) -> Option<nvs_runtime::Entry> {
    Some(nvs_runtime::Entry::borrowed(match symbol {
        "nvs_core_compress_compress" => nvs_core_compress_compress::ENTRY,
        "nvs_core_compress_decompress" => nvs_core_compress_decompress::ENTRY,
        "nvs_core_compress_compressor" => nvs_core_compress_compressor::ENTRY,
        "nvs_core_compress_decompressor" => nvs_core_compress_decompressor::ENTRY,
        "nvs_core_compress_compressor_add" => nvs_core_compress_compressor_add::ENTRY,
        "nvs_core_compress_compressor_finish" => nvs_core_compress_compressor_finish::ENTRY,
        "nvs_core_compress_decompressor_add" => nvs_core_compress_decompressor_add::ENTRY,
        "nvs_core_compress_decompressor_finish" => nvs_core_compress_decompressor_finish::ENTRY,
        _ => return None,
    }))
}

// ============================================================================
// The bound
// ============================================================================

/// The output ceiling a call gets when it names none, and the value
/// `[limits] max_decompressed` itself defaults to — 64 MiB.
///
/// Large enough that no honest document reaches it and small enough that a
/// request holding one is still a request the machine can serve. The parameter
/// default and the configured ceiling are the same number on purpose: an
/// operator who has said nothing has said "the shipped bound", and one who has
/// written a smaller one has lowered every call that did not already ask for
/// less.
pub(crate) const DEFAULT_MAX_BYTES: u64 = nvs_config::defaults::LIMITS_MAX_DECOMPRESSED;

/// The output-per-input ceiling a call gets when it names none, and the value
/// `[limits] max_decompression_ratio` itself defaults to.
///
/// 1000:1 passes every corpus a text document compresses to and stops the
/// class of input this bound exists for: the published zip bombs run from
/// 10^4:1 into 10^9:1, because they are built out of one repeated byte and a
/// real document is not.
pub(crate) const DEFAULT_MAX_RATIO: u64 = nvs_config::defaults::LIMITS_MAX_DECOMPRESSION_RATIO;

/// `[limits] max_decompressed`, the byte half of the ceiling a call may lower
/// and may not raise.
const BYTES_KEY: &str = "max_decompressed";

/// `[limits] max_decompression_ratio`, the ratio half.
const RATIO_KEY: &str = "max_decompression_ratio";

/// `[limits] max_decompressed_streamed`, the byte ceiling of a decode whose
/// output is never held.
const STREAMED_BYTES_KEY: &str = "max_decompressed_streamed";

/// The streamed ceiling when the configuration states none.
pub(crate) const DEFAULT_MAX_STREAMED_BYTES: u64 =
    nvs_config::defaults::LIMITS_MAX_DECOMPRESSED_STREAMED;

/// What one `decompress` call may produce — the two numbers together, because
/// neither is a bound on its own.
///
/// A byte ceiling alone lets a 64 KiB request produce 64 MiB, which is the
/// amplification a bomb is for; a ratio alone lets a large upload produce a
/// proportionally large output with no absolute stop
/// (`rule:core-classes/decompression-bound`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Bound {
    /// The most output, in octets.
    pub(crate) bytes: u64,
    /// The most output per octet of input.
    pub(crate) ratio: u64,
}

impl Bound {
    /// The operator's ceiling: `[limits] max_decompressed` and
    /// `[limits] max_decompression_ratio`, each falling back to its shipped
    /// default.
    ///
    /// **`false` does not turn either off.** `rule:config/set-changes-only-listed-keys`
    /// spells "no ceiling" that way for the limits a request may raise; this is
    /// not one of those, so an unbounded value reads as the shipped default and
    /// there is no configuration that removes the bound. A malformed value
    /// reads the same way, for the reason `Ctx`'s own readers answer their
    /// defaults: the file was parsed and refused once already, at the boundary
    /// that could name the line.
    pub(crate) fn ceiling(ctx: &Ctx) -> Self {
        Self {
            bytes: configured(ctx, BYTES_KEY, nvs_config::Unit::Bytes, DEFAULT_MAX_BYTES),
            ratio: configured(ctx, RATIO_KEY, nvs_config::Unit::Count, DEFAULT_MAX_RATIO),
        }
    }

    /// The operator's ceiling for a *streamed* decode, whose output is handed on
    /// a block at a time and never held: `[limits] max_decompressed_streamed`,
    /// never below [`Bound::ceiling`]'s bytes, and the same ratio.
    ///
    /// **Never below the held ceiling** (`rule:core-classes/decompression-bound`).
    /// An operator who raised `max_decompressed` has already accepted that much
    /// output from one call, and a streamed call that throws where a held one
    /// would not is a surprise with no safety in it. `false` and a malformed
    /// value read as the shipped default, for [`Bound::ceiling`]'s reason.
    pub(crate) fn streamed_ceiling(ctx: &Ctx) -> Self {
        let held = Self::ceiling(ctx);
        let streamed = configured(
            ctx,
            STREAMED_BYTES_KEY,
            nvs_config::Unit::Bytes,
            DEFAULT_MAX_STREAMED_BYTES,
        );
        Self {
            bytes: streamed.max(held.bytes),
            ratio: held.ratio,
        }
    }

    /// What a call asking for `asked` actually gets: the smaller of the two on
    /// each axis, independently.
    ///
    /// One direction only, which is the whole rule. Lowering is the caller's to
    /// do — a program that knows its input is a 4 KiB configuration file should
    /// say so — and raising is nobody's, because a ceiling a call can lift is a
    /// ceiling an attacker-shaped call can lift.
    pub(crate) fn within(self, asked: Self) -> Self {
        Self {
            bytes: asked.bytes.min(self.bytes),
            ratio: asked.ratio.min(self.ratio),
        }
    }

    /// The output ceiling for an input of `input` octets — the two numbers
    /// resolved into the one comparison a decode makes.
    pub(crate) fn output_ceiling(self, input: usize) -> u64 {
        let by_ratio = u64::try_from(input)
            .unwrap_or(u64::MAX)
            .saturating_mul(self.ratio);
        by_ratio.min(self.bytes)
    }
}

/// The operator's bound as `(max_decompressed, max_decompression_ratio)`, for
/// the extension host to clamp a component's call to: the same
/// [`Bound::ceiling`] this module's own decodes run under.
pub fn decompression_ceiling(ctx: &Ctx) -> (u64, u64) {
    let bound = Bound::ceiling(ctx);
    (bound.bytes, bound.ratio)
}

/// The operator's streamed bound as `(bytes, ratio)`, for the extension host to
/// clamp a component's streamed parts to: [`Bound::streamed_ceiling`], the
/// same one `Core\Zip::stream` and `extract` run under.
pub fn streamed_decompression_ceiling(ctx: &Ctx) -> (u64, u64) {
    let bound = Bound::streamed_ceiling(ctx);
    (bound.bytes, bound.ratio)
}

/// One `[limits]` directive as a quantity of `unit`, or `fallback` where the
/// configuration does not state a usable one.
///
/// The parse is `nvs_config::Quantity`'s and never this module's, so `"32M"`
/// means here what it means everywhere else
/// (`rule:config/ini-set-is-core-config-set`).
fn configured(ctx: &Ctx, key: &str, unit: nvs_config::Unit, fallback: u64) -> u64 {
    let Some(written) = ctx.config().and_then(|config| config.get(key)) else {
        return fallback;
    };
    let setting = nvs_config::Setting::Text(written);
    match nvs_config::Quantity::parse(key, unit, &setting) {
        Ok(nvs_config::Quantity::Bytes(value) | nvs_config::Quantity::Count(value)) => value,
        _ => fallback,
    }
}

// ============================================================================
// Reading arguments
// ============================================================================

/// One case of [`CODEC`], decoded from the integer an argument slot carries.
///
/// A Rust mirror of the source-visible enum rather than a reuse of it, for
/// [`crate::hash`]'s reason: [`CODEC`] is what the checker reads and this is
/// what dispatch matches on, and [`codec_of`] is the one place they are tied
/// together.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Codec {
    /// RFC 1952 — deflate under a gzip header.
    Gzip,
    /// RFC 1950 — deflate under a zlib header.
    Zlib,
    /// RFC 1951 — deflate with no header.
    Deflate,
    /// RFC 7932 — brotli.
    Brotli,
    /// RFC 8878 — zstandard.
    Zstd,
}

impl Codec {
    /// The case's name as source spells it, for a diagnostic that has to say
    /// which format refused.
    fn spelled(self) -> &'static str {
        match self {
            Self::Gzip => "Gzip",
            Self::Zlib => "Zlib",
            Self::Deflate => "Deflate",
            Self::Brotli => "Brotli",
            Self::Zstd => "Zstd",
        }
    }

    /// The lowest and highest level the case takes, as its own tools number
    /// them — `rule:core-classes/a-compression-level-is-the-codec-s-own-number`.
    ///
    /// Zstd's range is `1` alone because `ruzstd` implements only `Fastest`;
    /// when it implements more, this row grows and no call changes.
    pub(crate) const fn levels(self) -> (u32, u32) {
        match self {
            Self::Gzip | Self::Zlib | Self::Deflate => (0, 9),
            Self::Brotli => (0, 11),
            Self::Zstd => (1, 1),
        }
    }

    /// The level a call that names none runs at: the level each encoder ran
    /// at before the parameter existed, so such a call writes the same bytes.
    pub(crate) const fn default_level(self) -> u32 {
        match self {
            Self::Gzip | Self::Zlib | Self::Deflate => 6,
            Self::Brotli => 5,
            Self::Zstd => 1,
        }
    }

    /// `asked` checked against [`Codec::levels`], with `None` as
    /// [`Codec::default_level`].
    ///
    /// # Errors
    ///
    /// A `RuntimeError` naming the codec and its range for a level outside it.
    /// A clamp would give the program a level it did not ask for.
    pub(crate) fn level(self, asked: Option<u64>, member: &str) -> Result<u32, Fault> {
        let Some(asked) = asked else {
            return Ok(self.default_level());
        };
        let (low, high) = self.levels();
        match u32::try_from(asked) {
            Ok(level) if (low..=high).contains(&level) => Ok(level),
            _ => {
                let range = if low == high {
                    format!("takes only level {low}")
                } else {
                    format!("takes a level from {low} to {high}")
                };
                Err(Fault::thrown(format!(
                    "{member}: `Core\\Compress::Codec::{}` {range}, and {asked} is outside it",
                    self.spelled()
                )))
            }
        }
    }
}

/// The `?uint $level` in slot `index` as [`Codec::level`] resolves it.
///
/// # Errors
///
/// [`Codec::level`]'s, and a [`Fault::fatal`] for a slot that is neither
/// `null` nor a `uint`, unreachable from source where the parameter's type is
/// `?uint`.
fn level_of(args: &[Value], index: usize, codec: Codec, member: &str) -> Result<u32, Fault> {
    if args[index].tag() == Some(nvs_runtime::Tag::Null) {
        return codec.level(None, member);
    }
    let asked = args[index].as_uint().ok_or_else(|| {
        Fault::fatal(format!(
            "{member} expected a `?uint` for `$level`, got tag {}",
            args[index].tag_byte()
        ))
    })?;
    codec.level(Some(asked), member)
}

/// [`CODEC`]'s ordinal `raw` as a [`Codec`], or `None` for an integer no case
/// carries.
fn case_of(raw: Option<i64>) -> Option<Codec> {
    match raw? {
        0 => Some(Codec::Gzip),
        1 => Some(Codec::Zlib),
        2 => Some(Codec::Deflate),
        3 => Some(Codec::Brotli),
        4 => Some(Codec::Zstd),
        _ => None,
    }
}

/// The `Core\Compress::Codec` in slot `index`.
///
/// # Errors
///
/// A [`Fault::fatal`] for a slot carrying something no case names — unreachable
/// from source, where the parameter's type is the enum.
fn codec_of(args: &[Value], index: usize, member: &str) -> Result<Codec, Fault> {
    // unreachable from source: the parameter is `CoreTy::Enum(CODEC_NAME)`, so
    // anything that is not a `Core\Compress::Codec` case is `E0401: expected
    // 'Core\Compress::Codec', found …` before the call runs.
    case_of(args[index].as_int()).ok_or_else(|| {
        Fault::fatal(format!(
            "Core\\Compress::{member} expected a `Core\\Compress::Codec` case, got tag {} value {:?}",
            args[index].tag_byte(),
            args[index].as_int()
        ))
    })
}

/// The `bytes|string` in slot `index` as octets — see [`DATA`].
///
/// `class` is spelled out rather than assumed, because the streams' `add` reads
/// its chunk through here and a message naming the wrong class is a message a
/// reader cannot grep for.
fn data_of<'a>(
    args: &'a [Value],
    index: usize,
    class: &str,
    member: &str,
) -> Result<&'a [u8], Fault> {
    // unreachable from source: every row declares `bytes` or `bytes|string` in
    // this slot, so a third tag is `E0401` at the call site.
    args[index]
        .as_bytes()
        .or_else(|| args[index].as_str_bytes())
        .ok_or_else(|| {
            Fault::fatal(format!(
                "{class}::{member} expected a `bytes` or a `string`, got tag {}",
                args[index].tag_byte()
            ))
        })
}

/// The `uint` in slot `index`, for [`codec_of`]'s reason.
fn uint_of(args: &[Value], index: usize, member: &str, position: &str) -> Result<u64, Fault> {
    // unreachable from source: the two bound parameters are `CoreTy::Uint`, so
    // a negative or non-integer argument is `E0401` and an omitted one is the
    // row's own `Const::Uint` default rather than an absent slot.
    args[index].as_uint().ok_or_else(|| {
        Fault::fatal(format!(
            "Core\\Compress::{member} expected a `uint` for {position}, got tag {}",
            args[index].tag_byte()
        ))
    })
}

// ============================================================================
// The codecs
// ============================================================================

/// `data` compressed under `codec`, with no request to poll: the tests' form
/// of [`compress_polled`].
#[cfg(test)]
pub(crate) fn compress_to(codec: Codec, data: &[u8]) -> Result<Vec<u8>, Fault> {
    encode(
        codec,
        codec.default_level(),
        Polled::new(data, None),
        "Core\\Compress::compress()",
    )
}

/// `data` compressed under `codec` at `level`, polling the request's deadline
/// every [`POLL_EVERY`] octets of input. A passed deadline is the CPU or
/// wall-time `FATAL`, naming `member`. `level` is one [`Codec::level`]
/// resolved.
///
/// Every backend here is driven whole rather than incrementally, for a
/// `bytes` or `string` argument: the input is already a value the request
/// holds, so there is no window to stream over that would hold less. Any other
/// source goes through [`encode_source`] instead.
pub(crate) fn compress_polled(
    ctx: &Ctx,
    codec: Codec,
    level: u32,
    data: &[u8],
    member: &str,
) -> Result<Vec<u8>, Fault> {
    let out = encode(codec, level, Polled::new(data, Some(ctx)), member)?;
    nvs_runtime::poll_deadline(ctx, member)?;
    Ok(out)
}

/// The most octets one read through a [`Polled`] reader passes, so the
/// deadline is polled at least once per this many.
///
/// 256 KiB is under a millisecond of work for every codec here, so a call
/// stops within about a millisecond of the deadline. Cost: one relaxed load
/// per read, and a read is at most 256 KiB.
const POLL_EVERY: usize = 256 << 10;

/// A reader that polls the request's deadline before each read it passes on.
///
/// A passed deadline reads as the end of the input, never as an error,
/// because the zstd encoder panics on a failed read. So the caller checks
/// the deadline once more after the codec returns, and that check gives the
/// `FATAL`. With no context it is the reader it wraps.
struct Polled<'a, R> {
    inner: R,
    ctx: Option<&'a Ctx>,
}

impl<'a, R: Read> Polled<'a, R> {
    fn new(inner: R, ctx: Option<&'a Ctx>) -> Self {
        Self { inner, ctx }
    }
}

impl<R: Read> Read for Polled<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let Some(ctx) = self.ctx else {
            return self.inner.read(buf);
        };
        if ctx.deadline_expired() {
            return Ok(0);
        }
        let want = buf.len().min(POLL_EVERY);
        self.inner.read(&mut buf[..want])
    }
}

/// The brotli encoder's window, as a power of two: 4 MiB at every level.
const BROTLI_WINDOW: u32 = 22;

/// The first room [`filled`] takes for an output it has no estimate of.
const FIRST_ROOM: usize = 8 << 10;

/// The memory limit's `FATAL` for an output that `member`'s request cannot
/// afford.
fn over_memory(member: &str) -> Fault {
    Fault::fatal(format!(
        "{member}: the output does not fit in the request's memory limit"
    ))
}

/// Everything `codec` gives, up to `stop` octets, in a buffer that starts with
/// room for `first`.
///
/// Each room is asked of the memory limit before it is taken, and a read never
/// takes more than the room that is there, so the output stops at the limit
/// while it grows. Cost: one compare per doubling of the buffer.
///
/// # Errors
///
/// What `failed` makes of a failed read, and the memory limit's `FATAL`.
fn filled(
    mut codec: impl Read,
    first: usize,
    stop: usize,
    member: &str,
    failed: impl Fn(&std::io::Error) -> Fault,
) -> Result<Vec<u8>, Fault> {
    let mut out: Vec<u8> = Vec::new();
    let mut room = first.max(FIRST_ROOM).min(stop);
    while out.len() < stop {
        if !affords(room) {
            return Err(over_memory(member));
        }
        out.reserve_exact(room - out.len());
        let free = room - out.len();
        // `take` ends the read at the room, so `read_to_end` never grows it.
        let read = codec
            .by_ref()
            .take(free as u64)
            .read_to_end(&mut out)
            .map_err(|why| failed(&why))?;
        if read < free {
            break;
        }
        room = room.saturating_mul(2).min(stop);
    }
    Ok(out)
}

/// The output of an encoder that writes, which asks the memory limit before
/// each growth.
///
/// The zstd encoder panics on a failed write. So a refused output is freed,
/// later writes are ignored, and `over` tells [`Until`] to end the input.
struct Sink<'a> {
    out: Vec<u8>,
    over: &'a Cell<bool>,
}

impl std::io::Write for Sink<'_> {
    fn write(&mut self, octets: &[u8]) -> std::io::Result<usize> {
        if !self.over.get() {
            if affords_growth(self.out.len(), self.out.capacity(), octets.len(), 1) {
                self.out.extend_from_slice(octets);
            } else {
                self.over.set(true);
                self.out = Vec::new();
            }
        }
        Ok(octets.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// A reader that ends once its [`Sink`] was refused.
struct Until<'a, R> {
    inner: R,
    over: &'a Cell<bool>,
}

impl<R: Read> Read for Until<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.over.get() {
            return Ok(0);
        }
        self.inner.read(buf)
    }
}

/// The encoders behind [`compress_polled`], over `data`, at `level`.
///
/// `level` is one [`Codec::level`] resolved, so it is inside the case's range.
/// Brotli's window is 22 bits at every level, so a level moves the encoder's
/// work and never the window a decoder must hold.
///
/// The output asks the memory limit before it grows, because a source read
/// forward may be longer than what the request can hold.
fn encode<R: Read>(codec: Codec, level: u32, data: R, member: &str) -> Result<Vec<u8>, Fault> {
    let deflate = flate2::Compression::new(level);
    // unreachable from source, and not because a diagnostic gets there first:
    // these encoders read from a source that ends where it fails, so neither
    // side has a failure mode. A `fatal` rather than a throw for that reason —
    // a compressor failing is a defect here, not a property of the caller's
    // data.
    let failed = |why: &std::io::Error| {
        Fault::fatal(format!(
            "{member} could not write a `Core\\Compress::Codec::{}` frame: {why}",
            codec.spelled()
        ))
    };
    let all = usize::MAX;
    match codec {
        Codec::Gzip => {
            let encoder = flate2::read::GzEncoder::new(data, deflate);
            filled(encoder, 0, all, member, failed)
        }
        Codec::Zlib => {
            let encoder = flate2::read::ZlibEncoder::new(data, deflate);
            filled(encoder, 0, all, member, failed)
        }
        Codec::Deflate => {
            let encoder = flate2::read::DeflateEncoder::new(data, deflate);
            filled(encoder, 0, all, member, failed)
        }
        Codec::Brotli => {
            let encoder = brotli::CompressorReader::new(data, 4096, level, BROTLI_WINDOW);
            filled(encoder, 0, all, member, failed)
        }
        Codec::Zstd => {
            let over = Cell::new(false);
            let mut sink = Sink {
                out: Vec::new(),
                over: &over,
            };
            let source = Until {
                inner: data,
                over: &over,
            };
            // `1` is the only level the range lets through, and it is `Fastest`.
            let fastest = ruzstd::encoding::CompressionLevel::Fastest;
            ruzstd::encoding::compress(source, &mut sink, fastest);
            if over.get() {
                return Err(over_memory(member));
            }
            Ok(sink.out)
        }
    }
}

/// `out` as the `bytes` a member returns. The copy is asked of the memory
/// limit first, because `out` is there until it is made.
///
/// # Errors
///
/// The memory limit's `FATAL`.
fn answered(out: &[u8], member: &str) -> Result<Value, Fault> {
    nvs_runtime::affordable(Some(out.len()), member)?;
    Ok(Value::bytes(NvsStr::new(out)))
}

/// The largest decoding window a `Core\Compress::Codec::Zstd` frame may ask for.
///
/// A bound the output ceiling cannot stand in for. A zstd frame names its
/// window in its header and the decoder holds that much memory before it reads
/// a block, so six octets of header are enough to ask this process for a
/// hundred megabytes — which is what the backend allows by default — and a
/// frame that then decompresses to nothing never reaches [`Bound`] at all. 8
/// MiB is the window every real encoder stays under at every level, and the
/// ceiling RFC 9659 sets for the `zstd` content coding.
const ZSTD_WINDOW: u64 = 8 << 20;

/// `data` decompressed under `codec`, refusing rather than truncating at
/// `bound` — `rule:core-classes/decompression-bound`.
///
/// The ceiling is applied *during* the decode and not after it: each decoder is
/// a `Read`, and the read stops one octet past what the bound allows, so a bomb
/// costs the ceiling and never the frame's declared size. Reading that one
/// extra octet is what tells a document that exactly fills the bound from one
/// that passes it. The output also asks the memory limit before it grows, and
/// ends with that limit's `FATAL` where it does not fit ([`filled`]).
///
/// `member` is what a refusal names. This is not `Core\Compress`'s decode
/// alone — a compressed HTTP reply is decoded here too, under the same bound —
/// and a program told to lower `$maxBytes` on a member it never called cannot
/// act on the message.
pub(crate) fn decompress_within(
    codec: Codec,
    data: &[u8],
    bound: Bound,
    member: &str,
) -> Result<Vec<u8>, Fault> {
    decode(codec, data, bound, member, None)
}

/// [`decompress_within`] for a member that holds the request: the decoder
/// polls the request's deadline every [`POLL_EVERY`] octets of output, and a
/// passed deadline is the CPU or wall-time `FATAL`, naming `member`.
pub(crate) fn decompress_polled(
    ctx: &Ctx,
    codec: Codec,
    data: &[u8],
    bound: Bound,
    member: &str,
) -> Result<Vec<u8>, Fault> {
    let out = decode(codec, data, bound, member, Some(ctx));
    nvs_runtime::poll_deadline(ctx, member)?;
    out
}

/// The decoders behind [`decompress_within`] and [`decompress_polled`].
fn decode(
    codec: Codec,
    data: &[u8],
    bound: Bound,
    member: &str,
    ctx: Option<&Ctx>,
) -> Result<Vec<u8>, Fault> {
    let ceiling = bound.output_ceiling(data.len());
    let stop = usize::try_from(ceiling.saturating_add(1)).unwrap_or(usize::MAX);
    // Room for four times the input, which holds most decoded text in one
    // allocation. The ceiling caps it, so a frame never gets more room than the
    // bound allows it to fill. **What it spends:** at most that room, unused,
    // for the length of the call.
    let hint = usize::try_from(ceiling)
        .unwrap_or(usize::MAX)
        .min(data.len().saturating_mul(4));
    let failed = |why: &std::io::Error| malformed(codec, &why.to_string(), member);
    let out = match codec {
        Codec::Gzip => {
            let decoder = Polled::new(flate2::read::GzDecoder::new(data), ctx);
            filled(decoder, hint, stop, member, failed)
        }
        Codec::Zlib => {
            let decoder = Polled::new(flate2::read::ZlibDecoder::new(data), ctx);
            filled(decoder, hint, stop, member, failed)
        }
        Codec::Deflate => {
            let decoder = Polled::new(flate2::read::DeflateDecoder::new(data), ctx);
            filled(decoder, hint, stop, member, failed)
        }
        Codec::Brotli => {
            let decoder = Polled::new(brotli::Decompressor::new(data, 4096), ctx);
            filled(decoder, hint, stop, member, failed)
        }
        Codec::Zstd => {
            match ruzstd::decoding::StreamingDecoder::new_with_max_window_size(data, ZSTD_WINDOW) {
                Ok(decoder) => filled(Polled::new(decoder, ctx), hint, stop, member, failed),
                Err(ruzstd::decoding::errors::FrameDecoderError::WindowSizeTooBig {
                    requested,
                    ..
                }) => Err(over_window(requested, member)),
                Err(why) => Err(malformed(codec, &why.to_string(), member)),
            }
        }
    }?;
    if out.len() as u64 > ceiling {
        return Err(over_bound(codec, data.len(), bound, ceiling, member));
    }
    Ok(out)
}

/// The output a decode of a source may give before its first input is
/// measured against the ratio.
///
/// A source that is not a `bytes` value has no length until it is read, so its
/// decode is bounded by the input read so far: at most that input times the
/// ratio, plus this floor. A codec reads its input ahead of its output, so the
/// floor covers only the first output of a frame whose start compresses far
/// better than the rest. 64 KiB is two DEFLATE windows. **What it spends:** at
/// most 64 KiB of output past the ratio, per call, until the next chunk is read.
const RUNNING_FLOOR: u64 = 64 << 10;

/// The size of each read a running decode takes from its codec.
const RUNNING_PIECE: usize = 64 << 10;

/// `source` decompressed under `codec`, bounded while it runs by the input
/// read so far (`rule:core-classes/decompression-bound`), and at the end by
/// the whole input, as [`decode`] bounds a `bytes` value.
///
/// # Errors
///
/// [`decode`]'s, and what the source throws, which is preferred to the
/// codec's message for the input it cut short.
fn decode_source(
    ctx: &mut Ctx,
    source: Value,
    codec: Codec,
    bound: Bound,
    member: &'static str,
) -> Result<Vec<u8>, Fault> {
    let mut reader = crate::byte_source::Reader::open(ctx, source, member)?;
    let consumed = reader.counter();
    let out = match codec {
        Codec::Gzip => drain_running(
            flate2::read::GzDecoder::new(&mut reader),
            &consumed,
            codec,
            bound,
            member,
        ),
        Codec::Zlib => drain_running(
            flate2::read::ZlibDecoder::new(&mut reader),
            &consumed,
            codec,
            bound,
            member,
        ),
        Codec::Deflate => drain_running(
            flate2::read::DeflateDecoder::new(&mut reader),
            &consumed,
            codec,
            bound,
            member,
        ),
        Codec::Brotli => drain_running(
            brotli::Decompressor::new(&mut reader, 4096),
            &consumed,
            codec,
            bound,
            member,
        ),
        Codec::Zstd => {
            match ruzstd::decoding::StreamingDecoder::new_with_max_window_size(
                &mut reader,
                ZSTD_WINDOW,
            ) {
                Ok(decoder) => drain_running(decoder, &consumed, codec, bound, member),
                Err(ruzstd::decoding::errors::FrameDecoderError::WindowSizeTooBig {
                    requested,
                    ..
                }) => Err(over_window(requested, member)),
                Err(why) => Err(malformed(codec, &why.to_string(), member)),
            }
        }
    };
    reader.close()?;
    nvs_runtime::poll_deadline(ctx, member)?;
    out
}

/// Reads `decoder` to its end, with the output checked after each read
/// against the input `consumed` so far, and at the end against all of it. Each
/// growth of the output is asked of the memory limit first.
fn drain_running<R: Read>(
    mut decoder: R,
    consumed: &Cell<u64>,
    codec: Codec,
    bound: Bound,
    member: &str,
) -> Result<Vec<u8>, Fault> {
    let mut out = Vec::new();
    let mut piece = vec![0_u8; RUNNING_PIECE];
    loop {
        let read = decoder
            .read(&mut piece)
            .map_err(|why| malformed(codec, &why.to_string(), member))?;
        if read == 0 {
            break;
        }
        let input = consumed.get();
        let allowed = input
            .saturating_mul(bound.ratio)
            .saturating_add(RUNNING_FLOOR)
            .min(bound.bytes);
        if out.len() as u64 + read as u64 > allowed {
            let input = usize::try_from(input).unwrap_or(usize::MAX);
            return Err(over_bound(codec, input, bound, allowed, member));
        }
        if !affords_growth(out.len(), out.capacity(), read, 1) {
            return Err(over_memory(member));
        }
        out.extend_from_slice(&piece[..read]);
    }
    let input = usize::try_from(consumed.get()).unwrap_or(usize::MAX);
    let ceiling = bound.output_ceiling(input);
    if out.len() as u64 > ceiling {
        return Err(over_bound(codec, input, bound, ceiling, member));
    }
    Ok(out)
}

/// `source` compressed under `codec`, read forward one chunk at a time.
///
/// # Errors
///
/// What the source throws, and the request's deadline.
fn encode_source(
    ctx: &mut Ctx,
    source: Value,
    codec: Codec,
    level: u32,
    member: &'static str,
) -> Result<Vec<u8>, Fault> {
    let mut reader = crate::byte_source::Reader::open(ctx, source, member)?;
    let out = encode(codec, level, &mut reader, member);
    reader.close()?;
    nvs_runtime::poll_deadline(ctx, member)?;
    out
}

/// The refusal for a frame that is not what its codec case says it is.
///
/// A `ParseError` for `Core\Json::decode`'s reason — input did not match a
/// format this code declared — and specifically **not** an `IOError`, so a
/// caller cannot confuse a hostile input with a failing disk.
fn malformed(codec: Codec, why: &str, member: &str) -> Fault {
    Fault::thrown_as(
        ThrownClass::Parse,
        format!(
            "{member}: not a well-formed `Core\\Compress::Codec::{}` frame: {why}",
            codec.spelled()
        ),
    )
}

/// The refusal for a frame whose output passes the bound.
///
/// It names which half stopped it and what the other half was, because the
/// first question a caller asks is whether to raise their own argument or ask
/// the operator about `[limits]` — and only one of those two is ever the
/// answer.
fn over_bound(codec: Codec, input: usize, bound: Bound, ceiling: u64, member: &str) -> Fault {
    let half = if ceiling == bound.bytes {
        format!("the limit of {} bytes", bound.bytes)
    } else {
        format!("{} times its {input} bytes of input", bound.ratio)
    };
    Fault::thrown_as(
        ThrownClass::Parse,
        format!(
            "{member}: a `Core\\Compress::Codec::{}` frame decompresses to more than {half}, so \
             it is not read. A call can lower the limit with `$maxBytes` or `$maxRatio`. It cannot \
             raise it past `[limits] max_decompressed` and `[limits] max_decompression_ratio`.",
            codec.spelled()
        ),
    )
}

/// The refusal for a zstd frame asking for a window past [`ZSTD_WINDOW`].
///
/// A `ParseError` for [`malformed`]'s reason — it is a statement about the
/// input and not about this machine — and it names both numbers, because the
/// only thing a caller can do about it is know that the frame was built for a
/// decoder with more room than this one offers.
fn over_window(requested: u64, member: &str) -> Fault {
    Fault::thrown_as(
        ThrownClass::Parse,
        format!(
            "{member}: the `Core\\Compress::Codec::Zstd` frame needs a decoding window of \
             {requested} bytes, and the largest window is {ZSTD_WINDOW} bytes. The frame is not \
             read, and the window is never allocated."
        ),
    )
}

/// One coding undone as its octets arrive, for a body that is not all here yet.
///
/// [`decompress_within`] is a slice in and a `Vec` out, which is the shape a
/// buffered body has and a streamed one never will: the reader feeding this is
/// still waiting on a socket. Each backend's decoder is already a `Read`, so
/// what this adds is a source that blocks, a decode step bounded by the
/// caller's buffer rather than by the frame, and the window cap that bounds a
/// streamed decode in place of an output ceiling.
///
/// **What it spends:** one decoding window, released with the reader — 32 KiB
/// for the three DEFLATE framings, which is that format's window; at most
/// [`ZSTD_WINDOW`] for zstd; and 16 MiB for brotli, which is that format's
/// largest window with the large-window extension off, as it is here. There is
/// no total-output ceiling and there cannot be one: a stream has no total, and
/// what bounds it instead is the `idle` and `maximumDuration` of the socket it
/// arrives on (`rule:http-server/a-streamed-reply-is-bounded-by-idle-and-a-lifetime`).
pub(crate) struct Decoder {
    /// Which coding, for what a refusal names.
    codec: Codec,
    /// The member the call was made from, as [`decompress_within`]'s `member`.
    member: String,
    /// The decode, and the source until there is one.
    state: State,
}

/// A decoder is built at its first read rather than when it is asked for,
/// because a zstd one reads the frame header as it is constructed and that
/// header is on the socket with the rest of the body. Building all of them
/// that way is one shape rather than one per backend, and it keeps the head of
/// a streamed reply free of a wait for the body's first octets.
enum State {
    /// The source, with nothing read off it yet.
    Waiting(Option<Box<dyn Read>>),
    /// The decoder, reading.
    Running(Box<dyn Read>),
}

impl Decoder {
    /// A decode of `codec` over `source`, which `member` names in a refusal.
    pub(crate) fn over(codec: Codec, source: Box<dyn Read>, member: &str) -> Self {
        Self {
            codec,
            member: member.to_owned(),
            state: State::Waiting(Some(source)),
        }
    }

    /// What a refusal from this decode names.
    pub(crate) fn member(&self) -> &str {
        &self.member
    }

    /// The next decoded octets, at most `out.len()` of them, with `0` for the
    /// end of the frame.
    ///
    /// # Errors
    ///
    /// A `ParseError` for a frame that is not what its coding says it is, and
    /// for a zstd frame whose window passes [`ZSTD_WINDOW`]. A refusal the
    /// source itself raised arrives as one of those too, flattened by whatever
    /// the backend wrapped it in, so a caller that has a truer one kept
    /// elsewhere should prefer it.
    pub(crate) fn pull_into(&mut self, out: &mut [u8]) -> Result<usize, Fault> {
        let waiting = match &mut self.state {
            State::Waiting(source) => source.take(),
            State::Running(_) => None,
        };
        if let Some(source) = waiting {
            self.state = State::Running(built(self.codec, source, &self.member)?);
        }
        let State::Running(decoder) = &mut self.state else {
            // The one path that leaves a taken source behind is a frame
            // refused at its header, and a reader that has been refused is
            // over — so this is a caller reading past its own refusal.
            return Err(malformed(
                self.codec,
                "a frame already refused is not read again",
                &self.member,
            ));
        };
        decoder
            .read(out)
            .map_err(|why| malformed(self.codec, &why.to_string(), &self.member))
    }
}

/// The backend decoder for `codec`, reading `source`.
///
/// Every window this process will hold for one decode is decided here:
/// DEFLATE's is 32 KiB by the format, brotli's is 16 MiB by the same, and
/// zstd's is the only one a frame gets to ask for, which is why it is the only
/// one with a number beside it ([`ZSTD_WINDOW`]).
fn built(codec: Codec, source: Box<dyn Read>, member: &str) -> Result<Box<dyn Read>, Fault> {
    Ok(match codec {
        Codec::Gzip => Box::new(flate2::read::GzDecoder::new(source)),
        Codec::Zlib => Box::new(flate2::read::ZlibDecoder::new(source)),
        Codec::Deflate => Box::new(flate2::read::DeflateDecoder::new(source)),
        Codec::Brotli => Box::new(brotli::Decompressor::new(source, 4096)),
        Codec::Zstd => {
            match ruzstd::decoding::StreamingDecoder::new_with_max_window_size(source, ZSTD_WINDOW)
            {
                Ok(decoder) => Box::new(decoder),
                Err(ruzstd::decoding::errors::FrameDecoderError::WindowSizeTooBig {
                    requested,
                    ..
                }) => return Err(over_window(requested, member)),
                Err(why) => return Err(malformed(codec, &why.to_string(), member)),
            }
        }
    })
}

// ============================================================================
// The members
// ============================================================================

nvs_runtime::nvs_helper! {
    /// `Core\Compress::compress(Core\Bytes::Source|string|Core\Bytes::Chunks $data, Codec $codec,
    /// ?uint $level = null): bytes` — a file, a part, a body stream or chunks
    /// read forward one chunk at a time — replacing `gzencode`, `gzcompress`,
    /// `gzdeflate` and `zlib_encode`.
    ///
    /// Total for every input and every case: a compressor's output is bounded
    /// by its input, so there is nothing here for a bound to be about. The one
    /// throw is a level outside the codec's range, judged before the source is
    /// opened.
    fn nvs_core_compress_compress(ctx, args: [3]) {
        let codec = codec_of(args, 1, "compress")?;
        let member = "Core\\Compress::compress()";
        let level = level_of(args, 2, codec, member)?;
        // `bytes` and a `string` are compressed where they are.
        let out = match args[0].as_bytes().or_else(|| args[0].as_str_bytes()) {
            Some(data) => compress_polled(ctx, codec, level, data, member)?,
            None => encode_source(ctx, args[0], codec, level, member)?,
        };
        answered(&out, member)
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Compress::decompress(Core\Bytes::Source|Core\Bytes::Chunks $data, Codec $codec,
    /// uint $maxBytes = 67108864, uint $maxRatio = 1000): bytes` — replacing `gzdecode`, `gzuncompress`,
    /// `gzinflate` and `zlib_decode`, and their optional-and-unlimited
    /// `$max_length` with a bound that is neither.
    ///
    /// The two bound arguments are **asks**, not settings: what the decode runs
    /// under is [`Bound::within`], the smaller of the ask and what the operator
    /// configured, on each axis independently. A call therefore never has to be
    /// trusted, and a context that was never configured is bounded by the
    /// shipped defaults rather than by nothing.
    fn nvs_core_compress_decompress(ctx, args: [4]) {
        let codec = codec_of(args, 1, "decompress")?;
        let asked = Bound {
            bytes: uint_of(args, 2, "decompress", "`$maxBytes`")?,
            ratio: uint_of(args, 3, "decompress", "`$maxRatio`")?,
        };
        let bound = Bound::ceiling(ctx).within(asked);
        let member = "Core\\Compress::decompress()";
        // A `bytes` value has its length, so it is bounded by all of it at
        // once. Every other source is bounded by what it has given so far.
        let out = match args[0].as_bytes() {
            Some(data) => decompress_polled(ctx, codec, data, bound, member)?,
            None => decode_source(ctx, args[0], codec, bound, member)?,
        };
        answered(&out, member)
    }
}

// ============================================================================
// The streams — the incremental form
// ============================================================================

/// Either stream class's `codec` slot, by index.
const CODEC_SLOT: usize = 0;

/// Either stream class's `chunks` slot, by index.
const CHUNKS_SLOT: usize = 1;

/// Either stream class's `open` slot, by index.
const OPEN_SLOT: usize = 2;

/// [`COMPRESSOR`]'s `level` slot, by index.
const LEVEL_SLOT: usize = 3;

/// The level in a compressor's `level` slot, checked again against `codec`.
///
/// # Errors
///
/// A [`Fault::fatal`] for a slot holding anything but a level of `codec`:
/// `compressor` is this slot's only writer, and it writes a level it resolved.
fn level_slot(receiver: *mut ObjHeader, codec: Codec) -> Result<u32, Fault> {
    let held = crate::instance::slot(receiver, LEVEL_SLOT).as_uint();
    let (low, high) = codec.levels();
    held.and_then(|level| u32::try_from(level).ok())
        .filter(|level| (low..=high).contains(level))
        .ok_or_else(|| {
            Fault::fatal(format!(
                "{COMPRESSOR_NAME}::finish found no level of `Core\\Compress::Codec::{}` in its \
                 `level` slot",
                codec.spelled()
            ))
        })
}

/// [`DECOMPRESSOR`]'s `maxBytes` slot, by index.
const MAX_BYTES_SLOT: usize = 3;

/// [`DECOMPRESSOR`]'s `maxRatio` slot, by index.
const MAX_RATIO_SLOT: usize = 4;

/// The receiver of one of a stream's two members, with the codec it was opened
/// under read back out of it.
///
/// The two are decoded together because neither member has anything to do
/// without both, and because reading the `codec` slot is where a receiver that
/// is not one of that class's shows up.
///
/// # Errors
///
/// A [`Fault::fatal`] for a receiver that is no object or whose `codec` slot
/// holds no [`CODEC`] ordinal — compiled code can produce neither — and a
/// [`Fault::thrown`] for a stream a `finish` has already closed, which is the
/// one of the three a program causes.
fn open_stream(
    value: Value,
    class: &'static CoreClass,
    member: &str,
) -> Result<(*mut ObjHeader, Codec), Fault> {
    let receiver = crate::instance::receiver(value, class, member)?;
    // unreachable from source: `compressor` and `decompressor` are the only
    // writers of this slot, and each decodes the ordinal before it writes it,
    // so an integer no `Core\Compress::Codec` case carries cannot be in one.
    let codec = case_of(crate::instance::slot(receiver, CODEC_SLOT).as_int()).ok_or_else(|| {
        Fault::fatal(format!(
            "{}::{member} received a stream whose `codec` slot is not one `Core\\Compress` wrote",
            class.name
        ))
    })?;
    if crate::instance::slot(receiver, OPEN_SLOT).as_bool() != Some(true) {
        return Err(Fault::thrown(format!(
            "{}::{member}(): this stream is finished — a frame is whole once it has been \
             answered, so open a new stream with Core\\Compress rather than reusing this one",
            class.name
        )));
    }
    Ok((receiver, codec))
}

/// One chunk retained into a stream's `chunks` slot.
///
/// **Retains its argument rather than copying it**, which is [`crate::hash`]'s
/// reading and its reason: the buffer is immutable-until-copied, so holding a
/// reference to the caller's own is both the cheap answer and the correct one.
fn add_chunk(args: &[Value], class: &'static CoreClass, member: &str) -> Result<Value, Fault> {
    let (receiver, _) = open_stream(args[0], class, member)?;
    // Read before the retain, so a tag that reached here leaves the stream
    // exactly as it found it.
    let _ = data_of(args, 1, class.name, member)?;
    crate::identity_store::edit(receiver, CHUNKS_SLOT, class, member, |chunks| {
        // The chunk array takes a reference of its own; the argument's belongs
        // to the caller.
        #[expect(
            unsafe_code,
            reason = "the argument is live for the length of the call"
        )]
        let chunk = unsafe { OwnedValue::retained(args[1]) };
        chunks.append(chunk.into_raw());
    })?;
    Ok(Value::null())
}

/// Every chunk `add` retained, concatenated in the order it was handed them.
///
/// **What it spends:** the concatenation, so a `finish` holds the total fed
/// twice — which is why [`close`] runs on the result of this rather than after
/// the backend, releasing the chunks before a codec allocates anything.
///
/// One chunk retained many times is copied once per time, so the copy is
/// written through a [`ByteWriter`], which asks the request's budget whenever
/// it grows. `None` is a growth the budget refused: the breach is recorded,
/// and the request's next poll stops it.
///
/// # Errors
///
/// A [`Fault::fatal`] for a `chunks` slot holding anything but the array `add`
/// writes, which is this crate disagreeing with itself.
fn concatenated(
    receiver: *mut ObjHeader,
    class: &'static CoreClass,
    member: &str,
) -> Result<Option<Vec<u8>>, Fault> {
    let mut data = ByteWriter::new();
    let chunks = crate::identity_store::borrow(receiver, CHUNKS_SLOT, class, member)?;
    let mut from = 0_usize;
    while let Some(slot) = chunks.next_slot(from) {
        let held = chunks
            .value_at(slot)
            .expect("next_slot only names live entries");
        // unreachable from source: `add` is the only writer of this slot and
        // its one parameter is `bytes` or `bytes|string`, so a chunk carries
        // `Tag::Bytes` or `Tag::Str` and the pair below answers for both.
        let octets = held
            .as_bytes()
            .or_else(|| held.as_str_bytes())
            .ok_or_else(|| {
                Fault::fatal(format!(
                    "{}::{member} found tag {} among its chunks, which only `add` writes",
                    class.name,
                    held.tag_byte()
                ))
            })?;
        data.put(octets);
        if data.stopped().is_some() {
            break;
        }
        from = slot + 1;
    }
    Ok(data.finish().ok())
}

/// Closes `receiver` and releases the chunks it was holding.
///
/// Called before the backend runs rather than after it, so a `finish` that
/// refuses leaves a closed stream holding nothing: a refused frame is over, and
/// the octets that produced it are not worth holding for a second attempt that
/// would be refused the same way.
fn close(receiver: *mut ObjHeader) {
    crate::instance::set_slot(receiver, OPEN_SLOT, Value::bool(false));
    crate::identity_store::replace(receiver, CHUNKS_SLOT);
}

/// One of [`DECOMPRESSOR`]'s two bound slots, as the number the opening
/// resolved and wrote there.
///
/// # Errors
///
/// A [`Fault::fatal`] for a slot holding anything but a `uint`, which is this
/// crate disagreeing with itself.
fn bound_slot(receiver: *mut ObjHeader, slot: usize, member: &str) -> Result<u64, Fault> {
    // unreachable from source: `decompressor` is the only writer of either
    // slot, and writes a `uint` it has already read out of an argument.
    crate::instance::slot(receiver, slot)
        .as_uint()
        .ok_or_else(|| {
            Fault::fatal(format!(
                "{DECOMPRESSOR_NAME}::{member} expected a `uint` in its `{}` slot",
                DECOMPRESSOR.slots[slot]
            ))
        })
}

nvs_runtime::nvs_helper! {
    /// `Core\Compress::compressor(Codec $codec, ?uint $level = null): Compress\Compressor` —
    /// replacing `deflate_init`, and the whole of PHP's deflate context.
    ///
    /// Takes the same `Core\Compress::Codec` and level [`nvs_core_compress_compress`]
    /// does, and fixes both for the stream's life: a frame is one format, so
    /// there is nothing a later `add` could choose.
    fn nvs_core_compress_compressor(_ctx, args: [2]) {
        // The ordinal rather than the decoded case, since a slot holds values
        // Novis holds — but decoded first, so a bad one is refused here rather
        // than at whichever `add` happens to read it back. The level is
        // resolved here too, so an out-of-range one throws at the opening and
        // the slot holds the number `finish` runs at.
        let codec = codec_of(args, 0, "compressor")?;
        let level = level_of(args, 1, codec, "Core\\Compress::compressor()")?;
        Ok(crate::instance::build(
            &COMPRESSOR,
            [
                args[0],
                Value::array(NvsArray::new()),
                Value::bool(true),
                Value::uint(u64::from(level)),
            ],
        ))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Compress::decompressor(Codec $codec, uint $maxBytes = 67108864,
    /// uint $maxRatio = 1000): Compress\Decompressor` — replacing
    /// `inflate_init`, under the bound that cannot be switched off.
    ///
    /// **The bound is resolved here and stored resolved.** The two arguments are
    /// asks, as [`nvs_core_compress_decompress`]'s are, so what lands in the
    /// slots is [`Bound::within`]'s answer — the smaller of the ask and the
    /// operator's ceiling on each axis. Resolving at the opening rather than at
    /// `finish` is what makes the number the stream was opened under the number
    /// it is measured against, whatever the request does to its configuration in
    /// between.
    fn nvs_core_compress_decompressor(ctx, args: [3]) {
        let _ = codec_of(args, 0, "decompressor")?;
        let asked = Bound {
            bytes: uint_of(args, 1, "decompressor", "`$maxBytes`")?,
            ratio: uint_of(args, 2, "decompressor", "`$maxRatio`")?,
        };
        let bound = Bound::ceiling(ctx).within(asked);
        Ok(crate::instance::build(
            &DECOMPRESSOR,
            [
                args[0],
                Value::array(NvsArray::new()),
                Value::bool(true),
                Value::uint(bound.bytes),
                Value::uint(bound.ratio),
            ],
        ))
    }
}

nvs_runtime::nvs_helper! {
    /// `$compressor->add(bytes|string $data): void` — replacing `deflate_add`.
    fn nvs_core_compress_compressor_add(_ctx, args: [2]) {
        add_chunk(args, &COMPRESSOR, "add")
    }
}

nvs_runtime::nvs_helper! {
    /// `$compressor->finish(): bytes` — replacing the `ZLIB_FINISH` call every
    /// `deflate_add` sequence ends with, and answering the same octets
    /// [`nvs_core_compress_compress`] would over the concatenation.
    fn nvs_core_compress_compressor_finish(ctx, args: [1]) {
        let (receiver, codec) = open_stream(args[0], &COMPRESSOR, "finish")?;
        let level = level_slot(receiver, codec)?;
        let data = concatenated(receiver, &COMPRESSOR, "finish")?;
        close(receiver);
        let Some(data) = data else {
            return Ok(Value::bytes(NvsStr::new(b"")));
        };
        let member = "Core\\Compress\\Compressor::finish()";
        answered(&compress_polled(ctx, codec, level, &data, member)?, member)
    }
}

nvs_runtime::nvs_helper! {
    /// `$decompressor->add(bytes $data): void` — replacing `inflate_add`.
    fn nvs_core_compress_decompressor_add(_ctx, args: [2]) {
        add_chunk(args, &DECOMPRESSOR, "add")
    }
}

nvs_runtime::nvs_helper! {
    /// `$decompressor->finish(): tainted bytes` — the whole stream decoded
    /// under the whole stream's bound.
    ///
    /// One [`decompress_within`] over the concatenation, which is what makes the
    /// bound the stream's: the ratio half is measured against everything `add`
    /// was handed and the byte half against one ceiling, so feeding a frame in
    /// ten chunks buys exactly what feeding it in one does.
    fn nvs_core_compress_decompressor_finish(ctx, args: [1]) {
        let (receiver, codec) = open_stream(args[0], &DECOMPRESSOR, "finish")?;
        let bound = Bound {
            bytes: bound_slot(receiver, MAX_BYTES_SLOT, "finish")?,
            ratio: bound_slot(receiver, MAX_RATIO_SLOT, "finish")?,
        };
        let data = concatenated(receiver, &DECOMPRESSOR, "finish")?;
        close(receiver);
        let Some(data) = data else {
            return Ok(Value::bytes(NvsStr::new(b"")));
        };
        let member = "Core\\Compress\\Decompressor::finish()";
        answered(&decompress_polled(ctx, codec, &data, bound, member)?, member)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every case of [`CODEC`], as the Rust mirror — the roster these tests
    /// sweep, so a case added to one and not the other fails to compile here.
    const EVERY: [Codec; 5] = [
        Codec::Gzip,
        Codec::Zlib,
        Codec::Deflate,
        Codec::Brotli,
        Codec::Zstd,
    ];

    /// A bound roomy enough not to be the subject of a test that is about
    /// something else.
    const ROOMY: Bound = Bound {
        bytes: 1 << 20,
        ratio: 1 << 20,
    };

    /// A refusal's message, asserting on the way past that it is a
    /// `ParseError` — the goal's "a refusal is a diagnostic and never a failed
    /// I/O error", which every case below gets for free by reading its message
    /// through here.
    fn refusal(fault: &Fault) -> String {
        match fault {
            Fault::Thrown(ThrownClass::Parse, message) => message.to_string(),
            Fault::Thrown(class, message) => {
                panic!("a bound refusal is a `ParseError`, not {class:?}: {message}")
            }
            _ => panic!("a bound refusal is a throw a program can catch"),
        }
    }

    /// What these cases decode as, since every refusal names the member it is
    /// answering.
    const MEMBER: &str = "Core\\Compress::decompress()";

    /// A zstd frame's window is memory its header asks for and the decoder
    /// holds before it reads a block, so [`Bound`] never sees it — which is
    /// why [`ZSTD_WINDOW`] is a second number and why this case is written on
    /// a frame that has no blocks at all.
    ///
    /// Six octets are a whole header: the magic, a descriptor naming neither a
    /// content size nor a dictionary, and a window descriptor whose exponent
    /// of 14 asks for 16 MiB.
    #[test]
    fn a_zstd_frame_whose_window_passes_8_mib_is_refused_before_it_is_allocated() {
        let header = [0x28_u8, 0xB5, 0x2F, 0xFD, 0x00, 0x70];
        let why = refusal(
            &decompress_within(Codec::Zstd, &header, ROOMY, MEMBER)
                .expect_err("a window past the ceiling"),
        );
        assert!(
            why.contains("8388608"),
            "the refusal names the ceiling: {why}"
        );
        assert!(
            why.contains("16777216"),
            "and the window that was asked for: {why}"
        );

        // The ceiling is on the window a frame declares and not on what it
        // decompresses to, so the frames this class writes still round trip.
        // Any payload makes such a frame, and 4 KiB is one.
        let payload = vec![b'Z'; 4 << 10];
        let frame = compress_to(Codec::Zstd, &payload).expect("compresses");
        assert_eq!(
            decompress_within(Codec::Zstd, &frame, ROOMY, MEMBER)
                .expect("a frame under the window"),
            payload
        );
    }

    /// `rule:core-classes/decompression-bound`'s first half: the class is one
    /// API over every case, and each direction is the other's inverse.
    ///
    /// A sweep rather than five assertions, so a codec that answers plausibly
    /// on its own line still fails: the count is asserted, and the payload is
    /// one that every one of the five compresses differently.
    #[test]
    fn gzip_deflate_brotli_and_zstd_each_round_trip() {
        let payload: Vec<u8> = (0..4096_u32).map(|n| (n % 251) as u8).collect();
        let mut round_tripped = 0;
        for codec in EVERY {
            let frame = compress_to(codec, &payload).expect("compresses");
            assert!(
                !frame.is_empty(),
                "{:?} wrote an empty frame",
                codec.spelled()
            );
            let back = decompress_within(codec, &frame, ROOMY, MEMBER).expect("decompresses");
            assert_eq!(back, payload, "{} did not round trip", codec.spelled());
            round_tripped += 1;
        }
        assert_eq!(round_tripped, EVERY.len());
    }

    /// The codec is a closed enum in the *registry*, not a string the caller
    /// might misspell — `Core\Crypto`'s no-cipher-name-as-string on a second
    /// surface.
    ///
    /// Asserted over the rows rather than over a call, because the property is
    /// about what the checker will accept: a `string` parameter anywhere on
    /// this class is the defect, and a member that took one would still pass a
    /// round-trip test. The count it compares against is derived from the rows
    /// themselves, so a member added to the class either names its format
    /// `codec` and takes the enum, or fails here.
    // covers: Core\Compress::Codec
    #[test]
    fn the_codec_is_an_enum_and_there_is_no_name_as_string_spelling() {
        let mut enums = 0;
        for member in CLASS.members() {
            for (index, param) in member.params.iter().enumerate() {
                match param {
                    CoreTy::Enum(name) => {
                        assert_eq!(*name, CODEC_NAME);
                        assert_eq!(
                            member.names[index], "codec",
                            "the enum parameter is the one named `codec`"
                        );
                        enums += 1;
                    }
                    CoreTy::Text(_) | CoreTy::Str => {
                        panic!("`{}::{}` takes a string", CLASS.name, member.name)
                    }
                    _ => {}
                }
            }
        }
        assert_eq!(
            enums,
            CLASS
                .members()
                .filter(|member| member.names.contains(&"codec"))
                .count(),
            "every member naming a format chooses it by enum case"
        );
        assert!(
            CODEC.cases.iter().any(|(name, _)| *name == "Deflate"),
            "raw deflate is a case, so `gzdeflate` has a spelling"
        );
    }

    /// The ratio half refuses, and what it refuses with is the whole output
    /// rather than the prefix it had reached.
    ///
    /// The payload is 4 KiB of one byte, which every codec here takes to well
    /// under a hundred octets, so a ratio of 2 is passed by all five and the
    /// sweep is the assertion.
    #[test]
    fn a_decompression_exceeding_the_ratio_throws_rather_than_truncating() {
        let bomb = vec![b'A'; 4 << 10];
        let mut refused = 0;
        for codec in EVERY {
            let frame = compress_to(codec, &bomb).expect("compresses");
            let bound = Bound {
                bytes: u64::MAX,
                ratio: 2,
            };
            let why = refusal(
                &decompress_within(codec, &frame, bound, MEMBER)
                    .expect_err("a 4 KiB expansion passes a 2:1 ratio"),
            );
            assert!(
                why.contains("decompresses to more than"),
                "the refusal says the output passed the bound: {why}"
            );
            assert!(
                why.contains("times its"),
                "the refusal names the half that stopped it: {why}"
            );
            refused += 1;
        }
        assert_eq!(refused, EVERY.len());
    }

    /// The absolute half refuses on its own, with the ratio wide open — so a
    /// large input cannot buy a proportionally large output. The payload is one
    /// byte past `CEILING`.
    #[test]
    fn a_decompression_exceeding_the_absolute_ceiling_throws_rather_than_truncating() {
        const CEILING: usize = 1024;
        let payload = vec![b'B'; CEILING + 1];
        for codec in EVERY {
            let frame = compress_to(codec, &payload).expect("compresses");
            let bound = Bound {
                bytes: CEILING as u64,
                ratio: u64::MAX,
            };
            let why = refusal(
                &decompress_within(codec, &frame, bound, MEMBER)
                    .expect_err("one byte past the ceiling"),
            );
            assert!(
                why.contains("the limit of 1024 bytes"),
                "the refusal names the ceiling it hit: {why}"
            );

            // The last accepted value beside the first refused one: at exactly
            // the payload's size the same frame decompresses whole, so the
            // refusal above is the bound and not an off-by-one in the decoder.
            let exact = Bound {
                bytes: payload.len() as u64,
                ratio: u64::MAX,
            };
            assert_eq!(
                decompress_within(codec, &frame, exact, MEMBER)
                    .expect("the exact size is accepted"),
                payload
            );
        }
    }

    /// `rule:core-classes/decompression-bound`'s one-way rule, over both axes
    /// at once.
    ///
    /// [`Bound::within`] is the whole enforcement, so it is what the case asks:
    /// an ask below the ceiling is taken, an ask above it is not, and the two
    /// axes are resolved independently rather than by picking the "smaller"
    /// bound as a pair.
    #[test]
    fn a_call_may_lower_the_bound_and_may_not_raise_it_past_the_configured_ceiling() {
        let ceiling = Bound {
            bytes: 1 << 20,
            ratio: 100,
        };

        let lower = ceiling.within(Bound {
            bytes: 4096,
            ratio: 10,
        });
        assert_eq!(
            lower,
            Bound {
                bytes: 4096,
                ratio: 10
            }
        );

        let raised = ceiling.within(Bound {
            bytes: u64::MAX,
            ratio: u64::MAX,
        });
        assert_eq!(raised, ceiling, "an ask above the ceiling is the ceiling");

        let mixed = ceiling.within(Bound {
            bytes: 512,
            ratio: u64::MAX,
        });
        assert_eq!(
            mixed,
            Bound {
                bytes: 512,
                ratio: 100
            },
            "each axis is resolved on its own"
        );

        // And the clamp is what the decode runs under, not advice beside it.
        let frame = compress_to(Codec::Gzip, &vec![b'C'; 8192]).expect("compresses");
        let bound = Bound {
            bytes: 1024,
            ratio: u64::MAX,
        }
        .within(Bound {
            bytes: u64::MAX,
            ratio: u64::MAX,
        });
        decompress_within(Codec::Gzip, &frame, bound, MEMBER).expect_err("the ceiling still holds");
    }

    /// There is no value, in an argument or in `nvs.toml`, that means "no
    /// bound".
    ///
    /// Three spellings a caller might reach for, each asserted to be an
    /// ordinary bound rather than an escape: the largest `uint` is the
    /// configured ceiling, `0` is a bound of zero octets and not a sentinel,
    /// and `[limits] max_decompressed = false` — `rule:config/set-changes-only-listed-keys`'s
    /// spelling of "no ceiling" for the limits a request may raise — reads as
    /// the shipped default here.
    #[test]
    fn there_is_no_spelling_for_an_unbounded_decompression() {
        let frame = compress_to(Codec::Zlib, &vec![b'D'; 16 << 10]).expect("compresses");

        let ceiling = Bound {
            bytes: 4096,
            ratio: 4,
        };
        let widest = ceiling.within(Bound {
            bytes: u64::MAX,
            ratio: u64::MAX,
        });
        decompress_within(Codec::Zlib, &frame, widest, MEMBER)
            .expect_err("`uint`'s maximum is not an escape");

        let zero = Bound { bytes: 0, ratio: 0 };
        decompress_within(Codec::Zlib, &frame, zero, MEMBER).expect_err("zero is a bound of zero");

        let mut ctx = Ctx::buffered();
        ctx.set_config(crate::tests::granting(
            "[limits]\nmax_decompressed = false\nmax_decompression_ratio = false\n",
        ));
        assert_eq!(
            Bound::ceiling(&ctx),
            Bound {
                bytes: DEFAULT_MAX_BYTES,
                ratio: DEFAULT_MAX_RATIO
            },
            "`false` does not remove this ceiling"
        );

        // And a context nobody configured is bounded by the same defaults
        // rather than by nothing.
        assert_eq!(
            Bound::ceiling(&Ctx::buffered()),
            Bound {
                bytes: DEFAULT_MAX_BYTES,
                ratio: DEFAULT_MAX_RATIO
            }
        );
    }

    /// The streamed ceiling reads its own key, reads `false` as its default,
    /// and is never below the held ceiling.
    #[test]
    fn the_streamed_ceiling_is_never_below_the_held_one_and_false_is_its_default() {
        let defaults = Bound {
            bytes: DEFAULT_MAX_STREAMED_BYTES,
            ratio: DEFAULT_MAX_RATIO,
        };
        assert_eq!(Bound::streamed_ceiling(&Ctx::buffered()), defaults);

        let read = |toml: &str| {
            let mut ctx = Ctx::buffered();
            ctx.set_config(crate::tests::granting(toml));
            Bound::streamed_ceiling(&ctx)
        };
        assert_eq!(
            read("[limits]\nmax_decompressed_streamed = false\n"),
            defaults,
            "`false` does not remove the streamed ceiling"
        );
        assert_eq!(
            read("[limits]\nmax_decompressed_streamed = \"2M\"\n").bytes,
            DEFAULT_MAX_BYTES,
            "a streamed ceiling below the held one reads as the held one"
        );
        assert_eq!(
            read("[limits]\nmax_decompressed = \"2G\"\n").bytes,
            2 << 30,
            "a held ceiling above the streamed default raises the streamed one"
        );
        assert_eq!(
            read("[limits]\nmax_decompressed_streamed = \"3G\"\nmax_decompression_ratio = 50\n"),
            Bound {
                bytes: 3 << 30,
                ratio: 50
            },
        );
    }

    /// Releases the references a case made for a call, which the callee
    /// borrows rather than takes.
    fn release(values: Vec<Value>) {
        #[expect(
            unsafe_code,
            reason = "every one of these is a reference this frame made, and \
                      no callee took one"
        )]
        for value in values {
            drop(unsafe { OwnedValue::from_raw(value) });
        }
    }

    /// The member itself, driven the way compiled code drives it: the octets
    /// and the [`CODEC`] ordinal arrive in argument slots, and the frame that
    /// comes back is one `decompress` reads.
    ///
    /// Each row asks twice, once with `bytes` and once with the same octets as
    /// a `string`, because [`DATA`]'s union is only honest if both answer the
    /// same frame. The ordinal is the loop's index rather than a decoded case,
    /// so a row that decoded to a different codec would fail the round trip
    /// that follows it — which is the ABI [`case_of`] is written around.
    // covers: Core\Compress::compress
    #[test]
    fn the_member_writes_one_frame_for_bytes_and_for_the_same_text() {
        let mut ctx = Ctx::buffered();
        let text = "the quick brown fox jumps over the lazy dog\n".repeat(64);
        let payload = text.as_bytes();

        let mut agreed = 0_usize;
        for (ordinal, codec) in EVERY.into_iter().enumerate() {
            let case = Value::int(i64::try_from(ordinal).expect("five cases fit an `i64`"));
            let octets = Value::bytes(NvsStr::new(payload));
            let as_text = Value::text(&text);

            let from_octets = nvs_runtime::call(
                nvs_core_compress_compress::HELPER,
                &mut ctx,
                &[octets, case, Value::null()],
            )
            .expect("a frame answers");
            let from_text = nvs_runtime::call(
                nvs_core_compress_compress::HELPER,
                &mut ctx,
                &[as_text, case, Value::null()],
            )
            .expect("a frame answers");

            let frame = from_octets
                .as_bytes()
                .expect("the member answers `bytes`")
                .to_vec();
            let both_spellings = from_text.as_bytes() == Some(&frame[..]);
            let smaller = frame.len() < payload.len();
            let round_tripped =
                decompress_within(codec, &frame, ROOMY, MEMBER).is_ok_and(|back| back == payload);
            if both_spellings && smaller && round_tripped {
                agreed += 1;
            }

            release(vec![octets, as_text, from_octets, from_text]);
        }
        assert_eq!(
            agreed,
            EVERY.len(),
            "every case writes one frame for both spellings of `$data`"
        );
    }

    /// The member itself, on both sides of the bound it cannot be asked to
    /// drop.
    ///
    /// Every case is swept twice: an honest frame under the defaults the
    /// registry row carries, which answers the octets that went in, and the
    /// same frame with the two asks at `1`, which refuses. The second half is
    /// what makes the first one mean anything — a member that ignored its two
    /// arguments would pass the round trip alone.
    // covers: Core\Compress::decompress
    #[test]
    fn the_member_answers_an_honest_frame_and_refuses_one_past_the_ask() {
        let mut ctx = Ctx::buffered();
        // English text rather than one repeated byte: a buffer of one byte
        // compresses past `DEFAULT_MAX_RATIO` under every case here, so the
        // roomy half would be refused for the reason the tight half is.
        let payload = "the quick brown fox jumps over the lazy dog\n"
            .repeat(64)
            .into_bytes();

        let mut agreed = 0_usize;
        for (ordinal, codec) in EVERY.into_iter().enumerate() {
            let case = Value::int(i64::try_from(ordinal).expect("five cases fit an `i64`"));
            let frame = Value::bytes(NvsStr::new(
                &compress_to(codec, &payload).expect("compresses"),
            ));
            let roomy = [
                frame,
                case,
                Value::uint(DEFAULT_MAX_BYTES),
                Value::uint(DEFAULT_MAX_RATIO),
            ];
            let tight = [frame, case, Value::uint(1), Value::uint(1)];

            let whole = nvs_runtime::call(nvs_core_compress_decompress::HELPER, &mut ctx, &roomy)
                .expect("an honest frame answers");
            let answered = whole.as_bytes() == Some(&payload[..]);

            let refused =
                nvs_runtime::call(nvs_core_compress_decompress::HELPER, &mut ctx, &tight).is_err();
            let caught = ctx
                .take_pending()
                .is_some_and(|why| why.contains("decompresses to more than") && why.contains(NAME));
            if answered && refused && caught {
                agreed += 1;
            }

            release(vec![frame, whole]);
        }
        assert_eq!(
            agreed,
            EVERY.len(),
            "every case reads its own frame and refuses one past the ask"
        );
    }

    /// `Core\Compress::compressor` driven the way compiled code drives it: the
    /// ordinal arrives in an argument slot, and what comes back is a stream
    /// `add` and `finish` accept.
    ///
    /// Each case opens **two** streams and feeds them different chunks,
    /// because the one thing an opening can get wrong that a single stream
    /// would not show is handing out shared state. Each frame is compared
    /// against [`nvs_core_compress_compress`]'s over that stream's own chunks,
    /// so a stream carrying the other's octets fails here.
    // covers: Core\Compress::compressor
    #[test]
    fn the_member_opens_a_stream_of_its_own_for_every_case() {
        let mut ctx = Ctx::buffered();
        let left = b"the quick brown fox ".as_slice();
        let right = b"jumps over the lazy dog\n".as_slice();
        let joined = [left, right].concat();

        let mut agreed = 0_usize;
        for (ordinal, codec) in EVERY.into_iter().enumerate() {
            let case = Value::int(i64::try_from(ordinal).expect("five cases fit an `i64`"));
            let first = nvs_runtime::call(
                nvs_core_compress_compressor::HELPER,
                &mut ctx,
                &[case, Value::null()],
            )
            .expect("a stream opens");
            let second = nvs_runtime::call(
                nvs_core_compress_compressor::HELPER,
                &mut ctx,
                &[case, Value::null()],
            )
            .expect("a second stream opens");

            let head = Value::bytes(NvsStr::new(left));
            let tail = Value::bytes(NvsStr::new(right));
            let mut fed = |stream: Value, chunk: Value| {
                nvs_runtime::call(
                    nvs_core_compress_compressor_add::HELPER,
                    &mut ctx,
                    &[stream, chunk],
                )
                .expect("an open stream takes a chunk");
            };
            fed(first, head);
            fed(first, tail);
            fed(second, tail);

            let whole = nvs_runtime::call(
                nvs_core_compress_compressor_finish::HELPER,
                &mut ctx,
                &[first],
            )
            .expect("finishes");
            let alone = nvs_runtime::call(
                nvs_core_compress_compressor_finish::HELPER,
                &mut ctx,
                &[second],
            )
            .expect("finishes");

            let over_both =
                whole.as_bytes() == Some(&compress_to(codec, &joined).expect("compresses")[..]);
            let over_its_own =
                alone.as_bytes() == Some(&compress_to(codec, right).expect("compresses")[..]);
            if over_both && over_its_own {
                agreed += 1;
            }

            release(vec![first, second, head, tail, whole, alone]);
        }
        assert_eq!(
            agreed,
            EVERY.len(),
            "every case opens a stream holding its own chunks"
        );
    }

    /// `Core\Compress::decompressor` driven the way compiled code drives it,
    /// with the half of its contract no single `add` can show: the bound is
    /// the *stream's*, measured once over everything it was fed.
    ///
    /// Each case feeds one frame of 64 KiB of one byte in 256-octet pieces
    /// into a stream opened at a ratio of `1`, so a stream charging the bound
    /// per `add` would give the same frame sixty-odd separate allowances and
    /// answer. The honest half beside it is a second stream under the
    /// registry row's own defaults, which answers the octets that went in.
    // covers: Core\Compress::decompressor
    #[test]
    fn the_stream_measures_one_bound_over_every_piece_it_was_fed() {
        let mut ctx = Ctx::buffered();
        let payload = "the quick brown fox jumps over the lazy dog\n"
            .repeat(64)
            .into_bytes();

        let mut agreed = 0_usize;
        for (ordinal, codec) in EVERY.into_iter().enumerate() {
            let case = Value::int(i64::try_from(ordinal).expect("five cases fit an `i64`"));
            let frame = compress_to(codec, &payload).expect("compresses");

            let roomy = [
                case,
                Value::uint(DEFAULT_MAX_BYTES),
                Value::uint(DEFAULT_MAX_RATIO),
            ];
            let whole = nvs_runtime::call(nvs_core_compress_decompressor::HELPER, &mut ctx, &roomy)
                .expect("a stream opens");
            let tight = [case, Value::uint(u64::MAX), Value::uint(1)];
            let drip = nvs_runtime::call(nvs_core_compress_decompressor::HELPER, &mut ctx, &tight)
                .expect("a second stream opens");

            let mut chunks = Vec::new();
            for piece in frame.chunks(256) {
                let chunk = Value::bytes(NvsStr::new(piece));
                for stream in [whole, drip] {
                    nvs_runtime::call(
                        nvs_core_compress_decompressor_add::HELPER,
                        &mut ctx,
                        &[stream, chunk],
                    )
                    .expect("an open stream takes a piece");
                }
                chunks.push(chunk);
            }

            let read = nvs_runtime::call(
                nvs_core_compress_decompressor_finish::HELPER,
                &mut ctx,
                &[whole],
            )
            .expect("an honest stream answers");
            let answered = read.as_bytes() == Some(&payload[..]);

            let refused = nvs_runtime::call(
                nvs_core_compress_decompressor_finish::HELPER,
                &mut ctx,
                &[drip],
            )
            .is_err();
            let caught = ctx
                .take_pending()
                .is_some_and(|why| why.contains("decompresses to more than"));
            if answered && refused && caught {
                agreed += 1;
            }

            chunks.push(whole);
            chunks.push(drip);
            chunks.push(read);
            release(chunks);
        }
        assert_eq!(
            agreed,
            EVERY.len(),
            "every case reads its own stream and refuses one past the bound"
        );
    }

    /// `$compressor->add` on the half a frame alone cannot show: a chunk is
    /// **retained** rather than copied, and every one of them is released when
    /// the stream closes.
    ///
    /// One buffer is fed to one stream a thousand times. A member copying its
    /// argument leaves that buffer's count where it found it; one that leaked
    /// a reference leaves it raised after `finish` answered. The frame beside
    /// those two counts is [`nvs_core_compress_compress`]'s over the thousand
    /// copies joined, so a stream that dropped or reordered a chunk fails here
    /// as well.
    // covers: Core\Compress\Compressor::add
    #[test]
    fn a_chunk_is_retained_once_per_add_and_released_when_the_stream_closes() {
        const FED: usize = if cfg!(miri) { 100 } else { 1_000 };
        let mut ctx = Ctx::buffered();
        // [`CODEC`]'s first case, read from the roster rather than named twice,
        // as the ordinal a compiled call site passes.
        let case = Value::int(0);
        let codec = EVERY[0];

        let piece = b"order 1042 shipped to Berlin\n".as_slice();
        let chunk = Value::bytes(NvsStr::new(piece));
        let buffer = chunk
            .buffer_ptr()
            .expect("a `bytes` value carries a buffer");
        let stream = nvs_runtime::call(
            nvs_core_compress_compressor::HELPER,
            &mut ctx,
            &[case, Value::null()],
        )
        .expect("a stream opens");
        for _ in 0..FED {
            nvs_runtime::call(
                nvs_core_compress_compressor_add::HELPER,
                &mut ctx,
                &[stream, chunk],
            )
            .expect("an open stream takes a chunk");
        }

        #[expect(
            unsafe_code,
            reason = "this frame owns the reference `chunk` was built with, so \
                      the buffer is live across every read below"
        )]
        let while_open = unsafe { NvsStr::refcount_of(buffer) };
        let frame = nvs_runtime::call(
            nvs_core_compress_compressor_finish::HELPER,
            &mut ctx,
            &[stream],
        )
        .expect("finishes");
        #[expect(
            unsafe_code,
            reason = "the frame's own reference outlives `finish`, which released \
                      only what the stream was holding"
        )]
        let after_close = unsafe { NvsStr::refcount_of(buffer) };

        assert_eq!(
            frame.as_bytes(),
            Some(&compress_to(codec, &piece.repeat(FED)).expect("compresses")[..]),
            "the frame is the one `compress` writes over every chunk, in order"
        );
        assert_eq!(
            while_open,
            FED + 1,
            "every `add` retains the caller's buffer rather than copying it"
        );
        assert_eq!(after_close, 1, "`finish` releases every chunk it joined");

        release(vec![stream, chunk, frame]);
    }

    /// `$compressor->finish` on the two halves the frame comparison beside it
    /// cannot show: what a stream nobody fed answers, and the closing that
    /// makes a stream a one-shot.
    ///
    /// Every case finishes a stream given nothing, which must be the frame
    /// [`nvs_core_compress_compress`] writes for no octets rather than an
    /// empty `bytes`, and is then asked for a second frame and handed one more
    /// chunk. Both are refused, and the refusal is read back through
    /// [`Ctx::take_pending`] so a `Fault::fatal` in its place fails here — a
    /// program catches the one and cannot catch the other.
    // covers: Core\Compress\Compressor::finish
    #[test]
    fn an_empty_stream_answers_a_whole_frame_and_then_closes_for_good() {
        let mut ctx = Ctx::buffered();

        let mut agreed = 0_usize;
        for (ordinal, codec) in EVERY.into_iter().enumerate() {
            let case = Value::int(i64::try_from(ordinal).expect("five cases fit an `i64`"));
            let stream = nvs_runtime::call(
                nvs_core_compress_compressor::HELPER,
                &mut ctx,
                &[case, Value::null()],
            )
            .expect("a stream opens");

            let frame = nvs_runtime::call(
                nvs_core_compress_compressor_finish::HELPER,
                &mut ctx,
                &[stream],
            )
            .expect("an open stream finishes");
            let whole = frame.as_bytes() == Some(&compress_to(codec, b"").expect("compresses")[..]);

            let twice = nvs_runtime::call(
                nvs_core_compress_compressor_finish::HELPER,
                &mut ctx,
                &[stream],
            )
            .is_err();
            let said = ctx.take_pending().is_some_and(|why| {
                why.contains(r"Core\Compress\Compressor::finish(): this stream is finished")
            });

            let chunk = Value::bytes(NvsStr::new(b"after the end".as_slice()));
            let later = nvs_runtime::call(
                nvs_core_compress_compressor_add::HELPER,
                &mut ctx,
                &[stream, chunk],
            )
            .is_err();
            let _ = ctx.take_pending();

            if whole && twice && said && later {
                agreed += 1;
            }

            release(vec![stream, chunk, frame]);
        }
        assert_eq!(
            agreed,
            EVERY.len(),
            "every case answers a whole frame for no octets and then closes for good"
        );
    }

    /// `$decompressor->add` on the half its opening's test does not ask: the
    /// member never looks inside the piece it is handed.
    ///
    /// Every case opens a stream with **no room at all** and feeds it
    /// sixty-four pieces of octets no codec can read. All sixty-four must
    /// answer, because nothing is decoded and nothing is measured until
    /// `finish`; a member reading its piece, or charging the bound as it went,
    /// would refuse somewhere in that loop instead.
    // covers: Core\Compress\Decompressor::add
    #[test]
    fn a_piece_is_taken_unread_and_the_refusal_waits_for_finish() {
        let mut ctx = Ctx::buffered();
        let junk = Value::bytes(NvsStr::new(b"not a frame in any format".as_slice()));

        let mut agreed = 0_usize;
        for ordinal in 0..EVERY.len() {
            let case = Value::int(i64::try_from(ordinal).expect("five cases fit an `i64`"));
            let stream = nvs_runtime::call(
                nvs_core_compress_decompressor::HELPER,
                &mut ctx,
                &[case, Value::uint(0), Value::uint(0)],
            )
            .expect("a stream opens");

            let took = (0..64).all(|_| {
                nvs_runtime::call(
                    nvs_core_compress_decompressor_add::HELPER,
                    &mut ctx,
                    &[stream, junk],
                )
                .is_ok()
            });
            let refused = nvs_runtime::call(
                nvs_core_compress_decompressor_finish::HELPER,
                &mut ctx,
                &[stream],
            )
            .is_err();
            let _ = ctx.take_pending();

            if took && refused {
                agreed += 1;
            }

            release(vec![stream]);
        }
        release(vec![junk]);
        assert_eq!(
            agreed,
            EVERY.len(),
            "every case takes a piece unread and refuses only at `finish`"
        );
    }

    /// `$decompressor->finish` on the half a successful read cannot show: a
    /// refusal closes the stream exactly as an answer does.
    ///
    /// Every case is given a frame its stream has no room for, so the first
    /// `finish` throws the bound's refusal. The second `finish` and the `add`
    /// after it then meet the *finished stream's* own message rather than the
    /// bound's again, which is what says the refusing path ran [`close`] —
    /// a stream left open by a refusal would answer the bound here twice.
    // covers: Core\Compress\Decompressor::finish
    #[test]
    fn a_refused_finish_closes_the_stream_exactly_as_an_answer_does() {
        let mut ctx = Ctx::buffered();
        let payload = "the quick brown fox jumps over the lazy dog\n"
            .repeat(16)
            .into_bytes();

        let mut agreed = 0_usize;
        for (ordinal, codec) in EVERY.into_iter().enumerate() {
            let case = Value::int(i64::try_from(ordinal).expect("five cases fit an `i64`"));
            let frame = Value::bytes(NvsStr::new(
                &compress_to(codec, &payload).expect("compresses"),
            ));
            let stream = nvs_runtime::call(
                nvs_core_compress_decompressor::HELPER,
                &mut ctx,
                &[case, Value::uint(8), Value::uint(DEFAULT_MAX_RATIO)],
            )
            .expect("a stream opens");
            nvs_runtime::call(
                nvs_core_compress_decompressor_add::HELPER,
                &mut ctx,
                &[stream, frame],
            )
            .expect("an open stream takes a piece");

            let refused = nvs_runtime::call(
                nvs_core_compress_decompressor_finish::HELPER,
                &mut ctx,
                &[stream],
            )
            .is_err();
            let bound = ctx
                .take_pending()
                .is_some_and(|why| why.contains("decompresses to more than"));

            let twice = nvs_runtime::call(
                nvs_core_compress_decompressor_finish::HELPER,
                &mut ctx,
                &[stream],
            )
            .is_err();
            let closed = ctx.take_pending().is_some_and(|why| {
                why.contains(r"Core\Compress\Decompressor::finish(): this stream is finished")
            });

            let later = nvs_runtime::call(
                nvs_core_compress_decompressor_add::HELPER,
                &mut ctx,
                &[stream, frame],
            )
            .is_err();
            let _ = ctx.take_pending();

            if refused && bound && twice && closed && later {
                agreed += 1;
            }

            release(vec![stream, frame]);
        }
        assert_eq!(
            agreed,
            EVERY.len(),
            "a refusal closes the stream, so the call after it meets a finished one"
        );
    }

    /// The ordinal of `codec`, as compiled code passes it.
    fn ordinal(codec: Codec) -> Value {
        let at = EVERY
            .iter()
            .position(|case| *case == codec)
            .expect("every codec is in `EVERY`");
        Value::int(i64::try_from(at).expect("five cases fit an `i64`"))
    }

    /// An open `Core\IO\File` over a new file with `content`, at position 0.
    fn file_of(ctx: &mut Ctx, name: &str, content: &[u8]) -> (nvs_repo::Scratch, Value) {
        let dir = nvs_repo::scratch(name);
        let path = dir.join("data.bin");
        std::fs::write(&path, content).expect("the case writes");
        let file = std::fs::File::open(&path).expect("the case opens its file");
        let key = ctx.hold_open_file(file);
        let handle = crate::io::file_handle(
            key,
            Value::text("data.bin"),
            nvs_runtime::capability::Access::Read,
        );
        (dir, handle)
    }

    /// Text several chunks long that compresses about as text does.
    fn text_of_chunks(chunks: usize) -> Vec<u8> {
        let mut text = Vec::new();
        let mut line = 0_usize;
        while text.len() < chunks * crate::byte_source::READ_CHUNK {
            text.extend_from_slice(format!("line {line}: the quick brown fox\n").as_bytes());
            line += 1;
        }
        text
    }

    /// `decompress` reads a frame from a file one chunk at a time, gives what
    /// it gives for the same `bytes`, and keeps both halves of the bound.
    #[test]
    fn decompress_reads_a_file_in_pieces_and_keeps_both_bounds() {
        let mut ctx = Ctx::buffered();
        let text = text_of_chunks(3);
        let frame = compress_to(Codec::Gzip, &text).expect("compresses");
        let (_dir, file) = file_of(&mut ctx, "decompress-a-file", &frame);
        let gzip = ordinal(Codec::Gzip);

        let roomy = [
            file,
            gzip,
            Value::uint(DEFAULT_MAX_BYTES),
            Value::uint(DEFAULT_MAX_RATIO),
        ];
        let whole = nvs_runtime::call(nvs_core_compress_decompress::HELPER, &mut ctx, &roomy)
            .expect("an honest frame in a file answers");
        assert_eq!(whole.as_bytes(), Some(&text[..]));

        let small = [
            file,
            gzip,
            Value::uint(1000),
            Value::uint(DEFAULT_MAX_RATIO),
        ];
        assert!(nvs_runtime::call(nvs_core_compress_decompress::HELPER, &mut ctx, &small).is_err());
        let why = ctx.take_pending().expect("the limit in bytes throws");
        assert!(why.contains("the limit of 1000 bytes"), "{why}");

        let steep = [file, gzip, Value::uint(DEFAULT_MAX_BYTES), Value::uint(2)];
        assert!(nvs_runtime::call(nvs_core_compress_decompress::HELPER, &mut ctx, &steep).is_err());
        let why = ctx.take_pending().expect("the ratio throws");
        assert!(why.contains("2 times its"), "{why}");

        release(vec![whole, file]);
    }

    /// A bomb given as a walk of small chunks stops at the ratio of the input
    /// read so far, long before the whole frame is read.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the check passes a fixed 64 KiB and reads 64 KiB at a time, so the bomb must be several hundred KiB, which Miri takes minutes to compress"
    )]
    fn a_bomb_in_chunks_stops_at_the_running_ratio() {
        let mut ctx = Ctx::buffered();
        let zeros = vec![0_u8; 1 << 20];
        let frame = compress_to(Codec::Gzip, &zeros).expect("compresses");
        let mut array = NvsArray::new();
        for piece in frame.chunks(64) {
            array.append(Value::bytes(NvsStr::new(piece)));
        }
        let chunks = Value::array(array);

        let args = [
            chunks,
            ordinal(Codec::Gzip),
            Value::uint(DEFAULT_MAX_BYTES),
            Value::uint(4),
        ];
        assert!(nvs_runtime::call(nvs_core_compress_decompress::HELPER, &mut ctx, &args).is_err());
        let why = ctx.take_pending().expect("the running ratio throws");
        let read: usize = why
            .split("4 times its ")
            .nth(1)
            .and_then(|rest| rest.split(' ').next())
            .and_then(|count| count.parse().ok())
            .unwrap_or_else(|| panic!("the message names the input read: {why}"));
        assert!(
            read < frame.len(),
            "the decode stopped after {read} of {} bytes: {why}",
            frame.len()
        );
        release(vec![chunks]);
    }

    /// The most bytes a call of `helper` held past its memory limit, over many
    /// limits, so one of them falls right before a growth. Each call either
    /// ends or is refused by the limit.
    fn most_past_the_limit(helper: nvs_runtime::Helper, args: &[Value]) -> usize {
        let mut most = 0;
        for limit in (1..=8).map(|step: usize| step * (3 << 20)) {
            let mut ctx = Ctx::buffered();
            ctx.set_memory_limit(limit);
            if let Ok(answer) = nvs_runtime::call(helper, &mut ctx, args) {
                release(vec![answer]);
            }
            most = most.max(ctx.memory_peak().saturating_sub(limit));
        }
        most
    }

    /// `octets` as a walk of chunks.
    fn chunks_of(octets: &[u8]) -> Value {
        let mut array = NvsArray::new();
        for piece in octets.chunks(4 << 10) {
            array.append(Value::bytes(NvsStr::new(piece)));
        }
        Value::array(array)
    }

    /// The output of a decode and of an encode asks the memory limit before it
    /// grows, for `bytes` and for a source read forward. A small frame can
    /// decode to many times its size, and a source is never held whole.
    ///
    /// The 2 MiB are the codec's own window and tables, which do not grow with
    /// the output and are not asked for. Brotli's encoder has more than 10 MiB
    /// of them, as the module doc says, so it is left out. Its output grows in
    /// `filled`, as gzip's does.
    // covers: Core\Compress::decompress, Core\Compress::compress
    #[test]
    #[cfg_attr(miri, ignore = "it decompresses 6 MiB many times")]
    fn a_decode_and_an_encode_stop_at_the_memory_limit_while_they_run() {
        let text = text_of_chunks((6 << 20) / crate::byte_source::READ_CHUNK);
        // Bytes no codec makes shorter, from a xorshift generator.
        let mut state = 0x9E37_79B9_7F4A_7C15_u64;
        let noise: Vec<u8> = (0..text.len() / 8)
            .flat_map(|_| {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                state.to_le_bytes()
            })
            .collect();
        let noise = chunks_of(&noise);
        let mut past = Vec::new();
        for codec in EVERY {
            let frame = compress_to(codec, &text).expect("compresses");
            let whole = Value::bytes(NvsStr::new(&frame));
            let pieces = chunks_of(&frame);
            let mut most = [0; 3];
            for (at, source) in [whole, pieces].into_iter().enumerate() {
                let args = [
                    source,
                    ordinal(codec),
                    Value::uint(DEFAULT_MAX_BYTES),
                    Value::uint(DEFAULT_MAX_RATIO),
                ];
                most[at] = most_past_the_limit(nvs_core_compress_decompress::HELPER, &args);
            }
            if codec != Codec::Brotli {
                let args = [noise, ordinal(codec), Value::null()];
                most[2] = most_past_the_limit(nvs_core_compress_compress::HELPER, &args);
            }
            past.push((codec.spelled(), most));
            release(vec![whole, pieces]);
        }
        release(vec![noise]);
        assert!(
            past.iter()
                .flat_map(|(_, most)| most)
                .all(|most| *most < 2 << 20),
            "past the limit, for `bytes`, for chunks and for `compress`: {past:?}"
        );
    }

    /// `compress` of a file gives the frame it gives for the file's bytes.
    /// Every codec reads the file the same way, and the sweeps above run each
    /// codec under Miri, so under Miri this compresses with gzip alone.
    #[test]
    fn compress_of_a_file_equals_compress_of_its_bytes() {
        let mut ctx = Ctx::buffered();
        let text = text_of_chunks(2);
        let (_dir, file) = file_of(&mut ctx, "compress-a-file", &text);
        let codecs: &[Codec] = if cfg!(miri) { &[Codec::Gzip] } else { &EVERY };
        for &codec in codecs {
            let frame = nvs_runtime::call(
                nvs_core_compress_compress::HELPER,
                &mut ctx,
                &[file, ordinal(codec), Value::null()],
            )
            .expect("an open file is a source");
            assert_eq!(
                frame.as_bytes(),
                Some(&compress_to(codec, &text).expect("compresses")[..]),
                "{codec:?}"
            );
            release(vec![frame]);
        }
        release(vec![file]);
    }

    /// Text that compresses but not to nothing, for the level cases: words
    /// drawn from a short list by a fixed sequence, so each level writes a
    /// different frame.
    fn wordy(len: usize) -> Vec<u8> {
        const WORDS: [&str; 8] = [
            "alpha ", "beta ", "gamma ", "delta ", "kilo ", "lima ", "x ", "\n",
        ];
        let mut out = Vec::with_capacity(len + 8);
        let mut n: u32 = 7;
        while out.len() < len {
            n = n.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            out.extend_from_slice(WORDS[(n >> 16) as usize % WORDS.len()].as_bytes());
        }
        out.truncate(len);
        out
    }

    /// `rule:core-classes/a-compression-level-is-the-codec-s-own-number`:
    /// each codec at the lowest, default and highest level of its range
    /// round-trips through the decoder. Miri takes a shorter text and each
    /// codec's default level alone, because brotli 11 takes it minutes.
    #[test]
    fn every_codec_round_trips_at_the_ends_and_the_default_of_its_range() {
        let payload = wordy(if cfg!(miri) { 1 << 10 } else { 64 << 10 });
        let mut checked = 0;
        for codec in EVERY {
            let (low, high) = codec.levels();
            let every = [low, codec.default_level(), high];
            let levels = if cfg!(miri) { &every[1..2] } else { &every[..] };
            for &level in levels {
                let frame = encode(codec, level, &payload[..], MEMBER).expect("compresses");
                let back = decompress_within(codec, &frame, ROOMY, MEMBER).expect("decompresses");
                assert_eq!(
                    back,
                    payload,
                    "{} at {level} did not round trip",
                    codec.spelled()
                );
                checked += 1;
            }
        }
        assert_eq!(checked, EVERY.len() * if cfg!(miri) { 1 } else { 3 });
    }

    /// A call that names no level writes the bytes each encoder wrote before
    /// the parameter existed: deflate's default, brotli 5 with a 22-bit window,
    /// and `ruzstd`'s `Fastest`, each built here without [`encode`].
    /// Miri takes a shorter text.
    #[test]
    fn no_level_writes_the_same_bytes_as_the_encoders_settings_before_it() {
        let payload = wordy(if cfg!(miri) { 1 << 10 } else { 32 << 10 });
        let old = |codec: Codec| -> Vec<u8> {
            let mut out = Vec::new();
            let data = &payload[..];
            match codec {
                Codec::Gzip => {
                    flate2::read::GzEncoder::new(data, flate2::Compression::default())
                        .read_to_end(&mut out)
                        .expect("encodes");
                }
                Codec::Zlib => {
                    flate2::read::ZlibEncoder::new(data, flate2::Compression::default())
                        .read_to_end(&mut out)
                        .expect("encodes");
                }
                Codec::Deflate => {
                    flate2::read::DeflateEncoder::new(data, flate2::Compression::default())
                        .read_to_end(&mut out)
                        .expect("encodes");
                }
                Codec::Brotli => {
                    brotli::CompressorReader::new(data, 4096, 5, 22)
                        .read_to_end(&mut out)
                        .expect("encodes");
                }
                Codec::Zstd => {
                    out = ruzstd::encoding::compress_to_vec(
                        data,
                        ruzstd::encoding::CompressionLevel::Fastest,
                    );
                }
            }
            out
        };
        for codec in EVERY {
            let level = codec.level(None, MEMBER).expect("no level is the default");
            assert_eq!(
                encode(codec, level, &payload[..], MEMBER).expect("compresses"),
                old(codec),
                "{} with no level changed its bytes",
                codec.spelled()
            );
        }
    }

    /// A level past either end of its codec's range throws a `RuntimeError`
    /// that names the codec and the range. Nothing is clamped.
    #[test]
    fn a_level_outside_its_codecs_range_throws_naming_the_range() {
        let cases: [(Codec, u64, &str); 6] = [
            (Codec::Gzip, 10, "from 0 to 9"),
            (Codec::Zlib, 10, "from 0 to 9"),
            (Codec::Deflate, u64::MAX, "from 0 to 9"),
            (Codec::Brotli, 12, "from 0 to 11"),
            (Codec::Zstd, 0, "only level 1"),
            (Codec::Zstd, 2, "only level 1"),
        ];
        for (codec, level, range) in cases {
            match codec.level(Some(level), MEMBER) {
                Err(Fault::Thrown(ThrownClass::Runtime, message)) => {
                    assert!(message.contains(range), "{message}");
                    assert!(message.contains(codec.spelled()), "{message}");
                }
                other => panic!(
                    "{} at {level}: expected a RuntimeError, got {other:?}",
                    codec.spelled()
                ),
            }
        }
        for codec in EVERY {
            let (low, high) = codec.levels();
            assert_eq!(codec.level(Some(low.into()), MEMBER).ok(), Some(low));
            assert_eq!(codec.level(Some(high.into()), MEMBER).ok(), Some(high));
        }
    }

    /// The request's peak memory while `codec` compresses 4 MiB of text at
    /// `level`, less the input and the output.
    fn encoder_peak(codec: Codec, level: u32, payload: &[u8]) -> usize {
        let ctx = Ctx::buffered();
        let out = compress_polled(&ctx, codec, level, payload, MEMBER).expect("compresses");
        let peak = ctx.memory_peak();
        peak.saturating_sub(out.capacity())
    }

    /// The encoder peaks the rule records in this module's doc: brotli at 5
    /// and 11 and deflate at 1 and 9, over 4 MiB of text. Each stays under
    /// the figure the doc gives, so a backend whose window grows is caught.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "compresses 4 MiB, which the recorded peaks are for and Miri runs for minutes"
    )]
    fn the_encoder_peaks_at_brotli_5_and_11_and_deflate_1_and_9_stay_under_the_recorded_figures() {
        let payload = wordy(4 << 20);
        for (codec, level, under) in [
            (Codec::Deflate, 1, BOUNDS[0]),
            (Codec::Deflate, 9, BOUNDS[1]),
            (Codec::Brotli, 5, BOUNDS[2]),
            (Codec::Brotli, 11, BOUNDS[3]),
        ] {
            let peak = encoder_peak(codec, level, &payload);
            assert!(
                peak <= under,
                "{} {level} peaked at {peak} bytes, over {under}",
                codec.spelled()
            );
        }
    }

    /// The figures [`the_encoder_peaks_at_brotli_5_and_11_and_deflate_1_and_9_stay_under_the_recorded_figures`]
    /// holds each peak under: the module doc's figures with about a third
    /// of headroom, in the order deflate 1, deflate 9, brotli 5, brotli 11.
    const BOUNDS: [usize; 4] = [3 << 20, 3 << 20, 40 << 20, 96 << 20];
}
