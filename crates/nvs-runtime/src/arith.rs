//! The arithmetic rows compiled code cannot spell as a machine instruction.
//!
//! Every other operator in
//! `rule:types/arithmetic`'s table is
//! one or two Cranelift instructions, so `nvs-codegen` emits it inline and
//! this module does not exist for it. `**` over two `float`s is the exception:
//! there is no `fpow` instruction on any target Cranelift supports and no
//! `LibCall::Pow` to defer to either, so the row has to be a call to something,
//! and the something is here.
//!
//! It is **not** an `nvs_ir::Helper`. `rule:errors/propagation`'s helper convention is
//! `(ctx, args, out) -> status` over a stack slot of tagged [`crate::Value`]s,
//! which would spend two tagged stores, a slot read-back and a status branch on
//! an operation that cannot fail and whose operand representation is already
//! statically known at the emit site. The direct two-`f64` call below is the
//! same choice — and for the same reason — that
//! [`crate::nvs_str_eq`] makes for a `string` pair.
//! `nvs_codegen::emit`'s own module doc records the decision.

/// `**` over two `float`s — `rule:types/arithmetic`'s "either operand a `float`" row.
///
/// Exactly [`f64::powf`], which is IEEE 754's `pow` and therefore PHP's own
/// answer: PHP's `**` on two floats is C's `pow`, including its edge cases
/// (`0.0 ** -1.0` is `INF`, `(-8.0) ** (1.0/3.0)` is `NaN`, `x ** 0.0` is `1.0`
/// for every `x` including `NaN`). Total — it raises nothing and returns no
/// status — which is why it is a plain call and not a helper.
#[expect(
    unsafe_code,
    reason = "compiled code calls this by symbol name, so it cannot be mangled"
)]
#[deny(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::unreachable,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects
)]
#[unsafe(no_mangle)]
pub extern "C" fn nvs_float_pow(base: f64, exponent: f64) -> f64 {
    base.powf(exponent)
}

#[cfg(test)]
mod tests {
    #[expect(
        unsafe_code,
        reason = "the declaration compiled code uses: two `f64`s in and one out, by the symbol"
    )]
    // SAFETY: the one definition of the symbol in this program is `super::nvs_float_pow`, whose
    // signature this is.
    unsafe extern "C" {
        safe fn nvs_float_pow(base: f64, exponent: f64) -> f64;
    }

    /// The symbol is the function: called by its name, it returns what `powf` returns, with the
    /// base first.
    #[test]
    fn the_symbol_raises_its_first_argument_to_its_second() {
        assert_eq!(nvs_float_pow(2.0, 3.0).to_bits(), 8.0_f64.to_bits());
        assert_eq!(nvs_float_pow(3.0, 2.0).to_bits(), 9.0_f64.to_bits());
        assert_eq!(nvs_float_pow(0.0, -1.0).to_bits(), f64::INFINITY.to_bits());
        assert_eq!(nvs_float_pow(f64::NAN, 0.0).to_bits(), 1.0_f64.to_bits());
        assert!(nvs_float_pow(-8.0, 1.0 / 3.0).is_nan());
    }
}
