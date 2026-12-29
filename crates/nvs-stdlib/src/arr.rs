//! `Core\Arr`, over `nvs_runtime`'s insertion-ordered, copy-on-write `array<T>`.
//!
//! Every member here is pure (`rule:core-api/shape-rules` R3) and borrows its subject rather
//! than consuming it — see [`crate`]'s own docs for why that falls out of
//! being a helper rather than being a rule this module states.
//!
//! # A member that calls back holds what it walks
//!
//! A borrowed subject has no reference of its own, so when it was reached
//! through a property, the property's is the only one. A callback that writes
//! to that property then writes into the array under the cursor: an append is
//! walked in turn, and the walk never ends. So every member that calls back
//! into Novis code takes its array arguments through [`Held`], which retains
//! each for the length of the walk. The callback's write then copies first,
//! exactly as it does inside the language's own `foreach`, and the walk reads
//! the array as it was at the call — PHP's `array_filter` and friends behave
//! the same. **What it spends:** one retain and one release per array argument
//! per call, and no allocation. A member that never runs Novis code borrows
//! for free through [`borrowed`].
//!
//! # `array<T|U>` is written literally, not flattened to `array<mixed>`
//!
//! `rule:types/array-combination` writes all four combination members as `array<T|U>`, and the registry
//! can state exactly that: a union is legal in either direction
//! ([`crate::registry::CoreTy::Union`]), so the return type is
//! [`COMBINED`] rather than the `array<mixed>` that would be the safe
//! fallback. It is never worse and usually better — `overlay` over two
//! `array<string>`s answers `array<string>`, which a call site can index and
//! read without a cast, where `array<mixed>` would force one at every use.
//!
//! What that costs is a *shape* rule the published signature already implies and
//! this is the one place it is written down: `T` binds from the base and `U`
//! from the **first** trailing layer (`nvs_types::generics` binds
//! first-occurrence-wins and substitutes before it checks a single argument),
//! so every later layer is checked against the first layer's element type.
//! Combining three arrays of three unrelated element types is therefore a
//! type error rather than an `array<mixed>`; a call that means it widens the
//! layers to `array<mixed>` itself, which element-covariance-on-read makes
//! free.
//!
//! # `on` selects, `by` maps what it selected
//!
//! `difference` and `intersection` take `{on?: SetOn, by?: callable, comparator?:
//! callable}`, and the twelve PHP functions they replace differ only in how
//! those three interact. The rule: **`on`
//! selects the part of an entry that is compared — the value, the key, or
//! both — and `by` and `comparator` apply to the part it selected.** So a
//! `by` under `Arr::SetOn::Keys` replaces the *key*, not the
//! value; it is never an option that could not change the answer.
//! [`comparison_subject`] and [`set_member`] hold the mechanics and the cost.
//!
//! # A callback that does not want a key is never handed one
//!
//! [`nvs_core_arr_map()`], [`nvs_core_arr_filter()`], [`nvs_core_arr_reduce()`],
//! [`nvs_core_arr_group_counts()`] and the four predicate members [`find_slot`]
//! serves each call back into Novis code per entry, and `Core\Arr`'s rule that every
//! callback receives `($value, $key)` and may declare fewer parameters means the key is
//! frequently built and then dropped by the trimming in
//! `nvs_runtime::call_callable`. On a list that is a rendered decimal and an
//! `NvsStr` allocation per entry, for nothing. So each of them reads
//! `nvs_runtime::callable_arity` **once before the loop** and builds the key
//! only where the callback declared a parameter to receive it.
//!
//! Rendering it *where it is wanted* is a rule and not a convenience: `rule:types/arrays` makes the `$key` a callback receives a `string` over every array shape,
//! so a packed list's `SlotKey::Index` becomes a decimal here even though
//! [`store_at`] just below would take the position as it stands. Handing the
//! position on unrendered is what that section refuses, since it would make a
//! callback's `$key` type depend on how the subject is stored. It is visible
//! now that `nvs_runtime::call_callable` checks each argument against the
//! parameter tags the callable declared: a callback writing `int $k` throws
//! `LogicError` at the call, on a list exactly as on a map, rather than
//! reading a string's payload as an integer.
//!
//! Preserving a key is not the same as rendering one, which is the other half:
//! [`store_at`] writes an entry back under `nvs_runtime::SlotKey`, the key in
//! whichever form the subject's own shape already holds it, so a `map` over a
//! list allocates no keys at all and a `filter` allocates them only where it
//! left a gap. `nvs-runtime`'s
//! `a_callback_that_does_not_want_a_key_synthesizes_none` is the guard.
//!
//! [`nvs_core_arr_sort()`] takes the same rule one step further, because it is
//! the one member that may not need the keys *at all*: with `preserveKeys`
//! false and no `by` callable declaring a second parameter, nothing downstream
//! can observe a key, so its walk collects none rather than collecting and
//! discarding them.
//!
//! # No zip and no map over several arrays
//!
//! A map over several arrays at once, and a zip, have no member: each is a
//! `foreach` over `Arr::keys`. A zip's element type would be `array<T|U>`,
//! which gives up the element typing every other member here is checked by.

use nvs_runtime::{
    Ctx, Decimal, Fault, NvsArray, NvsStr, OwnedSubject, OwnedValue, SlotKey, Tag, ThrownClass,
    Value,
};

use nvs_runtime::TypeArguments::{Proven, Unknown};

use crate::ordering::compare_values;
use crate::registry::{
    CaseDoc, ClassDoc, Const, CoreClass, CoreEnum, CoreMethod, CoreOption, CoreTy, EnumDoc,
    ErrorDoc, KeyOrigin, MethodDoc, ParamDoc, Qual, TextOrigin,
};

// ============================================================================
// Registration — this class's rows, its enum, and where its symbols live
// ============================================================================

/// `Core\Arr`'s class card — `rule:core-api/reference-card`.
const CARD: ClassDoc = ClassDoc {
    short: "Works with arrays. It finds, sorts, changes and combines elements. Every method returns \
            a new array, and the array you pass in does not change.",
};

/// The members whose result keeps every key of the subject, their first
/// parameter, by symbol.
///
/// For each, `nvs_types` writes the key of the subject and of the result as
/// [`crate::registry::ARRAY_KEY_VAR`], so a call over an `array<E, T>`
/// returns an `array<E, U>`, and a call over a string-keyed array the plain
/// `array<U>` the row writes (`rule:types/arrays`). A roster beside the rows,
/// and not a `CoreTy` variant, so no walk over the registry's types has a
/// second array form to miss. A member that keeps the keys only under an
/// option, such as `slice` or `sort` with `preserveKeys`, is not here: its
/// result type cannot follow an option's value, so it stays `array<T>`, which
/// `as array<E, T>` converts back. **What it spends:** nothing at run time.
pub const KEEPS_KEYS: &[&str] = &[
    "nvs_core_arr_filter",
    "nvs_core_arr_map",
    "nvs_core_arr_without_null",
    "nvs_core_arr_sort_by_key",
    "nvs_core_arr_unique",
];

/// The members outside [`KEEPS_KEYS`] whose result can have keys of an array
/// argument, by symbol, whatever their options say.
///
/// `nvs_types` writes the key of each result as
/// [`crate::registry::COPIED_KEY_VAR`], so a key from outside stays `tainted`
/// in the result (`rule:security/taint-propagation`). A member that numbers
/// its result, such as `values`, is not here.
/// `crates/nvs-stdlib/tests/taint_signatures.rs` holds this list to its own.
/// **What it spends:** nothing at run time.
pub const COPIES_KEYS: &[&str] = &[
    "nvs_core_arr_slice",
    "nvs_core_arr_replace_range",
    "nvs_core_arr_chunk",
    "nvs_core_arr_append",
    "nvs_core_arr_prepend",
    "nvs_core_arr_without_first",
    "nvs_core_arr_without_last",
    "nvs_core_arr_pad_start",
    "nvs_core_arr_pad_end",
    "nvs_core_arr_reverse",
    "nvs_core_arr_sort",
    "nvs_core_arr_overlay",
    "nvs_core_arr_overlay_deep",
    "nvs_core_arr_underlay",
    "nvs_core_arr_append_all",
    "nvs_core_arr_difference",
    "nvs_core_arr_intersection",
    "nvs_core_html_merge_attributes",
    "nvs_core_task_map",
];

/// The members whose key, given back or handed to a callback, is the enum
/// `E` of an `array<E, T>` subject, by symbol.
///
/// `nvs_types` keys their subject by [`crate::registry::ARRAY_KEY_VAR`] too,
/// and binds the key [`crate::registry::KEY_VAR`] to `E` when the subject is
/// an `array<E, T>` (`rule:types/arrays`). The two halves that make that
/// sound are run-time ones. A callback's key is built as the case by
/// `KeyArg`, read off the callable's declared parameter. A key a member on
/// [`GIVES_KEYS_BACK`] returns is turned into the case after the call by
/// `nvs_ir`'s `Helper::KeyAsCase`. A member that hands its callback a key and
/// is not here gives it as a `string`.
pub const ENUM_KEYS: &[&str] = &[
    "nvs_core_arr_filter",
    "nvs_core_arr_map",
    "nvs_core_arr_map_keys",
    "nvs_core_arr_group_by",
    "nvs_core_arr_reduce",
    "nvs_core_arr_find",
    "nvs_core_arr_find_key",
    "nvs_core_arr_any",
    "nvs_core_arr_all",
    "nvs_core_arr_key_of",
    "nvs_core_arr_keys",
    "nvs_core_arr_first_key",
    "nvs_core_arr_last_key",
    "nvs_core_arr_flip",
];

/// The members of [`ENUM_KEYS`] that return a key, `?E`, or an array of keys,
/// `array<E>`. `flip` is one: the keys of an `array<E, T>` subject are the
/// values of its result. The run time gives each key as its `string`, so
/// `nvs_ir` converts the result into cases after the call, and an array of
/// keys keeps its own keys. **What it spends:** a parse per key, and for an
/// array of keys a second array of the same length.
pub const GIVES_KEYS_BACK: &[&str] = &[
    "nvs_core_arr_find_key",
    "nvs_core_arr_key_of",
    "nvs_core_arr_keys",
    "nvs_core_arr_first_key",
    "nvs_core_arr_last_key",
    "nvs_core_arr_flip",
];

/// The members whose result is keyed by a value the call computes or reads,
/// by symbol: `groupBy`'s bucket, which its callback returns, and `flip`'s
/// values. `nvs_types` writes that value's type as
/// [`crate::registry::CASE_KEY_VAR`], bounded by the type the row writes.
/// When the value is exactly a case of an enum `E`, the result is keyed by
/// `E`. The run time writes a case as its decimal, as an `int` key is
/// ([`key_bytes`]), so a key read back as `E` is always a case.
///
/// `groupCounts` is not here. Its `by` callback is in an options bag, and a
/// bag binds no variable, so its result stays `array<uint>`. A program
/// converts it with `as array<E, uint>`. **What it spends:** nothing at run
/// time.
pub const CASE_KEYS: &[&str] = &["nvs_core_arr_group_by", "nvs_core_arr_flip"];

/// `Core\Arr`'s registry rows.
///
/// Declared beside the implementations rather than in one flat table, so
/// adding a member touches this file and nothing else. [`crate::registry`]'s
/// `CLASSES` lists this const; that list grows one line per *class*, never one
/// per member.
// rank: 20
pub const CLASS: CoreClass = CoreClass {
    properties: &[],
    name: r"Core\Arr",
    doc: Some(&CARD),
    methods: &[
        CoreMethod {
            name: "count",
            names: &["a"],
            params: &[CoreTy::Array(&CoreTy::Var("T"))],
            defaults: &[],
            return_ty: CoreTy::Uint,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_arr_count",
            doc: Some(&COUNT_DOC),
        },
        CoreMethod {
            name: "filter",
            names: &["a", "predicate"],
            params: &[
                CoreTy::Array(&CoreTy::Var("T")),
                CoreTy::CallableSig(&[CoreTy::Var("T"), CoreTy::Key], &CoreTy::Bool),
            ],
            defaults: &[],
            return_ty: CoreTy::Array(&CoreTy::Var("T")),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_arr_filter",
            doc: Some(&FILTER_DOC),
        },
        CoreMethod {
            name: "map",
            names: &["a", "fn"],
            params: &[
                CoreTy::Array(&CoreTy::Var("T")),
                CoreTy::CallableSig(&[CoreTy::Var("T"), CoreTy::Key], &CoreTy::Var("U")),
            ],
            defaults: &[],
            return_ty: CoreTy::Array(&CoreTy::Var("U")),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_arr_map",
            doc: Some(&MAP_DOC),
        },
        CoreMethod {
            name: "mapKeys",
            names: &["a", "fn"],
            // The callback answers a *key*, and `rule:types/arrays` normalises
            // an integer one to its decimal at the subscript rather than
            // refusing it, so the return type is the same `int|uint|string` an
            // `indexBy` option accepts — [`ARRAY_KEY_CONTAGIOUS`].
            params: &[
                CoreTy::Array(&CoreTy::Var("T")),
                CoreTy::CallableSig(&[CoreTy::Var("T"), CoreTy::Key], &KEY_RESULT),
            ],
            defaults: &[],
            return_ty: CoreTy::Array(&CoreTy::Var("T")),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_arr_map_keys",
            doc: Some(&MAP_KEYS_DOC),
        },
        CoreMethod {
            name: "groupBy",
            names: &["a", "key"],
            // The bucket name is a key, so it takes [`ARRAY_KEY_CONTAGIOUS`]
            // for the reason `mapKeys` does.
            params: &[
                CoreTy::Array(&CoreTy::Var("T")),
                CoreTy::CallableSig(&[CoreTy::Var("T"), CoreTy::Key], &KEY_RESULT),
            ],
            defaults: &[],
            return_ty: CoreTy::Array(&CoreTy::Array(&CoreTy::Var("T"))),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_arr_group_by",
            doc: Some(&GROUP_BY_DOC),
        },
        CoreMethod {
            name: "reduce",
            names: &["a", "fn", "initial"],
            params: &[
                CoreTy::Array(&CoreTy::Var("T")),
                CoreTy::CallableSig(
                    &[CoreTy::Var("U"), CoreTy::Var("T"), CoreTy::Key],
                    &CoreTy::Var("U"),
                ),
                CoreTy::Var("U"),
            ],
            defaults: &[],
            return_ty: CoreTy::Var("U"),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_arr_reduce",
            doc: Some(&REDUCE_DOC),
        },
        CoreMethod {
            name: "find",
            names: &["a", "predicate"],
            params: &[
                CoreTy::Array(&CoreTy::Var("T")),
                CoreTy::CallableSig(&[CoreTy::Var("T"), CoreTy::Key], &CoreTy::Bool),
            ],
            defaults: &[],
            return_ty: CoreTy::Nullable(&CoreTy::Var("T")),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_arr_find",
            doc: Some(&FIND_DOC),
        },
        CoreMethod {
            name: "findKey",
            names: &["a", "predicate"],
            params: &[
                CoreTy::Array(&CoreTy::Var("T")),
                CoreTy::CallableSig(&[CoreTy::Var("T"), CoreTy::Key], &CoreTy::Bool),
            ],
            defaults: &[],
            return_ty: CoreTy::Nullable(&CoreTy::Key),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_arr_find_key",
            doc: Some(&FIND_KEY_DOC),
        },
        CoreMethod {
            name: "any",
            names: &["a", "predicate"],
            params: &[
                CoreTy::Array(&CoreTy::Var("T")),
                CoreTy::CallableSig(&[CoreTy::Var("T"), CoreTy::Key], &CoreTy::Bool),
            ],
            defaults: &[],
            return_ty: CoreTy::Bool,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_arr_any",
            doc: Some(&ANY_DOC),
        },
        CoreMethod {
            name: "all",
            names: &["a", "predicate"],
            params: &[
                CoreTy::Array(&CoreTy::Var("T")),
                CoreTy::CallableSig(&[CoreTy::Var("T"), CoreTy::Key], &CoreTy::Bool),
            ],
            defaults: &[],
            return_ty: CoreTy::Bool,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_arr_all",
            doc: Some(&ALL_DOC),
        },
        CoreMethod {
            name: "isEmpty",
            names: &["a"],
            params: &[CoreTy::Array(&CoreTy::Var("T"))],
            defaults: &[],
            return_ty: CoreTy::Bool,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_arr_is_empty",
            doc: Some(&IS_EMPTY_DOC),
        },
        CoreMethod {
            name: "hasKey",
            names: &["a", "key"],
            params: &[
                CoreTy::Array(&CoreTy::Var("T")),
                CoreTy::Union(ARRAY_KEY_NEUTRAL),
            ],
            defaults: &[],
            return_ty: CoreTy::Bool,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_arr_has_key",
            doc: Some(&HAS_KEY_DOC),
        },
        CoreMethod {
            name: "contains",
            names: &["haystack", "needle"],
            params: &[CoreTy::Array(&CoreTy::Var("T")), CoreTy::Var("T")],
            defaults: &[],
            return_ty: CoreTy::Bool,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_arr_contains",
            doc: Some(&CONTAINS_DOC),
        },
        CoreMethod {
            name: "keyOf",
            names: &["haystack", "needle"],
            params: &[CoreTy::Array(&CoreTy::Var("T")), CoreTy::Var("T")],
            defaults: &[],
            return_ty: CoreTy::Nullable(&CoreTy::Key),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_arr_key_of",
            doc: Some(&KEY_OF_DOC),
        },
        CoreMethod {
            name: "isList",
            names: &["a"],
            params: &[CoreTy::Array(&CoreTy::Var("T"))],
            defaults: &[],
            return_ty: CoreTy::Bool,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_arr_is_list",
            doc: Some(&IS_LIST_DOC),
        },
        CoreMethod {
            name: "keys",
            names: &["a"],
            params: &[CoreTy::Array(&CoreTy::Var("T"))],
            defaults: &[],
            return_ty: CoreTy::Array(&CoreTy::Key),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_arr_keys",
            doc: Some(&KEYS_DOC),
        },
        CoreMethod {
            name: "values",
            names: &["a"],
            params: &[CoreTy::Array(&CoreTy::Var("T"))],
            defaults: &[],
            return_ty: CoreTy::Array(&CoreTy::Var("T")),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_arr_values",
            doc: Some(&VALUES_DOC),
        },
        CoreMethod {
            name: "first",
            names: &["a"],
            params: &[CoreTy::Array(&CoreTy::Var("T"))],
            defaults: &[],
            return_ty: CoreTy::Nullable(&CoreTy::Var("T")),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_arr_first",
            doc: Some(&FIRST_DOC),
        },
        CoreMethod {
            name: "last",
            names: &["a"],
            params: &[CoreTy::Array(&CoreTy::Var("T"))],
            defaults: &[],
            return_ty: CoreTy::Nullable(&CoreTy::Var("T")),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_arr_last",
            doc: Some(&LAST_DOC),
        },
        CoreMethod {
            name: "firstKey",
            names: &["a"],
            params: &[CoreTy::Array(&CoreTy::Var("T"))],
            defaults: &[],
            return_ty: CoreTy::Nullable(&CoreTy::Key),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_arr_first_key",
            doc: Some(&FIRST_KEY_DOC),
        },
        CoreMethod {
            name: "lastKey",
            names: &["a"],
            params: &[CoreTy::Array(&CoreTy::Var("T"))],
            defaults: &[],
            return_ty: CoreTy::Nullable(&CoreTy::Key),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_arr_last_key",
            doc: Some(&LAST_KEY_DOC),
        },
        CoreMethod {
            name: "slice",
            names: &["a", "offset", "length"],
            params: &[
                CoreTy::Array(&CoreTy::Var("T")),
                CoreTy::Int,
                CoreTy::Nullable(&CoreTy::Int),
                CoreTy::Options(PRESERVE_KEYS),
            ],
            defaults: &[Const::Null],
            return_ty: CoreTy::Array(&CoreTy::Var("T")),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_arr_slice",
            doc: Some(&SLICE_DOC),
        },
        CoreMethod {
            name: "replaceRange",
            names: &["a", "offset", "length", "replacement"],
            params: &[
                CoreTy::Array(&CoreTy::Var("T")),
                CoreTy::Int,
                CoreTy::Nullable(&CoreTy::Int),
                CoreTy::Array(&CoreTy::Var("T")),
            ],
            defaults: &[Const::EmptyArray],
            return_ty: CoreTy::Array(&CoreTy::Var("T")),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_arr_replace_range",
            doc: Some(&REPLACE_RANGE_DOC),
        },
        CoreMethod {
            name: "chunk",
            names: &["a", "size"],
            params: &[
                CoreTy::Array(&CoreTy::Var("T")),
                CoreTy::Uint,
                CoreTy::Options(PRESERVE_KEYS),
            ],
            defaults: &[],
            return_ty: CoreTy::Array(&CoreTy::Array(&CoreTy::Var("T"))),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_arr_chunk",
            doc: Some(&CHUNK_DOC),
        },
        CoreMethod {
            name: "append",
            names: &["a", "values"],
            params: &[
                CoreTy::Array(&CoreTy::Var("T")),
                CoreTy::Variadic(&CoreTy::Var("T")),
            ],
            defaults: &[],
            return_ty: CoreTy::Array(&CoreTy::Var("T")),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_arr_append",
            doc: Some(&APPEND_DOC),
        },
        CoreMethod {
            name: "prepend",
            names: &["a", "values"],
            params: &[
                CoreTy::Array(&CoreTy::Var("T")),
                CoreTy::Variadic(&CoreTy::Var("T")),
            ],
            defaults: &[],
            return_ty: CoreTy::Array(&CoreTy::Var("T")),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_arr_prepend",
            doc: Some(&PREPEND_DOC),
        },
        CoreMethod {
            name: "withoutFirst",
            names: &["a"],
            params: &[CoreTy::Array(&CoreTy::Var("T"))],
            defaults: &[],
            return_ty: CoreTy::Array(&CoreTy::Var("T")),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_arr_without_first",
            doc: Some(&WITHOUT_FIRST_DOC),
        },
        CoreMethod {
            name: "withoutLast",
            names: &["a"],
            params: &[CoreTy::Array(&CoreTy::Var("T"))],
            defaults: &[],
            return_ty: CoreTy::Array(&CoreTy::Var("T")),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_arr_without_last",
            doc: Some(&WITHOUT_LAST_DOC),
        },
        CoreMethod {
            name: "withoutNull",
            names: &["a"],
            params: &[CoreTy::Array(&CoreTy::Nullable(&CoreTy::Var("T")))],
            defaults: &[],
            return_ty: CoreTy::Array(&CoreTy::Var("T")),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_arr_without_null",
            doc: Some(&WITHOUT_NULL_DOC),
        },
        CoreMethod {
            name: "padStart",
            names: &["a", "size", "value"],
            params: &[
                CoreTy::Array(&CoreTy::Var("T")),
                CoreTy::Uint,
                CoreTy::Var("T"),
            ],
            defaults: &[],
            return_ty: CoreTy::Array(&CoreTy::Var("T")),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_arr_pad_start",
            doc: Some(&PAD_START_DOC),
        },
        CoreMethod {
            name: "padEnd",
            names: &["a", "size", "value"],
            params: &[
                CoreTy::Array(&CoreTy::Var("T")),
                CoreTy::Uint,
                CoreTy::Var("T"),
            ],
            defaults: &[],
            return_ty: CoreTy::Array(&CoreTy::Var("T")),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_arr_pad_end",
            doc: Some(&PAD_END_DOC),
        },
        CoreMethod {
            name: "reverse",
            names: &["a"],
            params: &[
                CoreTy::Array(&CoreTy::Var("T")),
                CoreTy::Options(PRESERVE_KEYS),
            ],
            defaults: &[],
            return_ty: CoreTy::Array(&CoreTy::Var("T")),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_arr_reverse",
            doc: Some(&REVERSE_DOC),
        },
        CoreMethod {
            name: "flip",
            names: &["a"],
            params: &[CoreTy::Array(&KEY_VALUES)],
            defaults: &[],
            return_ty: CoreTy::Array(&CoreTy::Str),
            text: TextOrigin::Derived,
            symbol: "nvs_core_arr_flip",
            doc: Some(&FLIP_DOC),
        },
        CoreMethod {
            name: "flatten",
            names: &["a"],
            params: &[CoreTy::Array(&CoreTy::Array(&CoreTy::Var("T")))],
            defaults: &[],
            return_ty: CoreTy::Array(&CoreTy::Var("T")),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_arr_flatten",
            doc: Some(&FLATTEN_DOC),
        },
        CoreMethod {
            name: "flattenDeep",
            names: &["a"],
            params: &[CoreTy::Array(&CoreTy::Mixed)],
            defaults: &[],
            return_ty: CoreTy::Array(&CoreTy::Mixed),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_arr_flatten_deep",
            doc: Some(&FLATTEN_DEEP_DOC),
        },
        CoreMethod {
            name: "column",
            names: &["a", "column"],
            params: &[
                CoreTy::Array(&CoreTy::Array(&CoreTy::Var("T"))),
                CoreTy::Union(ARRAY_KEY_CONTAGIOUS),
                CoreTy::Options(COLUMN_OPTIONS),
            ],
            defaults: &[],
            return_ty: CoreTy::Array(&CoreTy::Var("T")),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_arr_column",
            doc: Some(&COLUMN_DOC),
        },
        CoreMethod {
            name: "sort",
            names: &["a"],
            params: &[
                CoreTy::Array(&CoreTy::Var("T")),
                CoreTy::Options(SORT_OPTIONS),
            ],
            defaults: &[],
            return_ty: CoreTy::Array(&CoreTy::Var("T")),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_arr_sort",
            doc: Some(&SORT_DOC),
        },
        CoreMethod {
            name: "sortByKey",
            names: &["a"],
            params: &[
                CoreTy::Array(&CoreTy::Var("T")),
                CoreTy::Options(SORT_BY_KEY_OPTIONS),
            ],
            defaults: &[],
            return_ty: CoreTy::Array(&CoreTy::Var("T")),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_arr_sort_by_key",
            doc: Some(&SORT_BY_KEY_DOC),
        },
        CoreMethod {
            name: "fill",
            names: &["count", "value"],
            params: &[CoreTy::Uint, CoreTy::Var("T")],
            defaults: &[],
            return_ty: CoreTy::Array(&CoreTy::Var("T")),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_arr_fill",
            doc: Some(&FILL_DOC),
        },
        CoreMethod {
            name: "fillKeys",
            names: &["keys", "value"],
            params: &[CoreTy::Array(&KEY_VALUES), CoreTy::Var("T")],
            defaults: &[],
            return_ty: CoreTy::Array(&CoreTy::Var("T")),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_arr_fill_keys",
            doc: Some(&FILL_KEYS_DOC),
        },
        CoreMethod {
            name: "range",
            names: &["start", "end"],
            params: &[CoreTy::Int, CoreTy::Int, CoreTy::Options(RANGE_OPTIONS)],
            defaults: &[],
            return_ty: CoreTy::Array(&CoreTy::Int),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_arr_range",
            doc: Some(&RANGE_DOC),
        },
        CoreMethod {
            name: "fromKeysAndValues",
            names: &["keys", "values"],
            params: &[CoreTy::Array(&KEY_VALUES), CoreTy::Array(&CoreTy::Var("T"))],
            defaults: &[],
            return_ty: CoreTy::Array(&CoreTy::Var("T")),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_arr_from_keys_and_values",
            doc: Some(&FROM_KEYS_AND_VALUES_DOC),
        },
        CoreMethod {
            name: "from",
            names: &["items"],
            params: &[
                CoreTy::Iterated(&CoreTy::Var("T")),
                CoreTy::Options(FROM_OPTIONS),
            ],
            defaults: &[],
            return_ty: CoreTy::Array(&CoreTy::Var("T")),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_arr_from",
            doc: Some(&FROM_DOC),
        },
        CoreMethod {
            name: "overlay",
            names: &["base", "layers"],
            params: &[
                CoreTy::Array(&CoreTy::Var("T")),
                CoreTy::Variadic(&CoreTy::Array(&CoreTy::Var("U"))),
            ],
            defaults: &[],
            return_ty: CoreTy::Array(&CoreTy::Union(COMBINED)),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_arr_overlay",
            doc: Some(&OVERLAY_DOC),
        },
        CoreMethod {
            name: "overlayDeep",
            names: &["base", "layers"],
            params: &[
                CoreTy::Array(&CoreTy::Var("T")),
                CoreTy::Variadic(&CoreTy::Array(&CoreTy::Var("U"))),
            ],
            defaults: &[],
            return_ty: CoreTy::Array(&CoreTy::Union(COMBINED)),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_arr_overlay_deep",
            doc: Some(&OVERLAY_DEEP_DOC),
        },
        CoreMethod {
            name: "underlay",
            names: &["base", "layers"],
            params: &[
                CoreTy::Array(&CoreTy::Var("T")),
                CoreTy::Variadic(&CoreTy::Array(&CoreTy::Var("U"))),
            ],
            defaults: &[],
            return_ty: CoreTy::Array(&CoreTy::Union(COMBINED)),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_arr_underlay",
            doc: Some(&UNDERLAY_DOC),
        },
        CoreMethod {
            name: "appendAll",
            names: &["a", "others"],
            params: &[
                CoreTy::Array(&CoreTy::Var("T")),
                CoreTy::Variadic(&CoreTy::Array(&CoreTy::Var("U"))),
            ],
            defaults: &[],
            return_ty: CoreTy::Array(&CoreTy::Union(COMBINED)),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_arr_append_all",
            doc: Some(&APPEND_ALL_DOC),
        },
        CoreMethod {
            name: "difference",
            names: &["a", "b"],
            params: &[
                CoreTy::Array(&CoreTy::Var("T")),
                CoreTy::Array(&CoreTy::Var("T")),
                CoreTy::Options(SET_OPTIONS),
            ],
            defaults: &[],
            return_ty: CoreTy::Array(&CoreTy::Var("T")),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_arr_difference",
            doc: Some(&DIFF_DOC),
        },
        CoreMethod {
            name: "intersection",
            names: &["a", "b"],
            params: &[
                CoreTy::Array(&CoreTy::Var("T")),
                CoreTy::Array(&CoreTy::Var("T")),
                CoreTy::Options(SET_OPTIONS),
            ],
            defaults: &[],
            return_ty: CoreTy::Array(&CoreTy::Var("T")),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_arr_intersection",
            doc: Some(&INTERSECT_DOC),
        },
        CoreMethod {
            name: "groupCounts",
            names: &["a"],
            // Marked even when a `by` is given: a `secret` subject is then
            // refused although the callback might key it by something else.
            params: &[
                CoreTy::Array(&CoreTy::Keys(KeyOrigin::Values, &CoreTy::Var("T"))),
                CoreTy::Options(COUNT_BY_OPTION),
            ],
            defaults: &[],
            return_ty: CoreTy::Array(&CoreTy::Uint),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_arr_group_counts",
            doc: Some(&COUNT_BY_DOC),
        },
        CoreMethod {
            name: "unique",
            names: &["a"],
            params: &[CoreTy::Array(&CoreTy::Var("T")), CoreTy::Options(BY_OPTION)],
            defaults: &[],
            return_ty: CoreTy::Array(&CoreTy::Var("T")),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_arr_unique",
            doc: Some(&UNIQUE_DOC),
        },
        CoreMethod {
            name: "min",
            names: &["a"],
            params: &[CoreTy::Array(&CoreTy::Var("T"))],
            defaults: &[],
            return_ty: CoreTy::Nullable(&CoreTy::Var("T")),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_arr_min",
            doc: Some(&MIN_DOC),
        },
        CoreMethod {
            name: "max",
            names: &["a"],
            params: &[CoreTy::Array(&CoreTy::Var("T"))],
            defaults: &[],
            return_ty: CoreTy::Nullable(&CoreTy::Var("T")),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_arr_max",
            doc: Some(&MAX_DOC),
        },
        CoreMethod {
            name: "sum",
            names: &["a"],
            params: &[CoreTy::Array(&CoreTy::Union(crate::math::NUMBER))],
            defaults: &[],
            return_ty: CoreTy::Union(crate::math::NUMBER),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_arr_sum",
            doc: Some(&SUM_DOC),
        },
        CoreMethod {
            name: "product",
            names: &["a"],
            params: &[CoreTy::Array(&CoreTy::Union(crate::math::NUMBER))],
            defaults: &[],
            return_ty: CoreTy::Union(crate::math::NUMBER),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_arr_product",
            doc: Some(&PRODUCT_DOC),
        },
        CoreMethod {
            name: "average",
            names: &["a"],
            params: &[CoreTy::Array(&CoreTy::Union(crate::math::NUMBER))],
            defaults: &[],
            return_ty: CoreTy::Nullable(&CoreTy::Union(QUOTIENT)),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_arr_average",
            doc: Some(&AVERAGE_DOC),
        },
        // `shapeAs` sits last, apart from the groups the rows above fall in.
        CoreMethod {
            name: "shapeAs",
            names: &["a"],
            params: &[CoreTy::Array(&CoreTy::Mixed)],
            defaults: &[],
            return_ty: CoreTy::Written("T"),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_arr_shape_as",
            doc: Some(&SHAPE_AS_DOC),
        },
    ],
    instance: &[],
    slots: &[],
    constants: &[],
};

/// `Core\Arr::count`'s reference card — `rule:core-api/reference-card`.
const COUNT_DOC: MethodDoc = MethodDoc {
    short: "Returns the number of entries in `$a`.",
    params: &[ParamDoc {
        name: "a",
        desc: "The array to count.",
        shape: &[],
    }],
    ret: "The number of entries; `0` for the empty array.",
    errors: &[],
};

/// `Core\Arr::filter`'s reference card — `rule:core-api/reference-card`.
const FILTER_DOC: MethodDoc = MethodDoc {
    short: "Returns the entries for which `$predicate` returns a truthy value. The callback \
            receives `($value, $key)` and may declare fewer parameters.",
    params: &[
        ParamDoc {
            name: "a",
            desc: "The array to filter.",
            shape: &[],
        },
        ParamDoc {
            name: "predicate",
            desc: "Called as `($value, $key)` per entry. A truthy result keeps the entry. \
                   Truthy means the same here as in an `if` test.",
            shape: &[],
        },
    ],
    ret: "The kept entries under their own keys, never renumbered; an empty array when nothing \
          passes. For an `array<E, T>`, the result is an `array<E, T>` too.",
    errors: &[],
};

/// `Core\Arr::map`'s reference card — `rule:core-api/reference-card`.
const MAP_DOC: MethodDoc = MethodDoc {
    short: "Replaces every value with the result of `$fn` for it. The keys stay the same.",
    params: &[
        ParamDoc {
            name: "a",
            desc: "The array to map.",
            shape: &[],
        },
        ParamDoc {
            name: "fn",
            desc: "Called as `($value, $key)` per entry, and may declare fewer parameters; its \
                   return type is the result's `U`.",
            shape: &[],
        },
    ],
    ret: "One entry per entry of `$a`, under the same key. Its value is the callback's result. \
          For an `array<E, T>`, the result is an `array<E, U>`.",
    errors: &[],
};

/// `Core\Arr::mapKeys`'s reference card — `rule:core-api/reference-card`.
const MAP_KEYS_DOC: MethodDoc = MethodDoc {
    short: "Stores every value under the key that `$fn` returns for it.",
    params: &[
        ParamDoc {
            name: "a",
            desc: "The array whose keys change.",
            shape: &[],
        },
        ParamDoc {
            name: "fn",
            desc: "Called as `($value, $key)` per entry, and may declare fewer parameters. It \
                   returns the entry's new key, an `int`, a `uint` or a `string`.",
            shape: &[],
        },
    ],
    ret: "The values under their new keys, in the order each key first appears. When two entries get the \
          same key, the last one is kept. `1` and `\"1\"` are the same key.",
    errors: &[],
};

/// `Core\Arr::groupBy`'s reference card — `rule:core-api/reference-card`.
const GROUP_BY_DOC: MethodDoc = MethodDoc {
    short: "Puts the entries into groups. `$key` is called for each entry, and its result is \
            the name of the group the entry goes into.",
    params: &[
        ParamDoc {
            name: "a",
            desc: "The array to put into groups.",
            shape: &[],
        },
        ParamDoc {
            name: "key",
            desc: "Called as `($value, $key)` per entry, and may declare fewer parameters. It \
                   returns the group's name, an `int`, a `uint` or a `string`.",
            shape: &[],
        },
    ],
    ret: "One inner array per distinct result, in the order each result first appears. Each inner array keeps \
          its entries under their own keys. `1` and `\"1\"` name the same group.",
    errors: &[],
};

/// `Core\Arr::reduce`'s reference card — `rule:core-api/reference-card`.
const REDUCE_DOC: MethodDoc = MethodDoc {
    short: "Combines the entries into one value, starting from `$initial`. The callback receives \
            `($carry, $value, $key)` and may declare fewer parameters.",
    params: &[
        ParamDoc {
            name: "a",
            desc: "The array to reduce.",
            shape: &[],
        },
        ParamDoc {
            name: "fn",
            desc: "Called as `($carry, $value, $key)` per entry. It returns the next carry.",
            shape: &[],
        },
        ParamDoc {
            name: "initial",
            desc: "The starting value. Its type is `U`, which is also the type of the result.",
            shape: &[],
        },
    ],
    ret: "The last carry; `$initial` itself over an empty array, with no call made.",
    errors: &[],
};

/// `Core\Arr::find`'s reference card — `rule:core-api/reference-card`.
const FIND_DOC: MethodDoc = MethodDoc {
    short: "Returns the first value for which `$predicate` returns a truthy value. The search \
            stops at the first match.",
    params: &[
        ParamDoc {
            name: "a",
            desc: "The array to search.",
            shape: &[],
        },
        ParamDoc {
            name: "predicate",
            desc: "Called as `($value, $key)` per entry, and may declare fewer parameters.",
            shape: &[],
        },
    ],
    ret: "The matching value, or `null` when nothing matches. In an `array<?T>`, this `null` \
          looks the same as a stored `null`.",
    errors: &[],
};

/// `Core\Arr::findKey`'s reference card — `rule:core-api/reference-card`.
const FIND_KEY_DOC: MethodDoc = MethodDoc {
    short: "Returns the key of the first entry for which `$predicate` returns a truthy value. \
            The search stops at the first match.",
    params: &[
        ParamDoc {
            name: "a",
            desc: "The array to search.",
            shape: &[],
        },
        ParamDoc {
            name: "predicate",
            desc: "Called as `($value, $key)` per entry, and may declare fewer parameters.",
            shape: &[],
        },
    ],
    ret: "The key as a `string`, whatever it was written as; `null` when nothing matches.",
    errors: &[],
};

/// `Core\Arr::any`'s reference card — `rule:core-api/reference-card`.
const ANY_DOC: MethodDoc = MethodDoc {
    short: "Checks whether at least one entry passes `$predicate`. The search stops at the first \
            match.",
    params: &[
        ParamDoc {
            name: "a",
            desc: "The array to test.",
            shape: &[],
        },
        ParamDoc {
            name: "predicate",
            desc: "Called as `($value, $key)` per entry, and may declare fewer parameters.",
            shape: &[],
        },
    ],
    ret: "`true` at the first truthy result; `false` for the empty array.",
    errors: &[],
};

/// `Core\Arr::all`'s reference card — `rule:core-api/reference-card`.
const ALL_DOC: MethodDoc = MethodDoc {
    short: "Checks whether every entry passes `$predicate`. The search stops at the first entry \
            that fails.",
    params: &[
        ParamDoc {
            name: "a",
            desc: "The array to test.",
            shape: &[],
        },
        ParamDoc {
            name: "predicate",
            desc: "Called as `($value, $key)` per entry, and may declare fewer parameters.",
            shape: &[],
        },
    ],
    ret: "`false` at the first falsy result; `true` for the empty array.",
    errors: &[],
};

/// `Core\Arr::isEmpty`'s reference card — `rule:core-api/reference-card`.
const IS_EMPTY_DOC: MethodDoc = MethodDoc {
    short: "Checks whether `$a` has no entries.",
    params: &[ParamDoc {
        name: "a",
        desc: "The array to test.",
        shape: &[],
    }],
    ret: "`true` for the empty array, `false` otherwise.",
    errors: &[],
};

/// `Core\Arr::hasKey`'s reference card — `rule:core-api/reference-card`.
const HAS_KEY_DOC: MethodDoc = MethodDoc {
    short: "Checks whether `$a` has an entry under `$key`. An entry whose value is `null` still \
            counts.",
    params: &[
        ParamDoc {
            name: "a",
            desc: "The array to look in.",
            shape: &[],
        },
        ParamDoc {
            name: "key",
            desc: "The key, an `int`, a `uint` or a `string`. `1` and `\"1\"` name one entry.",
            shape: &[],
        },
    ],
    ret: "`true` when the key is present, whatever its value is.",
    errors: &[],
};

/// `Core\Arr::contains`'s reference card — `rule:core-api/reference-card`.
const CONTAINS_DOC: MethodDoc = MethodDoc {
    short: "Checks whether some entry is identical to `$needle`. There is no loose comparison.",
    params: &[
        ParamDoc {
            name: "haystack",
            desc: "The array to search. The first search reads the entries one by one. A second \
                   search of the same unchanged array builds an index of its values. Every later \
                   search finds the value in one step, until the array is changed. Each time a \
                   change deletes the index, the array needs twice as many searches before it \
                   gets a new one, at most 64. An array with a `float` larger than 2^53 has no \
                   index. The result is the same with or without an index.",
            shape: &[],
        },
        ParamDoc {
            name: "needle",
            desc: "The value to look for. An entry is found when it has the same type and the \
                   same value. `int`, `uint`, `float` and `decimal` count as one type, so `1` \
                   finds `1.0`.",
            shape: &[],
        },
    ],
    ret: "`true` when an entry is identical to `$needle`. The empty array gives `false`.",
    errors: &[],
};

/// `Core\Arr::keyOf`'s reference card — `rule:core-api/reference-card`.
const KEY_OF_DOC: MethodDoc = MethodDoc {
    short: "Returns the key of the first entry that is identical to `$needle`. There is no loose \
            comparison.",
    params: &[
        ParamDoc {
            name: "haystack",
            desc: "The array to search. The first search reads the entries one by one. A second \
                   search of the same unchanged array builds an index of its values, as \
                   `contains` does. Every later search finds the value in one step. The card of \
                   `contains` says when an array has no index.",
            shape: &[],
        },
        ParamDoc {
            name: "needle",
            desc: "The value to look for. It is compared the same way as in `contains`.",
            shape: &[],
        },
    ],
    ret: "The key as a `string`, or `null` when no entry is identical. It never returns `false`.",
    errors: &[],
};

/// `Core\Arr::isList`'s reference card — `rule:core-api/reference-card`.
const IS_LIST_DOC: MethodDoc = MethodDoc {
    short: "Checks whether the keys are exactly `\"0\", \"1\", …` in that order.",
    params: &[ParamDoc {
        name: "a",
        desc: "The array to test.",
        shape: &[],
    }],
    ret: "`true` for a list and for the empty array. `false` when any key is out of sequence, or \
          is not its index written exactly in decimal digits.",
    errors: &[],
};

/// `Core\Arr::keys`'s reference card — `rule:core-api/reference-card`.
const KEYS_DOC: MethodDoc = MethodDoc {
    short: "Returns every key in insertion order.",
    params: &[ParamDoc {
        name: "a",
        desc: "The array whose keys are wanted.",
        shape: &[],
    }],
    ret: "A list of the keys as `string`s. `\"10\"` stays `\"10\"` and is never an `int`. An \
          empty array gives the empty array.",
    errors: &[],
};

/// `Core\Arr::values`'s reference card — `rule:core-api/reference-card`.
const VALUES_DOC: MethodDoc = MethodDoc {
    short: "Returns every value in insertion order, under new keys from `\"0\"`.",
    params: &[ParamDoc {
        name: "a",
        desc: "The array whose values are wanted.",
        shape: &[],
    }],
    ret: "A list renumbered from `\"0\"`.",
    errors: &[],
};

/// `Core\Arr::first`'s reference card — `rule:core-api/reference-card`.
const FIRST_DOC: MethodDoc = MethodDoc {
    short: "Returns the value of the first entry.",
    params: &[ParamDoc {
        name: "a",
        desc: "The array to read.",
        shape: &[],
    }],
    ret: "The value, or `null` for the empty array. In an `array<?T>`, this `null` looks the \
          same as a stored `null`.",
    errors: &[],
};

/// `Core\Arr::last`'s reference card — `rule:core-api/reference-card`.
const LAST_DOC: MethodDoc = MethodDoc {
    short: "Returns the value of the last entry.",
    params: &[ParamDoc {
        name: "a",
        desc: "The array to read.",
        shape: &[],
    }],
    ret: "The value, or `null` for the empty array. In an `array<?T>`, this `null` looks the \
          same as a stored `null`.",
    errors: &[],
};

/// `Core\Arr::firstKey`'s reference card — `rule:core-api/reference-card`.
const FIRST_KEY_DOC: MethodDoc = MethodDoc {
    short: "Returns the key of the first entry.",
    params: &[ParamDoc {
        name: "a",
        desc: "The array to read.",
        shape: &[],
    }],
    ret: "The key as a `string`, or `null` for the empty array.",
    errors: &[],
};

/// `Core\Arr::lastKey`'s reference card — `rule:core-api/reference-card`.
const LAST_KEY_DOC: MethodDoc = MethodDoc {
    short: "Returns the key of the last entry.",
    params: &[ParamDoc {
        name: "a",
        desc: "The array to read.",
        shape: &[],
    }],
    ret: "The key as a `string`, or `null` for the empty array.",
    errors: &[],
};

/// `Core\Arr::slice`'s reference card — `rule:core-api/reference-card`.
const SLICE_DOC: MethodDoc = MethodDoc {
    short: "Returns the entries in one range of positions. A position counts entries from the \
            start, whatever the keys are.",
    params: &[
        ParamDoc {
            name: "a",
            desc: "The array to take from.",
            shape: &[],
        },
        ParamDoc {
            name: "offset",
            desc: "The position where the range starts. A negative offset counts back from the \
                   last entry. An offset before the first entry starts at the first entry.",
            shape: &[],
        },
        ParamDoc {
            name: "length",
            desc: "How many entries the range has. A negative length stops that many entries \
                   before the end, and `null` takes every entry to the end.",
            shape: &[],
        },
        ParamDoc {
            name: "preserveKeys",
            desc: "Keeps every entry's own key. By default every key is discarded, string keys \
                   included, and the result is renumbered from `\"0\"`.",
            shape: &[],
        },
    ],
    ret: "The entries in the range; the empty array when the range ends before it starts.",
    errors: &[],
};

/// `Core\Arr::replaceRange`'s reference card — `rule:core-api/reference-card`.
const REPLACE_RANGE_DOC: MethodDoc = MethodDoc {
    short: "Returns a copy of the array with one range of positions replaced by the values of \
            `$replacement`. The original array does not change.",
    params: &[
        ParamDoc {
            name: "a",
            desc: "The array to edit.",
            shape: &[],
        },
        ParamDoc {
            name: "offset",
            desc: "The position where the range starts. A negative offset works as in `slice`. \
                   An offset at the end appends.",
            shape: &[],
        },
        ParamDoc {
            name: "length",
            desc: "How many entries the range has. A negative length works as in `slice`. `0` \
                   inserts at the position, and `null` reaches the end.",
            shape: &[],
        },
        ParamDoc {
            name: "replacement",
            desc: "The values to put in place of the range. Without it, the range is removed.",
            shape: &[],
        },
    ],
    ret: "A list renumbered from `\"0\"`, kept entries and replacement alike.",
    errors: &[],
};

/// `Core\Arr::chunk`'s reference card — `rule:core-api/reference-card`.
const CHUNK_DOC: MethodDoc = MethodDoc {
    short: "Splits the entries into chunks of `$size` entries. The last chunk is shorter when \
            the count does not divide evenly.",
    params: &[
        ParamDoc {
            name: "a",
            desc: "The array to split.",
            shape: &[],
        },
        ParamDoc {
            name: "size",
            desc: "How many entries each chunk has; at least `1`.",
            shape: &[],
        },
        ParamDoc {
            name: "preserveKeys",
            desc: "Keeps each entry's own key inside its chunk. By default every chunk is \
                   renumbered from `\"0\"`.",
            shape: &[],
        },
    ],
    ret: "A list of chunks. The empty array gives no chunks.",
    errors: &[ErrorDoc {
        error: "RuntimeError",
        desc: "`$size` is `0`.",
    }],
};

/// `Core\Arr::append`'s reference card — `rule:core-api/reference-card`.
const APPEND_DOC: MethodDoc = MethodDoc {
    short: "Returns the array with every given value added after its last entry. It works like \
            `$a[] = $v`, written as an expression.",
    params: &[
        ParamDoc {
            name: "a",
            desc: "The array to extend.",
            shape: &[],
        },
        ParamDoc {
            name: "values",
            desc: "The values to add, in written order.",
            shape: &[],
        },
    ],
    ret: "First every entry of `$a`, with its own key. Then each value, with the key that \
          `$a[] = $v` would give it. If an entry was removed from `$a`, the new key can be \
          higher than the largest key `$a` has now. With no values, the result is the same as `$a`.",
    errors: &[],
};

/// `Core\Arr::prepend`'s reference card — `rule:core-api/reference-card`.
const PREPEND_DOC: MethodDoc = MethodDoc {
    short: "Returns the given values, then the values of the array.",
    params: &[
        ParamDoc {
            name: "a",
            desc: "The array to put them in front of.",
            shape: &[],
        },
        ParamDoc {
            name: "values",
            desc: "The values to put in front, in written order.",
            shape: &[],
        },
    ],
    ret: "A list renumbered from `\"0\"`. Every key is discarded, because a value put in front \
          has no key of its own.",
    errors: &[],
};

/// `Core\Arr::withoutFirst`'s reference card — `rule:core-api/reference-card`.
const WITHOUT_FIRST_DOC: MethodDoc = MethodDoc {
    short: "Returns every entry except the first. `first` returns the value it removes.",
    params: &[ParamDoc {
        name: "a",
        desc: "The array to shorten.",
        shape: &[],
    }],
    ret: "The remaining entries under their own keys, never renumbered; the empty array for an \
          array of one entry or none.",
    errors: &[],
};

/// `Core\Arr::withoutLast`'s reference card — `rule:core-api/reference-card`.
const WITHOUT_LAST_DOC: MethodDoc = MethodDoc {
    short: "Returns every entry except the last. `last` returns the value it removes.",
    params: &[ParamDoc {
        name: "a",
        desc: "The array to shorten.",
        shape: &[],
    }],
    ret: "The remaining entries under their own keys, never renumbered; the empty array for an \
          array of one entry or none.",
    errors: &[],
};

/// `Core\Arr::withoutNull`'s reference card — `rule:core-api/reference-card`.
const WITHOUT_NULL_DOC: MethodDoc = MethodDoc {
    short: "Returns every entry whose value is not `null`. The type of the values no longer \
            includes `null`.",
    params: &[ParamDoc {
        name: "a",
        desc: "The array to remove `null` values from.",
        shape: &[],
    }],
    ret: "The other entries under their own keys, never renumbered. `Core\\Arr::values` \
          renumbers them. For an `array<E, T>`, the result is an `array<E, T>` too.",
    errors: &[],
};

/// `Core\Arr::padStart`'s reference card — `rule:core-api/reference-card`.
const PAD_START_DOC: MethodDoc = MethodDoc {
    short: "Adds copies of `$value` in front until the array has `$size` entries.",
    params: &[
        ParamDoc {
            name: "a",
            desc: "The array to pad.",
            shape: &[],
        },
        ParamDoc {
            name: "size",
            desc: "The length to reach; an array already that long is not padded.",
            shape: &[],
        },
        ParamDoc {
            name: "value",
            desc: "The value of every added entry.",
            shape: &[],
        },
    ],
    ret: "A list renumbered from `\"0\"`. Every key is discarded, padded or not.",
    errors: &[ErrorDoc {
        error: "RuntimeError",
        desc: "The padded result is larger than the largest array this process can store.",
    }],
};

/// `Core\Arr::padEnd`'s reference card — `rule:core-api/reference-card`.
const PAD_END_DOC: MethodDoc = MethodDoc {
    short: "Adds copies of `$value` after the last entry until the array has `$size` entries.",
    params: &[
        ParamDoc {
            name: "a",
            desc: "The array to pad.",
            shape: &[],
        },
        ParamDoc {
            name: "size",
            desc: "The length to reach; an array already that long is not padded.",
            shape: &[],
        },
        ParamDoc {
            name: "value",
            desc: "The value of every added entry.",
            shape: &[],
        },
    ],
    ret: "A list renumbered from `\"0\"`. Every key is discarded, padded or not.",
    errors: &[ErrorDoc {
        error: "RuntimeError",
        desc: "The padded result is larger than the largest array this process can store.",
    }],
};

/// `Core\Arr::reverse`'s reference card — `rule:core-api/reference-card`.
const REVERSE_DOC: MethodDoc = MethodDoc {
    short: "Returns the entries in the opposite order.",
    params: &[
        ParamDoc {
            name: "a",
            desc: "The array to reverse.",
            shape: &[],
        },
        ParamDoc {
            name: "preserveKeys",
            desc: "Keeps every entry's own key. By default every key is discarded, string keys \
                   included, and the result is renumbered from `\"0\"`.",
            shape: &[],
        },
    ],
    ret: "The same entries, last first.",
    errors: &[],
};

/// `Core\Arr::flip`'s reference card — `rule:core-api/reference-card`.
const FLIP_DOC: MethodDoc = MethodDoc {
    short: "Makes every value a key, and every key its value.",
    params: &[ParamDoc {
        name: "a",
        desc: "The array to flip. Every value must be an `int`, a `uint` or a `string`. `1` and `\"1\"` \
               become the same key.",
        shape: &[],
    }],
    ret: "The old keys as `string` values, stored under the old values as keys, in the order \
          each value first appears. When a value repeats, its entry stays where the value first \
          appeared, and it holds the last key that had the value.",
    errors: &[],
};

/// `Core\Arr::flatten`'s reference card — `rule:core-api/reference-card`.
const FLATTEN_DOC: MethodDoc = MethodDoc {
    short: "Removes one level of nesting. The result has every inner array's values in order, \
            as a hand-written loop gives them.",
    params: &[ParamDoc {
        name: "a",
        desc: "An array of arrays.",
        shape: &[],
    }],
    ret: "A list renumbered from `\"0\"`. The inner keys are discarded, because two inner arrays \
          can have the same key.",
    errors: &[],
};

/// `Core\Arr::flattenDeep`'s reference card — `rule:core-api/reference-card`.
const FLATTEN_DEEP_DOC: MethodDoc = MethodDoc {
    short: "Removes every level of nesting. There is no depth argument. Use `flatten` to remove \
            one level.",
    params: &[ParamDoc {
        name: "a",
        desc: "An array nested to any depth.",
        shape: &[],
    }],
    ret: "A list of every value that is not an array, in order, renumbered from `\"0\"`. Its \
          type is `mixed`, because the depth depends on the data and not on the type.",
    errors: &[],
};

/// `Core\Arr::column`'s reference card — `rule:core-api/reference-card`.
const COLUMN_DOC: MethodDoc = MethodDoc {
    short: "Takes the cell with one key out of every row.",
    params: &[
        ParamDoc {
            name: "a",
            desc: "The rows. Each row is an array, and each entry of a row is a cell.",
            shape: &[],
        },
        ParamDoc {
            name: "column",
            desc: "The key of the cell to take. `0` and `\"0\"` are the same key, as in `$row[0]` \
                   and `$row[\"0\"]`.",
            shape: &[],
        },
        ParamDoc {
            name: "indexBy",
            desc: "The key of the cell to use as the result's key. By default the result gets \
                   new integer keys.",
            shape: &[],
        },
    ],
    ret: "The cells in row order. A row without the column is skipped. A row without the \
          `indexBy` cell goes under the next free integer key. When two rows have the same \
          `indexBy` value, the last one is kept.",
    errors: &[ErrorDoc {
        error: "LogicError",
        desc: "A row has no `indexBy` cell, and the largest integer key is already used. Then \
               there is no next free integer key.",
    }],
};

/// `Core\Arr::sort`'s reference card — `rule:core-api/reference-card`.
const SORT_DOC: MethodDoc = MethodDoc {
    short: "Returns the entries in order. The sort is stable, so equal entries keep their order. \
            The options change what is compared, the direction, the comparison and the keys.",
    params: &[
        ParamDoc {
            name: "a",
            desc: "The array to sort.",
            shape: &[],
        },
        ParamDoc {
            name: "by",
            desc: "A function called once per entry as `($value, $key)`. You can leave out \
                   `$key`. The results of the function are compared, not the entries.",
            shape: &[],
        },
        ParamDoc {
            name: "order",
            desc: "`Core\\Arr::Order::Asc` (the default) or `Core\\Arr::Order::Desc`. `Desc` puts \
                   the largest first. Equal entries still keep their order.",
            shape: &[],
        },
        ParamDoc {
            name: "comparator",
            desc: "A function called as `($a, $b)` on two entries. With `by`, it gets two results \
                   of `by`. It returns a negative number when `$a` comes first, a positive number \
                   when `$b` comes first, and zero when they are equal.",
            shape: &[],
        },
        ParamDoc {
            name: "preserveKeys",
            desc: "Keeps the key of each entry. By default, the result has new keys from `\"0\"`.",
            shape: &[],
        },
    ],
    ret: "The sorted entries. Two numbers, two strings, two bools and two nulls have a natural \
          order. Strings are compared byte by byte, so `\"10\"` sorts before `\"9\"`. Two objects \
          of the same class are compared with `Comparable::compareTo`.",
    errors: &[
        ErrorDoc {
            error: "LogicError",
            desc: "Two entries are objects of different classes and no `comparator` was given. A \
                   class and its subclass are different classes.",
        },
        ErrorDoc {
            error: "RuntimeError",
            desc: "Two entries have no natural order and no `comparator` was given. Examples are \
                   an `int` and a `string`, or objects of a class without `Comparable`. The \
                   error is also thrown when the comparator returns `NaN`.",
        },
    ],
};

/// `Core\Arr::sortByKey`'s reference card — `rule:core-api/reference-card`.
const SORT_BY_KEY_DOC: MethodDoc = MethodDoc {
    short: "Returns the entries in key order. The sort is stable, and every key is kept.",
    params: &[
        ParamDoc {
            name: "a",
            desc: "The array to sort.",
            shape: &[],
        },
        ParamDoc {
            name: "order",
            desc: "`Core\\Arr::Order::Asc` (the default) or `Core\\Arr::Order::Desc`. `Desc` \
                   reverses the comparison. Equal keys still keep the order they were added in.",
            shape: &[],
        },
        ParamDoc {
            name: "comparator",
            desc: "Called as `($a, $b)` on two keys, both `string`s. It returns a negative \
                   number, zero or a positive number. It replaces the natural order.",
            shape: &[],
        },
        ParamDoc {
            name: "keys",
            desc: "The keys to put first, in this order. The other keys follow in their current \
                   order. A listed key that `$a` does not have is skipped. With `Desc`, the \
                   other keys come first, then the listed keys from last to first.",
            shape: &[],
        },
    ],
    ret: "The same entries under the same keys, ordered by key. Without a comparator, keys are \
          compared byte by byte, so `\"10\"` comes before `\"9\"`. An array keyed by an enum \
          (`array<E, T>`) gives an `array<E, T>` too.",
    errors: &[
        ErrorDoc {
            error: "RuntimeError",
            desc: "The comparator returned `NaN`.",
        },
        ErrorDoc {
            error: "LogicError",
            desc: "The call gives both `keys` and `comparator`.",
        },
    ],
};

/// `Core\Arr::fill`'s reference card — `rule:core-api/reference-card`.
const FILL_DOC: MethodDoc = MethodDoc {
    short: "Returns `$count` copies of `$value` under the keys `\"0\", \"1\", …`. There is no \
            start index. Use `fillKeys` to choose the keys.",
    params: &[
        ParamDoc {
            name: "count",
            desc: "How many entries; `0` yields the empty array.",
            shape: &[],
        },
        ParamDoc {
            name: "value",
            desc: "The value of every entry.",
            shape: &[],
        },
    ],
    ret: "A list of `$count` entries.",
    errors: &[ErrorDoc {
        error: "RuntimeError",
        desc: "The result for `$count` is larger than the largest array this process can store.",
    }],
};

/// `Core\Arr::fillKeys`'s reference card — `rule:core-api/reference-card`.
const FILL_KEYS_DOC: MethodDoc = MethodDoc {
    short: "Stores `$value` under every key in `$keys`.",
    params: &[
        ParamDoc {
            name: "keys",
            desc: "The keys to store under, given as the array's *values*. Each is an `int`, a \
                   `uint` or a `string`. The array's own keys are ignored.",
            shape: &[],
        },
        ParamDoc {
            name: "value",
            desc: "The value of every entry.",
            shape: &[],
        },
    ],
    ret: "One entry per distinct key, in the order each key first appears. `1` and `\"1\"` are \
          one key.",
    errors: &[],
};

/// `Core\Arr::range`'s reference card — `rule:core-api/reference-card`.
const RANGE_DOC: MethodDoc = MethodDoc {
    short: "Returns the integers from `$start` to `$end`, both included. When `$start` is \
            greater than `$end`, it counts down.",
    params: &[
        ParamDoc {
            name: "start",
            desc: "The first value.",
            shape: &[],
        },
        ParamDoc {
            name: "end",
            desc: "The last value that may appear. When a step goes past it, the list stops at \
                   the last value inside the range.",
            shape: &[],
        },
        ParamDoc {
            name: "step",
            desc: "The distance between two neighbouring values, `1` by default. It is always \
                   positive, because `$start` and `$end` set the direction.",
            shape: &[],
        },
    ],
    ret: "A list from `$start` towards `$end`; one entry when the two are equal.",
    errors: &[ErrorDoc {
        error: "RuntimeError",
        desc: "`step` is `0` or negative.",
    }],
};

/// `Core\Arr::fromKeysAndValues`'s reference card — `rule:core-api/reference-card`.
const FROM_KEYS_AND_VALUES_DOC: MethodDoc = MethodDoc {
    short: "Pairs the entries of `$keys` and `$values` in order. Each value is stored under its \
            key.",
    params: &[
        ParamDoc {
            name: "keys",
            desc: "The keys, given as the array's *values*. Each is an `int`, a `uint` or a \
                   `string`. The array's own keys are ignored.",
            shape: &[],
        },
        ParamDoc {
            name: "values",
            desc: "The values, in the same order. The array's own keys are ignored.",
            shape: &[],
        },
    ],
    ret: "One entry per pair, in the order of `$keys`. A repeated key keeps its first position \
          and takes its last value. `1` and `\"1\"` are the same key.",
    errors: &[ErrorDoc {
        error: "RuntimeError",
        desc: "The two arrays have different numbers of entries.",
    }],
};

/// `Core\Arr::from`'s reference card — `rule:core-api/reference-card`.
const FROM_DOC: MethodDoc = MethodDoc {
    short: "Reads a sequence into an array. The sequence can be an `Iterable<T>`, an \
            `Iterator<T>` or an array: anything `foreach` accepts.",
    params: &[
        ParamDoc {
            name: "items",
            desc: "The sequence to read. It is read once.",
            shape: &[],
        },
        ParamDoc {
            name: "limit",
            desc: "Stops after this many elements. It is the only protection against a \
                   generator that never ends. By default every element is taken, and `0` takes \
                   nothing.",
            shape: &[],
        },
    ],
    ret: "A list renumbered from `\"0\"`. An iterator has no keys, and the keys of an array are \
          discarded.",
    errors: &[],
};

/// `Core\Arr::overlay`'s reference card — `rule:core-api/reference-card`.
const OVERLAY_DOC: MethodDoc = MethodDoc {
    short: "Writes the entries of every layer over `$base`. Where two have the same key, the \
            value from the later array is kept. Integer keys and string keys work the same way.",
    params: &[
        ParamDoc {
            name: "base",
            desc: "The array underneath.",
            shape: &[],
        },
        ParamDoc {
            name: "layers",
            desc: "The arrays to write over it, in order. A later layer replaces the values of \
                   an earlier one.",
            shape: &[],
        },
    ],
    ret: "Every key of every argument. An existing key keeps its position and takes the last \
          value written under it. A new key is appended.",
    errors: &[],
};

/// `Core\Arr::overlayDeep`'s reference card — `rule:core-api/reference-card`.
const OVERLAY_DEEP_DOC: MethodDoc = MethodDoc {
    short: "Works like `overlay`. Where both sides of a key are arrays and neither is a list, it \
            combines them the same way. A list is replaced as a whole.",
    params: &[
        ParamDoc {
            name: "base",
            desc: "The array underneath.",
            shape: &[],
        },
        ParamDoc {
            name: "layers",
            desc: "The arrays to write over it, in order. A later layer replaces the values of \
                   an earlier one.",
            shape: &[],
        },
    ],
    ret: "Every key of every argument, as `overlay` returns them. When both values under one \
          key are maps, they are combined the same way, and the later map does not replace the \
          earlier one.",
    errors: &[],
};

/// `Core\Arr::underlay`'s reference card — `rule:core-api/reference-card`.
const UNDERLAY_DOC: MethodDoc = MethodDoc {
    short: "Returns `$base` with the entries of every layer added under it. Where two have the \
            same key, the value from the earlier array is kept.",
    params: &[
        ParamDoc {
            name: "base",
            desc: "The array on top.",
            shape: &[],
        },
        ParamDoc {
            name: "layers",
            desc: "The arrays to add under it, in order. The value of an earlier layer is kept \
                   over the value of a later one.",
            shape: &[],
        },
    ],
    ret: "`$base`'s entries in their own positions, then each layer's keys not yet present, \
          appended in order.",
    errors: &[],
};

/// `Core\Arr::appendAll`'s reference card — `rule:core-api/reference-card`.
const APPEND_ALL_DOC: MethodDoc = MethodDoc {
    short: "Returns every value of `$a`, then of each array in `$others`, under new keys.",
    params: &[
        ParamDoc {
            name: "a",
            desc: "The first array.",
            shape: &[],
        },
        ParamDoc {
            name: "others",
            desc: "The arrays whose values follow, in order.",
            shape: &[],
        },
    ],
    ret: "A list renumbered from `\"0\"`; every key is discarded.",
    errors: &[],
};

/// `Core\Arr::difference`'s reference card — `rule:core-api/reference-card`.
const DIFF_DOC: MethodDoc = MethodDoc {
    short: "Returns the entries of `$a` that `$b` does not have. Two entries are the same only \
            when they have the same type and the same value. The options choose what is \
            compared, and how.",
    params: &[
        ParamDoc {
            name: "a",
            desc: "The array whose entries are kept.",
            shape: &[],
        },
        ParamDoc {
            name: "b",
            desc: "The entries of `$a` that are also in this array are removed.",
            shape: &[],
        },
        ParamDoc {
            name: "on",
            desc: "Which part of an entry is compared: `Core\\Arr::SetOn::Values` (the \
                   default), `Core\\Arr::SetOn::Keys` or `Core\\Arr::SetOn::Both`.",
            shape: &[],
        },
        ParamDoc {
            name: "by",
            desc: "Called once per entry as `($value, $key)`, and may declare fewer parameters. \
                   Its result replaces the part `on` selected. Under `Core\\Arr::SetOn::Keys`, \
                   that part is the key.",
            shape: &[],
        },
        ParamDoc {
            name: "comparator",
            desc: "Called as `($a, $b)` on two selected parts. It returns a negative number, zero \
                   or a positive number. It replaces identity, and every entry of `$a` is then \
                   compared with every entry of `$b`.",
            shape: &[],
        },
    ],
    ret: "The kept entries of `$a` under their own keys, in `$a`'s order.",
    errors: &[ErrorDoc {
        error: "RuntimeError",
        desc: "The comparator returned `NaN`.",
    }],
};

/// `Core\Arr::intersection`'s reference card — `rule:core-api/reference-card`.
const INTERSECT_DOC: MethodDoc = MethodDoc {
    short: "Returns the entries of `$a` that `$b` also has. Two entries are the same only when \
            they have the same type and the same value. The options choose what is compared, \
            and how.",
    params: &[
        ParamDoc {
            name: "a",
            desc: "The array whose entries are kept.",
            shape: &[],
        },
        ParamDoc {
            name: "b",
            desc: "The array an entry must also be in.",
            shape: &[],
        },
        ParamDoc {
            name: "on",
            desc: "Which part of an entry is compared: `Core\\Arr::SetOn::Values` (the \
                   default), `Core\\Arr::SetOn::Keys` or `Core\\Arr::SetOn::Both`.",
            shape: &[],
        },
        ParamDoc {
            name: "by",
            desc: "Called once per entry as `($value, $key)`, and may declare fewer parameters. \
                   Its result replaces the part `on` selected. Under `Core\\Arr::SetOn::Keys`, \
                   that part is the key.",
            shape: &[],
        },
        ParamDoc {
            name: "comparator",
            desc: "Called as `($a, $b)` on two selected parts. It returns a negative number, zero \
                   or a positive number. It replaces identity, and every entry of `$a` is then \
                   compared with every entry of `$b`.",
            shape: &[],
        },
    ],
    ret: "The kept entries of `$a` under their own keys, in `$a`'s order.",
    errors: &[ErrorDoc {
        error: "RuntimeError",
        desc: "The comparator returned `NaN`.",
    }],
};

/// `Core\Arr::groupCounts`'s reference card — `rule:core-api/reference-card`.
const COUNT_BY_DOC: MethodDoc = MethodDoc {
    short: "Counts how many entries have each distinct value. With `by`, it counts how many \
            entries give each result of `by`.",
    params: &[
        ParamDoc {
            name: "a",
            desc: "The array to count over.",
            shape: &[],
        },
        ParamDoc {
            name: "by",
            desc: "Called once per entry as `($value, $key)`, and may declare fewer parameters. \
                   It returns the group's name, an `int`, a `uint` or a `string`. Without it, the value \
                   itself is the group.",
            shape: &[],
        },
    ],
    ret: "One `uint` per distinct group, keyed by the group, in the order each group first \
          appears. `1` and `\"1\"` are the same group.",
    errors: &[],
};

/// `Core\Arr::unique`'s reference card — `rule:core-api/reference-card`.
const UNIQUE_DOC: MethodDoc = MethodDoc {
    short: "Returns the entries whose value has not appeared before. Values are compared by \
            strict identity, so `1` and `\"1\"` are two different values.",
    params: &[
        ParamDoc {
            name: "a",
            desc: "The array to deduplicate.",
            shape: &[],
        },
        ParamDoc {
            name: "by",
            desc: "Called once per entry as `($value, $key)`, and may declare fewer parameters. \
                   Its result is compared by identity, but the entry itself is what is kept.",
            shape: &[],
        },
    ],
    ret: "The first occurrence of each value, under its own key and in its own position. For an \
          `array<E, T>`, the result is an `array<E, T>` too.",
    errors: &[],
};

/// `Core\Arr::min`'s reference card — `rule:core-api/reference-card`.
const MIN_DOC: MethodDoc = MethodDoc {
    short: "Returns the smallest entry. Entries are compared in the order `sort` uses without \
            a comparator.",
    params: &[ParamDoc {
        name: "a",
        desc: "The array to search.",
        shape: &[],
    }],
    ret: "The smallest value. When several entries are equal, the result is the first of them. An \
          empty array gives `null`. Strings are compared byte by byte, so `min([\"1e2\", \"50\"])` \
          is `\"1e2\"`.",
    errors: UNORDERED_ERRORS,
};

/// The errors of `min` and `max`, which compare as `sort` does without a
/// comparator.
const UNORDERED_ERRORS: &[ErrorDoc] = &[
    ErrorDoc {
        error: "LogicError",
        desc: "Two entries are objects of different classes. A class and its subclass are \
               different classes.",
    },
    ErrorDoc {
        error: "RuntimeError",
        desc: "Two entries have no natural order. Examples are an `int` and a `string`, or \
               objects of a class without `Comparable`.",
    },
];

/// `Core\Arr::max`'s reference card — `rule:core-api/reference-card`.
const MAX_DOC: MethodDoc = MethodDoc {
    short: "Returns the largest entry. Entries are compared in the order `sort` uses without \
            a comparator.",
    params: &[ParamDoc {
        name: "a",
        desc: "The array to search.",
        shape: &[],
    }],
    ret: "The largest value. When several entries are equal, the result is the first of them. An \
          empty array gives `null`. Strings are compared byte by byte, so `max([\"1e2\", \"50\"])` \
          is `\"50\"`.",
    errors: UNORDERED_ERRORS,
};

/// `Core\Arr::sum`'s reference card — `rule:core-api/reference-card`.
const SUM_DOC: MethodDoc = MethodDoc {
    short: "Adds the entries together. `int` with `int` stays `int`. A `float` anywhere makes the \
            total a `float`, and a `decimal` anywhere makes it a `decimal`.",
    params: &[ParamDoc {
        name: "a",
        desc: "The numbers to add.",
        shape: &[],
    }],
    ret: "The total, of the widest type met; `0` as an `int` for the empty array.",
    errors: &[ErrorDoc {
        error: "RuntimeError",
        desc: "The running `int` or `decimal` total goes outside its type's range. It is never \
               converted to `float`. The error is also thrown when one array has both a \
               `float` and a `decimal`, because they have no common type.",
    }],
};

/// `Core\Arr::product`'s reference card — `rule:core-api/reference-card`.
const PRODUCT_DOC: MethodDoc = MethodDoc {
    short: "Multiplies the entries together. The result type follows the same rules as `sum`.",
    params: &[ParamDoc {
        name: "a",
        desc: "The numbers to multiply.",
        shape: &[],
    }],
    ret: "The product, of the widest type met; `1` as an `int` for the empty array.",
    errors: &[ErrorDoc {
        error: "RuntimeError",
        desc: "The running `int` or `decimal` product goes outside its type's range. It is \
               never converted to `float`. The error is also thrown when one array has both a \
               `float` and a `decimal`, because they have no common type.",
    }],
};

/// `Core\Arr::average`'s reference card — `rule:core-api/reference-card`.
const AVERAGE_DOC: MethodDoc = MethodDoc {
    short: "Returns the mean of the entries.",
    params: &[ParamDoc {
        name: "a",
        desc: "The numbers to average.",
        shape: &[],
    }],
    ret: "A `decimal` when the total is a `decimal`, and a `float` otherwise; `null` for the \
          empty array. A `decimal` result is exact, rounded half to even at the widest scale the \
          quotient allows.",
    errors: &[ErrorDoc {
        error: "RuntimeError",
        desc: "The running total goes outside its type's range, or the array has both a \
               `float` and a `decimal`, as in `sum`. The error is also thrown when a `decimal` \
               quotient is outside the range of `decimal`.",
    }],
};

/// `Core\Arr::shapeAs`'s reference card — `rule:core-api/reference-card`.
const SHAPE_AS_DOC: MethodDoc = MethodDoc {
    short: "Converts `$a` to the type `T` that you write in the call. `T` is a shape (a list of \
            fields and their types), such as `{ name: string, age: int }`, or a class with \
            `#[Core\\Json\\Derive]`. Each field of `T` is converted with `as`, and other keys are \
            left out. A field of type `Core\\Time\\Date`, `TimeOfDay`, `DateTime`, `Instant`, \
            `Duration`, `Zone` or `Core\\Uuid` is created from text, such as `2026-05-14` for a \
            `Date`. To read a list, write a type such as `array<Order>`.",
    params: &[ParamDoc {
        name: "a",
        desc: "The loose values to read: a form, a query string, a decoded document, or an \
               array a program built. Text from outside the program, such as a form, is \
               `tainted`. You must check tainted text before you use it. So a text field of `T` \
               that such text fills must be `tainted` too.",
        shape: &[],
    }],
    ret: "A new `T` where every field has its declared type. For `array<Order>`, it is a list with \
          one `Order` for each entry, in the order of the array.",
    errors: &[
        ErrorDoc {
            error: "ParseError",
            desc: "A field that `T` requires is missing, or its value cannot be converted to the \
                   declared type. The error has an `issues` list with one entry for each failed \
                   field. Each entry has a `path`, such as `address.city`, and a `message`, \
                   which is a `tainted string`. A form can then show the whole list of problems.",
        },
        ErrorDoc {
            error: "LogicError",
            desc: "`T` is a class that has neither `#[Core\\Json\\Derive]` nor its own `fromJson` \
                   method. The compiler finds this mistake before the program runs.",
        },
    ],
};

/// `float|decimal` — what dividing `Core\Arr`'s `int|float|decimal` by a count
/// can land on, and the whole of what `average` answers under its `?`.
///
/// `int` is not on it, deliberately: an average is a quotient, and `rule:types/arithmetic` already makes `int / int` yield `int|float` rather than an `int`. A
/// `decimal` subject stays exact (its quotient is a `decimal`), which is the
/// reason this is a union rather than plain `float`.
const QUOTIENT: &[CoreTy] = &[CoreTy::Float, CoreTy::Decimal];

/// `Core\Arr::Order` — the enum [`nvs_core_arr_sort()`]'s `{ order: ... }` option takes.
///
/// Declared here, beside its only consumer, for the same reason [`CLASS`] is.
/// [`crate::registry`]'s `ENUMS` lists it; the value of each case is written
/// out rather than auto-incremented, and `Asc` is `0` so it is also what an
/// omitted `{ order: ... }` ends up meaning.
pub const ORDER: CoreEnum = CoreEnum {
    name: r"Core\Arr::Order",
    cases: &[("Asc", 0), ("Desc", 1)],
    doc: Some(&ORDER_DOC),
};

/// [`ORDER`]'s reference card — `rule:core-api/reference-card`, on the first enum documented.
const ORDER_DOC: EnumDoc = EnumDoc {
    short: "The direction `Core\\Arr::sort` and `sortByKey` put elements in. It is the \
            `{ order: … }` option, and it is `Asc` when you leave it out.",
    cases: &[
        CaseDoc {
            name: "Asc",
            desc: "Smallest first. This is the default when `{ order: … }` is left out.",
        },
        CaseDoc {
            name: "Desc",
            desc: "Largest first.",
        },
    ],
};

/// `Core\Arr::SetOn` — the enum [`nvs_core_arr_difference()`] and [`nvs_core_arr_intersection()`]
/// take, and the whole of what twelve PHP `array_diff*`/`array_intersect*`
/// functions differed by.
///
/// Declared here beside its two consumers, exactly as [`ORDER`] is, and
/// `Values` is `0` so it is also what an omitted `{ on: ... }` ends up meaning.
/// This module's own docs hold what each case compares and how `by` and
/// `comparator` compose with it.
pub const SET_ON: CoreEnum = CoreEnum {
    name: r"Core\Arr::SetOn",
    cases: &[("Values", 0), ("Keys", 1), ("Both", 2)],
    doc: Some(&SET_ON_DOC),
};

/// [`SET_ON`]'s reference card — `rule:core-api/reference-card`.
const SET_ON_DOC: EnumDoc = EnumDoc {
    short: "Which part of an entry `Core\\Arr::difference` and `intersection` compare. It is the \
            `{ on: … }` option, and it is `Values` when you leave it out. `by` and `comparator` \
            apply to the part it selects.",
    cases: &[
        CaseDoc {
            name: "Values",
            desc: "Compares the value alone.",
        },
        CaseDoc {
            name: "Keys",
            desc: "Compares the key alone. With `by`, the callback changes the key before the \
                   comparison.",
        },
        CaseDoc {
            name: "Both",
            desc: "Compares the key and the value together.",
        },
    ],
};

/// `int|uint|string` — the types `rule:types/arrays` normalises to a key at a
/// subscript, which `Core\Arr` writes at every member taking a key. A member
/// takes every type a subscript takes, so `$a[$id]` and `hasKey($a, $id)`
/// accept the same `$id`, and [`key_bytes`] renders each one.
///
/// **Element positions only**, which is why its `string` arm stays the
/// unclassified [`CoreTy::Str`]: `rule:security/unclassified-parameter-refuses-tainted` classifies a *parameter*, and
/// `every_member_parameter_carries_a_qualifier_classification` walks a row's
/// `params` and its options bag but not through a [`CoreTy::Array`]. A key
/// written at a parameter position takes [`ARRAY_KEY_NEUTRAL`] or
/// [`ARRAY_KEY_CONTAGIOUS`] instead — one union per classification, because the
/// mark belongs to the member and a shared const can only hold one answer.
const ARRAY_KEY: &[CoreTy] = &[CoreTy::Int, CoreTy::Uint, CoreTy::Str];

/// [`ARRAY_KEY`] at a parameter position whose member answers a `bool`.
///
/// [`Qual::Neutral`] by the first bullet of [`Qual`]'s own rule, which is where
/// that rule is written: `hasKey`'s answer carries no byte of either argument.
const ARRAY_KEY_NEUTRAL: &[CoreTy] = &[CoreTy::Int, CoreTy::Uint, CoreTy::Text(Qual::Neutral)];

/// [`ARRAY_KEY`] at a parameter position whose member answers part of its
/// subject.
///
/// [`Qual::Contagious`] by that rule's second bullet: `column`'s key names the
/// cell to lift out of each row and its `indexBy` names the cell to key the
/// result by, so neither one's own bytes reach the answer — and that is
/// precisely the case the bullet calls laundering by influence and refuses to
/// let a member do silently.
const ARRAY_KEY_CONTAGIOUS: &[CoreTy] =
    &[CoreTy::Int, CoreTy::Uint, CoreTy::Text(Qual::Contagious)];

/// `T|U` — the element type `rule:types/array-combination`'s four combination members answer, and
/// the spelling this module's own docs record as the one the registry can
/// state.
///
/// A union is legal in either direction ([`CoreTy::Union`]), so the published
/// `array<T|U>` is written literally rather than flattened to `array<mixed>`.
/// `T` binds from the base and `U` from the *first* trailing layer, and
/// `nvs_types::generics` substitutes both before a single argument is checked
/// — so every later layer is checked against the first one's type, and the
/// union the return type names is exactly what the result holds. A call with
/// no layers at all leaves `U` unbound, which substitutes to `mixed`, and
/// `T|mixed` is the honest answer for a combination whose second half the
/// call did not write.
const COMBINED: &[CoreTy] = &[CoreTy::Var("T"), CoreTy::Var("U")];

/// `{ preserveKeys?: bool }` — the bag `Core\Arr`'s structure members share.
///
/// The default is `false` everywhere it appears, and it means the same thing
/// everywhere: **every** key is discarded and the result renumbered
/// from `"0"`, rather than PHP's renumber-integers-keep-strings, which is the
/// key-type-dependent behaviour
/// `rule:types/preserve-keys` removes.
const PRESERVE_KEYS: &[CoreOption] = &[CoreOption {
    name: "preserveKeys",
    ty: CoreTy::Bool,
    default: Const::Bool(false),
}];

/// `Core\Arr::range`'s `{ step?: int }` — the first options bag in the roster.
///
/// A named constant rather than an inline slice because a bag is referenced
/// twice in practice: once as a parameter type here, and once by this module's
/// own doc comment naming what its flattened arguments are.
const RANGE_OPTIONS: &[CoreOption] = &[CoreOption {
    name: "step",
    ty: CoreTy::Int,
    default: Const::Int(1),
}];

/// `Core\Arr::groupCounts`'s `{ by?: callable }` — the combining bag
/// that `unique`, `difference` and `intersection` share the `by` half of.
///
/// The same option [`SORT_OPTIONS`] declares and the same default: there is no
/// "no callback" callable, so absence is [`Const::Null`] and the body decodes
/// it through [`optional_callback`].
const BY_OPTION: &[CoreOption] = &[CoreOption {
    name: "by",
    ty: CoreTy::Callable,
    default: Const::Null,
}];

/// [`BY_OPTION`] for `Core\Arr::groupCounts`, where what the callback returns
/// becomes a key of the answer, so the option carries the key mark.
const COUNT_BY_OPTION: &[CoreOption] = &[CoreOption {
    name: "by",
    ty: CoreTy::Keys(KeyOrigin::Values, &CoreTy::Callable),
    default: Const::Null,
}];

/// An `int|uint|string` whose values become keys of the answer: `flip`'s,
/// `fillKeys`' and `fromKeysAndValues`' elements. [`CoreTy::Keys`] owns the
/// rule.
const KEY_VALUES: CoreTy = CoreTy::Keys(KeyOrigin::Values, &CoreTy::Union(ARRAY_KEY));

/// A callback result that becomes a key of the answer: `mapKeys`' new key
/// and `groupBy`'s bucket name. [`ARRAY_KEY_CONTAGIOUS`] for the reason
/// `mapKeys` gives.
const KEY_RESULT: CoreTy = CoreTy::Keys(KeyOrigin::Values, &CoreTy::Union(ARRAY_KEY_CONTAGIOUS));

/// `{ on?: SetOn, by?: callable, comparator?: callable }` — the bag `Core\Arr`'s
/// set members share, in the order the ABI passes them.
///
/// `by` and `comparator` default to [`Const::Null`] for the reason that
/// variant's own docs give: a `callable` has no "no callback" value, so the
/// declared type stays what a call site may write and the helper reads
/// `Tag::Null` for not-given.
const SET_OPTIONS: &[CoreOption] = &[
    CoreOption {
        name: "on",
        ty: CoreTy::Enum(r"Core\Arr::SetOn"),
        default: Const::EnumCase(r"Core\Arr::SetOn", "Values"),
    },
    CoreOption {
        name: "by",
        ty: CoreTy::Callable,
        default: Const::Null,
    },
    CoreOption {
        name: "comparator",
        ty: CoreTy::Callable,
        default: Const::Null,
    },
];

/// `{ indexBy?: int|uint|string }` — [`nvs_core_arr_column`]'s only option, and the
/// first union option whose members are not single-value types.
///
/// [`CoreTy::Union`]'s docs own the rule this widened: what an option's
/// default has to be is a value **outside** the declared type, so that "not
/// given" cannot be confused with something a call site wrote. `int|uint|string`
/// admits no `null`, so [`Const::Null`] is that sentinel here exactly as it
/// already is for `{ by?: callable }` — the set-of-allowed-values shape
/// `Core\Validate::isIp`'s `{ version?: 4|6 }` needed was one instance of that
/// rule rather than the rule itself.
///
/// The cells it names become the answer's keys, which is the key mark's
/// [`KeyOrigin::Cells`].
const COLUMN_OPTIONS: &[CoreOption] = &[CoreOption {
    name: "indexBy",
    ty: CoreTy::Keys(KeyOrigin::Cells, &CoreTy::Union(ARRAY_KEY_CONTAGIOUS)),
    default: Const::Null,
}];

/// `Core\Arr::from`'s `{ limit?: uint }` — the only guard against materialising
/// an unbounded generator, so an omitted
/// limit is [`Const::Null`] and means *no* limit rather than zero, and a
/// written `{ limit: 0 }` is an empty result the caller asked for.
const FROM_OPTIONS: &[CoreOption] = &[CoreOption {
    name: "limit",
    ty: CoreTy::Uint,
    default: Const::Null,
}];

/// `Core\Arr::sort`'s
/// `{ by?: callable, order?: Order, comparator?: callable, preserveKeys?: bool }`
/// — the eleven PHP sort functions plus `array_multisort` in one bag: descending
/// is `{ order: Arr::Order::Desc }`, and key-preservation is an option rather than a
/// letter in the name.
///
/// [`nvs_core_arr_sort`]'s own docs own what each option does and which
/// combinations are refused. Two things about the *declaration* belong here:
/// `by` and `comparator` are the first options whose default is
/// [`Const::Null`] (there is no "no callback" callable), and `order` is the
/// first use of [`CoreTy::Enum`].
const SORT_OPTIONS: &[CoreOption] = &[
    CoreOption {
        name: "by",
        ty: CoreTy::Callable,
        default: Const::Null,
    },
    CoreOption {
        name: "order",
        ty: CoreTy::Enum(r"Core\Arr::Order"),
        default: Const::EnumCase(r"Core\Arr::Order", "Asc"),
    },
    CoreOption {
        name: "comparator",
        ty: CoreTy::Callable,
        default: Const::Null,
    },
    CoreOption {
        name: "preserveKeys",
        ty: CoreTy::Bool,
        default: Const::Bool(false),
    },
];

/// `Core\Arr::sortByKey`'s `{ order?: Order, comparator?: callable, keys?:
/// array<int|uint|string> }` — [`SORT_OPTIONS`] without the two options a key sort
/// has no use for, and with `keys`, the one order a key sort has that a value
/// sort does not.
///
/// `by` is absent because the thing compared is already the key, and
/// `preserveKeys` is absent because a sort *by* key that renumbered would
/// have thrown away what it just sorted on. `keys` is typed like `fillKeys`'
/// parameter and, like `comparator`, defaults to `Const::Null` for "not
/// given". All three are the published signature, not a narrowing this module
/// chose; [`nvs_core_arr_sort_by_key`]'s docs own why the row is shaped that
/// way.
const SORT_BY_KEY_OPTIONS: &[CoreOption] = &[
    CoreOption {
        name: "order",
        ty: CoreTy::Enum(r"Core\Arr::Order"),
        default: Const::EnumCase(r"Core\Arr::Order", "Asc"),
    },
    CoreOption {
        name: "comparator",
        ty: CoreTy::Callable,
        default: Const::Null,
    },
    CoreOption {
        name: "keys",
        ty: CoreTy::Array(&CoreTy::Union(ARRAY_KEY)),
        default: Const::Null,
    },
];

/// The address of one of *this* module's symbols, or `None` for a symbol that
/// belongs to another domain.
///
/// [`crate::symbols`] chains one of these per domain, so a new class adds an
/// arm here rather than to a single workspace-wide match.
pub(crate) fn address(symbol: &str) -> Option<nvs_runtime::Entry> {
    Some(nvs_runtime::Entry::borrowed(match symbol {
        "nvs_core_arr_count" => nvs_core_arr_count::ENTRY,
        "nvs_core_arr_filter" => return Some(nvs_core_arr_filter::entry()),
        "nvs_core_arr_map" => return Some(nvs_core_arr_map::entry()),
        "nvs_core_arr_map_keys" => return Some(nvs_core_arr_map_keys::entry()),
        "nvs_core_arr_group_by" => return Some(nvs_core_arr_group_by::entry()),
        "nvs_core_arr_reduce" => nvs_core_arr_reduce::ENTRY,
        "nvs_core_arr_is_empty" => nvs_core_arr_is_empty::ENTRY,
        "nvs_core_arr_has_key" => nvs_core_arr_has_key::ENTRY,
        "nvs_core_arr_is_list" => nvs_core_arr_is_list::ENTRY,
        "nvs_core_arr_keys" => return Some(nvs_core_arr_keys::entry()),
        "nvs_core_arr_values" => return Some(nvs_core_arr_values::entry()),
        "nvs_core_arr_reverse" => return Some(nvs_core_arr_reverse::entry()),
        "nvs_core_arr_flip" => return Some(nvs_core_arr_flip::entry()),
        "nvs_core_arr_sort" => return Some(nvs_core_arr_sort::entry()),
        "nvs_core_arr_sort_by_key" => return Some(nvs_core_arr_sort_by_key::entry()),
        "nvs_core_arr_range" => nvs_core_arr_range::ENTRY,
        "nvs_core_arr_slice" => return Some(nvs_core_arr_slice::entry()),
        "nvs_core_arr_replace_range" => return Some(nvs_core_arr_replace_range::entry()),
        "nvs_core_arr_flatten" => return Some(nvs_core_arr_flatten::entry()),
        "nvs_core_arr_flatten_deep" => return Some(nvs_core_arr_flatten_deep::entry()),
        "nvs_core_arr_column" => return Some(nvs_core_arr_column::entry()),
        "nvs_core_arr_chunk" => return Some(nvs_core_arr_chunk::entry()),
        "nvs_core_arr_append" => return Some(nvs_core_arr_append::entry()),
        "nvs_core_arr_prepend" => return Some(nvs_core_arr_prepend::entry()),
        "nvs_core_arr_without_first" => return Some(nvs_core_arr_without_first::entry()),
        "nvs_core_arr_without_last" => return Some(nvs_core_arr_without_last::entry()),
        "nvs_core_arr_without_null" => return Some(nvs_core_arr_without_null::entry()),
        "nvs_core_arr_from_keys_and_values" => {
            return Some(nvs_core_arr_from_keys_and_values::entry());
        }
        "nvs_core_arr_from" => nvs_core_arr_from::ENTRY,
        "nvs_core_arr_pad_start" => return Some(nvs_core_arr_pad_start::entry()),
        "nvs_core_arr_pad_end" => return Some(nvs_core_arr_pad_end::entry()),
        "nvs_core_arr_fill" => nvs_core_arr_fill::ENTRY,
        "nvs_core_arr_fill_keys" => return Some(nvs_core_arr_fill_keys::entry()),
        "nvs_core_arr_overlay" => return Some(nvs_core_arr_overlay::entry()),
        "nvs_core_arr_overlay_deep" => return Some(nvs_core_arr_overlay_deep::entry()),
        "nvs_core_arr_underlay" => return Some(nvs_core_arr_underlay::entry()),
        "nvs_core_arr_append_all" => return Some(nvs_core_arr_append_all::entry()),
        "nvs_core_arr_difference" => return Some(nvs_core_arr_difference::entry()),
        "nvs_core_arr_intersection" => return Some(nvs_core_arr_intersection::entry()),
        "nvs_core_arr_group_counts" => return Some(nvs_core_arr_group_counts::entry()),
        "nvs_core_arr_first" => nvs_core_arr_first::ENTRY,
        "nvs_core_arr_last" => nvs_core_arr_last::ENTRY,
        "nvs_core_arr_first_key" => nvs_core_arr_first_key::ENTRY,
        "nvs_core_arr_last_key" => nvs_core_arr_last_key::ENTRY,
        "nvs_core_arr_find" => nvs_core_arr_find::ENTRY,
        "nvs_core_arr_find_key" => nvs_core_arr_find_key::ENTRY,
        "nvs_core_arr_any" => nvs_core_arr_any::ENTRY,
        "nvs_core_arr_all" => nvs_core_arr_all::ENTRY,
        "nvs_core_arr_contains" => nvs_core_arr_contains::ENTRY,
        "nvs_core_arr_key_of" => nvs_core_arr_key_of::ENTRY,
        "nvs_core_arr_unique" => return Some(nvs_core_arr_unique::entry()),
        "nvs_core_arr_min" => nvs_core_arr_min::ENTRY,
        "nvs_core_arr_max" => nvs_core_arr_max::ENTRY,
        "nvs_core_arr_sum" => nvs_core_arr_sum::ENTRY,
        "nvs_core_arr_product" => nvs_core_arr_product::ENTRY,
        "nvs_core_arr_average" => nvs_core_arr_average::ENTRY,
        "nvs_core_arr_shape_as" => nvs_core_arr_shape_as::ENTRY,
        _ => return None,
    }))
}

nvs_runtime::nvs_helper! {
    /// `Core\Arr::count(array<T> $a): uint` — how many entries the array
    /// holds, replacing PHP's `count`/`sizeof`.
    ///
    /// `uint` rather than `int` because a count cannot be negative and
    /// `rule:types/uint` gives Novis a type that says so; the conversion below cannot
    /// fail, since `nvs_array_count` counts live entries of an allocation
    /// that fits in memory.
    fn nvs_core_arr_count(_ctx, args: [1]) {
        // Unreachable from source: parameter 0 is `array<T>` in `CLASS`
        // above, so a non-container argument is `E0401: expected
        // array<mixed>, found mixed` at the checker and no program reaches
        // this guard. It stays because it is what makes `array_ptr`'s answer
        // safe to unwrap. Every other guard on an `array` parameter in this
        // module is the same judgement and cites this one.
        let array = args[0].array_ptr().ok_or_else(|| {
            Fault::fatal(format!(
                "Core\\Arr::count expected {:?}, got tag {}",
                Tag::Array,
                args[0].tag_byte()
            ))
        })?;
        #[expect(
            unsafe_code,
            reason = "a Tag::Array argument owns a reference to a live \
                      allocation, so it is live for the length of this call"
        )]
        let count = unsafe { nvs_runtime::nvs_array_count(array) };
        Ok(Value::uint(count.cast_unsigned()))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Arr::isEmpty(array<T> $a): bool` — whether the array holds no
    /// entries, replacing PHP's `empty($a)` and the `count($a) === 0` idiom.
    ///
    /// A member of its own rather than left to `count(…) === 0` because
    /// `rule:core-api/one-paradigm-per-operation` is about *spellings the
    /// library offers*, and `Core\Arr` offers this one: the question
    /// "is it empty" is answered without the caller having to know that a
    /// count is `uint` and therefore needs `0` written as one.
    fn nvs_core_arr_is_empty(_ctx, args: [1]) {
        // Unreachable from source: an `array<T>` parameter, refused at the
        // checker — [`nvs_core_arr_count`]'s guard states the judgement.
        let array = args[0].array_ptr().ok_or_else(|| {
            Fault::fatal(format!(
                "Core\\Arr::isEmpty expected {:?}, got tag {}",
                Tag::Array,
                args[0].tag_byte()
            ))
        })?;
        #[expect(
            unsafe_code,
            reason = "a Tag::Array argument owns a reference to a live \
                      allocation, so it is live for the length of this call"
        )]
        let count = unsafe { nvs_runtime::nvs_array_count(array) };
        Ok(Value::bool(count == 0))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Arr::filter(array<T> $a, callable $predicate): array<T>` — the
    /// entries the predicate answers truthily for, replacing PHP's
    /// `array_filter` and both of its flags.
    ///
    /// **Keys are preserved**, exactly as `array_filter` preserves them: the
    /// member declares no `preserveKeys` option, and a filtered
    /// result whose keys silently renumbered would make this the one member
    /// that changes what a following `Core\Arr::keys` answers.
    ///
    /// The predicate receives `($value, $key)` and may declare fewer
    /// parameters — the rule that removes `ARRAY_FILTER_USE_KEY` and
    /// `ARRAY_FILTER_USE_BOTH`. This member always offers both;
    /// `nvs_runtime::call_callable` trims them to what the callable wants, and
    /// is also where the retain/release around the call lives.
    ///
    /// Truthiness is `rule:expressions/truthy-positions`'s
    /// table through `nvs_runtime::value_truthy`, so a predicate returning
    /// `0`, `""` or an empty array behaves here exactly as it would in a
    /// condition.
    ///
    /// A predicate that throws stops the walk before anything changes, so the
    /// subject goes back to its caller as it was.
    ///
    /// `check` calls the predicate for every entry and records the verdicts.
    /// [`keep_masked`] then keeps the entries in place on a sole subject.
    fn nvs_core_arr_filter(ctx, args: [2])-> Vec<bool>, owns NvsArray {
        let base = held_subject(args, "filter")?;
        // Read once for the whole walk rather than per entry: a predicate
        // declaring one parameter is never handed a key, so none is rendered
        // for it, as this module's doc says.
        let want = KeyArg::of(args[1], 1)?;

        ask(base.count(), "filter")?;
        let mut mask = Vec::with_capacity(base.count());
        let mut from = 0usize;
        while let Some(slot) = base.next_slot(from) {
            from = slot + 1;
            let value = base
                .value_at(slot)
                .expect("next_slot only names live entries");

            let verdict = if want.wanted() {
                // One reference for the duration of the call, released right
                // after: `call_callable` takes its own.
                let key_arg = want.at(&base, slot);
                let given = [value, key_arg.get()];
                let verdict = nvs_runtime::call_callable_at(ctx, args[1], &given, Proven);
                drop(key_arg);
                verdict
            } else {
                nvs_runtime::call_callable_at(ctx, args[1], &[value], Proven)
            };
            #[expect(
                unsafe_code,
                reason = "the verdict is a fresh value this frame owns; a \
                          predicate returning a heap value would otherwise \
                          leak one reference per entry"
            )]
            let verdict = unsafe { OwnedValue::from_raw(verdict?) };
            let truthy = nvs_runtime::value_truthy(verdict.get());
            drop(verdict);
            mask.push(truthy);
        }
        Ok(mask)
    } apply(mask, subject) {
        keep_masked(&mask, subject)
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Arr::map(array<T> $a, callable $fn): array<U>` — every entry
    /// replaced by what the callback answers for it, replacing PHP's
    /// `array_map`.
    ///
    /// **Keys are preserved**, which is PHP's own single-array behaviour and
    /// the one `Core\Arr::filter` already keeps: `array_map` renumbers only in
    /// its multi-array form, which `rule:core-api/shape-rules` R20 leaves no room for anyway.
    /// Re-keying is `mapKeys`, its own member.
    ///
    /// The callback receives `($value, $key)` and may declare fewer parameters,
    /// the same rule and the same `nvs_runtime::call_callable` trimming
    /// [`nvs_core_arr_filter`] documents.
    ///
    /// **The `U` in the signature is real.** `map`'s result type is the
    /// callback's own return type, bound at the call site from the anonymous
    /// function's recorded return — `nvs_types::generics` owns that rule and the
    /// one argument shape that still leaves it `mixed`. Nothing here depends on
    /// it: the helper stores whatever `Value` the callback produced.
    ///
    /// The mapped value is *owned* by this frame — `call_callable` returns one
    /// fresh reference — so it is stored without a retain and never released.
    /// That is the difference from `filter`, which stores a value belonging to
    /// the subject array and therefore has to retain one first.
    ///
    /// `check` calls the callback for every entry and keeps the results. A
    /// sole subject then takes them in its own slots, keys and order
    /// unchanged. A shared one builds the result from them. **What it
    /// spends:** the results, one value per entry, for the length of the call.
    fn nvs_core_arr_map(ctx, args: [2])-> Retained, owns NvsArray {
        let base = held_subject(args, "map")?;
        // Read once for the whole walk — [`nvs_core_arr_filter`]'s comment.
        let want = KeyArg::of(args[1], 1)?;

        ask(base.count().saturating_mul(size_of::<Value>()), "map")?;
        let mut out = Retained(Vec::with_capacity(base.count()));
        // The live slots, as an iterator, so the walk goes through
        // `nvs_runtime::bounded_loop` and the deadline poll arrives with the
        // shape rather than being remembered here — `rule:http-server/time-is-bounded-inside-a-helper`'s first
        // constraint. An entry boundary is a point where abandoning is
        // consistent: `out` is a named local holding whole entries, so
        // propagating a fired poll releases the partial result by dropping it,
        // exactly as the throw path below already does.
        let mut from = 0usize;
        let slots = std::iter::from_fn(|| {
            let slot = base.next_slot(from)?;
            from = slot + 1;
            Some(slot)
        });
        nvs_runtime::bounded_loop(ctx, "Core\\Arr::map", slots, |ctx, slot| {
            let value = base
                .value_at(slot)
                .expect("next_slot only names live entries");

            let mapped = if want.wanted() {
                // One reference for the duration of the call, released right
                // after — `call_callable` takes its own.
                let key_arg = want.at(&base, slot);
                let given = [value, key_arg.get()];
                let mapped = nvs_runtime::call_callable_at(ctx, args[1], &given, Proven);
                drop(key_arg);
                mapped
            } else {
                nvs_runtime::call_callable_at(ctx, args[1], &[value], Proven)
            };
            // A throw partway through drops `out`, which releases every
            // result kept so far.
            out.0.push(mapped?);
            Ok(())
        })?;
        Ok(out)
    } apply(mapped, subject) {
        let mapped = mapped.take();
        if subject.is_sole() && mapped.len() == subject.count() {
            let mut subject = subject;
            // The length is the count, so nothing is given back.
            if let Err(refused) = subject.rewrite_values(mapped) {
                release_all(refused);
            }
            return Value::array(subject);
        }
        let mut out = NvsArray::with_capacity(mapped.len());
        let mut at = subject.next_slot(0);
        for value in mapped {
            let Some(slot) = at else {
                release_all(vec![value]);
                continue;
            };
            // On a list the key is the position itself, so nothing is
            // rendered ([`store_at`]).
            let key = subject
                .slot_key(slot)
                .expect("next_slot only names live entries");
            store_at(&mut out, key, value);
            at = subject.next_slot(slot + 1);
        }
        kept_counter(&mut out, &subject, true);
        Value::array(out)
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Arr::mapKeys(array<T> $a, callable $fn): array<T>` — every entry
    /// under the key its callback names, replacing the
    /// `array_combine(array_map(…), …)` dance and the userland `keyBy` idiom.
    ///
    /// [`nvs_core_arr_map`]'s mirror: that member replaces the value and keeps
    /// the key, this one replaces the key and keeps the value, and it is the
    /// only member that changes a key. The callback
    /// receives `($value, $key)` and may declare fewer parameters, the rule
    /// [`nvs_core_arr_filter`] documents.
    ///
    /// The new key goes through [`key_bytes`], so a callback answering `1` and
    /// one answering `"1"` name one entry — the normalization every key
    /// position in this class shares. A callback answering anything else is a
    /// throw, which is `flip`'s treatment of the same situation.
    ///
    /// **Duplicate new keys collapse, the last entry winning.** That is
    /// `NvsArray::set`'s own rule rather than this member's opinion, and it is
    /// what `flip` already does; a member that refused instead would make
    /// `keyBy`-style re-keying unusable over data whose new key is not unique.
    ///
    /// The value belongs to the subject array, so the copy stored takes a
    /// reference of its own — [`nvs_core_arr_filter`]'s obligation, not
    /// `map`'s, because the callback's own answer is a *key* here and is
    /// released as soon as its bytes are read.
    ///
    /// `check` calls the callback for every entry and keeps the new keys. A
    /// key named twice is kept once, and both entries share it, so what
    /// `check` holds is bounded by the result's distinct keys. A sole subject
    /// then takes them in its own storage, and its index is rebuilt in the
    /// same table. A shared one builds the result. **What it spends:** one
    /// set entry per distinct key for the length of the call, asked of the
    /// memory limit as the set grows.
    fn nvs_core_arr_map_keys(ctx, args: [2])-> Vec<NvsStr>, owns NvsArray {
        let base = held_subject(args, "mapKeys")?;
        let want = KeyArg::of(args[1], 1)?;
        ask(base.count().saturating_mul(size_of::<NvsStr>()), "mapKeys")?;
        let mut keys = Vec::with_capacity(base.count());
        let mut distinct: std::collections::HashSet<NvsStr> = std::collections::HashSet::new();
        let mut from = 0usize;
        while let Some(slot) = base.next_slot(from) {
            from = slot + 1;
            let value = base
                .value_at(slot)
                .expect("next_slot only names live entries");

            // The old key is built only for a callback that takes it.
            let named = call_with_key(ctx, args[1], want, Proven, value, || {
                base.slot_key(slot)
                    .expect("next_slot only names live entries")
            })?;
            // Copied into the new key before the release below ends the
            // bytes' owner — [`key_bytes`] borrows.
            let fresh = key_bytes(&named.get(), "mapKeys").map(|key| NvsStr::new(&key));
            drop(named);
            let fresh = fresh?;
            // A key named before shares the first copy, so a callback that
            // names one long key for every entry holds one copy of it.
            if let Some(first) = distinct.get(&fresh) {
                keys.push(first.clone());
            } else {
                room_in_set(&distinct, "mapKeys")?;
                distinct.insert(fresh.clone());
                keys.push(fresh);
            }
        }
        Ok(keys)
    } apply(keys, subject) {
        if subject.is_sole() && keys.len() == subject.count() {
            let mut subject = subject;
            // The length is the count, so only the memory limit gives the keys
            // back, and the request ends at that.
            let _ = subject.rekey(keys);
            return Value::array(subject);
        }
        let mut out = NvsArray::with_capacity(keys.len());
        let mut at = subject.next_slot(0);
        for key in keys {
            let Some(slot) = at else {
                break;
            };
            let value = subject
                .value_at(slot)
                .expect("next_slot only names live entries");
            #[expect(
                unsafe_code,
                reason = "the value is owned by the subject array, which \
                          outlives this call, so the copy stored here needs a \
                          reference of its own"
            )]
            let value = unsafe { OwnedValue::retained(value) };
            out.set(key, value.into_raw());
            at = subject.next_slot(slot + 1);
        }
        Value::array(out)
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Arr::groupBy(array<T> $a, callable $key): array<array<T>>` — the
    /// subject partitioned into buckets its callback names, replacing the
    /// `$out[$fn($v)][] = $v` loop PHP has no function for at all.
    ///
    /// [`nvs_core_arr_group_counts`] with the entries kept instead of counted, and
    /// it shares that member's two rules: the callback receives
    /// `($value, $key)`, and a bucket is named through [`key_bytes`] so `1`
    /// and `"1"` are one bucket. Buckets come out in **first-occurrence**
    /// order, which is `groupCounts`'s order and the only one that does not
    /// impose a sort nobody asked for.
    ///
    /// **A bucket keeps each entry's own key.** Every other member that puts
    /// entries side by side renumbers — `flatten`, `appendAll`, `values` — but
    /// each does so because two sources can hold the same key and there is no
    /// rule that keeps both
    /// (`rule:types/preserve-keys`). A partition has no such collision: each entry lands in exactly
    /// one bucket under the key it already had, so preserving it loses
    /// nothing and answers "which entries grouped here" as well as "what". A
    /// caller wanting lists writes `Core\Arr::values` over the buckets, which
    /// is the member for exactly that and is not recoverable the other way
    /// round. `map` and `filter` preserve keys for the same reason.
    ///
    /// Buckets are built in a `Vec` beside the result rather than mutated
    /// through it: `NvsArray::set` would hand back a *borrowed* bucket to
    /// mutate, and every write to it would have to reason about whether the
    /// result still holds the only reference. The `Vec` costs one pointer and
    /// one key copy per distinct bucket, for the length of the call, and its
    /// `Drop` is what frees a partial answer when a callback throws part-way
    /// through — the reason [`Extracted`] exists one member down.
    ///
    /// **It allocates per bucket, not per entry.** The bucket is looked up by
    /// the bytes the callback returned, borrowed, and its name and lookup key
    /// are copied only when the bucket is new. The entry's key is built only
    /// for a callback that declares a second parameter, and the bucket stores
    /// it in the form the subject has it, so a list renders no keys. Each new
    /// bucket asks the memory limit for all of that first.
    fn nvs_core_arr_group_by(ctx, args: [2])-> Value, owns NvsArray {
        let base = held_subject(args, "groupBy")?;
        let want = KeyArg::of(args[1], 1)?;
        let mut buckets: Vec<(NvsStr, NvsArray)> = Vec::new();
        let mut index_of: std::collections::HashMap<Vec<u8>, usize> =
            std::collections::HashMap::new();
        let mut from = 0usize;
        while let Some(slot) = base.next_slot(from) {
            from = slot + 1;
            let value = base
                .value_at(slot)
                .expect("next_slot only names live entries");

            let named = call_with_key(ctx, args[1], want, Proven, value, || {
                base.slot_key(slot)
                    .expect("next_slot only names live entries")
            })?;
            // Read before the release below — [`key_bytes`] borrows.
            let position = key_bytes(&named.get(), "groupBy").and_then(|bucket| {
                if let Some(&position) = index_of.get(&*bucket) {
                    return Ok(position);
                }
                room_in(&mut buckets,"groupBy")?;
                let grow = nvs_runtime::budget::table_growth(
                    index_of.len(),
                    index_of.capacity(),
                    size_of::<(Vec<u8>, usize)>(),
                );
                // The bucket's own array and its first entry are in the ask.
                let array = size_of::<nvs_runtime::ArrayHeader>() + 4 * size_of::<Value>();
                ask(
                    bucket.len().saturating_add(grow).saturating_add(array),
                    "groupBy",
                )?;
                let position = buckets.len();
                index_of.insert(bucket.to_vec(), position);
                buckets.push((NvsStr::new(&bucket), NvsArray::new()));
                Ok(position)
            });
            drop(named);
            let position = position?;

            #[expect(
                unsafe_code,
                reason = "the value is owned by the subject array, which \
                          outlives this call, so the copy stored here needs a \
                          reference of its own"
            )]
            let value = unsafe { OwnedValue::retained(value) };
            let key = base
                .slot_key(slot)
                .expect("next_slot only names live entries");
            store_at(&mut buckets[position].1, key, value.into_raw());
        }

        let mut out = NvsArray::with_capacity(buckets.len());
        for (name, bucket) in buckets {
            out.set(name, Value::array(bucket));
        }
        Ok(Value::array(out))
    } apply(result, _subject) {
        result
    }
}

/// The `{ preserveKeys?: bool }` option's value — [`PRESERVE_KEYS`] read back on
/// the runtime side.
///
/// The bag is flattened into one ordinary argument by
/// `nvs_ir::lower::lower_call_args`, so the slot is always present and a wrong
/// tag there means the checker let a call through it should have refused;
/// that is a contained `FATAL`, exactly as for a mistyped positional.
fn preserve_keys(value: &Value, member: &str) -> Result<bool, Fault> {
    value.as_bool().ok_or_else(|| {
        Fault::fatal(format!(
            "Core\\Arr::{member} expected {:?} for `preserveKeys`, got tag {}",
            Tag::Bool,
            value.tag_byte()
        ))
    })
}

/// Asks the request's memory limit for `bytes` in front of a vector or a table
/// that `Core\Arr::{member}` keeps beside its result. An array and a string ask
/// for themselves as they grow, and a Rust collection never does.
///
/// # Errors
///
/// [`nvs_runtime::affordable`]'s, a `FATAL` past the limit. The member then
/// allocates nothing more.
fn ask(bytes: usize, member: &str) -> Result<(), Fault> {
    if bytes == 0 || nvs_runtime::budget::affords(bytes) {
        return Ok(());
    }
    nvs_runtime::affordable(Some(bytes), &format!("Core\\Arr::{member}")).map(|_| ())
}

/// Room for the next push onto `items`: nothing while there is some, and
/// otherwise [`ask`] for the whole new block, which is then made at once. A
/// callback that runs before the push may return a long text, and that text
/// would use the room that was only asked for.
fn room_in<T>(items: &mut Vec<T>, member: &str) -> Result<(), Fault> {
    if items.len() < items.capacity() {
        return Ok(());
    }
    let slots = items.capacity().saturating_mul(2).max(4);
    ask(slots.saturating_mul(size_of::<T>()), member)?;
    items.reserve_exact(slots - items.len());
    Ok(())
}

/// [`ask`] for the next insert into `set`, for the table alone.
fn room_in_set<T>(set: &std::collections::HashSet<T>, member: &str) -> Result<(), Fault> {
    ask(
        nvs_runtime::budget::table_growth(set.len(), set.capacity(), size_of::<T>()),
        member,
    )
}

/// One `int` argument's value, as a contained `FATAL` if the tag is wrong —
/// the same "the checker let a call through it should have refused" failure
/// [`crate::str::text`] reports for a `string` position.
fn integer(value: &Value, member: &str, position: &str) -> Result<i64, Fault> {
    value.as_int().ok_or_else(|| {
        Fault::fatal(format!(
            "Core\\Arr::{member} expected {:?} for {position}, got tag {}",
            Tag::Int,
            value.tag_byte()
        ))
    })
}

/// One `int|uint|string` key argument, normalized to the bytes an array actually
/// stores it under.
///
/// `rule:types/arrays` makes every stored key a `string`, and `nvs-ir` already
/// normalizes an `int` subscript to its decimal spelling on the way in
/// (`Lowering::lower_array_key`). A `Core` member reached through the helper
/// convention gets the argument *un*-normalized, because the tag is written
/// from the argument's own representation — so this is where the same
/// normalization happens for that path. Both spellings therefore find the same
/// entry, which is what makes `hasKey($a, 5)` and `$a["5"]` agree.
///
/// Nothing is allocated: a string's bytes are borrowed from the value, and an
/// integer is rendered into a buffer on the stack. **The borrow holds no
/// reference of its own**, and the compiler cannot see that, because
/// releasing a [`Value`] does not end its borrow. A caller that releases the
/// value while it still needs the key copies the bytes out first, as
/// `mapKeys`, `groupBy` and `groupCounts` do with a callback's result.
fn key_bytes<'a>(value: &'a Value, member: &str) -> Result<KeyBytes<'a>, Fault> {
    if let Some(bytes) = value.as_str_bytes() {
        return Ok(KeyBytes::Borrowed(bytes));
    }
    if let Some(int) = value.as_int() {
        return Ok(KeyBytes::rendered(int));
    }
    if let Some(uint) = value.as_uint() {
        return Ok(KeyBytes::rendered(uint));
    }
    Err(Fault::fatal(format!(
        "Core\\Arr::{member} expected an `int|uint|string` key, got a `{}`",
        value.tag().map_or("value", nvs_runtime::Tag::describe)
    )))
}

/// The bytes [`key_bytes`] gives: a string argument's own, or an integer's
/// decimal on the stack. Twenty digits fit both `i64::MIN` and `u64::MAX`.
enum KeyBytes<'a> {
    Borrowed(&'a [u8]),
    Rendered { digits: [u8; 20], len: usize },
}

impl KeyBytes<'_> {
    /// `number`'s decimal, written into the buffer with no allocation.
    fn rendered(number: impl std::fmt::Display) -> Self {
        use std::io::Write as _;
        let mut digits = [0u8; 20];
        let mut rest = &mut digits[..];
        write!(rest, "{number}").expect("twenty bytes fit any 64-bit integer");
        let len = 20 - rest.len();
        Self::Rendered { digits, len }
    }
}

impl std::ops::Deref for KeyBytes<'_> {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        match self {
            Self::Borrowed(bytes) => bytes,
            Self::Rendered { digits, len } => &digits[..*len],
        }
    }
}

/// A borrowed `NvsArray` handle over an argument's pointer, for the members
/// that want the safe handle API rather than the raw primitives.
///
/// `pub(crate)` because borrowing an array argument is not a `Core\Arr`
/// question: [`crate::regex`]'s `Match` reads the group array it was built
/// with through exactly this handle, under exactly this reasoning.
///
/// Deliberately never dropped: a helper's arguments are *borrowed* (see
/// [`crate`]'s own docs), so the reference this handle wraps belongs to the
/// caller and releasing it here would be a double free. Wrapping in
/// `ManuallyDrop` rather than retaining first keeps the borrow free — there is
/// no refcount traffic at all.
///
/// `array` is the `array_ptr()` of a [`Value`] and never a pointer from
/// elsewhere, so [`Value`]'s *Ownership* section covers it: somebody has a
/// reference to the array for as long as the handle is read. A caller that
/// runs program code while it reads the handle takes a reference first, as
/// [`Held`] does.
pub(crate) fn borrowed(array: *mut nvs_runtime::ArrayHeader) -> std::mem::ManuallyDrop<NvsArray> {
    #[expect(
        unsafe_code,
        reason = "the pointer is the `array_ptr()` of a value that somebody has a \
                  reference to while the handle is read, as `Value`'s Ownership \
                  section promises, and the handle never drops, so it releases \
                  nothing"
    )]
    std::mem::ManuallyDrop::new(unsafe { NvsArray::from_raw(array) })
}

/// An array argument this frame holds one reference to until it is dropped —
/// the handle every member that calls back into Novis code walks, per this
/// module's § *A member that calls back holds what it walks*.
struct Held {
    /// The reference this frame took, released when the handle drops.
    _value: OwnedValue,
    array: std::mem::ManuallyDrop<NvsArray>,
}

impl Held {
    /// Retains `value`, whose array `array` is a [`borrowed`] handle over.
    fn new(value: Value, array: std::mem::ManuallyDrop<NvsArray>) -> Self {
        #[expect(
            unsafe_code,
            reason = "a Tag::Array argument owns a reference to a live \
                      allocation, so taking a second one is sound, and the \
                      handle's drop gives it back"
        )]
        let value = unsafe { OwnedValue::retained(value) };
        Self {
            _value: value,
            array,
        }
    }
}

impl std::ops::Deref for Held {
    type Target = NvsArray;

    fn deref(&self) -> &NvsArray {
        &self.array
    }
}

/// [`subject`], held for the length of a walk that calls back — see [`Held`].
fn held_subject(args: &[Value], member: &str) -> Result<Held, Fault> {
    let array = subject(args, member)?;
    Ok(Held::new(args[0], array))
}

/// Stores `value` under the key a subject entry already had, taking over its
/// reference — the key-preserving half of [`nvs_core_arr_map`] and
/// [`nvs_core_arr_filter`].
///
/// A [`SlotKey::Index`] goes through [`NvsArray::set_index`], which writes at
/// an existing position or the next one with no decimal rendered at all, so
/// mapping a list allocates no keys — and a `filter` that skips an entry still
/// preserves the keys it kept, because the gap is exactly what degrades the
/// result to the hash form and renders them there.
pub(crate) fn store_at(out: &mut NvsArray, key: SlotKey, value: Value) {
    match key {
        SlotKey::Index(index) => out.set_index(index, value),
        SlotKey::Str(key) => out.set(key, value),
    }
}

/// Appends `times` copies of a borrowed `value` to a result being built.
///
/// The value belongs to the calling frame's argument, which outlives the call,
/// so every copy stored takes a reference of its own — the same rule
/// [`copy_entry`] applies to an entry, over a value that is repeated rather
/// than walked. `times` is a `u64` because it comes from a `uint` argument and
/// the loop is what turns it into allocations.
///
/// **Two checks, and they answer different questions** — `Core\Str`'s
/// `built_fallibly` and `Core\Bytes`' `reserved` run the same pair for the same
/// reason. `nvs_runtime::affordable` is the policy seam every count-shaped
/// argument passes through and refuses only a size past `isize::MAX`; every
/// count below it that the machine cannot serve used to reach an infallible
/// `Vec::push` inside [`NvsArray`] and abort, which takes the process and every
/// in-flight request with it for a refusal a caller may well want to handle.
/// [`NvsArray::try_reserve`] asks the allocator instead, and because `out` is a
/// list here — all three callers append into a fresh array — the reservation is
/// the whole of what the loop below allocates.
///
/// `member` is the qualified name, because both sentences carry it and a
/// padding member reaching here must not report `Core\Arr::fill`.
fn append_copies(out: &mut NvsArray, value: Value, times: u64, member: &str) -> Result<(), Fault> {
    let entries = usize::try_from(times)
        .ok()
        .and_then(|count| count.checked_mul(std::mem::size_of::<Value>()));
    // The byte size `affordable` accepted, back over the size of one entry —
    // exactly, because that is how it was formed.
    let count = nvs_runtime::affordable(entries, member)? / std::mem::size_of::<Value>();
    if !out.try_reserve(count) {
        return Err(Fault::thrown(format!(
            "{member}: the result is larger than any array this process could hold"
        )));
    }
    for _ in 0..times {
        append_borrowed(out, value);
    }
    Ok(())
}

/// Appends one borrowed value to a result being built, under the next
/// integer key.
///
/// The value belongs to an argument of the calling frame, which outlives the
/// call, so the copy stored takes a reference of its own — [`copy_entry`]'s
/// rule without the key half. Shared by [`append_copies`], which is this
/// repeated, and by the two members whose variadic tail is a run of loose
/// values rather than of arrays.
fn append_borrowed(out: &mut NvsArray, value: Value) {
    #[expect(
        unsafe_code,
        reason = "the value is live for this call: it is an argument, an entry \
                  of an array that an argument contains, or an entry of the \
                  subject that an owning member's `apply` has. The copy stored \
                  here takes a reference of its own"
    )]
    let value = unsafe { OwnedValue::retained(value) };
    out.append(value.into_raw());
}

/// [`append_borrowed`] for a result that may already hold `i64::MAX` as a key,
/// refusing there instead of panicking.
///
/// [`NvsArray::append`] asserts that the next integer key is free, which holds
/// for every result built from index 0 by the call itself and **not** for
/// [`nvs_core_arr_append`]'s, which starts as a copy of the subject and
/// therefore inherits whatever keys the program put there. The refusal is the
/// one `$a[] = $v` already reports from `nvs_runtime`'s `nvs_array_append`,
/// message included, so the statement and the member answer the same program
/// the same way.
///
/// It asks the memory limit for the growth first, because
/// `NvsArray::try_append` does not. A refusal is the member's `FATAL`.
fn append_borrowed_or_refuse(out: &mut NvsArray, value: Value, member: &str) -> Result<(), Fault> {
    if !out.affords_write() {
        return Err(Fault::fatal(format!(
            "Core\\Arr::{member}: the result is larger than the request's memory limit allows"
        )));
    }
    #[expect(
        unsafe_code,
        reason = "the value is owned by the caller's argument, which \
                  outlives this call, so the copy stored here needs a \
                  reference of its own — and a refusal hands that \
                  reference straight back, so it is released again"
    )]
    let value = unsafe { OwnedValue::retained(value) };
    out.try_append(value.into_raw()).map_err(|refused| {
        #[expect(
            unsafe_code,
            reason = "the refusal handed back the reference retained above, \
                      which nothing else holds"
        )]
        let refused = unsafe { OwnedValue::from_raw(refused) };
        drop(refused);
        Fault::thrown_as(
            ThrownClass::Logic,
            "Cannot add element to the array as the next element is already occupied",
        )
    })
}

/// Appends every value of a borrowed subject to a result being built, under
/// fresh `0, 1, …` keys — [`nvs_core_arr_values`]'s walk, shared by the two
/// padding members because each one wraps it in padding on a different side,
/// and by [`nvs_core_arr_append_all`], which is that walk over every argument
/// in turn and nothing else.
///
/// **A refused write stops the caller.** The request's memory ceiling refuses
/// a growth of `out` and records the breach, and this returns an error at the
/// start of the next call. So `flatten` over many references to one long row
/// walks that row once after the refusal, and not once per reference. What it
/// spends: one thread-local read per call.
fn append_values(subject: &NvsArray, out: &mut NvsArray) -> Result<(), Fault> {
    if nvs_runtime::budget::refused() {
        return Err(over_memory());
    }
    let mut from = 0usize;
    while let Some(slot) = subject.next_slot(from) {
        let value = subject
            .value_at(slot)
            .expect("next_slot only names live entries");
        #[expect(
            unsafe_code,
            reason = "the entry is owned by the subject array, which outlives \
                      this call, so the copy stored here needs a reference of \
                      its own"
        )]
        let value = unsafe { OwnedValue::retained(value) };
        out.append(value.into_raw());
        from = slot + 1;
    }
    Ok(())
}

/// The error a walk returns once the request's memory ceiling refused it. The
/// breach is already recorded, so the `FATAL` that ends the request names the
/// ceiling and not this text.
fn over_memory() -> Fault {
    // no case can reach this: no program reads this text, for the reason above.
    // `flatten_deep_stops_at_the_memory_limit_over_many_rows` asserts it instead.
    Fault::thrown("Core\\Arr: the result does not fit in the request's memory limit")
}

/// Copies the entry at `slot` — key and value both — from a borrowed subject
/// into a result being built, under its own key.
///
/// The value belongs to the subject array, which outlives the call, so the
/// copy stored in the result takes a reference of its own; the key does not,
/// because [`NvsArray::slot_key`] already hands back either a position or a
/// fresh reference to the one the subject holds. That asymmetry is the single
/// thing a key-and-value copy has to get right, so it lives here once rather
/// than in each member that walks entries through unchanged.
///
/// **The key travels as a [`SlotKey`] and is never rendered.** A packed
/// subject's key *is* its position, so rendering the decimal here would
/// allocate a string per entry that [`store_at`]'s `set_index` has no use for
/// — and the result lands at the same key either way, because that is what
/// `set_index` writes at. The `$key` a **callback** receives is the other
/// question and takes the other answer, which the section above states.
fn copy_entry(subject: &NvsArray, slot: usize, out: &mut NvsArray) {
    let key = subject
        .slot_key(slot)
        .expect("next_slot only names live entries");
    let value = subject
        .value_at(slot)
        .expect("next_slot only names live entries");
    #[expect(
        unsafe_code,
        reason = "the entry is owned by the subject array, which outlives this \
                  call, so the copy stored here needs a reference of its own"
    )]
    let value = unsafe { OwnedValue::retained(value) };
    store_at(out, key, value.into_raw());
}

nvs_runtime::nvs_helper! {
    /// `Core\Arr::hasKey(array<T> $a, int|uint|string $key): bool` — replacing
    /// PHP's `array_key_exists` **and** `isset($a[$k])`, which differ in PHP
    /// only over a stored `null` and therefore cannot both survive `rule:core-api/shape-rules`
    /// R20.
    ///
    /// The first member with a **union** parameter. It needs no IR
    /// representation for one: the helper's argument slot is a tagged
    /// `nvs_runtime::Value` written from the argument's own type, so
    /// [`key_bytes`] decodes by tag. `nvs_ir::lower::ArgSig::helper` owns why
    /// that is a property of the helper convention rather than of this member.
    fn nvs_core_arr_has_key(_ctx, args: [2]) {
        // Unreachable from source: an `array<T>` parameter, refused at the
        // checker — [`nvs_core_arr_count`]'s guard states the judgement.
        let array = args[0].array_ptr().ok_or_else(|| {
            Fault::fatal(format!(
                "Core\\Arr::hasKey expected {:?}, got tag {}",
                Tag::Array,
                args[0].tag_byte()
            ))
        })?;
        let key = key_bytes(&args[1], "hasKey")?;
        Ok(Value::bool(borrowed(array).has_key(&key)))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Arr::isList(array<T> $a): bool` — whether the keys are exactly
    /// `0, 1, …, n-1` in that order, replacing PHP's `array_is_list`. An empty
    /// array is a list, as it is in PHP.
    ///
    /// `rule:types/arrays` stores every key as a `string`, so "is this an integer key"
    /// is a question about the *bytes*: the key must be the index's decimal
    /// spelling exactly, which rules out `"01"` and `"+1"` the way PHP's
    /// canonical-integer-key normalization already would. Those bytes are
    /// compared against a spelling rendered on the stack, so the member is O(n)
    /// and allocates nothing at all — `benches/members/core/Arr/isList.nvs`
    /// declares the zero and is what would catch it coming back.
    fn nvs_core_arr_is_list(_ctx, args: [1]) {
        // Unreachable from source: an `array<T>` parameter, refused at the
        // checker — [`nvs_core_arr_count`]'s guard states the judgement.
        let array = args[0].array_ptr().ok_or_else(|| {
            Fault::fatal(format!(
                "Core\\Arr::isList expected {:?}, got tag {}",
                Tag::Array,
                args[0].tag_byte()
            ))
        })?;
        Ok(Value::bool(is_list(&borrowed(array))))
    }
}

/// `rule:types/arrays`'s `"0" … "n−1"` test, over a borrowed array.
///
/// Lifted out of [`nvs_core_arr_is_list`] rather than left inline because
/// `rule:types/array-combination` states `overlayDeep`'s recursion rule in terms of it — two sides of a
/// key merge only where both hold an array and **neither is a list** — so the
/// member and the rule now read the same predicate rather than two spellings
/// of it. `Core\Test::request` reads it too, for its positional `captures`.
pub(crate) fn is_list(subject: &NvsArray) -> bool {
    let mut from = 0usize;
    let mut index = 0usize;
    while let Some(slot) = subject.next_slot(from) {
        // `slot_key` rather than `key_at`: a packed array *is* its positions,
        // and asking for them as strings rendered one `NvsStr` per entry for a
        // comparison that never needed the bytes.
        let carries_its_index = match subject
            .slot_key(slot)
            .expect("next_slot only names live entries")
        {
            SlotKey::Index(position) => usize::try_from(position).is_ok_and(|at| at == index),
            SlotKey::Str(key) => is_index_spelling(key.as_bytes(), index),
        };
        if !carries_its_index {
            return false;
        }
        from = slot + 1;
        index += 1;
    }
    true
}

/// Whether `key` is `index`'s decimal spelling exactly, rendered on the stack.
///
/// The comparison [`is_list`] makes per entry, written this way so the walk
/// holds no buffer: twenty digits is every `usize`, and a key of any other
/// length loses on the slice comparison before a digit is read. Length is what
/// rules out `"01"`, and the digits are what rule out `"+1"` and `" 1"`.
fn is_index_spelling(key: &[u8], index: usize) -> bool {
    let mut digits = [0u8; 20];
    let mut written = digits.len();
    let mut rest = index;
    loop {
        written -= 1;
        digits[written] = b'0' + u8::try_from(rest % 10).expect("a decimal digit is below ten");
        rest /= 10;
        if rest == 0 {
            break;
        }
    }
    key == &digits[written..]
}

nvs_runtime::nvs_helper! {
    /// `Core\Arr::keys(array<T> $a): array<string>` — every key in insertion
    /// order under fresh `0, 1, …` keys of its own, replacing PHP's
    /// `array_keys`.
    ///
    /// **`array<string>`, never `array<int|string>`.** `rule:types/arrays` stores
    /// every key as a `string`, so a key that *looks* like an integer is one
    /// only in its spelling — `Core\Arr::keys(["10" => "x"])` yields `["10"]`,
    /// and PHP's `array_keys` yielding an `int` there is the key-type-dependent
    /// behaviour `rule:types/array-combination` removes. A caller who wants the number writes
    /// `$k as int`, which is the same thing a `foreach` key binding already
    /// does.
    ///
    /// PHP's `array_keys($a, $search)` search form is not reproduced: that is
    /// `Core\Arr::keyOf` for one and a `filter` for many, and folding two
    /// unrelated questions into one name is what `rule:core-api/shape-rules` R20 refuses.
    fn nvs_core_arr_keys(_ctx, args: [1])-> Value, owns NvsArray {
        // Unreachable from source: an `array<T>` parameter, refused at the
        // checker — [`nvs_core_arr_count`]'s guard states the judgement.
        let array = args[0].array_ptr().ok_or_else(|| {
            Fault::fatal(format!(
                "Core\\Arr::keys expected {:?}, got tag {}",
                Tag::Array,
                args[0].tag_byte()
            ))
        })?;
        let subject = borrowed(array);

        let mut out = NvsArray::with_capacity(subject.count());
        let mut from = 0usize;
        while let Some(slot) = subject.next_slot(from) {
            let key = subject
                .key_at(slot)
                .expect("next_slot only names live entries");
            // `key_at` hands back a fresh reference, which `append` takes over.
            #[expect(clippy::disallowed_methods, reason = "an array key is a `string`")]
            out.append(Value::str(key));
            from = slot + 1;
        }
        Ok(Value::array(out))
    } apply(result, _subject) {
        result
    }
}

/// The entry positions an `int $offset` and a `?int $length` name over an
/// array of `count` entries, under `rule:core-api/shape-rules` R8's sign rule.
///
/// Deliberately `crate::str::window`'s rule, one unit up: an array counts in
/// *entries* where a string counts in characters, and nothing else differs.
///
/// * A **negative offset** counts back from the last entry, and one reaching
///   past the first clamps to it.
/// * A **negative length** stops that many entries short of the end.
/// * A **null length** runs to the end. That is the type saying what a
///   sentinel would otherwise have to (`rule:core-api/shape-rules` R5), and [`Const::Null`] is
///   what a call site materializes for a `slice` that omits it.
/// * The end never precedes the start, so a window that closes before it
///   opens is empty rather than reversed.
///
/// The positions are *ordinal*, not keys: entry 0 is whichever entry the walk
/// meets first. An ordered hash has no other reading, and it is what makes
/// `slice` answer the same entries whatever the keys happen to be — the
/// key-type independence
/// `rule:types/array-combination`
/// asks of every `Core\Arr` member, here reaching the *positions* rather than the
/// result's keys.
fn window(
    count: usize,
    offset: &Value,
    length: &Value,
    member: &str,
) -> Result<(usize, usize), Fault> {
    let offset = integer(offset, member, "the offset")?;
    let total = i64::try_from(count).unwrap_or(i64::MAX);

    let start = if offset < 0 {
        usize::try_from(total.saturating_add(offset)).unwrap_or(0)
    } else {
        usize::try_from(offset).unwrap_or(usize::MAX)
    }
    .min(count);

    let end = match length.tag() {
        Some(Tag::Null) => count,
        _ => {
            let length = integer(length, member, "the length")?;
            if length < 0 {
                usize::try_from(total.saturating_add(length)).unwrap_or(0)
            } else {
                usize::try_from(length)
                    .unwrap_or(usize::MAX)
                    .saturating_add(start)
            }
            .min(count)
        }
    };

    Ok((start, end.max(start)))
}

/// Writes the entry at `slot` into `out`, keeping its key or renumbering it —
/// the one line `slice` and `chunk` differ by, and the only thing their
/// `{ preserveKeys?: bool }` option changes.
fn carry_entry(subject: &NvsArray, slot: usize, out: &mut NvsArray, preserve: bool) {
    if preserve {
        copy_entry(subject, slot, out);
    } else {
        let value = subject
            .value_at(slot)
            .expect("next_slot only names live entries");
        append_borrowed(out, value);
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Arr::slice(array<T> $a, int $offset, ?int $length = null, { preserveKeys?: bool }): array<T>`
    /// — the entries in one window, replacing PHP's `array_slice`.
    ///
    /// [`window`] owns what each sign means, and [`PRESERVE_KEYS`] owns what
    /// the option's `false` default does: every key discarded and the result
    /// renumbered from `"0"`, rather than `array_slice`'s
    /// renumber-the-integers-keep-the-strings. That is the divergence to know
    /// about, and it is `rule:types/preserve-keys`'s rule rather than this member's opinion.
    ///
    /// An `args: [4]` helper for a three-parameter signature: the option bag
    /// flattens into one ordinary argument, as [`nvs_core_arr_range`]'s docs
    /// spell out.
    ///
    /// A sole subject keeps its window in place and releases the rest, at
    /// O(1) for each entry released. A shared one builds the window alone:
    /// [`NvsArray::slot_of_position`] finds its start, so a slice of two
    /// entries touches two, which is what makes this the member a paging loop
    /// calls. A window that keeps its keys keeps the subject's append
    /// counter, unless it is the front of a list ([`kept_counter`]).
    fn nvs_core_arr_slice(_ctx, args: [4])-> (usize, usize, bool), owns NvsArray {
        let base = subject(args, "slice")?;
        let preserve = preserve_keys(&args[3], "slice")?;
        let (start, end) = window(base.count(), &args[1], &args[2], "slice")?;
        Ok((start, end, preserve))
    } apply(plan, subject) {
        let (start, end, preserve) = plan;
        if subject.is_sole() {
            let mut subject = subject;
            subject.keep_window(start, end, !preserve);
            return Value::array(subject);
        }
        let mut out = NvsArray::with_capacity(end.saturating_sub(start));
        let mut at = if start < end { subject.slot_of_position(start) } else { None };
        for _ in start..end {
            let Some(slot) = at else {
                break;
            };
            carry_entry(&subject, slot, &mut out, preserve);
            at = subject.next_slot(slot + 1);
        }
        if preserve {
            kept_counter(&mut out, &subject, start == 0);
        }
        Value::array(out)
    }
}

/// Gives an array built from some of `subject`'s entries, under their own
/// keys, the append counter `subject` cut in place would have: the subject's
/// own, unless the subject is a list cut only at its end, which stays a list
/// whose counter is its length. So a member's result appends at the same key
/// whether its subject was shared or sole. O(1).
fn kept_counter(out: &mut NvsArray, subject: &NvsArray, front_kept: bool) {
    if !(front_kept && subject.is_packed_list()) {
        out.keep_append_index_of(subject);
    }
}

/// Keeps the entry at position `i` where `mask[i]` is `true`, under its own
/// key. This is the `apply` of `filter`, `withoutNull`, `unique`, `difference` and
/// `intersection`, whose `check` decides the mask before anything changes.
///
/// A sole subject keeps its entries in its own storage and releases the rest,
/// in O(n). A shared one builds the kept entries alone. The result keeps the
/// subject's append counter, unless it is a list cut only at its end
/// ([`kept_counter`]). **What it spends:** the mask, one byte per entry for
/// the length of the call.
fn keep_masked(mask: &[bool], subject: NvsArray) -> Value {
    let mut subject = subject;
    if subject.is_sole() && subject.keep_by_mask(mask, false) {
        return Value::array(subject);
    }
    let kept = mask.iter().filter(|keep| **keep).count();
    let mut out = NvsArray::with_capacity(kept);
    let mut at = subject.next_slot(0);
    for keep in mask {
        let Some(slot) = at else {
            break;
        };
        if *keep {
            copy_entry(&subject, slot, &mut out);
        }
        at = subject.next_slot(slot + 1);
    }
    let only_the_end = mask.iter().skip_while(|keep| **keep).all(|keep| !*keep);
    kept_counter(&mut out, &subject, only_the_end);
    Value::array(out)
}

/// Values an owning member's `check` passes to its `apply`, each with a
/// reference of its own. A value `apply` does not store is released when
/// this is dropped.
#[derive(Debug)]
pub struct Retained(Vec<Value>);

impl Retained {
    /// The trailing values of a variadic member, each retained.
    fn trailing(tail: &Value, member: &str) -> Result<Self, Fault> {
        let mut values = Vec::new();
        for_each_trailing(tail, member, |value| {
            room_in(&mut values, member)?;
            values.push(value);
            Ok(())
        })?;
        for value in &mut values {
            #[expect(
                unsafe_code,
                reason = "each value belongs to the tail array, which outlives \
                          the call, and the copy kept here needs a reference of \
                          its own"
            )]
            let owned = unsafe { OwnedValue::retained(*value) };
            *value = owned.into_raw();
        }
        Ok(Self(values))
    }

    /// Every value of `array` in order, each retained.
    fn values_of(array: &NvsArray, member: &str) -> Result<Self, Fault> {
        ask(array.count().saturating_mul(size_of::<Value>()), member)?;
        let mut values = Vec::with_capacity(array.count());
        let mut at = array.next_slot(0);
        while let Some(slot) = at {
            let value = array
                .value_at(slot)
                .expect("next_slot only names live entries");
            #[expect(
                unsafe_code,
                reason = "the value belongs to an argument array, which \
                          outlives the call, and the copy kept here needs a \
                          reference of its own"
            )]
            let value = unsafe { OwnedValue::retained(value) };
            values.push(value.into_raw());
            at = array.next_slot(slot + 1);
        }
        Ok(Self(values))
    }

    /// The layers of a combining member's variadic tail, each checked to be
    /// an array and retained. A layer that is the subject itself makes the
    /// subject shared, so `apply` never writes into a layer it reads.
    fn layers(tail: &Value, member: &str) -> Result<Self, Fault> {
        for_each_layer(tail, member, |_| Ok(()))?;
        Self::trailing(tail, member)
    }

    /// Calls `each` with every retained value as an array. Only for
    /// [`Self::layers`], whose values are all arrays.
    fn each_layer(&self, mut each: impl FnMut(&NvsArray)) {
        for value in &self.0 {
            let layer = value
                .array_ptr()
                .expect("Retained::layers keeps arrays only");
            each(&borrowed(layer));
        }
    }

    /// Takes the values out, with their references.
    fn take(mut self) -> Vec<Value> {
        std::mem::take(&mut self.0)
    }
}

impl Drop for Retained {
    fn drop(&mut self) {
        release_all(std::mem::take(&mut self.0));
    }
}

/// Releases one reference of each value.
fn release_all(values: Vec<Value>) {
    for value in values {
        #[expect(
            unsafe_code,
            reason = "the caller passes references it owns and stores nowhere"
        )]
        let value = unsafe { OwnedValue::from_raw(value) };
        drop(value);
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Arr::replaceRange(array<T> $a, int $offset, ?int $length, array<T> $replacement = []): array<T>`
    /// — one window's entries substituted, replacing PHP's `array_splice` in
    /// its returning form (`rule:core-api/shape-rules` R3 makes every member pure, so the
    /// by-reference half is not reproduced).
    ///
    /// This is [`nvs_core_arr_slice`]'s window with the entries *replaced*
    /// rather than returned, and it reads its two positional arguments through
    /// the same [`window`] — so `replaceRange($a, $o, $n)` removes exactly what
    /// `slice($a, $o, $n)` answers, for every sign of every argument.
    /// `crate::str`'s pair of the same two names already holds that property
    /// one unit down, in characters rather than entries.
    ///
    /// **The result renumbers**, subject and replacement alike: a list from
    /// `"0"`, never a mix of kept and fresh keys. That is `slice`'s own
    /// default answer and
    /// `rule:types/preserve-keys`'s rule rather than this member's opinion — `array_splice`'s
    /// "renumber the integers, keep the strings" is exactly the key-type
    /// dependence that rule refuses. There is no `{ preserveKeys?: bool }`
    /// option, and not only because the published signature declares none: the entries
    /// either side of the window and the ones spliced into it cannot all keep
    /// a key without colliding, so the option would have no honest meaning.
    ///
    /// An empty window is an **insertion** at that position — how a `$length`
    /// of `0`, or a negative one reaching back past the offset, reads — and an
    /// offset at the end appends. An omitted `$replacement` makes the member a
    /// removal; `registry::Const::EmptyArray` is the constant that call site
    /// materializes, and its docs own what the omission costs.
    ///
    /// A sole subject has the window replaced in its own storage
    /// ([`NvsArray::replace_window`]): the entries before the window do not
    /// move, and a window at the front moves none. A shared one is built in
    /// three walks: the head, the replacement, then the tail.
    fn nvs_core_arr_replace_range(_ctx, args: [4])-> (usize, usize, Retained), owns NvsArray {
        let base = subject(args, "replaceRange")?;
        let replacement = array_at(&args[3], "replaceRange", "the replacement")?;
        let (start, end) = window(base.count(), &args[1], &args[2], "replaceRange")?;
        Ok((
            start,
            end,
            Retained::values_of(&replacement, "replaceRange")?,
        ))
    } apply(plan, subject) {
        let (start, end, values) = plan;
        let values = values.take();
        if subject.is_sole() {
            let mut subject = subject;
            // A refusal is the request's memory limit, already recorded. The
            // values are released and the subject is unchanged.
            if let Err(refused) = subject.replace_window(start, end, values) {
                release_all(refused);
            }
            return Value::array(subject);
        }
        let mut out = NvsArray::with_capacity(
            subject.count().saturating_sub(end - start).saturating_add(values.len()),
        );
        let mut at = subject.next_slot(0);
        let mut position = 0usize;
        while let Some(slot) = at {
            if position == start {
                break;
            }
            carry_entry(&subject, slot, &mut out, false);
            at = subject.next_slot(slot + 1);
            position += 1;
        }
        for value in values {
            out.append(value);
        }
        at = subject.slot_of_position(end);
        while let Some(slot) = at {
            carry_entry(&subject, slot, &mut out, false);
            at = subject.next_slot(slot + 1);
        }
        Value::array(out)
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Arr::chunk(array<T> $a, uint $size, { preserveKeys?: bool }): array<array<T>>`
    /// — the entries in runs of `$size`, replacing PHP's `array_chunk`.
    ///
    /// The last run is short when the count does not divide, and an empty
    /// subject yields no runs at all rather than one empty one. Both are PHP's
    /// answers.
    ///
    /// **A `$size` of zero throws**, for [`nvs_core_arr_range`]'s reason and
    /// with the class that member's docs say the tree still owes: there is no
    /// run length that would terminate, so silently answering an empty array
    /// would turn a caller's arithmetic bug into a loop that does nothing.
    /// `$size` is a `uint`, so a negative one is a diagnostic rather than a
    /// throw — PHP's `ValueError` covers both.
    ///
    /// [`PRESERVE_KEYS`] governs the *inner* arrays' keys; the outer one is
    /// always a list, since a run has no key of its own to keep. That is the
    /// same question [`nvs_core_arr_slice`] answers and it is answered the
    /// same way, which is why the two share [`carry_entry`].
    fn nvs_core_arr_chunk(_ctx, args: [3])-> Value, owns NvsArray {
        let base = subject(args, "chunk")?;
        // Unreachable from source: parameter 1 is `CoreTy::Uint` in `CLASS`
        // above, so anything else is `E0401: expected 'uint', found …` at the
        // checker — probed with a `mixed` binding and with the literal `-1`,
        // which is the near miss worth checking here because a size a caller
        // computed wrong is how a negative one would arrive, and it is
        // `expected 'uint', found 'int'` rather than the `size == 0` throw
        // below. `nvs_core_arr_count` states the general form.
        let size = args[1].as_uint().ok_or_else(|| {
            Fault::fatal(format!(
                "Core\\Arr::chunk expected {:?} for `size`, got tag {}",
                Tag::Uint,
                args[1].tag_byte()
            ))
        })?;
        let preserve = preserve_keys(&args[2], "chunk")?;
        if size == 0 {
            return Err(Fault::thrown(
                "Core\\Arr::chunk(): the `size` argument must be greater than 0, got 0",
            ));
        }

        let mut out = NvsArray::new();
        let mut run = NvsArray::new();
        let mut held = 0u64;
        let mut from = 0usize;
        while let Some(slot) = base.next_slot(from) {
            from = slot + 1;
            carry_entry(&base, slot, &mut run, preserve);
            held += 1;
            if held == size {
                out.append(Value::array(std::mem::replace(&mut run, NvsArray::new())));
                held = 0;
            }
        }
        if held > 0 {
            out.append(Value::array(run));
        }
        Ok(Value::array(out))
    } apply(result, _subject) {
        result
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Arr::append(array<T> $a, T ...$values): array<T>` — the subject
    /// with every trailing value after its last entry, replacing PHP's
    /// `array_push` and giving `$a[] = $v` a form that is an expression.
    ///
    /// **Every key of the subject is kept**, and each added value lands under
    /// the next free integer key. That is what `$a[] = $v` does, and is the
    /// whole reason this member can claim to replace it. The result keeps the
    /// subject's append counter, as every member whose result keeps the
    /// subject's keys does, so the member and the statement append at the
    /// same key: after `unset($a["9"])` both land on 10, which is PHP's rule
    /// for `$a[] = $v`.
    /// `tests/conformance/core/arr-append-keeps-the-counter-a-removed-key-left.nvst`
    /// pins it. PHP also has `array_pop` *lowering* the counter to the key it
    /// removed, which nothing here reproduces. That is not a key-type-dependent
    /// rule of the kind `rule:types/preserve-keys` removes: the key chosen is
    /// one counter's next value whatever the existing keys look like, so it
    /// never has to ask what type they were. It is also why this member takes
    /// no `preserveKeys` option — appending invents no key that could collide
    /// with one already there, so there is nothing to choose.
    /// [`nvs_core_arr_prepend`] is the side where there is.
    ///
    /// A call with no trailing values at all is the subject, entry for entry.
    ///
    /// **The one refusal is the one `$a[] = $v` has**, and for the same
    /// reason: a subject whose counter has reached `i64::MAX` has no next
    /// integer key, so a call adding a value to it throws the `LogicError`
    /// that statement throws, with that statement's message.
    /// [`append_borrowed_or_refuse`] is where the two meet, and the subject
    /// is unchanged by a refusal.
    ///
    /// A sole subject takes the values in place, at O(1) for each value on a
    /// list and on a map: the counter is the one the subject already has, so
    /// nothing walks its keys. A queue loop of `first`, `withoutFirst` and
    /// `append` costs the same per round at every size. A shared subject is
    /// copied whole, and the copy keeps the subject's counter.
    fn nvs_core_arr_append(_ctx, args: [2])-> Appended, owns NvsArray {
        let base = subject(args, "append")?;
        let values = Retained::trailing(&args[1], "append")?;
        let added = i64::try_from(values.0.len()).unwrap_or(i64::MAX);
        if base.next_append_index().checked_add(added).is_some() {
            return Ok(Appended::Values(values));
        }
        // The last integer key is reached on the way, so an append may find
        // its key taken: the result is built here, where the error can be
        // thrown. Its room is asked for once, so no old store is beside a new
        // one while it grows.
        let mut out = NvsArray::with_capacity(base.count().saturating_add(values.0.len()));
        copy_all(&base, &mut out);
        out.keep_append_index_of(&base);
        for_each_trailing(&args[1], "append", |value| {
            append_borrowed_or_refuse(&mut out, value, "append")
        })?;
        Ok(Appended::Built(out))
    } apply(plan, subject) {
        let values = match plan {
            Appended::Built(out) => return Value::array(out),
            Appended::Values(values) => values.take(),
        };
        if subject.is_sole() {
            let mut subject = subject;
            for value in values {
                subject.append(value);
            }
            return Value::array(subject);
        }
        let mut out = NvsArray::with_capacity(subject.count() + values.len());
        copy_all(&subject, &mut out);
        out.keep_append_index_of(&subject);
        for value in values {
            out.append(value);
        }
        Value::array(out)
    }
}

/// What [`nvs_core_arr_append()`]'s `check` passes to its `apply`.
#[derive(Debug)]
pub enum Appended {
    /// The values to append, none of which can find its key taken.
    Values(Retained),
    /// The whole result, built by `check` because the subject's keys reach
    /// the last integer key.
    Built(NvsArray),
}

nvs_runtime::nvs_helper! {
    /// `Core\Arr::prepend(array<T> $a, T ...$values): array<T>` — the trailing
    /// values in written order, then the subject's, replacing PHP's
    /// `array_unshift`.
    ///
    /// **The result is always a list**, whatever the subject's keys were, for
    /// [`nvs_core_arr_pad_start`]'s reason and no other: an entry put in
    /// *front* of an existing one has no non-arbitrary key. `"0"` is the only
    /// candidate and the subject may already hold it, at which point the
    /// alternatives are to overwrite an entry the call never mentioned or to
    /// pick `"1"` and store it ahead of `"0"` — an order that contradicts the
    /// keys. PHP escapes that by renumbering the integer keys and keeping the
    /// string ones, which is the key-type-dependent behaviour `rule:types/preserve-keys`
    /// removes; renumbering *every* key is the same answer applied uniformly,
    /// and it is what `{ preserveKeys: false }` means wherever the
    /// option appears. The option is not declared here because, as in the
    /// padding members, keeping a key is not a choice that can be offered.
    ///
    /// So the two members are **not** mirror images, and the asymmetry is
    /// inherited rather than invented: appending has a free key to use and
    /// [`nvs_core_arr_append`] therefore keeps the subject's, while prepending
    /// does not. A call with no trailing values is `Core\Arr::values` of the
    /// subject.
    ///
    /// A sole list takes the values into its front room and moves no entry,
    /// so a list built by prepending costs O(1) for each value. A sole map is
    /// renumbered into a list first, and a shared subject is copied.
    fn nvs_core_arr_prepend(_ctx, args: [2])-> Retained, owns NvsArray {
        subject(args, "prepend")?;
        Retained::trailing(&args[1], "prepend")
    } apply(values, subject) {
        let values = values.take();
        if subject.is_sole() {
            let mut subject = subject;
            // A refusal is the request's memory limit, already recorded. The
            // values are released and the subject is unchanged.
            if let Err(refused) = subject.prepend(values) {
                release_all(refused);
            }
            return Value::array(subject);
        }
        let mut out = NvsArray::with_capacity(subject.count() + values.len());
        for value in values {
            out.append(value);
        }
        // A refusal is the memory limit's, already recorded, and the request
        // ends at it.
        let _ = append_values(&subject, &mut out);
        Value::array(out)
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Arr::withoutFirst(array<T> $a): array<T>` — every entry but the
    /// first, replacing what is left of the subject after PHP's `array_shift`.
    ///
    /// PHP splits that question across a statement that answers two at once:
    /// `array_shift($a)` hands back the element *and* mutates `$a`. `rule:core-api/shape-rules` R3
    /// makes nothing mutate, so `Core\Arr` splits it in two —
    /// `Core\Arr::first` gets the element, this gets the remainder — and an
    /// empty array yields an empty array rather than a `null` and a warning.
    ///
    /// **Every surviving key is kept.** The member declares no `preserveKeys`
    /// option, and the rule that the option's `false` default
    /// discards every key applies where it *appears*; here there is nothing to
    /// choose, so this behaves like [`nvs_core_arr_filter`], which also drops
    /// entries without renumbering the ones that remain. That is deliberately
    /// not `array_shift`'s behaviour, which renumbers integer keys and keeps
    /// string ones — the key-type-dependent rule
    /// `rule:types/preserve-keys` removes. A caller who wants `0, 1, …` writes `Core\Arr::values` and
    /// says so; a caller who wanted to keep a map's keys has no way to get them
    /// back once a member has thrown them away, so keeping is the direction
    /// that loses nothing.
    ///
    /// A sole subject releases its first entry in place, in O(1). A list
    /// becomes a map at the first call and keeps its keys after that. A
    /// shared subject is copied without its first entry. Either way the
    /// result keeps the subject's append counter, as `unset` does.
    fn nvs_core_arr_without_first(_ctx, args: [1])-> (), owns NvsArray {
        subject(args, "withoutFirst")?;
        Ok(())
    } apply(_plan, subject) {
        // An empty subject gives the fresh empty array, on either path.
        if subject.is_empty() {
            return Value::array(NvsArray::new());
        }
        if subject.is_sole() {
            let mut subject = subject;
            subject.drop_first(1, false);
            return Value::array(subject);
        }
        // The one entry this member drops is whatever the cursor names first,
        // so skipping it is a cursor start rather than a comparison per entry.
        let mut out = NvsArray::with_capacity(subject.count() - 1);
        let mut at = subject.next_slot(0).and_then(|first| subject.next_slot(first + 1));
        while let Some(slot) = at {
            copy_entry(&subject, slot, &mut out);
            at = subject.next_slot(slot + 1);
        }
        kept_counter(&mut out, &subject, false);
        Value::array(out)
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Arr::withoutLast(array<T> $a): array<T>` — every entry but the
    /// last, replacing what is left of the subject after PHP's `array_pop`.
    ///
    /// [`nvs_core_arr_without_first`]'s own docs own the split from PHP's
    /// mutate-and-return pair and the rule that every surviving key is kept.
    ///
    /// [`NvsArray::last_slot`] names the entry to drop. A sole subject releases
    /// it in place, in O(1) plus the holes at a map's end, so a stack cut with
    /// this stays a list. A shared subject is copied up to it. A list's result
    /// appends at its new length, and a map's keeps the subject's append
    /// counter ([`kept_counter`]).
    fn nvs_core_arr_without_last(_ctx, args: [1])-> (), owns NvsArray {
        subject(args, "withoutLast")?;
        Ok(())
    } apply(_plan, subject) {
        if subject.is_empty() {
            return Value::array(NvsArray::new());
        }
        if subject.is_sole() {
            let mut subject = subject;
            subject.drop_last(1);
            return Value::array(subject);
        }
        let mut out = NvsArray::with_capacity(subject.count() - 1);
        let last = subject.last_slot();
        let mut at = subject.next_slot(0);
        while let Some(slot) = at.filter(|slot| Some(*slot) != last) {
            copy_entry(&subject, slot, &mut out);
            at = subject.next_slot(slot + 1);
        }
        kept_counter(&mut out, &subject, true);
        Value::array(out)
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Arr::withoutNull(array<?T> $a): array<T>` — every entry whose
    /// value is not `null`, under its own key, replacing a `filter` whose
    /// callback tests `!== null` and the `as` its caller needs after it.
    ///
    /// The narrowed return type is `nvs_types::generics`' binding rule for a
    /// declared `?T`, not anything here. Keys are kept exactly as `filter`
    /// keeps them, and `values` is the member that renumbers. **Memory:** one
    /// result array per call, as `filter` makes, and no callback.
    ///
    /// A sole subject releases its `null` entries in place ([`keep_masked`]).
    fn nvs_core_arr_without_null(_ctx, args: [1])-> Vec<bool>, owns NvsArray {
        // Unreachable from source: an `array<?T>` parameter, refused at the
        // checker — [`nvs_core_arr_count`]'s guard states the judgement.
        let array = args[0].array_ptr().ok_or_else(|| {
            Fault::fatal(format!(
                "Core\\Arr::withoutNull expected {:?}, got tag {}",
                Tag::Array,
                args[0].tag_byte()
            ))
        })?;
        let subject = borrowed(array);

        ask(subject.count(), "withoutNull")?;
        let mut mask = Vec::with_capacity(subject.count());
        let mut from = 0;
        while let Some(slot) = subject.next_slot(from) {
            let value = subject
                .value_at(slot)
                .expect("next_slot only names live entries");
            mask.push(value.tag() != Some(Tag::Null));
            from = slot + 1;
        }
        Ok(mask)
    } apply(mask, subject) {
        keep_masked(&mask, subject)
    }
}

/// The subject, the target size and the padding value of a `padStart`/`padEnd`
/// call, decoded once for both.
///
/// The two differ only in which side the padding lands on, so everything up to
/// that point — including the "already long enough" answer, which is `0`
/// further entries rather than a second return path — is shared.
fn padding(
    args: &[Value],
    member: &str,
) -> Result<(std::mem::ManuallyDrop<NvsArray>, u64, Value), Fault> {
    let array = args[0].array_ptr().ok_or_else(|| {
        Fault::fatal(format!(
            "Core\\Arr::{member} expected {:?}, got tag {}",
            Tag::Array,
            args[0].tag_byte()
        ))
    })?;
    let size = args[1].as_uint().ok_or_else(|| {
        Fault::fatal(format!(
            "Core\\Arr::{member} expected {:?} for `size`, got tag {}",
            Tag::Uint,
            args[1].tag_byte()
        ))
    })?;
    let subject = borrowed(array);
    let missing = size.saturating_sub(subject.count() as u64);
    Ok((subject, missing, args[2]))
}

nvs_runtime::nvs_helper! {
    /// `Core\Arr::padStart(array<T> $a, uint $size, T $value): array<T>` —
    /// enough copies of `$value` in front to reach `$size` entries, replacing
    /// PHP's `array_pad` with a *negative* length.
    ///
    /// **The result is always a list**, whatever the subject's keys were, and
    /// that is the one place these two members diverge from
    /// [`nvs_core_arr_without_first`]'s rule that every surviving key is kept.
    /// The difference is that padding *adds* entries, and there is no
    /// non-arbitrary key for an added one beside an existing map's keys —
    /// prepending to `["a" => 1]` would have to invent `"0"`, which the
    /// subject may already hold. PHP resolves that by renumbering the integer
    /// keys and keeping the string ones, which is exactly the
    /// key-type-dependent rule
    /// `rule:types/preserve-keys` removes; renumbering *every* key is the same answer applied
    /// uniformly, and it is what `{ preserveKeys: false }` means
    /// wherever the option appears. Neither member declares the option,
    /// because keeping a key here is not a choice that can be offered.
    ///
    /// A subject already at or past `$size` is returned as a list of its own
    /// values, unpadded — PHP returns it unchanged, and the difference is only
    /// the keys, which this member has already said it does not keep. `$size`
    /// is a `uint`, so PHP's "negative length pads on the left" overload is a
    /// member name here rather than a sign.
    ///
    /// A sole list takes the copies into its front room and moves no entry.
    /// A sole map is renumbered into a list first, and a shared subject is
    /// copied.
    fn nvs_core_arr_pad_start(_ctx, args: [3])-> Retained, owns NvsArray {
        Padding::of(args, "padStart")
    } apply(copies, subject) {
        let copies = copies.take();
        if subject.is_sole() {
            let mut subject = subject;
            if copies.is_empty() {
                subject.keep_window(0, usize::MAX, true);
                return Value::array(subject);
            }
            // A refusal is the request's memory limit, already recorded. The
            // copies are released and the subject is unchanged.
            if let Err(refused) = subject.prepend(copies) {
                release_all(refused);
            }
            return Value::array(subject);
        }
        let mut out = NvsArray::new();
        // A refusal is the memory limit's, already recorded, and the request
        // ends at it.
        if let Err(refused) = out.prepend(copies) {
            release_all(refused);
        }
        let _ = append_values(&subject, &mut out);
        Value::array(out)
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Arr::padEnd(array<T> $a, uint $size, T $value): array<T>` —
    /// enough copies of `$value` after the last entry to reach `$size`,
    /// replacing PHP's `array_pad` with a positive length.
    ///
    /// [`nvs_core_arr_pad_start`]'s own docs own why the result is always a
    /// list and why neither member takes a `preserveKeys` option. The two are
    /// the same walk with the padding on the other side.
    ///
    /// A sole list takes the copies at its end and moves no entry. A sole map
    /// is renumbered into a list first, and a shared subject is copied.
    fn nvs_core_arr_pad_end(_ctx, args: [3])-> Retained, owns NvsArray {
        Padding::of(args, "padEnd")
    } apply(copies, subject) {
        let copies = copies.take();
        let mut out = if subject.is_sole() {
            let mut subject = subject;
            subject.keep_window(0, usize::MAX, true);
            subject
        } else {
            let mut out = NvsArray::with_capacity(subject.count());
            // A refusal is the memory limit's, already recorded, and the
            // request ends at it.
            let _ = append_values(&subject, &mut out);
            out
        };
        let end = out.count();
        // A refusal is the memory limit's, already recorded, and the request
        // ends at it. The copies are released.
        if let Err(refused) = out.replace_window(end, end, copies) {
            release_all(refused);
        }
        Value::array(out)
    }
}

/// The `check` of `padStart` and `padEnd`: the copies of the padding value
/// that `apply` adds, each with a reference of its own.
///
/// The run is built here, before anything changes, so both refusals stay an
/// error the program can catch. [`nvs_runtime::affordable`] refuses a run past
/// `isize::MAX` bytes, and a fallible reserve gives the allocator's answer for
/// every run below that. `apply` moves the copies into the result.
/// **What it spends:** the run is held twice for the length of one call,
/// once here and once in the result it moves into.
struct Padding;

impl Padding {
    /// Decodes a `padStart`/`padEnd` call and builds its run of copies.
    fn of(args: &[Value], member: &str) -> Result<Retained, Fault> {
        let (_, missing, value) = padding(args, member)?;
        let entries = usize::try_from(missing)
            .ok()
            .and_then(|count| count.checked_mul(std::mem::size_of::<Value>()));
        let count = nvs_runtime::affordable(entries, &format!("Core\\Arr::{member}"))?
            / std::mem::size_of::<Value>();
        let mut copies = Vec::new();
        if copies.try_reserve_exact(count).is_err() {
            return Err(Fault::thrown(format!(
                "Core\\Arr::{member}: the result is larger than any array this process could hold"
            )));
        }
        copies.extend((0..count).map(|_| retained_copy(value)));
        Ok(Retained(copies))
    }
}

/// `value` with one more reference, for a copy that is stored.
fn retained_copy(value: Value) -> Value {
    #[expect(
        unsafe_code,
        reason = "the value is live for the length of the call, and the copy \
                  returned here is stored with a reference of its own"
    )]
    let copy = unsafe { OwnedValue::retained(value) };
    copy.into_raw()
}

nvs_runtime::nvs_helper! {
    /// `Core\Arr::reverse(array<T> $a, { preserveKeys?: bool }): array<T>` —
    /// the entries in the opposite order, replacing PHP's `array_reverse`.
    ///
    /// The option is [`PRESERVE_KEYS`], whose docs own what `false` means:
    /// every key discarded and the result renumbered, rather than PHP's
    /// renumber-the-integers-keep-the-strings. With `true` each entry keeps
    /// its own key and only the order changes.
    ///
    /// The walk is forward and the writes are prepends-by-collection: the
    /// ordered hash has no backward cursor, so this collects the slots first
    /// and then writes them out in reverse. One `Vec<usize>` of scratch, which
    /// `rule:programs/memory-priority`'s ordering buys without discussion.
    ///
    /// A sole subject is reversed in its own storage ([`apply_permutation`]).
    fn nvs_core_arr_reverse(_ctx, args: [2]) -> (Vec<usize>, bool), owns NvsArray {
        let count = subject(args, "reverse")?.count();
        let preserve_keys = preserve_keys(&args[1], "reverse")?;
        ask(count.saturating_mul(size_of::<usize>()), "reverse")?;
        Ok(((0..count).rev().collect(), preserve_keys))
    } apply(plan, subject) {
        let (order, preserve_keys) = plan;
        apply_permutation(&order, !preserve_keys, subject)
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Arr::flip(array<int|uint|string> $a): array<string>` — each value
    /// becomes a key and each key becomes a value, replacing PHP's
    /// `array_flip`.
    ///
    /// Duplicate values collapse, **the last occurrence winning**, which is
    /// PHP's rule too. The result is keyed in
    /// first-occurrence order all the same, because a re-`set` of an existing
    /// key overwrites in place rather than moving the entry to the end —
    /// `rule:types/arrays`'s insertion order is a property of the *key*, not of the
    /// most recent write.
    ///
    /// The values become keys through [`key_bytes`], the same normalization
    /// `hasKey` uses, so an `int` value and its decimal spelling flip to the
    /// same key. A value of any other type is the checker having let an
    /// `array<int|uint|string>` position take something else, and is reported as
    /// such rather than skipped the way PHP's warning-and-continue does.
    ///
    /// A sole subject takes its old keys as values and the new keys in its
    /// own storage, and its index is rebuilt in the same table.
    fn nvs_core_arr_flip(_ctx, args: [1])-> (Vec<NvsStr>, Vec<Value>), owns NvsArray {
        // Unreachable from source: an `array<int|uint|string>` parameter, refused
        // at the checker — [`nvs_core_arr_count`]'s guard states the
        // judgement. The *element* rule is a different question and the guard
        // below this one answers it.
        let array = args[0].array_ptr().ok_or_else(|| {
            Fault::fatal(format!(
                "Core\\Arr::flip expected {:?}, got tag {}",
                Tag::Array,
                args[0].tag_byte()
            ))
        })?;
        let subject = borrowed(array);

        // The new keys, and the old ones that `apply` keeps beside them. Both
        // lists are made here, because the text of the new keys may use the
        // room that was asked for. `old` stays empty until `apply`.
        let kept = size_of::<NvsStr>() + size_of::<Value>();
        ask(subject.count().saturating_mul(kept), "flip")?;
        let old = Vec::with_capacity(subject.count());
        let mut keys = Vec::with_capacity(subject.count());
        let mut from = 0usize;
        while let Some(slot) = subject.next_slot(from) {
            let value = subject
                .value_at(slot)
                .expect("next_slot only names live entries");
            keys.push(NvsStr::new(&key_bytes(&value, "flip")?));
            from = slot + 1;
        }
        Ok((keys, old))
    } apply(plan, subject) {
        // The old keys become the values. Each `key_at` gives a fresh
        // reference, which the array takes over.
        let (keys, mut old) = plan;
        let mut at = subject.next_slot(0);
        while let Some(slot) = at {
            #[expect(clippy::disallowed_methods, reason = "an array key is a `string`")]
            old.push(Value::str(
                subject
                    .key_at(slot)
                    .expect("next_slot only names live entries"),
            ));
            at = subject.next_slot(slot + 1);
        }
        if subject.is_sole() && keys.len() == old.len() {
            let mut subject = subject;
            // Both lengths are the count. Only the memory limit gives the keys
            // back, and the request ends at that.
            if let Err(refused) = subject.rewrite_values(old) {
                release_all(refused);
            }
            let _ = subject.rekey(keys);
            return Value::array(subject);
        }
        let mut out = NvsArray::with_capacity(keys.len());
        for (key, value) in keys.into_iter().zip(old) {
            out.set(key, value);
        }
        Value::array(out)
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Arr::flatten(array<array<T>> $a): array<T>` — one level of
    /// nesting removed, replacing a hand-written walk.
    ///
    /// **A list, always**: every inner array's keys are discarded and the
    /// result renumbers from `"0"`. Two inner arrays can hold the same key,
    /// so there is no key rule that keeps both, and
    /// `rule:types/preserve-keys` refuses the one PHP would reach for — keep the strings, renumber
    /// the integers. `appendAll` is this member's variadic sibling and answers
    /// the same shape for the same reason.
    ///
    /// The declared parameter is `array<array<T>>` rather than `array<T>`, and
    /// that is the whole of the pair's type story:
    /// unwrapping *one* level is exactly what a nested element type can state,
    /// so this member keeps `T` all the way to its answer. It is
    /// [`nvs_core_arr_flatten_deep`] that cannot, and its own docs say why.
    fn nvs_core_arr_flatten(_ctx, args: [1])-> Value, owns NvsArray {
        let base = subject(args, "flatten")?;
        let mut out = NvsArray::new();
        let mut from = 0usize;
        while let Some(slot) = base.next_slot(from) {
            from = slot + 1;
            let value = base
                .value_at(slot)
                .expect("next_slot only names live entries");
            let inner = array_at(&value, "flatten", "every element")?;
            append_values(&inner, &mut out)?;
        }
        Ok(Value::array(out))
    } apply(result, _subject) {
        result
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Arr::flattenDeep(array<mixed> $a): array<mixed>` — every level of
    /// nesting removed, replacing a hand-written recursive walk and
    /// `iterator_to_array` over a `RecursiveIteratorIterator`.
    ///
    /// A list, for [`nvs_core_arr_flatten`]'s reason. It takes no depth count,
    /// because every real call means one level or all of them, which is what
    /// makes this and `flatten` two members rather than one with an argument —
    /// the same pairing `overlay`/`overlayDeep` already is.
    ///
    /// **`mixed` on both sides, and that is the honest type rather than a
    /// weak one.** An unbounded depth has no element type to state: an
    /// `array<array<T>>` parameter — [`nvs_core_arr_flatten`]'s, which is
    /// exact — binds `T` to `array<U>` when the argument is three deep, and
    /// the return would then claim one more level of nesting than the answer
    /// has. That is unsound, not merely imprecise, so this member erases
    /// instead (`rule:types/grammar`'s one unchecked position). A caller that knows the depth is two
    /// uses `flatten` and keeps its `T`; the two registry rows say both.
    ///
    /// An explicit stack rather than recursion: the nesting depth is the
    /// caller's data, and a deeply nested argument must not be able to reach
    /// the host stack's limit. An array cannot contain itself — it is a
    /// copy-on-write value, so `$a[] = $a` stores a copy — which is what makes
    /// the walk terminate with no visited set.
    ///
    /// The walk polls the deadline by its steps. An array may be an entry of
    /// many others, so `$a = [$a, $a]` repeated is few arrays and very many
    /// steps, and where the innermost one is empty the result never grows.
    fn nvs_core_arr_flatten_deep(ctx, args: [1])-> Value, owns NvsArray {
        let base = subject(args, "flattenDeep")?;
        let mut out = NvsArray::new();
        let mut stack = vec![(base, 0usize)];
        let mut steps = nvs_runtime::DeadlineBatch::new(ctx);
        while let Some((array, from)) = stack.last_mut() {
            if steps.stopped() {
                break;
            }
            let Some(slot) = array.next_slot(*from) else {
                stack.pop();
                continue;
            };
            *from = slot + 1;
            let value = array
                .value_at(slot)
                .expect("next_slot only names live entries");
            match value.array_ptr() {
                // Read once per nested array, as `append_values` does, so
                // a refused result stops the walk over shared rows.
                Some(_) if nvs_runtime::budget::refused() || !affords_level(&stack) => {
                    return Err(over_memory());
                }
                Some(nested) => stack.push((borrowed(nested), 0)),
                None => append_borrowed(&mut out, value),
            }
        }
        steps.finish(ctx, "Core\\Arr::flattenDeep")?;
        Ok(Value::array(out))
    } apply(result, _subject) {
        result
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Arr::column(array<array<T>> $a, int|uint|string $column, { indexBy?: int|uint|string }): array<T>`
    /// — one named cell out of every row, replacing PHP's `array_column`.
    ///
    /// The parameter is [`nvs_core_arr_flatten`]'s `array<array<T>>`, for that
    /// member's reason: unwrapping exactly one level is what a nested element
    /// type can state, so a column's values keep `T` all the way to the
    /// answer. Both key arguments go through [`key_bytes`], since either may
    /// be an `int` — `column($rows, 0)` and `column($rows, "0")` name one
    /// column, exactly as `$row[0]` and `$row["0"]` do.
    ///
    /// **Three questions the published signature does not answer**, the first two
    /// settled PHP's way because a program porting `array_column` meets them
    /// on its first call and a different answer would be a silent behaviour
    /// change rather than a diagnosed one:
    ///
    /// - A row that **does not have** the named column is skipped — not a
    ///   fault, and not a hole in the answer. `array_column`'s subject is a
    ///   list of result rows, where a missing column means that row is not
    ///   one of the rows asked about; a fault would make the member unusable
    ///   over a ragged list, and a `null` filler would force a `?T` return
    ///   that every non-ragged call — which is nearly all of them — would
    ///   then have to unwrap.
    /// - A row **missing the `indexBy` key** while having the column still
    ///   contributes its value, under the next integer key — the next *free*
    ///   one, since it is `NvsArray::append`'s counter and a row keyed `"5"`
    ///   moves it past 5. So a partially keyed subject loses nothing, unless
    ///   the integer appended under is itself a later row's `indexBy` cell,
    ///   where the collapse rule below applies like any other duplicate.
    ///   After a row keyed `i64::MAX` there is no next key, and the call throws
    ///   the `LogicError` of `$a[] = $v`.
    /// - An `indexBy` cell that is **not an `int|uint|string`** is a fault, which
    ///   is where PHP renumbers instead. The bullet above already spends the
    ///   "append it" answer on an *absent* key, so reusing it here would make
    ///   a mistyped `indexBy` indistinguishable from a ragged subject — and
    ///   the declared option type says the caller means a key.
    ///
    /// `{indexBy}` collapses duplicates, the last row winning: that is
    /// `NvsArray::set`'s rule and `flip`'s, not this member's opinion.
    fn nvs_core_arr_column(_ctx, args: [3])-> Value, owns NvsArray {
        let base = subject(args, "column")?;
        let column = key_bytes(&args[1], "column")?;
        let index_by = match args[2].tag() {
            Some(Tag::Null) => None,
            _ => Some(key_bytes(&args[2], "column")?),
        };

        // Room for every row, the most that can have the column.
        let mut out = NvsArray::with_capacity(base.count());
        let mut from = 0usize;
        while let Some(slot) = base.next_slot(from) {
            from = slot + 1;
            let value = base
                .value_at(slot)
                .expect("next_slot only names live entries");
            let row = array_at(&value, "column", "every row")?;
            let Some(cell) = row.get(&column) else {
                continue;
            };
            match index_by.as_ref().and_then(|key| row.get(key)) {
                Some(key) => {
                    let key = NvsStr::new(&key_bytes(&key, "column")?);
                    #[expect(
                        unsafe_code,
                        reason = "the cell is owned by the subject's row, which \
                                  outlives this call, so the copy stored here \
                                  needs a reference of its own"
                    )]
                    let cell = unsafe { OwnedValue::retained(cell) };
                    out.set(key, cell.into_raw());
                }
                // An `indexBy` cell of an earlier row may be the last `int`,
                // so the next integer key can be occupied here.
                None => append_borrowed_or_refuse(&mut out, cell, "column")?,
            }
        }
        Ok(Value::array(out))
    } apply(result, _subject) {
        result
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Arr::values(array<T> $a): array<T>` — the values in insertion
    /// order under fresh `0, 1, …` keys, replacing PHP's `array_values`.
    ///
    /// Each value belongs to the subject array, which outlives this call, so
    /// the copy stored here takes a reference of its own — the opposite of
    /// [`nvs_core_arr_map`], whose values are the callback's and are already
    /// owned. `NvsArray::append` is what assigns the new keys, so this member
    /// states no key rule of its own.
    ///
    /// A sole list is returned as it is. A sole map becomes the list of its
    /// values in its own storage, and a shared subject is copied.
    fn nvs_core_arr_values(_ctx, args: [1])-> (), owns NvsArray {
        subject(args, "values")?;
        Ok(())
    } apply(_plan, subject) {
        if subject.is_sole() {
            let mut subject = subject;
            subject.keep_window(0, usize::MAX, true);
            return Value::array(subject);
        }
        let mut out = NvsArray::with_capacity(subject.count());
        let mut at = subject.next_slot(0);
        while let Some(slot) = at {
            carry_entry(&subject, slot, &mut out, false);
            at = subject.next_slot(slot + 1);
        }
        Value::array(out)
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Arr::fill(uint $count, T $value): array<T>` — `$count` copies of
    /// one value under `0, 1, …`, replacing PHP's `array_fill`.
    ///
    /// **PHP's `$start_index` is dropped.** `array_fill(5, 3, 'v')` produces
    /// keys `5, 6, 7`, which is a list that does not start at zero — a shape
    /// [`nvs_core_arr_is_list`] answers `false` for, and one every caller then
    /// has to reason about. The two real uses of the parameter are covered
    /// without it: `0` is this member, and any other keys are
    /// [`nvs_core_arr_fill_keys`] over the keys the caller actually wants.
    ///
    /// `$count` of zero yields an empty array rather than throwing, which is
    /// PHP's own answer and the one that lets a computed count through
    /// unguarded.
    fn nvs_core_arr_fill(_ctx, args: [2]) {
        // Unreachable from source for `nvs_core_arr_chunk`'s `size` reason and
        // on the same two probes: parameter 0 is `CoreTy::Uint` in `CLASS`
        // above, so both a `mixed` binding and the literal `-1` are `E0401`
        // before any of this runs. The zero the doc comment above admits is a
        // `uint` and reaches the body; nothing else does.
        let count = args[0].as_uint().ok_or_else(|| {
            Fault::fatal(format!(
                "Core\\Arr::fill expected {:?} for `count`, got tag {}",
                Tag::Uint,
                args[0].tag_byte()
            ))
        })?;
        let mut out = NvsArray::new();
        append_copies(&mut out, args[1], count, "Core\\Arr::fill")?;
        Ok(Value::array(out))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Arr::fillKeys(array<int|uint|string> $keys, T $value): array<T>` — one
    /// value stored under every key named, replacing PHP's `array_fill_keys`.
    ///
    /// The `$keys` array contributes its *values* and nothing else, exactly as
    /// [`nvs_core_arr_from_keys_and_values`] takes its keys, and each goes
    /// through [`key_bytes`] — so `1` and `"1"` name one entry, and a duplicate
    /// key collapses in its first occurrence's position. Every entry holds the
    /// same value, so which of two duplicates "wins" is not observable; what is
    /// observable is the count, and it counts distinct keys the way PHP's does.
    fn nvs_core_arr_fill_keys(_ctx, args: [2])-> Value, owns NvsArray {
        // Unreachable from source: parameter 0 is
        // `CoreTy::Array(CoreTy::Union(ARRAY_KEY))` in `CLASS` above, so a
        // non-container argument is `E0401` at the checker. This is `nvs_core_arr_count`'s
        // judgement, which states it in full.
        let keys = args[0].array_ptr().ok_or_else(|| {
            Fault::fatal(format!(
                "Core\\Arr::fillKeys expected {:?} for the keys, got tag {}",
                Tag::Array,
                args[0].tag_byte()
            ))
        })?;
        let keys = borrowed(keys);

        // Room for every key, the most that stay distinct.
        let mut out = NvsArray::with_capacity(keys.count());
        let mut from = 0usize;
        while let Some(slot) = keys.next_slot(from) {
            let key = keys
                .value_at(slot)
                .expect("next_slot only names live entries");
            from = slot + 1;
            // Normalized *before* the retain: a key of the wrong type leaves
            // through `?`, and a reference taken first would have no owner.
            let bytes = key_bytes(&key, "fillKeys")?;
            #[expect(
                unsafe_code,
                reason = "the value is owned by the caller's argument, which \
                          outlives this call, so each copy stored here needs a \
                          reference of its own"
            )]
            let value = unsafe { OwnedValue::retained(args[1]) };
            out.set(NvsStr::new(&bytes), value.into_raw());
        }
        Ok(Value::array(out))
    } apply(result, _subject) {
        result
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Arr::range(int $start, int $end, { step?: int }): array<int>` — the
    /// integers from `$start` to `$end` inclusive, replacing PHP's `range`.
    ///
    /// The first member with an `rule:core-api/shape-rules` R2 options bag, and therefore the
    /// first whose arity says something the published signature does not:
    /// `{ step?: int }` is flattened into one ordinary argument by
    /// `nvs_ir::lower::lower_call_args`, so this is an `args: [3]` helper and
    /// `args[2]` is always present — the call site materialized the default
    /// where it was not written. `nvs_stdlib::registry`'s own docs own why.
    ///
    /// Three behaviours, all PHP 8.5's and all verified against it:
    ///
    /// * **The direction comes from the arguments, not the step.** `$start >
    ///   $end` counts down; there is no negative step.
    /// * **A `step` of zero or less throws**, rather than looping forever or
    ///   silently reversing. PHP raises `ValueError`; this raises the tree's
    ///   root, because a `Core` helper cannot yet name the class it throws
    ///   (`nvs_runtime::Ctx::set_runtime_error_class`) — the `Core\Error`
    ///   tree's `LogicError` is the class this owes once it can.
    /// * **A step that overshoots stops at the last in-range value**, so
    ///   `range(1, 10, { step: 3 })` is `1, 4, 7, 10` and
    ///   `range(1, 10, { step: 4 })` is `1, 5, 9`.
    ///
    /// The cursor advances by `checked_add`/`checked_sub` rather than by
    /// multiplying an index: a range whose next step would leave `int` stops
    /// instead of wrapping, which is `rule:types/arithmetic`'s rule applied to a loop
    /// this member owns rather than to arithmetic a program wrote.
    ///
    /// **The length is the bounds', so `[limits] memory` is what bounds it**,
    /// and the loop asks [`nvs_runtime::affordable`] per entry for the reason
    /// `nvs_runtime::sequence::drain` does: a native loop passes no statement
    /// boundary and calls no member, so nothing between two appends would
    /// otherwise read the balance and a wide enough span would hold the host's
    /// memory rather than the request's ceiling — which
    /// `rule:programs/memory-priority` does not permit. The refusal is the
    /// `FATAL` `rule:errors/on-limit` gives every resource limit.
    fn nvs_core_arr_range(_ctx, args: [3]) {
        let start = integer(&args[0], "range", "the start")?;
        let end = integer(&args[1], "range", "the end")?;
        let step = integer(&args[2], "range", "the `step` option")?;
        if step <= 0 {
            return Err(Fault::thrown(format!(
                "Core\\Arr::range(): the `step` option must be greater than 0, got {step}"
            )));
        }

        // The count is known before the first entry, so the whole list is
        // asked of the request's memory ceiling once. A list past it stops
        // here, before any of the loop runs.
        let span = (i128::from(end) - i128::from(start)).unsigned_abs();
        let count = usize::try_from(span / u128::from(step.unsigned_abs()) + 1).ok();
        let count = nvs_runtime::affordable(
            count.and_then(|count| count.checked_mul(size_of::<Value>())),
            r"Core\Arr::range",
        )? / size_of::<Value>();
        let mut out = NvsArray::with_capacity(count);
        let mut cursor = start;
        loop {
            out.append(Value::int(cursor));
            let next = if start <= end {
                match cursor.checked_add(step) {
                    Some(next) if next <= end => next,
                    _ => break,
                }
            } else {
                match cursor.checked_sub(step) {
                    Some(next) if next >= end => next,
                    _ => break,
                }
            };
            cursor = next;
        }
        Ok(Value::array(out))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Arr::from(Iterable<T>|Iterator<T>|array<T> $items, {limit?: uint}):
    /// array<T>` — a sequence materialised, replacing `iterator_to_array` and
    /// the materialising half of `iterator_count`.
    ///
    /// **Always a list**, whatever it drained: a cursor has no keys at all
    /// (`rule:iteration/two-interfaces` gives `Iterator<T>` exactly `advance` and `current`), so
    /// answering with the argument's keys where it happens to have some would
    /// make the result's shape depend on which of the three shapes was passed.
    /// An array argument's keys are therefore discarded exactly as
    /// [`nvs_core_arr_values`] discards them, which is also PHP's
    /// `iterator_to_array($it, false)` and the only reading that composes.
    ///
    /// **`{ limit: n }` stops after `n` elements** and an omitted limit does not
    /// stop at all — this is the only guard against
    /// materialising an unbounded generator, so it is the *drive* that stops
    /// rather than the result being truncated afterwards: a generator asked
    /// for three elements runs three segments of its body and no more.
    ///
    /// The three shapes are decoded by tag and the cursor is driven by name in
    /// `nvs_runtime::sequence`, whose module doc owns both halves and what
    /// they cost. Every drained element arrives owned, so each is stored
    /// without a retain — the same convention [`nvs_core_arr_map`] follows for
    /// a value its callback produced.
    fn nvs_core_arr_from(ctx, args: [2]) {
        // An omitted `{limit}` is `Const::Null`, which is *no* limit; a
        // written one is a `uint` that cannot exceed what a `Vec` can hold on
        // any target this runs on.
        let limit = args[1]
            .as_uint()
            .map(|limit| usize::try_from(limit).unwrap_or(usize::MAX));
        let drained = nvs_runtime::sequence::drain(ctx, args[0], limit, r"Core\Arr::from")?;

        let mut out = NvsArray::with_capacity(drained.len());
        for value in drained {
            out.append(value);
        }
        Ok(Value::array(out))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Arr::fromKeysAndValues(array<int|uint|string> $keys, array<T> $values): array<T>`
    /// — one array's values used as the keys of another's, replacing PHP's
    /// `array_combine`.
    ///
    /// **Two arrays of different lengths throw**, which is
    /// `rule:core-api/shape-rules` R4: PHP 8 raises a `ValueError` here, and
    /// the shorter-wins alternative would silently drop data. The two are
    /// walked by their own cursors, so it is each array's *entry count* that
    /// has to match — neither side's keys are looked at, and the `$keys`
    /// array's own keys are discarded exactly as [`nvs_core_arr_values`]
    /// discards them.
    ///
    /// Each key goes through [`key_bytes`], the normalization `hasKey` and
    /// `flip` share, so an `int` key and its decimal spelling name the same
    /// entry. Duplicate keys collapse with the **last** value winning, in the
    /// **first** occurrence's position — `flip`'s rule, and for the same reason:
    /// re-`set`ting an existing key overwrites in place.
    fn nvs_core_arr_from_keys_and_values(_ctx, args: [2])-> Value, owns NvsArray {
        let keys = array_at(&args[0], "fromKeysAndValues", "the keys")?;
        let values = array_at(&args[1], "fromKeysAndValues", "the values")?;
        if keys.count() != values.count() {
            return Err(Fault::thrown(format!(
                "Core\\Arr::fromKeysAndValues(): the two arrays must be the same length, \
                 got {} against {}",
                keys.count(),
                values.count()
            )));
        }

        // Room for every key, the most that stay distinct.
        let mut out = NvsArray::with_capacity(keys.count());
        let mut key_from = 0usize;
        let mut value_from = 0usize;
        while let (Some(key_slot), Some(value_slot)) =
            (keys.next_slot(key_from), values.next_slot(value_from))
        {
            let key = keys
                .value_at(key_slot)
                .expect("next_slot only names live entries");
            let value = values
                .value_at(value_slot)
                .expect("next_slot only names live entries");
            // Normalized *before* the retain: a key of the wrong type leaves
            // through `?`, and a reference taken first would have no owner.
            let bytes = key_bytes(&key, "fromKeysAndValues")?;
            #[expect(
                unsafe_code,
                reason = "the entry is owned by the values array, which outlives \
                          this call, so the copy stored here needs a reference \
                          of its own"
            )]
            let value = unsafe { OwnedValue::retained(value) };
            out.set(NvsStr::new(&bytes), value.into_raw());
            key_from = key_slot + 1;
            value_from = value_slot + 1;
        }
        Ok(Value::array(out))
    } apply(result, _subject) {
        result
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Arr::groupCounts(array<T> $a, { by?: callable }): array<uint>` — how
    /// many entries fall under each distinct value, replacing PHP's
    /// `array_count_values` and the userland group-and-count loop.
    ///
    /// Without `by` the value itself is the bucket, which is
    /// `array_count_values`; with it, the callback names the bucket and
    /// receives `($value, $key)` like every other `Core\Arr` callback, which is
    /// the half PHP has no function for at all. The result is keyed in
    /// **first-occurrence** order and its values are `uint`, for the reason
    /// [`nvs_core_arr_count`] returns one: a count cannot be negative.
    ///
    /// A bucket is named through [`key_bytes`], so `1` and `"1"` count as one
    /// bucket — the same normalization every other key position uses. A value
    /// that is not an `int`, `uint` or `string` and has no `by` to name it is a
    /// throw rather than PHP's warn-and-skip, which is `flip`'s treatment of
    /// the identical situation.
    fn nvs_core_arr_group_counts(ctx, args: [2])-> Value, owns NvsArray {
        let array = args[0].array_ptr().ok_or_else(|| {
            Fault::fatal(format!(
                "Core\\Arr::groupCounts expected {:?}, got tag {}",
                Tag::Array,
                args[0].tag_byte()
            ))
        })?;
        let by = optional_callback(&args[1], "groupCounts", "by")?;
        let by_wants_key = KeyArg::of_optional(by, 1)?;
        let subject = Held::new(args[0], borrowed(array));

        // Room for every entry, the most buckets the entries can name.
        let mut out = NvsArray::with_capacity(subject.count());
        let mut from = 0usize;
        while let Some(slot) = subject.next_slot(from) {
            let value = subject
                .value_at(slot)
                .expect("next_slot only names live entries");
            from = slot + 1;

            match by {
                None => count_into(&mut out, &key_bytes(&value, "groupCounts")?),
                Some(callback) => {
                    let named = call_with_key(ctx, callback, by_wants_key, Unknown, value, || {
                        subject
                            .slot_key(slot)
                            .expect("next_slot only names live entries")
                    })?;
                    // Counted before the release below — [`key_bytes`]
                    // borrows.
                    let counted = key_bytes(&named.get(), "groupCounts")
                        .map(|bucket| count_into(&mut out, &bucket));
                    drop(named);
                    counted?;
                }
            }
        }
        Ok(Value::array(out))
    } apply(result, _subject) {
        result
    }
}

/// Adds one to `bucket`'s count in `out`, the step of
/// [`nvs_core_arr_group_counts`]. A bucket already counted is overwritten in place
/// through its borrowed bytes, so only a new bucket allocates its key.
fn count_into(out: &mut NvsArray, bucket: &[u8]) {
    match out.get(bucket).and_then(|count| count.as_uint()) {
        Some(seen) => {
            if let Err(count) = out.overwrite(bucket, Value::uint(seen + 1)) {
                out.set(NvsStr::new(bucket), count);
            }
        }
        None => out.set(NvsStr::new(bucket), Value::uint(1)),
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Arr::reduce(array<T> $a, callable $fn, U $initial): U` — the
    /// fold, replacing `array_reduce`.
    ///
    /// # The callback takes the carry first
    ///
    /// `($carry, $value, $key)`, and may declare fewer parameters (R9). That
    /// extends `Core\Arr`'s "every callback receives `($value, $key)`" with a leading
    /// carry rather than departing from it: the pair is still there, in the
    /// same order, and a fold has nowhere else to put the accumulator that
    /// every language — `array_reduce` included — writes first.
    ///
    /// # `U` is bound by `$initial`, not by the callback
    ///
    /// [`CoreTy::Var`] infers a variable by unifying the declared
    /// parameters against the call's arguments, and `$initial` is a real value
    /// at a real argument position, so it answers `U` on its own. That is why
    /// the callback's own written return type is `U` and not a second
    /// variable: `map` reads what it produces off the callback because nothing
    /// else in that signature knows it, while here a second site for one
    /// variable would leave "first binding wins" to settle by accident which
    /// of the two is the answer.
    ///
    /// The consequence a caller sees is that the fold's type is the type of
    /// the seed. `reduce($ints, $fn, 0)` is an `int` whatever the callback
    /// returns, and a fold that means to build a string starts from `""`.
    ///
    /// # An empty array is `$initial`
    ///
    /// Returned unchanged, with no call made — the identity every fold needs,
    /// and the reason this member has no "empty" case to throw on the way
    /// [`nvs_core_arr_sum`] must reason about one.
    fn nvs_core_arr_reduce(ctx, args: [3]) {
        let base = held_subject(args, "reduce")?;

        // The carry is the one value this frame owns between two calls.
        // `$initial` belongs to the caller, so it takes a reference of its own
        // here. Each round gives that reference to the callback, which owns
        // it as a compiled function owns a parameter, and keeps the fresh
        // answer instead. So a callback that changes its carry changes it in
        // place, and a shared `$initial` is copied once, at the first change
        // (`rule:types/a-replaced-value-is-changed-in-place`).
        #[expect(
            unsafe_code,
            reason = "`$initial` belongs to the caller, and what this frame \
                      hands back is a reference of its own"
        )]
        let initial = unsafe { OwnedValue::retained(args[2]) };
        let mut carry = Extracted(vec![initial.into_raw()]);

        // Read once for the whole fold: the key sits at the third position, so
        // a callback declaring `($carry, $value)` — the shape a sum is written
        // in — never sees one and none is built. The module doc § *A callback
        // that does not want a key is never handed one*, and
        // [`nvs_core_arr_filter`] is the same reading two positions earlier.
        let want = KeyArg::of(args[1], 2)?;

        let mut from = 0usize;
        while let Some(slot) = base.next_slot(from) {
            from = slot + 1;
            let value = base
                .value_at(slot)
                .expect("next_slot only names live entries");
            // The guard is empty while the callback owns the carry, so a
            // throwing callback frees it once, in its own error exit.
            let given = carry
                .0
                .pop()
                .expect("the carry is pushed back after every call");

            let next = if want.wanted() {
                // One reference for the duration of the call, released right
                // after — `call_callable` takes its own. Nothing else in a fold
                // wants the key, so this is the only place it is built.
                let key_arg = want.at(&base, slot);
                let next = nvs_runtime::call_callable_giving(
                    ctx,
                    args[1],
                    &[given, value, key_arg.get()],
                    0,
                );
                drop(key_arg);
                next
            } else {
                nvs_runtime::call_callable_giving(ctx, args[1], &[given, value], 0)
            };
            // Unwrapped after the key is released, so a throwing callback
            // frees the key here and the carry in its own error exit.
            carry.0.push(next?);
        }

        // Taken *out* of the guard, so its `Drop` frees nothing: the reference
        // it was holding is the one the caller receives.
        Ok(carry
            .0
            .pop()
            .expect("the carry is pushed back after every call"))
    }
}

/// What a callback produced, owned by the frame that called it —
/// [`nvs_core_arr_sort`]'s sort keys, [`nvs_core_arr_unique`]'s identity keys
/// and [`nvs_core_arr_reduce`]'s carry, which are one obligation under three
/// names.
///
/// `nvs_runtime::call_callable` hands back one fresh reference per call, so the
/// extracted values are this frame's to free — unlike the entries themselves,
/// which belong to the subject array. A key the frame built itself and the
/// reference `reduce` takes to its `$initial` are the frame's in the same way.
/// Held in a guard rather than released at
/// the end of the member because a `by` callable, a comparator or a wrong tag
/// can all leave part-way through, and a `Drop` is the only release every one
/// of those paths runs.
struct Extracted(Vec<Value>);

impl Drop for Extracted {
    fn drop(&mut self) {
        for value in self.0.drain(..) {
            #[expect(
                unsafe_code,
                reason = "each of these is one reference this frame owns: the \
                          result of `call_callable`, a key the frame built, or \
                          its own retain of `$initial`"
            )]
            let value = unsafe { OwnedValue::from_raw(value) };
            drop(value);
        }
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Arr::sort(array<T> $a, { by?: callable, order?: Order, comparator?: callable, preserveKeys?: bool }): array<T>`
    /// — the ordering member that replaces `sort`, `rsort`,
    /// `asort`, `arsort`, `usort`, `uasort`, `natsort`, `natcasesort` and
    /// `array_multisort`.
    ///
    /// # The four options
    ///
    /// * **`by`** extracts the value each entry is *compared by*, receiving
    ///   `($value, $key)` like every other `Core\Arr` callback. It is called
    ///   exactly once per entry, before any comparison — decorate-sort-
    ///   undecorate — so an expensive extractor costs `n` calls rather than
    ///   the `n log n` a comparator doing the same work would.
    /// * **`order`** is `Core\Arr::Order::Asc` (the default) or `Core\Arr::Order::Desc`.
    ///   `Desc` reverses the *comparison*, not the result, so equal entries
    ///   keep their original relative order either way.
    /// * **`comparator`** replaces the natural ordering with `($a, $b): int`,
    ///   negative/zero/positive — `usort`'s callback, unchanged.
    /// * **`preserveKeys`** defaults to `false`, so the result is renumbered
    ///   `0..n-1` (PHP's `sort`/`usort`); `true` keeps each entry's key (PHP's
    ///   `asort`/`uasort`). That option is the whole of the difference the
    ///   `a`-prefixed half of PHP's roster spelled into eight extra names.
    ///
    /// **`by` and `comparator` compose** rather than conflicting: `by` decides
    /// *what* is compared and `comparator` decides *how*, so a comparator sees
    /// the extracted keys when both are given. No combination of the four is
    /// refused, which is one fewer rule than a caller would otherwise have to
    /// remember and costs nothing to allow.
    ///
    /// # The sort is stable, and there are two of them
    ///
    /// Stable, like every PHP 8 sort. Without a `comparator`, a subject whose
    /// compared values all sit in one row of [`compare_values`]'s table — all
    /// `int`/`uint`, all `float`, all `string`, all `bool` or all `null` — can
    /// never throw, and [`crate::sort`] hands it to `brainsort` as a key sort;
    /// that module owns the key mapping, the proof that the permutation is
    /// the same one, and what the call spends. Everything else runs the
    /// hand-written bottom-up [`merge_sort`] over an index permutation rather
    /// than `slice::sort_by`, for one reason: a comparison there can **fail**
    /// — the callback can throw, and two values of incomparable types are a
    /// throw of this member's own. Rust's sorts take an infallible comparator,
    /// so the alternatives were swallowing the fault until the sort finished
    /// (leaving a comparator that is no longer a total order, which those
    /// sorts are documented to be allowed to panic on) or this. It costs one
    /// `Vec<usize>` of scratch space, which
    /// `rule:programs/memory-priority`'s ordering buys without discussion.
    ///
    /// # Natural ordering, and where it diverges from PHP
    ///
    /// [`compare_values`] owns the table. The one deliberate divergence:
    /// **two `string`s always compare bytewise**, never numerically. PHP
    /// compares `"10"` and `"9"` as numbers, which is the same
    /// changes-type-by-itself behaviour
    /// `rule:types/declaration` rejects
    /// everywhere else; a caller who wants a numeric order over numeric
    /// strings writes `{ by: ... }` and says so.
    ///
    /// An `array<T>` of objects sorts under
    /// `rule:classes/comparable`'s `compareTo`,
    /// which [`compare_values`] reaches through the class's own descriptor —
    /// a class that does not implement `Comparable` is the throw naming the
    /// interface, exactly as `<` on two of its instances is a compile error,
    /// and two objects of different classes are a `LogicError`.
    /// Objects are never the key sort's row, so they always take
    /// [`merge_sort`], whose comparison is the fallible one they need.
    fn nvs_core_arr_sort(ctx, args: [5])-> (Vec<usize>, bool), owns NvsArray {
        let base = held_subject(args, "sort")?;
        let by = optional_callback(&args[1], "sort", "by")?;
        let descending = match args[2].as_int() {
            Some(0) => false,
            Some(1) => true,
            _ => {
                // Unreachable from source: `order` is
                // `CoreTy::Enum(r"Core\Arr::Order")` in `SORT_OPTIONS`, so a value
                // that is no case is `E0401: expected 'Core\Arr::Order', found …`
                // at the checker — probed with a `mixed` binding and with the
                // bare `int` literal `1`, which is the near miss worth
                // checking because the discriminant compiled code writes for a
                // case is exactly an integer. `Core\Str::normalize`'s
                // `normal_form_of` is the same judgement, stated in full.
                return Err(Fault::fatal(format!(
                    "Core\\Arr::sort expected a `Core\\Arr::Order` case for `order`, got tag {} \
                     value {}",
                    args[2].tag_byte(),
                    args[2].bits()
                )));
            }
        };
        let comparator = optional_callback(&args[3], "sort", "comparator")?;
        // Unreachable from source: `preserveKeys` is `CoreTy::Bool` in
        // `SORT_OPTIONS`, so `E0401: expected 'bool', found 'mixed'` refuses
        // the call before the option list compiled code writes is built.
        let preserve_keys = args[4].as_bool().ok_or_else(|| {
            Fault::fatal(format!(
                "Core\\Arr::sort expected {:?} for `preserveKeys`, got tag {}",
                Tag::Bool,
                args[4].tag_byte()
            ))
        })?;

        // Whether the decorating walk reads a key: only for a `by` callable
        // that declared a parameter to receive one. The result's keys are
        // [`apply_permutation`]'s, so `sort($list)` reads none here.
        let by_wants_key = KeyArg::of_optional(by, 1)?;
        let needs_keys = by_wants_key.wanted();

        // Every entry, in insertion order. Both halves are *borrowed* from the
        // subject: a `SlotKey::Str` is released by its own `NvsStr` drop, and
        // the values belong to the array, which outlives this call.
        // The walk polls the deadline: a CPU limit that passed in the previous
        // sort's reorder is seen here, not only once the key sort starts.
        let count = base.count();
        let (named, extracted) = (
            if needs_keys { count } else { 0 },
            if by.is_some() { count } else { 0 },
        );
        ask(
            count
                .saturating_add(extracted)
                .saturating_mul(size_of::<Value>())
                .saturating_add(named.saturating_mul(size_of::<SlotKey>())),
            "sort",
        )?;
        let mut keys: Vec<SlotKey> = Vec::with_capacity(named);
        let mut values: Vec<Value> = Vec::with_capacity(count);
        let mut walk = nvs_runtime::DeadlineBatch::new(ctx);
        let mut from = 0usize;
        while let Some(slot) = base.next_slot(from) {
            from = slot + 1;
            if walk.stopped() {
                break;
            }
            if needs_keys {
                keys.push(
                    base.slot_key(slot)
                        .expect("next_slot only names live entries"),
                );
            }
            values.push(
                base.value_at(slot)
                    .expect("next_slot only names live entries"),
            );
        }
        walk.finish(ctx, r"Core\Arr::sort")?;

        // Decorate. Dropped by the guard on every exit path below, including
        // a throw out of the extractor itself.
        let mut sort_keys = Extracted(Vec::with_capacity(extracted));
        if let Some(by) = by {
            for (index, value) in values.iter().enumerate() {
                let extracted = if needs_keys {
                    let key_arg = by_wants_key.build(&keys[index]);
                    let extracted = nvs_runtime::call_callable(ctx, by, &[*value, key_arg.get()]);
                    drop(key_arg);
                    extracted
                } else {
                    nvs_runtime::call_callable(ctx, by, &[*value])
                };
                sort_keys.0.push(extracted?);
            }
        }

        // What the comparison actually reads: the extracted keys where `by`
        // was given, the entries themselves otherwise.
        let compared: &[Value] = if by.is_some() { &sort_keys.0 } else { &values };
        let positions = values.len().saturating_mul(size_of::<usize>());
        ask(positions, "sort")?;
        let mut permutation: Vec<usize> = (0..values.len()).collect();
        // The key sort where it applies, the merge sort otherwise — and a
        // comparator is always the merge sort, because it can throw. The key
        // sort polls the deadline and leaves the subject as it was on a stop.
        let sorted = comparator.is_none()
            && crate::sort::natural(
                ctx,
                r"Core\Arr::sort",
                &mut permutation,
                compared,
                descending,
            )?;
        let mut compare = |left: usize, right: usize| -> Result<std::cmp::Ordering, Fault> {
            let ordering = match comparator {
                Some(comparator) => {
                    let verdict = nvs_runtime::call_callable(
                        ctx,
                        comparator,
                        &[compared[left], compared[right]],
                    )?;
                    #[expect(
                        unsafe_code,
                        reason = "the verdict is a fresh value this frame \
                                  owns; a comparator returning a heap value \
                                  would otherwise leak one reference per \
                                  comparison"
                    )]
                    let verdict = unsafe { OwnedValue::from_raw(verdict) };
                    let sign = comparator_sign(verdict.get(), "sort");
                    drop(verdict);
                    sign?
                }
                None => {
                    compare_values(ctx, &compared[left], &compared[right], r"Core\Arr::sort")?
                }
            };
            Ok(if descending { ordering.reverse() } else { ordering })
        };
        if !sorted {
            // The merge sort's one buffer.
            ask(positions, "sort")?;
            merge_sort(&mut permutation, &mut compare)?;
        }
        Ok((permutation, preserve_keys))
    } apply(plan, subject) {
        let (permutation, preserve_keys) = plan;
        apply_permutation(&permutation, !preserve_keys, subject)
    }
}

/// Puts the entry at position `plan[i]` at position `i`. This is the `apply`
/// of `reverse`, `sort` and `sortByKey`, whose `check` decides the order
/// before anything changes. `renumber` makes the result a list. Otherwise
/// each entry keeps its key, and the result keeps the subject's append
/// counter.
///
/// The subject is reordered in O(n) moves ([`NvsArray::permute`]). A shared
/// one is copied in its own order first, and the copy is reordered. Nothing
/// here polls the request's deadline, so it has to be short, and two passes
/// that each write in order are shorter than one that reads and appends in
/// the new order.
///
/// **What it spends:** the copy of a shared subject, and beside it the second
/// table `permute` gathers into while it runs, 16 bytes for each entry of a
/// list. Both are asked of the memory limit first. A refusal ends the request,
/// so the subject is then returned in the order it has.
fn apply_permutation(plan: &[usize], renumber: bool, subject: NvsArray) -> Value {
    let mut subject = subject;
    let afforded = if subject.is_sole() {
        // An entry of a map is its key and its value.
        let gathered = plan.len().saturating_mul(2 * size_of::<Value>());
        nvs_runtime::budget::affords(gathered)
    } else {
        subject.affords_write()
    };
    if !afforded {
        return Value::array(subject);
    }
    let ordered = subject.permute(plan, renumber);
    debug_assert!(ordered, "a check's plan is a permutation of the positions");
    Value::array(subject)
}

nvs_runtime::nvs_helper! {
    /// `Core\Arr::sortByKey(array<T> $a, { order?: Order, comparator?: callable,
    /// keys?: array<int|uint|string> }): array<T>` — the second ordering member,
    /// replacing `ksort`, `krsort` and `uksort`.
    ///
    /// A second entry point into [`nvs_core_arr_sort`]'s machinery rather than
    /// a second sort: the same two stable sorts over an index permutation —
    /// [`crate::sort`]'s key sort over the keys' bytes when no comparator was
    /// given, the [`merge_sort`] under one — with the *keys* compared instead
    /// of a `by` callable's answers. What differs is only what the comparison
    /// reads.
    ///
    /// # Why the bag has no `preserveKeys` and no `by`
    ///
    /// **There is no `preserveKeys`.** A sort by key that renumbered would
    /// have discarded the very thing it ordered on, so this member preserves
    /// keys unconditionally — PHP's `ksort` family has no `k`-less spelling
    /// either. **There is no `by`**, because the thing compared is already the
    /// key; a caller wanting to order by something derived from the key writes
    /// `comparator`, which receives the two keys.
    ///
    /// # The natural order is a byte compare
    ///
    /// `rule:types/arrays` makes
    /// every stored key a `string` — `arr-keys-are-always-strings.nvst` pins
    /// it — so there is no mixed-type case for [`compare_values`] to
    /// arbitrate and the default ordering is `[u8]`'s. That means `"10"`
    /// sorts before `"9"`, which is `ksort`'s `SORT_STRING` behaviour rather
    /// than its default `SORT_REGULAR`: comparing two strings numerically is
    /// the changes-type-by-itself reading [`nvs_core_arr_sort`] rejects for
    /// values, and a key sort is the same question. A caller wanting numeric
    /// order over numeric keys writes a `comparator` and says so.
    ///
    /// `order` reverses the comparison rather than the result, so equal keys
    /// keep their insertion order under either — the same rule, and the same
    /// stability, as the value sort.
    ///
    /// # `keys` is a sort that never compares
    ///
    /// `keys` states an order as a rank: each listed key ranks by its first
    /// place in the list, and every unlisted key ranks after all of them, equal
    /// to the others. Stability and `order` then mean what they mean for every
    /// other sort, so `Desc` puts the unlisted keys first in their current
    /// order and the listed ones from last to first. A listed key the subject
    /// lacks is skipped. [`ranked_by_list`] does it with no comparison and no
    /// callback, in O(n + k).
    ///
    /// **`keys` with `comparator` throws `LogicError`.** Each one says how keys
    /// are ordered, so a call with both has two answers. No `Core` options bag
    /// has a way to make two options exclusive at the checker, so the call is
    /// where it is refused.
    fn nvs_core_arr_sort_by_key(ctx, args: [4])-> Vec<usize>, owns NvsArray {
        let base = held_subject(args, "sortByKey")?;
        let descending = match args[1].as_int() {
            Some(0) => false,
            Some(1) => true,
            _ => {
                // Unreachable from source for the reason `nvs_core_arr_sort`'s
                // own `order` arm states, on the same two probes: this
                // option is `CoreTy::Enum(r"Core\Arr::Order")` in
                // `SORT_BY_KEY_OPTIONS`, and both a `mixed` binding and the
                // bare `int` literal `1` are `E0401` at the checker.
                return Err(Fault::fatal(format!(
                    "Core\\Arr::sortByKey expected a `Core\\Arr::Order` case for `order`, got tag {} \
                     value {}",
                    args[1].tag_byte(),
                    args[1].bits()
                )));
            }
        };
        let comparator = optional_callback(&args[2], "sortByKey", "comparator")?;
        let listed = match args[3].tag() {
            Some(Tag::Null) => None,
            // Unreachable from source: `keys` is `array<int|uint|string>` in
            // `SORT_BY_KEY_OPTIONS`, so anything else is `E0401` at the
            // checker — [`nvs_core_arr_count`]'s guard states the judgement.
            _ => Some(borrowed(args[3].array_ptr().ok_or_else(|| {
                Fault::fatal(format!(
                    "Core\\Arr::sortByKey expected {:?} or nothing for `keys`, got tag {}",
                    Tag::Array,
                    args[3].tag_byte()
                ))
            })?)),
        };
        if listed.is_some() && comparator.is_some() {
            return Err(Fault::thrown_as(
                ThrownClass::Logic,
                "Core\\Arr::sortByKey takes `keys` or `comparator`, not both",
            ));
        }

        // Every key, in insertion order. Each is a reference of this frame's
        // own, released by its `NvsStr` drop.
        ask(
            base.count().saturating_mul(size_of::<NvsStr>()),
            "sortByKey",
        )?;
        let mut keys: Vec<NvsStr> = Vec::with_capacity(base.count());
        let mut from = 0usize;
        while let Some(slot) = base.next_slot(from) {
            from = slot + 1;
            keys.push(
                base.key_at(slot)
                    .expect("next_slot only names live entries"),
            );
        }

        // The permutation, and beside it the second list of positions that a
        // ranking or the merge sort keeps. The keys' own strings are made by
        // now, so the ask counts them.
        let positions = keys.len().saturating_mul(2 * size_of::<usize>());
        ask(positions, "sortByKey")?;
        let mut permutation: Vec<usize> = match &listed {
            Some(listed) => ranked_by_list(listed, &keys, descending)?,
            None => (0..keys.len()).collect(),
        };
        // With no list and no comparator, the key sort orders the keys' bytes
        // here. It polls the deadline and leaves the subject as it was on a stop.
        if listed.is_none() && comparator.is_none() {
            crate::sort::by_bytes(
                ctx,
                r"Core\Arr::sortByKey",
                &mut permutation,
                &keys,
                descending,
            )?;
        }
        let mut compare = |left: usize, right: usize| -> Result<std::cmp::Ordering, Fault> {
            let ordering = match comparator {
                Some(comparator) => {
                    // One reference each for the duration of the call: the
                    // keys belong to `keys`, and a comparator called
                    // `n log n` times would otherwise leak that many.
                    #[expect(clippy::disallowed_methods, reason = "an array key is a `string`")]
                    let left_arg = OwnedValue::str(keys[left].clone());
                    #[expect(clippy::disallowed_methods, reason = "an array key is a `string`")]
                    let right_arg = OwnedValue::str(keys[right].clone());
                    let verdict = nvs_runtime::call_callable(
                        ctx,
                        comparator,
                        &[left_arg.get(), right_arg.get()],
                    );
                    drop(left_arg);
                    drop(right_arg);
                    #[expect(
                        unsafe_code,
                        reason = "the verdict is a fresh value this frame \
                                  owns; a comparator returning a heap value \
                                  would otherwise leak one reference per \
                                  comparison"
                    )]
                    let verdict = unsafe { OwnedValue::from_raw(verdict?) };
                    let sign = comparator_sign(verdict.get(), "sortByKey");
                    drop(verdict);
                    sign?
                }
                None => keys[left].as_bytes().cmp(keys[right].as_bytes()),
            };
            Ok(if descending { ordering.reverse() } else { ordering })
        };
        // A `keys` call's permutation is already in its final order, and the
        // key sort above has already ordered a call with no comparator.
        if listed.is_none() && comparator.is_some() {
            merge_sort(&mut permutation, &mut compare)?;
        }

        Ok(permutation)
    } apply(permutation, subject) {
        apply_permutation(&permutation, false, subject)
    }
}

/// The order of `keys` under `sortByKey`'s `keys` option, as indexes into
/// `keys`: the listed keys `keys` has, in the list's order, then every other
/// key in its current order. `descending` reverses the ranking, so the other
/// keys come first and the listed ones from last to first.
///
/// One map from each listed key to its rank, one walk of `keys` that drops
/// each entry into its rank's place or the unlisted run, and no comparison.
/// The map is `std`'s SipHash one because a listed key may come from a
/// request. **Memory:** one handle per listed entry, that map, and one place
/// per distinct listed key, per call, asked of the memory limit first and
/// freed when the call returns.
fn ranked_by_list(
    listed: &NvsArray,
    keys: &[NvsStr],
    descending: bool,
) -> Result<Vec<usize>, Fault> {
    // The listed array is the caller's argument and outlives the call, so its
    // strings are borrowed for the length of the call, through these handles.
    let count = listed.count();
    let handles = size_of::<Value>() + size_of::<Option<usize>>();
    let ranks =
        nvs_runtime::budget::table_bytes(count, size_of::<(std::borrow::Cow<'_, [u8]>, usize)>());
    let positions = keys.len().saturating_mul(2 * size_of::<usize>());
    ask(
        count
            .saturating_mul(handles)
            .saturating_add(ranks)
            .saturating_add(positions),
        "sortByKey",
    )?;
    let mut values: Vec<Value> = Vec::with_capacity(count);
    let mut from = 0usize;
    while let Some(slot) = listed.next_slot(from) {
        from = slot + 1;
        values.push(
            listed
                .value_at(slot)
                .expect("next_slot only names live entries"),
        );
    }
    let mut rank_of: std::collections::HashMap<std::borrow::Cow<'_, [u8]>, usize> =
        std::collections::HashMap::with_capacity(values.len());
    for value in &values {
        let bytes = match key_bytes(value, "sortByKey")? {
            KeyBytes::Borrowed(bytes) => std::borrow::Cow::Borrowed(bytes),
            rendered @ KeyBytes::Rendered { .. } => {
                ask(rendered.len(), "sortByKey")?;
                std::borrow::Cow::Owned(rendered.to_vec())
            }
        };
        // A key listed twice keeps its first place.
        let next = rank_of.len();
        rank_of.entry(bytes).or_insert(next);
    }

    let mut places: Vec<Option<usize>> = vec![None; rank_of.len()];
    let mut unlisted: Vec<usize> = Vec::with_capacity(keys.len());
    for (index, key) in keys.iter().enumerate() {
        match rank_of.get(key.as_bytes()) {
            Some(&rank) => places[rank] = Some(index),
            None => unlisted.push(index),
        }
    }
    let mut order = Vec::with_capacity(keys.len());
    if descending {
        order.extend(unlisted);
        order.extend(places.into_iter().rev().flatten());
    } else {
        order.extend(places.into_iter().flatten());
        order.extend(unlisted);
    }
    Ok(order)
}

/// One optional callback option: the callable it names, or `None` for the
/// `Tag::Null` an omitting call site passes.
///
/// `nvs_stdlib::registry::Const::Null` owns why "not given" is spelled that
/// way rather than as a value of the option's own type.
fn optional_callback(value: &Value, member: &str, option: &str) -> Result<Option<Value>, Fault> {
    match value.tag() {
        Some(Tag::Null) => Ok(None),
        Some(Tag::Object) => Ok(Some(*value)),
        _ => Err(Fault::fatal(format!(
            "Core\\Arr::{member} expected a callable or nothing for `{option}`, got tag {}",
            value.tag_byte()
        ))),
    }
}

/// A comparator's verdict as an [`std::cmp::Ordering`], for a member of this
/// class — [`crate::ordering::comparator_sign`] qualified with the class name,
/// which every call site here would otherwise spell out.
fn comparator_sign(verdict: Value, member: &str) -> Result<std::cmp::Ordering, Fault> {
    crate::ordering::comparator_sign(verdict, &format!("Core\\Arr::{member}"))
}

/// A stable, bottom-up merge sort over `permutation`, with a comparison that
/// may fail.
///
/// Bottom-up rather than recursive so the scratch buffer is allocated once,
/// and over an index permutation rather than the values so nothing is moved
/// twice. [`nvs_core_arr_sort`] owns why this exists at all instead of
/// `slice::sort_by`.
pub(crate) fn merge_sort<F>(permutation: &mut [usize], compare: &mut F) -> Result<(), Fault>
where
    F: FnMut(usize, usize) -> Result<std::cmp::Ordering, Fault>,
{
    let len = permutation.len();
    if len < 2 {
        return Ok(());
    }
    let mut buffer = vec![0usize; len];
    let mut width = 1;
    while width < len {
        let mut start = 0;
        while start < len {
            let middle = (start + width).min(len);
            let end = (start + 2 * width).min(len);
            merge(
                &permutation[start..middle],
                &permutation[middle..end],
                &mut buffer[start..end],
                compare,
            )?;
            start = end;
        }
        permutation.copy_from_slice(&buffer);
        width *= 2;
    }
    Ok(())
}

/// Merges two already-sorted runs into `out`, taking from `left` on a tie —
/// which is the whole of what makes the sort stable.
fn merge<F>(
    left: &[usize],
    right: &[usize],
    out: &mut [usize],
    compare: &mut F,
) -> Result<(), Fault>
where
    F: FnMut(usize, usize) -> Result<std::cmp::Ordering, Fault>,
{
    let (mut i, mut j, mut k) = (0usize, 0usize, 0usize);
    while i < left.len() && j < right.len() {
        if compare(left[i], right[j])? == std::cmp::Ordering::Greater {
            out[k] = right[j];
            j += 1;
        } else {
            out[k] = left[i];
            i += 1;
        }
        k += 1;
    }
    // Exactly one of the two runs still has entries, but which one is not
    // known here — so each remainder is copied into its own length rather than
    // into "the rest of `out`".
    let remaining = left.len() - i;
    out[k..k + remaining].copy_from_slice(&left[i..]);
    out[k + remaining..].copy_from_slice(&right[j..]);
    Ok(())
}

// ============================================================================
// Absence — the members that answer `?T`
// ============================================================================

/// The subject array of a member whose first parameter is one, as the safe
/// handle the walking members want.
///
/// Every member below decodes its subject the same way, so it is one function
/// rather than the same seven lines per helper — see [`borrowed`] for why the
/// handle it returns is never dropped.
fn subject(args: &[Value], member: &str) -> Result<std::mem::ManuallyDrop<NvsArray>, Fault> {
    let array = args[0].array_ptr().ok_or_else(|| {
        Fault::fatal(format!(
            "Core\\Arr::{member} expected {:?}, got tag {}",
            Tag::Array,
            args[0].tag_byte()
        ))
    })?;
    Ok(borrowed(array))
}

/// [`subject`] for an `array` parameter that is **not** the first — named by
/// its position, since the message can no longer say "the subject" and mean
/// something.
///
/// Three members take a second array today (`fromKeysAndValues`'s two,
/// `replaceRange`'s replacement), which is what makes this one function rather
/// than the same seven lines each.
fn array_at(
    value: &Value,
    member: &str,
    position: &str,
) -> Result<std::mem::ManuallyDrop<NvsArray>, Fault> {
    let array = value.array_ptr().ok_or_else(|| {
        Fault::fatal(format!(
            "Core\\Arr::{member} expected {:?} for {position}, got tag {}",
            Tag::Array,
            value.tag_byte()
        ))
    })?;
    Ok(borrowed(array))
}

/// The value at `slot` as a fresh reference this frame owns — what a `?T`
/// answer has to be.
///
/// [`NvsArray::value_at`] *borrows*, and a returned value belongs to the
/// caller, so every one of these members retains before it answers. The
/// [`Value::null`] answer needs no counterpart: `Tag::Null` releases to
/// nothing.
fn owned_value_at(subject: &NvsArray, slot: usize) -> Value {
    let value = subject
        .value_at(slot)
        .expect("next_slot only names live entries");
    #[expect(
        unsafe_code,
        reason = "the entry is owned by the subject array, which outlives this \
                  call, so the value handed back needs a reference of its own"
    )]
    let value = unsafe { OwnedValue::retained(value) };
    value.into_raw()
}

/// The key at `slot` as a `?string` answer — already a fresh reference, since
/// [`NvsArray::key_at`] clones.
#[expect(clippy::disallowed_methods, reason = "an array key is a `string`")]
fn owned_key_at(subject: &NvsArray, slot: usize) -> Value {
    Value::str(
        subject
            .key_at(slot)
            .expect("next_slot only names live entries"),
    )
}

/// How a callback takes the key of each entry, read once per walk off the
/// callable: not at all, as a `string`, or as a case of an enum.
///
/// A callback that declares fewer parameters than the key's position is never
/// handed one, as this module's doc says. A callback that declares its key as
/// an enum `E` or `?E` gets the key of an `array<E, T>` as the case, since
/// every key of that array is one (`rule:types/arrays`). A key that is not the
/// enum's integer in decimal is handed on as its `string`, and the callback's
/// parameter check throws for it, as it did before.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum KeyArg {
    /// The callback declares no parameter at the key's position.
    Skip,
    /// The key as a `string`.
    Text,
    /// The key as a case of an enum whose cases have this tag.
    Case(Tag),
}

impl KeyArg {
    /// How `callable` takes a key at parameter `position`.
    fn of(callable: Value, position: usize) -> Result<Self, Fault> {
        if nvs_runtime::callable_arity(callable)? <= position {
            return Ok(Self::Skip);
        }
        Ok(
            match nvs_runtime::callable_param_enum(callable, position)? {
                Some(tag) => Self::Case(tag),
                None => Self::Text,
            },
        )
    }

    /// How an optional callback takes a key, `Skip` where there is none.
    fn of_optional(callable: Option<Value>, position: usize) -> Result<Self, Fault> {
        callable.map_or(Ok(Self::Skip), |callable| Self::of(callable, position))
    }

    /// Whether a key is built at all.
    fn wanted(self) -> bool {
        self != Self::Skip
    }

    /// `key` as the callback takes it, as one reference the caller owns. A
    /// case allocates nothing. A `string` key of a list renders its decimal.
    fn build(self, key: &SlotKey) -> OwnedValue {
        if let Self::Case(tag) = self
            && let Some(case) = key.as_case(tag)
        {
            #[expect(
                unsafe_code,
                reason = "an enum case is a fresh value with no heap payload, \
                          so this frame owns all of it"
            )]
            let case = unsafe { OwnedValue::from_raw(case) };
            return case;
        }
        #[expect(clippy::disallowed_methods, reason = "an array key is a `string`")]
        OwnedValue::str(key.to_str())
    }

    /// The key at `slot` of `subject`, as [`Self::build`] gives it.
    fn at(self, subject: &NvsArray, slot: usize) -> OwnedValue {
        self.build(
            &subject
                .slot_key(slot)
                .expect("next_slot only names live entries"),
        )
    }
}

/// `callback($value, $key)`, where `key` reads the key only when `want` says
/// the callback takes one. A callback that declares one parameter gets
/// `($value)` alone, and no key is built for it.
///
/// `want` is read once per walk with [`KeyArg::of`], as this module's doc says.
/// `arguments` is `Proven` for a parameter the row declares with a signature,
/// and `Unknown` for a `by` option ([`nvs_runtime::call_callable_at`]).
fn call_with_key(
    ctx: &mut nvs_runtime::Ctx,
    callback: Value,
    want: KeyArg,
    arguments: nvs_runtime::TypeArguments,
    value: Value,
    key: impl FnOnce() -> SlotKey,
) -> Result<OwnedValue, Fault> {
    let answer = if want.wanted() {
        // One reference for the duration of the call, released right after:
        // `call_callable` takes its own.
        let key_arg = want.build(&key());
        let given = [value, key_arg.get()];
        let answer = nvs_runtime::call_callable_at(ctx, callback, &given, arguments);
        drop(key_arg);
        answer
    } else {
        nvs_runtime::call_callable_at(ctx, callback, &[value], arguments)
    };
    #[expect(
        unsafe_code,
        reason = "`call_callable` returns one fresh reference, which this \
                  frame owns"
    )]
    let answer = unsafe { OwnedValue::from_raw(answer?) };
    Ok(answer)
}

/// The first slot `predicate` answers truthily for, or `None`.
///
/// Shared by all four predicate members below — `find` and `findKey` read a
/// different half of the same entry, `any` asks only whether there was one,
/// and `all` asks the same question of the *negated* predicate. Every one of
/// them stops at the first match, which is what makes them one walk.
///
/// The callback receives `($value, $key)` and may declare fewer parameters,
/// the same rule and the same `nvs_runtime::call_callable` trimming
/// [`nvs_core_arr_filter`] documents; the retain/release around the key
/// argument and around the verdict are that member's too, and for the same
/// reasons.
fn find_slot(
    ctx: &mut nvs_runtime::Ctx,
    subject: &NvsArray,
    predicate: Value,
    negate: bool,
) -> Result<Option<usize>, Fault> {
    let want = KeyArg::of(predicate, 1)?;
    let mut from = 0usize;
    while let Some(slot) = subject.next_slot(from) {
        from = slot + 1;
        let value = subject
            .value_at(slot)
            .expect("next_slot only names live entries");
        let verdict = call_with_key(ctx, predicate, want, Proven, value, || {
            subject
                .slot_key(slot)
                .expect("next_slot only names live entries")
        })?;
        let truthy = nvs_runtime::value_truthy(verdict.get());
        drop(verdict);
        if truthy != negate {
            return Ok(Some(slot));
        }
    }
    Ok(None)
}

nvs_runtime::nvs_helper! {
    /// `Core\Arr::first(array<T> $a): ?T` — the value of the first entry in
    /// insertion order, replacing PHP's `reset`, `current` and
    /// `$a[array_key_first($a)]`.
    ///
    /// The first `Core` member to answer `?T`. The empty array is `null`, not
    /// a throw: `rule:core-api/shape-rules` R5 makes `?T` the absence spelling and R4's throw is
    /// for a *failure*, which asking a possibly-empty array for its first
    /// entry is not. This costs one thing — over an
    /// `array<?T>` the answer cannot tell "absent" from "present and null",
    /// which `isEmpty` answers directly.
    ///
    /// PHP's three spellings all move or read an internal array pointer;
    /// there is none here, because a cursor inside a copy-on-write *value* is
    /// incoherent.
    fn nvs_core_arr_first(_ctx, args: [1]) {
        let subject = subject(args, "first")?;
        Ok(match subject.next_slot(0) {
            Some(slot) => owned_value_at(&subject, slot),
            None => Value::null(),
        })
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Arr::last(array<T> $a): ?T` — the value of the last entry in
    /// insertion order, replacing PHP's `end` and `$a[array_key_last($a)]`.
    ///
    /// [`nvs_core_arr_first`]'s own docs own the `null`-for-empty rule.
    ///
    /// [`NvsArray::last_slot`] names the last entry: one step on a list, and
    /// on a map a walk back past the holes at its end, which compaction
    /// bounds. So a stack read with this and cut with `withoutLast` costs
    /// each step O(1).
    fn nvs_core_arr_last(_ctx, args: [1]) {
        let subject = subject(args, "last")?;
        Ok(match subject.last_slot() {
            Some(slot) => owned_value_at(&subject, slot),
            None => Value::null(),
        })
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Arr::firstKey(array<T> $a): ?string` — the first entry's key,
    /// replacing PHP's `array_key_first` and `key`.
    ///
    /// `?string` and never `?int`: `rule:types/arrays` stores every key as a string,
    /// and `Core\Arr::keys` already answers `array<string>` for the same
    /// reason — a member that guessed a key's "original" type would be the
    /// key-type-dependent behaviour `rule:types/array-combination` removes.
    fn nvs_core_arr_first_key(_ctx, args: [1]) {
        let subject = subject(args, "firstKey")?;
        Ok(match subject.next_slot(0) {
            Some(slot) => owned_key_at(&subject, slot),
            None => Value::null(),
        })
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Arr::lastKey(array<T> $a): ?string` — the last entry's key,
    /// replacing PHP's `array_key_last`.
    ///
    /// [`nvs_core_arr_first_key`] owns why the answer is a `string`, and
    /// [`nvs_core_arr_last`] how the last entry is found.
    fn nvs_core_arr_last_key(_ctx, args: [1]) {
        let subject = subject(args, "lastKey")?;
        Ok(match subject.last_slot() {
            Some(slot) => owned_key_at(&subject, slot),
            None => Value::null(),
        })
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Arr::find(array<T> $a, callable $predicate): ?T` — the first
    /// value the predicate answers truthily for, replacing PHP's `array_find`.
    ///
    /// `null` when nothing matches, on [`nvs_core_arr_first`]'s terms. The
    /// walk stops at the first match, so the predicate is called once per
    /// entry *up to* it and never after — which is the property that makes
    /// this different from `filter` plus `first`, and the reason both members
    /// exist.
    fn nvs_core_arr_find(ctx, args: [2]) {
        let subject = held_subject(args, "find")?;
        Ok(match find_slot(ctx, &subject, args[1], false)? {
            Some(slot) => owned_value_at(&subject, slot),
            None => Value::null(),
        })
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Arr::findKey(array<T> $a, callable $predicate): ?string` — the
    /// key of the first entry the predicate answers truthily for, replacing
    /// PHP's `array_find_key`.
    ///
    /// [`nvs_core_arr_find`] owns the walk; [`nvs_core_arr_first_key`] owns
    /// why the answer is a `string`.
    fn nvs_core_arr_find_key(ctx, args: [2]) {
        let subject = held_subject(args, "findKey")?;
        Ok(match find_slot(ctx, &subject, args[1], false)? {
            Some(slot) => owned_key_at(&subject, slot),
            None => Value::null(),
        })
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Arr::any(array<T> $a, callable $predicate): bool` — whether any
    /// entry satisfies the predicate, replacing PHP's `array_any`.
    ///
    /// Short-circuits at the first match, and is `false` over an empty array.
    fn nvs_core_arr_any(ctx, args: [2]) {
        let subject = held_subject(args, "any")?;
        let found = find_slot(ctx, &subject, args[1], false)?;
        Ok(Value::bool(found.is_some()))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Arr::all(array<T> $a, callable $predicate): bool` — whether every
    /// entry satisfies the predicate, replacing PHP's `array_all`.
    ///
    /// The same walk as [`nvs_core_arr_any`] against the *negated* predicate:
    /// "every entry matches" is "no entry fails", so it short-circuits at the
    /// first failure. `true` over an empty array, which is the vacuous answer
    /// PHP's own `array_all` gives.
    fn nvs_core_arr_all(ctx, args: [2]) {
        let subject = held_subject(args, "all")?;
        let failed = find_slot(ctx, &subject, args[1], true)?;
        Ok(Value::bool(failed.is_none()))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Arr::contains(array<T> $haystack, T $needle): bool` — whether any
    /// entry is the needle, replacing PHP's `in_array`.
    ///
    /// **Always strict.** `in_array`'s default is a loose comparison, so
    /// `in_array("abc", [0])` is `true` in PHP versions before 8.0 and
    /// `in_array(0, ["a"])` still surprises people; this member is always
    /// strict and there is no third argument to
    /// forget. What "strict" means is `nvs_runtime::value_identical`, whose
    /// own module docs own every row of it, including the two that differ
    /// from a naive bit comparison (`0.0` and `-0.0` are one value, `NaN` is
    /// identical to nothing) and the one that diverges from PHP's `===`:
    /// `int`, `uint`, `float` and `decimal` are **one numeric domain**, so
    /// `contains([1.0], 1)` is `true` where `in_array(1, [1.0], true)` is
    /// `false`. That is `rule:expressions/equality-semantics`'s numeric row, and taking it here is what
    /// keeps this member and the `==` operator one comparison rather than two.
    fn nvs_core_arr_contains(_ctx, args: [2]) {
        let subject = subject(args, "contains")?;
        Ok(Value::bool(slot_of(&subject, args[1]).is_some()))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Arr::keyOf(array<T> $haystack, T $needle): ?string` — the key of
    /// the first entry that is the needle, replacing PHP's `array_search`.
    ///
    /// `?string` rather than `string|false`: `rule:core-api/shape-rules` R5 makes `?T` the one
    /// absence spelling, which is the whole of what removes `array_search`'s
    /// `=== false` trap — a `0` key and a "not found" answer are the same
    /// value under `==` in PHP, and the reason its manual warns to compare
    /// strictly. [`nvs_core_arr_first_key`] owns why a key is a `string`, and
    /// [`nvs_core_arr_contains`] owns what "is the needle" means.
    ///
    /// The *first* match, in insertion order, exactly as `array_search`
    /// answers the first.
    fn nvs_core_arr_key_of(_ctx, args: [2]) {
        let subject = subject(args, "keyOf")?;
        Ok(match slot_of(&subject, args[1]) {
            Some(slot) => owned_key_at(&subject, slot),
            None => Value::null(),
        })
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Arr::unique(array<T> $a, { by?: callable }): array<T>` — the
    /// entries whose value has not been seen before, replacing PHP's
    /// `array_unique`.
    ///
    /// **The first occurrence of each wins, and keeps its key**, which is
    /// `array_unique`'s own behaviour; the member declares no
    /// `preserveKeys` option, for the reason [`nvs_core_arr_filter`]
    /// gives — a member that renumbered would change what a following
    /// `Core\Arr::keys` answers.
    ///
    /// **Compared by strict identity**, so `1` and `"1"` are two entries.
    /// PHP's default is
    /// `SORT_STRING`, which casts every element to a string and therefore
    /// collapses `0`, `"0"`, `false` and `null` into one. Reproducing that
    /// would make this the one member whose answer depends on a value's
    /// *spelling* rather than its identity.
    ///
    /// `{ by: fn }` names what to compare *by* — the callback receives
    /// `($value, $key)` like every other `Core\Arr` callback, is called
    /// exactly once per entry, and its result rather than the entry is what
    /// identity is asked about. The entry kept is still the entry, not the
    /// extracted key, which is what makes `unique($users, {by: fn($u) =>
    /// $u->email})` mean what it reads as.
    ///
    /// The seen set is a hash set over [`Identity`], not a linear scan:
    /// scanning would make this quadratic, and a quadratic `Core` member over
    /// request-shaped input is a denial of service rather than a slow path.
    /// The cost is one `HashSet` entry per *distinct* value, asked of the
    /// memory limit as the set grows. The deadline is polled before each
    /// entry, because hashing one entry may read tens of thousands of nested
    /// ones.
    ///
    /// A sole subject releases each repeat in place ([`keep_masked`]).
    fn nvs_core_arr_unique(ctx, args: [2])-> Vec<bool>, owns NvsArray {
        let subject = held_subject(args, "unique")?;
        let by = optional_callback(&args[1], "unique", "by")?;
        let by_wants_key = KeyArg::of_optional(by, 1)?;

        // Freed on every exit path, including a throw out of the extractor —
        // see [`Extracted`]. Declared before the set so the values it owns
        // outlive every borrow of them; the set holds only `Value` bits,
        // which own nothing themselves.
        let mut extracted = Extracted(Vec::new());
        let mut seen: std::collections::HashSet<Identity> = std::collections::HashSet::new();
        ask(subject.count(), "unique")?;
        let mut mask = Vec::with_capacity(subject.count());
        let mut from = 0usize;
        while let Some(slot) = subject.next_slot(from) {
            nvs_runtime::poll_deadline(ctx, "Core\\Arr::unique")?;
            let value = subject
                .value_at(slot)
                .expect("next_slot only names live entries");
            from = slot + 1;

            let compared = match by {
                None => value,
                Some(by) => {
                    room_in(&mut extracted.0,"unique")?;
                    let named = call_with_key(ctx, by, by_wants_key, Unknown, value, || {
                        subject
                            .slot_key(slot)
                            .expect("next_slot only names live entries")
                    })?
                    .into_raw();
                    extracted.0.push(named);
                    named
                }
            };

            room_in_set(&seen, "unique")?;
            mask.push(seen.insert(Identity(compared)));
        }
        Ok(mask)
    } apply(mask, subject) {
        keep_masked(&mask, subject)
    }
}

/// Calls `each` with every layer of a combination member's variadic tail, in
/// the order the call wrote them.
///
/// The tail arrives as **one** `array` argument holding the trailing
/// arguments under `"0"`, `"1"`, … — [`crate::registry::CoreTy::Variadic`]
/// owns why — so all four of `rule:types/array-combination`'s members are ordinary two-slot helpers
/// and this is the walk they share. A layer whose tag is not `Tag::Array` is
/// a fatal rather than a skip: the row declares `array<U>`, so meeting
/// anything else means the value did not come through the checker.
fn for_each_layer(
    tail: &Value,
    member: &str,
    mut each: impl FnMut(&NvsArray) -> Result<(), Fault>,
) -> Result<(), Fault> {
    for_each_trailing(tail, member, |value| {
        let layer = value.array_ptr().ok_or_else(|| {
            Fault::fatal(format!(
                "Core\\Arr::{member} expected {:?} for a layer, got tag {}",
                Tag::Array,
                value.tag_byte()
            ))
        })?;
        each(&borrowed(layer))
    })
}

/// Calls `each` with every value of a variadic tail, in the order the call
/// wrote them.
///
/// The tail is **one** `array` argument holding the trailing arguments under
/// `"0"`, `"1"`, … — [`crate::registry::CoreTy::Variadic`] owns why — so a
/// member with one is an ordinary two-slot helper and this is the walk it
/// starts from. The values are *borrowed*: they belong to the tail array,
/// which the calling frame owns for the length of the call, so anything
/// stored out of one takes a reference of its own ([`append_borrowed`]).
/// [`for_each_layer`] is this with each value decoded as an array first.
fn for_each_trailing(
    tail: &Value,
    member: &str,
    mut each: impl FnMut(Value) -> Result<(), Fault>,
) -> Result<(), Fault> {
    let values = tail.array_ptr().ok_or_else(|| {
        Fault::fatal(format!(
            "Core\\Arr::{member} expected {:?} for its trailing arguments, got tag {}",
            Tag::Array,
            tail.tag_byte()
        ))
    })?;
    let values = borrowed(values);
    let mut from = 0usize;
    while let Some(slot) = values.next_slot(from) {
        let value = values
            .value_at(slot)
            .expect("next_slot only names live entries");
        from = slot + 1;
        each(value)?;
    }
    Ok(())
}

/// Copies every entry of `subject` into `out`, key and all — [`copy_entry`]
/// over the whole array.
fn copy_all(subject: &NvsArray, out: &mut NvsArray) {
    let mut from = 0usize;
    while let Some(slot) = subject.next_slot(from) {
        copy_entry(subject, slot, out);
        from = slot + 1;
    }
}

/// Whether the request can afford one more open level on the `stack` of a walk
/// over nested arrays. The nesting is the caller's data, so the stack can take
/// more than the result.
fn affords_level<T>(stack: &Vec<T>) -> bool {
    nvs_runtime::budget::affords_growth(stack.len(), stack.capacity(), 1, size_of::<T>())
}

/// `rule:types/array-combination`'s overlay walk: `layer`'s entries written over `out`, an
/// existing key **replacing in place** and a new key landing at the end.
///
/// The key order falls out of `NvsArray::set` rather than being arranged
/// here — replacing an indexed key leaves its slot where it was, and a new
/// one is pushed — which is what makes `overlay($b, $a)` and
/// `underlay($a, $b)` two operations rather than one with its arguments
/// flipped.
///
/// `deep` is `overlayDeep`'s one extra rule and the only difference between
/// the two members; [`nested_copy`] holds it.
///
/// **An explicit stack rather than recursion**, for [`nvs_core_arr_flatten_deep`]'s
/// reason: the nesting depth is the caller's data, so a native frame per
/// level is a request's own argument deciding how far this process's stack is
/// walked down. A configuration two layers deep and one two hundred thousand
/// deep cost the same here, and what bounds the second is the request's
/// memory ceiling — `rule:programs/memory-priority` — which stops it with an
/// error rather than with the worker and every other request on it. The walk
/// ends at a refused level, and `out` then has a part of the entries. The
/// request ends at its next poll.
fn overlay_into(out: &mut NvsArray, layer: &NvsArray, deep: bool) {
    // Empty for a shallow overlay, which never nests, and one entry per level
    // of a deep one.
    let mut stack: Vec<Frame> = Vec::new();
    let mut from = 0usize;
    loop {
        let step = match stack.last_mut() {
            Some(frame) => write_one(&mut frame.out, &frame.layer, &mut frame.from, deep),
            None => write_one(out, layer, &mut from, deep),
        };
        match step {
            Step::Stored => {}
            Step::Nested(_) if !affords_level(&stack) => return,
            Step::Nested(frame) => stack.push(frame),
            Step::Spent => {
                let Some(frame) = stack.pop() else { break };
                let parent = match stack.last_mut() {
                    Some(above) => &mut above.out,
                    None => &mut *out,
                };
                // `Value::array` takes over the fresh allocation's only
                // reference, and `set` releases whatever it displaces — the
                // array this one was built from.
                parent.set(frame.key, Value::array(frame.out));
            }
        }
    }
}

/// One array [`overlay_into`] is building below the one it was handed.
struct Frame {
    /// The copy of what the parent holds under [`Self::key`], with
    /// [`Self::layer`]'s entries being written into it.
    out: NvsArray,
    /// The key this array is stored under once it is finished.
    key: NvsStr,
    /// The layer's own array under that key, borrowed from the layer, which
    /// the calling frame owns for the length of the call.
    layer: std::mem::ManuallyDrop<NvsArray>,
    /// How far into that layer this frame has read.
    from: usize,
}

/// What one entry of a layer cost [`overlay_into`]'s walk.
enum Step {
    /// The entry was written, and nothing else is owed for it.
    Stored,
    /// Both sides of the key hold a map, so the entry is an array of its own
    /// to build before the walk can store it.
    Nested(Frame),
    /// The layer is read to its end, so the array under it is finished.
    Spent,
}

/// Writes the entry at `from` of `layer` into `out` and moves the cursor past
/// it, or says the layer is spent.
fn write_one(out: &mut NvsArray, layer: &NvsArray, from: &mut usize, deep: bool) -> Step {
    let Some(slot) = layer.next_slot(*from) else {
        return Step::Spent;
    };
    let key = layer
        .key_at(slot)
        .expect("next_slot only names live entries");
    let value = layer
        .value_at(slot)
        .expect("next_slot only names live entries");
    *from = slot + 1;

    if deep && let Some(nested) = nested_copy(out, key.as_bytes(), value) {
        return Step::Nested(Frame {
            out: nested,
            key,
            layer: borrowed(
                value
                    .array_ptr()
                    .expect("nested_copy decoded this value as an array"),
            ),
            from: 0,
        });
    }
    #[expect(
        unsafe_code,
        reason = "the entry is owned by the layer, which outlives this \
                  call, so the copy stored here needs a reference of its own"
    )]
    let value = unsafe { OwnedValue::retained(value) };
    out.set(key, value.into_raw());
    Step::Stored
}

/// The deep half of [`overlay_into`]: the array `value` is written into once
/// it is overlaid onto whatever `out` already has under `key`, or `None`
/// where `rule:types/array-combination`'s test says the right-hand value replaces the left
/// wholesale.
///
/// The test is *both* sides holding an array and **neither** being a list.
/// A list is replaced rather than merged element-wise because element-wise is
/// the surprise in PHP's `array_replace_recursive` — overlaying `[9]` onto
/// `[1, 2, 3]` yielding `[9, 2, 3]` is never what a configuration merge
/// wanted — and [`is_list`] is the predicate so the rule is stated in terms
/// the language already has.
///
/// The result is a fresh array rather than a mutation of the existing one:
/// an Novis array is a copy-on-write *value* (`rule:types/arrays`), so the entry `out`
/// holds may be shared with the caller's own binding and writing through it
/// would be visible there.
fn nested_copy(out: &NvsArray, key: &[u8], value: Value) -> Option<NvsArray> {
    let existing = borrowed(out.get(key)?.array_ptr()?);
    let incoming = borrowed(value.array_ptr()?);
    if is_list(&existing) || is_list(&incoming) {
        return None;
    }
    let mut nested = NvsArray::new();
    copy_all(&existing, &mut nested);
    Some(nested)
}

/// `rule:types/array-combination`'s underlay walk: `layer`'s entries written *under* `out`, an
/// existing key ignored and a new key landing at the end.
fn underlay_into(out: &mut NvsArray, layer: &NvsArray) {
    let mut from = 0usize;
    while let Some(slot) = layer.next_slot(from) {
        let key = layer
            .key_at(slot)
            .expect("next_slot only names live entries");
        from = slot + 1;
        if out.has_key(key.as_bytes()) {
            continue;
        }
        copy_entry(layer, slot, out);
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Arr::overlay(array<T> $base, array<U> ...$layers): array<T|U>` —
    /// `rule:types/array-combination`'s right-wins combination, replacing PHP's `array_replace` exactly
    /// and its `array_merge` over maps.
    ///
    /// **Every key is treated the same way**, which is the whole of that rule:
    /// PHP's `array_merge` renumbers integer keys and keeps string ones, so
    /// the same call is a replace or an append depending on data the call site
    /// cannot see. Here an existing key replaces in place and a new one is
    /// appended, whatever the key looks like.
    ///
    /// [`overlay_into`] owns the walk and the key order; [`COMBINED`] owns
    /// why the return type is spelled `array<T|U>` rather than `array<mixed>`.
    fn nvs_core_arr_overlay(_ctx, args: [2])-> Retained, owns NvsArray {
        subject(args, "overlay")?;
        Retained::layers(&args[1], "overlay")
    } apply(layers, subject) {
        combine(&layers, subject, |out, layer| overlay_into(out, layer, false))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Arr::overlayDeep(array<T> $base, array<U> ...$layers): array<T|U>`
    /// — [`nvs_core_arr_overlay`] with `rule:types/array-combination`'s recursion rule,
    /// replacing PHP's `array_replace_recursive`.
    ///
    /// It recurses only where both sides of a key hold an array and neither
    /// is a list; [`nested_copy`] holds why, and it is also why
    /// `array_merge_recursive` has no replacement at all — promoting two
    /// colliding scalars into a two-element array is a data-shape change
    /// rather than a merge.
    fn nvs_core_arr_overlay_deep(_ctx, args: [2])-> Retained, owns NvsArray {
        subject(args, "overlayDeep")?;
        Retained::layers(&args[1], "overlayDeep")
    } apply(layers, subject) {
        combine(&layers, subject, |out, layer| overlay_into(out, layer, true))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Arr::underlay(array<T> $base, array<U> ...$layers): array<T|U>` —
    /// `rule:types/array-combination`'s left-wins combination, exactly PHP's `$a + $b` and the
    /// member `E0467` names when a program writes that operator.
    ///
    /// Not `overlay` with its arguments flipped: `overlay($b, $a)` holds the
    /// same entries but in `$b`'s key order, and an Novis array is
    /// insertion-ordered, so the difference is observable in `foreach`, in
    /// `Core\Json::encode` and in every `Arr::first`. Two behaviours, two
    /// names — `rule:core-api/shape-rules` R15.
    fn nvs_core_arr_underlay(_ctx, args: [2])-> Retained, owns NvsArray {
        subject(args, "underlay")?;
        Retained::layers(&args[1], "underlay")
    } apply(layers, subject) {
        combine(&layers, subject, underlay_into)
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Arr::appendAll(array<T> $a, array<U> ...$others): array<T|U>` —
    /// `rule:types/array-combination`'s key-discarding combination, replacing PHP's
    /// `array_merge` over lists and its `array_merge(...$arrays)` flatten
    /// idiom.
    ///
    /// **Always a list**, whatever the arguments were: every value of every
    /// argument in order, under fresh keys. That is the half of `array_merge`
    /// a call site actually meant when its arguments were lists, and naming
    /// it separately is what lets `overlay` be the other half without either
    /// one deciding by key type at run time.
    ///
    /// A sole list takes every other argument's values at its end and moves
    /// no entry, so a list grown by `appendAll` a step at a time costs each
    /// step the values it adds. A sole map is renumbered into a list first,
    /// and a shared subject is copied.
    fn nvs_core_arr_append_all(_ctx, args: [2])-> Retained, owns NvsArray {
        subject(args, "appendAll")?;
        Retained::layers(&args[1], "appendAll")
    } apply(layers, subject) {
        // The result is a list of every argument's entries, so its room is
        // counted first and taken once.
        let mut added = 0usize;
        layers.each_layer(|layer| added = added.saturating_add(layer.count()));
        let mut out = if subject.is_sole() {
            let mut subject = subject;
            subject.keep_window(0, usize::MAX, true);
            subject
        } else {
            let mut out = NvsArray::with_capacity(subject.count().saturating_add(added));
            // A refusal is the memory limit's, already recorded, and the
            // request ends at it.
            let _ = append_values(&subject, &mut out);
            out
        };
        if out.reserve_within_budget(added) {
            layers.each_layer(|layer| {
                let _ = append_values(layer, &mut out);
            });
        }
        Value::array(out)
    }
}

/// The apply of `overlay`, `overlayDeep` and `underlay`: `write` puts each
/// layer into a sole subject, or into a copy of a shared one.
///
/// The copy keeps the subject's append counter, as the sole subject does, so
/// the result appends at the same key whoever else holds the subject.
fn combine(
    layers: &Retained,
    subject: NvsArray,
    write: impl Fn(&mut NvsArray, &NvsArray),
) -> Value {
    let mut out = if subject.is_sole() {
        subject
    } else {
        let mut out = NvsArray::with_capacity(subject.count());
        copy_all(&subject, &mut out);
        out.keep_append_index_of(&subject);
        out
    };
    layers.each_layer(|layer| write(&mut out, layer));
    Value::array(out)
}

/// Which part of an entry a set member compares — `Core\Arr::SetOn`,
/// decoded from the `{ on: ... }` option's integer case.
///
/// [`SET_ON`] is where the cases and their values are stated; this is the
/// same closed set read back on the runtime side, and the two cannot drift
/// because the default is written as a named case rather than as its number.
#[derive(Clone, Copy, PartialEq, Eq)]
enum On {
    Values,
    Keys,
    Both,
}

/// The `{ on: ... }` option as an [`On`].
fn on_of(value: &Value, member: &str) -> Result<On, Fault> {
    match value.as_int() {
        Some(0) => Ok(On::Values),
        Some(1) => Ok(On::Keys),
        Some(2) => Ok(On::Both),
        _ => Err(Fault::fatal(format!(
            "Core\\Arr::{member} expected a `Core\\Arr::SetOn` case for `on`, got tag {} value {}",
            value.tag_byte(),
            value.bits()
        ))),
    }
}

/// What one entry contributes to a set member's comparison, under `on` and
/// `by`.
///
/// **`on` selects the part that is compared and `by` maps the part it
/// selected.** Under `Values` and `Both` that part is the value; under `Keys`
/// it is the key, so a `by` there replaces the key rather than being quietly
/// ignored — an option that could not affect the answer would be the worse of
/// the two designs. The callback receives `($value, $key)` in every case, as
/// every other `Core\Arr` callback does.
///
/// Every reference produced here is handed to `extracted`, which releases it
/// on the way out: a callback's answer belongs to this frame, and so does the
/// `Value` a key is wrapped in.
///
/// `key` reads the entry's key, and runs only where the key is compared or
/// `by` declares a parameter for it — `by_wants_key`, read once per walk.
#[expect(
    clippy::too_many_arguments,
    reason = "each is one part of a set member's options, read once by its one caller"
)]
fn comparison_subject(
    ctx: &mut nvs_runtime::Ctx,
    on: On,
    by: Option<Value>,
    by_wants_key: KeyArg,
    key: impl FnOnce() -> SlotKey,
    value: Value,
    extracted: &mut Extracted,
    member: &str,
) -> Result<Value, Fault> {
    let Some(by) = by else {
        if on != On::Keys {
            return Ok(value);
        }
        room_in(&mut extracted.0, member)?;
        let held = KeyArg::Text.build(&key()).into_raw();
        extracted.0.push(held);
        return Ok(held);
    };

    room_in(&mut extracted.0, member)?;
    let answer = call_with_key(ctx, by, by_wants_key, Unknown, value, key)?.into_raw();
    extracted.0.push(answer);
    Ok(answer)
}

/// `key`'s bytes: a string key's own, or a position's decimal on the stack.
fn slot_key_bytes(key: &SlotKey) -> KeyBytes<'_> {
    match key {
        SlotKey::Index(index) => KeyBytes::rendered(*index),
        SlotKey::Str(key) => KeyBytes::Borrowed(key.as_bytes()),
    }
}

/// The shared body of [`nvs_core_arr_difference`] and [`nvs_core_arr_intersection`]:
/// the entries of `args[0]` whose presence in `args[1]` is `keep_when_present`.
///
/// The two members ask one question and keep opposite answers, so they are one
/// walk — the same pairing [`slot_of`] serves for `contains`/`keyOf`. Twelve
/// PHP functions collapse into it: `on` chooses what is compared, `by` maps it
/// and `comparator` replaces identity with a program.
///
/// **Linear where it can be, quadratic only where a comparator forces it.**
/// Without one, identity is hashable ([`Identity`]), so the other side goes
/// into a set built in one pass and each entry of the subject is one lookup. A
/// comparator is an arbitrary function with no hash to agree with, so that
/// path is the pairwise scan PHP's `array_udiff` also is. Under `On::Both` the
/// index is keyed by the other side's key bytes, which costs one `Vec<u8>` per
/// entry of it — spent, per AGENTS.md's priority ordering, to keep the common
/// `array_diff_assoc` shape off the quadratic path. Each entry of the other
/// side goes straight into the one table its path reads, and every table asks
/// the memory limit before it grows.
fn set_member(
    ctx: &mut nvs_runtime::Ctx,
    args: &[Value],
    member: &str,
    keep_when_present: bool,
) -> Result<Vec<bool>, Fault> {
    // What a passed deadline names.
    let named = if keep_when_present {
        "Core\\Arr::intersection"
    } else {
        "Core\\Arr::difference"
    };
    let subject = held_subject(args, member)?;
    let other = args[1].array_ptr().ok_or_else(|| {
        Fault::fatal(format!(
            "Core\\Arr::{member} expected {:?} for the second array, got tag {}",
            Tag::Array,
            args[1].tag_byte()
        ))
    })?;
    let other = Held::new(args[1], borrowed(other));
    let on = on_of(&args[2], member)?;
    let by = optional_callback(&args[3], member, "by")?;
    let comparator = optional_callback(&args[4], member, "comparator")?;
    let by_wants_key = KeyArg::of_optional(by, 1)?;

    // Freed on every exit path, including a throw out of a callback — see
    // [`Extracted`]. Declared before anything that borrows from it.
    let mut extracted = Extracted(Vec::new());

    // The other side's comparison subjects, computed once. `by` is called
    // once per entry rather than once per pair, which is the difference
    // between one pass and a quadratic one even on the comparator path.
    // `theirs` is the comparator's, `pairs` is `On::Both`'s and `values` the
    // rest's.
    let mut theirs: Vec<(SlotKey, Value)> = Vec::new();
    let mut values: std::collections::HashSet<Identity> = std::collections::HashSet::new();
    let mut pairs: std::collections::HashMap<Vec<u8>, Identity> = std::collections::HashMap::new();
    let mut from = 0usize;
    while let Some(slot) = other.next_slot(from) {
        // Hashing one entry may read tens of thousands of nested ones.
        nvs_runtime::poll_deadline(ctx, named)?;
        let key = other
            .slot_key(slot)
            .expect("next_slot only names live entries");
        let value = other
            .value_at(slot)
            .expect("next_slot only names live entries");
        from = slot + 1;
        let compared = comparison_subject(
            ctx,
            on,
            by,
            by_wants_key,
            || key.clone(),
            value,
            &mut extracted,
            member,
        )?;
        if comparator.is_some() {
            room_in(&mut theirs, member)?;
            theirs.push((key, compared));
        } else if on == On::Both {
            let bytes = slot_key_bytes(&key);
            let grow = nvs_runtime::budget::table_growth(
                pairs.len(),
                pairs.capacity(),
                size_of::<(Vec<u8>, Identity)>(),
            );
            ask(bytes.len().saturating_add(grow), member)?;
            pairs.insert(bytes.to_vec(), Identity(compared));
        } else {
            room_in_set(&values, member)?;
            values.insert(Identity(compared));
        }
    }

    ask(subject.count(), member)?;
    let mut mask = Vec::with_capacity(subject.count());
    let mut from = 0usize;
    while let Some(slot) = subject.next_slot(from) {
        nvs_runtime::poll_deadline(ctx, named)?;
        // In the form the subject holds it, so a list renders a key only
        // where the comparison reads one.
        let key = subject
            .slot_key(slot)
            .expect("next_slot only names live entries");
        let value = subject
            .value_at(slot)
            .expect("next_slot only names live entries");
        from = slot + 1;
        let mine = comparison_subject(
            ctx,
            on,
            by,
            by_wants_key,
            || key.clone(),
            value,
            &mut extracted,
            member,
        )?;

        let present = match comparator {
            None if on == On::Both => pairs
                .get(&*slot_key_bytes(&key))
                .is_some_and(|theirs| *theirs == Identity(mine)),
            None => values.contains(&Identity(mine)),
            Some(comparator) => {
                let mut found = false;
                for (their_key, compared) in &theirs {
                    if on == On::Both && *slot_key_bytes(their_key) != *slot_key_bytes(&key) {
                        continue;
                    }
                    let verdict = nvs_runtime::call_callable(ctx, comparator, &[mine, *compared])?;
                    #[expect(
                        unsafe_code,
                        reason = "the verdict is a fresh value this frame \
                                  owns; a comparator returning a heap value \
                                  would otherwise leak one reference per \
                                  comparison"
                    )]
                    let verdict = unsafe { OwnedValue::from_raw(verdict) };
                    let sign = comparator_sign(verdict.get(), member);
                    drop(verdict);
                    if sign? == std::cmp::Ordering::Equal {
                        found = true;
                        break;
                    }
                }
                found
            }
        };

        mask.push(present == keep_when_present);
    }
    Ok(mask)
}

nvs_runtime::nvs_helper! {
    /// `Core\Arr::difference(array<T> $a, array<T> $b, { on?: SetOn, by?: callable, comparator?: callable }): array<T>`
    /// — the entries of `$a` that `$b` does not have, replacing PHP's
    /// `array_diff` and its five variants.
    ///
    /// **Strict identity, never a string cast.** PHP's `array_diff` compares
    /// `(string) $x === (string) $y`, so `1` and `"1"` are the same element
    /// and two arrays are the same element as each other. `rule:types/preserve-keys` calls that a bug source rather than a decision; this compares the
    /// way `contains` and `unique` already do, which is `nvs_runtime`'s
    /// `value_identical`.
    ///
    /// `$a`'s keys and order are kept, as PHP keeps them. [`set_member`] owns
    /// the walk, the `on`/`by`/`comparator` composition and the cost.
    ///
    /// A sole subject releases what `$b` has in place ([`keep_masked`]).
    fn nvs_core_arr_difference(ctx, args: [5])-> Vec<bool>, owns NvsArray {
        set_member(ctx, args, "difference", false)
    } apply(mask, subject) {
        keep_masked(&mask, subject)
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Arr::intersection(array<T> $a, array<T> $b, { on?: SetOn, by?: callable, comparator?: callable }): array<T>`
    /// — the entries of `$a` that `$b` also has, replacing PHP's
    /// `array_intersect` and its five variants.
    ///
    /// The same question [`nvs_core_arr_difference`] asks with the other answer
    /// kept, and the same strict-identity rule.
    ///
    /// A sole subject releases what `$b` does not have in place
    /// ([`keep_masked`]).
    fn nvs_core_arr_intersection(ctx, args: [5])-> Vec<bool>, owns NvsArray {
        set_member(ctx, args, "intersection", true)
    } apply(mask, subject) {
        keep_masked(&mask, subject)
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Arr::min(array<T> $a): ?T` — the smallest entry under the
    /// natural ordering, replacing PHP's `min` with an array argument.
    ///
    /// `null` over an empty array rather than PHP's `ValueError`, on
    /// [`nvs_core_arr_first`]'s terms: `rule:core-api/shape-rules` R5 makes `?T` the absence
    /// spelling, and "what is the smallest of nothing" is a question with an
    /// answer, not a failure.
    ///
    /// The ordering is [`compare_values`] — the same total order
    /// [`nvs_core_arr_sort`] uses without a comparator, so
    /// `min($a) === first(sort($a))` holds by construction. It is therefore
    /// *not* PHP's `min`, which compares loosely: `min([0, "a"])` is `0` in
    /// PHP 8 — the `int` cast to `"0"` and compared as a string — and a throw
    /// here, because a `string` and an `int` have no order between them.
    /// `min(["1e2", "50"])` is the other side of the same rule: PHP reads two
    /// numeral strings as numbers and answers `"50"`, and this member compares
    /// them bytewise, exactly as [`nvs_core_arr_sort`] does. Neither member has
    /// a comparator option; a caller who wants one writes
    /// `first(sort($a, { by: ... }))`. Both halves are pinned in
    /// `tests/conformance/core/arr-min-and-max-*`.
    ///
    /// PHP's variadic `min(1, 2, 3)` has no member at all: that is what `<`
    /// and a ternary are for (`rule:core-api/shape-rules` R17), and the array form is the one
    /// that cannot be written in the language.
    fn nvs_core_arr_min(ctx, args: [1]) {
        let subject = held_subject(args, "min")?;
        extremum(ctx, &subject, std::cmp::Ordering::Less, r"Core\Arr::min")
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Arr::max(array<T> $a): ?T` — the largest entry under the natural
    /// ordering, replacing PHP's `max` with an array argument.
    ///
    /// [`nvs_core_arr_min`] owns the ordering, the empty case and the
    /// divergence from PHP's loose comparison.
    fn nvs_core_arr_max(ctx, args: [1]) {
        let subject = held_subject(args, "max")?;
        extremum(ctx, &subject, std::cmp::Ordering::Greater, r"Core\Arr::max")
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Arr::sum(array<int|float|decimal> $a): int|float|decimal` —
    /// replacing PHP's `array_sum`.
    ///
    /// [`Total`] owns the three-way accumulation and every throw it can
    /// produce; the empty array is `int` `0`, PHP's own answer and the
    /// identity of the operation.
    fn nvs_core_arr_sum(_ctx, args: [1]) {
        let subject = subject(args, "sum")?;
        fold_numbers(&subject, Total::Integer(0), "sum")
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Arr::product(array<int|float|decimal> $a): int|float|decimal` —
    /// replacing PHP's `array_product`. [`nvs_core_arr_sum`]'s structure with
    /// the other operation, so the empty array is `int` `1`, that operation's
    /// identity and PHP's answer.
    fn nvs_core_arr_product(_ctx, args: [1]) {
        let subject = subject(args, "product")?;
        fold_numbers(&subject, Total::Integer(1), "product")
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Arr::average(array<int|float|decimal> $a): ?(float|decimal)` —
    /// the replacement for `array_sum($a)/count($a)`, with the empty
    /// case answered.
    ///
    /// **`null` over an empty array**, on [`nvs_core_arr_min`]'s terms:
    /// `rule:core-api/failure-throws` makes `?T` the absence spelling, and the average of nothing is
    /// a question with an answer rather than a division by zero.
    ///
    /// An exact subject stays exact: a `decimal` total is divided by the count
    /// as a `decimal`, which `rule:types/arithmetic` rounds half to even at the widest
    /// scale the quotient admits. Every other total answers `float`, which is
    /// what makes this member's result type a union rather than one type.
    fn nvs_core_arr_average(_ctx, args: [1]) {
        let subject = subject(args, "average")?;
        let count = subject.count();
        if count == 0 {
            return Ok(Value::null());
        }
        // Unreachable from source, and for a reason no diagnostic states:
        // `count` is a `usize` and `usize` is no wider than `u64` on any target
        // `deny.toml` builds for, so this conversion is total and the `Err` arm
        // is the price of not writing `as` rather than a boundary a long enough
        // array reaches. `Core\Str::length` states it in full.
        let divisor = u64::try_from(count).map_err(|_| {
            Fault::fatal("Core\\Arr::average was given more entries than a `uint` counts")
        })?;
        match fold(&subject, Total::Integer(0), "average", Total::plus)? {
            Total::Exact(total) => total
                .checked_div(Decimal::from_u64(divisor))
                .map(Value::decimal)
                .ok_or_else(|| {
                    Fault::thrown(
                        "Core\\Arr::average has no `decimal` answer for this subject: the \
                         average does not fit in a `decimal`"
                            .to_owned(),
                    )
                }),
            other => Ok(Value::float(other.as_f64() / f64_of(divisor))),
        }
    }
}

/// What [`nvs_core_arr_sum`], [`nvs_core_arr_product`] and
/// [`nvs_core_arr_average`] accumulate into — `Core\Arr`'s
/// `int|float|decimal` as the three shapes an accumulator can be in.
///
/// The promotion rules are `rule:types/arithmetic`'s, applied
/// entry by entry rather than to a pair of static types:
///
/// * `int` with `int` stays `int` and **throws** on overflow — no wrap and no
///   promotion to `float`, which is `rule:types/arithmetic`'s row verbatim and a deliberate
///   divergence from `array_sum`, which silently becomes a `float`.
/// * a `float` anywhere makes the total a `float`, exactly as `int ⊕ float`
///   does.
/// * a `decimal` anywhere makes the total a `decimal`, since an `int` is exact
///   in 96 bits.
/// * a `float` and a `decimal` in **one** subject throws: `rule:types/arithmetic` makes
///   that pair a compile error where the types are static, and there is no
///   representable common type here either. It is reachable only through an
///   `array<int|float|decimal>` holding both.
#[derive(Clone, Copy)]
enum Total {
    /// An `int`, or a `uint` small enough to be one.
    Integer(i64),
    /// A `float`.
    Real(f64),
    /// A `decimal` — `rule:types/decimal`'s scalar, and the one arm that is exact.
    Exact(Decimal),
}

impl Total {
    /// One entry, decoded — `None` where the tag is not a number at all,
    /// which is a miscompile rather than a program error.
    fn of(value: Value) -> Option<Self> {
        if let Some(int) = value.as_int() {
            return Some(Self::Integer(int));
        }
        if let Some(uint) = value.as_uint() {
            return Some(i64::try_from(uint).map_or_else(
                // Past `int`'s largest, and still exact in 96 bits.
                |_| Self::Exact(Decimal::from_u64(uint)),
                Self::Integer,
            ));
        }
        if let Some(float) = value.as_float() {
            return Some(Self::Real(float));
        }
        value.as_decimal().map(Self::Exact)
    }

    /// This total as a `float`, for the two arms that answer one.
    fn as_f64(self) -> f64 {
        match self {
            Self::Integer(n) => f64_of_i64(n),
            Self::Real(n) => n,
            // Only reached through `average`'s own arm, which handles `Exact`
            // before it asks.
            Self::Exact(n) => n.to_f64(),
        }
    }

    /// `a + b`, promoting by this type's own docs.
    fn plus(self, other: Self) -> Option<Self> {
        Self::combine(
            self,
            other,
            i64::checked_add,
            |a, b| a + b,
            Decimal::checked_add,
        )
    }

    /// `a * b`, promoting the same way.
    fn times(self, other: Self) -> Option<Self> {
        Self::combine(
            self,
            other,
            i64::checked_mul,
            |a, b| a * b,
            Decimal::checked_mul,
        )
    }

    fn combine(
        left: Self,
        right: Self,
        integer: fn(i64, i64) -> Option<i64>,
        real: fn(f64, f64) -> f64,
        exact: fn(Decimal, Decimal) -> Option<Decimal>,
    ) -> Option<Self> {
        match (left, right) {
            (Self::Integer(a), Self::Integer(b)) => integer(a, b).map(Self::Integer),
            (Self::Exact(a), Self::Exact(b)) => exact(a, b).map(Self::Exact),
            (Self::Exact(a), Self::Integer(b)) => exact(a, Decimal::from_i64(b)).map(Self::Exact),
            (Self::Integer(a), Self::Exact(b)) => exact(Decimal::from_i64(a), b).map(Self::Exact),
            // The one pair with no representable common type.
            (Self::Exact(_), Self::Real(_)) | (Self::Real(_), Self::Exact(_)) => None,
            (a, b) => Some(Self::Real(real(a.as_f64(), b.as_f64()))),
        }
    }

    /// This total as the value a member answers with.
    fn into_value(self) -> Value {
        match self {
            Self::Integer(n) => Value::int(n),
            Self::Real(n) => Value::float(n),
            Self::Exact(n) => Value::decimal(n),
        }
    }
}

/// [`Total::add`] over every entry, as [`nvs_core_arr_sum`]'s answer.
fn fold_numbers(subject: &NvsArray, seed: Total, member: &str) -> Result<Value, Fault> {
    let operation = if member == "sum" {
        Total::plus
    } else {
        Total::times
    };
    Ok(fold(subject, seed, member, operation)?.into_value())
}

/// The fold itself, shared by all three members.
fn fold(
    subject: &NvsArray,
    seed: Total,
    member: &str,
    operation: fn(Total, Total) -> Option<Total>,
) -> Result<Total, Fault> {
    let mut total = seed;
    let mut from = 0usize;
    while let Some(slot) = subject.next_slot(from) {
        let value = subject
            .value_at(slot)
            .expect("next_slot only names live entries");
        from = slot + 1;
        let entry = Total::of(value).ok_or_else(|| {
            Fault::fatal(format!(
                "Core\\Arr::{member} expected a number in every entry, got tag {}",
                value.tag_byte()
            ))
        })?;
        total = operation(total, entry).ok_or_else(|| {
            Fault::thrown(format!(
                "Core\\Arr::{member} has no answer for this subject. Either the running total \
                 is too large for its type, or the array has both a `float` and a `decimal`, \
                 which have no common type"
            ))
        })?;
    }
    Ok(total)
}

/// A count as the `f64` it divides by. Exact for every array this runtime can
/// hold, which is far below 2^53 entries.
fn f64_of(count: u64) -> f64 {
    f64_of_i64(i64::try_from(count).unwrap_or(i64::MAX))
}

/// An `i64` as an `f64` — the one narrowing cast this module makes, and the
/// only place a total can lose precision. It is what `int|float` means: past
/// 2^53 the quotient is a `float`, and a `float` is what the signature says.
#[expect(
    clippy::cast_precision_loss,
    reason = "an average is a `float` by declaration; the exact answer is what a `decimal` subject gets"
)]
fn f64_of_i64(value: i64) -> f64 {
    value as f64
}

/// One value, compared and hashed the way `nvs_runtime` defines identity —
/// what puts a `Core\Arr` set member's seen values in a `HashSet` instead of a
/// linear scan.
///
/// It borrows: a `Value` owns nothing on its own (`nvs_runtime::Value`'s
/// *Ownership* section), so whatever reference keeps the payload alive must
/// outlive the set. Every use below satisfies that by construction — the
/// subject array outlives the call, and a `by`-extracted value is held by an
/// [`Extracted`] guard declared first.
///
/// **`Eq` is not quite reflexive**, because identity is not: a `NaN` entry is
/// identical to nothing, itself included. The consequence is the intended one
/// and the only one — a set never matches a `NaN`, so every `NaN` entry
/// survives `unique` — and it is a logic-error-only contract in `std`, never
/// a soundness one.
#[derive(Clone, Copy)]
struct Identity(Value);

impl PartialEq for Identity {
    fn eq(&self, other: &Self) -> bool {
        nvs_runtime::value_identical(self.0, other.0)
    }
}

impl Eq for Identity {}

impl std::hash::Hash for Identity {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        nvs_runtime::value_hash(self.0, state);
    }
}

/// The first slot holding `needle`, by strict identity, or `None`.
///
/// Shared by [`nvs_core_arr_contains`] and [`nvs_core_arr_key_of`], which ask
/// the same question and read a different half of the answer — the same
/// pairing [`find_slot`] serves for the predicate members. The first search
/// of an unchanged array scans it, and a second builds the array's value
/// index, so every later search compares one entry
/// (`rule:types/a-searched-array-keeps-a-value-index`).
fn slot_of(subject: &NvsArray, needle: Value) -> Option<usize> {
    subject.find_value(needle)
}

/// The entry that compares `wanted` against every other, as a fresh reference,
/// or `null` over an empty array — [`nvs_core_arr_min`] and
/// [`nvs_core_arr_max`] in one walk.
///
/// The **first** extreme wins a tie, so a stable sort and this member name the
/// same entry.
fn extremum(
    ctx: &mut Ctx,
    subject: &NvsArray,
    wanted: std::cmp::Ordering,
    member: &str,
) -> Result<Value, Fault> {
    let mut best: Option<(usize, Value)> = None;
    let mut from = 0usize;
    while let Some(slot) = subject.next_slot(from) {
        let value = subject
            .value_at(slot)
            .expect("next_slot only names live entries");
        from = slot + 1;
        match best {
            None => best = Some((slot, value)),
            Some((_, incumbent)) => {
                if compare_values(ctx, &value, &incumbent, member)? == wanted {
                    best = Some((slot, value));
                }
            }
        }
    }
    Ok(match best {
        Some((slot, _)) => owned_value_at(subject, slot),
        None => Value::null(),
    })
}

nvs_runtime::nvs_helper! {
    /// `Core\Arr::shapeAs<T>(array<mixed> $a): T` — the array read as the type
    /// the call site wrote, which is the member the two request wrappers are
    /// one call over.
    ///
    /// **The walk is `crate::json`'s and nothing here is a second one.** A
    /// shape's field list, its presence column, its dotted paths and the one
    /// `ParseError` carrying every field that failed are all
    /// `rule:core-classes/derive-reports-every-field`'s, which
    /// `Core\Json::decodeAs` already reaches through the same
    /// [`crate::json::hydrate`]. Two field-error conventions in one runtime is
    /// how a program learns to catch two things, so this member converts and
    /// reports by exactly the rules that door does. What differs is one bit —
    /// `crate::json::Reading::Values`, because an array's entries carry no
    /// wire types and `"42"` in an `int` field is
    /// `rule:types/conversion`'s `string → int` row rather than a document
    /// disagreeing with itself. Nothing new enters that table.
    ///
    /// **Arguments 0 to 2 are what the call site wrote as its type argument**,
    /// not values — [`crate::registry::WRITTEN_CLASS_MEMBERS`] puts this member
    /// on the roster whose helper is handed a `nvs_runtime::ClassDesc`, the
    /// `array<...>` flag and an inline shape's wire contract ahead of its
    /// declared parameters, so the arity here is three more than the row's.
    ///
    /// **What it spends:** the object it hands back, freed with the request
    /// that asked for one, and nothing held between calls. The subject is the
    /// caller's and is neither copied nor kept.
    fn nvs_core_arr_shape_as(ctx, args: [4]) {
        // Unreachable from source, on `Core\Request::jsonAs`'s reasoning: the
        // three leading slots are constants `nvs_ir::lower` writes out of the
        // type argument, and a call naming none is `E0442` before any of this
        // runs.
        let class = args[0].as_class_desc().ok_or_else(|| Fault::fatal(
            "internal error: `Core\\Arr::shapeAs` was called with no class in argument 0",
        ))?;
        // Unreachable from source for the same reason and refused by the same
        // `E0442`: slot 1 is the `ConstBool` the lowering emits beside the
        // descriptor, so a call that has one has the other.
        let list = args[1].as_bool().ok_or_else(|| Fault::fatal(
            "internal error: `Core\\Arr::shapeAs` was called with no list flag in argument 1",
        ))?;
        // The zero word where the call site wrote a class, whose own contract
        // is on the descriptor above.
        let shape = args[2].as_shape_codec();
        #[expect(
            unsafe_code,
            reason = "the descriptor came out of a `ClassDescConst` and the shape's \
                      contract out of a constant beside it. The compiled unit owns \
                      both, so they outlive this call and every object made from it"
        )]
        unsafe {
            crate::json::check_codec(class, shape, "Core\\Arr::shapeAs")?;
        }
        // The subject is the caller's array and a helper's arguments are
        // borrowed, while `hydrate` releases what it is handed — it was
        // written for a document its own caller had just built. So this owes
        // the reference it is about to give away.
        #[expect(
            unsafe_code,
            reason = "the caller holds this array for the length of the call, so \
                      a second reference to it is sound, and the callee releases it"
        )]
        let subject = unsafe { OwnedValue::retained(args[3]) };
        #[expect(
            unsafe_code,
            reason = "the same descriptor and contract, checked above and still owned \
                      by the compiled unit, and `into_raw` gives `hydrate` the \
                      reference that this frame just took"
        )]
        unsafe {
            crate::json::hydrate(
                ctx,
                class,
                shape,
                subject.into_raw(),
                list,
                crate::json::Reading::Values,
                "Core\\Arr::shapeAs",
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use nvs_runtime::{
        ClassDesc, ClassTable, CodecField, CodecTy, Ctx, Fault, NvsArray, NvsObj, NvsStr,
        OutputSink, OwnedValue, ShapeCodec, Tag, ThrownClass, Value, call,
    };

    use crate::tests::limit::{most_past_the_limit, most_past_the_limit_in};

    /// The two halves of an inline shape's contract: the class whose slots the
    /// fields land in, and the [`ShapeCodec`] carrying their wire types.
    ///
    /// Nothing in this crate builds either, because nothing here compiles a
    /// call site. [`crate::request`]'s `reading_class` is the nearest fixture
    /// and it builds a *class*, whose contract rides on its own descriptor; a
    /// shape's cannot, because `{ n: int }` and `{ n: string }` are one class, so
    /// the field types live beside it and
    /// [`ClassTable::define_shape_codec`] is what hands back their address.
    ///
    /// `fields` is `(name, wire type, required, nullable)` — the last two are
    /// `rule:core-api/required-optional-and-nullable`'s two independent
    /// columns — and must be in **sorted field-name order**, which is the
    /// order a shape class lays its slots out in and therefore the order that
    /// makes a field's index both its slot and its `param`.
    ///
    /// The table is built once per thread for each list of fields and kept in
    /// [`TABLES`]: a descriptor's *address* is its identity and it must outlive
    /// every instance made from it. The contract's address survives the move
    /// into the table's box because [`ClassTable::define_shape_codec`] boxes
    /// each one, so the move carries only the vector's header.
    fn shape_of(fields: &[(&str, CodecTy, bool, bool)]) -> (*const ClassDesc, *const ShapeCodec) {
        let (table, id, shape) = table_for(format!("shape {fields:?}"), || shape_table(fields));
        (table.desc(id), shape)
    }

    /// The table [`shape_of`] keeps, with the shape's class id and contract.
    fn shape_table(
        fields: &[(&str, CodecTy, bool, bool)],
    ) -> (ClassTable, nvs_runtime::ClassId, *const ShapeCodec) {
        let names: Vec<&str> = fields.iter().map(|(name, ..)| *name).collect();
        let mut table = ClassTable::new();
        // `nvs_runtime::ClassDesc::is_shape` reads exactly this prefix, and `$`
        // cannot start an Novis identifier, so no declared class collides.
        let id = table.define(format!("$shape{{{}}}", names.join(",")), &names, &[]);
        let codec: Vec<CodecField> = fields
            .iter()
            .enumerate()
            .map(|(slot, (key, ty, required, nullable))| CodecField {
                key: (*key).to_owned(),
                slot,
                param: Some(slot),
                ty: *ty,
                element: None,
                class: None,
                cases: None,
                allowed: None,
                shape: None,
                nullable: *nullable,
                required: *required,
                // A shape declares no constructor, so an absent optional key is
                // the never-written marker rather than a default.
                default: None,
            })
            .collect();
        // One entry per field, null throughout: none of these names a class or
        // a nested contract, which is all the two vectors are read for.
        let classes = vec![std::ptr::null(); codec.len()];
        let shapes = vec![std::ptr::null(); codec.len()];
        let shape = table.define_shape_codec(codec, classes, shapes);
        // No `set_methods`, unlike the class fixture: a shape declares no
        // constructor and `crate::json`'s `build_shape` writes its slots
        // directly rather than reaching `nvs_runtime::construct`.
        (table, id, shape)
    }

    /// One class table with the class id and the shape contract a fixture
    /// reads from it.
    type Kept = (Box<ClassTable>, nvs_runtime::ClassId, *const ShapeCodec);

    std::thread_local! {
        /// Every class table this module's fixtures built on the test's thread,
        /// under the key that built it. The thread frees each one when the test
        /// ends.
        static TABLES: std::cell::RefCell<std::collections::HashMap<String, Kept>> =
            std::cell::RefCell::new(std::collections::HashMap::new());
    }

    /// The table `build` makes for `key`, built on the first call on this
    /// thread and kept in [`TABLES`] until the thread ends.
    ///
    /// `build` must not call this function: it runs while [`TABLES`] is
    /// borrowed.
    #[expect(
        unsafe_code,
        reason = "the table is boxed in this thread's `TABLES` and lives until the \
                  thread ends, and every test releases each value made from it \
                  before it returns"
    )]
    fn table_for(
        key: String,
        build: impl FnOnce() -> (ClassTable, nvs_runtime::ClassId, *const ShapeCodec),
    ) -> (&'static ClassTable, nvs_runtime::ClassId, *const ShapeCodec) {
        let (table, id, shape) = TABLES.with(|tables| {
            let mut tables = tables.borrow_mut();
            let (table, id, shape) = tables.entry(key).or_insert_with(|| {
                let (table, id, shape) = build();
                (Box::new(table), id, shape)
            });
            (std::ptr::from_ref::<ClassTable>(&**table), *id, *shape)
        });
        (unsafe { &*table }, id, shape)
    }

    /// An array of the `(key, value)` pairs given, in order.
    ///
    /// The values are transferred: the array owns each one, so releasing the
    /// array is the whole of what a test using this owes.
    fn array_of<'a>(entries: impl IntoIterator<Item = (&'a str, Value)>) -> Value {
        let mut array = NvsArray::new();
        for (key, value) in entries {
            array.set(NvsStr::new(key.as_bytes()), value);
        }
        Value::array(array)
    }

    /// `Core\Arr::shapeAs<T>($a)` at the ABI a compiled call site gives it:
    /// [`crate::registry::WRITTEN_CLASS_MEMBERS`] writes the descriptor, the
    /// `array<...>` flag and the wire contract ahead of the declared
    /// parameter, so the helper's arity is three more than the row's.
    fn shape_as(
        ctx: &mut Ctx,
        contract: (*const ClassDesc, *const ShapeCodec),
        subject: Value,
    ) -> Result<Value, i32> {
        #[expect(
            unsafe_code,
            reason = "each test keeps its table until the call returns"
        )]
        let (class, shape) = unsafe {
            (
                Value::class_desc(contract.0),
                Value::shape_codec(contract.1),
            )
        };
        call(
            super::nvs_core_arr_shape_as::HELPER,
            ctx,
            &[class, Value::bool(false), shape, subject],
        )
    }

    /// The `slot`th field of an instance, borrowed rather than taken: the
    /// caller still owns the reference it passed in.
    #[expect(
        unsafe_code,
        reason = "the value is an instance this frame holds a reference to, so \
                  the handle borrowed from it cannot outlive the allocation"
    )]
    fn field_at(instance: Value, slot: usize) -> Value {
        let object = std::mem::ManuallyDrop::new(unsafe {
            NvsObj::from_raw(
                instance
                    .obj_ptr()
                    .expect("`shapeAs()` answers an instance of the shape it was given"),
            )
        });
        object.field(slot)
    }

    /// A string field read back as text, for an assertion that wants the
    /// bytes rather than the handle.
    fn text_at(instance: Value, slot: usize) -> String {
        let field = field_at(instance, slot);
        let bytes = field
            .as_str_bytes()
            .expect("the field is declared `string`, so the walk produced one");
        String::from_utf8(bytes.to_vec()).expect("a test's own literals are UTF-8")
    }

    /// Releases a reference this test owns.
    #[expect(
        unsafe_code,
        reason = "each caller built or was handed the one reference it drops here"
    )]
    fn dropped(value: Value) {
        drop(unsafe { OwnedValue::from_raw(value) });
    }

    /// Every issue on a `ParseError` as `(path, message)`, in the order the
    /// walk recorded them.
    ///
    /// Read off the [`Fault`] rather than through
    /// `nvs_runtime::Ctx::pending_slot`, which answers `None` until an
    /// exception class table is installed — a fixture this question does not
    /// otherwise need, since [`crate::json::hydrate`] is the walk the member
    /// is one ABI above.
    #[expect(
        unsafe_code,
        reason = "the fault owns the issue list for as long as the caller holds \
                  it, so a borrow of the array behind it cannot outlive the \
                  allocation"
    )]
    fn issues_of(fault: &Fault) -> Vec<(String, String)> {
        let Fault::ThrownWithSlots(class, _, slots) = fault else {
            panic!("a failed field is a `ParseError` carrying its issues");
        };
        assert!(
            matches!(class, ThrownClass::Parse),
            "a field that did not match is a `ParseError`"
        );
        let list = slots
            .first()
            .map(|(_, value)| *value)
            .expect("the issue list is the one slot a `ParseError` fills");
        let array = std::mem::ManuallyDrop::new(unsafe {
            NvsArray::from_raw(list.array_ptr().expect("`issues` is an `array<Issue>`"))
        });
        (0..array.count())
            .map(|at| {
                let issue = array
                    .get_index(i64::try_from(at).expect("a test's issue list is short"))
                    .expect("every position of a list is filled");
                // `crate::issue::FIELDS` is sorted field-name order, so slot 0
                // is `message` and slot 1 is `path`.
                (text_at(issue, 1), text_at(issue, 0))
            })
            .collect()
    }

    /// The member end to end through the `rule:errors/propagation` boundary compiled code will
    /// reach it at — `call` builds the same three pointers a JIT frame does.
    #[test]
    fn count_reports_the_number_of_live_entries() {
        let mut array = NvsArray::new();
        array.set(NvsStr::new(b"a"), Value::int(1));
        array.set(NvsStr::new(b"b"), Value::int(2));
        array.unset(b"a");

        let mut ctx = Ctx::new(OutputSink::Sink);
        let subject = OwnedValue::from(array);
        let result = call(
            super::nvs_core_arr_count::HELPER,
            &mut ctx,
            &[subject.get()],
        )
        .expect("counting an array never fails");
        assert_eq!(result.as_uint(), Some(1));
        drop(subject);
    }

    /// Once the result is refused a growth, the walk stops at the next nested
    /// row. It does not copy the rows that are left.
    // covers: Core\Arr::flattenDeep
    #[test]
    fn flatten_deep_stops_at_the_memory_limit_over_many_rows() {
        // Under Miri, an eighth of the limit. The 16 rows hold four times
        // `LIMIT` in values, so the walk passes the limit after a few rows, and
        // a walk that copied every row would pass twice the limit.
        const LIMIT: usize = if cfg!(miri) { 8 << 10 } else { 64 << 10 };
        let width = LIMIT / 4 / std::mem::size_of::<Value>();
        let mut rows = NvsArray::new();
        for _ in 0..16 {
            let mut row = NvsArray::new();
            for n in (0_i64..).take(width) {
                row.append(Value::int(n));
            }
            rows.append(Value::array(row));
        }
        let subject = OwnedValue::from(rows);
        let mut ctx = Ctx::new(OutputSink::Sink);
        ctx.set_memory_limit(LIMIT);

        let answered = call(
            super::nvs_core_arr_flatten_deep::HELPER,
            &mut ctx,
            &[subject.get()],
        );

        assert!(answered.is_err(), "16 rows of {width} values do not fit");
        assert!(nvs_runtime::budget::refused(), "the breach is recorded");
        assert!(
            ctx.memory_peak() < 2 * LIMIT,
            "the walk stopped at the limit: peak {}",
            ctx.memory_peak()
        );
        drop(ctx);
        drop(subject);
    }

    /// Both spellings of a key find the same entry, which is what `key_bytes`
    /// exists for: `nvs-ir` already normalizes an `int` subscript to its
    /// decimal string, and a helper argument arrives untouched, so this is the
    /// other half of the same rule.
    #[test]
    fn has_key_normalizes_an_int_key_the_way_a_subscript_does() {
        let mut array = NvsArray::new();
        array.set(NvsStr::new(b"5"), Value::int(1));
        array.set(NvsStr::new(b"name"), Value::int(2));
        let subject = OwnedValue::from(array);

        let asked = |key: Value| {
            let mut ctx = Ctx::new(OutputSink::Sink);
            let found = call(
                super::nvs_core_arr_has_key::HELPER,
                &mut ctx,
                &[subject.get(), key],
            )
            .expect("asking never fails")
            .as_bool()
            .expect("hasKey returns a bool");
            dropped(key);
            found
        };
        assert!(asked(Value::int(5)));
        assert!(asked(Value::text("5")));
        assert!(asked(Value::text("name")));
        assert!(!asked(Value::int(6)));
        assert!(!asked(Value::text("nope")));
        drop(subject);
    }

    /// [`super::key_bytes`] renders an integer into a twenty-byte buffer on the
    /// stack, so the two longest decimals a key can have are the ones to pin.
    #[test]
    fn key_bytes_renders_the_longest_integers_whole() {
        let lowest = Value::int(i64::MIN);
        let highest = Value::uint(u64::MAX);
        let text = OwnedValue::text("name");
        assert_eq!(
            &*super::key_bytes(&lowest, "test").unwrap(),
            b"-9223372036854775808"
        );
        assert_eq!(
            &*super::key_bytes(&highest, "test").unwrap(),
            b"18446744073709551615"
        );
        assert_eq!(&*super::key_bytes(&text.get(), "test").unwrap(), b"name");
        assert!(super::key_bytes(&Value::bool(true), "test").is_err());
    }

    /// The borrowed handle `hasKey` reads through must not disturb the
    /// caller's reference count — a release there would be a double free, and
    /// a retain there would leak one reference per call.
    #[test]
    fn asking_for_a_key_leaves_the_subjects_refcount_alone() {
        let mut array = NvsArray::new();
        array.set(NvsStr::new(b"a"), Value::int(1));
        let before = array.refcount();
        let subject = Value::array(array);

        let mut ctx = Ctx::new(OutputSink::Sink);
        call(
            super::nvs_core_arr_has_key::HELPER,
            &mut ctx,
            &[subject, Value::text("a")],
        )
        .expect("asking never fails");

        // The handle takes over the one reference this test owns and drops at
        // the end of the statement, which is also this test's release.
        #[expect(
            unsafe_code,
            reason = "this test owns the one reference it built above, and the \
                      helper borrowed rather than consumed it"
        )]
        let after =
            unsafe { NvsArray::from_raw(subject.array_ptr().expect("an array")) }.refcount();
        assert_eq!(after, before);
    }

    /// Every row verified against PHP 8.5's own `array_is_list`, including the
    /// two `rule:types/arrays` makes interesting: a canonical integer *string* key is
    /// a list key (PHP normalizes it to an int), and a non-canonical one
    /// (`"01"`) is not.
    // covers: Core\Arr::isList
    #[test]
    fn is_list_matches_phps_answer_for_every_key_shape() {
        let asked = |keys: &[&[u8]]| {
            let mut array = NvsArray::new();
            for key in keys {
                array.set(NvsStr::new(key), Value::int(1));
            }
            let subject = OwnedValue::from(array);
            let mut ctx = Ctx::new(OutputSink::Sink);
            let answer = call(
                super::nvs_core_arr_is_list::HELPER,
                &mut ctx,
                &[subject.get()],
            )
            .expect("asking never fails")
            .as_bool()
            .expect("isList returns a bool");
            drop(subject);
            answer
        };
        assert!(asked(&[]));
        assert!(asked(&[b"0", b"1", b"2"]));
        assert!(!asked(&[b"x", b"y"]));
        assert!(!asked(&[b"1", b"0"]));
        assert!(!asked(&[b"0", b"2"]));
        assert!(!asked(&[b"01"]));
        // A hole left by an `unset` renumbers nothing, so the array stops
        // being a list — the same answer PHP gives after `unset($a[0])`.
        let mut array = NvsArray::new();
        array.set(NvsStr::new(b"0"), Value::int(1));
        array.set(NvsStr::new(b"1"), Value::int(2));
        array.unset(b"0");
        let subject = OwnedValue::from(array);
        let mut ctx = Ctx::new(OutputSink::Sink);
        assert_eq!(
            call(
                super::nvs_core_arr_is_list::HELPER,
                &mut ctx,
                &[subject.get()]
            )
            .expect("asking never fails")
            .as_bool(),
            Some(false)
        );
        drop(subject);
    }

    /// `values` renumbers from zero and keeps insertion order, and takes a
    /// reference of its own for every value it copies — a missing retain is a
    /// double free the moment either array is dropped.
    // covers: Core\Arr::values
    #[test]
    fn values_renumbers_from_zero_and_retains_what_it_copies() {
        let mut array = NvsArray::new();
        array.set(NvsStr::new(b"x"), Value::text("a"));
        array.set(NvsStr::new(b"y"), Value::text("b"));
        let subject = Value::array(array);

        let mut ctx = Ctx::new(OutputSink::Sink);
        let result = call(super::nvs_core_arr_values::HELPER, &mut ctx, &[subject])
            .expect("taking values never fails");
        #[expect(
            unsafe_code,
            reason = "the helper returned one fresh reference, which the handle \
                      takes over and releases on drop"
        )]
        let out =
            unsafe { NvsArray::from_raw(result.array_ptr().expect("values returns an array")) };
        assert_eq!(out.keys(), vec![b"0".to_vec(), b"1".to_vec()]);
        assert_eq!(
            out.get(b"0")
                .and_then(|v| v.as_str_bytes().map(<[u8]>::to_vec)),
            Some(b"a".to_vec())
        );
        assert_eq!(
            out.get(b"1")
                .and_then(|v| v.as_str_bytes().map(<[u8]>::to_vec)),
            Some(b"b".to_vec())
        );
        drop(out);

        // The subject still holds its own values after the result is gone,
        // which is what the retain bought.
        #[expect(
            unsafe_code,
            reason = "this test still owns the one reference it built above"
        )]
        let still = unsafe { NvsArray::from_raw(subject.array_ptr().expect("an array")) };
        assert_eq!(
            still
                .get(b"x")
                .and_then(|v| v.as_str_bytes().map(<[u8]>::to_vec)),
            Some(b"a".to_vec())
        );
    }

    /// One array read as `(key, value-as-string)` pairs, which is what
    /// [`entries_of`] answers and what [`maps_of`] answers one of per entry.
    type Entries = Vec<(Vec<u8>, Vec<u8>)>;

    /// The entries of an array a helper returned, in cursor order, as
    /// `(key, value-as-string)` pairs — the shape the three key-shuffling
    /// members below are all asserted in, so a wrong *order* fails and not
    /// only a wrong set.
    fn entries_of(result: Value) -> Entries {
        #[expect(
            unsafe_code,
            reason = "the helper returned one fresh reference, which the handle \
                      takes over and releases on drop"
        )]
        let array =
            unsafe { NvsArray::from_raw(result.array_ptr().expect("the member returns an array")) };
        let mut out = Vec::new();
        let mut from = 0usize;
        while let Some(slot) = array.next_slot(from) {
            let key = array.key_at(slot).expect("a live entry has a key");
            let value = array
                .value_at(slot)
                .and_then(|v| v.as_str_bytes().map(<[u8]>::to_vec))
                .expect("every entry here is a string");
            out.push((key.as_bytes().to_vec(), value));
            from = slot + 1;
        }
        out
    }

    /// How many entries a result has, for a case whose values have several
    /// tags and so cannot go through [`entries_of`].
    fn length_of(result: Value) -> usize {
        #[expect(
            unsafe_code,
            reason = "the helper returned one fresh reference, which the handle \
                      takes over and releases on drop"
        )]
        let array =
            unsafe { NvsArray::from_raw(result.array_ptr().expect("the member returns an array")) };
        let mut count = 0usize;
        let mut from = 0usize;
        while let Some(slot) = array.next_slot(from) {
            from = slot + 1;
            count += 1;
        }
        count
    }

    /// [`entries_of`] one level down: every value of `result` is itself an
    /// array, and this reads each of them the same way.
    fn maps_of(result: Value) -> Vec<(Vec<u8>, Entries)> {
        #[expect(
            unsafe_code,
            reason = "the handle takes over the one reference the member \
                      answered with, and releases it on drop"
        )]
        let array =
            unsafe { NvsArray::from_raw(result.array_ptr().expect("the member returns an array")) };
        let mut out = Vec::new();
        let mut from = 0usize;
        while let Some(slot) = array.next_slot(from) {
            let key = array.key_at(slot).expect("a live entry has a key");
            let held = array.value_at(slot).expect("a live entry has a value");
            #[expect(
                unsafe_code,
                reason = "the retain pairs with the release this handle makes on \
                          drop, so reading a value leaves the result holding it"
            )]
            let held = unsafe {
                NvsArray::from_raw(
                    OwnedValue::retained(held)
                        .into_raw()
                        .array_ptr()
                        .expect("every value here is an array"),
                )
            };
            let mut entries = Vec::new();
            let mut inner = 0usize;
            while let Some(entry) = held.next_slot(inner) {
                entries.push((
                    held.key_at(entry)
                        .expect("a live entry has a key")
                        .as_bytes()
                        .to_vec(),
                    held.value_at(entry)
                        .and_then(|value| value.as_str_bytes().map(<[u8]>::to_vec))
                        .expect("every entry here is a string"),
                ));
                inner = entry + 1;
            }
            out.push((key.as_bytes().to_vec(), entries));
            from = slot + 1;
        }
        out
    }

    /// `["x" => "a", "10" => "b", "y" => "c"]`, the mixed-looking-key subject
    /// the three members share.
    fn mixed_keys() -> Value {
        let mut array = NvsArray::new();
        array.set(NvsStr::new(b"x"), Value::text("a"));
        array.set(NvsStr::new(b"10"), Value::text("b"));
        array.set(NvsStr::new(b"y"), Value::text("c"));
        Value::array(array)
    }

    /// Verified against PHP 8.5's `array_keys`, except that the `"10"` key
    /// comes back as the string it is stored as rather than as an `int`.
    // covers: Core\Arr::keys
    #[test]
    fn keys_yields_the_stored_spelling_of_every_key() {
        let subject = mixed_keys();
        let mut ctx = Ctx::new(OutputSink::Sink);
        let result = call(super::nvs_core_arr_keys::HELPER, &mut ctx, &[subject])
            .expect("taking keys never fails");
        assert_eq!(
            entries_of(result),
            vec![
                (b"0".to_vec(), b"x".to_vec()),
                (b"1".to_vec(), b"10".to_vec()),
                (b"2".to_vec(), b"y".to_vec()),
            ]
        );

        // The subject still holds its own keys, which is what `key_at`'s fresh
        // reference bought.
        #[expect(
            unsafe_code,
            reason = "this test still owns the one reference it built above"
        )]
        let still = unsafe { NvsArray::from_raw(subject.array_ptr().expect("an array")) };
        assert_eq!(
            still.keys(),
            vec![b"x".to_vec(), b"10".to_vec(), b"y".to_vec()]
        );
    }

    /// The default discards every key rather than PHP's renumber-the-integers-
    /// keep-the-strings, which is `rule:types/preserve-keys`'s rule and the one place this
    /// member is not `array_reverse`.
    // covers: Core\Arr::reverse
    #[test]
    fn reverse_renumbers_by_default_and_keeps_every_key_on_request() {
        let mut ctx = Ctx::new(OutputSink::Sink);
        let (subject, other) = (mixed_keys(), mixed_keys());

        let renumbered = call(
            super::nvs_core_arr_reverse::HELPER,
            &mut ctx,
            &[subject, Value::bool(false)],
        )
        .expect("reversing never fails");
        assert_eq!(
            entries_of(renumbered),
            vec![
                (b"0".to_vec(), b"c".to_vec()),
                (b"1".to_vec(), b"b".to_vec()),
                (b"2".to_vec(), b"a".to_vec()),
            ]
        );

        let kept = call(
            super::nvs_core_arr_reverse::HELPER,
            &mut ctx,
            &[other, Value::bool(true)],
        )
        .expect("reversing never fails");
        assert_eq!(
            entries_of(kept),
            vec![
                (b"y".to_vec(), b"c".to_vec()),
                (b"10".to_vec(), b"b".to_vec()),
                (b"x".to_vec(), b"a".to_vec()),
            ]
        );
        dropped(subject);
        dropped(other);
    }

    /// Verified against PHP 8.5's `array_flip`, duplicate collapse included.
    // covers: Core\Arr::flip
    #[test]
    fn flip_collapses_a_duplicate_value_in_its_first_position() {
        let mut array = NvsArray::new();
        array.set(NvsStr::new(b"a"), Value::text("p"));
        array.set(NvsStr::new(b"b"), Value::int(7));
        array.set(NvsStr::new(b"c"), Value::text("p"));
        let subject = Value::array(array);

        let mut ctx = Ctx::new(OutputSink::Sink);
        let result = call(super::nvs_core_arr_flip::HELPER, &mut ctx, &[subject])
            .expect("an int|uint|string value never fails");
        assert_eq!(
            entries_of(result),
            vec![
                (b"p".to_vec(), b"c".to_vec()),
                (b"7".to_vec(), b"b".to_vec()),
            ]
        );
        dropped(subject);
    }

    /// A value that is not an `int`, `uint` or `string` is the checker having
    /// let an `array<int|uint|string>` position take something else — a contained
    /// `FATAL`, not a skipped entry the way PHP's warning-and-continue leaves.
    #[test]
    fn flipping_a_value_that_is_not_a_key_is_a_contained_fault() {
        let mut array = NvsArray::new();
        array.set(NvsStr::new(b"a"), Value::bool(true));
        let subject = Value::array(array);

        let mut ctx = Ctx::new(OutputSink::Sink);
        let status = call(super::nvs_core_arr_flip::HELPER, &mut ctx, &[subject])
            .expect_err("a bool is not a key");
        assert_eq!(status, nvs_runtime::FATAL);
        dropped(subject);
    }

    /// One level of nesting, and every key an inner array carried is spent on a
    /// position in the answer — `rule:types/preserve-keys` again, and why the
    /// answer is a list whatever the subject's keys were.
    // covers: Core\Arr::flatten
    #[test]
    fn flatten_takes_one_level_and_numbers_what_it_pulled_up() {
        let mut first = NvsArray::new();
        first.set(NvsStr::new(b"x"), Value::text("a"));
        first.set(NvsStr::new(b"y"), Value::text("b"));
        let mut second = NvsArray::new();
        second.set(NvsStr::new(b"10"), Value::text("c"));

        let mut outer = NvsArray::new();
        outer.set(NvsStr::new(b"left"), Value::array(first));
        outer.set(NvsStr::new(b"right"), Value::array(second));
        let subject = Value::array(outer);

        let mut ctx = Ctx::new(OutputSink::Sink);
        let result = call(super::nvs_core_arr_flatten::HELPER, &mut ctx, &[subject])
            .expect("every element is an array");
        assert_eq!(
            entries_of(result),
            vec![
                (b"0".to_vec(), b"a".to_vec()),
                (b"1".to_vec(), b"b".to_vec()),
                (b"2".to_vec(), b"c".to_vec()),
            ]
        );
        dropped(subject);
    }

    /// Depth is the whole difference from [`super::nvs_core_arr_flatten`]: the
    /// walk descends until it meets a value that is not an array, and a scalar
    /// standing beside an array at the same level keeps its place in the order.
    // covers: Core\Arr::flattenDeep
    #[test]
    fn flatten_deep_reaches_every_level_in_the_order_it_met_them() {
        let mut deepest = NvsArray::new();
        deepest.set(NvsStr::new(b"0"), Value::text("c"));

        let mut middle = NvsArray::new();
        middle.set(NvsStr::new(b"0"), Value::text("b"));
        middle.set(NvsStr::new(b"1"), Value::array(deepest));

        let mut outer = NvsArray::new();
        outer.set(NvsStr::new(b"0"), Value::text("a"));
        outer.set(NvsStr::new(b"1"), Value::array(middle));
        outer.set(NvsStr::new(b"2"), Value::text("d"));
        let subject = Value::array(outer);

        let mut ctx = Ctx::new(OutputSink::Sink);
        let result = call(
            super::nvs_core_arr_flatten_deep::HELPER,
            &mut ctx,
            &[subject],
        )
        .expect("a mixed array never fails");
        assert_eq!(
            entries_of(result),
            vec![
                (b"0".to_vec(), b"a".to_vec()),
                (b"1".to_vec(), b"b".to_vec()),
                (b"2".to_vec(), b"c".to_vec()),
                (b"3".to_vec(), b"d".to_vec()),
            ]
        );
        dropped(subject);
    }

    /// Two rows whose cells are texts long enough to be allocations of their
    /// own, which is what
    /// [`column_stores_the_subject_cell_with_a_reference_of_its_own`] reads a
    /// reference count off — a one-character cell is stored inside the value
    /// and has none.
    fn rows_holding_long_cells() -> Value {
        let mut rows = NvsArray::new();
        for (position, id, name) in [
            (
                &b"0"[..],
                "r1",
                "a text long enough to be its own allocation: a",
            ),
            (
                &b"1"[..],
                "r2",
                "a text long enough to be its own allocation: b",
            ),
        ] {
            let mut row = NvsArray::new();
            row.set(NvsStr::new(b"id"), Value::text(id));
            row.set(NvsStr::new(b"name"), Value::text(name));
            rows.set(NvsStr::new(position), Value::array(row));
        }
        Value::array(rows)
    }

    /// Every entry of an array a helper returned, as `(key, how many references
    /// hold its text)`.
    fn references_of(result: Value) -> Vec<(Vec<u8>, usize)> {
        #[expect(
            unsafe_code,
            reason = "the handle takes over the one reference the member \
                      answered with, and releases it on drop"
        )]
        let array =
            unsafe { NvsArray::from_raw(result.array_ptr().expect("the member returns an array")) };
        let mut entries = Vec::new();
        let mut from = 0usize;
        while let Some(slot) = array.next_slot(from) {
            let key = array.key_at(slot).expect("a live entry has a key");
            let value = array.value_at(slot).expect("a live entry has a value");
            #[expect(
                unsafe_code,
                reason = "the subject holds the text for the length of the \
                          caller's test, and the handle above holds the result"
            )]
            let references =
                unsafe { NvsStr::refcount_of(value.str_ptr().expect("every cell here is a text")) };
            entries.push((key.as_bytes().to_vec(), references));
            from = slot + 1;
        }
        entries
    }

    /// Every cell the result holds is the subject's own, held with a reference
    /// of its own, on both of the member's paths.
    ///
    /// **Only the Rust side can see the reference.** A cell is stored twice and
    /// owned once, so a member that stored it without retaining prints the
    /// right text from Novis for as long as the subject is alive and frees it
    /// twice at the end, and one that retained twice leaks a text per row while
    /// printing exactly the same thing. The two paths reach that reference from
    /// different places — the default appends a borrowed cell, `{indexBy}`
    /// retains one and sets it under a key it copied — so both are asked here.
    // covers: Core\Arr::column
    #[test]
    fn column_stores_the_subject_cell_with_a_reference_of_its_own() {
        let mut ctx = Ctx::new(OutputSink::Sink);
        let subject = rows_holding_long_cells();
        let cell = Value::text("name");
        let by_id = Value::text("id");

        let appended = call(
            super::nvs_core_arr_column::HELPER,
            &mut ctx,
            &[subject, cell, Value::null()],
        )
        .expect("every row is an array");
        assert_eq!(
            references_of(appended),
            vec![(b"0".to_vec(), 2), (b"1".to_vec(), 2)]
        );

        let keyed = call(
            super::nvs_core_arr_column::HELPER,
            &mut ctx,
            &[subject, cell, by_id],
        )
        .expect("every row is an array");
        assert_eq!(
            references_of(keyed),
            vec![(b"r1".to_vec(), 2), (b"r2".to_vec(), 2)]
        );

        dropped(subject);
        dropped(cell);
        dropped(by_id);
    }

    /// `["b" => …, "a" => …, "c" => …]` over texts long enough to be
    /// allocations of their own, so a reference count can be read off each of
    /// them, and under keys no byte compare leaves where it found them.
    fn out_of_order_holding_long_values() -> Value {
        let mut array = NvsArray::new();
        for (key, value) in [
            (
                &b"b"[..],
                &b"a text long enough to be its own allocation: b"[..],
            ),
            (
                &b"a"[..],
                &b"a text long enough to be its own allocation: a"[..],
            ),
            (
                &b"c"[..],
                &b"a text long enough to be its own allocation: c"[..],
            ),
        ] {
            #[expect(
                clippy::disallowed_methods,
                reason = "the test's byte literals are UTF-8"
            )]
            array.set(NvsStr::new(key), Value::str(NvsStr::new(value)));
        }
        Value::array(array)
    }

    /// A two-parameter comparator answering `NaN`, the one verdict the sort
    /// refuses, so that a walk fails part-way through.
    ///
    /// The sweep of the three references is not optional, for [`below_ten`]'s
    /// reason.
    #[expect(
        unsafe_code,
        reason = "`call_callable` passes the receiver and two arguments, each \
                  retained for this callee to release, and `abi::call` passes \
                  the address of a live `Value` for the result — neither is \
                  expressible in the signature compiled code calls through"
    )]
    unsafe extern "C" fn compares_with_a_nan(
        _ctx: *mut Ctx,
        args: *const Value,
        out: *mut Value,
    ) -> i32 {
        for index in 0..3 {
            dropped(unsafe { *args.add(index) });
        }
        unsafe {
            *out = Value::float(f64::NAN);
        }
        nvs_runtime::OK
    }

    /// The result holds each of the subject's values with a reference of its
    /// own, and a comparator that fails leaves the subject holding them alone.
    ///
    /// **Only the Rust side can see either half.** The member collects a
    /// reference per key and borrows a value per entry before it compares
    /// anything, so a walk that fails half-way has both to give back; from
    /// Novis a leak there prints nothing at all, and a missing retain prints
    /// the right order until the subject is freed. The order asserted after the
    /// failure is the subject's own insertion order, which is the second thing
    /// a failed sort owes: it answered nothing, so it moved nothing.
    // covers: Core\Arr::sortByKey
    #[test]
    fn sort_by_key_takes_a_reference_per_value_and_gives_them_back_when_it_fails() {
        let mut ctx = Ctx::new(OutputSink::Sink);
        let subject = out_of_order_holding_long_values();

        let sorted = call(
            super::nvs_core_arr_sort_by_key::HELPER,
            &mut ctx,
            &[subject, Value::int(0), Value::null(), Value::null()],
        )
        .expect("a byte compare never fails");
        assert_eq!(
            references_of(sorted),
            vec![(b"a".to_vec(), 2), (b"b".to_vec(), 2), (b"c".to_vec(), 2)]
        );

        let comparator = callable_of(2, compares_with_a_nan);
        call(
            super::nvs_core_arr_sort_by_key::HELPER,
            &mut ctx,
            &[subject, Value::int(0), comparator, Value::null()],
        )
        .expect_err("NaN has no ordering");

        #[expect(
            unsafe_code,
            reason = "the reader below releases the reference it is handed, and \
                      this test still owns the subject afterwards"
        )]
        let handed = unsafe { OwnedValue::retained(subject) }.into_raw();
        assert_eq!(
            references_of(handed),
            vec![(b"b".to_vec(), 1), (b"a".to_vec(), 1), (b"c".to_vec(), 1)]
        );

        dropped(subject);
        dropped(comparator);
    }

    /// The values `range` produces, in order — read back through the array's
    /// own cursor rather than by key, so a wrong *order* fails here and not
    /// only a wrong set.
    fn range_of(start: i64, end: i64, step: i64) -> Vec<i64> {
        let mut ctx = Ctx::new(OutputSink::Sink);
        let result = call(
            super::nvs_core_arr_range::HELPER,
            &mut ctx,
            &[Value::int(start), Value::int(end), Value::int(step)],
        )
        .expect("a positive step never fails");
        #[expect(
            unsafe_code,
            reason = "the helper returned one fresh reference, which the \
                      handle takes over and releases on drop"
        )]
        let array =
            unsafe { NvsArray::from_raw(result.array_ptr().expect("range returns an array")) };
        let mut out = Vec::new();
        let mut from = 0usize;
        while let Some(slot) = array.next_slot(from) {
            out.push(
                array
                    .value_at(slot)
                    .and_then(Value::as_int)
                    .expect("every entry is an int"),
            );
            from = slot + 1;
        }
        out
    }

    /// Every row verified against PHP 8.5's own `range`, which this member
    /// replaces.
    // covers: Core\Arr::range
    #[test]
    fn range_matches_phps_ascending_descending_and_stepped_forms() {
        assert_eq!(range_of(1, 5, 1), vec![1, 2, 3, 4, 5]);
        assert_eq!(range_of(1, 10, 3), vec![1, 4, 7, 10]);
        // A step that overshoots stops at the last in-range value.
        assert_eq!(range_of(1, 10, 4), vec![1, 5, 9]);
        // The direction is the arguments', not the step's — there is no
        // negative step to write.
        assert_eq!(range_of(10, 1, 1), vec![10, 9, 8, 7, 6, 5, 4, 3, 2, 1]);
        assert_eq!(range_of(10, 1, 2), vec![10, 8, 6, 4, 2]);
        // A one-element range, both ways round.
        assert_eq!(range_of(5, 5, 1), vec![5]);
        assert_eq!(range_of(5, 5, 3), vec![5]);
        assert_eq!(range_of(-2, 2, 2), vec![-2, 0, 2]);
    }

    /// A step of zero or less is `THROWN`, not a hang and not a silent
    /// reversal — PHP raises `ValueError` for both.
    // covers: Core\Arr::range
    #[test]
    fn a_step_of_zero_or_less_throws() {
        for step in [0, -1] {
            let mut ctx = Ctx::new(OutputSink::Sink);
            let status = call(
                super::nvs_core_arr_range::HELPER,
                &mut ctx,
                &[Value::int(1), Value::int(5), Value::int(step)],
            )
            .expect_err("a non-positive step is refused");
            assert_eq!(status, nvs_runtime::THROWN);
        }
    }

    /// A `chunk` size of zero is `THROWN` rather than an empty answer: no run
    /// length terminates, so answering `[]` would turn a caller's arithmetic
    /// bug into a loop that quietly does nothing. PHP raises `ValueError`.
    ///
    /// Here rather than in a `.nvst` case because a conformance case cannot
    /// catch at file scope, and the value of this row is the *class* of
    /// failure, not the message.
    // covers: Core\Arr::chunk
    #[test]
    fn a_chunk_size_of_zero_throws() {
        let mut ctx = Ctx::new(OutputSink::Sink);
        let subject = mixed_keys();
        let status = call(
            super::nvs_core_arr_chunk::HELPER,
            &mut ctx,
            &[subject, Value::uint(0), Value::bool(false)],
        )
        .expect_err("a zero run length is refused");
        assert_eq!(status, nvs_runtime::THROWN);
        dropped(subject);
    }

    /// A window is a copy: it renumbers from zero, keeps the subject's own
    /// keys when it is asked to, and takes a reference of its own for every
    /// entry it copies — a missing retain is a double free the moment either
    /// array is dropped.
    ///
    /// Here rather than in a `.nvst` case because the retain is the half no
    /// program can observe; the positions themselves are pinned from Novis.
    // covers: Core\Arr::slice
    #[test]
    fn a_slice_is_a_copy_that_renumbers_unless_it_is_asked_to_keep_the_keys() {
        let mut ctx = Ctx::new(OutputSink::Sink);
        let subject = mixed_keys();
        let window = |ctx: &mut Ctx, preserve: bool| {
            entries_of(
                call(
                    super::nvs_core_arr_slice::HELPER,
                    ctx,
                    &[subject, Value::int(1), Value::int(2), Value::bool(preserve)],
                )
                .expect("a window over three entries never fails"),
            )
        };

        assert_eq!(
            window(&mut ctx, false),
            vec![
                (b"0".to_vec(), b"b".to_vec()),
                (b"1".to_vec(), b"c".to_vec())
            ]
        );
        assert_eq!(
            window(&mut ctx, true),
            vec![
                (b"10".to_vec(), b"b".to_vec()),
                (b"y".to_vec(), b"c".to_vec())
            ]
        );

        // Both windows are released by now, and the subject still holds every
        // value it lent them — which is what the retain bought.
        #[expect(
            unsafe_code,
            reason = "this test still owns the one reference it built above"
        )]
        let still = unsafe { NvsArray::from_raw(subject.array_ptr().expect("an array")) };
        assert_eq!(
            still
                .get(b"y")
                .and_then(|v| v.as_str_bytes().map(<[u8]>::to_vec)),
            Some(b"c".to_vec())
        );
    }

    /// The kept head, the replacement and the kept tail are three walks into
    /// one fresh list: every entry is renumbered, string keys included, and
    /// both subjects keep everything they lent it. The member copies rather
    /// than moves, so neither argument is left short a reference.
    // covers: Core\Arr::replaceRange
    #[test]
    fn a_replaced_range_renumbers_both_sides_and_copies_what_it_carries() {
        let mut replacement = NvsArray::new();
        replacement.set(NvsStr::new(b"k"), Value::text("n"));
        let handed = Value::array(replacement);
        let subject = mixed_keys();

        let mut ctx = Ctx::new(OutputSink::Sink);
        let out = entries_of(
            call(
                super::nvs_core_arr_replace_range::HELPER,
                &mut ctx,
                &[subject, Value::int(1), Value::int(1), handed],
            )
            .expect("a window inside the array never fails"),
        );
        assert_eq!(
            out,
            vec![
                (b"0".to_vec(), b"a".to_vec()),
                (b"1".to_vec(), b"n".to_vec()),
                (b"2".to_vec(), b"c".to_vec())
            ]
        );

        // The result is released by now, and both arguments still hold every
        // value they lent it — which is what the retain bought.
        #[expect(
            unsafe_code,
            reason = "this test still owns the two references it built above, \
                      and the helper borrowed rather than consumed them"
        )]
        let (still, lent) = unsafe {
            (
                NvsArray::from_raw(subject.array_ptr().expect("an array")),
                NvsArray::from_raw(handed.array_ptr().expect("an array")),
            )
        };
        assert_eq!(
            still
                .get(b"10")
                .and_then(|v| v.as_str_bytes().map(<[u8]>::to_vec)),
            Some(b"b".to_vec())
        );
        assert_eq!(
            lent.get(b"k")
                .and_then(|v| v.as_str_bytes().map(<[u8]>::to_vec)),
            Some(b"n".to_vec())
        );
    }

    /// The cursor stops rather than wrapping when the next step would leave
    /// `int` — `rule:types/arithmetic`'s rule applied to a loop this member owns.
    // covers: Core\Arr::range
    #[test]
    fn a_range_whose_next_step_would_overflow_stops() {
        assert_eq!(range_of(i64::MAX - 1, i64::MAX, 4), vec![i64::MAX - 1]);
        assert_eq!(range_of(i64::MIN + 1, i64::MIN, 4), vec![i64::MIN + 1]);
    }

    /// `sort`'s five ABI arguments, with the two callbacks absent — the shape
    /// an options bag with nothing written flattens into.
    ///
    /// Written out here rather than hidden behind a builder because the
    /// *order* is `SORT_OPTIONS`' own declared order, and a paste error that
    /// swapped `order` and `preserveKeys` would otherwise be invisible.
    fn sorted(entries: &[(&[u8], Value)], descending: bool, preserve_keys: bool) -> Vec<Vec<u8>> {
        let mut array = NvsArray::new();
        for (key, value) in entries {
            array.set(NvsStr::new(key), *value);
        }
        let subject = OwnedValue::from(array);
        let mut ctx = Ctx::new(OutputSink::Sink);
        let result = call(
            super::nvs_core_arr_sort::HELPER,
            &mut ctx,
            &[
                subject.get(),
                Value::null(),
                Value::int(i64::from(descending)),
                Value::null(),
                Value::bool(preserve_keys),
            ],
        )
        .expect("sorting comparable values never fails");
        #[expect(
            unsafe_code,
            reason = "the helper returned one fresh reference, which the handle \
                      takes over and releases on drop"
        )]
        let out = unsafe { NvsArray::from_raw(result.array_ptr().expect("sort returns an array")) };
        drop(subject);
        let mut rendered = Vec::new();
        let mut from = 0usize;
        while let Some(slot) = out.next_slot(from) {
            let key = out.key_at(slot).expect("every slot has a key");
            let value = out.value_at(slot).expect("every slot has a value");
            let mut row = key.as_bytes().to_vec();
            row.push(b'=');
            row.extend_from_slice(&rendered_value(value));
            rendered.push(row);
            from = slot + 1;
        }
        rendered
    }

    /// One value as the bytes a test compares — a string's own, or an int's
    /// decimal spelling.
    fn rendered_value(value: Value) -> Vec<u8> {
        value.as_str_bytes().map_or_else(
            || {
                value
                    .as_int()
                    .expect("a test value is a string or an int")
                    .to_string()
                    .into_bytes()
            },
            <[u8]>::to_vec,
        )
    }

    /// Ascending with `preserveKeys` off is PHP's `sort`: renumbered from
    /// zero, insertion order gone. Verified against PHP 8.5's own
    /// `sort(["c" => 3, "a" => 1, "b" => 2])`.
    // covers: Core\Arr::sort
    #[test]
    fn sorting_renumbers_by_default_and_keeps_keys_on_request() {
        let entries: [(&[u8], Value); 3] = [
            (b"c", Value::int(3)),
            (b"a", Value::int(1)),
            (b"b", Value::int(2)),
        ];
        assert_eq!(
            sorted(&entries, false, false),
            vec![b"0=1".to_vec(), b"1=2".to_vec(), b"2=3".to_vec()]
        );
        // PHP's `asort`.
        assert_eq!(
            sorted(&entries, false, true),
            vec![b"a=1".to_vec(), b"b=2".to_vec(), b"c=3".to_vec()]
        );
        // PHP's `arsort`.
        assert_eq!(
            sorted(&entries, true, true),
            vec![b"c=3".to_vec(), b"b=2".to_vec(), b"a=1".to_vec()]
        );
    }

    /// Two strings compare **bytewise**, never numerically — the one
    /// deliberate divergence from PHP's own `sort`, which answers
    /// `["9", "10"]` here because it reads two numeric strings as numbers.
    /// `nvs_core_arr_sort`'s own docs own the reasoning.
    // covers: Core\Arr::sort
    #[test]
    fn two_strings_compare_bytewise_rather_than_numerically() {
        let entries: [(&[u8], Value); 2] = [(b"0", Value::text("9")), (b"1", Value::text("10"))];
        assert_eq!(
            sorted(&entries, false, false),
            vec![b"0=10".to_vec(), b"1=9".to_vec()]
        );
    }

    /// The sort is stable: entries that compare equal come out in the order
    /// they went in, ascending **and** descending, because `Desc` reverses the
    /// comparison rather than the result. PHP 8's sorts are stable the same
    /// way — its own `rsort(["bb", "aa", "cc"])` compared by a constant leaves
    /// them untouched.
    // covers: Core\Arr::sort
    #[test]
    fn equal_entries_keep_their_original_order_in_both_directions() {
        let entries: [(&[u8], Value); 4] = [
            (b"w", Value::int(7)),
            (b"x", Value::int(7)),
            (b"y", Value::int(7)),
            (b"z", Value::int(7)),
        ];
        for descending in [false, true] {
            assert_eq!(
                sorted(&entries, descending, true),
                vec![
                    b"w=7".to_vec(),
                    b"x=7".to_vec(),
                    b"y=7".to_vec(),
                    b"z=7".to_vec()
                ]
            );
        }
    }

    /// An empty array and a one-entry array both come back unchanged rather
    /// than reaching the merge at all — the two sizes a hand-written sort gets
    /// wrong first.
    // covers: Core\Arr::sort
    #[test]
    fn an_empty_and_a_single_entry_array_sort_to_themselves() {
        assert_eq!(sorted(&[], false, true), Vec::<Vec<u8>>::new());
        assert_eq!(
            sorted(&[(b"k", Value::int(1))], true, true),
            vec![b"k=1".to_vec()]
        );
    }

    /// Every run length the bottom-up merge takes a different path through —
    /// an odd tail, a power of two, and one either side — against the same
    /// answer computed by Rust's own sort. This is the check a hand-written
    /// merge actually owes: the `copy_from_slice` that pairs two runs of
    /// unequal length is where it went wrong the first time. The lengths stop
    /// at 17, which has the power of two 16 and one length either side.
    // covers: Core\Arr::sort
    #[test]
    fn every_run_length_merges_to_the_same_answer_a_reference_sort_gives() {
        let longest = 18i64;
        for len in 0..longest {
            // A shape with duplicates, a descending prefix and an ascending
            // tail, so no length is accidentally already sorted.
            let values: Vec<i64> = (0..len).map(|i| (len - i) % 7).collect();
            let entries: Vec<(Vec<u8>, Value)> = values
                .iter()
                .enumerate()
                .map(|(index, value)| (index.to_string().into_bytes(), Value::int(*value)))
                .collect();
            let borrowed: Vec<(&[u8], Value)> = entries
                .iter()
                .map(|(key, value)| (key.as_slice(), *value))
                .collect();

            let mut expected = values.clone();
            expected.sort_unstable();
            let expected: Vec<Vec<u8>> = expected
                .iter()
                .enumerate()
                .map(|(index, value)| format!("{index}={value}").into_bytes())
                .collect();
            assert_eq!(sorted(&borrowed, false, false), expected, "at length {len}");
        }
    }

    /// Two values with no natural order between them are `THROWN`, not a
    /// silent `Equal`. An `int` against an array is such a pair.
    // covers: Core\Arr::sort
    #[test]
    fn a_pair_with_no_natural_order_throws() {
        let mut array = NvsArray::new();
        array.set(NvsStr::new(b"0"), Value::int(1));
        array.set(NvsStr::new(b"1"), Value::array(NvsArray::new()));
        let subject = OwnedValue::from(array);
        let mut ctx = Ctx::new(OutputSink::Sink);
        let status = call(
            super::nvs_core_arr_sort::HELPER,
            &mut ctx,
            &[
                subject.get(),
                Value::null(),
                Value::int(0),
                Value::null(),
                Value::bool(false),
            ],
        )
        .expect_err("an int and an array have no order");
        assert_eq!(status, nvs_runtime::THROWN);
        drop(subject);
    }

    /// An `order` argument that is not one of `Core\Arr::Order`'s two cases is a
    /// contained `FATAL`: the checker refuses an `int` there
    /// (`E_TYPE_MISMATCH`), so reaching this means the compiler let through a
    /// call it should not have.
    // covers: Core\Arr::sort
    #[test]
    fn an_order_outside_the_enum_is_a_contained_fault() {
        let subject = OwnedValue::from(NvsArray::new());
        let mut ctx = Ctx::new(OutputSink::Sink);
        let status = call(
            super::nvs_core_arr_sort::HELPER,
            &mut ctx,
            &[
                subject.get(),
                Value::null(),
                Value::int(7),
                Value::null(),
                Value::bool(false),
            ],
        )
        .expect_err("7 is not a Core\\Arr::Order case");
        assert_eq!(status, nvs_runtime::FATAL);
        drop(subject);
    }

    /// The array half of `rule:iteration/foreach-subjects`'s three shapes: the argument's keys
    /// discarded, its order kept, and `{limit}` honoured. The two object
    /// shapes need compiled code to drive, so they are pinned by
    /// `tests/conformance/core/arr-from-drains-a-sequence.nvst` instead.
    // covers: Core\Arr::from
    #[test]
    fn from_materialises_an_array_as_a_list() {
        let mut entries = NvsArray::new();
        entries.set(NvsStr::new(b"named"), Value::text("a"));
        entries.append(Value::text("b"));
        let subject = OwnedValue::from(entries);

        let mut ctx = Ctx::new(OutputSink::Sink);
        let result = call(
            super::nvs_core_arr_from::HELPER,
            &mut ctx,
            &[subject.get(), Value::null()],
        )
        .expect("an array is one of the three shapes");
        assert_eq!(
            entries_of(result),
            vec![
                (b"0".to_vec(), b"a".to_vec()),
                (b"1".to_vec(), b"b".to_vec()),
            ]
        );

        let mut ctx = Ctx::new(OutputSink::Sink);
        let limited = call(
            super::nvs_core_arr_from::HELPER,
            &mut ctx,
            &[subject.get(), Value::uint(1)],
        )
        .expect("a limit stops the drain");
        assert_eq!(entries_of(limited), vec![(b"0".to_vec(), b"a".to_vec())]);
        drop(subject);
    }

    /// `rule:types/array-combination`'s right-wins combination from Rust: a key the base
    /// already has takes the layer's value in the position it already had, a
    /// key it does not have is appended, and a layer that is not an array is a
    /// contained `FATAL`.
    // covers: Core\Arr::overlay
    #[test]
    fn overlay_replaces_in_place_and_appends_what_is_new() {
        let mut entries = NvsArray::new();
        entries.set(NvsStr::new(b"host"), Value::text("localhost"));
        entries.set(NvsStr::new(b"port"), Value::text("5432"));
        let base = OwnedValue::from(entries);

        let mut layer = NvsArray::new();
        layer.set(NvsStr::new(b"port"), Value::text("6543"));
        layer.set(NvsStr::new(b"user"), Value::text("ada"));
        let mut tail = NvsArray::new();
        tail.append(Value::array(layer));
        let layers = OwnedValue::from(tail);

        let mut ctx = Ctx::new(OutputSink::Sink);
        let result = call(
            super::nvs_core_arr_overlay::HELPER,
            &mut ctx,
            &[base.get(), layers.get()],
        )
        .expect("a base and one layer are what overlay takes");
        assert_eq!(
            entries_of(result),
            vec![
                (b"host".to_vec(), b"localhost".to_vec()),
                (b"port".to_vec(), b"6543".to_vec()),
                (b"user".to_vec(), b"ada".to_vec()),
            ]
        );

        // The checker refuses a layer that is not an array (`E_TYPE_MISMATCH`),
        // so reaching this means the compiler let through a call it should not
        // have, and the member contains it rather than panicking.
        let mut wrong = NvsArray::new();
        wrong.append(Value::int(7));
        let wrong = OwnedValue::from(wrong);
        let mut ctx = Ctx::new(OutputSink::Sink);
        let status = call(
            super::nvs_core_arr_overlay::HELPER,
            &mut ctx,
            &[base.get(), wrong.get()],
        )
        .expect_err("7 is not a layer");
        assert_eq!(status, nvs_runtime::FATAL);
        drop(base);
        drop(layers);
        drop(wrong);
    }

    /// `rule:types/array-combination`'s recursion rule, asked of both members over one
    /// subject: where a key holds a map on both sides, `overlayDeep` combines
    /// the two one level down while `overlay` replaces the whole value. Every
    /// other key answers alike in both, which is what says the recursion is
    /// the only difference.
    // covers: Core\Arr::overlayDeep
    #[test]
    fn overlay_deep_combines_two_maps_where_overlay_replaces_one() {
        let mut db = NvsArray::new();
        db.set(NvsStr::new(b"host"), Value::text("localhost"));
        db.set(NvsStr::new(b"port"), Value::text("5432"));
        let mut log = NvsArray::new();
        log.set(NvsStr::new(b"level"), Value::text("info"));
        let mut entries = NvsArray::new();
        entries.set(NvsStr::new(b"db"), Value::array(db));
        entries.set(NvsStr::new(b"log"), Value::array(log));
        let base = OwnedValue::from(entries);

        let mut over = NvsArray::new();
        over.set(NvsStr::new(b"port"), Value::text("6543"));
        let mut cache = NvsArray::new();
        cache.set(NvsStr::new(b"ttl"), Value::text("60"));
        let mut layer = NvsArray::new();
        layer.set(NvsStr::new(b"db"), Value::array(over));
        layer.set(NvsStr::new(b"cache"), Value::array(cache));
        let mut tail = NvsArray::new();
        tail.append(Value::array(layer));
        let layers = OwnedValue::from(tail);

        let mut ctx = Ctx::new(OutputSink::Sink);
        let deep = call(
            super::nvs_core_arr_overlay_deep::HELPER,
            &mut ctx,
            &[base.get(), layers.get()],
        )
        .expect("a base and one layer are what overlayDeep takes");
        assert_eq!(
            maps_of(deep),
            vec![
                (
                    b"db".to_vec(),
                    vec![
                        (b"host".to_vec(), b"localhost".to_vec()),
                        (b"port".to_vec(), b"6543".to_vec()),
                    ]
                ),
                (b"log".to_vec(), vec![(b"level".to_vec(), b"info".to_vec())]),
                (b"cache".to_vec(), vec![(b"ttl".to_vec(), b"60".to_vec())]),
            ]
        );

        let mut ctx = Ctx::new(OutputSink::Sink);
        let shallow = call(
            super::nvs_core_arr_overlay::HELPER,
            &mut ctx,
            &[base.get(), layers.get()],
        )
        .expect("the same two arrays are what overlay takes");
        assert_eq!(
            maps_of(shallow),
            vec![
                (b"db".to_vec(), vec![(b"port".to_vec(), b"6543".to_vec())]),
                (b"log".to_vec(), vec![(b"level".to_vec(), b"info".to_vec())]),
                (b"cache".to_vec(), vec![(b"ttl".to_vec(), b"60".to_vec())]),
            ]
        );
        drop(base);
        drop(layers);
    }

    /// `rule:types/array-combination`'s left-wins combination from Rust, over two layers
    /// so both halves of the precedence are asked at once: the base keeps a key
    /// it already has, the earlier layer keeps one the later layer repeats, and
    /// a key nobody above holds is appended in the order it was met. A layer
    /// that is not an array is a contained `FATAL`.
    // covers: Core\Arr::underlay
    #[test]
    fn underlay_keeps_the_base_value_and_appends_what_is_new() {
        let mut entries = NvsArray::new();
        entries.set(NvsStr::new(b"host"), Value::text("localhost"));
        entries.set(NvsStr::new(b"port"), Value::text("5432"));
        let base = OwnedValue::from(entries);

        let mut first = NvsArray::new();
        first.set(NvsStr::new(b"port"), Value::text("6543"));
        first.set(NvsStr::new(b"user"), Value::text("ada"));
        let mut second = NvsArray::new();
        second.set(NvsStr::new(b"user"), Value::text("grace"));
        second.set(NvsStr::new(b"sslmode"), Value::text("require"));
        let mut tail = NvsArray::new();
        tail.append(Value::array(first));
        tail.append(Value::array(second));
        let layers = OwnedValue::from(tail);

        let mut ctx = Ctx::new(OutputSink::Sink);
        let result = call(
            super::nvs_core_arr_underlay::HELPER,
            &mut ctx,
            &[base.get(), layers.get()],
        )
        .expect("a base and two layers are what underlay takes");
        assert_eq!(
            entries_of(result),
            vec![
                (b"host".to_vec(), b"localhost".to_vec()),
                (b"port".to_vec(), b"5432".to_vec()),
                (b"user".to_vec(), b"ada".to_vec()),
                (b"sslmode".to_vec(), b"require".to_vec()),
            ]
        );

        // The checker refuses a layer that is not an array (`E_TYPE_MISMATCH`),
        // so reaching this means the compiler let through a call it should not
        // have, and the member contains it rather than panicking.
        let mut wrong = NvsArray::new();
        wrong.append(Value::int(7));
        let wrong = OwnedValue::from(wrong);
        let mut ctx = Ctx::new(OutputSink::Sink);
        let status = call(
            super::nvs_core_arr_underlay::HELPER,
            &mut ctx,
            &[base.get(), wrong.get()],
        )
        .expect_err("7 is not a layer");
        assert_eq!(status, nvs_runtime::FATAL);
        drop(base);
        drop(layers);
        drop(wrong);
    }

    /// `rule:types/array-combination`'s other half from Rust: `appendAll` compares
    /// nothing, so the keys both arrays carried are dropped, the result is
    /// numbered from zero in the order the values were met, and a value two of
    /// the arrays hold is in the result twice.
    // covers: Core\Arr::appendAll
    #[test]
    fn append_all_renumbers_from_zero_and_drops_nothing() {
        let mut entries = NvsArray::new();
        entries.set(NvsStr::new(b"host"), Value::text("localhost"));
        entries.set(NvsStr::new(b"port"), Value::text("5432"));
        let base = OwnedValue::from(entries);

        let mut first = NvsArray::new();
        first.append(Value::text("5432"));
        let empty = NvsArray::new();
        let mut second = NvsArray::new();
        second.set(NvsStr::new(b"user"), Value::text("ada"));
        let mut tail = NvsArray::new();
        tail.append(Value::array(first));
        tail.append(Value::array(empty));
        tail.append(Value::array(second));
        let layers = OwnedValue::from(tail);

        let mut ctx = Ctx::new(OutputSink::Sink);
        let result = call(
            super::nvs_core_arr_append_all::HELPER,
            &mut ctx,
            &[base.get(), layers.get()],
        )
        .expect("a first array and three more are what appendAll takes");
        assert_eq!(
            entries_of(result),
            vec![
                (b"0".to_vec(), b"localhost".to_vec()),
                (b"1".to_vec(), b"5432".to_vec()),
                (b"2".to_vec(), b"5432".to_vec()),
                (b"3".to_vec(), b"ada".to_vec()),
            ]
        );
        drop(base);
        drop(layers);
    }

    /// `rule:types/preserve-keys`'s identity rule from Rust: `difference` keeps `$a`'s own keys
    /// and `$a`'s order, and compares under strict identity, so the text `"3"`
    /// is not removed by the number 3. A call site fills the options it was not
    /// given, so `on` arrives as `Core\Arr::SetOn::Values`' own number and the two
    /// callbacks arrive as null.
    // covers: Core\Arr::difference
    #[test]
    fn diff_keeps_its_own_keys_and_compares_under_identity() {
        let mut entries = NvsArray::new();
        entries.set(NvsStr::new(b"one"), Value::text("1"));
        entries.set(NvsStr::new(b"two"), Value::text("2"));
        entries.set(NvsStr::new(b"three"), Value::text("3"));
        let a = OwnedValue::from(entries);

        let mut other = NvsArray::new();
        other.append(Value::text("2"));
        other.append(Value::int(3));
        let b = OwnedValue::from(other);

        let mut ctx = Ctx::new(OutputSink::Sink);
        let kept = call(
            super::nvs_core_arr_difference::HELPER,
            &mut ctx,
            &[
                a.get(),
                b.get(),
                Value::int(0),
                Value::null(),
                Value::null(),
            ],
        )
        .expect("two arrays and the default options are what diff takes");
        assert_eq!(
            entries_of(kept),
            vec![
                (b"one".to_vec(), b"1".to_vec()),
                (b"three".to_vec(), b"3".to_vec()),
            ]
        );
        drop(a);
        drop(b);
    }

    /// The same question the test above asks, with the other answer kept:
    /// `intersection` keeps the entries `difference` drops, under their own keys and in
    /// `$a`'s order. The subject is the one that test uses, so the two results
    /// together are the whole of `$a` — the text `"3"` is not kept by the
    /// number 3 on either side.
    // covers: Core\Arr::intersection
    #[test]
    fn intersect_keeps_what_diff_drops_under_the_same_identity() {
        let mut entries = NvsArray::new();
        entries.set(NvsStr::new(b"one"), Value::text("1"));
        entries.set(NvsStr::new(b"two"), Value::text("2"));
        entries.set(NvsStr::new(b"three"), Value::text("3"));
        let a = OwnedValue::from(entries);

        let mut other = NvsArray::new();
        other.append(Value::text("2"));
        other.append(Value::int(3));
        let b = OwnedValue::from(other);

        let mut ctx = Ctx::new(OutputSink::Sink);
        let kept = call(
            super::nvs_core_arr_intersection::HELPER,
            &mut ctx,
            &[
                a.get(),
                b.get(),
                Value::int(0),
                Value::null(),
                Value::null(),
            ],
        )
        .expect("two arrays and the default options are what intersect takes");
        assert_eq!(entries_of(kept), vec![(b"two".to_vec(), b"2".to_vec())]);
        drop(a);
        drop(b);
    }

    /// `filter` with a test of `contains` and `difference` or `intersection` keep the
    /// same entries of `$a`, under the same keys: the table of cheaper forms
    /// compiles the first as the second
    /// (`rule:expressions/a-cheaper-form-with-the-same-result-is-compiled-or-named`).
    ///
    /// `filter` keeps an entry exactly where its predicate is truthy, so the
    /// predicate `contains($b, $x)` is called here once per entry. The values
    /// cover each scalar tag, a `float` equal to an `int`, `0.0` beside `-0.0`,
    /// a `NaN`, and two instances of one class, one of them in `$b`.
    #[test]
    fn filter_with_contains_keeps_what_diff_and_intersect_keep() {
        #[expect(
            unsafe_code,
            reason = "the table lives in this thread's `TABLES` until the thread \
                      ends, and the test releases both instances before it \
                      returns — `NvsObj::new`'s whole obligation"
        )]
        fn instance() -> Value {
            let (table, id, _) = table_for("Item".to_owned(), || {
                let mut table = ClassTable::new();
                let id = table.define("Item", &[] as &[&str], &[]);
                (table, id, std::ptr::null())
            });
            Value::object(unsafe { NvsObj::new(table.desc(id)) })
        }
        fn keys_of(result: Value) -> Vec<Vec<u8>> {
            #[expect(
                unsafe_code,
                reason = "the helper returned one fresh reference, which the handle \
                          takes over and releases on drop"
            )]
            let array = unsafe {
                NvsArray::from_raw(result.array_ptr().expect("the member returns an array"))
            };
            let mut out = Vec::new();
            let mut from = 0usize;
            while let Some(slot) = array.next_slot(from) {
                out.push(
                    array
                        .key_at(slot)
                        .expect("a live entry has a key")
                        .as_bytes()
                        .to_vec(),
                );
                from = slot + 1;
            }
            out
        }
        // One more reference for an array to own, so that each array releases
        // its own and the lists below keep theirs.
        #[expect(
            unsafe_code,
            reason = "each value is live: the lists below own one reference until the end"
        )]
        fn held(value: Value) -> Value {
            unsafe { OwnedValue::retained(value) }.into_raw()
        }
        let (kept, other) = (instance(), instance());
        let values = [
            Value::int(2),
            Value::uint(7),
            Value::float(2.0),
            Value::float(0.0),
            Value::float(-0.0),
            Value::float(f64::NAN),
            Value::float(1.5),
            Value::text("2"),
            Value::text("x"),
            Value::bool(true),
            Value::bool(false),
            kept,
            other,
            Value::int(2),
            Value::null(),
        ];
        let theirs: [Vec<Value>; 5] = [
            vec![Value::int(2), Value::float(-0.0), Value::float(f64::NAN)],
            vec![
                Value::float(2.0),
                Value::uint(7),
                Value::text("x"),
                held(kept),
            ],
            vec![Value::bool(false), Value::null(), Value::float(1.5)],
            vec![Value::text("2"), Value::bool(true)],
            Vec::new(),
        ];
        let mut ctx = Ctx::new(OutputSink::Sink);
        for b_values in &theirs {
            let mut entries = NvsArray::new();
            for (index, value) in values.iter().enumerate() {
                entries.set(NvsStr::new(index.to_string().as_bytes()), held(*value));
            }
            let a = Value::array(entries);
            let mut other_side = NvsArray::new();
            for value in b_values {
                other_side.append(held(*value));
            }
            let b = Value::array(other_side);
            let mut present = Vec::new();
            let mut absent = Vec::new();
            for (index, value) in values.iter().enumerate() {
                let found = call(super::nvs_core_arr_contains::HELPER, &mut ctx, &[b, *value])
                    .expect("contains takes an array and a value");
                let key = index.to_string().into_bytes();
                if found.as_bool() == Some(true) {
                    present.push(key);
                } else {
                    absent.push(key);
                }
            }
            let options = [Value::int(0), Value::null(), Value::null()];
            let diff = call(
                super::nvs_core_arr_difference::HELPER,
                &mut ctx,
                &[a, b, options[0], options[1], options[2]],
            )
            .expect("two arrays and the default options are what diff takes");
            let intersect = call(
                super::nvs_core_arr_intersection::HELPER,
                &mut ctx,
                &[a, b, options[0], options[1], options[2]],
            )
            .expect("two arrays and the default options are what intersect takes");
            assert_eq!(
                keys_of(diff),
                absent,
                "diff against {} values",
                b_values.len()
            );
            assert_eq!(
                keys_of(intersect),
                present,
                "intersect against {} values",
                b_values.len()
            );
            dropped(a);
            dropped(b);
        }
        values
            .into_iter()
            .chain(theirs.into_iter().flatten())
            .for_each(dropped);
    }

    /// `unique` keeps the *first* occurrence of a value under its own key, and
    /// compares by strict identity — the half `array_unique`'s `SORT_STRING`
    /// default collapses. The second call is where identity is visible: the
    /// number 1 and the text `"1"` are two entries, so both survive.
    // covers: Core\Arr::unique
    #[test]
    fn unique_keeps_the_first_occurrence_and_compares_under_identity() {
        let mut entries = NvsArray::new();
        entries.set(NvsStr::new(b"one"), Value::text("a"));
        entries.set(NvsStr::new(b"two"), Value::text("b"));
        entries.set(NvsStr::new(b"three"), Value::text("a"));
        let a = OwnedValue::from(entries);

        let mut ctx = Ctx::new(OutputSink::Sink);
        let kept = call(
            super::nvs_core_arr_unique::HELPER,
            &mut ctx,
            &[a.get(), Value::null()],
        )
        .expect("an array and the default option are what unique takes");
        assert_eq!(
            entries_of(kept),
            vec![
                (b"one".to_vec(), b"a".to_vec()),
                (b"two".to_vec(), b"b".to_vec())
            ]
        );

        let mut spellings = NvsArray::new();
        spellings.append(Value::int(1));
        spellings.append(Value::text("1"));
        let b = OwnedValue::from(spellings);

        let mut ctx = Ctx::new(OutputSink::Sink);
        let both = call(
            super::nvs_core_arr_unique::HELPER,
            &mut ctx,
            &[b.get(), Value::null()],
        )
        .expect("an array and the default option are what unique takes");
        assert_eq!(length_of(both), 2);
        drop(a);
        drop(b);
    }

    /// A wrong tag is a contained `FATAL`, not a panic that takes the process
    /// down — the check every helper's argument decoding owes.
    #[test]
    fn a_non_array_argument_is_a_contained_fault() {
        let mut ctx = Ctx::new(OutputSink::Sink);
        let status = call(
            super::nvs_core_arr_count::HELPER,
            &mut ctx,
            &[Value::int(7)],
        )
        .expect_err("an int is not an array");
        assert_eq!(status, nvs_runtime::FATAL);

        // `map` decodes its subject before it ever looks at the callback, so a
        // wrong subject is reported rather than reaching `call_callable` with a
        // value that is not a callable either.
        let mut ctx = Ctx::new(OutputSink::Sink);
        let status = call(
            super::nvs_core_arr_map::HELPER,
            &mut ctx,
            &[Value::int(7), Value::int(7)],
        )
        .expect_err("an int is not an array");
        assert_eq!(status, nvs_runtime::FATAL);
    }

    /// The deliberate divergence from `array_shift`/`array_pop`, which renumber
    /// the integer keys and keep the string ones: PHP answers `0,y` and `x,10`
    /// for this subject, and both members answer with the surviving keys
    /// untouched.
    #[test]
    fn dropping_an_end_entry_leaves_every_surviving_key_alone() {
        let mut ctx = Ctx::new(OutputSink::Sink);
        let (first, last) = (mixed_keys(), mixed_keys());

        let tail = call(
            super::nvs_core_arr_without_first::HELPER,
            &mut ctx,
            &[first],
        )
        .expect("dropping the first entry never fails");
        assert_eq!(
            entries_of(tail),
            vec![
                (b"10".to_vec(), b"b".to_vec()),
                (b"y".to_vec(), b"c".to_vec()),
            ]
        );

        let head = call(super::nvs_core_arr_without_last::HELPER, &mut ctx, &[last])
            .expect("dropping the last entry never fails");
        assert_eq!(
            entries_of(head),
            vec![
                (b"x".to_vec(), b"a".to_vec()),
                (b"10".to_vec(), b"b".to_vec()),
            ]
        );
        dropped(first);
        dropped(last);
    }

    /// Neither member is a special case at the ends: an empty array has nothing
    /// to drop and a one-entry array drops all it has, rather than PHP's
    /// `null`-and-a-warning for the element `array_shift` would have returned.
    #[test]
    fn dropping_from_an_empty_or_single_entry_array_yields_an_empty_one() {
        let mut ctx = Ctx::new(OutputSink::Sink);
        let mut single = NvsArray::new();
        single.set(NvsStr::new(b"only"), Value::text("a"));

        for member in [
            super::nvs_core_arr_without_first::HELPER,
            super::nvs_core_arr_without_last::HELPER,
        ] {
            for subject in [
                OwnedValue::from(NvsArray::new()),
                OwnedValue::from(single.clone()),
            ] {
                let result =
                    call(member, &mut ctx, &[subject.get()]).expect("dropping never fails");
                assert_eq!(entries_of(result), vec![]);
            }
        }
    }

    /// Verified against PHP 8.5's `array_combine`: pairing is by position, the
    /// keys array's own keys are discarded, and an `int` key arrives under its
    /// decimal spelling the way every other key position normalizes it.
    // covers: Core\Arr::fromKeysAndValues
    #[test]
    fn from_keys_and_values_pairs_by_position_and_normalizes_each_key() {
        let mut keys = NvsArray::new();
        keys.set(NvsStr::new(b"ignored"), Value::text("a"));
        keys.append(Value::int(10));
        let mut values = NvsArray::new();
        values.append(Value::text("first"));
        values.set(NvsStr::new(b"also ignored"), Value::text("second"));
        let (keys, values) = (Value::array(keys), Value::array(values));

        let mut ctx = Ctx::new(OutputSink::Sink);
        let result = call(
            super::nvs_core_arr_from_keys_and_values::HELPER,
            &mut ctx,
            &[keys, values],
        )
        .expect("two arrays of the same length combine");
        assert_eq!(
            entries_of(result),
            vec![
                (b"a".to_vec(), b"first".to_vec()),
                (b"10".to_vec(), b"second".to_vec()),
            ]
        );
        dropped(keys);
        dropped(values);
    }

    /// `rule:core-api/shape-rules` R4: PHP 8 raises a `ValueError` here rather than pairing what
    /// it can, and silently dropping the excess would lose data.
    // covers: Core\Arr::fromKeysAndValues
    #[test]
    fn two_arrays_of_different_lengths_do_not_combine() {
        let mut keys = NvsArray::new();
        keys.append(Value::text("a"));
        let mut values = NvsArray::new();
        values.append(Value::int(1));
        values.append(Value::int(2));
        let (keys, values) = (Value::array(keys), Value::array(values));

        let mut ctx = Ctx::new(OutputSink::Sink);
        let status = call(
            super::nvs_core_arr_from_keys_and_values::HELPER,
            &mut ctx,
            &[keys, values],
        )
        .expect_err("one key cannot carry two values");
        assert_eq!(status, nvs_runtime::THROWN);
        dropped(keys);
        dropped(values);
    }

    /// The `(bucket, count)` pairs a `groupCounts` result holds, in cursor order —
    /// `entries_of`'s counterpart for the one member whose values are `uint`
    /// rather than strings.
    fn counts_of(result: Value) -> Vec<(Vec<u8>, u64)> {
        #[expect(
            unsafe_code,
            reason = "the helper returned one fresh reference, which the handle \
                      takes over and releases on drop"
        )]
        let array =
            unsafe { NvsArray::from_raw(result.array_ptr().expect("the member returns an array")) };
        let mut out = Vec::new();
        let mut from = 0usize;
        while let Some(slot) = array.next_slot(from) {
            let key = array.key_at(slot).expect("a live entry has a key");
            let count = array
                .value_at(slot)
                .and_then(|value| value.as_uint())
                .expect("every count is a uint");
            out.push((key.as_bytes().to_vec(), count));
            from = slot + 1;
        }
        out
    }

    /// Verified against PHP 8.5's `array_count_values`, first-occurrence order
    /// included. The `1`/`"1"` pair is the half PHP shares with every other key
    /// position and this member reaches through `key_bytes`.
    // covers: Core\Arr::groupCounts
    #[test]
    fn count_by_counts_each_bucket_in_first_occurrence_order() {
        let mut array = NvsArray::new();
        array.append(Value::text("red"));
        array.append(Value::int(1));
        array.append(Value::text("red"));
        array.append(Value::text("1"));
        array.append(Value::text("blue"));
        let subject = Value::array(array);

        let mut ctx = Ctx::new(OutputSink::Sink);
        let result = call(
            super::nvs_core_arr_group_counts::HELPER,
            &mut ctx,
            &[subject, Value::null()],
        )
        .expect("int and string values both name a bucket");
        assert_eq!(
            counts_of(result),
            vec![
                (b"red".to_vec(), 2),
                (b"1".to_vec(), 2),
                (b"blue".to_vec(), 1),
            ]
        );
        dropped(subject);
    }

    /// A value that cannot name a bucket and has no `by` to name one for it is
    /// a throw, not PHP's warn-and-skip — `flip`'s treatment of the identical
    /// situation.
    #[test]
    fn counting_by_a_value_that_is_not_a_key_throws() {
        let mut array = NvsArray::new();
        array.append(Value::float(1.5));
        let subject = Value::array(array);

        let mut ctx = Ctx::new(OutputSink::Sink);
        let status = call(
            super::nvs_core_arr_group_counts::HELPER,
            &mut ctx,
            &[subject, Value::null()],
        )
        .expect_err("a float is not a key");
        assert_eq!(status, nvs_runtime::FATAL);
        dropped(subject);
    }

    /// The two ends of [`super::compare_values`]'s total order, and the tie
    /// rule that makes `min($a) === first(sort($a))` hold: the **first**
    /// extreme wins, which the float `1.0` ahead of the int `1` makes visible
    /// — the two compare equal and only one of them is a `float`. An empty
    /// subject is `null` at both ends, `rule:core-api/shape-rules` R5's
    /// absence spelling where PHP raises a `ValueError`.
    // covers: Core\Arr::min, Core\Arr::max
    #[test]
    fn min_and_max_take_the_first_extreme_and_an_empty_array_has_neither() {
        let mut entries = NvsArray::new();
        entries.append(Value::float(1.0));
        entries.append(Value::int(3));
        entries.append(Value::int(1));
        let subject = OwnedValue::from(entries);

        let mut ctx = Ctx::new(OutputSink::Sink);
        let smallest = call(super::nvs_core_arr_min::HELPER, &mut ctx, &[subject.get()])
            .expect("three numbers have an order");
        assert_eq!(smallest.as_float(), Some(1.0));
        let largest = call(super::nvs_core_arr_max::HELPER, &mut ctx, &[subject.get()])
            .expect("three numbers have an order");
        assert_eq!(largest.as_int(), Some(3));

        for helper in [
            super::nvs_core_arr_min::HELPER,
            super::nvs_core_arr_max::HELPER,
        ] {
            let empty = Value::array(NvsArray::new());
            let answer = call(helper, &mut ctx, &[empty]).expect("an empty array is not a failure");
            assert_eq!(answer.tag_byte(), nvs_runtime::Tag::Null as u8);
            dropped(empty);
        }
        drop(subject);
    }

    /// Both halves of the divergence from PHP's `min`, which compares loosely.
    /// PHP answers `0` for `min([0, "a"])` by casting the `int` to a string;
    /// here a `string` and an `int` have no order at all and the member
    /// throws. PHP answers `"50"` for `min(["1e2", "50"])` by reading two
    /// numeral strings as numbers; here strings compare bytewise, exactly as
    /// [`super::nvs_core_arr_sort`] does, so `"1e2"` is the smaller text.
    // covers: Core\Arr::min, Core\Arr::max
    #[test]
    fn min_has_no_order_across_tags_and_compares_numeral_strings_bytewise() {
        let mut mixed = NvsArray::new();
        mixed.append(Value::int(0));
        mixed.append(Value::text("a"));
        let loose = OwnedValue::from(mixed);

        let mut ctx = Ctx::new(OutputSink::Sink);
        let status = call(super::nvs_core_arr_min::HELPER, &mut ctx, &[loose.get()])
            .expect_err("a string and an int have no order between them");
        assert_eq!(status, nvs_runtime::THROWN);

        let mut numerals = NvsArray::new();
        numerals.append(Value::text("1e2"));
        numerals.append(Value::text("50"));
        let texts = OwnedValue::from(numerals);

        let mut ctx = Ctx::new(OutputSink::Sink);
        let smallest = call(super::nvs_core_arr_min::HELPER, &mut ctx, &[texts.get()])
            .expect("two strings have an order");
        assert_eq!(rendered_value(smallest), b"1e2");
        dropped(smallest);
        let largest = call(super::nvs_core_arr_max::HELPER, &mut ctx, &[texts.get()])
            .expect("two strings have an order");
        assert_eq!(rendered_value(largest), b"50");
        dropped(largest);
        drop(loose);
        drop(texts);
    }

    /// The promotion [`super::Total`] applies entry by entry: two `int`s stay
    /// an `int`, and one `float` anywhere makes the total a `float`. The empty
    /// array is the operation's identity, `int` `0`, which is `array_sum`'s
    /// answer as well.
    // covers: Core\Arr::sum
    #[test]
    fn sum_promotes_entry_by_entry_and_is_zero_over_nothing() {
        let mut whole = NvsArray::new();
        whole.append(Value::int(2));
        whole.append(Value::int(40));
        let ints = OwnedValue::from(whole);

        let mut ctx = Ctx::new(OutputSink::Sink);
        let total = call(super::nvs_core_arr_sum::HELPER, &mut ctx, &[ints.get()])
            .expect("two ints add up");
        assert_eq!(total.as_int(), Some(42));

        let mut mixed = NvsArray::new();
        mixed.append(Value::int(2));
        mixed.append(Value::float(0.5));
        let numbers = OwnedValue::from(mixed);

        let promoted = call(super::nvs_core_arr_sum::HELPER, &mut ctx, &[numbers.get()])
            .expect("an int and a float add up");
        assert_eq!(promoted.as_float(), Some(2.5));

        let nothing = OwnedValue::from(NvsArray::new());
        let empty = call(super::nvs_core_arr_sum::HELPER, &mut ctx, &[nothing.get()])
            .expect("the empty array is the identity");
        assert_eq!(empty.as_int(), Some(0));
        drop(ints);
        drop(numbers);
        drop(nothing);
    }

    /// A total past `int`'s range throws rather than wrapping or becoming a
    /// `float`, which is `rule:types/arithmetic`'s row verbatim and the
    /// deliberate divergence from `array_sum`: PHP answers
    /// `1.8446744073709552E+19` for two copies of its largest `int`.
    // covers: Core\Arr::sum
    #[test]
    fn a_sum_past_ints_range_throws_rather_than_wrapping() {
        let mut array = NvsArray::new();
        array.append(Value::int(i64::MAX));
        array.append(Value::int(1));
        let subject = Value::array(array);

        let mut ctx = Ctx::new(OutputSink::Sink);
        let status = call(super::nvs_core_arr_sum::HELPER, &mut ctx, &[subject])
            .expect_err("the total leaves `int`'s range");
        assert_eq!(status, nvs_runtime::THROWN);
        dropped(subject);
    }

    /// [`super::nvs_core_arr_product`] is [`super::nvs_core_arr_sum`]'s fold
    /// over the other operator, so what it owes on its own is its own
    /// identity: the empty array is `int` `1` where the sum's is `0`. The
    /// promotion is the shared one, and a product past `int`'s range throws,
    /// which is the divergence from `array_product`: PHP answers
    /// `1.8446744073709552E+19` for `int`'s largest value doubled.
    // covers: Core\Arr::product
    #[test]
    fn product_folds_from_one_and_throws_past_ints_range() {
        let mut ctx = Ctx::new(OutputSink::Sink);

        let nothing = Value::array(NvsArray::new());
        let empty = call(super::nvs_core_arr_product::HELPER, &mut ctx, &[nothing])
            .expect("the empty array is the identity");
        assert_eq!(empty.as_int(), Some(1));
        dropped(nothing);

        let mut mixed = NvsArray::new();
        mixed.append(Value::int(3));
        mixed.append(Value::float(0.5));
        let numbers = OwnedValue::from(mixed);
        let promoted = call(
            super::nvs_core_arr_product::HELPER,
            &mut ctx,
            &[numbers.get()],
        )
        .expect("an int and a float multiply");
        assert_eq!(promoted.as_float(), Some(1.5));

        let mut large = NvsArray::new();
        large.append(Value::int(i64::MAX));
        large.append(Value::int(2));
        let doubled = OwnedValue::from(large);
        let status = call(
            super::nvs_core_arr_product::HELPER,
            &mut ctx,
            &[doubled.get()],
        )
        .expect_err("the product leaves `int`'s range");
        assert_eq!(status, nvs_runtime::THROWN);
        drop(numbers);
        drop(doubled);
    }

    /// What [`super::nvs_core_arr_average`] owes past the shared fold: the
    /// empty array is `null` rather than a division by zero, and an exact
    /// total divides exactly, at the widest scale the quotient admits. Every
    /// other total divides as a `float`, which is what makes the result type a
    /// union.
    // covers: Core\Arr::average
    #[test]
    fn an_average_is_null_over_nothing_and_divides_a_decimal_total_exactly() {
        let mut ctx = Ctx::new(OutputSink::Sink);

        let empty = Value::array(NvsArray::new());
        let nothing = call(super::nvs_core_arr_average::HELPER, &mut ctx, &[empty])
            .expect("the empty array is an answer rather than a failure");
        assert_eq!(nothing.tag_byte(), Tag::Null as u8);
        dropped(empty);

        let mut whole = NvsArray::new();
        whole.append(Value::int(4));
        whole.append(Value::int(5));
        let ints = OwnedValue::from(whole);
        let mean = call(super::nvs_core_arr_average::HELPER, &mut ctx, &[ints.get()])
            .expect("two ints have a mean");
        assert_eq!(mean.as_float(), Some(4.5));

        let mut thirds = NvsArray::new();
        for entry in [1, 0, 0] {
            thirds.append(Value::decimal(super::Decimal::from_i64(entry)));
        }
        let exact = OwnedValue::from(thirds);
        let third = call(
            super::nvs_core_arr_average::HELPER,
            &mut ctx,
            &[exact.get()],
        )
        .expect("three decimals have a mean");
        assert_eq!(third.tag_byte(), Tag::Decimal as u8);
        assert_eq!(
            third.as_decimal(),
            super::Decimal::from_i64(1).checked_div(super::Decimal::from_i64(3))
        );
        drop(ints);
        drop(exact);
    }

    /// The deliberate divergence from `array_pad`, which renumbers the integer
    /// keys and keeps the string ones: PHP answers
    /// `{"0":"z","x":"a","1":"b","y":"c"}` for this subject padded on the left
    /// — the padding does not even end up contiguous — where this renumbers
    /// every key, on both sides alike.
    #[test]
    fn padding_renumbers_every_key_rather_than_only_the_integer_ones() {
        let mut ctx = Ctx::new(OutputSink::Sink);
        let pad = Value::text("z");
        let (first, second) = (mixed_keys(), mixed_keys());

        let started = call(
            super::nvs_core_arr_pad_start::HELPER,
            &mut ctx,
            &[first, Value::uint(4), pad],
        )
        .expect("padding a three-entry array to four never fails");
        assert_eq!(
            entries_of(started),
            vec![
                (b"0".to_vec(), b"z".to_vec()),
                (b"1".to_vec(), b"a".to_vec()),
                (b"2".to_vec(), b"b".to_vec()),
                (b"3".to_vec(), b"c".to_vec()),
            ]
        );

        let ended = call(
            super::nvs_core_arr_pad_end::HELPER,
            &mut ctx,
            &[second, Value::uint(4), pad],
        )
        .expect("padding a three-entry array to four never fails");
        assert_eq!(
            entries_of(ended),
            vec![
                (b"0".to_vec(), b"a".to_vec()),
                (b"1".to_vec(), b"b".to_vec()),
                (b"2".to_vec(), b"c".to_vec()),
                (b"3".to_vec(), b"z".to_vec()),
            ]
        );
        dropped(first);
        dropped(second);
        dropped(pad);
    }

    /// A subject already at or past the size adds nothing — PHP's own answer,
    /// except that the keys go here too, since this member has already said it
    /// does not keep them.
    #[test]
    fn a_subject_already_long_enough_gains_no_entries() {
        let mut ctx = Ctx::new(OutputSink::Sink);
        for member in [
            super::nvs_core_arr_pad_start::HELPER,
            super::nvs_core_arr_pad_end::HELPER,
        ] {
            for size in [0u64, 3] {
                let (subject, pad) = (mixed_keys(), Value::text("z"));
                let result = call(member, &mut ctx, &[subject, Value::uint(size), pad])
                    .expect("padding to a size already reached never fails");
                assert_eq!(
                    entries_of(result),
                    vec![
                        (b"0".to_vec(), b"a".to_vec()),
                        (b"1".to_vec(), b"b".to_vec()),
                        (b"2".to_vec(), b"c".to_vec()),
                    ]
                );
                dropped(subject);
                dropped(pad);
            }
        }
    }

    /// Verified against PHP 8.5's `array_fill(0, ...)`; the `$start_index`
    /// overload PHP also has is [`super::nvs_core_arr_fill_keys`]'s job here,
    /// and this member's own docs own why.
    // covers: Core\Arr::fill
    #[test]
    fn fill_repeats_one_value_under_a_fresh_run_of_keys() {
        let mut ctx = Ctx::new(OutputSink::Sink);
        let result = call(
            super::nvs_core_arr_fill::HELPER,
            &mut ctx,
            &[Value::uint(3), Value::text("v")],
        )
        .expect("filling never fails");
        assert_eq!(
            entries_of(result),
            vec![
                (b"0".to_vec(), b"v".to_vec()),
                (b"1".to_vec(), b"v".to_vec()),
                (b"2".to_vec(), b"v".to_vec()),
            ]
        );

        let none = call(
            super::nvs_core_arr_fill::HELPER,
            &mut ctx,
            &[Value::uint(0), Value::text("v")],
        )
        .expect("a count of zero is an empty array, not a throw");
        assert_eq!(entries_of(none), vec![]);
    }

    /// Verified against PHP 8.5's `array_fill_keys`, duplicate collapse
    /// included: the keys array contributes its values, each normalized the
    /// way every other key position normalizes one.
    // covers: Core\Arr::fillKeys
    #[test]
    fn fill_keys_stores_one_value_under_each_distinct_key() {
        let mut keys = NvsArray::new();
        keys.set(NvsStr::new(b"ignored"), Value::text("a"));
        keys.append(Value::int(10));
        keys.append(Value::text("a"));
        keys.append(Value::text("10"));
        let keys = Value::array(keys);

        let mut ctx = Ctx::new(OutputSink::Sink);
        let result = call(
            super::nvs_core_arr_fill_keys::HELPER,
            &mut ctx,
            &[keys, Value::text("v")],
        )
        .expect("filling keys never fails");
        assert_eq!(
            entries_of(result),
            vec![
                (b"a".to_vec(), b"v".to_vec()),
                (b"10".to_vec(), b"v".to_vec()),
            ]
        );
        dropped(keys);
    }

    /// A key that is not an `int`, `uint` or `string` is a throw rather than
    /// PHP's warn-and-skip — `flip`'s and `groupCounts`'s treatment of the
    /// identical situation.
    // covers: Core\Arr::fillKeys
    #[test]
    fn filling_under_a_key_that_is_not_a_key_throws() {
        let mut keys = NvsArray::new();
        keys.append(Value::float(1.5));
        let keys = Value::array(keys);

        let mut ctx = Ctx::new(OutputSink::Sink);
        let status = call(
            super::nvs_core_arr_fill_keys::HELPER,
            &mut ctx,
            &[keys, Value::text("v")],
        )
        .expect_err("a float is not a key");
        assert_eq!(status, nvs_runtime::FATAL);
        dropped(keys);
    }

    /// The four ends of a map, over a subject whose insertion order is not its
    /// key order — so an implementation that read the hash rather than the
    /// insertion list would answer differently.
    // covers: Core\Arr::first, Core\Arr::last, Core\Arr::firstKey, Core\Arr::lastKey
    #[test]
    fn the_four_end_members_read_insertion_order() {
        let mut ctx = Ctx::new(OutputSink::Sink);
        let asked = |ctx: &mut Ctx, helper: nvs_runtime::Helper| {
            let subject = mixed_keys();
            let answer = call(helper, ctx, &[subject]).expect("asking an end never fails");
            let rendered = rendered_value(answer);
            dropped(answer);
            dropped(subject);
            rendered
        };
        assert_eq!(asked(&mut ctx, super::nvs_core_arr_first::HELPER), b"a");
        assert_eq!(asked(&mut ctx, super::nvs_core_arr_last::HELPER), b"c");
        assert_eq!(asked(&mut ctx, super::nvs_core_arr_first_key::HELPER), b"x");
        assert_eq!(asked(&mut ctx, super::nvs_core_arr_last_key::HELPER), b"y");
    }

    /// An empty subject answers `null` at all four ends rather than throwing —
    /// `rule:core-api/shape-rules` R5's absence spelling, not R4's failure.
    // covers: Core\Arr::first, Core\Arr::last, Core\Arr::firstKey, Core\Arr::lastKey
    #[test]
    fn an_empty_array_has_no_ends() {
        let mut ctx = Ctx::new(OutputSink::Sink);
        for helper in [
            super::nvs_core_arr_first::HELPER,
            super::nvs_core_arr_last::HELPER,
            super::nvs_core_arr_first_key::HELPER,
            super::nvs_core_arr_last_key::HELPER,
        ] {
            let empty = Value::array(NvsArray::new());
            let answer = call(helper, &mut ctx, &[empty]).expect("an empty array is not a failure");
            assert_eq!(answer.tag_byte(), nvs_runtime::Tag::Null as u8);
            dropped(empty);
        }
    }

    /// Reading an end retains what it hands back: the answer outlives the
    /// subject, so the entry's own reference cannot be the one returned.
    #[test]
    fn an_end_value_is_a_reference_of_its_own() {
        let mut array = NvsArray::new();
        let held = NvsStr::new(b"only");
        let before = held.refcount();
        #[expect(
            clippy::disallowed_methods,
            reason = "the test's byte literal is UTF-8"
        )]
        array.append(Value::str(held));
        let subject = OwnedValue::from(array);

        let mut ctx = Ctx::new(OutputSink::Sink);
        let answer = call(
            super::nvs_core_arr_first::HELPER,
            &mut ctx,
            &[subject.get()],
        )
        .expect("a one-entry array");
        #[expect(unsafe_code, reason = "the answer is a fresh reference this test owns")]
        let answer = unsafe { OwnedValue::from_raw(answer) };
        #[expect(
            unsafe_code,
            reason = "the answer is live while its handle is, and this handle \
                      only reads a count, so it must not release one"
        )]
        let handle = std::mem::ManuallyDrop::new(unsafe {
            NvsStr::from_raw(answer.get().str_ptr().expect("a string"))
        });
        assert_eq!(handle.refcount(), before + 1);
        drop(answer);
        drop(subject);
    }

    /// `find`/`findKey` answer from the *first* match, and `any`/`all` answer
    /// an empty subject the two vacuous ways round. The predicate here is
    /// `Value::null()`, which `call_callable` rejects — so these go through the
    /// conformance suite instead, and what is checked here is the one shape a
    /// unit test can reach: a non-array subject.
    #[test]
    fn a_predicate_member_over_a_non_array_subject_is_a_contained_fault() {
        let mut ctx = Ctx::new(OutputSink::Sink);
        for helper in [
            super::nvs_core_arr_find::HELPER,
            super::nvs_core_arr_find_key::HELPER,
            super::nvs_core_arr_any::HELPER,
            super::nvs_core_arr_all::HELPER,
        ] {
            let status = call(helper, &mut ctx, &[Value::int(1), Value::null()])
                .expect_err("an int is not an array");
            assert_eq!(status, nvs_runtime::FATAL);
        }
    }

    /// The whole of what a shape asks for, over three of the wire types a form
    /// or a program hands one: every field the shape names is on the instance,
    /// at the slot its sorted position gives it.
    // covers: Core\Arr::shapeAs
    #[test]
    fn an_array_hydrates_into_every_field_the_shape_names() {
        let contract = shape_of(&[
            ("flag", CodecTy::Bool, true, false),
            ("n", CodecTy::Int, true, false),
            ("name", CodecTy::Str, true, false),
        ]);
        let subject = array_of([
            ("n", Value::int(7)),
            ("name", Value::text("ada")),
            ("flag", Value::bool(true)),
        ]);

        let mut ctx = Ctx::new(OutputSink::Sink);
        let built = shape_as(&mut ctx, contract, subject).expect("every field matched");
        assert_eq!(field_at(built, 0).as_bool(), Some(true));
        assert_eq!(field_at(built, 1).as_int(), Some(7));
        assert_eq!(text_at(built, 2), "ada");

        dropped(built);
        dropped(subject);
    }

    /// `rule:types/conversion`'s `string` → number rows, asserted on both
    /// sides: the whole-string reading is what `as` does, so `"42"` converts
    /// and `"42abc"` does not, and a negative reaches `int` where `uint`
    /// refuses it. Nothing new enters that table for this member — the rows
    /// are `nvs_runtime::to_int` and `nvs_runtime::to_uint`, which are the two
    /// `$mixed as int` and `$mixed as uint` already go through.
    #[test]
    fn a_numeric_string_reaches_an_int_field_by_the_same_rule_as_would() {
        let signed = shape_of(&[("n", CodecTy::Int, true, false)]);
        let unsigned = shape_of(&[("n", CodecTy::Uint, true, false)]);
        let mut ctx = Ctx::new(OutputSink::Sink);

        let asked = |ctx: &mut Ctx, contract: (*const ClassDesc, *const ShapeCodec), text: &str| {
            let subject = array_of([("n", Value::text(text))]);
            let answer = shape_as(ctx, contract, subject).map(|built| {
                let field = field_at(built, 0);
                let number = field.as_int().or_else(|| {
                    field
                        .as_uint()
                        .map(|value| i64::try_from(value).expect("a test's literals are small"))
                });
                dropped(built);
                number
            });
            dropped(subject);
            answer
        };

        assert_eq!(asked(&mut ctx, signed, "42"), Ok(Some(42)));
        assert_eq!(asked(&mut ctx, signed, "-7"), Ok(Some(-7)));
        assert_eq!(asked(&mut ctx, unsigned, "42"), Ok(Some(42)));
        // The *whole* string, so there is no prefix parse and no empty one.
        assert!(asked(&mut ctx, signed, "42abc").is_err());
        assert!(asked(&mut ctx, signed, "").is_err());
        // `string` → `uint` is exact, so the sign is where that row stops.
        assert!(asked(&mut ctx, unsigned, "-7").is_err());
    }

    /// A value no row converts is one failed field, and the issue names the
    /// field rather than only the call — which is what makes the report usable
    /// by a form. `bool` is the type no conversion lands on at all, so a `"1"`
    /// there is the clearest case of the table being closed.
    #[test]
    fn a_value_as_refuses_is_a_failure_naming_its_field() {
        let contract = shape_of(&[("flag", CodecTy::Bool, true, false)]);
        let subject = array_of([("flag", Value::text("1"))]);

        let mut ctx = Ctx::new(OutputSink::Sink);
        let failure = hydrated_failure(&mut ctx, contract, subject, crate::json::Reading::Values);
        let issues = issues_of(&failure);
        assert_eq!(issues.len(), 1);
        assert_eq!(issues[0].0, "flag");
        dropped_fault(failure);
    }

    /// `rule:core-api/required-optional-and-nullable`'s first column, asserted
    /// in both directions at once: presence is the field's `required` bit and
    /// nothing else, so an absent required key fails while an absent optional
    /// one leaves its slot unwritten — `rule:types/shape-type`'s "the shape
    /// proves its type and not its presence".
    #[test]
    fn an_absent_required_key_is_a_failure_and_an_absent_optional_one_is_not() {
        let contract = shape_of(&[
            ("a", CodecTy::Int, true, false),
            ("b", CodecTy::Int, false, false),
        ]);
        let mut ctx = Ctx::new(OutputSink::Sink);

        let only_required = array_of([("a", Value::int(1))]);
        let built = shape_as(&mut ctx, contract, only_required)
            .expect("an absent optional key is not a failure");
        assert_eq!(field_at(built, 0).as_int(), Some(1));
        assert_eq!(
            field_at(built, 1).tag(),
            Some(Tag::Unset),
            "an absent optional key is never written, rather than written null"
        );
        dropped(built);
        dropped(only_required);

        let only_optional = array_of([("b", Value::int(2))]);
        assert!(
            shape_as(&mut ctx, contract, only_optional).is_err(),
            "an absent required key is a failure whatever its type admits"
        );
        dropped(only_optional);
    }

    /// `rule:types/shape-type`'s width subtyping over loose values: a source
    /// with more keys than the shape names still satisfies it, the extra key
    /// is not copied onto the instance, and the subject is left as the caller
    /// wrote it.
    #[expect(
        unsafe_code,
        reason = "this test owns the array it built, and this thread's `TABLES` \
                  keeps the descriptor, so both are live for the length of the \
                  assertions"
    )]
    #[test]
    fn a_key_the_shape_does_not_name_is_left_behind() {
        let contract = shape_of(&[("n", CodecTy::Int, true, false)]);
        let subject = array_of([
            ("n", Value::int(1)),
            ("extra", Value::text("kept")),
            ("csrf", Value::int(9)),
        ]);

        let mut ctx = Ctx::new(OutputSink::Sink);
        let built = shape_as(&mut ctx, contract, subject).expect("extra keys are ignored");
        assert_eq!(field_at(built, 0).as_int(), Some(1));

        let source = std::mem::ManuallyDrop::new(unsafe {
            NvsArray::from_raw(subject.array_ptr().expect("an array"))
        });
        assert_eq!(source.count(), 3, "the subject is the caller's, untouched");
        assert_eq!(
            unsafe { &*contract.0 }.field_count(),
            1,
            "the instance carries the shape's slots and no others"
        );

        dropped(built);
        dropped(subject);
    }

    /// `rule:core-classes/derive-reports-every-field` through this door: three
    /// bad fields arrive as **one** error carrying three issues, each at its
    /// own path, rather than as the first of them. Counted rather than read
    /// off a line, because a walk that stopped at its first failure would
    /// still print a plausible issue.
    #[test]
    fn every_failure_of_one_call_arrives_in_one_error_with_its_paths() {
        let contract = shape_of(&[
            ("a", CodecTy::Int, true, false),
            ("b", CodecTy::Int, true, false),
            ("c", CodecTy::Int, true, false),
        ]);
        // `a` does not convert, `b` is absent and `c` is the empty string:
        // three different ways to fail, one report.
        let subject = array_of([("a", Value::text("x")), ("c", Value::text(""))]);

        let mut ctx = Ctx::new(OutputSink::Sink);
        let failure = hydrated_failure(&mut ctx, contract, subject, crate::json::Reading::Values);
        let issues = issues_of(&failure);
        assert_eq!(issues.len(), 3);
        let paths: Vec<&str> = issues.iter().map(|(path, _)| path.as_str()).collect();
        assert_eq!(paths, ["a", "b", "c"], "in the shape's own field order");
        dropped_fault(failure);
    }

    /// An inline shape reached through `Core\Json::decodeAs` and through
    /// `Core\Arr::shapeAs` is **one** walk, so the two answer the same field
    /// for the same input and report a bad one the same way. Asserted as an
    /// agreement rather than as each member's own answer, because a second
    /// walk grown under either door would still look right on its own line.
    #[test]
    fn decode_as_over_an_inline_shape_uses_the_one_hydration_walk() {
        let contract = shape_of(&[("n", CodecTy::Int, true, false)]);
        let mut ctx = Ctx::new(OutputSink::Sink);

        let decoded =
            decode_as(&mut ctx, contract, "{\"n\": 5}").expect("the document matches the shape");
        let subject = array_of([("n", Value::int(5))]);
        let hydrated = shape_as(&mut ctx, contract, subject).expect("the array matches the shape");
        assert_eq!(
            field_at(decoded, 0).as_int(),
            field_at(hydrated, 0).as_int()
        );
        dropped(decoded);
        dropped(hydrated);
        dropped(subject);

        // And one bad field is one report either way, at the same path: a
        // `true` is no more an `int` in an array than it is in a document, and
        // the two readings differ only in which conversion rows they reach.
        let reported = |ctx: &mut Ctx, reading| {
            let refused = array_of([("n", Value::bool(true))]);
            let failure = hydrated_failure(ctx, contract, refused, reading);
            let issues = issues_of(&failure);
            dropped_fault(failure);
            issues
        };
        let lists = crate::json::Lists::default();
        let over_values = reported(&mut ctx, crate::json::Reading::Values);
        assert_eq!(
            over_values,
            reported(&mut ctx, crate::json::Reading::Wire(&lists))
        );
        assert_eq!(over_values.len(), 1);
        assert_eq!(over_values[0].0, "n");

        // The `Wire` half end to end, so the agreement above is over the walk
        // `Core\Json::decodeAs` actually reaches rather than one beside it.
        assert!(decode_as(&mut ctx, contract, "{\"n\": true}").is_err());
    }

    /// `Core\Json::decodeAs<T>($json)` at the ABI [`shape_as`] describes, one
    /// declared parameter along: the text, then the depth. The text is
    /// released once the call returns.
    fn decode_as(
        ctx: &mut Ctx,
        contract: (*const ClassDesc, *const ShapeCodec),
        json: &str,
    ) -> Result<Value, i32> {
        let text = Value::text(json);
        #[expect(
            unsafe_code,
            reason = "each test keeps its table until the call returns"
        )]
        let (class, shape) = unsafe {
            (
                Value::class_desc(contract.0),
                Value::shape_codec(contract.1),
            )
        };
        let answer = call(
            crate::json::nvs_core_json_decode_as::HELPER,
            ctx,
            &[
                class,
                Value::bool(false),
                shape,
                text,
                Value::uint(crate::json::DEFAULT_MAX_DEPTH),
            ],
        );
        dropped(text);
        answer
    }

    /// The walk `shapeAs` is one ABI above, called directly so a failure
    /// arrives as the [`Fault`] carrying its issues.
    ///
    /// Reading the same list back off the *thrown object* would need an
    /// exception class table installed first — `nvs_runtime::Ctx::pending_slot`
    /// answers `None` until then — and that is a fixture none of these
    /// questions otherwise wants.
    ///
    /// `subject` is transferred, because the walk releases what it is handed.
    #[expect(
        unsafe_code,
        reason = "this thread's `TABLES` keeps the descriptor and the contract until \
                  the thread ends, so they outlive every instance made from them, \
                  and each test gives its one reference to `subject` away"
    )]
    fn hydrated(
        ctx: &mut Ctx,
        contract: (*const ClassDesc, *const ShapeCodec),
        subject: Value,
        reading: crate::json::Reading<'_>,
    ) -> Result<Value, Fault> {
        unsafe {
            crate::json::hydrate(
                ctx,
                contract.0,
                Some(contract.1),
                subject,
                false,
                reading,
                "Core\\Arr::shapeAs",
            )
        }
    }

    /// [`hydrated`] where the call is expected to fail.
    fn hydrated_failure(
        ctx: &mut Ctx,
        contract: (*const ClassDesc, *const ShapeCodec),
        subject: Value,
        reading: crate::json::Reading<'_>,
    ) -> Fault {
        match hydrated(ctx, contract, subject, reading) {
            Ok(built) => {
                dropped(built);
                panic!("the field does not convert, so the walk owed a failure");
            }
            Err(failure) => failure,
        }
    }

    /// Releases what a `ParseError` carries — the issue list is a reference the
    /// fault owns, and a test that read it still owes the drop.
    fn dropped_fault(fault: Fault) {
        if let Fault::ThrownWithSlots(_, _, slots) = fault {
            for (_, value) in slots {
                dropped(value);
            }
        }
    }

    /// A packed list of the `values` given, in order.
    ///
    /// The array owns every entry, so releasing the array is the whole of what
    /// a test using this owes.
    fn list_of(values: &[i64]) -> Value {
        let mut list = NvsArray::new();
        for value in values {
            list.append(Value::int(*value));
        }
        Value::array(list)
    }

    /// How many entries [`below_ten`] has been shown since a walk reset it.
    ///
    /// One counter for every predicate test in this file, so
    /// [`PREDICATE_LOCK`] is what keeps two of them from interleaving: the
    /// test binary runs its cases on several threads.
    static PREDICATE_CALLS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

    /// Held for the whole of one walk, so that the count read afterwards is
    /// that walk's own.
    static PREDICATE_LOCK: parking_lot::Mutex<()> = parking_lot::Mutex::new(());

    /// A one-parameter predicate answering whether its entry is below ten, and
    /// counting the entry it was shown.
    ///
    /// The sweep of the two references is not optional: `call_callable` retains
    /// the receiver and each argument for this callee to release, which is
    /// what a compiled anonymous function's body does on its way out.
    #[expect(
        unsafe_code,
        reason = "`call_callable` passes the receiver and one argument, each \
                  retained for this callee to release, and `abi::call` passes \
                  the address of a live `Value` for the result — neither is \
                  expressible in the signature compiled code calls through"
    )]
    unsafe extern "C" fn below_ten(_ctx: *mut Ctx, args: *const Value, out: *mut Value) -> i32 {
        PREDICATE_CALLS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let entry = unsafe { *args.add(1) };
        let answer = entry.as_int().expect("this file's own entries are ints") < 10;
        for index in 0..2 {
            dropped(unsafe { *args.add(index) });
        }
        unsafe {
            *out = Value::bool(answer);
        }
        nvs_runtime::OK
    }

    /// A callable value declaring `arity` parameters, whose body is `invoke`.
    ///
    /// `nvs_runtime::call_callable` reads the arity and the parameter tags off
    /// the *object*'s own two slots rather than off the method row, so a table
    /// carrying one `CALLABLE_INVOKE` row plus those two fields is a whole
    /// callable. Every parameter is tagged `CALLABLE_PARAM_TAG_ANY`, which is
    /// what a `mixed` one gets: a Rust callback declares no type for the tag
    /// check to hold it to.
    ///
    /// The table is kept in [`TABLES`] for [`shape_of`]'s reason, one per
    /// `invoke`: a descriptor's *address* is its identity and it must outlive
    /// every instance made from it.
    #[expect(
        unsafe_code,
        reason = "the table lives in this thread's `TABLES` until the thread \
                  ends, and every test releases the callable before it returns — \
                  `NvsObj::new`'s whole obligation"
    )]
    fn callable_of(arity: usize, invoke: nvs_runtime::NvsFn) -> Value {
        let (table, id, _) = table_for(format!("callable {:p}", invoke as *const u8), || {
            callable_table(invoke)
        });
        let object = unsafe { NvsObj::new(table.desc(id)) };
        object.set_field(
            nvs_runtime::CALLABLE_ARITY_SLOT,
            Value::int(i64::try_from(arity).expect("a small arity")),
        );
        let mut tags: u64 = 0;
        for parameter in 0..arity {
            tags |= u64::from(nvs_runtime::CALLABLE_PARAM_TAG_ANY) << (parameter * 4);
        }
        object.set_field(
            nvs_runtime::CALLABLE_PARAM_TAGS_SLOT,
            Value::int(i64::from_ne_bytes(tags.to_ne_bytes())),
        );
        Value::object(object)
    }

    /// The table [`callable_of`] keeps: one callable class whose body is
    /// `invoke`.
    fn callable_table(
        invoke: nvs_runtime::NvsFn,
    ) -> (ClassTable, nvs_runtime::ClassId, *const ShapeCodec) {
        let mut table = ClassTable::new();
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
        (table, id, std::ptr::null())
    }

    std::thread_local! {
        /// The one reference to the subject [`appends_to_rows`] writes to —
        /// what a static property is to a program.
        static ROWS: std::cell::Cell<Value> = const { std::cell::Cell::new(Value::null()) };
    }

    /// A one-parameter callback that appends its entry to [`ROWS`] and answers
    /// `true`, the way compiled code writes `Rows::$rows[] = $n`.
    ///
    /// It stops appending once [`ROWS`] has 100 entries, so a walk that reads
    /// its own appends still ends, and the test then fails on the count
    /// rather than hanging.
    #[expect(
        unsafe_code,
        reason = "the callback ABI hands raw pointers; their ownership is not \
                  expressible in the signature compiled code calls through"
    )]
    unsafe extern "C" fn appends_to_rows(
        _ctx: *mut Ctx,
        args: *const Value,
        out: *mut Value,
    ) -> i32 {
        let entry = unsafe { *args.add(1) };
        ROWS.with(|rows| {
            let array = rows.get().array_ptr().expect("the test set an array");
            let mut handle = unsafe { NvsArray::from_raw(array) };
            if handle.count() < 100 {
                handle.append(entry);
            } else {
                dropped(entry);
            }
            rows.set(Value::array(handle));
        });
        dropped(unsafe { *args.add(0) });
        unsafe {
            *out = Value::bool(true);
        }
        nvs_runtime::OK
    }

    /// A callback that appends to the array it is walking appends to a copy,
    /// and the walk reads the three entries it started with.
    ///
    /// The subject's only other reference is [`ROWS`], as a property's is, so
    /// a member that only borrowed it would let the append write into the
    /// array under its cursor and walk each new entry in turn.
    // covers: Core\Arr::filter
    #[test]
    fn a_callback_that_writes_to_the_subject_walks_what_it_started_with() {
        let mut ctx = Ctx::buffered();
        ROWS.with(|rows| rows.set(list_of(&[1, 2, 3])));
        let callback = callable_of(1, appends_to_rows);
        let subject = ROWS.with(std::cell::Cell::get);
        let answer = call(
            super::nvs_core_arr_filter::HELPER,
            &mut ctx,
            &[subject, callback],
        )
        .expect("the member answered");
        let rows = ROWS.with(|rows| rows.replace(Value::null()));
        let kept = answer
            .array_ptr()
            .map(|array| super::borrowed(array).count());
        let written = rows.array_ptr().map(|array| super::borrowed(array).count());
        dropped(answer);
        dropped(rows);
        dropped(callback);
        assert_eq!((kept, written), (Some(3), Some(6)));
    }

    /// What `member` answered over `entries` against [`below_ten`], and how
    /// many entries that predicate was shown.
    fn walked(member: nvs_runtime::Helper, entries: &[i64]) -> (Option<bool>, usize) {
        let guard = PREDICATE_LOCK.lock();
        let mut ctx = Ctx::buffered();
        let subject = list_of(entries);
        let predicate = callable_of(1, below_ten);
        PREDICATE_CALLS.store(0, std::sync::atomic::Ordering::Relaxed);
        let answer = call(member, &mut ctx, &[subject, predicate]).expect("the member answered");
        let seen = PREDICATE_CALLS.load(std::sync::atomic::Ordering::Relaxed);
        let verdict = answer.as_bool();
        drop(guard);
        dropped(answer);
        dropped(subject);
        dropped(predicate);
        (verdict, seen)
    }

    /// The walk stops at the first entry its predicate rejects, and answers
    /// `true` over an empty array without calling the predicate at all.
    ///
    /// **Counted rather than read off the verdict.** A member that walked
    /// every entry would answer `false` on the first row too, so the number of
    /// entries the predicate was shown is the only thing telling the two
    /// apart. The empty row is the other half: `true` there is an answer no
    /// entry can have produced.
    // covers: Core\Arr::all
    #[test]
    fn all_stops_at_the_first_entry_its_predicate_rejects() {
        // 40 is the third entry and the first at or above ten.
        assert_eq!(
            walked(super::nvs_core_arr_all::HELPER, &[3, 4, 40, 5]),
            (Some(false), 3)
        );
        assert_eq!(
            walked(super::nvs_core_arr_all::HELPER, &[3, 4, 5, 6]),
            (Some(true), 4)
        );
        assert_eq!(
            walked(super::nvs_core_arr_all::HELPER, &[]),
            (Some(true), 0)
        );
    }

    /// The other half of the same walk: it stops at the first entry its
    /// predicate accepts, and answers `false` over an empty array without
    /// calling the predicate at all.
    ///
    /// Asserted beside `all`'s row rather than on its own, because the two
    /// members are one walk under a flag: a `negate` read the wrong way round
    /// leaves each of them plausible alone and the pair disagreeing.
    // covers: Core\Arr::any
    #[test]
    fn any_stops_at_the_first_entry_its_predicate_accepts() {
        // 3 is the third entry and the first below ten.
        assert_eq!(
            walked(super::nvs_core_arr_any::HELPER, &[40, 50, 3, 60]),
            (Some(true), 3)
        );
        assert_eq!(
            walked(super::nvs_core_arr_any::HELPER, &[40, 50, 60]),
            (Some(false), 3)
        );
        assert_eq!(
            walked(super::nvs_core_arr_any::HELPER, &[]),
            (Some(false), 0)
        );
    }

    /// What `member` answered over `entries` against [`below_ten`], and how
    /// many entries that predicate was shown.
    ///
    /// The answer comes back as it was given, because the two members reading
    /// this walk answer in different types, and the caller owes its release.
    fn first_match(member: nvs_runtime::Helper, entries: &[i64]) -> (Value, usize) {
        let guard = PREDICATE_LOCK.lock();
        let mut ctx = Ctx::buffered();
        let subject = list_of(entries);
        let predicate = callable_of(1, below_ten);
        PREDICATE_CALLS.store(0, std::sync::atomic::Ordering::Relaxed);
        let answer = call(member, &mut ctx, &[subject, predicate]).expect("the member answered");
        let seen = PREDICATE_CALLS.load(std::sync::atomic::Ordering::Relaxed);
        drop(guard);
        dropped(subject);
        dropped(predicate);
        (answer, seen)
    }

    /// The walk stops at the first entry its predicate accepts and answers
    /// that entry, and answers `null` over an array holding no match.
    ///
    /// **The count is asserted beside the value.** A member that walked every
    /// entry and kept the first acceptance would answer 3 here too, so the
    /// number of entries the predicate was shown is the only thing telling the
    /// two apart — and it is the property `filter` plus `first` does not have,
    /// which is why both members exist.
    // covers: Core\Arr::find
    #[test]
    fn find_answers_the_first_accepted_entry_and_stops_there() {
        // 3 is the third entry and the first below ten.
        let (answer, seen) = first_match(super::nvs_core_arr_find::HELPER, &[40, 50, 3, 4]);
        assert_eq!((answer.as_int(), seen), (Some(3), 3));
        dropped(answer);

        let (answer, seen) = first_match(super::nvs_core_arr_find::HELPER, &[40, 50, 60]);
        assert_eq!((answer.tag(), seen), (Some(Tag::Null), 3));
        dropped(answer);

        let (answer, seen) = first_match(super::nvs_core_arr_find::HELPER, &[]);
        assert_eq!((answer.tag(), seen), (Some(Tag::Null), 0));
        dropped(answer);
    }

    /// The other half of the same walk: the key of the first accepted entry,
    /// as a `string` even over a list, and `null` when no entry is accepted.
    ///
    /// Asserted beside `find`'s row rather than on its own, because the two
    /// members share one walk and differ only in what they read off the slot
    /// it stopped at — a member reading the value where the key belongs is
    /// plausible on its own line and fails here.
    // covers: Core\Arr::findKey
    #[test]
    fn find_key_answers_the_key_of_the_first_accepted_entry() {
        // 3 is the third entry and the first below ten, so its key is "2".
        let (answer, seen) = first_match(super::nvs_core_arr_find_key::HELPER, &[40, 50, 3, 4]);
        assert_eq!((answer.as_str_bytes(), seen), (Some(b"2".as_slice()), 3));
        dropped(answer);

        let (answer, seen) = first_match(super::nvs_core_arr_find_key::HELPER, &[40, 50, 60]);
        assert_eq!((answer.tag(), seen), (Some(Tag::Null), 3));
        dropped(answer);
    }

    /// What `member` answered over `arguments`, as a `bool`.
    ///
    /// The subject stays the caller's, because a case asking one array two
    /// questions builds it once.
    fn asked(member: nvs_runtime::Helper, arguments: &[Value]) -> Option<bool> {
        let mut ctx = Ctx::new(OutputSink::Sink);
        let answer = call(member, &mut ctx, arguments).expect("the member answered");
        let verdict = answer.as_bool();
        dropped(answer);
        verdict
    }

    /// The empty array is the only array this answers `true` for, and an entry
    /// holding `null` is still an entry.
    ///
    /// **Asserted beside [`super::nvs_core_arr_first`]'s answer over the same
    /// array**, which is the pair the member exists for: both see a `null`
    /// there, and only this one says whether an entry is present at all. A
    /// member reading the first value instead of the count is plausible on the
    /// empty row alone and fails here.
    // covers: Core\Arr::isEmpty
    #[test]
    fn is_empty_is_true_only_for_an_array_holding_no_entry() {
        let empty = Value::array(NvsArray::new());
        assert_eq!(
            asked(super::nvs_core_arr_is_empty::HELPER, &[empty]),
            Some(true)
        );

        let mut holding_null = NvsArray::new();
        holding_null.append(Value::null());
        let holding_null = Value::array(holding_null);
        assert_eq!(
            asked(super::nvs_core_arr_is_empty::HELPER, &[holding_null]),
            Some(false)
        );

        let mut ctx = Ctx::new(OutputSink::Sink);
        let first = call(super::nvs_core_arr_first::HELPER, &mut ctx, &[holding_null])
            .expect("an empty array is not a failure");
        assert_eq!(
            first.tag(),
            Some(Tag::Null),
            "the value is null, and the entry is still there"
        );
        dropped(first);

        dropped(holding_null);
        dropped(empty);
    }

    /// An `int` and the text of that `int` name one entry, and a key holding
    /// `null` is present.
    ///
    /// **Asked of `10` and `"10"` together**, because a member comparing the
    /// tag before the bytes answers one of them correctly and the other not,
    /// and either row alone looks right. `crate::arr`'s `key_bytes` owns the
    /// decoding this rests on.
    // covers: Core\Arr::hasKey
    #[test]
    fn has_key_reads_one_entry_under_an_int_key_and_its_text() {
        let subject = mixed_keys();
        let ten = Value::text("10");
        let absent = Value::text("z");
        assert_eq!(
            asked(
                super::nvs_core_arr_has_key::HELPER,
                &[subject, Value::int(10)]
            ),
            Some(true)
        );
        assert_eq!(
            asked(super::nvs_core_arr_has_key::HELPER, &[subject, ten]),
            Some(true)
        );
        assert_eq!(
            asked(super::nvs_core_arr_has_key::HELPER, &[subject, absent]),
            Some(false)
        );
        dropped(absent);
        dropped(ten);
        dropped(subject);

        let mut holding_null = NvsArray::new();
        holding_null.set(NvsStr::new(b"note"), Value::null());
        let holding_null = Value::array(holding_null);
        let note = Value::text("note");
        assert_eq!(
            asked(super::nvs_core_arr_has_key::HELPER, &[holding_null, note]),
            Some(true),
            "a stored null is an entry the key names"
        );
        dropped(note);
        dropped(holding_null);
    }

    /// The search stops at the first identical entry, and the empty array holds
    /// no entry to stop at.
    ///
    /// **`1` is asked of an array holding `1.0`**, which is the row separating
    /// this member from `in_array($n, $a, true)`: `int`, `uint`, `float` and
    /// `decimal` are one numeric domain here, so a member comparing the tag
    /// before the number answers `false` there and looks right on every other
    /// row. `"3"` is asked of a list holding `3` for the other side of the same
    /// comparison, since a member that converted instead would answer `true`.
    // covers: Core\Arr::contains
    #[test]
    fn contains_is_true_at_the_first_identical_entry_across_the_numeric_domain() {
        let list = list_of(&[40, 50, 3]);
        let three = Value::text("3");
        assert_eq!(
            asked(super::nvs_core_arr_contains::HELPER, &[list, Value::int(3)]),
            Some(true)
        );
        assert_eq!(
            asked(super::nvs_core_arr_contains::HELPER, &[list, Value::int(4)]),
            Some(false)
        );
        assert_eq!(
            asked(super::nvs_core_arr_contains::HELPER, &[list, three]),
            Some(false),
            "a text is not the number it spells"
        );
        dropped(three);
        dropped(list);

        let mut fractional = NvsArray::new();
        fractional.append(Value::float(1.0));
        let fractional = Value::array(fractional);
        assert_eq!(
            asked(
                super::nvs_core_arr_contains::HELPER,
                &[fractional, Value::int(1)]
            ),
            Some(true),
            "one numeric domain: the int 1 is the entry 1.0"
        );
        dropped(fractional);

        let empty = Value::array(NvsArray::new());
        assert_eq!(
            asked(
                super::nvs_core_arr_contains::HELPER,
                &[empty, Value::int(1)]
            ),
            Some(false)
        );
        dropped(empty);
    }

    /// The other half of that walk: the key of the first identical entry, as a
    /// `string` even over a list, and `null` when no entry is identical.
    ///
    /// **Asked of an array holding the needle twice**, because the first of the
    /// two is the answer and a member reading the last one passes every
    /// [`super::nvs_core_arr_contains`] row above. The key comes back in the
    /// spelling it is stored under, which [`mixed_keys`]'s `"10"` is what shows.
    // covers: Core\Arr::keyOf
    #[test]
    fn key_of_answers_the_key_of_the_first_identical_entry() {
        let list = list_of(&[40, 3, 3]);
        let mut ctx = Ctx::new(OutputSink::Sink);
        let answer = call(
            super::nvs_core_arr_key_of::HELPER,
            &mut ctx,
            &[list, Value::int(3)],
        )
        .expect("the member answered");
        assert_eq!(
            answer.as_str_bytes(),
            Some(b"1".as_slice()),
            "the first of the two, as a string even over a list"
        );
        dropped(answer);

        let answer = call(
            super::nvs_core_arr_key_of::HELPER,
            &mut ctx,
            &[list, Value::int(9)],
        )
        .expect("the member answered");
        assert_eq!(answer.tag(), Some(Tag::Null));
        dropped(answer);
        dropped(list);

        let subject = mixed_keys();
        let needle = Value::text("b");
        let answer = call(
            super::nvs_core_arr_key_of::HELPER,
            &mut ctx,
            &[subject, needle],
        )
        .expect("the member answered");
        assert_eq!(
            answer.as_str_bytes(),
            Some(b"10".as_slice()),
            "the stored spelling of the key, never an int"
        );
        dropped(answer);
        dropped(needle);
        dropped(subject);
    }

    /// The trailing values of a variadic call, at the ABI the member reads
    /// them at: one array holding them in written order, under `"0"`, `"1"`,
    /// … — which is the tail a compiled call site packs.
    fn trailing(values: &[&str]) -> Value {
        let mut tail = NvsArray::new();
        for value in values {
            tail.append(Value::text(value));
        }
        Value::array(tail)
    }

    /// Every key of the subject survives, and each added value lands one past
    /// the largest integer key present — `"11"` and `"12"` here, because
    /// `"10"` is the largest and `"x"` and `"y"` are not integer keys at all.
    ///
    /// **Asserted over the keys, not the values.** A member that renumbered
    /// its whole result would hold the same values in the same order and
    /// differ only in what they are stored under, so reading the keys back is
    /// the only thing telling the two apart. The empty tail is the other half:
    /// it adds nothing, so it may change nothing.
    // covers: Core\Arr::append
    #[test]
    fn append_keeps_every_key_and_lands_one_past_the_largest_integer_key() {
        let mut ctx = Ctx::new(OutputSink::Sink);

        let subject = mixed_keys();
        let tail = trailing(&["d", "e"]);
        let result = call(
            super::nvs_core_arr_append::HELPER,
            &mut ctx,
            &[subject, tail],
        )
        .expect("a free integer key never fails");
        assert_eq!(
            entries_of(result),
            vec![
                (b"x".to_vec(), b"a".to_vec()),
                (b"10".to_vec(), b"b".to_vec()),
                (b"y".to_vec(), b"c".to_vec()),
                (b"11".to_vec(), b"d".to_vec()),
                (b"12".to_vec(), b"e".to_vec()),
            ]
        );
        dropped(tail);

        let empty = trailing(&[]);
        let same = call(
            super::nvs_core_arr_append::HELPER,
            &mut ctx,
            &[subject, empty],
        )
        .expect("adding nothing never fails");
        assert_eq!(
            entries_of(same),
            vec![
                (b"x".to_vec(), b"a".to_vec()),
                (b"10".to_vec(), b"b".to_vec()),
                (b"y".to_vec(), b"c".to_vec()),
            ]
        );
        dropped(empty);
        dropped(subject);
    }

    /// A subject already holding the largest integer key has no next one to
    /// derive, so the member throws where `$a[] = $v` throws.
    ///
    /// The result this member builds is a copy of the subject, so it inherits
    /// that key and reaches an append `nvs_runtime::NvsArray::append` asserts
    /// against. Asserted here rather than only in the `.nvst` case because
    /// what it guards is a panic: a status is a refusal a request survives,
    /// and a panic takes the process and every other request with it.
    // covers: Core\Arr::append
    #[test]
    fn append_refuses_where_the_next_integer_key_is_taken() {
        let mut ctx = Ctx::new(OutputSink::Sink);
        let subject = array_of([("9223372036854775807", Value::text("a"))]);
        let tail = trailing(&["b"]);

        let status = call(
            super::nvs_core_arr_append::HELPER,
            &mut ctx,
            &[subject, tail],
        )
        .expect_err("the next integer key is taken");
        assert_eq!(status, nvs_runtime::THROWN);

        // The subject is untouched, which is what building a result buys.
        let empty = trailing(&[]);
        let kept = call(
            super::nvs_core_arr_append::HELPER,
            &mut ctx,
            &[subject, empty],
        )
        .expect("adding nothing never fails");
        assert_eq!(
            entries_of(kept),
            vec![(b"9223372036854775807".to_vec(), b"a".to_vec())]
        );
        dropped(empty);
        dropped(tail);
        dropped(subject);
    }

    /// The values put in front keep the order they were written in, and the
    /// result is a list: every key of the subject is renumbered from `"0"`.
    ///
    /// Asserted beside [`append_keeps_every_key_and_lands_one_past_the_largest_integer_key`]
    /// rather than on its own, because the pair is the asymmetry: a value
    /// added at the end has a free key to take and one put in front does not,
    /// so a member that mirrored the other here would keep `"x"` and `"10"`
    /// and still look right on its own row.
    // covers: Core\Arr::prepend
    #[test]
    fn prepend_writes_its_values_in_order_and_renumbers_the_whole_result() {
        let mut ctx = Ctx::new(OutputSink::Sink);

        let subject = mixed_keys();
        let tail = trailing(&["d", "e"]);
        let result = call(
            super::nvs_core_arr_prepend::HELPER,
            &mut ctx,
            &[subject, tail],
        )
        .expect("prepending never fails");
        assert_eq!(
            entries_of(result),
            vec![
                (b"0".to_vec(), b"d".to_vec()),
                (b"1".to_vec(), b"e".to_vec()),
                (b"2".to_vec(), b"a".to_vec()),
                (b"3".to_vec(), b"b".to_vec()),
                (b"4".to_vec(), b"c".to_vec()),
            ]
        );
        dropped(tail);
        dropped(subject);

        // The key `Core\Arr::append` has no successor for is renumbered like
        // any other, so this side has nothing to refuse.
        let full = array_of([("9223372036854775807", Value::text("a"))]);
        let one = trailing(&["b"]);
        let renumbered = call(super::nvs_core_arr_prepend::HELPER, &mut ctx, &[full, one])
            .expect("prepending never fails");
        assert_eq!(
            entries_of(renumbered),
            vec![
                (b"0".to_vec(), b"b".to_vec()),
                (b"1".to_vec(), b"a".to_vec()),
            ]
        );
        dropped(one);
        dropped(full);
    }

    /// Every entry that survives keeps the key it was stored under, and a
    /// subject of one entry or none answers the empty array.
    ///
    /// **Asserted over the keys, not the values.** A member that renumbered
    /// its result would hold the same values in the same order and differ
    /// only in what they are stored under, so reading the keys back is the
    /// only thing telling the two apart. The short subjects are the other
    /// half: PHP's `array_shift` answers `null` and warns where there is
    /// nothing to remove, and this answers an array a caller can walk.
    // covers: Core\Arr::withoutFirst
    #[test]
    fn without_first_keeps_the_key_of_every_entry_that_survives() {
        let mut ctx = Ctx::new(OutputSink::Sink);

        let subject = mixed_keys();
        let result = call(
            super::nvs_core_arr_without_first::HELPER,
            &mut ctx,
            &[subject],
        )
        .expect("dropping the first entry never fails");
        assert_eq!(
            entries_of(result),
            vec![
                (b"10".to_vec(), b"b".to_vec()),
                (b"y".to_vec(), b"c".to_vec()),
            ]
        );
        dropped(subject);

        let one = list_of(&[7]);
        let emptied = call(super::nvs_core_arr_without_first::HELPER, &mut ctx, &[one])
            .expect("dropping the first entry never fails");
        assert!(entries_of(emptied).is_empty());
        dropped(one);

        let none = list_of(&[]);
        let still_empty = call(super::nvs_core_arr_without_first::HELPER, &mut ctx, &[none])
            .expect("dropping the first entry never fails");
        assert!(entries_of(still_empty).is_empty());
        dropped(none);
    }

    /// The other end of the same shortening: every entry but the last
    /// survives under the key it was stored under, and a subject of one
    /// entry or none answers the empty array.
    ///
    /// Asserted beside [`without_first_keeps_the_key_of_every_entry_that_survives`]
    /// rather than on its own, because the two are one walk taken from
    /// opposite ends: a member that dropped the entry at the wrong end still
    /// answers two entries under two of the subject's own keys, so only the
    /// pair says which end went.
    // covers: Core\Arr::withoutLast
    #[test]
    fn without_last_keeps_the_key_of_every_entry_that_survives() {
        let mut ctx = Ctx::new(OutputSink::Sink);

        let subject = mixed_keys();
        let result = call(
            super::nvs_core_arr_without_last::HELPER,
            &mut ctx,
            &[subject],
        )
        .expect("dropping the last entry never fails");
        assert_eq!(
            entries_of(result),
            vec![
                (b"x".to_vec(), b"a".to_vec()),
                (b"10".to_vec(), b"b".to_vec()),
            ]
        );
        dropped(subject);

        let one = list_of(&[7]);
        let emptied = call(super::nvs_core_arr_without_last::HELPER, &mut ctx, &[one])
            .expect("dropping the last entry never fails");
        assert!(entries_of(emptied).is_empty());
        dropped(one);

        let none = list_of(&[]);
        let still_empty = call(super::nvs_core_arr_without_last::HELPER, &mut ctx, &[none])
            .expect("dropping the last entry never fails");
        assert!(entries_of(still_empty).is_empty());
        dropped(none);
    }

    /// Every `null` entry is removed, and every other entry keeps the key it
    /// was stored under, so a gap in a list stays a gap.
    ///
    /// **Only the `null` tag goes.** The empty string is the value most often
    /// mistaken for "nothing", so it is in the subject and must survive.
    // covers: Core\Arr::withoutNull
    #[test]
    fn without_null_removes_null_and_keeps_every_other_key() {
        let mut ctx = Ctx::new(OutputSink::Sink);

        let mut array = NvsArray::new();
        array.set(NvsStr::new(b"x"), Value::text("a"));
        array.set(NvsStr::new(b"10"), Value::null());
        array.set(NvsStr::new(b"y"), Value::text(""));
        array.set(NvsStr::new(b"z"), Value::null());
        let subject = Value::array(array);
        let result = call(
            super::nvs_core_arr_without_null::HELPER,
            &mut ctx,
            &[subject],
        )
        .expect("removing null never fails");
        assert_eq!(
            entries_of(result),
            vec![
                (b"x".to_vec(), b"a".to_vec()),
                (b"y".to_vec(), b"".to_vec()),
            ]
        );
        dropped(subject);

        let none = list_of(&[]);
        let still_empty = call(super::nvs_core_arr_without_null::HELPER, &mut ctx, &[none])
            .expect("removing null never fails");
        assert!(entries_of(still_empty).is_empty());
        dropped(none);
    }

    /// The padding lands in front of the subject's own values, and the whole
    /// result is renumbered from `"0"` whatever the subject's keys were.
    ///
    /// **The unpadded row is the half that pins the renumbering.** A subject
    /// already at the wanted length has nothing added, so the keys are the
    /// only thing that moved — a member that returned the subject as it
    /// stands would answer the same three values in the same order and still
    /// be wrong, since [`nvs_core_arr_pad_start`]'s own docs make the list
    /// the result's shape rather than a side effect of padding.
    // covers: Core\Arr::padStart
    #[test]
    fn pad_start_writes_its_copies_in_front_and_renumbers_the_whole_result() {
        let mut ctx = Ctx::new(OutputSink::Sink);
        let subject = mixed_keys();
        let filler = Value::text("-");

        let result = call(
            super::nvs_core_arr_pad_start::HELPER,
            &mut ctx,
            &[subject, Value::uint(5), filler],
        )
        .expect("a length this short is always affordable");
        assert_eq!(
            entries_of(result),
            vec![
                (b"0".to_vec(), b"-".to_vec()),
                (b"1".to_vec(), b"-".to_vec()),
                (b"2".to_vec(), b"a".to_vec()),
                (b"3".to_vec(), b"b".to_vec()),
                (b"4".to_vec(), b"c".to_vec()),
            ]
        );

        let unpadded = call(
            super::nvs_core_arr_pad_start::HELPER,
            &mut ctx,
            &[subject, Value::uint(2), filler],
        )
        .expect("a length this short is always affordable");
        assert_eq!(
            entries_of(unpadded),
            vec![
                (b"0".to_vec(), b"a".to_vec()),
                (b"1".to_vec(), b"b".to_vec()),
                (b"2".to_vec(), b"c".to_vec()),
            ]
        );

        dropped(filler);
        dropped(subject);
    }

    /// The other side of the same padding: the copies land after the
    /// subject's own values, and the whole result is renumbered from `"0"`.
    ///
    /// Asserted beside [`pad_start_writes_its_copies_in_front_and_renumbers_the_whole_result`]
    /// rather than on its own, because the two are one walk with the padding
    /// on the other side: a member that padded the wrong side still answers
    /// five entries under `"0"` to `"4"`, so only the pair says which side
    /// the copies went to.
    // covers: Core\Arr::padEnd
    #[test]
    fn pad_end_writes_its_copies_after_the_last_value_and_renumbers_the_whole_result() {
        let mut ctx = Ctx::new(OutputSink::Sink);
        let subject = mixed_keys();
        let filler = Value::text("-");

        let result = call(
            super::nvs_core_arr_pad_end::HELPER,
            &mut ctx,
            &[subject, Value::uint(5), filler],
        )
        .expect("a length this short is always affordable");
        assert_eq!(
            entries_of(result),
            vec![
                (b"0".to_vec(), b"a".to_vec()),
                (b"1".to_vec(), b"b".to_vec()),
                (b"2".to_vec(), b"c".to_vec()),
                (b"3".to_vec(), b"-".to_vec()),
                (b"4".to_vec(), b"-".to_vec()),
            ]
        );

        let unpadded = call(
            super::nvs_core_arr_pad_end::HELPER,
            &mut ctx,
            &[subject, Value::uint(2), filler],
        )
        .expect("a length this short is always affordable");
        assert_eq!(
            entries_of(unpadded),
            vec![
                (b"0".to_vec(), b"a".to_vec()),
                (b"1".to_vec(), b"b".to_vec()),
                (b"2".to_vec(), b"c".to_vec()),
            ]
        );

        dropped(filler);
        dropped(subject);
    }

    /// What [`nvs_core_arr_count`] reports for `subject`, beside the number of
    /// entries a cursor walk finds in it.
    ///
    /// Consumes the one reference the caller built: the handle below takes it
    /// over and releases it on drop.
    fn counted_and_walked(subject: Value) -> (u64, u64) {
        let mut ctx = Ctx::new(OutputSink::Sink);
        let counted = call(super::nvs_core_arr_count::HELPER, &mut ctx, &[subject])
            .expect("counting an array never fails")
            .as_uint()
            .expect("the member returns a uint");
        #[expect(
            unsafe_code,
            reason = "the handle takes over the one reference the caller built \
                      above, and releases it on drop"
        )]
        let array = unsafe { NvsArray::from_raw(subject.array_ptr().expect("an array")) };
        let mut walked = 0u64;
        let mut from = 0usize;
        while let Some(slot) = array.next_slot(from) {
            walked += 1;
            from = slot + 1;
        }
        (counted, walked)
    }

    /// A one-parameter callback answering a fresh forty-character text for every
    /// entry it is shown.
    ///
    /// Long enough that the answer is a heap allocation of its own, which is
    /// what [`map_answers_are_stored_with_the_one_reference_they_arrived_with`]
    /// reads a reference count off.
    ///
    /// The sweep of the two references is not optional, for
    /// [`below_ten`]'s reason.
    #[expect(
        unsafe_code,
        reason = "`call_callable` passes the receiver and one argument, each \
                  retained for this callee to release, and `abi::call` passes \
                  the address of a live `Value` for the result — neither is \
                  expressible in the signature compiled code calls through"
    )]
    unsafe extern "C" fn labels_every_entry(
        _ctx: *mut Ctx,
        args: *const Value,
        out: *mut Value,
    ) -> i32 {
        for index in 0..2 {
            dropped(unsafe { *args.add(index) });
        }
        unsafe {
            *out = Value::text("a label long enough to be its own text");
        }
        nvs_runtime::OK
    }

    /// Every entry of a mapped result holds exactly one reference to the value
    /// the callback answered with, under the subject's own key.
    ///
    /// **Only the Rust side can see this.** A retain on the way into the result
    /// would leave every mapped value one reference over, which is a leak per
    /// entry and prints nothing wrong from Novis: the values are right, the keys
    /// are right, and the program ends. [`nvs_core_arr_map`]'s docs state the
    /// rule this reads — the callback's answer is already owned by the frame
    /// storing it, which is what makes `map` different from
    /// [`nvs_core_arr_filter`].
    // covers: Core\Arr::map
    #[test]
    fn map_answers_are_stored_with_the_one_reference_they_arrived_with() {
        let mut ctx = Ctx::buffered();
        let subject = mixed_keys();
        let mapper = callable_of(1, labels_every_entry);

        let result = call(
            super::nvs_core_arr_map::HELPER,
            &mut ctx,
            &[subject, mapper],
        )
        .expect("this callback never fails");
        #[expect(
            unsafe_code,
            reason = "the handle takes over the one reference the member \
                      answered with, and releases it on drop"
        )]
        let mapped =
            unsafe { NvsArray::from_raw(result.array_ptr().expect("map answers an array")) };
        let mut entries = Vec::new();
        let mut from = 0usize;
        while let Some(slot) = mapped.next_slot(from) {
            let key = mapped.key_at(slot).expect("a live entry has a key");
            let value = mapped.value_at(slot).expect("a live entry has a value");
            #[expect(
                unsafe_code,
                reason = "the entry owns the text for as long as this array \
                          holds it, and the handle above holds the array"
            )]
            let references = unsafe {
                NvsStr::refcount_of(value.str_ptr().expect("the callback answers a text"))
            };
            entries.push((key.as_bytes().to_vec(), references));
            from = slot + 1;
        }
        assert_eq!(
            entries,
            vec![(b"x".to_vec(), 1), (b"10".to_vec(), 1), (b"y".to_vec(), 1)]
        );

        dropped(subject);
        dropped(mapper);
    }

    /// `["x" => …, "10" => …, "y" => …]` over values long enough to be heap
    /// allocations of their own, which is what
    /// [`map_keys_stores_the_subject_value_with_a_reference_of_its_own`] reads a
    /// reference count off — [`mixed_keys`]'s one-character values are too
    /// short to have one.
    fn mixed_keys_holding_long_values() -> Value {
        let mut array = NvsArray::new();
        for (key, value) in [
            (
                &b"x"[..],
                &b"a text long enough to be its own allocation: a"[..],
            ),
            (
                &b"10"[..],
                &b"a text long enough to be its own allocation: b"[..],
            ),
            (
                &b"y"[..],
                &b"a text long enough to be its own allocation: c"[..],
            ),
        ] {
            #[expect(
                clippy::disallowed_methods,
                reason = "the test's byte literals are UTF-8"
            )]
            array.set(NvsStr::new(key), Value::str(NvsStr::new(value)));
        }
        Value::array(array)
    }

    /// A two-parameter callback naming each entry after the key it was shown,
    /// so the three new keys are distinct and none of them collapses.
    ///
    /// The answer is a fresh text this frame owns, which is the reference
    /// [`nvs_core_arr_map_keys`] releases once it has read the bytes.
    ///
    /// The sweep of the three references is not optional, for [`below_ten`]'s
    /// reason.
    #[expect(
        unsafe_code,
        reason = "`call_callable` passes the receiver and two arguments, each \
                  retained for this callee to release, and `abi::call` passes \
                  the address of a live `Value` for the result — neither is \
                  expressible in the signature compiled code calls through"
    )]
    unsafe extern "C" fn names_the_entry_after_its_key(
        _ctx: *mut Ctx,
        args: *const Value,
        out: *mut Value,
    ) -> i32 {
        let mut named = b"under ".to_vec();
        named.extend_from_slice(
            unsafe { *args.add(2) }
                .as_str_bytes()
                .expect("the key arrives as a text"),
        );
        for index in 0..3 {
            dropped(unsafe { *args.add(index) });
        }
        #[expect(
            clippy::disallowed_methods,
            reason = "an ASCII prefix before a key that is already a string"
        )]
        let renamed = Value::str(NvsStr::new(&named));
        unsafe {
            *out = renamed;
        }
        nvs_runtime::OK
    }

    /// Every value of the result is the subject's own, held with a reference of
    /// its own, under the key the callback named.
    ///
    /// **Only the Rust side can see the reference.** The value is stored twice
    /// and owned once, so a member that stored it without retaining prints the
    /// right text from Novis for as long as the subject is alive and frees it
    /// twice at the end, and one that retained twice leaks a text per entry
    /// while printing exactly the same thing. This is the obligation
    /// [`nvs_core_arr_map_keys`] carries and [`nvs_core_arr_map`] does not: the
    /// callback's answer is a *key* here, so the value it is stored against was
    /// never this frame's to give away.
    // covers: Core\Arr::mapKeys
    #[test]
    fn map_keys_stores_the_subject_value_with_a_reference_of_its_own() {
        let mut ctx = Ctx::buffered();
        let subject = mixed_keys_holding_long_values();
        let namer = callable_of(2, names_the_entry_after_its_key);

        let result = call(
            super::nvs_core_arr_map_keys::HELPER,
            &mut ctx,
            &[subject, namer],
        )
        .expect("this callback never fails");
        #[expect(
            unsafe_code,
            reason = "the handle takes over the one reference the member \
                      answered with, and releases it on drop"
        )]
        let rekeyed =
            unsafe { NvsArray::from_raw(result.array_ptr().expect("mapKeys answers an array")) };
        let mut entries = Vec::new();
        let mut from = 0usize;
        while let Some(slot) = rekeyed.next_slot(from) {
            let key = rekeyed.key_at(slot).expect("a live entry has a key");
            let value = rekeyed.value_at(slot).expect("a live entry has a value");
            #[expect(
                unsafe_code,
                reason = "the subject holds the text for the length of this \
                          test, and the handle above holds the result"
            )]
            let references = unsafe {
                NvsStr::refcount_of(value.str_ptr().expect("every value here is a text"))
            };
            entries.push((key.as_bytes().to_vec(), references));
            from = slot + 1;
        }
        assert_eq!(
            entries,
            vec![
                (b"under x".to_vec(), 2),
                (b"under 10".to_vec(), 2),
                (b"under y".to_vec(), 2)
            ]
        );

        dropped(subject);
        dropped(namer);
    }

    /// A one-parameter callback naming a group after the last character of the
    /// entry's own text, and counting the entry it was shown.
    ///
    /// The count is what
    /// [`group_by_shows_each_entry_to_its_callback_once_and_keeps_the_keys`]
    /// reads, so that walk holds [`PREDICATE_LOCK`].
    ///
    /// The sweep of the two references is not optional, for [`below_ten`]'s
    /// reason.
    #[expect(
        unsafe_code,
        reason = "`call_callable` passes the receiver and one argument, each \
                  retained for this callee to release, and `abi::call` passes \
                  the address of a live `Value` for the result — neither is \
                  expressible in the signature compiled code calls through"
    )]
    unsafe extern "C" fn groups_by_the_last_character(
        _ctx: *mut Ctx,
        args: *const Value,
        out: *mut Value,
    ) -> i32 {
        PREDICATE_CALLS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let entry = unsafe { *args.add(1) };
        let name = [*entry
            .as_str_bytes()
            .and_then(<[u8]>::last)
            .expect("this test's own entries are texts")];
        for index in 0..2 {
            dropped(unsafe { *args.add(index) });
        }
        #[expect(
            clippy::disallowed_methods,
            reason = "the last byte of this test's ASCII entries"
        )]
        let group = Value::str(NvsStr::new(&name));
        unsafe {
            *out = group;
        }
        nvs_runtime::OK
    }

    /// The callback is shown every entry exactly once, the groups come out in
    /// first-occurrence order, and each entry sits in its group under the key it
    /// already had.
    ///
    /// **The count is the half only the Rust side can see.** A member that sized
    /// the groups in one pass and filled them in a second would answer exactly
    /// these groups, in exactly this order, and call a program's function twice
    /// per entry — which is a doubled cost for any caller whose callback is
    /// slow, and nothing a program can observe unless the callback counts
    /// itself. [`nvs_core_arr_group_by`]'s docs state the single pass this
    /// reads, and the keys ride along because they are what tells a group
    /// *which* entries landed in it.
    // covers: Core\Arr::groupBy
    #[test]
    fn group_by_shows_each_entry_to_its_callback_once_and_keeps_the_keys() {
        let guard = PREDICATE_LOCK.lock();
        let mut ctx = Ctx::buffered();
        let mut array = NvsArray::new();
        for (key, value) in [
            (&b"x"[..], &b"one: a"[..]),
            (&b"10"[..], &b"two: b"[..]),
            (&b"y"[..], &b"three: a"[..]),
        ] {
            #[expect(
                clippy::disallowed_methods,
                reason = "the test's byte literals are UTF-8"
            )]
            array.set(NvsStr::new(key), Value::str(NvsStr::new(value)));
        }
        let subject = Value::array(array);
        let namer = callable_of(1, groups_by_the_last_character);

        PREDICATE_CALLS.store(0, std::sync::atomic::Ordering::Relaxed);
        let result = call(
            super::nvs_core_arr_group_by::HELPER,
            &mut ctx,
            &[subject, namer],
        )
        .expect("this callback never fails");
        let seen = PREDICATE_CALLS.load(std::sync::atomic::Ordering::Relaxed);
        drop(guard);

        #[expect(
            unsafe_code,
            reason = "the handle takes over the one reference the member \
                      answered with, and releases it on drop"
        )]
        let grouped =
            unsafe { NvsArray::from_raw(result.array_ptr().expect("groupBy answers an array")) };
        let mut groups = Vec::new();
        let mut from = 0usize;
        while let Some(slot) = grouped.next_slot(from) {
            let name = grouped.key_at(slot).expect("a live entry has a key");
            let held = grouped.value_at(slot).expect("a live entry has a value");
            #[expect(
                unsafe_code,
                reason = "the retain pairs with the release this handle makes on \
                          drop, so walking a group leaves the result holding it"
            )]
            let group = unsafe {
                NvsArray::from_raw(
                    OwnedValue::retained(held)
                        .into_raw()
                        .array_ptr()
                        .expect("every group is an array"),
                )
            };
            let mut keys = Vec::new();
            let mut inner = 0usize;
            while let Some(entry) = group.next_slot(inner) {
                keys.push(
                    group
                        .key_at(entry)
                        .expect("a live entry has a key")
                        .as_bytes()
                        .to_vec(),
                );
                inner = entry + 1;
            }
            groups.push((name.as_bytes().to_vec(), keys));
            from = slot + 1;
        }

        assert_eq!(seen, 3);
        assert_eq!(
            groups,
            vec![
                (b"a".to_vec(), vec![b"x".to_vec(), b"y".to_vec()]),
                (b"b".to_vec(), vec![b"10".to_vec()])
            ]
        );

        dropped(subject);
        dropped(namer);
    }

    /// A one-parameter callback naming a bucket by its integer entry's
    /// remainder by three, which allocates nothing of its own.
    #[expect(
        unsafe_code,
        reason = "`call_callable` passes the receiver and one argument, each \
                  retained for this callee to release, and `abi::call` passes \
                  the address of a live `Value` for the result"
    )]
    unsafe extern "C" fn buckets_by_remainder(
        _ctx: *mut Ctx,
        args: *const Value,
        out: *mut Value,
    ) -> i32 {
        let entry = unsafe { *args.add(1) };
        let remainder = entry.as_int().expect("this test's entries are ints") % 3;
        for index in 0..2 {
            dropped(unsafe { *args.add(index) });
        }
        unsafe {
            *out = Value::int(remainder);
        }
        nvs_runtime::OK
    }

    /// `groupBy` and `groupCounts` allocate per bucket, not per entry. The subject
    /// is a map, so its string keys are shared with the buckets and not
    /// rendered, and every allocation left is a bucket's or the result's.
    ///
    /// Under Miri 3000 callback calls outrun the runner's five-minute limit, so
    /// it walks 300, which still puts one allocation per entry over the bound.
    // covers: Core\Arr::groupBy, Core\Arr::groupCounts
    #[test]
    fn a_bucket_member_allocates_per_bucket() {
        const ENTRIES: i64 = if cfg!(miri) { 300 } else { 3000 };
        let mut ctx = Ctx::buffered();
        let mut array = NvsArray::new();
        for entry in 0..ENTRIES {
            array.set(
                NvsStr::new(format!("k{entry}").as_bytes()),
                Value::int(entry),
            );
        }
        let subject = Value::array(array);
        let namer = callable_of(1, buckets_by_remainder);

        for (member, helper) in [
            ("groupBy", super::nvs_core_arr_group_by::HELPER),
            ("groupCounts", super::nvs_core_arr_group_counts::HELPER),
        ] {
            let before = nvs_runtime::budget::allocations();
            let result =
                call(helper, &mut ctx, &[subject, namer]).expect("this callback never fails");
            let spent = nvs_runtime::budget::allocations() - before;
            // Three buckets, each a name, a lookup key and an array that grows
            // by doubling, and the result. One allocation per entry would be
            // `ENTRIES`, at least 300.
            assert!(
                spent < 100,
                "{member} made {spent} allocations over {ENTRIES} entries"
            );
            #[expect(
                unsafe_code,
                reason = "the handle takes over the one reference the member \
                          answered with, and releases it on drop"
            )]
            let buckets = unsafe { NvsArray::from_raw(result.array_ptr().expect("an array")) };
            assert_eq!(buckets.count(), 3, "{member} named three buckets");
        }

        dropped(subject);
        dropped(namer);
    }

    /// A two-parameter fold answering a fresh forty-character text for every
    /// entry, and never the carry it was shown.
    ///
    /// Long enough that each answer is a heap allocation of its own, which is
    /// what [`reduce_holds_one_reference_to_the_carry_for_the_whole_fold`] reads
    /// a reference count off: an answer the member stored without releasing what
    /// it replaced is a text leaked per entry.
    ///
    /// The sweep of the three references is not optional, for [`below_ten`]'s
    /// reason.
    #[expect(
        unsafe_code,
        reason = "`call_callable` passes the receiver and two arguments, each \
                  retained for this callee to release, and `abi::call` passes \
                  the address of a live `Value` for the result — neither is \
                  expressible in the signature compiled code calls through"
    )]
    unsafe extern "C" fn drops_the_carry_for_a_text_of_its_own(
        _ctx: *mut Ctx,
        args: *const Value,
        out: *mut Value,
    ) -> i32 {
        for index in 0..3 {
            dropped(unsafe { *args.add(index) });
        }
        unsafe {
            *out = Value::text("a carry long enough to be its own text");
        }
        nvs_runtime::OK
    }

    /// The seed comes back out of the fold with the caller's own reference and
    /// no other, and the answer carries exactly one.
    ///
    /// **Only the Rust side can see either number.** The member takes a
    /// reference to `$initial` and swaps a fresh answer in for it on the first
    /// entry, so a member that released the seed and one that did not print the
    /// same text from Novis for as long as the caller holds it — and the second
    /// leaks one text per fold, plus one per entry for every carry after it.
    /// [`Extracted`] is the guard that makes both releases run on the throwing
    /// path too, and [`nvs_core_arr_reduce`]'s docs state the rule this reads.
    // covers: Core\Arr::reduce
    #[test]
    fn reduce_holds_one_reference_to_the_carry_for_the_whole_fold() {
        let mut ctx = Ctx::buffered();
        let subject = mixed_keys();
        let folder = callable_of(2, drops_the_carry_for_a_text_of_its_own);
        let seed = Value::text("a seed long enough to be its own text");

        let answer = call(
            super::nvs_core_arr_reduce::HELPER,
            &mut ctx,
            &[subject, folder, seed],
        )
        .expect("this callback never fails");
        #[expect(
            unsafe_code,
            reason = "this frame still owns the seed it built, and the array \
                      below is the one the member answered with"
        )]
        let (held, answered) = unsafe {
            (
                NvsStr::refcount_of(seed.str_ptr().expect("the seed is a text")),
                NvsStr::refcount_of(answer.str_ptr().expect("the callback answers a text")),
            )
        };
        assert_eq!((held, answered), (1, 1));
        assert_eq!(
            answer.as_str_bytes(),
            Some(&b"a carry long enough to be its own text"[..])
        );

        dropped(answer);
        dropped(seed);
        dropped(subject);
        dropped(folder);
    }

    /// A one-parameter predicate keeping every entry whose value is not `"b"`,
    /// and answering with an `int` where a program could only write a `bool`.
    ///
    /// The verdict is what this fixture is for: [`nvs_core_arr_filter`] reads it
    /// through `nvs_runtime::value_truthy`, so `7` keeps an entry and `0` drops
    /// one, and a member reading the slot's own tag as a `bool` finds neither.
    ///
    /// The sweep of the two references is not optional, for
    /// [`below_ten`]'s reason.
    #[expect(
        unsafe_code,
        reason = "`call_callable` passes the receiver and one argument, each \
                  retained for this callee to release, and `abi::call` passes \
                  the address of a live `Value` for the result — neither is \
                  expressible in the signature compiled code calls through"
    )]
    unsafe extern "C" fn keeps_what_is_not_b(
        _ctx: *mut Ctx,
        args: *const Value,
        out: *mut Value,
    ) -> i32 {
        let entry = unsafe { *args.add(1) };
        let keep = entry.as_str_bytes() != Some(&b"b"[..]);
        for index in 0..2 {
            dropped(unsafe { *args.add(index) });
        }
        unsafe {
            *out = Value::int(if keep { 7 } else { 0 });
        }
        nvs_runtime::OK
    }

    /// The result carries the subject's own keys, and a verdict that is not a
    /// `bool` decides an entry the way a condition would.
    ///
    /// **Both halves need the Rust side.** The registry row declares
    /// `callable(T, string): bool`, so no program can hand this member an `int`
    /// verdict, and nothing reachable from Novis tells a member reading
    /// `nvs_runtime::value_truthy` from one reading the slot's tag. The keys
    /// ride along because `"10"` is the key a renumbering would leave looking
    /// plausible: a member that rebuilt the result as a list would answer the
    /// same two values in the same order under `"0"` and `"1"`.
    // covers: Core\Arr::filter
    #[test]
    fn filter_keeps_the_subject_keys_and_reads_a_verdict_that_is_not_a_bool() {
        let mut ctx = Ctx::buffered();
        let subject = mixed_keys();
        let predicate = callable_of(1, keeps_what_is_not_b);

        let result = call(
            super::nvs_core_arr_filter::HELPER,
            &mut ctx,
            &[subject, predicate],
        )
        .expect("this predicate never fails");
        assert_eq!(
            entries_of(result),
            vec![
                (b"x".to_vec(), b"a".to_vec()),
                (b"y".to_vec(), b"c".to_vec())
            ]
        );

        dropped(subject);
        dropped(predicate);
    }

    /// The count is the number of live entries, and it agrees with the cursor a
    /// `foreach` walks over every shape of key this module builds.
    ///
    /// **Counted against that walk rather than read off a literal alone.** A
    /// member reporting the highest key plus one is right on a packed list and
    /// wrong on the subject whose two keys are a million apart, and one
    /// reporting how many `set` calls were made is wrong where the second call
    /// named a key the first had already written. Both still report a plausible
    /// number on their own line, so the walk is what tells them apart.
    // covers: Core\Arr::count
    #[test]
    fn count_agrees_with_the_walk_over_gaps_overwrites_and_the_empty_array() {
        assert_eq!(counted_and_walked(Value::array(NvsArray::new())), (0, 0));
        assert_eq!(counted_and_walked(mixed_keys()), (3, 3));

        let mut far = NvsArray::new();
        far.set(NvsStr::new(b"0"), Value::int(1));
        far.set(NvsStr::new(b"1000000"), Value::int(2));
        assert_eq!(counted_and_walked(Value::array(far)), (2, 2));

        let mut overwritten = NvsArray::new();
        overwritten.set(NvsStr::new(b"x"), Value::int(1));
        overwritten.set(NvsStr::new(b"x"), Value::int(2));
        assert_eq!(counted_and_walked(Value::array(overwritten)), (1, 1));
    }

    /// A one-parameter callback answering its integer entry itself, so every
    /// entry names a key of its own.
    #[expect(
        unsafe_code,
        reason = "`call_callable` passes the receiver and one argument, each \
                  retained for this callee to release, and `abi::call` passes \
                  the address of a live `Value` for the result"
    )]
    unsafe extern "C" fn names_itself(_ctx: *mut Ctx, args: *const Value, out: *mut Value) -> i32 {
        let entry = unsafe { *args.add(1) };
        for index in 0..2 {
            dropped(unsafe { *args.add(index) });
        }
        unsafe {
            *out = Value::int(entry.as_int().expect("this test's entries are ints"));
        }
        nvs_runtime::OK
    }

    /// A list of many numbers and [`names_itself`], for the memory tests.
    fn numbers_and_a_namer() -> (OwnedValue, OwnedValue) {
        let mut numbers = NvsArray::new();
        for entry in 0..1 << 17 {
            numbers.append(Value::int(entry));
        }
        #[expect(unsafe_code, reason = "the caller owns the one reference")]
        let itself = unsafe { OwnedValue::from_raw(callable_of(1, names_itself)) };
        (OwnedValue::from(numbers), itself)
    }

    /// Fails where a call of one of `cases` passes its memory limit by more
    /// than a small block.
    fn each_stops_at_the_limit(cases: &[(&str, nvs_runtime::Helper, &[Value])]) {
        let past: Vec<(&str, usize)> = cases
            .iter()
            .map(|(name, helper, args)| (*name, most_past_the_limit(*helper, args)))
            .collect();
        assert!(
            past.iter().all(|(_, most)| *most < 256 << 10),
            "bytes past the limit: {past:?}"
        );
    }

    /// The set of seen values and the other side of a set member ask the
    /// memory limit before they grow.
    // covers: Core\Arr::unique, Core\Arr::difference, Core\Arr::intersection
    #[test]
    #[cfg_attr(miri, ignore = "it reads many megabytes")]
    fn a_set_member_stops_at_the_memory_limit() {
        let (numbers, itself) = numbers_and_a_namer();
        let (list, by, none) = (numbers.get(), itself.get(), Value::null());
        let (values, keys, both) = (Value::int(0), Value::int(1), Value::int(2));
        let difference = super::nvs_core_arr_difference::HELPER;
        let intersection = super::nvs_core_arr_intersection::HELPER;
        let unique = super::nvs_core_arr_unique::HELPER;
        each_stops_at_the_limit(&[
            ("unique", unique, &[list, none]),
            ("unique by", unique, &[list, by]),
            ("values", difference, &[list, list, values, none, none]),
            ("values by", difference, &[list, list, values, by, none]),
            ("keys", difference, &[list, list, keys, none, none]),
            ("both", intersection, &[list, list, both, none, none]),
        ]);
    }

    /// A one-parameter callback that names its integer entry itself, and gives
    /// 1.5 MiB of text for an entry at which a list of answers is full.
    #[expect(
        unsafe_code,
        reason = "`call_callable` passes the receiver and one argument, each \
                  retained for this callee to release, and `abi::call` passes \
                  the address of a live `Value` for the result"
    )]
    unsafe extern "C" fn names_a_long_text(
        _ctx: *mut Ctx,
        args: *const Value,
        out: *mut Value,
    ) -> i32 {
        let entry = unsafe { *args.add(1) };
        for index in 0..2 {
            dropped(unsafe { *args.add(index) });
        }
        // The text asks for its one copy, so the callback itself stays under
        // the limit.
        static LONG: [u8; 3 << 19] = [b'x'; 3 << 19];
        let entry = entry.as_int().expect("this test's entries are ints");
        let full = entry >= 1 << 15 && entry & (entry - 1) == 0;
        unsafe {
            *out = if full {
                let long = std::str::from_utf8(&LONG).expect("the text is ASCII");
                OwnedValue::text(long).into_raw()
            } else {
                Value::int(entry)
            };
        }
        nvs_runtime::OK
    }

    /// The room that a list of answers asks for is not used up by the text of
    /// a callback, or by the copy of a long key, before the list grows.
    // covers: Core\Arr::unique, Core\Arr::difference, Core\Arr::groupBy
    #[test]
    #[cfg_attr(miri, ignore = "it reads many megabytes")]
    fn a_long_answer_beside_a_full_list_stops_at_the_memory_limit() {
        let (numbers, _) = numbers_and_a_namer();
        #[expect(unsafe_code, reason = "the caller owns the one reference")]
        let namer = unsafe { OwnedValue::from_raw(callable_of(1, names_a_long_text)) };
        let (list, by, none) = (numbers.get(), namer.get(), Value::null());
        let values = Value::int(0);
        let difference = super::nvs_core_arr_difference::HELPER;
        each_stops_at_the_limit(&[
            ("unique", super::nvs_core_arr_unique::HELPER, &[list, by]),
            ("difference", difference, &[list, list, values, by, none]),
            ("groupBy", super::nvs_core_arr_group_by::HELPER, &[list, by]),
        ]);
    }

    /// The list of open levels of `flattenDeep` and `overlayDeep` asks the
    /// memory limit before it grows.
    // covers: Core\Arr::flattenDeep, Core\Arr::overlayDeep
    #[test]
    #[cfg_attr(miri, ignore = "it reads many megabytes")]
    fn the_levels_of_a_deep_walk_stop_at_the_memory_limit() {
        let nested = || {
            let mut value = Value::null();
            for _ in 0..300_000 {
                let mut outer = NvsArray::new();
                outer.set(NvsStr::new(b"inner"), value);
                value = Value::array(outer);
            }
            value
        };
        let mut layers = NvsArray::new();
        layers.append(nested());
        let (base, layers) = (OwnedValue::from(layers.clone()), OwnedValue::from(layers));
        let deep = base.get().as_array().and_then(|list| list.get_index(0));
        let deep = deep.expect("the one entry");
        each_stops_at_the_limit(&[
            (
                "flattenDeep",
                super::nvs_core_arr_flatten_deep::HELPER,
                &[deep],
            ),
            (
                "overlayDeep",
                super::nvs_core_arr_overlay_deep::HELPER,
                &[deep, layers.get()],
            ),
        ]);
    }

    /// The buckets of `groupBy`, the new keys of `mapKeys`, the results of
    /// `map`, and the ranks, the order and the scratch of a sort ask the
    /// memory limit before they grow.
    // covers: Core\Arr::groupBy, Core\Arr::mapKeys, Core\Arr::map
    // covers: Core\Arr::sort, Core\Arr::sortByKey
    #[test]
    #[cfg_attr(miri, ignore = "it reads many megabytes")]
    fn a_table_beside_the_result_stops_at_the_memory_limit() {
        let (numbers, itself) = numbers_and_a_namer();
        let (list, by, none) = (numbers.get(), itself.get(), Value::null());
        let (ascending, no) = (Value::int(0), Value::bool(false));
        let sort = super::nvs_core_arr_sort::HELPER;
        let sort_by_key = super::nvs_core_arr_sort_by_key::HELPER;
        each_stops_at_the_limit(&[
            ("groupBy", super::nvs_core_arr_group_by::HELPER, &[list, by]),
            ("mapKeys", super::nvs_core_arr_map_keys::HELPER, &[list, by]),
            ("map", super::nvs_core_arr_map::HELPER, &[list, by]),
            ("ranked", sort_by_key, &[list, ascending, none, list]),
            ("sortByKey", sort_by_key, &[list, ascending, none, none]),
            ("sort", sort, &[list, none, ascending, none, no]),
            ("sort by", sort, &[list, by, ascending, none, no]),
        ]);
    }

    /// Calls the members that build a result of a known size from `subject`.
    /// The test shares it, so none of them changes it in place.
    fn a_refused_result_stops_at_the_limit(subject: Value) {
        let (none, yes) = (Value::null(), Value::bool(true));
        let (one, two) = (Value::int(1), Value::int(2));
        let slice = super::nvs_core_arr_slice::HELPER;
        let replace = super::nvs_core_arr_replace_range::HELPER;
        let reverse = super::nvs_core_arr_reverse::HELPER;
        each_stops_at_the_limit(&[
            ("slice", slice, &[subject, one, none, yes]),
            ("flip", super::nvs_core_arr_flip::HELPER, &[subject]),
            ("replaceRange", replace, &[subject, one, two, subject]),
            ("keys", super::nvs_core_arr_keys::HELPER, &[subject]),
            ("values", super::nvs_core_arr_values::HELPER, &[subject]),
            ("reverse", reverse, &[subject, yes]),
        ]);
    }

    /// A result whose room the memory limit refused does not grow piece by
    /// piece afterwards, where the subject is a list.
    // covers: Core\Arr::slice, Core\Arr::flip, Core\Arr::replaceRange
    #[test]
    #[cfg_attr(miri, ignore = "it reads many megabytes")]
    fn a_refused_result_of_a_list_stops_at_the_memory_limit() {
        let (numbers, _) = numbers_and_a_namer();
        a_refused_result_stops_at_the_limit(numbers.get());
    }

    /// The same where the subject is a map with string keys.
    // covers: Core\Arr::slice, Core\Arr::flip, Core\Arr::replaceRange
    #[test]
    #[cfg_attr(miri, ignore = "it reads many megabytes")]
    fn a_refused_result_of_a_map_stops_at_the_memory_limit() {
        let mut named = NvsArray::new();
        for entry in 0..1 << 16 {
            let key = NvsStr::new(format!("k{entry}").as_bytes());
            named.set(key, Value::int(entry));
        }
        let named = OwnedValue::from(named);
        a_refused_result_stops_at_the_limit(named.get());
    }

    /// An append that may find its key taken asks the memory limit before the
    /// result grows, as every other append does. `append` builds such a result
    /// where the subject has a key near the last integer key, and `column`
    /// where a row has no `indexBy` cell.
    // covers: Core\Arr::append, Core\Arr::column
    #[test]
    #[cfg_attr(miri, ignore = "it reads many megabytes")]
    fn an_append_with_a_key_that_may_be_taken_stops_at_the_memory_limit() {
        let (numbers, _) = numbers_and_a_namer();
        let mut late = NvsArray::new();
        late.set(
            NvsStr::new((i64::MAX - (1 << 16)).to_string().as_bytes()),
            Value::int(1),
        );
        let late = OwnedValue::from(late);

        let row = |keys: &[&str]| {
            let mut row = NvsArray::new();
            for key in keys {
                row.set(NvsStr::new(key.as_bytes()), Value::int(7));
            }
            OwnedValue::from(row)
        };
        let (named, bare) = (row(&["cell", "id"]), row(&["cell"]));
        let mut rows = NvsArray::new();
        rows.append(named.clone().into_raw());
        for _ in 0..1 << 17 {
            rows.append(bare.clone().into_raw());
        }
        let rows = OwnedValue::from(rows);
        let (cell, id) = (OwnedValue::text("cell"), OwnedValue::text("id"));

        let append = super::nvs_core_arr_append::HELPER;
        let column = super::nvs_core_arr_column::HELPER;
        each_stops_at_the_limit(&[
            ("append", append, &[late.get(), numbers.get()]),
            ("column", column, &[rows.get(), cell.get(), id.get()]),
        ]);
    }

    /// Answers `0` for every entry, so each one names the same key.
    #[expect(
        unsafe_code,
        reason = "`call_callable` passes the receiver and one argument, each \
                  retained for this callee to release, and `abi::call` passes \
                  the address of a live `Value` for the result"
    )]
    unsafe extern "C" fn names_zero(_ctx: *mut Ctx, args: *const Value, out: *mut Value) -> i32 {
        for index in 0..2 {
            dropped(unsafe { *args.add(index) });
        }
        unsafe {
            *out = Value::int(0);
        }
        nvs_runtime::OK
    }

    /// How many entries the subject of [`past_the_limit_as_sole_owner`] has.
    const SOLE_ENTRIES: usize = 1 << 17;

    /// The most bytes a member goes past its memory limit where it is the only
    /// owner of its subject. `owned` is the entry that takes the subject's
    /// reference, and `rest` the arguments after it. `keys` are the keys of a map,
    /// or none for a list. The request makes the subject under its own limit,
    /// and a limit that refuses the subject calls nothing.
    fn past_the_limit_as_sole_owner(
        owned: nvs_runtime::NvsFn,
        keys: &[NvsStr],
        rest: &[Value],
    ) -> usize {
        most_past_the_limit_in(|ctx| {
            let mut subject = NvsArray::new();
            for entry in 0..SOLE_ENTRIES {
                if let Some(key) = keys.get(entry) {
                    subject.set(key.clone(), Value::int(7));
                } else {
                    subject.append(Value::int(7));
                }
                // The room is taken once, with some to spare for what a member
                // adds. A store that is full has its old block beside the new
                // one for a moment, and this test is not about that.
                if entry == 0 && !subject.reserve_within_budget(SOLE_ENTRIES + 8) {
                    return;
                }
            }
            if nvs_runtime::budget::refused() {
                return;
            }
            let mut args = vec![Value::array(subject)];
            args.extend_from_slice(rest);
            #[expect(
                unsafe_code,
                reason = "`rest` has the member's other arguments, the entry takes the \
                          subject's one reference where it returns `OK`, and the answer \
                          is this test's"
            )]
            let answer = unsafe { nvs_runtime::call_unchecked(owned, ctx, &args) };
            // An entry that stops leaves the subject with its caller.
            dropped(answer.unwrap_or(args[0]));
        })
    }

    /// Fails where a member that is the only owner of its subject passes the
    /// memory limit by more than a small block. The subject has the keys `keys`,
    /// or is a list.
    fn each_sole_owner_stops_at_the_limit(keys: &[NvsStr]) {
        let mut one_value = NvsArray::new();
        one_value.append(Value::int(7));
        let one_value = OwnedValue::from(one_value);
        let mut layers = NvsArray::new();
        layers.append(one_value.clone().into_raw());
        let layers = OwnedValue::from(layers);
        #[expect(unsafe_code, reason = "the caller owns the one reference")]
        let zero = unsafe { OwnedValue::from_raw(callable_of(1, names_zero)) };
        let (few, none) = (one_value.get(), Value::null());
        let (yes, no) = (Value::bool(true), Value::bool(false));
        let (one, two) = (Value::int(1), Value::int(2));
        let more = Value::int((1 << 17) + 1);

        let slice = super::nvs_core_arr_slice::owned;
        let pad_start = super::nvs_core_arr_pad_start::owned;
        let pad_end = super::nvs_core_arr_pad_end::owned;
        let append_all = super::nvs_core_arr_append_all::owned;
        let replace = super::nvs_core_arr_replace_range::owned;
        let reverse = super::nvs_core_arr_reverse::owned;
        let map_keys = super::nvs_core_arr_map_keys::owned;
        let without_first = super::nvs_core_arr_without_first::owned;
        let cases: &[(&str, nvs_runtime::NvsFn, &[Value])] = &[
            ("slice", slice, &[one, none, no]),
            ("slice with keys", slice, &[one, none, yes]),
            ("values", super::nvs_core_arr_values::owned, &[]),
            ("padStart of nothing", pad_start, &[one, one]),
            ("padStart", pad_start, &[more, one]),
            ("padEnd", pad_end, &[more, one]),
            ("prepend", super::nvs_core_arr_prepend::owned, &[few]),
            ("appendAll", append_all, &[layers.get()]),
            ("replaceRange", replace, &[one, two, few]),
            ("reverse", reverse, &[no]),
            ("reverse with keys", reverse, &[yes]),
            ("flip", super::nvs_core_arr_flip::owned, &[]),
            ("mapKeys", map_keys, &[zero.get()]),
            ("withoutFirst", without_first, &[]),
        ];
        let past: Vec<(&str, usize)> = cases
            .iter()
            .map(|(name, owned, rest)| (*name, past_the_limit_as_sole_owner(*owned, keys, rest)))
            .filter(|(_, most)| *most >= 256 << 10)
            .collect();
        assert!(past.is_empty(), "bytes past the limit: {past:?}");
    }

    /// A member that is the only owner of a list changes it in place, and asks
    /// the memory limit for what it makes on the way.
    // covers: Core\Arr::slice, Core\Arr::reverse, Core\Arr::withoutFirst
    #[test]
    #[cfg_attr(miri, ignore = "it reads many megabytes")]
    fn a_list_changed_in_place_stops_at_the_memory_limit() {
        each_sole_owner_stops_at_the_limit(&[]);
    }

    /// The same for a map, which many members make a list first. The room of
    /// the map itself is asked for whole, its index included.
    // covers: Core\Arr::slice, Core\Arr::values, Core\Arr::padStart
    // covers: Core\Arr::padEnd, Core\Arr::prepend, Core\Arr::appendAll
    // covers: Core\Arr::replaceRange, Core\Arr::reverse, Core\Arr::flip
    // covers: Core\Arr::mapKeys, Core\Arr::withoutFirst
    #[test]
    #[cfg_attr(miri, ignore = "it reads many megabytes")]
    fn a_map_changed_in_place_stops_at_the_memory_limit() {
        let keys: Vec<NvsStr> = (0..SOLE_ENTRIES)
            .map(|entry| NvsStr::new(format!("k{entry}").as_bytes()))
            .collect();
        each_sole_owner_stops_at_the_limit(&keys);
    }
}
