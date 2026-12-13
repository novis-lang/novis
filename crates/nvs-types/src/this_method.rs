//! `rule:classes/this-method-names-the-method-that-contains-it`:
//! `Core\Reflect::thisMethod()` is replaced while compiling by the name of the
//! method whose body contains the call.
//!
//! The name is [`crate::Env::this_method`], which `crate::check`'s
//! `check_method` sets for the body it checks. An anonymous function's body is
//! checked with the same [`crate::Env`], so it gives the name of the method it
//! is written in, as `self::class` gives that method's class. A method an
//! `extend` block adds and an interface method with a body pass through
//! `check_method` too, so each gives its own name.
//!
//! The name is an `Env` field and not a `Ctx` field because `Ctx` is built
//! by hand at about twenty-five sites, and an anonymous function's body
//! inherits an `Env` field with no extra code. If a body is ever checked where
//! the `Env` field is wrong, the fallback is a `Ctx` field set everywhere
//! `in_constructor` is.
//!
//! Every other place sees `None` and reports `E1026`: a script's own code, a
//! property's default value and hook, a constant's value and an attribute
//! argument. A hook is not a method, and a name such as `get` would be a name
//! no method has. The method reference `Core\Reflect::thisMethod`, written
//! with no `()`, is `E1026` too: a callable runs where it is called, so the
//! call site no longer names the method.
//!
//! The answer goes into the table under the call's own span
//! ([`crate::expr_table::ExprTypeTable::record_this_method`]), and `nvs-ir`
//! lowers it to a string constant and no call. The member's symbol only
//! throws, as `Core\Path::thisFile`'s does ([`crate::paths::fold_this`] is the
//! model).
//!
//! **Cost:** one `String` per call site in the checked unit's table, freed
//! with it, and nothing per request: the call is a string constant, the same
//! as a string written in quotes.

use nvs_diagnostics::{Diagnostic, code};
use nvs_hir::QName;
use nvs_syntax::ast::{CallArgs, ClassTarget, Expr, ExprKind, MemberName};

use crate::{Ctx, Env, span_text};

/// Whether `member` of `owner` is `Core\Reflect::thisMethod`, the call [`fold`]
/// replaces with a method's name.
pub(crate) fn is_this_method(owner: &QName, member: &str) -> bool {
    owner.as_str() == r"Core\Reflect" && member == "thisMethod"
}

/// Records the name of the method that contains `call` under the call's own
/// span, or reports `E1026` where no method contains it and at the callable
/// form.
pub(crate) fn fold(call: &Expr, args: &CallArgs, env: &mut Env<'_>) {
    let callable = matches!(args, CallArgs::MethodRef);
    match env.this_method.as_deref() {
        Some(name) if !callable => {
            let name = name.to_owned();
            env.exprs.record_this_method(call.span, name);
        }
        _ => report(call, callable, env),
    }
}

/// Reports `E1026` and returns `true` when `expr` is a written
/// `Core\Reflect::thisMethod()` call at a place the expression checker does
/// not reach: a constant's value, a property's default value and an attribute
/// argument. Each of those places has its own error for a call, and this one
/// comes first, because it says what to write instead.
pub(crate) fn refuse_written(expr: &Expr, ctx: &Ctx<'_>, env: &mut Env<'_>) -> bool {
    let call = expr.unparenthesized();
    let ExprKind::StaticCall {
        class: ClassTarget::Name(class),
        method: MemberName::Ident(member),
        args,
        ..
    } = &call.kind
    else {
        return false;
    };
    if span_text(env.src, *member) != "thisMethod" {
        return false;
    }
    let owner = crate::core_lib::resolve_ref_in(
        span_text(env.src, class.span),
        ctx.namespace,
        ctx.imports,
        env.symbols,
    );
    if !is_this_method(&owner, "thisMethod") {
        return false;
    }
    report(call, matches!(args, CallArgs::MethodRef), env);
    true
}

/// `E1026`, at a call [`fold`] has no method name for.
fn report(call: &Expr, callable: bool, env: &mut Env<'_>) {
    let (message, label, help) = if callable {
        (
            "`Core\\Reflect::thisMethod` cannot be used as a method reference",
            "the name is written in place of the call while compiling",
            "call `Core\\Reflect::thisMethod()` inside the method, and store the string it returns",
        )
    } else {
        (
            "`Core\\Reflect::thisMethod()` is not inside a method body",
            "no method contains this call",
            "write the name as a string in quotes here",
        )
    };
    env.diags.report(
        Diagnostic::error(code::E_THIS_METHOD_OUTSIDE_A_METHOD, message)
            .with_primary(call.span, label)
            .with_help(help),
    );
}
