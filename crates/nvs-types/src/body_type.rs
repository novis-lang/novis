//! `rule:security/response-body-is-one-typed-member`'s check of a call to
//! `Core\Response::sendBytes`: a `tainted` body is refused where a browser may
//! run it.
//!
//! The sibling of [`crate::html_attributes`]: a `Core` call the compiler knows
//! by name, reached from the static-call hook in [`crate::expr::calls`].
//!
//! The body parameter is neutral, because an uploaded image is data. Whether
//! the body is data or a program depends on the content type beside it, which
//! no mark on one parameter can say. So this reads the content type:
//!
//! * a constant that no browser runs, such as `image/png`: any body.
//! * a constant that a browser runs ([`runs`]), such as `text/html`: a
//!   `tainted` body does not compile.
//! * a value whose type is a set of constants, such as
//!   `'image/png'|'image/jpeg'`: every one is asked, and one that runs refuses.
//! * any other value: a `tainted` body does not compile, because nothing here
//!   can say what the browser does with it.
//!
//! A method reference needs no check. Its type takes a plain `bytes`, so a
//! `tainted` body never reaches it.

use nvs_diagnostics::Span;
use nvs_hir::QName;
use nvs_syntax::ast::{CallArgs, Expr};

use crate::Env;
use crate::defaults::{ConstArg, literal_default};
use crate::expr_table::ArgSlot;
use crate::ty::{Ty, TypeId};

/// The declaring class and the member.
const OWNER: &str = r"Core\Response";
const MEMBER: &str = "sendBytes";

/// The check, at a resolved static call. `arg_types` and `slots` are the
/// call's own, one per written argument.
pub(crate) fn check_call(
    owner: &QName,
    member: &str,
    args: &CallArgs,
    arg_types: &[TypeId],
    slots: &[ArgSlot],
    env: &mut Env<'_>,
) {
    if member != MEMBER || owner.as_str() != OWNER {
        return;
    }
    let CallArgs::List(list) = args else {
        return;
    };
    let filling = |param: usize| {
        let at = slots
            .iter()
            .position(|slot| *slot == ArgSlot::Param(param))?;
        Some((&list.get(at)?.value, *arg_types.get(at)?))
    };
    let Some((body, body_ty)) = filling(0) else {
        return;
    };
    if !crate::expr::quals::carries_tainted(body_ty, env.interner) {
        return;
    }
    let types = filling(1).and_then(|(value, ty)| constants(value, ty, env));
    let refused = match &types {
        Some(types) => match types.iter().find(|written| runs(written)) {
            Some(written) => Some(written.as_str()),
            None => return,
        },
        None => None,
    };
    report(body.span, body_ty, refused, env);
}

/// Every text `value` can be, when it is a constant or its type is a set of
/// constants, and `None` for any other value.
fn constants(value: &Expr, ty: TypeId, env: &mut Env<'_>) -> Option<Vec<String>> {
    let string = env.interner.intern(Ty::String);
    if let Some(ConstArg::Str(text)) = literal_default(value.unparenthesized(), string, env) {
        return Some(vec![text]);
    }
    let single = |ty: TypeId| match env.interner.get(ty) {
        Ty::SingleValueString(text) => Some(text.to_string()),
        _ => None,
    };
    match env.interner.get(ty) {
        Ty::Union(members) => members.iter().copied().map(single).collect(),
        _ => single(ty).map(|text| vec![text]),
    }
}

/// Whether a browser may run a body of this content type, or apply it to a
/// page: HTML, every XML type (SVG among them, and any XML can have a script
/// element), scripts, style sheets and the type that contains other bodies.
/// A text that is no `type/subtype` counts too, because a browser then chooses
/// for itself.
fn runs(content_type: &str) -> bool {
    let essence = content_type
        .split([';', ','])
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    let Some((kind, subtype)) = essence.split_once('/') else {
        return true;
    };
    if kind.is_empty() || subtype.is_empty() || content_type.contains(',') {
        return true;
    }
    kind == "multipart"
        || matches!(
            subtype,
            "html" | "xml" | "xsl" | "css" | "jscript" | "livescript"
        )
        || subtype.ends_with("+xml")
        || subtype.contains("javascript")
        || subtype.contains("ecmascript")
        || subtype.contains('*')
}

/// `E0401` at the body, with the ways to send it.
fn report(at: Span, body_ty: TypeId, content_type: Option<&str>, env: &mut Env<'_>) {
    let bytes = env.interner.intern(Ty::Bytes);
    let Some(diag) = crate::expr::assign::mismatch(at, bytes, body_ty, env) else {
        return;
    };
    let help = match content_type {
        Some(content_type) => format!(
            "a browser runs a `{content_type}` body, so it cannot be `tainted`. To show a \
             visitor's file as a download, use `application/octet-stream`. If you know the body \
             is safe, write `Core\\Taint::assertTrustedBytes($body, $reason)` with the reason"
        ),
        None => "a `tainted` body needs a content type the compiler can read. Write it as text in \
                 the call, such as `'image/png'`, or give the variable a type with each allowed \
                 value, such as `'image/png'|'image/jpeg'`"
            .to_owned(),
    };
    env.diags.report(diag.with_help(help));
}

#[cfg(test)]
mod tests {
    use super::runs;

    /// Every spelling of a type a browser runs is found, and a data type is not.
    #[test]
    fn a_type_a_browser_runs_is_found_in_every_spelling() {
        for written in [
            "text/html",
            "TEXT/HTML; charset=utf-8",
            " text/html",
            "text/html;charset=utf-8",
            "application/xhtml+xml",
            "image/svg+xml",
            "application/xml",
            "text/xml",
            "application/rss+xml",
            "text/xsl",
            "text/css",
            "text/javascript",
            "application/x-javascript",
            "application/ecmascript",
            "multipart/x-mixed-replace; boundary=a",
            "image/png, text/html",
            "*/*",
            "text",
            "",
        ] {
            assert!(runs(written), "`{written}` runs in a browser");
        }
        for written in [
            "image/png",
            "image/jpeg",
            "text/plain; charset=utf-8",
            "text/csv",
            "text/markdown",
            "application/json",
            "application/pdf",
            "application/octet-stream",
            "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        ] {
            assert!(!runs(written), "`{written}` is data");
        }
    }
}
