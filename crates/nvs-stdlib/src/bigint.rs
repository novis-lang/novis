//! `Core\BigInt` — an integer of any magnitude, immutable and method-based,
//! which is what `rule:types/decimal` names as the
//! replacement for `gmp` and the integer half of `bcmath`.
//!
//! The `decimal` scalar beside it ([`crate::decimal`]) is the *human-magnitude*
//! answer — money, exact to 28 fractional digits — and this is the other one: a
//! factorial past `2^63`, `bcpowmod`, a power with a large exponent. Neither
//! subsumes the other.
//!
//! # Decision: the representation is a sign and little-endian magnitude bytes
//!
//! A value is an ordinary `Core`-owned instance under [`crate::instance`]'s
//! first decision — two slots, `sign` as an `int` in `{-1, 0, 1}` and
//! `magnitude` as `bytes` in [`num_bigint::BigUint::to_bytes_le`]'s own form.
//! Every member reads its operands back into a [`BigInt`], computes, and builds
//! a **new** instance, exactly as `decimal` arithmetic answers a new scalar:
//! there is no mutating member and no member that answers its receiver.
//!
//! The rejected alternative was a decimal-text `string` slot, which would have
//! made every operand a radix-10 parse rather than a copy. It stays written
//! down because it is the fallback if a slot ever cannot hold `bytes`.
//!
//! **What it spends:** one object plus one magnitude allocation per result
//! value, and one magnitude copy per operand read, all charged to the request
//! that produced them and released with it. [`nvs_runtime::affordable`] accounts
//! every magnitude, and the working memory of the calculation ([`room`]),
//! against the request's ceiling before it is built, so a loop that squares its
//! way upward meets the request's memory cap rather than the host's. A `BigInt` is on no served request's hot path by design; a program
//! that puts one there pays what it asked for.
//!
//! # Decision: the two members the engine reaches by name are rows like any other
//!
//! `toString` renders in radix 10 and `compareTo` orders two values, so
//! [`crate::instance::descriptors`] derives this class's `renderer` and
//! `comparer` from the registry the way it does for every other `Core` class —
//! `echo`, `<=>`, `<`, `>`, `<=`, `>=` and `Core\Arr::sort` therefore follow
//! `rule:classes/stringable` and `rule:classes/comparable` with no rule of this
//! class's own. The sort is in that list because [`crate::ordering`]'s natural
//! order sends two objects to `rule:classes/comparable`'s `compareTo`, so a
//! sort over these needs no `{ comparator: ... }`.
//!
//! **There are no operators.** `$a + $b` over two objects is the compile error
//! it is for any class, because Novis has no operator overloading
//! (`rule:types/decimal`'s own ground), so modular exponentiation is
//! [`CLASS`]'s `raisedToModulo` and addition is `+` on two `decimal`s.
//!
//! **`parse` is not `rule:expressions/try-parse`'s member**, and nothing here
//! is owed a `tryParse` because of it: that rule's `parse` takes one `string`
//! and nothing else, and this one carries a radix bag beside the text, so it
//! answers a different question. A caller that wants the nullable half writes
//! the `catch`.
//!
//! # Decision: one call may not explode, and two members are where that is checked
//!
//! `plus`, `multipliedBy` and their neighbours grow a result by at most the sum of their
//! operands' widths, so a program reaches a memory ceiling through
//! [`nvs_runtime::affordable`] a step at a time. `raisedTo` and `shiftedLeft` are the two
//! that turn a small receiver into an arbitrarily wide answer in **one** call,
//! and both refuse ahead of the work at [`MAX_BITS`] rather than allocating
//! toward the cap first. That bound is this module's, and no rule sets it.
//!
//! The refusal classes are `decimal`'s, for `decimal`'s reasons:
//! `ArithmeticError` for a zero divisor, a zero modulus, a negative `sqrt`, a
//! width past the bound and every conversion out of range; `ParseError` for
//! text that is not an integer in the radix asked for; `LogicError` for a radix
//! outside 2 to 36, which is a bug in the program rather than in its input.
//!
//! # What it costs
//!
//! The figures are `num-bigint` 0.5's, read off its source, with `n` the
//! operands' width. `multipliedBy` is schoolbook to 32 limbs, Karatsuba to 256 and
//! Toom-3 above. `dividedBy` and `remainder` are Burnikel-Ziegler once the dividend is past
//! 128 limbs and the divisor past 64, so they cost a multiplication's times
//! `log n`. `sqrt` is [`root`], which halves the width and corrects by Newton
//! steps, so it costs a few of those divisions. `gcd` and `lcm` are [`gcd`],
//! a half-gcd at a multiplication's cost times `log n`, where the library's is
//! Stein's algorithm and quadratic. `raisedToModulo` is [`pow_mod`], one step per
//! exponent bit, and a step over an odd modulus is three multiplications,
//! where the library's Montgomery step is quadratic. `toString` and
//! `format` are the library's conversion, which splits by squared powers of
//! the radix from 32 limbs up, and a power-of-two radix is linear.
//!
//! **`parse` is not the library's** where the library is quadratic: it
//! multiplies the whole number so far by one limb's worth of digits per step.
//! Text past twice [`LEAF_DIGITS`] in a radix that is not a power of two is read
//! by halves ([`from_digits`]), at a multiplication's cost times `log n`. That
//! matters because `parse` reads text a request sent, and nothing but the
//! request's memory ceiling bounds its length.
//!
//! [`MAX_BITS`] bounds only what `raisedTo` and `shiftedLeft` produce. Every other member's
//! operands are as wide as the program made them, which the memory ceiling
//! alone bounds, and one `multipliedBy` at that width takes minutes. So
//! `multipliedBy`, `dividedBy`, `remainder`, `sqrt`, `gcd`, `lcm`,
//! `raisedToModulo`, `parse`, `toString` and `format` estimate their CPU
//! time from the widths with the figures above and check it
//! against the time the request has left before the work ([`afford`]). A
//! call estimated under a millisecond is not checked. `plus`, `minus` and the
//! shifts are linear and are not checked.

use num_bigint::{BigInt, BigUint, Sign};
use num_integer::Integer;
use nvs_runtime::{Decimal, Fault, NvsStr, ThrownClass, Value};

use crate::ext_record::Part;

use crate::registry::{
    ClassDoc, Const, CoreClass, CoreMethod, CoreOption, CoreTy, ErrorDoc, MethodDoc, ParamDoc,
    Qual, TextOrigin,
};

// ============================================================================
// Registration — this class's rows, and where its symbols live
// ============================================================================

/// `Core\BigInt`'s fully-qualified name, written once — [`CLASS`] declares it
/// and every [`CoreTy::Instance`] naming it resolves against
/// [`crate::registry::CLASSES`], so the two cannot drift apart.
pub(crate) const NAME: &str = r"Core\BigInt";

/// The sign slot: `-1`, `0` or `1`, which is also what `sign` answers.
const SIGN_SLOT: usize = 0;

/// The magnitude slot: the absolute value's bytes, least significant first.
const MAGNITUDE_SLOT: usize = 1;

/// The narrowest and widest radix `parse` reads and `format` writes — digits
/// `0`-`9` then `a`-`z`, which is `strtol`'s range and PHP's `base_convert`'s.
const MIN_RADIX: u64 = 2;

/// The widest radix, [`MIN_RADIX`]'s other end.
const MAX_RADIX: u64 = 36;

/// The radix every member that takes one falls back to.
const DEFAULT_RADIX: u64 = 10;

/// The widest magnitude a single call may produce, in bits — 128 KiB of
/// magnitude, which is a 315,653-digit decimal number.
///
/// Only `raisedTo` and `shiftedLeft` are checked against it, for this module's own
/// § *Decision: one call may not explode*: they are the two members whose
/// answer is not bounded by the width of what was handed to them.
const MAX_BITS: u64 = 1 << 20;

/// `Core\BigInt`'s class card — `rule:core-api/reference-card`.
const CARD: ClassDoc = ClassDoc {
    short: "An integer with no size limit, for numbers too large for `int`. A `Core\\BigInt` never \
            changes: every calculation returns a new value.",
};

/// `Core\BigInt` — construction, arithmetic, and reading a value back out, in
/// that order. Each row's reference card is what documents it.
///
/// The other half of `rule:types/decimal`: `Core\Decimal`'s exact scalar is the
/// human-magnitude answer, and this is the arbitrary one. The two are named
/// together, and `crate::bigint`'s module doc owns why neither subsumes the
/// other.
// rank: 60
pub(crate) const CLASS: CoreClass = CoreClass {
    properties: &[],
    name: NAME,
    doc: Some(&CARD),
    methods: &[
        CoreMethod {
            name: "of",
            names: &["value"],
            params: &[CoreTy::Int],
            defaults: &[],
            return_ty: CoreTy::Instance(NAME),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_bigint_of",
            doc: Some(&OF_DOC),
        },
        CoreMethod {
            name: "ofUint",
            names: &["value"],
            params: &[CoreTy::Uint],
            defaults: &[],
            return_ty: CoreTy::Instance(NAME),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_bigint_of_uint",
            doc: Some(&OF_UINT_DOC),
        },
        CoreMethod {
            name: "parse",
            names: &["text"],
            params: &[CoreTy::Text(Qual::Neutral), CoreTy::Options(RADIX_OPTIONS)],
            defaults: &[],
            return_ty: CoreTy::Instance(NAME),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_bigint_parse",
            doc: Some(&PARSE_DOC),
        },
    ],
    instance: &[
        CoreMethod {
            name: "plus",
            names: &["other"],
            params: &[CoreTy::Instance(NAME)],
            defaults: &[],
            return_ty: CoreTy::Instance(NAME),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_bigint_plus",
            doc: Some(&ADD_DOC),
        },
        CoreMethod {
            name: "minus",
            names: &["other"],
            params: &[CoreTy::Instance(NAME)],
            defaults: &[],
            return_ty: CoreTy::Instance(NAME),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_bigint_minus",
            doc: Some(&SUB_DOC),
        },
        CoreMethod {
            name: "multipliedBy",
            names: &["other"],
            params: &[CoreTy::Instance(NAME)],
            defaults: &[],
            return_ty: CoreTy::Instance(NAME),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_bigint_multiplied_by",
            doc: Some(&MUL_DOC),
        },
        CoreMethod {
            name: "dividedBy",
            names: &["divisor"],
            params: &[CoreTy::Instance(NAME)],
            defaults: &[],
            return_ty: CoreTy::Instance(NAME),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_bigint_divided_by",
            doc: Some(&DIV_DOC),
        },
        CoreMethod {
            name: "remainder",
            names: &["divisor"],
            params: &[CoreTy::Instance(NAME)],
            defaults: &[],
            return_ty: CoreTy::Instance(NAME),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_bigint_remainder",
            doc: Some(&MOD_DOC),
        },
        CoreMethod {
            name: "raisedTo",
            names: &["exponent"],
            params: &[CoreTy::Uint],
            defaults: &[],
            return_ty: CoreTy::Instance(NAME),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_bigint_raised_to",
            doc: Some(&POW_DOC),
        },
        CoreMethod {
            name: "raisedToModulo",
            names: &["exponent", "modulus"],
            params: &[CoreTy::Instance(NAME), CoreTy::Instance(NAME)],
            defaults: &[],
            return_ty: CoreTy::Instance(NAME),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_bigint_raised_to_modulo",
            doc: Some(&POW_MOD_DOC),
        },
        CoreMethod {
            name: "sqrt",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Instance(NAME),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_bigint_sqrt",
            doc: Some(&SQRT_DOC),
        },
        CoreMethod {
            name: "gcd",
            names: &["other"],
            params: &[CoreTy::Instance(NAME)],
            defaults: &[],
            return_ty: CoreTy::Instance(NAME),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_bigint_gcd",
            doc: Some(&GCD_DOC),
        },
        CoreMethod {
            name: "lcm",
            names: &["other"],
            params: &[CoreTy::Instance(NAME)],
            defaults: &[],
            return_ty: CoreTy::Instance(NAME),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_bigint_lcm",
            doc: Some(&LCM_DOC),
        },
        CoreMethod {
            name: "negated",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Instance(NAME),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_bigint_negated",
            doc: Some(&NEG_DOC),
        },
        CoreMethod {
            name: "abs",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Instance(NAME),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_bigint_abs",
            doc: Some(&ABS_DOC),
        },
        CoreMethod {
            name: "shiftedLeft",
            names: &["bits"],
            params: &[CoreTy::Uint],
            defaults: &[],
            return_ty: CoreTy::Instance(NAME),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_bigint_shifted_left",
            doc: Some(&SHL_DOC),
        },
        CoreMethod {
            name: "shiftedRight",
            names: &["bits"],
            params: &[CoreTy::Uint],
            defaults: &[],
            return_ty: CoreTy::Instance(NAME),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_bigint_shifted_right",
            doc: Some(&SHR_DOC),
        },
        CoreMethod {
            name: "sign",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Int,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_bigint_sign",
            doc: Some(&SIGN_DOC),
        },
        CoreMethod {
            name: "compareTo",
            names: &["other"],
            params: &[CoreTy::Instance(NAME)],
            defaults: &[],
            return_ty: CoreTy::Int,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_bigint_compare_to",
            doc: Some(&COMPARE_TO_DOC),
        },
        CoreMethod {
            name: "toInt",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Int,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_bigint_to_int",
            doc: Some(&TO_INT_DOC),
        },
        CoreMethod {
            name: "toUint",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Uint,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_bigint_to_uint",
            doc: Some(&TO_UINT_DOC),
        },
        CoreMethod {
            name: "toDecimal",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Decimal,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_bigint_to_decimal",
            doc: Some(&TO_DECIMAL_DOC),
        },
        CoreMethod {
            name: "toString",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Str,
            text: TextOrigin::Derived,
            symbol: "nvs_core_bigint_to_string",
            doc: Some(&TO_STRING_DOC),
        },
        CoreMethod {
            name: "format",
            names: &[],
            params: &[CoreTy::Options(RADIX_OPTIONS)],
            defaults: &[],
            return_ty: CoreTy::Str,
            text: TextOrigin::Derived,
            symbol: "nvs_core_bigint_format",
            doc: Some(&FORMAT_DOC),
        },
    ],
    slots: &["sign", "magnitude"],
    constants: &[],
};

/// The `{ radix?: uint }` both `parse` and `format` carry.
///
/// `rule:core-api/shape-rules` R2 makes every option optional, so the radix is
/// written with the default every other spelling in the language already means
/// by a bare number rather than as a demand a call site must answer.
const RADIX_OPTIONS: &[CoreOption] = &[CoreOption {
    name: "radix",
    ty: CoreTy::Uint,
    default: Const::Uint(DEFAULT_RADIX),
}];

/// `Core\BigInt::of`'s reference card — `rule:core-api/reference-card`.
const OF_DOC: MethodDoc = MethodDoc {
    short: "Creates a `BigInt` equal to `$value`. Use it to start a calculation that may grow \
            larger than `int`.",
    params: &[ParamDoc {
        name: "value",
        desc: "The `int` to convert. Every `int` converts exactly, including the smallest and the \
               largest.",
        shape: &[],
    }],
    ret: "A `BigInt` equal to `$value`.",
    errors: &[],
};

/// `Core\BigInt::ofUint`'s reference card — `rule:core-api/reference-card`.
const OF_UINT_DOC: MethodDoc = MethodDoc {
    short: "Creates a `BigInt` equal to `$value`. It works like `of` for a `uint`, which can be \
            larger than any `int`.",
    params: &[ParamDoc {
        name: "value",
        desc: "The `uint` to convert. Every `uint` converts exactly.",
        shape: &[],
    }],
    ret: "A `BigInt` equal to `$value`.",
    errors: &[],
};

/// `Core\BigInt::parse`'s reference card — `rule:core-api/reference-card`.
const PARSE_DOC: MethodDoc = MethodDoc {
    short: "Reads `$text` as an integer in the given base. It accepts the same text as `as int`, \
            and the number can be any size.",
    params: &[
        ParamDoc {
            name: "text",
            desc: "The whole text to read: an optional `-` or `+`, then digits, and nothing \
                   else. Text before the number is not skipped. `_` separators are not \
                   allowed: you can use them only in a number written directly in the code.",
            shape: &[],
        },
        ParamDoc {
            name: "radix",
            desc: "The base the digits are written in, from 2 to 36. The letters `a` to `z` are \
                   the digits after `9`. The default is 10.",
            shape: &[],
        },
    ],
    ret: "A `BigInt` equal to the number in `$text`.",
    errors: &[
        ErrorDoc {
            error: "ParseError",
            desc: "`$text` is not an integer in that base. It is empty, contains a separator, or \
                   contains a digit the base does not have.",
        },
        ErrorDoc {
            error: "LogicError",
            desc: "`radix` is outside 2 to 36.",
        },
    ],
};

/// `Core\BigInt::plus`'s reference card — `rule:core-api/reference-card`.
const ADD_DOC: MethodDoc = MethodDoc {
    short: "Returns the sum of this value and `$other` as a new `BigInt`. The result never \
            overflows.",
    params: &[ParamDoc {
        name: "other",
        desc: "The value to add.",
        shape: &[],
    }],
    ret: "A `BigInt` equal to the sum.",
    errors: &[],
};

/// `Core\BigInt::minus`'s reference card — `rule:core-api/reference-card`.
const SUB_DOC: MethodDoc = MethodDoc {
    short: "The difference between this value and `$other`, as a new `BigInt`.",
    params: &[ParamDoc {
        name: "other",
        desc: "The value to subtract.",
        shape: &[],
    }],
    ret: "A `BigInt` equal to the difference.",
    errors: &[],
};

/// `Core\BigInt::multipliedBy`'s reference card — `rule:core-api/reference-card`.
const MUL_DOC: MethodDoc = MethodDoc {
    short: "Returns the product of this value and `$other` as a new `BigInt`. You can use it to \
            compute a factorial or a growing power.",
    params: &[ParamDoc {
        name: "other",
        desc: "The value to multiply by.",
        shape: &[],
    }],
    ret: "A `BigInt` equal to the product.",
    errors: &[],
};

/// `Core\BigInt::dividedBy`'s reference card — `rule:core-api/reference-card`.
const DIV_DOC: MethodDoc = MethodDoc {
    short: "Returns the quotient of this value and `$divisor`, rounded toward zero.",
    params: &[ParamDoc {
        name: "divisor",
        desc: "The value to divide by.",
        shape: &[],
    }],
    ret: "A `BigInt` quotient. `-7` divided by `2` is `-3`, and `7` divided by `-2` is also `-3`.",
    errors: &[ErrorDoc {
        error: "ArithmeticError",
        desc: "`$divisor` is zero.",
    }],
};

/// `Core\BigInt::remainder`'s reference card — `rule:core-api/reference-card`.
const MOD_DOC: MethodDoc = MethodDoc {
    short: "Returns the remainder of this value divided by `$divisor`. The remainder has the \
            same sign as this value, like `%` on `int`.",
    params: &[ParamDoc {
        name: "divisor",
        desc: "The value to divide by.",
        shape: &[],
    }],
    ret: "A `BigInt` remainder. The remainder of `-7` divided by `2` is `-1`. The quotient from \
          `dividedBy` times `$divisor`, plus this remainder, is the original value.",
    errors: &[ErrorDoc {
        error: "ArithmeticError",
        desc: "`$divisor` is zero.",
    }],
};

/// `Core\BigInt::raisedTo`'s reference card — `rule:core-api/reference-card`.
const POW_DOC: MethodDoc = MethodDoc {
    short: "Returns this value raised to `$exponent`.",
    params: &[ParamDoc {
        name: "exponent",
        desc: "The power to raise this value to. If it is `0`, the result is `1` for every value.",
        shape: &[],
    }],
    ret: "A `BigInt` equal to the power.",
    errors: &[ErrorDoc {
        error: "ArithmeticError",
        desc: "The result would be wider than 1 048 576 bits. The method throws this error before \
               it starts to compute.",
    }],
};

/// `Core\BigInt::raisedToModulo`'s reference card — `rule:core-api/reference-card`.
const POW_MOD_DOC: MethodDoc = MethodDoc {
    short: "Returns this value raised to `$exponent`, modulo `$modulus`. It never computes the \
            whole power, so it stays fast for a large exponent.",
    params: &[
        ParamDoc {
            name: "exponent",
            desc: "The power to raise this value to. It must not be negative.",
            shape: &[],
        },
        ParamDoc {
            name: "modulus",
            desc: "The modulus the result is reduced by.",
            shape: &[],
        },
    ],
    ret: "A `BigInt` in `[0, |$modulus|)`. This is also true when this value is negative. For \
          example, `-3` to the power `3`, modulo `7`, is `1`.",
    errors: &[ErrorDoc {
        error: "ArithmeticError",
        desc: "`$modulus` is zero, or `$exponent` is negative.",
    }],
};

/// `Core\BigInt::sqrt`'s reference card — `rule:core-api/reference-card`.
const SQRT_DOC: MethodDoc = MethodDoc {
    short: "Returns the integer square root of this value. That is the largest `BigInt` whose \
            square is not larger than this value.",
    params: &[],
    ret: "A `BigInt`: the square root, rounded down. For `8`, the result is `2`.",
    errors: &[ErrorDoc {
        error: "ArithmeticError",
        desc: "This value is negative. A negative number has no integer square root.",
    }],
};

/// `Core\BigInt::gcd`'s reference card — `rule:core-api/reference-card`.
const GCD_DOC: MethodDoc = MethodDoc {
    short: "Returns the greatest common divisor of this value and `$other`. The result is never \
            negative. It works like `Core\\Math::gcd` for numbers of any size.",
    params: &[ParamDoc {
        name: "other",
        desc: "The other value. If both values are `0`, the result is `0`.",
        shape: &[],
    }],
    ret: "A non-negative `BigInt`.",
    errors: &[],
};

/// `Core\BigInt::lcm`'s reference card — `rule:core-api/reference-card`.
const LCM_DOC: MethodDoc = MethodDoc {
    short: "Returns the least common multiple of this value and `$other`. The result is never \
            negative. It works like `Core\\Math::lcm` for numbers of any size.",
    params: &[ParamDoc {
        name: "other",
        desc: "The other value. If either value is `0`, the result is `0`.",
        shape: &[],
    }],
    ret: "A non-negative `BigInt`.",
    errors: &[],
};

/// `Core\BigInt::negated`'s reference card — `rule:core-api/reference-card`.
const NEG_DOC: MethodDoc = MethodDoc {
    short: "Returns this value with the opposite sign. Use it in place of unary `-`, which does \
            not work on a `BigInt`.",
    params: &[],
    ret: "A `BigInt` with the same absolute value and the opposite sign. For zero, the result \
          is zero.",
    errors: &[],
};

/// `Core\BigInt::abs`'s reference card — `rule:core-api/reference-card`.
const ABS_DOC: MethodDoc = MethodDoc {
    short: "Returns the absolute value of this value. The result never overflows, even for a \
            value below the smallest `int`.",
    params: &[],
    ret: "A non-negative `BigInt`.",
    errors: &[],
};

/// `Core\BigInt::shiftedLeft`'s reference card — `rule:core-api/reference-card`.
const SHL_DOC: MethodDoc = MethodDoc {
    short: "Returns this value multiplied by 2 to the power `$bits`. This is a left shift. It is \
            a method because `<<` does not work on an object.",
    params: &[ParamDoc {
        name: "bits",
        desc: "How many bits to shift by.",
        shape: &[],
    }],
    ret: "A new `BigInt`. Unless this value is `0`, it is `$bits` bits wider than this value.",
    errors: &[ErrorDoc {
        error: "ArithmeticError",
        desc: "The result would be wider than 1 048 576 bits.",
    }],
};

/// `Core\BigInt::shiftedRight`'s reference card — `rule:core-api/reference-card`.
const SHR_DOC: MethodDoc = MethodDoc {
    short: "Returns this value divided by 2 to the power `$bits`, rounded toward negative \
            infinity. So `-7` shifted by 1 is `-4`.",
    params: &[ParamDoc {
        name: "bits",
        desc: "How many bits to shift by. If it is larger than the width of this value, the result \
               is `0` or `-1`.",
        shape: &[],
    }],
    ret: "A new `BigInt`, with the bits of this value moved `$bits` places to the right.",
    errors: &[],
};

/// `Core\BigInt::sign`'s reference card — `rule:core-api/reference-card`.
const SIGN_DOC: MethodDoc = MethodDoc {
    short: "Returns the sign of this value. The result is the same as `compareTo` with zero.",
    params: &[],
    ret: "`-1` if this value is below zero, `0` if it is zero, `1` if it is above zero.",
    errors: &[],
};

/// `Core\BigInt::compareTo`'s reference card — `rule:core-api/reference-card`.
const COMPARE_TO_DOC: MethodDoc = MethodDoc {
    short: "Compares this value with `$other`. This is the method of `Comparable`, so `<`, `<=>` \
            and `Core\\Arr::sort` use it.",
    params: &[ParamDoc {
        name: "other",
        desc: "The value to compare with.",
        shape: &[],
    }],
    ret: "`-1` when this value is the smaller, `0` when they are equal, `1` when it is larger.",
    errors: &[],
};

/// `Core\BigInt::toInt`'s reference card — `rule:core-api/reference-card`.
const TO_INT_DOC: MethodDoc = MethodDoc {
    short: "Converts this value to an `int`. If the value does not fit in an `int`, the method \
            throws an error. It never truncates the value.",
    params: &[],
    ret: "The `int` equal to this value.",
    errors: &[ErrorDoc {
        error: "ArithmeticError",
        desc: "This value is outside the `int` range.",
    }],
};

/// `Core\BigInt::toUint`'s reference card — `rule:core-api/reference-card`.
const TO_UINT_DOC: MethodDoc = MethodDoc {
    short: "Converts this value to a `uint`. A `uint` can be larger than an `int`, but it cannot \
            be negative. If the value does not fit, the method throws an error.",
    params: &[],
    ret: "The `uint` equal to this value.",
    errors: &[ErrorDoc {
        error: "ArithmeticError",
        desc: "This value is negative or above the `uint` range.",
    }],
};

/// `Core\BigInt::toDecimal`'s reference card — `rule:core-api/reference-card`.
const TO_DECIMAL_DOC: MethodDoc = MethodDoc {
    short: "Converts this value to a `decimal` with scale zero. The result is exact when the \
            value fits in 96 bits.",
    params: &[],
    ret: "A `decimal` equal to this value.",
    errors: &[ErrorDoc {
        error: "ArithmeticError",
        desc: "This value needs more than 96 bits. A `decimal` cannot be that large.",
    }],
};

/// `Core\BigInt::toString`'s reference card — `rule:core-api/reference-card`.
const TO_STRING_DOC: MethodDoc = MethodDoc {
    short: "Returns this value as base-10 digits, with a leading `-` when it is negative. This is \
            the method of `Stringable`, so `echo` and string interpolation use it.",
    params: &[],
    ret: "The decimal digits. `parse` reads them back to the same value.",
    errors: &[],
};

/// `Core\BigInt::format`'s reference card — `rule:core-api/reference-card`.
const FORMAT_DOC: MethodDoc = MethodDoc {
    short: "Returns this value written in the given base, with `a` to `z` as the digits after \
            `9`. `parse` with the same base reads the result back to the same value.",
    params: &[ParamDoc {
        name: "radix",
        desc: "The base to write in, from 2 to 36. The default is 10.",
        shape: &[],
    }],
    ret: "The digits, with a leading `-` when this value is negative.",
    errors: &[ErrorDoc {
        error: "LogicError",
        desc: "`radix` is outside 2 to 36.",
    }],
};

/// The address of one of *this* module's symbols, or `None` for a symbol that
/// belongs to another domain. See [`crate::symbols`].
pub(crate) fn address(symbol: &str) -> Option<nvs_runtime::Entry> {
    Some(nvs_runtime::Entry::borrowed(match symbol {
        "nvs_core_bigint_of" => nvs_core_bigint_of::ENTRY,
        "nvs_core_bigint_of_uint" => nvs_core_bigint_of_uint::ENTRY,
        "nvs_core_bigint_parse" => nvs_core_bigint_parse::ENTRY,
        "nvs_core_bigint_plus" => nvs_core_bigint_plus::ENTRY,
        "nvs_core_bigint_minus" => nvs_core_bigint_minus::ENTRY,
        "nvs_core_bigint_multiplied_by" => nvs_core_bigint_multiplied_by::ENTRY,
        "nvs_core_bigint_divided_by" => nvs_core_bigint_divided_by::ENTRY,
        "nvs_core_bigint_remainder" => nvs_core_bigint_remainder::ENTRY,
        "nvs_core_bigint_raised_to" => nvs_core_bigint_raised_to::ENTRY,
        "nvs_core_bigint_raised_to_modulo" => nvs_core_bigint_raised_to_modulo::ENTRY,
        "nvs_core_bigint_sqrt" => nvs_core_bigint_sqrt::ENTRY,
        "nvs_core_bigint_gcd" => nvs_core_bigint_gcd::ENTRY,
        "nvs_core_bigint_lcm" => nvs_core_bigint_lcm::ENTRY,
        "nvs_core_bigint_negated" => nvs_core_bigint_negated::ENTRY,
        "nvs_core_bigint_abs" => nvs_core_bigint_abs::ENTRY,
        "nvs_core_bigint_shifted_left" => nvs_core_bigint_shifted_left::ENTRY,
        "nvs_core_bigint_shifted_right" => nvs_core_bigint_shifted_right::ENTRY,
        "nvs_core_bigint_sign" => nvs_core_bigint_sign::ENTRY,
        "nvs_core_bigint_compare_to" => nvs_core_bigint_compare_to::ENTRY,
        "nvs_core_bigint_to_int" => nvs_core_bigint_to_int::ENTRY,
        "nvs_core_bigint_to_uint" => nvs_core_bigint_to_uint::ENTRY,
        "nvs_core_bigint_to_decimal" => nvs_core_bigint_to_decimal::ENTRY,
        "nvs_core_bigint_to_string" => nvs_core_bigint_to_string::ENTRY,
        "nvs_core_bigint_format" => nvs_core_bigint_format::ENTRY,
        _ => return None,
    }))
}

// ============================================================================
// Shared reading and building
// ============================================================================

/// A fresh `BigInt` instance holding `value`, accounted against the request's
/// memory ceiling before the magnitude is copied into the heap. The octets are
/// written once by the library and once into the slot, so it asks for both.
///
/// # Errors
///
/// Whatever [`nvs_runtime::affordable`] answers for a request at its ceiling.
fn built(value: &BigInt) -> Result<Value, Fault> {
    room(2, &[value])?;
    let (sign, magnitude) = value.to_bytes_le();
    Ok(crate::instance::build(
        &CLASS,
        [
            Value::int(match sign {
                Sign::Minus => -1,
                Sign::NoSign => 0,
                Sign::Plus => 1,
            }),
            Value::bytes(NvsStr::new(&magnitude)),
        ],
    ))
}

/// Asks the memory limit for `times` the widths of `values` together, in front
/// of the work that takes it. The library asks nothing, so a member that did
/// not would pass the limit by everything the call holds.
///
/// Each member's factor is the most that its working memory and its answer
/// took beside the operands, over the shapes of
/// `sums_and_shifts_stop_at_the_memory_limit` and the tests after it. It is an
/// upper bound, so a request that is within a few widths of its limit is
/// stopped although the call might have fitted.
///
/// # Errors
///
/// [`nvs_runtime::affordable`]'s `FATAL`.
fn room(times: u64, values: &[&BigInt]) -> Result<(), Fault> {
    let widths: u64 = values
        .iter()
        .map(|value| width_bytes(value.magnitude()).next_multiple_of(8))
        .sum();
    let bytes = usize::try_from(widths.saturating_mul(times)).ok();
    nvs_runtime::affordable(bytes, NAME).map(drop)
}

/// [`room`]'s factor for a sum, a difference and a shift: a carry out of the
/// top word doubles the block that the answer is in.
const SUM_ROOM: u64 = 2;

/// [`room`]'s factor for a product or a quotient, over both operands: the
/// digits of each split level and the answer.
const PRODUCT_ROOM: u64 = 5;

/// [`room`]'s factor for a `gcd`, an `lcm` and a square root.
const GCD_ROOM: u64 = 6;

/// [`room`]'s factor for the modulus of [`pow_mod`], whose table has sixteen
/// powers beside the products of one step.
const POW_MOD_ROOM: u64 = 48;

/// [`room`]'s factor for the powers and the quotients of [`Pieces::text`],
/// without the digits.
const TEXT_ROOM: u64 = 12;

/// The sign of the `BigInt` in argument slot `at`, as `-1`, `0` or `1`, read
/// from the slot [`built`] wrote rather than through [`operand`].
///
/// Materializing an operand copies every byte of its magnitude, so a member
/// answering from the sign alone pays a receiver's whole width on every call.
///
/// # Errors
///
/// A [`Fault::fatal`] naming the member, for [`operand`]'s reason.
fn sign_of(args: &[Value], at: usize, member: &str) -> Result<i64, Fault> {
    let object = crate::instance::receiver(args[at], &CLASS, member)?;
    // Unreachable from source: both slots are written by [`built`] alone, and
    // no member mutates one, so a tag mismatch here is a paste error in this
    // module rather than anything a program can reach.
    crate::instance::slot(object, SIGN_SLOT)
        .as_int()
        .ok_or_else(|| {
            Fault::fatal(format!(
                "Core\\BigInt::{member} found a non-`int` sign slot"
            ))
        })
}

/// The magnitude slot of the `BigInt` in argument slot `at`, as the `bytes`
/// value [`built`] wrote there.
///
/// # Errors
///
/// A [`Fault::fatal`] naming the member, for [`operand`]'s reason.
fn magnitude_slot(args: &[Value], at: usize, member: &str) -> Result<Value, Fault> {
    let object = crate::instance::receiver(args[at], &CLASS, member)?;
    Ok(crate::instance::slot(object, MAGNITUDE_SLOT))
}

/// The octets of a magnitude slot [`magnitude_slot`] read.
///
/// # Errors
///
/// A [`Fault::fatal`] naming the member where the slot is not `bytes`, which
/// compiled code cannot produce.
fn stored_bytes<'a>(magnitude: &'a Value, member: &str) -> Result<&'a [u8], Fault> {
    magnitude.as_bytes().ok_or_else(|| {
        Fault::fatal(format!(
            "Core\\BigInt::{member} found a non-`bytes` magnitude slot"
        ))
    })
}

/// A new `BigInt` with the magnitude of the one in argument slot 0 and `sign`.
/// The magnitude's buffer is shared, so nothing is copied.
///
/// # Errors
///
/// A [`Fault::fatal`] naming the member, for [`operand`]'s reason.
fn resigned(args: &[Value], sign: i64, member: &str) -> Result<Value, Fault> {
    let magnitude = magnitude_slot(args, 0, member)?;
    let shared = magnitude.bytes_handle().ok_or_else(|| {
        Fault::fatal(format!(
            "Core\\BigInt::{member} found a non-`bytes` magnitude slot"
        ))
    })?;
    Ok(crate::instance::build(
        &CLASS,
        [Value::int(sign), Value::bytes(shared)],
    ))
}

/// A `BigInt` as its stored sign and little-endian magnitude, ordered as the
/// number it is, with no copy of the magnitude.
struct Stored<'a> {
    /// `-1`, `0` or `1`, and `0` for every magnitude that is zero.
    sign: i64,
    /// The magnitude with its high zero octets removed.
    magnitude: &'a [u8],
}

impl<'a> Stored<'a> {
    fn of(sign: i64, magnitude: &'a [u8]) -> Self {
        let used = magnitude
            .iter()
            .rposition(|&octet| octet != 0)
            .map_or(0, |at| at + 1);
        let magnitude = &magnitude[..used];
        let sign = if magnitude.is_empty() {
            0
        } else {
            sign.signum()
        };
        Self { sign, magnitude }
    }

    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        let by_size = || {
            self.magnitude
                .len()
                .cmp(&other.magnitude.len())
                .then_with(|| {
                    self.magnitude
                        .iter()
                        .rev()
                        .cmp(other.magnitude.iter().rev())
                })
        };
        self.sign.cmp(&other.sign).then_with(|| match self.sign {
            1 => by_size(),
            -1 => by_size().reverse(),
            _ => std::cmp::Ordering::Equal,
        })
    }
}

/// The `BigInt` in argument slot `at` — slot 0 for a receiver, any other slot
/// for a `BigInt` *parameter*.
///
/// Owned rather than borrowed: the two slots are an encoding rather than a
/// value, so every operand is materialized and this is the one place that
/// happens.
///
/// # Errors
///
/// A [`Fault::fatal`] naming the member where a slot holds something the row
/// above says it cannot, which compiled code cannot produce, and
/// [`nvs_runtime::affordable`]'s for the copy.
fn operand(args: &[Value], at: usize, member: &str) -> Result<BigInt, Fault> {
    let sign = sign_of(args, at, member)?;
    let object = crate::instance::receiver(args[at], &CLASS, member)?;
    let magnitude = crate::instance::slot(object, MAGNITUDE_SLOT);
    // Unreachable from source, for the sign slot's reason.
    let bytes = magnitude.as_bytes().ok_or_else(|| {
        Fault::fatal(format!(
            "Core\\BigInt::{member} found a non-`bytes` magnitude slot"
        ))
    })?;
    nvs_runtime::affordable(Some(bytes.len().next_multiple_of(size_of::<u64>())), NAME)?;
    Ok(BigInt::from_bytes_le(
        match sign {
            ..=-1 => Sign::Minus,
            0 => Sign::NoSign,
            1.. => Sign::Plus,
        },
        bytes,
    ))
}

/// The `big-int` record's fields of the `Core\BigInt` `value`, for `crate::ext_record`: the
/// magnitude big-endian with no leading zero byte, and zero an empty one that is not negative.
///
/// # Errors
///
/// [`operand`]'s.
pub(crate) fn ext_parts(value: Value) -> Result<Vec<Part>, Fault> {
    let (sign, magnitude) = operand(&[value], 0, "ext_parts")?.to_bytes_be();
    Ok(match sign {
        Sign::NoSign => vec![Part::Bool(false), Part::Bytes(Vec::new())],
        sign => vec![Part::Bool(sign == Sign::Minus), Part::Bytes(magnitude)],
    })
}

/// A `Core\BigInt` from a guest's `big-int` record. A zero magnitude is zero, whatever its sign.
pub(crate) fn ext_built(parts: &[Part]) -> Option<Value> {
    match parts {
        [Part::Bool(negative), Part::Bytes(magnitude)] => {
            let sign = if *negative { Sign::Minus } else { Sign::Plus };
            built(&BigInt::from_bytes_be(sign, magnitude)).ok()
        }
        _ => None,
    }
}

/// The `uint` in argument slot `at`, for a shift width or an exponent.
///
/// # Errors
///
/// A [`Fault::fatal`] naming the member, for [`operand`]'s reason.
fn width(args: &[Value], at: usize, member: &str) -> Result<u64, Fault> {
    // Unreachable from source: the row above declares a `CoreTy::Uint`, so a
    // value of another tag is `E0401` at the checker.
    args[at].as_uint().ok_or_else(|| {
        Fault::fatal(format!(
            "Core\\BigInt::{member} expected a `uint`, got tag {}",
            args[at].tag_byte()
        ))
    })
}

/// The `radix` option's value, checked against the 2-to-36 range both members
/// carrying [`RADIX_OPTIONS`] read and write.
///
/// # Errors
///
/// A `LogicError` for a radix outside that range — a bug in the program, not in
/// its input, which is why it is not the `ParseError` a bad digit is.
fn radix(value: &Value, member: &str) -> Result<u32, Fault> {
    // Unreachable from source: `radix` is a `CoreTy::Uint` option, so
    // `{ radix: $r }` over anything else is `E0401` at the checker and an
    // omitting call site passes the `Const::Uint` default.
    let asked = value.as_uint().ok_or_else(|| {
        Fault::fatal(format!(
            "Core\\BigInt::{member} expected a `uint` for the `radix` option, got tag {}",
            value.tag_byte()
        ))
    })?;
    if !(MIN_RADIX..=MAX_RADIX).contains(&asked) {
        return Err(Fault::thrown_as(
            ThrownClass::Logic,
            format!(
                "Core\\BigInt::{member}(): radix {asked} is outside the {MIN_RADIX} to \
                 {MAX_RADIX} this class reads and writes"
            ),
        ));
    }
    Ok(u32::try_from(asked).expect("a radix inside the checked range fits a `u32`"))
}

/// One `string` argument, as text — `parse`'s only one.
///
/// # Errors
///
/// A [`Fault::fatal`] for the wrong tag, which the row above rules out.
fn text_of<'a>(value: &'a Value, member: &str) -> Result<&'a str, Fault> {
    // Unreachable from source: the row declares a `CoreTy::Text`, so anything
    // else is `E0401` at the checker.
    value.as_text().ok_or_else(|| {
        Fault::fatal(format!(
            "Core\\BigInt::{member} expected a `string`, got tag {}",
            value.tag_byte()
        ))
    })
}

/// The digits [`from_digits`] hands to the library's own conversion in one
/// piece. That conversion multiplies the whole number so far by one limb's
/// worth of digits per step, so it is quadratic in what it reads, and below
/// twice this length the quadratic term is smaller than a split's overhead.
const LEAF_DIGITS: usize = 1024;

/// `text` read as an optional sign and then digits in `radix`, or [`None`]
/// where it is not one. `text` holds no `_`, which `parse` refuses first.
///
/// Short text and a power-of-two radix go to [`BigInt::parse_bytes`]: the
/// first is cheap, and the library reads the second in linear time with
/// shifts. Long text in any other radix is read by [`from_digits`], whose
/// cost is a multiplication's times the logarithm of the length, where the
/// library's is quadratic. Both accept the same shapes, which
/// `parse_by_halves_reads_what_the_library_reads` pins.
///
/// **What it spends:** one byte per digit for the digit values, as the library
/// does, plus the powers of the radix [`from_digits`] multiplies by, which
/// together are about as wide as the result. All of it is freed before this
/// returns.
///
/// # Errors
///
/// [`Pieces::poll`]'s `FATAL` when the request's time ran out between two
/// pieces of long text.
fn parsed(pieces: &Pieces<'_>, text: &str, radix: u32) -> Result<Option<BigInt>, Fault> {
    let (sign, digits) = match text.as_bytes() {
        [b'-', rest @ ..] => (Sign::Minus, rest),
        [b'+', rest @ ..] => (Sign::Plus, rest),
        all => (Sign::Plus, all),
    };
    if digits.len() <= 2 * LEAF_DIGITS || radix.is_power_of_two() {
        return Ok(BigInt::parse_bytes(text.as_bytes(), radix));
    }
    let values = digits
        .iter()
        .map(|&byte| {
            char::from(byte)
                .to_digit(radix)
                .and_then(|value| u8::try_from(value).ok())
        })
        .collect::<Option<Vec<u8>>>();
    let Some(values) = values else {
        return Ok(None);
    };
    let mut powers = Vec::new();
    let magnitude = from_digits(pieces, &values, radix, &mut powers)?;
    Ok(magnitude.map(|magnitude| BigInt::from_biguint(sign, magnitude)))
}

/// Whether `text` is an optional sign and then one or more digits of `radix`, which is all
/// `Core\BigInt::parse` accepts. It stops at the first byte that is no digit and allocates nothing.
fn is_spelled(text: &str, radix: u32) -> bool {
    let digits = match text.as_bytes() {
        [b'-' | b'+', rest @ ..] => rest,
        all => all,
    };
    !digits.is_empty() && digits.iter().all(|&byte| char::from(byte).is_digit(radix))
}

/// The number `values` spells, most significant digit first, by divide and
/// conquer: the low part is `LEAF_DIGITS << k` digits, at least half of the
/// whole, and the high part is multiplied by `radix` to that length and added.
/// Each product is [`Pieces::mul`]'s, so a wide one polls the deadline
/// between its pieces, and every split polls once.
///
/// `powers[k]` is `radix` to the power `LEAF_DIGITS << k`, each the square of
/// the one before, built on first use and shared by every split of one call.
/// [`None`] where a value is not a digit of `radix`, which [`parsed`] has
/// already checked.
///
/// # Errors
///
/// [`Pieces::poll`]'s `FATAL`.
fn from_digits(
    pieces: &Pieces<'_>,
    values: &[u8],
    radix: u32,
    powers: &mut Vec<BigUint>,
) -> Result<Option<BigUint>, Fault> {
    if values.len() <= 2 * LEAF_DIGITS {
        return Ok(BigUint::from_radix_be(values, radix));
    }
    pieces.poll()?;
    let mut k = 0;
    while LEAF_DIGITS << (k + 1) < values.len() {
        k += 1;
    }
    let (high, low) = values.split_at(values.len() - (LEAF_DIGITS << k));
    let (Some(high), Some(low)) = (
        from_digits(pieces, high, radix, powers)?,
        from_digits(pieces, low, radix, powers)?,
    ) else {
        return Ok(None);
    };
    if powers.is_empty() {
        let leaf = u32::try_from(LEAF_DIGITS).unwrap_or(u32::MAX);
        powers.push(BigUint::from(radix).pow(leaf));
    }
    while powers.len() <= k {
        let Some(last) = powers.last() else {
            return Ok(None);
        };
        let square = pieces.mul(last, last)?;
        powers.push(square);
    }
    let Some(power) = powers.get(k) else {
        return Ok(None);
    };
    Ok(Some(pieces.mul(&high, power)? + low))
}

/// `rule:types/arithmetic`'s refusal, at this class's magnitudes: the sentence
/// every member that cannot answer throws, as an `ArithmeticError`.
fn refused(message: String) -> Fault {
    Fault::thrown_as(ThrownClass::Arithmetic, message)
}

/// The three-way answer `sign` and `compareTo` share.
fn ordering(found: std::cmp::Ordering) -> Value {
    Value::int(match found {
        std::cmp::Ordering::Less => -1,
        std::cmp::Ordering::Equal => 0,
        std::cmp::Ordering::Greater => 1,
    })
}

// ============================================================================
// CPU cost — what a call is estimated to take, checked before the work
// ============================================================================

/// The CPU time one product of two [`MUL_REF_BYTES`]-byte magnitudes takes on
/// one current x86-64 core, in nanoseconds: 120 ms measured.
const MUL_REF_NS: f64 = 120_000_000.0;

/// The width [`MUL_REF_NS`] was measured at, in bytes (about 5 million bits).
const MUL_REF_BYTES: f64 = 634_000.0;

/// How a product's time grows with its width: Toom-3's `log 5 / log 3`, the
/// algorithm `num-bigint` uses above 256 limbs. The measured growth per
/// doubling, 2.7 times, agrees.
const MUL_GROWTH: f64 = 1.465;

/// A magnitude's width in bytes, the unit [`mul_ns`] takes.
fn width_bytes(value: &BigUint) -> u64 {
    value.bits().div_ceil(8)
}

/// The estimated CPU time of one product of an `a`-byte and a `b`-byte
/// magnitude, in nanoseconds: a product of the narrower width with itself,
/// once for each narrower width the wider one spans.
#[expect(
    clippy::cast_precision_loss,
    reason = "an estimate: a width past 2^53 bytes is far past any memory limit"
)]
fn mul_ns(a: u64, b: u64) -> f64 {
    let (short, long) = if a <= b { (a, b) } else { (b, a) };
    if short == 0 {
        return 0.0;
    }
    let short = short as f64;
    MUL_REF_NS * (short / MUL_REF_BYTES).powf(MUL_GROWTH) * (long as f64 / short)
}

/// Checks `nanos`, a member's estimated CPU time, against the CPU time the
/// request has left, through [`nvs_runtime::Ctx::cpu_affords`]. Every member
/// whose operands are as wide as the program made them calls this first,
/// because one call on wide operands can take minutes. `member` is written
/// `Core\BigInt::name()`. A small call costs one compare.
///
/// The factors at each call site are measured against [`mul_ns`] on the same
/// core and set a little under it: a quotient or a `gcd` 1.3 products of its
/// operands, an `lcm` 2.5, a square root 2.5 squares of its width, a
/// conversion to or from a radix that is not a power of two 2.4, and `raisedToModulo`
/// 3 squares of the modulus per exponent bit.
fn afford(ctx: &mut nvs_runtime::Ctx, nanos: f64, member: &str) -> Result<(), Fault> {
    let cost =
        std::time::Duration::try_from_secs_f64(nanos / 1e9).unwrap_or(std::time::Duration::MAX);
    ctx.cpu_affords(cost, member)
}

/// The estimated CPU time of `dividend / divisor` or `dividend % divisor`, in
/// nanoseconds. A dividend narrower than its divisor is answered at once.
fn quotient_ns(dividend: &BigInt, divisor: &BigInt) -> f64 {
    quotient_bytes_ns(
        width_bytes(dividend.magnitude()),
        width_bytes(divisor.magnitude()),
    )
}

// ============================================================================
// Work in pieces — a wide call polls the request's deadline
// ============================================================================

/// The member every poll in [`product`] names when it stops the request.
const MUL: &str = "Core\\BigInt::multipliedBy()";

/// The widest call [`Pieces`] hands the library at once, as its estimated
/// CPU time ([`mul_ns`] times the member's factor): 5 ms on the core
/// [`MUL_REF_NS`] was measured on.
///
/// The library's product is one call that polls nothing, so a request is
/// stopped inside it only once it returns, and
/// `rule:http-server/time-is-bounded-inside-a-helper` holds every such call
/// under [`nvs_runtime::POLL_GAP`] (50 ms) on the machine that runs it. The
/// cost check ([`afford`]) does not bound that: it admits a product whose
/// estimate fits the time left, and a slower core runs it past the limit by
/// the difference. One product of two 634,000-byte numbers is estimated at
/// 120 ms, and took 139 ms on an x86-64 desktop core. On CI's macOS runner
/// the attack `tests/hostile/core/BigInt/multipliedBy/02-one-product-that-takes-seconds.nvs`
/// was admitted to that product and stopped as it returned, 103 ms past its
/// 250 ms limit, more than the 102.7 ms the run's sweep line explains.
///
/// A piece estimated at 5 ms stays under the poll gap on a core ten times
/// slower than the estimate. It is two factors of about 72,000 bytes, 35
/// times the width above which the library itself splits by Toom-3, so the
/// split runs the library's own algorithm one level higher up, and not a
/// different one.
///
/// Every other member that runs past one piece is split the same way: a
/// quotient by Burnikel and Ziegler's halves, the library's own division, a
/// conversion to digits by the library's own halving, and `gcd`, `sqrt`,
/// `raisedTo` and `raisedToModulo` as the loops they already are, each step a product or a
/// quotient in pieces.
const PIECE_NS: f64 = 5_000_000.0;

/// The width in bytes at or under which every call [`Pieces`] makes fits one
/// piece, so the split is ruled out with one compare and not the estimate's
/// `powf`, which costs more than a product of a few words. A product of two
/// such numbers is estimated at 0.2 ms, and the largest factor a member puts
/// on that is 2.6. `narrow_calls_fit_one_piece` pins it.
const NARROW_BYTES: u64 = 8192;

/// `left * right`, computed by [`Pieces::product`] in pieces of at most
/// [`PIECE_NS`], with a poll of the request's deadline before each one. A
/// product estimated under one piece is the library's single call and polls
/// nothing.
///
/// # Errors
///
/// [`nvs_runtime::poll_deadline`]'s `FATAL` when the request's CPU or wall
/// time ran out before the last piece.
fn product(ctx: &nvs_runtime::Ctx, left: &BigInt, right: &BigInt) -> Result<BigInt, Fault> {
    let magnitude = Pieces::new(ctx, MUL).product(left.magnitude(), right.magnitude())?;
    Ok(BigInt::from_biguint(left.sign() * right.sign(), magnitude))
}

/// One wide call's work, run as library calls of at most `piece` estimated
/// nanoseconds each, with a poll of the request's deadline before each one.
///
/// **What it spends:** one relaxed load per piece, and what each method
/// below says it holds beside the library's own temporaries.
#[derive(Clone, Copy)]
struct Pieces<'a> {
    /// The request whose deadline every poll reads.
    ctx: &'a nvs_runtime::Ctx,
    /// The member a poll names when it stops the request, written
    /// `Core\BigInt::name()`.
    member: &'a str,
    /// The widest call handed to the library at once, as its estimate in
    /// nanoseconds: [`PIECE_NS`], or less in a test that splits small numbers.
    piece: f64,
    /// The width in bytes at or under which every call fits `piece`:
    /// [`NARROW_BYTES`], or 0 in a test.
    narrow: u64,
}

impl<'a> Pieces<'a> {
    /// The pieces of one call to `member` under `ctx`'s deadline.
    fn new(ctx: &'a nvs_runtime::Ctx, member: &'a str) -> Self {
        Pieces {
            ctx,
            member,
            piece: PIECE_NS,
            narrow: NARROW_BYTES,
        }
    }

    /// One poll of the request's deadline.
    ///
    /// # Errors
    ///
    /// [`nvs_runtime::poll_deadline`]'s `FATAL`, naming the member.
    fn poll(&self) -> Result<(), Fault> {
        nvs_runtime::poll_deadline(self.ctx, self.member)
    }

    /// A poll, then `a * b` by [`Self::product`]. A loop that multiplies at
    /// every step calls this, so it polls at every step.
    ///
    /// # Errors
    ///
    /// [`Self::poll`]'s `FATAL`.
    fn mul(&self, a: &BigUint, b: &BigUint) -> Result<BigUint, Fault> {
        self.poll()?;
        self.product(a, b)
    }

    /// A poll, then `u / d` and `u % d` by [`Self::quotient`]. `d` is not zero.
    ///
    /// # Errors
    ///
    /// [`Self::poll`]'s `FATAL`.
    fn div_rem(&self, u: &BigUint, d: &BigUint) -> Result<(BigUint, BigUint), Fault> {
        self.poll()?;
        self.quotient(u, d)
    }

    /// `a * b`, where no single call to the library is estimated past
    /// `piece` nanoseconds ([`mul_ns`]), and each call is preceded by a
    /// deadline poll.
    ///
    /// It splits as the library does, one level higher up. A short factor at
    /// most half the long one's width multiplies the long one in chunks, each
    /// as wide as fits one piece and never narrower than the short factor. Two
    /// factors of about the same width are split by Toom-3 into five products
    /// of a third of the width, the library's own evaluation at 0, 1, -1, -2
    /// and infinity and Bodrato's interpolation. Toom-3 costs a product its
    /// width to the power `log 5 / log 3`, so the five thirds cost what the
    /// whole does, and the only extra work is linear: copying the digits and
    /// adding the pieces.
    ///
    /// **What it spends:** beside the library's own temporaries, one copy of
    /// each factor's digits per split level and the answer's digits, all freed
    /// before this returns.
    ///
    /// # Errors
    ///
    /// [`Self::poll`]'s `FATAL`.
    fn product(&self, a: &BigUint, b: &BigUint) -> Result<BigUint, Fault> {
        let (short, long) = if a.bits() <= b.bits() { (a, b) } else { (b, a) };
        let (short_bytes, long_bytes) = (width_bytes(short), width_bytes(long));
        if long_bytes <= self.narrow || mul_ns(short_bytes, long_bytes) <= self.piece {
            return Ok(short * long);
        }
        let x = short.to_u32_digits();
        let y = long.to_u32_digits();
        // Under four digits a split makes no narrower piece, and such a product
        // is a few multiplications whatever the estimate says.
        if y.len() < 4 {
            return Ok(short * long);
        }
        let mut answer = vec![0_u32; x.len() + y.len() + 1];
        if x.len() * 2 <= y.len() {
            // The widest chunk whose product with `short` is one piece, doubled
            // from the short factor's own width.
            let mut chunk = x.len();
            while chunk * 2 < y.len() && mul_ns(short_bytes, 8 * chunk as u64) <= self.piece {
                chunk *= 2;
            }
            for (index, part) in y.chunks(chunk).enumerate() {
                self.poll()?;
                let part = self.product(short, &BigUint::from_slice(part))?;
                add_at(&mut answer, index * chunk, &part);
            }
            return Ok(BigUint::new(answer));
        }
        let third = y.len() / 3 + 1;
        let x0_len = x.len().min(third);
        let x1_len = (x.len() - x0_len).min(third);
        let y1_len = (y.len() - third).min(third);
        let part = |digits: &[u32]| BigInt::from(BigUint::from_slice(digits));
        let (x0, x1, x2) = (
            part(&x[..x0_len]),
            part(&x[x0_len..x0_len + x1_len]),
            part(&x[x0_len + x1_len..]),
        );
        let (y0, y1, y2) = (
            part(&y[..third]),
            part(&y[third..third + y1_len]),
            part(&y[third + y1_len..]),
        );
        drop((x, y));
        let signed = |left: &BigInt, right: &BigInt| -> Result<BigInt, Fault> {
            let magnitude = self.mul(left.magnitude(), right.magnitude())?;
            Ok(BigInt::from_biguint(left.sign() * right.sign(), magnitude))
        };
        let p = &x0 + &x2;
        let q = &y0 + &y2;
        let p2 = &p - &x1;
        let q2 = &q - &y1;
        // The product polynomial at 0, infinity, 1, -1 and -2.
        let r0 = signed(&x0, &y0)?;
        let r4 = signed(&x2, &y2)?;
        let r1 = signed(&(p + x1), &(q + y1))?;
        let r2 = signed(&p2, &q2)?;
        let r3 = signed(&((p2 + x2) * 2 - x0), &((q2 + y2) * 2 - y0))?;
        let mut comp3: BigInt = (r3 - &r1) / 3_u32;
        let mut comp1: BigInt = (r1 - &r2) >> 1;
        let mut comp2: BigInt = r2 - &r0;
        comp3 = ((&comp2 - comp3) >> 1) + (&r4 << 1);
        comp2 += &comp1 - &r4;
        comp1 -= &comp3;
        // Each is a coefficient of the product of two polynomials whose
        // coefficients are not negative, so none is negative, and their sum at
        // the split width is the answer, which `answer` is wide enough for.
        for (index, coefficient) in [r0, comp1, comp2, comp3, r4].iter().enumerate() {
            debug_assert!(
                coefficient.sign() != Sign::Minus,
                "Toom-3 gave a negative coefficient"
            );
            add_at(&mut answer, index * third, coefficient.magnitude());
        }
        Ok(BigUint::new(answer))
    }

    /// `u / d` and `u % d`, where no single call to the library is estimated
    /// past `piece` ([`quotient_bytes_ns`]), and each call is preceded by a
    /// deadline poll. `d` is not zero.
    ///
    /// It splits as the library does, one level higher up. A dividend more
    /// than twice the divisor's width is divided in chunks from the top, as
    /// long division does: each chunk with the remainder before it is one
    /// quotient of about twice the divisor's width. Such a quotient is split
    /// by Burnikel and Ziegler's recursive division ([`Self::two_by_one`]),
    /// the library's own algorithm above 64 words, until a half fits one
    /// piece. Its cost is a product's, so the halves cost what the whole
    /// does, and the extra work is linear: shifting and masking the halves.
    /// Measured on a dividend of 4 and 10 million bits by half its width, it
    /// took 1.16 and 1.05 times the library's time, and by a divisor 16 and
    /// 128 times narrower, 0.73 and 0.86 times.
    ///
    /// **What it spends:** beside the library's own temporaries, one copy of
    /// the dividend's digits and the quotient's, and at each split level the
    /// halves of the dividend and the divisor, all freed before this returns.
    ///
    /// # Errors
    ///
    /// [`Self::poll`]'s `FATAL`.
    fn quotient(&self, u: &BigUint, d: &BigUint) -> Result<(BigUint, BigUint), Fault> {
        let wide = width_bytes(u);
        if wide <= self.narrow || quotient_bytes_ns(wide, width_bytes(d)) <= self.piece {
            return Ok(u.div_rem(d));
        }
        if u < d {
            return Ok((BigUint::ZERO, u.clone()));
        }
        let m = d.bits();
        if u.bits() > 2 * m + 64 {
            return self.quotient_by_chunks(u, d);
        }
        // `n` is the divisor's width once shifted, at least `u`'s width less
        // the divisor's, so that `u` is below the divisor times `2^n`, and a
        // multiple of `2^levels`, so that every split halves it exactly.
        let mut top = m.max(u.bits() + 1 - m);
        let mut levels = 0_u32;
        while top > 64 && quotient_bytes_ns(2 * top.div_ceil(8), top.div_ceil(8)) > self.piece {
            top = top.div_ceil(2);
            levels += 1;
        }
        let n = top << levels;
        let shift = n - m;
        let (q, r) = self.two_by_one(u << shift, &(d << shift), n, levels)?;
        Ok((q, r >> shift))
    }

    /// [`Self::quotient`] of a dividend more than twice the divisor's width,
    /// in chunks of whole digits at least as wide as the divisor, from the
    /// top. Each chunk with the remainder before it is below the divisor times
    /// `2^chunk`, so its quotient fills one chunk of the answer.
    ///
    /// # Errors
    ///
    /// [`Self::poll`]'s `FATAL`.
    fn quotient_by_chunks(&self, u: &BigUint, d: &BigUint) -> Result<(BigUint, BigUint), Fault> {
        let narrow = width_bytes(d);
        let digits = u.to_u32_digits();
        // The widest chunk whose quotient is one piece, doubled from the
        // divisor's own width.
        let mut step = usize::try_from(d.bits().div_ceil(32)).unwrap_or(usize::MAX);
        while step * 2 < digits.len()
            && quotient_bytes_ns(narrow + 8 * step as u64, narrow) <= self.piece
        {
            step *= 2;
        }
        let chunk = 32 * step as u64;
        let mut answer = vec![0_u32; digits.len()];
        let mut rest = BigUint::ZERO;
        for index in (0..digits.len().div_ceil(step)).rev() {
            let start = index * step;
            let end = (start + step).min(digits.len());
            let part = (rest << chunk) + BigUint::from_slice(&digits[start..end]);
            let (q, r) = self.div_rem(&part, d)?;
            for (at, digit) in q.iter_u32_digits().enumerate() {
                answer[start + at] = digit;
            }
            rest = r;
        }
        Ok((BigUint::new(answer), rest))
    }

    /// `a / b` and `a % b` by Burnikel and Ziegler's recursive division, for
    /// `b` exactly `n` bits wide and `a` below `b * 2^n`, split `levels` times
    /// before the library divides. The quotient is below `2^n`.
    ///
    /// # Errors
    ///
    /// [`Self::poll`]'s `FATAL`.
    fn two_by_one(
        &self,
        a: BigUint,
        b: &BigUint,
        n: u64,
        levels: u32,
    ) -> Result<(BigUint, BigUint), Fault> {
        self.poll()?;
        if levels == 0 {
            return Ok(a.div_rem(b));
        }
        let h = n / 2;
        let (b1, b2) = (b >> h, low_bits(b, h));
        let low = low_bits(&a, n);
        let (q1, r) = self.three_by_two(a >> n, &low >> h, b, &b1, &b2, h, levels - 1)?;
        let (q2, s) = self.three_by_two(r, low_bits(&low, h), b, &b1, &b2, h, levels - 1)?;
        Ok(((q1 << h) + q2, s))
    }

    /// `(top * 2^h + low) / b` and its remainder, for `b` exactly `2h` bits
    /// wide with `b1` its top half and `b2` its bottom half, `low` below `2^h`,
    /// and the dividend below `b * 2^h`. The quotient is below `2^h`: the top
    /// two halves divided by `b1`, less at most two corrections.
    ///
    /// # Errors
    ///
    /// [`Self::poll`]'s `FATAL`.
    #[expect(
        clippy::too_many_arguments,
        reason = "the halves of the divisor are made once per level and shared by both calls"
    )]
    fn three_by_two(
        &self,
        top: BigUint,
        low: BigUint,
        b: &BigUint,
        b1: &BigUint,
        b2: &BigUint,
        h: u64,
        levels: u32,
    ) -> Result<(BigUint, BigUint), Fault> {
        // The dividend is below `b * 2^h`, so the top half of `top` is at most
        // `b1`. Where it equals `b1`, the quotient's estimate is `2^h - 1`.
        let (mut q, r1) = if (&top >> h) < *b1 {
            self.two_by_one(top, b1, h, levels)?
        } else {
            let q = (BigUint::from(1_u32) << h) - 1_u32;
            let r1 = top + b1 - (b1 << h);
            (q, r1)
        };
        let d = self.mul(&q, b2)?;
        let mut r = (r1 << h) + low;
        while r < d {
            q -= 1_u32;
            r += b;
        }
        Ok((q, r - d))
    }

    /// The digits of `value` in `radix`, which is not a power of two, where no
    /// single call to the library is estimated past `piece`, and each call is
    /// preceded by a deadline poll.
    ///
    /// It splits as the library does, one level higher up: `value` is divided
    /// by `radix` to the power `LEAF_DIGITS << k`, and the quotient and the
    /// remainder are written as the high and low digits. Each power is the
    /// square of the one before. The cost is a quotient's times `log n`, as
    /// the library's is. Measured on values of 2 and 5 million bits, it took
    /// 1.14 and 1.22 times the library's time, since each leaf call builds
    /// the library's own table of powers again.
    ///
    /// **What it spends:** the powers of `radix`, together about twice as wide
    /// as `value`, and one quotient and remainder per level, all freed before
    /// this returns.
    ///
    /// # Errors
    ///
    /// [`Self::poll`]'s `FATAL`.
    fn text(&self, value: &BigUint, radix: u32) -> Result<String, Fault> {
        let leaf = u32::try_from(LEAF_DIGITS).unwrap_or(u32::MAX);
        let mut powers = vec![BigUint::from(radix).pow(leaf)];
        // The last power squared is above `value`.
        while let Some(last) = powers.last()
            && 2 * (last.bits() - 1) < value.bits()
        {
            let square = self.mul(last, last)?;
            powers.push(square);
        }
        let mut out = String::with_capacity(digits_of(value, radix));
        self.digits_into(value, radix, &powers, powers.len() - 1, false, &mut out)?;
        Ok(out)
    }

    /// Writes `value`, below `powers[k]` squared, to `out` in `radix`. With
    /// `pad` it is written with leading zeros to the full width of that
    /// square, `LEAF_DIGITS << (k + 1)` digits, as every low half is.
    ///
    /// # Errors
    ///
    /// [`Self::poll`]'s `FATAL`.
    fn digits_into(
        &self,
        value: &BigUint,
        radix: u32,
        powers: &[BigUint],
        k: usize,
        pad: bool,
        out: &mut String,
    ) -> Result<(), Fault> {
        let width = width_bytes(value);
        if k == 0 || width <= self.narrow || 2.4 * mul_ns(width, width) <= self.piece {
            let text = value.to_str_radix(radix);
            if pad {
                let zeros = (LEAF_DIGITS << (k + 1)).saturating_sub(text.len());
                out.extend(std::iter::repeat_n('0', zeros));
            }
            out.push_str(&text);
            return Ok(());
        }
        if !pad && *value < powers[k] {
            return self.digits_into(value, radix, powers, k - 1, false, out);
        }
        let (high, low) = self.div_rem(value, &powers[k])?;
        self.digits_into(&high, radix, powers, k - 1, pad, out)?;
        self.digits_into(&low, radix, powers, k - 1, true, out)
    }
}

/// The digits of `value` in `radix`, or one more.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "a capacity: a few bytes over or under only moves one allocation"
)]
fn digits_of(value: &BigUint, radix: u32) -> usize {
    (value.bits() as f64 / f64::from(radix).log2()) as usize + 1
}

/// The estimated CPU time of a quotient of an `wide`-byte dividend by a
/// `narrow`-byte divisor, in nanoseconds: 1.3 products of the two, and
/// nothing for a dividend narrower than its divisor.
fn quotient_bytes_ns(wide: u64, narrow: u64) -> f64 {
    if wide < narrow {
        return 0.0;
    }
    1.3 * mul_ns(wide, narrow)
}

/// The low `bits` bits of `value`.
fn low_bits(value: &BigUint, bits: u64) -> BigUint {
    let whole = usize::try_from(bits / 32).unwrap_or(usize::MAX);
    let mut digits: Vec<u32> = value
        .iter_u32_digits()
        .take(whole.saturating_add(1))
        .collect();
    if let Some(top) = digits.get_mut(whole) {
        *top &= (1_u32 << (bits % 32)) - 1;
    }
    BigUint::new(digits)
}

/// Adds `value` into `digits`, `offset` digits up, carrying as far as it goes.
/// [`Pieces::product`] sizes `digits` for the whole answer, which every
/// partial sum is under.
#[expect(
    clippy::cast_possible_truncation,
    reason = "the low half of a sum of two digits and a carry is the digit kept"
)]
fn add_at(digits: &mut [u32], offset: usize, value: &BigUint) {
    let mut carry = 0_u64;
    let mut at = offset;
    for digit in value.iter_u32_digits() {
        let sum = u64::from(digits[at]) + u64::from(digit) + carry;
        digits[at] = sum as u32;
        carry = sum >> 32;
        at += 1;
    }
    while carry != 0 {
        let sum = u64::from(digits[at]) + carry;
        digits[at] = sum as u32;
        carry = sum >> 32;
        at += 1;
    }
}

// ============================================================================
// Construction
// ============================================================================

nvs_runtime::nvs_helper! {
    /// `Core\BigInt::of(int $value): BigInt`.
    fn nvs_core_bigint_of(_ctx, args: [1]) {
        // Unreachable from source: the row declares a `CoreTy::Int`.
        let value = args[0].as_int().ok_or_else(|| {
            Fault::fatal(format!("Core\\BigInt::of expected an `int`, got tag {}", args[0].tag_byte()))
        })?;
        built(&BigInt::from(value))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\BigInt::ofUint(uint $value): BigInt` — the half of the unsigned
    /// range `of` cannot be handed.
    fn nvs_core_bigint_of_uint(_ctx, args: [1]) {
        built(&BigInt::from(width(args, 0, "ofUint")?))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\BigInt::parse(string $text, { radix?: uint }): BigInt`.
    ///
    /// What is accepted is an optional sign and then digits: no leading space,
    /// and no prefix, since `0x` is a radix written down rather than a spelling
    /// this member guesses at.
    ///
    /// **A `_` separator is refused**, which `BigInt::parse_bytes` would accept
    /// on its own. `1_000` is an integer *literal*'s spelling and not a
    /// `string`'s — `"1_000" as int` refuses it (`rule:types/conversion`) — and
    /// two spellings of "read this text as an integer" answering differently is
    /// the divergence worth one comparison per call to avoid.
    fn nvs_core_bigint_parse(ctx, args: [2]) {
        let text = text_of(&args[0], "parse")?;
        let radix = radix(&args[1], "parse")?;
        // Before any ask: text that is no number costs one read of it and is an error the program
        // can catch, however long it is.
        if !is_spelled(text, radix) {
            return Err(Fault::thrown_as(
                ThrownClass::Parse,
                format!(
                    "Core\\BigInt::parse(): `{}` is not an integer in radix {radix}",
                    nvs_runtime::quoted(text)
                ),
            ));
        }
        let digits = u64::try_from(text.len()).unwrap_or(u64::MAX);
        let bytes = digits.saturating_mul(u64::from(radix.ilog2() + 1)) / 8;
        // One byte per digit, the number, and the powers and products of a radix that needs them.
        let mut working = digits.saturating_add(bytes);
        if !radix.is_power_of_two() {
            afford(ctx, 2.4 * mul_ns(bytes, bytes), "Core\\BigInt::parse()")?;
            working = working.saturating_add(bytes.saturating_mul(PRODUCT_ROOM));
        }
        nvs_runtime::affordable(usize::try_from(working).ok(), NAME)?;
        let pieces = Pieces::new(ctx, "Core\\BigInt::parse()");
        // This is unreachable from source: `is_spelled` above throws the `ParseError` for every
        // text `parsed` finds no number in.
        let value = parsed(&pieces, text, radix)?.ok_or_else(|| {
            Fault::fatal("Core\\BigInt::parse() found no number in text that is one")
        })?;
        built(&value)
    }
}

// ============================================================================
// Arithmetic — each answering a new value, since every `Core` member is pure
// ============================================================================

nvs_runtime::nvs_helper! {
    /// `$n->plus(BigInt $other): BigInt`.
    fn nvs_core_bigint_plus(_ctx, args: [2]) {
        let left = operand(args, 0, "plus")?;
        let right = operand(args, 1, "plus")?;
        room(SUM_ROOM, &[&left, &right])?;
        built(&(left + right))
    }
}

nvs_runtime::nvs_helper! {
    /// `$n->minus(BigInt $other): BigInt`.
    fn nvs_core_bigint_minus(_ctx, args: [2]) {
        let left = operand(args, 0, "minus")?;
        let right = operand(args, 1, "minus")?;
        room(SUM_ROOM, &[&left, &right])?;
        built(&(left - right))
    }
}

nvs_runtime::nvs_helper! {
    /// `$n->multipliedBy(BigInt $other): BigInt`. The cost check refuses a product
    /// that does not fit the CPU time left, and [`product`] stops one that
    /// runs past it within a piece.
    fn nvs_core_bigint_multiplied_by(ctx, args: [2]) {
        let left = operand(args, 0, "multipliedBy")?;
        let right = operand(args, 1, "multipliedBy")?;
        let cost = mul_ns(width_bytes(left.magnitude()), width_bytes(right.magnitude()));
        afford(ctx, cost, MUL)?;
        room(PRODUCT_ROOM, &[&left, &right])?;
        built(&product(ctx, &left, &right)?)
    }
}

nvs_runtime::nvs_helper! {
    /// `$n->dividedBy(BigInt $divisor): BigInt`, truncating toward zero — `intdiv`'s
    /// rounding, which is Rust's `/` on integers and not a rule this module
    /// implements.
    fn nvs_core_bigint_divided_by(ctx, args: [2]) {
        let dividend = operand(args, 0, "dividedBy")?;
        let divisor = operand(args, 1, "dividedBy")?;
        if divisor.sign() == Sign::NoSign {
            return Err(refused("Core\\BigInt::dividedBy(): the divisor is zero".to_owned()));
        }
        let cost = quotient_ns(&dividend, &divisor);
        afford(ctx, cost, "Core\\BigInt::dividedBy()")?;
        room(PRODUCT_ROOM, &[&dividend, &divisor])?;
        if cost <= PIECE_NS {
            return built(&(dividend / divisor));
        }
        let pieces = Pieces::new(ctx, "Core\\BigInt::dividedBy()");
        let (quotient, _) = pieces.quotient(dividend.magnitude(), divisor.magnitude())?;
        built(&BigInt::from_biguint(dividend.sign() * divisor.sign(), quotient))
    }
}

nvs_runtime::nvs_helper! {
    /// `$n->remainder(BigInt $divisor): BigInt`, carrying the dividend's sign — `%`
    /// on `int`, which is Rust's `%` and not a rule this module implements.
    /// `Core\Math::remainder`'s Euclidean answer is a different member of a different
    /// class and stays there.
    fn nvs_core_bigint_remainder(ctx, args: [2]) {
        let dividend = operand(args, 0, "remainder")?;
        let divisor = operand(args, 1, "remainder")?;
        if divisor.sign() == Sign::NoSign {
            return Err(refused("Core\\BigInt::remainder(): the divisor is zero".to_owned()));
        }
        let cost = quotient_ns(&dividend, &divisor);
        afford(ctx, cost, "Core\\BigInt::remainder()")?;
        room(PRODUCT_ROOM, &[&dividend, &divisor])?;
        if cost <= PIECE_NS {
            return built(&(dividend % divisor));
        }
        let pieces = Pieces::new(ctx, "Core\\BigInt::remainder()");
        let (_, rest) = pieces.quotient(dividend.magnitude(), divisor.magnitude())?;
        built(&BigInt::from_biguint(dividend.sign(), rest))
    }
}

nvs_runtime::nvs_helper! {
    /// `$n->raisedTo(uint $exponent): BigInt`, refused ahead of the work where the
    /// answer would be wider than [`MAX_BITS`] — see this module's
    /// § *Decision: one call may not explode*.
    ///
    /// The widest answer is [`MAX_BITS`], whose last squaring is about 4 ms,
    /// so the whole power is a few products of that size. A power estimated
    /// past one piece runs as [`power`]'s steps, with a deadline poll before
    /// each.
    fn nvs_core_bigint_raised_to(ctx, args: [2]) {
        let base = operand(args, 0, "raisedTo")?;
        let exponent = width(args, 1, "raisedTo")?;
        let bits = base.bits().saturating_mul(exponent);
        let exponent = u32::try_from(exponent).unwrap_or(u32::MAX);
        if bits > MAX_BITS {
            return Err(refused(format!(
                "Core\\BigInt::raisedTo(): the answer would be {bits} bits wide, past the \
                 {MAX_BITS} one call may produce"
            )));
        }
        // The last squaring is of two halves of the answer, and every step
        // before it together costs about as much again.
        let half = bits.div_ceil(16);
        if half <= NARROW_BYTES || 2.0 * mul_ns(half, half) <= PIECE_NS {
            return built(&base.pow(exponent));
        }
        let pieces = Pieces::new(ctx, "Core\\BigInt::raisedTo()");
        let magnitude = power(&pieces, base.magnitude(), exponent)?;
        let sign = if base.sign() == Sign::Minus && exponent % 2 == 1 {
            Sign::Minus
        } else {
            Sign::Plus
        };
        built(&BigInt::from_biguint(sign, magnitude))
    }
}

/// `base` to the power `exponent`, by squaring from the top bit of the
/// exponent down, as the library's `pow` does, with each product
/// [`Pieces::mul`]'s, so the deadline is polled before every step.
///
/// **What it spends:** the running power and one product, as the library's
/// own does.
///
/// # Errors
///
/// [`Pieces::poll`]'s `FATAL`.
fn power(pieces: &Pieces<'_>, base: &BigUint, exponent: u32) -> Result<BigUint, Fault> {
    if exponent == 0 {
        return Ok(BigUint::from(1_u32));
    }
    let mut value = base.clone();
    for bit in (0..exponent.ilog2()).rev() {
        value = pieces.mul(&value, &value)?;
        if (exponent >> bit) & 1 == 1 {
            value = pieces.mul(&value, base)?;
        }
    }
    Ok(value)
}

nvs_runtime::nvs_helper! {
    /// `$n->raisedToModulo(BigInt $exponent, BigInt $modulus): BigInt` — `bcpowmod`,
    /// computed by [`pow_mod`] so the whole power is never held.
    ///
    /// The answer is the least non-negative residue modulo `|$modulus|`, for
    /// every receiver and either sign of modulus: modular exponentiation is not
    /// `remainder`, and the residue is what every use of it wants. So
    /// `of(-3)->raisedToModulo(3, 7)` is `1`, where `raisedTo` then `remainder` gives `-6`.
    /// [`pow_mod`] takes magnitudes, so a negative receiver with an odd
    /// exponent gives the modulus minus the residue of its magnitude.
    ///
    /// The two refusals are thrown ahead of the call: a zero modulus has no
    /// residues, and a negative exponent would need the receiver's inverse.
    fn nvs_core_bigint_raised_to_modulo(ctx, args: [3]) {
        let base = operand(args, 0, "raisedToModulo")?;
        let exponent = operand(args, 1, "raisedToModulo")?;
        let modulus = operand(args, 2, "raisedToModulo")?;
        if modulus.sign() == Sign::NoSign {
            return Err(refused("Core\\BigInt::raisedToModulo(): the modulus is zero".to_owned()));
        }
        if exponent.sign() == Sign::Minus {
            return Err(refused(
                "Core\\BigInt::raisedToModulo(): the exponent is negative".to_owned(),
            ));
        }
        let cost = pow_mod_ns(modulus.magnitude(), exponent.magnitude());
        afford(ctx, cost, "Core\\BigInt::raisedToModulo()")?;
        room(PRODUCT_ROOM, &[&base])?;
        room(POW_MOD_ROOM, &[&modulus])?;
        let pieces = Pieces::new(ctx, "Core\\BigInt::raisedToModulo()");
        let residue = pow_mod(&pieces, base.magnitude(), exponent.magnitude(), modulus.magnitude())?;
        let residue = if base.sign() == Sign::Minus
            && exponent.magnitude().bit(0)
            && residue != BigUint::ZERO
        {
            modulus.magnitude() - residue
        } else {
            residue
        };
        built(&BigInt::from(residue))
    }
}

/// The modulus width below which [`pow_mod`] takes the library's `modpow`
/// whole. Over an odd modulus that is Montgomery multiplication in word
/// steps, which is quadratic but allocates nothing. Measured with a 256-bit
/// exponent, the two are equal at 9216 bits, and the step here is 1.15×
/// faster at 12288 bits, 1.7× at 32768 and 2.4× at 65536.
const MONTGOMERY_LEAF_BITS: u64 = 10_240;

/// `base` to the power `exponent`, modulo `modulus`, which is not zero.
/// An even or narrow modulus goes to the library. Above
/// [`MONTGOMERY_LEAF_BITS`] an odd one runs Montgomery multiplication with
/// the library's whole-number products, which are Karatsuba and Toom-3, so a
/// step costs three multiplications where the library's is quadratic. The
/// exponent is read in windows of four bits, as the library reads it.
/// `pow_mod_by_products_is_the_librarys_modpow` pins the result.
///
/// Every product and quotient here is [`Pieces`]'s, so the deadline is
/// polled before each step. The library's `modpow` is one call that polls
/// nothing, so a call to it estimated past one piece ([`pow_mod_ns`]) runs
/// as [`pow_mod_by_steps`] instead.
///
/// **What it spends:** sixteen powers of the base at the modulus's width,
/// and a product of twice that width per step, all freed before this
/// returns. The library's table is the same size.
///
/// # Errors
///
/// [`Pieces::poll`]'s `FATAL`.
fn pow_mod(
    pieces: &Pieces<'_>,
    base: &BigUint,
    exponent: &BigUint,
    modulus: &BigUint,
) -> Result<BigUint, Fault> {
    if !modulus.bit(0) || modulus.bits() <= MONTGOMERY_LEAF_BITS {
        if pow_mod_ns(modulus, exponent) <= pieces.piece {
            return Ok(base.modpow(exponent, modulus));
        }
        return pow_mod_by_steps(pieces, base, exponent, modulus);
    }
    // `r` is a power of two above the modulus, a whole number of words wide,
    // so reducing modulo `r` and dividing by it move whole words.
    let k = modulus.bits().div_ceil(64) * 64;
    let r = BigUint::from(1u32) << k;
    let mask = &r - 1u32;
    let n_prime = (&r - inverse_modulo_power_of_two(pieces, modulus, k)?) & &mask;
    // `t / r` modulo the modulus, for any `t` below the modulus times `r`.
    let reduce = |t: BigUint| -> Result<BigUint, Fault> {
        let m = pieces.mul(&(&t & &mask), &n_prime)? & &mask;
        let u = (t + pieces.mul(&m, modulus)?) >> k;
        Ok(if &u >= modulus { u - modulus } else { u })
    };
    let one = pieces.div_rem(&r, modulus)?.1;
    let x = pieces
        .div_rem(&(pieces.div_rem(base, modulus)?.1 << k), modulus)?
        .1;
    let mut powers = Vec::with_capacity(16);
    powers.push(one.clone());
    powers.push(x.clone());
    for i in 2..16 {
        let next = reduce(pieces.mul(&powers[i - 1], &x)?)?;
        powers.push(next);
    }
    let mut z = one;
    for window in (0..exponent.bits().div_ceil(4)).rev() {
        for _ in 0..4 {
            z = reduce(pieces.mul(&z, &z)?)?;
        }
        let digit = (0..4).rev().fold(0usize, |d, b| {
            (d << 1) | usize::from(exponent.bit(window * 4 + b))
        });
        if digit != 0 {
            z = reduce(pieces.mul(&z, &powers[digit])?)?;
        }
    }
    reduce(z)
}

/// The estimated CPU time of `modpow` by `exponent` modulo `modulus`, in
/// nanoseconds: three squares of the modulus per exponent bit.
fn pow_mod_ns(modulus: &BigUint, exponent: &BigUint) -> f64 {
    let width = width_bytes(modulus);
    #[expect(clippy::cast_precision_loss, reason = "an estimate of a bit count")]
    let steps = exponent.bits() as f64;
    3.0 * mul_ns(width, width) * steps
}

/// `base` to the power `exponent`, modulo `modulus`, as the library's own
/// `modpow` computes it for an even modulus: one bit of the exponent at a
/// time from the bottom, squaring the base and multiplying it into the
/// result where the bit is set, each product reduced by a quotient. Each
/// product and quotient is [`Pieces`]'s, so the deadline is polled before
/// every step.
///
/// An odd modulus up to [`MONTGOMERY_LEAF_BITS`] takes this path too when
/// the call is wider than one piece. The library's Montgomery steps are word
/// operations it does not expose, and this is the fastest of the ways to
/// split it that were measured. With an exponent as wide as the modulus it
/// takes 2.1 times the library's time at 1024 bits, 1.7 at 2048 and 1.5 at
/// 4096. Montgomery with whole products took 2.6, 2.2 and 1.5 times, and
/// splitting the exponent into calls to `modpow` does every squaring twice.
/// Over an even modulus it is the library's own algorithm, and took 1.03
/// to 1.3 times its time.
///
/// **What it spends:** the running result, the running square, and one
/// product of twice the modulus's width, as the library's does.
///
/// # Errors
///
/// [`Pieces::poll`]'s `FATAL`.
fn pow_mod_by_steps(
    pieces: &Pieces<'_>,
    base: &BigUint,
    exponent: &BigUint,
    modulus: &BigUint,
) -> Result<BigUint, Fault> {
    let bits = exponent.bits();
    let mut square = pieces.div_rem(base, modulus)?.1;
    let mut result = pieces.div_rem(&BigUint::from(1_u32), modulus)?.1;
    for bit in 0..bits {
        if exponent.bit(bit) {
            result = pieces.div_rem(&pieces.mul(&result, &square)?, modulus)?.1;
        }
        if bit + 1 < bits {
            square = pieces.div_rem(&pieces.mul(&square, &square)?, modulus)?.1;
        }
    }
    Ok(result)
}

/// The inverse of the odd `n` modulo `2^k`, by Newton's iteration, which
/// doubles the bits that are right at each step: `x · (2 − n·x)`. The widths
/// double, so the total is a few multiplications at `k` bits.
///
/// # Errors
///
/// [`Pieces::poll`]'s `FATAL`.
fn inverse_modulo_power_of_two(pieces: &Pieces<'_>, n: &BigUint, k: u64) -> Result<BigUint, Fault> {
    let mut x = BigUint::from(1u32);
    let mut bits = 1u64;
    while bits < k {
        bits = (2 * bits).min(k);
        let power = BigUint::from(1u32) << bits;
        let mask = &power - 1u32;
        let t = pieces.mul(n, &x)? & &mask;
        let correction = (power + 2u32 - t) & &mask;
        x = pieces.mul(&x, &correction)? & &mask;
    }
    Ok(x)
}

nvs_runtime::nvs_helper! {
    /// `$n->sqrt(): BigInt`, the floor — `sqrt` panics below zero, so the
    /// refusal is written ahead of it.
    fn nvs_core_bigint_sqrt(ctx, args: [1]) {
        let value = operand(args, 0, "sqrt")?;
        if value.sign() == Sign::Minus {
            return Err(refused(
                "Core\\BigInt::sqrt(): a negative value has no integer square root".to_owned(),
            ));
        }
        let width = width_bytes(value.magnitude());
        afford(ctx, 2.5 * mul_ns(width, width), "Core\\BigInt::sqrt()")?;
        room(GCD_ROOM, &[&value])?;
        let pieces = Pieces::new(ctx, "Core\\BigInt::sqrt()");
        built(&BigInt::from(root(&pieces, value.magnitude())?))
    }
}

/// The width below which [`root`] takes the library's `sqrt` whole.
const ROOT_LEAF_BITS: u64 = 4096;

/// `⌊√value⌋`, by halving. The library's `sqrt` runs Newton's iteration at
/// full width from a float estimate, so it divides at full width about
/// `log n` times. Here the root of the top half of the bits, shifted back
/// and plus one, is a start above the root with half its bits right. Integer
/// Newton from above only falls, and stops at the floor, and from that start
/// it takes a few steps. The widths halve, so the total is a few full-width
/// divisions, and `sqrt_by_halves_is_the_librarys_root` pins the result.
/// Each quotient is [`Pieces::div_rem`]'s, so the deadline is polled before
/// every Newton step and between the pieces of a wide one.
///
/// **What it spends:** one start and one quotient at each width, freed as
/// the next width is reached.
///
/// # Errors
///
/// [`Pieces::poll`]'s `FATAL`.
fn root(pieces: &Pieces<'_>, value: &BigUint) -> Result<BigUint, Fault> {
    let bits = value.bits();
    if bits <= ROOT_LEAF_BITS {
        return Ok(value.sqrt());
    }
    let k = bits / 4;
    let mut x = (root(pieces, &(value >> (2 * k)))? + 1u32) << k;
    loop {
        let y = (&x + pieces.div_rem(value, &x)?.0) >> 1u32;
        if y >= x {
            return Ok(x);
        }
        x = y;
    }
}

/// The width below which [`gcd`] takes the library's gcd whole. That is
/// Stein's algorithm, which shifts and subtracts the whole operand once per
/// bit, so it is quadratic, but its steps are word operations with no
/// allocation. Measured on two scrambled operands of one width, it is 3×
/// faster at 4096 bits, the two are equal at this width, and halving is 6×
/// faster at 524288 bits. One leaf call takes about 5 ms at this width, as
/// long as one piece of a product ([`PIECE_NS`]) takes.
const GCD_LEAF_BITS: u64 = 32_768;

/// The width below which [`hgcd`] reduces by single division steps rather
/// than by halves. Measured over leaves from 32 to 2048 bits, 96 and 128
/// were fastest at every width, and 256 cost half again as much.
const HGCD_LEAF_BITS: u64 = 128;

/// The greatest common divisor of `a` and `b`, by halves. Each round reduces
/// the pair with [`hgcd`] to about half its width and then takes one division
/// step, so a round costs a multiplication's times `log n` and the widths
/// halve. The total is a multiplication's cost times `log n`, where the
/// library's gcd is quadratic. `gcd_by_halves_is_the_librarys_gcd` pins the
/// result.
///
/// Every product and quotient here is [`Pieces`]'s, and every call of
/// [`hgcd`] polls the deadline, so no stretch between two polls is wider
/// than one piece or one leaf. A pair no wider than the leaf polls nothing.
///
/// **What it spends:** the pair and the matrices of one round, about four
/// times the operands' width, all freed before this returns.
///
/// # Errors
///
/// [`Pieces::poll`]'s `FATAL`.
fn gcd(pieces: &Pieces<'_>, a: &BigUint, b: &BigUint) -> Result<BigUint, Fault> {
    let (mut a, mut b) = (a.clone(), b.clone());
    loop {
        if a < b {
            std::mem::swap(&mut a, &mut b);
        }
        if b == BigUint::ZERO {
            return Ok(a);
        }
        if a.bits() <= GCD_LEAF_BITS {
            return Ok(a.gcd(&b));
        }
        let (_, high, low) = hgcd(pieces, a, b)?;
        let rest = pieces.div_rem(&high, &low)?.1;
        a = low;
        b = rest;
    }
}

/// A product of reduction steps, `[m00, m01, m10, m11]`, such that the pair
/// before the steps is this matrix times the pair after them. Each step
/// subtracts a multiple of one value from the other, so the determinant is
/// always 1 and every entry is non-negative.
struct Steps([BigUint; 4]);

impl Steps {
    fn identity() -> Self {
        Steps([
            BigUint::from(1u32),
            BigUint::ZERO,
            BigUint::ZERO,
            BigUint::from(1u32),
        ])
    }

    fn is_identity(&self) -> bool {
        self.0[1] == BigUint::ZERO && self.0[2] == BigUint::ZERO
    }

    /// These steps and then `next`'s: the product `self * next`.
    ///
    /// # Errors
    ///
    /// [`Pieces::poll`]'s `FATAL`.
    fn then(&self, pieces: &Pieces<'_>, next: &Steps) -> Result<Steps, Fault> {
        let [a, b, c, d] = &self.0;
        let [e, f, g, h] = &next.0;
        Ok(Steps([
            pieces.mul(a, e)? + pieces.mul(b, g)?,
            pieces.mul(a, f)? + pieces.mul(b, h)?,
            pieces.mul(c, e)? + pieces.mul(d, g)?,
            pieces.mul(c, f)? + pieces.mul(d, h)?,
        ]))
    }

    /// The pair these steps reduce `(a, b)` to: the inverse matrix times
    /// `(a, b)`. [`None`] where either value would be negative, which
    /// [`hgcd`]'s split points rule out.
    ///
    /// # Errors
    ///
    /// [`Pieces::poll`]'s `FATAL`.
    fn reduce(
        &self,
        pieces: &Pieces<'_>,
        a: &BigUint,
        b: &BigUint,
    ) -> Result<Option<(BigUint, BigUint)>, Fault> {
        let [m00, m01, m10, m11] = &self.0;
        let (high, high_less) = (pieces.mul(m11, a)?, pieces.mul(m01, b)?);
        let (low, low_less) = (pieces.mul(m00, b)?, pieces.mul(m10, a)?);
        if high < high_less || low < low_less {
            return Ok(None);
        }
        Ok(Some((high - high_less, low - low_less)))
    }
}

/// One reduction step on `(a, b)`, recorded in `steps`: the larger value
/// loses the largest multiple of the smaller that leaves it above `floor`.
/// `false` where the two differ by `floor` or less, so no step is possible.
/// Both values are above `floor` before and after.
///
/// It polls the deadline once. A pair wider than [`Pieces::narrow`] takes
/// its quotient and products in pieces. A narrower pair takes them from the
/// library directly, since most steps are a few words wide and the width
/// checks would cost more than the step.
///
/// # Errors
///
/// [`Pieces::poll`]'s `FATAL`.
fn step(
    pieces: &Pieces<'_>,
    a: &mut BigUint,
    b: &mut BigUint,
    steps: &mut Steps,
    floor: &BigUint,
) -> Result<bool, Fault> {
    pieces.poll()?;
    let wide = width_bytes(a).max(width_bytes(b)) > pieces.narrow;
    let quotient = |u: &BigUint, d: &BigUint| -> Result<BigUint, Fault> {
        Ok(if wide {
            pieces.quotient(u, d)?.0
        } else {
            u / d
        })
    };
    let product = |x: &BigUint, y: &BigUint| -> Result<BigUint, Fault> {
        if wide {
            pieces.product(x, y)
        } else {
            Ok(x * y)
        }
    };
    let [m00, m01, m10, m11] = &mut steps.0;
    if *a > *b {
        if &*a - &*b <= *floor {
            return Ok(false);
        }
        let q = quotient(&(&*a - floor - 1u32), b)?;
        *a -= product(&q, b)?;
        *m01 += product(&q, m00)?;
        *m11 += product(&q, m10)?;
    } else {
        if &*b - &*a <= *floor {
            return Ok(false);
        }
        let q = quotient(&(&*b - floor - 1u32), a)?;
        *b -= product(&q, a)?;
        *m00 += product(&q, m01)?;
        *m10 += product(&q, m11)?;
    }
    Ok(true)
}

/// The half-gcd of Möller's "On Schönhage's algorithm and subquadratic
/// integer gcd computation": the steps that reduce `(a, b)` while both stay
/// above `2^s`, with `s` one more than half the wider operand's width, and
/// the reduced pair. A pair at or below `2^s` is returned as it is.
///
/// The steps are found on the top half of the bits twice. The first call
/// reads the top half and brings the pair from `n` to about `3n/4` bits.
/// Single steps finish that where the top half had no step to give, as when
/// one value is already much narrower, so the second call never reads more
/// than half the width. The second call reads the top of what is left and brings it to about
/// `n/2`. Each split point leaves the top half's matrix entries smaller than
/// its reduced values, so applying the matrix to the whole pair gives
/// non-negative values that are still above `2^s`. A few single steps finish
/// the reduction. The two calls are on half the width and the rest is a few
/// multiplications, so the cost is a multiplication's times `log n`.
///
/// # Errors
///
/// [`Pieces::poll`]'s `FATAL`, polled on every call.
fn hgcd(pieces: &Pieces<'_>, a: BigUint, b: BigUint) -> Result<(Steps, BigUint, BigUint), Fault> {
    pieces.poll()?;
    let n = a.bits().max(b.bits());
    let s = n / 2 + 1;
    let floor = BigUint::from(1u32) << s;
    let mut steps = Steps::identity();
    if a <= floor || b <= floor {
        return Ok((steps, a, b));
    }
    let (mut a, mut b) = (a, b);
    if n <= HGCD_LEAF_BITS {
        while step(pieces, &mut a, &mut b, &mut steps, &floor)? {}
        return Ok((steps, a, b));
    }
    let p = n / 2;
    let (top, _, _) = hgcd(pieces, &a >> p, &b >> p)?;
    if !top.is_identity()
        && let Some((high, low)) = top.reduce(pieces, &a, &b)?
    {
        (a, b, steps) = (high, low, top);
    }
    let three_quarters = 3 * n / 4 + 1;
    let mut n = a.bits().max(b.bits());
    while n > three_quarters {
        if !step(pieces, &mut a, &mut b, &mut steps, &floor)? {
            return Ok((steps, a, b));
        }
        n = a.bits().max(b.bits());
    }
    if n > s + 2 {
        let p = 2 * s + 1 - n;
        let (top, _, _) = hgcd(pieces, &a >> p, &b >> p)?;
        if !top.is_identity()
            && let Some((high, low)) = top.reduce(pieces, &a, &b)?
        {
            (a, b, steps) = (high, low, steps.then(pieces, &top)?);
        }
    }
    while step(pieces, &mut a, &mut b, &mut steps, &floor)? {}
    Ok((steps, a, b))
}

nvs_runtime::nvs_helper! {
    /// `$n->gcd(BigInt $other): BigInt`, never negative, by [`gcd`].
    fn nvs_core_bigint_gcd(ctx, args: [2]) {
        let left = operand(args, 0, "gcd")?;
        let right = operand(args, 1, "gcd")?;
        let cost = mul_ns(width_bytes(left.magnitude()), width_bytes(right.magnitude()));
        afford(ctx, 1.3 * cost, "Core\\BigInt::gcd()")?;
        room(GCD_ROOM, &[&left, &right])?;
        let pieces = Pieces::new(ctx, "Core\\BigInt::gcd()");
        built(&BigInt::from(gcd(&pieces, left.magnitude(), right.magnitude())?))
    }
}

nvs_runtime::nvs_helper! {
    /// `$n->lcm(BigInt $other): BigInt`, never negative: the first operand
    /// divided by [`gcd`], times the second.
    ///
    /// A zero operand answers zero here rather than reaching the quotient,
    /// which would be a division by zero when both are.
    fn nvs_core_bigint_lcm(ctx, args: [2]) {
        let left = operand(args, 0, "lcm")?;
        let right = operand(args, 1, "lcm")?;
        let cost = mul_ns(width_bytes(left.magnitude()), width_bytes(right.magnitude()));
        afford(ctx, 2.5 * cost, "Core\\BigInt::lcm()")?;
        room(GCD_ROOM, &[&left, &right])?;
        if left.sign() == Sign::NoSign || right.sign() == Sign::NoSign {
            return built(&BigInt::from(0));
        }
        let (left, right) = (left.magnitude(), right.magnitude());
        let pieces = Pieces::new(ctx, "Core\\BigInt::lcm()");
        let divisor = gcd(&pieces, left, right)?;
        if 2.5 * cost <= PIECE_NS {
            return built(&BigInt::from(left / divisor * right));
        }
        let (part, _) = pieces.div_rem(left, &divisor)?;
        built(&BigInt::from(pieces.mul(&part, right)?))
    }
}

nvs_runtime::nvs_helper! {
    /// `$n->negated(): BigInt`.
    fn nvs_core_bigint_negated(_ctx, args: [1]) {
        let sign = sign_of(args, 0, "negated")?;
        resigned(args, -sign, "negated")
    }
}

nvs_runtime::nvs_helper! {
    /// `$n->abs(): BigInt` — total, unlike `abs` on `int`, whose most negative
    /// value has no positive twin.
    fn nvs_core_bigint_abs(_ctx, args: [1]) {
        let sign = sign_of(args, 0, "abs")?;
        resigned(args, sign.abs(), "abs")
    }
}

nvs_runtime::nvs_helper! {
    /// `$n->shiftedLeft(uint $bits): BigInt`, refused ahead of the work at
    /// [`MAX_BITS`] for `raisedTo`'s reason.
    fn nvs_core_bigint_shifted_left(_ctx, args: [2]) {
        let value = operand(args, 0, "shiftedLeft")?;
        let bits = width(args, 1, "shiftedLeft")?;
        let wide = value.bits().saturating_add(bits);
        if wide > MAX_BITS {
            return Err(refused(format!(
                "Core\\BigInt::shiftedLeft(): the answer would be {wide} bits wide, past the \
                 {MAX_BITS} one call may produce"
            )));
        }
        built(&(value << bits))
    }
}

nvs_runtime::nvs_helper! {
    /// `$n->shiftedRight(uint $bits): BigInt`, arithmetic — a negative value shifted
    /// past its own width answers `-1` rather than `0`, which is what rounding
    /// toward negative infinity means here.
    fn nvs_core_bigint_shifted_right(_ctx, args: [2]) {
        let value = operand(args, 0, "shiftedRight")?;
        let bits = width(args, 1, "shiftedRight")?;
        room(SUM_ROOM, &[&value])?;
        built(&(value >> bits))
    }
}

// ============================================================================
// Reading a value back out
// ============================================================================

nvs_runtime::nvs_helper! {
    /// `$n->sign(): int`, read from the sign slot alone — the receiver's
    /// magnitude is never materialized for a question the sign already
    /// answers, which is a copy of every byte of it per call.
    fn nvs_core_bigint_sign(_ctx, args: [1]) {
        Ok(Value::int(sign_of(args, 0, "sign")?.signum()))
    }
}

nvs_runtime::nvs_helper! {
    /// `$n->compareTo(BigInt $other): int` — `Comparable`'s member
    /// (`rule:classes/comparable`), which is also what `<=>` and
    /// `Core\Arr::sort` reach through this class's descriptor.
    fn nvs_core_bigint_compare_to(_ctx, args: [2]) {
        let left = magnitude_slot(args, 0, "compareTo")?;
        let right = magnitude_slot(args, 1, "compareTo")?;
        let left = Stored::of(sign_of(args, 0, "compareTo")?, stored_bytes(&left, "compareTo")?);
        let right = Stored::of(sign_of(args, 1, "compareTo")?, stored_bytes(&right, "compareTo")?);
        Ok(ordering(left.cmp(&right)))
    }
}

/// `value` as the refusal of a conversion names it: its digits, or its width
/// where it is far outside every scalar. The digits of a wide number take time
/// and memory that a refusal must not spend, and no poll stops their writing.
fn shown(value: &BigInt) -> String {
    const SHOWN_BITS: u64 = 256;
    let bits = value.bits();
    if bits <= SHOWN_BITS {
        value.to_string()
    } else {
        format!("a number of {bits} bits")
    }
}

nvs_runtime::nvs_helper! {
    /// `$n->toInt(): int`, exactly or not at all.
    fn nvs_core_bigint_to_int(_ctx, args: [1]) {
        let value = operand(args, 0, "toInt")?;
        i64::try_from(&value)
            .map(Value::int)
            .map_err(|_| {
                refused(format!("Core\\BigInt::toInt(): {} is outside the `int` range", shown(&value)))
            })
    }
}

nvs_runtime::nvs_helper! {
    /// `$n->toUint(): uint`, exactly or not at all — every negative value is
    /// outside the range, which is the half `toInt` accepts and this does not.
    fn nvs_core_bigint_to_uint(_ctx, args: [1]) {
        let value = operand(args, 0, "toUint")?;
        u64::try_from(&value)
            .map(Value::uint)
            .map_err(|_| {
                refused(format!("Core\\BigInt::toUint(): {} is outside the `uint` range", shown(&value)))
            })
    }
}

nvs_runtime::nvs_helper! {
    /// `$n->toDecimal(): decimal` at scale zero — exact up to the scalar's
    /// 96-bit mantissa, and refused above it rather than rounded, since a
    /// `decimal` is the exact scalar (`rule:types/decimal`).
    fn nvs_core_bigint_to_decimal(_ctx, args: [1]) {
        let value = operand(args, 0, "toDecimal")?;
        let outside = || {
            refused(format!(
                "Core\\BigInt::toDecimal(): {} is wider than a `decimal` holds",
                shown(&value)
            ))
        };
        let magnitude = u128::try_from(value.magnitude()).map_err(|_| outside())?;
        Decimal::new(value.sign() == Sign::Minus, magnitude, 0)
            .map(Value::decimal)
            .ok_or_else(outside)
    }
}

nvs_runtime::nvs_helper! {
    /// `$n->toString(): string` in radix 10 — `Stringable`'s member
    /// (`rule:classes/stringable`), which is what `echo` reaches through this
    /// class's descriptor.
    fn nvs_core_bigint_to_string(ctx, args: [1]) {
        let value = operand(args, 0, "toString")?;
        let width = width_bytes(value.magnitude());
        let cost = 2.4 * mul_ns(width, width);
        afford(ctx, cost, "Core\\BigInt::toString()")?;
        written(&Pieces::new(ctx, "Core\\BigInt::toString()"), &value, 10, cost)
    }
}

/// `value` in `radix`, with a `-` in front where it is negative: by the library
/// where `cost`, the estimate of the conversion, fits one piece, and by
/// [`Pieces::text`] above it.
///
/// The memory limit is asked before the first digit is written, because the
/// digits in radix 2 are eight times as wide as the number. The answer is
/// joined from the sign and the digits, and that copy asks for itself.
///
/// # Errors
///
/// [`Pieces::poll`]'s `FATAL`, and [`nvs_runtime::affordable`]'s.
fn written(pieces: &Pieces<'_>, value: &BigInt, radix: u32, cost: f64) -> Result<Value, Fault> {
    let magnitude = value.magnitude();
    if !radix.is_power_of_two() {
        room(TEXT_ROOM, &[value])?;
    }
    nvs_runtime::affordable(Some(digits_of(magnitude, radix)), NAME)?;
    let digits = if cost <= pieces.piece {
        magnitude.to_str_radix(radix)
    } else {
        pieces.text(magnitude, radix)?
    };
    let sign: &[u8] = if value.sign() == Sign::Minus {
        b"-"
    } else {
        b""
    };
    #[expect(
        clippy::disallowed_methods,
        reason = "the sign and the digits are ASCII"
    )]
    Ok(Value::str(NvsStr::from_pieces(&[sign, digits.as_bytes()])))
}

nvs_runtime::nvs_helper! {
    /// `$n->format({ radix?: uint }): string` — `toString` in any base `parse`
    /// reads back.
    fn nvs_core_bigint_format(ctx, args: [2]) {
        let value = operand(args, 0, "format")?;
        let radix = radix(&args[1], "format")?;
        // The library writes a radix that is a power of two with shifts, in linear time.
        let cost = if radix.is_power_of_two() {
            0.0
        } else {
            let width = width_bytes(value.magnitude());
            2.4 * mul_ns(width, width)
        };
        afford(ctx, cost, "Core\\BigInt::format()")?;
        written(&Pieces::new(ctx, "Core\\BigInt::format()"), &value, radix, cost)
    }
}

#[cfg(test)]
mod tests {
    use nvs_runtime::Ctx;

    use super::*;

    /// Calls `helper` the way [`nvs_runtime::call`] does, then releases every
    /// argument.
    ///
    /// A helper borrows its arguments, and every argument a test here passes is
    /// built for that one call, so the call's end is where its references go.
    fn call(helper: nvs_runtime::Helper, ctx: &mut Ctx, args: &[Value]) -> Result<Value, i32> {
        let answer = nvs_runtime::call(helper, ctx, args);
        for &argument in args {
            released(argument);
        }
        answer
    }

    /// Releases a reference this test frame owns.
    fn released(value: Value) {
        #[expect(
            unsafe_code,
            reason = "a test frame owns exactly the reference it built or was answered with"
        )]
        drop(unsafe { nvs_runtime::OwnedValue::from_raw(value) });
    }

    /// A number that no scalar can have is refused by its width, because writing its digits
    /// takes time that nothing stops. The copy of an operand asks the memory limit.
    // covers: Core\BigInt::toInt, Core\BigInt::toUint, Core\BigInt::toDecimal
    #[test]
    #[cfg_attr(miri, ignore = "it reads many megabytes")]
    fn a_refused_conversion_of_a_wide_number_writes_no_digits() {
        let members = [
            nvs_core_bigint_to_int::HELPER,
            nvs_core_bigint_to_uint::HELPER,
            nvs_core_bigint_to_decimal::HELPER,
        ];
        let wide = |bytes: usize| {
            built(&BigInt::from_bytes_le(Sign::Plus, &vec![0xff; bytes])).expect("it is built")
        };
        for helper in members {
            let mut ctx = Ctx::buffered();
            assert_eq!(
                call(helper, &mut ctx, &[wide(8 << 10)]).map(released),
                Err(nvs_runtime::THROWN)
            );
            let said = ctx.take_pending().expect("a refusal has a message");
            assert!(said.len() < 256, "{} bytes of message", said.len());
            assert!(said.contains("65536 bits"), "{said}");
        }
        let held = wide(6 << 20);
        for helper in members {
            let most = crate::tests::limit::most_past_the_limit(helper, &[held]);
            assert!(most < 256 << 10, "{most} bytes past the limit");
        }
        released(held);
    }

    /// One kilobyte, for the widths of the tests of the memory limit.
    const KB: usize = 1 << 10;

    /// A number of `bytes` octets, each of them `octet`.
    fn wide(sign: Sign, bytes: usize, octet: u8) -> Value {
        built(&BigInt::from_bytes_le(sign, &vec![octet; bytes])).expect("it is built")
    }

    /// A number of `bytes` octets with every bit set.
    fn ones(bytes: usize) -> Value {
        wide(Sign::Plus, bytes, 0xff)
    }

    /// [`ones`], negative.
    fn minus_ones(bytes: usize) -> Value {
        wide(Sign::Minus, bytes, 0xff)
    }

    /// A number of `bytes` octets that shares no pattern with [`ones`].
    fn other(bytes: usize) -> Value {
        wide(Sign::Plus, bytes, 0xa7)
    }

    /// Asserts that no call goes past the memory limit of its request, and that each of them
    /// returns under a limit it fits in.
    fn assert_stops_at_the_limit(calls: Vec<(&str, nvs_runtime::Helper, Vec<Value>)>) {
        let mut past = Vec::new();
        for (name, helper, args) in calls {
            let most = crate::tests::limit::most_past_the_limit(helper, &args);
            if most >= 256 * KB {
                past.push((name, most));
            }
            let mut ctx = Ctx::buffered();
            ctx.set_memory_limit(256 * KB * KB);
            released(call(helper, &mut ctx, &args).expect(name));
        }
        assert_eq!(past, []);
    }

    /// A sum and a shift ask the memory limit before the answer is made.
    // covers: Core\BigInt::plus, Core\BigInt::minus, Core\BigInt::shiftedRight
    #[test]
    #[cfg_attr(miri, ignore = "it reads many megabytes")]
    fn sums_and_shifts_stop_at_the_memory_limit() {
        assert_stops_at_the_limit(vec![
            (
                "plus",
                nvs_core_bigint_plus::HELPER,
                vec![ones(3 * KB * KB), ones(3 * KB * KB)],
            ),
            (
                "plus one",
                nvs_core_bigint_plus::HELPER,
                vec![ones(5 * KB * KB), of(1)],
            ),
            (
                "minus",
                nvs_core_bigint_minus::HELPER,
                vec![ones(3 * KB * KB), minus_ones(3 * KB * KB)],
            ),
            (
                "one minus",
                nvs_core_bigint_minus::HELPER,
                vec![of(1), ones(5 * KB * KB)],
            ),
            (
                "shiftedRight",
                nvs_core_bigint_shifted_right::HELPER,
                vec![minus_ones(5 * KB * KB), Value::uint(1)],
            ),
        ]);
    }

    /// A product asks the memory limit for its answer and for its working memory.
    // covers: Core\BigInt::multipliedBy, Core\BigInt::raisedToModulo
    #[test]
    #[cfg_attr(miri, ignore = "it reads many megabytes")]
    fn products_stop_at_the_memory_limit() {
        assert_stops_at_the_limit(vec![
            (
                "product by 3",
                nvs_core_bigint_multiplied_by::HELPER,
                vec![ones(5 * KB * KB), of(3)],
            ),
            (
                "product by 4 KB",
                nvs_core_bigint_multiplied_by::HELPER,
                vec![ones(2 * KB * KB), ones(4 * KB)],
            ),
            (
                "product by a third",
                nvs_core_bigint_multiplied_by::HELPER,
                vec![ones(600 * KB), other(200 * KB)],
            ),
            (
                "square",
                nvs_core_bigint_multiplied_by::HELPER,
                vec![ones(400 * KB), other(400 * KB)],
            ),
            (
                "modulo of a wide base",
                nvs_core_bigint_raised_to_modulo::HELPER,
                vec![ones(5 * KB * KB), of(3), of(1_000_003)],
            ),
            (
                "modulo",
                nvs_core_bigint_raised_to_modulo::HELPER,
                vec![other(100 * KB), of(3), ones(100 * KB)],
            ),
            (
                "modulo an even number",
                nvs_core_bigint_raised_to_modulo::HELPER,
                vec![other(200 * KB), of(3), wide(Sign::Plus, 200 * KB, 0xfe)],
            ),
        ]);
    }

    /// A quotient asks the memory limit for its answer and for its working memory.
    // covers: Core\BigInt::dividedBy, Core\BigInt::remainder
    #[test]
    #[cfg_attr(miri, ignore = "it reads many megabytes")]
    fn quotients_stop_at_the_memory_limit() {
        assert_stops_at_the_limit(vec![
            (
                "quotient by 3",
                nvs_core_bigint_divided_by::HELPER,
                vec![ones(5 * KB * KB), of(3)],
            ),
            (
                "quotient by 4 KB",
                nvs_core_bigint_divided_by::HELPER,
                vec![ones(2 * KB * KB), other(4 * KB)],
            ),
            (
                "quotient by half",
                nvs_core_bigint_divided_by::HELPER,
                vec![ones(400 * KB), other(200 * KB)],
            ),
            (
                "quotient by less than half",
                nvs_core_bigint_divided_by::HELPER,
                vec![ones(500 * KB), other(220 * KB)],
            ),
            (
                "quotient by wide",
                nvs_core_bigint_divided_by::HELPER,
                vec![ones(500 * KB), other(400 * KB)],
            ),
            (
                "remainder of 3",
                nvs_core_bigint_remainder::HELPER,
                vec![ones(5 * KB * KB), of(3)],
            ),
            (
                "remainder of less than half",
                nvs_core_bigint_remainder::HELPER,
                vec![ones(500 * KB), other(220 * KB)],
            ),
            (
                "remainder of wider",
                nvs_core_bigint_remainder::HELPER,
                vec![ones(3 * KB * KB), other(4 * KB * KB)],
            ),
        ]);
    }

    /// A common divisor and a root ask the memory limit for their working memory.
    // covers: Core\BigInt::gcd, Core\BigInt::lcm, Core\BigInt::sqrt
    #[test]
    #[cfg_attr(miri, ignore = "it reads many megabytes")]
    fn divisors_and_roots_stop_at_the_memory_limit() {
        assert_stops_at_the_limit(vec![
            (
                "gcd with 3",
                nvs_core_bigint_gcd::HELPER,
                vec![ones(5 * KB * KB), of(3)],
            ),
            (
                "gcd",
                nvs_core_bigint_gcd::HELPER,
                vec![ones(256 * KB), other(256 * KB)],
            ),
            (
                "lcm with 7",
                nvs_core_bigint_lcm::HELPER,
                vec![ones(5 * KB * KB), of(7)],
            ),
            (
                "lcm",
                nvs_core_bigint_lcm::HELPER,
                vec![ones(256 * KB), other(256 * KB)],
            ),
            ("sqrt", nvs_core_bigint_sqrt::HELPER, vec![ones(500 * KB)]),
        ]);
    }

    /// Digits are written and read only where the memory limit has room for them.
    // covers: Core\BigInt::toString, Core\BigInt::format, Core\BigInt::parse
    #[test]
    #[cfg_attr(miri, ignore = "it reads many megabytes")]
    fn digits_stop_at_the_memory_limit() {
        assert_stops_at_the_limit(vec![
            (
                "toString",
                nvs_core_bigint_to_string::HELPER,
                vec![minus_ones(200 * KB)],
            ),
            (
                "format 7",
                nvs_core_bigint_format::HELPER,
                vec![minus_ones(200 * KB), Value::uint(7)],
            ),
            (
                "format 36",
                nvs_core_bigint_format::HELPER,
                vec![other(200 * KB), Value::uint(36)],
            ),
            (
                "format 2",
                nvs_core_bigint_format::HELPER,
                vec![ones(KB * KB), Value::uint(2)],
            ),
            (
                "format -2",
                nvs_core_bigint_format::HELPER,
                vec![minus_ones(KB * KB), Value::uint(2)],
            ),
            (
                "format -8",
                nvs_core_bigint_format::HELPER,
                vec![minus_ones(2 * KB * KB), Value::uint(8)],
            ),
            (
                "format -32",
                nvs_core_bigint_format::HELPER,
                vec![minus_ones(4 * KB * KB), Value::uint(32)],
            ),
            (
                "parse 2",
                nvs_core_bigint_parse::HELPER,
                vec![text(&"1".repeat(8 * KB * KB)), Value::uint(2)],
            ),
            (
                "parse 32",
                nvs_core_bigint_parse::HELPER,
                vec![text(&"v".repeat(8 * KB * KB)), Value::uint(32)],
            ),
            (
                "parse 10",
                nvs_core_bigint_parse::HELPER,
                vec![text(&"9".repeat(400 * KB)), Value::uint(10)],
            ),
            (
                "parse 3",
                nvs_core_bigint_parse::HELPER,
                vec![text(&"2".repeat(400 * KB)), Value::uint(3)],
            ),
        ]);
    }

    /// The order read off the stored octets is the order of the numbers, for
    /// each pair of signs and widths, a zero with a stray sign and a magnitude
    /// with high zero octets included.
    #[test]
    fn the_stored_order_is_the_numbers_order() {
        let values: Vec<BigInt> = [
            "0",
            "1",
            "-1",
            "255",
            "256",
            "-255",
            "-256",
            "65535",
            "-65536",
            "18446744073709551616",
            "-18446744073709551616",
            "340282366920938463463374607431768211455",
        ]
        .iter()
        .map(|text| text.parse().expect("a test literal is an integer"))
        .collect();
        let stored = |value: &BigInt| {
            let (sign, magnitude) = value.to_bytes_le();
            let sign = match sign {
                Sign::Minus => -1,
                Sign::NoSign => 0,
                Sign::Plus => 1,
            };
            (sign, magnitude)
        };
        for left in &values {
            for right in &values {
                let (left_sign, left_bytes) = stored(left);
                let (right_sign, right_bytes) = stored(right);
                assert_eq!(
                    Stored::of(left_sign, &left_bytes).cmp(&Stored::of(right_sign, &right_bytes)),
                    left.cmp(right),
                    "{left} against {right}"
                );
            }
        }
        let padded = [5u8, 0, 0];
        assert_eq!(
            Stored::of(1, &padded).cmp(&Stored::of(1, &[5])),
            std::cmp::Ordering::Equal
        );
        assert_eq!(
            Stored::of(-1, &[0]).cmp(&Stored::of(1, &[0])),
            std::cmp::Ordering::Equal
        );
    }

    /// One instance holding `value`, built exactly as every member's answer is.
    ///
    /// Each one is handed to a single [`call`], which releases it once the
    /// helper returns.
    fn of(value: i64) -> Value {
        built(&BigInt::from(value)).expect("a one-word magnitude is affordable")
    }

    /// One `string` argument, built for a single [`call`] the way [`of`] is.
    fn text(source: &str) -> Value {
        Value::text(source)
    }

    /// The magnitude a member answered with, read back out of its two slots.
    /// The answer is released once it is read.
    fn read(answer: Value) -> BigInt {
        let magnitude =
            operand(&[answer], 0, "toString").expect("a member answers with its own class");
        released(answer);
        magnitude
    }

    /// The [`Pieces`] every member makes, under `ctx`'s deadline.
    fn whole(ctx: &Ctx) -> Pieces<'_> {
        Pieces::new(ctx, MUL)
    }

    /// [`Pieces`] of 1 µs, so even small numbers split several levels deep.
    fn tiny(ctx: &Ctx) -> Pieces<'_> {
        Pieces {
            ctx,
            member: MUL,
            piece: 1_000.0,
            narrow: 0,
        }
    }

    /// The narrowest width in bytes whose estimate `cost` is past `piece`
    /// nanoseconds. `cost` grows with the width, so a bisection finds it.
    fn first_width_past(piece: f64, cost: impl Fn(u64) -> f64) -> u64 {
        let (mut fits, mut past) = (0_u64, 1_u64 << 40);
        while past - fits > 1 {
            let middle = fits + (past - fits) / 2;
            if cost(middle) > piece {
                past = middle;
            } else {
                fits = middle;
            }
        }
        past
    }

    /// `of` widens every `int` exactly, counted over a sweep rather than read
    /// off a line, so a member that lost the top word of a value still prints
    /// plausibly on the small rows everybody checks first. The two ends of the
    /// range are in the sweep and the floor is named again afterwards: it is the
    /// value whose magnitude no `int` can hold, and the one a conversion written
    /// around the positive half loses.
    // covers: Core\BigInt::of
    #[test]
    fn of_widens_every_int_exactly_including_both_bounds() {
        const SWEEP: [i64; 9] = [
            i64::MIN,
            i64::MIN + 1,
            -4_500,
            -1,
            0,
            1,
            4_500,
            i64::MAX - 1,
            i64::MAX,
        ];

        let mut ctx = Ctx::buffered();
        let mut exact = 0usize;
        for value in SWEEP {
            let widened = read(
                call(nvs_core_bigint_of::HELPER, &mut ctx, &[Value::int(value)])
                    .expect("every `int` widens"),
            );
            if widened == BigInt::from(value) && widened.to_string() == value.to_string() {
                exact += 1;
            }
        }
        assert_eq!(exact, SWEEP.len());

        let floor = read(
            call(
                nvs_core_bigint_of::HELPER,
                &mut ctx,
                &[Value::int(i64::MIN)],
            )
            .expect("the smallest `int` widens too"),
        );
        assert_eq!(floor.to_string(), "-9223372036854775808");
    }

    /// `ofUint` widens every `uint` exactly, including the half of the range
    /// above the largest `int` — the half `of` cannot be handed, and the one a
    /// member that read the word as signed answers a negative for while it goes
    /// on printing plausibly below the bound. The sweep counts both halves and
    /// the top of the range is named again afterwards.
    // covers: Core\BigInt::ofUint
    #[test]
    fn of_uint_widens_every_uint_exactly_including_the_half_above_the_int_bound() {
        const SWEEP: [u64; 8] = [
            0,
            1,
            4_500,
            i64::MAX as u64 - 1,
            i64::MAX as u64,
            i64::MAX as u64 + 1,
            u64::MAX - 1,
            u64::MAX,
        ];

        let mut ctx = Ctx::buffered();
        let mut exact = 0usize;
        let mut non_negative = 0usize;
        for value in SWEEP {
            let widened = read(
                call(
                    nvs_core_bigint_of_uint::HELPER,
                    &mut ctx,
                    &[Value::uint(value)],
                )
                .expect("every `uint` widens"),
            );
            if widened == BigInt::from(value) {
                exact += 1;
            }
            if widened.sign() != Sign::Minus {
                non_negative += 1;
            }
        }
        assert_eq!((exact, non_negative), (SWEEP.len(), SWEEP.len()));

        let top = read(
            call(
                nvs_core_bigint_of_uint::HELPER,
                &mut ctx,
                &[Value::uint(u64::MAX)],
            )
            .expect("the largest `uint` widens"),
        );
        assert_eq!(top.to_string(), "18446744073709551615");
    }

    /// `dividedBy` truncates toward zero and `remainder` carries the dividend's sign — the
    /// two roundings `intdiv` and `%` have on `int`, asserted by **counting**
    /// over a sign sweep rather than read off a line, so a member that grew a
    /// rounding of its own fails here while still answering plausibly on the
    /// positive row everyone reads first.
    // covers: Core\BigInt::dividedBy, Core\BigInt::remainder
    #[test]
    fn bigint_div_and_mod_agree_over_a_sign_sweep() {
        const SWEEP: [(i64, i64); 12] = [
            (7, 2),
            (7, -2),
            (-7, 2),
            (-7, -2),
            (9, 3),
            (9, -3),
            (-9, 3),
            (-9, -3),
            (1, 7),
            (-1, 7),
            (0, 5),
            (0, -5),
        ];

        let mut ctx = Ctx::buffered();
        let mut agreed = 0usize;
        for (dividend, divisor) in SWEEP {
            let quotient = call(
                nvs_core_bigint_divided_by::HELPER,
                &mut ctx,
                &[of(dividend), of(divisor)],
            )
            .expect("a non-zero divisor answers");
            let remainder = call(
                nvs_core_bigint_remainder::HELPER,
                &mut ctx,
                &[of(dividend), of(divisor)],
            )
            .expect("a non-zero divisor answers");
            if read(quotient) == BigInt::from(dividend / divisor) {
                agreed += 1;
            }
            if read(remainder) == BigInt::from(dividend % divisor) {
                agreed += 1;
            }
        }
        assert_eq!(agreed, SWEEP.len() * 2);
    }

    /// Both sides of the bound `toInt` is written around, named together: the
    /// last value an `int` holds comes back, and the first one it does not is
    /// refused as an `ArithmeticError` rather than truncated — a member that
    /// stopped one entry early prints plausibly against either half alone.
    #[test]
    fn a_bigint_past_the_int_range_refuses_to_int() {
        let mut ctx = Ctx::buffered();

        let held = call(nvs_core_bigint_to_int::HELPER, &mut ctx, &[of(i64::MAX)])
            .expect("the last value an `int` holds narrows");
        assert_eq!(held.as_int(), Some(i64::MAX));

        let past = built(&(BigInt::from(i64::MAX) + BigInt::from(1)))
            .expect("a two-word magnitude is affordable");
        call(nvs_core_bigint_to_int::HELPER, &mut ctx, &[past])
            .expect_err("one past it is refused");
        assert_eq!(
            ctx.take_pending().map(std::borrow::Cow::into_owned),
            Some(
                "Core\\BigInt::toInt(): 9223372036854775808 is outside the `int` range".to_owned()
            )
        );
    }

    /// `compareTo` answers one of exactly three values, reverses when its
    /// operands do, and agrees with the order of the magnitudes behind them —
    /// counted over every pair of a table rather than read off a line, so a pair
    /// that happened to answer plausibly cannot carry the row. The two entries
    /// that differ in their lowest bit alone are what a comparison stopping at
    /// the first word would call equal.
    // covers: Core\BigInt::compareTo
    #[test]
    fn compare_to_is_three_valued_and_reverses_with_its_operands() {
        let table = [
            BigInt::from(0),
            BigInt::from(-1),
            BigInt::from(1),
            BigInt::from(i64::MIN),
            BigInt::from(i64::MAX),
            (BigInt::from(1) << 300) - BigInt::from(1),
            BigInt::from(1) << 300,
        ];

        let mut ctx = Ctx::buffered();
        let mut pairs = 0usize;
        let mut three_valued = 0usize;
        let mut reversed = 0usize;
        let mut ordered = 0usize;
        for left in &table {
            for right in &table {
                pairs += 1;
                let forward = call(
                    nvs_core_bigint_compare_to::HELPER,
                    &mut ctx,
                    &[
                        built(left).expect("a table magnitude is affordable"),
                        built(right).expect("a table magnitude is affordable"),
                    ],
                )
                .expect("every pair orders")
                .as_int()
                .expect("the answer is an `int`");
                let backward = call(
                    nvs_core_bigint_compare_to::HELPER,
                    &mut ctx,
                    &[
                        built(right).expect("a table magnitude is affordable"),
                        built(left).expect("a table magnitude is affordable"),
                    ],
                )
                .expect("either order orders")
                .as_int()
                .expect("the answer is an `int`");
                if (-1..=1).contains(&forward) {
                    three_valued += 1;
                }
                if forward == -backward {
                    reversed += 1;
                }
                if forward == ordering(left.cmp(right)).as_int().expect("an `int`") {
                    ordered += 1;
                }
            }
        }
        assert_eq!(pairs, table.len() * table.len());
        assert_eq!((three_valued, reversed, ordered), (pairs, pairs, pairs));
    }

    /// `plus` answers the same sum in either order and grows one by at most a
    /// single bit past its wider operand — the bound this module's § *Decision:
    /// one call may not explode* rests on when it leaves `plus` unchecked, and
    /// the only place it is asserted. Counted over a sign sweep that includes
    /// both ends of the `int` range, so a pair that happened to answer plausibly
    /// cannot carry the row on its own.
    // covers: Core\BigInt::plus
    #[test]
    fn add_is_commutative_and_grows_by_one_bit_at_most() {
        const SWEEP: [(i64, i64); 9] = [
            (0, 0),
            (7, 5),
            (-7, 5),
            (7, -5),
            (-7, -5),
            (i64::MAX, i64::MAX),
            (i64::MIN, i64::MIN),
            (i64::MAX, i64::MIN),
            (i64::MIN, 1),
        ];

        let mut ctx = Ctx::buffered();
        let mut summed = 0usize;
        let mut commuted = 0usize;
        let mut bounded = 0usize;
        for (left, right) in SWEEP {
            let forward = read(
                call(
                    nvs_core_bigint_plus::HELPER,
                    &mut ctx,
                    &[of(left), of(right)],
                )
                .expect("every pair sums"),
            );
            let backward = read(
                call(
                    nvs_core_bigint_plus::HELPER,
                    &mut ctx,
                    &[of(right), of(left)],
                )
                .expect("either order sums"),
            );
            if forward == BigInt::from(left) + BigInt::from(right) {
                summed += 1;
            }
            if backward == forward {
                commuted += 1;
            }
            let widest = BigInt::from(left).bits().max(BigInt::from(right).bits());
            if forward.bits() <= widest + 1 {
                bounded += 1;
            }
        }
        assert_eq!(
            (summed, commuted, bounded),
            (SWEEP.len(), SWEEP.len(), SWEEP.len())
        );
    }

    /// `toString` renders the digits `parse` reads back and keeps the sign at
    /// every width, counted over a sign sweep rather than read off a line, so a
    /// member that lost the top word of a wide value, or the sign of a negative
    /// one, goes on rendering plausibly over the small positive rows a reader
    /// checks first. The round trip is asserted beside the text itself, because
    /// the contract this member carries is that it is `parse`'s inverse:
    /// digits alone, no separator, and nothing shortened.
    // covers: Core\BigInt::toString
    #[test]
    fn to_string_renders_the_digits_parse_reads_back_and_keeps_the_sign() {
        const SWEEP: [&str; 7] = [
            "0",
            "7",
            "-7",
            "9223372036854775807",
            "-9223372036854775808",
            "170141183460469231731687303715884105728",
            "-170141183460469231731687303715884105728",
        ];

        let mut ctx = Ctx::buffered();
        let mut written = 0usize;
        let mut read_back = 0usize;
        for source in SWEEP {
            let value = call(
                nvs_core_bigint_parse::HELPER,
                &mut ctx,
                &[text(source), Value::uint(DEFAULT_RADIX)],
            )
            .expect("every row is a sign and digits");
            let answer = call(nvs_core_bigint_to_string::HELPER, &mut ctx, &[value])
                .expect("every value renders");
            let digits = answer.as_text().expect("toString answers text");
            if digits == source {
                written += 1;
            }
            let round = read(
                call(
                    nvs_core_bigint_parse::HELPER,
                    &mut ctx,
                    &[text(digits), Value::uint(DEFAULT_RADIX)],
                )
                .expect("its own text reads back"),
            );
            if round == source.parse::<BigInt>().expect("the sweep is decimal") {
                read_back += 1;
            }
            released(answer);
        }
        assert_eq!((written, read_back), (SWEEP.len(), SWEEP.len()));
    }

    /// `toDecimal` agrees with the scalar's own conversion from an `int` over a
    /// sign sweep, rather than being read against a table of remembered
    /// answers, so a member that lost a word or wrote a scale of its own fails
    /// here while still rendering plausibly. The bound is named from both sides
    /// at both signs beside it: the widest magnitude a 96-bit mantissa holds
    /// converts and the next one up is refused, which is where a member that
    /// truncated the magnitude instead of refusing it parts from this.
    // covers: Core\BigInt::toDecimal
    #[test]
    fn to_decimal_agrees_with_the_scalar_and_refuses_the_first_magnitude_past_its_mantissa() {
        const SWEEP: [i64; 9] = [
            i64::MIN,
            i64::MIN + 1,
            -4_500,
            -1,
            0,
            1,
            4_500,
            i64::MAX - 1,
            i64::MAX,
        ];

        /// One instance holding a magnitude no scalar spells, built the way
        /// [`of`] builds the ones that fit.
        fn wide(value: &BigInt) -> Value {
            built(value).expect("a 96-bit magnitude is affordable")
        }

        let mut ctx = Ctx::buffered();
        let mut agreed = 0usize;
        for value in SWEEP {
            let answer = call(nvs_core_bigint_to_decimal::HELPER, &mut ctx, &[of(value)])
                .expect("every `int` is a `decimal`")
                .as_decimal()
                .expect("`toDecimal` answers a `decimal`");
            if answer == Decimal::from_i64(value) && answer.scale() == 0 {
                agreed += 1;
            }
        }
        assert_eq!(agreed, SWEEP.len());

        let widest = (BigInt::from(1u32) << 96u32) - BigInt::from(1u32);
        let past = &widest + BigInt::from(1u32);
        let mut bounded = 0usize;
        for magnitude in [&widest, &past] {
            for signed in [magnitude.clone(), -magnitude.clone()] {
                let answer = call(
                    nvs_core_bigint_to_decimal::HELPER,
                    &mut ctx,
                    &[wide(&signed)],
                );
                let refused = answer.is_err();
                if let Ok(converted) = answer {
                    released(converted);
                }
                if refused == (magnitude == &past) {
                    bounded += 1;
                }
            }
        }
        assert_eq!(bounded, 4);
    }

    /// `toUint` is `ofUint` read backwards over the whole unsigned range, and
    /// the pair its floor sits between is named beside the sweep: zero narrows
    /// and -1 is refused, one step apart, which is what a member deciding on
    /// the magnitude alone gets wrong while every other row still passes. The
    /// top is asserted from both sides in the same way, above where any `int`
    /// reaches.
    // covers: Core\BigInt::toUint
    #[test]
    fn to_uint_round_trips_the_unsigned_range_and_refuses_everything_below_zero() {
        const SWEEP: [u64; 7] = [
            0,
            1,
            4_500,
            i64::MAX as u64,
            i64::MAX as u64 + 1,
            u64::MAX - 1,
            u64::MAX,
        ];

        /// One instance holding a value no `int` spells, built the way [`of`]
        /// builds the ones that fit.
        fn unsigned(value: u64) -> Value {
            built(&BigInt::from(value)).expect("a one-word magnitude is affordable")
        }

        let mut ctx = Ctx::buffered();
        let mut narrowed = 0usize;
        for value in SWEEP {
            let answer = call(
                nvs_core_bigint_to_uint::HELPER,
                &mut ctx,
                &[unsigned(value)],
            )
            .expect("every `uint` narrows back to itself")
            .as_uint()
            .expect("`toUint` answers a `uint`");
            if answer == value {
                narrowed += 1;
            }
        }
        assert_eq!(narrowed, SWEEP.len());

        for value in [-1i64, -4_500, i64::MIN] {
            call(nvs_core_bigint_to_uint::HELPER, &mut ctx, &[of(value)])
                .expect_err("no negative value is a `uint`");
        }

        let past = call(
            nvs_core_bigint_plus::HELPER,
            &mut ctx,
            &[unsigned(u64::MAX), of(1)],
        )
        .expect("a sum one bit wider is affordable");
        call(nvs_core_bigint_to_uint::HELPER, &mut ctx, &[past])
            .expect_err("the first value past the top is outside the range");
    }

    /// `toInt` is `of` read backwards: over a sweep that includes both ends of
    /// the range, widening a value and narrowing it again answers the value
    /// itself, counted rather than read off a line, so a member that lost the
    /// top word of a magnitude is still right about every small row. The bound
    /// is named from both sides beside it, which is the half a round trip
    /// cannot reach: the first value past each end is refused, so a member
    /// that stops one value early passes the sweep and fails here.
    // covers: Core\BigInt::toInt
    #[test]
    fn to_int_round_trips_every_int_and_refuses_the_first_value_past_each_bound() {
        const SWEEP: [i64; 9] = [
            i64::MIN,
            i64::MIN + 1,
            -4_500,
            -1,
            0,
            1,
            4_500,
            i64::MAX - 1,
            i64::MAX,
        ];

        let mut ctx = Ctx::buffered();
        let mut narrowed = 0usize;
        for value in SWEEP {
            let answer = call(nvs_core_bigint_to_int::HELPER, &mut ctx, &[of(value)])
                .expect("every `int` narrows back to itself")
                .as_int()
                .expect("`toInt` answers an `int`");
            if answer == value {
                narrowed += 1;
            }
        }
        assert_eq!(narrowed, SWEEP.len());

        // One step past each end, reached by adding to the bound, since no
        // `int` spells the value being asked about.
        for (bound, step) in [(i64::MAX, 1i64), (i64::MIN, -1)] {
            let past = call(
                nvs_core_bigint_plus::HELPER,
                &mut ctx,
                &[of(bound), of(step)],
            )
            .expect("a sum one bit wider is affordable");
            call(nvs_core_bigint_to_int::HELPER, &mut ctx, &[past])
                .expect_err("the first value past the bound is outside the range");
        }
    }

    /// `sqrt` answers the floor of the root and never the nearest whole number:
    /// over a sweep its answer squared is at most the receiver and the next
    /// number up squared is past it, counted rather than read off a line, so a
    /// member that rounded is right about every perfect square in the sweep and
    /// wrong about everything between them. Both sides are asserted because
    /// either alone passes for a member that answers a neighbour. The refusal
    /// below zero is named beside them: `num-bigint`'s own `sqrt` panics there,
    /// so the check in front of it is the only thing between a negative
    /// receiver and an abort.
    // covers: Core\BigInt::sqrt
    #[test]
    fn sqrt_is_the_floor_of_the_root_and_a_negative_receiver_is_refused() {
        const SWEEP: [i64; 10] = [0, 1, 2, 3, 8, 9, 15, 16, 1 << 62, i64::MAX];

        let mut ctx = Ctx::buffered();
        let mut floored = 0usize;
        let mut bounded = 0usize;
        for value in SWEEP {
            let root = read(
                call(nvs_core_bigint_sqrt::HELPER, &mut ctx, &[of(value)])
                    .expect("every value has a root"),
            );
            if &root * &root <= BigInt::from(value) {
                floored += 1;
            }
            let next = &root + BigInt::from(1);
            if &next * &next > BigInt::from(value) {
                bounded += 1;
            }
        }
        assert_eq!((floored, bounded), (SWEEP.len(), SWEEP.len()));

        for value in [-1i64, -9, i64::MIN] {
            call(nvs_core_bigint_sqrt::HELPER, &mut ctx, &[of(value)])
                .expect_err("a negative value has no integer square root");
        }
    }

    /// [`root`] halves its width and corrects by Newton steps, and every width
    /// must give the library's own root. The sweep is a perfect square, its
    /// neighbours on both sides and an all-ones value, at widths on both sides
    /// of one, two and three halvings, because a start one below the root or
    /// a loop that stops a step early is right on most rows.
    // covers: Core\BigInt::sqrt
    #[test]
    fn sqrt_by_halves_is_the_librarys_root() {
        // Under Miri the sweep is the one width that takes a single halving,
        // the step every wider root repeats. The whole sweep takes Miri past
        // its 300s budget, and runs natively.
        let widths: &[u64] = if cfg!(miri) {
            &[ROOT_LEAF_BITS + 1]
        } else {
            &[
                ROOT_LEAF_BITS + 1,
                2 * ROOT_LEAF_BITS + 3,
                4 * ROOT_LEAF_BITS + 1,
                9 * ROOT_LEAF_BITS,
            ]
        };
        let one = BigUint::from(1u32);
        let ctx = Ctx::buffered();
        // Natively each root is also taken with every quotient split into
        // pieces of 1 µs, which must not change it.
        let sizes = if cfg!(miri) {
            vec![whole(&ctx)]
        } else {
            vec![whole(&ctx), tiny(&ctx)]
        };
        let mut checked = 0usize;
        for &width in widths {
            let ones = (&one << width) - &one;
            let half = (&one << (width / 2)) + BigUint::from(12345u32);
            let square = &half * &half;
            for value in [ones, &square - &one, square.clone(), &square + &one] {
                for pieces in &sizes {
                    let found = root(pieces, &value).expect("a request with no deadline");
                    assert_eq!(found, value.sqrt(), "{} bits", value.bits());
                }
                checked += 1;
            }
        }
        assert_eq!(checked, widths.len() * 4);
    }

    /// A value of `bits` bits from a fixed xorshift sequence, so every run
    /// checks the same numbers.
    fn scrambled(bits: u64, seed: &mut u64) -> BigUint {
        let words = (0..bits.div_ceil(64))
            .map(|_| {
                *seed ^= *seed << 13;
                *seed ^= *seed >> 7;
                *seed ^= *seed << 17;
                *seed
            })
            .collect::<Vec<u64>>();
        let one = BigUint::from(1u32);
        let bytes = words
            .iter()
            .flat_map(|word| word.to_le_bytes())
            .collect::<Vec<u8>>();
        (BigUint::from_bytes_le(&bytes) % (&one << bits)) | (&one << (bits - 1))
    }

    /// The `n`th and `n + 1`th Fibonacci numbers: the pair whose every
    /// quotient is 1, which takes Euclid the most steps for its width.
    fn fibonacci(n: usize) -> (BigUint, BigUint) {
        let (mut a, mut b) = (BigUint::from(0u32), BigUint::from(1u32));
        for _ in 0..n {
            let next = &a + &b;
            a = std::mem::replace(&mut b, next);
        }
        (a, b)
    }

    /// [`hgcd`]'s steps take the pair it was given to the pair it returns,
    /// with determinant 1, and leave both values above `2^s` where they
    /// started above it. Every width from one leaf to several is checked,
    /// over scrambled pairs and the Fibonacci pair.
    #[test]
    fn hgcd_steps_reduce_the_pair_they_were_given() {
        let widths: &[u64] = if cfg!(miri) {
            &[HGCD_LEAF_BITS + 1]
        } else {
            &[
                HGCD_LEAF_BITS + 1,
                2 * HGCD_LEAF_BITS + 7,
                5 * HGCD_LEAF_BITS,
                11 * HGCD_LEAF_BITS + 3,
            ]
        };
        let mut seed = 0x9E37_79B9_7F4A_7C15;
        let ctx = Ctx::buffered();
        let mut checked = 0usize;
        for &width in widths {
            let fib = fibonacci(usize::try_from(width).unwrap_or(0) * 3 / 2);
            let near = scrambled(width, &mut seed);
            let pairs = [
                (scrambled(width, &mut seed), scrambled(width, &mut seed)),
                (
                    scrambled(width, &mut seed),
                    scrambled(width - 40, &mut seed),
                ),
                (fib.1, fib.0),
                // The top halves are equal, so the first call has no step to give.
                (&near + scrambled(width * 5 / 8, &mut seed), near),
            ];
            for (a, b) in pairs {
                let (steps, high, low) =
                    hgcd(&whole(&ctx), a.clone(), b.clone()).expect("a request with no deadline");
                let [m00, m01, m10, m11] = &steps.0;
                assert_eq!(m00 * m11, m01 * m10 + 1u32, "{width} bits: determinant");
                assert_eq!(m00 * &high + m01 * &low, a, "{width} bits: first value");
                assert_eq!(m10 * &high + m11 * &low, b, "{width} bits: second value");
                let floor = BigUint::from(1u32) << (a.bits().max(b.bits()) / 2 + 1);
                assert!(high > floor && low > floor, "{width} bits: above the floor");
                assert!(!steps.is_identity(), "{width} bits: no step taken");
                assert!(
                    high.bits().max(low.bits()) < width * 3 / 4,
                    "{width} bits: not halved"
                );
                checked += 1;
            }
        }
        assert_eq!(checked, widths.len() * 4);
    }

    /// [`gcd`] by halves is the library's gcd, over pairs with a planted
    /// common factor, the Fibonacci pair, a power of two, one value dividing
    /// the other and one value much narrower than the other. Each pair is
    /// also taken with every product and quotient split into pieces of 1 µs,
    /// which must not change it.
    // covers: Core\BigInt::gcd
    #[test]
    fn gcd_by_halves_is_the_librarys_gcd() {
        let widths: &[u64] = if cfg!(miri) {
            &[]
        } else {
            &[GCD_LEAF_BITS + 1, 3 * GCD_LEAF_BITS + 5]
        };
        let mut seed = 0x2545_F491_4F6C_DD1D;
        let one = BigUint::from(1u32);
        let ctx = Ctx::buffered();
        let mut checked = 0usize;
        for &width in widths {
            let factor = scrambled(width / 3, &mut seed);
            let a = scrambled(width, &mut seed);
            let fib = fibonacci(usize::try_from(width).unwrap_or(0) * 3 / 2);
            let pairs = [
                (&a * &factor, scrambled(width, &mut seed) * &factor),
                (a.clone(), scrambled(width, &mut seed)),
                (fib.1, fib.0),
                ((&one << width) * &factor, (&one << (width / 2)) * &a),
                (&a * &factor, factor.clone()),
                (a.clone(), scrambled(64, &mut seed)),
                (a.clone(), a.clone()),
            ];
            for (a, b) in pairs {
                let expected = a.gcd(&b);
                for pieces in [whole(&ctx), tiny(&ctx)] {
                    let found = gcd(&pieces, &a, &b).expect("a request with no deadline");
                    assert_eq!(
                        found, expected,
                        "{width} bits, pieces of {} ns",
                        pieces.piece
                    );
                }
                checked += 1;
            }
        }
        assert_eq!(checked, widths.len() * 7);
    }

    /// [`pow_mod`] by products is the library's `modpow` over an odd modulus
    /// past the leaf, a modulus just under a word boundary, a base wider than
    /// the modulus, a zero base and exponent, the modulus minus one, and the
    /// modulus itself as the base. Each is also taken with every product and
    /// quotient split into pieces of 1 µs, which must not change it, and so
    /// are a narrow odd modulus and two even ones, which that size sends to
    /// [`pow_mod_by_steps`].
    // covers: Core\BigInt::raisedToModulo
    #[test]
    fn pow_mod_by_products_is_the_librarys_modpow() {
        // A width, and whether the modulus is odd.
        let moduli: &[(u64, bool)] = if cfg!(miri) {
            &[]
        } else {
            &[
                (MONTGOMERY_LEAF_BITS + 1, true),
                (2 * MONTGOMERY_LEAF_BITS - 64, true),
                (1000, true),
                (1000, false),
                (2 * MONTGOMERY_LEAF_BITS - 64, false),
            ]
        };
        let mut seed = 0x9E37_79B9_7F4A_7C15;
        let one = BigUint::from(1u32);
        let ctx = Ctx::buffered();
        let mut checked = 0usize;
        for &(width, odd) in moduli {
            let modulus = if odd {
                scrambled(width, &mut seed) | &one
            } else {
                (scrambled(width, &mut seed) >> 1_u32) << 1_u32
            };
            let exponent = scrambled(97, &mut seed);
            let cases = [
                (scrambled(width - 5, &mut seed), exponent.clone()),
                (scrambled(2 * width, &mut seed), exponent.clone()),
                (BigUint::ZERO, exponent.clone()),
                (scrambled(width - 5, &mut seed), BigUint::ZERO),
                (&modulus - &one, exponent.clone()),
                (modulus.clone(), exponent.clone()),
                (scrambled(width - 5, &mut seed), &one << 64u32),
            ];
            for (base, exponent) in cases {
                let expected = base.modpow(&exponent, &modulus);
                for pieces in [whole(&ctx), tiny(&ctx)] {
                    let found = pow_mod(&pieces, &base, &exponent, &modulus)
                        .expect("a request with no deadline");
                    assert_eq!(
                        found, expected,
                        "{width} bits, pieces of {} ns",
                        pieces.piece
                    );
                }
                checked += 1;
            }
        }
        assert_eq!(checked, moduli.len() * 7);
    }

    /// `minus` is `plus` of the flipped operand, and swapping its two operands
    /// flips its answer — the pair of properties that fails first when a member
    /// subtracts magnitudes and decides the sign afterwards, which is right
    /// about every row where the larger value comes first. Counted over a sign
    /// sweep that includes both ends of the `int` range. The width bound is
    /// asserted beside them, because it is what this module's § *Decision: one
    /// call may not explode* rests on when it leaves `minus` unchecked: a
    /// difference is at most one bit wider than its wider operand.
    // covers: Core\BigInt::minus
    #[test]
    fn sub_is_add_of_the_flipped_operand_and_swapping_them_flips_its_answer() {
        const SWEEP: [(i64, i64); 9] = [
            (0, 0),
            (7, 5),
            (-7, 5),
            (7, -5),
            (-7, -5),
            (i64::MAX, i64::MAX),
            (i64::MIN, i64::MIN),
            (i64::MAX, i64::MIN),
            (i64::MIN, 1),
        ];

        let mut ctx = Ctx::buffered();
        let mut subtracted = 0usize;
        let mut added = 0usize;
        let mut flipped = 0usize;
        let mut bounded = 0usize;
        for (left, right) in SWEEP {
            let forward = read(
                call(
                    nvs_core_bigint_minus::HELPER,
                    &mut ctx,
                    &[of(left), of(right)],
                )
                .expect("every pair subtracts"),
            );
            let backward = read(
                call(
                    nvs_core_bigint_minus::HELPER,
                    &mut ctx,
                    &[of(right), of(left)],
                )
                .expect("either order subtracts"),
            );
            let negated = call(nvs_core_bigint_negated::HELPER, &mut ctx, &[of(right)])
                .expect("every value carries the other sign");
            let summed = read(
                call(nvs_core_bigint_plus::HELPER, &mut ctx, &[of(left), negated])
                    .expect("and adding it is affordable"),
            );
            if forward == BigInt::from(left) - BigInt::from(right) {
                subtracted += 1;
            }
            if summed == forward {
                added += 1;
            }
            if backward == -forward.clone() {
                flipped += 1;
            }
            let widest = BigInt::from(left).bits().max(BigInt::from(right).bits());
            if forward.bits() <= widest + 1 {
                bounded += 1;
            }
        }
        assert_eq!(
            (subtracted, added, flipped, bounded),
            (SWEEP.len(), SWEEP.len(), SWEEP.len(), SWEEP.len())
        );
    }

    /// `multipliedBy` answers the same product in either order and is as wide as its two
    /// operands together, give or take the one bit a carry moves — the shape
    /// every wide multiplication has, and the property that fails first when a
    /// product is truncated. Counted over a sign sweep that includes both ends
    /// of the `int` range. Zero is named on its own afterwards, because it is
    /// the one pair whose product is narrower than either operand.
    // covers: Core\BigInt::multipliedBy
    #[test]
    fn mul_is_commutative_and_as_wide_as_its_operands_together() {
        const SWEEP: [(i64, i64); 8] = [
            (0, 0),
            (7, 5),
            (-7, 5),
            (7, -5),
            (-7, -5),
            (i64::MAX, i64::MAX),
            (i64::MIN, i64::MIN),
            (1, i64::MIN),
        ];

        let mut ctx = Ctx::buffered();
        let mut multiplied = 0usize;
        let mut commuted = 0usize;
        let mut as_wide = 0usize;
        for (left, right) in SWEEP {
            let forward = read(
                call(
                    nvs_core_bigint_multiplied_by::HELPER,
                    &mut ctx,
                    &[of(left), of(right)],
                )
                .expect("every pair multiplies"),
            );
            let backward = read(
                call(
                    nvs_core_bigint_multiplied_by::HELPER,
                    &mut ctx,
                    &[of(right), of(left)],
                )
                .expect("either order multiplies"),
            );
            if forward == BigInt::from(left) * BigInt::from(right) {
                multiplied += 1;
            }
            if backward == forward {
                commuted += 1;
            }
            let together = BigInt::from(left).bits() + BigInt::from(right).bits();
            if forward.bits() == together || forward.bits() + 1 == together {
                as_wide += 1;
            }
        }
        assert_eq!(
            (multiplied, commuted, as_wide),
            (SWEEP.len(), SWEEP.len(), SWEEP.len())
        );

        let absorbed = read(
            call(
                nvs_core_bigint_multiplied_by::HELPER,
                &mut ctx,
                &[of(0), of(i64::MAX)],
            )
            .expect("zero multiplies too"),
        );
        assert_eq!(absorbed, BigInt::from(0));
    }

    /// [`Pieces::product`] answers the library's product for every shape it
    /// splits: two factors of about one width (Toom-3), a long factor and a
    /// short one (chunks), a one-digit factor, a factor whose low digits are
    /// all zero, a factor of all ones whose pieces carry, and zero.
    ///
    /// Every width is set from `square`, the narrowest width in bits whose
    /// square is past a piece of 1 µs ([`tiny`]). Factors four times that wide
    /// split two levels deep by Toom-3, because each third is still past one
    /// piece. A long factor spans several chunks, and each chunk is one library
    /// call.
    #[test]
    fn product_in_pieces_is_the_librarys_product() {
        let ctx = Ctx::buffered();
        let piece = tiny(&ctx).piece;
        let square = 8 * first_width_past(piece, |width| mul_ns(width, width));
        // The narrowest long factor past one piece beside a one-digit factor.
        let by_digit = 8 * first_width_past(piece, |width| mul_ns(4, width));
        let mut seed = 0x2545_F491_4F6C_DD1D;
        let one = BigUint::from(1_u32);
        let ones = (&one << (4 * square)) - 1_u32;
        let pairs = [
            (
                scrambled(3 * square, &mut seed),
                scrambled(4 * square, &mut seed),
            ),
            // The widest short factor whose square fits one piece.
            (
                scrambled(square - 8, &mut seed),
                scrambled(4 * square, &mut seed),
            ),
            (BigUint::from(u32::MAX), scrambled(2 * by_digit, &mut seed)),
            // The zero digits fill two thirds, and the top third splits again.
            (&one << (4 * square), scrambled(4 * square, &mut seed)),
            (ones.clone(), ones),
            (BigUint::ZERO, scrambled(4 * square, &mut seed)),
        ];
        let mut same = 0_usize;
        for (left, right) in &pairs {
            let pieces = tiny(&ctx)
                .product(left, right)
                .expect("a request with no deadline is never stopped");
            if pieces == left * right {
                same += 1;
            }
        }
        assert_eq!(same, pairs.len());
    }

    /// A product wider than one piece stops at the first poll once the
    /// request's deadline has passed, which the watchdog expires for a CPU
    /// stop as for a wall-time one. A narrow product is one library call that
    /// polls nothing, so it still answers.
    ///
    /// The split and the poll are checked on [`tiny`] pieces of 1 µs, with
    /// factors just past one such piece. Natively the member is also called on
    /// factors just past [`PIECE_NS`], its own piece. Those factors are about
    /// 72,000 bytes wide, which Miri runs for minutes.
    // covers: Core\BigInt::multipliedBy
    #[test]
    fn a_wide_product_stops_at_a_passed_deadline() {
        let mut ctx = Ctx::buffered();
        ctx.expire_deadline();
        let one = BigUint::from(1_u32);
        let past_tiny = 8 * first_width_past(tiny(&ctx).piece, |width| mul_ns(width, width));
        let small = (&one << past_tiny) - 1_u32;
        assert!(
            matches!(tiny(&ctx).product(&small, &small), Err(Fault::Fatal(_))),
            "a product past one tiny piece stops at its first poll"
        );
        if !cfg!(miri) {
            let bits = 8 * first_width_past(PIECE_NS, |width| mul_ns(width, width));
            let wide = BigInt::from((&one << bits) - 1_u32);
            assert!(
                mul_ns(width_bytes(wide.magnitude()), width_bytes(wide.magnitude())) > PIECE_NS,
                "the product must be wider than one piece"
            );
            let operands = [
                built(&wide).expect("the factor is built"),
                built(&wide).expect("the factor is built"),
            ];
            assert_eq!(
                call(nvs_core_bigint_multiplied_by::HELPER, &mut ctx, &operands).map(released),
                Err(nvs_runtime::FATAL)
            );
        }
        let narrow = read(
            call(
                nvs_core_bigint_multiplied_by::HELPER,
                &mut ctx,
                &[of(7), of(5)],
            )
            .expect("a narrow product answers"),
        );
        assert_eq!(narrow, BigInt::from(35));
    }

    /// A call no wider than [`NARROW_BYTES`] skips the estimate, so every
    /// such call must fit one piece under the largest factor a member puts on
    /// a product: 2.6, a quotient of twice the width.
    #[test]
    fn narrow_calls_fit_one_piece() {
        let widest = 2.6 * mul_ns(NARROW_BYTES, NARROW_BYTES);
        assert!(widest <= PIECE_NS, "{widest} ns is past one piece");
    }

    /// [`Pieces::quotient`] answers the library's quotient and remainder for
    /// every shape it splits: a dividend about twice the divisor's width
    /// (Burnikel and Ziegler's halves), one many times as wide (chunks), one
    /// of the divisor's width, one below the divisor, a power of two, all
    /// ones, a dividend whose top half equals the divisor's (the guess
    /// `2^h - 1`), a one-digit divisor and zero. A piece of 1 µs makes each of
    /// them split several levels deep.
    // covers: Core\BigInt::dividedBy, Core\BigInt::remainder
    #[test]
    #[cfg_attr(
        miri,
        ignore = "divides numbers of 60,000 bits, which Miri runs for minutes"
    )]
    fn quotient_in_pieces_is_the_librarys_quotient() {
        let mut seed = 0x2545_F491_4F6C_DD1D;
        let one = BigUint::from(1_u32);
        let divisor = scrambled(10_000, &mut seed);
        let pairs = [
            (scrambled(20_000, &mut seed), scrambled(10_001, &mut seed)),
            (scrambled(19_999, &mut seed), divisor.clone()),
            (scrambled(60_000, &mut seed), scrambled(3_000, &mut seed)),
            (scrambled(60_000, &mut seed), scrambled(200, &mut seed)),
            (scrambled(10_000, &mut seed), scrambled(10_000, &mut seed)),
            (scrambled(9_000, &mut seed), divisor.clone()),
            (scrambled(30_000, &mut seed), &one << 9_999_u32),
            ((&one << 20_000_u32) - &one, (&one << 10_000_u32) - &one),
            ((&divisor << 10_000_u32) - &one, divisor.clone()),
            ((&divisor << 10_000_u32) - &divisor, divisor.clone()),
            (scrambled(5_000, &mut seed), BigUint::from(7_u32)),
            (BigUint::ZERO, divisor),
        ];
        let ctx = Ctx::buffered();
        let mut same = 0_usize;
        for (dividend, divisor) in &pairs {
            let expected = dividend.div_rem(divisor);
            for pieces in [whole(&ctx), tiny(&ctx)] {
                let found = pieces
                    .div_rem(dividend, divisor)
                    .expect("a request with no deadline is never stopped");
                assert_eq!(
                    found,
                    expected,
                    "{} by {} bits, pieces of {} ns",
                    dividend.bits(),
                    divisor.bits(),
                    pieces.piece
                );
            }
            same += 1;
        }
        assert_eq!(same, pairs.len());
    }

    /// [`Pieces::text`] writes the library's digits for every shape it
    /// splits, in an odd radix, in ten and in the widest: a scrambled value, a
    /// power of the radix and its two neighbours, whose low pieces are all
    /// zeros or all the top digit, a value just under the top power, so the
    /// top split has no high half, and a value narrower than one leaf. A
    /// negative value keeps its sign. A piece of 1 µs makes each of them
    /// split several levels deep.
    // covers: Core\BigInt::toString, Core\BigInt::format
    #[test]
    #[cfg_attr(
        miri,
        ignore = "writes numbers of 20,000 bits, which Miri runs for minutes"
    )]
    fn text_in_pieces_is_the_librarys_text() {
        let mut seed = 0x9E37_79B9_7F4A_7C15;
        let ctx = Ctx::buffered();
        let pieces = tiny(&ctx);
        let leaf = u32::try_from(LEAF_DIGITS).unwrap_or(u32::MAX);
        let mut checked = 0_usize;
        for radix in [3_u32, 10, 36] {
            let power = BigUint::from(radix).pow(5 * leaf);
            let values = [
                scrambled(20_000, &mut seed),
                power.clone(),
                &power - 1_u32,
                &power + 1_u32,
                BigUint::from(radix).pow(4 * leaf) - 1_u32,
                scrambled(100, &mut seed),
            ];
            for value in &values {
                let text = pieces
                    .text(value, radix)
                    .expect("a request with no deadline");
                assert_eq!(
                    text,
                    value.to_str_radix(radix),
                    "radix {radix}, {} bits",
                    value.bits()
                );
                checked += 1;
            }
        }
        assert_eq!(checked, 18);
        let negative = -BigInt::from(scrambled(20_000, &mut seed));
        let text = written(&pieces, &negative, 10, f64::MAX).expect("a request with no deadline");
        assert_eq!(text.as_text(), Some(negative.to_string().as_str()));
        released(text);
    }

    /// [`power`] is the library's `pow` for every shape of exponent: zero,
    /// one, a power of two, all ones, and a base of zero, one and many words.
    /// A piece of 1 µs makes its wider products split.
    // covers: Core\BigInt::raisedTo
    #[test]
    #[cfg_attr(
        miri,
        ignore = "raises numbers to 20,000 bits, which Miri runs for minutes"
    )]
    fn power_by_steps_is_the_librarys_pow() {
        let mut seed = 0x2545_F491_4F6C_DD1D;
        let ctx = Ctx::buffered();
        let pieces = tiny(&ctx);
        let cases = [
            (BigUint::from(3_u32), 0_u32),
            (BigUint::from(3_u32), 1),
            (BigUint::from(3_u32), 4_096),
            (BigUint::from(7_u32), 4_095),
            (scrambled(2_000, &mut seed), 9),
            (BigUint::ZERO, 5),
            (BigUint::from(1_u32), 999),
        ];
        for (base, exponent) in &cases {
            let found = power(&pieces, base, *exponent).expect("a request with no deadline");
            assert_eq!(
                found,
                base.pow(*exponent),
                "{} bits to {exponent}",
                base.bits()
            );
        }
    }

    /// Every member that splits a wide call stops at a poll once the
    /// request's deadline has passed, which the watchdog expires for a CPU
    /// stop as for a wall-time one. The same member on narrow operands is one
    /// library call that polls nothing, so it still answers.
    // covers: Core\BigInt::dividedBy, Core\BigInt::remainder, Core\BigInt::gcd, Core\BigInt::lcm
    // covers: Core\BigInt::sqrt, Core\BigInt::toString, Core\BigInt::format
    // covers: Core\BigInt::raisedToModulo, Core\BigInt::raisedTo, Core\BigInt::parse
    #[test]
    #[cfg_attr(
        miri,
        ignore = "builds numbers of a million bits, which Miri runs for minutes"
    )]
    fn every_wide_call_stops_at_a_passed_deadline() {
        let one = BigUint::from(1_u32);
        let wide = BigInt::from((&one << 1_400_000_u32) - &one);
        let half = BigInt::from(BigUint::from(3_u32).pow(450_000));
        let exponent = BigInt::from((&one << 4_096_u32) - &one);
        let modulus = BigInt::from(BigUint::from(3_u32).pow(1_290));
        let digits = "9".repeat(300_000);
        let value = |number: &BigInt| built(number).expect("the operand is built");
        let wide_calls: [(&str, nvs_runtime::Helper, Vec<Value>); 10] = [
            (
                "dividedBy",
                nvs_core_bigint_divided_by::HELPER,
                vec![value(&wide), value(&half)],
            ),
            (
                "remainder",
                nvs_core_bigint_remainder::HELPER,
                vec![value(&wide), value(&half)],
            ),
            (
                "gcd",
                nvs_core_bigint_gcd::HELPER,
                vec![value(&wide), value(&half)],
            ),
            (
                "lcm",
                nvs_core_bigint_lcm::HELPER,
                vec![value(&wide), value(&half)],
            ),
            ("sqrt", nvs_core_bigint_sqrt::HELPER, vec![value(&wide)]),
            (
                "toString",
                nvs_core_bigint_to_string::HELPER,
                vec![value(&half)],
            ),
            (
                "format",
                nvs_core_bigint_format::HELPER,
                vec![value(&half), Value::uint(7)],
            ),
            (
                "raisedToModulo",
                nvs_core_bigint_raised_to_modulo::HELPER,
                vec![of(5), value(&exponent), value(&modulus)],
            ),
            (
                "raisedTo",
                nvs_core_bigint_raised_to::HELPER,
                vec![of(3), Value::uint(500_000)],
            ),
            (
                "parse",
                nvs_core_bigint_parse::HELPER,
                vec![text(&digits), Value::uint(10)],
            ),
        ];
        let mut stopped = Vec::new();
        for (name, helper, args) in &wide_calls {
            let mut ctx = Ctx::buffered();
            ctx.expire_deadline();
            if call(*helper, &mut ctx, args).map(released) == Err(nvs_runtime::FATAL) {
                stopped.push(*name);
            }
        }
        let names: Vec<&str> = wide_calls.iter().map(|(name, _, _)| *name).collect();
        assert_eq!(stopped, names);

        let narrow_calls: [(nvs_runtime::Helper, Vec<Value>, &str); 10] = [
            (nvs_core_bigint_divided_by::HELPER, vec![of(35), of(5)], "7"),
            (nvs_core_bigint_remainder::HELPER, vec![of(37), of(5)], "2"),
            (nvs_core_bigint_gcd::HELPER, vec![of(12), of(18)], "6"),
            (nvs_core_bigint_lcm::HELPER, vec![of(4), of(6)], "12"),
            (nvs_core_bigint_sqrt::HELPER, vec![of(49)], "7"),
            (nvs_core_bigint_to_string::HELPER, vec![of(-42)], "-42"),
            (
                nvs_core_bigint_format::HELPER,
                vec![of(48), Value::uint(7)],
                "66",
            ),
            (
                nvs_core_bigint_raised_to_modulo::HELPER,
                vec![of(4), of(13), of(497)],
                "445",
            ),
            (
                nvs_core_bigint_raised_to::HELPER,
                vec![of(3), Value::uint(4)],
                "81",
            ),
            (
                nvs_core_bigint_parse::HELPER,
                vec![text("123"), Value::uint(10)],
                "123",
            ),
        ];
        let mut answered = 0_usize;
        for (helper, args, expected) in &narrow_calls {
            let mut ctx = Ctx::buffered();
            ctx.expire_deadline();
            let found = call(*helper, &mut ctx, args).expect("a narrow call answers");
            let written = found.as_text().map(str::to_owned);
            let found = match written {
                Some(written) => {
                    released(found);
                    written
                }
                None => read(found).to_string(),
            };
            assert_eq!(found, *expected);
            answered += 1;
        }
        assert_eq!(answered, narrow_calls.len());
    }

    /// `negated` returns the same magnitude with the opposite sign, so a value and
    /// its negation add to zero and two negations answer the value they started
    /// from — counted over a sign sweep rather than read off a line, so a member
    /// that is right on the row everybody checks first still fails here. Two
    /// values are named on their own afterwards: zero, which has a single
    /// spelling and keeps it, and the floor of the `int` range, whose positive
    /// twin is the one value unary `-` on an `int` cannot hold.
    // covers: Core\BigInt::negated
    #[test]
    fn neg_flips_every_sign_and_is_total_at_the_int_floor() {
        const SWEEP: [i64; 7] = [i64::MIN, -9, -1, 0, 1, 9, i64::MAX];

        let mut ctx = Ctx::buffered();
        let mut opposite = 0usize;
        let mut cancels = 0usize;
        let mut involutive = 0usize;
        for value in SWEEP {
            let once = read(
                call(nvs_core_bigint_negated::HELPER, &mut ctx, &[of(value)])
                    .expect("every value has one"),
            );
            let again = read(
                call(
                    nvs_core_bigint_negated::HELPER,
                    &mut ctx,
                    &[built(&once).expect("a one-word magnitude is affordable")],
                )
                .expect("a negated value has one too"),
            );
            let held = BigInt::from(value);
            if once == -held.clone() {
                opposite += 1;
            }
            if once.clone() + held.clone() == BigInt::from(0) {
                cancels += 1;
            }
            if again == held {
                involutive += 1;
            }
        }
        assert_eq!(
            (opposite, cancels, involutive),
            (SWEEP.len(), SWEEP.len(), SWEEP.len())
        );

        let zero = read(
            call(nvs_core_bigint_negated::HELPER, &mut ctx, &[of(0)])
                .expect("zero is negated like the rest"),
        );
        assert_eq!(zero.to_string(), "0");

        let floor = read(
            call(nvs_core_bigint_negated::HELPER, &mut ctx, &[of(i64::MIN)])
                .expect("the smallest `int` has a negation here"),
        );
        assert_eq!(floor.to_string(), "9223372036854775808");
    }

    /// `abs` never answers a negative, keeps the magnitude it was handed and
    /// agrees with itself when applied twice — asserted by **counting** over a
    /// sign sweep rather than read off a line, so a member that answered
    /// plausibly on the row everyone checks first still fails here. The floor of
    /// the `int` range is named on its own afterwards: it is the one value
    /// `Core\Math::abs` refuses, and this member is total there.
    // covers: Core\BigInt::abs
    #[test]
    fn abs_is_never_negative_and_is_total_at_the_int_floor() {
        const SWEEP: [i64; 7] = [i64::MIN, -9, -1, 0, 1, 9, i64::MAX];

        let mut ctx = Ctx::buffered();
        let mut non_negative = 0usize;
        let mut same_magnitude = 0usize;
        let mut idempotent = 0usize;
        for value in SWEEP {
            let once = read(
                call(nvs_core_bigint_abs::HELPER, &mut ctx, &[of(value)])
                    .expect("every value has one"),
            );
            let again = read(
                call(
                    nvs_core_bigint_abs::HELPER,
                    &mut ctx,
                    &[built(&once).expect("a one-word magnitude is affordable")],
                )
                .expect("a magnitude has one too"),
            );
            let held = BigInt::from(value);
            let flipped = -held.clone();
            if once.sign() != Sign::Minus {
                non_negative += 1;
            }
            if once == held || once == flipped {
                same_magnitude += 1;
            }
            if again == once {
                idempotent += 1;
            }
        }
        assert_eq!(
            (non_negative, same_magnitude, idempotent),
            (SWEEP.len(), SWEEP.len(), SWEEP.len())
        );

        let floor = read(
            call(nvs_core_bigint_abs::HELPER, &mut ctx, &[of(i64::MIN)])
                .expect("the smallest `int` has a magnitude here"),
        );
        assert_eq!(floor.to_string(), "9223372036854775808");
    }

    /// `format` writes a value in every radix this class allows, using only the
    /// digits that radix has and one leading `-` for a negative — counted over
    /// the whole range rather than read off a line, so a base whose digit class
    /// is wrong in one direction only fails here while 10 and 16 go on printing
    /// plausibly. Radix 10 is `toString`'s own text, which is the row a default
    /// that drifted would break. Both sides of the range are named afterwards:
    /// the widest radix writes, and the first one past it is a `LogicError`
    /// rather than digits nothing can read back.
    // covers: Core\BigInt::format
    #[test]
    fn format_writes_every_radix_it_allows_and_refuses_both_sides_of_the_range() {
        /// The digits in order, of which a radix uses the first `radix` many.
        const DIGITS: &str = "0123456789abcdefghijklmnopqrstuvwxyz";
        const VALUE: i64 = -123_456_789_012_345;

        let mut ctx = Ctx::buffered();
        let mut agreed = 0usize;
        let mut negative = 0usize;
        let mut in_alphabet = 0usize;
        for asked in MIN_RADIX..=MAX_RADIX {
            let answer = call(
                nvs_core_bigint_format::HELPER,
                &mut ctx,
                &[of(VALUE), Value::uint(asked)],
            )
            .expect("every radix inside the range writes");
            let written = answer.as_text().expect("format answers text");
            let narrow = u32::try_from(asked).expect("a radix fits a `u32`");
            if written == BigInt::from(VALUE).to_str_radix(narrow) {
                agreed += 1;
            }
            let digits = written.strip_prefix('-').unwrap_or(written);
            if written.starts_with('-') && written.matches('-').count() == 1 {
                negative += 1;
            }
            let alphabet = &DIGITS[..narrow as usize];
            if digits.chars().all(|digit| alphabet.contains(digit)) {
                in_alphabet += 1;
            }
            released(answer);
        }
        let radixes = (MIN_RADIX..=MAX_RADIX).count();
        assert_eq!((agreed, negative, in_alphabet), (radixes, radixes, radixes));

        let decimal = call(
            nvs_core_bigint_format::HELPER,
            &mut ctx,
            &[of(VALUE), Value::uint(DEFAULT_RADIX)],
        )
        .expect("the default radix writes");
        let rendered = call(nvs_core_bigint_to_string::HELPER, &mut ctx, &[of(VALUE)])
            .expect("every value renders");
        assert_eq!(decimal.as_text(), rendered.as_text());
        released(decimal);
        released(rendered);

        call(
            nvs_core_bigint_format::HELPER,
            &mut ctx,
            &[of(VALUE), Value::uint(MAX_RADIX + 1)],
        )
        .expect_err("one radix past the range is refused");
        assert_eq!(
            ctx.take_pending().map(std::borrow::Cow::into_owned),
            Some(
                "Core\\BigInt::format(): radix 37 is outside the 2 to 36 this class reads and \
                 writes"
                    .to_owned()
            )
        );
        call(
            nvs_core_bigint_format::HELPER,
            &mut ctx,
            &[of(VALUE), Value::uint(MIN_RADIX - 1)],
        )
        .expect_err("one radix below the range is refused too");
    }

    /// `parse` reads a sign and digits and nothing else, counted over a sweep
    /// of shapes rather than read off a line, so a member that grew a
    /// leading-garbage rule goes on printing plausibly on the rows a reader
    /// checks first. The `_` separator is in the sweep because
    /// [`BigInt::parse_bytes`] accepts it and this member does not, for the
    /// reason [`nvs_core_bigint_parse`] records. The radix is then bounded on
    /// both sides — the narrowest and widest read, the values one outside each
    /// end refused — since a member that stops one base early is right on every
    /// base 10 row above.
    // covers: Core\BigInt::parse
    #[test]
    fn parse_reads_a_sign_and_digits_and_refuses_every_other_shape() {
        /// The text, the radix to read it in, and the decimal it spells — or
        /// [`None`] where the text is not an integer in that radix at all.
        const SWEEP: [(&str, u64, Option<&str>); 16] = [
            ("0", 10, Some("0")),
            ("-0", 10, Some("0")),
            ("4500", 10, Some("4500")),
            ("-4500", 10, Some("-4500")),
            ("+4500", 10, Some("4500")),
            ("00042", 10, Some("42")),
            ("9223372036854775808", 10, Some("9223372036854775808")),
            ("ff", 16, Some("255")),
            ("zz", 36, Some("1295")),
            ("", 10, None),
            ("-", 10, None),
            ("+", 10, None),
            ("1_000", 10, None),
            (" 12", 10, None),
            ("12 ", 10, None),
            ("ff", 10, None),
        ];

        let mut ctx = Ctx::buffered();
        let mut agreed = 0usize;
        for (source, base, spelled) in SWEEP {
            let answer = call(
                nvs_core_bigint_parse::HELPER,
                &mut ctx,
                &[text(source), Value::uint(base)],
            )
            .ok()
            .map(|value| read(value).to_string());
            if answer.as_deref() == spelled {
                agreed += 1;
            }
        }
        assert_eq!(agreed, SWEEP.len());

        for base in [MIN_RADIX, MAX_RADIX] {
            released(
                call(
                    nvs_core_bigint_parse::HELPER,
                    &mut ctx,
                    &[text("1"), Value::uint(base)],
                )
                .expect("both ends of the range are read"),
            );
        }
        for base in [MIN_RADIX - 1, MAX_RADIX + 1] {
            call(
                nvs_core_bigint_parse::HELPER,
                &mut ctx,
                &[text("1"), Value::uint(base)],
            )
            .expect_err("one base outside either end is refused");
        }
    }

    /// Text that is no number is a `ParseError` also where the request has no room to read a
    /// number of that length, so a program can catch it. A number of that length is the `FATAL`.
    // covers: Core\BigInt::parse
    #[test]
    fn long_text_that_is_no_number_is_judged_before_the_memory_limit() {
        // Under Miri both the text and the limit are an eighth of the size.
        let part = if cfg!(miri) { 8 } else { 1 };
        let long = |digit: &str| {
            let mut ctx = Ctx::buffered();
            let text = text(&digit.repeat(600_000 / part));
            ctx.set_memory_limit((1 << 20) / part);
            let refused = call(
                nvs_core_bigint_parse::HELPER,
                &mut ctx,
                &[text, Value::uint(10)],
            )
            .expect_err("neither text is read");
            let said = ctx.take_pending().expect("a refusal has a message");
            (refused, said.into_owned())
        };
        let (status, letters) = long("a");
        assert_eq!(status, nvs_runtime::THROWN);
        assert!(
            letters.contains("is not an integer in radix 10"),
            "{letters}"
        );
        let (status, digits) = long("7");
        assert_eq!(status, nvs_runtime::FATAL, "{digits}");
    }

    /// [`parsed`] reads long text by halves, and every split must agree with
    /// the library's own one-pass reading. The lengths sit on both sides of
    /// each split point, and the radices are odd, ten and the widest. Signs,
    /// leading zeros and a bad digit at either end are in the sweep, because a
    /// split that drops a zero digit or skips the last check reads plausibly.
    // covers: Core\BigInt::parse
    #[test]
    fn parse_by_halves_reads_what_the_library_reads() {
        // Under Miri the sweep is one radix and one length just past the first
        // split, which reads by halves the way every longer text does. The
        // whole sweep takes Miri past its 300s budget, and runs natively.
        let (radices, lengths): (&[u32], &[usize]) = if cfg!(miri) {
            (&[10], &[2 * LEAF_DIGITS + 1])
        } else {
            (
                &[3, 10, 36],
                &[
                    2 * LEAF_DIGITS,
                    2 * LEAF_DIGITS + 1,
                    3001,
                    4 * LEAF_DIGITS + 1,
                    9001,
                ],
            )
        };
        let ctx = Ctx::buffered();
        let pieces = whole(&ctx);
        let parsed = |text: &str, radix: u32| {
            parsed(&pieces, text, radix).expect("a request with no deadline")
        };
        let mut checked = 0usize;
        for &radix in radices {
            for &length in lengths {
                let mut seed = u64::from(radix) * 7919 + length as u64;
                let digits: String = (0..length)
                    .map(|_| {
                        seed = seed
                            .wrapping_mul(6364136223846793005)
                            .wrapping_add(1442695040888963407);
                        char::from_digit(u32::try_from(seed >> 33).unwrap_or(0) % radix, radix)
                            .unwrap_or('0')
                    })
                    .collect();
                let zeros = format!(
                    "{}{}",
                    "0".repeat(LEAF_DIGITS + 7),
                    &digits[..length - LEAF_DIGITS - 7]
                );
                for text in [
                    digits.clone(),
                    format!("-{digits}"),
                    format!("+{digits}"),
                    zeros,
                ] {
                    assert_eq!(
                        parsed(&text, radix),
                        BigInt::parse_bytes(text.as_bytes(), radix),
                        "radix {radix}, {} characters",
                        text.len()
                    );
                    checked += 1;
                }
                for bad in [
                    format!("{digits}!"),
                    format!("!{digits}"),
                    format!("-+{digits}"),
                ] {
                    assert_eq!(
                        parsed(&bad, radix),
                        None,
                        "radix {radix}, {} characters",
                        bad.len()
                    );
                    checked += 1;
                }
            }
        }
        assert_eq!(checked, radices.len() * lengths.len() * 7);
    }

    /// `raisedTo` is repeated multiplication rather than a table of remembered
    /// answers: over a sweep of signs and magnitudes its answer is the receiver
    /// multiplied by itself `exponent` times, counted rather than read off a
    /// line, so a member that lost the sign of an odd power goes on printing
    /// plausibly on every even row. The width bound is then named on both
    /// sides — the widest answer one call may produce is built and the power
    /// one step past it is refused — because a member that stops one step early
    /// is right about every row above. This module's § *Decision: one call may
    /// not explode* is the bound. Under Miri the widest answer is not built,
    /// because the bound is a constant and squaring up to it takes minutes
    /// there; the refusal one step past it is judged before any work and runs.
    // covers: Core\BigInt::raisedTo
    #[test]
    fn pow_is_repeated_multiplication_and_refuses_one_step_past_its_width() {
        const SWEEP: [(i64, u64); 12] = [
            (0, 0),
            (0, 5),
            (1, 0),
            (2, 1),
            (2, 10),
            (2, 64),
            (-3, 2),
            (-3, 3),
            (-1, 63),
            (10, 18),
            (i64::MAX, 3),
            (i64::MIN, 2),
        ];

        let mut ctx = Ctx::buffered();
        let mut agreed = 0usize;
        for (base, exponent) in SWEEP {
            let raised = read(
                call(
                    nvs_core_bigint_raised_to::HELPER,
                    &mut ctx,
                    &[of(base), Value::uint(exponent)],
                )
                .expect("every row is far inside the width bound"),
            );
            let mut multiplied = BigInt::from(1);
            for _ in 0..exponent {
                multiplied *= BigInt::from(base);
            }
            if raised == multiplied {
                agreed += 1;
            }
        }
        assert_eq!(agreed, SWEEP.len());

        // A receiver of two bits, so the bound is reached at half its value.
        if !cfg!(miri) {
            let widest = read(
                call(
                    nvs_core_bigint_raised_to::HELPER,
                    &mut ctx,
                    &[of(2), Value::uint(MAX_BITS / 2)],
                )
                .expect("the widest answer one call may produce"),
            );
            assert_eq!(widest.bits(), MAX_BITS / 2 + 1);
        }
        call(
            nvs_core_bigint_raised_to::HELPER,
            &mut ctx,
            &[of(2), Value::uint(MAX_BITS / 2 + 1)],
        )
        .expect_err("one step past the bound is refused");
    }

    /// `raisedToModulo` and `raisedTo` followed by `remainder` are one answer rather than two, for
    /// the receivers [`POW_MOD_DOC`] claims one for: over a sweep whose powers
    /// are small enough for `raisedTo` to build — which is the only reason the two
    /// routes can be compared at all, since this member exists for the powers
    /// `raisedTo` refuses — the two agree, counted rather than read off a row. A
    /// negative receiver is where the two part, and
    /// `pow_mod_returns_the_least_non_negative_residue` owns it. Both refusals
    /// close the test: a zero modulus and a negative power.
    // covers: Core\BigInt::raisedToModulo
    #[test]
    fn pow_mod_agrees_with_pow_then_mod_over_a_non_negative_receiver() {
        const SWEEP: [(i64, i64, i64); 10] = [
            (4, 13, 497),
            (2, 10, 1_000),
            (2, 0, 497),
            (0, 5, 7),
            (1, 64, 3),
            (3, 3, 7),
            (10, 18, 1_000_000_007),
            (7, 11, 1),
            (9, 2, 81),
            (i64::MAX, 3, 65_537),
        ];

        let mut ctx = Ctx::buffered();
        let mut agreed = 0usize;
        for (base, exponent, modulus) in SWEEP {
            let direct = read(
                call(
                    nvs_core_bigint_raised_to_modulo::HELPER,
                    &mut ctx,
                    &[of(base), of(exponent), of(modulus)],
                )
                .expect("no row here has a zero modulus or a negative power"),
            );
            let raised = call(
                nvs_core_bigint_raised_to::HELPER,
                &mut ctx,
                &[
                    of(base),
                    Value::uint(
                        u64::try_from(exponent).expect("no power in the sweep is negative"),
                    ),
                ],
            )
            .expect("every power in the sweep is small enough to build");
            let reduced = read(
                call(
                    nvs_core_bigint_remainder::HELPER,
                    &mut ctx,
                    &[raised, of(modulus)],
                )
                .expect("and then reduced the long way"),
            );
            if direct == reduced {
                agreed += 1;
            }
        }
        assert_eq!(agreed, SWEEP.len());

        call(
            nvs_core_bigint_raised_to_modulo::HELPER,
            &mut ctx,
            &[of(4), of(13), of(0)],
        )
        .expect_err("a zero modulus is refused");
        call(
            nvs_core_bigint_raised_to_modulo::HELPER,
            &mut ctx,
            &[of(4), of(-1), of(497)],
        )
        .expect_err("and so is a negative power");
    }

    /// `raisedToModulo` lands in `[0, |$modulus|)` for every sign of receiver and of
    /// modulus, which is [`POW_MOD_DOC`]'s `ret`. Every row is checked against
    /// that range and against the definition — the answer differs from the
    /// whole power by a multiple of the modulus — so a member that kept the
    /// dividend's sign, or the modulus's, fails a row. `-3` cubed modulo `7` is
    /// then named, beside `raisedTo` then `remainder`'s `-6`, because that pair is where
    /// the two routes part.
    // covers: Core\BigInt::raisedToModulo
    #[test]
    fn pow_mod_returns_the_least_non_negative_residue() {
        const SWEEP: [(i64, i64, i64); 8] = [
            (-3, 3, 7),
            (-3, 3, -7),
            (3, 3, -7),
            (-2, 10, 1_000),
            (-5, 0, 13),
            (-1, 63, 2),
            (-9, 2, 81),
            (i64::MIN, 3, 65_537),
        ];

        let mut ctx = Ctx::buffered();
        let mut residues = 0usize;
        for (base, exponent, modulus) in SWEEP {
            let answer = read(
                call(
                    nvs_core_bigint_raised_to_modulo::HELPER,
                    &mut ctx,
                    &[of(base), of(exponent), of(modulus)],
                )
                .expect("no row here has a zero modulus or a negative power"),
            );
            let width = BigInt::from(modulus.unsigned_abs());
            let whole = BigInt::from(base).pow(u32::try_from(exponent).expect("small powers"));
            if answer.sign() != Sign::Minus
                && answer < width
                && (whole - &answer).mod_floor(&width) == BigInt::from(0)
            {
                residues += 1;
            }
        }
        assert_eq!(residues, SWEEP.len());

        let residue = read(
            call(
                nvs_core_bigint_raised_to_modulo::HELPER,
                &mut ctx,
                &[of(-3), of(3), of(7)],
            )
            .expect("a negative receiver answers"),
        );
        let raised = call(
            nvs_core_bigint_raised_to::HELPER,
            &mut ctx,
            &[of(-3), Value::uint(3)],
        )
        .expect("and so does the long way");
        let remainder = read(
            call(
                nvs_core_bigint_remainder::HELPER,
                &mut ctx,
                &[raised, of(7)],
            )
            .expect("down to the remainder"),
        );
        assert_eq!((residue, remainder), (BigInt::from(1), BigInt::from(-6)));
    }

    /// `shiftedLeft` is multiplication by a power of two rather than a rewrite of the
    /// digits: over a sweep of signs and distances its answer is the receiver
    /// doubled `bits` times, counted rather than read off a line, so a member
    /// that lost the sign of a negative receiver goes on printing plausibly on
    /// every positive row. The width bound is then named on both sides for two
    /// receivers of *different* widths — the widest answer each may produce is
    /// built and one bit past it is refused — because the receiver's own width
    /// counts toward the bound, and a member weighing the distance alone is
    /// right about every row of the one-bit receiver. This module's
    /// § *Decision: one call may not explode* is the bound. Under Miri the
    /// widest answers are not built, for `raisedTo`'s reason, and both refusals run.
    // covers: Core\BigInt::shiftedLeft
    #[test]
    fn shl_doubles_its_receiver_and_the_receivers_own_width_counts_toward_the_bound() {
        const SWEEP: [(i64, u64); 10] = [
            (0, 0),
            (0, 64),
            (1, 0),
            (1, 10),
            (1, 64),
            (3, 1),
            (-3, 4),
            (-1, 63),
            (i64::MAX, 100),
            (i64::MIN, 1),
        ];

        let mut ctx = Ctx::buffered();
        let mut agreed = 0usize;
        for (value, bits) in SWEEP {
            let shifted = read(
                call(
                    nvs_core_bigint_shifted_left::HELPER,
                    &mut ctx,
                    &[of(value), Value::uint(bits)],
                )
                .expect("every row is far inside the width bound"),
            );
            let mut doubled = BigInt::from(value);
            for _ in 0..bits {
                doubled *= BigInt::from(2);
            }
            if shifted == doubled {
                agreed += 1;
            }
        }
        assert_eq!(agreed, SWEEP.len());

        // A receiver of one bit and one of two bits, so the widest distance
        // each accepts differs by one.
        for (value, width) in [(1i64, 1u64), (-3, 2)] {
            if !cfg!(miri) {
                let widest = read(
                    call(
                        nvs_core_bigint_shifted_left::HELPER,
                        &mut ctx,
                        &[of(value), Value::uint(MAX_BITS - width)],
                    )
                    .expect("the widest answer this receiver may produce"),
                );
                assert_eq!(widest.bits(), MAX_BITS);
            }
            call(
                nvs_core_bigint_shifted_left::HELPER,
                &mut ctx,
                &[of(value), Value::uint(MAX_BITS - width + 1)],
            )
            .expect_err("one bit past the bound is refused");
        }
    }

    /// `shiftedRight` rounds toward negative infinity rather than toward zero: over a
    /// sweep of signs its answer is the one `i64`'s own arithmetic shift
    /// gives, counted rather than read off a line, so a member that shifted
    /// the magnitude and put the sign back afterwards goes on printing
    /// plausibly on every positive row and is wrong on every negative one that
    /// drops a bit. The distance that empties a receiver is then named on both
    /// sides, for a positive receiver and for its negative, because the two
    /// ends differ: one falls to `0` and the other to `-1`. A distance no
    /// number is wide closes the test — this member refuses nothing, so the
    /// only wrong answer left there is a stall or a panic.
    // covers: Core\BigInt::shiftedRight
    #[test]
    fn shr_rounds_down_and_a_negative_receiver_empties_to_minus_one() {
        const SWEEP: [(i64, u32); 12] = [
            (0, 0),
            (0, 7),
            (7, 0),
            (7, 1),
            (7, 3),
            (8, 3),
            (-7, 1),
            (-7, 3),
            (-8, 3),
            (-1, 62),
            (i64::MAX, 62),
            (i64::MIN, 62),
        ];

        let mut ctx = Ctx::buffered();
        let mut agreed = 0usize;
        for (value, bits) in SWEEP {
            let shifted = read(
                call(
                    nvs_core_bigint_shifted_right::HELPER,
                    &mut ctx,
                    &[of(value), Value::uint(u64::from(bits))],
                )
                .expect("no distance is refused"),
            );
            if shifted == BigInt::from(value >> bits) {
                agreed += 1;
            }
        }
        assert_eq!(agreed, SWEEP.len());

        // A receiver of 201 bits and its negative: the distance that leaves
        // one bit, the one past it, and one no number is wide.
        for (start, emptied) in [(1i64, 0i64), (-1, -1)] {
            let mut answers = Vec::new();
            for distance in [200, 201, u64::MAX] {
                let wide = call(
                    nvs_core_bigint_shifted_left::HELPER,
                    &mut ctx,
                    &[of(start), Value::uint(200)],
                )
                .expect("a receiver of 201 bits");
                answers.push(read(
                    call(
                        nvs_core_bigint_shifted_right::HELPER,
                        &mut ctx,
                        &[wide, Value::uint(distance)],
                    )
                    .expect("no distance is refused"),
                ));
            }
            assert_eq!(
                answers,
                [
                    BigInt::from(start),
                    BigInt::from(emptied),
                    BigInt::from(emptied)
                ]
            );
        }
    }

    /// `sign` is the three-way answer `compareTo` gives against zero, asserted
    /// as an agreement over a sweep rather than as a table of remembered
    /// answers, so a member that grew its own comparison fails here while
    /// still looking right on its own line. The sweep carries a magnitude
    /// whose low 64 bits are all zero, which is the value a member reading the
    /// least significant word alone calls zero, and both ends of the `int`
    /// range, whose magnitudes no `int` holds on one side.
    // covers: Core\BigInt::sign
    #[test]
    fn sign_agrees_with_compare_to_zero_over_every_magnitude() {
        // A row is a value and how far to shift it left, so a fresh instance is
        // built for each of the two calls it is asked for: one [`call`]
        // releases the one reference it was handed.
        const SWEEP: [(i64, u64); 9] = [
            (0, 0),
            (1, 0),
            (-1, 0),
            (4_500, 0),
            (-4_500, 0),
            (i64::MAX, 0),
            (i64::MIN, 0),
            (1, 200),
            (-1, 200),
        ];

        fn receiver(ctx: &mut Ctx, value: i64, shifted_by: u64) -> Value {
            if shifted_by == 0 {
                of(value)
            } else {
                call(
                    nvs_core_bigint_shifted_left::HELPER,
                    ctx,
                    &[of(value), Value::uint(shifted_by)],
                )
                .expect("a magnitude no `int` holds")
            }
        }

        let mut ctx = Ctx::buffered();
        let mut agreed = 0usize;
        for (value, shifted_by) in SWEEP {
            let held = receiver(&mut ctx, value, shifted_by);
            let reported = call(nvs_core_bigint_sign::HELPER, &mut ctx, &[held])
                .expect("every value has a sign")
                .as_int()
                .expect("`sign` answers an `int`");
            let again = receiver(&mut ctx, value, shifted_by);
            let ordered = call(
                nvs_core_bigint_compare_to::HELPER,
                &mut ctx,
                &[again, of(0)],
            )
            .expect("and orders against zero")
            .as_int()
            .expect("`compareTo` answers an `int`");
            if reported == ordered && (-1..=1).contains(&reported) {
                agreed += 1;
            }
        }
        assert_eq!(agreed, SWEEP.len());
    }

    /// `gcd` and `lcm` are one identity rather than two tables of remembered
    /// answers: their product is the magnitude of the operands' product, the
    /// divisor divides both operands exactly, and neither member ever answers a
    /// negative. Counted over a sign sweep that includes a zero operand and the
    /// floor of the `int` range, so a member that is right on the positive row
    /// everyone reads first still fails here. Two zeroes are named afterwards:
    /// they are the pair whose divisor is zero, which the identity's own
    /// quotient cannot be written over.
    // covers: Core\BigInt::gcd, Core\BigInt::lcm
    #[test]
    fn gcd_and_lcm_multiply_to_the_magnitude_of_their_operands_product() {
        const SWEEP: [(i64, i64); 10] = [
            (0, 5),
            (5, 0),
            (1, 1),
            (6, 4),
            (-6, 4),
            (6, -4),
            (-6, -4),
            (360, 48),
            (17, 97),
            (i64::MIN, 6),
        ];

        let mut ctx = Ctx::buffered();
        let mut multiplied = 0usize;
        let mut divides = 0usize;
        let mut non_negative = 0usize;
        for (left, right) in SWEEP {
            let divisor = read(
                call(
                    nvs_core_bigint_gcd::HELPER,
                    &mut ctx,
                    &[of(left), of(right)],
                )
                .expect("every pair has a divisor"),
            );
            let multiple = read(
                call(
                    nvs_core_bigint_lcm::HELPER,
                    &mut ctx,
                    &[of(left), of(right)],
                )
                .expect("every pair has a multiple"),
            );
            let product = BigInt::from(left) * BigInt::from(right);
            let magnitude = if product.sign() == Sign::Minus {
                -product
            } else {
                product
            };
            if &divisor * &multiple == magnitude {
                multiplied += 1;
            }
            if divisor.sign() != Sign::Minus && multiple.sign() != Sign::Minus {
                non_negative += 1;
            }
            if divisor.sign() == Sign::NoSign
                || (BigInt::from(left) % &divisor == BigInt::from(0)
                    && BigInt::from(right) % &divisor == BigInt::from(0))
            {
                divides += 1;
            }
        }
        assert_eq!(
            (multiplied, divides, non_negative),
            (SWEEP.len(), SWEEP.len(), SWEEP.len())
        );

        let divisor = read(
            call(nvs_core_bigint_gcd::HELPER, &mut ctx, &[of(0), of(0)])
                .expect("two zeroes answer here"),
        );
        let multiple = read(
            call(nvs_core_bigint_lcm::HELPER, &mut ctx, &[of(0), of(0)])
                .expect("and answer here too"),
        );
        assert_eq!((divisor, multiple), (BigInt::from(0), BigInt::from(0)));
    }

    /// The two members the engine reaches by name rather than through the
    /// method table — this module's § *Decision: a registered member the engine
    /// reaches by name gets a descriptor field*. Both halves are asserted: the
    /// rosters [`crate::instance::descriptors`] derives the descriptor's
    /// `renderer` and `comparer` from name this class and these symbols, and
    /// [`address`] resolves each, which is the arm whose miss is a runtime
    /// panic rather than a link error.
    #[test]
    fn a_bigint_renders_and_compares_through_its_descriptor() {
        assert!(crate::registry::class_renders(NAME));
        assert!(crate::registry::implements_comparable(NAME));
        assert_eq!(
            crate::registry::render_symbol(NAME),
            Some("nvs_core_bigint_to_string")
        );
        assert_eq!(
            crate::registry::class(NAME).and_then(crate::registry::compare_member),
            Some("nvs_core_bigint_compare_to")
        );
        assert!(address("nvs_core_bigint_to_string").is_some());
        assert!(address("nvs_core_bigint_compare_to").is_some());

        let mut ctx = Ctx::buffered();
        let rendered = call(nvs_core_bigint_to_string::HELPER, &mut ctx, &[of(-42)])
            .expect("every value renders");
        assert_eq!(rendered.as_text(), Some("-42"));
        released(rendered);
        let order = call(
            nvs_core_bigint_compare_to::HELPER,
            &mut ctx,
            &[of(2), of(10)],
        )
        .expect("every pair compares");
        assert_eq!(order.as_int(), Some(-1));
    }
}
