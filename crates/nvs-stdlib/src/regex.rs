//! `Core\Regex`, over `rule:core-classes/regex-two-tiers`'s two engines.
//!
//! That rule is the specification and this module is its implementation; nothing
//! about *why* the tiers exist is restated here.
//!
//! # The two crates, and why these two
//!
//! The choice of these two crates is settled, not made here — what belongs
//! here is what each one is doing:
//!
//! * **`regex`** is `rule:core-classes/regex-two-tiers`'s linear tier. A finite-automata engine with
//!   no backtracking to exhaust, so [`Compiled::Linear`] needs no budget and
//!   is given none.
//! * **`fancy-regex`** is that rule's backtracking tier, reached only by a pattern
//!   the linear engine cannot express. It is built *on* `regex` — it delegates
//!   every non-fancy sub-expression to it — so the two agree on syntax, on
//!   Unicode tables and on what a character class means, which two unrelated
//!   engines would not. That shared core is the reason this pair rather than,
//!   say, `pcre2` behind a C shim: `rule:packaging/a-c-dependency-answers-two-questions`'s second question asks what a
//!   C dependency buys, and the answer here would be a *second* opinion about
//!   pattern syntax, which is what `rule:core-classes/regex-two-tiers` exists to avoid.
//!
//! # Tiering happens while checking for a literal, at the first call otherwise
//!
//! `rule:core-classes/regex-compile-time-tiering` makes a **literal** pattern's tier a compile-time fact, over
//! `rule:expressions/intrinsic-constant-arguments`'s
//! literal-folding mechanism: `nvs_types::intrinsics` runs [`validate`] on the
//! literal, refuses a malformed one as a compile error, and records the tier it
//! landed in. An assembled pattern takes the run-time path in [`compiled`]:
//! the linear engine is offered the pattern first and the backtracking engine
//! gets it only if the linear engine's *parser* refused a construct, which is
//! [`build`]'s routing rule and the one place that decision lives. Both paths
//! answer the same tier for the same text, and the checker's answer reaches the
//! call it was settled at: [`crate::registry::PREPARED_MEMBERS`] hands
//! `compile` the tier as a constant argument, so the first
//! compile of a backtracking pattern in a process goes straight to the engine
//! that can express it instead of deriving the routing a second time. Under
//! `[regex] backtracking = "deny"` the checker refuses a backtracking literal,
//! and [`compiled_prepared`] throws for an assembled one.
//!
//! # What a compiled pattern costs, and where it is held
//!
//! Compiling is orders of magnitude more expensive than matching, and the
//! class's own members take a pattern by value at every call — so
//! `Regex::matches($line, "^\\d+$")` inside a loop would recompile per
//! iteration. [`compiled`] therefore memoizes, in a **thread-local** cache of
//! at most [`CACHE_CAPACITY`] entries.
//!
//! Thread-local is not a compromise here: the runtime is thread-per-core and
//! shared-nothing, so a per-thread cache needs no lock on the hot path and
//! cannot become cross-request state
//! (`rule:concurrency/cross-request-state-is-explicit`
//! forbids that) — a compiled pattern is derived from the pattern text and
//! its flags alone, observable only as speed.
//!
//! **What it spends:** one compiled program per distinct pattern per core,
//! bounded at [`CACHE_CAPACITY`] entries and [`CACHE_BYTES`], which is
//! O(cache) rather than O(requests served). A full cache evicts the entry used
//! least recently, so a program's hot patterns survive a stream of one-off
//! ones. What that costs a hit is one counter written into the entry the hit
//! already read; the scan for the oldest entry runs beside a compile, or
//! where a search made its program larger. Each entry spends two `usize` and
//! one `u64` on that bookkeeping.
//!
//! **The bytes are counted and not guessed.** A program keeps the tables its
//! searches filled, which take up to megabytes and grow with the subject. So
//! an entry counts what its compile allocated and, after each call, what the
//! engine added to its tables (`regex_automata::util::poll::grown`).
//!
//! **A hit answers what a miss would.** Each entry keeps the capture-table
//! bytes [`search_cost`] priced when it was built, and every use asks the
//! request's memory ceiling for them, so a request whose limit is too low is
//! refused on a warm core exactly as on a cold one. The key carries whether the
//! compiler forced the backtracking tier ([`compiled_prepared`]), so a plain
//! call never runs on a program its own routing would not have built.
//!
//! **Whose bytes they are, and the bound on that.** A compiled program is
//! charged to the request that compiled it and outlives that request, so the
//! one whose miss evicts an entry is credited with the program an earlier
//! request paid for: its `Ctx::memory_used` reading falls by that much, and
//! the `[limits] memory` ceiling armed against that reading gives it that much
//! extra headroom. All of it together is at most [`CACHE_BYTES`], and the core
//! holds no more than before, because the evicted bytes are free.
//! No accounting bracket takes that away. [`CACHE`]
//! hands out an `Rc` the calling request holds too, so
//! `nvs_runtime::budget::Detached` — which asks a store for symmetry, the
//! allocation and the release on one balance — has no pair to take, and
//! bracketing the compile the way `Core\Cache`'s tier is bracketed would leave
//! the last `Rc`'s drop the request's, which is the same credit with no bound
//! on it at all.
//!
//! **A client may choose what is cached.** `Core\Regex::quote` takes a
//! `tainted` text and returns one a pattern may contain, so a search box makes
//! a new program per search. [`CACHE_BYTES`] is there for that.
//!
//! # The callback that is not `($value, $key)`
//!
//! `replaceWith`'s callback is `callable(Match): string`, the one place a
//! `Core` callback does not receive `($value, $key)`
//! (`rule:core-api/callback-receives-value-and-key`): a match is one value
//! with named parts, not a pair. Filtering an array by a pattern has no member;
//! it is `Arr::filter($a, fn($v) => Regex::matches($v, $p))`.

use std::borrow::Cow;
use std::cell::{OnceCell, RefCell};
use std::rc::Rc;

use nvs_runtime::{Ctx, Fault, HelperResult, NvsArray, NvsStr, OwnedValue, Tag, Value};

use crate::granularity::{Cursor, DEFAULT};
use crate::registry::{
    ClassDoc, Const, CoreClass, CoreMethod, CoreOption, CoreTy, ErrorDoc, MethodDoc, ParamDoc,
    Qual, TextOrigin,
};

// ============================================================================
// Registration — this class's rows, and where its symbols live
// ============================================================================

/// This class's own name, for the rosters keyed on one.
pub const NAME: &str = r"Core\Regex";

/// `Core\Regex`'s registry rows, all eight of them.
///
/// The four members of a `Match` are [`MATCH`]'s own roster, not this one.
// rank: 70
pub const CLASS: CoreClass = CoreClass {
    properties: &[],
    name: NAME,
    doc: Some(&CARD),
    methods: &[
        CoreMethod {
            name: "compile",
            names: &["pattern"],
            params: &[CoreTy::Text(Qual::Sink), CoreTy::Options(COMPILE_OPTIONS)],
            defaults: &[],
            return_ty: CoreTy::Instance(PATTERN_NAME),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_regex_compile",
            doc: Some(&COMPILE_DOC),
        },
        CoreMethod {
            name: "matches",
            names: &["subject", "pattern"],
            params: &[
                CoreTy::Text(Qual::Neutral),
                CoreTy::Union(PATTERN_OR_STRING),
            ],
            defaults: &[],
            return_ty: CoreTy::Bool,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_regex_matches",
            doc: Some(&MATCHES_DOC),
        },
        CoreMethod {
            name: "match",
            names: &["subject", "pattern"],
            params: &[
                CoreTy::Text(Qual::Contagious),
                CoreTy::Union(PATTERN_OR_STRING),
                CoreTy::Options(MATCH_OPTIONS),
            ],
            defaults: &[],
            return_ty: CoreTy::Nullable(&CoreTy::Instance(MATCH_NAME)),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_regex_match",
            doc: Some(&MATCH_DOC),
        },
        CoreMethod {
            name: "matchAll",
            names: &["subject", "pattern"],
            params: &[
                CoreTy::Text(Qual::Contagious),
                CoreTy::Union(PATTERN_OR_STRING),
            ],
            defaults: &[],
            return_ty: CoreTy::Array(&CoreTy::Instance(MATCH_NAME)),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_regex_match_all",
            doc: Some(&MATCH_ALL_DOC),
        },
        CoreMethod {
            name: "replace",
            names: &["subject", "pattern", "replacement"],
            params: &[
                CoreTy::Text(Qual::Contagious),
                CoreTy::Union(PATTERN_OR_STRING),
                // The replacement is a template (`$1`, `${name}`, `$$`), which
                // is one more grammar, so it is a sink
                // (`rule:security/every-grammar-is-a-sink`). Text from outside
                // goes in through `replaceWith`'s function.
                CoreTy::Text(Qual::Sink),
                CoreTy::Options(REPLACE_OPTIONS),
            ],
            defaults: &[],
            return_ty: CoreTy::Str,
            text: TextOrigin::Derived,
            symbol: "nvs_core_regex_replace",
            doc: Some(&REPLACE_DOC),
        },
        CoreMethod {
            name: "replaceWith",
            names: &["subject", "pattern", "fn"],
            params: &[
                // The function reads the subject back through a `Core\Regex\Match`, whose text has
                // no mark. So a `tainted` subject does not compile, as in `match` and `matchAll`.
                CoreTy::Text(Qual::Sink),
                CoreTy::Union(PATTERN_OR_STRING),
                CoreTy::CallableSig(&[CoreTy::Instance(MATCH_NAME)], &CoreTy::Str),
                CoreTy::Options(REPLACE_OPTIONS),
            ],
            defaults: &[],
            return_ty: CoreTy::Str,
            text: TextOrigin::Derived,
            symbol: "nvs_core_regex_replace_with",
            doc: Some(&REPLACE_WITH_DOC),
        },
        CoreMethod {
            name: "split",
            names: &["subject", "pattern"],
            params: &[
                CoreTy::Text(Qual::Contagious),
                CoreTy::Union(PATTERN_OR_STRING),
                CoreTy::Options(SPLIT_OPTIONS),
            ],
            defaults: &[],
            return_ty: CoreTy::Array(&CoreTy::Str),
            text: TextOrigin::Derived,
            symbol: "nvs_core_regex_split",
            doc: Some(&SPLIT_DOC),
        },
        CoreMethod {
            name: "quote",
            names: &["text"],
            params: &[CoreTy::Text(Qual::Launder)],
            defaults: &[],
            return_ty: CoreTy::Str,
            text: TextOrigin::Derived,
            symbol: "nvs_core_regex_quote",
            doc: Some(&QUOTE_DOC),
        },
    ],
    instance: &[],
    slots: &[],
    constants: &[],
};

/// `Core\Regex`'s class card — `rule:core-api/reference-card`.
const CARD: ClassDoc = ClassDoc {
    short: "Finds, extracts, replaces and splits text with regular expressions. Every method \
            takes a pattern as a `string` or as a `Core\\Regex\\Pattern` that `compile` \
            returns.",
};

/// `Core\Regex::compile`'s reference card — `rule:core-api/reference-card`.
const COMPILE_DOC: MethodDoc = MethodDoc {
    short: "Compiles a regular expression once, with options, and returns a \
            `Core\\Regex\\Pattern`. You can pass the `Pattern` to every `Core\\Regex` method \
            that takes a pattern.",
    params: &[
        ParamDoc {
            name: "pattern",
            desc: "The regular expression, with no delimiters. A `tainted` string does not \
                   compile here. Use `Core\\Regex::quote` to match a user's text literally.",
            shape: &[],
        },
        ParamDoc {
            name: "caseInsensitive",
            desc: "`true` makes letters match in upper and lower case. The default is `false`.",
            shape: &[],
        },
        ParamDoc {
            name: "multiline",
            desc: "`true` makes `^` and `$` match at the start and end of every line. The \
                   default is `false`.",
            shape: &[],
        },
        ParamDoc {
            name: "dotAll",
            desc: "`true` makes `.` match a newline too. The default is `false`.",
            shape: &[],
        },
        ParamDoc {
            name: "ungreedy",
            desc: "`true` makes `*` and `+` match as little as possible, and `*?` as much as \
                   possible. The default is `false`.",
            shape: &[],
        },
    ],
    ret: "The compiled `Core\\Regex\\Pattern`. The pattern is checked here, so a mistake in it \
          throws at this line and not at its first use.",
    errors: &[ErrorDoc {
        error: "RuntimeError",
        desc: "`$pattern` is not a valid regular expression. The message contains the pattern.",
    }],
};

/// `Core\Regex::matches`'s reference card — `rule:core-api/reference-card`.
const MATCHES_DOC: MethodDoc = MethodDoc {
    short: "Checks whether `$pattern` matches anywhere in `$subject`. The match can be at any \
            position. Write `^` and `$` in the pattern to match the whole text.",
    params: &[
        ParamDoc {
            name: "subject",
            desc: "The text to search.",
            shape: &[],
        },
        ParamDoc {
            name: "pattern",
            desc: "A `Core\\Regex\\Pattern` from `Core\\Regex::compile`, or a pattern string with \
                   no options. A `tainted` string (text from outside the program, \
                   such as from a request) does not compile here.",
            shape: &[],
        },
    ],
    ret: "`true` if the text contains at least one match, and `false` if it does not.",
    errors: &[ErrorDoc {
        error: "RuntimeError",
        desc: "`$pattern` is not a valid regular expression, or matching it against `$subject` \
               needs more steps than the setting `[limits] max_regex_steps` allows.",
    }],
};

/// `Core\Regex::matchAll`'s reference card — `rule:core-api/reference-card`.
const MATCH_ALL_DOC: MethodDoc = MethodDoc {
    short: "Finds every match of `$pattern` in `$subject` and returns them as an array of \
            `Core\\Regex\\Match`. The matches do not overlap, and they are in the order they \
            appear in the text.",
    params: &[
        ParamDoc {
            name: "subject",
            desc: "The text to search.",
            shape: &[],
        },
        ParamDoc {
            name: "pattern",
            desc: "A `Core\\Regex\\Pattern` from `Core\\Regex::compile`, or a pattern string with \
                   no options. A `tainted` string (text from outside the program, \
                   such as from a request) does not compile here.",
            shape: &[],
        },
    ],
    ret: "One `Core\\Regex\\Match` for each match, from left to right. The array is empty if \
          there is no match.",
    errors: &[ErrorDoc {
        error: "RuntimeError",
        desc: "`$pattern` is not a valid regular expression, or matching it against `$subject` \
               needs more steps than the setting `[limits] max_regex_steps` allows.",
    }],
};

/// `Core\Regex::replace`'s reference card — `rule:core-api/reference-card`.
const REPLACE_DOC: MethodDoc = MethodDoc {
    short: "Replaces every match of `$pattern` in `$subject` with `$replacement`, and returns \
            the new text. In `$replacement`, `$1` is the text of group 1 and `$0` is the whole \
            match.",
    params: &[
        ParamDoc {
            name: "subject",
            desc: "The text to search.",
            shape: &[],
        },
        ParamDoc {
            name: "pattern",
            desc: "A `Core\\Regex\\Pattern` from `Core\\Regex::compile`, or a pattern string with \
                   no options. A call with a `tainted` string (text from outside the program, \
                   such as from a request) does not compile.",
            shape: &[],
        },
        ParamDoc {
            name: "replacement",
            desc: "The text that replaces each match. `$1` to `$99` insert a numbered group, and \
                   `${name}` inserts a named group. Write `${1}0` when a digit follows the \
                   group. `$$` is one `$`. A group the pattern does not have inserts nothing. \
                   `\\1` does not insert a group, and these two characters are written as they \
                   are. A call with a `tainted` string does not compile. To insert text from \
                   outside, use `Core\\Regex::replaceWith`. There, a function returns the text to \
                   insert.",
            shape: &[],
        },
        ParamDoc {
            name: "limit",
            desc: "How many matches to replace, counted from the start of the text. The default \
                   is every match. `0` replaces nothing.",
            shape: &[],
        },
    ],
    ret: "The text with the matches replaced. It is the same text if there is no match.",
    errors: &[ErrorDoc {
        error: "RuntimeError",
        desc: "`$pattern` is not a valid regular expression, or matching it against `$subject` \
               needs more steps than the setting `[limits] max_regex_steps` allows.",
    }],
};

/// `Core\Regex::replaceWith`'s reference card — `rule:core-api/reference-card`.
const REPLACE_WITH_DOC: MethodDoc = MethodDoc {
    short: "Replaces every match of `$pattern` in `$subject` with the text your function \
            returns for that match, and returns the new text. The function gets one \
            `Core\\Regex\\Match`.",
    params: &[
        ParamDoc {
            name: "subject",
            desc: "The text to search. A `tainted` string (text from outside the program, such as \
                   from a request) does not compile here. Your function would get the matched text \
                   as a normal `string`, and could use it without a check. To search a \
                   `tainted` string, use `Core\\Regex::replace`.",
            shape: &[],
        },
        ParamDoc {
            name: "pattern",
            desc: "A `Core\\Regex\\Pattern` from `Core\\Regex::compile`, or a pattern string with \
                   no options. A `tainted` string does not compile here.",
            shape: &[],
        },
        ParamDoc {
            name: "fn",
            desc: "A function that gets one `Core\\Regex\\Match` and returns a `string`. It is \
                   called once for each match, from left to right. The text it returns is \
                   inserted unchanged. If it contains `$1`, the new text contains `$1` too, and \
                   not the text of group 1.",
            shape: &[],
        },
        ParamDoc {
            name: "limit",
            desc: "How many matches to replace, counted from the start of the text. The default \
                   is every match. `0` replaces nothing. The function is not called for a match \
                   after the limit.",
            shape: &[],
        },
    ],
    ret: "The text with the matches replaced. It is the same text if there is no match. If the \
          new text does not fit in the memory limit, the request stops. A `catch` cannot catch \
          that.",
    errors: &[ErrorDoc {
        error: "RuntimeError",
        desc: "`$pattern` is not a valid regular expression. It is also thrown when the search \
               needs more steps than the setting `[limits] max_regex_steps` allows.",
    }],
};

/// `Core\Regex::split`'s reference card — `rule:core-api/reference-card`.
const SPLIT_DOC: MethodDoc = MethodDoc {
    short: "Splits `$subject` at every match of `$pattern`, and returns the pieces as an \
            array. The matches are not part of any piece.",
    params: &[
        ParamDoc {
            name: "subject",
            desc: "The text to split.",
            shape: &[],
        },
        ParamDoc {
            name: "pattern",
            desc: "A `Core\\Regex\\Pattern` from `Core\\Regex::compile`, or a pattern string with \
                   no options. A `tainted` string (text from outside the program, \
                   such as from a request) does not compile here.",
            shape: &[],
        },
        ParamDoc {
            name: "limit",
            desc: "The largest number of pieces. The last piece contains the rest of the text. \
                   A negative number removes that many pieces from the end. `0` returns the \
                   whole text as one piece. The default is no limit.",
            shape: &[],
        },
        ParamDoc {
            name: "keepEmpty",
            desc: "Whether empty pieces are kept. The default is `true`. With `false`, empty \
                   pieces are removed after `limit` is applied.",
            shape: &[],
        },
    ],
    ret: "The pieces, from left to right. If there is no match, the array has one piece: the \
          whole text.",
    errors: &[ErrorDoc {
        error: "RuntimeError",
        desc: "`$pattern` is not a valid regular expression, or matching it against `$subject` \
               needs more steps than the setting `[limits] max_regex_steps` allows.",
    }],
};

/// `Core\Regex::quote`'s reference card — `rule:core-api/reference-card`.
const QUOTE_DOC: MethodDoc = MethodDoc {
    short: "Puts a `\\` before every character that has a special meaning in a pattern. The \
            result is a pattern that matches `$text` exactly. A `tainted` text is allowed \
            here, and the result can be used as a pattern.",
    params: &[ParamDoc {
        name: "text",
        desc: "The text to match exactly.",
        shape: &[],
    }],
    ret: "The escaped pattern. A text with no special characters is returned unchanged. `&` \
          and `~` are escaped, and `!`, `:`, `<`, `=`, `>` and `/` are not.",
    errors: &[],
};

/// `Core\Regex\Pattern`'s fully-qualified name, written once — see
/// [`MATCH_NAME`] for why.
const PATTERN_NAME: &str = r"Core\Regex\Pattern";

/// `Core\Regex\Pattern` — a pattern plus the four compilation
/// flags, which is what PCRE's `/…/imsU` delimiter-and-modifier syntax carried
/// and Novis has no syntax for.
///
/// **Two slots and no member of its own.** A `Pattern` is a *handle*: nothing
/// asks it a question, and every one of `Core\Regex`'s matching members takes one where
/// it also takes a plain `string`. So its state is read by `Core\Regex`'s
/// members rather than by its own, which is the one carve-out in
/// `registry`'s `a_class_with_slots_has_instance_members_and_the_reverse` and
/// is named there.
///
/// The slots are the pattern **as the program wrote it** and the flags as a
/// bitmask, not a compiled program: [`crate::instance`]'s first decision is
/// that a `Core` instance holds only values Novis already holds, and the
/// compiled form lives in this module's per-core cache, which
/// [`compiled`] reaches with exactly this pair. Keeping the original text
/// rather than the flag-folded one ([`effective`]) is what lets a throw quote
/// what the call site wrote.
///
/// **What it spends:** one object, two slots and one `string` copy of the
/// pattern per `compile` call, charged to the request. The compiled program it
/// stands for is the cache's, shared by every call that names the same pair.
// rank: 90
pub const PATTERN: CoreClass = CoreClass {
    properties: &[],
    name: PATTERN_NAME,
    doc: Some(&PATTERN_CARD),
    methods: &[],
    instance: &[],
    slots: &["pattern", "flags"],
    constants: &[],
};

/// `Core\Regex\Pattern`'s class card — `rule:core-api/reference-card`.
const PATTERN_CARD: ClassDoc = ClassDoc {
    short: "A regular expression and its options, which `Core\\Regex::compile` returns. You can \
            pass it to every `Core\\Regex` method that takes a pattern string.",
};

/// [`PATTERN`]'s `pattern` slot, by index — see [`GROUPS_SLOT`].
const PATTERN_TEXT_SLOT: usize = 0;

/// [`PATTERN`]'s `flags` slot, by index — see [`GROUPS_SLOT`].
const PATTERN_FLAGS_SLOT: usize = 1;

/// The `Pattern|string $pattern` parameter, written once because five members
/// declare it — a compiled handle, or the text of one taken at its defaults.
///
/// Both spellings are the same question asked twice, which is why the
/// signature admits either: `Regex::matches($s, "^\\d+$")` needs no handle at all, and
/// `Regex::compile` exists for the call that wants flags or wants the
/// pattern's validity checked at one place. [`pattern_of`] is where the two
/// meet again.
///
/// Its `string` half is `rule:security/unclassified-parameter-refuses-tainted`'s **sink**: a pattern is one of `rule:core-api/shape-rules`
/// R11's four grammars, so its content becomes an instruction the engine
/// executes and a `tainted` one is refused at the call. `Core\Regex::quote` is
/// the [`Qual::Launder`] that answers for it. That arm is the whole union's
/// classification — [`CoreTy::Union`] folds its arms — so these rows refuse a
/// tainted pattern by the mark written here, exactly as `compile`'s own
/// `string` parameter does, rather than by the default an unclassified
/// parameter gets.
const PATTERN_OR_STRING: &[CoreTy] = &[CoreTy::Instance(PATTERN_NAME), CoreTy::Text(Qual::Sink)];

/// `Core\Regex::compile`'s four flags, all defaulting to off.
///
/// Named options rather than a modifier string, because `/…/imsU` is a second
/// grammar inside a string literal that nothing can check: a typo in it is a
/// silently different pattern, and a `x` PHP accepts and this table does not
/// would be silently dropped. The four are exactly PCRE's `i`, `m`, `s` and
/// `U`; `x` (extended) has no option because the whitespace it ignores is not
/// a thing an Novis pattern carries, and `u` (Unicode) is not optional — both
/// engines are Unicode-aware always.
const COMPILE_OPTIONS: &[CoreOption] = &[
    CoreOption {
        name: "caseInsensitive",
        ty: CoreTy::Bool,
        default: Const::Bool(false),
    },
    CoreOption {
        name: "multiline",
        ty: CoreTy::Bool,
        default: Const::Bool(false),
    },
    CoreOption {
        name: "dotAll",
        ty: CoreTy::Bool,
        default: Const::Bool(false),
    },
    CoreOption {
        name: "ungreedy",
        ty: CoreTy::Bool,
        default: Const::Bool(false),
    },
];

/// `{ caseInsensitive: true }` — PCRE's `i`.
const FLAG_CASE_INSENSITIVE: u8 = 1;

/// `{ multiline: true }` — PCRE's `m`.
const FLAG_MULTILINE: u8 = 1 << 1;

/// `{ dotAll: true }` — PCRE's `s`.
const FLAG_DOT_ALL: u8 = 1 << 2;

/// `{ ungreedy: true }` — PCRE's `U`.
const FLAG_UNGREEDY: u8 = 1 << 3;

/// No flag set at all, which is what a plain `string` pattern carries.
const NO_FLAGS: u8 = 0;

/// `Core\Regex\Match`'s fully-qualified name, written once — [`MATCH`]
/// declares it and every [`CoreTy::Instance`] naming it resolves against
/// [`crate::registry::CLASSES`], so the two cannot drift apart.
const MATCH_NAME: &str = r"Core\Regex\Match";

/// `Core\Regex\Match` — the first `Core`-owned instance, and the
/// shape that replaces `preg_match`'s `$matches` out-parameter (`rule:core-api/shape-rules` R3
/// forbids one) together with `PREG_OFFSET_CAPTURE`.
///
/// Four members over two slots, and no static member at all: a `Match` is only
/// ever produced by [`nvs_core_regex_match()`] or [`nvs_core_regex_match_all()`].
/// [`crate::instance`] owns what a `Core`-owned instance *is*; what belongs
/// here is what this one holds.
///
/// **The groups are materialized when the match is made, not when they are
/// asked for.** Slot `groups` is the whole `array<?string>` that
/// `groups()` answers with, and every other member reads it: `group(k)` is a
/// key lookup in it, `text()` is `group(0)`, and only `offset` is stored
/// beside it. The alternative — keeping the subject and each group's byte
/// range, and cutting a string per `group()` call — would make a `Match` cheap
/// to produce and repeatedly expensive to read, and would leave it holding a
/// reference to a subject the caller has otherwise finished with. **What it
/// spends:** one array plus one `string` per participating group (two for a
/// named one, which is stored under both its name and its number, exactly as
/// `preg_match` returns it), per match, charged to the request.
// rank: 80
pub const MATCH: CoreClass = CoreClass {
    properties: &[],
    name: MATCH_NAME,
    doc: Some(&MATCH_CARD),
    methods: &[],
    instance: &[
        CoreMethod {
            name: "group",
            names: &["group"],
            params: &[CoreTy::Union(&[CoreTy::Int, CoreTy::Text(Qual::Neutral)])],
            defaults: &[],
            return_ty: CoreTy::Nullable(&CoreTy::Str),
            text: TextOrigin::Derived,
            symbol: "nvs_core_regex_match_group",
            doc: Some(&MATCH_GROUP_DOC),
        },
        CoreMethod {
            name: "groups",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Array(&CoreTy::Nullable(&CoreTy::Str)),
            text: TextOrigin::Derived,
            symbol: "nvs_core_regex_match_groups",
            doc: Some(&MATCH_GROUPS_DOC),
        },
        CoreMethod {
            name: "offset",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Int,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_regex_match_offset",
            doc: Some(&MATCH_OFFSET_DOC),
        },
        CoreMethod {
            name: "text",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Str,
            text: TextOrigin::Derived,
            symbol: "nvs_core_regex_match_text",
            doc: Some(&MATCH_TEXT_DOC),
        },
    ],
    slots: &["groups", "offset"],
    constants: &[],
};

/// `Core\Regex\Match`'s class card — `rule:core-api/reference-card`.
const MATCH_CARD: ClassDoc = ClassDoc {
    short: "One match of a regular expression in a text. It has the matched text, the position \
            where the match starts and the text of each group. `Core\\Regex::match` and \
            `Core\\Regex::matchAll` return it.",
};

/// `Core\Regex\Match::group`'s reference card — `rule:core-api/reference-card`.
const MATCH_GROUP_DOC: MethodDoc = MethodDoc {
    short: "Returns the text of one group, by its number or by its name.",
    params: &[ParamDoc {
        name: "group",
        desc: "The number of the group, or its name. Group `0` is the whole match.",
        shape: &[],
    }],
    ret: "The text of the group. The result is `null` if the pattern has the group but this \
          match did not use it.",
    errors: &[ErrorDoc {
        error: "RuntimeError",
        desc: "The pattern has no group with this number or name.",
    }],
};

/// `Core\Regex\Match::groups`'s reference card — `rule:core-api/reference-card`.
const MATCH_GROUPS_DOC: MethodDoc = MethodDoc {
    short: "Returns the text of every group in one array. A named group is in the array twice: \
            under its name and under its number.",
    params: &[],
    ret: "An array with group `0` first. A group that this match did not use is in the array, \
          and its value is `null`.",
    errors: &[],
};

/// `Core\Regex\Match::offset`'s reference card — `rule:core-api/reference-card`.
const MATCH_OFFSET_DOC: MethodDoc = MethodDoc {
    short: "Returns the position in the text where the whole match starts. The position counts \
            characters, not bytes.",
    params: &[],
    ret: "The position of the first character of the match. A match at the start of the text is \
          at `0`.",
    errors: &[],
};

/// `Core\Regex\Match::text`'s reference card — `rule:core-api/reference-card`.
const MATCH_TEXT_DOC: MethodDoc = MethodDoc {
    short: "Returns the whole text that the pattern matched. This is the same text as \
            `group(0)`.",
    params: &[],
    ret: "The matched text. It is never `null`, but it can be an empty string.",
    errors: &[],
};

/// [`MATCH`]'s `groups` slot, by index — what every member below reads.
///
/// A constant rather than a `MATCH.slot("groups")` call at each use: the index
/// is fixed at compile time and the lookup is a string compare per member call.
/// `the_slot_constants_match_the_registered_layout` holds the two together.
const GROUPS_SLOT: usize = 0;

/// [`MATCH`]'s `offset` slot, by index — see [`GROUPS_SLOT`].
const OFFSET_SLOT: usize = 1;

/// `Core\Regex::match`'s `{ from?: int }` — the position in the subject to start
/// searching at, defaulting to its beginning.
///
/// A [`crate::granularity::DEFAULT`]-unit index, like every other `string`
/// position Novis takes or hands back, and negative counts from the end under
/// `rule:core-api/shape-rules` R8. It is
/// **not** `preg_match`'s `$offset`, which counts bytes and documents that a
/// value inside a multi-byte character is undefined behaviour.
///
/// The match is still made against the whole subject, so a look-behind or a
/// `^` sees what precedes `from` — the same treatment both engines' own
/// "search from" entry points give, and the only one under which
/// `Regex::match($s, $p, { from: $m->offset() + 1 })` finds the second match
/// rather than a different pattern's.
/// `Core\Regex::match`'s reference card (`rule:core-api/reference-card`) — the member that proves
/// [`ErrorDoc`], because it throws: both of its errors are the `RuntimeError`
/// [`compiled`] and [`budget_exhausted`] raise, and they are two entries
/// rather than one because a reader wants to know *when*.
const MATCH_DOC: MethodDoc = MethodDoc {
    short: "Finds the first match of `$pattern` in `$subject` and returns it as a \
            `Core\\Regex\\Match`. The `Match` has the matched text, each group and the position \
            of the match.",
    params: &[
        ParamDoc {
            name: "subject",
            desc: "The text to search.",
            shape: &[],
        },
        ParamDoc {
            name: "pattern",
            desc: "A `Core\\Regex\\Pattern` from `Core\\Regex::compile`, or a pattern string with \
                   no options. A `tainted` string (text from outside the program, \
                   such as from a request) does not compile here.",
            shape: &[],
        },
        ParamDoc {
            name: "from",
            desc: "The character position where the search starts. The default is `0`. A \
                   negative position counts from the end of `$subject`.",
            shape: &[],
        },
    ],
    ret: "The first `Core\\Regex\\Match` at or after `from`, or `null` if there is no match.",
    errors: &[ErrorDoc {
        error: "RuntimeError",
        desc: "`$pattern` is not a valid regular expression, or matching it against `$subject` \
               needs more steps than the setting `[limits] max_regex_steps` allows.",
    }],
};

const MATCH_OPTIONS: &[CoreOption] = &[CoreOption {
    name: "from",
    ty: CoreTy::Int,
    default: Const::Int(0),
}];

/// `Core\Regex::replace`'s `{ limit?: uint }` — how many matches to replace,
/// defaulting to `uint`'s maximum, which is "every one".
///
/// The same spelling, and the same reason, as `Core\Str::replace`'s: a
/// sentinel `0` would collide with the perfectly sensible "replace nothing"
/// a computed limit can produce, and [`Const`] has no `null` that a `uint`
/// option could carry.
const REPLACE_OPTIONS: &[CoreOption] = &[CoreOption {
    name: "limit",
    ty: CoreTy::Uint,
    default: Const::Uint(u64::MAX),
}];

/// `Core\Regex::split`'s `{ limit?: int, keepEmpty?: bool }`.
///
/// `limit` has **`Core\Str::split`'s three-sign rule**, which that member's
/// own docs state and this one does not repeat — one word, one meaning, across
/// the two members that carry it. [`nvs_core_regex_split`] owns the single
/// place that rule and PHP's `preg_split` disagree.
const SPLIT_OPTIONS: &[CoreOption] = &[
    CoreOption {
        name: "limit",
        ty: CoreTy::Int,
        default: Const::Int(i64::MAX),
    },
    CoreOption {
        name: "keepEmpty",
        ty: CoreTy::Bool,
        default: Const::Bool(true),
    },
];

/// The address of one of *this* module's symbols, or `None` for a symbol that
/// belongs to another domain. See [`crate::symbols`].
pub(crate) fn address(symbol: &str) -> Option<nvs_runtime::Entry> {
    Some(nvs_runtime::Entry::borrowed(match symbol {
        "nvs_core_regex_compile" => nvs_core_regex_compile::ENTRY,
        "nvs_core_regex_matches" => nvs_core_regex_matches::ENTRY,
        "nvs_core_regex_match" => nvs_core_regex_match::ENTRY,
        "nvs_core_regex_match_all" => nvs_core_regex_match_all::ENTRY,
        "nvs_core_regex_match_group" => nvs_core_regex_match_group::ENTRY,
        "nvs_core_regex_match_groups" => nvs_core_regex_match_groups::ENTRY,
        "nvs_core_regex_match_offset" => nvs_core_regex_match_offset::ENTRY,
        "nvs_core_regex_match_text" => nvs_core_regex_match_text::ENTRY,
        "nvs_core_regex_replace" => return Some(nvs_core_regex_replace::entry()),
        "nvs_core_regex_replace_with" => return Some(nvs_core_regex_replace_with::entry()),
        "nvs_core_regex_split" => nvs_core_regex_split::ENTRY,
        "nvs_core_regex_quote" => return Some(nvs_core_regex_quote::entry()),
        _ => return None,
    }))
}

// ============================================================================
// The two tiers
// ============================================================================

/// `rule:core-classes/regex-two-tiers`'s step budget for the backtracking tier,
/// as the number `[limits] max_regex_steps` falls back to.
///
/// `fancy-regex`'s own default, kept rather than lowered: it is the figure
/// that crate's adversarial-pattern tests are written against, and picking a
/// different one here would be a number with no measurement behind it. What
/// matters for that rule is that exhausting it *throws*, which
/// [`budget_exhausted`] is.
///
/// This is what a request **starts with** and not a ceiling: the directive is
/// `Runtime`-class (`rule:config/set-changes-only-listed-keys`), so a request
/// may widen or narrow it for itself up to `[limits.hard] max_regex_steps`.
/// Where that is not written, a `[limits] max_regex_steps` the file wrote is
/// the ceiling, and this unwritten default is not one.
const BACKTRACK_BUDGET: usize = nvs_config::defaults::LIMITS_MAX_REGEX_STEPS;

/// `[limits] max_regex_steps` — the directive [`step_budget`] reads.
const STEPS_KEY: &str = "max_regex_steps";

/// The step budget this request runs its backtracking patterns under:
/// `[limits] max_regex_steps`, or [`BACKTRACK_BUDGET`] where the configuration
/// states nothing usable.
///
/// Read per call rather than once per request, because `Core\Config::set` may
/// have moved it since the last pattern and a request that widened its own
/// budget has to get the wider one on the next compile.
///
/// **`false` is not a spelling for an unbounded tier.**
/// `rule:config/set-changes-only-listed-keys` spells "no ceiling" that way for
/// the limits a request may raise; a pattern allowed to backtrack forever is
/// the hang `rule:core-classes/regex-two-tiers` exists to stop, so it reads as
/// the shipped budget instead. A malformed value reads the same way, for the
/// reason `Ctx`'s own limit readers answer their defaults: the file was parsed
/// and refused once already, at the boundary that could name the line.
fn step_budget(ctx: &Ctx) -> usize {
    let Some(written) = ctx.config().and_then(|config| config.get(STEPS_KEY)) else {
        return BACKTRACK_BUDGET;
    };
    let setting = nvs_config::Setting::Text(written);
    match nvs_config::Quantity::parse(STEPS_KEY, nvs_config::Unit::Count, &setting) {
        Ok(nvs_config::Quantity::Count(steps)) => usize::try_from(steps).unwrap_or(usize::MAX),
        _ => BACKTRACK_BUDGET,
    }
}

/// [`step_budget`], read the first time a call needs it.
///
/// Only the backtracking tier is built with a budget, so a call that finds a
/// linear program in [`CACHE`] never reads it. That is what keeps such a call
/// free of allocations: a request's setting is rendered as an owned `String`
/// on every read.
struct Budget<'a> {
    /// The request whose `[limits]` the budget is read from, or `None` for a
    /// budget fixed when it was made.
    ctx: Option<&'a Ctx>,
    /// The budget, once read.
    steps: OnceCell<usize>,
}

impl<'a> Budget<'a> {
    /// The budget `ctx`'s request runs under, not read yet.
    fn of(ctx: &'a Ctx) -> Self {
        Self {
            ctx: Some(ctx),
            steps: OnceCell::new(),
        }
    }

    /// The number of steps, read on the first call.
    fn steps(&self) -> usize {
        *self
            .steps
            .get_or_init(|| self.ctx.map_or(BACKTRACK_BUDGET, step_budget))
    }

    /// Whether the request's `[regex] backtracking` is `deny`, so no pattern may
    /// run on the backtracking tier. A budget made without a request allows it.
    ///
    /// Read per call, on the backtracking path only. It allocates nothing, and
    /// the key is `System`, so no request can have moved it.
    fn denies_backtracking(&self) -> bool {
        self.ctx.and_then(Ctx::config).is_some_and(|config| {
            nvs_config::regex::Backtracking::in_force(config)
                == nvs_config::regex::Backtracking::Deny
        })
    }
}

/// How many compiled patterns one core holds before a miss evicts one — this
/// module's own docs own the reasoning and what it spends.
///
/// Under Miri it is 8, because the eviction test compiles twice the capacity
/// and one compile there takes about a second.
const CACHE_CAPACITY: usize = if cfg!(miri) { 8 } else { 256 };

/// How many bytes one core's cache keeps, beside [`CACHE_CAPACITY`]: the
/// compiled programs, the tables their searches filled and the pattern texts.
/// The least recently used entries leave until the rest fits, and a program
/// larger than this alone is not kept.
///
/// A quoted text of 4,000 characters from a client takes about 3 MB, so 256 of
/// them took about 750 MB on each core with no bound. 64 MiB is 256 KiB for
/// each of the 256 entries, and a pattern written by hand takes less.
///
/// **What it spends:** at most this much per core.
const CACHE_BYTES: usize = 64 << 20;

/// One compiled pattern, in whichever tier `rule:core-classes/regex-two-tiers` placed it.
///
/// The tier is not a user-visible property of the value: no member below
/// branches on it for anything but which engine's API to call, and neither
/// answers a different question from the other.
#[derive(Debug)]
enum Compiled {
    /// `rule:core-classes/regex-two-tiers`'s linear tier. It has no step
    /// budget. The request's deadline bounds its work ([`with_deadline`]).
    Linear(regex::Regex),
    /// That rule's budgeted backtracking tier, reached only because the linear
    /// engine refused this pattern.
    Backtracking(fancy_regex::Regex),
}

thread_local! {
    /// The deadline word of the request whose search runs on this thread, set
    /// by [`with_deadline`] for that call only.
    static DEADLINE: std::cell::RefCell<Option<std::sync::Arc<std::sync::atomic::AtomicU64>>> =
        const { std::cell::RefCell::new(None) };
}

/// The poll function both engines call: whether the deadline of the search
/// running on this thread has passed. With no search in [`with_deadline`], it
/// is `false`.
fn deadline_passed() -> bool {
    DEADLINE.with(|word| {
        word.borrow()
            .as_ref()
            .is_some_and(|word| word.load(std::sync::atomic::Ordering::Relaxed) != 0)
    })
}

/// Runs `search` while the poll of both engines reads `ctx`'s deadline.
///
/// `rule:http-server/time-is-bounded-inside-a-helper`: one search is one helper
/// call, and nothing outside the engine can end it. A linear search costs up to
/// the pattern's compiled size times the subject's length. A backtracking one
/// has a step budget, which bounds backtracks and not the bytes read between
/// two of them. So both engines are patched copies that count their work and
/// call [`deadline_passed`]: `vendor/regex-automata/src/util/poll.rs` and
/// `vendor/fancy-regex/src/vm.rs`. That function has no context, so the
/// deadline word is in [`DEADLINE`] for the length of the call.
///
/// An iterator over matches runs the engine as it is read, so it is read to its
/// end inside `search`. A stopped search looks like "no match", so a member
/// calls this through [`under`].
///
/// **What it spends:** one reference count and four thread-local writes per
/// call. On the linear engine, one thread-local read and one relaxed load per
/// new automaton state, and nothing per byte that a cached state reads. On the
/// backtracking engine, one add and one compare per instruction. No memory.
fn with_deadline<T>(ctx: &Ctx, search: impl FnOnce() -> T) -> T {
    /// Puts back the word that was there before, on every way out.
    struct Restore(Option<std::sync::Arc<std::sync::atomic::AtomicU64>>);
    impl Drop for Restore {
        fn drop(&mut self) {
            let before = self.0.take();
            DEADLINE.with(|word| *word.borrow_mut() = before);
        }
    }
    let _restore = Restore(DEADLINE.with(|word| word.replace(Some(ctx.deadline_word()))));
    regex_automata::util::poll::with(deadline_passed, search)
}

/// Runs all searches of one call to `member`, and is the only way a member
/// runs one.
///
/// A search that the deadline stopped looks like "no match", on the linear
/// engine and on a part of a pattern that the backtracking engine gives to it.
/// So the deadline is read once more after the last search, and what a stopped
/// one found is never returned.
///
/// # Errors
///
/// What `search` returns, or the CPU or wall-time `FATAL` of [`polled`].
///
/// `compiled` is the program that `search` runs. What the searches added to
/// its tables is counted on its cache entry, also where they failed.
fn under<T>(
    ctx: &Ctx,
    compiled: &Compiled,
    member: &str,
    search: impl FnOnce() -> Result<T, Fault>,
) -> Result<T, Fault> {
    let before = regex_automata::util::poll::grown();
    let found = with_deadline(ctx, search);
    let grown = regex_automata::util::poll::grown().wrapping_sub(before);
    if grown > 0 {
        CACHE.with_borrow_mut(|cache| cache.grew(compiled, grown));
    }
    let found = found?;
    polled(ctx, member)?;
    Ok(found)
}

/// One [`CACHE`] entry: the four things that key a compiled program, what a
/// search with it asks of the request, when it was last used, and the program
/// itself.
#[derive(Debug)]
struct Cached {
    /// The pattern text as the program wrote it.
    pattern: String,
    /// The [`PATTERN`] flags it was compiled under.
    flags: u8,
    /// The step budget the backtracking tier was built with. A linear program
    /// ignores it.
    budget: usize,
    /// Whether the compiler's prepared tier forced the backtracking engine,
    /// which [`compiled_prepared`] says when a hit may ignore.
    forced: bool,
    /// [`search_cost`] of the program, asked of every request that uses it.
    cost: usize,
    /// What the entry takes: its text, its program and the tables of the
    /// searches so far.
    bytes: usize,
    /// [`Cache::clock`] at the entry's last use, which picks what a full
    /// cache evicts.
    used: u64,
    /// The program.
    compiled: Rc<Compiled>,
}

/// [`CACHE`]'s contents: the entries, and a counter that rises by one per use
/// so the least recently used entry is the one with the lowest
/// [`Cached::used`].
#[derive(Debug)]
struct Cache {
    /// At most [`CACHE_CAPACITY`] entries, in no order.
    entries: Vec<Cached>,
    /// [`Cached::bytes`] over every entry, at most [`CACHE_BYTES`].
    bytes: usize,
    /// The number of uses so far on this core.
    clock: u64,
}

impl Cache {
    /// Removes the least recently used entries until `count` more entries of
    /// `bytes` together fit.
    fn make_room(&mut self, count: usize, bytes: usize) {
        while (self.entries.len() + count > CACHE_CAPACITY || self.bytes + bytes > CACHE_BYTES)
            && let Some(oldest) = (0..self.entries.len()).min_by_key(|&at| self.entries[at].used)
        {
            self.remove(oldest);
        }
    }

    /// Removes the entry at `at`.
    fn remove(&mut self, at: usize) {
        let evicted = self.entries.swap_remove(at);
        self.bytes -= evicted.bytes;
    }

    /// Counts `bytes` more on the entry of `compiled`, which a search added to
    /// its tables. An entry that is too large alone leaves, and otherwise the
    /// least recently used ones do. A program no entry has is not counted.
    fn grew(&mut self, compiled: &Compiled, bytes: usize) {
        let found = self
            .entries
            .iter()
            .position(|entry| std::ptr::eq(&raw const *entry.compiled, compiled));
        let Some(at) = found else {
            return;
        };
        self.entries[at].bytes += bytes;
        self.bytes += bytes;
        if self.entries[at].bytes > CACHE_BYTES {
            self.remove(at);
        }
        self.make_room(0, 0);
    }
}

thread_local! {
    /// This core's compiled patterns, keyed by the pattern text, **the flags it
    /// was compiled under** and **the step budget it was built with** — the
    /// same text under two [`PATTERN`] flag sets is two programs, and
    /// [`step_budget`] is baked into the backtracking engine when it is built
    /// rather than read per match, so one key would hand the second call the
    /// first one's answer and the second request the first one's ceiling.
    ///
    /// The budget keys a backtracking program only. A linear one runs the same
    /// under every budget, so a hit on one never reads the request's setting
    /// ([`Budget`]).
    ///
    /// The budget is part of the key rather than checked on a hit because the
    /// alternative is a compiled program whose ceiling is whichever request
    /// reached this core first, which is one request running under another's
    /// configuration. What it spends is one `usize` per entry and a second
    /// compile on a core serving two budgets, which happens only where a
    /// request moved its own.
    ///
    /// A `Vec` rather than a map: it is capacity-bounded and scanned
    /// linearly, which for a few hundred short keys beats hashing them, and
    /// the same scan finds the entry an eviction removes.
    static CACHE: RefCell<Cache> = const {
        RefCell::new(Cache {
            entries: Vec::new(),
            bytes: 0,
            clock: 0,
        })
    };
}

/// `pattern` as the engines are given it: the text a program wrote, wrapped in
/// the one inline flag group its [`PATTERN`] flags amount to, or borrowed
/// unchanged when it carries none.
///
/// **A group rather than a leading `(?ims)` directive**, because a directive
/// applies only to the end of the enclosing group — so `(?i)a|B` would leave
/// the second alternative case-sensitive, which is not what `/a|B/i` means.
/// `(?i:a|B)` has no such edge. It is also the only mechanism both tiers
/// share: `fancy-regex`'s builder has no `swap_greed` at all, while both
/// parsers read `U` inline, and one spelling across the two is what keeps a
/// pattern's meaning from depending on which tier it landed in.
///
/// A non-capturing group changes no group number and no anchor, so a `Match`
/// built from the result reports exactly the groups the program declared.
fn effective(pattern: &str, flags: u8) -> Cow<'_, str> {
    if flags == NO_FLAGS {
        return Cow::Borrowed(pattern);
    }
    let mut spelled = String::with_capacity(pattern.len() + 8);
    spelled.push_str("(?");
    for (flag, letter) in [
        (FLAG_CASE_INSENSITIVE, 'i'),
        (FLAG_MULTILINE, 'm'),
        (FLAG_DOT_ALL, 's'),
        (FLAG_UNGREEDY, 'U'),
    ] {
        if flags & flag != 0 {
            spelled.push(letter);
        }
    }
    spelled.push(':');
    spelled.push_str(pattern);
    spelled.push(')');
    Cow::Owned(spelled)
}

/// The compiled form of `pattern` under `flags`, from this core's cache or
/// freshly built.
///
/// # Errors
///
/// A `Fault::thrown` naming the pattern when **neither** engine can compile
/// it, which is `rule:core-classes/regex-syntax`'s "a construct neither engine supports is
/// diagnosed, never silently ignored" for a pattern built at run time. A
/// literal pattern is diagnosed while compiling, through [`validate`]. The
/// message carries the backtracking engine's
/// own complaint, because it is the more permissive of the two: a pattern the
/// linear engine merely could not *express* has already been handed on by the
/// time this fails, and it quotes the text the program wrote rather than
/// [`effective`]'s flag-wrapped form.
///
/// The other refusal is a pattern the linear engine *does* express and cannot
/// fit under its own size limit; [`build`]'s routing rule says why that is a
/// throw rather than a quiet move to the second tier.
fn compiled(
    pattern: &str,
    flags: u8,
    member: &str,
    budget: &Budget<'_>,
) -> Result<Rc<Compiled>, Fault> {
    compiled_prepared(pattern, flags, member, None, budget)
}

/// [`compiled`], for the one member whose call site carries
/// [`crate::registry::PREPARED_MEMBERS`]' tier: the same cache, and [`build`]
/// told which engine the compiler already routed this text to.
///
/// # Errors
///
/// [`compiled`]'s, unchanged — a prepared tier picks the engine that compiles
/// the pattern and never whether one does.
///
/// # What a hit may reuse
///
/// A call the compiler forced onto the backtracking tier may use any
/// backtracking entry for the same text, flags and budget, because that entry
/// is the program it would build. A call that was not forced uses only an
/// entry that was not forced either: a forced entry is the routing rule's
/// answer only when the compiler's tier was right, and this path does not
/// trust that.
///
/// Every use, hit or miss, asks the request's memory ceiling for the entry's
/// [`search_cost`], so a warm core refuses exactly what a cold one does.
///
/// # Under `[regex] backtracking = "deny"`
///
/// A pattern only the backtracking engine accepts throws, on a hit as on a
/// miss, and a miss throws before that engine is built
/// (`rule:core-classes/regex-compile-time-tiering`). A linear hit never reads
/// the setting.
fn compiled_prepared(
    pattern: &str,
    flags: u8,
    member: &str,
    prepared: Option<Tier>,
    budget: &Budget<'_>,
) -> Result<Rc<Compiled>, Fault> {
    let forced = prepared == Some(Tier::Backtracking);
    if let Some((cost, hit)) = CACHE.with_borrow_mut(|cache| {
        cache.clock += 1;
        let now = cache.clock;
        let entry = cache.entries.iter_mut().find(|entry| {
            entry.pattern == pattern
                && entry.flags == flags
                && (matches!(*entry.compiled, Compiled::Linear(_))
                    || entry.budget == budget.steps())
                && (entry.forced == forced
                    || (forced && matches!(*entry.compiled, Compiled::Backtracking(_))))
        })?;
        entry.used = now;
        Some((entry.cost, Rc::clone(&entry.compiled)))
    }) {
        if matches!(*hit, Compiled::Backtracking(_)) && budget.denies_backtracking() {
            return Err(Fault::thrown(format!(
                "Core\\Regex::{member}(): {}",
                denied(pattern)
            )));
        }
        nvs_runtime::affordable(Some(cost), "Core\\Regex")?;
        return Ok(hit);
    }

    let allowed = if budget.denies_backtracking() {
        Backtrack::Denied
    } else {
        Backtrack::Within(budget.steps())
    };
    let budget = budget.steps();
    // Asked before either engine parses the text, because a parse is one
    // call that cannot be stopped partway.
    nvs_runtime::affordable(Some(compile_cost(pattern)), "Core\\Regex")?;
    let before = nvs_runtime::budget::live_bytes();
    let built = build(pattern, flags, prepared, allowed)
        .map_err(|why| Fault::thrown(format!("Core\\Regex::{member}(): {why}")))?;
    let program = nvs_runtime::budget::live_bytes().wrapping_sub(before);
    let cost = search_cost(&built, &effective(pattern, flags));
    // Asked before the program is cached, so a refused request leaves nothing
    // behind.
    nvs_runtime::affordable(Some(cost), "Core\\Regex")?;

    let built = Rc::new(built);
    let bytes = usize::try_from(program)
        .unwrap_or(0)
        .saturating_add(pattern.len());
    if bytes > CACHE_BYTES {
        return Ok(built);
    }
    CACHE.with_borrow_mut(|cache| {
        cache.make_room(1, bytes);
        cache.bytes += bytes;
        let used = cache.clock;
        cache.entries.push(Cached {
            pattern: pattern.to_owned(),
            flags,
            budget,
            forced,
            cost,
            bytes,
            used,
            compiled: Rc::clone(&built),
        });
    });
    Ok(built)
}

/// `pattern` under `flags`, offered to `rule:core-classes/regex-two-tiers`'s two engines in that order —
/// the whole of what "compiling a pattern" is, with no cache and no `Fault`
/// around it so that both callers can reach it.
///
/// # The routing rule
///
/// **A pattern changes tier for one reason only: the linear engine does not
/// express a construct.** Its parser refuses every such construct but one, the
/// possessive quantifier, which [`possessive`] finds. That is the whole of `rule:core-classes/regex-two-tiers`'s "if the linear
/// engine can express it", and stating it as *which error* rather than *any
/// error* is what makes the tier a semantic property of the pattern instead of
/// a performance heuristic. `regex` refuses for two kinds of reason and only
/// one of them is about expressiveness:
///
/// * [`regex::Error::Syntax`] is the parser, and it covers both a construct
///   finite automata cannot express (a lookaround, a backreference) and a
///   pattern that is simply malformed. Both are handed on, and the second is
///   refused again by the backtracker a line later — so a malformed pattern
///   still reaches the compile-time diagnostic and no accepted pattern is lost.
/// * Every other variant is the linear engine hitting a **limit** while
///   building a program it could express perfectly well —
///   [`regex::Error::CompiledTooBig`] today, and the enum is `non_exhaustive`,
///   so an unknown variant is treated the same way. Re-tiering there would
///   make a pattern's exposure to backtracking a function of how large its
///   automaton happens to be, which is exactly the silent, size-dependent
///   move `rule:core-classes/regex-two-tiers` exists to prevent: the pattern is refused instead, and the
///   program is told which engine ran out of room.
///
/// # Errors
///
/// # What a prepared tier changes, and what it cannot
///
/// `prepared` is the tier the compiler settled for a pattern given as a string literal
/// ([`crate::registry::PREPARED_MEMBERS`]), and [`Tier::Backtracking`] is the
/// only value that changes anything: the linear engine's parser has already
/// refused this text once, while checking, so offering it again would buy the
/// same refusal a second time. The routing rule above is unchanged by it —
/// a prepared tier skips a step whose answer is known, and never routes a
/// pattern anywhere the rule would not have.
///
/// A wrong or stale word is therefore a performance question and not a semantic
/// one: [`Tier::Linear`] is what the untold path does anyway, and a spurious
/// [`Tier::Backtracking`] compiles on an engine that expresses every pattern the
/// linear one does.
///
/// # Errors
///
/// The sentence [`compiled`] throws, without the member prefix a call site
/// adds: the caller that has one is the runtime, and the caller that does not
/// is [`validate`].
fn build(
    pattern: &str,
    flags: u8,
    prepared: Option<Tier>,
    budget: Backtrack,
) -> Result<Compiled, String> {
    let spelled = effective(pattern, flags);
    if prepared == Some(Tier::Backtracking) || possessive(&spelled) {
        return backtracking(pattern, &spelled, budget);
    }
    match regex::RegexBuilder::new(&spelled)
        .nest_limit(NEST_LIMIT)
        .build()
    {
        Ok(linear) => Ok(Compiled::Linear(linear)),
        Err(regex::Error::Syntax(_)) => backtracking(pattern, &spelled, budget),
        Err(limit) => Err(format!(
            "`{pattern}` is a pattern the linear engine expresses but is too large for it \
             to build: {limit}"
        )),
    }
}

/// Whether `pattern` has a possessive quantifier, such as `a*+`, which takes
/// all it can and gives nothing back.
///
/// The linear engine's parser accepts one and reads it as `(?:a*)+`, so
/// `a*+a` matches `aa` there, where PCRE and the backtracking engine find no
/// match (`rule:core-classes/regex-syntax`). In its syntax tree that is a
/// greedy `+` straight on another quantifier, and `(a*)+` has a group
/// between the two. A third quantifier below them, as in `a{2}{3}+`, is
/// nothing the backtracking engine reads, so such a pattern stays linear.
///
/// **What it spends:** one more parse of a pattern that has a `+`, once per
/// pattern per core on a cache miss.
fn possessive(pattern: &str) -> bool {
    use regex_syntax::ast::{self, Ast, RepetitionKind};

    struct Find;
    impl ast::Visitor for Find {
        type Output = ();
        /// Ends the walk at the first possessive quantifier.
        type Err = ();
        fn finish(self) -> Result<(), ()> {
            Ok(())
        }
        fn visit_pre(&mut self, node: &Ast) -> Result<(), ()> {
            if let Ast::Repetition(outer) = node
                && outer.greedy
                && matches!(outer.op.kind, RepetitionKind::OneOrMore)
                && let Ast::Repetition(inner) = &*outer.ast
                && !matches!(&*inner.ast, Ast::Repetition(_))
            {
                return Err(());
            }
            Ok(())
        }
    }

    pattern.contains('+')
        && ast::parse::ParserBuilder::new()
            .nest_limit(NEST_LIMIT)
            .build()
            .parse(pattern)
            .is_ok_and(|tree| ast::visit(&tree, Find).is_err())
}

/// How deeply [`build`]'s linear engine lets a pattern nest groups and
/// repetitions.
///
/// `regex-syntax`'s own default, 250 in 0.8, written here so an upgrade cannot
/// move it. The limit bounds the passes over the syntax tree that recurse. A
/// pattern nested deeper is a syntax error there, and the backtracking engine
/// reads it next, whose parser stops at 64 levels (`fancy-regex` 0.20).
const NEST_LIMIT: u32 = 250;

/// What a parse of `pattern` may allocate, at most, which [`compiled_prepared`]
/// asks the request's memory ceiling for in front of [`build`].
///
/// Both engines parse the text into a syntax tree and then translate it, all
/// inside one call, so the allocator's count sees the bytes only once they are
/// held. Measured on a pattern of plain letters, the parse holds about 90 bytes
/// per byte of text, so the figure per byte is [`COMPILE_BYTES_PER_BYTE`].
///
/// A Unicode class escape (`\w`, `\d`, `\s`, `\p{..}` and their negations) is
/// two or three bytes of text and a table of hundreds of ranges. Each one is
/// asked [`COMPILE_BYTES_PER_CLASS`]. A backslash that only escapes another
/// backslash is counted too: the figure is an upper bound, never an estimate
/// below the truth.
///
/// **What it spends:** one scan of the text's bytes on a cache miss, and no
/// allocation. A pattern a program writes by hand asks a few hundred KiB.
fn compile_cost(pattern: &str) -> usize {
    let classes = pattern
        .as_bytes()
        .windows(2)
        .filter(|pair| {
            pair[0] == b'\\'
                && matches!(
                    pair[1],
                    b'w' | b'W' | b'd' | b'D' | b's' | b'S' | b'p' | b'P'
                )
        })
        .count();
    pattern
        .len()
        .saturating_mul(COMPILE_BYTES_PER_BYTE)
        .saturating_add(classes.saturating_mul(COMPILE_BYTES_PER_CLASS))
}

/// [`compile_cost`]'s figure for each byte of pattern text.
const COMPILE_BYTES_PER_BYTE: usize = 128;

/// [`compile_cost`]'s figure for each Unicode class escape: the largest class
/// table is under 2048 ranges of 8 bytes, and folding case and negating each
/// build a second table beside it.
const COMPILE_BYTES_PER_CLASS: usize = 32 << 10;

/// The bytes the linear engine allocates on this core the first time it
/// searches with `built`, which [`compiled_prepared`] asks the request's
/// memory ceiling for in front of the engine.
///
/// The engine's capture table has one row of capture slots per automaton
/// state, and it keeps two tables, so a pattern of thousands of groups asks
/// for gigabytes before it reads one byte of the subject. `regex` allocates
/// that table outside any ask, and a request past its ceiling then ends with
/// no message; asking first ends it with the memory-limit `FATAL` every other
/// breach reports. The figure is `regex-automata`'s own layout for its PikeVM,
/// read off an automaton built from the same text with the same defaults.
///
/// The backtracking tier answers `0`: its memory grows with the steps it
/// takes, and the step budget already bounds those.
///
/// **What it spends:** a second automaton built and dropped, once per pattern
/// per core, on a cache miss only. A hit reads the figure its entry kept.
fn search_cost(built: &Compiled, spelled: &str) -> usize {
    let Compiled::Linear(_) = built else {
        return 0;
    };
    // `regex` has already built this text under a tighter size limit than
    // the automaton's default, so the build does not fail in practice; if it
    // did, the table would still be counted by the allocator as it grows.
    let Ok(nfa) = regex_automata::nfa::thompson::NFA::new(spelled) else {
        return 0;
    };
    let slots = nfa.group_info().slot_len();
    let table = nfa
        .states()
        .len()
        .saturating_mul(slots)
        .saturating_add(slots.max(nfa.pattern_len().saturating_mul(2)));
    table
        .saturating_mul(2)
        .saturating_mul(std::mem::size_of::<usize>())
}

/// `spelled` on `rule:core-classes/regex-two-tiers`'s second tier, with the
/// caller's step budget on it — [`build`]'s second arm and its prepared
/// shortcut reach the same two lines rather than spelling them twice.
///
/// The budget is fixed when the program is built and cannot be moved per
/// match, which is why [`CACHE`] keys on it.
///
/// A subroutine call (`\g<1>`, `\g0`, `(?P>name)`) is refused here, before the
/// engine sees it, as `rule:core-classes/regex-syntax` requires. `fancy-regex`
/// parses one and compiles it by copying the group it calls into the program,
/// down to a recursion depth of 19, so a pattern that calls itself twice is
/// 2^19 copies of itself: gigabytes from a hundred bytes of text, before any
/// step budget applies. Past that depth the call fails to match, which is the
/// approximation that rule forbids.
///
/// **What it spends:** the pattern parsed a second time, once per pattern per
/// core on a cache miss, and only for a pattern the linear engine refused.
///
/// # Errors
///
/// The sentence [`build`] answers with for a pattern neither engine compiles;
/// it quotes `pattern` as the program wrote it rather than [`effective`]'s
/// flag-wrapped form.
fn backtracking(pattern: &str, spelled: &str, budget: Backtrack) -> Result<Compiled, String> {
    // A text that does not parse falls through, so the builder below names
    // its own parse error.
    let parsed = fancy_regex::Expr::parse_tree(spelled);
    if parsed.as_ref().is_ok_and(|tree| tree.contains_subroutines) {
        return Err(format!(
            "`{pattern}` is not a pattern either engine can compile: it uses a subroutine \
             call, such as `\\g<1>` or `(?P>name)`. Subroutine calls and recursion are not \
             supported."
        ));
    }
    let steps = match budget {
        Backtrack::Within(steps) => steps,
        // A malformed pattern keeps its own message under `deny` too.
        Backtrack::Denied if parsed.is_ok() => return Err(denied(pattern)),
        Backtrack::Denied => BACKTRACK_BUDGET,
    };
    fancy_regex::RegexBuilder::new(spelled)
        .backtrack_limit(steps)
        .poll(deadline_passed)
        .build()
        .map(Compiled::Backtracking)
        .map_err(|err| format!("`{pattern}` is not a pattern either engine can compile: {err}"))
}

/// Whether the backtracking tier may be built, and with how many steps — the
/// request's `[regex] backtracking` and `[limits] max_regex_steps` as [`build`]
/// reads them.
#[derive(Clone, Copy, Debug)]
enum Backtrack {
    /// The tier may be built, with this step budget.
    Within(usize),
    /// `[regex] backtracking` is `deny`: a pattern that needs the tier throws
    /// [`denied`]'s sentence.
    Denied,
}

/// The sentence a pattern that needs the backtracking engine throws under
/// `[regex] backtracking = "deny"`. It says what the checker's `E0893` says,
/// with the pattern quoted, because a pattern built at run time is not in the
/// source.
fn denied(pattern: &str) -> String {
    format!(
        "`{pattern}` needs the backtracking regex engine. `[regex] backtracking` is `deny` \
         in `nvs.toml`. Write the pattern without lookaround, backreferences and possessive \
         quantifiers.",
        pattern = nvs_runtime::quoted(pattern)
    )
}

/// Which tier `pattern` compiles on, or the refusal — for a caller that wants
/// `rule:core-classes/regex-compile-time-tiering`'s compile-time fact and not the automaton —
/// `rule:expressions/intrinsic-constant-arguments`'s fold,
/// which reads a **literal** pattern while checking and reports its
/// diagnostic instead of the throw [`compiled`] would have made.
///
/// # Errors
///
/// [`build`]'s own sentence, unchanged, so a pattern refused while checking is
/// exactly one the first call would have thrown on
/// (`rule:expressions/preparation-preserves-behaviour`).
///
/// The flags are **not** read: they reach [`effective`] as a `(?ims:…)` group
/// wrapped around the pattern, which is balanced whatever the pattern is, so
/// it can turn no accepted pattern into a refused one nor the other way round.
/// Reading them would mean folding `Core\Regex::compile`'s options bag as
/// well, for an answer that cannot differ.
///
/// The [`Tier`] is sound for the same reason and not merely the refusal: a
/// wrapper the linear engine can express cannot move a pattern the linear
/// engine refused, nor the other way round, so the tier a flagged call lands
/// in is the tier reported here. The one setting that would be
/// flag-sensitive is `rule:core-classes/regex-compile-time-tiering`'s
/// `[regex] backtracking = "deny"`, which refuses the second tier outright.
/// This fold does not read it: the checker reads the [`Tier`] returned here
/// against the policy itself.
pub fn validate(pattern: &str) -> Result<Tier, String> {
    // The shipped budget and not a configured one: a fold runs while checking,
    // where there is no request whose `[limits]` to read, and the budget cannot
    // change which tier a pattern lands on anyway.
    build(pattern, NO_FLAGS, None, Backtrack::Within(BACKTRACK_BUDGET)).map(|compiled| {
        match compiled {
            Compiled::Linear(_) => Tier::Linear,
            Compiled::Backtracking(_) => Tier::Backtracking,
        }
    })
}

/// One search of a subject on each of [`build`]'s two engines, for the fuzz
/// check `nvs_fuzz_checks::regex`. A field is `None` where that engine does
/// not compile the pattern. A match is its byte span.
#[doc(hidden)]
#[derive(Debug)]
pub struct EachTier {
    /// The linear engine's first match, where it compiles the pattern.
    pub linear: Option<Option<(usize, usize)>>,
    /// The backtracking engine's first match, or the error its search ended
    /// with, such as a spent step budget.
    pub backtracking: Option<Result<Option<(usize, usize)>, String>>,
}

/// Searches `subject` with `pattern` on each engine that compiles it, with
/// the shipped step budget and no deadline.
///
/// [`build`] runs a pattern on the second engine only when the first refuses
/// it, so a pattern both accept is searched here alone on the second. The
/// fuzz check compares the two spans there, and searches a pattern only the
/// second accepts to find a panic or a hang. Each engine is built the way
/// [`build`] builds it, so a subroutine call is refused here too, and the
/// linear engine is not given a possessive quantifier.
///
/// **What it spends:** nothing on any request's path. Only the fuzz check and
/// its replay under `cargo test` call it.
#[doc(hidden)]
#[must_use]
pub fn search_each_tier(pattern: &str, subject: &str) -> EachTier {
    let spelled = effective(pattern, NO_FLAGS);
    let linear = (!possessive(&spelled))
        .then(|| {
            regex::RegexBuilder::new(&spelled)
                .nest_limit(NEST_LIMIT)
                .build()
                .ok()
        })
        .flatten()
        .map(|re| re.find(subject).map(|m| (m.start(), m.end())));
    let backtracking = match backtracking(pattern, &spelled, Backtrack::Within(BACKTRACK_BUDGET)) {
        Ok(Compiled::Backtracking(engine)) => Some(
            engine
                .find(subject)
                .map(|found| found.map(|m| (m.start(), m.end())))
                .map_err(|err| err.to_string()),
        ),
        Ok(Compiled::Linear(_)) | Err(_) => None,
    };
    EachTier {
        linear,
        backtracking,
    }
}

/// Which of [`build`]'s two engines a pattern compiles on — its routing rule
/// as a value, for the caller that wants the fact and not the automaton.
///
/// A tier is a property of the **pattern**, not of the call, which is the
/// whole reason this can be answered while checking: `build` changes tier only
/// when the linear engine does not express a construct, so the same text
/// routes the same way however many times it is offered and whatever budget
/// the machine has that day. [`validate`]'s own doc says why the flags do not
/// disturb it either.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tier {
    /// `rule:core-classes/regex-two-tiers`'s linear-time default: no
    /// backtracking, no budget, no pattern-dependent blow-up.
    Linear,
    /// That rule's budgeted backtracking tier, reached only because the linear
    /// engine could not express this pattern — a lookaround, a
    /// backreference or a possessive quantifier — and never because a program
    /// was large.
    Backtracking,
}

impl Tier {
    /// This tier as the word [`PREPARED_NONE`] documents.
    #[must_use]
    pub const fn prepared_code(self) -> i64 {
        match self {
            Self::Linear => PREPARED_LINEAR,
            Self::Backtracking => PREPARED_BACKTRACKING,
        }
    }
}

/// The word [`crate::registry::PREPARED_MEMBERS`]' argument 0 carries when the
/// call site prepared nothing.
///
/// That slot is an ABI between two crates that cannot name each other's types —
/// `nvs_ir::ir::Prepared` encodes, [`prepared_tier`] decodes — so the mapping
/// lives here, beside the decoder, rather than being spelled at both ends.
/// Nothing prepared is the ordinary answer for a pattern the program computed:
/// that roster's own docs say why the slot is there for such a call anyway.
pub const PREPARED_NONE: i64 = 0;
/// [`Tier::Linear`]'s word — see [`PREPARED_NONE`].
pub const PREPARED_LINEAR: i64 = 1;
/// [`Tier::Backtracking`]'s word — see [`PREPARED_NONE`].
pub const PREPARED_BACKTRACKING: i64 = 2;

/// The tier `code` names, and `None` for [`PREPARED_NONE`] or a word this build
/// does not know.
///
/// **An unknown word is read as "nothing was prepared" rather than refused.**
/// What it costs is one routing decision made the ordinary way, while a helper
/// that threw over an ABI word would turn a version skew into a failed request;
/// and `rule:packaging/an-artifact-is-one-immutable-content-addressed-file` puts
/// the compiler build in the artifact's own address, so a cached unit cannot
/// hand this process a word another compiler minted.
#[must_use]
pub fn prepared_tier(code: i64) -> Option<Tier> {
    match code {
        PREPARED_LINEAR => Some(Tier::Linear),
        PREPARED_BACKTRACKING => Some(Tier::Backtracking),
        _ => None,
    }
}

/// `rule:core-classes/regex-two-tiers`'s throw: the backtracking tier ran out of steps.
///
/// Never a falsy return and never a truncated search — the whole point of that
/// section is that PHP's `pcre.backtrack_limit` turns a hang into a wrong
/// answer, and this turns it into a `Throwable` the request can catch.
///
/// The request's deadline is asked first. A search the engine's poll stopped
/// ([`with_deadline`]) ended because the deadline passed, and that is the CPU or
/// wall-time `FATAL` through [`polled`], never this throw. A deadline that
/// passed just as the step budget ran out is the `FATAL` too: the request is
/// over either way.
///
/// A `fancy_regex::Error` that is *not* the budget is still a throw: at this
/// point the pattern has already compiled, so the only remaining runtime
/// failures are the budget and a stack overflow in the backtracker, and both
/// mean "this pattern cannot be run against this subject."
fn budget_exhausted(
    ctx: &Ctx,
    member: &str,
    pattern: &str,
    budget: usize,
    err: &fancy_regex::Error,
) -> Fault {
    if let Err(fatal) = polled(ctx, member) {
        return fatal;
    }
    Fault::thrown(format!(
        "Core\\Regex::{member}(): `{pattern}` exhausted the backtracking budget of \
         {budget} steps against this subject ({err})"
    ))
}

// ============================================================================
// Argument decoding
// ============================================================================

/// One `string` argument's text. The one failure is `FATAL` for `Core\Str`'s
/// reasons, which that module's own `text` states — including why there is no
/// second, encoding one: the tag [`Value::as_text`] checks is `rule:types/bytes`'s UTF-8
/// guarantee itself.
fn text<'a>(value: &'a Value, member: &str, position: &str) -> Result<&'a str, Fault> {
    value.as_text().ok_or_else(|| {
        Fault::fatal(format!(
            "Core\\Regex::{member} expected {:?} for {position}, got tag {}",
            Tag::Str,
            value.tag_byte()
        ))
    })
}

/// A `Pattern|string` argument, decoded to what [`compiled`] takes.
///
/// The text comes back as a [`Value`] rather than a `&str` because a
/// [`PATTERN`]'s is one of its slots: the borrow would be of the slot *read*,
/// which is a local, while the buffer behind it belongs to the receiver and
/// lives for the length of the call. The caller runs it through [`text`] as it
/// would any other `string` argument.
struct Given {
    /// The pattern as the program wrote it, borrowed for the call.
    text: Value,
    /// The flags it carries — [`NO_FLAGS`] for a plain `string`, which is the
    /// spelling that takes every default.
    flags: u8,
}

/// [`Given`] from whichever half of `Pattern|string` the call site wrote.
///
/// **No reference is taken on either path**: [`crate::instance::slot`] borrows
/// exactly as `InstKind::FieldGet` does, and the argument's own reference
/// belongs to the caller, so nothing here owes a release.
///
/// # Errors
///
/// A `Fault::fatal` for anything that is neither, which compiled code cannot
/// produce — `nvs_types` has already checked this parameter against the union.
fn pattern_of(value: &Value, member: &str) -> Result<Given, Fault> {
    if value.as_str_bytes().is_some() {
        return Ok(Given {
            text: *value,
            flags: NO_FLAGS,
        });
    }
    let receiver = value.obj_ptr().ok_or_else(|| {
        Fault::fatal(format!(
            "Core\\Regex::{member} expected a `Pattern` or a `string` for the pattern, got tag {}",
            value.tag_byte()
        ))
    })?;
    let flags = crate::instance::slot(receiver, PATTERN_FLAGS_SLOT)
        .as_int()
        .and_then(|held| u8::try_from(held).ok())
        .ok_or_else(|| {
            Fault::fatal(format!(
                "Core\\Regex::{member} received a `Pattern` whose flags are not ones \
                 `Core\\Regex::compile` wrote"
            ))
        })?;
    Ok(Given {
        text: crate::instance::slot(receiver, PATTERN_TEXT_SLOT),
        flags,
    })
}

/// One `int` argument.
fn integer(value: &Value, member: &str, position: &str) -> Result<i64, Fault> {
    value.as_int().ok_or_else(|| {
        Fault::fatal(format!(
            "Core\\Regex::{member} expected {:?} for {position}, got tag {}",
            Tag::Int,
            value.tag_byte()
        ))
    })
}

/// One `uint` argument.
fn unsigned(value: &Value, member: &str, position: &str) -> Result<u64, Fault> {
    value.as_uint().ok_or_else(|| {
        Fault::fatal(format!(
            "Core\\Regex::{member} expected {:?} for {position}, got tag {}",
            Tag::Uint,
            value.tag_byte()
        ))
    })
}

/// One `bool` argument.
fn boolean(value: &Value, member: &str, position: &str) -> Result<bool, Fault> {
    value.as_bool().ok_or_else(|| {
        Fault::fatal(format!(
            "Core\\Regex::{member} expected {:?} for {position}, got tag {}",
            Tag::Bool,
            value.tag_byte()
        ))
    })
}

/// A freshly built `string` result.
fn produced(text: &str) -> HelperResult {
    Ok(Value::text(text))
}

/// One part of `Core\Regex::replace`'s replacement, as [`template`] reads it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Piece<'a> {
    /// Text copied as it is.
    Text(&'a str),
    /// The text of one group, by number. A number the pattern has no group
    /// for, and a group that did not take part in the match, insert nothing.
    Group(usize),
}

/// `Core\Regex::replace`'s replacement, read the way `preg_replace` reads it.
///
/// A bare `$` takes **at most two digits** and nothing else: `$1st` is group 1
/// and then `st`, `$123` is group 12 and then `3`, and `$a` is the two
/// characters `$a`. `${n}` and `${name}` are the braced references, `$$` is
/// one `$`, and a `$` that starts none of these is itself. Both engines' own
/// expanders read a bare `$` as the *longest* run of name characters, which is
/// why neither is handed the template. A name `names` does not have becomes a
/// group number no match has, so it inserts nothing, as a missing number does.
///
/// A piece takes many times the bytes of the `$x` it is read from, so the
/// list asks the request's memory limit before each growth.
///
/// # Errors
///
/// A `FATAL` where the pieces do not fit in the memory limit.
fn template<'a>(replacement: &'a str, names: &[Option<&str>]) -> Result<Vec<Piece<'a>>, Fault> {
    fn push<'a>(pieces: &mut Vec<Piece<'a>>, piece: Piece<'a>) -> Result<(), Fault> {
        if !nvs_runtime::budget::affords_growth(
            pieces.len(),
            pieces.capacity(),
            1,
            size_of::<Piece<'_>>(),
        ) {
            // A case has no request with so small a limit, so no case can reach this:
            // `a_replacement_and_a_quoted_text_stop_at_the_memory_limit` asserts it.
            return Err(Fault::fatal(
                "Core\\Regex::replace: the replacement does not fit in the request's memory limit",
            ));
        }
        pieces.push(piece);
        Ok(())
    }
    let number = |digits: &str| digits.parse::<usize>().unwrap_or(usize::MAX);
    let bytes = replacement.as_bytes();
    let mut pieces = Vec::new();
    let mut at = 0;
    while let Some(found) = replacement[at..].find('$') {
        let dollar = at + found;
        if dollar > at {
            push(&mut pieces, Piece::Text(&replacement[at..dollar]))?;
        }
        let after = &bytes[dollar + 1..];
        let digits = after
            .iter()
            .take(2)
            .take_while(|b| b.is_ascii_digit())
            .count();
        // The length of the name between `${` and `}`, when there is one. Only
        // the name's own characters are read, so a text of many `${` with no
        // `}` is read once and not once for each of them.
        let braced = after
            .strip_prefix(b"{")
            .map(|name| {
                name.iter()
                    .take_while(|b| b.is_ascii_alphanumeric() || **b == b'_')
                    .count()
            })
            .filter(|&len| len > 0 && after.get(len + 1) == Some(&b'}'));
        if after.first() == Some(&b'$') {
            push(&mut pieces, Piece::Text("$"))?;
            at = dollar + 2;
        } else if digits > 0 {
            let digits = &replacement[dollar + 1..dollar + 1 + digits];
            push(&mut pieces, Piece::Group(number(digits)))?;
            at = dollar + 1 + digits.len();
        } else if let Some(close) = braced {
            let name = &replacement[dollar + 2..dollar + 2 + close];
            let group = if name.bytes().all(|b| b.is_ascii_digit()) {
                number(name)
            } else {
                names
                    .iter()
                    .position(|held| *held == Some(name))
                    .unwrap_or(usize::MAX)
            };
            push(&mut pieces, Piece::Group(group))?;
            at = dollar + 3 + close;
        } else {
            push(&mut pieces, Piece::Text("$"))?;
            at = dollar + 1;
        }
    }
    if at < replacement.len() {
        push(&mut pieces, Piece::Text(&replacement[at..]))?;
    }
    Ok(pieces)
}

/// Appends `gap`, the text before one match, and that match's expansion of
/// `pieces` to `out`, after [`grow`] has asked for the room. `group` returns
/// a group's text by number.
fn expand<'s>(
    out: &mut String,
    gap: &str,
    pieces: &[Piece<'_>],
    group: impl Fn(usize) -> Option<&'s str>,
) -> Result<(), Fault> {
    let wanted = pieces
        .iter()
        .map(|piece| match *piece {
            Piece::Text(text) => text.len(),
            Piece::Group(number) => group(number).map_or(0, str::len),
        })
        .fold(gap.len(), usize::saturating_add);
    grow(out, wanted, "Core\\Regex::replace")?;
    out.push_str(gap);
    for piece in pieces {
        match *piece {
            Piece::Text(text) => out.push_str(text),
            Piece::Group(number) => out.push_str(group(number).unwrap_or_default()),
        }
    }
    Ok(())
}

/// Makes room in `out` for `add` more bytes, and asks the request's memory
/// budget **before** the allocation rather than after it.
///
/// A replacement repeats text the program never allocated — `$0` written a
/// thousand times over a long match — so a result built first and checked
/// afterwards can reach many times the request's limit before the check. The
/// room grows by doubling, as `String`'s own does, and the doubled size is
/// what is asked for. [`crate::uri::build`] grows its query text through this
/// too, since a value deep in a nested array repeats the whole path as its name.
///
/// # Errors
///
/// [`nvs_runtime::affordable`]'s two: a `FATAL` past the limit, and a throw
/// for a size no process could hold.
pub(crate) fn grow(out: &mut String, add: usize, member: &str) -> Result<(), Fault> {
    if let Some(size) = grown(out.len(), out.capacity(), add, member)? {
        out.reserve_exact(size - out.len());
    }
    Ok(())
}

/// [`grow`] for a buffer of octets.
///
/// # Errors
///
/// [`grow`]'s.
pub(crate) fn grow_bytes(out: &mut Vec<u8>, add: usize, member: &str) -> Result<(), Fault> {
    if let Some(size) = grown(out.len(), out.capacity(), add, member)? {
        out.reserve_exact(size - out.len());
    }
    Ok(())
}

/// The capacity a buffer of `len` bytes needs for `add` more, once the
/// request can afford it, or `None` where `capacity` has the room already.
fn grown(len: usize, capacity: usize, add: usize, member: &str) -> Result<Option<usize>, Fault> {
    let needed = len.checked_add(add);
    if needed.is_some_and(|needed| needed <= capacity) {
        return Ok(None);
    }
    let doubled = needed.map(|needed| needed.max(capacity.saturating_mul(2)));
    nvs_runtime::affordable(doubled, member).map(Some)
}

// ============================================================================
// The members
// ============================================================================

nvs_runtime::nvs_helper! {
    /// `Core\Regex::compile(string $pattern, {caseInsensitive?, multiline?,
    /// dotAll?, ungreedy?}): Pattern` — replacing PCRE's
    /// `/…/imsU` delimiter-and-modifier syntax, which Novis has no grammar for.
    ///
    /// **Compiles eagerly**, and throws here rather than at the first match if
    /// neither engine can take the pattern: a `compile` that deferred every
    /// failure to whichever member later used the handle would report the
    /// mistake at a line that did not make it. The compiled program goes
    /// straight into this core's cache under the pair the returned [`PATTERN`]
    /// carries, so the first match against it is already a hit.
    ///
    /// **Argument 0 is [`crate::registry::PREPARED_MEMBERS`]' word**, ahead of
    /// the pattern: the tier the compiler settled for a literal, and
    /// [`PREPARED_NONE`] for a pattern the program computed. It is read only on
    /// a cache miss and decides only which engine is offered the text first,
    /// which is [`build`]'s own account of what a prepared tier can change. A
    /// word this build does not know is [`prepared_tier`]'s `None` and costs
    /// nothing but the routing it would have derived anyway.
    fn nvs_core_regex_compile(ctx, args: [6]) {
        let prepared = prepared_tier(args[0].as_int().unwrap_or(PREPARED_NONE));
        let pattern = text(&args[1], "compile", "the pattern")?;
        let mut flags = NO_FLAGS;
        for (slot, option, flag) in [
            (2, "the `caseInsensitive` option", FLAG_CASE_INSENSITIVE),
            (3, "the `multiline` option", FLAG_MULTILINE),
            (4, "the `dotAll` option", FLAG_DOT_ALL),
            (5, "the `ungreedy` option", FLAG_UNGREEDY),
        ] {
            if boolean(&args[slot], "compile", option)? {
                flags |= flag;
            }
        }
        compiled_prepared(pattern, flags, "compile", prepared, &Budget::of(ctx))?;
        Ok(crate::instance::build(
            &PATTERN,
            [
                Value::text(pattern),
                Value::int(i64::from(flags)),
            ],
        ))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Regex::matches(string $subject, string $pattern): bool` —
    /// replacing `preg_match` used as a predicate.
    ///
    /// The pattern is unanchored, as PHP's is: it asks whether the subject
    /// *contains* a match, and `^`/`$` are how a call asks for more.
    fn nvs_core_regex_matches(ctx, args: [2]) {
        let subject = text(&args[0], "matches", "the subject")?;
        let given = pattern_of(&args[1], "matches")?;
        let pattern = text(&given.text, "matches", "the pattern")?;
        let budget = Budget::of(ctx);
        let compiled = compiled(pattern, given.flags, "matches", &budget)?;
        let found = under(ctx, &compiled, "matches", || match &*compiled {
            Compiled::Linear(re) => Ok(re.is_match(subject)),
            Compiled::Backtracking(re) => re
                .is_match(subject)
                .map_err(|err| budget_exhausted(ctx, "matches", pattern, budget.steps(), &err)),
        })?;
        Ok(Value::bool(found))
    }
}

// ============================================================================
// `Core\Regex\Match` — the object the two matching members produce
// ============================================================================

/// One match reduced to the one shape both engines answer in: every group the
/// pattern declares, `None` where it did not participate, and each
/// participating one's byte offset into the subject plus its text.
type Captured<'a> = Vec<Option<(usize, &'a str)>>;

/// Appends one match's groups to `found`, asking the request's memory ceiling
/// for them first.
///
/// `replaceWith` keeps every match before it calls back once per match, and
/// each one is a list of its own. A pattern that matches at every character
/// keeps many times the subject's size. What it spends: one comparison per
/// match, beside a search that costs far more.
fn kept<'a>(found: &mut Vec<Captured<'a>>, groups: Captured<'a>) -> Result<(), Fault> {
    let mut ask = groups
        .capacity()
        .saturating_mul(size_of::<Option<(usize, &str)>>());
    if found.len() == found.capacity() {
        let capacity = found.capacity().saturating_mul(2).max(4);
        ask = ask.saturating_add(capacity.saturating_mul(size_of::<Captured<'_>>()));
    }
    if !nvs_runtime::budget::affords(ask) {
        return Err(over_memory("replaceWith"));
    }
    found.push(groups);
    Ok(())
}

/// One poll of the request's deadline, outside the engines.
///
/// Inside one search both engines poll themselves ([`with_deadline`]). Short
/// searches never reach a poll there, and many of them add up, so `matchAll`,
/// `replace`, `replaceWith` and `split` poll here once per match on both tiers.
/// [`under`] polls once after the last search of a call. A passed deadline is
/// the CPU or wall-time `FATAL`. Cost: one relaxed load per match.
fn polled(ctx: &Ctx, member: &str) -> Result<(), Fault> {
    if ctx.deadline_expired() {
        return nvs_runtime::poll_deadline(ctx, &format!("Core\\Regex::{member}"));
    }
    Ok(())
}

/// The error a member returns once the request's memory ceiling refused it.
/// The breach is already recorded, so the `FATAL` that ends the request names
/// the ceiling and not this text.
fn over_memory(member: &str) -> Fault {
    Fault::thrown(format!(
        "Core\\Regex::{member}: the matches do not fit in the request's memory limit"
    ))
}

/// [`Captured`] from the linear tier's own capture set.
fn linear_groups<'a>(caps: &regex::Captures<'a>) -> Captured<'a> {
    (0..caps.len())
        .map(|number| {
            caps.get(number)
                .map(|found| (found.start(), found.as_str()))
        })
        .collect()
}

/// [`Captured`] from the backtracking tier's own capture set.
fn backtracking_groups<'a>(caps: &fancy_regex::Captures<'a, str>) -> Captured<'a> {
    (0..caps.len())
        .map(|number| {
            caps.get(number)
                .map(|found| (found.start(), found.as_str()))
        })
        .collect()
}

/// Every group's name, indexed by group number — `None` for an unnamed group,
/// and always `None` at index 0, which is the whole match.
fn names_of(compiled: &Compiled) -> Vec<Option<&str>> {
    match compiled {
        Compiled::Linear(re) => re.capture_names().collect(),
        Compiled::Backtracking(re) => re.capture_names().collect(),
    }
}

/// The byte offset a search starting at unit index `from` begins at —
/// [`MATCH_OPTIONS`]'s option, read through the one place a signed position
/// becomes a byte offset. `value` is the string whose payload is `subject`.
fn start_byte(value: &Value, subject: &str, from: i64) -> usize {
    DEFAULT.byte_of_signed_index_of(value, subject, from)
}

/// One `Core\Regex\Match` over `captured`, as the value a member returns.
///
/// [`MATCH`]'s own docs own the shape and what it spends; what is here is the
/// order, which is `preg_match`'s: a named group is written under its name and
/// then under its number, so a program migrating from PHP reads the same array
/// back.
///
/// `offsets` is the subject the engine matched over, as the one thing this
/// needs it for: the match's byte position in [`DEFAULT`]'s unit. A member
/// reporting a run of matches passes **one** cursor through all of them, which
/// is what keeps the whole run's conversion O(n) — [`Cursor`] owns the ordering
/// that buys it.
fn built_match(offsets: &mut Cursor<'_>, names: &[Option<&str>], captured: &Captured<'_>) -> Value {
    let text_of = |group: Option<(usize, &str)>| {
        group.map_or_else(Value::null, |(_, text)| Value::text(text))
    };
    let mut groups = NvsArray::new();
    for (number, group) in captured.iter().enumerate() {
        if let Some(name) = names.get(number).copied().flatten() {
            groups.set(NvsStr::new(name.as_bytes()), text_of(*group));
        }
        groups.append(text_of(*group));
    }
    // The whole match always participates, so the `0` below is unreachable for
    // any capture set an engine produced.
    let offset = captured
        .first()
        .copied()
        .flatten()
        .map_or(0, |(byte, _)| offsets.index_of_byte(byte));
    crate::instance::build(
        &MATCH,
        [
            Value::array(groups),
            Value::int(i64::try_from(offset).unwrap_or(i64::MAX)),
        ],
    )
}

/// The group array one of [`MATCH`]'s members reads, borrowed from its
/// receiver.
fn group_array(args: &[Value], member: &str) -> Result<std::mem::ManuallyDrop<NvsArray>, Fault> {
    let receiver = crate::instance::receiver(args[0], &MATCH, member)?;
    let groups = crate::instance::slot(receiver, GROUPS_SLOT);
    let array = groups.array_ptr().ok_or_else(|| {
        Fault::fatal(format!(
            "Core\\Regex\\Match::{member} found tag {} in its `groups` slot",
            groups.tag_byte()
        ))
    })?;
    Ok(crate::arr::borrowed(array))
}

/// One `int|string` group key as the bytes an array is keyed by — an integer
/// group is stored under its decimal rendering, which is how every integer key
/// in an Novis array is spelled. A `string` key is borrowed from the argument,
/// so a lookup by name allocates nothing.
fn group_key<'a>(value: &'a Value, member: &str) -> Result<std::borrow::Cow<'a, [u8]>, Fault> {
    if let Some(number) = value.as_int() {
        return Ok(std::borrow::Cow::Owned(number.to_string().into_bytes()));
    }
    if let Some(bytes) = value.as_str_bytes() {
        return Ok(std::borrow::Cow::Borrowed(bytes));
    }
    Err(Fault::fatal(format!(
        "Core\\Regex\\Match::{member} expected an `int|string` group, got tag {}",
        value.tag_byte()
    )))
}

nvs_runtime::nvs_helper! {
    /// `Core\Regex::match(string $subject, string $pattern, { from?: int }): ?Match`
    /// — replacing `preg_match`, its `$matches` out-parameter and
    /// `PREG_OFFSET_CAPTURE` at once.
    ///
    /// `null` is "no match", which `rule:core-api/shape-rules` R5 makes the only absence
    /// spelling — there is no `0`/`false`/`1` return to read, and no error code
    /// beside it, because a pattern that cannot run throws
    /// ([`budget_exhausted`], [`compiled`]).
    fn nvs_core_regex_match(ctx, args: [3]) {
        let subject = text(&args[0], "match", "the subject")?;
        let given = pattern_of(&args[1], "match")?;
        let pattern = text(&given.text, "match", "the pattern")?;
        let from = integer(&args[2], "match", "the `from` option")?;
        let start = start_byte(&args[0], subject, from);

        let budget = Budget::of(ctx);
        let compiled = compiled(pattern, given.flags, "match", &budget)?;
        let names = names_of(&compiled);
        let found = under(ctx, &compiled, "match", || match &*compiled {
            Compiled::Linear(re) => Ok(re
                .captures_at(subject, start)
                .map(|caps| linear_groups(&caps))),
            Compiled::Backtracking(re) => re
                .captures_from_pos(subject, start)
                .map(|found| found.map(|caps| backtracking_groups(&caps)))
                .map_err(|err| budget_exhausted(ctx, "match", pattern, budget.steps(), &err)),
        })?;
        Ok(found.map_or_else(Value::null, |captured| {
            built_match(&mut DEFAULT.cursor_of(&args[0], subject), &names, &captured)
        }))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Regex::matchAll(string $subject, string $pattern): array<Match>` —
    /// replacing `preg_match_all` and both of its ordering flags.
    ///
    /// One `Match` per match, in the order they occur: `PREG_SET_ORDER`'s
    /// shape, since `PREG_PATTERN_ORDER`'s transpose is a differently-shaped
    /// return from the same member, which `rule:core-api/shape-rules` R7 refuses.
    /// `Core\Arr::map($matches, fn($m) => $m->group(1))` is the transpose, in
    /// one line, when a caller wants it.
    ///
    /// **Every match's `offset` is converted by one cursor**, so reporting
    /// positions for *k* matches costs one walk of the subject rather than
    /// *k* of its prefixes: the matches arrive in increasing byte order, which
    /// is exactly what [`Cursor`] asks for.
    fn nvs_core_regex_match_all(ctx, args: [2]) {
        let subject = text(&args[0], "matchAll", "the subject")?;
        let given = pattern_of(&args[1], "matchAll")?;
        let pattern = text(&given.text, "matchAll", "the pattern")?;

        let budget = Budget::of(ctx);
        let compiled = compiled(pattern, given.flags, "matchAll", &budget)?;
        let names = names_of(&compiled);
        let mut offsets = DEFAULT.cursor(subject);
        let mut out = NvsArray::new();
        under(ctx, &compiled, "matchAll", || {
            match &*compiled {
                // Each `Match` asks for its own strings and its slot in `out`. A
                // refused one stores nothing, and the search stops at the next
                // match.
                Compiled::Linear(re) => {
                    for caps in re.captures_iter(subject) {
                        if nvs_runtime::budget::refused() {
                            return Err(over_memory("matchAll"));
                        }
                        polled(ctx, "matchAll")?;
                        out.append(built_match(&mut offsets, &names, &linear_groups(&caps)));
                    }
                }
                Compiled::Backtracking(re) => {
                    for caps in re.captures_iter(subject) {
                        if nvs_runtime::budget::refused() {
                            return Err(over_memory("matchAll"));
                        }
                        let caps = caps.map_err(|err| {
                            budget_exhausted(ctx, "matchAll", pattern, budget.steps(), &err)
                        })?;
                        polled(ctx, "matchAll")?;
                        out.append(built_match(&mut offsets, &names, &backtracking_groups(&caps)));
                    }
                }
            }
            Ok(())
        })?;
        Ok(Value::array(out))
    }
}

nvs_runtime::nvs_helper! {
    /// `$match->group(int|string $group): ?string` — one group's text, or
    /// `null` where the pattern declares that group but this match did not
    /// reach it.
    ///
    /// A group the **pattern** does not declare is a different question, and
    /// **throws**: `rule:core-api/shape-rules` R5's `?T` says "this match has no such text", while
    /// R4's throw says "there is no such group to ask about." PHP answers both
    /// with an absent array entry, which is why `preg_match` code so often
    /// reads a typo as an empty capture.
    fn nvs_core_regex_match_group(_ctx, args: [2]) {
        let groups = group_array(args, "group")?;
        let key = group_key(&args[1], "group")?;
        let found = groups.get(&key).ok_or_else(|| {
            Fault::thrown(format!(
                "Core\\Regex\\Match::group(): the pattern declares no group `{}`",
                nvs_runtime::quoted(&String::from_utf8_lossy(&key))
            ))
        })?;
        #[expect(
            unsafe_code,
            reason = "the group array owns the reference this borrowed read \
                      returned, so the caller needs one of its own"
        )]
        let found = unsafe { OwnedValue::retained(found) }.into_raw();
        Ok(found)
    }
}

nvs_runtime::nvs_helper! {
    /// `$match->groups(): array<?string>` — every group at once, in
    /// `preg_match`'s own order and shape ([`built_match`]).
    ///
    /// **The shape is `$matches` under `PREG_UNMATCHED_AS_NULL`, not under
    /// PHP's default**, and `rule:core-api/shape-rules` R11 is why that is a decision rather than
    /// a default: there are no `PREG_*` constants, so one of the two readings
    /// has to be the only one. PHP's default trims *trailing* unmatched groups
    /// out of the array and writes `""` for the ones in the middle, conflating
    /// "not declared", "declared and did not participate" and "participated
    /// and captured nothing" — the first two are exactly what
    /// [`nvs_core_regex_match_group`]'s throw-versus-`null` split is built on,
    /// so the flagged reading is the only one that can carry it.
    /// `tests/conformance/core/regex-match-groups-is-every-declared-group-counted.nvst`
    /// pins one entry per declared group, an unmatched one included.
    fn nvs_core_regex_match_groups(_ctx, args: [1]) {
        let receiver = crate::instance::receiver(args[0], &MATCH, "groups")?;
        let groups = crate::instance::slot(receiver, GROUPS_SLOT);
        #[expect(
            unsafe_code,
            reason = "the receiver's slot owns the reference this borrowed read \
                      returned, so the caller needs one of its own"
        )]
        let groups = unsafe { OwnedValue::retained(groups) }.into_raw();
        Ok(groups)
    }
}

nvs_runtime::nvs_helper! {
    /// `$match->offset(): int` — where the whole match starts in the subject,
    /// counted in [`crate::granularity::DEFAULT`]'s unit like every other
    /// `string` position, not in `PREG_OFFSET_CAPTURE`'s bytes.
    fn nvs_core_regex_match_offset(_ctx, args: [1]) {
        let receiver = crate::instance::receiver(args[0], &MATCH, "offset")?;
        Ok(crate::instance::slot(receiver, OFFSET_SLOT))
    }
}

nvs_runtime::nvs_helper! {
    /// `$match->text(): string` — the whole match's text, which is group `0`.
    ///
    /// Not nullable: group 0 participates in every match an engine reports, so
    /// a missing slot here is a corrupted instance rather than an absent value.
    fn nvs_core_regex_match_text(_ctx, args: [1]) {
        let groups = group_array(args, "text")?;
        // Unreachable from source: no program constructs a `Core\Regex\Match`,
        // and `built_match` — its only builder — appends group `0` first,
        // because the whole match participates in every capture set an engine
        // reports. Its own comment says so at the other end of the same rule.
        let whole = groups.get(b"0").ok_or_else(|| {
            Fault::fatal("Core\\Regex\\Match::text() found no group `0` on this match")
        })?;
        #[expect(
            unsafe_code,
            reason = "the group array owns the reference this borrowed read \
                      returned, so the caller needs one of its own"
        )]
        let whole = unsafe { OwnedValue::retained(whole) }.into_raw();
        Ok(whole)
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Regex::replace(string $subject, string $pattern, string $replacement, { limit?: uint }): string`
    /// — replacing `preg_replace`.
    ///
    /// **`$1` and `${name}` are the group spellings**, and `$$` is a literal
    /// `$`. A bare `$` reads at most two digits and a `$` that starts no
    /// reference is itself, as PHP's does; [`template`] is that reading.
    /// PHP additionally accepts `\1`; it is not accepted here, because
    /// `\1` inside a double-quoted Novis string is already an escape the lexer
    /// reads, so the same source text would mean two different things
    /// depending on the quote used to write it. A group reference that names
    /// no group expands to the empty string, as PHP's does.
    ///
    /// `limit` counts *replacements*, defaults to every one, and a limit of
    /// `0` replaces nothing — which is the reading the option's `uint` type
    /// forces and the one PHP's own `preg_replace` gives it.
    ///
    /// The result is built here rather than by either engine's `replacen`,
    /// so [`grow`] asks the memory budget before every allocation of it. A
    /// template that reads no group searches with `find_iter`, which builds
    /// no capture set per match.
    fn nvs_core_regex_replace(ctx, args: [4]) -> Value, owns NvsStr {
        let subject = text(&args[0], "replace", "the subject")?;
        let given = pattern_of(&args[1], "replace")?;
        let pattern = text(&given.text, "replace", "the pattern")?;
        let replacement = text(&args[2], "replace", "the replacement")?;
        let limit = unsigned(&args[3], "replace", "the `limit` option")?;
        if limit == 0 {
            return crate::str::unchanged(args[0]);
        }
        let count = usize::try_from(limit).unwrap_or(usize::MAX);

        let budget = Budget::of(ctx);
        let compiled = compiled(pattern, given.flags, "replace", &budget)?;
        let pieces = template(replacement, &names_of(&compiled))?;
        let reads_groups = pieces
            .iter()
            .any(|piece| matches!(piece, Piece::Group(number) if *number > 0));
        // The result is reserved at the subject's length at the first match,
        // and a subject with no match is returned as it is.
        let mut out = String::new();
        let mut matched = false;
        let mut cursor = 0;
        under(ctx, &compiled, "replace", || {
            match &*compiled {
                Compiled::Linear(re) if !reads_groups => {
                    for whole in re.find_iter(subject).take(count) {
                        polled(ctx, "replace")?;
                        first_match(&mut out, &mut matched, subject.len(), "Core\\Regex::replace")?;
                        let gap = &subject[cursor..whole.start()];
                        expand(&mut out, gap, &pieces, |number| {
                            (number == 0).then(|| whole.as_str())
                        })?;
                        cursor = whole.end();
                    }
                }
                Compiled::Linear(re) => {
                    for caps in re.captures_iter(subject).take(count) {
                        polled(ctx, "replace")?;
                        let Some(whole) = caps.get(0) else { continue };
                        first_match(&mut out, &mut matched, subject.len(), "Core\\Regex::replace")?;
                        let gap = &subject[cursor..whole.start()];
                        expand(&mut out, gap, &pieces, |number| {
                            caps.get(number).map(|group| group.as_str())
                        })?;
                        cursor = whole.end();
                    }
                }
                Compiled::Backtracking(re) => {
                    for caps in re.captures_iter(subject).take(count) {
                        let caps = caps.map_err(|err| {
                            budget_exhausted(ctx, "replace", pattern, budget.steps(), &err)
                        })?;
                        polled(ctx, "replace")?;
                        let Some(whole) = caps.get(0) else { continue };
                        first_match(&mut out, &mut matched, subject.len(), "Core\\Regex::replace")?;
                        let gap = &subject[cursor..whole.start()];
                        expand(&mut out, gap, &pieces, |number| {
                            caps.get(number).map(|group| group.as_str())
                        })?;
                        cursor = whole.end();
                    }
                }
            }
            Ok(())
        })?;
        if !matched {
            return crate::str::unchanged(args[0]);
        }
        grow(&mut out, subject.len() - cursor, "Core\\Regex::replace")?;
        out.push_str(&subject[cursor..]);
        produced(&out)
    } apply(result, _subject) {
        result
    }
}

/// Reserves `out` at the subject's length the first time a match is found,
/// and records that one was. The memory limit is asked through [`grow`].
fn first_match(
    out: &mut String,
    matched: &mut bool,
    subject_len: usize,
    member: &str,
) -> Result<(), Fault> {
    if !*matched {
        *matched = true;
        grow(out, subject_len, member)?;
    }
    Ok(())
}

/// What the callback answers for one match, as text this frame owns.
///
/// Exactly two references are created here and both are released here: the
/// [`MATCH`] this frame builds for the callback, and the `string` the callback
/// answers with, which `nvs_runtime::call_callable` hands back as one fresh
/// reference. Each release is written *before* the `?` that could carry the
/// failure out — a throw from inside the callback and an answer of the wrong
/// tag are the two edges a plain `?` would otherwise leak past.
fn replacement_for(
    ctx: &mut nvs_runtime::Ctx,
    callback: Value,
    offsets: &mut Cursor<'_>,
    names: &[Option<&str>],
    captured: &Captured<'_>,
) -> Result<String, Fault> {
    let matched = built_match(offsets, names, captured);
    #[expect(
        unsafe_code,
        reason = "this frame owns exactly the reference `built_match` produced, \
                  and `call_callable` retained its own for the length of the call"
    )]
    let matched = unsafe { OwnedValue::from_raw(matched) };
    let answered = nvs_runtime::call_callable(ctx, callback, &[matched.get()]);
    drop(matched);
    #[expect(
        unsafe_code,
        reason = "this frame owns exactly the reference `call_callable` returned"
    )]
    let answered = unsafe { OwnedValue::from_raw(answered?) };
    let answer = answered.get();
    let answer = text(&answer, "replaceWith", "the callback's answer")?;
    nvs_runtime::affordable(Some(answer.len()), "Core\\Regex::replaceWith")?;
    Ok(answer.to_owned())
}

nvs_runtime::nvs_helper! {
    /// `Core\Regex::replaceWith(string $subject, Pattern|string $pattern, callable $fn, { limit?: uint }): string`
    /// — replacing `preg_replace_callback` and `preg_replace_callback_array`.
    ///
    /// The callback is handed **one [`MATCH`]**, not PHP's positional array,
    /// so `$m->group("year")` reads here exactly as it does on the result of
    /// [`nvs_core_regex_match`] — including the throw for a group the pattern
    /// never declared. `preg_replace_callback_array`'s several-patterns form
    /// is a loop over this member rather than a second shape of argument,
    /// which `rule:core-api/shape-rules` R7 is the rule for.
    ///
    /// **What the callback answers is inserted literally.** A `$1` in it is
    /// two characters rather than a group reference, which is the one place
    /// this member reads differently from [`nvs_core_regex_replace`]'s
    /// template — the callback already held every group, so a second
    /// expansion pass over its answer could only corrupt text it chose.
    ///
    /// `limit` is `replace`'s option with `replace`'s meaning: it counts
    /// replacements, `0` performs none, and the callback is never called for a
    /// match beyond it.
    ///
    /// **Every match is found before the first call.** Stepping the engine's
    /// own iterator and running user code between steps would hold a live
    /// borrow of an engine across a call that can reach `Core\Regex` again;
    /// collecting first spends one [`Captured`] per match for the length of
    /// the call, which is memory footprint spent to buy simplicity.
    fn nvs_core_regex_replace_with(ctx, args: [4]) -> Value, owns NvsStr {
        let subject = text(&args[0], "replaceWith", "the subject")?;
        let given = pattern_of(&args[1], "replaceWith")?;
        let pattern = text(&given.text, "replaceWith", "the pattern")?;
        let limit = unsigned(&args[3], "replaceWith", "the `limit` option")?;
        if limit == 0 {
            return crate::str::unchanged(args[0]);
        }
        let count = usize::try_from(limit).unwrap_or(usize::MAX);

        let budget = Budget::of(ctx);
        let compiled = compiled(pattern, given.flags, "replaceWith", &budget)?;
        let names = names_of(&compiled);
        let mut found: Vec<Captured<'_>> = Vec::new();
        under(ctx, &compiled, "replaceWith", || {
            match &*compiled {
                Compiled::Linear(re) => {
                    for caps in re.captures_iter(subject).take(count) {
                        polled(ctx, "replaceWith")?;
                        kept(&mut found, linear_groups(&caps))?;
                    }
                }
                Compiled::Backtracking(re) => {
                    for caps in re.captures_iter(subject).take(count) {
                        let caps = caps.map_err(|err| {
                            budget_exhausted(ctx, "replaceWith", pattern, budget.steps(), &err)
                        })?;
                        polled(ctx, "replaceWith")?;
                        kept(&mut found, backtracking_groups(&caps))?;
                    }
                }
            }
            Ok(())
        })?;

        // Every piece of the result is asked for by `grow` before it is
        // allocated, as `Core\Regex::replace`'s is. A subject with no match is
        // returned as it is, and any other starts at the subject's length.
        if found.is_empty() {
            return crate::str::unchanged(args[0]);
        }
        let mut out = String::new();
        grow(&mut out, subject.len(), "Core\\Regex::replaceWith")?;
        let mut offsets = DEFAULT.cursor(subject);
        let mut cursor = 0;
        for captured in &found {
            let Some((start, whole)) = captured.first().copied().flatten() else {
                continue;
            };
            let answer = replacement_for(ctx, args[2], &mut offsets, &names, captured)?;
            let gap = &subject[cursor..start];
            grow(&mut out, gap.len().saturating_add(answer.len()), "Core\\Regex::replaceWith")?;
            out.push_str(gap);
            out.push_str(&answer);
            cursor = start + whole.len();
        }
        grow(&mut out, subject.len() - cursor, "Core\\Regex::replaceWith")?;
        out.push_str(&subject[cursor..]);
        produced(&out)
    } apply(result, _subject) {
        result
    }
}

/// Hands `each` every piece `pattern` splits `subject` into, in order, at
/// most `pieces` of them with the last holding the unsplit remainder.
///
/// **No piece is collected here.** A caller turns each one into a value as it
/// arrives, so the split holds no `Vec` of sixteen bytes per piece beside the
/// result, which for an empty pattern is sixteen times the subject.
///
/// `each` returns whether the split goes on, so a caller that can afford no
/// more pieces stops it at the piece it could not keep.
///
/// The linear tier polls the request's deadline once per piece, as
/// [`polled`] says.
fn each_piece<'a>(
    ctx: &Ctx,
    compiled: &Compiled,
    subject: &'a str,
    pieces: Option<usize>,
    pattern: &str,
    budget: &Budget<'_>,
    mut each: impl FnMut(&'a str) -> bool,
) -> Result<(), Fault> {
    let pieces = pieces.unwrap_or(usize::MAX);
    under(ctx, compiled, "split", || {
        match compiled {
            Compiled::Linear(re) => {
                for piece in re.splitn(subject, pieces) {
                    polled(ctx, "split")?;
                    if !each(piece) {
                        break;
                    }
                }
            }
            Compiled::Backtracking(re) => {
                for piece in re.splitn(subject, pieces) {
                    let piece = piece.map_err(|err| {
                        budget_exhausted(ctx, "split", pattern, budget.steps(), &err)
                    })?;
                    polled(ctx, "split")?;
                    if !each(piece) {
                        break;
                    }
                }
            }
        }
        Ok(())
    })
}

nvs_runtime::nvs_helper! {
    /// `Core\Regex::split(string $subject, string $pattern, { limit?: int, keepEmpty?: bool }): array<string>`
    /// — replacing `preg_split` and its four flags.
    ///
    /// `limit` is **`Core\Str::split`'s rule**, stated there: positive is at
    /// most that many pieces with the last holding the remainder, negative
    /// drops that many pieces off the end, and zero yields the subject
    /// unsplit. That is `explode`'s reading of the word, not `preg_split`'s,
    /// and the difference is deliberate. `preg_split` reads `0` and `-1` as
    /// "no limit" and gives any *other* negative no documented meaning at all
    /// — PHP 8.5 answers `preg_split('/\d/', 'a1b2c3d', -2)` with the subject
    /// unsplit — so there is no coherent rule to be compatible with below
    /// zero, and being compatible at zero would leave two members named
    /// `split` disagreeing about one word. One divergence, at `0`, and it is
    /// the rarer call.
    ///
    /// `keepEmpty` defaults to `true`, which is `preg_split` with no flags;
    /// `false` is its `PREG_SPLIT_NO_EMPTY`, and drops empty pieces **after**
    /// the limit has been applied — so `limit` always counts the pieces the
    /// split produced, not the ones that survived.
    ///
    /// `PREG_SPLIT_DELIM_CAPTURE` and `PREG_SPLIT_OFFSET_CAPTURE` have no
    /// option: the first returns a differently-shaped array from the same
    /// member, which `rule:core-api/shape-rules` R7 refuses, and the second is what `matchAll`
    /// answers.
    fn nvs_core_regex_split(ctx, args: [4]) {
        let subject = text(&args[0], "split", "the subject")?;
        let given = pattern_of(&args[1], "split")?;
        let pattern = text(&given.text, "split", "the pattern")?;
        let limit = integer(&args[2], "split", "the `limit` option")?;
        let keep_empty = boolean(&args[3], "split", "the `keepEmpty` option")?;

        let budget = Budget::of(ctx);
        let compiled = compiled(pattern, given.flags, "split", &budget)?;
        // A limit of `0` means one piece, not none — see the docs above.
        let (wanted, kept) = if limit >= 0 {
            (Some(usize::try_from(limit).unwrap_or(usize::MAX).max(1)), usize::MAX)
        } else {
            // A negative limit needs the count before the first piece is kept,
            // so the split runs twice: once counting, once building.
            let mut all = 0_usize;
            each_piece(ctx, &compiled, subject, None, pattern, &budget, |_| {
                all += 1;
                true
            })?;
            let dropped = usize::try_from(limit.unsigned_abs()).unwrap_or(usize::MAX);
            (None, all.saturating_sub(dropped))
        };

        // Every append asks the request's memory limit first. An empty pattern
        // makes one piece per character, so the array can be many times the
        // subject, and the allocator's own compare is noticed only once the
        // member returns. A `false` has already recorded the breach.
        let mut out = NvsArray::new();
        let mut seen = 0_usize;
        let mut afforded = true;
        each_piece(ctx, &compiled, subject, wanted, pattern, &budget, |piece| {
            seen += 1;
            if seen <= kept && (keep_empty || !piece.is_empty()) {
                if !out.affords_write() {
                    afforded = false;
                    return false;
                }
                out.append(Value::text(piece));
            }
            true
        })?;
        // A case runs under the corpus's own memory limit, so
        // no case can reach this in a case's time.
        // `split_stops_at_the_memory_limit_rather_than_after_the_array`
        // asserts it under a small limit instead.
        if !afforded {
            return Err(Fault::fatal(
                "Core\\Regex::split: the pieces are more than the request's memory limit allows",
            ));
        }
        Ok(Value::array(out))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Regex::quote(string $text): string` — replacing `preg_quote`,
    /// and `rule:security/regex-pattern-is-a-sink`'s one laundering member for the pattern sink.
    ///
    /// Escapes every character either engine gives a meaning to, so the result
    /// matches `$text` and nothing else. PHP's optional `$delimiter`
    /// argument has no equivalent, because `rule:core-classes/regex-syntax` removed the
    /// `/…/` delimiter syntax it existed for: a pattern here is a pattern, not
    /// a pattern wrapped in punctuation.
    ///
    /// **The escaped set is not `preg_quote`'s and a port must not compare the
    /// two outputs.** Over printable ASCII this escapes 18 characters,
    /// `#$&()*+-.?[\]^{|}~`, where `preg_quote($c, "/")` escapes 22,
    /// `!#$()*+-./:<=>?[\]^{|}`. `&` and `~` are meta here because the Rust
    /// engine reads `&&` and `~~` as character-class set operators and PCRE
    /// does not; `!:<=>` are meta to neither engine and PCRE's launderer
    /// escapes them anyway; `/` is escaped there only because a delimiter was
    /// handed in. What the two do agree on is the property both are for — the
    /// result matches its own text, matches it inside a larger subject, and
    /// matches nothing else — which
    /// `tests/conformance/core/regex-quote-makes-a-literal-match-itself-exactly-once-and-no-other-subject.nvst`
    /// pins wherever a metacharacter sits in the literal.
    fn nvs_core_regex_quote(_ctx, args: [1]) -> Value, owns NvsStr {
        let unescaped = text(&args[0], "quote", "the text")?;
        // `regex::escape`'s own rule, written straight into the result: its
        // `String` would be a second copy that no memory limit is asked for.
        let is_meta = regex_syntax::is_meta_character;
        let escapes = unescaped.chars().filter(|&c| is_meta(c)).count();
        crate::str::built(unescaped.len().saturating_add(escapes), |out| {
            let mut run = 0;
            for (at, _) in unescaped.char_indices().filter(|&(_, c)| is_meta(c)) {
                out.push_str(&unescaped[run..at]);
                out.push_str("\\");
                run = at;
            }
            out.push_str(&unescaped[run..]);
        })
    } apply(result, _subject) {
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::limit::most_past_the_limit;

    /// A budget of `steps`, whatever any request configured.
    fn fixed(steps: usize) -> Budget<'static> {
        Budget {
            ctx: None,
            steps: OnceCell::from(steps),
        }
    }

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

    /// The two slot constants every member below indexes with are the slots
    /// [`MATCH`] declares — the one place the fast path and the registered
    /// layout are held together.
    #[test]
    fn the_slot_constants_match_the_registered_layout() {
        assert_eq!(GROUPS_SLOT, MATCH.slot("groups"));
        assert_eq!(OFFSET_SLOT, MATCH.slot("offset"));
    }

    /// A named group is readable under its name *and* its number, and a group
    /// the pattern declares but the subject did not reach is present and
    /// `null` — the two properties `group`'s throw-versus-`null` split rests
    /// on.
    #[test]
    fn a_match_carries_every_declared_group_named_and_numbered() {
        let compiled = built(r"(?<word>[a-z]+)([0-9]+)?", NO_FLAGS, "match").expect("compiles");
        let names = names_of(&compiled);
        let Compiled::Linear(re) = &*compiled else {
            panic!("a plain pattern lands in the linear tier")
        };
        let caps = re.captures_at("  abc", 0).expect("matches");
        let value = owned(built_match(
            &mut DEFAULT.cursor("  abc"),
            &names,
            &linear_groups(&caps),
        ));
        let object = value.get().obj_ptr().expect("a Match is an object");
        let groups = crate::instance::slot(object, GROUPS_SLOT);
        let held = crate::arr::borrowed(groups.array_ptr().expect("an array"));
        assert_eq!(
            held.get(b"0")
                .and_then(|v| v.as_str_bytes().map(<[u8]>::to_vec)),
            Some(b"abc".to_vec())
        );
        assert_eq!(
            held.get(b"word")
                .and_then(|v| v.as_str_bytes().map(<[u8]>::to_vec)),
            Some(b"abc".to_vec())
        );
        // Declared, unmatched: present and null, which is what makes
        // `group(2)` answer `null` while `group(3)` throws.
        assert!(held.get(b"2").is_some_and(|v| v.tag() == Some(Tag::Null)));
        assert!(held.get(b"3").is_none());
        // Two leading spaces, so the offset is not the trivial zero.
        assert_eq!(crate::instance::slot(object, OFFSET_SLOT).as_int(), Some(2));
    }

    /// The four `Match` members, called the way a program calls them, over one
    /// match found after a two-byte `é`: `offset` counts graphemes, `text` is
    /// group `0`, `groups` lists a named group under its name and then its
    /// number, and `group` answers `null` for a declared group the match did
    /// not reach and throws for one the pattern never declared.
    // covers: Core\Regex\Match::group, Core\Regex\Match::groups, Core\Regex\Match::offset, Core\Regex\Match::text
    #[test]
    fn the_four_match_members_read_one_match_by_grapheme_and_by_group() {
        let mut ctx = Ctx::buffered();
        let subject = OwnedValue::text("é abc");
        let pattern = OwnedValue::text(r"(?<word>[a-z]+)([0-9]+)?");
        let found = owned(
            nvs_runtime::call(
                nvs_core_regex_match::HELPER,
                &mut ctx,
                &[subject.get(), pattern.get(), Value::int(0)],
            )
            .expect("matches"),
        );
        let text_of = |value: Value| value.as_str_bytes().map(<[u8]>::to_vec);

        let offset = nvs_runtime::call(
            nvs_core_regex_match_offset::HELPER,
            &mut ctx,
            &[found.get()],
        )
        .expect("offset");
        assert_eq!(
            offset.as_int(),
            Some(2),
            "`é` is one grapheme and two bytes"
        );

        let text = owned(
            nvs_runtime::call(nvs_core_regex_match_text::HELPER, &mut ctx, &[found.get()])
                .expect("text"),
        );
        assert_eq!(text_of(text.get()), Some(b"abc".to_vec()));

        let groups = owned(
            nvs_runtime::call(
                nvs_core_regex_match_groups::HELPER,
                &mut ctx,
                &[found.get()],
            )
            .expect("groups"),
        );
        let held = crate::arr::borrowed(groups.get().array_ptr().expect("an array"));
        assert_eq!(
            held.keys(),
            [
                b"0".to_vec(),
                b"word".to_vec(),
                b"1".to_vec(),
                b"2".to_vec()
            ]
        );
        assert!(held.get(b"2").is_some_and(|v| v.tag() == Some(Tag::Null)));

        let word = OwnedValue::text("word");
        let by_name = owned(
            nvs_runtime::call(
                nvs_core_regex_match_group::HELPER,
                &mut ctx,
                &[found.get(), word.get()],
            )
            .expect("a name"),
        );
        assert_eq!(text_of(by_name.get()), Some(b"abc".to_vec()));
        let unreached = nvs_runtime::call(
            nvs_core_regex_match_group::HELPER,
            &mut ctx,
            &[found.get(), Value::int(2)],
        )
        .expect("declared");
        assert_eq!(unreached.tag(), Some(Tag::Null));
        assert!(
            nvs_runtime::call(
                nvs_core_regex_match_group::HELPER,
                &mut ctx,
                &[found.get(), Value::int(3)]
            )
            .is_err()
        );
        let message = ctx.take_pending().expect("a throw leaves its message");
        assert_eq!(
            message,
            "Core\\Regex\\Match::group(): the pattern declares no group `3`"
        );

        for value in [by_name, text, groups, found, word, subject, pattern] {
            drop(value);
        }
    }

    /// The tier is chosen by the pattern, never by the caller, and it is a
    /// **semantic** property of the pattern rather than a performance
    /// heuristic — `rule:core-classes/regex-two-tiers`, and [`build`]'s routing rule.
    ///
    /// Asserted over two whole tables by collecting the strays rather than
    /// read off one line: a pattern that quietly changed tier still answers
    /// correctly, so counting is the only way the move is visible at all.
    #[test]
    fn a_pattern_the_linear_engine_expresses_never_reaches_the_backtracker() {
        // The constructs finite automata do express, one row each.
        const LINEAR: &[&str] = &[
            r"^\d+$",
            r"\b\w+\b",
            r"[a-z]+@[a-z]+\.[a-z]{2,}",
            r"(?:foo|bar)*baz",
            r"(?<year>\d{4})-(?<month>\d{2})-(\d{2})",
            r"\p{Greek}+",
            r"[[:alpha:]]+",
            r"a{2,5}?",
            r"(a*)+b",
            r"(?:a+)+?",
            r"[*+]+\++",
            r"[^\x00-\x1f]+",
            r"\s*,\s*",
            r"\Aabc\z",
            r"(?i)mixed|CASE",
            r"(?s).+",
            r"(?m)^$",
        ];
        // The four lookarounds, the two backreference spellings and the
        // possessive quantifiers — the whole of what the linear engine does
        // not express, and so the whole of what may legitimately move.
        const REQUIRES_BACKTRACKING: &[&str] = &[
            r"foo(?=bar)",
            r"foo(?!bar)",
            r"(?<=foo)bar",
            r"(?<!foo)bar",
            r"^([a-z]+) +\1$",
            r"(?<word>[a-z]+) +\k<word>",
            r"a*+a",
            r"a++",
            r"a?+",
            r"a{2,3}+b",
            r"(?x)a* +a",
        ];

        // Under every combination of the four flags: `effective` wraps the
        // pattern in a balanced group, so no flag can turn a pattern the
        // linear engine expresses into one it does not.
        //
        // Under Miri, a Unicode class or a case-folded one takes minutes to
        // compile. There the table shrinks to the rows that use neither, under
        // no flags, and the size refusal at the end is not built.
        let every_flag = FLAG_CASE_INSENSITIVE | FLAG_MULTILINE | FLAG_DOT_ALL | FLAG_UNGREEDY;
        let last_flags = if cfg!(miri) { NO_FLAGS } else { every_flag };
        let unicode = |pattern: &&str| {
            pattern.contains('\\') || pattern.contains('.') || pattern.contains("(?i)")
        };
        for flags in NO_FLAGS..=last_flags {
            let strayed: Vec<&str> = LINEAR
                .iter()
                .copied()
                .filter(|pattern| !(cfg!(miri) && unicode(pattern)))
                .filter(|pattern| {
                    !matches!(
                        tiered(pattern, flags, None).expect("a linear pattern compiles"),
                        Compiled::Linear(_)
                    )
                })
                .collect();
            assert!(
                strayed.is_empty(),
                "reached the backtracker under flags {flags}: {strayed:?}"
            );
        }

        let stayed: Vec<&str> = REQUIRES_BACKTRACKING
            .iter()
            .copied()
            .filter(|pattern| {
                !matches!(
                    tiered(pattern, NO_FLAGS, None).expect("the second tier compiles it"),
                    Compiled::Backtracking(_)
                )
            })
            .collect();
        assert!(
            stayed.is_empty(),
            "the linear engine claimed to express: {stayed:?}"
        );

        // And the rule is expressiveness, never size: a pattern the linear
        // engine expresses but cannot fit under its own program-size limit is
        // refused rather than handed to an engine with a step budget.
        // Re-tiering there would make a pattern's exposure to backtracking a
        // function of how large its automaton happens to be, which nothing in
        // the source says and no reader could predict.
        if cfg!(miri) {
            return;
        }
        let too_big = r"\p{L}".repeat(5_000);
        let refused = tiered(&too_big, NO_FLAGS, None)
            .expect_err("5,000 unicode classes is past the size limit");
        assert!(refused.contains("too large for it to build"), "{refused}");
    }

    /// `crate::registry::PREPARED_MEMBERS`' word, both halves of it: it
    /// round-trips, and what it changes in [`build`] is which engine is offered
    /// the text first and nothing else.
    #[test]
    fn a_prepared_tier_routes_and_decides_nothing() {
        assert_eq!(
            prepared_tier(Tier::Linear.prepared_code()),
            Some(Tier::Linear)
        );
        assert_eq!(
            prepared_tier(Tier::Backtracking.prepared_code()),
            Some(Tier::Backtracking)
        );
        // The zero word and a word this build does not know are one answer, so
        // a compiler-version skew costs a routing decision rather than a
        // request — the reason `prepared_tier` states.
        assert_eq!(prepared_tier(PREPARED_NONE), None);
        assert_eq!(prepared_tier(i64::MAX), None);

        // A lookbehind told what it is goes straight to the engine that
        // expresses it, landing where the untold path lands.
        assert!(matches!(
            tiered(r"(?<=USD )[0-9]+", NO_FLAGS, Some(Tier::Backtracking))
                .expect("the second tier compiles a lookbehind"),
            Compiled::Backtracking(_)
        ));

        // And a word that disagrees with the text is a routing question rather
        // than a semantic one: the backtracker expresses every pattern the
        // linear engine does, so a pattern wrongly claimed for it still
        // compiles and still matches.
        assert!(matches!(
            tiered("[a-z]+", NO_FLAGS, Some(Tier::Backtracking))
                .expect("the backtracker expresses a character class too"),
            Compiled::Backtracking(_)
        ));
    }

    /// A possessive quantifier gives back nothing it took. The linear engine
    /// reads `a*+` as `(?:a*)+`, which does, and the `regex` fuzz target found
    /// the difference.
    #[test]
    fn a_possessive_quantifier_gives_nothing_back() {
        for (pattern, subject, want) in [
            ("a*+a", "aaa", None),
            ("a*+b", "aab", Some((0, 3))),
            ("a?+a", "a", None),
            ("(?:a*)+a", "aaa", Some((0, 3))),
        ] {
            let each = search_each_tier(pattern, subject);
            let found = match each.linear {
                Some(found) => found,
                None => each
                    .backtracking
                    .expect("one engine compiles the pattern")
                    .expect("the search ends in its budget"),
            };
            assert_eq!(found, want, "{pattern}");
        }
    }

    /// A pattern neither engine can compile throws rather than matching
    /// nothing — `rule:core-classes/regex-syntax`'s "never silently ignored".
    #[test]
    fn a_pattern_neither_engine_accepts_throws() {
        let err = built("(unclosed", NO_FLAGS, "matches")
            .expect_err("an unclosed group is not a pattern");
        assert!(format!("{err:?}").contains("(unclosed"), "{err:?}");
        // A condition on a group that does not exist. The `regex` fuzz target
        // found that its search panicked.
        let err = built("(?(7))", NO_FLAGS, "matches").expect_err("there is no group 7");
        assert!(format!("{err:?}").contains("group 7"), "{err:?}");
    }

    /// A subroutine call is refused before `fancy-regex` builds it, in every
    /// syntax that engine reads as one. Built, `a|b\g0\g0` is 2^19 copies of
    /// itself and `a|b\g0\g0\g0` 3^19: the second ran the `regex` fuzz target
    /// out of memory, in the shape of [`FUZZ_SUBROUTINE_BLOWUP`].
    #[test]
    fn a_subroutine_call_is_refused_before_it_is_built() {
        for pattern in [
            FUZZ_SUBROUTINE_BLOWUP,
            r"a|b\g0\g0",
            r"a|b\g0\g0\g0",
            r"(a)\g1",
            r"(a)\g<1>",
            r"(a)\g'1'",
            r"(?<w>a)\g<w>",
            r"(?P<w>a)(?P>w)",
            r"(a)\g<-1>",
        ] {
            let refused = validate(pattern).expect_err(pattern);
            assert!(refused.contains("subroutine call"), "{pattern}: {refused}");
            // The runtime path reaches the same refusal, whatever tier a
            // literal was prepared for.
            for prepared in [None, Some(Tier::Backtracking)] {
                let refused = tiered(pattern, NO_FLAGS, prepared).expect_err(pattern);
                assert!(refused.contains("subroutine call"), "{pattern}: {refused}");
            }
        }
        // A backreference is not a subroutine call and stays on the second tier.
        assert_eq!(validate(r"(a)\1"), Ok(Tier::Backtracking));
    }

    /// The input the `regex` fuzz target ran out of memory on, byte for byte:
    /// two `\g0` calls of the whole pattern under a top-level alternation.
    const FUZZ_SUBROUTINE_BLOWUP: &str = "{|C{tion6%\x0b\0]G{?\n{|C{C|\x01\n\x0b\x03\x0b\\g0\x03\0\0\
        \\n\x16\n?3\n?+]C|\x01\n\x0b\x03\x03Punctuation6%\x0b\0]G{?\n{|C{C|\x01\n\x0b\x03\x0b\
        \\g0\x03\0\0\\n\x16\n?3\n?+]\x04\x01%Script?\n?,'";

    /// The catastrophic pair every backtracking-budget assertion below runs
    /// against: a backreference puts the pattern on the second tier and stops
    /// `fancy-regex` delegating the loop back to the linear engine, and forty
    /// `a`s followed by a `b` the pattern can never reach is 2^40 paths — far
    /// enough past [`BACKTRACK_BUDGET`] that no machine's speed enters into
    /// it, which is `rule:core-classes/regex-two-tiers`'s own reason for bounding steps and not seconds.
    const CATASTROPHIC: &str = r"^(a|a?)+\1$";

    /// `rule:core-classes/regex-two-tiers`: the backtracking tier runs under [`BACKTRACK_BUDGET`],
    /// attached where the program is **built** — so it is on every pattern
    /// that reaches the tier, rather than on the ones a member remembered to
    /// bound. A subject inside the budget still answers.
    #[test]
    fn a_backtracking_pattern_runs_under_a_throwing_step_budget() {
        let held = built(CATASTROPHIC, NO_FLAGS, "matches").expect("compiles");
        let Compiled::Backtracking(re) = &*held else {
            panic!("a backreference is not a pattern the linear engine expresses")
        };
        assert!(
            re.is_match("aa").is_ok(),
            "a short subject finishes inside the budget"
        );

        let subject = format!("{}b", "a".repeat(40));
        let err = re.is_match(&subject).expect_err("exhausts the budget");

        // The budget the program was built with is the one the throw names,
        // so a message can never quote a bound that is not the enforced one.
        let ctx = Ctx::buffered();
        let Fault::Thrown(class, message) =
            budget_exhausted(&ctx, "matches", CATASTROPHIC, STEPS, &err)
        else {
            panic!(
                "an exhausted step budget is an ordinary catchable throw, not a resource-limit fatal"
            )
        };
        assert!(matches!(class, nvs_runtime::ThrownClass::Runtime));
        assert!(message.contains(&STEPS.to_string()), "{message}");
        assert!(message.contains(CATASTROPHIC), "{message}");
    }

    /// `rule:core-classes/regex-two-tiers`'s load-bearing half: exhausting the budget **throws**,
    /// and never answers "no match".
    ///
    /// A call site that wrote the pattern as a check reads a falsy answer as
    /// *permitted*, so returning one turns a denial-of-service into an
    /// authorization bypass. PHP's `pcre.backtrack_limit` returns `false` for
    /// both "gave up" and "did not match", which is the behaviour this pins
    /// against — and it is asserted over every way a member reads the tier,
    /// because the distinction is lost the first time one of them swallows
    /// the error into an empty result.
    #[test]
    fn a_step_budget_exhaustion_throws_rather_than_returning_no_match() {
        let held = built(CATASTROPHIC, NO_FLAGS, "matches").expect("compiles");
        let Compiled::Backtracking(re) = &*held else {
            panic!("a backreference is not a pattern the linear engine expresses")
        };
        let subject = format!("{}b", "a".repeat(40));

        let predicate = re.is_match(&subject);
        assert!(predicate.is_err(), "answered {predicate:?} rather than Err");
        assert!(re.find(&subject).is_err(), "found a first match");
        assert!(re.captures(&subject).is_err(), "captured a first match");
    }

    /// A compiled pattern is held, so a loop over one pattern compiles it
    /// once — this module's own docs own what that spends.
    #[test]
    fn one_pattern_is_compiled_once_per_core() {
        let first = built(r"^cached-[a-z]+$", NO_FLAGS, "matches").expect("compiles");
        let again = built(r"^cached-[a-z]+$", NO_FLAGS, "matches").expect("compiles");
        assert!(Rc::ptr_eq(&first, &again));
    }

    /// A pattern's capture table is priced before the engine allocates it:
    /// a few groups cost kilobytes, fifty cost more than sixteen times an
    /// 8 KiB ceiling, and a request under that ceiling is refused the second
    /// pattern with nothing cached and without the table ever being held.
    // covers: Core\Regex::match
    #[test]
    fn a_search_whose_capture_table_the_request_cannot_afford_is_refused_first() {
        // The ceiling is configurable, so a small one and a pattern whose
        // table is past it test the same refusal a large pair would.
        let (groups, ceiling) = (50, 8 << 10);
        let few = tiered(r"([0-9]+)-([0-9]+)", NO_FLAGS, None).expect("compiles");
        assert!(search_cost(&few, r"([0-9]+)-([0-9]+)") < 64 * 1024);
        let many = "(a)".repeat(groups);
        let wide = tiered(&many, NO_FLAGS, None).expect("compiles");
        assert!(search_cost(&wide, &many) > 16 * ceiling);
        let backtracking = tiered(r"(a)\1", NO_FLAGS, None).expect("compiles");
        assert_eq!(search_cost(&backtracking, r"(a)\1"), 0);

        let mut ctx = Ctx::buffered();
        ctx.set_memory_limit(ceiling);
        let subject = OwnedValue::text(&"a".repeat(groups));
        let pattern = OwnedValue::text(&many);
        let args = [subject.get(), pattern.get(), Value::int(0)];
        assert!(nvs_runtime::call(nvs_core_regex_match::HELPER, &mut ctx, &args).is_err());
        assert!(
            ctx.memory_used() < ceiling,
            "{} bytes held",
            ctx.memory_used()
        );
        assert!(CACHE.with_borrow(|cache| cache.entries.iter().all(|entry| entry.pattern != many)));
        drop(subject);
        drop(pattern);
    }

    /// The four flags are part of the key, not of the text: one pattern under
    /// two flag sets is two compiled programs, and each behaves as its flags
    /// say — the property `regex-compile-carries-the-four-flags.nvst` then
    /// pins through the members, one flag at a time.
    #[test]
    fn the_flags_are_part_of_the_key_and_reach_the_engine() {
        let plain = built("^flagged-a+$", NO_FLAGS, "compile").expect("compiles");
        let folded = built("^flagged-a+$", FLAG_CASE_INSENSITIVE, "compile").expect("compiles");
        assert!(!Rc::ptr_eq(&plain, &folded));

        let matched = |held: &Compiled, subject: &str| match held {
            Compiled::Linear(re) => re.is_match(subject),
            Compiled::Backtracking(re) => re.is_match(subject).expect("within budget"),
        };
        assert!(!matched(&plain, "flagged-AAA"));
        assert!(matched(&folded, "flagged-AAA"));
    }

    /// Each flag is the PCRE modifier it is named for, over both tiers: the
    /// group [`effective`] wraps is the one spelling `regex` and `fancy-regex`
    /// both read, so a pattern means the same thing whichever tier took it.
    #[test]
    fn each_flag_is_the_pcre_modifier_it_replaces() {
        // `m` — `$` reaches a line ending rather than only the subject's end.
        assert_eq!(effective("a$", FLAG_MULTILINE), "(?m:a$)");
        // `s` — `.` covers a newline; `U` — the quantifiers swap greed.
        assert_eq!(
            effective("a.+b", FLAG_DOT_ALL | FLAG_UNGREEDY),
            "(?sU:a.+b)"
        );
        // No flag at all borrows the text rather than rewriting it.
        assert!(matches!(effective("a$", NO_FLAGS), Cow::Borrowed("a$")));

        let run = |pattern: &str, flags: u8, subject: &str| {
            let held = built(pattern, flags, "compile").expect("compiles");
            match &*held {
                Compiled::Linear(re) => re.find(subject).map(|found| found.as_str().to_owned()),
                Compiled::Backtracking(re) => re
                    .find(subject)
                    .expect("within budget")
                    .map(|found| found.as_str().to_owned()),
            }
        };
        assert_eq!(run("^b", FLAG_MULTILINE, "a\nbc"), Some("b".to_owned()));
        assert_eq!(run("a.c", FLAG_DOT_ALL, "a\nc"), Some("a\nc".to_owned()));
        assert_eq!(run("<.+>", FLAG_UNGREEDY, "<a><b>"), Some("<a>".to_owned()));
        // The same patterns with no flag. Under Miri these two are skipped,
        // because each compile there takes seconds and the test is near its limit.
        if !cfg!(miri) {
            assert_eq!(run("^b", NO_FLAGS, "a\nbc"), None);
            assert_eq!(run("<.+>", NO_FLAGS, "<a><b>"), Some("<a><b>".to_owned()));
        }
        // A flag group applies to every alternative, which is why it is a
        // group rather than a leading `(?i)` directive.
        assert_eq!(
            run("x|Y", FLAG_CASE_INSENSITIVE, "zy"),
            Some("y".to_owned())
        );
    }

    /// A linear program is one cache entry under every step budget, and a hit
    /// on it never reads the budget. A backtracking program is keyed by the
    /// budget it was built with.
    #[test]
    fn a_linear_hit_reads_no_budget_and_a_backtracking_one_is_keyed_by_it() {
        let linear =
            compiled(r"^budget-[0-9]+$", NO_FLAGS, "matches", &fixed(10)).expect("compiles");
        let unread = Budget {
            ctx: None,
            steps: OnceCell::new(),
        };
        let again = compiled(r"^budget-[0-9]+$", NO_FLAGS, "matches", &unread).expect("compiles");
        assert!(Rc::ptr_eq(&linear, &again));
        assert!(unread.steps.get().is_none(), "a linear hit read the budget");

        let narrow = compiled(r"(budget)\1", NO_FLAGS, "matches", &fixed(10)).expect("compiles");
        let wide = compiled(r"(budget)\1", NO_FLAGS, "matches", &fixed(20)).expect("compiles");
        assert!(!Rc::ptr_eq(&narrow, &wide));
    }

    /// The cache is bounded, and a miss on a full cache evicts the entry used
    /// least recently: a pattern used between every two misses outlives twice
    /// the capacity of one-off patterns, and the cache is full, never cleared.
    #[test]
    fn the_cache_evicts_its_least_recently_used_entry_one_at_a_time() {
        let hot = built("hot", NO_FLAGS, "matches").expect("compiles");
        for nth in 0..2 * CACHE_CAPACITY {
            built(&format!("bounded-{nth}"), NO_FLAGS, "matches").expect("compiles");
            let again = built("hot", NO_FLAGS, "matches").expect("compiles");
            assert!(Rc::ptr_eq(&hot, &again), "`hot` was evicted at {nth}");
        }
        CACHE.with_borrow(|cache| assert_eq!(cache.entries.len(), CACHE_CAPACITY));
        let oldest = format!("bounded-{}", CACHE_CAPACITY);
        let newest = format!("bounded-{}", 2 * CACHE_CAPACITY - 1);
        CACHE.with_borrow(|cache| {
            assert!(cache.entries.iter().all(|entry| entry.pattern != oldest));
            assert!(cache.entries.iter().any(|entry| entry.pattern == newest));
        });
    }

    /// The text a client types into a search box, different for each `nth`.
    fn typed(nth: usize) -> String {
        let letter = |at: usize| b"abcdefghijklmnopqrstuvwxyz"[(at * 7 + nth * (at / 26 + 1)) % 26];
        (0..4000)
            .map(|at| char::from(letter(at)))
            .chain(nth.to_string().chars())
            .collect()
    }

    /// A client chooses the text of a quoted pattern, so the cache is bounded
    /// in what its programs take and not only in their number. The tables a
    /// search fills count too, also where every later search is a hit.
    #[test]
    #[cfg_attr(miri, ignore = "fills the cache's bound, too slow for Miri")]
    fn long_quoted_patterns_take_no_more_memory_than_the_bound() {
        const SEARCHES: usize = 40;
        let mut ctx = Ctx::buffered();
        let bound = CACHE_BYTES.cast_signed();
        let start = nvs_runtime::budget::live_bytes();
        for own_text in [false, true] {
            for nth in 0..SEARCHES {
                let typed = typed(nth);
                let subject = OwnedValue::text(&if own_text {
                    format!("x {typed} {typed}")
                } else {
                    "the quick brown fox ".repeat(300)
                });
                let pattern = OwnedValue::text(&format!(r"(?i)\b{typed}\b"));
                let args = [subject.get(), pattern.get()];
                let found = nvs_runtime::call(nvs_core_regex_matches::HELPER, &mut ctx, &args)
                    .expect("the search runs");
                assert_eq!(found.as_bool(), Some(own_text));
            }
            let kept = nvs_runtime::budget::live_bytes() - start;
            let counted = CACHE.with_borrow(|cache| {
                let sum: usize = cache.entries.iter().map(|entry| entry.bytes).sum();
                assert_eq!(sum, cache.bytes, "the count drifted from the entries");
                assert!(!cache.entries.is_empty());
                sum.cast_signed()
            });
            assert!(kept <= bound, "{SEARCHES} long patterns keep {kept} bytes");
            assert!(
                (kept - counted).abs() <= kept / 10,
                "{kept} bytes are kept, and the entries count {counted}"
            );
        }
    }

    /// A program that is larger than the whole bound leaves alone, and the
    /// others stay.
    #[test]
    fn a_program_past_the_bound_evicts_itself_alone() {
        let small = built("small", NO_FLAGS, "matches").expect("compiles");
        let large = built("large", NO_FLAGS, "matches").expect("compiles");
        CACHE.with_borrow_mut(|cache| cache.grew(&large, CACHE_BYTES));
        CACHE.with_borrow(|cache| {
            assert_eq!(cache.entries.len(), 1);
            assert!(Rc::ptr_eq(&cache.entries[0].compiled, &small));
            assert_eq!(cache.bytes, cache.entries[0].bytes);
        });
    }

    /// A hit asks the request's memory ceiling for the capture table exactly
    /// as the miss that built the entry did, so a request the table does not
    /// fit is refused on a warm core too. The pattern has fifty groups and
    /// the ceiling is 16 KiB, under half its table.
    #[test]
    fn a_cache_hit_asks_the_memory_ceiling_as_a_miss_does() {
        let (groups, ceiling) = (50, 16 << 10);
        let wide = "(a)".repeat(groups);
        let warm = built(&wide, NO_FLAGS, "match").expect("compiles");
        assert!(search_cost(&warm, &wide) > 2 * ceiling);

        let mut ctx = Ctx::buffered();
        ctx.set_memory_limit(ceiling);
        let subject = OwnedValue::text("aaa");
        let pattern = OwnedValue::text(&wide);
        let args = [subject.get(), pattern.get(), Value::int(0)];
        assert!(nvs_runtime::call(nvs_core_regex_match::HELPER, &mut ctx, &args).is_err());
        drop(subject);
        drop(pattern);
    }

    /// A program the compiler forced onto the backtracking tier is never what
    /// a plain call runs, and a forced call reuses the backtracking program a
    /// plain call already built.
    #[test]
    fn a_forced_tier_is_part_of_the_cache_key() {
        let forced = compiled_prepared(
            r"^[0-9]+$",
            NO_FLAGS,
            "match",
            Some(Tier::Backtracking),
            &fixed(STEPS),
        )
        .expect("compiles");
        assert!(matches!(*forced, Compiled::Backtracking(_)));
        let plain = built(r"^[0-9]+$", NO_FLAGS, "match").expect("compiles");
        assert!(matches!(*plain, Compiled::Linear(_)));

        let routed = built(r"(a)\1", NO_FLAGS, "match").expect("compiles");
        let reused = compiled_prepared(
            r"(a)\1",
            NO_FLAGS,
            "match",
            Some(Tier::Backtracking),
            &fixed(STEPS),
        )
        .expect("compiles");
        assert!(Rc::ptr_eq(&routed, &reused));
    }

    /// `Core\Regex::compile` builds the program before it returns, so the
    /// first match against the handle is already a cache hit, and the
    /// `Pattern` carries the text as the program wrote it beside the flags
    /// [`pattern_of`] reads back. A pattern neither engine takes throws from
    /// `compile` itself, quoting the written text rather than [`effective`]'s
    /// flag-wrapped form.
    // covers: Core\Regex::compile
    #[test]
    fn compile_builds_eagerly_and_answers_the_written_text_beside_its_flags() {
        let mut ctx = Ctx::buffered();
        let (on, off) = (Value::bool(true), Value::bool(false));
        let written = OwnedValue::text(r"^order-[0-9]+$");
        let args = [Value::int(PREPARED_NONE), written.get(), on, off, on, off];
        let pattern = owned(
            nvs_runtime::call(nvs_core_regex_compile::HELPER, &mut ctx, &args).expect("compiles"),
        );

        let given = pattern_of(&pattern.get(), "match").expect("a `Pattern` is a pattern");
        assert_eq!(given.text.as_str_bytes(), Some(&br"^order-[0-9]+$"[..]));
        assert_eq!(given.flags, FLAG_CASE_INSENSITIVE | FLAG_DOT_ALL);
        let held = CACHE.with_borrow(|cache| {
            cache.entries.iter().any(|entry| {
                entry.pattern == r"^order-[0-9]+$"
                    && entry.flags == given.flags
                    && entry.budget == BACKTRACK_BUDGET
            })
        });
        assert!(held, "compile returned before the program was cached");

        let unclosed = OwnedValue::text("(unclosed");
        let args = [Value::int(PREPARED_NONE), unclosed.get(), on, off, off, off];
        assert!(nvs_runtime::call(nvs_core_regex_compile::HELPER, &mut ctx, &args).is_err());
        let message = ctx.take_pending().expect("a throw leaves its message");
        assert!(message.contains("`(unclosed`"), "{message}");
        assert!(!message.contains("(?i:"), "{message}");

        drop(pattern);
        drop(written);
        drop(unclosed);
    }

    /// `Core\Regex::match` starts at the grapheme `from` names, counts a
    /// negative one from the end, and answers `null` from the end onwards. The
    /// `Match` reports its offset in graphemes rather than bytes, so the
    /// two-byte `é` ahead of each run of digits moves it by one, not by two.
    // covers: Core\Regex::match
    #[test]
    fn match_searches_from_a_grapheme_index_and_answers_null_past_the_last_match() {
        let mut ctx = Ctx::buffered();
        let subject = OwnedValue::text("é1 é22");
        let digits = OwnedValue::text("[0-9]+");
        let mut found = Vec::new();
        for from in [0, 2, -2, 5, 6, 100] {
            let args = [subject.get(), digits.get(), Value::int(from)];
            let answer = owned(
                nvs_runtime::call(nvs_core_regex_match::HELPER, &mut ctx, &args).expect("answers"),
            );
            found.push(answer.get().obj_ptr().map(|object| {
                let groups = crate::instance::slot(object, GROUPS_SLOT);
                let held = crate::arr::borrowed(groups.array_ptr().expect("an array"));
                let whole = held
                    .get(b"0")
                    .and_then(|v| v.as_str_bytes().map(<[u8]>::to_vec))
                    .expect("group 0 is the whole match");
                let offset = crate::instance::slot(object, OFFSET_SLOT).as_int();
                (whole, offset.expect("an offset"))
            }));
        }
        assert_eq!(
            found,
            [
                Some((b"1".to_vec(), 1)),
                Some((b"22".to_vec(), 4)),
                Some((b"22".to_vec(), 4)),
                Some((b"2".to_vec(), 5)),
                None,
                None,
            ]
        );
        drop(subject);
        drop(digits);
    }

    /// `Core\Regex::matches` is unanchored on both engines, so only `^` and
    /// `$` make it ask about the whole subject, and a backtracking pattern
    /// that exhausts its step budget throws rather than answering `false`: a
    /// search that gave up has not shown the subject holds no match.
    // covers: Core\Regex::matches
    #[test]
    fn matches_is_unanchored_on_both_engines_and_throws_when_the_budget_runs_out() {
        let mut ctx = context();
        let mut ask = |subject: &str, pattern: &str| {
            let subject = OwnedValue::text(subject);
            let pattern = OwnedValue::text(pattern);
            let answer = nvs_runtime::call(
                nvs_core_regex_matches::HELPER,
                &mut ctx,
                &[subject.get(), pattern.get()],
            );
            drop(subject);
            drop(pattern);
            answer.ok().map(|found| found.as_bool().expect("a bool"))
        };
        assert_eq!(ask("AB-1234 extra", r"[A-Z]{2}-[0-9]{4}"), Some(true));
        assert_eq!(ask("AB-1234 extra", r"^[A-Z]{2}-[0-9]{4}$"), Some(false));
        assert_eq!(ask("x 11 y", r"([0-9])\1"), Some(true));
        assert_eq!(ask("x 12 y", r"^([0-9])\1$"), Some(false));
        let slow = format!("{}b", "a".repeat(40));
        assert_eq!(ask(&slow, r"^(a|a?)+\1$"), None);
    }

    /// `Core\Regex::matchAll` answers every match in subject order, with the
    /// grapheme offsets its one [`Cursor`] converts, and the two engines agree:
    /// `([0-9])\1*` needs a backreference, so it runs on the backtracking engine
    /// and must report the same runs at the same offsets as the linear `[0-9]+`
    /// over a subject whose runs are each one repeated digit. A pattern that
    /// matches nowhere answers an empty array rather than `null`.
    // covers: Core\Regex::matchAll
    #[test]
    fn match_all_answers_every_match_at_its_grapheme_offset_on_both_engines() {
        let mut ctx = Ctx::buffered();
        let subject = OwnedValue::text("é1 é22 x é333");
        let mut answers = Vec::new();
        for pattern in [r"[0-9]+", r"([0-9])\1*", "z"] {
            let pattern = OwnedValue::text(pattern);
            let args = [subject.get(), pattern.get()];
            let answer = owned(
                nvs_runtime::call(nvs_core_regex_match_all::HELPER, &mut ctx, &args)
                    .expect("answers"),
            );
            let list = crate::arr::borrowed(answer.get().array_ptr().expect("an array"));
            let found: Vec<_> = (0..list.count())
                .map(|nth| {
                    let object = list
                        .get(nth.to_string().as_bytes())
                        .and_then(|one| one.obj_ptr())
                        .expect("a `Match`");
                    let groups = crate::instance::slot(object, GROUPS_SLOT);
                    let whole = crate::arr::borrowed(groups.array_ptr().expect("an array"))
                        .get(b"0")
                        .and_then(|v| v.as_str_bytes().map(<[u8]>::to_vec))
                        .expect("group 0 is the whole match");
                    let offset = crate::instance::slot(object, OFFSET_SLOT).as_int();
                    (whole, offset.expect("an offset"))
                })
                .collect();
            answers.push(found);
            drop(answer);
            drop(pattern);
        }
        let runs = vec![
            (b"1".to_vec(), 1),
            (b"22".to_vec(), 4),
            (b"333".to_vec(), 10),
        ];
        assert_eq!(answers, [runs.clone(), runs, Vec::new()]);
        drop(subject);
    }

    /// `Core\Regex::replace` reads its replacement the way `preg_replace`
    /// does on both engines: a bare `$` takes at most two digits, so `$1st` is
    /// group 1 and then `st` rather than a group named `1st`, and a `$` that
    /// starts no reference is inserted as itself. `([0-9])(?!\1)` needs a
    /// backreference, so the second pattern runs on the backtracking engine
    /// and must expand the template exactly as the linear one does. A result
    /// larger than the request's memory limit stops before it is built.
    // covers: Core\Regex::replace
    #[test]
    fn replace_reads_a_group_reference_as_php_does_on_both_engines() {
        use Piece::{Group, Text};
        let names = [None, None, Some("name")];
        let template = |replacement| template(replacement, &names).expect("no memory limit is set");
        assert_eq!(template("plain"), [Text("plain")]);
        assert_eq!(
            template("$1st ${name} $$ $a $123 ${nope} $"),
            [
                Group(1),
                Text("st "),
                Group(2),
                Text(" "),
                Text("$"),
                Text(" "),
                Text("$"),
                Text("a "),
                Group(12),
                Text("3 "),
                Group(usize::MAX),
                Text(" "),
                Text("$"),
            ]
        );
        // A `${` with no name and `}` right after it is text, and a complete
        // reference later in the text is still read.
        let text: String = template("${${}${a b}${é}${name")
            .into_iter()
            .map(|piece| match piece {
                Text(text) => text,
                Group(_) => "a group",
            })
            .collect();
        assert_eq!(text, "${${}${a b}${é}${name");
        assert_eq!(
            template("${a${name}${2}"),
            [Text("$"), Text("{a"), Group(2), Group(2)]
        );
        // `copies` copies of a `matched`-byte match outgrow `memory_limit`
        // about four times.
        let (memory_limit, matched, copies) = (1 << 16, 1024, 250);
        let mut ctx = context();
        ctx.set_memory_limit(memory_limit);
        let mut replace = |subject: &str, pattern: &str, replacement: &str, limit: u64| {
            let strings = [
                OwnedValue::text(subject),
                OwnedValue::text(pattern),
                OwnedValue::text(replacement),
            ];
            let args = [
                strings[0].get(),
                strings[1].get(),
                strings[2].get(),
                Value::uint(limit),
            ];
            let answer = nvs_runtime::call(nvs_core_regex_replace::HELPER, &mut ctx, &args)
                .map(|out| {
                    let out = owned(out);
                    out.get().as_text().expect("a string").to_owned()
                })
                .ok();
            drop(strings);
            answer
        };
        for pattern in [r"([0-9])", r"([0-9])(?!\1)"] {
            let got = replace("1 2", pattern, "[$1st] $a $", u64::MAX);
            assert_eq!(got.as_deref(), Some("[1st] $a $ [2st] $a $"), "{pattern}");
            let got = replace("1 2", pattern, "<$0>", 1);
            assert_eq!(got.as_deref(), Some("<1> 2"), "{pattern}");
        }
        let slow = format!("{}b", "a".repeat(40));
        assert_eq!(replace(&slow, r"^(a|a?)+\1$", "x", u64::MAX), None);
        // The pattern is `a+` because Miri spends 13 s building `.+`'s Unicode
        // class, and the bound under test is the same for either.
        let long = "a".repeat(matched);
        assert_eq!(replace(&long, "a+", &"$0".repeat(copies), u64::MAX), None);
    }

    /// The pieces of a replacement and the text `quote` writes ask the memory
    /// limit before they grow. A piece takes many times the bytes of the `$x`
    /// it is read from.
    // covers: Core\Regex::replace, Core\Regex::quote
    #[test]
    #[cfg_attr(miri, ignore = "it reads many megabytes")]
    fn a_replacement_and_a_quoted_text_stop_at_the_memory_limit() {
        let subject = OwnedValue::text("a");
        let pattern = OwnedValue::text("a");
        let replacement = OwnedValue::text(&"$x".repeat(1 << 20));
        let dots = OwnedValue::text(&".".repeat(4 << 20));
        let replace = [
            subject.get(),
            pattern.get(),
            replacement.get(),
            Value::uint(u64::MAX),
        ];
        let past = [
            (
                "replace",
                most_past_the_limit(nvs_core_regex_replace::HELPER, &replace),
            ),
            (
                "quote",
                most_past_the_limit(nvs_core_regex_quote::HELPER, &[dots.get()]),
            ),
        ];
        assert!(
            past.iter().all(|(_, most)| *most < 256 << 10),
            "bytes past the limit: {past:?}"
        );
    }

    /// A one-parameter callable calling `invoke`: the arity and tag slots and
    /// the invoke row are all `nvs_runtime::call_callable` reads. The table is
    /// made once per `invoke` and test thread, and [`CALLABLE_TABLES`] frees it
    /// when the thread ends: a descriptor's address is its identity and must
    /// outlive every instance made from it, and every test releases its
    /// callables before it returns.
    fn callable_of(invoke: nvs_runtime::NvsFn) -> OwnedValue {
        let (table, id) = CALLABLE_TABLES.with(|tables| {
            let mut tables = tables.borrow_mut();
            let (table, id) = tables
                .entry(invoke as usize)
                .or_insert_with(|| callable_table(invoke));
            (std::ptr::from_ref::<nvs_runtime::ClassTable>(table), *id)
        });
        #[expect(
            unsafe_code,
            reason = "the table is boxed in `CALLABLE_TABLES`, which frees it only \
                      when this thread ends, and every value made from it is \
                      released before the test returns"
        )]
        let table: &'static nvs_runtime::ClassTable = unsafe { &*table };
        #[expect(
            unsafe_code,
            reason = "the table above outlives every instance made from it"
        )]
        let object = unsafe { nvs_runtime::NvsObj::new(table.desc(id)) };
        object.set_field(nvs_runtime::CALLABLE_ARITY_SLOT, Value::int(1));
        object.set_field(
            nvs_runtime::CALLABLE_PARAM_TAGS_SLOT,
            Value::int(i64::from(nvs_runtime::CALLABLE_PARAM_TAG_ANY)),
        );
        OwnedValue::from(object)
    }

    thread_local! {
        /// The class table [`callable_of`] makes for each `invoke`, keyed by its
        /// address, freed when the test thread ends.
        static CALLABLE_TABLES: std::cell::RefCell<
            std::collections::HashMap<
                usize,
                (Box<nvs_runtime::ClassTable>, nvs_runtime::ClassId),
            >,
        > = std::cell::RefCell::new(std::collections::HashMap::new());
    }

    /// The one-class table of a one-parameter callable calling `invoke`.
    fn callable_table(
        invoke: nvs_runtime::NvsFn,
    ) -> (Box<nvs_runtime::ClassTable>, nvs_runtime::ClassId) {
        let mut table = nvs_runtime::ClassTable::new();
        let id = table.define("{callable}", &["arity", "params"], &[]);
        #[expect(
            unsafe_code,
            reason = "each row's address is a function of this test that reads the slots \
                      the row declares, or one nothing here calls"
        )]
        unsafe {
            table.set_methods(
                id,
                vec![nvs_runtime::MethodRow {
                    name: nvs_runtime::CALLABLE_INVOKE.into(),
                    code: invoke as *const u8,
                    arity: 0,
                    param_tags: 0,
                    param_names: Default::default(),
                    param_types: Default::default(),
                    public: true,
                    protected: false,
                    native: false,
                    param_classes: Default::default(),
                    param_checks: Default::default(),
                    is_static: false,
                    by_reference: false,
                    declaring: None,
                }],
            );
        }
        table.set_callable(id);
        (Box::new(table), id)
    }

    /// Releases the receiver and the `Match` `call_callable` retained for a
    /// one-parameter callee, and answers `answer`.
    #[expect(
        unsafe_code,
        reason = "`call_callable` passes the receiver and one argument, each retained for this \
                  callee to release, and the address of a live `Value` for the result"
    )]
    unsafe fn answered(args: *const Value, out: *mut Value, answer: Value) -> i32 {
        unsafe {
            drop(OwnedValue::from_raw(*args));
            drop(OwnedValue::from_raw(*args.add(1)));
            *out = answer;
        }
        nvs_runtime::OK
    }

    /// `fn(Match $m) => "[" . $m->text() . "]"`.
    #[expect(unsafe_code, reason = "forwarding this callee's own contract")]
    unsafe extern "C" fn bracketed(_ctx: *mut Ctx, args: *const Value, out: *mut Value) -> i32 {
        let matched = unsafe { *args.add(1) };
        let groups = crate::instance::slot(matched.obj_ptr().expect("a `Match`"), GROUPS_SLOT);
        let whole = crate::arr::borrowed(groups.array_ptr().expect("an array"))
            .get(b"0")
            .and_then(|v| v.as_text().map(str::to_owned))
            .expect("group 0 is the whole match");
        let answer = Value::text(&format!("[{whole}]"));
        unsafe { answered(args, out, answer) }
    }

    /// `fn(Match $m) => 7` — an answer that is not a string.
    #[expect(unsafe_code, reason = "forwarding this callee's own contract")]
    unsafe extern "C" fn answers_an_int(
        _ctx: *mut Ctx,
        args: *const Value,
        out: *mut Value,
    ) -> i32 {
        unsafe { answered(args, out, Value::int(7)) }
    }

    /// `fn(Match $m) => Core\Str::repeat("x", 65536)`.
    #[expect(unsafe_code, reason = "forwarding this callee's own contract")]
    unsafe extern "C" fn answers_64_kib(
        _ctx: *mut Ctx,
        args: *const Value,
        out: *mut Value,
    ) -> i32 {
        let answer = Value::text(&"x".repeat(64 * 1024));
        unsafe { answered(args, out, answer) }
    }

    /// `Core\Regex::replaceWith` calls a real callable once per replaced match
    /// on both engines, and inserts its answer literally: the `$1` a callback
    /// answers stays two characters. `limit` counts replacements, an answer
    /// that is not a string throws, and a result larger than the request's
    /// memory limit stops before it is built.
    // covers: Core\Regex::replaceWith
    #[test]
    fn replace_with_inserts_the_callback_answer_literally_on_both_engines() {
        let limit = 1 << 20;
        let mut ctx = Ctx::buffered();
        ctx.set_memory_limit(limit);
        let mut replace_with =
            |subject: &str, pattern: &str, invoke: nvs_runtime::NvsFn, limit: u64| {
                let owned_args = [
                    OwnedValue::text(subject),
                    OwnedValue::text(pattern),
                    callable_of(invoke),
                ];
                let args = [
                    owned_args[0].get(),
                    owned_args[1].get(),
                    owned_args[2].get(),
                    Value::uint(limit),
                ];
                let answer =
                    nvs_runtime::call(nvs_core_regex_replace_with::HELPER, &mut ctx, &args)
                        .map(|out| {
                            let out = owned(out);
                            out.get().as_text().expect("a string").to_owned()
                        })
                        .ok();
                drop(owned_args);
                answer
            };
        // `([0-9])\1*` needs a backreference, so it runs on the backtracking engine.
        for pattern in [r"[0-9]+", r"([0-9])\1*"] {
            let got = replace_with("a1b22c", pattern, bracketed, u64::MAX);
            assert_eq!(got.as_deref(), Some("a[1]b[22]c"), "{pattern}");
            let got = replace_with("a1b22c", pattern, bracketed, 1);
            assert_eq!(got.as_deref(), Some("a[1]b22c"), "{pattern}");
            let got = replace_with("a1b22c", pattern, bracketed, 0);
            assert_eq!(got.as_deref(), Some("a1b22c"), "{pattern}");
        }
        let got = replace_with("x$1y", r"\$[0-9]", bracketed, u64::MAX);
        assert_eq!(got.as_deref(), Some("x[$1]y"));
        assert_eq!(replace_with("a1", "[0-9]", answers_an_int, u64::MAX), None);
        // One answer of 64 KiB more than `limit` holds puts the result past it.
        let many = "a".repeat(limit / (64 * 1024) + 1);
        assert_eq!(replace_with(&many, "a", answers_64_kib, u64::MAX), None);
    }

    /// Twenty thousand separators make twenty thousand and one pieces, an
    /// array larger than a 128 KiB limit. Under that limit `split` stops with
    /// a fault that names the limit, and the peak it leaves stays near
    /// the limit, which is what tells a check before each append from one
    /// made after the whole array was built.
    // covers: Core\Regex::split
    #[test]
    fn split_stops_at_the_memory_limit_rather_than_after_the_array() {
        let (separators, limit) = (20_000, 1 << 17);
        // Made before the context, so the subject is not on its balance.
        let strings = [
            OwnedValue::text(&",".repeat(separators)),
            OwnedValue::text(","),
        ];
        let args = [
            strings[0].get(),
            strings[1].get(),
            Value::int(i64::MAX),
            Value::bool(true),
        ];
        let mut ctx = Ctx::buffered();
        ctx.set_memory_limit(limit);
        let answered = nvs_runtime::call(nvs_core_regex_split::HELPER, &mut ctx, &args);
        let refusal = ctx.take_pending().map(Cow::into_owned);
        assert!(answered.is_err(), "split refuses an array past the limit");
        let refusal = refusal.expect("a refusal leaves its message in the context");
        assert!(refusal.contains("memory limit"), "{refusal}");
        assert!(
            ctx.memory_peak() < 2 * limit,
            "split stopped at the limit: peak {}",
            ctx.memory_peak()
        );
        drop(ctx);
        drop(strings);
    }

    /// `Core\Regex::split` reads `limit` by `Core\Str::split`'s three-sign
    /// rule on both engines: positive caps the pieces with the last holding
    /// the rest, negative drops pieces off the end, and `0` is one piece.
    /// `keepEmpty: false` drops empty pieces after the limit, and a
    /// backtracking pattern that runs out of steps throws.
    // covers: Core\Regex::split
    #[test]
    fn split_reads_limit_by_the_three_sign_rule_on_both_engines() {
        let mut ctx = context();
        let mut split = |subject: &str, pattern: &str, limit: i64, keep_empty: bool| {
            let strings = [OwnedValue::text(subject), OwnedValue::text(pattern)];
            let args = [
                strings[0].get(),
                strings[1].get(),
                Value::int(limit),
                Value::bool(keep_empty),
            ];
            let answer = nvs_runtime::call(nvs_core_regex_split::HELPER, &mut ctx, &args)
                .map(|out| {
                    let out = owned(out);
                    let list = crate::arr::borrowed(out.get().array_ptr().expect("an array"));
                    let pieces: Vec<String> = (0..list.count())
                        .map(|nth| {
                            list.get(nth.to_string().as_bytes())
                                .and_then(|piece| piece.as_text().map(str::to_owned))
                                .expect("a string piece")
                        })
                        .collect();
                    drop(out);
                    pieces
                })
                .ok();
            drop(strings);
            answer
        };
        // `([0-9])\1*` needs a backreference, so it runs on the backtracking engine.
        for pattern in [r"[0-9]+", r"([0-9])\1*"] {
            let all = split("a1b22c3", pattern, i64::MAX, true);
            assert_eq!(
                all.as_deref(),
                Some(&["a", "b", "c", ""].map(String::from)[..]),
                "{pattern}"
            );
            let two = split("a1b22c3", pattern, 2, true);
            assert_eq!(
                two.as_deref(),
                Some(&["a", "b22c3"].map(String::from)[..]),
                "{pattern}"
            );
            let dropped = split("a1b22c3", pattern, -2, true);
            assert_eq!(
                dropped.as_deref(),
                Some(&["a", "b"].map(String::from)[..]),
                "{pattern}"
            );
            let one = split("a1b22c3", pattern, 0, true);
            assert_eq!(
                one.as_deref(),
                Some(&["a1b22c3"].map(String::from)[..]),
                "{pattern}"
            );
            let kept = split("1a22", pattern, i64::MAX, false);
            assert_eq!(
                kept.as_deref(),
                Some(&["a"].map(String::from)[..]),
                "{pattern}"
            );
        }
        let slow = format!("{}b", "a".repeat(40));
        assert_eq!(split(&slow, r"^(a|a?)+\1$", i64::MAX, true), None);
    }

    /// `Core\Regex::quote` escapes every character either engine gives a
    /// meaning to, so its result compiles on the linear engine and matches
    /// its own literal, inside a larger text, and nothing else.
    // covers: Core\Regex::quote
    #[test]
    fn quote_escapes_every_meta_character_so_the_result_matches_only_its_text() {
        let mut ctx = Ctx::buffered();
        let literal = r"#$&()*+-.?[\]^{|}~ a.b";
        let argument = OwnedValue::text(literal);
        let quoted = owned(
            nvs_runtime::call(nvs_core_regex_quote::HELPER, &mut ctx, &[argument.get()])
                .expect("quotes"),
        );
        let pattern = quoted.get().as_text().expect("a string").to_owned();
        assert_eq!(pattern, r"\#\$\&\(\)\*\+\-\.\?\[\\\]\^\{\|\}\~ a\.b");
        let held = built(&pattern, NO_FLAGS, "quote").expect("compiles");
        let Compiled::Linear(re) = &*held else {
            panic!("a quoted literal needs no backtracking")
        };
        assert!(re.is_match(literal));
        assert!(re.is_match(&format!("before {literal} after")));
        assert!(!re.is_match(r"#$&()*+-.?[\]^{|}~ axb"));
        drop(argument);
        drop(quoted);
    }

    /// A pattern the backtracking tier takes that spends few steps and much
    /// work: at every position of a run of `a`s, the lookahead scans the rest
    /// of the run for a `b` that is not there. One backtrack per position, and
    /// a scan of the subject's length at each.
    const LOOKAHEAD: &str = r"(?=a*b)a";

    /// `LOOKAHEAD`'s subject: a run of `a`s, long enough that one scan of it
    /// is more than one poll's worth of work.
    fn long_run() -> String {
        "a".repeat(1 << 18)
    }

    /// `rule:http-server/time-is-bounded-inside-a-helper`: a backtracking
    /// search reads the request's deadline from inside the engine. With the
    /// deadline passed it stops with the engine's interrupt, and with time
    /// left the same search runs to its answer. Outside [`with_deadline`]
    /// the poll reads no request.
    #[test]
    #[cfg_attr(miri, ignore = "scans megabytes, which Miri runs for minutes")]
    fn a_backtracking_search_stops_at_an_expired_deadline() {
        let Compiled::Backtracking(re) = tiered(LOOKAHEAD, NO_FLAGS, None).expect("compiles")
        else {
            panic!("a lookahead is not a pattern the linear engine expresses")
        };
        let subject = long_run();

        let expired = Ctx::buffered();
        expired.expire_deadline();
        let stopped = with_deadline(&expired, || re.is_match(&subject));
        assert!(
            matches!(
                stopped,
                Err(fancy_regex::Error::RuntimeError(
                    fancy_regex::RuntimeError::Interrupted
                ))
            ),
            "{stopped:?}"
        );
        assert!(!deadline_passed(), "the word is the call's alone");

        let live = Ctx::buffered();
        let short = "a".repeat(4096);
        assert!(matches!(
            with_deadline(&live, || re.is_match(&short)),
            Ok(false)
        ));
    }

    thread_local! {
        /// How many times [`counted`] was called on this thread.
        static POLLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    /// A poll that counts its calls and never stops the search.
    fn counted() -> bool {
        POLLS.with(|polls| polls.set(polls.get() + 1));
        false
    }

    /// The polls a search of `LOOKAHEAD` over `length` `a`s makes.
    fn polls_over(length: usize) -> usize {
        let re = fancy_regex::RegexBuilder::new(LOOKAHEAD)
            .backtrack_limit(STEPS)
            .poll(counted)
            .build()
            .expect("compiles");
        POLLS.with(|polls| polls.set(0));
        assert!(!re.is_match(&"a".repeat(length)).expect("within budget"));
        POLLS.with(std::cell::Cell::get)
    }

    /// The engine polls by the work it does, and a scan is work. `LOOKAHEAD`
    /// over `n` `a`s scans about `n * n / 2` bytes with one backtrack per
    /// position, so doubling `n` scans four times the bytes. The polls follow
    /// the bytes: about one per 4,096 units of 64 bytes, and four times as
    /// many at twice the length.
    #[test]
    #[cfg_attr(miri, ignore = "scans megabytes, which Miri runs for minutes")]
    fn the_backtracking_tier_polls_in_step_with_the_bytes_it_scans() {
        let unit = 64 * 4096;
        let (short, long) = (4096, 8192);
        let scanned = |n: usize| n * n / 2;
        let (few, many) = (polls_over(short), polls_over(long));
        assert!(
            few >= scanned(short) / unit / 2,
            "{few} polls over {short} bytes"
        );
        assert!(
            few <= scanned(short) / unit * 2 + 2,
            "{few} polls over {short} bytes"
        );
        assert!(
            many >= few * 3,
            "{few} polls, then {many} at twice the length"
        );
        assert!(
            many <= few * 5 + 2,
            "{few} polls, then {many} at twice the length"
        );
    }

    /// A lookbehind of a fixed length walks back over that many characters at
    /// each position, and each one is work.
    #[test]
    #[cfg_attr(miri, ignore = "walks over millions of characters")]
    fn a_long_lookbehind_polls_in_step_with_the_characters_it_walks() {
        const BACK: usize = 4000;
        let re = fancy_regex::RegexBuilder::new(&format!("(?<=b.{{{BACK}}})a"))
            .backtrack_limit(STEPS)
            .poll(counted)
            .build()
            .expect("compiles");
        POLLS.with(|polls| polls.set(0));
        assert!(!re.is_match(&"a".repeat(2 * BACK)).expect("within budget"));
        let polls = POLLS.with(std::cell::Cell::get);
        assert!(polls >= BACK * BACK / 4096 / 2, "{polls} polls");
    }

    /// A text of `a` and `-` in no order, so the lazy automaton meets new
    /// states for as long as it reads.
    fn mixed_text(length: usize) -> String {
        let mut seed: u32 = 1;
        (0..length)
            .map(|_| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                if seed >> 31 == 0 { 'a' } else { '-' }
            })
            .collect()
    }

    /// A pattern of the linear tier that finds nothing in [`mixed_text`] and
    /// makes about one new state per character.
    const MANY_STATES: &str = "[ab][a-]{40}[bc]";

    /// `rule:http-server/time-is-bounded-inside-a-helper`: each member that
    /// searches ends as the `FATAL` where the deadline passed in a linear
    /// search with no match, and never returns what the stopped search found.
    /// The last pattern is one the backtracking engine gives to the linear one.
    #[test]
    #[cfg_attr(miri, ignore = "searches a long text, which Miri runs for minutes")]
    fn every_member_is_fatal_where_a_search_of_the_linear_engine_stopped() {
        let text = OwnedValue::text(&mixed_text(1 << 14));
        let delegated = format!("(?:{MANY_STATES})(?!a)");
        for pattern in [MANY_STATES, &delegated] {
            let pattern = OwnedValue::text(pattern);
            let (text, pattern) = (text.get(), pattern.get());
            let empty = OwnedValue::text("");
            let whole = Value::int(i64::MAX);
            let run = |ctx: &mut Ctx| {
                [
                    nvs_runtime::call(nvs_core_regex_matches::HELPER, ctx, &[text, pattern]),
                    nvs_runtime::call(
                        nvs_core_regex_match::HELPER,
                        ctx,
                        &[text, pattern, Value::int(0)],
                    ),
                    nvs_runtime::call(nvs_core_regex_match_all::HELPER, ctx, &[text, pattern]),
                    nvs_runtime::call(
                        nvs_core_regex_replace::HELPER,
                        ctx,
                        &[text, pattern, empty.get(), Value::uint(u64::MAX)],
                    ),
                    nvs_runtime::call(
                        nvs_core_regex_replace_with::HELPER,
                        ctx,
                        &[text, pattern, Value::null(), Value::uint(u64::MAX)],
                    ),
                    nvs_runtime::call(
                        nvs_core_regex_split::HELPER,
                        ctx,
                        &[text, pattern, whole, Value::bool(true)],
                    ),
                ]
                .map(|answer| answer.map(|value| drop(owned(value))))
            };
            assert_eq!(run(&mut context()), [Ok(()); 6]);
            let mut expired = context();
            expired.expire_deadline();
            assert_eq!(run(&mut expired), [Err(nvs_runtime::FATAL); 6]);
        }
    }

    /// `rule:http-server/time-is-bounded-inside-a-helper`: a member over many
    /// short searches of the backtracking engine reads the deadline between two
    /// matches, because no such search reaches a poll of its own. One that goes
    /// on builds a result past this memory limit, so the breach shows it.
    // covers: Core\Regex::matchAll, Core\Regex::replace
    // covers: Core\Regex::replaceWith, Core\Regex::split
    #[test]
    #[cfg_attr(miri, ignore = "matches tens of thousands of times")]
    fn many_short_backtracking_searches_stop_at_an_expired_deadline() {
        let subject = OwnedValue::text(&"1 ".repeat(1 << 15));
        let pattern = OwnedValue::text(r"([0-9])(?!\1)");
        let long = OwnedValue::text(&"$0".repeat(100));
        let (text, pattern) = (subject.get(), pattern.get());
        let every = Value::uint(u64::MAX);
        let cases: [(&str, nvs_runtime::Helper, &[Value]); 4] = [
            (
                "matchAll",
                nvs_core_regex_match_all::HELPER,
                &[text, pattern],
            ),
            (
                "replace",
                nvs_core_regex_replace::HELPER,
                &[text, pattern, long.get(), every],
            ),
            (
                "replaceWith",
                nvs_core_regex_replace_with::HELPER,
                &[text, pattern, Value::null(), every],
            ),
            (
                "split",
                nvs_core_regex_split::HELPER,
                &[text, pattern, Value::int(i64::MAX), Value::bool(true)],
            ),
        ];
        let went_on = cases.map(|(name, helper, args)| {
            let mut ctx = context();
            ctx.set_memory_limit(1 << 20);
            ctx.expire_deadline();
            let answer = nvs_runtime::call(helper, &mut ctx, args).map(|value| drop(owned(value)));
            assert_eq!(answer, Err(nvs_runtime::FATAL), "{name}");
            (name, ctx.memory_breach().is_some())
        });
        assert!(
            went_on.iter().all(|(_, breached)| !breached),
            "members that went on past the deadline: {went_on:?}"
        );
    }

    thread_local! {
        /// The number of polls after which [`stop_later`] says stop.
        static STOP_AFTER: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    /// Counts its calls, and says stop on every call after [`STOP_AFTER`].
    fn stop_later() -> bool {
        POLLS.with(|polls| {
            polls.set(polls.get() + 1);
            polls.get() > STOP_AFTER.with(std::cell::Cell::get)
        })
    }

    /// `search` with a stop after `limit` polls: its answer, and its polls.
    fn stopped_after<T>(limit: usize, search: impl FnOnce() -> T) -> (T, usize) {
        POLLS.with(|polls| polls.set(0));
        STOP_AFTER.with(|cell| cell.set(limit));
        let answer = regex_automata::util::poll::with(stop_later, search);
        (answer, POLLS.with(std::cell::Cell::get))
    }

    /// The patch in `vendor/regex-automata`: the lazy automaton polls once per
    /// new state and the `PikeVM` by its work, and a search ends soon after its
    /// poll says stop. One that went on would poll thousands of times more.
    #[test]
    #[cfg_attr(miri, ignore = "searches a long text, which Miri runs for minutes")]
    fn a_linear_search_polls_by_its_work_and_ends_at_the_stop() {
        let text = mixed_text(1 << 16);
        let lazy = || regex::Regex::new(MANY_STATES).expect("compiles");
        let re = lazy();
        let (found, polls) = stopped_after(usize::MAX, || re.is_match(&text));
        assert!(!found && polls > 1000, "{polls} polls");
        let re = lazy();
        let (_, polls) = stopped_after(10, || re.is_match(&text));
        assert!(polls <= 20, "{polls} polls after a stop at the tenth");

        let vm = regex_automata::nfa::thompson::pikevm::PikeVM::new(MANY_STATES).expect("compiles");
        let mut cache = vm.create_cache();
        let (found, polls) = stopped_after(usize::MAX, || vm.is_match(&mut cache, &text));
        assert!(!found && polls > 100, "{polls} polls");
        assert_eq!(
            stopped_after(3, || vm.is_match(&mut cache, &text)),
            (false, 4)
        );
    }

    /// A stop at any poll leaves the program as it was: nothing panics, and the
    /// next search finds what the first one found. Each pattern takes another
    /// way through the engine: from the front, from a literal at the end, from
    /// a literal in the middle, and from the end of the text.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "runs hundreds of searches, which Miri runs for minutes"
    )]
    fn a_program_is_right_after_a_stop_at_any_poll() {
        let text = format!("{}xyz{}", mixed_text(600), mixed_text(600));
        for pattern in [
            "([a-])([a-]{12})([xc])",
            "([a-]{12})+(xyz)",
            "([a-]{8,12})xyz([a-]{8})",
            "([a-]{12})[a-]$",
        ] {
            let search = |re: &regex::Regex| -> Vec<(usize, usize)> {
                re.captures_iter(&text)
                    .map(|caps| caps.get(0).expect("the whole match"))
                    .map(|whole| (whole.start(), whole.end()))
                    .collect()
            };
            let expected = search(&regex::Regex::new(pattern).expect("compiles"));
            assert!(!expected.is_empty(), "{pattern}");
            for limit in 0..60 {
                let re = regex::Regex::new(pattern).expect("compiles");
                let _ = stopped_after(limit, || search(&re));
                assert_eq!(
                    search(&re),
                    expected,
                    "{pattern}, a stop after {limit} polls"
                );
            }
        }
    }

    /// `rule:core-classes/regex-two-tiers`'s two endings stay apart. A search
    /// the deadline stopped is the CPU or wall-time `FATAL`, which no `catch`
    /// sees. A spent step budget is the catchable throw. When both are true,
    /// the deadline wins: the request is over.
    #[test]
    #[cfg_attr(miri, ignore = "scans megabytes, which Miri runs for minutes")]
    fn a_deadline_inside_a_backtracking_search_is_fatal_and_a_spent_budget_is_thrown() {
        let run = |ctx: &mut Ctx, subject: &str, pattern: &str| {
            let strings = [OwnedValue::text(subject), OwnedValue::text(pattern)];
            let args = [strings[0].get(), strings[1].get()];
            let status = nvs_runtime::call(nvs_core_regex_matches::HELPER, ctx, &args);
            drop(strings);
            status.map(|_| ())
        };
        let exhausting = format!("{}b", "a".repeat(40));

        let mut expired = context();
        expired.expire_deadline();
        assert_eq!(
            run(&mut expired, &long_run(), LOOKAHEAD),
            Err(nvs_runtime::FATAL)
        );
        let mut expired = context();
        expired.expire_deadline();
        assert_eq!(
            run(&mut expired, &exhausting, CATASTROPHIC),
            Err(nvs_runtime::FATAL)
        );

        let mut live = context();
        assert_eq!(
            run(&mut live, &exhausting, CATASTROPHIC),
            Err(nvs_runtime::THROWN)
        );
    }

    /// The step budget the cases above build their patterns under. It is the
    /// shipped [`BACKTRACK_BUDGET`], except under Miri. There, a thousand
    /// steps take about four seconds, so the cases exhaust a thousand.
    /// [`CATASTROPHIC`] over forty `a`s still needs far more than either.
    const STEPS: usize = if cfg!(miri) { 1_000 } else { BACKTRACK_BUDGET };

    /// [`compiled`] at [`STEPS`], which is what every case above wants: none
    /// of them is about a configured budget, and threading the constant
    /// through each call would say so once per line.
    fn built(pattern: &str, flags: u8, member: &str) -> Result<Rc<Compiled>, Fault> {
        compiled(pattern, flags, member, &fixed(STEPS))
    }

    /// [`build`] at the same budget, for the cases that ask which tier a
    /// pattern lands on — a question no budget changes.
    fn tiered(pattern: &str, flags: u8, prepared: Option<Tier>) -> Result<Compiled, String> {
        build(pattern, flags, prepared, Backtrack::Within(STEPS))
    }

    /// A buffered context whose requests run their backtracking patterns
    /// under [`STEPS`], for the cases that call a member and so read the
    /// budget out of the configuration.
    fn context() -> Ctx {
        let mut ctx = Ctx::buffered();
        if cfg!(miri) {
            ctx.set_config(crate::tests::granting(&format!(
                "[limits]\nmax_regex_steps = {STEPS}\n"
            )));
        }
        ctx
    }

    /// The budget is `[limits] max_regex_steps` and an unconfigured request
    /// gets [`BACKTRACK_BUDGET`].
    ///
    /// Four readings and then the engine: nothing written is the constant, a
    /// narrower number and a wider one are each taken as written, and `false`
    /// is not a spelling for a tier that may backtrack forever. The last two
    /// assertions are what makes the directive more than a parsed key — the
    /// number reaches the built program, and two budgets on one core are two
    /// entries in [`CACHE`] rather than one request running under another's
    /// ceiling.
    #[test]
    fn the_regex_step_budget_is_a_limits_directive_with_the_constant_as_its_default() {
        assert_eq!(step_budget(&Ctx::buffered()), BACKTRACK_BUDGET);

        let configured = |written: &str| {
            let mut ctx = Ctx::buffered();
            ctx.set_config(crate::tests::granting(written));
            step_budget(&ctx)
        };
        assert_eq!(configured("[limits]\nmax_regex_steps = 64\n"), 64);
        assert_eq!(
            configured("[limits]\nmax_regex_steps = 4000000\n"),
            4_000_000
        );
        assert_eq!(
            configured("[limits]\nmax_regex_steps = false\n"),
            BACKTRACK_BUDGET,
            "`false` is not a spelling for a tier that may backtrack forever"
        );

        let narrow = compiled(CATASTROPHIC, NO_FLAGS, "matches", &fixed(64)).expect("compiles");
        let Compiled::Backtracking(re) = &*narrow else {
            panic!("a backreference is not a pattern the linear engine expresses")
        };
        assert!(
            re.is_match(&format!("{}b", "a".repeat(40))).is_err(),
            "a narrowed budget is the one the engine runs under"
        );

        let shipped = built(CATASTROPHIC, NO_FLAGS, "matches").expect("compiles");
        assert!(
            !Rc::ptr_eq(&shipped, &narrow),
            "the budget is part of the cache key, or one request runs under another's"
        );
    }
}
