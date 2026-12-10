//! `rule:expressions/a-cheaper-form-with-the-same-result-is-compiled-or-named`'s
//! warning `W1040`: a `Core\Str::lower`, `upper` or `fold` call compared with a
//! string literal that the same member changes is never equal to it.

mod common;

use common::check_src;
use nvs_diagnostics::code;

/// The `W1040` warnings in the check of `comparison`, each as the text of the
/// literal it points at.
fn warned(comparison: &str) -> Vec<String> {
    let src = format!(
        "<?nvs\nfinal class T {{\n    public static function m(string $x): bool {{\n        \
         return {comparison};\n    }}\n}}\n"
    );
    let diags = check_src(&src);
    assert!(!diags.has_errors(), "{diags:?}");
    diags
        .iter()
        .filter(|d| d.code == Some(code::W_MAPPED_NEVER_EQUALS_LITERAL))
        .map(|d| {
            let span = d.primary_span().expect("the warning points at the literal");
            src[span.start as usize..span.end as usize].to_owned()
        })
        .collect()
}

#[test]
fn a_literal_its_mapping_changes_is_a_warning_on_either_side() {
    assert_eq!(warned(r#"Core\Str::lower($x) == "Admin""#), [r#""Admin""#]);
    assert_eq!(warned(r"'admin' != Core\Str::upper($x)"), ["'admin'"]);
    assert_eq!(warned(r"Core\Str::fold($x) == 'straße'"), ["'straße'"]);
}

#[test]
fn a_literal_its_mapping_keeps_is_no_warning() {
    assert!(warned(r"Core\Str::lower($x) == 'straße'").is_empty());
    assert!(warned(r"Core\Str::upper($x) == 'STRASSE'").is_empty());
    assert!(warned(r"Core\Str::fold($x) == 'strasse'").is_empty());
    assert!(warned(r"Core\Str::lowerFirst($x) == 'Admin'").is_empty());
}

/// `contains`, `startsWith` and `endsWith` over a mapped subject with a
/// literal needle the mapping changes are always `false`, and warn.
// covers: tools:cli/nvs-check
#[test]
fn a_search_of_a_mapped_subject_for_a_literal_it_changes_is_a_warning() {
    assert_eq!(
        warned(r#"Core\Str::contains(Core\Str::lower($x), "Admin")"#),
        [r#""Admin""#]
    );
    assert_eq!(
        warned(r"Core\Str::startsWith(Core\Str::upper($x), 'id-')"),
        ["'id-'"]
    );
    assert_eq!(
        warned(r"Core\Str::endsWith(Core\Str::fold($x), 'ß')"),
        ["'ß'"]
    );
}

/// A needle the mapping keeps, an option bag, a member that is not one of
/// the three and a subject that is not mapped raise nothing.
#[test]
fn a_search_the_mapping_allows_is_no_warning() {
    assert!(warned(r"Core\Str::contains(Core\Str::lower($x), 'admin')").is_empty());
    assert!(
        warned(r"Core\Str::contains(Core\Str::lower($x), 'Admin', { ignoreCase: true })")
            .is_empty()
    );
    assert!(warned(r"Core\Str::countOf(Core\Str::lower($x), 'Admin') == 0").is_empty());
    assert!(warned(r"Core\Str::contains($x, 'Admin')").is_empty());
}
