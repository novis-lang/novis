//! `rule:core-classes/ignore-case-folds-and-by-letter-lowercases`'s compile-time
//! check of a `Core\Str` call: `ignoreCase: true` and `ignoreCaseByLetter: true`
//! written together do not compile (`E1025`).
//!
//! The sibling of [`crate::html_attributes`], reached from the same static-call
//! hook in [`crate::expr::calls`]. Only a literal `true` on both is reported.
//! Where either is computed, the member throws the same error when the call
//! runs, before it reads the text.

use nvs_diagnostics::{Diagnostic, code};
use nvs_hir::QName;
use nvs_syntax::ast::{CallArgs, ExprKind};

use crate::{Env, span_text};

/// The declaring class.
const OWNER: &str = r"Core\Str";

/// The two options, as the registry rows declare them.
const FOLD: &str = "ignoreCase";
const LETTER: &str = "ignoreCaseByLetter";

/// `E1025` at a resolved static call of `Core\Str`. The class's only
/// anonymous-object arguments are option bags, so each one written is read.
pub(crate) fn check_call(owner: &QName, args: &CallArgs, env: &mut Env<'_>) {
    let CallArgs::List(list) = args else {
        return;
    };
    if owner.to_string() != OWNER {
        return;
    }
    for arg in list {
        let ExprKind::AnonObject(fields) = &arg.value.kind else {
            continue;
        };
        let literal_true = |name: &str, env: &Env<'_>| {
            fields.iter().find(|field| {
                span_text(env.src, field.name) == name
                    && matches!(field.value.unparenthesized().kind, ExprKind::Bool(true))
            })
        };
        let (Some(_), Some(letter)) = (literal_true(FOLD, env), literal_true(LETTER, env)) else {
            continue;
        };
        env.diags.report(
            Diagnostic::error(
                code::E_BOTH_CASE_OPTIONS,
                "`ignoreCase` and `ignoreCaseByLetter` cannot both be `true`",
            )
            .with_primary(letter.span, "the second case option")
            .with_help(
                "`ignoreCase` treats `ß` and `SS` as equal, and `ignoreCaseByLetter` does not. \
                 Delete one of them",
            ),
        );
    }
}
