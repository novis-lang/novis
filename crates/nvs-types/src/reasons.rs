//! `rule:core-classes/html-to-source`'s second sentence: the `Core` members whose
//! written **reason** has to be in the source, and the hook that refuses one that
//! is not.
//!
//! The sibling of [`crate::intrinsics`], [`crate::links`], [`crate::retrieval`]
//! and [`crate::program`] — a `Core` call the compiler knows by name — reached
//! from the same two places in [`crate::expr::calls`] and matched the same way,
//! nominally against the *declaring* class rather than against what the site
//! spelled.
//!
//! # What is decided here
//!
//! * **It is the one pass that refuses an argument for being dynamic**, which
//!   is exactly what [`crate::intrinsics`] forbids itself under
//!   `rule:expressions/preparation-preserves-behaviour`. The two look alike and
//!   are opposites: an intrinsic reads a literal where there is one and says
//!   nothing where there is not, because the runtime would still have accepted
//!   it. A reason is the other case — the runtime accepts *any* string, and the
//!   whole content of the rule above is that a human wrote this one — so the
//!   rule cannot be one the runtime also makes, and lives here rather than on
//!   that roster.
//! * **A `const` is written in the code.** The test is that the argument *folds*,
//!   through the decoders every other compile-time read of a string uses, so
//!   `const string WHY = "…";` passes and `$why` does not — see [`folded_str`],
//!   which is the one place the two are joined. That is the shape the hatch
//!   wants: a long justification
//!   pulled out to a named constant is still greppable and still at the site
//!   in every way a reader cares about, which is `Core\Secret::reveal`'s own
//!   position on the same question.
//! * **A reason holds at least one letter or digit.** An empty text, spaces
//!   or punctuation alone are refused here under the same code, because a
//!   reason nobody wrote words in is a reason nobody wrote. The bodies in
//!   `nvs_stdlib::html` throw on the same test, so a call that reaches them by
//!   a door this pass cannot see is refused too. "Letter or digit" is
//!   [`char::is_alphanumeric`], so a reason in any script passes.
//! * **A method reference to a row does not compile** ([`refuse_method_ref`]).
//!   A call through a `callable` writes no argument at the site, so the
//!   reason would be computed by whoever calls it. The cost is one compare of
//!   the member name per method reference, and nothing at run time.
//! * **The roster is closed and each row owes a rule.** Its rows are
//!   `Core\Html::toSource` and `Core\Html::fromSource`, the two written doors
//!   of one rule. `Core\Taint::assertTrusted` and `Core\Secret::reveal` are the
//!   obvious neighbours and are deliberately *not* added on the strength of the
//!   resemblance: each is its own rule's decision to make, and widening this to
//!   "every parameter named `$reason`" is the open extension point `rule:expressions/intrinsic-list-is-closed`
//!   refuses for the sibling table.
//! * **The reason is found through the parameter it fills**, which
//!   [`crate::expr::args::check_args_typed`] already worked out, so `reason:`
//!   is read wherever it was written and the roster carries no second spelling
//!   of a name the registry publishes
//!   (`rule:core-api/parameters-are-callable-by-name`). A
//!   `Core\Html::toSource(...$pair)` fills the parameter with nothing this
//!   pass can see — and needs no answer here, because a `...` into a member
//!   that declares no variadic tail is refused where it is mapped.

use nvs_diagnostics::{Diagnostic, Span, code};
use nvs_hir::QName;
use nvs_syntax::ast::{CallArgs, Expr};

use crate::defaults::ConstArg;
use crate::expr::args::argument_filling;
use crate::expr_table::ArgSlot;
use crate::{Ctx, Env};

/// One row: a member, and which of its parameters is the written reason.
struct Reason {
    /// The *declaring* class, fully qualified.
    owner: &'static str,
    /// The member's own name.
    member: &'static str,
    /// The parameter holding the reason — a receiver is not one, exactly as
    /// [`crate::intrinsics`]' `at` does not count one. The call's own mapping
    /// turns it into the written argument, so a `reason:` written anywhere
    /// fills it.
    at: usize,
}

/// `rule:core-classes/html-to-source`'s two members, and every future row that earns its own section.
static REASONS: &[Reason] = &[
    Reason {
        owner: r"Core\Html",
        member: "toSource",
        at: 1,
    },
    Reason {
        owner: r"Core\Html",
        member: "fromSource",
        at: 1,
    },
];

/// Refuses a written reason that is not written directly in the code — the hook both call
/// sites in [`crate::expr::calls`] reach beside [`crate::intrinsics::check_call`],
/// after the target has resolved.
pub(crate) fn check_call(
    owner: &QName,
    member: &str,
    args: &CallArgs,
    slots: &[ArgSlot],
    ctx: &Ctx<'_>,
    env: &mut Env<'_>,
) {
    // The member name first, and the owner only after it matches. This runs at
    // every resolved call in the program and `QName` has no borrowed spelling
    // to compare against, so ordering the test this way is the difference
    // between one allocation per call site and one per `toSource`.
    if !REASONS.iter().any(|row| row.member == member) {
        return;
    }
    let owner = owner.to_string();
    let Some(row) = REASONS
        .iter()
        .find(|row| row.owner == owner && row.member == member)
    else {
        return;
    };
    let CallArgs::List(list) = args else {
        return;
    };
    let Some(written) = argument_filling(row.at, list, slots).map(|arg| &arg.value) else {
        // Nothing fills the reason's parameter: a call too short to have
        // written it, which is the arity check's refusal and already made, or
        // a `...` this member has no variadic tail for, refused where it was
        // mapped.
        return;
    };
    let span = written.span;
    if let Some(ConstArg::Str(text)) = folded_str(written, ctx, env) {
        if !has_a_word(&text) {
            env.diags.report(
                Diagnostic::error(
                    code::E_REASON_NOT_WRITTEN_DIRECTLY,
                    format!(
                        "`{owner}::{member}`'s reason must contain at least one letter or digit"
                    ),
                )
                .with_primary(span, "this reason has no letter or digit")
                .with_help(
                    "write a few words that explain to a reader why this call is safe, \
                     such as \"a template file that ships with the program\"",
                ),
            );
        }
        return;
    }
    env.diags.report(
        Diagnostic::error(
            code::E_REASON_NOT_WRITTEN_DIRECTLY,
            format!("`{owner}::{member}`'s reason must be a string written directly in the code"),
        )
        .with_primary(span, "written here")
        .with_help(
            "the reason explains to a reader why this unchecked call is safe. A person must \
             write it, so it cannot be computed. A `const` that contains the text is also \
             written in the code, so it compiles",
        ),
    );
}

/// Whether a reason holds at least one letter or digit, in any script. The
/// bodies in `nvs_stdlib::html` make the same test at run time.
fn has_a_word(text: &str) -> bool {
    text.chars().any(char::is_alphanumeric)
}

/// Refuses a method reference to a member of [`REASONS`], and returns `true`
/// when it did. A call through the `callable` writes no reason at its site,
/// so the reason the member receives is computed by the caller. Reached from
/// [`crate::expr::calls`]' check of every method reference, with the
/// *declaring* class, before the member's parameters are read.
pub(crate) fn refuse_method_ref(
    owner: &QName,
    member: &str,
    span: Span,
    env: &mut Env<'_>,
) -> bool {
    if !REASONS.iter().any(|row| row.member == member) {
        return false;
    }
    let owner = owner.to_string();
    if !REASONS
        .iter()
        .any(|row| row.owner == owner && row.member == member)
    {
        return false;
    }
    env.diags.report(
        Diagnostic::error(
            code::E_REASON_NOT_WRITTEN_DIRECTLY,
            format!("`{owner}::{member}` cannot be used as a method reference"),
        )
        .with_primary(span, "the reason would not be written at the call")
        .with_help(format!(
            "`{owner}::{member}` needs a reason written in the code at each call. Call it \
             directly, inside an anonymous function if you need a `callable`"
        )),
    );
    true
}

/// One expression folded as a `string`: the literal decoder
/// [`crate::intrinsics`] and [`crate::links`] both reach, **and** the class
/// constant they do not.
///
/// The second half is the whole of what "a `const` is written in the code" means,
/// and it is [`crate::defaults::fold_const_reference`] rather than the
/// signature-collection sibling: this runs in the checking pass, so the
/// constant is in hand with the value a *read* of it would inline, which is
/// what makes the reason a reader greps for and the reason that compiles the
/// same text.
pub(crate) fn folded_str(expr: &Expr, ctx: &Ctx<'_>, env: &mut Env<'_>) -> Option<ConstArg> {
    let declared = env.interner.intern(crate::ty::Ty::String);
    crate::defaults::literal_default(expr, declared, env)
        .or_else(|| crate::defaults::fold_const_reference(expr, ctx, env))
}
