//! `Core\Str`, over `nvs_runtime`'s reference-counted `NvsStr`.
//!
//! Every member here is pure (`rule:core-api/shape-rules` R3). A member whose
//! subject and result are both a `string` owns its subject
//! (`rule:types/a-replaced-value-is-changed-in-place`): its `check` reads the
//! arguments and throws, and its `apply` changes a sole subject in its own
//! allocation. A cutting member moves the subject's ends ([`kept`]), an
//! extending one writes into its room ([`extended`]), and a rewriting one
//! writes over it or copies its built result into it ([`rewritten`]).
//! [`nvs_core_str_split()`] owns its subject too: with a positive `limit`, its
//! last piece is the subject with its start moved. Every other member borrows
//! its subject.
//!
//! # `string` is valid UTF-8, so this module never validates
//!
//! `rule:types/bytes` guarantees a
//! `string`'s bytes are valid UTF-8, which is what lets every member below
//! reach for `&str` operations directly. [`text`] is the one place an argument
//! becomes one, and it checks the **tag** and nothing else: the guarantee is a
//! property of that tag, discharged once behind one `unsafe` in
//! `nvs_runtime`'s `string` module (its § *Reading the payload as text*).
//! Re-deriving it here would be an O(n) pass per argument at every call site
//! in this file, over a buffer the runtime already holds the answer for — and
//! a debug build re-validates inside that one reader, so a producer that ever
//! broke the invariant fails the suite rather than being caught a member at a
//! time.
//!
//! The wrong *tag* is still reported, as a contained `FATAL` rather than a
//! `panic!`: it means the checker let a call through it should have refused,
//! and `rule:errors/escalation-ladder`'s ladder wants such a bug reported, not left to take the
//! process down.
//!
//! # A result is written once
//!
//! A member that builds its result **writes it straight into the allocation it
//! is answered from**, through [`built`] and `nvs_runtime`'s `NvsStr::build`.
//! Accumulating into a `String` and copying it with [`produced`] allocates
//! twice and copies every byte twice. [`produced`] stays for a result that is
//! already a borrowed slice of an argument, where that copy is the only one.
//!
//! An owning member on a sole subject builds less. A cut, a pad, a repeat, an
//! ASCII case change, an ASCII `reverse`, and a `replaceRange` or
//! `upperFirst`/`lowerFirst` whose new bytes are no longer than the old ones
//! allocate nothing. Any other rewrite builds its result once and copies it
//! into the subject's allocation when it fits: one copy of the result, and the
//! subject's allocation is kept. On a shared subject, `repeat`,
//! `padStart`/`padEnd` and `reverse` know their length exactly and allocate
//! exactly once, which `tests/allocation_policy.rs` holds them to. `replace`
//! starts the writer at its subject's length and lets it grow by the same
//! doubling the `String` did, so a guess that is wrong costs what it always
//! cost and never the final copy.
//!
//! **Buying an exact length with a second pass is a loss, and was measured as
//! one** — twice, which is why it is written down rather than left to be
//! rediscovered. Counting `replace`'s matches before writing them took
//! `05-string-replace` from 0.92× to 0.74× against PHP; walking a cycle of
//! `padEnd`'s padding to measure what a second walk then wrote took
//! `07-string-normalize` from 0.50× to 0.45×. A read is not free, and at these
//! sizes it is not cheaper than the `memcpy` it saves. Both are arithmetic now.
//!
//! **`join` writes at a guessed capacity**, because its length costs a walk of
//! the subject's slots, which is the expensive half of the member. The writer
//! grows two or three times per call, and measured 90.0 ms of work where a
//! `String` copied at the end measured 87.3. A `Vec` of borrowed pieces spends
//! an allocation per call (105.1), and measuring first walks the slots twice
//! (92.5). The `String` is not taken back for its 3%: it grows without asking
//! the request's memory ceiling, so one call over shared elements reached 61x
//! that ceiling (`rule:programs/memory-priority`).
//!
//! Every length that *is* computed goes through `nvs_runtime::affordable`,
//! which is the one seam a per-request ceiling attaches to. That seam refuses
//! only a size past `isize::MAX`, so a member whose capacity is a **count off
//! its call site** — `repeat`, `padStart`, `padEnd` — writes through
//! [`built_fallibly`] and asks the allocator as well, rather than aborting the
//! process on a count the seam allowed and the machine cannot serve.
//!
//! # Granularity is decided elsewhere, and read from one place
//!
//! `length`, `at` and `padStart`/`padEnd`'s `$length` all count in
//! [`crate::granularity::DEFAULT`] — `rule:types/string-is-utf8`'s answer, stated in that
//! module and in that rule, never restated here. Every other member is
//! granularity-independent.
//!
//! # Case conversion is Unicode's, not PHP's
//!
//! `lower`/`upper`/`upperFirst`/`lowerFirst` use Rust's full Unicode case
//! mappings, so they answer for `straße`/`ÄRGER` what PHP's `mb_strtoupper`
//! answers and *not* what its byte-wise `strtolower`/`ucfirst` do. Each Novis
//! member replaces both PHP spellings on
//! purpose (R13: "no member takes an encoding argument"), so the byte-wise
//! behaviour has no surviving spelling to be compatible with.
//!
//! # No character-class members
//!
//! A test of which characters a string contains has no member and no class
//! of its own: it is what `Core\Regex` is for, and an all-letters test is
//! `Regex::matches($s, "^\\p{L}+$")`. An all-digits test is a type question
//! and so an `as`: `$s as ?uint != null` (`rule:expressions/nullable-conversion`).
//! Members for these would bring ASCII-only meanings into a type whose unit is
//! the grapheme.

use std::cmp::Ordering;

use nvs_runtime::holes::Piece;
use nvs_runtime::{Fault, HelperResult, NvsArray, NvsStr, Room, Run, StrWriter, Tag, Value};
use unicode_normalization::UnicodeNormalization;

use crate::registry::{
    CaseDoc, ClassDoc, Const, CoreClass, CoreEnum, CoreMethod, CoreOption, CoreTy, EnumDoc,
    ErrorDoc, MethodDoc, ParamDoc, Qual, TextOrigin,
};

// ============================================================================
// Registration — this class's rows, and where its symbols live
// ============================================================================

/// `Core\Str::NormalForm`'s fully-qualified name, written once for
/// [`NORMAL_FORM`], for the registry row that takes one, and for the message
/// quoting it.
pub(crate) const NORMAL_FORM_NAME: &str = r"Core\Str::NormalForm";

/// `Core\Str::length`'s reference card (`rule:core-api/reference-card`) — the first member
/// documented in the registry, and the simplest: one parameter, no options,
/// nothing thrown.
const LENGTH_DOC: MethodDoc = MethodDoc {
    short: "Counts the graphemes in `$s`. A grapheme is what a person counts as one character, \
            so a letter with a combining accent counts once. Every `Core\\Str` function counts \
            in graphemes. The result is never a byte count.",
    params: &[ParamDoc {
        name: "s",
        desc: "The string to measure.",
        shape: &[],
    }],
    ret: "The number of graphemes. The empty string gives `0`.",
    errors: &[],
};

/// `Core\Str::NormalForm` — UAX #15's four normal forms, and the only
/// argument [`nvs_core_str_normalize`] takes beside its subject.
///
/// The order is the one the two axes fall out in: composed before
/// decomposed, canonical before compatibility. The
/// integers are each case's own constant, written out rather than
/// auto-incremented, per [`CoreEnum::cases`], and they are **ABI** —
/// [`normal_form_of`] indexes this table with the integer compiled code
/// wrote, so reordering the list is a behaviour change rather than a cosmetic
/// one.
pub(crate) const NORMAL_FORM: CoreEnum = CoreEnum {
    name: NORMAL_FORM_NAME,
    cases: &[("Nfc", 0), ("Nfd", 1), ("Nfkc", 2), ("Nfkd", 3)],
    doc: Some(&NORMAL_FORM_DOC),
};

/// [`NORMAL_FORM`]'s reference card — `rule:core-api/reference-card`.
const NORMAL_FORM_DOC: EnumDoc = EnumDoc {
    short: "The four Unicode normal forms (UAX #15) that `Core\\Str::normalize` can change text \
            into. A form is either composed or decomposed, and either canonical or compatibility.",
    cases: &[
        CaseDoc {
            name: "Nfc",
            desc: "Canonical composition. `é` is one code point. Only canonically equivalent \
                   text becomes the same string. Use this form to store and compare text.",
        },
        CaseDoc {
            name: "Nfd",
            desc: "Canonical decomposition. `é` is `e` followed by a combining acute accent. Only \
                   canonically equivalent text becomes the same string.",
        },
        CaseDoc {
            name: "Nfkc",
            desc: "Compatibility composition. This is `Nfc`, and it also changes a character \
                   that only looks like another one into that character, such as `ﬁ` or `①`. \
                   This change cannot be undone.",
        },
        CaseDoc {
            name: "Nfkd",
            desc: "Compatibility decomposition. This is `Nfd`, and it also changes the same \
                   look-alike characters that `Nfkc` changes.",
        },
    ],
};

/// `Core\Str`'s class card — `rule:core-api/reference-card`.
const CARD: ClassDoc = ClassDoc {
    short: "Functions for text: measure it, search it, cut it, change its case and build new \
            strings. Every position and length counts characters the way a person sees them, \
            so an accented letter or an emoji counts as one.",
};

/// `Core\Str`'s registry rows.
///
/// Declared beside the implementations rather than in one flat table, so
/// adding a member touches this file and nothing else. [`crate::registry`]'s
/// `CLASSES` lists this const; that list grows one line per *class*, never one
/// per member.
///
/// # `rule:security/unclassified-parameter-refuses-tainted`'s classification, over this class
///
/// [`Qual`]'s own docs hold the rule every class is classified by. Applied
/// here it lands three ways, and the third is the only one that is not
/// mechanical:
///
/// * **Neutral** wherever the answer is a `bool`, a count or an ordering —
///   `length`, `isEmpty`, `contains`, `startsWith`, `endsWith`, `indexOf`,
///   `lastIndexOf`, `countOf`, `compare`, and `codePoints`, whose
///   `array<uint>` carries no byte of the subject that a sink could read.
/// * **Contagious** everywhere else, including the needle of a member that
///   answers a slice: `before`'s separator never appears in the answer, but
///   *which* slice is answered is the needle's doing, and laundering by
///   influence is not something this class is allowed to do. `join`'s parts
///   carry the mark on the array's element, because every entry's bytes are
///   in the answer; `CoreTy::classification` is what reads it through the
///   array.
/// * **Sink** on `format`'s template, which is one of `rule:core-api/shape-rules` R11's four
///   grammars — `rule:security/sink-predicate`'s corollary makes every one of
///   the four a sink, and the
///   variadic arguments it renders stay data.
// rank: 10
pub const CLASS: CoreClass = CoreClass {
    properties: &[],
    name: r"Core\Str",
    doc: Some(&CARD),
    methods: &[
        CoreMethod {
            name: "length",
            names: &["s"],
            params: &[CoreTy::Text(Qual::Neutral)],
            defaults: &[],
            return_ty: CoreTy::Uint,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_str_length",
            doc: Some(&LENGTH_DOC),
        },
        CoreMethod {
            name: "at",
            names: &["s", "index"],
            params: &[CoreTy::Text(Qual::Contagious), CoreTy::Int],
            defaults: &[],
            return_ty: CoreTy::Str,
            text: TextOrigin::Derived,
            symbol: "nvs_core_str_at",
            doc: Some(&AT_DOC),
        },
        CoreMethod {
            name: "isEmpty",
            names: &["s"],
            params: &[CoreTy::Text(Qual::Neutral)],
            defaults: &[],
            return_ty: CoreTy::Bool,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_str_is_empty",
            doc: Some(&IS_EMPTY_DOC),
        },
        CoreMethod {
            name: "contains",
            names: &["haystack", "needle"],
            params: &[
                CoreTy::Text(Qual::Neutral),
                CoreTy::Text(Qual::Neutral),
                CoreTy::Options(CASE_OPTIONS),
            ],
            defaults: &[],
            return_ty: CoreTy::Bool,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_str_contains",
            doc: Some(&CONTAINS_DOC),
        },
        CoreMethod {
            name: "startsWith",
            names: &["s", "prefix"],
            params: &[
                CoreTy::Text(Qual::Neutral),
                CoreTy::Text(Qual::Neutral),
                CoreTy::Options(CASE_OPTIONS),
            ],
            defaults: &[],
            return_ty: CoreTy::Bool,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_str_starts_with",
            doc: Some(&STARTS_WITH_DOC),
        },
        CoreMethod {
            name: "endsWith",
            names: &["s", "suffix"],
            params: &[
                CoreTy::Text(Qual::Neutral),
                CoreTy::Text(Qual::Neutral),
                CoreTy::Options(CASE_OPTIONS),
            ],
            defaults: &[],
            return_ty: CoreTy::Bool,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_str_ends_with",
            doc: Some(&ENDS_WITH_DOC),
        },
        CoreMethod {
            name: "slice",
            names: &["s", "offset", "length"],
            params: &[
                CoreTy::Text(Qual::Contagious),
                CoreTy::Int,
                CoreTy::Nullable(&CoreTy::Int),
            ],
            defaults: &[Const::Null],
            return_ty: CoreTy::Str,
            text: TextOrigin::Derived,
            symbol: "nvs_core_str_slice",
            doc: Some(&SLICE_DOC),
        },
        CoreMethod {
            name: "indexOf",
            names: &["haystack", "needle"],
            params: &[
                CoreTy::Text(Qual::Neutral),
                CoreTy::Text(Qual::Neutral),
                CoreTy::Options(INDEX_OF_OPTIONS),
            ],
            defaults: &[],
            return_ty: CoreTy::Nullable(&CoreTy::Uint),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_str_index_of",
            doc: Some(&INDEX_OF_DOC),
        },
        CoreMethod {
            name: "lastIndexOf",
            names: &["haystack", "needle"],
            params: &[
                CoreTy::Text(Qual::Neutral),
                CoreTy::Text(Qual::Neutral),
                CoreTy::Options(LAST_INDEX_OF_OPTIONS),
            ],
            defaults: &[],
            return_ty: CoreTy::Nullable(&CoreTy::Uint),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_str_last_index_of",
            doc: Some(&LAST_INDEX_OF_DOC),
        },
        CoreMethod {
            name: "countOf",
            names: &["haystack", "needle"],
            params: &[
                CoreTy::Text(Qual::Neutral),
                CoreTy::Text(Qual::Neutral),
                CoreTy::Options(CASE_OPTIONS),
            ],
            defaults: &[],
            return_ty: CoreTy::Uint,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_str_count_of",
            doc: Some(&COUNT_OF_DOC),
        },
        CoreMethod {
            name: "compare",
            names: &["a", "b"],
            params: &[
                CoreTy::Text(Qual::Neutral),
                CoreTy::Text(Qual::Neutral),
                CoreTy::Options(COMPARE_OPTIONS),
            ],
            defaults: &[],
            return_ty: CoreTy::Int,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_str_compare",
            doc: Some(&COMPARE_DOC),
        },
        CoreMethod {
            name: "equals",
            names: &["a", "b"],
            params: &[
                CoreTy::Text(Qual::Neutral),
                CoreTy::Text(Qual::Neutral),
                CoreTy::Options(EQUALS_OPTIONS),
            ],
            defaults: &[],
            return_ty: CoreTy::Bool,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_str_equals",
            doc: Some(&EQUALS_DOC),
        },
        CoreMethod {
            name: "before",
            names: &["s", "needle"],
            params: &[
                CoreTy::Text(Qual::Contagious),
                CoreTy::Text(Qual::Contagious),
                CoreTy::Options(AROUND_OPTIONS),
            ],
            defaults: &[],
            return_ty: CoreTy::Nullable(&CoreTy::Str),
            text: TextOrigin::Derived,
            symbol: "nvs_core_str_before",
            doc: Some(&BEFORE_DOC),
        },
        CoreMethod {
            name: "after",
            names: &["s", "needle"],
            params: &[
                CoreTy::Text(Qual::Contagious),
                CoreTy::Text(Qual::Contagious),
                CoreTy::Options(AROUND_OPTIONS),
            ],
            defaults: &[],
            return_ty: CoreTy::Nullable(&CoreTy::Str),
            text: TextOrigin::Derived,
            symbol: "nvs_core_str_after",
            doc: Some(&AFTER_DOC),
        },
        CoreMethod {
            name: "afterPrefix",
            names: &["s", "prefix"],
            params: &[
                CoreTy::Text(Qual::Contagious),
                CoreTy::Text(Qual::Contagious),
                CoreTy::Options(CASE_OPTIONS),
            ],
            defaults: &[],
            return_ty: CoreTy::Nullable(&CoreTy::Str),
            text: TextOrigin::Derived,
            symbol: "nvs_core_str_after_prefix",
            doc: Some(&AFTER_PREFIX_DOC),
        },
        CoreMethod {
            name: "beforeSuffix",
            names: &["s", "suffix"],
            params: &[
                CoreTy::Text(Qual::Contagious),
                CoreTy::Text(Qual::Contagious),
                CoreTy::Options(CASE_OPTIONS),
            ],
            defaults: &[],
            return_ty: CoreTy::Nullable(&CoreTy::Str),
            text: TextOrigin::Derived,
            symbol: "nvs_core_str_before_suffix",
            doc: Some(&BEFORE_SUFFIX_DOC),
        },
        CoreMethod {
            name: "join",
            names: &["parts", "separator"],
            params: &[
                CoreTy::Array(&CoreTy::Text(Qual::Contagious)),
                CoreTy::Text(Qual::Contagious),
            ],
            defaults: &[Const::Str("")],
            return_ty: CoreTy::Str,
            text: TextOrigin::Derived,
            symbol: "nvs_core_str_join",
            doc: Some(&JOIN_DOC),
        },
        CoreMethod {
            name: "split",
            names: &["s", "separator"],
            params: &[
                CoreTy::Text(Qual::Contagious),
                CoreTy::Text(Qual::Contagious),
                CoreTy::Options(SPLIT_OPTIONS),
            ],
            defaults: &[],
            return_ty: CoreTy::Array(&CoreTy::Str),
            text: TextOrigin::Derived,
            symbol: "nvs_core_str_split",
            doc: Some(&SPLIT_DOC),
        },
        CoreMethod {
            name: "parts",
            names: &["text"],
            params: &[CoreTy::StringHoles(&CoreTy::Var("K"), Qual::Contagious)],
            defaults: &[],
            return_ty: CoreTy::Array(&CoreTy::Union(&[CoreTy::Str, CoreTy::Var("K")])),
            text: TextOrigin::Derived,
            symbol: "nvs_core_str_parts",
            doc: Some(&PARTS_DOC),
        },
        CoreMethod {
            name: "chunk",
            names: &["s", "size"],
            params: &[CoreTy::Text(Qual::Contagious), CoreTy::Uint],
            defaults: &[],
            return_ty: CoreTy::Array(&CoreTy::Str),
            text: TextOrigin::Derived,
            symbol: "nvs_core_str_chunk",
            doc: Some(&CHUNK_DOC),
        },
        CoreMethod {
            name: "lines",
            names: &["s"],
            params: &[CoreTy::Text(Qual::Contagious)],
            defaults: &[],
            return_ty: CoreTy::Array(&CoreTy::Str),
            text: TextOrigin::Derived,
            symbol: "nvs_core_str_lines",
            doc: Some(&LINES_DOC),
        },
        CoreMethod {
            name: "graphemes",
            names: &["s"],
            params: &[CoreTy::Text(Qual::Contagious)],
            defaults: &[],
            return_ty: CoreTy::Array(&CoreTy::Str),
            text: TextOrigin::Derived,
            symbol: "nvs_core_str_graphemes",
            doc: Some(&GRAPHEMES_DOC),
        },
        CoreMethod {
            name: "codePoints",
            names: &["s"],
            params: &[CoreTy::Text(Qual::Neutral)],
            defaults: &[],
            return_ty: CoreTy::Array(&CoreTy::Uint),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_str_code_points",
            doc: Some(&CODE_POINTS_DOC),
        },
        CoreMethod {
            name: "replace",
            names: &["s", "search", "replacement"],
            params: &[
                CoreTy::Text(Qual::Contagious),
                CoreTy::Text(Qual::Contagious),
                CoreTy::Text(Qual::Contagious),
                CoreTy::Options(REPLACE_OPTIONS),
            ],
            defaults: &[],
            return_ty: CoreTy::Str,
            text: TextOrigin::Derived,
            symbol: "nvs_core_str_replace",
            doc: Some(&REPLACE_DOC),
        },
        CoreMethod {
            name: "replaceAll",
            names: &["s", "pairs"],
            params: &[
                CoreTy::Text(Qual::Contagious),
                CoreTy::Array(&CoreTy::Str),
                CoreTy::Options(REPLACE_ALL_OPTIONS),
            ],
            defaults: &[],
            return_ty: CoreTy::Str,
            text: TextOrigin::Derived,
            symbol: "nvs_core_str_replace_all",
            doc: Some(&REPLACE_ALL_DOC),
        },
        CoreMethod {
            name: "replaceRange",
            names: &["s", "offset", "length", "replacement"],
            params: &[
                CoreTy::Text(Qual::Contagious),
                CoreTy::Int,
                CoreTy::Nullable(&CoreTy::Int),
                CoreTy::Text(Qual::Contagious),
            ],
            defaults: &[],
            return_ty: CoreTy::Str,
            text: TextOrigin::Derived,
            symbol: "nvs_core_str_replace_range",
            doc: Some(&REPLACE_RANGE_DOC),
        },
        CoreMethod {
            name: "padStart",
            names: &["s", "length", "padding"],
            params: &[
                CoreTy::Text(Qual::Contagious),
                CoreTy::Uint,
                CoreTy::Text(Qual::Contagious),
            ],
            defaults: &[Const::Str(" ")],
            return_ty: CoreTy::Str,
            text: TextOrigin::Derived,
            symbol: "nvs_core_str_pad_start",
            doc: Some(&PAD_START_DOC),
        },
        CoreMethod {
            name: "padEnd",
            names: &["s", "length", "padding"],
            params: &[
                CoreTy::Text(Qual::Contagious),
                CoreTy::Uint,
                CoreTy::Text(Qual::Contagious),
            ],
            defaults: &[Const::Str(" ")],
            return_ty: CoreTy::Str,
            text: TextOrigin::Derived,
            symbol: "nvs_core_str_pad_end",
            doc: Some(&PAD_END_DOC),
        },
        CoreMethod {
            name: "trim",
            names: &["s"],
            params: &[
                CoreTy::Text(Qual::Contagious),
                CoreTy::Options(TRIM_OPTIONS),
            ],
            defaults: &[],
            return_ty: CoreTy::Str,
            text: TextOrigin::Derived,
            symbol: "nvs_core_str_trim",
            doc: Some(&TRIM_DOC),
        },
        CoreMethod {
            name: "trimStart",
            names: &["s"],
            params: &[
                CoreTy::Text(Qual::Contagious),
                CoreTy::Options(TRIM_OPTIONS),
            ],
            defaults: &[],
            return_ty: CoreTy::Str,
            text: TextOrigin::Derived,
            symbol: "nvs_core_str_trim_start",
            doc: Some(&TRIM_START_DOC),
        },
        CoreMethod {
            name: "trimEnd",
            names: &["s"],
            params: &[
                CoreTy::Text(Qual::Contagious),
                CoreTy::Options(TRIM_OPTIONS),
            ],
            defaults: &[],
            return_ty: CoreTy::Str,
            text: TextOrigin::Derived,
            symbol: "nvs_core_str_trim_end",
            doc: Some(&TRIM_END_DOC),
        },
        CoreMethod {
            name: "repeat",
            names: &["s", "times"],
            params: &[CoreTy::Text(Qual::Contagious), CoreTy::Uint],
            defaults: &[],
            return_ty: CoreTy::Str,
            text: TextOrigin::Derived,
            symbol: "nvs_core_str_repeat",
            doc: Some(&REPEAT_DOC),
        },
        CoreMethod {
            name: "reverse",
            names: &["s"],
            params: &[CoreTy::Text(Qual::Contagious)],
            defaults: &[],
            return_ty: CoreTy::Str,
            text: TextOrigin::Derived,
            symbol: "nvs_core_str_reverse",
            doc: Some(&REVERSE_DOC),
        },
        CoreMethod {
            name: "wrap",
            names: &["s", "width"],
            params: &[
                CoreTy::Text(Qual::Contagious),
                CoreTy::Uint,
                CoreTy::Options(WRAP_OPTIONS),
            ],
            defaults: &[],
            return_ty: CoreTy::Str,
            text: TextOrigin::Derived,
            symbol: "nvs_core_str_wrap",
            doc: Some(&WRAP_DOC),
        },
        CoreMethod {
            name: "lower",
            names: &["s"],
            params: &[CoreTy::Text(Qual::Contagious)],
            defaults: &[],
            return_ty: CoreTy::Str,
            text: TextOrigin::Derived,
            symbol: "nvs_core_str_lower",
            doc: Some(&LOWER_DOC),
        },
        CoreMethod {
            name: "upper",
            names: &["s"],
            params: &[CoreTy::Text(Qual::Contagious)],
            defaults: &[],
            return_ty: CoreTy::Str,
            text: TextOrigin::Derived,
            symbol: "nvs_core_str_upper",
            doc: Some(&UPPER_DOC),
        },
        CoreMethod {
            name: "upperFirst",
            names: &["s"],
            params: &[CoreTy::Text(Qual::Contagious)],
            defaults: &[],
            return_ty: CoreTy::Str,
            text: TextOrigin::Derived,
            symbol: "nvs_core_str_upper_first",
            doc: Some(&UPPER_FIRST_DOC),
        },
        CoreMethod {
            name: "lowerFirst",
            names: &["s"],
            params: &[CoreTy::Text(Qual::Contagious)],
            defaults: &[],
            return_ty: CoreTy::Str,
            text: TextOrigin::Derived,
            symbol: "nvs_core_str_lower_first",
            doc: Some(&LOWER_FIRST_DOC),
        },
        CoreMethod {
            name: "fold",
            names: &["s"],
            params: &[CoreTy::Text(Qual::Contagious)],
            defaults: &[],
            return_ty: CoreTy::Str,
            text: TextOrigin::Derived,
            symbol: "nvs_core_str_fold",
            doc: Some(&FOLD_DOC),
        },
        CoreMethod {
            name: "normalize",
            names: &["s", "form"],
            params: &[
                CoreTy::Text(Qual::Contagious),
                CoreTy::Enum(NORMAL_FORM_NAME),
            ],
            defaults: &[],
            return_ty: CoreTy::Str,
            text: TextOrigin::Derived,
            symbol: "nvs_core_str_normalize",
            doc: Some(&NORMALIZE_DOC),
        },
        CoreMethod {
            name: "fromCodePoint",
            names: &["codePoint"],
            params: &[CoreTy::Uint],
            defaults: &[],
            return_ty: CoreTy::Str,
            text: TextOrigin::Derived,
            symbol: "nvs_core_str_from_code_point",
            doc: Some(&FROM_CODE_POINT_DOC),
        },
        CoreMethod {
            name: "fromCodePoints",
            names: &["codePoints"],
            params: &[CoreTy::Array(&CoreTy::Uint)],
            defaults: &[],
            return_ty: CoreTy::Str,
            text: TextOrigin::Derived,
            symbol: "nvs_core_str_from_code_points",
            doc: Some(&FROM_CODE_POINTS_DOC),
        },
        CoreMethod {
            name: "format",
            names: &["template", "arguments"],
            params: &[CoreTy::Text(Qual::Sink), CoreTy::Variadic(&CoreTy::Mixed)],
            defaults: &[],
            return_ty: CoreTy::Str,
            text: TextOrigin::Derived,
            symbol: "nvs_core_str_format",
            doc: Some(&FORMAT_DOC),
        },
    ],
    instance: &[],
    slots: &[],
    constants: &[],
};

/// `Core\Str::at`'s reference card — `rule:core-api/reference-card`.
const AT_DOC: MethodDoc = MethodDoc {
    short: "Returns the one character at position `$index` of `$s`. A character is what a person \
            sees as one letter, so `\"é\"` is one character.",
    params: &[
        ParamDoc {
            name: "s",
            desc: "The string to read from.",
            shape: &[],
        },
        ParamDoc {
            name: "index",
            desc: "The position of the character. The first character is at `0`. A negative \
                   position counts from the end, so `-1` is the last character.",
            shape: &[],
        },
    ],
    ret: "A string with exactly one character in it.",
    errors: &[ErrorDoc {
        error: "RuntimeError",
        desc: "There is no character at `$index`. The position is at or past the length of \
               `$s`, counting from either end.",
    }],
};

/// `Core\Str::isEmpty`'s reference card — `rule:core-api/reference-card`.
const IS_EMPTY_DOC: MethodDoc = MethodDoc {
    short: "Checks whether `$s` is the empty string `\"\"`. A string of spaces is not empty, and \
            neither is `\"0\"`.",
    params: &[ParamDoc {
        name: "s",
        desc: "The string to check.",
        shape: &[],
    }],
    ret: "`true` when `$s` has no characters, otherwise `false`.",
    errors: &[],
};

/// `Core\Str::contains`'s reference card — `rule:core-api/reference-card`.
const CONTAINS_DOC: MethodDoc = MethodDoc {
    short: "Checks whether `$needle` appears anywhere in `$haystack`.",
    params: &[
        ParamDoc {
            name: "haystack",
            desc: "The string to search in.",
            shape: &[],
        },
        ParamDoc {
            name: "needle",
            desc: "The text to search for. Without a case option, the search is case-sensitive.",
            shape: &[],
        },
        IGNORE_CASE_DOC,
        IGNORE_CASE_BY_LETTER_DOC,
    ],
    ret: "`true` when `$needle` is in `$haystack`, otherwise `false`. An empty `$needle` is in \
          every string, so the result is `true`.",
    errors: &[BOTH_CASE_OPTIONS_ERROR],
};

/// `Core\Str::startsWith`'s reference card — `rule:core-api/reference-card`.
const STARTS_WITH_DOC: MethodDoc = MethodDoc {
    short: "Checks whether `$s` starts with `$prefix`.",
    params: &[
        ParamDoc {
            name: "s",
            desc: "The string to check.",
            shape: &[],
        },
        ParamDoc {
            name: "prefix",
            desc: "The text `$s` must start with. Without a case option, the check is \
                   case-sensitive. `$prefix` must end where a character ends. \
                   `\"e\\u{301}\"` is `e` followed by a combining accent, and a person reads it \
                   as one character, `é`. So `\"e\"` does not match the start of \
                   `\"e\\u{301}\"`.",
            shape: &[],
        },
        IGNORE_CASE_DOC,
        IGNORE_CASE_BY_LETTER_DOC,
    ],
    ret: "`true` when `$s` starts with `$prefix`, otherwise `false`. An empty `$prefix` is at \
          the start of every string, so the result is `true`.",
    errors: &[BOTH_CASE_OPTIONS_ERROR],
};

/// `Core\Str::endsWith`'s reference card — `rule:core-api/reference-card`.
const ENDS_WITH_DOC: MethodDoc = MethodDoc {
    short: "Checks whether `$s` ends with `$suffix`.",
    params: &[
        ParamDoc {
            name: "s",
            desc: "The string to check.",
            shape: &[],
        },
        ParamDoc {
            name: "suffix",
            desc: "The text `$s` must end with. Without a case option, the check is \
                   case-sensitive. `$suffix` must start where a character starts. \
                   `\"\\r\\n\"` is one line ending, and it counts as one character. So \
                   `\"\\n\"` does not match the end of `\"a\\r\\n\"`.",
            shape: &[],
        },
        IGNORE_CASE_DOC,
        IGNORE_CASE_BY_LETTER_DOC,
    ],
    ret: "`true` when `$s` ends with `$suffix`, otherwise `false`. An empty `$suffix` is at the \
          end of every string, so the result is `true`.",
    errors: &[BOTH_CASE_OPTIONS_ERROR],
};

/// `Core\Str::slice`'s reference card — `rule:core-api/reference-card`.
const SLICE_DOC: MethodDoc = MethodDoc {
    short: "Returns the part of `$s` that starts at `$offset` and has `$length` characters. \
            Positions count characters as a person sees them, so \"é\" is one character.",
    params: &[
        ParamDoc {
            name: "s",
            desc: "The string to take the part from.",
            shape: &[],
        },
        ParamDoc {
            name: "offset",
            desc: "Where the part starts. The first character is at `0`. A negative offset \
                   counts from the end.",
            shape: &[],
        },
        ParamDoc {
            name: "length",
            desc: "How many characters to take. A negative length stops that many characters \
                   before the end. `null` takes everything to the end.",
            shape: &[],
        },
    ],
    ret: "The part as a new string. It is `\"\"` when the part is empty or the offset is past the \
          end. `$s` does not change.",
    errors: &[],
};

/// `Core\Str::indexOf`'s reference card — `rule:core-api/reference-card`.
const INDEX_OF_DOC: MethodDoc = MethodDoc {
    short: "Finds the first place where `$needle` appears in `$haystack` and returns its \
            position. The first character is position `0`.",
    params: &[
        ParamDoc {
            name: "haystack",
            desc: "The string to search in.",
            shape: &[],
        },
        ParamDoc {
            name: "needle",
            desc: "The string to search for. An empty `$needle` is found at the position where \
                   the search starts.",
            shape: &[],
        },
        ParamDoc {
            name: "from",
            desc: "The position where the search starts. A negative value counts from the end. \
                   The default is `0`.",
            shape: &[],
        },
        IGNORE_CASE_DOC,
        IGNORE_CASE_BY_LETTER_DOC,
    ],
    ret: "The position of the first match at or after `from`, counted in characters as \
          `Core\\Str::length` counts them. You can pass it to `Core\\Str::slice`. The result is \
          `null` when there is no match.",
    errors: &[BOTH_CASE_OPTIONS_ERROR],
};

/// `Core\Str::lastIndexOf`'s reference card — `rule:core-api/reference-card`.
const LAST_INDEX_OF_DOC: MethodDoc = MethodDoc {
    short: "Finds the last place where `$needle` appears in `$haystack` and returns its \
            position. The first character is position `0`.",
    params: &[
        ParamDoc {
            name: "haystack",
            desc: "The string to search in.",
            shape: &[],
        },
        ParamDoc {
            name: "needle",
            desc: "The string to search for.",
            shape: &[],
        },
        ParamDoc {
            name: "before",
            desc: "The search ends at this position. A match must end at this position or \
                   before it. A negative position counts back from the end. The default is the \
                   whole string.",
            shape: &[],
        },
        IGNORE_CASE_DOC,
        IGNORE_CASE_BY_LETTER_DOC,
    ],
    ret: "The position of the last match, or `null` when there is none. Matches may overlap, \
          so `lastIndexOf(\"aaa\", \"aa\")` returns `1`.",
    errors: &[BOTH_CASE_OPTIONS_ERROR],
};

/// `Core\Str::countOf`'s reference card — `rule:core-api/reference-card`.
const COUNT_OF_DOC: MethodDoc = MethodDoc {
    short: "Counts how many times `$needle` appears in `$haystack`.",
    params: &[
        ParamDoc {
            name: "haystack",
            desc: "The string to search in.",
            shape: &[],
        },
        ParamDoc {
            name: "needle",
            desc: "The text to count. Without a case option, the search is case-sensitive. It \
                   must not be empty.",
            shape: &[],
        },
        IGNORE_CASE_DOC,
        IGNORE_CASE_BY_LETTER_DOC,
    ],
    ret: "The number of times `$needle` appears, or `0` when it does not appear. Matches do \
          not overlap, so `countOf(\"aaa\", \"aa\")` is `1`.",
    errors: &[
        ErrorDoc {
            error: "RuntimeError",
            desc: "`$needle` is empty.",
        },
        BOTH_CASE_OPTIONS_ERROR,
    ],
};

/// `Core\Str::compare`'s reference card — `rule:core-api/reference-card`.
const COMPARE_DOC: MethodDoc = MethodDoc {
    short: "Compares two strings to sort them.",
    params: &[
        ParamDoc {
            name: "a",
            desc: "The first string.",
            shape: &[],
        },
        ParamDoc {
            name: "b",
            desc: "The second string.",
            shape: &[],
        },
        IGNORE_CASE_DOC,
        IGNORE_CASE_BY_LETTER_DOC,
        ParamDoc {
            name: "natural",
            desc: "When `true`, digits inside the strings are compared as numbers, so \
                   `\"img2\"` comes before `\"img12\"`. The default is `false`.",
            shape: &[],
        },
    ],
    ret: "`-1` when `$a` comes first, `0` when the two are equal, and `1` when `$b` comes \
          first.",
    errors: &[BOTH_CASE_OPTIONS_ERROR],
};

/// `Core\Str::equals`'s reference card — `rule:core-api/reference-card`.
const EQUALS_DOC: MethodDoc = MethodDoc {
    short: "Checks whether two strings are equal. With a case option, upper-case and \
            lower-case letters can be equal too.",
    params: &[
        ParamDoc {
            name: "a",
            desc: "The first string. It must not be `secret`, a value the program must keep \
                   hidden, such as a password. Use `==` to compare two secrets.",
            shape: &[],
        },
        ParamDoc {
            name: "b",
            desc: "The second string. It must not be `secret`.",
            shape: &[],
        },
        IGNORE_CASE_DOC,
        IGNORE_CASE_BY_LETTER_DOC,
    ],
    ret: "`true` when the two strings are equal, and `false` otherwise. With no option, this \
          is the same as `$a == $b`.",
    errors: &[BOTH_CASE_OPTIONS_ERROR],
};

/// The `ignoreCase` option's text, the same on every card that has it.
const IGNORE_CASE_DOC: ParamDoc = ParamDoc {
    name: "ignoreCase",
    desc: "When `true`, the text is compared without case, using Unicode case folding. Case \
           folding gives each letter one standard form for comparing. So `A` and `a` are \
           equal, and `ß` (the German sharp s) and `SS` are equal too. Most programs need \
           this option. The default is `false`.",
    shape: &[],
};

/// The `ignoreCaseByLetter` option's text, the same on every card that has it.
const IGNORE_CASE_BY_LETTER_DOC: ParamDoc = ParamDoc {
    name: "ignoreCaseByLetter",
    desc: "When `true`, both strings are changed to lower case with `Core\\Str::lower`, and \
           then compared. So `A` and `a` are equal. `SS` becomes `ss`, and `ß` stays `ß`. So \
           `ß` and `SS` are different. Use it to match a system that compares lower-case \
           text, such as some databases. The default is `false`.",
    shape: &[],
};

/// The error every card with both case options lists.
const BOTH_CASE_OPTIONS_ERROR: ErrorDoc = ErrorDoc {
    error: "RuntimeError",
    desc: "`ignoreCase` and `ignoreCaseByLetter` are both `true`.",
};

/// `Core\Str::before`'s reference card — `rule:core-api/reference-card`.
const BEFORE_DOC: MethodDoc = MethodDoc {
    short: "Returns the part of `$s` before the first `$needle`, without the needle. With \
            `{ last: true }`, it cuts at the last `$needle`.",
    params: &[
        ParamDoc {
            name: "s",
            desc: "The string to cut.",
            shape: &[],
        },
        ParamDoc {
            name: "needle",
            desc: "The separator to cut at. Without a case option, the search is \
                   case-sensitive. The needle is not part of the result.",
            shape: &[],
        },
        ParamDoc {
            name: "last",
            desc: "When `true`, cuts at the last needle. The default is `false`, which cuts at \
                   the first one.",
            shape: &[],
        },
        IGNORE_CASE_DOC,
        IGNORE_CASE_BY_LETTER_DOC,
    ],
    ret: "The text before the needle. If the needle is not in `$s`, the result is `null`. If \
          the needle is at the start, the result is an empty string.",
    errors: &[BOTH_CASE_OPTIONS_ERROR],
};

/// `Core\Str::after`'s reference card — `rule:core-api/reference-card`.
const AFTER_DOC: MethodDoc = MethodDoc {
    short: "Returns the part of `$s` after the first `$needle`, without the needle. With \
            `{ last: true }`, it cuts at the last `$needle`.",
    params: &[
        ParamDoc {
            name: "s",
            desc: "The string to cut.",
            shape: &[],
        },
        ParamDoc {
            name: "needle",
            desc: "The separator to cut at. Without a case option, the search is \
                   case-sensitive. The needle is not part of the result.",
            shape: &[],
        },
        ParamDoc {
            name: "last",
            desc: "When `true`, cuts at the last needle. The default is `false`, which cuts at \
                   the first one.",
            shape: &[],
        },
        IGNORE_CASE_DOC,
        IGNORE_CASE_BY_LETTER_DOC,
    ],
    ret: "The text after the needle. If the needle is not in `$s`, the result is `null`. If \
          the needle is at the end, the result is an empty string.",
    errors: &[BOTH_CASE_OPTIONS_ERROR],
};

/// `Core\Str::afterPrefix`'s reference card — `rule:core-api/reference-card`.
const AFTER_PREFIX_DOC: MethodDoc = MethodDoc {
    short: "Returns `$s` without `$prefix` at its start. If `$s` does not start with `$prefix`, \
            the result is `null`.",
    params: &[
        ParamDoc {
            name: "s",
            desc: "The string to cut.",
            shape: &[],
        },
        ParamDoc {
            name: "prefix",
            desc: "The text to remove from the start of `$s`. Without a case option, the \
                   check is case-sensitive. `$prefix` must end where a character ends. \
                   `\"e\\u{301}\"` is `e` followed by a combining accent, and a person reads it \
                   as one character, `é`. So `\"e\"` does not match the start of \
                   `\"e\\u{301}\"`.",
            shape: &[],
        },
        IGNORE_CASE_DOC,
        IGNORE_CASE_BY_LETTER_DOC,
    ],
    ret: "The rest of `$s` after `$prefix`. If `$s` does not start with `$prefix`, the result \
          is `null`. An empty `$prefix` gives `$s`, and a `$prefix` equal to `$s` gives an \
          empty string.",
    errors: &[BOTH_CASE_OPTIONS_ERROR],
};

/// `Core\Str::beforeSuffix`'s reference card — `rule:core-api/reference-card`.
const BEFORE_SUFFIX_DOC: MethodDoc = MethodDoc {
    short: "Returns `$s` without `$suffix` at its end. If `$s` does not end with `$suffix`, the \
            result is `null`.",
    params: &[
        ParamDoc {
            name: "s",
            desc: "The string to cut.",
            shape: &[],
        },
        ParamDoc {
            name: "suffix",
            desc: "The text to remove from the end of `$s`. Without a case option, the check \
                   is case-sensitive. `$suffix` must start where a character starts. \
                   `\"e\\u{301}\"` is `e` followed by a combining accent, and a person reads it \
                   as one character, `é`. So the accent `\"\\u{301}\"` alone does not match the \
                   end of `\"e\\u{301}\"`.",
            shape: &[],
        },
        IGNORE_CASE_DOC,
        IGNORE_CASE_BY_LETTER_DOC,
    ],
    ret: "The part of `$s` before `$suffix`. If `$s` does not end with `$suffix`, the result \
          is `null`. An empty `$suffix` gives `$s`, and a `$suffix` equal to `$s` gives an \
          empty string.",
    errors: &[BOTH_CASE_OPTIONS_ERROR],
};

/// `Core\Str::join`'s reference card — `rule:core-api/reference-card`.
const JOIN_DOC: MethodDoc = MethodDoc {
    short: "Joins the strings in `$parts` into one string, with `$separator` between each two \
            neighbouring strings.",
    params: &[
        ParamDoc {
            name: "parts",
            desc: "The strings to join, in the order of the array.",
            shape: &[],
        },
        ParamDoc {
            name: "separator",
            desc: "The text that goes between two neighbouring strings. The default is the empty \
                   string `\"\"`.",
            shape: &[],
        },
    ],
    ret: "The joined string. An empty array gives `\"\"`.",
    errors: &[],
};

/// `Core\Str::split`'s reference card — `rule:core-api/reference-card`.
const SPLIT_DOC: MethodDoc = MethodDoc {
    short: "Splits `$s` into parts at every place where `$separator` is found.",
    params: &[
        ParamDoc {
            name: "s",
            desc: "The string to split.",
            shape: &[],
        },
        ParamDoc {
            name: "separator",
            desc: "The text to split at. Without a case option, upper-case and lower-case \
                   letters are different. It must not be empty.",
            shape: &[],
        },
        ParamDoc {
            name: "limit",
            desc: "A positive limit gives at most that many parts. The last part contains the \
                   rest of the string. With a negative limit, such as `-2`, the string is split \
                   at every separator. Then that many parts are removed from the end. `0` gives \
                   the whole string as one part. The default is no limit.",
            shape: &[],
        },
        IGNORE_CASE_DOC,
        IGNORE_CASE_BY_LETTER_DOC,
    ],
    ret: "The parts in order, without the separator. Each part keeps its own case. The empty \
          string gives `[\"\"]`. If a negative limit removes all the parts, the result is `[]`.",
    errors: &[
        ErrorDoc {
            error: "RuntimeError",
            desc: "`$separator` is empty.",
        },
        BOTH_CASE_OPTIONS_ERROR,
    ],
};

/// `Core\Str::parts`' reference card — `rule:core-api/reference-card`.
const PARTS_DOC: MethodDoc = MethodDoc {
    short: "Splits a string with holes into its text and its holes.",
    params: &[ParamDoc {
        name: "text",
        desc: "A string with holes, such as `string<propertyPath<Order>>`. Each `{name}` in it \
               is a hole.",
        shape: &[],
    }],
    ret: "The text and the holes in order. The array starts and ends with text, and text and \
          holes take turns. So an even index is text and an odd index is a hole. Text can be \
          the empty string. In text, `{{` is already `{` and `}}` is already `}`. If `$text` \
          is `tainted`, the text is `tainted` too. The holes are not.",
    errors: &[],
};

/// `Core\Str::chunk`'s reference card — `rule:core-api/reference-card`.
const CHUNK_DOC: MethodDoc = MethodDoc {
    short: "Divides `$s` into pieces of `$size` characters each. A piece never cuts a character \
            in half.",
    params: &[
        ParamDoc {
            name: "s",
            desc: "The string to divide.",
            shape: &[],
        },
        ParamDoc {
            name: "size",
            desc: "How many characters each piece has. It must be at least `1`.",
            shape: &[],
        },
    ],
    ret: "The pieces in order. Only the last piece can be shorter than `$size`. The result is \
          `[]` for the empty string.",
    errors: &[ErrorDoc {
        error: "RuntimeError",
        desc: "`$size` is `0`.",
    }],
};

/// `Core\Str::lines`'s reference card — `rule:core-api/reference-card`.
const LINES_DOC: MethodDoc = MethodDoc {
    short: "Splits `$s` into its lines. A line ends at `\\n`, at `\\r\\n` or at `\\r`, on every \
            system.",
    params: &[ParamDoc {
        name: "s",
        desc: "The text to split.",
        shape: &[],
    }],
    ret: "One string for each line, without its line break. A line break at the very end does \
          not add an empty line. An empty line in the middle is kept as `\"\"`. An empty string \
          gives `[]`.",
    errors: &[],
};

/// `Core\Str::graphemes`'s reference card — `rule:core-api/reference-card`.
const GRAPHEMES_DOC: MethodDoc = MethodDoc {
    short: "Divides `$s` into its characters, the way a person counts them. An accented letter, \
            a flag or an emoji with a skin tone is one character, even when it is several code \
            points. These are the characters `Core\\Str::length` counts.",
    params: &[ParamDoc {
        name: "s",
        desc: "The string to divide.",
        shape: &[],
    }],
    ret: "One string for each character, in order. An empty string gives `[]`.",
    errors: &[],
};

/// `Core\Str::codePoints`'s reference card — `rule:core-api/reference-card`.
const CODE_POINTS_DOC: MethodDoc = MethodDoc {
    short: "Lists the code points of `$s`. A code point is the number Unicode gives to one \
            symbol. One character a person sees can be several code points.",
    params: &[ParamDoc {
        name: "s",
        desc: "The string to read.",
        shape: &[],
    }],
    ret: "One `uint` for each code point, in order. Each number is between `0` and `0x10FFFF` \
          and is never a surrogate. The result is `[]` for the empty string.",
    errors: &[],
};

/// `Core\Str::replace`'s reference card — `rule:core-api/reference-card`.
const REPLACE_DOC: MethodDoc = MethodDoc {
    short: "Replaces every occurrence of `$search` in `$s` with `$replacement`. Matches are \
              found from left to right and do not overlap. The search never looks inside text \
              it has already replaced.",
    params: &[
        ParamDoc {
            name: "s",
            desc: "The string to change.",
            shape: &[],
        },
        ParamDoc {
            name: "search",
            desc: "The text to find. An empty `$search` matches nothing.",
            shape: &[],
        },
        ParamDoc {
            name: "replacement",
            desc: "The text that replaces each match.",
            shape: &[],
        },
        IGNORE_CASE_DOC,
        IGNORE_CASE_BY_LETTER_DOC,
        ParamDoc {
            name: "limit",
            desc: "The largest number of matches to replace, counted from the left. With `0`, \
                   nothing is replaced. The default is every match.",
            shape: &[],
        },
    ],
    ret: "The changed string. If nothing matched, the result is `$s` unchanged.",
    errors: &[BOTH_CASE_OPTIONS_ERROR],
};

/// `Core\Str::replaceAll`'s reference card — `rule:core-api/reference-card`.
const REPLACE_ALL_DOC: MethodDoc = MethodDoc {
    short: "Replaces several texts in `$s` in one call. Each key of `$pairs` is a text to find, \
            and its value is the text that replaces it. The string is read once, from left to \
            right. Where several keys match at the same place, the longest one is used. The \
            search never looks inside text it has already replaced.",
    params: &[
        ParamDoc {
            name: "s",
            desc: "The string to change.",
            shape: &[],
        },
        ParamDoc {
            name: "pairs",
            desc: "An array with a string key for each text to find. The value of each key is \
                   the text that replaces it, such as `['cat' => 'dog']`. An empty key is \
                   ignored. A key never matches part of a character. `\"\\r\\n\"` is one \
                   character, so the key `\"\\r\"` does not match inside it. With a case \
                   option, two keys such as `'a'` and `'A'` find the same text. Then the \
                   key written first is used.",
            shape: &[],
        },
        IGNORE_CASE_DOC,
        IGNORE_CASE_BY_LETTER_DOC,
    ],
    ret: "The changed string. If `$pairs` is empty or nothing matched, the result is `$s` \
          unchanged.",
    errors: &[BOTH_CASE_OPTIONS_ERROR],
};

/// `Core\Str::replaceRange`'s reference card — `rule:core-api/reference-card`.
const REPLACE_RANGE_DOC: MethodDoc = MethodDoc {
    short: "Replaces a part of `$s` with `$replacement`. The part is the text \
            `Core\\Str::slice` returns for the same `$offset` and `$length`.",
    params: &[
        ParamDoc {
            name: "s",
            desc: "The string to change.",
            shape: &[],
        },
        ParamDoc {
            name: "offset",
            desc: "The character where the part starts. `0` is the first character. A negative \
                   offset counts from the end.",
            shape: &[],
        },
        ParamDoc {
            name: "length",
            desc: "How many characters the part has. A negative length stops that many \
                   characters before the end. `null` means the part runs to the end.",
            shape: &[],
        },
        ParamDoc {
            name: "replacement",
            desc: "The text that replaces the part. `\"\"` deletes the part.",
            shape: &[],
        },
    ],
    ret: "The changed string. If the part is empty, for example with a `$length` of `0`, \
          `$replacement` is inserted at `$offset`.",
    errors: &[],
};

/// `Core\Str::padStart`'s reference card — `rule:core-api/reference-card`.
const PAD_START_DOC: MethodDoc = MethodDoc {
    short: "Adds copies of `$padding` before `$s` until the result is `$length` characters long.",
    params: &[
        ParamDoc {
            name: "s",
            desc: "The string to pad.",
            shape: &[],
        },
        ParamDoc {
            name: "length",
            desc: "The length to reach, in characters as a person counts them.",
            shape: &[],
        },
        ParamDoc {
            name: "padding",
            desc: "The text to add. The last copy is cut short when only part of it fits. The \
                   default is one space.",
            shape: &[],
        },
    ],
    ret: "The padded string. If `$s` already has `$length` characters or more, it is returned \
          unchanged.",
    errors: &[ErrorDoc {
        error: "RuntimeError",
        desc: "`$padding` is empty and `$s` is shorter than `$length`. It is also thrown when the \
               result is larger than this process can hold.",
    }],
};

/// `Core\Str::padEnd`'s reference card — `rule:core-api/reference-card`.
const PAD_END_DOC: MethodDoc = MethodDoc {
    short: "Adds copies of `$padding` after `$s` until the result is `$length` characters long.",
    params: &[
        ParamDoc {
            name: "s",
            desc: "The string to pad.",
            shape: &[],
        },
        ParamDoc {
            name: "length",
            desc: "The length to reach, in characters as a person counts them.",
            shape: &[],
        },
        ParamDoc {
            name: "padding",
            desc: "The text to add. The last copy is cut short when only part of it fits. The \
                   default is one space.",
            shape: &[],
        },
    ],
    ret: "The padded string. If `$s` already has `$length` characters or more, it is returned \
          unchanged.",
    errors: &[ErrorDoc {
        error: "RuntimeError",
        desc: "`$padding` is empty and `$s` is shorter than `$length`. It is also thrown when the \
               result is larger than this process can hold.",
    }],
};

/// `Core\Str::trim`'s reference card — `rule:core-api/reference-card`.
const TRIM_DOC: MethodDoc = MethodDoc {
    short: "Removes the given characters from both ends of `$s`.",
    params: &[
        ParamDoc {
            name: "s",
            desc: "The string to trim.",
            shape: &[],
        },
        ParamDoc {
            name: "characters",
            desc: "The characters to remove, in any order. `a..z` is the three characters `a`, \
                   `.` and `z`. The default is space, tab, newline, carriage return, NUL and \
                   vertical tab. A character made of several code points, such as `e` with an \
                   accent mark, is removed only when all of its code points are in this set.",
            shape: &[],
        },
    ],
    ret: "`$s` without those characters at its start and its end. The middle of `$s` is not \
          changed.",
    errors: &[],
};

/// `Core\Str::trimStart`'s reference card — `rule:core-api/reference-card`.
const TRIM_START_DOC: MethodDoc = MethodDoc {
    short: "Removes the given characters from the start of `$s`.",
    params: &[
        ParamDoc {
            name: "s",
            desc: "The string to trim.",
            shape: &[],
        },
        ParamDoc {
            name: "characters",
            desc: "The characters to remove, in any order. `a..z` is the three characters `a`, \
                   `.` and `z`. The default is space, tab, newline, carriage return, NUL and \
                   vertical tab. A character made of several code points, such as `e` with an \
                   accent mark, is removed only when all of its code points are in this set.",
            shape: &[],
        },
    ],
    ret: "`$s` without those characters at its start. The rest of `$s` is not changed.",
    errors: &[],
};

/// `Core\Str::trimEnd`'s reference card — `rule:core-api/reference-card`.
const TRIM_END_DOC: MethodDoc = MethodDoc {
    short: "Removes the given characters from the end of `$s`.",
    params: &[
        ParamDoc {
            name: "s",
            desc: "The string to trim.",
            shape: &[],
        },
        ParamDoc {
            name: "characters",
            desc: "The characters to remove, in any order. `a..z` is the three characters `a`, \
                   `.` and `z`. The default is space, tab, newline, carriage return, NUL and \
                   vertical tab. A character made of several code points, such as `e` with an \
                   accent mark, is removed only when all of its code points are in this set.",
            shape: &[],
        },
    ],
    ret: "`$s` without those characters at its end. The rest of `$s` is not changed.",
    errors: &[],
};

/// `Core\Str::repeat`'s reference card — `rule:core-api/reference-card`.
const REPEAT_DOC: MethodDoc = MethodDoc {
    short: "Returns `$times` copies of `$s`, joined into one string.",
    params: &[
        ParamDoc {
            name: "s",
            desc: "The string to repeat.",
            shape: &[],
        },
        ParamDoc {
            name: "times",
            desc: "How many copies to write.",
            shape: &[],
        },
    ],
    ret: "The repeated string. It is `\"\"` when `$times` is `0` or `$s` is empty.",
    errors: &[ErrorDoc {
        error: "RuntimeError",
        desc: "The result would be larger than this process can hold.",
    }],
};

/// `Core\Str::reverse`'s reference card — `rule:core-api/reference-card`.
const REVERSE_DOC: MethodDoc = MethodDoc {
    short: "Reverses the order of the characters in `$s`. A character is what a person sees as \
            one character, so `\"café\"` becomes `\"éfac\"` and an accent stays on its letter.",
    params: &[ParamDoc {
        name: "s",
        desc: "The string to reverse.",
        shape: &[],
    }],
    ret: "The reversed string. It has the same length as `$s`. The empty string gives `\"\"`.",
    errors: &[],
};

/// `Core\Str::wrap`'s reference card — `rule:core-api/reference-card`.
const WRAP_DOC: MethodDoc = MethodDoc {
    short: "Splits `$s` into lines of at most `$width` characters. It breaks a line at a space \
            and writes `breakWith` in place of that space. A character is what a person sees \
            as one character, so `\"é\"` counts as one.",
    params: &[
        ParamDoc {
            name: "s",
            desc: "The text to wrap.",
            shape: &[],
        },
        ParamDoc {
            name: "width",
            desc: "The longest line, in characters. With `0`, every space is a line break.",
            shape: &[],
        },
        ParamDoc {
            name: "breakWith",
            desc: "The text written at each line break. The default is `\"\\n\"`. Where `$s` \
                   already contains this text, a new line starts there.",
            shape: &[],
        },
        ParamDoc {
            name: "cutLongWords",
            desc: "With `true`, a word longer than `$width` is cut into pieces of `$width` \
                   characters. With `false`, the default, a long word stays whole on a line \
                   of its own.",
            shape: &[],
        },
    ],
    ret: "The wrapped text. A text of at most `$width` characters is returned unchanged. A \
          result over the memory limit stops the request.",
    errors: &[ErrorDoc {
        error: "RuntimeError",
        desc: "`breakWith` is `\"\"`, or `$width` is `0` and `cutLongWords` is `true`.",
    }],
};

/// `Core\Str::lower`'s reference card — `rule:core-api/reference-card`.
const LOWER_DOC: MethodDoc = MethodDoc {
    short: "Changes every letter of `$s` to lower case. It uses Unicode's rules, so `ÄRGER` \
            becomes `ärger`.",
    params: &[ParamDoc {
        name: "s",
        desc: "The string to change.",
        shape: &[],
    }],
    ret: "The string in lower case. Characters that are not letters do not change. The result \
          can have a different length from `$s`.",
    errors: &[],
};

/// `Core\Str::upper`'s reference card — `rule:core-api/reference-card`.
const UPPER_DOC: MethodDoc = MethodDoc {
    short: "Changes every letter of `$s` to upper case. It uses Unicode's rules, so `straße` \
            becomes `STRASSE`.",
    params: &[ParamDoc {
        name: "s",
        desc: "The string to change.",
        shape: &[],
    }],
    ret: "The string in upper case. Characters that are not letters do not change. The result \
          can be longer than `$s`.",
    errors: &[],
};

/// `Core\Str::upperFirst`'s reference card — `rule:core-api/reference-card`.
const UPPER_FIRST_DOC: MethodDoc = MethodDoc {
    short: "Changes the first letter of `$s` to upper case and keeps the rest as it is. It uses \
            Unicode's rules, so `ärger` becomes `Ärger`.",
    params: &[ParamDoc {
        name: "s",
        desc: "The string whose first character changes.",
        shape: &[],
    }],
    ret: "The string with its first character in upper case. An empty string gives `\"\"`.",
    errors: &[],
};

/// `Core\Str::lowerFirst`'s reference card — `rule:core-api/reference-card`.
const LOWER_FIRST_DOC: MethodDoc = MethodDoc {
    short: "Changes the first letter of `$s` to lower case and keeps the rest as it is. It uses \
            Unicode's rules, so `Ärger` becomes `ärger`.",
    params: &[ParamDoc {
        name: "s",
        desc: "The string whose first character changes.",
        shape: &[],
    }],
    ret: "The string with its first character in lower case. An empty string gives `\"\"`.",
    errors: &[],
};

/// `Core\Str::fold`'s reference card — `rule:core-api/reference-card`.
const FOLD_DOC: MethodDoc = MethodDoc {
    short: "Case-folds `$s`: every letter changes to one fixed form, so text that differs only \
            in upper and lower case gives the same result.",
    params: &[ParamDoc {
        name: "s",
        desc: "The string to fold.",
        shape: &[],
    }],
    ret: "The folded string. It is a key for comparing, not text to show: `ß` becomes `ss` and \
          `ﬁ` becomes `fi`. `fold(\"STRASSE\") == fold(\"straße\")` is `true`.",
    errors: &[],
};

/// `Core\Str::normalize`'s reference card — `rule:core-api/reference-card`.
const NORMALIZE_DOC: MethodDoc = MethodDoc {
    short: "Changes `$s` into one of the four Unicode normal forms. Two ways to write the same \
            text then give the same string.",
    params: &[
        ParamDoc {
            name: "s",
            desc: "The string to normalize.",
            shape: &[],
        },
        ParamDoc {
            name: "form",
            desc: "Which form to use. `Nfc` and `Nfd` keep every character's meaning. `Nfkc` and \
                   `Nfkd` also replace look-alike characters: `ﬁ` becomes `fi`.",
            shape: &[],
        },
    ],
    ret: "The normalized string. `Nfc` is the form to store and compare text in. A string of \
          ASCII characters is returned unchanged.",
    errors: &[],
};

/// `Core\Str::fromCodePoint`'s reference card — `rule:core-api/reference-card`.
const FROM_CODE_POINT_DOC: MethodDoc = MethodDoc {
    short: "Builds a string of one code point. A code point is the number Unicode gives to one \
            symbol. To build one byte, use `Core\\Bytes`.",
    params: &[ParamDoc {
        name: "codePoint",
        desc: "The number of the symbol. It is at most `0x10FFFF` and is not in the surrogate \
               range `0xD800` to `0xDFFF`.",
        shape: &[],
    }],
    ret: "A string that contains that one code point. `0x20AC` gives `\"€\"`.",
    errors: &[ErrorDoc {
        error: "RuntimeError",
        desc: "`$codePoint` is above `0x10FFFF`, or it is in the surrogate range `0xD800` to \
               `0xDFFF`. Unicode gives no symbol to these numbers.",
    }],
};

/// `Core\Str::fromCodePoints`'s reference card — `rule:core-api/reference-card`.
const FROM_CODE_POINTS_DOC: MethodDoc = MethodDoc {
    short: "Builds a string from a list of code points, in order. It does the opposite of \
            `Core\\Str::codePoints`.",
    params: &[ParamDoc {
        name: "codePoints",
        desc: "The numbers of the symbols, in order. Each one is at most `0x10FFFF` and is not \
               in the surrogate range `0xD800` to `0xDFFF`.",
        shape: &[],
    }],
    ret: "The string. An empty array gives `\"\"`.",
    errors: &[ErrorDoc {
        error: "RuntimeError",
        desc: "An element is above `0x10FFFF`, or it is in the surrogate range `0xD800` to \
               `0xDFFF`. No part of the string is returned.",
    }],
};

/// `Core\Str::format`'s reference card — `rule:core-api/reference-card`.
const FORMAT_DOC: MethodDoc = MethodDoc {
    short: "Fills the placeholders in `$template` with `$arguments` and returns the text. The \
            placeholders are `%s %d %u %f %e %g %x %X %o %b %%`, with flags, a width, a \
            precision and positions such as `%1$s`. The result never \
            depends on the locale.",
    params: &[
        ParamDoc {
            name: "template",
            desc: "The template. It must be trusted text, so a tainted string is not allowed. \
                   When the template is written directly in the code, its placeholders are \
                   checked when the program compiles.",
            shape: &[],
        },
        ParamDoc {
            name: "arguments",
            desc: "The values for the placeholders, in order, or by position with `%1$s`. \
                   Every value must be used by at least one placeholder.",
            shape: &[],
        },
    ],
    ret: "The filled-in text. A width or a precision counts characters, as \
          `Core\\Str::length` does. `%f` always writes `.` before the decimals.",
    errors: &[
        ErrorDoc {
            error: "LogicError",
            desc: "A placeholder is not valid, the template uses more arguments than were \
                   passed, an argument is not used, or a value does not fit its placeholder. \
                   For example, `%d` does not accept an array.",
        },
        ErrorDoc {
            error: "RuntimeError",
            desc: "A width or a precision is larger than any string this process can hold. A \
                   smaller one that is over the memory limit stops the request.",
        },
    ],
};

/// `Core\Str::split`'s `{ limit?: int, ignoreCase?: bool, ignoreCaseByLetter?: bool }` —
/// [`nvs_core_str_split`]'s own docs own what each sign of `limit` means and
/// why its default is `int`'s maximum.
const SPLIT_OPTIONS: &[CoreOption] = &[
    CoreOption {
        name: "limit",
        ty: CoreTy::Int,
        default: Const::Int(i64::MAX),
    },
    IGNORE_CASE,
    IGNORE_CASE_BY_LETTER,
];

/// `Core\Str::trim`/`trimStart`/`trimEnd`'s `{ characters?: string }`, shared by
/// all three — one bag, so the three members cannot drift apart on either the
/// option's name or its default.
///
/// The default is PHP's own `trim` set: space, tab, newline, carriage return,
/// NUL and vertical tab. [`trimmed`] owns the two places the match itself
/// diverges from PHP's.
const TRIM_OPTIONS: &[CoreOption] = &[CoreOption {
    name: "characters",
    ty: CoreTy::Text(Qual::Contagious),
    default: Const::Str(" \t\n\r\0\u{0b}"),
}];

/// `ignoreCase` and `ignoreCaseByLetter`, the two case options every member
/// that compares or searches text takes, in the order they flatten
/// (`rule:core-classes/ignore-case-folds-and-by-letter-lowercases`).
/// [`case_option`] reads them.
const IGNORE_CASE: CoreOption = CoreOption {
    name: "ignoreCase",
    ty: CoreTy::Bool,
    default: Const::Bool(false),
};

/// See [`IGNORE_CASE`].
const IGNORE_CASE_BY_LETTER: CoreOption = CoreOption {
    name: "ignoreCaseByLetter",
    ty: CoreTy::Bool,
    default: Const::Bool(false),
};

/// `{ ignoreCase?: bool, ignoreCaseByLetter?: bool }` alone: the options of
/// `contains`, `startsWith`, `endsWith`, `countOf`, `afterPrefix` and
/// `beforeSuffix`, whose only options are the two case options.
const CASE_OPTIONS: &[CoreOption] = &[IGNORE_CASE, IGNORE_CASE_BY_LETTER];

/// `Core\Str::equals`'s `{ ignoreCase?: bool, ignoreCaseByLetter?: bool }`.
const EQUALS_OPTIONS: &[CoreOption] = &[IGNORE_CASE, IGNORE_CASE_BY_LETTER];

/// `Core\Str::replace`'s `{ ignoreCase?: bool, ignoreCaseByLetter?: bool, limit?: uint }`.
///
/// [`nvs_core_str_replace`]'s own docs own `limit`'s default — in particular
/// why "every occurrence" is spelled as `uint`'s maximum rather than as a
/// sentinel `0` or a `null` the registry cannot state yet.
const REPLACE_OPTIONS: &[CoreOption] = &[
    IGNORE_CASE,
    IGNORE_CASE_BY_LETTER,
    CoreOption {
        name: "limit",
        ty: CoreTy::Uint,
        default: Const::Uint(u64::MAX),
    },
];

/// `Core\Str::replaceAll`'s `{ ignoreCase?: bool, ignoreCaseByLetter?: bool }`.
///
/// Deliberately **not** [`REPLACE_OPTIONS`]: a `limit` over a whole
/// substitution table would have to say *which* pair it counts, and the
/// published signature does not offer one. `replace` keeps its `limit` because there is
/// exactly one needle to count.
const REPLACE_ALL_OPTIONS: &[CoreOption] = &[IGNORE_CASE, IGNORE_CASE_BY_LETTER];

/// `Core\Str::indexOf`'s `{ from?: int, ignoreCase?: bool, ignoreCaseByLetter?: bool }`.
///
/// `from` is a **position**, so it obeys `rule:core-api/shape-rules` R8's sign rule and reads
/// through [`crate::granularity::Unit::byte_of_signed_index`] — the same option,
/// spelled the same way and meaning the same thing, as `Core\Regex::match`'s.
/// Its default is the start of the subject, which is a search of the whole of
/// it.
const INDEX_OF_OPTIONS: &[CoreOption] = &[
    CoreOption {
        name: "from",
        ty: CoreTy::Int,
        default: Const::Int(0),
    },
    IGNORE_CASE,
    IGNORE_CASE_BY_LETTER,
];

/// `Core\Str::lastIndexOf`'s `{ before?: int, ignoreCase?: bool, ignoreCaseByLetter?: bool }` — the
/// mirror of [`INDEX_OF_OPTIONS`], whose bound runs the other way.
///
/// The default is `int`'s maximum rather than a sentinel, which
/// [`crate::granularity::Unit::byte_of_index`] saturates to the subject's whole
/// length: "no bound at all", spelled the way `Core\Str::replace`'s `limit`
/// already spells it, because no string this process can hold is that long.
const LAST_INDEX_OF_OPTIONS: &[CoreOption] = &[
    CoreOption {
        name: "before",
        ty: CoreTy::Int,
        default: Const::Int(i64::MAX),
    },
    IGNORE_CASE,
    IGNORE_CASE_BY_LETTER,
];

/// `Core\Str::compare`'s `{ ignoreCase?: bool, ignoreCaseByLetter?: bool, natural?: bool }`.
///
/// A case option and `natural` are independent. Neither is PHP's `strcmp`,
/// a case option alone is `strcasecmp`, `natural` alone is `strnatcmp`, and
/// both together are `strnatcasecmp`, each with Unicode's mapping in place of
/// ASCII's. `natural` selects a **different ordering** rather than a variant
/// of the same one; [`nvs_core_str_compare`] owns what that ordering is.
const COMPARE_OPTIONS: &[CoreOption] = &[
    IGNORE_CASE,
    IGNORE_CASE_BY_LETTER,
    CoreOption {
        name: "natural",
        ty: CoreTy::Bool,
        default: Const::Bool(false),
    },
];

/// `Core\Str::before`/`after`'s `{ last?: bool, ignoreCase?: bool, ignoreCaseByLetter?: bool }`,
/// shared by both — one bag, so the two members cannot drift apart on which
/// occurrence they cut at.
const AROUND_OPTIONS: &[CoreOption] = &[
    CoreOption {
        name: "last",
        ty: CoreTy::Bool,
        default: Const::Bool(false),
    },
    IGNORE_CASE,
    IGNORE_CASE_BY_LETTER,
];

/// `Core\Str::wrap`'s `{ breakWith?: string, cutLongWords?: bool }` — PHP's
/// `wordwrap` third and fourth arguments, named rather than positional, with
/// PHP's defaults: `"\n"` and `false`. [`nvs_core_str_wrap`] owns the rest.
const WRAP_OPTIONS: &[CoreOption] = &[
    CoreOption {
        name: "breakWith",
        ty: CoreTy::Text(Qual::Contagious),
        default: Const::Str("\n"),
    },
    CoreOption {
        name: "cutLongWords",
        ty: CoreTy::Bool,
        default: Const::Bool(false),
    },
];

/// The address of one of *this* module's symbols, or `None` for a symbol that
/// belongs to another domain.
///
/// [`crate::symbols`] chains one of these per domain, so a new class adds an
/// arm here rather than to a single workspace-wide match.
pub(crate) fn address(symbol: &str) -> Option<nvs_runtime::Entry> {
    Some(nvs_runtime::Entry::borrowed(match symbol {
        "nvs_core_str_length" => nvs_core_str_length::ENTRY,
        "nvs_core_str_at" => return Some(nvs_core_str_at::entry()),
        "nvs_core_str_is_empty" => nvs_core_str_is_empty::ENTRY,
        "nvs_core_str_contains" => nvs_core_str_contains::ENTRY,
        "nvs_core_str_starts_with" => nvs_core_str_starts_with::ENTRY,
        "nvs_core_str_ends_with" => nvs_core_str_ends_with::ENTRY,
        "nvs_core_str_slice" => return Some(nvs_core_str_slice::entry()),
        "nvs_core_str_index_of" => nvs_core_str_index_of::ENTRY,
        "nvs_core_str_last_index_of" => nvs_core_str_last_index_of::ENTRY,
        "nvs_core_str_count_of" => nvs_core_str_count_of::ENTRY,
        "nvs_core_str_compare" => nvs_core_str_compare::ENTRY,
        "nvs_core_str_equals" => nvs_core_str_equals::ENTRY,
        "nvs_core_str_before" => return Some(nvs_core_str_before::entry()),
        "nvs_core_str_after" => return Some(nvs_core_str_after::entry()),
        "nvs_core_str_after_prefix" => return Some(nvs_core_str_after_prefix::entry()),
        "nvs_core_str_before_suffix" => return Some(nvs_core_str_before_suffix::entry()),
        "nvs_core_str_reverse" => return Some(nvs_core_str_reverse::entry()),
        "nvs_core_str_wrap" => return Some(nvs_core_str_wrap::entry()),
        "nvs_core_str_join" => nvs_core_str_join::ENTRY,
        "nvs_core_str_split" => return Some(nvs_core_str_split::entry()),
        "nvs_core_str_parts" => nvs_core_str_parts::ENTRY,
        "nvs_core_str_chunk" => nvs_core_str_chunk::ENTRY,
        "nvs_core_str_lines" => nvs_core_str_lines::ENTRY,
        "nvs_core_str_graphemes" => nvs_core_str_graphemes::ENTRY,
        "nvs_core_str_code_points" => nvs_core_str_code_points::ENTRY,
        "nvs_core_str_from_code_point" => nvs_core_str_from_code_point::ENTRY,
        "nvs_core_str_from_code_points" => nvs_core_str_from_code_points::ENTRY,
        "nvs_core_str_replace" => return Some(nvs_core_str_replace::entry()),
        "nvs_core_str_replace_all" => return Some(nvs_core_str_replace_all::entry()),
        "nvs_core_str_replace_range" => return Some(nvs_core_str_replace_range::entry()),
        "nvs_core_str_trim" => return Some(nvs_core_str_trim::entry()),
        "nvs_core_str_trim_start" => return Some(nvs_core_str_trim_start::entry()),
        "nvs_core_str_trim_end" => return Some(nvs_core_str_trim_end::entry()),
        "nvs_core_str_pad_start" => return Some(nvs_core_str_pad_start::entry()),
        "nvs_core_str_pad_end" => return Some(nvs_core_str_pad_end::entry()),
        "nvs_core_str_repeat" => return Some(nvs_core_str_repeat::entry()),
        "nvs_core_str_lower" => return Some(nvs_core_str_lower::entry()),
        "nvs_core_str_upper" => return Some(nvs_core_str_upper::entry()),
        "nvs_core_str_upper_first" => return Some(nvs_core_str_upper_first::entry()),
        "nvs_core_str_lower_first" => return Some(nvs_core_str_lower_first::entry()),
        "nvs_core_str_fold" => return Some(nvs_core_str_fold::entry()),
        "nvs_core_str_normalize" => return Some(nvs_core_str_normalize::entry()),
        "nvs_core_str_format" => return Some(nvs_core_str_format::entry()),
        _ => return None,
    }))
}

/// One `string` argument's text.
///
/// One failure, `FATAL` rather than `THROWN`: a non-string argument means the
/// checker let a call through it should have refused, which is not something a
/// program can catch its way out of.
///
/// There is no *encoding* failure to report, and this is where that shows in
/// the cost. The tag [`Value::as_text`] checks is itself `rule:types/bytes`'s UTF-8
/// guarantee — `nvs_runtime`'s `string` module owns the argument in its
/// § *Reading the payload as text* — so re-deriving it here would be an O(n)
/// pass per argument, at every call site in this file, over a buffer the
/// runtime already knows the answer for.
fn text<'a>(value: &'a Value, member: &str, position: &str) -> Result<&'a str, Fault> {
    value.as_text().ok_or_else(|| {
        Fault::fatal(format!(
            "Core\\Str::{member} expected {:?} for {position}, got tag {}",
            Tag::Str,
            value.tag_byte()
        ))
    })
}

/// One `uint` argument, unchanged.
fn unsigned(value: &Value, member: &str, position: &str) -> Result<u64, Fault> {
    value.as_uint().ok_or_else(|| {
        Fault::fatal(format!(
            "Core\\Str::{member} expected {:?} for {position}, got tag {}",
            Tag::Uint,
            value.tag_byte()
        ))
    })
}

/// One `int` argument.
fn integer(value: &Value, member: &str, position: &str) -> Result<i64, Fault> {
    value.as_int().ok_or_else(|| {
        Fault::fatal(format!(
            "Core\\Str::{member} expected {:?} for {position}, got tag {}",
            Tag::Int,
            value.tag_byte()
        ))
    })
}

/// One `bool` argument.
fn boolean(value: &Value, member: &str, position: &str) -> Result<bool, Fault> {
    value.as_bool().ok_or_else(|| {
        Fault::fatal(format!(
            "Core\\Str::{member} expected {:?} for {position}, got tag {}",
            Tag::Bool,
            value.tag_byte()
        ))
    })
}

/// One `uint` argument, as a `usize`.
fn count(value: &Value, member: &str, position: &str) -> Result<usize, Fault> {
    let raw = unsigned(value, member, position)?;
    usize::try_from(raw).map_err(|_| {
        Fault::thrown(format!(
            "Core\\Str::{member}: {position} is {raw}, which is larger than any string this \
             process could hold"
        ))
    })
}

/// The capacity [`nvs_core_str_join`]'s writer starts at. Its length is not
/// known before the walk, so this is a guess the writer doubles from.
const JOIN_START: usize = 64;

/// A freshly built `string` result, copied out of the borrowed text it is
/// already sitting in.
fn produced(text: &str) -> HelperResult {
    Ok(Value::text(text))
}

/// A freshly built `string` result, written straight into the allocation it is
/// answered from — `capacity` being what the member can say up front, exactly
/// where it knows and as a starting point where it guesses.
///
/// See this module's § *A result is written once*.
#[expect(
    clippy::disallowed_methods,
    reason = "every writer in this module pushes `&str`s or `char::encode_utf8` output"
)]
pub(crate) fn built(capacity: usize, write: impl FnOnce(&mut StrWriter<'_>)) -> HelperResult {
    Ok(Value::str(NvsStr::build(capacity, write)))
}

/// [`built`], for a writer that can stop part-way, such as one that polls the
/// request's deadline. When `write` returns an error, the string it wrote is
/// freed and the result is that error.
#[expect(
    clippy::disallowed_methods,
    reason = "every writer in this module pushes `&str`s or `char::encode_utf8` output"
)]
pub(crate) fn built_walked(
    capacity: usize,
    write: impl FnOnce(&mut StrWriter<'_>) -> Result<(), Fault>,
) -> HelperResult {
    scratch_walked(capacity, write).map(Value::str)
}

/// [`built`], for a member whose capacity is a **count off its own call site**
/// rather than a bound on a subject already in memory.
///
/// Two checks, and they answer different questions, exactly as
/// `nvs_core_random_bytes` runs them: `nvs_runtime::affordable` is the policy
/// seam every count-shaped argument passes through and refuses only a size
/// past `isize::MAX`, so every count below it that the machine cannot serve
/// reaches the allocator — where an abort takes the process and every
/// in-flight request with it, for a refusal a caller may well want to handle.
/// [`NvsStr::try_build`] asks instead.
///
/// `capacity` must be the result's *exact* length; a writer that exceeds it
/// grows through the aborting path, which is why [`built`] stays the spelling
/// for a member whose capacity is only a guess or an upper bound.
#[expect(
    clippy::disallowed_methods,
    reason = "every writer in this module pushes `&str`s or `char::encode_utf8` output"
)]
fn built_fallibly(
    capacity: usize,
    member: &str,
    write: impl FnOnce(&mut StrWriter<'_>),
) -> HelperResult {
    NvsStr::try_build(capacity, write)
        .map(Value::str)
        .ok_or_else(|| {
            Fault::thrown(format!(
                "{member}: the result is larger than any string this process could hold"
            ))
        })
}

/// The values an `array` argument holds, in slot order, each **borrowed** from
/// the array rather than retained — which is what `nvs_array_value_at` writes,
/// and why nothing here releases one.
///
/// The cursor exists as an iterator so [`nvs_core_str_join`]'s body is the join
/// and not the walk; the `unsafe` the walk needs is stated once, here. It is
/// `pub(crate)` for the same reason: every `Core` member that walks an array's
/// values walks it with this, and [`Entries`] is the one walk over keys and
/// values. A walk that needs the slot's position or stops early is
/// `enumerate` or `take_while` over it, never a second cursor.
pub(crate) struct Elements {
    /// The array being walked. Live for this iterator's whole life, which is
    /// [`Elements::of`]'s obligation on its caller.
    array: *const nvs_runtime::ArrayHeader,
    /// The slot the next step starts looking from.
    from: usize,
}

impl Elements {
    /// The elements of `array`, which must stay live and unwritten for as long
    /// as the iterator does. It is the `array_ptr()` of a [`Value`] and never a
    /// pointer from elsewhere, so [`Value`]'s *Ownership* section covers it, as
    /// it covers [`crate::arr::borrowed`]. A helper's own `Tag::Array` argument
    /// satisfies both: its caller has a reference for the length of the call,
    /// and no member reading one also writes it.
    pub(crate) fn of(array: *const nvs_runtime::ArrayHeader) -> Self {
        Self { array, from: 0 }
    }
}

impl Iterator for Elements {
    type Item = Value;

    fn next(&mut self) -> Option<Value> {
        #[expect(
            unsafe_code,
            reason = "the pointer is the `array_ptr()` of a value that \
                      somebody has a reference to while the iterator is used, \
                      as `Value`'s Ownership section promises, and `from` only \
                      ever advances past a slot this same cursor reported"
        )]
        let (slot, value) = unsafe {
            let slot =
                usize::try_from(nvs_runtime::nvs_array_next_slot(self.array, self.from)).ok()?;
            let mut value = Value::null();
            nvs_runtime::nvs_array_value_at(self.array, slot, &raw mut value);
            (slot, value)
        };
        self.from = slot + 1;
        Some(value)
    }
}

/// An empty list with room for one `T` per item of `lengths` and one more, once
/// the request can afford the list and the copies its items will keep. An item
/// of `lengths` is the bytes that one entry copies.
///
/// It is the way to read an array argument into owned texts. Many entries may
/// share one text, so the copies may be many times larger than the array.
///
/// # Errors
///
/// [`nvs_runtime::affordable`]'s, a `FATAL` past the memory limit.
pub(crate) fn room_for_copies<T>(
    lengths: impl Iterator<Item = usize>,
    member: &str,
) -> Result<Vec<T>, Fault> {
    let (count, bytes) = lengths.fold((0_usize, 0_usize), |(count, bytes), length| {
        (count + 1, bytes.saturating_add(length))
    });
    if count == 0 {
        return Ok(Vec::new());
    }
    let size = (count + 1).saturating_mul(size_of::<T>());
    nvs_runtime::affordable(Some(size.saturating_add(bytes)), member)?;
    Ok(Vec::with_capacity(count + 1))
}

/// The bytes of a `string` or `bytes` value, and `0` for any other value.
pub(crate) fn octets_len(value: &Value) -> usize {
    value
        .as_text()
        .map(str::len)
        .or_else(|| value.as_bytes().map(<[u8]>::len))
        .unwrap_or(0)
}

/// The key and value of each slot of an `array` argument, in slot order: the
/// value **borrowed** as [`Elements`] borrows it, and the key **owned**, because
/// `nvs_array_key_at` hands over a reference of its own, which the [`NvsStr`]
/// releases when the caller drops it.
///
/// An `int` key arrives as its decimal digits, so every key is text.
pub(crate) struct Entries {
    /// The array being walked. Live for this iterator's whole life, which is
    /// [`Entries::of`]'s obligation on its caller.
    array: *const nvs_runtime::ArrayHeader,
    /// The slot the next step starts looking from.
    from: usize,
}

impl Entries {
    /// The entries of `array`, under [`Elements::of`]'s obligation: `array`
    /// stays live and unwritten for as long as the iterator does.
    pub(crate) fn of(array: *const nvs_runtime::ArrayHeader) -> Self {
        Self { array, from: 0 }
    }
}

impl Iterator for Entries {
    type Item = (NvsStr, Value);

    fn next(&mut self) -> Option<(NvsStr, Value)> {
        #[expect(
            unsafe_code,
            reason = "the pointer is the `array_ptr()` of a value that \
                      somebody has a reference to while the iterator is used, \
                      as `Value`'s Ownership section promises. `from` only ever \
                      advances past a slot this same cursor reported, and \
                      `nvs_array_key_at` returns a reference the `NvsStr` takes \
                      over"
        )]
        let (slot, key, value) = unsafe {
            let slot =
                usize::try_from(nvs_runtime::nvs_array_next_slot(self.array, self.from)).ok()?;
            let key = NvsStr::from_raw(nvs_runtime::nvs_array_key_at(self.array, slot));
            let mut value = Value::null();
            nvs_runtime::nvs_array_value_at(self.array, slot, &raw mut value);
            (slot, key, value)
        };
        self.from = slot + 1;
        Some((key, value))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Str::length(string $s): uint` — how many characters the string
    /// holds, replacing PHP's `strlen` *and* `mb_strlen` at once.
    ///
    /// The unit is [`crate::granularity::DEFAULT`], which is `rule:types/string-is-utf8`'s
    /// decision and is stated there and nowhere else. What that means for a
    /// PHP program being ported: `strlen("café")` is 5 and this is 4.
    ///
    /// **One** pass over the string's bytes, which is the floor the unit sets
    /// rather than a number worth improving: reading the argument is a tag
    /// check ([`Value::as_text`]), and `granularity`'s fast-path test fuses
    /// what used to be an `is_ascii` scan and a separate search for `\r`. An
    /// ASCII subject's count is then `len`, in O(1).
    ///
    /// **And one pass per string, not per call**: the answer is kept in the
    /// string's own header, so a `length` inside a loop over the same subject
    /// pays the scan once — `rule:types/bytes`'s *Consequences* asked for exactly that,
    /// and `granularity::Unit::length_of` is the seam it arrives through.
    fn nvs_core_str_length(_ctx, args: [1]) {
        let subject = text(&args[0], "length", "the subject")?;
        // `try_from` rather than `as`: `usize` is no wider than `u64` on any
        // target `deny.toml` builds for, so this cannot lose a digit, and
        // spelling it this way keeps the cast lints this crate denies from
        // needing a silence. That is also why the `Err` arm below is
        // unreachable from source, and for a reason no diagnostic states: the
        // conversion is total on every target this builds for, so the arm is
        // the price of not writing `as` rather than a boundary a program
        // reaches by holding a long enough string.
        let length = u64::try_from(crate::granularity::DEFAULT.length_of(&args[0], subject))
            .map_err(|_| Fault::fatal("Core\\Str::length counted past `uint`"))?;
        Ok(Value::uint(length))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Str::at(string $s, int $index): string` — the one character at
    /// `$index`, replacing PHP's `$s[$i]` and `mb_substr($s, $i, 1)`.
    ///
    /// Two things separate it from PHP's `$s[$i]`, and both follow from rules
    /// already taken rather than being decided here:
    ///
    /// * **The unit is a character, not a byte** — [`crate::granularity`],
    ///   whose own docs record why a byte-indexed `at` cannot exist at all
    ///   under `rule:types/bytes`'s UTF-8 invariant.
    /// * **An index that addresses nothing throws**, rather than PHP's warning
    ///   plus `""`. The declared return type is `string`, not `?string`, and
    ///   `rule:core-api/shape-rules` R4/R5
    ///   make that the difference between the two: absence would have to be
    ///   spelled in the type.
    ///
    /// A negative index counts from the end, which is R8's range rule applied
    /// to a range of one.
    fn nvs_core_str_at(_ctx, args: [2]) -> Cut, owns NvsStr {
        let subject = text(&args[0], "at", "the subject")?;
        let index = integer(&args[1], "at", "the index")?;
        let unit = crate::granularity::DEFAULT;
        let found = unit.at_of(&args[0], subject, index).ok_or_else(|| {
            Fault::thrown(format!(
                "Core\\Str::at(): index {index} is outside a string of {} characters",
                unit.length_of(&args[0], subject)
            ))
        })?;
        // The result is one character, so a known count loses all the others.
        let mut cut = Cut::to(subject, found);
        cut.removed = args[0].known_grapheme_count().map(|held| held.saturating_sub(1));
        Ok(cut)
    } apply(cut, subject) {
        kept(cut, subject)
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Str::isEmpty(string $s): bool` — whether the string holds no
    /// characters at all, replacing PHP's `$s === ""` idiom.
    fn nvs_core_str_is_empty(_ctx, args: [1]) {
        Ok(Value::bool(text(&args[0], "isEmpty", "the subject")?.is_empty()))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Str::contains(string $haystack, string $needle): bool` —
    /// replacing PHP's `str_contains` and `strstr` used as a predicate.
    ///
    /// An empty needle is contained in every string, including the empty one,
    /// which is both Rust's and PHP 8's answer.
    fn nvs_core_str_contains(ctx, args: [4]) {
        let case = case_option(&args[2], &args[3], "contains")?;
        let haystack = text(&args[0], "contains", "the subject")?;
        let needle = text(&args[1], "contains", "the needle")?;
        let walk = &mut Walk::new(ctx, r"Core\Str::contains");
        Ok(Value::bool(find_from(haystack, needle, case, walk)?.is_some()))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Str::startsWith(string $s, string $prefix): bool` — replacing
    /// PHP's `str_starts_with`.
    ///
    /// `true` when `$s` begins with the bytes of `$prefix` **and** the prefix
    /// ends on a grapheme boundary of `$s` ([`on_boundary`]), so the first code
    /// point of a joined emoji or a letter without its mark is not a prefix.
    /// This is the same match [`find_from`] makes, so `startsWith` is `true`
    /// exactly where `after` would cut at offset 0. An empty prefix is found in
    /// every string. ASCII around the cut costs two byte compares and no call.
    /// [`prefix_end`] is the match, with a case option too.
    fn nvs_core_str_starts_with(ctx, args: [4]) {
        let case = case_option(&args[2], &args[3], "startsWith")?;
        let subject = text(&args[0], "startsWith", "the subject")?;
        let prefix = text(&args[1], "startsWith", "the prefix")?;
        let walk = &mut Walk::new(ctx, r"Core\Str::startsWith");
        Ok(Value::bool(prefix_end(subject, prefix, case, walk)?.is_some()))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Str::endsWith(string $s, string $suffix): bool` — replacing PHP's
    /// `str_ends_with`.
    ///
    /// `true` when `$s` ends with the bytes of `$suffix` **and** the suffix
    /// starts on a grapheme boundary of `$s` ([`on_boundary`]), so a combining
    /// mark alone or the second half of a flag is not a suffix. An empty suffix
    /// is found in every string. [`suffix_start`] is the match.
    fn nvs_core_str_ends_with(ctx, args: [4]) {
        let case = case_option(&args[2], &args[3], "endsWith")?;
        let subject = text(&args[0], "endsWith", "the subject")?;
        let suffix = text(&args[1], "endsWith", "the suffix")?;
        let walk = &mut Walk::new(ctx, r"Core\Str::endsWith");
        Ok(Value::bool(suffix_start(subject, suffix, case, walk)?.is_some()))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Str::join(array<string> $parts, string $separator = ""): string`
    /// — replacing PHP's `implode`/`join`.
    ///
    /// The **first `Core` member with an optional parameter**: a call that
    /// omits the separator has the empty string materialized at the call site
    /// from `nvs_stdlib::registry::CoreMethod::defaults`, so this body always
    /// receives two arguments and knows nothing about defaults at all — see
    /// `nvs_types::defaults` for why the caller does that work.
    ///
    /// PHP's legacy argument-swapped `implode($glue, $array)` form has no
    /// counterpart: `rule:core-api/shape-rules` R1 puts the subject first, and R20 leaves no room
    /// for a second spelling of one operation.
    fn nvs_core_str_join(_ctx, args: [2]) {
        // Unreachable from source: parameter 0 is `array<string>` in `CLASS`
        // above, so a non-container subject is `E0401: expected
        // array<string>, found mixed` at the checker. Same judgement as
        // `crate::arr`'s `nvs_core_arr_count`, which states it in full.
        let parts = args[0].array_ptr().ok_or_else(|| {
            Fault::fatal(format!(
                "Core\\Str::join expected {:?} for the subject, got tag {}",
                Tag::Array,
                args[0].tag_byte()
            ))
        })?;
        let separator = text(&args[1], "join", "the separator")?;

        // A writer at a guessed capacity, which asks the request's memory
        // ceiling at every growth. A `String` measured 3% faster and asked
        // nothing, so a huge separator over shared elements grew to 61x the
        // ceiling inside this one call. This module's § *A result is written
        // once* records the numbers. A refused growth writes no more, and the
        // rest of the walk costs one slot read per element.
        let mut failed = None;
        let joined = built(JOIN_START, |out| {
            for (at, value) in Elements::of(parts).enumerate() {
                if at > 0 {
                    out.push_str(separator);
                }
                match text(&value, "join", "an element") {
                    Ok(piece) => out.push_str(piece),
                    Err(fault) => {
                        failed = Some(fault);
                        return;
                    }
                }
            }
        });
        match failed {
            Some(fault) => Err(fault),
            None => joined,
        }
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Str::split(string $s, string $separator, { limit?: int }): array<string>`
    /// — replacing PHP's `explode`, whose third argument becomes the one
    /// option here.
    ///
    /// `limit` keeps every one of `explode`'s three behaviours, because they
    /// are three different questions and PHP answers all of them through one
    /// integer:
    ///
    /// * **positive** — at most that many pieces, the last one holding the
    ///   whole unsplit remainder.
    /// * **negative** — every piece except the last `-limit` of them, which is
    ///   an empty array when there are not that many.
    /// * **zero** — one piece, i.e. the subject unsplit. PHP's own reading,
    ///   and kept rather than "split nothing" so a computed limit behaves the
    ///   same here as it does there.
    ///
    /// It defaults to `int`'s maximum, which is "no limit" — a subject that
    /// fits in memory can never produce that many pieces. Same decision, and
    /// the same reasons, as [`nvs_core_str_replace`]'s own `limit`.
    ///
    /// **An empty separator throws**, as PHP's `explode` does: there is no
    /// sensible piece boundary, and returning the subject unsplit would hide
    /// a computed separator that came out empty by mistake.
    ///
    /// **A positive limit reads only what it keeps.** The count of pieces
    /// stops at the limit, so `{ limit: 2 }` reads the subject up to its first
    /// separator. The remainder is the subject with its start moved
    /// ([`NvsStr::keep`]), so a sole subject gives its allocation to the last
    /// piece and only the earlier pieces are copied. That makes `split` own
    /// its subject, though its result is an array.
    fn nvs_core_str_split(ctx, args: [5]) -> (NvsArray, Option<usize>), owns NvsStr {
        let case = case_option(&args[3], &args[4], "split")?;
        let subject = text(&args[0], "split", "the subject")?;
        let separator = text(&args[1], "split", "the separator")?;
        let limit = integer(&args[2], "split", "the `limit` option")?;
        if separator.is_empty() {
            return Err(Fault::thrown(
                "Core\\Str::split(): the separator must not be empty",
            ));
        }
        let walk = &mut Walk::new(ctx, r"Core\Str::split");
        let (out, rest) = split_pieces(subject, separator, case, limit, walk)?;
        Ok((out, rest))
    } apply(plan, subject) {
        let (mut out, rest) = plan;
        if let Some(start) = rest {
            let range = start..subject.len();
            out.append(kept(Cut { range, removed: None }, subject));
        }
        Value::array(out)
    }
}

/// [`nvs_core_str_split`]'s pieces: every piece but a positive limit's last
/// one, and the byte offset the remainder starts at where the limit is
/// positive. `apply` appends the remainder, cut from the subject it owns.
///
/// **The list is paid for before it is built**, as in [`lines_array`]: the
/// pieces are counted first, and the whole entry storage goes through
/// `nvs_runtime::affordable` and [`NvsArray::try_reserve`]. A subject of
/// separators alone costs sixteen times its own length in entries, and an
/// append asks no budget. Counting only reads the subject, and it keeps no
/// list of pieces aside, so a negative limit walks the pieces a second time
/// instead of collecting them. A positive limit's count stops at the limit,
/// so no piece past it is read. A limit of `0` means one piece.
fn split_pieces(
    subject: &str,
    separator: &str,
    case: Case,
    limit: i64,
    walk: &mut Walk<'_>,
) -> Result<(NvsArray, Option<usize>), Fault> {
    let count = if limit >= 0 {
        let most = usize::try_from(limit).unwrap_or(usize::MAX).max(1);
        let mut found = 0usize;
        for piece in separated(subject, separator, case, walk) {
            piece?;
            found += 1;
            if found == most {
                break;
            }
        }
        found
    } else {
        let mut found = 0usize;
        for piece in separated(subject, separator, case, walk) {
            piece?;
            found += 1;
        }
        found.saturating_sub(usize::try_from(limit.unsigned_abs()).unwrap_or(usize::MAX))
    };
    let member = walk.member;
    nvs_runtime::affordable(count.checked_mul(std::mem::size_of::<Value>()), member)?;
    let mut out = NvsArray::new();
    if !out.try_reserve(count) {
        return Err(Fault::thrown(format!(
            "{member}: the result is larger than any array this process could hold"
        )));
    }
    if limit >= 0 {
        // `count` is at least one, and the last piece is the remainder.
        let mut rest = 0usize;
        for _ in 1..count {
            let Some((at, matched)) = find_at(subject, separator, case, rest, walk)? else {
                break;
            };
            out.append(Value::text(&subject[rest..at]));
            rest = at + matched;
        }
        return Ok((out, Some(rest)));
    }
    for piece in separated(subject, separator, case, walk).take(count) {
        out.append(Value::text(piece?));
    }
    Ok((out, None))
}

nvs_runtime::nvs_helper! {
    /// `Core\Str::parts(string<K> $text): array<string|K>` —
    /// `rule:core-classes/str-parts-and-reflect-steps`, over the one scanner
    /// `nvs_runtime::holes`.
    ///
    /// The answer alternates text and holes, starting and ending with text,
    /// so a hole is always at an odd index. A hole and a text piece are both
    /// strings at run time, and the position is what tells them apart. A text
    /// piece has each doubled brace written once.
    ///
    /// A text that is not a valid string with holes is a contained `FATAL`:
    /// the checker and `as string<K>` both ran this scanner before the value
    /// could reach here.
    ///
    /// **What it spends:** one array of `2 × holes + 1` entries and one string
    /// per entry, per call, charged to the request.
    fn nvs_core_str_parts(_ctx, args: [1]) {
        let subject = text(&args[0], "parts", "the text")?;
        let bytes = subject.as_bytes();
        let member = r"Core\Str::parts";
        let mut out = NvsArray::new();
        let mut piece: Vec<u8> = Vec::new();
        for scanned in nvs_runtime::holes::holes(bytes) {
            match scanned {
                Ok(Piece::Text(range)) => {
                    // A doubled brace is written once, so the text needs at
                    // most its own length.
                    let needed = piece.len() + range.len();
                    if needed > piece.capacity() {
                        let room = needed.max(piece.capacity().saturating_mul(2));
                        nvs_runtime::affordable(Some(room), member)?;
                        piece.reserve_exact(room - piece.len());
                    }
                    let mut at = range.start;
                    while at < range.end {
                        piece.push(bytes[at]);
                        // `holes` keeps a doubled brace as two bytes of text.
                        at += if matches!(bytes[at], b'{' | b'}') { 2 } else { 1 };
                    }
                }
                Ok(Piece::Hole(range)) => {
                    nvs_runtime::affordable(
                        (out.count() + 3).checked_mul(std::mem::size_of::<Value>()),
                        member,
                    )?;
                    #[expect(
                        clippy::disallowed_methods,
                        reason = "text of a `string` with one brace of each ASCII pair dropped"
                    )]
                    out.append(Value::str(NvsStr::new(&piece)));
                    out.append(Value::text(&subject[range]));
                    piece.clear();
                }
                Err(error) => {
                    return Err(Fault::fatal(format!(
                        "{member} was given a text with an error at byte {}: {}",
                        error.at(),
                        error.describe()
                    )));
                }
            }
        }
        #[expect(
            clippy::disallowed_methods,
            reason = "text of a `string` with one brace of each ASCII pair dropped"
        )]
        out.append(Value::str(NvsStr::new(&piece)));
        Ok(Value::array(out))
    }
}

/// The pieces a non-empty `separator` cuts `subject` into, left to right, with
/// every occurrence found by [`find_from`] under `case` so that none cuts a
/// grapheme. One piece more than there are occurrences. Each piece is the
/// subject's own text, in its own case.
///
/// Every search runs over the whole subject from an offset, so under
/// [`Case::Letter`] a `Σ` reads the same neighbours `indexOf` reads.
///
/// The search polls the request's deadline through `walk`. When a poll finds
/// that the deadline has passed, the next item is that error and the
/// iterator ends.
fn separated<'a>(
    subject: &'a str,
    separator: &'a str,
    case: Case,
    walk: &mut Walk<'_>,
) -> impl Iterator<Item = Result<&'a str, Fault>> {
    let mut rest = Some(0usize);
    std::iter::from_fn(move || {
        let start = rest?;
        match find_at(subject, separator, case, start, walk) {
            Ok(Some((at, matched))) => {
                rest = Some(at + matched);
                Some(Ok(&subject[start..at]))
            }
            Ok(None) => {
                rest = None;
                Some(Ok(&subject[start..]))
            }
            Err(fault) => {
                rest = None;
                Some(Err(fault))
            }
        }
    })
}

nvs_runtime::nvs_helper! {
    /// `Core\Str::chunk(string $s, uint $size): array<string>` — replacing
    /// PHP's `str_split`, `mb_str_split` and `chunk_split`.
    ///
    /// One member for all three because they differ only in what they count
    /// and what they do with the pieces: `str_split` counts bytes,
    /// `mb_str_split` counts code points, and `chunk_split` joins the same
    /// pieces back with a separator, which is `Str::join` on this member's
    /// answer. The unit here is [`crate::granularity::DEFAULT`] like every
    /// other length in this class, so the last chunk is the only short one and
    /// **no chunk ever splits a grapheme cluster** — the failure a byte-counted
    /// `str_split` produces, and the reason it cannot be used on text at all.
    ///
    /// **A size of `0` throws**, as PHP 8's `str_split` does: there is no chunk
    /// count that answers it, and any other reading — the subject unsplit, an
    /// empty array — hides a computed size that came out zero by mistake.
    ///
    /// An empty subject is **no chunks**, not one empty one. That parts company
    /// with [`nvs_core_str_split`], which answers `[""]`, and deliberately: a
    /// separator-split asks "what lies between the separators" and there is one
    /// such region, while this asks "how does the text divide" and empty text
    /// divides into nothing. PHP 8.2 made `str_split("")` the same `[]`.
    fn nvs_core_str_chunk(_ctx, args: [2]) {
        let subject = text(&args[0], "chunk", "the subject")?;
        let size = count(&args[1], "chunk", "the chunk size")?;
        if size == 0 {
            return Err(Fault::thrown(
                "Core\\Str::chunk(): the chunk size must be at least 1",
            ));
        }

        let mut out = NvsArray::new();
        let mut start = 0usize;
        let mut at = 0usize;
        let mut held = 0usize;
        for piece in crate::granularity::DEFAULT.pieces(subject) {
            at += piece.len();
            held += 1;
            if held == size {
                out.append(Value::text(&subject[start..at]));
                start = at;
                held = 0;
            }
        }
        if start < subject.len() {
            out.append(Value::text(&subject[start..]));
        }
        Ok(Value::array(out))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Str::lines(string $s): array<string>` — replacing
    /// `explode(PHP_EOL, …)` and the splitting half of `file()`.
    ///
    /// See [`line_pieces`] for the three terminators it accepts and why the
    /// platform's own line ending is never consulted.
    fn nvs_core_str_lines(_ctx, args: [1]) {
        let subject = text(&args[0], "lines", "the subject")?;
        Ok(Value::array(lines_array(subject.as_bytes(), "Core\\Str::lines")?))
    }
}

/// `subject`'s lines, without their terminators.
///
/// **`\n`, `\r\n` and a lone `\r` all end a line**, on every platform, and
/// nothing here reads the host's own line ending — which is why Novis has no
/// `PHP_EOL` equivalent to pass in. Text arriving over a request, out of a
/// file written elsewhere, or off a Windows editor is the ordinary case, and a
/// member that split on one of the three would answer with a `\r` still glued
/// to every line of the other two.
///
/// **A trailing terminator does not produce a final empty line**, so
/// `lines("a\n")` is one line rather than two and a file that ends the way a
/// text file is supposed to end does not need its last element discarded. An
/// interior empty line is still a line: `lines("a\n\nb")` is three. An empty
/// subject has no lines at all.
///
/// No grapheme cluster is split by any of this: `\r\n` is one cluster under
/// UAX #29's GB3 and is consumed whole, and a lone `\r` is a cluster of its
/// own.
///
/// **It divides octets, not validated text**, because [`crate::io`]'s `lines`
/// is the other caller and a file `Core\IO::read` hands back was never asked
/// to be UTF-8 — the class's own module doc owns that. All three terminators
/// are ASCII and no multi-byte sequence contains an ASCII byte, so the pieces
/// of valid text are the same either way and this is the one place that
/// decides what a line is.
///
/// **The pieces are yielded one at a time and nothing is collected**, so
/// [`lines_array`] can walk them once to count and once to build, and neither
/// walk allocates.
pub(crate) fn line_pieces(subject: &[u8]) -> impl Iterator<Item = &[u8]> {
    let (mut start, mut at) = (0usize, 0usize);
    std::iter::from_fn(move || {
        while at < subject.len() {
            let end = at;
            match subject[at] {
                b'\n' => at += 1,
                b'\r' => at += usize::from(subject.get(at + 1) == Some(&b'\n')) + 1,
                _ => {
                    at += 1;
                    continue;
                }
            }
            let line = &subject[start..end];
            start = at;
            return Some(line);
        }
        if start < subject.len() {
            let line = &subject[start..];
            start = subject.len();
            return Some(line);
        }
        None
    })
}

/// `subject`'s lines as a list of strings, for `Core\Str::lines`, with
/// `member` the qualified name it reports.
///
/// **The list is paid for before it is built.** Its lines are counted first
/// and the whole entry storage goes through `nvs_runtime::affordable` and
/// [`NvsArray::try_reserve`], `arr.rs`'s `append_copies` pair. An append asks
/// no budget, so a list grown line by line passes the request's ceiling many
/// times over before the breach is reported, and a text of line breaks alone
/// costs sixteen times its own length in entries. The counting walk only reads
/// bytes, and the reservation saves the list's own growth.
///
/// Each line's string still asks the budget as it is allocated, and their
/// bytes together are never more than the subject's.
pub(crate) fn lines_array(subject: &[u8], member: &str) -> Result<NvsArray, Fault> {
    let count = line_pieces(subject).count();
    let entries = count.checked_mul(std::mem::size_of::<Value>());
    nvs_runtime::affordable(entries, member)?;
    let mut out = NvsArray::new();
    if !out.try_reserve(count) {
        return Err(Fault::thrown(format!(
            "{member}: the result is larger than any array this process could hold"
        )));
    }
    for line in line_pieces(subject) {
        #[expect(
            clippy::disallowed_methods,
            reason = "each caller passes UTF-8 it has checked, and a line is cut at ASCII breaks"
        )]
        out.append(Value::str(NvsStr::new(line)));
    }
    Ok(out)
}

nvs_runtime::nvs_helper! {
    /// `Core\Str::graphemes(string $s): array<string>` — the split half of
    /// intl's `grapheme_*` family.
    ///
    /// [`crate::granularity::Unit::Grapheme`] written out as a member. This is
    /// the unit every other length in this class already counts in
    /// ([`crate::granularity::DEFAULT`]), so `graphemes($s)` is exactly what
    /// `Str::at` walks and `Str::length` counts — a program that needs the
    /// pieces themselves does not have to reimplement the boundary rule to get
    /// them, which is the mistake `str_split` invites.
    ///
    /// An empty subject is **no pieces**, matching [`nvs_core_str_chunk`] for
    /// the same reason: empty text divides into nothing.
    fn nvs_core_str_graphemes(_ctx, args: [1]) {
        let subject = text(&args[0], "graphemes", "the subject")?;
        let mut out = NvsArray::new();
        for piece in crate::granularity::Unit::Grapheme.pieces(subject) {
            out.append(Value::text(piece));
        }
        Ok(Value::array(out))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Str::codePoints(string $s): array<uint>` — replacing
    /// `mb_str_split` + `mb_ord` and `unpack("N*", …)`.
    ///
    /// One member rather than the two steps PHP needs, and it answers the
    /// scalar values rather than one-code-point strings: a program asking for
    /// code points wants the numbers, and `Str::graphemes` is already the
    /// member that answers pieces of text. Every element is a Unicode scalar
    /// value, so it is in `0..=0x10FFFF` and never a surrogate — `string` is
    /// guaranteed well-formed UTF-8 (`rule:types/bytes`), which is what makes this
    /// total where PHP's `mb_ord` has a failure mode.
    ///
    /// **This is [`crate::granularity::Unit::CodePoint`], not the class
    /// default**, and that is the point of the member: it is the one place a
    /// program asks for scalar values on purpose rather than by accident.
    /// `codePoints("é\u{0301}")` is two, where `graphemes` of the same subject
    /// is one.
    fn nvs_core_str_code_points(_ctx, args: [1]) {
        let subject = text(&args[0], "codePoints", "the subject")?;
        let mut out = NvsArray::new();
        for piece in crate::granularity::Unit::CodePoint.pieces(subject) {
            let point = piece.chars().next().expect("a code point piece is one char");
            out.append(Value::uint(u64::from(point as u32)));
        }
        Ok(Value::array(out))
    }
}

/// `subject` with every leading and/or trailing grapheme drawn from
/// `characters` removed — the shared body of `trim`/`trimStart`/`trimEnd`.
///
/// **A trim removes whole graphemes.** A grapheme at a trimmed end is removed
/// when the set has **every** code point of it, so `trim("e\u{301}", {
/// characters: "\u{301}" })` keeps `e` with its mark, and the default set
/// still removes a `\r\n` pair, one grapheme of two code points both in the
/// set. The set stays a set of code points: read as graphemes, the default's
/// `"\n\r"` would be one unit and would no longer trim `\r\n`.
///
/// Two deliberate divergences from PHP's `trim`, both consequences of `rule:types/bytes`
/// making a `string` text rather than bytes, and of `rule:core-api/shape-rules` R13 refusing a
/// mini-language inside an argument:
///
/// * The set is matched by **grapheme**, not by byte, so a multi-byte
///   character can be trimmed and a lone continuation byte can never be.
/// * PHP's `"a..z"` range syntax is **not** interpreted. A `.` in the set is a
///   `.`, and nothing else.
///
/// The set is read once into a [`TrimSet`], so each code point of the subject
/// costs one lookup whatever the set's length. Searching `characters` itself
/// per character made a long set against a long subject quadratic. An end
/// whose byte and its neighbour are ASCII and not `\r\n` is one grapheme of one
/// byte and never reaches the segmenter. Elsewhere the segmenter walks only
/// the graphemes trimmed, plus the one kept. One cursor serves the whole trim
/// of the end: whether a flag ends at a place depends on every flag before it
/// in the run, and the cursor counts a run once.
///
/// # Errors
///
/// The `FATAL` [`nvs_runtime::affordable`] reports when the set's non-ASCII
/// characters do not fit under the request's memory limit.
fn trimmed<'a>(
    subject: &'a str,
    characters: &str,
    start: bool,
    end: bool,
    member: &str,
) -> Result<&'a str, Fault> {
    let set = TrimSet::of(characters, member)?;
    let whole = |g: &str| g.chars().all(|c| set.has(c));
    let mut out = subject;
    if start {
        while !out.is_empty() {
            let n = first_grapheme_len(out);
            if !whole(&out[..n]) {
                break;
            }
            out = &out[n..];
        }
    }
    if end {
        let text = out;
        let mut cursor = unicode_segmentation::GraphemeCursor::new(text.len(), text.len(), true);
        while !out.is_empty() {
            let cut = last_grapheme_start(text, out.len(), &mut cursor);
            if !whole(&out[cut..]) {
                break;
            }
            out = &out[..cut];
        }
    }
    Ok(out)
}

/// The byte length of the first grapheme of `s`, which is not empty. An ASCII
/// byte followed by an ASCII byte or by nothing is one grapheme unless the two
/// are `\r\n`, so that case never reaches the segmenter.
fn first_grapheme_len(s: &str) -> usize {
    let b = s.as_bytes();
    if b[0].is_ascii() && (b.len() == 1 || (b[1].is_ascii() && !(b[0] == b'\r' && b[1] == b'\n'))) {
        return 1;
    }
    unicode_segmentation::UnicodeSegmentation::graphemes(s, true)
        .next()
        .map_or(s.len(), str::len)
}

/// Where the last grapheme of `text[..end]` starts. `end` is a grapheme boundary
/// past 0, and an ASCII byte takes [`first_grapheme_len`]'s path. `cursor` is
/// over `text`. It keeps what it counted while the calls go backwards, and
/// starts again after a stretch of ASCII that never reached it.
fn last_grapheme_start(
    text: &str,
    end: usize,
    cursor: &mut unicode_segmentation::GraphemeCursor,
) -> usize {
    let b = text.as_bytes();
    if b[end - 1].is_ascii()
        && (end == 1 || (b[end - 2].is_ascii() && !(b[end - 2] == b'\r' && b[end - 1] == b'\n')))
    {
        return end - 1;
    }
    if cursor.cur_cursor() != end {
        cursor.set_cursor(end);
    }
    // The whole text is the one chunk, so the cursor never asks for context.
    cursor.prev_boundary(text, 0).ok().flatten().unwrap_or(0)
}

/// The characters one trim removes: a bit per ASCII character, and every
/// other character sorted for a binary search.
///
/// The sorted list spends four bytes per non-ASCII character of the set, for
/// the length of one call, and asks the request's budget for them first. A set
/// of ASCII characters alone, which the default is, allocates nothing.
struct TrimSet {
    ascii: u128,
    other: Vec<char>,
}

impl TrimSet {
    fn of(characters: &str, member: &str) -> Result<Self, Fault> {
        let mut ascii = 0u128;
        let mut wide = 0usize;
        for c in characters.chars() {
            if c.is_ascii() {
                ascii |= 1u128 << u32::from(c);
            } else {
                wide += 1;
            }
        }
        let mut other = Vec::new();
        if wide > 0 {
            nvs_runtime::affordable(wide.checked_mul(std::mem::size_of::<char>()), member)?;
            other.reserve_exact(wide);
            other.extend(characters.chars().filter(|c| !c.is_ascii()));
            other.sort_unstable();
            other.dedup();
        }
        Ok(Self { ascii, other })
    }

    fn has(&self, c: char) -> bool {
        if c.is_ascii() {
            self.ascii & (1u128 << u32::from(c)) != 0
        } else {
            self.other.binary_search(&c).is_ok()
        }
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Str::trim(string $s, { characters?: string }): string` — replacing
    /// PHP's `trim`. [`trimmed`] owns the two divergences from it, and
    /// `crate::registry`'s `TRIM_OPTIONS` owns the default set.
    fn nvs_core_str_trim(_ctx, args: [2]) -> Cut, owns NvsStr {
        let subject = text(&args[0], "trim", "the subject")?;
        let characters = text(&args[1], "trim", "the `characters` option")?;
        Ok(Cut::to(subject, trimmed(subject, characters, true, true, r"Core\Str::trim")?))
    } apply(cut, subject) {
        kept(cut, subject)
    }
}

/// What a cutting member keeps of its subject: a byte range on character
/// boundaries, and how many grapheme clusters the cut removes where the member
/// counted them.
pub(crate) struct Cut {
    range: std::ops::Range<usize>,
    removed: Option<usize>,
}

impl Cut {
    /// The cut that keeps `part`, a slice of `subject`, with no count.
    fn to(subject: &str, part: &str) -> Self {
        let start = part.as_ptr().addr() - subject.as_ptr().addr();
        Self {
            range: start..start + part.len(),
            removed: None,
        }
    }

    /// The cut that keeps the bytes `start..end`, or nothing where that window
    /// is not inside `subject`.
    fn window(subject: &str, start: usize, end: usize) -> Self {
        let range = if subject.get(start..end).is_some() {
            start..end
        } else {
            0..0
        };
        Self {
            range,
            removed: None,
        }
    }
}

/// The subject with only `cut` kept. A sole subject that keeps at least half
/// of its capacity keeps its allocation, and no kept byte moves. A shorter cut
/// and a shared subject are copied, and only the kept bytes are
/// ([`NvsStr::keep`]).
#[expect(
    clippy::disallowed_methods,
    reason = "a cut on character boundaries of a `string` leaves UTF-8"
)]
fn kept(cut: Cut, subject: NvsStr) -> Value {
    Value::str(subject.keep(cut.range, cut.removed))
}

/// The `string` argument itself, as the result of a member that found nothing to
/// change. It costs one retain and no allocation.
///
/// The argument and a copy of it are the same value to every reader: a `string`
/// carries no taint or secret state at run time, only in its type, and the
/// member's signature gives the result its type.
pub(crate) fn unchanged(argument: Value) -> HelperResult {
    Ok(crate::socket::retained(argument))
}

nvs_runtime::nvs_helper! {
    /// `Core\Str::trimStart(string $s, { characters?: string }): string` —
    /// replacing PHP's `ltrim`. See [`nvs_core_str_trim`].
    fn nvs_core_str_trim_start(_ctx, args: [2]) -> Cut, owns NvsStr {
        let subject = text(&args[0], "trimStart", "the subject")?;
        let characters = text(&args[1], "trimStart", "the `characters` option")?;
        let part = trimmed(subject, characters, true, false, r"Core\Str::trimStart")?;
        Ok(Cut::to(subject, part))
    } apply(cut, subject) {
        kept(cut, subject)
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Str::trimEnd(string $s, { characters?: string }): string` —
    /// replacing PHP's `rtrim`/`chop`. See [`nvs_core_str_trim`].
    fn nvs_core_str_trim_end(_ctx, args: [2]) -> Cut, owns NvsStr {
        let subject = text(&args[0], "trimEnd", "the subject")?;
        let characters = text(&args[1], "trimEnd", "the `characters` option")?;
        let part = trimmed(subject, characters, false, true, r"Core\Str::trimEnd")?;
        Ok(Cut::to(subject, part))
    } apply(cut, subject) {
        kept(cut, subject)
    }
}

/// How a member compares text: by its characters, or without case by one of
/// the two mappings `rule:core-classes/ignore-case-folds-and-by-letter-lowercases`
/// defines.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Case {
    /// Character for character, which for UTF-8 is byte for byte.
    Exact,
    /// `{ ignoreCase: true }`: each character as [`nvs_core_str_fold`] maps
    /// it, so `ß` is `ss`.
    Fold,
    /// `{ ignoreCaseByLetter: true }`: each character as [`nvs_core_str_lower`]
    /// maps it, word-final `Σ` included, so `ß` and `SS` differ.
    Letter,
}

/// The [`Case`] a member's `ignoreCase` and `ignoreCaseByLetter` options name.
///
/// # Errors
///
/// A thrown error when both are `true`, naming `member`; and `boolean`'s
/// `FATAL` for an argument that is not a `bool`.
fn case_option(fold: &Value, letter: &Value, member: &str) -> Result<Case, Fault> {
    let fold = boolean(fold, member, "the `ignoreCase` option")?;
    let letter = boolean(letter, member, "the `ignoreCaseByLetter` option")?;
    match (fold, letter) {
        (true, true) => Err(Fault::thrown(format!(
            "Core\\Str::{member}(): `ignoreCase` and `ignoreCaseByLetter` cannot both be \
             `true`. Choose one of them."
        ))),
        (true, false) => Ok(Case::Fold),
        (false, true) => Ok(Case::Letter),
        (false, false) => Ok(Case::Exact),
    }
}

/// One original character's mapping under a [`Case`]: one to three `char`s.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Mapped {
    chars: [char; 3],
    len: usize,
}

impl Mapped {
    fn one(c: char) -> Self {
        Self {
            chars: [c, '\0', '\0'],
            len: 1,
        }
    }

    fn of(mapping: impl Iterator<Item = char>) -> Self {
        let mut out = Self {
            chars: ['\0'; 3],
            len: 0,
        };
        // Neither full mapping gives more than three characters.
        for (slot, c) in out.chars.iter_mut().zip(mapping) {
            *slot = c;
            out.len += 1;
        }
        out
    }

    fn as_slice(&self) -> &[char] {
        &self.chars[..self.len]
    }
}

/// The character `c` at byte `at` of `subject`, mapped under `case`. `subject`
/// is the whole string, because [`Case::Letter`] reads `Σ`'s neighbours
/// ([`word_final_sigma`]). An ASCII character maps to its ASCII lower case
/// under both mappings.
fn map_char(subject: &str, at: usize, c: char, case: Case) -> Mapped {
    use caseless::Caseless as _;
    match case {
        Case::Exact => Mapped::one(c),
        _ if c.is_ascii() => Mapped::one(c.to_ascii_lowercase()),
        Case::Fold => Mapped::of(std::iter::once(c).default_case_fold()),
        Case::Letter => {
            let c = match c {
                'Σ' if word_final_sigma(subject, at) => 'ς',
                'Σ' => 'σ',
                c => c,
            };
            Mapped::of(c.to_lowercase())
        }
    }
}

/// What `Core\Str::lower`, `Core\Str::upper` or `Core\Str::fold` returns for
/// `text`, by the same mappings as those members, and `None` for any other
/// `member`. The compiler reads it for a literal a mapped call is compared
/// with: `nvs_types` warns where the literal is not its own mapping, and
/// `nvs_ir` compares without a copy where it is.
#[must_use]
pub fn case_mapped_text(member: &str, text: &str) -> Option<String> {
    use caseless::Caseless as _;
    Some(match member {
        "lower" => text
            .char_indices()
            .flat_map(|(at, c)| map_char(text, at, c, Case::Letter))
            .collect(),
        "upper" => text.chars().flat_map(char::to_uppercase).collect(),
        "fold" => text.chars().default_case_fold().collect(),
        _ => return None,
    })
}

/// Every character of `text` mapped under `case`, in order, without building a
/// second string.
fn mapped_text(text: &str, case: Case) -> impl Iterator<Item = char> + '_ {
    text.char_indices()
        .flat_map(move |(at, c)| map_char(text, at, c, case))
}

impl IntoIterator for Mapped {
    type Item = char;
    type IntoIter = std::iter::Take<std::array::IntoIter<char, 3>>;

    fn into_iter(self) -> Self::IntoIter {
        self.chars.into_iter().take(self.len)
    }
}

/// Where `needle` next occurs in `haystack`, and how many bytes it matched —
/// the two halves a replacement needs, and the reason this is not just
/// `str::find`: a match without case can be a different byte length from the
/// needle it matched (`straße` matches `STRASSE`), so the length has to come
/// out of the match rather than out of the pattern.
///
/// Without case, the search maps both sides by [`map_char`] and looks for
/// the mapped needle in the mapped haystack. **A match starts and ends on a
/// whole original character**, so the needle `"s"` never matches half of `ß`.
///
/// **A match starts and ends on a grapheme boundary**, or it is not a match:
/// every position in a `string` is a grapheme (`rule:types/string-is-utf8`),
/// so `"e"` does not occur in a decomposed `"é"`, and one regional indicator
/// does not occur in a flag. [`Boundaries`] is that test, and every member
/// of the search family reaches it through this function or [`rfind_from`].
/// `startsWith` and `endsWith` make the same test at their one cut with
/// [`on_boundary`], and `replaceAll` with [`Boundaries`] at each match.
///
/// The scan is Knuth–Morris–Pratt over mapped `char`s, so it is linear in the
/// haystack plus the needle. Trying the needle at every start is the haystack's
/// length times the needle's, which a request reaches with one long needle
/// that almost matches — or, case-sensitively, one whose every occurrence
/// starts inside a cluster. The tables cost about 20 bytes per mapped needle
/// `char`, per call, freed before it returns. A case-sensitive search tries
/// `str::find` first, and pays for the tables only when that first occurrence
/// is not on boundaries.
///
/// A haystack cut from a larger subject at a grapheme boundary has the same
/// boundaries as that subject over the part it covers, so a caller may pass a
/// suffix or a prefix that starts or ends on one.
///
/// The search polls the request's deadline through `walk`, as [`Walk`] says.
///
/// # Errors
///
/// The deadline's [`Fault::Fatal`], naming `walk`'s member.
fn find_from(
    haystack: &str,
    needle: &str,
    case: Case,
    walk: &mut Walk<'_>,
) -> Result<Option<(usize, usize)>, Fault> {
    find_counted(haystack, 0, needle, case, walk, &mut || {})
}

/// The byte offset of the first match `Core\Str::contains` makes with its
/// default options, or `None` where it returns `false`. It is [`find_from`],
/// for `Core\Test::assertContainsText` and `Core\Test::assertNotContainsText`,
/// so a test and the code it tests never disagree about what a substring is.
///
/// # Errors
///
/// The deadline's [`Fault::Fatal`], naming `member`.
pub(crate) fn first_match(
    ctx: &nvs_runtime::Ctx,
    haystack: &str,
    needle: &str,
    member: &'static str,
) -> Result<Option<usize>, Fault> {
    let found = find_from(haystack, needle, Case::Exact, &mut Walk::new(ctx, member))?;
    Ok(found.map(|(at, _)| at))
}

/// How many steps a search or a comparison in this module takes between two
/// polls of the request's deadline.
///
/// `rule:http-server/time-is-bounded-inside-a-helper`: a step is one byte a
/// plain search reads, or one character a case-insensitive search or a
/// comparison reads. The slowest step maps a character to lowercase, which
/// takes a few nanoseconds, so 64 Ki steps take well under a millisecond.
/// A string shorter than this never reaches a poll.
const POLL_STEPS: usize = 64 * 1024;

/// How many bytes [`plain_find`] and [`plain_rfind`] give one call of
/// `str::find` or `str::rfind`, at least. A haystack this long or shorter is
/// searched in one call.
const SEARCH_WINDOW: usize = POLL_STEPS;

/// The request's deadline, as a search or a comparison in this module polls
/// it.
///
/// [`Walk::walked`] counts steps, and every [`POLL_STEPS`] steps it reads the
/// deadline through `nvs_runtime::poll_deadline`. Cost: making one is free,
/// a step is one subtraction and one branch, and a poll is one relaxed load.
/// It holds no reference count, so a short string pays only the branch.
struct Walk<'c> {
    /// The context whose deadline is read.
    ctx: &'c nvs_runtime::Ctx,
    /// The member a stop names, such as `Core\Str::indexOf`.
    member: &'static str,
    /// Steps left before the next poll.
    until_poll: usize,
}

impl<'c> Walk<'c> {
    /// A counter over `ctx`'s deadline, with a full [`POLL_STEPS`] before its
    /// first poll.
    fn new(ctx: &'c nvs_runtime::Ctx, member: &'static str) -> Self {
        Self {
            ctx,
            member,
            until_poll: POLL_STEPS,
        }
    }

    /// Counts `steps` steps, and polls the deadline when they reach
    /// [`POLL_STEPS`] since the last poll.
    ///
    /// # Errors
    ///
    /// The deadline's [`Fault::Fatal`], naming the member, when a poll finds
    /// that the deadline has passed.
    #[inline]
    fn walked(&mut self, steps: usize) -> Result<(), Fault> {
        if steps < self.until_poll {
            self.until_poll -= steps;
            return Ok(());
        }
        self.until_poll = POLL_STEPS;
        nvs_runtime::poll_deadline(self.ctx, self.member)
    }
}

/// The largest character boundary of `text` at or before `at`.
fn boundary_at_or_before(text: &str, mut at: usize) -> usize {
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

/// The smallest character boundary of `text` at or after `at`, where `at` is
/// at most `text.len()`.
fn boundary_at_or_after(text: &str, mut at: usize) -> usize {
    while !text.is_char_boundary(at) {
        at += 1;
    }
    at
}

/// `haystack.find(needle)`, with a poll of the deadline between windows.
///
/// Each window is `SEARCH_WINDOW.max(needle.len()) + needle.len()` bytes, and
/// the next one starts `needle.len() - 1` bytes before this one ends. So every
/// occurrence lies wholly inside the first window that reaches its end, and
/// the first match found is the first in the haystack. The result is the same
/// as one `str::find` over the whole. The windows overlap by less than half,
/// so the search reads each byte at most twice. The bytes read count as steps
/// of `walk`.
fn plain_find(haystack: &str, needle: &str, walk: &mut Walk<'_>) -> Result<Option<usize>, Fault> {
    let span = SEARCH_WINDOW.max(needle.len()) + needle.len();
    let mut start = 0usize;
    loop {
        let end = boundary_at_or_before(haystack, haystack.len().min(start + span));
        let found = haystack[start..end].find(needle);
        walk.walked(found.map_or(end - start, |at| at + needle.len()))?;
        if let Some(at) = found {
            return Ok(Some(start + at));
        }
        if end == haystack.len() {
            return Ok(None);
        }
        // `needle` is not empty here, because an empty needle is found at
        // the start of the first window.
        start = boundary_at_or_before(haystack, end + 1 - needle.len());
    }
}

/// `haystack.rfind(needle)`, with a poll of the deadline between windows.
///
/// [`plain_find`]'s windows, walked from the end: the next window ends
/// `needle.len() - 1` bytes after this one starts. The result is the same as
/// one `str::rfind` over the whole.
fn plain_rfind(haystack: &str, needle: &str, walk: &mut Walk<'_>) -> Result<Option<usize>, Fault> {
    let span = SEARCH_WINDOW.max(needle.len()) + needle.len();
    let mut end = haystack.len();
    loop {
        let start = boundary_at_or_before(haystack, end.saturating_sub(span));
        let found = haystack[start..end].rfind(needle);
        walk.walked(found.map_or(end - start, |at| end - start - at))?;
        if let Some(at) = found {
            return Ok(Some(start + at));
        }
        if start == 0 {
            return Ok(None);
        }
        // `needle` is not empty here, because an empty needle is found at
        // the end of the first window.
        end = boundary_at_or_after(haystack, start + needle.len() - 1);
    }
}

/// A mapped character that is not the first of its original character's
/// mapping, in [`find_counted`]'s ring of starts, or not the last, in
/// [`rfind_in`]'s ring of ends. No match may start or end there.
const INSIDE: usize = usize::MAX;

/// [`find_from`] over `subject` from byte `from`, which is a grapheme boundary,
/// with offsets in `subject`. The whole of `subject` is the context
/// [`Case::Letter`] reads `Σ`'s neighbours in.
///
/// It calls `step` once per character the scan reads and once per fallback it
/// takes, in the table and in the scan. A test counts the steps to check the
/// scan is linear on any machine. [`find_from`] passes a closure that does
/// nothing, so the count costs nothing outside a test.
fn find_counted(
    subject: &str,
    from: usize,
    needle: &str,
    case: Case,
    walk: &mut Walk<'_>,
    step: &mut impl FnMut(),
) -> Result<Option<(usize, usize)>, Fault> {
    let haystack = &subject[from..];
    let mut boundaries = Boundaries::from(from);
    if case == Case::Exact {
        let Some(at) = plain_find(haystack, needle, walk)? else {
            return Ok(None);
        };
        if boundaries.around(subject, from + at, from + at + needle.len()) {
            return Ok(Some((from + at, needle.len())));
        }
    }
    // Where the table's scan starts. A plain-ASCII scan that reaches a byte
    // outside ASCII has checked every match that ends before that byte.
    let mut scan = from;
    if case != Case::Exact && plain_needle(needle) {
        match ascii_find(haystack, needle.as_bytes(), walk, step)? {
            Ascii::Found(at) => return Ok(at.map(|at| (from + at, needle.len()))),
            Ascii::Outside(at) => scan = from + at.saturating_sub(needle.len() - 1),
        }
    }
    let wanted = mapped_needle(needle, case, walk)?;
    if wanted.is_empty() {
        return Ok(Some((from, 0)));
    }
    let n = wanted.len();
    afford_tables(n, walk.member)?;
    let fallback = fallback_counted(&wanted, walk, step)?;
    // Where the original character of each of the last `n` mapped characters
    // starts, or `INSIDE` for one that is not the first of its mapping, so a
    // match's start is known when its last character is read.
    let mut starts = vec![INSIDE; n];
    let mut q = 0usize;
    let mut j = 0usize;
    for (at, found) in subject[scan..].char_indices() {
        let at = scan + at;
        step();
        walk.walked(1)?;
        let mapped = map_char(subject, at, found, case);
        let end = at + found.len_utf8();
        for (i, &next) in mapped.as_slice().iter().enumerate() {
            starts[j % n] = if i == 0 { at } else { INSIDE };
            while q > 0 && next != wanted[q] {
                step();
                q = fallback[q - 1];
            }
            if next == wanted[q] {
                q += 1;
            }
            if q == n {
                let start = starts[(j + 1 - n) % n];
                if i + 1 == mapped.len && start != INSIDE && boundaries.around(subject, start, end)
                {
                    return Ok(Some((start, end - start)));
                }
                q = fallback[q - 1];
            }
            j += 1;
        }
    }
    Ok(None)
}

/// Where the **last** occurrence of `needle` that lies wholly inside
/// `haystack` begins, and how many bytes it matched — [`rfind_in`] over the
/// whole of it.
///
/// # Errors
///
/// The deadline's [`Fault::Fatal`], naming `walk`'s member.
fn rfind_from(
    haystack: &str,
    needle: &str,
    case: Case,
    walk: &mut Walk<'_>,
) -> Result<Option<(usize, usize)>, Fault> {
    rfind_in(haystack, haystack.len(), needle, case, walk)
}

/// Where the **last** occurrence of `needle` inside `subject[..to]` begins,
/// and how many bytes it matched — [`find_counted`] run from the end, with the same matching modes and the
/// same grapheme-boundary test. `to` is a grapheme boundary, and the whole of
/// `subject` is the context [`Case::Letter`] reads.
///
/// Every match spans the mapped needle's `char` count in the mapped haystack,
/// so the match that ends last is also the one that starts last. The scan
/// therefore runs Knuth–Morris–Pratt over the reversed mapped needle and the
/// haystack's mapped characters read backwards, and stops at the first match
/// on whole characters and boundaries it completes. That keeps it linear,
/// where finding every overlapping match from the front and keeping the last
/// costs the haystack's length times the needle's when the needle matches
/// almost everywhere.
///
/// The search polls the request's deadline through `walk`, as [`find_from`]
/// does.
///
/// # Errors
///
/// The deadline's [`Fault::Fatal`], naming `walk`'s member.
fn rfind_in(
    subject: &str,
    to: usize,
    needle: &str,
    case: Case,
    walk: &mut Walk<'_>,
) -> Result<Option<(usize, usize)>, Fault> {
    let haystack = &subject[..to];
    let mut boundaries = Boundaries::from(0);
    if case == Case::Exact {
        let Some(at) = plain_rfind(haystack, needle, walk)? else {
            return Ok(None);
        };
        if boundaries.around(subject, at, at + needle.len()) {
            return Ok(Some((at, needle.len())));
        }
    }
    // Where the table's scan ends. A plain-ASCII scan from the end that
    // reaches a byte outside ASCII has checked every match that starts after
    // that byte. Each byte after it is one character, so a match that holds
    // it ends at most `needle.len() - 1` bytes later.
    let mut scan = to;
    if case != Case::Exact && plain_needle(needle) {
        match ascii_rfind(haystack, needle.as_bytes(), walk)? {
            Ascii::Found(at) => return Ok(at.map(|at| (at, needle.len()))),
            Ascii::Outside(at) => scan = to.min(at + needle.len()),
        }
    }
    let mut wanted = mapped_needle(needle, case, walk)?;
    wanted.reverse();
    if wanted.is_empty() {
        return Ok(Some((to, 0)));
    }
    let n = wanted.len();
    afford_tables(n, walk.member)?;
    let fallback = fallback_counted(&wanted, walk, &mut || {})?;
    // Where the original character of each of the last `n` mapped characters
    // read ends, or `INSIDE` for one that is not the last of its mapping, so a
    // match's end is known when its first character is read.
    let mut ends = vec![INSIDE; n];
    let mut q = 0usize;
    let mut j = 0usize;
    for (at, found) in subject[..scan].char_indices().rev() {
        walk.walked(1)?;
        let mapped = map_char(subject, at, found, case);
        for (i, &next) in mapped.as_slice().iter().rev().enumerate() {
            ends[j % n] = if i == 0 {
                at + found.len_utf8()
            } else {
                INSIDE
            };
            while q > 0 && next != wanted[q] {
                q = fallback[q - 1];
            }
            if next == wanted[q] {
                q += 1;
            }
            if q == n {
                let end = ends[(j + 1 - n) % n];
                if i + 1 == mapped.len && end != INSIDE && boundaries.around(subject, at, end) {
                    return Ok(Some((at, end - at)));
                }
                q = fallback[q - 1];
            }
            j += 1;
        }
    }
    Ok(None)
}

/// Where `prefix` ends in `subject` when `subject` starts with it under
/// `case`, or `None`. This is `startsWith`'s match and `afterPrefix`'s cut.
///
/// The match is [`find_from`]'s, held to offset 0: both sides are mapped by
/// [`map_char`], the match ends after a whole original character, and it ends
/// on a grapheme boundary. So `"s"` is not a prefix of `"ß"` under
/// [`Case::Fold`], and `"ss"` is. Under a case option the end is where the
/// match ends in `subject`, which can be a different byte length from
/// `prefix`.
///
/// Cost: without a case option, one byte compare and one boundary test. With
/// one, where `prefix` and the bytes of `subject` it covers are ASCII, one
/// ASCII compare without case. Otherwise one step of `walk` per character of
/// `subject` read, and no allocation.
///
/// # Errors
///
/// The deadline's [`Fault::Fatal`], naming `walk`'s member.
fn prefix_end(
    subject: &str,
    prefix: &str,
    case: Case,
    walk: &mut Walk<'_>,
) -> Result<Option<usize>, Fault> {
    let n = prefix.len();
    let ascii = || prefix.is_ascii() && subject.as_bytes().get(..n).is_some_and(<[u8]>::is_ascii);
    if case == Case::Exact || ascii() {
        let matches = if case == Case::Exact {
            subject.starts_with(prefix)
        } else {
            subject.as_bytes()[..n].eq_ignore_ascii_case(prefix.as_bytes())
        };
        return Ok((matches && on_boundary(subject, n)).then_some(n));
    }
    let mut wanted = mapped_text(prefix, case).peekable();
    if wanted.peek().is_none() {
        return Ok(Some(0));
    }
    for (at, found) in subject.char_indices() {
        walk.walked(1)?;
        for c in map_char(subject, at, found, case) {
            if wanted.next() != Some(c) {
                return Ok(None);
            }
        }
        if wanted.peek().is_none() {
            let end = at + found.len_utf8();
            return Ok(on_boundary(subject, end).then_some(end));
        }
    }
    Ok(None)
}

/// Where `suffix` starts in `subject` when `subject` ends with it under
/// `case`, or `None`. This is `endsWith`'s match and `beforeSuffix`'s cut,
/// and the mirror of [`prefix_end`]: the same mapping, read from the end, and
/// the same cost.
///
/// # Errors
///
/// The deadline's [`Fault::Fatal`], naming `walk`'s member.
fn suffix_start(
    subject: &str,
    suffix: &str,
    case: Case,
    walk: &mut Walk<'_>,
) -> Result<Option<usize>, Fault> {
    let Some(start) = subject.len().checked_sub(suffix.len()) else {
        if case == Case::Exact {
            return Ok(None);
        }
        return suffix_start_mapped(subject, suffix, case, walk);
    };
    let tail = &subject.as_bytes()[start..];
    if case == Case::Exact || (suffix.is_ascii() && tail.is_ascii()) {
        let matches = if case == Case::Exact {
            tail == suffix.as_bytes()
        } else {
            tail.eq_ignore_ascii_case(suffix.as_bytes())
        };
        return Ok((matches && on_boundary(subject, start)).then_some(start));
    }
    suffix_start_mapped(subject, suffix, case, walk)
}

/// [`suffix_start`] under a case option, where the bytes it compares are not
/// all ASCII: both sides mapped by [`map_char`] and compared from the end.
fn suffix_start_mapped(
    subject: &str,
    suffix: &str,
    case: Case,
    walk: &mut Walk<'_>,
) -> Result<Option<usize>, Fault> {
    let mut wanted = suffix
        .char_indices()
        .rev()
        .flat_map(|(at, c)| map_char(suffix, at, c, case).into_iter().rev())
        .peekable();
    if wanted.peek().is_none() {
        return Ok(Some(subject.len()));
    }
    for (at, found) in subject.char_indices().rev() {
        walk.walked(1)?;
        for c in map_char(subject, at, found, case).into_iter().rev() {
            if wanted.next() != Some(c) {
                return Ok(None);
            }
        }
        if wanted.peek().is_none() {
            return Ok(on_boundary(subject, at).then_some(at));
        }
    }
    Ok(None)
}

/// The longest needle the plain-ASCII search takes. Its failure table is an
/// array on the stack of this many bytes.
const ASCII_NEEDLE: usize = 64;

/// Whether a search that ignores case may take the plain-ASCII path for
/// `needle`: it is not empty, every byte is ASCII, and its failure table fits
/// on the stack.
fn plain_needle(needle: &str) -> bool {
    !needle.is_empty() && needle.len() <= ASCII_NEEDLE && needle.is_ascii()
}

/// What a plain-ASCII scan found.
enum Ascii {
    /// The scan read every byte it needed, and this is the answer.
    Found(Option<usize>),
    /// The byte at this offset is outside ASCII, so the scan stopped there.
    Outside(usize),
}

/// Knuth–Morris–Pratt's failure table for an ASCII `needle` compared without
/// case, in an array on the stack. `needle` is at most [`ASCII_NEEDLE`] bytes.
fn ascii_fallback(needle: &[u8]) -> [u8; ASCII_NEEDLE] {
    let mut fallback = [0u8; ASCII_NEEDLE];
    let mut k = 0usize;
    for i in 1..needle.len() {
        while k > 0 && !needle[i].eq_ignore_ascii_case(&needle[k]) {
            k = usize::from(fallback[k - 1]);
        }
        if needle[i].eq_ignore_ascii_case(&needle[k]) {
            k += 1;
        }
        // `k` is below `needle.len()`, which is at most 64.
        fallback[i] = u8::try_from(k).unwrap_or(u8::MAX);
    }
    fallback
}

/// [`find_counted`] without case, for a [`plain_needle`], folding each byte
/// as it is read. It builds no table on the heap. ASCII letters fold only to
/// ASCII letters, but a letter outside ASCII can fold to an ASCII one (the
/// Kelvin sign folds to `k`), so the scan stops at the first byte outside
/// ASCII and gives its offset. `step` is called as [`find_counted`] calls it.
fn ascii_find(
    haystack: &str,
    needle: &[u8],
    walk: &mut Walk<'_>,
    step: &mut impl FnMut(),
) -> Result<Ascii, Fault> {
    let fallback = ascii_fallback(needle);
    let mut q = 0usize;
    for (at, &byte) in haystack.as_bytes().iter().enumerate() {
        step();
        walk.walked(1)?;
        if !byte.is_ascii() {
            return Ok(Ascii::Outside(at));
        }
        while q > 0 && !byte.eq_ignore_ascii_case(&needle[q]) {
            step();
            q = usize::from(fallback[q - 1]);
        }
        if byte.eq_ignore_ascii_case(&needle[q]) {
            q += 1;
        }
        if q == needle.len() {
            let start = at + 1 - needle.len();
            if whole_clusters(haystack, start, at + 1) {
                return Ok(Ascii::Found(Some(start)));
            }
            q = usize::from(fallback[q - 1]);
        }
    }
    Ok(Ascii::Found(None))
}

/// [`ascii_find`] from the end, as [`rfind_from`] is [`find_from`] from the
/// end: the needle is compared backwards. [`Ascii::Outside`] gives the offset
/// of the last byte of the character outside ASCII.
fn ascii_rfind(haystack: &str, needle: &[u8], walk: &mut Walk<'_>) -> Result<Ascii, Fault> {
    let mut reversed = [0u8; ASCII_NEEDLE];
    for (slot, &byte) in reversed.iter_mut().zip(needle.iter().rev()) {
        *slot = byte;
    }
    let wanted = &reversed[..needle.len()];
    let fallback = ascii_fallback(wanted);
    let mut q = 0usize;
    for (at, &byte) in haystack.as_bytes().iter().enumerate().rev() {
        walk.walked(1)?;
        if !byte.is_ascii() {
            return Ok(Ascii::Outside(at));
        }
        while q > 0 && !byte.eq_ignore_ascii_case(&wanted[q]) {
            q = usize::from(fallback[q - 1]);
        }
        if byte.eq_ignore_ascii_case(&wanted[q]) {
            q += 1;
        }
        if q == wanted.len() {
            if whole_clusters(haystack, at, at + wanted.len()) {
                return Ok(Ascii::Found(Some(at)));
            }
            q = usize::from(fallback[q - 1]);
        }
    }
    Ok(Ascii::Found(None))
}

/// Whether `haystack[start..end]` is a run of whole grapheme clusters: both
/// ends are cluster boundaries.
///
/// Two ASCII bytes either side of an offset are a boundary unless they are
/// `\r\n`, which is the one ASCII pair UAX #29 joins, so text that is ASCII
/// around a match never reaches the segmenter.
fn whole_clusters(haystack: &str, start: usize, end: usize) -> bool {
    on_boundary(haystack, start) && on_boundary(haystack, end)
}

/// Whether `haystack` has a grapheme boundary at `at`.
///
/// Inside a run of regional indicators this reads back to the start of the run,
/// so a loop over many places of one text uses [`Boundaries`].
fn on_boundary(haystack: &str, at: usize) -> bool {
    let bytes = haystack.as_bytes();
    if at == 0 || at >= bytes.len() {
        return true;
    }
    let (before, after) = (bytes[at - 1], bytes[at]);
    if before.is_ascii() && after.is_ascii() {
        return !(before == b'\r' && after == b'\n');
    }
    // The whole haystack is the one chunk, so the cursor never asks for
    // context before it, and the `Err` arm is unreachable.
    unicode_segmentation::GraphemeCursor::new(at, bytes.len(), true)
        .is_boundary(haystack, 0)
        .unwrap_or(false)
}

/// The boundary tests of one search, all over one text.
///
/// Two regional indicators are one flag, so whether a flag ends inside a run of
/// them depends on how many there are from the start of the run. This keeps the
/// part of a run it has counted. So a search that finds a match at every place
/// of a long run reads the run once, and not once per match.
///
/// Cost: two words, and two byte compares per test outside a run.
struct Boundaries {
    /// `text[start..known]` is a run of regional indicators, and `start` is a
    /// grapheme boundary.
    start: usize,
    known: usize,
}

impl Boundaries {
    /// For tests at `from` and after it, where `from` is a grapheme boundary.
    fn from(from: usize) -> Self {
        Self {
            start: from,
            known: from,
        }
    }

    /// [`whole_clusters`].
    fn around(&mut self, text: &str, start: usize, end: usize) -> bool {
        self.at(text, start) && self.at(text, end)
    }

    /// [`on_boundary`].
    fn at(&mut self, text: &str, at: usize) -> bool {
        let bytes = text.as_bytes();
        if !(indicator_starts(bytes, at) && indicator_ends(bytes, at)) {
            return on_boundary(text, at);
        }
        if !(self.start..=self.known).contains(&at) {
            let counted = if at > self.known { self.known } else { 0 };
            let mut run = at;
            while run > counted && indicator_ends(bytes, run) {
                #[cfg(test)]
                INDICATORS_READ.with(|read| read.set(read.get() + 1));
                run -= INDICATOR_LEN;
            }
            // A count that reached `known` goes on with the run from `start`.
            if at < self.known || run > counted {
                self.start = run;
            }
            self.known = at;
        }
        ((at - self.start) / INDICATOR_LEN).is_multiple_of(2)
    }
}

/// The bytes of one regional indicator, `U+1F1E6` to `U+1F1FF`.
const INDICATOR_LEN: usize = 4;

/// Whether a regional indicator starts at byte `at`.
fn indicator_starts(bytes: &[u8], at: usize) -> bool {
    matches!(
        bytes.get(at..at + INDICATOR_LEN),
        Some([0xF0, 0x9F, 0x87, 0xA6..=0xBF])
    )
}

/// Whether a regional indicator ends before byte `at`.
fn indicator_ends(bytes: &[u8], at: usize) -> bool {
    at.checked_sub(INDICATOR_LEN)
        .is_some_and(|start| indicator_starts(bytes, start))
}

#[cfg(test)]
thread_local! {
    /// How many regional indicators [`Boundaries::at`] read on this thread.
    static INDICATORS_READ: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
thread_local! {
    /// How many failure tables [`fallback_counted`] built on this thread. A
    /// test reads it to check that a plain-ASCII search builds none.
    static TABLES_BUILT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Every character of `needle` mapped under `case`, in a list that asks the
/// request's memory limit before each growth. Each character is one step of
/// `walk`.
///
/// It spends four bytes per mapped character. The first room is one place per
/// character of `needle`, which is exact unless a character maps to several.
///
/// # Errors
///
/// `nvs_runtime::affordable`'s two, and the deadline's [`Fault::Fatal`], each
/// naming `walk`'s member.
fn mapped_needle(needle: &str, case: Case, walk: &mut Walk<'_>) -> Result<Vec<char>, Fault> {
    let mut wanted: Vec<char> = Vec::new();
    let mut room = needle.chars().count();
    for mapped in mapped_text(needle, case) {
        walk.walked(1)?;
        if wanted.len() == wanted.capacity() {
            nvs_runtime::affordable(room.checked_mul(size_of::<char>()), walk.member)?;
            wanted.reserve_exact(room - wanted.len());
            room = room.saturating_mul(2);
        }
        wanted.push(mapped);
    }
    Ok(wanted)
}

/// Asks the request's memory limit for the two tables a search keeps beside a
/// needle of `n` mapped characters: the failure table and the ring of starts or
/// ends. Together they are 16 bytes per character.
fn afford_tables(n: usize, member: &str) -> Result<(), Fault> {
    nvs_runtime::affordable(n.checked_mul(2 * size_of::<usize>()), member)?;
    Ok(())
}

/// Knuth–Morris–Pratt's failure table for `wanted`: entry `i` is the length of
/// the longest proper prefix of `wanted[..=i]` that is also its suffix.
///
/// Each entry is one step of `walk`, and `step` is called once per entry and
/// once per fallback, as [`find_counted`] does.
fn fallback_counted(
    wanted: &[char],
    walk: &mut Walk<'_>,
    step: &mut impl FnMut(),
) -> Result<Vec<usize>, Fault> {
    #[cfg(test)]
    TABLES_BUILT.with(|built| built.set(built.get() + 1));
    let mut fallback = vec![0usize; wanted.len()];
    let mut k = 0usize;
    for i in 1..wanted.len() {
        step();
        walk.walked(1)?;
        while k > 0 && wanted[i] != wanted[k] {
            step();
            k = fallback[k - 1];
        }
        if wanted[i] == wanted[k] {
            k += 1;
        }
        fallback[i] = k;
    }
    Ok(fallback)
}

/// How many bytes of `subject` from byte `at` the mapped needle `wanted`
/// matches under `case`, or `None` for no match — see [`find_from`]. The match
/// must end at the end of an original character's mapping. Each character
/// compared is one step of `walk`.
///
/// # Errors
///
/// The deadline's [`Fault::Fatal`], naming `walk`'s member.
fn match_at(
    subject: &str,
    at: usize,
    wanted: &[char],
    case: Case,
    walk: &mut Walk<'_>,
) -> Result<Option<usize>, Fault> {
    let mut rest = wanted;
    for (offset, found) in subject[at..].char_indices() {
        if rest.is_empty() {
            return Ok(Some(offset));
        }
        walk.walked(1)?;
        // `Σ` reads its neighbours over any run of marks, once per needle.
        if found == 'Σ' {
            nvs_runtime::poll_deadline(walk.ctx, walk.member)?;
        }
        let mapped = map_char(subject, at + offset, found, case);
        let mapped = mapped.as_slice();
        if mapped.len() > rest.len() || mapped != &rest[..mapped.len()] {
            return Ok(None);
        }
        rest = &rest[mapped.len()..];
    }
    Ok(rest.is_empty().then_some(subject.len() - at))
}

nvs_runtime::nvs_helper! {
    /// `Core\Str::replace(string $s, string $search, string $replacement, { ignoreCase?: bool, ignoreCaseByLetter?: bool, limit?: uint }): string`
    /// — replacing PHP's `str_replace` **and** `str_ireplace`, which are one
    /// member here because `rule:core-api/shape-rules` R13/R20 leave no room for a second
    /// spelling of one operation.
    ///
    /// Matches are non-overlapping and taken left to right, and the
    /// replacement is never rescanned — `replace("aaa", "aa", "a")` is `"aa"`,
    /// PHP's answer too.
    ///
    /// Two option decisions, both recorded here because the published
    /// signature states the option's *type* and not its default:
    ///
    /// * **`limit` defaults to `uint`'s maximum**, which is "every
    ///   occurrence" — a string that fits in memory can never hold that many.
    ///   A sentinel `0` would have been a magic value, and `?uint = null` is a
    ///   second spelling of "every occurrence" where the published signature
    ///   gives `limit` a plain `uint`. A `limit` of `0` therefore means
    ///   exactly what it says: replace nothing.
    /// * **An empty `$search` replaces nothing**, rather than inserting the
    ///   replacement between every character or looping forever. PHP returns
    ///   the subject unchanged too.
    fn nvs_core_str_replace(ctx, args: [6]) -> Rewritten, owns NvsStr {
        let case = case_option(&args[3], &args[4], "replace")?;
        let subject = text(&args[0], "replace", "the subject")?;
        let search = text(&args[1], "replace", "the search string")?;
        let replacement = text(&args[2], "replace", "the replacement")?;
        let limit = unsigned(&args[5], "replace", "the `limit` option")?;

        if search.is_empty() || limit == 0 {
            return Ok(Rewritten::Unchanged);
        }
        // The subject's own length is the capacity the accumulation starts
        // with, exactly as the `String` this replaced started with — but the
        // buffer being filled *is* the one the result is answered from, so
        // there is no copy of the whole accumulation at the end. Counting the
        // matches first to make the length exact was measured and is a loss:
        // a second `find_from` pass over the subject costs more than the copy
        // it saves.
        let walk = &mut Walk::new(ctx, r"Core\Str::replace");
        scratch_walked(subject.len(), |out| {
            // The search reads the whole subject from a cursor, so a
            // word-final `Σ` keeps the context before the cursor.
            let mut cursor = 0usize;
            let mut done = 0u64;
            while done < limit {
                let Some((at, matched)) = find_at(subject, search, case, cursor, walk)? else {
                    break;
                };
                out.push_str(&subject[cursor..at]);
                out.push_str(replacement);
                cursor = at + matched;
                done += 1;
            }
            out.push_str(&subject[cursor..]);
            Ok(())
        })
        .map(Rewritten::Built)
    } apply(plan, subject) {
        rewritten(plan, subject)
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Str::replaceAll(string $s, array<string> $pairs, { ignoreCase?: bool, ignoreCaseByLetter?: bool }): string`
    /// — replacing PHP's `str_replace` with array arguments **and** its
    /// `strtr`, which are one member here because they are one operation:
    /// substituting a whole table in a single pass.
    ///
    /// `$pairs` is keyed **needle → replacement**, so this is the first
    /// `Core` member to read an array's keys as well as its values; PHP's
    /// two-parallel-arrays spelling of `str_replace` has no counterpart,
    /// because a pair whose halves can be different lengths is a bug the type
    /// system cannot see.
    ///
    /// **`strtr`'s reading, not `str_replace`'s**, and the reason is that only
    /// one of the two is independent of the order the pairs were written:
    ///
    /// * The subject is scanned once, left to right. At each position the
    ///   **longest** matching needle wins, and the text it produced is never
    ///   rescanned — so `replaceAll("ab", ["a" => "b", "b" => "a"])` is `"ba"`
    ///   rather than `"aa"` or `"bb"`.
    /// * `str_replace`'s array form instead runs each pair over the whole
    ///   subject in turn, feeding every earlier replacement to every later
    ///   pair. That makes the answer depend on the literal order of an array
    ///   whose order is otherwise never observable here, which is exactly the
    ///   silent-surprise shape `rule:core-api/shape-rules` R20 exists to keep out.
    /// * A tie is therefore impossible without a case option: two distinct
    ///   needles cannot match the same span exactly. With one they can, and the
    ///   pair written first wins.
    ///
    /// **A match starts and ends on a grapheme boundary** ([`Boundaries`]),
    /// in both modes, as in [`find_from`]: a needle that is a mark alone or a
    /// base letter without its mark is not replaced inside a cluster. The test
    /// is made once per match found, and ASCII around it never reaches the
    /// segmenter.
    ///
    /// **An empty needle is skipped**, matching [`nvs_core_str_replace`]'s
    /// answer for the same input rather than inserting its replacement between
    /// every character. An empty `$pairs` returns the subject unchanged.
    ///
    /// Cost: one pass over the subject, times the number of pairs, with no
    /// index built — the table a `strtr` call carries is a handful of entries
    /// in every use this library has, and an Aho-Corasick automaton would
    /// spend more building itself than it saves. Revisit against a measured
    /// call site, not against this comment.
    fn nvs_core_str_replace_all(ctx, args: [4]) -> Rewritten, owns NvsStr {
        let case = case_option(&args[2], &args[3], "replaceAll")?;
        let subject = text(&args[0], "replaceAll", "the subject")?;
        // Unreachable from source: parameter 1 is `array<string>` in `CLASS`
        // above, so a non-container table is `E0401: expected array<string>,
        // found mixed` at the checker. The `found a key that is not valid
        // UTF-8` guard further down is a different question and keeps its
        // line on the ratchet.
        let pairs = args[1].array_ptr().ok_or_else(|| {
            Fault::fatal(format!(
                "Core\\Str::replaceAll expected {:?} for the pairs, got tag {}",
                Tag::Array,
                args[1].tag_byte()
            ))
        })?;
        let walk = &mut Walk::new(ctx, r"Core\Str::replaceAll");
        // No text is copied: each entry has its key's own reference, which the
        // `NvsStr` releases on every way out, and its replacement borrowed from
        // `$pairs`. Without case, an entry also has the needle's mapped
        // characters, which is what a match compares. It spends 48 bytes per
        // pair and four per mapped character, for the length of the call.
        let mut table: Vec<(NvsStr, Value, Vec<char>)> = Vec::new();
        for (key, value) in Entries::of(pairs) {
            // An array key is `int|string` and neither form can be invalid
            // UTF-8: `nvs_runtime`'s `key_at` renders a packed slot's key as
            // its own decimal digits, a hashed entry's key is the `string` it
            // was written with, and a `string` is guaranteed well-formed UTF-8
            // (`rule:types/bytes`). Probed with `array<string> $pairs = [1 => "z"];`,
            // which arrives here as the needle `"1"`; a `bytes` key reaches no
            // call at all, refused while lowering (`rule:types/arrays` owns which
            // pass should say so). Nothing a program writes reaches this arm —
            // unreachable from source.
            let needle = std::str::from_utf8(key.as_bytes()).map_err(|_| {
                Fault::fatal(
                    "Core\\Str::replaceAll found a key that is not valid UTF-8".to_owned(),
                )
            })?;
            walk.walked(1 + needle.len())?;
            text(&value, "replaceAll", "a replacement")?;
            if !needle.is_empty() {
                let mapped = match case {
                    Case::Exact => Vec::new(),
                    _ => mapped_needle(needle, case, walk)?,
                };
                // Asked for each pair and not only as the table grows, because
                // the text of an `int` key was made for this walk.
                let places = if table.len() == table.capacity() {
                    table.capacity().saturating_mul(2).max(4)
                } else {
                    1
                };
                nvs_runtime::affordable(
                    places.checked_mul(size_of::<(NvsStr, Value, Vec<char>)>()),
                    walk.member,
                )?;
                table.push((key, value, mapped));
            }
        }
        if table.is_empty() {
            return Ok(Rewritten::Unchanged);
        }

        // Written straight into the result through `built`, whose writer asks
        // the memory limit at each doubling, so a table whose replacements are
        // far longer than their needles stops at the ceiling instead of
        // growing a buffer the request's budget never sees. Unmatched text is
        // pushed as one run per gap between matches, not a character at a time.
        // Each position is one step of the walk, and each pair tried there is
        // as many steps as its needle has bytes, so a long subject or a long
        // needle polls the request's deadline.
        scratch_walked(subject.len(), |out| {
            let mut at = 0usize;
            let mut kept_from = 0usize;
            let mut boundaries = Boundaries::from(0);
            while at < subject.len() {
                walk.walked(1)?;
                let rest = &subject[at..];
                let mut best: Option<(usize, &Value)> = None;
                for (needle, replacement, mapped) in &table {
                    let matched = if case != Case::Exact {
                        match_at(subject, at, mapped, case, walk)?
                    } else {
                        walk.walked(needle.len())?;
                        rest.as_bytes()
                            .starts_with(needle.as_bytes())
                            .then_some(needle.len())
                    };
                    let Some(matched) = matched else { continue };
                    // A match that starts or ends inside a grapheme is not a
                    // match, in both modes, as in every search member.
                    // The test may read back over a long run of marks, and many
                    // pairs may match here, so each one reads the deadline.
                    nvs_runtime::poll_deadline(walk.ctx, walk.member)?;
                    if !boundaries.around(subject, at, at + matched) {
                        continue;
                    }
                    if best.is_none_or(|(longest, _)| matched > longest) {
                        best = Some((matched, replacement));
                    }
                }
                if let Some((matched, replacement)) = best {
                    out.push_str(&subject[kept_from..at]);
                    out.push_str(text(replacement, "replaceAll", "a replacement")?);
                    at += matched;
                    kept_from = at;
                } else {
                    // No pair matches whole graphemes here, so this character
                    // is kept as it stands and the next position is the next
                    // character's. A match can only begin on a grapheme
                    // boundary, which is always a character boundary.
                    at += rest.chars().next().map_or(1, char::len_utf8);
                }
            }
            out.push_str(&subject[kept_from..]);
            Ok(())
        })
        .map(Rewritten::Built)
    } apply(plan, subject) {
        rewritten(plan, subject)
    }
}

/// The byte range an `int $offset` and a `?int $length` name in `subject`,
/// counted in [`crate::granularity::DEFAULT`] and read under `rule:core-api/shape-rules` R8's
/// sign rule — which is PHP's here as well:
///
/// * A **negative offset** counts from the end, and one before the start
///   clamps to it.
/// * A **negative length** stops that many characters short of the end.
/// * A **null length** runs to the end of the subject. That is the type saying
///   what a sentinel would otherwise have to, `rule:core-api/shape-rules` R5 reaching a
///   *parameter*; `nvs_stdlib::registry::Const::Null` is what a call site
///   materializes for a `slice` that omits it.
///
/// The end never precedes the start: a window that closes before it opens is
/// empty, which is `""` for [`nvs_core_str_slice`] and a pure insertion for
/// [`nvs_core_str_replace_range`]. Both members read the rule from here rather
/// than each stating it, because `substr` and `substr_replace` disagreeing
/// about a negative length is exactly the PHP surprise this shared reading
/// removes.
pub(crate) fn window(
    value: &Value,
    subject: &str,
    offset: &Value,
    length: &Value,
    member: &str,
) -> Result<(usize, usize), Fault> {
    let offset = integer(offset, member, "the offset")?;
    let unit = crate::granularity::DEFAULT;

    let start = unit.byte_of_signed_index_of(value, subject, offset);
    let end = match length.tag() {
        Some(Tag::Null) => subject.len(),
        _ => {
            let length = integer(length, member, "the length")?;
            if length < 0 {
                // Counted from the *end*, not from the start: this is the one
                // place R8's sign rule means "stop short of" rather than
                // "begin at". The walk goes backward from the end and never
                // reads the total.
                unit.byte_of_signed_index_of(value, subject, length)
            } else {
                // Walked from the start rather than from the subject's first
                // byte, so the walk reads only the characters inside the
                // window. `start` is a unit boundary, and segmenting from one
                // finds the same boundaries the whole subject has.
                let length = usize::try_from(length).unwrap_or(usize::MAX);
                start + unit.byte_of_index(&subject[start..], length)
            }
        }
    };
    Ok((start, end.max(start)))
}

nvs_runtime::nvs_helper! {
    /// `Core\Str::slice(string $s, int $offset, ?int $length = null): string`
    /// — replacing PHP's `substr` and `mb_substr`.
    ///
    /// **The first `Core` member whose default is `null`.** Both arguments are
    /// read by [`window`], which owns what each sign means.
    ///
    /// An offset past the end is `""` rather than a throw — PHP 8's answer, and
    /// the one that composes with a loop.
    fn nvs_core_str_slice(_ctx, args: [3]) -> Cut, owns NvsStr {
        let subject = text(&args[0], "slice", "the subject")?;
        let (start, end) = window(&args[0], subject, &args[1], &args[2], "slice")?;
        Ok(Cut::window(subject, start, end))
    } apply(cut, subject) {
        kept(cut, subject)
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Str::replaceRange(string $s, int $offset, ?int $length, string $replacement): string`
    /// — replacing PHP's `substr_replace`, minus its by-reference and
    /// array-of-subjects forms (`rule:core-api/shape-rules` R3 makes every member pure, R20
    /// leaves one spelling per operation).
    ///
    /// This is [`nvs_core_str_slice`]'s window with the slice *substituted*
    /// rather than returned, and it reads its two positional arguments through
    /// the same [`window`] — so `replaceRange($s, $o, $n, "")` removes exactly
    /// what `slice($s, $o, $n)` returns, for every sign of every argument.
    /// `substr` and `substr_replace` hold that identity too, on all ninety
    /// windows `str-slice-and-replace-range-match-substr-and-substr_replace`
    /// sweeps; what one shared reading buys is that the two members cannot
    /// come apart later, not that PHP's pair got it wrong.
    ///
    /// `$length` is **required**, unlike `slice`'s: writing `null` for "to the
    /// end" is one character, and a default would put an optional parameter
    /// before a mandatory one.
    ///
    /// An empty window is an insertion at that position, which is how a
    /// `$length` of `0` — or a negative one that reaches back past the offset —
    /// reads. PHP's answer too.
    fn nvs_core_str_replace_range(_ctx, args: [4]) -> Rewritten, owns NvsStr {
        let subject = text(&args[0], "replaceRange", "the subject")?;
        let replacement = text(&args[3], "replaceRange", "the replacement")?;
        let (start, end) = window(&args[0], subject, &args[1], &args[2], "replaceRange")?;
        // A replacement no longer than its window is written over a sole
        // subject. It is retained first, so a replacement that is the subject
        // makes the subject shared.
        if replacement.len() <= end - start {
            let held = <NvsStr as nvs_runtime::OwnedSubject>::share(&args[3])
                .expect("`text` read the replacement as a string above");
            if sole(&args[0]) {
                return Ok(Rewritten::Splice {
                    start,
                    end,
                    with: Spliced::Held(held),
                });
            }
        }
        // Written once: the capacity is exact, and both parts are already in
        // memory, so the result is never larger than the two arguments
        // together.
        Ok(Rewritten::Built(NvsStr::build(
            start + replacement.len() + (subject.len() - end),
            |out| {
                out.push_str(&subject[..start]);
                out.push_str(replacement);
                out.push_str(&subject[end..]);
            },
        )))
    } apply(plan, subject) {
        rewritten(plan, subject)
    }
}

/// [`find_from`] rebased onto the whole subject: where `needle` next occurs at
/// or after byte offset `cursor`, and how many bytes it matched.
///
/// `None` once `cursor` has walked past the subject's end, which is what lets
/// every scan below be a `while let` with no separate bound check.
fn find_at(
    haystack: &str,
    needle: &str,
    case: Case,
    cursor: usize,
    walk: &mut Walk<'_>,
) -> Result<Option<(usize, usize)>, Fault> {
    if cursor > haystack.len() {
        return Ok(None);
    }
    find_counted(haystack, cursor, needle, case, walk, &mut || {})
}

/// The byte offset a scan resumes at after a match of `matched` bytes at `at`.
///
/// Always a character boundary, and always **past** `at`: an empty needle
/// matches at every position, so advancing by the match's own length would
/// never terminate.
fn after_match(haystack: &str, at: usize, matched: usize) -> usize {
    if matched > 0 {
        return at + matched;
    }
    at + haystack[at..].chars().next().map_or(1, char::len_utf8)
}

/// A byte offset into `subject` as the `uint` position a member answers with —
/// [`crate::granularity::DEFAULT`]'s unit, which is what `rule:types/string-is-utf8` makes
/// every `string` position Novis hands out. `value` is the string whose payload
/// is `subject`, so the conversion can read its cached count.
fn position(value: &Value, subject: &str, byte: usize) -> HelperResult {
    // Unreachable from source for `nvs_core_str_length`'s reason, which states
    // it in full: `usize` is no wider than `u64` on any target `deny.toml`
    // builds for, so the conversion is total and the `Err` arm is what writing
    // `try_from` rather than `as` costs.
    let index = u64::try_from(crate::granularity::DEFAULT.index_of_byte_of(value, subject, byte))
        .map_err(|_| Fault::fatal("Core\\Str counted a position past `uint`"))?;
    Ok(Value::uint(index))
}

nvs_runtime::nvs_helper! {
    /// `Core\Str::indexOf(string $haystack, string $needle, { from?: int, ignoreCase?: bool, ignoreCaseByLetter?: bool }): ?uint`
    /// — replacing PHP's `strpos`, `stripos`, `mb_strpos` and `mb_stripos`, all
    /// four at once, because `rule:core-api/shape-rules` R13 makes the encoding question moot and
    /// R20 leaves no room for a second spelling of one operation.
    ///
    /// **Absence is `null`, not `false`.** That is R5, and it is the single
    /// biggest correctness win in this member: PHP's `strpos(...) == false` bug
    /// family cannot be written, because a `?uint` has no falsy member that
    /// `0` could be confused with.
    ///
    /// The answer counts in [`crate::granularity::DEFAULT`], so it is directly
    /// usable as `Core\Str::slice`'s offset — the property that would break if
    /// this reported the engine's byte offset instead.
    fn nvs_core_str_index_of(ctx, args: [5]) {
        let case = case_option(&args[3], &args[4], "indexOf")?;
        let subject = text(&args[0], "indexOf", "the subject")?;
        let needle = text(&args[1], "indexOf", "the needle")?;
        let from = integer(&args[2], "indexOf", "the `from` option")?;

        let start = crate::granularity::DEFAULT.byte_of_signed_index_of(&args[0], subject, from);
        let walk = &mut Walk::new(ctx, r"Core\Str::indexOf");
        match find_at(subject, needle, case, start, walk)? {
            None => Ok(Value::null()),
            Some((at, _)) => position(&args[0], subject, at),
        }
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Str::lastIndexOf(string $haystack, string $needle, { before?: int, ignoreCase?: bool, ignoreCaseByLetter?: bool }): ?uint`
    /// — replacing PHP's `strrpos`, `strripos` and `mb_strrpos`. See
    /// [`nvs_core_str_index_of`] for what the two members share.
    ///
    /// **Occurrences may overlap**, so `lastIndexOf("aaa", "aa")` is 1 and not
    /// 0 — PHP's `strrpos` answers 1 too, and the last occurrence of something
    /// is a question about positions rather than about a partition.
    ///
    /// `before` bounds the search: only an occurrence that **ends at or before**
    /// that position is considered, so it names the end of the window rather
    /// than a place to start scanning from. [`LAST_INDEX_OF_OPTIONS`] owns why
    /// its default is `int`'s maximum. The search runs backwards from that end
    /// through [`rfind_from`], so its cost is linear however many overlapping
    /// occurrences the window holds.
    fn nvs_core_str_last_index_of(ctx, args: [5]) {
        let case = case_option(&args[3], &args[4], "lastIndexOf")?;
        let subject = text(&args[0], "lastIndexOf", "the subject")?;
        let needle = text(&args[1], "lastIndexOf", "the needle")?;
        let before = integer(&args[2], "lastIndexOf", "the `before` option")?;

        let bound = crate::granularity::DEFAULT.byte_of_signed_index_of(&args[0], subject, before);
        let bound = bound.min(subject.len());
        let walk = &mut Walk::new(ctx, r"Core\Str::lastIndexOf");
        match rfind_in(subject, bound, needle, case, walk)? {
            None => Ok(Value::null()),
            Some((at, _)) => position(&args[0], subject, at),
        }
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Str::countOf(string $haystack, string $needle): uint` — replacing
    /// PHP's `substr_count`.
    ///
    /// Matches are **non-overlapping**, which is what separates this from
    /// [`nvs_core_str_last_index_of`]'s scan: `countOf("aaa", "aa")` is 1, PHP's
    /// answer too, because a count partitions the subject where a position
    /// search does not. An empty needle throws rather than answering the
    /// character count, as PHP's own `ValueError` does.
    fn nvs_core_str_count_of(ctx, args: [4]) {
        let case = case_option(&args[2], &args[3], "countOf")?;
        let subject = text(&args[0], "countOf", "the subject")?;
        let needle = text(&args[1], "countOf", "the needle")?;
        if needle.is_empty() {
            return Err(Fault::thrown(
                "Core\\Str::countOf(): the needle must not be empty",
            ));
        }
        let walk = &mut Walk::new(ctx, r"Core\Str::countOf");
        let mut found = 0u64;
        let mut cursor = 0usize;
        while let Some((at, matched)) = find_at(subject, needle, case, cursor, walk)? {
            found += 1;
            cursor = after_match(subject, at, matched);
        }
        Ok(Value::uint(found))
    }
}

/// The character at byte offset `at`, or `None` at the end of the subject —
/// which [`natural_order`] reads exactly where PHP's comparator reads its
/// terminating NUL, so it sorts below every character.
fn char_at(subject: &str, at: usize) -> Option<char> {
    subject[at..].chars().next()
}

/// The ASCII digit at byte offset `at`, or `None` for anything else.
///
/// A digit run is ASCII by definition here: what makes one a *number* rather
/// than ordinary characters is that this member adds it up, and `٣` is not a
/// digit it knows how to add up. Every other character is ordered by
/// [`natural_order`] rather than counted.
fn digit_at(subject: &str, at: usize) -> Option<u8> {
    subject
        .as_bytes()
        .get(at)
        .copied()
        .filter(u8::is_ascii_digit)
}

/// Past the whitespace run that starts at `at`. Each character is one step of
/// `walk`.
fn skip_whitespace(subject: &str, mut at: usize, walk: &mut Walk<'_>) -> Result<usize, Fault> {
    while let Some(found) = char_at(subject, at) {
        if !found.is_whitespace() {
            break;
        }
        walk.walked(1)?;
        at += found.len_utf8();
    }
    Ok(at)
}

/// Past the zeros PHP's `leading` flag drops — at the very start of a subject
/// only, a `0` followed by another digit is not part of the number at all,
/// which is why `compare("01", "1", { natural: true })` is `0` while
/// `compare("a01", "a1", { natural: true })` is negative. Each zero is one
/// step of `walk`.
fn skip_leading_zeros(subject: &str, mut at: usize, walk: &mut Walk<'_>) -> Result<usize, Fault> {
    let bytes = subject.as_bytes();
    while bytes.get(at) == Some(&b'0') && bytes.get(at + 1).is_some_and(u8::is_ascii_digit) {
        walk.walked(1)?;
        at += 1;
    }
    Ok(at)
}

/// Two digit runs, neither of which begins with a `0`: the longer run is the
/// larger number, so the first differing digit decides only once both runs
/// turn out to be the same length. Both cursors end past their own run. Each
/// pair of digits is one step of `walk`.
fn compare_integral(
    a: &str,
    ai: &mut usize,
    b: &str,
    bi: &mut usize,
    walk: &mut Walk<'_>,
) -> Result<Ordering, Fault> {
    let mut bias = Ordering::Equal;
    loop {
        match (digit_at(a, *ai), digit_at(b, *bi)) {
            (None, None) => return Ok(bias),
            (None, Some(_)) => return Ok(Ordering::Less),
            (Some(_), None) => return Ok(Ordering::Greater),
            (Some(x), Some(y)) => {
                walk.walked(1)?;
                if bias == Ordering::Equal {
                    bias = x.cmp(&y);
                }
                *ai += 1;
                *bi += 1;
            }
        }
    }
}

/// Two digit runs, at least one of which begins with a `0` — read as the
/// digits *after* a decimal point, so the first difference wins outright and
/// the shorter run is the smaller number. That is what orders `1.5` before
/// `1.10` and `a0010` before `a10`. Each pair of digits is one step of `walk`.
fn compare_fractional(
    a: &str,
    ai: &mut usize,
    b: &str,
    bi: &mut usize,
    walk: &mut Walk<'_>,
) -> Result<Ordering, Fault> {
    loop {
        match (digit_at(a, *ai), digit_at(b, *bi)) {
            (None, None) => return Ok(Ordering::Equal),
            (None, Some(_)) => return Ok(Ordering::Less),
            (Some(_), None) => return Ok(Ordering::Greater),
            (Some(x), Some(y)) if x != y => return Ok(x.cmp(&y)),
            _ => {
                walk.walked(1)?;
                *ai += 1;
                *bi += 1;
            }
        }
    }
}

/// The ordering without case: [`map_char`]'s characters of `a` against those
/// of `b`, in order, as `Iterator::cmp` compares them, with no copy of either.
/// While both sides are ASCII, it compares their bytes by ASCII lower case
/// and maps nothing. It stops at the first difference. Each pair of bytes or
/// characters is one step of `walk`.
fn mapped_order(a: &str, b: &str, case: Case, walk: &mut Walk<'_>) -> Result<Ordering, Fault> {
    let (ab, bb) = (a.as_bytes(), b.as_bytes());
    let mut at = 0usize;
    while at < ab.len() && at < bb.len() && ab[at].is_ascii() && bb[at].is_ascii() {
        let (x, y) = (ab[at].to_ascii_lowercase(), bb[at].to_ascii_lowercase());
        if x != y {
            return Ok(x.cmp(&y));
        }
        walk.walked(1)?;
        at += 1;
    }
    // Every byte before `at` is ASCII on both sides, so `at` is a character
    // boundary of each.
    let mut left = a[at..]
        .char_indices()
        .flat_map(|(i, c)| map_char(a, at + i, c, case));
    let mut right = b[at..]
        .char_indices()
        .flat_map(|(i, c)| map_char(b, at + i, c, case));
    loop {
        match (left.next(), right.next()) {
            (None, None) => return Ok(Ordering::Equal),
            (None, Some(_)) => return Ok(Ordering::Less),
            (Some(_), None) => return Ok(Ordering::Greater),
            (Some(x), Some(y)) => {
                if x != y {
                    return Ok(x.cmp(&y));
                }
                walk.walked(1)?;
            }
        }
    }
}

/// The default ordering: `a`'s bytes against `b`'s, as `str::cmp` compares
/// them. The bytes are compared in pieces of [`SEARCH_WINDOW`], and each byte
/// is one step of `walk`. Equal pieces at the same offset leave the next pair
/// to decide, so the result is the same as one comparison of the whole.
fn byte_order(a: &str, b: &str, walk: &mut Walk<'_>) -> Result<Ordering, Fault> {
    let pieces = a
        .as_bytes()
        .chunks(SEARCH_WINDOW)
        .zip(b.as_bytes().chunks(SEARCH_WINDOW));
    for (x, y) in pieces {
        let ord = x.cmp(y);
        if ord != Ordering::Equal {
            return Ok(ord);
        }
        walk.walked(x.len())?;
    }
    Ok(a.len().cmp(&b.len()))
}

/// One subject as [`natural_order`] reads it: the byte offset of its next
/// original character, and the part of the current character's mapping that
/// is not compared yet. A case mapping never gives a digit or whitespace, so
/// the digit runs and the whitespace skips read the original bytes, and only
/// the comparison of other characters reads the mapping.
struct Side<'s> {
    text: &'s str,
    at: usize,
    case: Case,
    tail: Mapped,
    used: usize,
}

impl<'s> Side<'s> {
    fn new(text: &'s str, case: Case) -> Self {
        Self {
            text,
            at: 0,
            case,
            tail: Mapped {
                chars: ['\0'; 3],
                len: 0,
            },
            used: 0,
        }
    }

    fn in_tail(&self) -> bool {
        self.used < self.tail.len
    }

    /// The next mapped character, or `None` at the end of the subject.
    fn peek(&self) -> Option<char> {
        if self.in_tail() {
            return Some(self.tail.chars[self.used]);
        }
        char_at(self.text, self.at).map(|c| map_char(self.text, self.at, c, self.case).chars[0])
    }

    /// Past the next mapped character. Nothing at the end of the subject.
    fn advance(&mut self) {
        if self.in_tail() {
            self.used += 1;
        } else if let Some(c) = char_at(self.text, self.at) {
            self.tail = map_char(self.text, self.at, c, self.case);
            self.used = 1;
            self.at += c.len_utf8();
        }
    }

    /// The ASCII digit next, or `None` for anything else.
    fn digit(&self) -> Option<u8> {
        if self.in_tail() {
            None
        } else {
            digit_at(self.text, self.at)
        }
    }

    fn skip_whitespace(&mut self, walk: &mut Walk<'_>) -> Result<(), Fault> {
        if !self.in_tail() {
            self.at = skip_whitespace(self.text, self.at, walk)?;
        }
        Ok(())
    }

    fn at_end(&self) -> bool {
        !self.in_tail() && self.at >= self.text.len()
    }
}

/// `{ natural: true }`'s ordering: a run of digits compares as a number and
/// everything else compares as characters, which is what puts `img2` before
/// `img12`.
///
/// This is a faithful port of PHP's `strnatcmp`, quirks included, because the
/// option replaces that function and a
/// program being migrated is entitled to the same order it already sorts in.
/// Three of those quirks are not obvious and are pinned by
/// `tests/conformance/core/str-compare-orders-two-ways.nvst`:
///
/// * **A whitespace run is not significant, except at the very end.** Each
///   subject skips its own run before every comparison, so `"a b"` and
///   `"a  b"` are equal — but the walk stops the moment one subject runs out,
///   which is checked *before* the next skip, so `"x "` is greater than `"x"`.
/// * **A run beginning with `0` is a fraction** ([`compare_fractional`]),
///   except at the start of the subject ([`skip_leading_zeros`]).
/// * **An empty subject is ordered by length alone** — PHP guards it ahead of
///   the walk, which is the only reason `" "` is greater than `""` rather
///   than equal to it after the whitespace skip.
///
/// Two deliberate widenings, both the same one the rest of this module makes:
/// whitespace is Unicode's `White_Space` rather than C's `isspace`, and a
/// case option compares [`map_char`]'s full mappings rather than ASCII
/// `toupper`. Both agree with PHP over ASCII and are better outside it. Under
/// a case option the characters between digit runs are compared one mapped
/// character at a time, so `straße` and `STRASSE` are equal under `ignoreCase`.
///
/// Each character the walk reads is one step of `walk`, so a long subject
/// polls the request's deadline.
fn natural_order(a: &str, b: &str, case: Case, walk: &mut Walk<'_>) -> Result<Ordering, Fault> {
    if a.is_empty() || b.is_empty() {
        return Ok(a.len().cmp(&b.len()));
    }
    let (mut l, mut r) = (Side::new(a, case), Side::new(b, case));
    l.at = skip_leading_zeros(a, 0, walk)?;
    r.at = skip_leading_zeros(b, 0, walk)?;
    loop {
        walk.walked(1)?;
        l.skip_whitespace(walk)?;
        r.skip_whitespace(walk)?;
        let (mut ca, mut cb) = (l.peek(), r.peek());

        if let (Some(x), Some(y)) = (l.digit(), r.digit()) {
            let run = if x == b'0' || y == b'0' {
                compare_fractional(a, &mut l.at, b, &mut r.at, walk)?
            } else {
                compare_integral(a, &mut l.at, b, &mut r.at, walk)?
            };
            if run != Ordering::Equal {
                return Ok(run);
            }
            match (l.at == a.len(), r.at == b.len()) {
                (true, true) => return Ok(Ordering::Equal),
                (true, false) => return Ok(Ordering::Less),
                (false, true) => return Ok(Ordering::Greater),
                (false, false) => {}
            }
            // The character that ended two equal runs is compared here rather
            // than at the top of the next turn, so it is *not* whitespace-
            // skipped: `"1\t"` is less than `"1 "` where `"a\t"` and `"a "`
            // are equal. PHP's own loop has this asymmetry and programs sort
            // by it.
            ca = l.peek();
            cb = r.peek();
        }

        let ord = match (ca, cb) {
            (None, None) => Ordering::Equal,
            (None, Some(_)) => Ordering::Less,
            (Some(_), None) => Ordering::Greater,
            (Some(x), Some(y)) => x.cmp(&y),
        };
        if ord != Ordering::Equal {
            return Ok(ord);
        }
        l.advance();
        r.advance();
        match (l.at_end(), r.at_end()) {
            (true, true) => return Ok(Ordering::Equal),
            (true, false) => return Ok(Ordering::Less),
            (false, true) => return Ok(Ordering::Greater),
            (false, false) => {}
        }
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Str::compare(string $a, string $b, { ignoreCase?: bool, ignoreCaseByLetter?: bool, natural?: bool }): int`
    /// — replacing all four of PHP's `strcmp`, `strcasecmp`, `strnatcmp` and
    /// `strnatcasecmp`, plus the comparator behind `natsort`/`natcasesort`,
    /// because `rule:core-api/shape-rules` R20 leaves no room for four spellings of one
    /// operation. `strncmp`'s length-limited form is `Core\Str::slice` first.
    ///
    /// **The answer is `-1`, `0` or `1` and never a byte difference.** PHP 8
    /// already normalized `strcmp` that way, and the only consumer of this
    /// member is a comparator — a magnitude would be a number callers could
    /// come to depend on without it meaning anything.
    ///
    /// The default ordering is over characters, which for UTF-8 is also over
    /// bytes. `ignoreCase` and `ignoreCaseByLetter` compare [`map_char`]'s
    /// mapping of each side instead ([`mapped_order`]), so `ß` and `SS` are
    /// equal under the first and differ under the second. `{ natural: true }`
    /// is a **different ordering** rather than a variant of this one —
    /// [`natural_order`] owns what it is, and `compare("img12", "img2")` is the
    /// sign that flips.
    ///
    /// There is no locale-sensitive third ordering: `strcoll` has nothing to
    /// read a locale from here (`rule:core-api/tier-placement`).
    fn nvs_core_str_compare(ctx, args: [5]) {
        let case = case_option(&args[2], &args[3], "compare")?;
        let left = text(&args[0], "compare", "the first subject")?;
        let right = text(&args[1], "compare", "the second subject")?;
        let natural = boolean(&args[4], "compare", "the `natural` option")?;

        let walk = &mut Walk::new(ctx, r"Core\Str::compare");
        let ordering = match (natural, case) {
            (true, case) => natural_order(left, right, case, walk)?,
            (false, Case::Exact) => byte_order(left, right, walk)?,
            (false, case) => mapped_order(left, right, case, walk)?,
        };
        Ok(Value::int(match ordering {
            Ordering::Less => -1,
            Ordering::Equal => 0,
            Ordering::Greater => 1,
        }))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Str::equals(string $a, string $b, { ignoreCase?: bool, ignoreCaseByLetter?: bool }): bool`
    /// — `rule:core-classes/ignore-case-folds-and-by-letter-lowercases`.
    ///
    /// With neither option it compares bytes, as `==` does: two lengths that
    /// differ answer at once. With either it streams both mapped sides through
    /// [`mapped_order`] and stops at the first difference, with no copy. Both
    /// parameters are `Qual::Neutral`, so a `secret` is refused at the call:
    /// this comparison stops early, and `==` on secrets is the constant-time
    /// one.
    fn nvs_core_str_equals(ctx, args: [4]) {
        let case = case_option(&args[2], &args[3], "equals")?;
        let left = text(&args[0], "equals", "the first subject")?;
        let right = text(&args[1], "equals", "the second subject")?;

        let walk = &mut Walk::new(ctx, r"Core\Str::equals");
        let ordering = match case {
            Case::Exact if left.len() != right.len() => Ordering::Less,
            Case::Exact => byte_order(left, right, walk)?,
            case => mapped_order(left, right, case, walk)?,
        };
        Ok(Value::bool(ordering == Ordering::Equal))
    }
}

/// Where the occurrence `before`/`after` cut at begins, and how many bytes it
/// matched — the first one, or the last when `last` is set, under `case`.
fn cut_at(
    subject: &str,
    needle: &str,
    last: bool,
    case: Case,
    walk: &mut Walk<'_>,
) -> Result<Option<(usize, usize)>, Fault> {
    if !last {
        return find_from(subject, needle, case, walk);
    }
    rfind_from(subject, needle, case, walk)
}

nvs_runtime::nvs_helper! {
    /// `Core\Str::before(string $s, string $needle, { last?: bool }): ?string` —
    /// everything up to the first occurrence of `$needle`, replacing PHP's
    /// `strstr($h, $n, true)` and `strrchr` used as a prefix.
    ///
    /// The needle itself is not included, and a needle that does not occur is
    /// `null` rather than PHP's `false` (`rule:core-api/shape-rules` R5). `{ last: true }` cuts at
    /// the last occurrence instead of the first.
    fn nvs_core_str_before(ctx, args: [5]) -> Option<Cut>, owns NvsStr {
        let case = case_option(&args[3], &args[4], "before")?;
        let subject = text(&args[0], "before", "the subject")?;
        let needle = text(&args[1], "before", "the needle")?;
        let last = boolean(&args[2], "before", "the `last` option")?;
        let walk = &mut Walk::new(ctx, r"Core\Str::before");
        Ok(cut_at(subject, needle, last, case, walk)?.map(|(at, _)| Cut::window(subject, 0, at)))
    } apply(cut, subject) {
        cut.map_or_else(Value::null, |cut| kept(cut, subject))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Str::after(string $s, string $needle, { last?: bool }): ?string` —
    /// everything past the first occurrence of `$needle`, replacing PHP's
    /// `strstr`, `stristr` and `strrchr`.
    ///
    /// The needle is not included, which is the one place this diverges from
    /// `strstr`, whose answer starts with the needle. Absence is `null`, not `false`.
    fn nvs_core_str_after(ctx, args: [5]) -> Option<Cut>, owns NvsStr {
        let case = case_option(&args[3], &args[4], "after")?;
        let subject = text(&args[0], "after", "the subject")?;
        let needle = text(&args[1], "after", "the needle")?;
        let last = boolean(&args[2], "after", "the `last` option")?;
        let walk = &mut Walk::new(ctx, r"Core\Str::after");
        Ok(cut_at(subject, needle, last, case, walk)?
            .map(|(at, matched)| Cut::window(subject, at + matched, subject.len())))
    } apply(cut, subject) {
        cut.map_or_else(Value::null, |cut| kept(cut, subject))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Str::afterPrefix(string $s, string $prefix): ?string` — the rest
    /// of `$s` where `startsWith($s, $prefix)` holds, otherwise `null`.
    ///
    /// The match is `startsWith`'s own: the prefix's bytes, then a grapheme
    /// boundary at the cut, so a prefix that ends inside a grapheme is no
    /// match. Without a case option, one byte compare and one `on_boundary`,
    /// then the cut `after` makes; there is no search. [`prefix_end`] owns
    /// the match under a case option, where the cut is where the match ends
    /// in `$s`.
    fn nvs_core_str_after_prefix(ctx, args: [4]) -> Option<Cut>, owns NvsStr {
        let case = case_option(&args[2], &args[3], "afterPrefix")?;
        let subject = text(&args[0], "afterPrefix", "the subject")?;
        let prefix = text(&args[1], "afterPrefix", "the prefix")?;
        let walk = &mut Walk::new(ctx, r"Core\Str::afterPrefix");
        Ok(prefix_end(subject, prefix, case, walk)?
            .map(|end| Cut::window(subject, end, subject.len())))
    } apply(cut, subject) {
        cut.map_or_else(Value::null, |cut| kept(cut, subject))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Str::beforeSuffix(string $s, string $suffix): ?string` — the part
    /// of `$s` before `$suffix` where `endsWith($s, $suffix)` holds, otherwise
    /// `null`.
    ///
    /// The match is `endsWith`'s own, so a suffix that starts inside a
    /// grapheme (a mark alone, the second half of a flag) is no match.
    fn nvs_core_str_before_suffix(ctx, args: [4]) -> Option<Cut>, owns NvsStr {
        let case = case_option(&args[2], &args[3], "beforeSuffix")?;
        let subject = text(&args[0], "beforeSuffix", "the subject")?;
        let suffix = text(&args[1], "beforeSuffix", "the suffix")?;
        let walk = &mut Walk::new(ctx, r"Core\Str::beforeSuffix");
        Ok(suffix_start(subject, suffix, case, walk)?.map(|at| Cut::window(subject, 0, at)))
    } apply(cut, subject) {
        cut.map_or_else(Value::null, |cut| kept(cut, subject))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Str::reverse(string $s): string` — replacing PHP's `strrev`.
    ///
    /// **Grapheme-aware**, which PHP's byte-wise `strrev` is not: reversing
    /// `"café"` there produces invalid UTF-8, and here it produces `"éfac"`.
    /// The unit is [`crate::granularity::DEFAULT`], so a combining mark stays
    /// attached to the letter it modifies.
    ///
    /// Spends nothing beyond its result: [`crate::granularity`]'s pieces walk
    /// from the back as well, so the last piece is written first with no list
    /// of pieces kept aside — a list that would cost sixteen bytes per
    /// character of the subject, outside the memory limit. A reversal is the
    /// same bytes in a different order, so the length is the subject's and
    /// [`built`] writes them once.
    fn nvs_core_str_reverse(_ctx, args: [1]) -> Rewritten, owns NvsStr {
        let subject = text(&args[0], "reverse", "the subject")?;
        // Every ASCII character but a `\r` before a `\n` is one cluster of
        // one byte, so such a subject reverses byte by byte.
        if sole(&args[0]) && subject.is_ascii() && !subject.contains("\r\n") {
            return Ok(Rewritten::AsciiReverse);
        }
        Ok(Rewritten::Built(NvsStr::build(subject.len(), |out| {
            for piece in crate::granularity::DEFAULT.pieces(subject).rev() {
                out.push_str(piece);
            }
        })))
    } apply(plan, subject) {
        rewritten(plan, subject)
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Str::wrap(string $s, uint $width, { breakWith?: string, cutLongWords?: bool }): string`
    /// — replacing PHP's `wordwrap`, whose third and fourth arguments become
    /// this member's two options.
    ///
    /// [`wrapped`] owns the algorithm, which is PHP's own. Two arguments are
    /// refused here rather than there, because neither has an answer:
    ///
    /// * **An empty `breakWith`** would insert nothing at a break, so the
    ///   result would be the subject with the wrapping silently dropped.
    /// * **A zero `width` with `cutLongWords`** asks for a break before every
    ///   character *and* after it, which does not terminate. PHP raises
    ///   `ValueError` for the same pair; a zero width without cutting is fine
    ///   and breaks at every space.
    fn nvs_core_str_wrap(_ctx, args: [4]) -> Rewritten, owns NvsStr {
        let subject = text(&args[0], "wrap", "the subject")?;
        let width = count(&args[1], "wrap", "the width")?;
        let break_with = text(&args[2], "wrap", "the `breakWith` option")?;
        let cut = boolean(&args[3], "wrap", "the `cutLongWords` option")?;
        if break_with.is_empty() {
            return Err(Fault::thrown(
                "Core\\Str::wrap(): the `breakWith` option must not be empty",
            ));
        }
        if width == 0 && cut {
            return Err(Fault::thrown(
                "Core\\Str::wrap(): a width of 0 cannot cut long words, since every character \
                 would have to be broken both before and after",
            ));
        }
        // The result is at least the subject, and the writer asks the memory
        // limit before each growth past that: a width of 1 with a long
        // `breakWith` makes a result many times the subject's length.
        Ok(Rewritten::Built(NvsStr::build(subject.len(), |out| {
            wrapped(subject, width, break_with, cut, |piece| out.push_str(piece));
        })))
    } apply(plan, subject) {
        rewritten(plan, subject)
    }
}

/// Writes `subject` to `out` with `break_with` inserted so no line exceeds
/// `width` units — PHP's `wordwrap`, unit for unit.
///
/// **The width counts in [`crate::granularity::DEFAULT`]**, not in bytes, which
/// is the one thing this does not inherit from PHP: a wrapped column of text is
/// exactly the place where counting `"é"` as two would misalign the output.
/// The walk is one pass over the units, keeping byte offsets for slicing and a
/// unit count for measuring, so it holds no memory of its own beyond `out`.
///
/// A break string already present in the subject **resets the line**, so a
/// paragraph that is already wrapped is re-wrapped rather than measured as one
/// long line. It is matched by bytes and only accepted when it ends on a unit
/// boundary — a break that splits a grapheme cluster is not a line ending.
fn wrapped(subject: &str, width: usize, break_with: &str, cut: bool, mut out: impl FnMut(&str)) {
    let mut pieces = crate::granularity::DEFAULT.pieces(subject);
    // Byte offsets: where the line being measured began, and where the unit
    // being looked at begins.
    let mut line_start = 0usize;
    let mut byte = 0usize;
    // How many units lie between `line_start` and `byte`.
    let mut line_units = 0usize;
    // The last space on this line that is not its first unit, as its byte
    // offset and how many units come before it on the line. PHP never breaks
    // at a space that opens a line, so that one is not recorded.
    let mut last_space: Option<(usize, usize)> = None;
    while let Some(piece) = pieces.next() {
        if subject[byte..].starts_with(break_with) {
            let end = byte + break_with.len();
            let mut ahead = pieces.clone();
            let mut at = byte + piece.len();
            while at < end
                && let Some(next) = ahead.next()
            {
                at += next.len();
            }
            if at == end {
                out(&subject[line_start..end]);
                pieces = ahead;
                (line_start, byte, line_units, last_space) = (end, end, 0, None);
                continue;
            }
        }
        let over = line_units >= width;
        if piece == " " {
            if over {
                out(&subject[line_start..byte]);
                out(break_with);
                (line_start, line_units, last_space) = (byte + 1, 0, None);
            } else {
                if line_units > 0 {
                    last_space = Some((byte, line_units));
                }
                line_units += 1;
            }
        } else if let (true, Some((space, before))) = (over, last_space) {
            out(&subject[line_start..space]);
            out(break_with);
            // The units after the space move to the new line, this one included.
            (line_start, line_units, last_space) = (space + 1, line_units - before, None);
        } else if over && cut {
            out(&subject[line_start..byte]);
            out(break_with);
            (line_start, line_units) = (byte, 1);
        } else {
            line_units += 1;
        }
        byte += piece.len();
    }
    out(&subject[line_start..]);
}

nvs_runtime::nvs_helper! {
    /// `Core\Str::padStart(string $s, uint $length, string $padding = " "): string`
    /// — replacing PHP's `str_pad` with `STR_PAD_LEFT`.
    ///
    /// A subject already at least `$length` long comes back unchanged, and a
    /// padding run that does not divide evenly is cut at **the run's own
    /// end** — the run is whole copies of the padding and then a prefix of
    /// one more, so the dropped piece is the one abutting the subject here and
    /// the one ending the result in [`nvs_core_str_pad_end`]. Both are PHP's
    /// behaviour, verified against 8.5.
    /// `str-pad-members-place-one-run-they-both-agree-on.nvst` asserts the run
    /// is a function of the shortfall alone and pins the two sides against
    /// each other.
    ///
    /// A sole subject with room in front of its bytes takes the run there
    /// ([`NvsStr::prepend_run`]), and one with room in its allocation moves
    /// its bytes once to make it. [`padded`] decides it.
    fn nvs_core_str_pad_start(_ctx, args: [3]) -> Extended, owns NvsStr {
        padded(args, true, "Core\\Str::padStart")
    } apply(plan, subject) {
        extended(plan, subject)
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Str::padEnd(string $s, uint $length, string $padding = " "): string`
    /// — replacing PHP's `str_pad` with `STR_PAD_RIGHT`. See
    /// [`nvs_core_str_pad_start`] for the shared rules.
    ///
    /// A sole subject with room behind its bytes takes the run there
    /// ([`NvsStr::extend`]), so a text padded one character at a time grows
    /// as an append does.
    fn nvs_core_str_pad_end(_ctx, args: [3]) -> Extended, owns NvsStr {
        padded(args, false, "Core\\Str::padEnd")
    } apply(plan, subject) {
        extended(plan, subject)
    }
}

/// What a member that extends its subject writes, planned before anything
/// changes, so every throw comes before the subject is touched.
pub(crate) enum Extended {
    /// The subject is the result as it is.
    Unchanged,
    /// The result, already built: the subject had no room for it, and a build
    /// can still throw where the allocator refuses a count off the call site.
    Built(Value),
    /// A run of `padding` the subject takes in its own allocation, in front of
    /// its bytes when `front` is set and behind them otherwise. `added` is how
    /// many grapheme clusters the run is, where that is certain.
    Pad {
        padding: NvsStr,
        copies: usize,
        tail: usize,
        added: Option<usize>,
        front: bool,
    },
    /// The subject written this many times over in its own allocation.
    Repeat(usize),
}

/// The result an [`Extended`] plan gives over the owned subject.
#[expect(
    clippy::disallowed_methods,
    reason = "copies of a `string` and whole and cut pieces of a `string` padding are UTF-8"
)]
fn extended(plan: Extended, subject: NvsStr) -> Value {
    match plan {
        Extended::Unchanged => Value::str(subject),
        Extended::Built(result) => result,
        Extended::Pad {
            padding,
            copies,
            tail,
            added,
            front,
        } => {
            let run = Run::new(padding.as_bytes(), copies, tail);
            Value::str(if front {
                subject.prepend_run(run, added)
            } else {
                subject.extend(run, added)
            })
        }
        Extended::Repeat(times) => Value::str(subject.repeated(times)),
    }
}

/// The plan `padStart` (`front`) and `padEnd` make.
///
/// The padding is retained before the subject's room is read. So a padding
/// that is the subject itself makes the subject shared, and the run is never
/// written over the bytes it is copied from.
///
/// The run's grapheme count is certain for an ASCII padding with no `\r`,
/// because only `\r\n` joins two ASCII characters into one cluster. The
/// subject's count is then kept, which a text padded one step at a time
/// needs to stay linear.
fn padded(args: &[Value], front: bool, member: &str) -> Result<Extended, Fault> {
    let name = member.trim_start_matches("Core\\Str::");
    let subject = text(&args[0], name, "the subject")?;
    let length = count(&args[1], name, "the target length")?;
    let padding = text(&args[2], name, "the padding")?;
    let pad = padding_run(&args[0], subject, length, padding, member)?;
    if pad.fill == 0 {
        return Ok(Extended::Unchanged);
    }
    let held = <NvsStr as nvs_runtime::OwnedSubject>::share(&args[2])
        .ok_or_else(|| Fault::fatal(format!("{member}: the padding is not a string")))?;
    let room = if front {
        args[0].room_in_front(pad.fill)
    } else {
        args[0].room_behind(pad.fill)
    };
    let run = Run::new(padding.as_bytes(), pad.copies, pad.tail);
    match room {
        Some(Room::Fits) => Ok(Extended::Pad {
            padding: held,
            copies: pad.copies,
            tail: pad.tail,
            added: (padding.is_ascii() && !padding.contains('\r')).then_some(pad.run),
            front,
        }),
        Some(Room::Fresh(cap)) => built_fallibly(cap, member, |out| {
            if front {
                run.push_onto(out);
                out.push_str(subject);
            } else {
                out.push_str(subject);
                run.push_onto(out);
            }
        })
        .map(Extended::Built),
        None => Err(Fault::fatal(format!(
            "{member}: the subject is not a string"
        ))),
    }
}

/// The run of padding `padStart`/`padEnd` prepend or append: `padding`
/// repeated and then cut to exactly the shortfall, counted in
/// [`crate::granularity::DEFAULT`].
struct PadRun {
    /// How many pieces of the padding the run is.
    run: usize,
    /// How many whole copies of the padding it starts with.
    copies: usize,
    /// How many bytes of one more copy end it.
    tail: usize,
    /// How many bytes it is.
    fill: usize,
}

/// Measures the [`PadRun`] that brings `subject` to `length`. All of it is
/// arithmetic on the pieces of `padding`: walking `run` pieces of a cycle to
/// measure what a second walk then writes was measured and is a loss.
///
/// The subject's length is read through `value`, so a count its header
/// already has is used, and one counted here is kept there.
///
/// Empty padding throws rather than looping: it can never close a shortfall,
/// and PHP's own `str_pad` refuses it too.
fn padding_run(
    value: &Value,
    subject: &str,
    length: usize,
    padding: &str,
    member: &str,
) -> Result<PadRun, Fault> {
    let unit = crate::granularity::DEFAULT;
    let have = unit.length_of(value, subject);
    if have >= length {
        return Ok(PadRun {
            run: 0,
            copies: 0,
            tail: 0,
            fill: 0,
        });
    }
    if padding.is_empty() {
        return Err(Fault::thrown(format!(
            "{member}(): the padding is empty, so it can never reach the requested length"
        )));
    }
    // The run is `length - have` pieces, each at most the whole padding, so
    // that product is an upper bound on its bytes. `$length` is a `uint` off
    // the call site, so this is what stands between `padStart("x", n, "y")`
    // and an n-byte string.
    let run = length - have;
    // `member` arrives already qualified, so the path that succeeds formats
    // nothing.
    nvs_runtime::affordable(run.checked_mul(padding.len()), member)?;
    let pieces = unit.length(padding);
    let tail: usize = unit.pieces(padding).take(run % pieces).map(str::len).sum();
    let copies = run / pieces;
    // Cannot overflow: the check above bounds the whole run, and this is it.
    Ok(PadRun {
        run,
        copies,
        tail,
        fill: copies * padding.len() + tail,
    })
}

nvs_runtime::nvs_helper! {
    /// `Core\Str::repeat(string $s, uint $times): string` — replacing PHP's
    /// `str_repeat`. Zero times is the empty string, as in PHP.
    ///
    /// An empty subject is the result as it is, for the reason
    /// `Core\Bytes::repeat`'s own doc comment gives: the size check below is
    /// about how large the result is, so an empty subject passes it for every
    /// count there is, and a loop would then run a caller-supplied `uint` of
    /// iterations appending nothing.
    ///
    /// A sole subject with room copies itself behind its own bytes
    /// ([`NvsStr::repeated`]). [`repeat_plan`] decides it.
    fn nvs_core_str_repeat(_ctx, args: [2]) -> Extended, owns NvsStr {
        let subject = text(&args[0], "repeat", "the subject")?;
        let times = count(&args[1], "repeat", "the repeat count")?;
        repeat_plan(&args[0], subject.as_bytes(), times, "Core\\Str::repeat")
    } apply(plan, subject) {
        extended(plan, subject)
    }
}

/// The plan `Core\Str::repeat` and `Core\Bytes::repeat` make for `subject`,
/// the bytes of `value`, written `times` times over.
///
/// The size goes through the one shared check first, so a repeat too large to
/// hold is an ordinary throw. Where the subject has no room, the result is
/// built here, where the allocator itself is asked too ([`built_fallibly`]).
pub(crate) fn repeat_plan(
    value: &Value,
    subject: &[u8],
    times: usize,
    member: &str,
) -> Result<Extended, Fault> {
    let len = nvs_runtime::affordable(subject.len().checked_mul(times), member)?;
    if subject.is_empty() || times == 1 {
        return Ok(Extended::Unchanged);
    }
    match value.room_behind(len.saturating_sub(subject.len())) {
        Some(Room::Fits) => Ok(Extended::Repeat(times)),
        Some(Room::Fresh(cap)) => NvsStr::try_build(cap, |out| {
            for _ in 0..times {
                out.push(subject);
            }
        })
        .map(|built| Extended::Built(same_kind(value, built)))
        .ok_or_else(|| {
            let noun = if value.as_bytes().is_some() {
                "buffer"
            } else {
                "string"
            };
            Fault::thrown(format!(
                "{member}: the result is larger than any {noun} this process could hold"
            ))
        }),
        None => Err(Fault::fatal(format!(
            "{member}: the subject is not a string"
        ))),
    }
}

/// `built` as a value of `value`'s kind: a `bytes` for a `bytes`, and a
/// `string` otherwise.
#[expect(
    clippy::disallowed_methods,
    reason = "copies of a `string` are UTF-8, and a `bytes` keeps its own tag"
)]
fn same_kind(value: &Value, built: NvsStr) -> Value {
    if value.as_bytes().is_some() {
        Value::bytes(built)
    } else {
        Value::str(built)
    }
}

/// What a rewriting member does with its owned subject, decided in its
/// `check` so every throw comes before the subject is touched.
///
/// A sole subject is changed in its own allocation. Where the result is never
/// longer than the subject up to each byte and no walk can stop part-way, the
/// bytes are written over in place ([`NvsStr::rewrite`]). Otherwise the result
/// is built first and copied into the subject's allocation when it fits
/// ([`NvsStr::replace_with`]). That costs one copy of the result and keeps the
/// subject's allocation. A shared subject gets the built result and is not
/// changed.
pub(crate) enum Rewritten {
    /// The subject is the result as it is.
    Unchanged,
    /// The result, built in a string the request's memory limit counted.
    Built(NvsStr),
    /// The result, built in a `String` that asked the memory limit as it grew.
    Collected(String),
    /// An ASCII subject with every letter raised (`upper`) or lowered.
    AsciiCase { upper: bool },
    /// An ASCII subject's bytes in reverse order.
    AsciiReverse,
    /// The bytes `start..end` replaced with `with`, which is no longer than
    /// them.
    Splice {
        start: usize,
        end: usize,
        with: Spliced,
    },
}

/// The bytes a [`Rewritten::Splice`] writes.
pub(crate) enum Spliced {
    /// A few bytes made by the member, such as one character's case mapping.
    Inline { bytes: [u8; 12], used: usize },
    /// An argument, retained before the subject's owners were counted, so an
    /// argument that is the subject makes the subject shared.
    Held(NvsStr),
}

impl Spliced {
    fn bytes(&self) -> &[u8] {
        match self {
            Self::Inline { bytes, used } => &bytes[..*used],
            Self::Held(held) => held.as_bytes(),
        }
    }
}

/// Whether `value`'s string has one owner, so a change in place is invisible
/// to everyone else. An immortal literal never has.
fn sole(value: &Value) -> bool {
    matches!(value.room_behind(0), Some(Room::Fits))
}

/// The result a [`Rewritten`] plan gives over the owned subject.
#[expect(
    clippy::disallowed_methods,
    reason = "a case mapping or reversal of ASCII, a splice of a `string` at character \
              boundaries, and every built result are UTF-8"
)]
fn rewritten(plan: Rewritten, subject: NvsStr) -> Value {
    let in_place = match plan {
        Rewritten::Unchanged => return Value::str(subject),
        Rewritten::Built(built) => {
            return Value::str(if subject.is_sole() && built.len() <= subject.capacity() {
                subject.replace_with(built.as_bytes())
            } else {
                built
            });
        }
        Rewritten::Collected(collected) => {
            return Value::str(subject.replace_with(collected.as_bytes()));
        }
        other => other,
    };
    // `check` planned a change in place only for a sole subject, and nothing
    // runs between the two. A copy keeps this correct if that ever changes.
    let mut subject = if subject.is_sole() {
        subject
    } else {
        NvsStr::new(subject.as_bytes())
    };
    let ran = subject.rewrite(|live| match in_place {
        Rewritten::AsciiCase { upper: true } => {
            live.make_ascii_uppercase();
            live.len()
        }
        Rewritten::AsciiCase { upper: false } => {
            live.make_ascii_lowercase();
            live.len()
        }
        Rewritten::AsciiReverse => {
            live.reverse();
            live.len()
        }
        Rewritten::Splice { start, end, with } => {
            let with = with.bytes();
            let to = start + with.len();
            live[start..to].copy_from_slice(with);
            live.copy_within(end.., to);
            live.len() - (end - to)
        }
        Rewritten::Unchanged | Rewritten::Built(_) | Rewritten::Collected(_) => live.len(),
    });
    debug_assert!(ran, "a sole subject is rewritten in place");
    Value::str(subject)
}

/// [`NvsStr::build`], for a writer that can stop part-way, such as one that
/// polls the request's deadline. When `write` returns an error, the string it
/// wrote is freed and the result is that error.
fn scratch_walked(
    capacity: usize,
    write: impl FnOnce(&mut StrWriter<'_>) -> Result<(), Fault>,
) -> Result<NvsStr, Fault> {
    let mut outcome = Ok(());
    let text = NvsStr::build(capacity, |out| outcome = write(out));
    outcome?;
    Ok(text)
}

nvs_runtime::nvs_helper! {
    /// `Core\Str::lower(string $s): string` — replacing PHP's `strtolower` and
    /// `mb_strtolower`. Unicode's full lowercase mapping; see this module's
    /// docs for why there is only one of them.
    ///
    /// The same mapping `str::to_lowercase` applies, final sigma included, but
    /// written through [`case_mapped`] so the memory limit sees every byte:
    /// `İ`, two bytes, becomes three. Only `Σ` depends on its neighbours, and
    /// [`word_final_sigma`] decides it.
    fn nvs_core_str_lower(_ctx, args: [1]) -> Rewritten, owns NvsStr {
        let subject = text(&args[0], "lower", "the subject")?;
        if sole(&args[0]) && subject.is_ascii() {
            return Ok(Rewritten::AsciiCase { upper: false });
        }
        case_mapped(
            subject,
            subject.char_indices().flat_map(|(at, c)| {
                let c = match c {
                    'Σ' if word_final_sigma(subject, at) => 'ς',
                    'Σ' => 'σ',
                    c => c,
                };
                c.to_lowercase()
            }),
        )
    } apply(plan, subject) {
        rewritten(plan, subject)
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Str::upper(string $s): string` — replacing PHP's `strtoupper` and
    /// `mb_strtoupper`.
    ///
    /// Written through [`case_mapped`]: Unicode's uppercase mapping can triple
    /// a text (`ΐ`, two bytes, becomes three characters and six bytes).
    fn nvs_core_str_upper(_ctx, args: [1]) -> Rewritten, owns NvsStr {
        let subject = text(&args[0], "upper", "the subject")?;
        if sole(&args[0]) && subject.is_ascii() {
            return Ok(Rewritten::AsciiCase { upper: true });
        }
        case_mapped(subject, subject.chars().flat_map(char::to_uppercase))
    } apply(plan, subject) {
        rewritten(plan, subject)
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Str::upperFirst(string $s): string` — replacing PHP's `ucfirst`.
    ///
    /// Only the first character changes; the rest is copied through, which is
    /// what separates this from title casing (`ucwords`, which `Core\Str`
    /// leaves out entirely because word segmentation is
    /// locale-dependent).
    fn nvs_core_str_upper_first(_ctx, args: [1]) -> Rewritten, owns NvsStr {
        Ok(map_first(&args[0], text(&args[0], "upperFirst", "the subject")?, true))
    } apply(plan, subject) {
        rewritten(plan, subject)
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Str::lowerFirst(string $s): string` — replacing PHP's `lcfirst`.
    fn nvs_core_str_lower_first(_ctx, args: [1]) -> Rewritten, owns NvsStr {
        Ok(map_first(&args[0], text(&args[0], "lowerFirst", "the subject")?, false))
    } apply(plan, subject) {
        rewritten(plan, subject)
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Str::fold(string $s): string` — replacing PHP's
    /// `mb_convert_case($s, MB_CASE_FOLD)`, and the one member here that
    /// exists **for comparison rather than for display**.
    ///
    /// Folding is Unicode's *default full* case folding (UAX #44's `C` and `F`
    /// mappings, `caseless`'s table at Unicode 16.0), which is a different
    /// function from the lower-case mapping [`nvs_core_str_lower`] applies:
    /// folding turns `ß` into `ss` and `ﬁ` into `fi`, because its whole job is
    /// to make two strings that differ only by case *equal*, and `lower` has
    /// to leave a word looking like a word. So the answer is not text to show
    /// anyone — it is a key.
    ///
    /// Every member's `{ ignoreCase: true }` compares by this mapping, one
    /// character at a time and with no copy. `fold` is a member as well,
    /// because folding is a value a caller can hold on to — a lookup key
    /// folds once and is compared many times.
    ///
    /// Written through [`case_mapped`], since folding expands too (`ΐ` becomes
    /// three characters).
    fn nvs_core_str_fold(_ctx, args: [1]) -> Rewritten, owns NvsStr {
        use caseless::Caseless as _;
        let subject = text(&args[0], "fold", "the subject")?;
        // Folding an ASCII letter gives its lower case.
        if sole(&args[0]) && subject.is_ascii() {
            return Ok(Rewritten::AsciiCase { upper: false });
        }
        case_mapped(subject, subject.chars().default_case_fold())
    } apply(plan, subject) {
        rewritten(plan, subject)
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Str::normalize(string $s, NormalForm $form): string` — replacing
    /// PHP's `Normalizer::normalize`.
    ///
    /// UAX #15's four forms over two independent axes, which is why this is
    /// one member with an enum rather than four members: **composed or
    /// decomposed** says whether `é` is one code point or `e` plus a
    /// combining acute, and **canonical or compatibility** says whether a
    /// character that merely *renders* like another is unified with it — `ﬁ`
    /// to `fi`, `①` to `1`. Only the canonical pair round-trips; a `K` form
    /// discards a distinction the original made, which is the same
    /// "comparison key, not a rendering" caveat [`nvs_core_str_fold`] carries
    /// and for the same reason.
    ///
    /// Distinct from folding, and both are needed: folding removes case, and
    /// normalizing removes the choice of encoding. Two strings that look
    /// identical on screen can differ in either, so a lookup key that has to
    /// survive both text-editor round trips and case wants
    /// `fold(normalize($s, NormalForm::Nfc))`.
    ///
    /// ASCII takes the buffer unchanged: no ASCII character has a canonical
    /// or a compatibility decomposition, so all four forms are the identity
    /// there, and the check costs a scan where the general path costs a
    /// `String`.
    fn nvs_core_str_normalize(_ctx, args: [2]) -> Rewritten, owns NvsStr {
        let subject = text(&args[0], "normalize", "the subject")?;
        // The form is read before the fast path rather than after it, so a
        // value that is no case is a fatal for every subject and not only for
        // the ones that reach the table.
        let form = normal_form_of(&args[1])?;
        if subject.is_ascii() {
            return Ok(Rewritten::Unchanged);
        }
        Ok(Rewritten::Collected(match form {
            NormalForm::Nfc => normalized(subject.nfc(), subject.len())?,
            NormalForm::Nfd => normalized(subject.nfd(), subject.len())?,
            NormalForm::Nfkc => normalized(subject.nfkc(), subject.len())?,
            NormalForm::Nfkd => normalized(subject.nfkd(), subject.len())?,
        }))
    } apply(plan, subject) {
        rewritten(plan, subject)
    }
}

/// Collects one normal form's characters, asking `nvs_runtime::affordable`
/// before every growth of the buffer.
///
/// A compatibility form can write eleven bytes for every byte it reads, so a
/// plain `collect` would build a result many times the request's memory limit
/// before the copy into an `NvsStr` made the first ask. Asking at each
/// doubling keeps the buffer within one limit's worth of bytes, for a compare
/// per character and an ask per doubling.
///
/// # Errors
///
/// The `FATAL` [`nvs_runtime::affordable`] reports when the next buffer would
/// not fit under the request's memory limit.
fn normalized(chars: impl Iterator<Item = char>, hint: usize) -> Result<String, Fault> {
    const MEMBER: &str = r"Core\Str::normalize";
    let mut out = String::with_capacity(nvs_runtime::affordable(Some(hint), MEMBER)?);
    for c in chars {
        if out.capacity() - out.len() < c.len_utf8() {
            let grown = nvs_runtime::affordable(out.capacity().max(4).checked_mul(2), MEMBER)?;
            out.reserve_exact(grown - out.len());
        }
        out.push(c);
    }
    Ok(out)
}

/// [`NORMAL_FORM`]'s cases, as the thing the implementation actually branches
/// on.
///
/// A second spelling of one roster is what
/// `the_normal_form_enum_and_its_rust_twin_are_one_roster` exists to refuse,
/// and it is worth the test: the alternative is matching on the raw integer,
/// where a reordered [`NORMAL_FORM`] compiles and answers the wrong form.
#[derive(Clone, Copy)]
enum NormalForm {
    Nfc,
    Nfd,
    Nfkc,
    Nfkd,
}

/// The `Core\Str::NormalForm` case in slot 1, or the `FATAL` a value that is no
/// case is.
///
/// # Errors
///
/// A [`Fault::fatal`], not a throw, for [`text`]'s reason: the checker placed
/// this argument and compiled code wrote the integer, so anything else here
/// is a runtime-contract violation rather than something a program can cause.
fn normal_form_of(value: &Value) -> Result<NormalForm, Fault> {
    match value.as_int() {
        Some(0) => Ok(NormalForm::Nfc),
        Some(1) => Ok(NormalForm::Nfd),
        Some(2) => Ok(NormalForm::Nfkc),
        Some(3) => Ok(NormalForm::Nfkd),
        // Unreachable from source: `normalize`'s parameter 1 is
        // `CoreTy::Enum(NORMAL_FORM_NAME)` in `CLASS` above, so a value that
        // is no case is `E0401: expected Core\Str::NormalForm, found …` at the
        // checker — probed with a `mixed` binding and with the bare `int`
        // literal `1`, which is the near miss worth checking since the
        // discriminant compiled code writes for a case is exactly an integer.
        _ => Err(Fault::fatal(format!(
            "Core\\Str::normalize expected a `{NORMAL_FORM_NAME}` case, got tag {} value {:?}",
            value.tag_byte(),
            value.as_int()
        ))),
    }
}

/// One code point, as the `char` it names, or the throw that says why it names
/// none.
///
/// **Not every `uint` is a scalar value**, and this is where that is enforced
/// once for both `fromCodePoint` and `fromCodePoints`. Two ranges are refused:
/// anything above U+10FFFF, and the surrogate range U+D800..=U+DFFF, which
/// UTF-8 cannot encode and which is the exact hole a UTF-16 round trip leaks.
/// PHP's `mb_chr` answers `false` for both; Novis throws, because a `string` is
/// guaranteed well-formed UTF-8 (`rule:types/bytes`) and a substituted replacement
/// character would be the silent-lossy conversion
/// `rule:types/conversion` refuses
/// everywhere else.
fn scalar_value(point: i128, member: &str) -> Result<char, Fault> {
    u32::try_from(point)
        .ok()
        .and_then(char::from_u32)
        .ok_or_else(|| {
            Fault::thrown(format!(
                "Core\\Str::{member}(): {point} is not a Unicode scalar value — a code point is \
                 at most 1114111 and is never in the surrogate range 55296..57343"
            ))
        })
}

/// One code-point argument, whichever integer tag it arrives under.
///
/// **Both tags are accepted on purpose**, unlike [`unsigned`], which is what
/// every other `uint` parameter in this class reads through. A written `int`
/// literal in an `array<uint>` position type-checks — `Str::fromCodePoints([97,
/// 98])` is the obvious call, and covariance on read admits it — and reaches
/// this crate still tagged [`Tag::Int`], so refusing it would answer the
/// most natural spelling of the member with a fatal rather than a value. A
/// negative one is no more a scalar value than 1114112 is, so it takes the same
/// throw from [`scalar_value`] rather than a second message.
fn code_point(value: &Value, member: &str, position: &str) -> Result<i128, Fault> {
    value
        .as_uint()
        .map(i128::from)
        .or_else(|| value.as_int().map(i128::from))
        .ok_or_else(|| {
            Fault::fatal(format!(
                "Core\\Str::{member} expected {:?} for {position}, got tag {}",
                Tag::Uint,
                value.tag_byte()
            ))
        })
}

nvs_runtime::nvs_helper! {
    /// `Core\Str::fromCodePoint(uint $codePoint): string` — replacing `chr`
    /// and `mb_chr`.
    ///
    /// One member for both because Novis has only one text type: PHP's `chr`
    /// builds a *byte*, which is what makes it the wrong half of the pair as
    /// soon as the argument exceeds 127, and that operation lives on
    /// `Core\Bytes` here rather than under a name that looks like text.
    ///
    /// The argument is a scalar value, not a byte — see [`scalar_value`] for
    /// the two ranges that throw and why this does not substitute.
    fn nvs_core_str_from_code_point(_ctx, args: [1]) {
        let point = code_point(&args[0], "fromCodePoint", "the code point")?;
        let mut buffer = [0u8; 4];
        produced(scalar_value(point, "fromCodePoint")?.encode_utf8(&mut buffer))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Str::fromCodePoints(array<uint> $codePoints): string` —
    /// replacing `implode(array_map("mb_chr", …))`.
    ///
    /// [`nvs_core_str_code_points`]'s inverse, and the pair round-trips: a
    /// subject through `codePoints` and back is the same `string`, since both
    /// halves refuse everything UTF-8 cannot hold. The array form exists
    /// rather than leaving it to `Str::join` because building one string of
    /// *n* code points through *n* one-character strings allocates *n* times
    /// for a result whose length is known — this fills one buffer.
    ///
    /// **A bad element throws and nothing is produced**, rather than the
    /// prefix that was valid: a half-built string is the failure mode that
    /// gets written to a socket before anyone checks.
    fn nvs_core_str_from_code_points(_ctx, args: [1]) {
        // Unreachable from source: parameter 0 is `array<uint>` in `CLASS`
        // above, so a non-container argument is `E0401: expected array<uint>,
        // found mixed` at the checker. Same judgement as
        // [`nvs_core_str_join`], and as `crate::arr`'s `nvs_core_arr_count`
        // which states it in full.
        let points = args[0].array_ptr().ok_or_else(|| {
            Fault::fatal(format!(
                "Core\\Str::fromCodePoints expected {:?} for the code points, got tag {}",
                Tag::Array,
                args[0].tag_byte()
            ))
        })?;

        // The writer asks the memory limit at each growth, and a bad element
        // frees what was written.
        built_walked(JOIN_START, |out| {
            for value in Elements::of(points) {
                let point = code_point(&value, "fromCodePoints", "an element")?;
                let mut encoded = [0u8; 4];
                out.push_str(scalar_value(point, "fromCodePoints")?.encode_utf8(&mut encoded));
            }
            Ok(())
        })
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Str::format(string $template, mixed ...$arguments): string` —
    /// replacing PHP's `sprintf`, `vsprintf`, `printf`, `vprintf`, `fprintf`
    /// and `vfprintf` at once, since none of the six differs in anything but
    /// where its answer goes.
    ///
    /// The **first `Core` member with a variadic parameter**, so the second
    /// argument slot is not one value per written argument but a single
    /// `Tag::Array` holding all of them, built at the call site by
    /// `nvs_ir::lower::lower_variadic_tail` — see
    /// [`crate::registry::CoreTy::Variadic`] for why that shape rather than a
    /// second calling convention. A call that writes no argument at all still
    /// receives an array here, empty rather than absent.
    ///
    /// The template grammar, every refusal and the one thing still owed
    /// (`rule:expressions/intrinsic-constant-arguments`'s compile-time check of a *literal* template) are
    /// [`crate::format`]'s, which is the whole of this member.
    fn nvs_core_str_format(_ctx, args: [2]) -> Value, owns NvsStr {
        let template = text(&args[0], "format", "the template")?;
        // Parameter 1 is `CoreTy::Variadic`, and
        // `nvs_ir::lower::lower_call_args` *builds* the array this slot holds
        // out of every argument from that position on, so no source
        // expression reaches the slot and no call — well-typed or not — could
        // put another tag here: unreachable from source for a stronger reason
        // than the `E0401` that refuses the template above. Same judgement as
        // `crate::path`'s `join`, which states it in full.
        let arguments = args[1].array_ptr().ok_or_else(|| {
            Fault::fatal(format!(
                "Core\\Str::format expected {:?} for the argument list, got tag {}",
                Tag::Array,
                args[1].tag_byte()
            ))
        })?;

        // Up to eight arguments are read into an array on the stack, so a
        // usual call allocates nothing here. A ninth moves them to a `Vec`.
        let mut inline = [Value::null(); 8];
        let mut spilled: Vec<Value> = Vec::new();
        let mut count = 0usize;
        for value in Elements::of(arguments) {
            match inline.get_mut(count) {
                Some(entry) if spilled.is_empty() => *entry = value,
                _ => {
                    if spilled.is_empty() {
                        spilled.extend_from_slice(&inline);
                    }
                    if spilled.len() == spilled.capacity() {
                        nvs_runtime::affordable(
                            spilled.len().checked_mul(2 * size_of::<Value>()),
                            r"Core\Str::format",
                        )?;
                    }
                    spilled.push(value);
                }
            }
            count += 1;
        }
        let collected = match spilled.is_empty() {
            true => &inline[..count],
            false => &spilled[..],
        };

        let rendered = crate::format::format(template, collected)?;
        #[expect(
            clippy::disallowed_methods,
            reason = "`format` writes only `&str` pieces, through `StrWriter::push_str`"
        )]
        let formatted = Value::str(rendered);
        Ok(formatted)
    } apply(result, _subject) {
        result
    }
}

/// `subject` with its first character case-mapped and the rest copied
/// through — the shared body of `upperFirst`/`lowerFirst`.
///
/// A character whose mapping is more than one character (`ß` → `SS`) expands,
/// which is Unicode's answer and the one PHP's byte-wise `ucfirst` cannot
/// give. The mapping is at most three characters, so it is written into a
/// twelve-byte buffer first and the result is then one allocation of its exact
/// length.
fn map_first(value: &Value, subject: &str, upper: bool) -> Rewritten {
    let mut chars = subject.chars();
    let Some(first) = chars.next() else {
        return Rewritten::Unchanged;
    };
    let rest = chars.as_str();
    let mut head = [0u8; 12];
    let mut used = 0;
    let mut write = |mapped: char| used += mapped.encode_utf8(&mut head[used..]).len();
    if upper {
        first.to_uppercase().for_each(&mut write);
    } else {
        first.to_lowercase().for_each(&mut write);
    }
    // A mapping no longer than the character it maps is written over a sole
    // subject, and the rest moves only when it is shorter.
    if used <= first.len_utf8() && sole(value) {
        return Rewritten::Splice {
            start: 0,
            end: first.len_utf8(),
            with: Spliced::Inline { bytes: head, used },
        };
    }
    Rewritten::Built(NvsStr::build(used + rest.len(), |out| {
        out.push(&head[..used]);
        out.push_str(rest);
    }))
}

/// `mapped` written straight into the result, starting at the subject's
/// length — the shared body of `lower`, `upper` and `fold`.
///
/// A case mapping can make a text longer, and the writer asks the request's
/// memory limit before each growth, so no buffer the limit never saw is built
/// first. Characters are gathered in a small run on the stack and pushed a run
/// at a time.
fn case_mapped(subject: &str, mapped: impl Iterator<Item = char>) -> Result<Rewritten, Fault> {
    Ok(Rewritten::Built(NvsStr::build(subject.len(), |out| {
        let mut run = [0u8; 256];
        let mut used = 0;
        for c in mapped {
            if run.len() - used < 4 {
                out.push(&run[..used]);
                used = 0;
            }
            used += c.encode_utf8(&mut run[used..]).len();
        }
        out.push(&run[..used]);
    })))
}

/// Whether the `Σ` at byte `at` of `subject` lowers to `ς` — Unicode's
/// `Final_Sigma` condition, exactly as `str::to_lowercase` applies it: a cased
/// letter before it and none after it, each looked for past any
/// case-ignorable characters.
fn word_final_sigma(subject: &str, at: usize) -> bool {
    cased_past_ignorables(subject[..at].chars().rev())
        && !cased_past_ignorables(subject[at + 'Σ'.len_utf8()..].chars())
}

/// What a character is to [`word_final_sigma`]'s look in one direction.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum SigmaContext {
    /// Cased and not case-ignorable: the look stops and finds a letter.
    Cased,
    /// Case-ignorable: the look steps over it.
    Ignorable,
    /// Neither: the look stops and finds nothing.
    Other,
}

/// Whether the first character of `chars` that is not case-ignorable is cased.
///
/// The last character classified is kept, so a long run of one mark costs
/// one probe.
fn cased_past_ignorables(chars: impl Iterator<Item = char>) -> bool {
    let mut last: Option<(char, SigmaContext)> = None;
    for c in chars {
        let context = match last {
            Some((seen, context)) if seen == c => context,
            _ => sigma_context(c),
        };
        last = Some((c, context));
        match context {
            SigmaContext::Cased => return true,
            SigmaContext::Ignorable => {}
            SigmaContext::Other => return false,
        }
    }
    false
}

/// `c`'s [`SigmaContext`], with the standard library as the only table.
///
/// The `Cased` and `Case_Ignorable` properties are not public in `std`, so a
/// character outside the common ranges is classified by asking
/// `str::to_lowercase` about a three-character probe: `1cΣ` ends in `ς` only
/// when `c` is cased and not ignorable, and `AcΣ` only when it is either. The
/// probe's few bytes are the only allocation, and the answer is `std`'s own,
/// so `lower` cannot drift from `str::to_lowercase` across a Unicode update.
/// The fast paths are held to the probe by this module's tests.
fn sigma_context(c: char) -> SigmaContext {
    match c {
        'A'..='Z' | 'a'..='z' | 'Α'..='Ρ' | 'Σ'..='Ω' | 'α'..='ω' => SigmaContext::Cased,
        '\'' | '.' | ':' | '^' | '`' | '\u{300}'..='\u{36f}' => SigmaContext::Ignorable,
        c if c.is_ascii() => SigmaContext::Other,
        c => probed_sigma_context(c),
    }
}

/// [`sigma_context`] without its fast paths.
fn probed_sigma_context(c: char) -> SigmaContext {
    let ends_final = |before: char| {
        let mut probe = String::with_capacity(12);
        probe.extend([before, c, 'Σ']);
        probe.to_lowercase().ends_with('ς')
    };
    if ends_final('1') {
        SigmaContext::Cased
    } else if ends_final('A') {
        SigmaContext::Ignorable
    } else {
        SigmaContext::Other
    }
}

#[cfg(test)]
mod tests {
    use nvs_runtime::{Ctx, NvsArray, NvsStr, OutputSink, OwnedValue, Value, call};

    use crate::tests::limit::most_past_the_limit;

    /// Runs one member through the `rule:errors/propagation` boundary compiled code reaches it
    /// at, releasing every string this test built afterwards — the helper
    /// convention borrows, so the caller still owns them.
    fn run(member: nvs_runtime::Helper, args: &[Value]) -> Result<Value, i32> {
        let mut ctx = Ctx::new(OutputSink::Sink);
        let result = call(member, &mut ctx, args);
        for arg in args {
            #[expect(
                unsafe_code,
                reason = "this test owns the one reference it built for each \
                          argument, and the helper borrowed rather than \
                          consumed it"
            )]
            unsafe {
                drop(OwnedValue::from_raw(*arg));
            }
        }
        result
    }

    /// The returned string's bytes, releasing the reference the helper handed
    /// back.
    fn taken(result: Value) -> String {
        let text = String::from_utf8(
            result
                .as_str_bytes()
                .expect("the member returned a string")
                .to_vec(),
        )
        .expect("the member returned UTF-8");
        #[expect(
            unsafe_code,
            reason = "a returned heap value carries one fresh reference, which \
                      the caller owns"
        )]
        unsafe {
            drop(OwnedValue::from_raw(result));
        }
        text
    }

    fn s(text: &str) -> Value {
        Value::text(text)
    }

    /// `upper` writes through a small run buffer and `map_first` through a
    /// twelve-byte head, so a text longer than the run, full of characters
    /// that map to three, must still read exactly as `str::to_uppercase` says.
    // covers: Core\Str::upper, Core\Str::upperFirst
    #[test]
    fn upper_case_that_grows_a_text_threefold_matches_unicodes_mapping() {
        let subject = "ΐx".repeat(200);
        assert_eq!(
            taken(
                run(super::nvs_core_str_upper::HELPER, &[s(&subject)]).expect("upper never fails")
            ),
            subject.to_uppercase()
        );
        assert_eq!(subject.to_uppercase().len(), 1400);
        assert_eq!(
            taken(run(super::nvs_core_str_upper_first::HELPER, &[s("ΐx")]).expect("no failure")),
            "\u{399}\u{308}\u{301}x"
        );
        assert_eq!(
            taken(run(super::nvs_core_str_upper_first::HELPER, &[s("ßen")]).expect("no failure")),
            "SSen"
        );
    }

    // covers: Core\Str::lower
    #[test]
    fn lower_applies_the_final_sigma_rule_exactly_as_std_does() {
        for subject in [
            "ΣΑΣ Σ",
            "ΟΔΟΣ.",
            "ΟΔΟΣ'Α",
            "Α\u{301}Σ\u{301}",
            "Σ",
            "1Σ",
            "ΑΣ\u{483}\u{483}Β",
            "ʰΣ",
            "Aʰ\u{345}Σ",
            "ǅΣ Σǅ",
            "İΣ ﬁΣ",
        ] {
            assert_eq!(
                taken(run(super::nvs_core_str_lower::HELPER, &[s(subject)]).expect("no failure")),
                subject.to_lowercase(),
                "{subject:?}"
            );
        }
    }

    #[test]
    fn the_sigma_contexts_fast_paths_agree_with_the_probe() {
        let fast = ('\0'..='\u{7f}').chain('\u{300}'..='\u{3ff}');
        for c in fast {
            assert_eq!(
                super::sigma_context(c),
                super::probed_sigma_context(c),
                "{c:?}"
            );
        }
    }

    // covers: Core\Str::fold
    #[test]
    fn fold_expands_the_way_the_table_says() {
        for subject in ["Straße", "ﬁΐ", "ΣΑΣ"] {
            assert_eq!(
                taken(run(super::nvs_core_str_fold::HELPER, &[s(subject)]).expect("no failure")),
                caseless::default_case_fold_str(subject),
            );
        }
    }

    // covers: Core\Str::lower, Core\Str::lowerFirst, Core\Str::upper, Core\Str::upperFirst
    #[test]
    fn case_conversion_uses_unicodes_mapping_not_a_byte_wise_one() {
        assert_eq!(
            taken(
                run(super::nvs_core_str_upper::HELPER, &[s("straße")]).expect("upper never fails")
            ),
            "STRASSE"
        );
        assert_eq!(
            taken(
                run(super::nvs_core_str_lower::HELPER, &[s("ÄRGER")]).expect("lower never fails")
            ),
            "ärger"
        );
        assert_eq!(
            taken(
                run(super::nvs_core_str_upper_first::HELPER, &[s("ärger")])
                    .expect("upperFirst never fails")
            ),
            "Ärger"
        );
        assert_eq!(
            taken(
                run(super::nvs_core_str_lower_first::HELPER, &[s("ÄRGER")])
                    .expect("lowerFirst never fails")
            ),
            "äRGER"
        );
    }

    #[test]
    fn case_conversion_of_the_empty_string_is_the_empty_string() {
        assert_eq!(
            taken(run(super::nvs_core_str_upper_first::HELPER, &[s("")]).expect("no failure")),
            ""
        );
    }

    #[test]
    fn the_predicates_answer_what_php_8_answers() {
        for (haystack, needle, contains, starts, ends) in [
            ("abcdef", "cd", true, false, false),
            ("abcdef", "abc", true, true, false),
            ("abcdef", "def", true, false, true),
            ("abcdef", "", true, true, true),
            ("abcdef", "zz", false, false, false),
        ] {
            let call_it = |f: nvs_runtime::Helper| {
                run(
                    f,
                    &[
                        s(haystack),
                        s(needle),
                        Value::bool(false),
                        Value::bool(false),
                    ],
                )
                .expect("a predicate never fails")
                .as_bool()
                .expect("a predicate returns a bool")
            };
            assert_eq!(
                call_it(super::nvs_core_str_contains::HELPER),
                contains,
                "{needle}"
            );
            assert_eq!(
                call_it(super::nvs_core_str_starts_with::HELPER),
                starts,
                "{needle}"
            );
            assert_eq!(
                call_it(super::nvs_core_str_ends_with::HELPER),
                ends,
                "{needle}"
            );
        }
    }

    // covers: Core\Str::join
    #[test]
    fn join_walks_the_array_in_insertion_order() {
        let mut parts = NvsArray::new();
        parts.set(NvsStr::new(b"0"), s("a"));
        parts.set(NvsStr::new(b"1"), s("b"));
        parts.set(NvsStr::new(b"2"), s("c"));
        assert_eq!(
            taken(
                run(
                    super::nvs_core_str_join::HELPER,
                    &[Value::array(parts), s("|")]
                )
                .expect("no failure")
            ),
            "a|b|c"
        );
    }

    /// `parts` answers text and holes taking turns, text first and last, with
    /// each doubled brace written once in the text and a hole's name as
    /// written. Text with no hole is one piece.
    // covers: Core\Str::parts
    #[test]
    fn parts_alternates_text_and_holes_and_writes_a_doubled_brace_once() {
        let pieces = |subject: &str| -> Vec<String> {
            let result = run(super::nvs_core_str_parts::HELPER, &[s(subject)])
                .expect("a valid string with holes never fails");
            #[expect(
                unsafe_code,
                reason = "the helper returned one fresh reference, which the \
                          handle takes over and releases on drop"
            )]
            let array =
                unsafe { NvsArray::from_raw(result.array_ptr().expect("parts returns an array")) };
            (0..array.count())
                .map(|at| {
                    let piece = array.value_at(at).expect("every position holds a value");
                    String::from_utf8(piece.as_str_bytes().expect("a string").to_vec())
                        .expect("every piece is UTF-8")
                })
                .collect()
        };
        assert_eq!(
            pieces("{total} > 1 AND {customer.name} = '{{x}}'"),
            ["", "total", " > 1 AND ", "customer.name", " = '{x}'"]
        );
        assert_eq!(pieces("{a}{b}"), ["", "a", "", "b", ""]);
        assert_eq!(pieces("no holes"), ["no holes"]);
        assert_eq!(pieces(""), [""]);
    }

    /// The pieces `split` produces, read back in order.
    fn split_at(subject: &str, separator: &str, limit: i64) -> Vec<String> {
        let result = run(
            super::nvs_core_str_split::HELPER,
            &[
                s(subject),
                s(separator),
                Value::int(limit),
                Value::bool(false),
                Value::bool(false),
            ],
        )
        .expect("a non-empty separator never fails");
        #[expect(
            unsafe_code,
            reason = "the helper returned one fresh reference, which the \
                      handle takes over and releases on drop"
        )]
        let array =
            unsafe { NvsArray::from_raw(result.array_ptr().expect("split returns an array")) };
        let mut out = Vec::new();
        let mut from = 0usize;
        while let Some(slot) = array.next_slot(from) {
            let piece = array.value_at(slot).expect("a live slot holds a value");
            out.push(
                String::from_utf8(
                    piece
                        .as_str_bytes()
                        .expect("every piece is a string")
                        .to_vec(),
                )
                .expect("every piece is UTF-8"),
            );
            from = slot + 1;
        }
        out
    }

    /// Every row verified against PHP 8.5's `explode`, whose third argument is
    /// this member's one option.
    #[test]
    fn split_matches_phps_explode_at_every_sign_of_the_limit() {
        assert_eq!(split_at("a b c", " ", i64::MAX), ["a", "b", "c"]);
        assert_eq!(split_at("a b c", " ", 2), ["a", "b c"]);
        // Zero means one piece, not none — PHP's own reading.
        assert_eq!(split_at("a b c", " ", 0), ["a b c"]);
        assert_eq!(split_at("a b c", " ", -1), ["a", "b"]);
        assert!(split_at("a b c", " ", -9).is_empty());
        // A separator that never occurs yields the subject, unsplit.
        assert_eq!(split_at("abc", "x", i64::MAX), ["abc"]);
        // An empty subject is one empty piece, not zero pieces.
        assert_eq!(split_at("", " ", i64::MAX), [""]);
    }

    /// An empty separator has no piece boundary to find, so it throws rather
    /// than quietly handing the subject back — PHP raises `ValueError` too.
    #[test]
    fn an_empty_split_separator_throws() {
        let status = run(
            super::nvs_core_str_split::HELPER,
            &[
                s("a b"),
                s(""),
                Value::int(9),
                Value::bool(false),
                Value::bool(false),
            ],
        )
        .expect_err("an empty separator is refused");
        assert_eq!(status, nvs_runtime::THROWN);
    }

    /// The three terminators, the interior empty line that survives and the
    /// trailing one that does not — [`super::line_pieces`]'s own contract.
    // covers: Core\Str::lines
    #[test]
    fn lines_end_on_any_of_the_three_terminators() {
        fn lines(subject: &str) -> Vec<&str> {
            super::line_pieces(subject.as_bytes())
                .map(|line| std::str::from_utf8(line).expect("a piece of valid text"))
                .collect()
        }
        assert_eq!(lines("a\nb"), ["a", "b"]);
        assert_eq!(lines("a\r\nb"), ["a", "b"]);
        assert_eq!(lines("a\rb"), ["a", "b"]);
        assert_eq!(lines("a\r\n\nb\r"), ["a", "", "b"]);
        // A trailing terminator ends the last line rather than opening one.
        assert_eq!(lines("a\n"), ["a"]);
        assert_eq!(lines("\n"), [""]);
        assert!(lines("").is_empty());
    }

    /// Splitting allocates nothing, so a text of line breaks alone costs only
    /// the lines a caller builds, which the request's ceiling counts and
    /// refuses in time.
    // covers: Core\Str::lines
    #[test]
    fn line_pieces_collect_no_list_of_their_own() {
        let subject = "a\n\r\n".repeat(1000);
        let before = nvs_runtime::budget::allocations();
        let count = super::line_pieces(subject.as_bytes()).count();
        assert_eq!(
            nvs_runtime::budget::allocations() - before,
            0,
            "splitting into lines allocated"
        );
        assert_eq!(count, 2000);
    }

    /// A text of line breaks alone would need sixteen times its length in
    /// entries, so `lines` refuses it before it builds the list rather than
    /// passing the ceiling and being reported after it returns.
    // covers: Core\Str::lines
    #[test]
    fn lines_refuses_a_list_past_the_memory_limit_before_building_it() {
        const LIMIT: usize = 64 << 10;
        // One line more than `LIMIT` holds in entries.
        const LINES: usize = LIMIT / std::mem::size_of::<Value>() + 1;
        let mut ctx = Ctx::new(OutputSink::Sink);
        ctx.set_memory_limit(LIMIT);
        let subject = s(&"\n".repeat(LINES));
        let result = call(super::nvs_core_str_lines::HELPER, &mut ctx, &[subject]);
        assert!(result.is_err(), "{LINES} lines fit under {LIMIT} bytes");
        assert!(
            ctx.memory_peak() < LIMIT,
            "the list was built past the limit before the refusal: {} bytes",
            ctx.memory_peak()
        );
        drop(ctx);
        #[expect(
            unsafe_code,
            reason = "this test owns the one reference it built for the \
                      subject, and the helper borrowed it"
        )]
        unsafe {
            drop(OwnedValue::from_raw(subject));
        }
    }

    /// `ﷺ` is three bytes that `Nfkd` writes as eighteen characters, so a
    /// text of it grows the buffer through many doublings. The result must
    /// equal a plain `collect`, and a text whose result does not fit under
    /// the memory limit is refused.
    // covers: Core\Str::normalize
    #[test]
    fn normalize_grows_its_buffer_to_the_whole_result_and_refuses_one_past_the_limit() {
        use unicode_normalization::UnicodeNormalization as _;
        // The buffer starts at the subject's length and the result is eleven
        // times that, so every subject length takes the same doublings.
        let small = 100;
        let limit: usize = 64 << 10;
        // Just enough copies that the result is larger than `limit`.
        let large = limit / "\u{fdfa}".nfkd().map(char::len_utf8).sum::<usize>() + 1;
        let subject = "\u{fdfa}".repeat(small);
        assert_eq!(
            taken(
                run(
                    super::nvs_core_str_normalize::HELPER,
                    &[s(&subject), Value::int(3)],
                )
                .expect("a small text fits")
            ),
            subject.nfkd().collect::<String>()
        );

        let mut ctx = Ctx::new(OutputSink::Sink);
        ctx.set_memory_limit(limit);
        let large = s(&"\u{fdfa}".repeat(large));
        let result = call(
            super::nvs_core_str_normalize::HELPER,
            &mut ctx,
            &[large, Value::int(3)],
        );
        assert!(
            result.is_err(),
            "a result larger than the limit fit under it"
        );
        drop(ctx);
        #[expect(
            unsafe_code,
            reason = "this test owns the one reference it built for the \
                      subject, and the helper borrowed it"
        )]
        unsafe {
            drop(OwnedValue::from_raw(large));
        }
    }

    /// `chunk` counts in [`crate::granularity::DEFAULT`], so a chunk boundary
    /// never lands inside a cluster — which is the whole reason `str_split`
    /// cannot be used on text.
    #[test]
    fn chunk_divides_by_cluster_and_never_inside_one() {
        let chunk = |subject: &str, size: u64| -> Vec<String> {
            let result = run(
                super::nvs_core_str_chunk::HELPER,
                &[s(subject), Value::uint(size)],
            )
            .expect("chunk answers an array");
            #[expect(
                unsafe_code,
                reason = "the helper returned one fresh reference, which the \
                          handle takes over and releases on drop"
            )]
            let array =
                unsafe { NvsArray::from_raw(result.array_ptr().expect("chunk returns an array")) };
            let mut out = Vec::new();
            let mut from = 0usize;
            while let Some(slot) = array.next_slot(from) {
                let piece = array.value_at(slot).expect("a live slot holds a value");
                out.push(
                    String::from_utf8(
                        piece
                            .as_str_bytes()
                            .expect("every chunk is a string")
                            .to_vec(),
                    )
                    .expect("every chunk is UTF-8"),
                );
                from = slot + 1;
            }
            out
        };
        assert_eq!(chunk("abcde", 2), ["ab", "cd", "e"]);
        assert_eq!(chunk("abc", 9), ["abc"]);
        assert!(chunk("", 2).is_empty());
        // Four bytes, one cluster: a byte-counted split would halve it.
        assert_eq!(chunk("é\u{0301}x", 1), ["é\u{0301}", "x"]);
    }

    /// The three trims share one option bag, so they can only differ in which
    /// end they strip. The default set is PHP's, and a written one replaces it
    /// rather than adding to it. A set is matched by character, so a
    /// multi-byte one is stripped whole and a long one is read once.
    // covers: Core\Str::trim
    // covers: Core\Str::trimStart
    // covers: Core\Str::trimEnd
    #[test]
    fn the_three_trims_strip_the_ends_they_name() {
        let php_default = " \t\n\r\0\u{0b}";
        let trim = |member, subject: &str, characters: &str| {
            taken(run(member, &[s(subject), s(characters)]).expect("trimming never fails"))
        };
        assert_eq!(
            trim(super::nvs_core_str_trim::HELPER, " \thi\n ", php_default),
            "hi"
        );
        assert_eq!(
            trim(
                super::nvs_core_str_trim_start::HELPER,
                "  hi  ",
                php_default
            ),
            "hi  "
        );
        assert_eq!(
            trim(super::nvs_core_str_trim_end::HELPER, "  hi  ", php_default),
            "  hi"
        );
        assert_eq!(trim(super::nvs_core_str_trim::HELPER, "xxhixx", "x"), "hi");
        // Only the characters named: a written set replaces the default.
        assert_eq!(
            trim(super::nvs_core_str_trim::HELPER, " xhix ", "x"),
            " xhix "
        );
        // `rule:core-api/shape-rules` R13: `a..z` is three characters, not a range.
        assert_eq!(trim(super::nvs_core_str_trim::HELPER, "abc", "a..z"), "bc");
        // Non-ASCII characters, repeated in the set, next to ASCII ones.
        assert_eq!(
            trim(super::nvs_core_str_trim::HELPER, "«·Größe·»", "»·«·"),
            "Größe"
        );
        assert_eq!(
            trim(
                super::nvs_core_str_trim_start::HELPER,
                "\u{1f600}\u{1f600}ok\u{1f600}",
                "\u{1f600}"
            ),
            "ok\u{1f600}"
        );
        assert_eq!(
            trim(
                super::nvs_core_str_trim_end::HELPER,
                "ok\u{a0}\u{a0}",
                "\u{a0}"
            ),
            "ok"
        );
        // A character absent from the set stops the trim, however long the set is.
        let long_set = format!("{}ö", "é".repeat(4096));
        assert_eq!(
            trim(super::nvs_core_str_trim::HELPER, "öüö", &long_set),
            "ü"
        );
        assert_eq!(trim(super::nvs_core_str_trim::HELPER, "", &long_set), "");
        assert_eq!(trim(super::nvs_core_str_trim::HELPER, "abc", ""), "abc");
    }

    /// `replace` with both options at their defaults, which is what a call
    /// site that writes no bag at all passes. Every row verified against PHP
    /// 8.5's `str_replace`.
    fn replaced(subject: &str, search: &str, replacement: &str) -> String {
        taken(
            run(
                super::nvs_core_str_replace::HELPER,
                &[
                    s(subject),
                    s(search),
                    s(replacement),
                    Value::bool(false),
                    Value::bool(false),
                    Value::uint(u64::MAX),
                ],
            )
            .expect("replace never fails"),
        )
    }

    // covers: Core\Str::replace
    #[test]
    fn replace_substitutes_every_occurrence_left_to_right() {
        assert_eq!(replaced("a-b-c", "-", "+"), "a+b+c");
        // The replacement is never rescanned, so this is "aa" and not "a".
        assert_eq!(replaced("aaa", "aa", "a"), "aa");
        assert_eq!(replaced("abc", "z", "y"), "abc");
        // An empty search replaces nothing rather than looping.
        assert_eq!(replaced("abc", "", "x"), "abc");
        assert_eq!(replaced("", "a", "b"), "");
    }

    /// A `$pairs` table of text values under the given needles.
    fn pairs(entries: &[(&str, &str)]) -> Value {
        let mut table = NvsArray::new();
        for (needle, replacement) in entries {
            table.set(NvsStr::new(needle.as_bytes()), s(replacement));
        }
        Value::array(table)
    }

    /// `replaceAll` is one left-to-right pass: the longest needle wins at each
    /// position, a replacement is never rescanned, and an empty needle is
    /// skipped. Under `ignoreCaseByLetter` a tie goes to the pair written first.
    // covers: Core\Str::replaceAll
    #[test]
    fn replace_all_takes_the_longest_needle_in_one_pass() {
        let replaced_all = |subject: &str, table: &[(&str, &str)], by_letter: bool| {
            taken(
                run(
                    super::nvs_core_str_replace_all::HELPER,
                    &[
                        s(subject),
                        pairs(table),
                        Value::bool(false),
                        Value::bool(by_letter),
                    ],
                )
                .expect("replaceAll never fails under no limit"),
            )
        };
        assert_eq!(replaced_all("ab", &[("a", "b"), ("b", "a")], false), "ba");
        assert_eq!(
            replaced_all("Hi all", &[("Hi", "Hello"), ("Hi a", "X")], false),
            "Xll"
        );
        assert_eq!(replaced_all("aaa", &[("aa", "a")], false), "aa");
        assert_eq!(replaced_all("abc", &[("", "x")], false), "abc");
        assert_eq!(replaced_all("abc", &[], false), "abc");
        assert_eq!(replaced_all("", &[("a", "b")], false), "");
        // Unmatched text on both sides of a match is kept, multi-byte included.
        assert_eq!(replaced_all("é-ö-ü", &[("-", "+")], false), "é+ö+ü");
        assert_eq!(
            replaced_all("ABC abc", &[("abc", "1"), ("ABC", "2")], true),
            "1 1"
        );
    }

    /// A table whose replacement is far longer than its needle stops at the
    /// memory limit while the result grows, not after it was built. The
    /// writer's refusal is latched for the next poll to report, so the call
    /// itself returns the prefix that fit.
    // covers: Core\Str::replaceAll
    #[test]
    fn replace_all_refuses_a_result_past_the_memory_limit_while_building_it() {
        const LIMIT: usize = 64 << 10;
        const PIECE: usize = 1024;
        let mut ctx = Ctx::new(OutputSink::Sink);
        ctx.set_memory_limit(LIMIT);
        // One replacement more than `LIMIT` holds.
        let args = [
            s(&"a".repeat(LIMIT / PIECE + 1)),
            pairs(&[("a", &"x".repeat(PIECE))]),
            Value::bool(false),
            Value::bool(false),
        ];
        let result = call(super::nvs_core_str_replace_all::HELPER, &mut ctx, &args);
        assert!(
            ctx.over_memory_limit(),
            "a result larger than the limit fit under it"
        );
        assert!(
            ctx.memory_peak() < LIMIT,
            "the result was built past the limit before the refusal: {} bytes",
            ctx.memory_peak()
        );
        if let Ok(prefix) = result {
            assert!(taken(prefix).len() < LIMIT);
        }
        drop(ctx);
        for arg in args {
            #[expect(
                unsafe_code,
                reason = "this test owns the one reference it built for each \
                          argument, and the helper borrowed it"
            )]
            unsafe {
                drop(OwnedValue::from_raw(arg));
            }
        }
    }

    /// Each table a member builds from its arguments asks the memory limit
    /// before it grows: the pairs of `replaceAll`, the mapped characters and
    /// the failure table of a search, and the values `format` reads.
    // covers: Core\Str::replaceAll, Core\Str::contains, Core\Str::lastIndexOf
    // covers: Core\Str::parts, Core\Str::fromCodePoints, Core\Str::format
    #[test]
    #[cfg_attr(miri, ignore = "it reads many megabytes")]
    fn a_table_of_a_search_stops_at_the_memory_limit() {
        let table = |entries: &mut dyn Iterator<Item = (String, OwnedValue)>| {
            let mut table = NvsArray::new();
            for (key, value) in entries {
                table.set(NvsStr::new(key.as_bytes()), value.into_raw());
            }
            OwnedValue::from(table)
        };
        let list = |count: usize, value: Value| {
            let mut list = NvsArray::new();
            for _ in 0..count {
                list.append(value);
            }
            OwnedValue::from(list)
        };
        let (no, yes) = (Value::bool(false), Value::bool(true));
        let short = OwnedValue::text("zz");
        let long = OwnedValue::text(&"a".repeat(512 << 10));
        let marked = OwnedValue::text(&format!("{}\u{301}", "a".repeat(512 << 10)));
        let plain = OwnedValue::text(&"a".repeat(4 << 20));
        let shared = table(&mut (0..64).map(|n| (format!("k{n}"), long.clone())));
        let many = table(&mut (0..1 << 16).map(|n| (format!("k{n}"), OwnedValue::text("x"))));
        let wide = table(&mut std::iter::once((
            "ΐ".repeat(1 << 18),
            OwnedValue::text("x"),
        )));
        let points = list(1 << 19, Value::uint(0x1_F600));
        let arguments = list(1 << 18, Value::uint(1));
        let (z, a) = (short.get(), long.get());
        let replace_all = super::nvs_core_str_replace_all::HELPER;
        let contains = super::nvs_core_str_contains::HELPER;
        let cases: [(&str, nvs_runtime::Helper, &[Value]); 9] = [
            ("shared text", replace_all, &[z, shared.get(), no, no]),
            ("many pairs", replace_all, &[z, many.get(), no, no]),
            ("wide key", replace_all, &[z, wide.get(), yes, no]),
            ("contains without case", contains, &[z, a, yes, no]),
            (
                "contains in a cluster",
                contains,
                &[marked.get(), a, no, no],
            ),
            (
                "lastIndexOf",
                super::nvs_core_str_last_index_of::HELPER,
                &[z, a, Value::int(i64::MAX), yes, no],
            ),
            ("parts", super::nvs_core_str_parts::HELPER, &[plain.get()]),
            (
                "fromCodePoints",
                super::nvs_core_str_from_code_points::HELPER,
                &[points.get()],
            ),
            (
                "format",
                super::nvs_core_str_format::HELPER,
                &[z, arguments.get()],
            ),
        ];
        let past = cases.map(|(name, helper, args)| (name, most_past_the_limit(helper, args)));
        assert!(
            past.iter().all(|(_, most)| *most < 256 << 10),
            "bytes past the limit: {past:?}"
        );
    }

    /// A result longer than its subject grows while it is written. Each growth
    /// asks for the whole new block, because the old one is there until the
    /// text has moved.
    // covers: Core\Str::upper, Core\Str::wrap
    #[test]
    #[cfg_attr(miri, ignore = "it writes many megabytes")]
    fn a_result_that_grows_stops_at_the_memory_limit() {
        let marked = OwnedValue::text(&"\u{390}".repeat(3 << 20));
        let word = OwnedValue::text(&"a".repeat(1 << 20));
        let line = OwnedValue::text(&"-".repeat(64));
        let cases: [(&str, nvs_runtime::Helper, &[Value]); 2] = [
            ("upper", super::nvs_core_str_upper::HELPER, &[marked.get()]),
            (
                "wrap",
                super::nvs_core_str_wrap::HELPER,
                &[word.get(), Value::uint(1), line.get(), Value::bool(true)],
            ),
        ];
        let past = cases.map(|(name, helper, args)| (name, most_past_the_limit(helper, args)));
        assert!(
            past.iter().all(|(_, most)| *most < 256 << 10),
            "bytes past the limit: {past:?}"
        );
    }

    /// `replaceRange` puts its replacement where `slice` reads its window: an
    /// empty replacement removes exactly that window, an empty window inserts,
    /// and every position counts graphemes, so a letter with a combining accent
    /// is replaced whole.
    // covers: Core\Str::replaceRange
    #[test]
    fn replace_range_writes_the_replacement_into_slices_window() {
        let length = |n: Option<i64>| n.map_or_else(Value::null, Value::int);
        let replaced_range = |subject: &str, offset: i64, n: Option<i64>, replacement: &str| {
            taken(
                run(
                    super::nvs_core_str_replace_range::HELPER,
                    &[s(subject), Value::int(offset), length(n), s(replacement)],
                )
                .expect("replaceRange never fails under no limit"),
            )
        };
        assert_eq!(replaced_range("Hello", 1, Some(3), "EL"), "HELo");
        assert_eq!(replaced_range("Hello", -2, None, "p!"), "Help!");
        assert_eq!(replaced_range("Hello", 1, Some(-1), ""), "Ho");
        assert_eq!(replaced_range("Hello", 5, Some(0), "!"), "Hello!");
        assert_eq!(replaced_range("Hello", 9, Some(3), "!"), "Hello!");
        assert_eq!(replaced_range("Hello", -99, Some(0), ">"), ">Hello");
        assert_eq!(replaced_range("Hello", 2, Some(-9), "-"), "He-llo");
        assert_eq!(replaced_range("", 0, None, "x"), "x");
        assert_eq!(replaced_range("cafe\u{301}!", 3, Some(1), "é"), "café!");

        // The removed window is the one `slice` returns, for both signs of both.
        for (offset, n) in [(1, Some(2)), (-3, Some(2)), (2, Some(-1)), (-4, None)] {
            let sliced = taken(
                run(
                    super::nvs_core_str_slice::HELPER,
                    &[s("naïve café"), Value::int(offset), length(n)],
                )
                .expect("slice never fails"),
            );
            let kept = replaced_range("naïve café", offset, n, "");
            // "naïve café" is ten characters, so this is where the window began.
            let start = if offset < 0 { 10 + offset } else { offset };
            let rebuilt = replaced_range(&kept, start, Some(0), &sliced);
            assert_eq!(rebuilt, "naïve café", "offset {offset}, length {n:?}");
        }
    }

    /// `reverse` turns the graphemes around, never the bytes or the code
    /// points, so an accent, a skin tone and a flag each stay whole; reversing
    /// twice gives the subject back.
    // covers: Core\Str::reverse
    #[test]
    fn reverse_keeps_each_grapheme_whole() {
        let reversed = |subject: &str| {
            taken(
                run(super::nvs_core_str_reverse::HELPER, &[s(subject)])
                    .expect("reverse never fails"),
            )
        };
        assert_eq!(reversed("abc"), "cba");
        assert_eq!(reversed(""), "");
        assert_eq!(reversed("cafe\u{301}"), "e\u{301}fac");
        assert_eq!(reversed("a👍🏽b🇩🇪"), "🇩🇪b👍🏽a");
        assert_eq!(reversed("x\r\ny"), "y\r\nx");
        for subject in ["plain", "naïve café", "👨‍👩‍👧 and 🇫🇷"] {
            assert_eq!(reversed(&reversed(subject)), subject);
        }
    }

    /// `split` keeps all three of `explode`'s limits: a positive one leaves the
    /// remainder in the last piece, zero is one piece, and a negative one drops
    /// that many from the end, down to none. Every negative limit agrees with
    /// the unlimited split cut short, and an empty separator throws.
    // covers: Core\Str::split
    #[test]
    fn split_keeps_explodes_three_limits() {
        let split = |subject: &str, separator: &str, limit: i64| -> Vec<String> {
            let result = run(
                super::nvs_core_str_split::HELPER,
                &[
                    s(subject),
                    s(separator),
                    Value::int(limit),
                    Value::bool(false),
                    Value::bool(false),
                ],
            )
            .expect("split answers an array");
            #[expect(
                unsafe_code,
                reason = "the helper returned one fresh reference, which the \
                          handle takes over and releases on drop"
            )]
            let array =
                unsafe { NvsArray::from_raw(result.array_ptr().expect("split returns an array")) };
            let mut out = Vec::new();
            let mut from = 0usize;
            while let Some(slot) = array.next_slot(from) {
                let piece = array.value_at(slot).expect("a live slot holds a value");
                out.push(
                    String::from_utf8(
                        piece
                            .as_str_bytes()
                            .expect("every piece is a string")
                            .to_vec(),
                    )
                    .expect("every piece is UTF-8"),
                );
                from = slot + 1;
            }
            out
        };
        let all = i64::MAX;
        assert_eq!(split("a,b,,c", ",", all), ["a", "b", "", "c"]);
        assert_eq!(split("", ",", all), [""]);
        assert_eq!(split(",", ",", all), ["", ""]);
        assert_eq!(split("a::b::c", "::", all), ["a", "b", "c"]);
        assert_eq!(split("aXbxc", "x", all), ["aXb", "c"]);
        assert_eq!(split("a,b,c", ",", 2), ["a", "b,c"]);
        assert_eq!(split("a,b,c", ",", 1), ["a,b,c"]);
        assert_eq!(split("a,b,c", ",", 0), ["a,b,c"]);
        assert_eq!(split("a,b,c", ",", -1), ["a", "b"]);
        assert_eq!(split("a,b,c", ",", -3), Vec::<String>::new());
        assert_eq!(split("a,b,c", ",", i64::MIN), Vec::<String>::new());
        // Overlapping separators are found left to right, the way `matches` counts them.
        assert_eq!(split("aaaaa", "aa", all), ["", "", "a"]);
        assert_eq!(split("aaaaa", "aa", -1), ["", ""]);

        for subject in ["", "one", "a,b", ",a,,b,", "é,👍🏽,,🇩🇪"] {
            let whole = split(subject, ",", all);
            for dropped in 1..=6_usize {
                let limit = -i64::try_from(dropped).expect("a small count");
                let expected = &whole[..whole.len().saturating_sub(dropped)];
                assert_eq!(split(subject, ",", limit), expected, "{subject:?}, {limit}");
            }
        }

        assert!(
            run(
                super::nvs_core_str_split::HELPER,
                &[
                    s("abc"),
                    s(""),
                    Value::int(all),
                    Value::bool(false),
                    Value::bool(false)
                ]
            )
            .is_err()
        );
    }

    /// A subject of separators alone is refused before its list is built: the
    /// entries cost sixteen times the subject, and the request's peak never
    /// passes the limit on the way to the refusal.
    // covers: Core\Str::split
    #[test]
    fn split_refuses_a_list_past_the_memory_limit_before_building_it() {
        let limit: usize = 16 << 10;
        // One separator more than `limit` holds in entries.
        let separators = limit / std::mem::size_of::<Value>() + 1;
        let mut ctx = Ctx::new(OutputSink::Sink);
        ctx.set_memory_limit(limit);
        let args = [
            s(&",".repeat(separators)),
            s(","),
            Value::int(i64::MAX),
            Value::bool(false),
            Value::bool(false),
        ];
        let result = call(super::nvs_core_str_split::HELPER, &mut ctx, &args);
        assert!(
            result.is_err(),
            "entries larger than the limit fit under it"
        );
        assert!(
            ctx.memory_peak() < limit,
            "the list was built past the limit before the refusal: {} bytes",
            ctx.memory_peak()
        );
        drop(ctx);
        for arg in args {
            #[expect(
                unsafe_code,
                reason = "this test owns the one reference it built for each \
                          argument, and the helper borrowed it"
            )]
            unsafe {
                drop(OwnedValue::from_raw(arg));
            }
        }
    }

    /// `slice` reads its window in graphemes under both signs of both
    /// arguments, clamps a window past either end to what is there, and a
    /// window read from its start agrees with the one counted over the whole
    /// subject — flags and combining accents included.
    // covers: Core\Str::slice
    #[test]
    fn slice_reads_a_grapheme_window_under_both_signs() {
        let sliced = |subject: &str, offset: i64, n: Option<i64>| {
            let length = n.map_or_else(Value::null, Value::int);
            taken(
                run(
                    super::nvs_core_str_slice::HELPER,
                    &[s(subject), Value::int(offset), length],
                )
                .expect("slice never fails under no limit"),
            )
        };
        assert_eq!(sliced("Hello, World!", 7, None), "World!");
        assert_eq!(sliced("Hello, World!", 0, Some(5)), "Hello");
        assert_eq!(sliced("Hello, World!", -6, Some(5)), "World");
        assert_eq!(sliced("Hello", 1, Some(-1)), "ell");
        assert_eq!(sliced("Hello", 3, Some(-3)), "");
        assert_eq!(sliced("Hello", 9, None), "");
        assert_eq!(sliced("Hello", -99, Some(2)), "He");
        assert_eq!(sliced("Hello", 2, Some(i64::MAX)), "llo");
        assert_eq!(sliced("Hello", i64::MIN, Some(i64::MIN)), "");
        assert_eq!(sliced("", 0, None), "");
        assert_eq!(sliced("cafe\u{301}!", 3, Some(1)), "e\u{301}");
        assert_eq!(sliced("🇩🇪🇫🇷🇮🇹", 1, Some(1)), "🇫🇷");

        // Every window of a mixed subject is its characters `offset..offset + n`.
        let subject = "a🇩🇪é\u{301}👨‍👩‍👧 x";
        let units: Vec<&str> =
            unicode_segmentation::UnicodeSegmentation::graphemes(subject, true).collect();
        for offset in 0..=units.len() {
            for n in 0..=units.len() - offset {
                let want = units[offset..offset + n].concat();
                let (at, count) = (i64::try_from(offset).unwrap(), i64::try_from(n).unwrap());
                assert_eq!(
                    sliced(subject, at, Some(count)),
                    want,
                    "offset {offset}, length {n}"
                );
            }
        }
    }

    /// `after` answers the slice past the first occurrence, or past the last
    /// under `{ last: true }`, with the needle left out; absence is `null` and a
    /// needle at the very end is the empty string, so the two stay apart.
    // covers: Core\Str::after
    #[test]
    fn after_cuts_past_the_first_or_last_needle_and_answers_null_when_absent() {
        let after = |subject: &str, needle: &str, last: bool| -> Option<String> {
            let result = run(
                super::nvs_core_str_after::HELPER,
                &[
                    s(subject),
                    s(needle),
                    Value::bool(last),
                    Value::bool(false),
                    Value::bool(false),
                ],
            )
            .expect("after never fails");
            match result.tag() {
                Some(nvs_runtime::Tag::Null) => None,
                _ => Some(taken(result)),
            }
        };
        assert_eq!(after("key=a=b", "=", false).as_deref(), Some("a=b"));
        assert_eq!(after("key=a=b", "=", true).as_deref(), Some("b"));
        assert_eq!(after("key=", "=", false).as_deref(), Some(""));
        assert_eq!(after("key", "=", false), None);
        assert_eq!(after("key", "=", true), None);
        // Case-sensitive without a case option.
        assert_eq!(after("Name: x", "name", false), None);
        // A needle longer than the subject is absent, not an error.
        assert_eq!(after("ab", "abc", true), None);
        // Multi-byte text is cut on the needle's own bytes.
        assert_eq!(after("größe: 5", "ß", false).as_deref(), Some("e: 5"));
    }

    /// `afterPrefix` and `beforeSuffix` return the rest at a whole-grapheme
    /// match at their end, and `null` otherwise: no match, a needle longer
    /// than the subject, and a needle that ends or starts inside a grapheme.
    /// The empty needle gives the subject, the whole subject gives `""`.
    /// Taint is the checker's, so a tainted subject is the conformance case's.
    // covers: Core\Str::afterPrefix
    // covers: Core\Str::beforeSuffix
    #[test]
    fn after_prefix_and_before_suffix_cut_one_end_or_return_null() {
        type Member = nvs_runtime::Helper;
        let cut = |helper: Member, subject: &str, needle: &str| -> Option<String> {
            let result = run(
                helper,
                &[
                    s(subject),
                    s(needle),
                    Value::bool(false),
                    Value::bool(false),
                ],
            )
            .expect("the cut never fails");
            match result.tag() {
                Some(nvs_runtime::Tag::Null) => None,
                _ => Some(taken(result)),
            }
        };
        let prefix = |subject: &str, needle: &str| -> Option<String> {
            cut(super::nvs_core_str_after_prefix::HELPER, subject, needle)
        };
        let suffix = |subject: &str, needle: &str| -> Option<String> {
            cut(super::nvs_core_str_before_suffix::HELPER, subject, needle)
        };
        assert_eq!(
            prefix("openingHours-12", "openingHours-").as_deref(),
            Some("12")
        );
        assert_eq!(suffix("report.csv", ".csv").as_deref(), Some("report"));
        assert_eq!(prefix("report.csv", "csv"), None);
        assert_eq!(suffix("report.csv", "report"), None);
        assert_eq!(prefix("ab", "abc"), None);
        assert_eq!(suffix("ab", "zab"), None);
        assert_eq!(prefix("Name", "name"), None);
        assert_eq!(prefix("abc", "").as_deref(), Some("abc"));
        assert_eq!(suffix("abc", "").as_deref(), Some("abc"));
        assert_eq!(prefix("", "").as_deref(), Some(""));
        assert_eq!(prefix("abc", "abc").as_deref(), Some(""));
        assert_eq!(suffix("abc", "abc").as_deref(), Some(""));
        // A prefix that ends inside a grapheme is no match: the mark belongs to `e`.
        assert_eq!(prefix("e\u{301}x", "e"), None);
        assert_eq!(prefix("e\u{301}x", "e\u{301}").as_deref(), Some("x"));
        assert_eq!(prefix("\r\nx", "\r"), None);
        // A suffix that starts inside a grapheme is no match either.
        assert_eq!(suffix("cafe\u{301}", "\u{301}"), None);
        assert_eq!(suffix("cafe\u{301}", "e\u{301}").as_deref(), Some("caf"));
        assert_eq!(suffix("\u{1f1e6}\u{1f1f9}", "\u{1f1f9}"), None);
        assert_eq!(suffix("x\r\n", "\n"), None);
        assert_eq!(suffix("größe", "ße").as_deref(), Some("grö"));
    }

    /// `at` answers one grapheme, counting from the end for a negative index,
    /// and throws for an index that addresses nothing — the far ends of `i64`
    /// included, which must not overflow on the way to the refusal.
    // covers: Core\Str::at
    #[test]
    fn at_answers_one_grapheme_from_either_end_and_throws_past_the_length() {
        let at = |subject: &str, index: i64| -> Option<String> {
            run(
                super::nvs_core_str_at::HELPER,
                &[s(subject), Value::int(index)],
            )
            .ok()
            .map(taken)
        };
        assert_eq!(at("Zürich", 0).as_deref(), Some("Z"));
        assert_eq!(at("Zürich", 1).as_deref(), Some("ü"));
        assert_eq!(at("Zürich", -1).as_deref(), Some("h"));
        assert_eq!(at("Zürich", -6).as_deref(), Some("Z"));
        // A letter with a combining accent is one character, not two.
        assert_eq!(at("cafe\u{301}!", 3).as_deref(), Some("e\u{301}"));
        assert_eq!(at("cafe\u{301}!", 4).as_deref(), Some("!"));
        assert_eq!(at("abc", 3), None);
        assert_eq!(at("abc", -4), None);
        assert_eq!(at("", 0), None);
        assert_eq!(at("", -1), None);
        assert_eq!(at("abc", i64::MAX), None);
        assert_eq!(at("abc", i64::MIN), None);
    }

    /// `contains`, `startsWith` and `endsWith` are case-sensitive, an empty
    /// needle is found in every string, the empty one included, a needle
    /// longer than the subject is absent, and a prefix that is the first code
    /// point of a joined emoji does not match.
    // covers: Core\Str::contains
    // covers: Core\Str::startsWith
    // covers: Core\Str::endsWith
    #[test]
    fn contains_starts_with_and_ends_with_are_case_sensitive_and_find_the_empty_needle() {
        let ask = |member: nvs_runtime::Helper, subject: &str, needle: &str| {
            run(
                member,
                &[
                    s(subject),
                    s(needle),
                    Value::bool(false),
                    Value::bool(false),
                ],
            )
            .expect("contains, startsWith and endsWith never fail")
            .as_bool()
            .expect("the member returned a bool")
        };
        let contains = super::nvs_core_str_contains::HELPER;
        let starts_with = super::nvs_core_str_starts_with::HELPER;
        let ends_with = super::nvs_core_str_ends_with::HELPER;
        assert!(ask(starts_with, "https://example.com", "https://"));
        assert!(!ask(starts_with, "https://example.com", "HTTPS://"));
        assert!(!ask(starts_with, "draft-report.pdf", "report"));
        assert!(ask(starts_with, "", ""));
        assert!(ask(starts_with, "abc", ""));
        assert!(!ask(starts_with, "a", "abc"));
        assert!(!ask(starts_with, "", "a"));
        assert!(ask(starts_with, "Größe", "Grö"));
        assert!(!ask(starts_with, "\u{1f469}\u{200d}\u{1f4bb}", "\u{1f469}"));
        assert!(ask(contains, "order #1042", "#10"));
        assert!(!ask(contains, "order #1042", "Order"));
        assert!(ask(contains, "", ""));
        assert!(ask(contains, "abc", ""));
        assert!(!ask(contains, "ab", "abc"));
        assert!(ask(contains, "Größe", "öß"));
        assert!(ask(ends_with, "report.PDF", ".PDF"));
        assert!(!ask(ends_with, "report.PDF", ".pdf"));
        assert!(!ask(ends_with, "report.pdf.exe", ".pdf"));
        assert!(ask(ends_with, "", ""));
        assert!(ask(ends_with, "abc", ""));
        assert!(!ask(ends_with, "c", "abc"));
    }

    /// `rule:core-classes/ignore-case-folds-and-by-letter-lowercases` over the
    /// nine members that search text: `ignoreCase` matches `ß` with `SS` and
    /// `ignoreCaseByLetter` does not, a match never takes half of `ß`, a cut
    /// is where the match ends in the subject, and both options at once throw.
    // covers: Core\Str::contains, Core\Str::startsWith, Core\Str::endsWith, Core\Str::countOf, Core\Str::before, Core\Str::after, Core\Str::afterPrefix, Core\Str::beforeSuffix, Core\Str::split
    #[test]
    fn every_search_member_takes_both_case_options() {
        let fold = [Value::bool(true), Value::bool(false)];
        let letter = [Value::bool(false), Value::bool(true)];
        let both = [Value::bool(true), Value::bool(true)];
        let with = |subject: &str, needle: &str, case: &[Value; 2]| {
            vec![s(subject), s(needle), case[0], case[1]]
        };
        let ask = |member: nvs_runtime::Helper, args: Vec<Value>| {
            run(member, &args)
                .expect("a valid case option never fails")
                .as_bool()
                .expect("the member returned a bool")
        };
        let contains = super::nvs_core_str_contains::HELPER;
        let starts_with = super::nvs_core_str_starts_with::HELPER;
        let ends_with = super::nvs_core_str_ends_with::HELPER;
        assert!(ask(contains, with("Die STRASSE", "straße", &fold)));
        assert!(!ask(contains, with("Die STRASSE", "straße", &letter)));
        assert!(ask(contains, with("Die STRAẞE", "straße", &letter)));
        assert!(!ask(contains, with("Maß", "s", &fold)));
        assert!(ask(starts_with, with("Straße 1", "STRASSE", &fold)));
        assert!(!ask(starts_with, with("Straße 1", "STRAS", &fold)));
        assert!(ask(starts_with, with("HTTPS://x", "https://", &letter)));
        assert!(!ask(starts_with, with("e\u{301}x", "E", &fold)));
        assert!(ask(ends_with, with("die Straße", "STRASSE", &fold)));
        assert!(!ask(ends_with, with("die Straße", "SSE", &letter)));
        assert!(ask(ends_with, with("report.PDF", ".pdf", &letter)));
        assert!(ask(ends_with, with("ab", "", &fold)));
        assert!(run(contains, &with("a", "a", &both)).is_err());
        assert!(run(starts_with, &with("a", "a", &both)).is_err());

        let count = run(
            super::nvs_core_str_count_of::HELPER,
            &with("ß, SS, ss, s", "ss", &fold),
        )
        .expect("a non-empty needle never fails");
        assert_eq!(count.as_uint(), Some(3));

        let cut = |member: nvs_runtime::Helper, args: &[Value]| -> Option<String> {
            let result = run(member, args).expect("the cut never fails");
            match result.tag() {
                Some(nvs_runtime::Tag::Null) => None,
                _ => Some(taken(result)),
            }
        };
        let around = |subject: &str, needle: &str, last: bool| {
            [s(subject), s(needle), Value::bool(last), fold[0], fold[1]]
        };
        let after = super::nvs_core_str_after::HELPER;
        let before = super::nvs_core_str_before::HELPER;
        assert_eq!(
            cut(after, &around("aßbSSc", "SS", true)).as_deref(),
            Some("c")
        );
        assert_eq!(
            cut(after, &around("aßbSSc", "SS", false)).as_deref(),
            Some("bSSc")
        );
        assert_eq!(
            cut(before, &around("aßbSSc", "ss", true)).as_deref(),
            Some("aßb")
        );
        assert_eq!(
            cut(
                super::nvs_core_str_after_prefix::HELPER,
                &with("STRASSE-1", "straße", &fold)
            )
            .as_deref(),
            Some("-1")
        );
        assert_eq!(
            cut(
                super::nvs_core_str_before_suffix::HELPER,
                &with("1-Straße", "STRASSE", &fold)
            )
            .as_deref(),
            Some("1-")
        );
        assert_eq!(
            cut(
                super::nvs_core_str_after_prefix::HELPER,
                &with("Straße", "STRASSE", &letter)
            ),
            None
        );

        let split = run(
            super::nvs_core_str_split::HELPER,
            &[s("aXbxc"), s("x"), Value::int(i64::MAX), fold[0], fold[1]],
        )
        .expect("a non-empty separator never fails");
        #[expect(
            unsafe_code,
            reason = "the helper returned one fresh reference, which the \
                      handle takes over and releases on drop"
        )]
        let split =
            unsafe { NvsArray::from_raw(split.array_ptr().expect("split returns an array")) };
        assert_eq!(split.count(), 3);
    }

    /// `countOf` counts non-overlapping, case-sensitive byte matches, answers
    /// `0` for absence and for a needle longer than the subject, and throws
    /// for an empty needle.
    // covers: Core\Str::countOf
    #[test]
    fn count_of_counts_matches_that_do_not_overlap_and_refuses_an_empty_needle() {
        let count = |subject: &str, needle: &str| {
            run(
                super::nvs_core_str_count_of::HELPER,
                &[
                    s(subject),
                    s(needle),
                    Value::bool(false),
                    Value::bool(false),
                ],
            )
            .expect("a non-empty needle never fails")
            .as_uint()
            .expect("the member returned a uint")
        };
        assert_eq!(count("a,b,,c", ","), 3);
        assert_eq!(count("aaa", "aa"), 1);
        assert_eq!(count("aaaa", "aa"), 2);
        assert_eq!(count("Error error ERROR", "error"), 1);
        assert_eq!(count("abc", "z"), 0);
        assert_eq!(count("", "a"), 0);
        assert_eq!(count("ab", "abc"), 0);
        assert_eq!(count("Größe größer", "öß"), 2);
        assert!(
            run(
                super::nvs_core_str_count_of::HELPER,
                &[s("abc"), s(""), Value::bool(false), Value::bool(false)]
            )
            .is_err()
        );
        assert!(
            run(
                super::nvs_core_str_count_of::HELPER,
                &[s(""), s(""), Value::bool(false), Value::bool(false)]
            )
            .is_err()
        );
    }

    /// `before` is `after`'s mirror over the same `cut_at`: the slice up to the
    /// first occurrence, or up to the last under `{ last: true }`, and `null`
    /// for absence while a needle at the very start answers the empty string.
    // covers: Core\Str::before
    #[test]
    fn before_cuts_up_to_the_first_or_last_needle_and_answers_null_when_absent() {
        let before = |subject: &str, needle: &str, last: bool| -> Option<String> {
            let result = run(
                super::nvs_core_str_before::HELPER,
                &[
                    s(subject),
                    s(needle),
                    Value::bool(last),
                    Value::bool(false),
                    Value::bool(false),
                ],
            )
            .expect("before never fails");
            match result.tag() {
                Some(nvs_runtime::Tag::Null) => None,
                _ => Some(taken(result)),
            }
        };
        assert_eq!(before("a.b.c", ".", false).as_deref(), Some("a"));
        assert_eq!(before("a.b.c", ".", true).as_deref(), Some("a.b"));
        assert_eq!(before(".hidden", ".", false).as_deref(), Some(""));
        assert_eq!(before("abc", ".", false), None);
        assert_eq!(before("abc", ".", true), None);
        assert_eq!(before("Key: x", "key", false), None);
        assert_eq!(before("größe: 5", "ß", true).as_deref(), Some("grö"));
        // Overlapping occurrences are all walked, so the last "aa" starts at 2.
        assert_eq!(before("aaaa", "aa", true).as_deref(), Some("aa"));
    }

    /// The `ignoreCase` option is what makes this member subsume
    /// `str_ireplace` as well, and the match's byte length comes out of the
    /// subject — the whole reason `find_from` returns one.
    #[test]
    fn replace_is_case_insensitive_only_when_the_option_says_so() {
        let run_ci = |ci: bool| {
            taken(
                run(
                    super::nvs_core_str_replace::HELPER,
                    &[
                        s("Hello HELLO hello"),
                        s("hello"),
                        s("hi"),
                        Value::bool(ci),
                        Value::bool(false),
                        Value::uint(u64::MAX),
                    ],
                )
                .expect("replace never fails"),
            )
        };
        assert_eq!(run_ci(false), "Hello HELLO hi");
        assert_eq!(run_ci(true), "hi hi hi");
    }

    /// `limit` counts replacements, and `0` means none — the consequence of
    /// spelling "every occurrence" as `uint`'s maximum rather than as a
    /// sentinel zero.
    #[test]
    fn replace_stops_after_the_limit_and_does_nothing_at_zero() {
        let capped = |limit: u64| {
            taken(
                run(
                    super::nvs_core_str_replace::HELPER,
                    &[
                        s("a-b-c-d"),
                        s("-"),
                        s("+"),
                        Value::bool(false),
                        Value::bool(false),
                        Value::uint(limit),
                    ],
                )
                .expect("replace never fails"),
            )
        };
        assert_eq!(capped(0), "a-b-c-d");
        assert_eq!(capped(1), "a+b-c-d");
        assert_eq!(capped(2), "a+b+c-d");
        assert_eq!(capped(99), "a+b+c+d");
    }

    /// The separator lands between elements even when one of them is empty —
    /// the case a "have I written anything yet" flag would get wrong.
    // covers: Core\Str::join
    #[test]
    fn join_separates_an_empty_leading_element_too() {
        let mut parts = NvsArray::new();
        parts.set(NvsStr::new(b"0"), s(""));
        parts.set(NvsStr::new(b"1"), s("b"));
        assert_eq!(
            taken(
                run(
                    super::nvs_core_str_join::HELPER,
                    &[Value::array(parts), s("-")]
                )
                .expect("no failure")
            ),
            "-b"
        );
    }

    // covers: Core\Str::join
    #[test]
    fn joining_nothing_is_the_empty_string() {
        assert_eq!(
            taken(
                run(
                    super::nvs_core_str_join::HELPER,
                    &[Value::array(NvsArray::new()), s(",")]
                )
                .expect("no failure")
            ),
            ""
        );
    }

    /// Every row verified against PHP 8.5's own `str_pad`.
    // covers: Core\Str::padStart, Core\Str::padEnd
    #[test]
    fn padding_matches_php_including_the_truncated_run() {
        for (subject, length, padding, start, end) in [
            ("7", 3u64, "0", "007", "700"),
            ("abc", 2, "0", "abc", "abc"),
            ("ab", 7, "xyz", "xyzxyab", "abxyzxy"),
        ] {
            assert_eq!(
                taken(
                    run(
                        super::nvs_core_str_pad_start::HELPER,
                        &[s(subject), Value::uint(length), s(padding)]
                    )
                    .expect("no failure")
                ),
                start
            );
            assert_eq!(
                taken(
                    run(
                        super::nvs_core_str_pad_end::HELPER,
                        &[s(subject), Value::uint(length), s(padding)]
                    )
                    .expect("no failure")
                ),
                end
            );
        }
    }

    #[test]
    fn padding_with_an_empty_run_throws_rather_than_looping() {
        let status = run(
            super::nvs_core_str_pad_start::HELPER,
            &[s("ab"), Value::uint(5), s("")],
        )
        .expect_err("an empty padding can never reach the length");
        assert_eq!(status, nvs_runtime::THROWN);
    }

    // covers: Core\Str::repeat
    #[test]
    fn repeating_zero_times_is_the_empty_string() {
        assert_eq!(
            taken(
                run(
                    super::nvs_core_str_repeat::HELPER,
                    &[s("ab"), Value::uint(0)]
                )
                .expect("no failure")
            ),
            ""
        );
        assert_eq!(
            taken(
                run(
                    super::nvs_core_str_repeat::HELPER,
                    &[s("ab"), Value::uint(3)]
                )
                .expect("no failure")
            ),
            "ababab"
        );
    }

    /// A repetition too large to allocate is a throw, not the panic
    /// `str::repeat` would raise — contained either way, but only one of the
    /// two is something a program can catch.
    #[test]
    fn an_unrepresentable_repetition_throws() {
        let status = run(
            super::nvs_core_str_repeat::HELPER,
            &[s("ab"), Value::uint(u64::MAX)],
        )
        .expect_err("no string that long can exist");
        assert_eq!(status, nvs_runtime::THROWN);
    }

    #[test]
    fn a_non_string_argument_is_a_contained_fault() {
        let status = run(super::nvs_core_str_upper::HELPER, &[Value::int(7)])
            .expect_err("an int is not a string");
        assert_eq!(status, nvs_runtime::FATAL);
    }

    /// Only `""` is empty: a space, `"0"` and a zero-width character each
    /// count as one character.
    // covers: Core\Str::isEmpty
    #[test]
    fn is_empty_is_true_for_the_empty_string_alone() {
        let empty = |text: &str| {
            run(super::nvs_core_str_is_empty::HELPER, &[s(text)])
                .expect("no failure")
                .as_bool()
        };
        assert_eq!(empty(""), Some(true));
        for text in ["a", " ", "0", "\0", "\u{200B}", "\u{301}"] {
            assert_eq!(empty(text), Some(false), "{text:?} is not empty");
        }
    }

    /// `length` counts characters, which is the answer PHP needs two functions
    /// and a correct `mb_internal_encoding` to reach — and does not reach for
    /// the last row at all, since `strlen` says 25 and `mb_strlen` says 5.
    // covers: Core\Str::length
    #[test]
    fn length_counts_characters_not_bytes_or_code_points() {
        for (subject, want) in [
            ("", 0u64),
            ("nvs", 3),
            ("cafe\u{301}", 4),
            ("\u{1f1e6}\u{1f1f9}", 1),
            ("\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467}", 1),
        ] {
            assert_eq!(
                run(super::nvs_core_str_length::HELPER, &[s(subject)])
                    .expect("no failure")
                    .as_uint(),
                Some(want),
                "length({subject:?})"
            );
        }
    }

    /// `at` addresses the same unit `length` counts, from either end.
    #[test]
    fn at_indexes_characters_from_either_end() {
        for (subject, index, want) in [
            ("nvs", 0i64, "n"),
            ("nvs", 2, "s"),
            ("nvs", -1, "s"),
            ("cafe\u{301}", 3, "e\u{301}"),
            ("cafe\u{301}", -1, "e\u{301}"),
        ] {
            assert_eq!(
                taken(
                    run(
                        super::nvs_core_str_at::HELPER,
                        &[s(subject), Value::int(index)]
                    )
                    .expect("no failure")
                ),
                want,
                "at({subject:?}, {index})"
            );
        }
    }

    /// An index outside the string throws rather than answering `""` the way
    /// PHP's `$s[$i]` does — the return type is `string`, so there is nothing
    /// for an absence to be.
    #[test]
    fn an_index_outside_the_string_throws() {
        for index in [3i64, -4, i64::MAX, i64::MIN] {
            let status = run(
                super::nvs_core_str_at::HELPER,
                &[s("nvs"), Value::int(index)],
            )
            .expect_err("the index addresses nothing");
            assert_eq!(status, nvs_runtime::THROWN, "at(\"nvs\", {index})");
        }
        let status = run(super::nvs_core_str_at::HELPER, &[s(""), Value::int(0)])
            .expect_err("the empty string has no characters");
        assert_eq!(status, nvs_runtime::THROWN);
    }

    /// [`super::NORMAL_FORM`]'s integers are ABI, and this is what says so:
    /// each case's own constant, fed to the member as compiled code would
    /// write it, must answer in the form of that name.
    ///
    /// One subject distinguishes all four, which is the property that makes
    /// the check worth anything — `ﬁ` is a compatibility ligature (only a `K`
    /// form unifies it with `fi`) and `é` is precomposed (only a `D` form
    /// splits it into `e` plus a combining acute).
    #[test]
    fn the_normal_form_enum_and_its_rust_twin_are_one_roster() {
        for ((case, value), want) in super::NORMAL_FORM.cases.iter().zip([
            ("Nfc", "\u{fb01}\u{e9}"),
            ("Nfd", "\u{fb01}e\u{301}"),
            ("Nfkc", "fi\u{e9}"),
            ("Nfkd", "fie\u{301}"),
        ]) {
            assert_eq!(*case, want.0, "the case table's order changed");
            assert_eq!(
                taken(
                    run(
                        super::nvs_core_str_normalize::HELPER,
                        &[s("\u{fb01}\u{e9}"), Value::int(*value)],
                    )
                    .expect("normalize never fails")
                ),
                want.1,
                "{case}"
            );
        }
        // The whole roster, so a fifth case added without a branch is a
        // failure here rather than a fatal at the first call site.
        let status = run(
            super::nvs_core_str_normalize::HELPER,
            &[
                s("é"),
                Value::int(
                    i64::try_from(super::NORMAL_FORM.cases.len()).expect("four fits in an i64"),
                ),
            ],
        )
        .expect_err("an integer that is no case is a contract violation");
        assert_eq!(status, nvs_runtime::FATAL);
    }

    /// [`super::wrapped`]'s output, collected.
    fn wrap_of(subject: &str, width: usize, break_with: &str, cut: bool) -> String {
        let mut out = String::new();
        super::wrapped(subject, width, break_with, cut, |piece| out.push_str(piece));
        out
    }

    /// Every row verified against PHP 8.5's `wordwrap`, which [`super::wrapped`]
    /// reproduces one unit at a time instead of one byte at a time.
    // covers: Core\Str::wrap
    #[test]
    fn wrapping_matches_phps_wordwrap() {
        for (subject, width, break_with, cut, want) in [
            // A break already in the subject restarts the measurement, and
            // PHP's default break is `"\n"`.
            (
                "one two<br>three four five",
                9,
                "<br>",
                false,
                "one two<br>three<br>four five",
            ),
            // A space that opens a line is not a place to break.
            (" abcdef gh", 3, "\n", true, " ab\ncde\nf\ngh"),
            // Every space breaks at a width of zero, so two spaces make an
            // empty line.
            ("ab  cd", 0, "\n", false, "ab\n\ncd"),
            // The spaces before the last one stay on the line they end.
            (
                "word  with   spaces here",
                6,
                "\n",
                false,
                "word \nwith  \nspaces\nhere",
            ),
            (
                "aaaa bbbb cccc",
                1,
                "--",
                true,
                "a--a--a--a--b--b--b--b--c--c--c--c",
            ),
            ("ab cdefgh ij", 4, "\n", true, "ab\ncdef\ngh\nij"),
        ] {
            assert_eq!(
                wrap_of(subject, width, break_with, cut),
                want,
                "wrap({subject:?}, {width}, {break_with:?}, cut = {cut})"
            );
        }
        for (subject, width, cut, want) in [
            ("one two three four", 9, false, "one two\nthree\nfour"),
            (
                "The quick brown fox sat over the lazy dog",
                15,
                false,
                "The quick brown\nfox sat over\nthe lazy dog",
            ),
            (
                "A very looooooooooooong word.",
                8,
                false,
                "A very\nlooooooooooooong\nword.",
            ),
            (
                "A very looooooooooooong word.",
                8,
                true,
                "A very\nlooooooo\noooooong\nword.",
            ),
            // A break already in the subject restarts the measurement.
            (
                "already\nwrapped text here",
                9,
                false,
                "already\nwrapped\ntext here",
            ),
            ("", 5, false, ""),
            // No space to break at, and no cutting: the subject comes back
            // whole even at a width of zero.
            ("abc", 0, false, "abc"),
        ] {
            assert_eq!(
                wrap_of(subject, width, "\n", cut),
                want,
                "wrap({subject:?}, {width}, cut = {cut})"
            );
        }
    }

    /// The width counts characters, not bytes — the one thing `wrap` does not
    /// inherit from PHP, and the reason a wrapped column of accented text lines
    /// up here and does not there.
    // covers: Core\Str::wrap
    #[test]
    fn wrapping_measures_the_same_unit_length_counts() {
        // Each word is four characters and six bytes, so a byte-counting wrap
        // would break after the first one.
        assert_eq!(
            wrap_of("a\u{301}a\u{301} b\u{301}b\u{301}", 9, "\n", false),
            "a\u{301}a\u{301} b\u{301}b\u{301}"
        );
        // The `e` inside `é` is not where a line ends, because it splits the
        // character, so the break is only written at the space.
        assert_eq!(wrap_of("ae\u{301} bc", 1, "e", false), "ae\u{301}ebc");
    }

    /// A width of 1 with a long break makes a result far longer than the
    /// subject. The request is stopped at its memory limit, and its peak stays
    /// under that limit.
    // covers: Core\Str::wrap
    #[test]
    fn wrap_refuses_a_result_past_the_memory_limit_while_building_it() {
        const LIMIT: usize = 64 << 10;
        const PIECE: usize = 1024;
        let mut ctx = Ctx::new(OutputSink::Sink);
        ctx.set_memory_limit(LIMIT);
        // One line break more than `LIMIT` holds.
        let args = [
            s(&"a ".repeat(LIMIT / PIECE + 1)),
            Value::uint(1),
            s(&"-".repeat(PIECE)),
            Value::bool(false),
        ];
        let result = call(super::nvs_core_str_wrap::HELPER, &mut ctx, &args);
        assert!(
            ctx.over_memory_limit(),
            "a result larger than the limit fit under it"
        );
        assert!(
            ctx.memory_peak() < LIMIT,
            "the result was built past the limit before the refusal: {} bytes",
            ctx.memory_peak()
        );
        if let Ok(prefix) = result {
            assert!(taken(prefix).len() < LIMIT);
        }
        drop(ctx);
        for arg in args {
            #[expect(
                unsafe_code,
                reason = "this test owns the one reference it built for each \
                          argument, and the helper borrowed it"
            )]
            unsafe {
                drop(OwnedValue::from_raw(arg));
            }
        }
    }

    /// An empty needle matches at every position, so a scan that advanced by
    /// the match's own length would never terminate — [`super::after_match`] is
    /// what keeps both scans finite, and this is the shape that would hang.
    #[test]
    fn an_empty_needle_terminates_every_scan() {
        let last = run(
            super::nvs_core_str_last_index_of::HELPER,
            &[
                s("caf\u{e9}"),
                s(""),
                Value::int(i64::MAX),
                Value::bool(false),
                Value::bool(false),
            ],
        )
        .expect("no failure");
        assert_eq!(last.as_uint(), Some(4));
        // `countOf` has no answer for it at all, so it throws rather than
        // reporting the character count.
        let status = run(
            super::nvs_core_str_count_of::HELPER,
            &[s("abc"), s(""), Value::bool(false), Value::bool(false)],
        )
        .expect_err("an empty needle is refused");
        assert_eq!(status, nvs_runtime::THROWN);
    }

    /// Every member of the search family finds only a match that starts and
    /// ends on a grapheme boundary: a combining mark, one regional indicator
    /// of a flag, and a base letter without its mark are not found, and an
    /// occurrence that overlaps a rejected one still is.
    // covers: Core\Str::indexOf, Core\Str::lastIndexOf, Core\Str::contains, Core\Str::countOf, Core\Str::before, Core\Str::after, Core\Str::split, Core\Str::replace
    #[test]
    fn a_search_never_matches_inside_a_grapheme() {
        let flag_de = "\u{1f1e9}\u{1f1ea}";
        let index_of = |subject: &str, needle: &str, case_insensitive: bool| {
            run(
                super::nvs_core_str_index_of::HELPER,
                &[
                    s(subject),
                    s(needle),
                    Value::int(0),
                    Value::bool(false),
                    Value::bool(case_insensitive),
                ],
            )
            .expect("indexOf never fails")
            .as_uint()
        };
        let last_index_of = |subject: &str, needle: &str, case_insensitive: bool| {
            run(
                super::nvs_core_str_last_index_of::HELPER,
                &[
                    s(subject),
                    s(needle),
                    Value::int(i64::MAX),
                    Value::bool(false),
                    Value::bool(case_insensitive),
                ],
            )
            .expect("lastIndexOf never fails")
            .as_uint()
        };
        // The gap's four examples: a mark alone, half a flag at the end, a
        // flag read across two flags, and a base letter without its mark.
        assert_eq!(index_of("e\u{301}x", "\u{301}", false), None);
        assert_eq!(index_of(&format!("ab{flag_de}"), "\u{1f1ea}", false), None);
        assert_eq!(
            index_of(&format!("{flag_de}{flag_de}"), "\u{1f1ea}\u{1f1e9}", false),
            None
        );
        assert_eq!(index_of("e\u{301}", "e", false), None);
        // Whole clusters are still found, at the position `slice` reads.
        assert_eq!(index_of("e\u{301}x", "x", false), Some(1));
        assert_eq!(index_of("e\u{301}x", "e\u{301}", false), Some(0));
        assert_eq!(
            index_of(&format!("{flag_de}{flag_de}"), flag_de, false),
            Some(0)
        );
        // The first occurrence is inside a cluster, and the next one is not.
        assert_eq!(index_of("a\u{301}aa", "a", false), Some(1));
        assert_eq!(index_of("E\u{301} e", "e", true), Some(2));
        assert_eq!(last_index_of("e e\u{301}", "e", false), Some(0));
        assert_eq!(last_index_of("e E\u{301}", "e", true), Some(0));
        assert_eq!(last_index_of("e\u{301}", "\u{301}", true), None);

        let contains = run(
            super::nvs_core_str_contains::HELPER,
            &[
                s("cafe\u{301}"),
                s("fe"),
                Value::bool(false),
                Value::bool(false),
            ],
        )
        .expect("contains never fails");
        assert_eq!(contains.as_bool(), Some(false));
        let count = run(
            super::nvs_core_str_count_of::HELPER,
            &[
                s("e\u{301} e ee\u{301}"),
                s("e"),
                Value::bool(false),
                Value::bool(false),
            ],
        )
        .expect("a non-empty needle never fails");
        assert_eq!(count.as_uint(), Some(2));
        let cut = |member: nvs_runtime::Helper, last: bool| {
            taken(
                run(
                    member,
                    &[
                        s("ae\u{301}be"),
                        s("e"),
                        Value::bool(last),
                        Value::bool(false),
                        Value::bool(false),
                    ],
                )
                .expect("the needle occurs, so the result is a string"),
            )
        };
        assert_eq!(cut(super::nvs_core_str_before::HELPER, false), "ae\u{301}b");
        assert_eq!(cut(super::nvs_core_str_after::HELPER, false), "");
        assert_eq!(cut(super::nvs_core_str_before::HELPER, true), "ae\u{301}b");
        assert_eq!(split_at("e\u{301},e,x", "e", i64::MAX), ["e\u{301},", ",x"]);
        assert_eq!(split_at("e\u{301}xe", "e", 2), ["e\u{301}x", ""]);
        assert_eq!(split_at("e\u{301}xe", "e", -1), ["e\u{301}x"]);
        assert_eq!(
            taken(
                run(
                    super::nvs_core_str_replace::HELPER,
                    &[
                        s("e\u{301}e"),
                        s("e"),
                        s("x"),
                        Value::bool(false),
                        Value::bool(false),
                        Value::uint(u64::MAX),
                    ],
                )
                .expect("replace never fails")
            ),
            "e\u{301}x"
        );
    }

    /// `startsWith`, `endsWith`, `replaceAll` in both modes and the three trims
    /// never match or cut inside a grapheme: a mark alone, half a flag, a base
    /// letter without its mark, a joined emoji's first code point and the `\r`
    /// of a `\r\n` pair are not matched, while ASCII and empty cases are
    /// answered as before.
    // covers: Core\Str::startsWith, Core\Str::endsWith, Core\Str::replaceAll, Core\Str::trim, Core\Str::trimStart, Core\Str::trimEnd
    #[test]
    fn a_match_at_the_edge_never_splits_a_grapheme() {
        let flag_de = "\u{1f1e9}\u{1f1ea}";
        let coder = "\u{1f469}\u{200d}\u{1f4bb}";
        let ask = |member: nvs_runtime::Helper, subject: &str, needle: &str| {
            run(
                member,
                &[
                    s(subject),
                    s(needle),
                    Value::bool(false),
                    Value::bool(false),
                ],
            )
            .expect("startsWith and endsWith never fail")
            .as_bool()
            .expect("the member returned a bool")
        };
        let starts_with = super::nvs_core_str_starts_with::HELPER;
        let ends_with = super::nvs_core_str_ends_with::HELPER;
        // Not a prefix: a base letter without its mark, half a flag, the first
        // code point of a joined emoji, and `\r` before `\n`.
        assert!(!ask(starts_with, "e\u{301}x", "e"));
        assert!(!ask(starts_with, flag_de, "\u{1f1e9}"));
        assert!(!ask(starts_with, coder, "\u{1f469}"));
        assert!(!ask(starts_with, "\r\nx", "\r"));
        // Not a suffix: a mark alone, half a flag, `\n` after `\r`.
        assert!(!ask(ends_with, "xe\u{301}", "\u{301}"));
        assert!(!ask(ends_with, flag_de, "\u{1f1ea}"));
        assert!(!ask(ends_with, "x\r\n", "\n"));
        // Whole graphemes, ASCII and the empty needle match as before.
        assert!(ask(starts_with, "e\u{301}x", "e\u{301}"));
        assert!(ask(starts_with, coder, coder));
        assert!(ask(starts_with, "\r\nx", "\r\n"));
        assert!(ask(ends_with, "xe\u{301}", "e\u{301}"));
        assert!(ask(ends_with, &format!("a{flag_de}"), flag_de));
        assert!(ask(starts_with, "abc", "ab"));
        assert!(ask(ends_with, "abc", "bc"));
        assert!(ask(starts_with, "e\u{301}", ""));
        assert!(ask(ends_with, "e\u{301}", ""));

        let replaced_all = |subject: &str, table: &[(&str, &str)], by_letter: bool| {
            taken(
                run(
                    super::nvs_core_str_replace_all::HELPER,
                    &[
                        s(subject),
                        pairs(table),
                        Value::bool(false),
                        Value::bool(by_letter),
                    ],
                )
                .expect("replaceAll never fails under no limit"),
            )
        };
        for ci in [false, true] {
            assert_eq!(
                replaced_all("e\u{301} e", &[("\u{301}", "!")], ci),
                "e\u{301} e"
            );
            assert_eq!(replaced_all("e\u{301} e", &[("e", "x")], ci), "e\u{301} x");
            assert_eq!(
                replaced_all(
                    &format!("{flag_de}{flag_de}"),
                    &[("\u{1f1ea}\u{1f1e9}", "x")],
                    ci
                ),
                format!("{flag_de}{flag_de}")
            );
            assert_eq!(replaced_all(coder, &[("\u{1f469}", "x")], ci), coder);
            assert_eq!(replaced_all("a\r\nb", &[("\r", "")], ci), "a\r\nb");
            assert_eq!(replaced_all("a\r\nb", &[("\r\n", "\n")], ci), "a\nb");
            // A longer match inside a grapheme loses to a shorter whole one.
            assert_eq!(
                replaced_all("ae\u{301}", &[("a", "1"), ("ae", "2")], ci),
                "1e\u{301}"
            );
            assert_eq!(replaced_all("abc", &[("b", "x")], ci), "axc");
        }
        assert_eq!(
            replaced_all("E\u{301} e", &[("e", "x")], true),
            "E\u{301} x"
        );

        let trim = |member: nvs_runtime::Helper, subject: &str, characters: &str| {
            taken(run(member, &[s(subject), s(characters)]).expect("trimming never fails"))
        };
        let php_default = " \t\n\r\0\u{0b}";
        for member in [
            super::nvs_core_str_trim::HELPER,
            super::nvs_core_str_trim_start::HELPER,
            super::nvs_core_str_trim_end::HELPER,
        ] {
            // A mark alone is not trimmed off its letter, at either end.
            assert_eq!(trim(member, "e\u{301}", "\u{301}"), "e\u{301}");
            assert_eq!(trim(member, "e\u{301}", "e"), "e\u{301}");
            // Half a flag is not trimmed, and a whole one whose code points
            // are all in the set is.
            assert_eq!(trim(member, flag_de, "\u{1f1e9}"), flag_de);
            assert_eq!(trim(member, flag_de, "\u{1f1e9}\u{1f1ea}"), "");
            assert_eq!(trim(member, coder, "\u{1f469}"), coder);
            // A `\r\n` pair is one grapheme: removed when both are in the
            // set, kept when only one is.
            assert_eq!(trim(member, "\r\n", php_default), "");
            assert_eq!(trim(member, "\r\n", "\r"), "\r\n");
            assert_eq!(trim(member, "\r\n", "\n"), "\r\n");
            assert_eq!(trim(member, "", php_default), "");
        }
        assert_eq!(
            trim(
                super::nvs_core_str_trim::HELPER,
                "\r\n hi \r\n",
                php_default
            ),
            "hi"
        );
        assert_eq!(
            trim(super::nvs_core_str_trim::HELPER, "  hi  ", php_default),
            "hi"
        );
        assert_eq!(
            trim(super::nvs_core_str_trim_start::HELPER, "xxhixx", "x"),
            "hixx"
        );
        assert_eq!(
            trim(super::nvs_core_str_trim_end::HELPER, "xxhixx", "x"),
            "xxhi"
        );
        assert_eq!(trim(super::nvs_core_str_trim::HELPER, "ééhié", "é"), "hi");
        assert_eq!(
            trim(
                super::nvs_core_str_trim_end::HELPER,
                "a\u{301}\u{301}",
                "\u{301}"
            ),
            "a\u{301}\u{301}"
        );
    }

    /// The backward search answers what finding every overlapping occurrence
    /// from the front and keeping the last one answers: `before` ends the
    /// window, and a case-insensitive match may be a different byte length
    /// from the needle. The last row matches at every position.
    // covers: Core\Str::lastIndexOf
    #[test]
    fn last_index_of_answers_the_last_occurrence_in_the_window() {
        // The scan reads the needle's length from the end and stops at the
        // first match, so twice the needle reaches every step it takes.
        let long_needle = "A".repeat(1_000);
        let long = "a".repeat(2 * long_needle.len());
        for (haystack, needle, before, ci, want) in [
            ("aaa", "aa", i64::MAX, false, Some(1u64)),
            ("abcabc", "abc", i64::MAX, false, Some(3)),
            ("abcabc", "abc", 6, false, Some(3)),
            ("abcabc", "abc", 5, false, Some(0)),
            ("abcabc", "abc", -1, false, Some(0)),
            ("abcabc", "abc", 2, false, None),
            ("abcabc", "x", i64::MAX, false, None),
            ("abc", "", i64::MAX, false, Some(3)),
            ("abc", "", 1, false, Some(1)),
            ("ab", "abc", i64::MAX, true, None),
            ("\u{e9}\u{c9}\u{e9}", "\u{c9}", i64::MAX, false, Some(1)),
            ("\u{e9}\u{c9}\u{e9}", "\u{c9}", i64::MAX, true, Some(2)),
            ("kelvin \u{212a}elvin", "KELVIN", i64::MAX, true, Some(7)),
            ("kelvin \u{212a}elvin", "KELVIN", 12, true, Some(0)),
            (
                "stra\u{df}e STRASSE",
                "STRA\u{df}E",
                i64::MAX,
                true,
                Some(0),
            ),
            (
                long.as_str(),
                long_needle.as_str(),
                i64::MAX,
                true,
                Some(1_000),
            ),
        ] {
            let found = run(
                super::nvs_core_str_last_index_of::HELPER,
                &[
                    s(haystack),
                    s(needle),
                    Value::int(before),
                    Value::bool(false),
                    Value::bool(ci),
                ],
            )
            .expect("no failure");
            assert_eq!(found.as_uint(), want, "{needle:?} before {before}");
        }
    }

    /// Padding measures in the same unit as `length`, so a target of 3 over a
    /// one-character emoji adds two pads rather than the twenty-one bytes a
    /// byte-counting `str_pad` would.
    #[test]
    fn padding_measures_the_same_unit_length_counts() {
        assert_eq!(
            taken(
                run(
                    super::nvs_core_str_pad_start::HELPER,
                    &[s("\u{1f1e6}\u{1f1f9}"), Value::uint(3), s(".")]
                )
                .expect("no failure")
            ),
            "..\u{1f1e6}\u{1f1f9}"
        );
    }

    /// Every row here was checked against `php -r` while it was written.
    /// `{ natural: true }` is a port of `strnatcmp` rather than a fresh reading
    /// of "sort numbers as numbers", and its three quirks are exactly where a
    /// fresh reading would disagree with the program being migrated: the
    /// leading-zero skip applies at the start of a subject and nowhere else, a
    /// run that begins with `0` compares as a fraction, and a whitespace run
    /// is insignificant everywhere except where it ends one subject before the
    /// other.
    // covers: Core\Str::compare
    #[test]
    fn natural_order_answers_what_strnatcmp_answers() {
        let rows: &[(&str, &str, i64)] = &[
            ("img12", "img2", 1),
            ("01", "1", 0),
            ("a01", "a1", -1),
            ("a0010", "a10", -1),
            ("1.5", "1.10", -1),
            (" 1", "1", 0),
            ("a b", "a  b", 0),
            ("1 2", "1  2", 0),
            ("x", "x ", -1),
            ("1\t", "1 ", -1),
            ("a\t", "a ", 0),
            (" ", "", 1),
            ("9", "10 ", -1),
            ("1a", "1 a", 1),
            ("v1.0", "v1.0.0", -1),
        ];
        for &(left, right, want) in rows {
            let answer = run(
                super::nvs_core_str_compare::HELPER,
                &[
                    s(left),
                    s(right),
                    Value::bool(false),
                    Value::bool(false),
                    Value::bool(true),
                ],
            )
            .expect("no failure");
            assert_eq!(answer.as_int(), Some(want), "compare({left:?}, {right:?})");
        }
    }

    /// Without `natural`, `compare` orders characters, which for UTF-8 is also
    /// bytes, and answers only the sign. `ignoreCaseByLetter` maps each side
    /// by `lower`, so `ß` and `SS` still differ, and `ignoreCase` by `fold`,
    /// so they are equal.
    // covers: Core\Str::compare
    #[test]
    fn compare_answers_the_sign_of_a_character_ordering_folded_or_not() {
        use super::Case::{Exact, Fold, Letter};
        let rows: &[(&str, &str, super::Case, i64)] = &[
            ("apple", "banana", Exact, -1),
            ("banana", "apple", Exact, 1),
            ("same", "same", Exact, 0),
            ("", "a", Exact, -1),
            ("abc", "ab", Exact, 1),
            ("Zebra", "apple", Exact, -1),
            ("z", "a", Exact, 1),
            ("img12", "img2", Exact, -1),
            ("\u{e9}", "z", Exact, 1),
            ("Zebra", "apple", Letter, 1),
            ("HELLO", "hello", Letter, 0),
            ("\u{c9}COLE", "\u{e9}cole", Letter, 0),
            ("Stra\u{df}e", "STRASSE", Letter, 1),
            ("Zebra", "apple", Fold, 1),
            ("\u{c9}COLE", "\u{e9}cole", Fold, 0),
            ("Stra\u{df}e", "STRASSE", Fold, 0),
            ("Stra\u{df}e", "STRASSEN", Fold, -1),
            ("\u{fb01}le", "FILE", Fold, 0),
            ("\u{fb01}le", "FILE", Letter, 1),
        ];
        for &(left, right, case, want) in rows {
            let answer = run(
                super::nvs_core_str_compare::HELPER,
                &[
                    s(left),
                    s(right),
                    Value::bool(case == Fold),
                    Value::bool(case == Letter),
                    Value::bool(false),
                ],
            )
            .expect("no failure");
            assert_eq!(
                answer.as_int(),
                Some(want),
                "compare({left:?}, {right:?}, {case:?})"
            );
        }
    }

    /// `ignoreCase` maps both sides as `fold` does and `ignoreCaseByLetter` as
    /// `lower` does, in every member that takes them. A search answers in the
    /// original string, a match never ends inside one original character, and
    /// both options together throw before the text is read.
    // covers: Core\Str::equals, Core\Str::indexOf, Core\Str::lastIndexOf, Core\Str::replace, Core\Str::replaceAll, Core\Str::compare
    #[test]
    fn ignore_case_folds_and_ignore_case_by_letter_lowercases_in_every_member() {
        use super::Case::{self, Exact, Fold, Letter};
        let flags = |case: Case| [Value::bool(case == Fold), Value::bool(case == Letter)];
        let equals = |a: &str, b: &str, case: Case| {
            let [fold, letter] = flags(case);
            run(
                super::nvs_core_str_equals::HELPER,
                &[s(a), s(b), fold, letter],
            )
            .expect("equals never fails")
            .as_bool()
        };
        let index_of = |hay: &str, needle: &str, case: Case| {
            let [fold, letter] = flags(case);
            let found = run(
                super::nvs_core_str_index_of::HELPER,
                &[s(hay), s(needle), Value::int(0), fold, letter],
            )
            .expect("indexOf never fails");
            found.as_uint()
        };
        let last_index_of = |hay: &str, needle: &str, case: Case| {
            let [fold, letter] = flags(case);
            let found = run(
                super::nvs_core_str_last_index_of::HELPER,
                &[s(hay), s(needle), Value::int(i64::MAX), fold, letter],
            )
            .expect("lastIndexOf never fails");
            found.as_uint()
        };
        let replace = |hay: &str, needle: &str, with: &str, case: Case| {
            let [fold, letter] = flags(case);
            let every = Value::uint(u64::MAX);
            taken(
                run(
                    super::nvs_core_str_replace::HELPER,
                    &[s(hay), s(needle), s(with), fold, letter, every],
                )
                .expect("replace never fails"),
            )
        };
        let replace_all = |hay: &str, table: &[(&str, &str)], case: Case| {
            let [fold, letter] = flags(case);
            taken(
                run(
                    super::nvs_core_str_replace_all::HELPER,
                    &[s(hay), pairs(table), fold, letter],
                )
                .expect("replaceAll never fails"),
            )
        };

        assert_eq!(equals("STRASSE", "stra\u{df}e", Fold), Some(true));
        assert_eq!(equals("STRASSE", "stra\u{df}e", Letter), Some(false));
        assert_eq!(equals("STRASSE", "strasse", Exact), Some(false));
        assert_eq!(equals("\u{fb01}le", "FILE", Fold), Some(true));
        assert_eq!(equals("\u{fb01}le", "FILE", Letter), Some(false));
        assert_eq!(equals("same", "same", Exact), Some(true));
        // A word-final `Σ` lowers to `ς`, and one inside a word to `σ`.
        assert_eq!(
            equals("\u{39f}\u{3a3}", "\u{3bf}\u{3c2}", Letter),
            Some(true)
        );
        assert_eq!(
            equals("\u{39f}\u{3a3}", "\u{3bf}\u{3c3}", Letter),
            Some(false)
        );
        assert_eq!(equals("\u{39f}\u{3a3}", "\u{3bf}\u{3c3}", Fold), Some(true));

        assert_eq!(index_of("in der Stra\u{df}e", "STRASSE", Fold), Some(7));
        assert_eq!(index_of("in der Stra\u{df}e", "STRASSE", Letter), None);
        assert_eq!(index_of("a \u{fb01}le", "FILE", Fold), Some(2));
        // `"s"` never matches half of `ß`, and the match after it is found.
        assert_eq!(index_of("\u{df}s", "s", Fold), Some(1));
        assert_eq!(index_of("\u{df}", "s", Fold), None);
        assert_eq!(index_of("\u{df}", "ss", Fold), Some(0));
        assert_eq!(
            last_index_of("STRASSE stra\u{df}e", "strasse", Fold),
            Some(8)
        );
        assert_eq!(
            last_index_of("STRASSE stra\u{df}e", "strasse", Letter),
            Some(0)
        );
        assert_eq!(last_index_of("s\u{df}", "s", Fold), Some(0));

        assert_eq!(replace("Stra\u{df}e!", "strasse", "Weg", Fold), "Weg!");
        assert_eq!(
            replace("Stra\u{df}e!", "strasse", "Weg", Letter),
            "Stra\u{df}e!"
        );
        assert_eq!(
            replace(
                "\u{39f}\u{3a3} \u{3bf}\u{3c3}",
                "\u{3bf}\u{3c2}",
                "x",
                Letter
            ),
            "x \u{3bf}\u{3c3}"
        );
        assert_eq!(
            replace_all("\u{fb01}le FILE", &[("file", "doc")], Fold),
            "doc doc"
        );
        assert_eq!(
            replace_all("\u{fb01}le FILE", &[("file", "doc")], Letter),
            "\u{fb01}le doc"
        );

        let both = run(
            super::nvs_core_str_equals::HELPER,
            &[s("a"), s("a"), Value::bool(true), Value::bool(true)],
        )
        .expect_err("both options together are refused");
        assert_eq!(both, nvs_runtime::THROWN);
    }

    /// `fold` is Unicode's full case folding: it expands `ß`, ligatures and
    /// `ΐ` into several characters, maps both Greek sigmas to one, and so
    /// makes two spellings that differ only by case equal where `lower` does
    /// not.
    // covers: Core\Str::fold
    #[test]
    fn fold_expands_where_lower_does_not_so_caseless_spellings_meet() {
        let fold = |text: &str| {
            taken(run(super::nvs_core_str_fold::HELPER, &[s(text)]).expect("fold never fails"))
        };
        assert_eq!(fold("Stra\u{df}e"), "strasse");
        assert_eq!(fold("STRASSE"), fold("stra\u{df}e"));
        assert_eq!(fold("\u{fb01}le"), "file");
        assert_eq!(fold("\u{fb03}"), "ffi");
        assert_eq!(fold("\u{390}"), "\u{3b9}\u{308}\u{301}");
        assert_eq!(fold("\u{130}"), "i\u{307}");
        assert_eq!(fold("\u{3a3}\u{3c2}\u{3c3}"), "\u{3c3}\u{3c3}\u{3c3}");
        assert_eq!(fold("\u{1c5}ungla"), "\u{1c6}ungla");
        assert_eq!(fold("Ada@Example.COM"), "ada@example.com");
        assert_eq!(fold("already lower"), "already lower");
        assert_eq!(fold(""), "");
        let lower =
            taken(run(super::nvs_core_str_lower::HELPER, &[s("Stra\u{df}e")]).expect("no failure"));
        assert_eq!(lower, "stra\u{df}e");
    }

    /// `chunk` counts grapheme clusters, so a flag or an accented letter is
    /// never cut; only the last chunk is short, the empty string is no chunks,
    /// and a size of `0` throws.
    // covers: Core\Str::chunk
    #[test]
    fn chunk_counts_clusters_leaves_only_the_last_short_and_refuses_a_zero_size() {
        let chunk = |subject: &str, size: u64| {
            let answer = run(
                super::nvs_core_str_chunk::HELPER,
                &[s(subject), Value::uint(size)],
            )
            .expect("a size of at least 1 never fails");
            let pieces: Vec<String> =
                super::Elements::of(answer.array_ptr().expect("`chunk` returns an array"))
                    .map(|piece| piece.as_text().expect("a chunk is a string").to_owned())
                    .collect();
            #[expect(
                unsafe_code,
                reason = "the case owns the one reference `chunk` returned"
            )]
            unsafe {
                drop(OwnedValue::from_raw(answer));
            }
            pieces
        };
        assert_eq!(chunk("abcdefg", 3), ["abc", "def", "g"]);
        assert_eq!(chunk("abcdef", 3), ["abc", "def"]);
        assert_eq!(chunk("abc", 9), ["abc"]);
        assert_eq!(chunk("abc", u64::MAX), ["abc"]);
        assert_eq!(chunk("R\u{e9}sum\u{e9}", 2), ["R\u{e9}", "su", "m\u{e9}"]);
        assert_eq!(chunk("e\u{301}a", 1), ["e\u{301}", "a"]);
        assert_eq!(
            chunk("\u{1f1e9}\u{1f1ea}\u{1f1eb}\u{1f1f7}", 1),
            ["\u{1f1e9}\u{1f1ea}", "\u{1f1eb}\u{1f1f7}"]
        );
        assert!(chunk("", 2).is_empty());
        assert!(
            run(
                super::nvs_core_str_chunk::HELPER,
                &[s("abc"), Value::uint(0)]
            )
            .is_err()
        );
        assert!(run(super::nvs_core_str_chunk::HELPER, &[s(""), Value::uint(0)]).is_err());
    }

    /// `graphemes` keeps a combining mark, a flag's two halves, a skin tone,
    /// an emoji joiner sequence, a Hangul syllable of jamo and `\r\n` whole,
    /// pairs an odd run of flag letters from the left, and divides the empty
    /// string into no pieces.
    // covers: Core\Str::graphemes
    #[test]
    fn graphemes_keeps_every_multi_code_point_cluster_whole() {
        let graphemes = |subject: &str| {
            let answer = run(super::nvs_core_str_graphemes::HELPER, &[s(subject)])
                .expect("graphemes never fails");
            let pieces: Vec<String> =
                super::Elements::of(answer.array_ptr().expect("`graphemes` returns an array"))
                    .map(|piece| piece.as_text().expect("a grapheme is a string").to_owned())
                    .collect();
            #[expect(
                unsafe_code,
                reason = "the case owns the one reference `graphemes` returned"
            )]
            unsafe {
                drop(OwnedValue::from_raw(answer));
            }
            pieces
        };
        assert_eq!(graphemes("Caf\u{e9}"), ["C", "a", "f", "\u{e9}"]);
        assert_eq!(graphemes("e\u{301}\u{301}x"), ["e\u{301}\u{301}", "x"]);
        assert_eq!(
            graphemes("\u{1f1e9}\u{1f1ea}\u{1f1eb}"),
            ["\u{1f1e9}\u{1f1ea}", "\u{1f1eb}"]
        );
        assert_eq!(
            graphemes("\u{1f44d}\u{1f3fd}!"),
            ["\u{1f44d}\u{1f3fd}", "!"]
        );
        assert_eq!(
            graphemes("\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467}"),
            ["\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467}"]
        );
        assert_eq!(
            graphemes("\u{1100}\u{1161}\u{11a8}"),
            ["\u{1100}\u{1161}\u{11a8}"]
        );
        assert_eq!(graphemes("a\r\n\n\r"), ["a", "\r\n", "\n", "\r"]);
        assert!(graphemes("").is_empty());
    }

    /// `indexOf` counts its answer in graphemes, starts at `from` with a
    /// negative one counted from the end and an out-of-range one clamped,
    /// finds an empty needle at the end in both modes, returns `null` for no
    /// match, and finds a near miss case-insensitively in linear time: a
    /// search that tried the needle at every start would run for minutes here.
    // covers: Core\Str::indexOf
    #[test]
    fn index_of_counts_graphemes_clamps_from_and_scans_case_insensitively_in_linear_time() {
        let index_of = |haystack: &str, needle: &str, from: i64, case_insensitive: bool| {
            let answer = run(
                super::nvs_core_str_index_of::HELPER,
                &[
                    s(haystack),
                    s(needle),
                    Value::int(from),
                    Value::bool(false),
                    Value::bool(case_insensitive),
                ],
            )
            .expect("indexOf never fails");
            match answer.tag() {
                Some(nvs_runtime::Tag::Null) => None,
                _ => Some(answer.as_uint().expect("a position is a uint")),
            }
        };
        assert_eq!(index_of("The quick brown fox", "quick", 0, false), Some(4));
        assert_eq!(index_of("The quick brown fox", "wolf", 0, false), None);
        assert_eq!(
            index_of("h\u{e9}llo w\u{f6}rld", "w\u{f6}", 0, false),
            Some(6)
        );
        assert_eq!(index_of("\u{1f1e9}\u{1f1ea}-x", "x", 0, false), Some(2));
        assert_eq!(index_of("one, two, one", "one", 5, false), Some(10));
        assert_eq!(index_of("one, two, one", "one", -3, false), Some(10));
        assert_eq!(index_of("one, two, one", "one", -100, false), Some(0));
        assert_eq!(index_of("one", "o", i64::MAX, false), None);
        assert_eq!(index_of("one", "", 3, false), Some(3));
        assert_eq!(index_of("one", "", 3, true), Some(3));
        assert_eq!(index_of("", "", 0, true), Some(0));
        assert_eq!(index_of("one, TWO", "two", 0, true), Some(5));
        assert_eq!(
            index_of("Cr\u{e8}me BR\u{db}L\u{c9}E", "br\u{fb}l\u{e9}e", 0, true),
            Some(6)
        );
        assert_eq!(index_of("STRASSE", "stra\u{df}e", 0, true), None);
        assert_eq!(index_of("aabaabaaab", "aaab", 0, true), Some(6));

        // Under Miri the haystack is a 512th of the size and the needle a
        // 128th.
        let (hay, near) = if cfg!(miri) {
            (1 << 11, 1 << 5)
        } else {
            (1 << 20, 1 << 12)
        };
        let haystack = "a".repeat(hay);
        let needle = format!("{}b", "a".repeat(near));
        assert_eq!(index_of(&haystack, &needle, 0, true), None);
        assert_eq!(
            index_of(&format!("{haystack}b"), &needle, 0, true),
            Some(u64::try_from(hay - near).expect("the position fits a u64"))
        );
    }

    /// A case-insensitive search for a long needle that almost matches at every
    /// start takes at most two steps per character of the haystack and of the
    /// needle. The count is the same on any machine, where a time bound is not
    /// (`rule:testing/a-test-holds-at-any-speed`). Trying the needle at every
    /// start would take about the haystack's length times the needle's.
    #[test]
    fn a_case_insensitive_near_miss_takes_steps_linear_in_the_haystack_and_needle() {
        let (hay, near) = if cfg!(miri) {
            (1 << 11, 1 << 5)
        } else {
            (1 << 20, 1 << 12)
        };
        let haystack = "a".repeat(hay);
        let needle = format!("{}B", "A".repeat(near));
        let bound = 2 * (hay + 1 + near + 1);
        let ctx = Ctx::new(OutputSink::Sink);
        let walk = &mut super::Walk::new(&ctx, r"Core\Str::indexOf");
        for (subject, want) in [
            (haystack.clone(), None),
            (format!("{haystack}b"), Some((hay - near, near + 1))),
        ] {
            let mut steps = 0usize;
            let found =
                super::find_counted(&subject, 0, &needle, super::Case::Letter, walk, &mut || {
                    steps += 1
                })
                .expect("the deadline has not passed");
            assert_eq!(found, want);
            assert!(
                steps <= bound,
                "the search took {steps} steps over {} characters, past {bound}",
                subject.len() + needle.len()
            );
        }
    }

    /// [`super::Boundaries`] gives the segmenter's answer at every place of a
    /// text with runs of flags, whatever the order the places are asked in, and
    /// also where it starts at a boundary inside a run.
    #[test]
    fn a_kept_flag_run_gives_the_segmenters_boundaries() {
        let flag = "\u{1F1E9}\u{1F1EA}";
        let text = format!(
            "{0}a{0}\u{1F1E9}\u{301}{0}{0}\u{200D}{0}\u{1F1EA}x\r\n{0}{0}{0}",
            flag.repeat(2)
        );
        let places: Vec<usize> = text.char_indices().map(|(at, _)| at).collect();
        let want = |at: usize| super::on_boundary(&text, at);
        let mut forward = super::Boundaries::from(0);
        let mut backward = super::Boundaries::from(0);
        let mut jumping = super::Boundaries::from(0);
        for (i, &at) in places.iter().enumerate() {
            assert_eq!(forward.at(&text, at), want(at), "forward at {at}");
            let last = places[places.len() - 1 - i];
            assert_eq!(backward.at(&text, last), want(last), "backward at {last}");
            let far = places[i * 7 % places.len()];
            assert_eq!(jumping.at(&text, far), want(far), "jumping at {far}");
        }
        for &from in places.iter().filter(|&&at| want(at)) {
            let mut started = super::Boundaries::from(from);
            for &at in places.iter().filter(|&&at| at >= from) {
                assert_eq!(started.at(&text, at), want(at), "from {from} at {at}");
            }
        }
    }

    /// Frees the one reference a test has to `value`.
    fn release(value: Value) {
        #[expect(
            unsafe_code,
            reason = "each caller built the value or got it from a member, and gives it here once"
        )]
        drop(unsafe { nvs_runtime::OwnedValue::from_raw(value) });
    }

    /// A search that finds a match at every place of a long run of flags reads
    /// each regional indicator a bounded number of times, in each member that
    /// searches. Reading back to the start of the run at each match would take
    /// the square of the run's length.
    #[test]
    fn a_search_in_a_run_of_flags_reads_each_indicator_a_few_times() {
        let count = if cfg!(miri) { 64 } else { 4096 };
        let text = s(&"\u{1F1E9}\u{1F1EA}".repeat(count));
        let (half, flag) = (s("\u{1F1EA}\u{1F1E9}"), s("\u{1F1E9}\u{1F1EA}"));
        let off = Value::bool(false);
        let table = pairs(&[("\u{1F1EA}\u{1F1E9}", "x"), ("\u{1F1E9}\u{1F1EA}", "y")]);
        let every = Value::uint(u64::MAX);
        let calls: [(&str, nvs_runtime::Helper, Vec<Value>); 6] = [
            (
                "contains",
                super::nvs_core_str_contains::HELPER,
                vec![text, half, off, off],
            ),
            (
                "countOf",
                super::nvs_core_str_count_of::HELPER,
                vec![text, flag, off, off],
            ),
            (
                "lastIndexOf",
                super::nvs_core_str_last_index_of::HELPER,
                vec![text, half, Value::int(i64::MAX), off, off],
            ),
            (
                "replace",
                super::nvs_core_str_replace::HELPER,
                vec![text, flag, half, off, off, every],
            ),
            (
                "replace with no match",
                super::nvs_core_str_replace::HELPER,
                vec![text, half, flag, off, off, every],
            ),
            (
                "replaceAll",
                super::nvs_core_str_replace_all::HELPER,
                vec![text, table, off, off],
            ),
        ];
        for (member, helper, args) in calls {
            let before = super::INDICATORS_READ.with(std::cell::Cell::get);
            let mut ctx = Ctx::new(OutputSink::Sink);
            let answer = nvs_runtime::call(helper, &mut ctx, &args).expect("the call returns");
            release(answer);
            let read = super::INDICATORS_READ.with(std::cell::Cell::get) - before;
            assert!(
                read <= 8 * count,
                "{member} read {read} indicators of {}",
                2 * count
            );
        }
        for value in [text, half, flag, table] {
            release(value);
        }
    }

    /// `trimEnd` removes whole flags from a run, and the same ones that
    /// segmenting the text from its start gives.
    #[test]
    fn a_trim_of_the_end_removes_whole_flags() {
        let both = "\u{1F1E9}\u{1F1EA}";
        let trim = |text: &str, set: &str| {
            super::trimmed(text, set, false, true, r"Core\Str::trimEnd")
                .expect("the set fits")
                .to_owned()
        };
        assert_eq!(trim(&format!("a{}", both.repeat(5)), both), "a");
        assert_eq!(
            trim(&format!("a{} {both}", both.repeat(3)), &format!("{both} ")),
            "a"
        );
        // Nine indicators are four flags and a half one, which is a cluster too.
        assert_eq!(
            trim(&format!("{}\u{1F1E9}", both.repeat(4)), "\u{1F1E9}"),
            both.repeat(4)
        );
        assert_eq!(
            trim(&format!("x\r\n{both}\r\n"), &format!("{both}\r\n")),
            "x"
        );
    }

    /// `split` with a positive limit reads the subject up to the limit's last
    /// separator and no further. The walk counts each byte read, so a line of
    /// many pieces costs the same steps as one with two.
    #[test]
    fn a_split_with_a_limit_visits_no_piece_past_its_limit() {
        let line = format!("key={}", "value=".repeat(4000));
        let ctx = Ctx::new(OutputSink::Sink);
        for (limit, kept) in [(1i64, 0usize), (2, 1), (3, 2)] {
            let walk = &mut super::Walk::new(&ctx, r"Core\Str::split");
            let (pieces, rest) = super::split_pieces(&line, "=", super::Case::Exact, limit, walk)
                .expect("the deadline has not passed");
            let read = super::POLL_STEPS - walk.until_poll;
            assert_eq!(pieces.count(), kept, "limit {limit}");
            assert!(rest.is_some(), "a positive limit leaves a remainder");
            assert!(
                read <= 64,
                "limit {limit} read {read} bytes of a line of {}",
                line.len()
            );
        }
        assert_eq!(split_at(&line, "=", 2), ["key", &line[4..]]);
        assert_eq!(split_at("a=b=c", "=", 2), ["a", "b=c"]);
        assert_eq!(split_at("abc", "=", 2), ["abc"]);
        assert_eq!(split_at("a=b=c", "=", 0), ["a=b=c"]);
        assert_eq!(split_at("a=b=c", "=", -1), ["a", "b"]);
    }

    /// A search that ignores case over plain ASCII folds each byte as it reads
    /// it, and builds no failure table. A letter outside ASCII that folds to an
    /// ASCII one is still found, by the table, and so is a match across it.
    #[test]
    fn a_search_that_ignores_case_builds_no_table_for_plain_text() {
        let ctx = Ctx::new(OutputSink::Sink);
        let walk = &mut super::Walk::new(&ctx, r"Core\Str::indexOf");
        let built = || super::TABLES_BUILT.with(std::cell::Cell::get);
        let before = built();
        let find = |hay: &str, needle: &str, walk: &mut super::Walk<'_>| {
            super::find_from(hay, needle, super::Case::Fold, walk)
                .expect("the deadline has not passed")
        };
        let rfind = |hay: &str, needle: &str, walk: &mut super::Walk<'_>| {
            super::rfind_from(hay, needle, super::Case::Fold, walk)
                .expect("the deadline has not passed")
                .map(|(at, _)| at)
        };
        assert_eq!(
            find("Content-Type: text", "content-TYPE", walk),
            Some((0, 12))
        );
        assert_eq!(find("aaaab", "AAB", walk), Some((2, 3)));
        assert_eq!(find("abc", "abd", walk), None);
        assert_eq!(find("a\r\nb", "\r", walk), None);
        assert_eq!(rfind("abAB", "ab", walk), Some(2));
        assert_eq!(rfind("baaaa", "BAA", walk), Some(0));
        assert_eq!(rfind("abc", "x", walk), None);
        assert_eq!(built(), before, "a plain-ASCII search built a table");
        // The Kelvin sign folds to `k`, so the table finds it.
        assert_eq!(find("my \u{212A}ey", "KEY", walk), Some((3, 5)));
        assert_eq!(find("keep \u{e9} key", "KEY", walk), Some((8, 3)));
        assert_eq!(rfind("\u{212A}ey ab", "KEY", walk), Some(0));
        assert_eq!(rfind("ab \u{212A}ey", "key", walk), Some(3));
        assert_eq!(rfind("key \u{e9} ab", "KEY", walk), Some(0));
        // A needle of the longest plain length still scans in linear steps.
        let haystack = "a".repeat(1 << 14);
        let needle = format!("{}B", "A".repeat(super::ASCII_NEEDLE - 1));
        let mut steps = 0usize;
        let found =
            super::find_counted(&haystack, 0, &needle, super::Case::Fold, walk, &mut || {
                steps += 1
            })
            .expect("the deadline has not passed");
        assert_eq!(found, None);
        assert!(steps <= 2 * (haystack.len() + 1), "{steps} steps");
    }

    /// `rule:http-server/time-is-bounded-inside-a-helper`: every member that
    /// searches or compares a caller-sized string polls the deadline. Under an
    /// expired deadline, each one over a subject of 16 poll intervals is the
    /// deadline's FATAL, in every mode it has.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "searches 1 MiB in about thirty ways, which Miri runs for minutes"
    )]
    fn every_search_and_compare_stops_at_an_expired_deadline() {
        let large = s(&"a".repeat(16 * super::POLL_STEPS));
        let needle = s("b");
        let table = pairs(&[("b", "c")]);
        let mut calls: Vec<(&str, nvs_runtime::Helper, Vec<Value>)> = Vec::new();
        let mut add = |member, function: nvs_runtime::Helper, args: Vec<Value>| {
            calls.push((member, function, args));
        };
        for (fold, letter) in [(false, false), (true, false), (false, true)] {
            let flagged = Value::bool(fold || letter);
            let (fold, letter) = (Value::bool(fold), Value::bool(letter));
            add(
                "contains",
                super::nvs_core_str_contains::HELPER,
                vec![large, needle, fold, letter],
            );
            for limit in [i64::MAX, -1] {
                add(
                    "split",
                    super::nvs_core_str_split::HELPER,
                    vec![large, needle, Value::int(limit), fold, letter],
                );
            }
            add(
                "countOf",
                super::nvs_core_str_count_of::HELPER,
                vec![large, needle, fold, letter],
            );
            let every = Value::uint(u64::MAX);
            let args = vec![large, needle, needle, fold, letter, every];
            add("replace", super::nvs_core_str_replace::HELPER, args);
            let args = vec![large, table, fold, letter];
            add("replaceAll", super::nvs_core_str_replace_all::HELPER, args);
            let args = vec![large, needle, Value::int(0), fold, letter];
            add("indexOf", super::nvs_core_str_index_of::HELPER, args);
            let args = vec![large, large, fold, letter];
            add("equals", super::nvs_core_str_equals::HELPER, args);
            let args = vec![large, needle, Value::int(i64::MAX), fold, letter];
            add(
                "lastIndexOf",
                super::nvs_core_str_last_index_of::HELPER,
                args,
            );
            add(
                "before",
                super::nvs_core_str_before::HELPER,
                vec![large, needle, flagged, fold, letter],
            );
            add(
                "after",
                super::nvs_core_str_after::HELPER,
                vec![large, needle, flagged, fold, letter],
            );
            for natural in [false, true] {
                let args = vec![large, large, fold, letter, Value::bool(natural)];
                add("compare", super::nvs_core_str_compare::HELPER, args);
            }
        }
        for (member, function, args) in &calls {
            let mut ctx = Ctx::buffered();
            ctx.expire_deadline();
            assert_eq!(
                call(*function, &mut ctx, args).map(|_| ()),
                Err(nvs_runtime::FATAL),
                "{member} with {} arguments",
                args.len()
            );
        }
        for value in [large, needle, table] {
            #[expect(
                unsafe_code,
                reason = "this test owns the one reference it built for each \
                          argument, and the helpers borrowed them"
            )]
            unsafe {
                drop(OwnedValue::from_raw(value));
            }
        }
    }

    /// A plain search walks a long haystack in overlapping windows. The result
    /// is the same as one `str::find` or `str::rfind` over the whole, for a
    /// needle at every offset near a window's end, with two-byte characters
    /// around it, and for a needle longer than a window.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "searches 200 KiB many times, which Miri runs for minutes"
    )]
    fn a_windowed_plain_search_finds_what_one_search_finds() {
        let ctx = Ctx::new(OutputSink::Sink);
        let walk = &mut super::Walk::new(&ctx, r"Core\Str::indexOf");
        let window = super::SEARCH_WINDOW;
        let filler = "a\u{e9}".repeat(2 * window);
        let long = "q".repeat(window + 5);
        for needle in ["\u{e9}b\u{e9}", "b", long.as_str()] {
            let span = window.max(needle.len()) + needle.len();
            for edge in [span, 2 * span - needle.len(), filler.len() - span] {
                let near_end = needle.len().saturating_sub(4)..needle.len() + 4;
                for shift in (0..8).chain(near_end) {
                    let at = super::boundary_at_or_before(&filler, edge - shift);
                    let haystack = format!("{}{needle}{}", &filler[..at], &filler[at..]);
                    let twice = format!("{haystack}{needle}");
                    for text in [&haystack, &twice, &filler] {
                        assert_eq!(
                            super::plain_find(text, needle, walk).expect("no deadline"),
                            text.find(needle),
                            "find at {at}, needle of {} bytes",
                            needle.len()
                        );
                        assert_eq!(
                            super::plain_rfind(text, needle, walk).expect("no deadline"),
                            text.rfind(needle),
                            "rfind at {at}, needle of {} bytes",
                            needle.len()
                        );
                    }
                }
            }
        }
    }

    /// `codePoints` answers scalar values, not clusters: a combining mark and
    /// each half of a flag are their own element, both ends of the scalar
    /// range and both sides of the surrogate gap come back as written, and the
    /// empty string is no elements.
    // covers: Core\Str::codePoints
    #[test]
    fn code_points_answers_scalar_values_so_a_cluster_can_be_several() {
        let points = |subject: &str| {
            let answer = run(super::nvs_core_str_code_points::HELPER, &[s(subject)])
                .expect("codePoints never fails");
            let numbers: Vec<u64> =
                super::Elements::of(answer.array_ptr().expect("`codePoints` returns an array"))
                    .map(|point| point.as_uint().expect("a code point is a uint"))
                    .collect();
            #[expect(
                unsafe_code,
                reason = "the case owns the one reference `codePoints` returned"
            )]
            unsafe {
                drop(OwnedValue::from_raw(answer));
            }
            numbers
        };
        assert_eq!(points("Hi \u{20ac}"), [72, 105, 32, 8364]);
        assert_eq!(points("\u{e9}"), [0xe9]);
        assert_eq!(points("e\u{301}"), [0x65, 0x301]);
        assert_eq!(points("\u{1f1e9}\u{1f1ea}"), [0x1f1e9, 0x1f1ea]);
        assert_eq!(
            points("\u{0}\u{d7ff}\u{e000}\u{10ffff}"),
            [0, 0xd7ff, 0xe000, 0x10ffff]
        );
        assert!(points("").is_empty());
    }

    /// `fromCodePoint` builds one scalar value as UTF-8 of one to four bytes,
    /// both ends of the scalar range and both sides of the surrogate gap
    /// included, and throws for a surrogate, for one past `0x10FFFF` and for
    /// the far end of `uint`.
    // covers: Core\Str::fromCodePoint
    #[test]
    fn from_code_point_builds_every_scalar_value_and_throws_for_the_rest() {
        let built = |point: u64| {
            taken(
                run(
                    super::nvs_core_str_from_code_point::HELPER,
                    &[Value::uint(point)],
                )
                .expect("a scalar value is built"),
            )
        };
        assert_eq!(built(72), "H");
        assert_eq!(built(0xe9), "\u{e9}");
        assert_eq!(built(0x20ac), "\u{20ac}");
        assert_eq!(built(0x1f600), "\u{1f600}");
        assert_eq!(built(0), "\u{0}");
        assert_eq!(built(0xd7ff), "\u{d7ff}");
        assert_eq!(built(0xe000), "\u{e000}");
        assert_eq!(built(0x10ffff), "\u{10ffff}");
        assert_eq!(built(0x10ffff).len(), 4);
        for refused in [0xd800, 0xdfff, 0x11_0000, u64::MAX] {
            assert!(
                run(
                    super::nvs_core_str_from_code_point::HELPER,
                    &[Value::uint(refused)]
                )
                .is_err()
            );
        }
        assert!(
            run(
                super::nvs_core_str_from_code_point::HELPER,
                &[Value::int(-1)]
            )
            .is_err()
        );
    }

    /// `fromCodePoints` is `codePoints`' inverse over a combining mark and a
    /// flag's two halves, builds `""` from no elements, and throws for a
    /// surrogate or one past `0x10FFFF` however late in the list it comes.
    // covers: Core\Str::fromCodePoints
    #[test]
    fn from_code_points_inverts_code_points_and_throws_for_any_bad_element() {
        let points = |numbers: &[u64]| {
            let mut array = NvsArray::new();
            for &number in numbers {
                array.append(Value::uint(number));
            }
            run(
                super::nvs_core_str_from_code_points::HELPER,
                &[Value::array(array)],
            )
        };
        let built = |numbers: &[u64]| taken(points(numbers).expect("scalar values are built"));
        assert_eq!(built(&[72, 105, 32, 0x20ac]), "Hi \u{20ac}");
        assert_eq!(built(&[0x65, 0x301]), "e\u{301}");
        assert_eq!(built(&[0x1f1e9, 0x1f1ea]), "\u{1f1e9}\u{1f1ea}");
        assert_eq!(
            built(&[0, 0xd7ff, 0xe000, 0x10ffff]),
            "\u{0}\u{d7ff}\u{e000}\u{10ffff}"
        );
        assert_eq!(built(&[]), "");
        assert!(points(&[0xd800]).is_err());
        assert!(points(&[65, 66, 67, 0x11_0000]).is_err());
        assert!(points(&[65, 0xdfff, 67]).is_err());
    }

    /// `format` fills a template from the variadic array the call site
    /// builds, pads by characters rather than bytes, reads a `%2$s` position,
    /// and throws for a missing, an unused or an unknown placeholder and for a
    /// width no process could hold, rather than aborting on the allocation.
    // covers: Core\Str::format
    #[test]
    fn format_fills_a_template_and_throws_for_a_mismatch_or_an_impossible_width() {
        let formatted = |template: &str, arguments: Vec<Value>| {
            let mut array = NvsArray::new();
            for argument in arguments {
                array.append(argument);
            }
            run(
                super::nvs_core_str_format::HELPER,
                &[s(template), Value::array(array)],
            )
        };
        let filled = |template: &str, arguments: Vec<Value>| {
            taken(formatted(template, arguments).expect("the template fits its arguments"))
        };
        assert_eq!(
            filled("%s has %d items", vec![s("the cart"), Value::int(3)]),
            "the cart has 3 items"
        );
        assert_eq!(
            filled("[%5s|%-3s]", vec![s("\u{e9}"), s("a")]),
            "[    \u{e9}|a  ]"
        );
        assert_eq!(
            filled("%2$s %1$s", vec![s("world"), s("hello")]),
            "hello world"
        );
        assert_eq!(
            filled(
                "%.2f|%05d|%x",
                vec![Value::float(1234.5), Value::int(-42), Value::int(255)]
            ),
            "1234.50|-0042|ff"
        );
        assert_eq!(filled("100%%", vec![]), "100%");
        assert!(formatted("%s %s", vec![s("a")]).is_err());
        assert!(formatted("%s", vec![s("a"), s("b")]).is_err());
        assert!(formatted("%q", vec![s("a")]).is_err());
        assert!(formatted("%9223372036854775808s", vec![s("a")]).is_err());
        assert!(formatted("%.18446744073709551615f", vec![Value::float(1.5)]).is_err());
    }
}
