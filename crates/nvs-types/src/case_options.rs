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
use nvs_syntax::ast::{CallArgs, Expr, ExprKind};

use crate::defaults::ConstArg;
use crate::expr_table::ExprInfo;
use crate::{Ctx, Env, span_text};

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
    if owner.as_str() != OWNER {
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

/// `W1040` at a `==` or `!=` between a `Core\Str::lower`, `upper` or `fold`
/// call and a string that the same member changes: `lower($x) ==
/// "Admin"` is never `true`, and `lower($x) != "Admin"` is always `true`.
/// The string is a literal or a class constant that folds to one
/// ([`written_text`]). Each mapping returns its own result unchanged, so a
/// string that is not its own mapping is never the call's result. The message
/// names the result of the operator written, which `not_equal` says. The
/// warning has no fix, because the intended string is not known.
///
/// **What it spends:** checking time only, one mapping of the string per
/// matched comparison, and one constant lookup where the other side is a
/// class constant.
pub(crate) fn check_mapped_literal(
    lhs: &Expr,
    rhs: &Expr,
    not_equal: bool,
    ctx: &Ctx<'_>,
    env: &mut Env<'_>,
) {
    let result = if not_equal {
        "always true"
    } else {
        "never true"
    };
    for (call, literal) in [(lhs, rhs), (rhs, lhs)] {
        let Some(ExprInfo::Call(resolved)) = env.exprs.lookup(call.unparenthesized().span) else {
            continue;
        };
        if resolved.class.as_str() != OWNER
            || !matches!(call.unparenthesized().kind, ExprKind::StaticCall { .. })
        {
            continue;
        }
        let member = resolved.method.clone();
        let Some(text) = written_text(literal, ctx, env) else {
            continue;
        };
        let Some(mapped) = nvs_stdlib::str::case_mapped_text(&member, &text) else {
            continue;
        };
        if mapped == text {
            continue;
        }
        let what = mapped_what(&member);
        env.diags.report(
            Diagnostic::warning(
                code::W_MAPPED_NEVER_EQUALS_LITERAL,
                format!("`Core\\Str::{member}` never returns this string, so the comparison is {result}"),
            )
            .with_primary(literal.span, format!("this string is not {what}"))
            .with_help(format!(
                "`Core\\Str::{member}` returns `{mapped}` for this string. Compare with the string it returns"
            )),
        );
    }
}

/// The text of a string literal, or of a class constant that folds to a
/// `string` with [`crate::reasons::folded_str`], which is the value a read of
/// it inlines. `None` for any other expression.
fn written_text(expr: &Expr, ctx: &Ctx<'_>, env: &mut Env<'_>) -> Option<String> {
    let expr = expr.unparenthesized();
    if let ExprKind::Str(span) = expr.kind {
        return Some(crate::string_lit::cook_string_literal(env.src, span));
    }
    if !matches!(expr.kind, ExprKind::ClassConstAccess { .. }) {
        return None;
    }
    match crate::reasons::folded_str(expr, ctx, env)? {
        ConstArg::Str(text) => Some(text),
        _ => None,
    }
}

/// How a mapping's result is described: "lower case", "upper case", "folded".
fn mapped_what(member: &str) -> &'static str {
    match member {
        "lower" => "lower case",
        "upper" => "upper case",
        _ => "folded",
    }
}

/// The search members `W1040` reads beside `==`: each returns a `bool`, and
/// each is `false` for a needle that never occurs in its subject.
const SEARCHES: [&str; 3] = ["contains", "startsWith", "endsWith"];

/// `W1040` at `Core\Str::contains`, `startsWith` or `endsWith` whose subject
/// is a `lower`, `upper` or `fold` call and whose needle is a string literal,
/// or a class constant that folds to one, that the same member changes, with
/// no option bag: `contains(lower($x),
/// "Admin")` is always `false`. Each mapping returns a string that it keeps
/// unchanged, and keeps every part of it, so a literal that is not its own
/// mapping is never part of the call's result. A call with an option bag is
/// not read, because a case option can find the literal.
///
/// A search over two mapped strings has no `I1001`: the forms table holds
/// only same-result rows, and `contains(lower(a), lower(b))` tests grapheme
/// boundaries in the lowered text, which the option does not
/// (`rule:core-classes/ignore-case-folds-and-by-letter-lowercases`).
///
/// **What it spends:** checking time only, one mapping of the literal per
/// matched call.
pub(crate) fn check_mapped_search(
    owner: &QName,
    name: &str,
    args: &CallArgs,
    ctx: &Ctx<'_>,
    env: &mut Env<'_>,
) {
    let CallArgs::List(list) = args else {
        return;
    };
    if owner.as_str() != OWNER || !SEARCHES.contains(&name) {
        return;
    }
    let [subject, needle] = list.as_slice() else {
        return;
    };
    if [subject, needle]
        .iter()
        .any(|arg| arg.name.is_some() || arg.spread || arg.inout)
    {
        return;
    }
    let call = subject.value.unparenthesized();
    let Some(ExprInfo::Call(resolved)) = env.exprs.lookup(call.span) else {
        return;
    };
    if resolved.class.as_str() != OWNER || !matches!(call.kind, ExprKind::StaticCall { .. }) {
        return;
    }
    let member = resolved.method.clone();
    let Some(text) = written_text(&needle.value, ctx, env) else {
        return;
    };
    let Some(mapped) = nvs_stdlib::str::case_mapped_text(&member, &text) else {
        return;
    };
    if mapped == text {
        return;
    }
    let option = match &*member {
        "lower" => format!(" Or search the original string with `{{ {LETTER}: true }}`."),
        "fold" => format!(" Or search the original string with `{{ {FOLD}: true }}`."),
        _ => String::new(),
    };
    env.diags.report(
        Diagnostic::warning(
            code::W_MAPPED_NEVER_EQUALS_LITERAL,
            format!(
                "the result of `Core\\Str::{member}` never contains this string, so \
                 `Core\\Str::{name}` is always false"
            ),
        )
        .with_primary(
            needle.value.span,
            format!("this string is not {}", mapped_what(&member)),
        )
        .with_help(format!(
            "`Core\\Str::{member}` returns `{mapped}` for this string. Search for the string it \
             returns.{option}"
        )),
    );
}

#[cfg(test)]
mod tests {
    use nvs_diagnostics::{Diagnostics, SourceMap, code};
    use nvs_hir::resolve_file;
    use nvs_syntax::parse_file;

    use crate::ty::TypeInterner;

    fn check_src(src: &str) -> Diagnostics {
        let mut map = SourceMap::new();
        let file = map.add("t.nvs", src);
        let mut diags = Diagnostics::new();
        let stmts = parse_file(map.file(file), &mut diags);
        assert!(!diags.has_errors(), "fixture failed to parse: {diags:?}");
        let module = resolve_file(&stmts, map.file(file), &mut diags);
        assert!(!diags.has_errors(), "fixture failed to resolve: {diags:?}");
        let mut interner = TypeInterner::new();
        let mut exprs = crate::expr_table::ExprTypeTable::new();
        crate::check::check_program(
            &[crate::ProgramFile {
                src: map.file(file),
                stmts: &stmts,
            }],
            &module,
            &mut interner,
            &mut exprs,
            &mut diags,
        );
        diags
    }

    /// The `W1040` messages of one comparison, written inside a method.
    fn messages(comparison: &str) -> Vec<String> {
        let diags = check_src(&format!(
            "<?nvs\nfinal class T {{\n    public static function m(string $x): bool {{\n        \
             return {comparison};\n    }}\n}}\n"
        ));
        diags
            .iter()
            .filter(|d| d.code == Some(code::W_MAPPED_NEVER_EQUALS_LITERAL))
            .map(|d| d.message.clone())
            .collect()
    }

    /// `==` against a string the mapping changes is never true, and `!=` is
    /// always true. The message says which.
    // covers: tools:cli/nvs-check
    #[test]
    fn w1040_names_the_result_of_the_operator_it_was_given() {
        let equal = messages(r#"Core\Str::lower($x) == "Admin""#);
        assert_eq!(equal.len(), 1, "{equal:?}");
        assert!(
            equal[0].ends_with("the comparison is never true"),
            "{equal:?}"
        );

        let not_equal = messages(r#""Admin" != Core\Str::lower($x)"#);
        assert_eq!(not_equal.len(), 1, "{not_equal:?}");
        assert!(
            not_equal[0].ends_with("the comparison is always true"),
            "{not_equal:?}"
        );
    }

    /// A class constant is read for the value it folds to, the same as the
    /// literal it is written with. A constant already in lower case is not
    /// reported.
    // covers: tools:cli/nvs-check
    #[test]
    fn w1040_reads_a_class_constants_folded_value() {
        let diags = check_src(
            "<?nvs\nfinal class T {\n    const ROLE = \"Admin\";\n    const LOW = \"admin\";\n    \
             public static function m(string $x): bool {\n        \
             return Core\\Str::lower($x) == self::ROLE\n            \
             || Core\\Str::lower($x) == T::LOW\n            \
             || Core\\Str::contains(Core\\Str::lower($x), T::ROLE);\n    }\n}\n",
        );
        let messages: Vec<String> = diags
            .iter()
            .filter(|d| d.code == Some(code::W_MAPPED_NEVER_EQUALS_LITERAL))
            .map(|d| d.message.clone())
            .collect();
        assert_eq!(messages.len(), 2, "{messages:?}");
        assert!(
            messages[0].ends_with("the comparison is never true"),
            "{messages:?}"
        );
        assert!(messages[1].ends_with("is always false"), "{messages:?}");
    }
}
