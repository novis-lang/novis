//! The infos, `I1xxx`: code that is correct and fast, with a clearer way to
//! write it.
//!
//! An info is `Severity::Info`. It never changes `nvs check`'s exit status,
//! and its fix gives the same result, so `nvs check --fix` applies it.
//!
//! A new code here takes the highest number in this file plus one, never a
//! hole: a hole is a retired number. A code outside `I1xxx` fails the
//! crate's tests.

codes! {
    range = "I1";

    /// A form the table of cheaper forms compiles as its fast form, silently,
    /// where the fast form is also the clearer way to write it
    /// (`rule:expressions/a-cheaper-form-with-the-same-result-is-compiled-or-named`).
    /// `nvs_ir::forms::warnings` raises it from the forms the lowering and
    /// the forms pass applied, for `nvs check` and for the editor. Its one fix
    /// is the fast form's text.
    pub const I_CLEARER_FORM: Code = Code::new("I1001").card(
        "A clearer form of this code exists. It gives the same result. The compiler already \
         runs the faster form, so this program is already fast. The fix replaces the code with \
         the clearer form, and `nvs check --fix` applies it.",
    );
}
