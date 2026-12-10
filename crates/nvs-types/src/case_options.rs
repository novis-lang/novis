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

use crate::expr_table::ExprInfo;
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

/// `W1040` at a `==` or `!=` between a `Core\Str::lower`, `upper` or `fold`
/// call and a string literal that the same member changes: `lower($x) ==
/// "Admin"` is never `true`, and `lower($x) != "Admin"` is always `true`.
/// Each mapping returns its own result unchanged, so a literal that is not
/// its own mapping is never the call's result. The message names the result
/// of the operator written, which `not_equal` says. The warning has no fix,
/// because the intended literal is not known.
///
/// **What it spends:** checking time only, one mapping of the literal per
/// matched comparison.
pub(crate) fn check_mapped_literal(lhs: &Expr, rhs: &Expr, not_equal: bool, env: &mut Env<'_>) {
    let result = if not_equal {
        "always true"
    } else {
        "never true"
    };
    for (call, literal) in [(lhs, rhs), (rhs, lhs)] {
        let ExprKind::Str(span) = literal.unparenthesized().kind else {
            continue;
        };
        let Some(ExprInfo::Call(resolved)) = env.exprs.lookup(call.unparenthesized().span) else {
            continue;
        };
        if resolved.class.to_string() != OWNER
            || !matches!(call.unparenthesized().kind, ExprKind::StaticCall { .. })
        {
            continue;
        }
        let member = resolved.method.clone();
        let text = crate::string_lit::cook_string_literal(env.src, span);
        let Some(mapped) = nvs_stdlib::str::case_mapped_text(&member, &text) else {
            continue;
        };
        if mapped == text {
            continue;
        }
        let what = match member.as_str() {
            "lower" => "lower case",
            "upper" => "upper case",
            _ => "folded",
        };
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
}
