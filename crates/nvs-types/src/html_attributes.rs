//! `rule:core-classes/html-attributes`'s three compile-time checks of a call to
//! `Core\Html::attributes`. The first is made at `mergeAttributes` too.
//!
//! The sibling of [`crate::reasons`]: a `Core` call the compiler knows by name,
//! reached from the static-call hook in [`crate::expr::calls`] and matched
//! against the declaring class.
//!
//! * **A `tainted` key of a literal map does not compile (`E0401`).** A name
//!   picks what the value is: under `x-init` or `@click` a framework runs it as
//!   code. So a name is a sink (`rule:security/sink-predicate`), and only the
//!   value is laundered. An array's type records no qualifier on its keys, so
//!   the keys are read where they are written, a `mixed` one is refused as a
//!   `tainted` one is, and a map in a variable is not
//!   refused. The rule states that bound.
//! * **A literal entry that would throw does not compile (`E1023`).** Each
//!   entry of a map written as an array literal, whose key is a literal, is
//!   checked by `nvs_stdlib::html::literal_fault`, the checks the run makes.
//!   So the message is the one the call would throw, and the checks have one
//!   home. A computed key or value is checked when the call runs, and nothing
//!   is said about it here.
//! * **`allowAnyUrl` is a literal, and never over a tainted map (`E1024`).**
//!   The option writes a `javascript:` URL, so a reader must see it at the
//!   call: a computed value does not compile. With `true`, a map whose type
//!   carries `tainted` does not compile, because a visitor's `javascript:`
//!   link is the attack the default stops. A map written as a literal has the
//!   tainted type of its laundering parameter, so its entries' own types are
//!   read instead ([`crate::expr::args::literal_entries_carry_taint`]).

use nvs_diagnostics::{Diagnostic, Span, code};
use nvs_hir::QName;
use nvs_stdlib::html::{LiteralKey, LiteralValue, literal_fault};
use nvs_syntax::ast::{Arg, ArrayItem, CallArgs, Expr, ExprKind};

use crate::defaults::{ConstArg, literal_default};
use crate::expr::args::literal_entries_carry_taint;
use crate::expr::quals::{carries_tainted, carries_unchecked};
use crate::expr_table::ArgSlot;
use crate::ty::{Ty, TypeId};
use crate::{Env, span_text};

/// The declaring class and the member.
const OWNER: &str = r"Core\Html";
const MEMBER: &str = "attributes";

/// The member whose sets become the map of [`MEMBER`].
const MERGE: &str = "mergeAttributes";

/// The option's name, as the registry row declares it.
const ALLOW_ANY_URL: &str = "allowAnyUrl";

/// Every check, at a resolved static call. `arg_types` and `slots` are the
/// call's own, one per written argument.
pub(crate) fn check_call(
    owner: &QName,
    member: &str,
    args: &CallArgs,
    arg_types: &[TypeId],
    slots: &[ArgSlot],
    env: &mut Env<'_>,
) {
    if !matches!(member, MEMBER | MERGE) || owner.as_str() != OWNER {
        return;
    }
    let CallArgs::List(list) = args else {
        return;
    };
    for arg in list {
        refuse_tainted_names(&arg.value, env);
    }
    if member == MERGE {
        return;
    }
    let map = filling(0, list, slots, arg_types);
    if let Some((arg, _)) = map
        && let ExprKind::ArrayLiteral(items) = &arg.value.unparenthesized().kind
    {
        for item in items {
            check_entry(item, env);
        }
    }
    let Some((bag, _)) = filling(1, list, slots, arg_types) else {
        return;
    };
    // A bag that is not written as `{...}` is refused where options are checked.
    let ExprKind::AnonObject(fields) = &bag.value.kind else {
        return;
    };
    let Some(field) = fields
        .iter()
        .find(|field| span_text(env.src, field.name) == ALLOW_ANY_URL)
    else {
        return;
    };
    let allowed = match field.value.unparenthesized().kind {
        ExprKind::Bool(allowed) => allowed,
        _ => {
            report_refused(
                field.value.span,
                "`allowAnyUrl` must be written as `true` or `false`",
                "computed here",
                env,
            );
            return;
        }
    };
    let Some((map, map_ty)) = map else {
        return;
    };
    let tainted = match &map.value.unparenthesized().kind {
        ExprKind::ArrayLiteral(items) => literal_entries_carry_taint(items, env),
        _ => carries_tainted(map_ty, env.interner),
    };
    if allowed && tainted {
        report_refused(
            field.value.span,
            "`allowAnyUrl: true` is not allowed with a map that may contain a `tainted` value",
            "a visitor's `javascript:` URL would be written",
            env,
        );
    }
}

/// `E0401` for each `tainted` key of a map written as a literal, and of a
/// literal spread into it. Text out of `mixed` is `tainted`, so a `mixed` key
/// is refused too. `value` is any argument of the call: one that is no array
/// literal has no key to read.
fn refuse_tainted_names(value: &Expr, env: &mut Env<'_>) {
    let ExprKind::ArrayLiteral(items) = &value.unparenthesized().kind else {
        return;
    };
    for item in items {
        let Some(key) = &item.key else {
            // A spread literal, or one map of a literal list passed as `...`.
            refuse_tainted_names(&item.value, env);
            continue;
        };
        let found = env
            .argument_element_types
            .get(&key.span)
            .and_then(|&ty| {
                if carries_tainted(ty, env.interner) {
                    Some(("tainted string".to_owned(), "this name is `tainted`"))
                } else if carries_unchecked(ty, env.interner) {
                    Some((
                        env.interner.describe(ty),
                        "this name can be text from outside the program",
                    ))
                } else {
                    None
                }
            });
        if let Some((found, label)) = found {
            env.diags.report(
                Diagnostic::error(
                    code::E_TYPE_MISMATCH,
                    format!("expected a `string` attribute name, found `{found}`"),
                )
                .with_primary(key.span, label)
                .with_help(
                    "the name decides what the browser or a framework does with the value. Under \
                     a name such as `x-init`, the value runs as code. Compare the name with your \
                     own list, for example with `match`, and use the name from the list",
                ),
            );
        }
    }
}

/// The argument that fills parameter `param`, with its type.
fn filling<'a>(
    param: usize,
    list: &'a [Arg],
    slots: &[ArgSlot],
    arg_types: &[TypeId],
) -> Option<(&'a Arg, TypeId)> {
    let at = slots
        .iter()
        .position(|slot| *slot == ArgSlot::Param(param))?;
    Some((list.get(at)?, *arg_types.get(at)?))
}

/// `E1023` for one entry of a literal map, when its key is a literal and the
/// run would throw on it.
fn check_entry(item: &ArrayItem, env: &mut Env<'_>) {
    if item.spread {
        return;
    }
    let Some(key) = &item.key else {
        return;
    };
    let string = env.interner.intern(Ty::String);
    let int = env.interner.intern(Ty::Int);
    let name = match literal_default(key, string, env) {
        Some(ConstArg::Str(name)) => Some(name),
        _ => None,
    };
    let index = match &name {
        Some(_) => None,
        None => match literal_default(key, int, env) {
            Some(ConstArg::Int(index)) => Some(index),
            _ => None,
        },
    };
    let written = match (&name, index) {
        (Some(name), _) => LiteralKey::Name(name),
        (None, Some(index)) => LiteralKey::Index(index),
        (None, None) => return,
    };
    let texts = literal_texts(&item.value, env);
    let value = match (&item.value.unparenthesized().kind, &texts) {
        (ExprKind::ArrayLiteral(_), Some(entries)) => {
            LiteralValue::List(entries.iter().map(Option::as_deref).collect())
        }
        (_, Some(entries)) => match entries.first() {
            Some(Some(text)) => LiteralValue::Text(text),
            _ => LiteralValue::Other,
        },
        (_, None) => LiteralValue::Other,
    };
    let Some(message) = literal_fault(&written, &value) else {
        return;
    };
    let span = match written {
        LiteralKey::Index(_) => key.span,
        LiteralKey::Name(_) => item.span,
    };
    env.diags.report(
        Diagnostic::error(code::E_ATTRIBUTE_LITERAL_INVALID, message)
            .with_primary(span, "the call would throw on this attribute")
            .with_help(
                "the map is written in the code, so this is checked before the program runs",
            ),
    );
}

/// The string literals of a value: one text for a string literal, each entry
/// of a list literal (`None` for one that is not a string literal), and
/// `None` for any other value.
fn literal_texts(value: &Expr, env: &mut Env<'_>) -> Option<Vec<Option<String>>> {
    let string = env.interner.intern(Ty::String);
    match &value.unparenthesized().kind {
        ExprKind::ArrayLiteral(items) => Some(
            items
                .iter()
                .map(|item| match item.spread || item.key.is_some() {
                    true => None,
                    false => match literal_default(&item.value, string, env) {
                        Some(ConstArg::Str(text)) => Some(text),
                        _ => None,
                    },
                })
                .collect(),
        ),
        _ => match literal_default(value, string, env) {
            Some(ConstArg::Str(text)) => Some(vec![Some(text)]),
            _ => None,
        },
    }
}

/// `E1024` at `span`.
fn report_refused(span: Span, message: &str, label: &str, env: &mut Env<'_>) {
    env.diags.report(
        Diagnostic::error(code::E_ALLOW_ANY_URL_REFUSED, message)
            .with_primary(span, label)
            .with_help(
                "without the option, `Core\\Html::attributes` leaves out every URL with an unsafe \
                 scheme. Use `allowAnyUrl: true` only with a map the program writes itself",
            ),
    );
}
