//! `Core\Encoding` — the members that sit exactly on the `bytes`↔`string`
//! boundary (`rule:types/bytes`).
//!
//! Everything this class does is a *representation* change: the same
//! information, spelled as text a person or a protocol can carry, or spelled
//! back as the octets it came from. That is why it is one class rather than a
//! member on each of `Core\Str` and `Core\Bytes` — the operation belongs to
//! neither type, it belongs to the seam between them.
//!
//! # What is registered here so far
//!
//! The whole of `Core\Encoding`: `toHex`/`fromHex`,
//! `toBase64`/`fromBase64`, `toBase64Url`/`fromBase64Url`,
//! `toBase32`/`fromBase32`, and the `encodeText`/`decodeText`/`isValidText`
//! trio over [`CHARSET`]. `Core\Bytes` is [`crate::bytes`].
//!
//! `rule:classes/an-encoder-ends-a-cycle-by-identity` has nothing to carry
//! here, because no member of this class walks a value graph at all: every one
//! of them reads a single `bytes` or `string` out of slot 0 ([`bytes_of`],
//! [`text_of`]) and at most a `Core\Charset` case out of slot 1
//! ([`charset_of`]), so there is no container to descend into and no value an
//! identity could be taken of. What these members encode is a byte sequence,
//! not a structure.
//!
//! # `Charset` is the WHATWG index, and Novis keeps three labels apart
//!
//! The roster is the **WHATWG Encoding Standard's index**, not a list Novis
//! curates, so adding an encoding is a dependency update rather than a design
//! decision. [`CHARSET`] is that index, and
//! `the_delegated_roster_is_the_standards_own` checks each case name against
//! `encoding_rs`'s own `name()` rather than trusting this file's spelling.
//!
//! Two deliberate departures, both forced by what a `Charset` *is* here:
//!
//! - **`Ascii` and `Latin1` are their own cases.** The standard folds the
//!   labels `ascii`, `us-ascii`, `iso-8859-1` and `latin1` into
//!   `windows-1252`, because it is describing how a browser should read a
//!   document that *claims* one of them — a guess about mislabelled content.
//!   A `Charset` argument is not a claim, it is an instruction, and the two
//!   differ over `0x80`-`0x9f`, where windows-1252 has typographic characters
//!   and ISO-8859-1 has the C1 controls. Reading `Charset::Latin1` as
//!   windows-1252 would answer a *different* string, which is the substitution
//!   `rule:types/conversion` removes
//!   from the language. `Ascii` has a second reason: `isValidText` is the
//!   replacement for `mb_check_encoding`, and
//!   `mb_check_encoding($s, "ASCII")` is the commonest call of it — folded
//!   into windows-1252 that question answers `true` for every byte string.
//! - **`replacement` is absent.** That entry of the index exists so a browser
//!   cannot be tricked into decoding an attack string in a confusable
//!   encoding: it maps *every* input to a single error. Under R4 a
//!   `Charset::Replacement` would therefore be a case that throws on
//!   everything — surface with no meaning behind it, which is the rule
//!   [`crate::registry::ENUMS`] already states for a case a program can write
//!   and pass nowhere.
//!
//! Five cases are decoded and encoded here rather than by `encoding_rs`:
//! `Utf8` (`str::from_utf8` and the buffer itself, with no copy on the way
//! out), `Ascii` and `Latin1` for the reason above, and `Utf16Le`/`Utf16Be`
//! because the standard makes UTF-16 **decode-only** — `Encoding::encode` on
//! one silently answers UTF-8, which
//! `every_delegated_encoding_answers_in_its_own_encoding` is here to catch if
//! a case is ever moved onto the delegated side.
//!
//! # A conversion is exact or it throws
//!
//! `decodeText` refuses a malformed sequence rather than emitting U+FFFD, and
//! `encodeText` refuses a character the charset cannot spell rather than
//! emitting `&#NNNN;`. That is R4 and `rule:types/conversion` — there is no `//IGNORE`
//! and no `//TRANSLIT`, which is the whole reason `iconv`'s suffixes have no
//! equivalent — and it is *not* `encoding_rs`'s default: its `decode` replaces
//! and its `encode` reports substitution in a flag most callers drop. The
//! members below take `decode_to_string_without_replacement` and check that
//! flag. `isValidText` is the same question asked without the throw, for a
//! caller who wants to choose.
//!
//! # The four base64 members are two alphabets and two padding rules
//!
//! RFC 4648 defines one algorithm and two alphabets, and the wild has settled
//! on a different padding convention for each. Novis writes what each side
//! actually produces rather than a switch:
//!
//! | member | alphabet | padding |
//! |---|---|---|
//! | `toBase64` / `fromBase64` | `A-Za-z0-9+/` (RFC 4648 § 4) | **required** — `base64_encode`'s own output |
//! | `toBase64Url` / `fromBase64Url` | `A-Za-z0-9-_` (RFC 4648 § 5) | **absent** — JWT, and the `rtrim(strtr(…))` idiom it replaces |
//!
//! Neither decoder accepts the other's spelling, and neither accepts
//! whitespace, a newline or a stray `=`. That is the same rule `fromHex` reads
//! one paragraph down and the same reason: PHP's `base64_decode` in its
//! default mode discards every character outside the alphabet, so a corrupted
//! transfer decodes to a *shorter* value instead of an error, and one truncated
//! signature compares unequal rather than reporting why.
//!
//! **Canonicality is checked too**, which is the part a hand-written sextet
//! loop gets wrong: the final character of a 2- or 3-character group carries
//! bits that no octet reads, so `"aa=="` and `"ab=="` would otherwise decode to
//! the same octet and only one of them round-trips. Both are refused unless the
//! unread bits are zero (RFC 4648 § 3.5).
//!
//! # base32 is one pair, so its decoder is lenient where base64's is not
//!
//! `toBase32` writes RFC 4648 § 6's alphabet **upper case and unpadded**,
//! which is how an `otpauth:` secret is written — TOTP
//! (`rule:security/protocol-roster`)
//! being the consumer it is for, since PHP has nothing here to replace.
//!
//! `fromBase32` then reads **either case, and padding that is either canonical
//! or absent**. That looks like the tolerance the two base64 decoders refuse
//! one section up, and it is a different thing:
//!
//! - The base64 refusal is a *disambiguation*. Two members exist, they differ
//!   only in alphabet and padding, and a decoder taking both spellings could
//!   not tell a caller which member they meant. There is one base32 pair, so
//!   there is nothing to be ambiguous with.
//! - Neither variance can change the octets. RFC 4648 § 6's alphabet has no lower-case
//!   member, so folding case cannot collide with a symbol; padding carries no
//!   bits. Every rule that *could* change the answer is still enforced —
//!   a symbol outside the alphabet (a space grouping a secret for a reader is
//!   one, and so are the digits `0`, `1` and `8`), a truncated final group,
//!   non-canonical trailing bits, and padding present but wrong.
//!
//! Which is the same distinction the whole module runs on: refuse anything
//! that would silently answer a *different* value, and accept a second
//! spelling of the same one — exactly as `fromHex` reads either case.
//!
//! # Why base64 takes a dependency and hex does not
//!
//! Everything above is why: hex has no alphabet question, no padding, no
//! variant and no non-canonical spelling, so there is nothing for a crate to
//! know. base64 has four such rules, `fromBase64` is a member request bodies
//! reach, and every one of those rules is a documented CVE somewhere. The
//! `base64` crate is the pick under
//! `rule:packaging/a-c-dependency-answers-two-questions` —
//! pure Rust, no build script, no C, and already in this tree's lock file
//! under `wasmtime-internal-cache`, so it adds no crate at all.
//! `Cargo.toml`'s `[workspace.dependencies]` comment states the pick; this
//! module owns which engine each member is, above.
//!
//! # Why hex takes no dependency
//!
//! `rule:packaging/a-c-dependency-answers-two-questions` asks
//! two questions of an outside crate, and base-16 answers both the wrong way:
//! the whole algorithm is a nibble table, there is no specification drift to
//! track and no security-relevant parsing to get wrong, so a dependency would
//! buy nothing and add a supply-chain edge to the runtime every request links.
//! **The base64 and base32 rows are a different answer** — their alphabets,
//! padding rules and URL-safe variants are exactly the kind of detail a
//! well-used crate has already gotten wrong once and fixed. base64's is
//! `base64` and base32's is `data-encoding`, both above. This comment is here
//! so nobody reads hex's answer as a rule for the section.
//!
//! # Encoding is total, decoding throws
//!
//! `toHex` cannot fail: every octet has a spelling. `fromHex` is the checked
//! direction (`rule:core-api/shape-rules`
//! R4) — it throws on an odd length or a non-hexadecimal character rather than
//! substituting, dropping or truncating, which is the same reason `rule:types/conversion`
//! refuses `iconv`'s `//IGNORE`. A caller who wants the question without the
//! throw asks it of the text before converting.
//!
//! There is no quoted-printable and no uuencode member: nothing a web server or
//! a command-line program reaches for needs either on its own.

use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use data_encoding::{BASE32, BASE32_NOPAD};
use encoding_rs::{DecoderResult, Encoding};
use nvs_runtime::{Fault, NvsStr, Value, affordable};

use crate::regex::grow_bytes;
use crate::registry::{
    ClassDoc, CoreClass, CoreEnum, CoreMethod, CoreTy, EnumDoc, ErrorDoc, MethodDoc, ParamDoc,
    Qual, TextOrigin,
};

// ============================================================================
// Registration — this class's rows, and where its symbols live
// ============================================================================

/// `Core\Encoding`'s fully-qualified name, written once so the registry row
/// and every message quoting it cannot drift apart.
pub(crate) const NAME: &str = r"Core\Encoding";

/// `Core\Charset`'s fully-qualified name, written once for [`CHARSET`], for
/// the registry rows that take one, and for every message quoting it.
pub(crate) const CHARSET_NAME: &str = r"Core\Charset";

/// `Core\Charset` — the WHATWG Encoding Standard's index, in that
/// document's own table order, with the departures the module doc argues.
///
/// The integers are each case's own constant, written out rather than
/// auto-incremented, per [`CoreEnum::cases`]. They are **ABI**: [`SCHEMES`] is
/// indexed by them, so reordering this list is a behaviour change rather than
/// a cosmetic one, and `the_case_table_and_the_scheme_table_are_one_roster`
/// fails if the two ever disagree in length or order.
pub(crate) const CHARSET: CoreEnum = CoreEnum {
    name: CHARSET_NAME,
    cases: &[
        // The five this module decodes itself — see the module doc.
        ("Utf8", 0),
        ("Utf16Le", 1),
        ("Utf16Be", 2),
        ("Ascii", 3),
        ("Latin1", 4),
        // The index's legacy single-byte table, in its order.
        ("Ibm866", 5),
        ("Iso88592", 6),
        ("Iso88593", 7),
        ("Iso88594", 8),
        ("Iso88595", 9),
        ("Iso88596", 10),
        ("Iso88597", 11),
        ("Iso88598", 12),
        ("Iso88598I", 13),
        ("Iso885910", 14),
        ("Iso885913", 15),
        ("Iso885914", 16),
        ("Iso885915", 17),
        ("Iso885916", 18),
        ("Koi8R", 19),
        ("Koi8U", 20),
        ("Macintosh", 21),
        ("Windows874", 22),
        ("Windows1250", 23),
        ("Windows1251", 24),
        ("Windows1252", 25),
        ("Windows1253", 26),
        ("Windows1254", 27),
        ("Windows1255", 28),
        ("Windows1256", 29),
        ("Windows1257", 30),
        ("Windows1258", 31),
        ("XMacCyrillic", 32),
        // The index's legacy multi-byte tables, in their order.
        ("Gbk", 33),
        ("Gb18030", 34),
        ("Big5", 35),
        ("EucJp", 36),
        ("Iso2022Jp", 37),
        ("ShiftJis", 38),
        ("EucKr", 39),
        // The index's legacy miscellaneous table, less `replacement`.
        ("XUserDefined", 40),
    ],
    doc: Some(&CHARSET_DOC),
};

/// [`CHARSET`]'s reference card — `rule:core-api/reference-card`; a table rather than a card, so
/// only `short` is written, as [`EnumDoc::cases`] allows.
const CHARSET_DOC: EnumDoc = EnumDoc {
    short: "The encoding that a `Core\\Encoding` text conversion reads or writes. There is one \
            case for each encoding in the WHATWG Encoding Standard, in the same order. `Ascii` \
            and `Latin1` are separate cases from `Windows1252`. There is no `Replacement` case, \
            because a conversion is exact or it throws an error.",
    cases: &[],
};

/// How one [`CHARSET`] case's octets are made.
///
/// A Rust mirror of the source-visible enum rather than a reuse of it, for
/// [`crate::hash`]'s reason: the enum is what the *checker* reads and this is
/// what the conversion dispatches on. Five variants rather than one wrapping
/// `encoding_rs` because five cases are not that crate's to answer — the
/// module doc says which and why.
#[derive(Clone, Copy, Debug)]
enum Scheme {
    /// UTF-8 both ways, which is a validation one way and free the other:
    /// a `string` is already the octets (`rule:types/conversion`).
    Utf8,
    /// UTF-16 in the stated byte order. Encoding is written here because the
    /// standard has no UTF-16 encoder at all.
    Utf16 {
        /// `Utf16Le` when true, `Utf16Be` when false.
        little_endian: bool,
    },
    /// US-ASCII proper: `0x00`-`0x7f` and nothing above it.
    Ascii,
    /// ISO-8859-1 proper: every octet is the code point of the same value,
    /// C1 controls included.
    Latin1,
    /// The standard's own table for this encoding, run without replacement.
    Whatwg(&'static Encoding),
}

/// One [`Scheme`] per [`CHARSET`] case, at that case's own integer.
///
/// A `static` rather than a `const`, and therefore a second table rather than
/// a field on [`CoreEnum::cases`]: `encoding_rs`'s handles are `static`s, and
/// a `const` may not read one. The pairing is checked instead — see
/// [`CHARSET`].
static SCHEMES: [Scheme; CHARSET.cases.len()] = [
    Scheme::Utf8,
    Scheme::Utf16 {
        little_endian: true,
    },
    Scheme::Utf16 {
        little_endian: false,
    },
    Scheme::Ascii,
    Scheme::Latin1,
    Scheme::Whatwg(encoding_rs::IBM866),
    Scheme::Whatwg(encoding_rs::ISO_8859_2),
    Scheme::Whatwg(encoding_rs::ISO_8859_3),
    Scheme::Whatwg(encoding_rs::ISO_8859_4),
    Scheme::Whatwg(encoding_rs::ISO_8859_5),
    Scheme::Whatwg(encoding_rs::ISO_8859_6),
    Scheme::Whatwg(encoding_rs::ISO_8859_7),
    Scheme::Whatwg(encoding_rs::ISO_8859_8),
    Scheme::Whatwg(encoding_rs::ISO_8859_8_I),
    Scheme::Whatwg(encoding_rs::ISO_8859_10),
    Scheme::Whatwg(encoding_rs::ISO_8859_13),
    Scheme::Whatwg(encoding_rs::ISO_8859_14),
    Scheme::Whatwg(encoding_rs::ISO_8859_15),
    Scheme::Whatwg(encoding_rs::ISO_8859_16),
    Scheme::Whatwg(encoding_rs::KOI8_R),
    Scheme::Whatwg(encoding_rs::KOI8_U),
    Scheme::Whatwg(encoding_rs::MACINTOSH),
    Scheme::Whatwg(encoding_rs::WINDOWS_874),
    Scheme::Whatwg(encoding_rs::WINDOWS_1250),
    Scheme::Whatwg(encoding_rs::WINDOWS_1251),
    Scheme::Whatwg(encoding_rs::WINDOWS_1252),
    Scheme::Whatwg(encoding_rs::WINDOWS_1253),
    Scheme::Whatwg(encoding_rs::WINDOWS_1254),
    Scheme::Whatwg(encoding_rs::WINDOWS_1255),
    Scheme::Whatwg(encoding_rs::WINDOWS_1256),
    Scheme::Whatwg(encoding_rs::WINDOWS_1257),
    Scheme::Whatwg(encoding_rs::WINDOWS_1258),
    Scheme::Whatwg(encoding_rs::X_MAC_CYRILLIC),
    Scheme::Whatwg(encoding_rs::GBK),
    Scheme::Whatwg(encoding_rs::GB18030),
    Scheme::Whatwg(encoding_rs::BIG5),
    Scheme::Whatwg(encoding_rs::EUC_JP),
    Scheme::Whatwg(encoding_rs::ISO_2022_JP),
    Scheme::Whatwg(encoding_rs::SHIFT_JIS),
    Scheme::Whatwg(encoding_rs::EUC_KR),
    Scheme::Whatwg(encoding_rs::X_USER_DEFINED),
];

/// `Core\Encoding`'s class card — `rule:core-api/reference-card`.
const CARD: ClassDoc = ClassDoc {
    short: "Converts between `string` and `bytes`. It changes text to and from a character \
            set, and writes bytes as base64, base32 or hex text.",
};

/// `Core\Encoding`'s registry rows — the text trio, the hex pair, the base64
/// family and the base32 pair.
// rank: 110
pub(crate) const CLASS: CoreClass = CoreClass {
    properties: &[],
    name: NAME,
    doc: Some(&CARD),
    methods: &[
        CoreMethod {
            name: "encodeText",
            names: &["s", "charset"],
            params: &[CoreTy::Text(Qual::Contagious), CoreTy::Enum(CHARSET_NAME)],
            defaults: &[],
            return_ty: CoreTy::Bytes,
            text: TextOrigin::Derived,
            symbol: "nvs_core_encoding_encode_text",
            doc: Some(&ENCODE_TEXT_DOC),
        },
        CoreMethod {
            name: "decodeText",
            names: &["b", "charset"],
            params: &[CoreTy::Blob(Qual::Contagious), CoreTy::Enum(CHARSET_NAME)],
            defaults: &[],
            return_ty: CoreTy::Str,
            text: TextOrigin::Derived,
            symbol: "nvs_core_encoding_decode_text",
            doc: Some(&DECODE_TEXT_DOC),
        },
        CoreMethod {
            name: "isValidText",
            names: &["b", "charset"],
            params: &[CoreTy::Blob(Qual::Neutral), CoreTy::Enum(CHARSET_NAME)],
            defaults: &[],
            return_ty: CoreTy::Bool,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_encoding_is_valid_text",
            doc: Some(&IS_VALID_TEXT_DOC),
        },
        CoreMethod {
            name: "toBase64",
            names: &["b"],
            params: &[CoreTy::Blob(Qual::Contagious)],
            defaults: &[],
            return_ty: CoreTy::Str,
            text: TextOrigin::Derived,
            symbol: "nvs_core_encoding_to_base64",
            doc: Some(&TO_BASE64_DOC),
        },
        CoreMethod {
            name: "fromBase64",
            names: &["s"],
            params: &[CoreTy::Text(Qual::Contagious)],
            defaults: &[],
            return_ty: CoreTy::Bytes,
            text: TextOrigin::Derived,
            symbol: "nvs_core_encoding_from_base64",
            doc: Some(&FROM_BASE64_DOC),
        },
        CoreMethod {
            name: "toBase64Url",
            names: &["b"],
            params: &[CoreTy::Blob(Qual::Contagious)],
            defaults: &[],
            return_ty: CoreTy::Str,
            text: TextOrigin::Derived,
            symbol: "nvs_core_encoding_to_base64_url",
            doc: Some(&TO_BASE64_URL_DOC),
        },
        CoreMethod {
            name: "fromBase64Url",
            names: &["s"],
            params: &[CoreTy::Text(Qual::Contagious)],
            defaults: &[],
            return_ty: CoreTy::Bytes,
            text: TextOrigin::Derived,
            symbol: "nvs_core_encoding_from_base64_url",
            doc: Some(&FROM_BASE64_URL_DOC),
        },
        CoreMethod {
            name: "toBase32",
            names: &["b"],
            params: &[CoreTy::Blob(Qual::Contagious)],
            defaults: &[],
            return_ty: CoreTy::Str,
            text: TextOrigin::Derived,
            symbol: "nvs_core_encoding_to_base32",
            doc: Some(&TO_BASE32_DOC),
        },
        CoreMethod {
            name: "fromBase32",
            names: &["s"],
            params: &[CoreTy::Text(Qual::Contagious)],
            defaults: &[],
            return_ty: CoreTy::Bytes,
            text: TextOrigin::Derived,
            symbol: "nvs_core_encoding_from_base32",
            doc: Some(&FROM_BASE32_DOC),
        },
        CoreMethod {
            name: "toHex",
            names: &["b"],
            params: &[CoreTy::Blob(Qual::Contagious)],
            defaults: &[],
            return_ty: CoreTy::Str,
            text: TextOrigin::Derived,
            symbol: "nvs_core_encoding_to_hex",
            doc: Some(&TO_HEX_DOC),
        },
        CoreMethod {
            name: "fromHex",
            names: &["s"],
            params: &[CoreTy::Text(Qual::Contagious)],
            defaults: &[],
            return_ty: CoreTy::Bytes,
            text: TextOrigin::Derived,
            symbol: "nvs_core_encoding_from_hex",
            doc: Some(&FROM_HEX_DOC),
        },
    ],
    instance: &[],
    slots: &[],
    constants: &[],
};

/// `Core\Encoding::encodeText`'s reference card — `rule:core-api/reference-card`.
const ENCODE_TEXT_DOC: MethodDoc = MethodDoc {
    short: "Converts the text `$s` to bytes in the encoding `$charset`. The conversion is exact. \
            A character that `$charset` cannot represent throws an error.",
    params: &[
        ParamDoc {
            name: "s",
            desc: "The text to encode.",
            shape: &[],
        },
        ParamDoc {
            name: "charset",
            desc: "The encoding to write.",
            shape: &[],
        },
    ],
    ret: "The encoded bytes.",
    errors: &[ErrorDoc {
        error: "RuntimeError",
        desc: "`$charset` cannot represent a character of `$s`. The message gives the character \
               and its offset.",
    }],
};

/// `Core\Encoding::decodeText`'s reference card — `rule:core-api/reference-card`.
const DECODE_TEXT_DOC: MethodDoc = MethodDoc {
    short: "Converts the bytes `$b` from the encoding `$charset` to a string. The conversion is \
            exact. A byte sequence that is not valid in `$charset` throws an error.",
    params: &[
        ParamDoc {
            name: "b",
            desc: "The bytes to decode.",
            shape: &[],
        },
        ParamDoc {
            name: "charset",
            desc: "The encoding the bytes are in.",
            shape: &[],
        },
    ],
    ret: "The decoded text. Empty bytes give the empty string.",
    errors: &[ErrorDoc {
        error: "RuntimeError",
        desc: "A byte sequence in `$b` is not valid in `$charset`. The message gives its offset.",
    }],
};

/// `Core\Encoding::isValidText`'s reference card — `rule:core-api/reference-card`.
const IS_VALID_TEXT_DOC: MethodDoc = MethodDoc {
    short: "Checks whether `$b` is valid text in the encoding `$charset`. It makes the same test \
            as `decodeText`, but returns `false` instead of throwing an error.",
    params: &[
        ParamDoc {
            name: "b",
            desc: "The bytes to check.",
            shape: &[],
        },
        ParamDoc {
            name: "charset",
            desc: "The encoding to check the bytes against.",
            shape: &[],
        },
    ],
    ret: "`true` when `decodeText` would succeed, `false` otherwise. With `Charset::Latin1` \
          the result is always `true`, because every one of the 256 byte values is valid.",
    errors: &[],
};

/// `Core\Encoding::toBase64`'s reference card — `rule:core-api/reference-card`.
const TO_BASE64_DOC: MethodDoc = MethodDoc {
    short: "Writes `$b` as base64 text, with the alphabet of RFC 4648 § 4 and with padding.",
    params: &[ParamDoc {
        name: "b",
        desc: "The bytes to encode.",
        shape: &[],
    }],
    ret: "The base64 text. Empty bytes give the empty string.",
    errors: &[],
};

/// `Core\Encoding::fromBase64`'s reference card — `rule:core-api/reference-card`.
const FROM_BASE64_DOC: MethodDoc = MethodDoc {
    short: "Reads the base64 text `$s` back to bytes. It accepts only the alphabet of \
            RFC 4648 § 4, with correct padding and no unused bits in the last symbol. Use \
            `fromBase64Url` for URL-safe text.",
    params: &[ParamDoc {
        name: "s",
        desc: "The base64 text.",
        shape: &[],
    }],
    ret: "The decoded bytes. The empty string gives empty bytes.",
    errors: &[ErrorDoc {
        error: "RuntimeError",
        desc: "`$s` is not strict base64. It has a symbol outside the alphabet, such as `-` or \
               `_`, missing or wrong padding, an incomplete last group, or unused bits that are \
               not zero.",
    }],
};

/// `Core\Encoding::toBase64Url`'s reference card — `rule:core-api/reference-card`.
const TO_BASE64_URL_DOC: MethodDoc = MethodDoc {
    short: "Writes `$b` as URL-safe base64 text, with the alphabet of RFC 4648 § 5 and no \
            padding. A JWT or a query string uses this form.",
    params: &[ParamDoc {
        name: "b",
        desc: "The bytes to encode.",
        shape: &[],
    }],
    ret: "The URL-safe base64 text. Empty bytes give the empty string.",
    errors: &[],
};

/// `Core\Encoding::fromBase64Url`'s reference card — `rule:core-api/reference-card`.
const FROM_BASE64_URL_DOC: MethodDoc = MethodDoc {
    short: "Reads the URL-safe base64 text `$s` back to bytes. It reverses `toBase64Url`. It is \
            as strict as `fromBase64`, and padding throws an error.",
    params: &[ParamDoc {
        name: "s",
        desc: "The URL-safe base64 text, with no padding.",
        shape: &[],
    }],
    ret: "The decoded bytes. The empty string gives empty bytes.",
    errors: &[ErrorDoc {
        error: "RuntimeError",
        desc: "`$s` is not URL-safe base64 without padding. It has a symbol outside the \
               alphabet, such as `+`, `/` or `=`, an incomplete last group, or unused bits that \
               are not zero.",
    }],
};

/// `Core\Encoding::toBase32`'s reference card — `rule:core-api/reference-card`.
const TO_BASE32_DOC: MethodDoc = MethodDoc {
    short: "Writes `$b` in the base32 alphabet of RFC 4648 § 6, in upper case and with no \
            padding. An `otpauth:` secret is written this way.",
    params: &[ParamDoc {
        name: "b",
        desc: "The bytes to encode.",
        shape: &[],
    }],
    ret: "The base32 text. Empty bytes give the empty string.",
    errors: &[],
};

/// `Core\Encoding::fromBase32`'s reference card — `rule:core-api/reference-card`.
const FROM_BASE32_DOC: MethodDoc = MethodDoc {
    short: "Reads the base32 text `$s` back to bytes. It reverses `toBase32`. It accepts upper \
            and lower case, and correct padding or no padding. Neither changes the result.",
    params: &[ParamDoc {
        name: "s",
        desc: "The base32 text.",
        shape: &[],
    }],
    ret: "The decoded bytes. The empty string gives empty bytes.",
    errors: &[ErrorDoc {
        error: "RuntimeError",
        desc: "`$s` has a symbol outside the alphabet, such as a space between groups. Or it has \
               an incomplete last group, unused bits that are not zero, or wrong padding.",
    }],
};

/// `Core\Encoding::toHex`'s reference card — `rule:core-api/reference-card`.
const TO_HEX_DOC: MethodDoc = MethodDoc {
    short: "Writes `$b` as lowercase hexadecimal text, two digits per byte.",
    params: &[ParamDoc {
        name: "b",
        desc: "The bytes to encode.",
        shape: &[],
    }],
    ret: "The hex text, twice as long as `$b`. Empty bytes give the empty string.",
    errors: &[],
};

/// `Core\Encoding::fromHex`'s reference card — `rule:core-api/reference-card`.
const FROM_HEX_DOC: MethodDoc = MethodDoc {
    short: "Reads the hexadecimal text `$s` back to bytes. It accepts upper and lower case, two \
            digits per byte, and nothing between the pairs. Other text throws an error.",
    params: &[ParamDoc {
        name: "s",
        desc: "The hexadecimal text.",
        shape: &[],
    }],
    ret: "The decoded bytes, one byte for every two digits of `$s`. The empty string gives empty \
          bytes.",
    errors: &[ErrorDoc {
        error: "RuntimeError",
        desc: "`$s` has an odd number of digits, or a character that is not `0`-`9`, `a`-`f` \
               or `A`-`F`. A space, a colon and a `0x` prefix all throw this error.",
    }],
};

/// The address of one of *this* module's symbols, or `None` for a symbol that
/// belongs to another domain. See [`crate::symbols`].
pub(crate) fn address(symbol: &str) -> Option<nvs_runtime::Entry> {
    Some(nvs_runtime::Entry::borrowed(match symbol {
        "nvs_core_encoding_encode_text" => nvs_core_encoding_encode_text::ENTRY,
        "nvs_core_encoding_decode_text" => nvs_core_encoding_decode_text::ENTRY,
        "nvs_core_encoding_is_valid_text" => nvs_core_encoding_is_valid_text::ENTRY,
        "nvs_core_encoding_to_base64" => nvs_core_encoding_to_base64::ENTRY,
        "nvs_core_encoding_from_base64" => nvs_core_encoding_from_base64::ENTRY,
        "nvs_core_encoding_to_base64_url" => nvs_core_encoding_to_base64_url::ENTRY,
        "nvs_core_encoding_from_base64_url" => nvs_core_encoding_from_base64_url::ENTRY,
        "nvs_core_encoding_to_base32" => nvs_core_encoding_to_base32::ENTRY,
        "nvs_core_encoding_from_base32" => nvs_core_encoding_from_base32::ENTRY,
        "nvs_core_encoding_to_hex" => nvs_core_encoding_to_hex::ENTRY,
        "nvs_core_encoding_from_hex" => nvs_core_encoding_from_hex::ENTRY,
        _ => return None,
    }))
}

// ============================================================================
// Reading arguments
// ============================================================================

/// The `bytes` in argument slot 0.
///
/// # Errors
///
/// A [`Fault::fatal`] naming the member if the slot carries another tag:
/// `nvs_types` already checked the declared type and compiled code wrote the
/// tag, so a mismatch is a runtime-contract violation rather than anything a
/// program can cause — the same treatment [`crate::uuid`] gives a `string`.
fn bytes_of<'a>(args: &'a [Value], member: &str) -> Result<&'a [u8], Fault> {
    args[0].as_bytes().ok_or_else(|| {
        Fault::fatal(format!(
            "Core\\Encoding::{member} expected a `bytes`, got tag {}",
            args[0].tag_byte()
        ))
    })
}

/// The `string` in argument slot 0, for [`bytes_of`]'s reason.
///
/// One failure, the wrong tag. A `string` is guaranteed-valid UTF-8 (`rule:types/string-is-utf8`), and the tag [`Value::as_text`] checks *is* that guarantee, so there is
/// nothing left here to re-derive — `crate::str`'s own `text` states the cost
/// of doing it anyway.
fn text_of<'a>(args: &'a [Value], member: &str) -> Result<&'a str, Fault> {
    args[0].as_text().ok_or_else(|| {
        Fault::fatal(format!(
            "Core\\Encoding::{member} expected a `string`, got tag {}",
            args[0].tag_byte()
        ))
    })
}

/// One [`CHARSET`] case, as the two things a conversion needs from it.
#[derive(Clone, Copy, Debug)]
struct Charset {
    /// The case exactly as source writes it (`Utf8`), for a throw message —
    /// a caller reads `Core\Charset::Utf8`, not an integer.
    case: &'static str,
    /// How its octets are made.
    scheme: Scheme,
}

/// The `Core\Charset` case in slot 1, or the `FATAL` a value that is no case
/// is.
///
/// `member` is the **fully-qualified** spelling — `Core\Encoding::decodeText`,
/// or `Core\IO::readText` for [`decode_argument`]'s caller in another class,
/// which is why the prefix is not written into the message here.
///
/// # Errors
///
/// A [`Fault::fatal`] naming the member, for [`bytes_of`]'s reason: the
/// checker has already placed the argument and compiled code wrote the
/// integer, so anything else here is a runtime-contract violation rather than
/// something a program can cause.
fn charset_of(args: &[Value], member: &str) -> Result<Charset, Fault> {
    charset_value(&args[1], member)
}

/// The `Core\Charset` case `value` is, or [`charset_of`]'s `FATAL`.
fn charset_value(value: &Value, member: &str) -> Result<Charset, Fault> {
    // One index into both tables, which is what makes their agreement worth
    // pinning: a case's integer *is* its row in `SCHEMES`.
    value
        .as_int()
        .and_then(|value| usize::try_from(value).ok())
        .and_then(|index| Some((CHARSET.cases.get(index)?, SCHEMES.get(index)?)))
        .map(|((case, _), scheme)| Charset {
            case,
            scheme: *scheme,
        })
        .ok_or_else(|| {
            Fault::fatal(format!(
                "{member} expected a `Core\\Charset` case, got tag {} value {:?}",
                value.tag_byte(),
                value.as_int()
            ))
        })
}

/// Text in one charset, decoded to UTF-8 one chunk at a time, for a member that
/// reads a source forward (`rule:core-api/no-encoding-argument`).
///
/// [`decode_exact`] is the same conversion over a whole value. This one keeps
/// a character cut across two chunks until the next chunk ends it, and a
/// sequence that is not text throws at its offset in the whole source. UTF-8,
/// UTF-16 and the standard's tables are `encoding_rs`'s streaming decoders run
/// without replacement; `Ascii` and `Latin1` are one byte per character, so
/// they need no state. **Memory:** the decoder's few bytes of carried state,
/// per source.
pub(crate) struct StreamDecoder {
    /// The case, for a throw message.
    case: &'static str,
    /// How the octets are read.
    kind: Stream,
    /// The source's bytes taken before this chunk, so an offset is the whole
    /// source's.
    read: u64,
}

impl std::fmt::Debug for StreamDecoder {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("StreamDecoder")
            .field("case", &self.case)
            .field("read", &self.read)
            .finish_non_exhaustive()
    }
}

/// [`StreamDecoder`]'s three ways to read octets.
enum Stream {
    /// Every octet is below `0x80`.
    Ascii,
    /// Every octet is the code point of the same value.
    Latin1,
    /// `encoding_rs`'s decoder, which carries a cut sequence itself.
    Table(encoding_rs::Decoder),
}

/// The byte order marks a forward read recognises, and the case each names:
/// UTF-8, UTF-16 little-endian and UTF-16 big-endian.
const MARKS: [(&[u8], &str); 3] = [
    (b"\xEF\xBB\xBF", "Utf8"),
    (b"\xFF\xFE", "Utf16Le"),
    (b"\xFE\xFF", "Utf16Be"),
];

impl StreamDecoder {
    /// The longest byte order mark, which is how much of a source's start
    /// [`StreamDecoder::start`] needs.
    pub(crate) const MARK: usize = 3;

    /// How a source that starts with `head` is read, when the program asked for
    /// the `Core\Charset` case `asked`: the length of its byte order mark, and
    /// the decoder, or `None` where the octets are UTF-8 already.
    ///
    /// **A byte order mark sets the charset and is dropped**, whatever `asked`
    /// is, as the WHATWG Encoding Standard's *decode* does. So a UTF-16 export
    /// reads with no option at all. `head` is at least [`Self::MARK`] bytes,
    /// or the whole source.
    ///
    /// # Errors
    ///
    /// [`charset_of`]'s `FATAL` for an `asked` that is no case.
    pub(crate) fn start(
        asked: &Value,
        head: &[u8],
        member: &str,
    ) -> Result<(usize, Option<Self>), Fault> {
        let marked = MARKS.iter().find(|(mark, _)| head.starts_with(mark));
        let (skip, charset) = match marked {
            Some((mark, case)) => {
                // Unreachable from source, with no diagnostic to name: each
                // case `MARKS` names is a case of `CHARSET` above.
                let index = CHARSET
                    .cases
                    .iter()
                    .position(|(name, _)| name == case)
                    .ok_or_else(|| Fault::fatal(format!("no `Core\\Charset::{case}` case")))?;
                let charset = Charset {
                    case: CHARSET.cases[index].0,
                    scheme: SCHEMES[index],
                };
                (mark.len(), charset)
            }
            None => (0, charset_value(asked, member)?),
        };
        if matches!(charset.scheme, Scheme::Utf8) {
            return Ok((skip, None));
        }
        let mut decoder = Self::whole(charset);
        decoder.read = u64::try_from(skip).unwrap_or(u64::MAX);
        Ok((skip, Some(decoder)))
    }

    /// A decoder for `charset` from the first octet, with no byte order mark
    /// read. UTF-8 goes through `encoding_rs` here too, so a sequence cut
    /// between two pieces is carried to the next one.
    fn whole(charset: Charset) -> Self {
        let kind = match charset.scheme {
            Scheme::Utf8 => Stream::Table(encoding_rs::UTF_8.new_decoder_without_bom_handling()),
            Scheme::Utf16 {
                little_endian: true,
            } => Stream::Table(encoding_rs::UTF_16LE.new_decoder_without_bom_handling()),
            Scheme::Utf16 {
                little_endian: false,
            } => Stream::Table(encoding_rs::UTF_16BE.new_decoder_without_bom_handling()),
            Scheme::Ascii => Stream::Ascii,
            Scheme::Latin1 => Stream::Latin1,
            Scheme::Whatwg(encoding) => Stream::Table(encoding.new_decoder_without_bom_handling()),
        };
        Self {
            case: charset.case,
            kind,
            read: 0,
        }
    }

    /// The most bytes of UTF-8 that [`StreamDecoder::decode`] makes room for
    /// when it is given `len` octets, or `None` where that is no size at all.
    pub(crate) fn room(&self, len: usize) -> Option<usize> {
        match &self.kind {
            Stream::Ascii => Some(len),
            Stream::Latin1 => len.checked_mul(2),
            Stream::Table(decoder) => decoder.max_utf8_buffer_length_without_replacement(len),
        }
    }

    /// Appends `raw` to `out` as UTF-8. `last` says no more octets follow, so a
    /// sequence still cut there is not text.
    ///
    /// # Errors
    ///
    /// The offset in the whole source of the first sequence that is not text
    /// in this charset. `out` then holds what was decoded before it.
    pub(crate) fn decode(&mut self, raw: &[u8], last: bool, out: &mut Vec<u8>) -> Result<(), u64> {
        let before = self.read;
        let at = |offset: usize| before + u64::try_from(offset).unwrap_or(u64::MAX);
        match &mut self.kind {
            Stream::Ascii => {
                if let Some(offset) = raw.iter().position(|octet| !octet.is_ascii()) {
                    return Err(at(offset));
                }
                out.extend_from_slice(raw);
            }
            Stream::Latin1 => {
                let mut buffer = [0u8; 2];
                for &octet in raw {
                    out.extend_from_slice(char::from(octet).encode_utf8(&mut buffer).as_bytes());
                }
            }
            Stream::Table(decoder) => {
                // The decoder writes into the spare room and never grows it, so
                // the room is its own bound for this input. It is `None` only
                // for an input within a factor of three of `usize::MAX`.
                let room = decoder
                    .max_utf8_buffer_length_without_replacement(raw.len())
                    .unwrap_or(0);
                let filled = out.len();
                out.resize(filled + room, 0);
                let (result, read, written) =
                    decoder.decode_to_utf8_without_replacement(raw, &mut out[filled..], last);
                out.truncate(filled + written);
                match result {
                    DecoderResult::InputEmpty => {}
                    // The sequence may have started in an earlier chunk, so
                    // its length is taken off the offset in the whole source.
                    DecoderResult::Malformed(length, after) => {
                        return Err(at(read).saturating_sub(u64::from(length) + u64::from(after)));
                    }
                    DecoderResult::OutputFull => return Err(at(read)),
                }
            }
        }
        self.read = at(raw.len());
        Ok(())
    }

    /// The case this decoder reads, as source writes it, such as `Latin1`.
    pub(crate) fn case(&self) -> &'static str {
        self.case
    }
}

/// The `Core\Charset` case in slot 1, applied to `raw` — the conversion whole,
/// for a member of another class.
///
/// The whole of it rather than the lookup alone, because both messages a caller
/// can meet belong beside the tables they name: a member elsewhere that did its
/// own decode would be a second opinion about what "exact" means, which is what
/// [`decode_exact`]'s own doc comment exists to prevent. `Core\IO::readText` is
/// the one caller today.
///
/// # Errors
///
/// [`charset_of`]'s `FATAL` for a slot-1 value that is no case, or the
/// catchable `RuntimeError` naming the offset of the first sequence `charset`
/// cannot read.
pub(crate) fn decode_argument(
    ctx: &mut nvs_runtime::Ctx,
    args: &[Value],
    member: &str,
    raw: &[u8],
) -> Result<String, Fault> {
    let charset = charset_of(args, member)?;
    decode_polled(ctx, member, charset, raw)?.map_err(|offset| {
        // The rule first and the member in the tail, so that the stem
        // `conformance_coverage.rs` reads off this site is neither empty nor
        // full of backslashes a Novis string literal cannot spell — the playbook's
        // *Writing a test case* bullet owns why both halves of that matter.
        Fault::thrown(format!(
            "a conversion is exact or it throws: {member}() found at offset {offset} a byte \
             sequence that is not `Core\\Charset::{}`, and nothing is replaced with U+FFFD or \
             dropped",
            charset.case
        ))
    })
}

// ============================================================================
// The conversions
// ============================================================================

/// How many octets of input a member converts between two steps of
/// [`nvs_runtime::bounded_loop`].
///
/// `rule:http-server/time-is-bounded-inside-a-helper`: every walk of this
/// class converts its input in pieces, and the loop polls the deadline every
/// [`nvs_runtime::DEADLINE_POLL_BATCH`] pieces, about once per MiB. A
/// conversion stays exact across a piece boundary: the base64 pieces are whole
/// groups, a text piece ends on a character boundary, and a decoder carries a
/// cut sequence. Cost: one decrement per piece, and no copy.
const PIECE: usize = 4096;

/// Lower-case hex digits, which `bin2hex` writes and every token compares against.
pub(crate) const HEX_DIGITS: [u8; 16] = *b"0123456789abcdef";

/// `byte` as two lower-case hex digits, the high half first.
pub(crate) const fn hex_pair(byte: u8) -> [u8; 2] {
    [
        HEX_DIGITS[(byte >> 4) as usize],
        HEX_DIGITS[(byte & 0x0f) as usize],
    ]
}

/// The ranges of `0..len` in steps of `step`, the last one shorter.
fn pieces(len: usize, step: usize) -> impl Iterator<Item = std::ops::Range<usize>> {
    (0..len)
        .step_by(step)
        .map(move |start| start..len.min(start + step))
}

/// The ranges of `text` of about [`PIECE`] octets, each ending on a character
/// boundary.
fn text_pieces(text: &str) -> impl Iterator<Item = std::ops::Range<usize>> + '_ {
    let mut start = 0;
    std::iter::from_fn(move || {
        if start >= text.len() {
            return None;
        }
        let mut end = text.len().min(start + PIECE);
        // A character is at most four octets, so this stops above `start`.
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        let range = start..end;
        start = end;
        Some(range)
    })
}

/// [`encode_exact`] in pieces, polling the deadline between them.
///
/// # Errors
///
/// The deadline's [`Fault::Fatal`], naming `member`, and the memory limit's
/// where the request cannot afford the result.
fn encode_polled(
    ctx: &mut nvs_runtime::Ctx,
    member: &str,
    charset: Charset,
    text: &str,
) -> Result<Result<Vec<u8>, (usize, char)>, Fault> {
    let mut out = Vec::with_capacity(affordable(Some(text.len()), member)?);
    let mut refused = None;
    if let Scheme::Whatwg(encoding) = charset.scheme {
        // A stateful encoder, such as ISO-2022-JP's, spells a piece by what
        // came before it, so one encoder runs over every piece.
        let mut encoder = encoding.new_encoder();
        let mut consumed = 0_usize;
        nvs_runtime::bounded_loop(ctx, member, text_pieces(text), |_, range| {
            if refused.is_some() {
                return Ok(());
            }
            let last = range.end == text.len();
            let mut piece = &text[range];
            loop {
                let room = encoder
                    .max_buffer_length_from_utf8_without_replacement(piece.len())
                    .unwrap_or(0);
                grow_bytes(&mut out, room, member)?;
                let (result, read) =
                    encoder.encode_from_utf8_to_vec_without_replacement(piece, &mut out, last);
                consumed += read;
                piece = &piece[read..];
                match result {
                    encoding_rs::EncoderResult::InputEmpty => break,
                    encoding_rs::EncoderResult::OutputFull => {}
                    // The first character with no spelling is in what was
                    // read so far, so the search reads no further than that.
                    encoding_rs::EncoderResult::Unmappable(_) => {
                        refused = Some(first_unmappable(encoding, &text[..consumed]));
                        break;
                    }
                }
            }
            Ok(())
        })?;
    } else {
        nvs_runtime::bounded_loop(ctx, member, text_pieces(text), |_, range| {
            if refused.is_some() {
                return Ok(());
            }
            match encode_exact(charset, &text[range.clone()]) {
                Ok(octets) => {
                    grow_bytes(&mut out, octets.len(), member)?;
                    out.extend_from_slice(&octets);
                }
                Err((offset, ch)) => refused = Some((range.start + offset, ch)),
            }
            Ok(())
        })?;
    }
    Ok(refused.map_or(Ok(out), Err))
}

/// [`decode_exact`] in pieces, polling the deadline between them.
///
/// A piece that is not text ends the walk, and [`decode_exact`] then names
/// the offset. It stops at the same sequence, so it reads no further than
/// the walk did. The walk's text is freed before that second read.
///
/// # Errors
///
/// The deadline's [`Fault::Fatal`], naming `member`, and the memory limit's
/// where the request cannot afford the text.
fn decode_polled(
    ctx: &mut nvs_runtime::Ctx,
    member: &str,
    charset: Charset,
    raw: &[u8],
) -> Result<Result<String, usize>, Fault> {
    let mut decoder = StreamDecoder::whole(charset);
    let mut out = Vec::with_capacity(affordable(Some(raw.len()), member)?);
    let mut bad = false;
    nvs_runtime::bounded_loop(ctx, member, pieces(raw.len(), PIECE), |_, range| {
        if !bad {
            let last = range.end == raw.len();
            let room = affordable(decoder.room(range.len()), member)?;
            grow_bytes(&mut out, room, member)?;
            bad = decoder.decode(&raw[range], last, &mut out).is_err();
        }
        Ok(())
    })?;
    if bad {
        drop(out);
        // The one-octet schemes and UTF-8 find the offset before they make
        // room. The others write at most three octets for each one they read.
        if matches!(charset.scheme, Scheme::Utf16 { .. } | Scheme::Whatwg(_)) {
            affordable(raw.len().checked_mul(3), member)?;
        }
        return Ok(decode_exact(charset, raw));
    }
    String::from_utf8(out).map(Ok).map_err(|_| {
        Fault::fatal(format!(
            "{member}: the decoder for `Core\\Charset::{}` wrote octets that are not UTF-8",
            charset.case
        ))
    })
}

/// `raw` under a base64 `engine`, decoded in pieces of whole groups, or `None`
/// where it is not base64. The caller then decodes it whole for the message,
/// into the room this one has asked for and freed.
///
/// A piece before the last one holds no `=`, because padding ends the text.
///
/// # Errors
///
/// The deadline's [`Fault::Fatal`], naming `member`, and the memory limit's
/// where the request cannot afford the octets.
fn base64_polled(
    ctx: &mut nvs_runtime::Ctx,
    member: &str,
    engine: &impl base64::Engine,
    text: &str,
) -> Result<Option<Vec<u8>>, Fault> {
    let symbols = text.as_bytes();
    let room = affordable(Some(symbols.len() / 4 * 3 + 3), member)?;
    let mut out = Vec::with_capacity(room);
    let mut bad = false;
    nvs_runtime::bounded_loop(ctx, member, pieces(symbols.len(), PIECE), |_, range| {
        if bad {
            return Ok(());
        }
        let last = range.end == symbols.len();
        let piece = &symbols[range];
        bad = (!last && piece.contains(&b'=')) || engine.decode_vec(piece, &mut out).is_err();
        Ok(())
    })?;
    Ok((!bad).then_some(out))
}

/// `raw` spelled by a base64 `engine`, in pieces of 3,072 octets, so only the
/// last piece can be padded.
///
/// # Errors
///
/// The deadline's [`Fault::Fatal`], naming `member`, and the memory limit's
/// where the request cannot afford the text.
fn base64_spelled(
    ctx: &mut nvs_runtime::Ctx,
    member: &str,
    engine: &impl base64::Engine,
    raw: &[u8],
) -> Result<String, Fault> {
    let room = affordable(raw.len().div_ceil(3).checked_mul(4), member)?;
    let mut out = String::with_capacity(room);
    nvs_runtime::bounded_loop(ctx, member, raw.chunks(PIECE / 4 * 3), |_, piece| {
        engine.encode_string(piece, &mut out);
        Ok(())
    })?;
    Ok(out)
}

/// `text` as `charset`'s octets, or the offset and the identity of the first
/// character it cannot spell.
///
/// Total for the four Unicode-complete schemes; checked for every other one,
/// which is R4 rather than `encoding_rs`'s own answer — its `encode` writes an
/// HTML numeric character reference for an unmappable character and reports
/// that in a flag, and a `&#8364;` sitting in what a caller believes is
/// Shift_JIS is exactly the silent substitution `rule:types/conversion` refuses.
fn encode_exact(charset: Charset, text: &str) -> Result<Vec<u8>, (usize, char)> {
    match charset.scheme {
        Scheme::Utf8 => Ok(text.as_bytes().to_vec()),
        Scheme::Utf16 { little_endian } => {
            let mut out = Vec::with_capacity(text.len() * 2);
            for unit in text.encode_utf16() {
                let pair = if little_endian {
                    unit.to_le_bytes()
                } else {
                    unit.to_be_bytes()
                };
                out.extend_from_slice(&pair);
            }
            Ok(out)
        }
        Scheme::Ascii => narrow(text, 0x7f),
        Scheme::Latin1 => narrow(text, 0xff),
        Scheme::Whatwg(encoding) => {
            let (octets, _, unmappable) = encoding.encode(text);
            if unmappable {
                return Err(first_unmappable(encoding, text));
            }
            Ok(octets.into_owned())
        }
    }
}

/// Every character of `text` as the one octet of the same value, or the first
/// one above `ceiling` — the whole of `Ascii` and `Latin1`, which are each a
/// prefix of the code space rather than a table.
fn narrow(text: &str, ceiling: u8) -> Result<Vec<u8>, (usize, char)> {
    let mut out = Vec::with_capacity(text.len());
    for (offset, ch) in text.char_indices() {
        match u8::try_from(u32::from(ch)) {
            Ok(octet) if octet <= ceiling => out.push(octet),
            _ => return Err((offset, ch)),
        }
    }
    Ok(out)
}

/// The first character of `text` that `encoding` has no spelling for.
///
/// Only ever reached once `encode` has already said one exists, so the linear
/// re-scan is on the throwing path alone: the flag `encoding_rs` answers with
/// says *that* a character was substituted and never *which*, and a message
/// naming neither the character nor its offset is one the caller has to
/// bisect by hand.
fn first_unmappable(encoding: &'static Encoding, text: &str) -> (usize, char) {
    let mut buffer = [0u8; 4];
    for (offset, ch) in text.char_indices() {
        let (_, _, unmappable) = encoding.encode(ch.encode_utf8(&mut buffer));
        if unmappable {
            return (offset, ch);
        }
    }
    // Unreachable: `encode` reported a substitution over the whole string, and
    // mappability is a property of the character rather than of its context.
    (0, text.chars().next().unwrap_or('\u{0}'))
}

/// `raw` as text under `charset`, or the byte offset of the first sequence it
/// cannot read.
///
/// Total only for `Latin1`, where every octet is a code point. Everything else
/// is checked, and `decode_to_string_without_replacement` is what makes that
/// true of the delegated schemes — `Encoding::decode` would answer U+FFFD and
/// a flag most callers drop.
fn decode_exact(charset: Charset, raw: &[u8]) -> Result<String, usize> {
    match charset.scheme {
        Scheme::Utf8 => std::str::from_utf8(raw)
            .map(str::to_owned)
            .map_err(|invalid| invalid.valid_up_to()),
        Scheme::Utf16 { little_endian } => decode_utf16(raw, little_endian),
        Scheme::Ascii => match raw.iter().position(|octet| !octet.is_ascii()) {
            Some(offset) => Err(offset),
            None => Ok(raw.iter().map(|&octet| char::from(octet)).collect()),
        },
        Scheme::Latin1 => Ok(raw.iter().map(|&octet| char::from(octet)).collect()),
        Scheme::Whatwg(encoding) => decode_whatwg(encoding, raw),
    }
}

/// `raw` as UTF-16 in the stated order, or the offset of the first code unit
/// pair that is not a character — an unpaired surrogate, or a trailing odd
/// byte.
fn decode_utf16(raw: &[u8], little_endian: bool) -> Result<String, usize> {
    if !raw.len().is_multiple_of(2) {
        return Err(raw.len() - 1);
    }
    let units = raw.as_chunks::<2>().0.iter().map(|pair| {
        let pair = [pair[0], pair[1]];
        if little_endian {
            u16::from_le_bytes(pair)
        } else {
            u16::from_be_bytes(pair)
        }
    });
    let mut out = String::with_capacity(raw.len() / 2);
    // Counted in *units consumed*, not in characters produced: a surrogate
    // pair is one character and two units, so enumerating the decoder's own
    // output would report every offset after the first pair too low.
    let mut consumed = 0usize;
    for unit in char::decode_utf16(units) {
        match unit {
            Ok(ch) => {
                out.push(ch);
                consumed += ch.len_utf16();
            }
            Err(_) => return Err(consumed * 2),
        }
    }
    Ok(out)
}

/// `raw` under the standard's own table for `encoding`, or the offset of the
/// first malformed sequence.
fn decode_whatwg(encoding: &'static Encoding, raw: &[u8]) -> Result<String, usize> {
    let mut decoder = encoding.new_decoder_without_bom_handling();
    // The decoder treats the `String`'s *capacity* as its output limit and
    // never reallocates, so this is the size that makes `OutputFull`
    // unreachable. It is `None` only when `raw.len()` is within a factor of
    // three of `usize::MAX`, which no `NvsStr` can be.
    let capacity = decoder
        .max_utf8_buffer_length_without_replacement(raw.len())
        .unwrap_or(0);
    let mut out = String::with_capacity(capacity);
    let (result, read) = decoder.decode_to_string_without_replacement(raw, &mut out, true);
    match result {
        DecoderResult::InputEmpty => Ok(out),
        // `read` counts the bytes consumed up to and past the bad sequence;
        // subtracting both halves of the report leaves where it started.
        DecoderResult::Malformed(length, after) => {
            Err(read.saturating_sub(usize::from(length) + usize::from(after)))
        }
        DecoderResult::OutputFull => Err(read),
    }
}

/// The nibble `digit` spells, in either case, or `None` for anything else.
const fn nibble(digit: u8) -> Option<u8> {
    Some(match digit {
        b'0'..=b'9' => digit - b'0',
        b'a'..=b'f' => digit - b'a' + 10,
        b'A'..=b'F' => digit - b'A' + 10,
        _ => return None,
    })
}

/// How much of a rejected operand a throw quotes.
///
/// The operand of a failed `fromHex` is text that arrived from somewhere, so
/// it is the one value here whose size a caller chooses. A message reaches a
/// log, and quoting it whole would let a request pick how many bytes that log
/// gains — `rule:security/sink-predicate`
/// is the wider rule.
const SHOWN_CHARS: usize = 32;

/// `text` as it may be quoted back inside a throw message: the first
/// [`SHOWN_CHARS`] characters, with an ellipsis where anything was dropped.
fn shown(text: &str) -> String {
    let mut out: String = text.chars().take(SHOWN_CHARS).collect();
    if text.chars().nth(SHOWN_CHARS).is_some() {
        out.push('…');
    }
    out
}

/// Why `error` refused the text, in the same register [`nvs_core_encoding_from_hex`]
/// uses: what is wrong, and what the member wanted instead.
///
/// `base64`'s own `Display` names a byte value and an offset, which is precise
/// and unreadable; a `Core` throw is read by the person who wrote the call, so
/// it says which rule was broken. `variant` is `"base64"` or `"base64url"` —
/// the two decoders differ only in alphabet and padding, and those are exactly
/// the two things a caller confuses.
fn why_not_base64(error: &base64::DecodeError, variant: &str) -> String {
    match *error {
        base64::DecodeError::InvalidByte(offset, byte) => format!(
            "the byte {byte:#04x} at offset {offset} is not a {variant} character, and \
             whitespace, a newline and a misplaced `=` are each that byte rather than \
             something skipped"
        ),
        base64::DecodeError::InvalidLength(len) => format!(
            "it measures {len} symbol{}, and a base64 group is 2, 3 or 4 of them — this one \
             is truncated",
            if len == 1 { "" } else { "s" }
        ),
        base64::DecodeError::InvalidLastSymbol {
            offset,
            symbol: byte,
            ..
        } => format!(
            "the final symbol {byte:#04x} at offset {offset} carries bits no octet reads, so \
             it is one of several spellings of the same value and not the canonical one \
             (RFC 4648 § 3.5)"
        ),
        base64::DecodeError::InvalidPadding => match variant {
            "base64url" => "it is padded, and the URL-safe form is written without `=`".to_owned(),
            _ => "its `=` padding is missing or malformed, and the standard form is written \
                  with it"
                .to_owned(),
        },
    }
}

/// Why `error` refused the text, in [`why_not_base64`]'s register.
fn why_not_base32(error: &data_encoding::DecodeError) -> String {
    let at = error.position;
    match error.kind {
        data_encoding::DecodeKind::Symbol => format!(
            "the byte at offset {at} is not one of `A`-`Z` or `2`-`7` — the digits `0`, `1` and \
             `8` are not in this alphabet, and a space grouping a secret for a reader is a byte \
             like any other"
        ),
        data_encoding::DecodeKind::Trailing => format!(
            "the symbol at offset {at} carries bits no octet reads, so it is one of several \
             spellings of the same value and not the canonical one (RFC 4648 § 3.5)"
        ),
        data_encoding::DecodeKind::Padding => format!(
            "the `=` padding at offset {at} is not what a base32 group takes — write it in full \
             or leave it off entirely"
        ),
        // `at` is where the short group *starts*, not where the text ends:
        // `data_encoding` reports the first symbol of the block it could not
        // fill, and for the padded engine that block begins at a multiple of
        // eight however long the text is. A sentence saying the text ends
        // there is false of every input whose truncated group is not its
        // first, which is most of them.
        data_encoding::DecodeKind::Length => format!(
            "the group starting at offset {at} has fewer than the 8 symbols a base32 group \
             takes, so the text is truncated"
        ),
    }
}

// ============================================================================
// The members
// ============================================================================

nvs_runtime::nvs_helper! {
    /// `Core\Encoding::encodeText(string $s, Charset $charset): bytes` —
    /// replacing `iconv`, `mb_convert_encoding` and `utf8_encode`, with none
    /// of the three's substitution modes.
    ///
    /// Throws naming the first character the charset cannot spell, rather
    /// than writing `?`, `&#NNNN;` or a transliteration for it. `iconv`'s
    /// `//IGNORE` and `//TRANSLIT` have no equivalent here and that is the
    /// point (`rule:types/conversion`):
    /// a caller who genuinely wants a lossy spelling writes the replacement
    /// they want, in their own text, where a reader can see it.
    fn nvs_core_encoding_encode_text(ctx, args: [2]) {
        let text = text_of(args, "encodeText")?;
        let charset = charset_of(args, "Core\\Encoding::encodeText")?;
        let raw = encode_polled(ctx, r"Core\Encoding::encodeText", charset, text)?.map_err(|(offset, ch)| {
            Fault::thrown(format!(
                "Core\\Encoding::encodeText(): `Core\\Charset::{}` has no spelling for {:?} \
                 (U+{:04X}) at offset {offset} of \"{}\" — it is exact or it throws, and there \
                 is no transliterating or ignoring mode",
                charset.case,
                ch,
                u32::from(ch),
                shown(text)
            ))
        })?;
        Ok(Value::bytes(NvsStr::new(&raw)))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Encoding::decodeText(bytes $b, Charset $charset): string` —
    /// replacing `iconv`, `mb_convert_encoding` and `utf8_decode`.
    ///
    /// Throws naming the offset of the first sequence the charset cannot
    /// read, rather than answering a string with U+FFFD in it. A replacement
    /// character is not an error a caller can notice later — it compares
    /// unequal, hashes differently and round-trips to a different value — so
    /// [`decode_exact`] runs the decoder without replacement.
    ///
    /// `Core\Encoding::isValidText` is the same question without the throw,
    /// for a caller who has somewhere to put a `false`.
    fn nvs_core_encoding_decode_text(ctx, args: [2]) {
        let raw = bytes_of(args, "decodeText")?;
        let text = decode_argument(ctx, args, "Core\\Encoding::decodeText", raw)?;
        Ok(Value::text(&text))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Encoding::isValidText(bytes $b, Charset $charset): bool` —
    /// replacing `mb_check_encoding`.
    ///
    /// Exactly `decodeText`'s question, answered without the throw: `true`
    /// when every sequence in `$b` is one the charset reads. `Charset::Latin1`
    /// answers `true` for every input, because ISO-8859-1 gives all 256 octets
    /// a meaning — that is a property of the encoding, not a hole here.
    ///
    /// The decode is performed and discarded rather than a separate validator
    /// being written: two implementations of one question is how they come to
    /// disagree, and the cost is one allocation on a member a caller reaches
    /// once per input.
    fn nvs_core_encoding_is_valid_text(ctx, args: [2]) {
        let raw = bytes_of(args, "isValidText")?;
        let member = r"Core\Encoding::isValidText";
        let charset = charset_of(args, member)?;
        Ok(Value::bool(decode_polled(ctx, member, charset, raw)?.is_ok()))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Encoding::toBase64(bytes $b): string` — replacing `base64_encode`.
    ///
    /// RFC 4648 § 4's alphabet, **padded**, which is byte-for-byte what
    /// `base64_encode` answers. Total: every octet sequence has a spelling.
    fn nvs_core_encoding_to_base64(ctx, args: [1]) {
        let raw = bytes_of(args, "toBase64")?;
        let text = base64_spelled(ctx, r"Core\Encoding::toBase64", &STANDARD, raw)?;
        Ok(Value::text(&text))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Encoding::fromBase64(string $s): bytes` — replacing
    /// `base64_decode`, and throwing where that function's default mode
    /// silently discarded whatever it did not recognise.
    ///
    /// Strict on all three counts the module doc lists: RFC 4648 § 4's alphabet only,
    /// padding required and canonical, and no unread bits in the last symbol.
    /// A URL-safe operand is refused here rather than accepted as a courtesy —
    /// [`nvs_core_encoding_from_base64_url`] is the member that reads it, and a
    /// decoder that takes both cannot tell a caller which one they meant.
    fn nvs_core_encoding_from_base64(ctx, args: [1]) {
        let text = text_of(args, "fromBase64")?;
        let raw = match base64_polled(ctx, r"Core\Encoding::fromBase64", &STANDARD, text)? {
            Some(raw) => raw,
            None => STANDARD.decode(text).map_err(|error| {
                Fault::thrown(format!(
                    "Core\\Encoding::fromBase64(): \"{}\" is not base64 — {}",
                    shown(text),
                    why_not_base64(&error, "base64")
                ))
            })?,
        };
        Ok(Value::bytes(NvsStr::new(&raw)))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Encoding::toBase64Url(bytes $b): string` — replacing the
    /// `rtrim(strtr(base64_encode($b), "+/", "-_"), "=")` idiom, because it is
    /// what every PHP codebase writes.
    ///
    /// RFC 4648 § 5's alphabet, **unpadded**: that idiom's `rtrim` is not an
    /// optional flourish, it is what JWT, `Core\Uri` and every other consumer
    /// of a URL-safe spelling expects, and `=` is percent-encoded in a query
    /// string anyway.
    fn nvs_core_encoding_to_base64_url(ctx, args: [1]) {
        let raw = bytes_of(args, "toBase64Url")?;
        let text = base64_spelled(ctx, r"Core\Encoding::toBase64Url", &URL_SAFE_NO_PAD, raw)?;
        Ok(Value::text(&text))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Encoding::fromBase64Url(string $s): bytes` — the other half of
    /// [`nvs_core_encoding_to_base64_url`], strict in the same three ways and
    /// refusing padding rather than tolerating it.
    fn nvs_core_encoding_from_base64_url(ctx, args: [1]) {
        let text = text_of(args, "fromBase64Url")?;
        let member = r"Core\Encoding::fromBase64Url";
        let raw = match base64_polled(ctx, member, &URL_SAFE_NO_PAD, text)? {
            Some(raw) => raw,
            None => URL_SAFE_NO_PAD.decode(text).map_err(|error| {
                Fault::thrown(format!(
                    "Core\\Encoding::fromBase64Url(): \"{}\" is not URL-safe base64 — {}",
                    shown(text),
                    why_not_base64(&error, "base64url")
                ))
            })?,
        };
        Ok(Value::bytes(NvsStr::new(&raw)))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Encoding::toBase32(bytes $b): string` — replacing nothing in PHP,
    /// and needed by TOTP
    /// (`rule:security/protocol-roster`).
    ///
    /// RFC 4648 § 6's alphabet, **upper case and unpadded** — the form an
    /// `otpauth:` secret is written in. Total: every octet sequence has a
    /// spelling.
    fn nvs_core_encoding_to_base32(ctx, args: [1]) {
        let raw = bytes_of(args, "toBase32")?;
        let member = r"Core\Encoding::toBase32";
        // Pieces of whole 5-octet groups, so only the last one is short.
        let room = affordable(Some(BASE32_NOPAD.encode_len(raw.len())), member)?;
        let mut text = String::with_capacity(room);
        nvs_runtime::bounded_loop(ctx, member, raw.chunks(PIECE / 8 * 5), |_, piece| {
            BASE32_NOPAD.encode_append(piece, &mut text);
            Ok(())
        })?;
        Ok(Value::text(&text))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Encoding::fromBase32(string $s): bytes` — the other half of
    /// [`nvs_core_encoding_to_base32`], reading either case and padding that is
    /// either canonical or absent.
    ///
    /// The module doc's *base32 is one pair* section owns why that is not the
    /// leniency the base64 decoders refuse: neither variance can change which
    /// octets come out. What is still refused is a symbol outside the
    /// alphabet — including a space, which is how a user-facing secret is
    /// grouped — a truncated final group, non-canonical trailing bits, and
    /// padding that is present but wrong.
    fn nvs_core_encoding_from_base32(ctx, args: [1]) {
        let text = text_of(args, "fromBase32")?;
        let member = r"Core\Encoding::fromBase32";
        let engine = if text.ends_with('=') { &BASE32 } else { &BASE32_NOPAD };
        // Pieces of whole 8-symbol groups, each folded to upper case in one
        // buffer. A piece that does not decode, or an `=` before the last
        // piece, ends the walk, and the whole text is decoded once more for
        // the message.
        let symbols = text.as_bytes();
        let room = symbols.len() / 8 * 5 + 5;
        let mut raw = Vec::with_capacity(affordable(Some(room), member)?);
        let mut folded = Vec::with_capacity(symbols.len().min(PIECE));
        let mut bad = false;
        nvs_runtime::bounded_loop(ctx, member, pieces(symbols.len(), PIECE), |_, range| {
            if bad {
                return Ok(());
            }
            let last = range.end == symbols.len();
            folded.clear();
            folded.extend_from_slice(&symbols[range]);
            folded.make_ascii_uppercase();
            match engine.decode(&folded) {
                Ok(octets) if last || !folded.contains(&b'=') => raw.extend_from_slice(&octets),
                _ => bad = true,
            }
            Ok(())
        })?;
        if !bad {
            return Ok(Value::bytes(NvsStr::new(&raw)));
        }
        drop(raw);
        // Only `a`-`z` move; every other byte, valid or not, reaches the
        // decoder exactly as written, so an offset in the error still indexes
        // the caller's own text.
        affordable(symbols.len().checked_add(room), member)?;
        let raw = engine.decode(&symbols.to_ascii_uppercase()).map_err(|error| {
            Fault::thrown(format!(
                "Core\\Encoding::fromBase32(): \"{}\" is not base32 — {}",
                shown(text),
                why_not_base32(&error)
            ))
        })?;
        Ok(Value::bytes(NvsStr::new(&raw)))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Encoding::toHex(bytes $b): string` — replacing `bin2hex` and the
    /// `unpack("H*", …)` idiom written where `bin2hex` was forgotten.
    ///
    /// **Lowercase**, which is `bin2hex`'s own answer and the one every
    /// protocol that names a case names. [`nvs_core_encoding_from_hex`] reads
    /// either case back, so nothing round-trips differently for it.
    ///
    /// Total: every octet has a spelling, so there is nothing to reject.
    fn nvs_core_encoding_to_hex(ctx, args: [1]) {
        let raw = bytes_of(args, "toHex")?;
        let member = r"Core\Encoding::toHex";
        let mut out = Vec::with_capacity(affordable(raw.len().checked_mul(2), member)?);
        nvs_runtime::bounded_loop(ctx, member, raw.chunks(PIECE), |_, piece| {
            for octet in piece {
                out.extend_from_slice(&hex_pair(*octet));
            }
            Ok(())
        })?;
        #[expect(clippy::disallowed_methods, reason = "hex digits are ASCII")]
        let hex = Value::str(NvsStr::new(&out));
        Ok(hex)
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Encoding::fromHex(string $s): bytes` — replacing `hex2bin`, and
    /// throwing where that function warned and answered `false`.
    ///
    /// **Either case, and no separators.** `"ff"`, `"FF"` and `"fF"` are one
    /// octet; a space, a `0x` prefix or a colon between pairs is a throw, not
    /// a value silently skipped. An odd number of digits is a throw for the
    /// same reason: `hex2bin("abc")` guessing which nibble the caller meant is
    /// exactly the substitution `rule:types/conversion` removes from the language.
    fn nvs_core_encoding_from_hex(ctx, args: [1]) {
        let text = text_of(args, "fromHex")?;
        let digits = text.as_bytes();
        let refused = |why: &str| {
            Fault::thrown(format!(
                "Core\\Encoding::fromHex(): \"{}\" is not hexadecimal — {why}",
                shown(text)
            ))
        };
        if digits.len() % 2 != 0 {
            return Err(refused("it has an odd number of digits, and an octet takes two"));
        }
        let member = r"Core\Encoding::fromHex";
        let mut out = Vec::with_capacity(affordable(Some(digits.len() / 2), member)?);
        // `PIECE` is even, so every piece is whole pairs.
        nvs_runtime::bounded_loop(ctx, member, digits.chunks(PIECE), |_, piece| {
            for pair in piece.as_chunks::<2>().0 {
                let (Some(high), Some(low)) = (nibble(pair[0]), nibble(pair[1])) else {
                    return Err(refused(
                        "only the digits `0`-`9`, `a`-`f` and `A`-`F` spell one, with nothing \
                         between the pairs",
                    ));
                };
                out.push((high << 4) | low);
            }
            Ok(())
        })?;
        Ok(Value::bytes(NvsStr::new(&out)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nvs_runtime::OwnedValue;

    /// The one fresh reference a helper call answered with, owned by the test.
    fn owned(answer: Value) -> OwnedValue {
        #[expect(
            unsafe_code,
            reason = "a helper call answers one fresh reference, which the test owns"
        )]
        unsafe {
            OwnedValue::from_raw(answer)
        }
    }

    /// `rule:http-server/time-is-bounded-inside-a-helper`: every member of
    /// the class walks its input in pieces and polls between them. Each one
    /// [`CLASS`] lists, under every `Core\Charset` case where it takes one, is
    /// the deadline's FATAL over a large valid input once the deadline has
    /// passed. A member this test does not know fails it.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "encodes 2 MiB with every encoding, which Miri runs for minutes"
    )]
    fn every_encoding_stops_at_an_expired_deadline() {
        let size = PIECE * nvs_runtime::DEADLINE_POLL_BATCH * 2;
        let symbols = "a".repeat(size);
        let text_handle = OwnedValue::text(&symbols);
        let upper_handle = OwnedValue::text(&symbols.to_ascii_uppercase());
        let octets_handle = OwnedValue::bytes(NvsStr::new(symbols.as_bytes()));
        let (text, upper, octets) = (text_handle.get(), upper_handle.get(), octets_handle.get());
        let mut tried = 0_usize;
        for method in CLASS.methods {
            let member = method.name;
            let mut calls: Vec<(nvs_runtime::Helper, Vec<Value>)> = Vec::new();
            let charsets = (0..CHARSET.cases.len())
                .map(|index| Value::int(i64::try_from(index).expect("a few dozen cases")));
            match method.name {
                "encodeText" => {
                    for charset in charsets {
                        calls.push((nvs_core_encoding_encode_text::HELPER, vec![text, charset]));
                    }
                }
                "decodeText" => {
                    for charset in charsets {
                        calls.push((nvs_core_encoding_decode_text::HELPER, vec![octets, charset]));
                    }
                }
                "isValidText" => {
                    for charset in charsets {
                        calls.push((
                            nvs_core_encoding_is_valid_text::HELPER,
                            vec![octets, charset],
                        ));
                    }
                }
                "toBase64" => calls.push((nvs_core_encoding_to_base64::HELPER, vec![octets])),
                "fromBase64" => calls.push((nvs_core_encoding_from_base64::HELPER, vec![upper])),
                "toBase64Url" => {
                    calls.push((nvs_core_encoding_to_base64_url::HELPER, vec![octets]))
                }
                "fromBase64Url" => {
                    calls.push((nvs_core_encoding_from_base64_url::HELPER, vec![upper]))
                }
                "toBase32" => calls.push((nvs_core_encoding_to_base32::HELPER, vec![octets])),
                "fromBase32" => calls.push((nvs_core_encoding_from_base32::HELPER, vec![upper])),
                "toHex" => calls.push((nvs_core_encoding_to_hex::HELPER, vec![octets])),
                "fromHex" => calls.push((nvs_core_encoding_from_hex::HELPER, vec![text])),
                other => panic!("`{other}` is a member this test does not walk"),
            }
            for (helper, args) in calls {
                let mut ctx = nvs_runtime::Ctx::buffered();
                ctx.expire_deadline();
                assert_eq!(
                    nvs_runtime::call(helper, &mut ctx, &args).map(|_| ()),
                    Err(nvs_runtime::FATAL),
                    "{member} {args:?}"
                );
                // The same call under a live deadline finishes, so the FATAL
                // above is the deadline's.
                drop(owned(
                    nvs_runtime::call(helper, &mut nvs_runtime::Ctx::buffered(), &args)
                        .unwrap_or_else(|status| panic!("{member} {args:?} ended {status}")),
                ));
            }
            tried += 1;
        }
        assert_eq!(tried, CLASS.methods.len());
        drop((text_handle, upper_handle, octets_handle));
    }

    /// Every member asks the memory limit before it makes room for its result,
    /// and a text that is not in the charset or the alphabet asks for no more
    /// than a right one.
    // covers: Core\Encoding::encodeText, Core\Encoding::decodeText, Core\Encoding::isValidText
    // covers: Core\Encoding::toBase64, Core\Encoding::fromBase64, Core\Encoding::toBase64Url
    // covers: Core\Encoding::fromBase64Url, Core\Encoding::toBase32, Core\Encoding::fromBase32
    // covers: Core\Encoding::toHex, Core\Encoding::fromHex, Core\IO::readText
    #[test]
    #[cfg_attr(miri, ignore = "it reads many megabytes")]
    fn every_encoding_stops_at_the_memory_limit() {
        use crate::tests::limit::most_past_the_limit;

        let size = 2 << 20;
        let case = |name: &str| {
            let index = CHARSET.cases.iter().position(|(case, _)| *case == name);
            Value::int(i64::try_from(index.expect("a case")).expect("a few dozen cases"))
        };
        // `unit` repeated to `size` octets, then `tail`.
        let octets = |unit: &[u8], tail: &[u8]| {
            let mut raw = unit.repeat(size / unit.len());
            raw.extend_from_slice(tail);
            OwnedValue::bytes(NvsStr::new(&raw))
        };
        let text =
            |unit: &str, tail: &str| OwnedValue::text(&(unit.repeat(size / unit.len()) + tail));
        let encode = nvs_core_encoding_encode_text::HELPER;
        let decode = nvs_core_encoding_decode_text::HELPER;
        let valid = nvs_core_encoding_is_valid_text::HELPER;
        let no_charset = Value::null();
        let cases: Vec<(&str, nvs_runtime::Helper, OwnedValue, Value)> = vec![
            ("encode Utf8", encode, text("a", ""), case("Utf8")),
            ("encode Utf16Le", encode, text("a", ""), case("Utf16Le")),
            ("encode Latin1", encode, text("a", ""), case("Latin1")),
            ("encode 1252", encode, text("a", ""), case("Windows1252")),
            (
                "encode 1252, last wrong",
                encode,
                text("a", "\u{3042}"),
                case("Windows1252"),
            ),
            (
                "encode ShiftJis",
                encode,
                text("\u{3042}", ""),
                case("ShiftJis"),
            ),
            ("decode Utf8", decode, octets(b"a", b""), case("Utf8")),
            (
                "decode Utf8, last wrong",
                decode,
                octets(b"a", b"\xff"),
                case("Utf8"),
            ),
            (
                "decode Utf16Le",
                decode,
                octets(b"\x42\x30", b""),
                case("Utf16Le"),
            ),
            (
                "decode Utf16Le, last wrong",
                decode,
                octets(b"\x42\x30", b"\x42"),
                case("Utf16Le"),
            ),
            (
                "decode Latin1",
                decode,
                octets(b"\xe9", b""),
                case("Latin1"),
            ),
            (
                "decode 1252",
                decode,
                octets(b"\x80", b""),
                case("Windows1252"),
            ),
            (
                "decode ShiftJis",
                decode,
                octets(b"\x82\xa0", b""),
                case("ShiftJis"),
            ),
            (
                "decode ShiftJis, last wrong",
                decode,
                octets(b"\x82\xa0", b"\x82"),
                case("ShiftJis"),
            ),
            (
                "valid ShiftJis, last wrong",
                valid,
                octets(b"\x82\xa0", b"\x82"),
                case("ShiftJis"),
            ),
            (
                "toBase64",
                nvs_core_encoding_to_base64::HELPER,
                octets(b"a", b""),
                no_charset,
            ),
            (
                "fromBase64",
                nvs_core_encoding_from_base64::HELPER,
                text("A", ""),
                no_charset,
            ),
            (
                "fromBase64, wrong",
                nvs_core_encoding_from_base64::HELPER,
                text("A", "!"),
                no_charset,
            ),
            (
                "toBase64Url",
                nvs_core_encoding_to_base64_url::HELPER,
                octets(b"a", b""),
                no_charset,
            ),
            (
                "fromBase64Url",
                nvs_core_encoding_from_base64_url::HELPER,
                text("A", ""),
                no_charset,
            ),
            (
                "fromBase64Url, wrong",
                nvs_core_encoding_from_base64_url::HELPER,
                text("A", "!"),
                no_charset,
            ),
            (
                "toBase32",
                nvs_core_encoding_to_base32::HELPER,
                octets(b"a", b""),
                no_charset,
            ),
            (
                "fromBase32",
                nvs_core_encoding_from_base32::HELPER,
                text("a", ""),
                no_charset,
            ),
            (
                "fromBase32, wrong",
                nvs_core_encoding_from_base32::HELPER,
                text("a", "!"),
                no_charset,
            ),
            (
                "toHex",
                nvs_core_encoding_to_hex::HELPER,
                octets(b"a", b""),
                no_charset,
            ),
            (
                "fromHex",
                nvs_core_encoding_from_hex::HELPER,
                text("a", ""),
                no_charset,
            ),
        ];
        let past: Vec<(&str, usize)> = cases
            .iter()
            .map(|(name, helper, subject, charset)| {
                let args = [subject.get(), *charset];
                let taken = if charset.as_int().is_some() { 2 } else { 1 };
                (*name, most_past_the_limit(*helper, &args[..taken]))
            })
            .collect();
        assert!(
            past.iter().all(|(_, most)| *most < 256 << 10),
            "bytes past the limit: {past:?}"
        );
    }

    #[test]
    fn a_nibble_reads_in_either_case_and_nothing_else() {
        assert_eq!(nibble(b'0'), Some(0));
        assert_eq!(nibble(b'9'), Some(9));
        assert_eq!(nibble(b'a'), Some(10));
        assert_eq!(nibble(b'F'), Some(15));
        assert_eq!(nibble(b'g'), None);
        assert_eq!(nibble(b' '), None);
        assert_eq!(nibble(b'-'), None);
    }

    /// The two engines are constants imported from `base64`, so what this
    /// module promises about padding and canonicality is a property of *which*
    /// constant rather than of any code here. Pin it, so a version bump that
    /// changed a default would fail here rather than in a caller's round trip.
    #[test]
    fn the_two_engines_differ_in_padding_and_refuse_a_non_canonical_tail() {
        assert_eq!(STANDARD.encode([0xff]), "/w==");
        assert_eq!(URL_SAFE_NO_PAD.encode([0xff]), "_w");

        // Each refuses the other's padding rule.
        assert!(STANDARD.decode("/w").is_err());
        assert!(URL_SAFE_NO_PAD.decode("_w==").is_err());

        // `/x` and `/w` name the same octet; only the one with zero unread
        // bits decodes (RFC 4648 § 3.5).
        assert_eq!(STANDARD.decode("/w==").unwrap(), [0xff]);
        assert!(matches!(
            STANDARD.decode("/x=="),
            Err(base64::DecodeError::InvalidLastSymbol { .. })
        ));
    }

    /// The same pin as the base64 engines, for the three rules the module doc
    /// says `fromBase32` keeps while it folds case and padding.
    #[test]
    fn base32_is_unpadded_on_the_way_out_and_canonical_on_the_way_in() {
        assert_eq!(BASE32_NOPAD.encode(b"nvs"), "NZ3HG");
        assert_eq!(BASE32.encode(b"nvs"), "NZ3HG===");

        // A trailing bit no octet reads, and a symbol outside the alphabet.
        // Three octets are 24 bits in five symbols, so the last symbol carries
        // four data bits and one that must be zero: `G` is `00110`, and the
        // `H` below is the same group with that pad bit set.
        assert!(BASE32_NOPAD.decode(b"NZ3HH").is_err());
        assert!(BASE32_NOPAD.decode(b"NZ3H1").is_err());

        // A group cut short.
        assert!(BASE32_NOPAD.decode(b"NZ3HGA").is_err());
    }

    /// The `Core\Charset` case that `name` spells, for a test that wants to
    /// name one without depending on its integer.
    fn charset(name: &str) -> Charset {
        let (index, (case, _)) = CHARSET
            .cases
            .iter()
            .enumerate()
            .find(|(_, (case, _))| *case == name)
            .expect("a declared case");
        Charset {
            case,
            scheme: SCHEMES[index],
        }
    }

    /// `Core\Charset::Big5` from `Big5`, `Iso88598I` from `ISO-8859-8-I` — the
    /// mechanical PascalCase of a WHATWG name, which is what
    /// `nvs_syntax::casing` would demand of the same name written in source.
    fn pascal(whatwg: &str) -> String {
        whatwg
            .split(['-', '_'])
            .map(|word| {
                let mut chars = word.chars();
                match chars.next() {
                    Some(first) => {
                        first.to_ascii_uppercase().to_string()
                            + &chars.as_str().to_ascii_lowercase()
                    }
                    None => String::new(),
                }
            })
            .collect()
    }

    /// A case's integer indexes [`SCHEMES`], so the two tables are one roster
    /// written twice — see [`CHARSET`] for why they cannot be one table.
    // covers: Core\Charset
    #[test]
    fn the_case_table_and_the_scheme_table_are_one_roster() {
        assert_eq!(CHARSET.cases.len(), SCHEMES.len());
        for (index, (case, value)) in CHARSET.cases.iter().enumerate() {
            assert_eq!(
                i64::try_from(index).expect("a roster this size"),
                *value,
                "`Core\\Charset::{case}` is at row {index} and carries {value}"
            );
        }
        // One past the end, and a negative, are both the FATAL rather than a
        // panic on the index.
        assert!(charset_of(&[Value::int(0), Value::int(41)], "test").is_err());
        assert!(charset_of(&[Value::int(0), Value::int(-1)], "test").is_err());
        assert_eq!(
            charset_of(&[Value::int(0), Value::int(0)], "test")
                .unwrap()
                .case,
            "Utf8"
        );
    }

    /// Every delegated case is named by `encoding_rs`'s own `name()`, which
    /// is the standard's label — so the roster is the index rather than this
    /// file's transcription of it. A case
    /// added with a mistyped name fails here rather than at a call site.
    #[test]
    fn the_delegated_roster_is_the_standards_own() {
        let mut delegated = 0;
        for ((case, value), scheme) in CHARSET.cases.iter().zip(SCHEMES.iter()) {
            if let Scheme::Whatwg(encoding) = scheme {
                assert_eq!(pascal(encoding.name()), *case, "case {value}");
                delegated += 1;
            }
        }
        // The index, less `replacement` and less the five the module doc says
        // are answered here.
        assert_eq!(delegated, 36);
    }

    /// The standard makes UTF-16 and `replacement` **decode-only**, and
    /// `Encoding::encode` quietly answers UTF-8 for them rather than failing.
    /// Every delegated case must therefore be one whose `output_encoding` is
    /// itself — moving `Utf16Le` onto the delegated side would otherwise
    /// compile, pass a decode test, and encode to UTF-8.
    #[test]
    fn every_delegated_encoding_answers_in_its_own_encoding() {
        for ((case, _), scheme) in CHARSET.cases.iter().zip(SCHEMES.iter()) {
            if let Scheme::Whatwg(encoding) = scheme {
                assert_eq!(encoding.output_encoding().name(), encoding.name(), "{case}");
            }
        }
    }

    /// The three labels the standard folds into `windows-1252` and Novis does
    /// not — the module doc's first departure, and the one a reader is most
    /// likely to think is a bug.
    #[test]
    fn ascii_latin1_and_windows_1252_are_three_different_answers() {
        // `0x80` is U+20AC in windows-1252, U+0080 in ISO-8859-1, and not
        // ASCII at all.
        assert_eq!(
            decode_exact(charset("Windows1252"), &[0x80]).unwrap(),
            "\u{20ac}"
        );
        assert_eq!(decode_exact(charset("Latin1"), &[0x80]).unwrap(), "\u{80}");
        assert_eq!(decode_exact(charset("Ascii"), &[0x80]), Err(0));

        // And the other way: the euro sign has a windows-1252 spelling and no
        // ISO-8859-1 one.
        assert_eq!(
            encode_exact(charset("Windows1252"), "\u{20ac}").unwrap(),
            [0x80]
        );
        assert_eq!(
            encode_exact(charset("Latin1"), "\u{20ac}"),
            Err((0, '\u{20ac}'))
        );
        assert_eq!(
            encode_exact(charset("Ascii"), "e\u{9}\u{7f}").unwrap(),
            b"e\t\x7f"
        );
    }

    /// UTF-16 is encoded here because the standard has no encoder for it, so
    /// both directions and both orders are pinned rather than inherited.
    #[test]
    fn utf16_round_trips_in_both_orders_and_refuses_a_lone_surrogate() {
        // U+1F600, which is a surrogate pair, after one BMP character.
        let text = "a\u{1f600}";
        let little = encode_exact(charset("Utf16Le"), text).unwrap();
        let big = encode_exact(charset("Utf16Be"), text).unwrap();
        assert_eq!(little, [0x61, 0x00, 0x3d, 0xd8, 0x00, 0xde]);
        assert_eq!(big, [0x00, 0x61, 0xd8, 0x3d, 0xde, 0x00]);
        assert_eq!(decode_exact(charset("Utf16Le"), &little).unwrap(), text);
        assert_eq!(decode_exact(charset("Utf16Be"), &big).unwrap(), text);

        // A high surrogate with nothing after it, and an odd trailing byte.
        // The offset counts units *consumed*, so the `a` before it is two.
        assert_eq!(
            decode_exact(charset("Utf16Le"), &[0x61, 0x00, 0x3d, 0xd8]),
            Err(2)
        );
        assert_eq!(
            decode_exact(charset("Utf16Le"), &[0x61, 0x00, 0x00]),
            Err(2)
        );
    }

    /// The delegated half, over one legacy encoding whose tables nothing here
    /// owns: a round trip, an unmappable character on the way out, and a
    /// malformed sequence on the way in.
    #[test]
    fn a_delegated_charset_converts_both_ways_and_refuses_what_it_cannot_say() {
        let jis = charset("ShiftJis");
        let text = "\u{3042}\u{3044}"; // あい
        let raw = encode_exact(jis, text).unwrap();
        assert_eq!(raw, [0x82, 0xa0, 0x82, 0xa2]);
        assert_eq!(decode_exact(jis, &raw).unwrap(), text);
        assert!(decode_exact(jis, &raw).is_ok());

        // Shift_JIS has no euro sign; the message names the character, so the
        // offset is the one in the *text*, past the two-byte あ.
        assert_eq!(encode_exact(jis, "\u{3042}\u{20ac}"), Err((3, '\u{20ac}')));

        // A lead byte with no trail byte after it.
        assert_eq!(decode_exact(jis, &[0x82, 0xa0, 0x82]), Err(2));
    }

    /// `fromBase32` reached the way a program reaches it: the three things a
    /// reader may change about the text without changing the octets, and the
    /// four it may not.
    ///
    /// The refusals are counted rather than read off one line, because what
    /// matters here is that **one value has one spelling** — a decoder that
    /// accepted a second `MZXW7` for `MZXW6`'s octets would let one secret be
    /// held twice under two names, and it would still look right on every row
    /// that decodes. The truncation offset is asserted against the group start
    /// rather than the text length, which is what that message reports.
    // covers: Core\Encoding::fromBase32
    #[test]
    fn one_value_has_one_base32_spelling() {
        let mut ctx = nvs_runtime::Ctx::buffered();
        let read = |ctx: &mut nvs_runtime::Ctx, text: &str| {
            let subject = OwnedValue::text(text);
            let answered =
                nvs_runtime::call(nvs_core_encoding_from_base32::HELPER, ctx, &[subject.get()]);
            let octets = answered.ok().map(|value| {
                owned(value)
                    .get()
                    .as_bytes()
                    .expect("a `bytes` answer")
                    .to_vec()
            });
            drop(subject);
            octets
        };

        // Case and canonical padding are the reader's to change, and the empty
        // string is the empty buffer.
        for text in ["MZXW6", "mzxw6", "MzXw6", "MZXW6==="] {
            assert_eq!(
                read(&mut ctx, text).as_deref(),
                Some(b"foo".as_slice()),
                "{text}"
            );
        }
        assert_eq!(read(&mut ctx, "").as_deref(), Some(b"".as_slice()));

        // A second spelling of the same octets, a symbol outside the alphabet,
        // padding that is not a group's worth, and a short final group.
        for text in ["MZXW7", "MZXW0YTB", "MZXW6=", "MZXW6YT8"] {
            assert!(read(&mut ctx, text).is_none(), "{text}");
            assert!(ctx.take_pending().is_some(), "{text} refused uncatchably");
        }

        // The truncation message names where the short group *starts*. The
        // text below is 17 symbols, its first two groups are whole, and the
        // third begins at 16 — a message reporting the length would say 17.
        assert!(read(&mut ctx, "MZXW6YTBMZXW6YTBM").is_none());
        let message = ctx.take_pending().expect("a catchable refusal");
        assert!(
            message.contains("group starting at offset 16"),
            "the truncation offset is the group start, not the length: {message}"
        );
    }

    /// `fromBase64` reached the way a program reaches it: the one form it
    /// reads, and the four near misses a caller arrives with.
    ///
    /// Each refusal is asserted for the reason it names rather than only for
    /// happening, because the standard and URL-safe forms differ in exactly
    /// two things — the two symbols outside the letters and digits, and the
    /// padding — and those are the two a caller confuses. A decoder that said
    /// "not base64" to both sends the caller to check the wrong half. The
    /// length reason is reachable here only for a symbol left over after whole
    /// groups, since every other short text is missing its padding first.
    // covers: Core\Encoding::fromBase64
    #[test]
    fn base64_reads_one_alphabet_and_one_padding() {
        let mut ctx = nvs_runtime::Ctx::buffered();
        let read = |ctx: &mut nvs_runtime::Ctx, text: &str| {
            let subject = OwnedValue::text(text);
            let answered =
                nvs_runtime::call(nvs_core_encoding_from_base64::HELPER, ctx, &[subject.get()]);
            let octets = answered.ok().map(|value| {
                owned(value)
                    .get()
                    .as_bytes()
                    .expect("a `bytes` answer")
                    .to_vec()
            });
            drop(subject);
            octets
        };

        // A whole group, a short one padded to the group, and the empty text.
        assert_eq!(read(&mut ctx, "YWJj").as_deref(), Some(b"abc".as_slice()));
        assert_eq!(
            read(&mut ctx, "YWJjZA==").as_deref(),
            Some(b"abcd".as_slice())
        );
        assert_eq!(read(&mut ctx, "").as_deref(), Some(b"".as_slice()));

        // A second spelling of the same octets, the URL-safe alphabet, padding
        // left off, and the whitespace an older reader skipped.
        for text in ["YWJjZB==", "aGVsbG8-d29ybGQ_", "YWJ", "YWJj ZA=="] {
            assert!(read(&mut ctx, text).is_none(), "{text}");
            assert!(ctx.take_pending().is_some(), "{text} refused uncatchably");
        }

        // The URL-safe text is refused for the byte at offset 7 rather than
        // for its padding, and the unpadded one for its padding rather than
        // its alphabet.
        assert!(read(&mut ctx, "aGVsbG8-d29ybGQ_").is_none());
        let alphabet = ctx.take_pending().expect("a catchable refusal");
        assert!(
            alphabet.contains("0x2d at offset 7"),
            "the URL-safe symbol is named where it sits: {alphabet}"
        );
        assert!(read(&mut ctx, "YWJ").is_none());
        let padding = ctx.take_pending().expect("a catchable refusal");
        assert!(
            padding.contains("`=` padding is missing"),
            "an unpadded group is a padding reason: {padding}"
        );

        // A symbol left over after whole groups is the length reason, and one
        // of them is counted as one symbol.
        assert!(read(&mut ctx, "a").is_none());
        let length = ctx.take_pending().expect("a catchable refusal");
        assert!(
            length.contains("it measures 1 symbol,"),
            "one leftover symbol is counted in the singular: {length}"
        );
    }

    /// `fromBase64Url` reached the way a program reaches it: the alphabet a
    /// web address carries, and the standard form's three characters arriving
    /// where they do not belong.
    ///
    /// The unpadded form is where a decoder is tempted to be helpful, since
    /// `=` is harmless to strip and `+` is one table entry away from `-`. It
    /// is not helpful: a token compared as text and used as bytes must have
    /// one spelling, so each of those is refused and the message names which
    /// of the two differences it was.
    // covers: Core\Encoding::fromBase64Url
    #[test]
    fn base64url_reads_the_web_alphabet_and_refuses_padding() {
        let mut ctx = nvs_runtime::Ctx::buffered();
        let read = |ctx: &mut nvs_runtime::Ctx, text: &str| {
            let subject = OwnedValue::text(text);
            let answered = nvs_runtime::call(
                nvs_core_encoding_from_base64_url::HELPER,
                ctx,
                &[subject.get()],
            );
            let octets = answered.ok().map(|value| {
                owned(value)
                    .get()
                    .as_bytes()
                    .expect("a `bytes` answer")
                    .to_vec()
            });
            drop(subject);
            octets
        };

        // Its own two symbols, a whole group, a short group that simply stops
        // where it stops, and the empty text.
        assert_eq!(
            read(&mut ctx, "aGVsbG8-d29ybGQ_").as_deref(),
            Some(b"hello>world?".as_slice())
        );
        assert_eq!(read(&mut ctx, "YWJj").as_deref(), Some(b"abc".as_slice()));
        assert_eq!(read(&mut ctx, "YWI").as_deref(), Some(b"ab".as_slice()));
        assert_eq!(read(&mut ctx, "").as_deref(), Some(b"".as_slice()));

        // A second spelling of the same octets, the standard alphabet, the
        // padding that form writes, and whitespace.
        for text in ["YWJjZB", "aGVsbG8+d29ybGQ/", "YWJjZA==", "YWJj ZA"] {
            assert!(read(&mut ctx, text).is_none(), "{text}");
            assert!(ctx.take_pending().is_some(), "{text} refused uncatchably");
        }

        // Which of the two differences: the padded text is refused for its
        // padding rather than for its alphabet, and the `+` for the byte at
        // offset 7 rather than for the length its group then has.
        assert!(read(&mut ctx, "YWJjZA==").is_none());
        let padded = ctx.take_pending().expect("a catchable refusal");
        assert!(
            padded.contains("it is padded"),
            "padding is named as the difference: {padded}"
        );
        assert!(read(&mut ctx, "aGVsbG8+d29ybGQ/").is_none());
        let alphabet = ctx.take_pending().expect("a catchable refusal");
        assert!(
            alphabet.contains("0x2b at offset 7"),
            "the standard symbol is named where it sits: {alphabet}"
        );
    }

    /// `fromHex` reached the way a program reaches it: every octet has exactly
    /// two spellings, and nothing else is one.
    ///
    /// The round trip is swept over all 256 values rather than read off a
    /// handful, because case folding is the one thing this decoder does and a
    /// table that folds all but one entry still prints plausibly on any line
    /// somebody looks at. The two refusals are asserted for which reason they
    /// name: the digit count is checked before the digits are, so a separator
    /// between the pairs is the odd-count reason when it makes the count odd
    /// and the digit reason when it does not, and a caller told the wrong one
    /// goes looking in the wrong half of their text.
    // covers: Core\Encoding::fromHex
    #[test]
    fn hex_reads_two_spellings_of_every_octet_and_nothing_else() {
        let mut ctx = nvs_runtime::Ctx::buffered();
        let read = |ctx: &mut nvs_runtime::Ctx, text: &str| {
            let subject = OwnedValue::text(text);
            let answered =
                nvs_runtime::call(nvs_core_encoding_from_hex::HELPER, ctx, &[subject.get()]);
            let octets = answered.ok().map(|value| {
                owned(value)
                    .get()
                    .as_bytes()
                    .expect("a `bytes` answer")
                    .to_vec()
            });
            drop(subject);
            octets
        };

        // Every octet, in both of its spellings, and the empty text.
        for octet in 0..=u8::MAX {
            let lower = format!("{octet:02x}");
            let upper = lower.to_ascii_uppercase();
            assert_eq!(read(&mut ctx, &lower).as_deref(), Some([octet].as_slice()));
            assert_eq!(read(&mut ctx, &upper).as_deref(), Some([octet].as_slice()));
        }
        assert_eq!(read(&mut ctx, "").as_deref(), Some(b"".as_slice()));

        // A count no pair can fill, a prefix, a separator, and a trailing
        // newline.
        for text in ["abc", "0xff", "ab:cd", "ff\n"] {
            assert!(read(&mut ctx, text).is_none(), "{text}");
            assert!(ctx.take_pending().is_some(), "{text} refused uncatchably");
        }

        // `ab:cd` is five characters long, so it is the odd-count reason;
        // `0xff` is four, so its `0x` is read as digits and refused as such.
        assert!(read(&mut ctx, "ab:cd").is_none());
        let odd = ctx.take_pending().expect("a catchable refusal");
        assert!(
            odd.contains("odd number of digits"),
            "the count is checked before the digits: {odd}"
        );
        assert!(read(&mut ctx, "0xff").is_none());
        let digits = ctx.take_pending().expect("a catchable refusal");
        assert!(
            digits.contains("only the digits"),
            "an even count is refused on its digits: {digits}"
        );
    }

    /// `toBase64Url` reached the way a program reaches it. What this member
    /// promises is text a URL carries untouched, so the three characters that
    /// would break that promise are swept for over every byte value rather
    /// than read off one sample: `+` and `/` are reached only by the two
    /// highest sextets, and an alphabet left unswapped spells most buffers
    /// identically to [`nvs_core_encoding_to_base64`]. The unpadded length is
    /// pinned beside them, since dropping the padding is the other half of
    /// the difference and a residue left padded is still URL-safe text.
    // covers: Core\Encoding::toBase64Url
    #[test]
    fn base64_url_writes_no_padding_and_nothing_a_url_rereads() {
        let mut ctx = nvs_runtime::Ctx::buffered();
        let spell = |ctx: &mut nvs_runtime::Ctx, octets: &[u8]| {
            let subject = OwnedValue::bytes(NvsStr::new(octets));
            let answered = owned(
                nvs_runtime::call(
                    nvs_core_encoding_to_base64_url::HELPER,
                    ctx,
                    &[subject.get()],
                )
                .expect("every buffer has a spelling"),
            );
            answered
                .get()
                .as_text()
                .expect("a `string` answer")
                .to_owned()
        };

        // The empty buffer, one buffer per residue, and RFC 4648 § 5's two
        // symbols where RFC 4648 § 4 writes `+` and `/`.
        assert_eq!(spell(&mut ctx, b""), "");
        assert_eq!(spell(&mut ctx, b"abc"), "YWJj");
        assert_eq!(spell(&mut ctx, b"ab"), "YWI");
        assert_eq!(spell(&mut ctx, b"a"), "YQ");
        assert_eq!(spell(&mut ctx, &[0xfb, 0xff]), "-_8");
        assert_eq!(spell(&mut ctx, &[0xff, 0xff, 0xff]), "____");

        // Every length to 64: the unpadded length, nothing a URL rereads, and
        // the round trip. A single leftover character is a length no group
        // arithmetic can produce, so it is asserted as impossible rather than
        // as one more arithmetic identity.
        for length in 0..64_usize {
            let octets: Vec<u8> = (0..length)
                .map(|at| u8::try_from(at * 13 % 256).expect("a residue of 256 fits a `u8`"))
                .collect();
            let spelled = spell(&mut ctx, &octets);
            assert_eq!(spelled.len(), length.div_ceil(3) * 4 - (3 - length % 3) % 3);
            assert_ne!(spelled.len() % 4, 1, "{length} octets gave {spelled}");
            assert!(
                !spelled.contains(['+', '/', '=']),
                "{length} octets gave {spelled}"
            );

            let text = OwnedValue::text(&spelled);
            let read = owned(
                nvs_runtime::call(
                    nvs_core_encoding_from_base64_url::HELPER,
                    &mut ctx,
                    &[text.get()],
                )
                .expect("`toBase64Url`'s answer is text `fromBase64Url` reads"),
            );
            assert_eq!(
                read.get().as_bytes(),
                Some(octets.as_slice()),
                "{length} octets"
            );
        }
    }

    /// `toBase64` reached the way a program reaches it. The three residues a
    /// group can end on are what this member is written around, so all three
    /// are pinned by length as well as by text: an encoder that pads the
    /// wrong one still spells the aligned case correctly, and every sample a
    /// person picks by hand is likely to be aligned. `+` and `/` are asserted
    /// to be present, because RFC 4648 § 4's alphabet is the whole difference from
    /// [`nvs_core_encoding_to_base64_url`] and a table swapped for that one
    /// answers text a URL reader accepts and `fromBase64` does not.
    // covers: Core\Encoding::toBase64
    #[test]
    fn base64_pads_every_residue_and_writes_the_standard_alphabet() {
        let mut ctx = nvs_runtime::Ctx::buffered();
        let spell = |ctx: &mut nvs_runtime::Ctx, octets: &[u8]| {
            let subject = OwnedValue::bytes(NvsStr::new(octets));
            let answered = owned(
                nvs_runtime::call(nvs_core_encoding_to_base64::HELPER, ctx, &[subject.get()])
                    .expect("every buffer has a spelling"),
            );
            answered
                .get()
                .as_text()
                .expect("a `string` answer")
                .to_owned()
        };

        // The empty buffer, and one buffer per residue: none, one `=` and
        // two, spelled out so the padding is read rather than counted.
        assert_eq!(spell(&mut ctx, b""), "");
        assert_eq!(spell(&mut ctx, b"abc"), "YWJj");
        assert_eq!(spell(&mut ctx, b"ab"), "YWI=");
        assert_eq!(spell(&mut ctx, b"a"), "YQ==");

        // RFC 4648 § 4's two symbols, which are the whole difference from the URL-safe
        // alphabet, and the high bits that reach them.
        assert_eq!(spell(&mut ctx, &[0xfb, 0xff]), "+/8=");
        assert_eq!(spell(&mut ctx, &[0xff, 0xff, 0xff]), "////");

        // Every length to 64, against the group arithmetic and `fromBase64`.
        // The length is asserted apart from the round trip because a decoder
        // that tolerates its own encoder's mistake hides both halves.
        for length in 0..64_usize {
            let octets: Vec<u8> = (0..length)
                .map(|at| u8::try_from(at * 11 % 256).expect("a residue of 256 fits a `u8`"))
                .collect();
            let spelled = spell(&mut ctx, &octets);
            assert_eq!(spelled.len(), length.div_ceil(3) * 4, "{length} octets");
            assert_eq!(
                spelled.len() - spelled.trim_end_matches('=').len(),
                (3 - length % 3) % 3,
                "{length} octets padded wrongly: {spelled}"
            );

            let text = OwnedValue::text(&spelled);
            let read = owned(
                nvs_runtime::call(
                    nvs_core_encoding_from_base64::HELPER,
                    &mut ctx,
                    &[text.get()],
                )
                .expect("`toBase64`'s answer is text `fromBase64` reads"),
            );
            assert_eq!(
                read.get().as_bytes(),
                Some(octets.as_slice()),
                "{length} octets"
            );
        }
    }

    /// `toBase32` reached the way a program reaches it. A group is five
    /// octets, so the five residues a buffer can end on are what this member
    /// is written around: each is pinned by text, from RFC 4648 § 10's
    /// vectors, and every length to 64 by the unpadded arithmetic, since an
    /// encoder that pads, or rounds a short group the wrong way, still spells
    /// every aligned sample right. The alphabet is asserted as a *set* over a
    /// sweep of all 256 values, because RFC 4648 § 6's alphabet skips `0`, `1`, `8` and
    /// `9` and a table off by one there answers text that reads plausibly and
    /// that `fromBase32` refuses.
    // covers: Core\Encoding::toBase32
    #[test]
    fn base32_spells_every_residue_unpadded_in_the_upper_case_alphabet() {
        let mut ctx = nvs_runtime::Ctx::buffered();
        let spell = |ctx: &mut nvs_runtime::Ctx, octets: &[u8]| {
            let subject = OwnedValue::bytes(NvsStr::new(octets));
            let answered = owned(
                nvs_runtime::call(nvs_core_encoding_to_base32::HELPER, ctx, &[subject.get()])
                    .expect("every buffer has a spelling"),
            );
            answered
                .get()
                .as_text()
                .expect("a `string` answer")
                .to_owned()
        };

        // RFC 4648 § 10's vectors with the padding taken off: one per residue, and the
        // sixth octet that opens a second group.
        for (octets, spelled) in [
            (b"".as_slice(), ""),
            (b"f", "MY"),
            (b"fo", "MZXQ"),
            (b"foo", "MZXW6"),
            (b"foob", "MZXW6YQ"),
            (b"fooba", "MZXW6YTB"),
            (b"foobar", "MZXW6YTBOI"),
        ] {
            assert_eq!(spell(&mut ctx, octets), spelled);
        }

        // Every octet value in one buffer, and the alphabet read off the
        // answer as a set: exactly RFC 4648 § 6's thirty-two symbols, and no `=`.
        let every: Vec<u8> = (0..=255_u8).collect();
        let swept = spell(&mut ctx, &every);
        assert_eq!(
            swept.len(),
            410,
            "2048 bits are 409 whole symbols and one short"
        );
        let mut seen: Vec<char> = swept.chars().collect();
        seen.sort_unstable();
        seen.dedup();
        assert_eq!(
            seen.into_iter().collect::<String>(),
            "234567ABCDEFGHIJKLMNOPQRSTUVWXYZ"
        );

        // Every length to 64, against the unpadded arithmetic and
        // `fromBase32`, asserted apart for the same reason as base64's: a
        // decoder tolerating its own encoder's mistake hides both halves.
        for length in 0..64_usize {
            let octets: Vec<u8> = (0..length)
                .map(|at| u8::try_from(at * 13 % 256).expect("a residue of 256 fits a `u8`"))
                .collect();
            let spelled = spell(&mut ctx, &octets);
            assert_eq!(spelled.len(), (length * 8).div_ceil(5), "{length} octets");

            let text = OwnedValue::text(&spelled);
            let read = owned(
                nvs_runtime::call(
                    nvs_core_encoding_from_base32::HELPER,
                    &mut ctx,
                    &[text.get()],
                )
                .expect("`toBase32`'s answer is text `fromBase32` reads"),
            );
            assert_eq!(
                read.get().as_bytes(),
                Some(octets.as_slice()),
                "{length} octets"
            );
        }
    }

    /// `toHex` reached the way a program reaches it: the spelling is swept
    /// over all 256 values rather than read off a handful, because a nibble
    /// table with one wrong entry prints plausibly on every line somebody
    /// looks at and only shows up on the value it misspells. The sweep also
    /// pins the two halves in order — a table indexed high nibble first and
    /// then low is what makes `0x1f` read as `f1` — and the length, because a
    /// member that drops a leading zero answers text `fromHex` cannot read.
    // covers: Core\Encoding::toHex
    #[test]
    fn hex_spells_every_octet_as_two_lowercase_digits() {
        let mut ctx = nvs_runtime::Ctx::buffered();
        let spell = |ctx: &mut nvs_runtime::Ctx, octets: &[u8]| {
            let subject = OwnedValue::bytes(NvsStr::new(octets));
            let answered = owned(
                nvs_runtime::call(nvs_core_encoding_to_hex::HELPER, ctx, &[subject.get()])
                    .expect("every octet has a spelling"),
            );
            answered
                .get()
                .as_text()
                .expect("a `string` answer")
                .to_owned()
        };

        // Every octet alone, against the same two digits written another way.
        for octet in 0..=u8::MAX {
            let spelled = spell(&mut ctx, &[octet]);
            assert_eq!(spelled, format!("{octet:02x}"), "{octet}");
            assert_eq!(spelled.len(), 2, "{octet}");
            assert!(
                spelled
                    .bytes()
                    .all(|digit| digit.is_ascii_digit() || (b'a'..=b'f').contains(&digit)),
                "{octet} spelled {spelled}"
            );
        }

        // The empty buffer, the order of the two nibbles, and a zero octet in
        // the middle: a buffer is octets rather than a C string, so nothing
        // ends at one.
        assert_eq!(spell(&mut ctx, b""), "");
        assert_eq!(spell(&mut ctx, &[0x1f, 0xf1]), "1ff1");
        assert_eq!(spell(&mut ctx, &[0x41, 0x00, 0x42]), "410042");

        // Twice the buffer's length, over a whole sweep rather than one
        // buffer, and readable by `fromHex` — the two members are one round
        // trip and a spelling neither side rejects is the only useful one.
        for length in 0..64_usize {
            let octets: Vec<u8> = (0..length)
                .map(|at| u8::try_from(at * 7 % 256).expect("a residue of 256 fits a `u8`"))
                .collect();
            let spelled = spell(&mut ctx, &octets);
            assert_eq!(spelled.len(), length * 2, "{length} octets");

            let text = OwnedValue::text(&spelled);
            let read = owned(
                nvs_runtime::call(nvs_core_encoding_from_hex::HELPER, &mut ctx, &[text.get()])
                    .expect("`toHex`'s answer is text `fromHex` reads"),
            );
            assert_eq!(
                read.get().as_bytes(),
                Some(octets.as_slice()),
                "{length} octets"
            );
        }
    }

    /// `encodeText` reached the way a program reaches it, for the reason
    /// [`decoding_answers_the_text_and_names_the_offset_it_stopped_at`] gives.
    /// The refusal names the character as well as the offset, and both halves
    /// are asserted: a message quoting the wrong character sends a caller to
    /// fix a field that was never the problem, and the offset is counted in
    /// the *text*, so a character past a multi-byte one is the trap.
    // covers: Core\Encoding::encodeText
    #[test]
    fn encoding_answers_the_octets_and_names_the_character_it_cannot_spell() {
        let mut ctx = nvs_runtime::Ctx::buffered();
        let case = |name: &str| {
            let index = CHARSET
                .cases
                .iter()
                .position(|(case, _)| *case == name)
                .expect("a declared case");
            Value::int(i64::try_from(index).expect("a case index fits an `i64`"))
        };

        for (text, charset, octets) in [
            ("", "Utf8", &b""[..]),
            ("nvs", "Ascii", b"nvs".as_slice()),
            ("\u{e9}", "Utf8", &[0xc3, 0xa9][..]),
            ("\u{e9}", "Latin1", &[0xe9][..]),
            ("a", "Utf16Be", &[0x00, 0x61][..]),
            ("\u{20ac}", "Windows1252", &[0x80][..]),
        ] {
            let subject = OwnedValue::text(text);
            let answered = owned(
                nvs_runtime::call(
                    nvs_core_encoding_encode_text::HELPER,
                    &mut ctx,
                    &[subject.get(), case(charset)],
                )
                .expect("a text the charset spells encodes"),
            );
            assert_eq!(
                answered.get().as_bytes(),
                Some(octets),
                "{charset} over {text:?}"
            );
        }

        // The euro sign after a two-byte character: its offset is 2, which is
        // where it starts in the UTF-8 the `string` holds.
        for (text, charset, offset, character) in [
            ("\u{20ac}", "Latin1", 0_usize, '\u{20ac}'),
            ("\u{e9}\u{20ac}", "Latin1", 2, '\u{20ac}'),
            ("ok\u{1f600}", "Ascii", 2, '\u{1f600}'),
        ] {
            let subject = OwnedValue::text(text);
            let refused = nvs_runtime::call(
                nvs_core_encoding_encode_text::HELPER,
                &mut ctx,
                &[subject.get(), case(charset)],
            );
            assert!(refused.is_err(), "{charset} over {text:?}");
            let message = ctx.take_pending().expect("a catchable refusal");
            assert!(
                message.contains(&format!("at offset {offset} ")),
                "{charset} over {text:?} said {message}"
            );
            assert!(
                message.contains(&format!("'{character}'")),
                "{charset} over {text:?} said {message}"
            );
        }
    }

    /// `decodeText` reached the way a program reaches it rather than through
    /// [`decode_exact`] alone, so the argument walk, the answer's tag and the
    /// refusal's shape are pinned together. The message is asserted to carry
    /// the offset it stopped at, because a member reporting `0` for every
    /// input passes any test that only checks it threw, and that offset is
    /// what tells a caller which field of its input was corrupt.
    // covers: Core\Encoding::decodeText
    #[test]
    fn decoding_answers_the_text_and_names_the_offset_it_stopped_at() {
        let mut ctx = nvs_runtime::Ctx::buffered();

        // A case's position in `CHARSET` is the integer a program passes, per
        // `charset_of` — the same roster identity `CHARSET` documents.
        let case = |name: &str| {
            let index = CHARSET
                .cases
                .iter()
                .position(|(case, _)| *case == name)
                .expect("a declared case");
            Value::int(i64::try_from(index).expect("a case index fits an `i64`"))
        };

        // The empty buffer answers the empty string, and each of the five
        // schemes this module decodes itself answers its own table's text.
        for (octets, charset, text) in [
            (&b""[..], "Utf8", ""),
            (b"nvs".as_slice(), "Ascii", "nvs"),
            (&[0xc3, 0xa9][..], "Utf8", "\u{e9}"),
            (&[0xe9][..], "Latin1", "\u{e9}"),
            (&[0x61, 0x00][..], "Utf16Le", "a"),
            (&[0x80][..], "Windows1252", "\u{20ac}"),
        ] {
            let subject = OwnedValue::bytes(NvsStr::new(octets));
            let answered = owned(
                nvs_runtime::call(
                    nvs_core_encoding_decode_text::HELPER,
                    &mut ctx,
                    &[subject.get(), case(charset)],
                )
                .expect("a buffer the charset reads decodes"),
            );
            assert_eq!(
                answered.get().as_text(),
                Some(text),
                "{charset} over {octets:?}"
            );
        }

        // The refusal, at three different offsets so the number is read off
        // the input rather than off a constant. A lone `0xff` is UTF-8 at no
        // position; the second is valid for two characters and then not; the
        // third counts UTF-16 in the units it consumed.
        for (octets, charset, offset) in [
            (&[0xff][..], "Utf8", 0_usize),
            (&[0x61, 0xc3, 0xa9, 0xff][..], "Utf8", 3),
            (&[0x61, 0x00, 0x3d, 0xd8][..], "Utf16Le", 2),
        ] {
            let subject = OwnedValue::bytes(NvsStr::new(octets));
            let refused = nvs_runtime::call(
                nvs_core_encoding_decode_text::HELPER,
                &mut ctx,
                &[subject.get(), case(charset)],
            );
            assert!(refused.is_err(), "{charset} over {octets:?}");
            let message = ctx.take_pending().expect("a catchable refusal");
            assert!(
                message.contains(&format!("at offset {offset} ")),
                "{charset} over {octets:?} said {message}"
            );
        }
    }

    /// `isValidText` reached the way a program reaches it rather than through
    /// [`decode_exact`] alone, so the argument walk and the answer's tag are
    /// pinned together with the verdict. Every case also asserts that nothing
    /// is left pending, because a member that threw where it owes a `false`
    /// still satisfies a test that only reads the value it answered. The
    /// sweep counts over the whole octet range rather than naming a byte:
    /// `Latin1` is total, so a member that grew a hole in it fails here while
    /// every hand-picked row still passes.
    // covers: Core\Encoding::isValidText
    #[test]
    fn validity_answers_a_bool_for_every_buffer_and_never_refuses() {
        let mut ctx = nvs_runtime::Ctx::buffered();

        // A case's position in `CHARSET` is the integer a program passes, per
        // `charset_of` — the same roster identity `CHARSET` documents.
        let case = |name: &str| {
            let index = CHARSET
                .cases
                .iter()
                .position(|(case, _)| *case == name)
                .expect("a declared case");
            Value::int(i64::try_from(index).expect("a case index fits an `i64`"))
        };
        let asked = |ctx: &mut nvs_runtime::Ctx, octets: &[u8], charset: &str| {
            let subject = OwnedValue::bytes(NvsStr::new(octets));
            let answered = nvs_runtime::call(
                nvs_core_encoding_is_valid_text::HELPER,
                ctx,
                &[subject.get(), case(charset)],
            )
            .expect("the member answers rather than refusing");
            assert!(
                ctx.take_pending().is_none(),
                "{charset} over {octets:?} left a refusal behind"
            );
            drop(subject);
            answered.as_bool().expect("a `bool` answer")
        };

        // The empty buffer is text in every charset, and each refusal
        // `decodeText` has a case for is a `false` here: a byte no sequence
        // starts with, a buffer that ends mid-character, and a UTF-16 unit
        // with no pair.
        for (octets, charset, valid) in [
            (&b""[..], "Utf8", true),
            (b"nvs".as_slice(), "Ascii", true),
            (&[0xc3, 0xa9][..], "Utf8", true),
            (&[0xff][..], "Utf8", false),
            (&[0x61, 0xc3, 0xa9, 0xff][..], "Utf8", false),
            (&[0xc3][..], "Utf8", false),
            (&[0x80][..], "Ascii", false),
            (&[0x61, 0x00][..], "Utf16Le", true),
            (&[0x61, 0x00, 0x3d, 0xd8][..], "Utf16Le", false),
            (&[0x61, 0x00, 0x3d][..], "Utf16Le", false),
        ] {
            assert_eq!(
                asked(&mut ctx, octets, charset),
                valid,
                "{charset} over {octets:?}"
            );
        }

        // ISO-8859-1 gives all 256 octets a meaning, so the member answers
        // `true` for every one of them; UTF-8 reads exactly the 128 below
        // `0x80` on their own.
        let mut latin1 = 0_usize;
        let mut utf8 = 0_usize;
        for octet in 0..=u8::MAX {
            latin1 += usize::from(asked(&mut ctx, &[octet], "Latin1"));
            utf8 += usize::from(asked(&mut ctx, &[octet], "Utf8"));
        }
        assert_eq!(latin1, 256, "ISO-8859-1 reads every octet alone");
        assert_eq!(utf8, 128, "UTF-8 reads the ASCII octets alone");
    }

    #[test]
    fn a_quoted_operand_is_bounded() {
        let long = "a".repeat(SHOWN_CHARS * 2);
        let quoted = shown(&long);
        assert_eq!(quoted.chars().count(), SHOWN_CHARS + 1);
        assert!(quoted.ends_with('…'));
        assert_eq!(shown("ff"), "ff");
    }
}
