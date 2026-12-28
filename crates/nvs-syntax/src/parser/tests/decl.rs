//! The declaration grammar's tests: classes, interfaces, enums, their
//! members, attributes, the file-scope forms, and `parse_file`'s HTML/code
//! round trip.
//!
//! Part of [`super`]'s test suite, split to mirror the grammar modules
//! themselves; the helpers every module here calls are in [`super`].

use super::*;

#[test]
fn class_with_extends_implements_and_members() {
    let s = parse_stmt_ok(
        "class Account extends Base implements Comparable, Countable { \
             public readonly uint $id; \
             public const int MAX = 10; \
             public function constructor(public readonly string $name) {} \
             }",
    );
    let StmtKind::ClassDecl(class) = s.kind else {
        panic!("expected a class decl: {s:?}");
    };
    assert!(class.extends.is_some());
    assert_eq!(class.implements.len(), 2);
    assert_eq!(class.members.len(), 3);
    let ClassMemberKind::Property(prop) = &class.members[0].kind else {
        panic!("expected a property: {:?}", class.members[0]);
    };
    assert!(prop.modifiers.contains(&Modifier::Readonly));
    let ClassMemberKind::Const(c) = &class.members[1].kind else {
        panic!("expected a const: {:?}", class.members[1]);
    };
    assert!(c.ty.is_some());
    let ClassMemberKind::Method(m) = &class.members[2].kind else {
        panic!("expected a method: {:?}", class.members[2]);
    };
    assert_eq!(m.params.len(), 1);
    assert!(m.params[0].modifiers.contains(&Modifier::Public));
    assert!(m.params[0].modifiers.contains(&Modifier::Readonly));
    assert!(m.body.is_some());
}

#[test]
fn lateinit_property_modifier_parses() {
    // `rule:classes/lateinit-restrictions`: `lateinit` is a property modifier like `readonly` —
    // which non-nullable/scalar/promoted-parameter combinations it's
    // actually legal on is `nvs-types`' job, not the parser's.
    let s = parse_stmt_ok("class Container { public lateinit Logger $logger; }");
    let StmtKind::ClassDecl(class) = s.kind else {
        panic!("expected a class decl: {s:?}");
    };
    let ClassMemberKind::Property(prop) = &class.members[0].kind else {
        panic!("expected a property: {:?}", class.members[0]);
    };
    assert!(prop.modifiers.contains(&Modifier::Lateinit));
    assert!(prop.modifiers.contains(&Modifier::Public));
}

#[test]
fn abstract_and_final_class_modifiers() {
    let s = parse_stmt_ok("abstract class Shape { public abstract function area(): float; }");
    let StmtKind::ClassDecl(class) = s.kind else {
        panic!("expected a class decl: {s:?}");
    };
    assert!(class.modifiers.contains(&Modifier::Abstract));
    let ClassMemberKind::Method(m) = &class.members[0].kind else {
        panic!("expected a method: {:?}", class.members[0]);
    };
    assert!(m.modifiers.contains(&Modifier::Abstract));
    assert!(m.body.is_none());

    let s = parse_stmt_ok("final class Sealed {}");
    let StmtKind::ClassDecl(class) = s.kind else {
        panic!("expected a class decl: {s:?}");
    };
    assert!(class.modifiers.contains(&Modifier::Final));
}

#[test]
fn interface_with_multiple_extends() {
    let s = parse_stmt_ok(
        "interface Shape extends Comparable, Countable { public function area(): float; }",
    );
    let StmtKind::InterfaceDecl(iface) = s.kind else {
        panic!("expected an interface decl: {s:?}");
    };
    assert_eq!(iface.extends.len(), 2);
    assert_eq!(iface.members.len(), 1);
}

#[test]
fn trait_declaration_is_rejected() {
    // `rule:classes/no-traits`: `trait` does not exist — this still consumes the
    // whole declaration (so the parser doesn't desynchronize) and
    // produces a plain `Error` statement, with no `TraitDecl` AST node.
    let (s, diags) = parse_stmt_with_diags("trait Greets { function hello(): void {} }");
    assert!(matches!(s.kind, StmtKind::Error));
    assert!(
        diags
            .iter()
            .any(|d| d.code == Some(code::E_TRAIT_NOT_SUPPORTED))
    );
}

#[test]
fn class_body_use_trait_is_rejected() {
    // `rule:classes/no-traits`: a class-body `use Trait, ...;` — adaptation block,
    // `insteadof`, and all — is rejected the same way, down to a plain
    // `Error` member with no `UseTraitMember` node.
    let (s, diags) = parse_stmt_with_diags(
        "class Greeter { use Greets, Announces { Greets::hello insteadof Announces; } }",
    );
    let StmtKind::ClassDecl(class) = s.kind else {
        panic!("expected a class decl: {s:?}");
    };
    assert!(matches!(class.members[0].kind, ClassMemberKind::Error));
    assert!(
        diags
            .iter()
            .any(|d| d.code == Some(code::E_TRAIT_NOT_SUPPORTED))
    );
}

#[test]
fn implements_by_field_delegation_parses() {
    // `rule:classes/delegation-by-property`: `by $field` is an optional suffix on one
    // `implements` entry, recorded but not yet resolved (that's
    // `nvs-hir`'s follow-up job).
    let s = parse_stmt_ok(
        "class Post implements Timestamped by $timestamps { \
             private TimestampTracker $timestamps; \
             }",
    );
    let StmtKind::ClassDecl(class) = s.kind else {
        panic!("expected a class decl: {s:?}");
    };
    assert_eq!(class.implements.len(), 1);
    assert!(class.implements[0].by_field.is_some());
}

#[test]
fn implements_without_by_field_has_no_delegation() {
    let s = parse_stmt_ok("class Foo implements Comparable {}");
    let StmtKind::ClassDecl(class) = s.kind else {
        panic!("expected a class decl: {s:?}");
    };
    assert_eq!(class.implements.len(), 1);
    assert!(class.implements[0].by_field.is_none());
}

#[test]
fn interface_default_and_private_methods_parse() {
    // `rule:classes/interface-default-methods` and `rule:classes/interface-private-methods`: an interface method may carry a body — `public`
    // makes it a default method, `private` an internal-only helper. Both
    // already fall out of the existing shared class-body grammar with no
    // parser change needed; this test locks that in.
    let s = parse_stmt_ok(
        "interface Greets { \
             public function name(): string; \
             public function greet(): string { return $this->name(); } \
             private function helper(): void {} \
             }",
    );
    let StmtKind::InterfaceDecl(iface) = s.kind else {
        panic!("expected an interface decl: {s:?}");
    };
    assert_eq!(iface.members.len(), 3);
    let ClassMemberKind::Method(abstract_method) = &iface.members[0].kind else {
        panic!("expected a method: {:?}", iface.members[0]);
    };
    assert!(abstract_method.body.is_none());
    let ClassMemberKind::Method(default_method) = &iface.members[1].kind else {
        panic!("expected a method: {:?}", iface.members[1]);
    };
    assert!(default_method.body.is_some());
    assert!(default_method.modifiers.contains(&Modifier::Public));
    let ClassMemberKind::Method(private_method) = &iface.members[2].kind else {
        panic!("expected a method: {:?}", iface.members[2]);
    };
    assert!(private_method.body.is_some());
    assert!(private_method.modifiers.contains(&Modifier::Private));
}

#[test]
fn enum_cases_and_explicit_backing_type() {
    let s = parse_stmt_ok("enum Status { Active, Banned, }");
    let StmtKind::EnumDecl(e) = s.kind else {
        panic!("expected an enum decl: {s:?}");
    };
    assert!(e.backing.is_none());
    assert_eq!(e.cases.len(), 2);
    assert!(e.cases[0].value.is_none());

    let s = parse_stmt_ok("enum Permission: uint { Read = 0b001, Write = 0b010, Admin = 0b100 }");
    let StmtKind::EnumDecl(e) = s.kind else {
        panic!("expected an enum decl: {s:?}");
    };
    assert!(matches!(
        e.backing.unwrap().kind,
        TypeKind::Atom(TypeAtom::Uint)
    ));
    assert_eq!(e.cases.len(), 3);
    assert!(e.cases[0].value.is_some());
}

/// An enum case is a `PascalCase` name (`rule:core-api/identifier-casing`), and every keyword is
/// matched at its exact lower-case spelling (`rule:classes/reserved-spellings-are-lower-case`), so a case whose
/// spelling *reads* as a keyword never collides with one. Swept rather than
/// spot-checked, because a single keyword that lexed at any other casing would
/// hand `parse_enum_body` a different token — and the lower-case half below
/// pins what that token then gets.
#[test]
fn an_enum_case_named_with_a_keyword_parses() {
    let names = [
        "Match", "List", "Class", "Default", "Static", "Print", "New", "Echo", "Function", "Use",
        "Case", "For", "Do", "Try", "Enum",
    ];
    for name in names {
        let s = parse_stmt_ok(&format!("enum E {{ {name} }}"));
        let StmtKind::EnumDecl(e) = s.kind else {
            panic!("expected an enum decl for `{name}`: {s:?}");
        };
        assert_eq!(e.cases.len(), 1, "`{name}` did not parse as a case");
        assert!(e.cases[0].value.is_none());
    }

    // All fifteen in one body, so a case-per-statement fluke cannot pass.
    let s = parse_stmt_ok(&format!("enum E {{ {} }}", names.join(", ")));
    let StmtKind::EnumDecl(e) = s.kind else {
        panic!("expected an enum decl: {s:?}");
    };
    assert_eq!(e.cases.len(), names.len());

    // The other side of the bound: the exact keyword spelling lexes as the
    // keyword and is still a case, because only a case could follow it — so
    // the casing check's `must be PascalCase` answers it, not the member
    // refusal `rule:enums/no-class-machinery` owes a method.
    let (s, diags) = parse_stmt_with_diags("enum E { match }");
    let StmtKind::EnumDecl(e) = s.kind else {
        panic!("expected an enum decl: {s:?}");
    };
    assert_eq!(e.cases.len(), 1, "`match` did not parse as a case");
    assert!(
        !diags
            .iter()
            .any(|d| d.code == Some(code::E_ENUM_MEMBER_UNSUPPORTED)),
        "a keyword-spelled case drew the enum-member refusal: {diags:?}"
    );
}

/// A property inside an `interface` body is refused where it is written
/// (`rule:classes/interfaces-declare-no-state`), once per property, and the
/// members beside it still parse: the refusal is a diagnostic on a body the
/// grammar accepted, not a recovery.
// covers: lang:classes/interfaces
#[test]
fn an_interface_property_is_refused_and_the_rest_of_the_body_parses() {
    let (s, diags) = parse_stmt_with_diags(
        "interface View { public string $path; public const string NAME = \"v\"; \
         public function render(): string; }",
    );
    let StmtKind::InterfaceDecl(i) = s.kind else {
        panic!("expected an interface decl: {s:?}");
    };
    assert_eq!(
        i.members.len(),
        3,
        "the body lost a member: {:?}",
        i.members
    );
    let refused = diags
        .iter()
        .filter(|d| d.code == Some(code::E_INTERFACE_PROPERTY_UNSUPPORTED))
        .count();
    assert_eq!(refused, 1, "one property, one refusal: {diags:?}");

    let (_, diags) = parse_stmt_with_diags("interface Named { public function name(): string; }");
    assert!(
        !diags
            .iter()
            .any(|d| d.code == Some(code::E_INTERFACE_PROPERTY_UNSUPPORTED)),
        "a body with no property drew the refusal: {diags:?}"
    );
}

/// PHP's `case Hearts = 1;` body, answered the way `trait` and `(int)$x`
/// already are: one `E02xx` code on the keyword, naming the spelling that
/// works. The count is half the assertion — this shape used to produce a
/// four-diagnostic cascade per case, led by an `E0220` whose "move this to a
/// separate class" help is the answer for a *method* in an enum body and is
/// actively wrong for a case, which belongs in the enum.
#[test]
fn a_php_shaped_enum_case_is_refused_naming_the_spelling_that_works() {
    let (s, diags) = parse_stmt_with_diags("enum Suit: int { case Hearts = 1; case Spades = 2; }");
    let codes: Vec<_> = diags.iter().filter_map(|d| d.code).collect();
    assert_eq!(
        codes,
        vec![
            code::E_PHP_ENUM_CASE_UNSUPPORTED,
            code::E_PHP_ENUM_CASE_UNSUPPORTED
        ],
        "one code per `case` and nothing else: {diags:?}"
    );

    // The spelling that works is named, not merely the one that does not.
    assert!(
        diags
            .iter()
            .all(|d| d.notes.iter().any(|n| n.contains("`Name = 1,`"))),
        "the help must name the comma-list spelling: {diags:?}"
    );

    // The other half: the cases are *kept*, with their values, so no later
    // phase sees an enum missing the members a program goes on to name — the
    // same discipline `rule:iteration/for-init-refusals` uses for a refused `for` init clause.
    let StmtKind::EnumDecl(e) = s.kind else {
        panic!("expected an enum decl: {s:?}");
    };
    assert_eq!(e.cases.len(), 2);
    assert!(e.cases.iter().all(|c| c.value.is_some()));

    // `rule:classes/reserved-spellings-are-lower-case`: a keyword matches at its exact lower-case spelling, so
    // `Case` is an ordinary `PascalCase` case name and stays one. The bound
    // is asserted on both sides so that widening the keyword arm to an
    // ASCII-caseless match would fail here rather than silently refuse a
    // legal enum.
    let s = parse_stmt_ok("enum E { Case = 1 }");
    let StmtKind::EnumDecl(e) = s.kind else {
        panic!("expected an enum decl: {s:?}");
    };
    assert_eq!(e.cases.len(), 1);
}

#[test]
fn enum_implements_and_string_backing_are_rejected_and_a_method_is_kept() {
    let (_, diags) = parse_stmt_with_diags("enum Status implements Comparable { Active }");
    assert!(
        diags
            .iter()
            .any(|d| d.code == Some(code::E_ENUM_IMPLEMENTS_UNSUPPORTED))
    );

    let (_, diags) = parse_stmt_with_diags("enum Status: string { Active }");
    assert!(
        diags
            .iter()
            .any(|d| d.code == Some(code::E_ENUM_STRING_BACKING_UNSUPPORTED))
    );

    // `rule:enums/an-enum-body-takes-methods-and-constants`: a method is kept
    // with no diagnostic, and only a property is refused.
    let (s, diags) =
        parse_stmt_with_diags("enum Status { Active, public function foo(): void {} }");
    assert!(diags.is_empty(), "{diags:?}");
    let StmtKind::EnumDecl(e) = s.kind else {
        panic!("expected an enum decl: {s:?}");
    };
    assert_eq!(e.cases.len(), 1);
    assert_eq!(e.members.len(), 1);
}

#[test]
fn property_hooks_get_and_set() {
    let s = parse_stmt_ok(
        "class Temperature { \
             public float $celsius; \
             public float $fahrenheit { \
                 get => $this->celsius * 9 / 5 + 32; \
                 set(float $f) { $this->celsius = ($f - 32) * 5 / 9; } \
             } \
             }",
    );
    let StmtKind::ClassDecl(class) = s.kind else {
        panic!("expected a class decl: {s:?}");
    };
    let ClassMemberKind::Property(prop) = &class.members[1].kind else {
        panic!("expected a property: {:?}", class.members[1]);
    };
    let hooks = prop.hooks.as_ref().expect("hooked property");
    assert_eq!(hooks.len(), 2);
    assert_eq!(hooks[0].kind, PropertyHookKind::Get);
    assert!(matches!(hooks[0].body, Some(PropertyHookBody::Expr(_))));
    assert_eq!(hooks[1].kind, PropertyHookKind::Set);
    assert!(hooks[1].param.is_some());
    assert!(matches!(hooks[1].body, Some(PropertyHookBody::Block(_))));
}

#[test]
fn asymmetric_visibility_modifier() {
    let s = parse_stmt_ok("class Point { public private(set) int $x; }");
    let StmtKind::ClassDecl(class) = s.kind else {
        panic!("expected a class decl: {s:?}");
    };
    let ClassMemberKind::Property(prop) = &class.members[0].kind else {
        panic!("expected a property: {:?}", class.members[0]);
    };
    assert!(prop.modifiers.contains(&Modifier::Public));
    assert!(
        prop.modifiers
            .contains(&Modifier::SetVisibility(Visibility::Private))
    );
}

#[test]
fn namespace_statement_form() {
    // The braced form parses to the same node and is refused as it does; that
    // half is `a_braced_namespace_is_e0243`.
    let s = parse_stmt_ok("namespace App\\Models;");
    let StmtKind::NamespaceDecl(ns) = s.kind else {
        panic!("expected a namespace decl: {s:?}");
    };
    assert!(ns.name.is_some());
    assert!(ns.body.is_none());
}

#[test]
fn namespace_core_is_reserved() {
    let (_, diags) = parse_stmt_with_diags("namespace Core;");
    assert!(
        diags
            .iter()
            .any(|d| d.code == Some(code::E_RESERVED_CORE_NAMESPACE))
    );

    let (_, diags) = parse_stmt_with_diags("namespace Core\\Sub;");
    assert!(
        diags
            .iter()
            .any(|d| d.code == Some(code::E_RESERVED_CORE_NAMESPACE))
    );
}

#[test]
fn use_import_plain_and_rejected_alias() {
    let s = parse_stmt_ok("use App\\Models\\User;");
    let StmtKind::UseDecl(u) = s.kind else {
        panic!("expected a use decl: {s:?}");
    };
    assert!(u.alias.is_none());

    let (s, diags) = parse_stmt_with_diags("use App\\Models\\User as Model;");
    assert!(
        diags
            .iter()
            .any(|d| d.code == Some(code::E_IMPORT_ALIAS_UNSUPPORTED))
    );
    let StmtKind::UseDecl(u) = s.kind else {
        panic!("expected a use decl: {s:?}");
    };
    assert!(u.alias.is_some());
}

/// `use function Foo\bar;` and `use const Foo\BAZ;` name a kind of thing the
/// language does not have (`rule:classes/no-free-functions-or-constants`), so
/// each gets the refusal by name on the keyword — not the generic parse error
/// that reading `function` as the imported short name used to produce.
///
/// Both sides of the bound: the third case is the spelling that is *not* this
/// refusal, a namespace whose own first segment is the word `function`.
#[test]
fn use_function_and_use_const_get_the_targeted_refusal() {
    for src in ["use function Foo\\bar;", "use const Foo\\BAZ;"] {
        let (stmt, diags) = parse_stmt_with_diags(src);
        let reported: Vec<_> = diags
            .iter()
            .filter(|d| d.code == Some(code::E_IMPORT_OF_FUNCTION_OR_CONST_UNSUPPORTED))
            .collect();
        assert_eq!(reported.len(), 1, "one refusal for `{src}`: {diags:?}");
        assert!(
            reported[0].notes.iter().any(|n| n.contains("Class::name")),
            "the help names what to write instead: {reported:?}"
        );
        // The path behind the keyword still parses, so nothing downstream sees
        // a half-read statement and the `;` is not left to reopen as one.
        let StmtKind::UseDecl(u) = stmt.kind else {
            panic!("`{src}` still yields an import: {stmt:?}");
        };
        assert!(u.alias.is_none());
    }

    let (_, diags) = parse_stmt_with_diags("use function\\Foo;");
    assert!(
        !diags.has_errors(),
        "`function` is an ordinary first name segment: {diags:?}"
    );
}

/// Every reserved word is a legal name segment after the first one —
/// `Parser::is_name_segment` is `Ident | Keyword(_)`, which is what lets
/// `App\Static` and `App\List` be names at all.
///
/// The sweep is over [`Keyword::ALL`] rather than a list written here, so a
/// word added to the table is covered the day it is added; the round trip
/// through `from_lowercase` asserts the table's two halves still describe one
/// word each.
#[test]
fn every_keyword_spelling_is_a_name_segment_past_the_first() {
    for kw in Keyword::ALL {
        let spelling = kw.name();
        assert_eq!(
            Keyword::from_lowercase(spelling),
            Some(*kw),
            "`{spelling}` lexes back to the word it spells"
        );

        let (stmt, diags) = parse_stmt_with_diags(&format!("use App\\{spelling};"));
        assert!(!diags.has_errors(), "`use App\\{spelling};`: {diags:?}");
        let StmtKind::UseDecl(u) = stmt.kind else {
            panic!("`use App\\{spelling};` is an import: {stmt:?}");
        };
        assert_eq!(
            u.path.span.end - u.path.span.start,
            u32::try_from("App\\".len() + spelling.len()).unwrap(),
            "the whole of `App\\{spelling}` is one name"
        );
    }
}

/// PHP's group-use form is refused, not parsed: one `use` names one import.
/// `rule:statements/nothing-gets-a-second-name` owns the rule.
#[test]
fn a_grouped_use_parses_or_names_the_rule_that_refuses_it() {
    let (s, diags) = parse_stmt_with_diags("use App\\Models\\{User, Post};");
    assert!(
        diags
            .iter()
            .any(|d| d.code == Some(code::E_IMPORT_GROUP_UNSUPPORTED)),
        "expected the group-use refusal: {diags:?}"
    );
    // The prefix still yields a `use` of its own, so nothing downstream sees a
    // half-parsed import, and the `;` is consumed rather than left to reopen as
    // a second statement.
    let StmtKind::UseDecl(u) = s.kind else {
        panic!("expected a use decl: {s:?}");
    };
    assert!(u.alias.is_none());

    // A nested group is the same refusal, once — the brace walk is depth-aware.
    let (_, diags) = parse_stmt_with_diags("use App\\{Models\\{User}, Post};");
    assert_eq!(
        diags
            .iter()
            .filter(|d| d.code == Some(code::E_IMPORT_GROUP_UNSUPPORTED))
            .count(),
        1,
        "expected exactly one refusal: {diags:?}"
    );
}

/// One file is one namespace: a `namespace X;` after another one, or after a
/// declaration it would not cover, is `E0243`, and a single one at the top is not.
#[test]
fn a_second_or_late_namespace_statement_is_e0243() {
    for (src, message) in [
        (
            "<?nvs\nnamespace Shop;\nclass Order {}\nnamespace Blog;\n",
            "a file has only one namespace",
        ),
        (
            "<?nvs\nclass Receipt {}\nnamespace Shop;\n",
            "a `namespace` statement comes after a declaration",
        ),
        (
            "<?nvs\ntype Id = int;\nnamespace Shop;\n",
            "a `namespace` statement comes after a declaration",
        ),
    ] {
        let mut map = SourceMap::new();
        let id = map.add("t.nvs", src.to_string());
        let mut diags = Diagnostics::new();
        let _ = parse_file(map.file(id), &mut diags);
        let all: Vec<_> = diags.iter().collect();
        assert_eq!(all.len(), 1, "for {src:?}: {all:?}");
        assert_eq!(all[0].code, Some(code::E_BRACED_NAMESPACE_UNSUPPORTED));
        assert_eq!(all[0].message, message, "for {src:?}");
    }
    parse_file_ok("<?nvs\nuse Core\\Str;\nnamespace Shop;\nuse Core\\Arr;\nclass Order {}\n");
}

/// `namespace X;` is the only namespace statement, and the braced form is
/// still parsed after it is refused so the declarations inside it report
/// their own problems in the same run
/// (`rule:statements/one-namespace-statement-per-file`).
#[test]
fn a_braced_namespace_is_e0243() {
    let (s, diags) = parse_stmt_with_diags("namespace App\\Billing { class Invoice {} }");
    let codes: Vec<_> = diags.iter().filter_map(|d| d.code).collect();
    assert_eq!(
        codes,
        vec![code::E_BRACED_NAMESPACE_UNSUPPORTED],
        "{diags:?}"
    );
    let StmtKind::NamespaceDecl(n) = s.kind else {
        panic!("expected a namespace decl: {s:?}");
    };
    assert!(n.body.is_some(), "the block is still parsed");

    let (_, diags) = parse_stmt_with_diags("namespace App\\Billing;");
    assert!(!diags.has_errors(), "the statement form: {diags:?}");
}

/// `rule:statements/a-leading-separator-does-not-parse`: the leading separator is refused in all three positions PHP
/// gave it three different meanings in — redundant in a `use` path,
/// load-bearing at a reference, and illegal in a `namespace` declaration. Each
/// reports once and the statement still parses, so one mistake is one
/// diagnostic and nothing downstream sees a half-parsed name.
#[test]
fn a_leading_separator_is_refused_in_every_position_that_takes_a_name() {
    for src in [
        "use \\App\\Models\\User;",
        "namespace \\App;",
        "class T extends \\App\\Base {}",
    ] {
        let (_, diags) = parse_stmt_with_diags(src);
        assert_eq!(
            diags
                .iter()
                .filter(|d| d.code == Some(code::E_LEADING_BACKSLASH_UNSUPPORTED))
                .count(),
            1,
            "expected exactly one refusal for `{src}`: {diags:?}"
        );
    }

    // The name still parses to the same import it would have without the
    // separator — the report is a refusal of the spelling, not of the name.
    let (s, _) = parse_stmt_with_diags("use \\App\\Models\\User;");
    let StmtKind::UseDecl(u) = s.kind else {
        panic!("expected a use decl: {s:?}");
    };
    assert!(u.alias.is_none());

    // A name with no leading separator is untouched, in the same positions.
    for src in [
        "use App\\Models\\User;",
        "namespace App;",
        "class T extends App\\Base {}",
    ] {
        let (_, diags) = parse_stmt_with_diags(src);
        assert!(
            !diags
                .iter()
                .any(|d| d.code == Some(code::E_LEADING_BACKSLASH_UNSUPPORTED)),
            "`{src}` is the spelling `rule:statements/a-qualified-name-is-absolute` asks for: {diags:?}"
        );
    }
}

#[test]
fn type_alias_declaration() {
    let s = parse_stmt_ok("type UserId = uint;");
    let StmtKind::TypeAliasDecl(t) = s.kind else {
        panic!("expected a type alias decl: {s:?}");
    };
    assert!(matches!(t.ty.kind, TypeKind::Atom(TypeAtom::Uint)));

    // A single bare class atom parses fine — name resolution enforces the restriction.
    parse_stmt_ok("type Id = SomeClass;");
}

/// Parses `<owner> { /// run \n type Meta = {...}; }` and asserts the body's
/// one member is that alias, documented by the run above it — what every body
/// `rule:types/type-alias` names answers identically.
fn assert_type_alias_member(owner: &str) {
    let src = format!(
        "<?nvs\n{owner} {{\n    /// What an order's meta holds.\n    \
         type Meta = {{total: decimal, note?: string}};\n}}\n"
    );
    let mut map = SourceMap::new();
    let id = map.add("t.nvs", src.clone());
    let mut diags = Diagnostics::new();
    let stmts = parse_file(map.file(id), &mut diags);
    assert!(!diags.has_errors(), "`{owner}`: {diags:?}");
    assert_eq!(stmts.len(), 1, "`{owner}`: {stmts:?}");
    let members = match &stmts[0].kind {
        StmtKind::ClassDecl(class) => &class.members,
        StmtKind::InterfaceDecl(iface) => &iface.members,
        StmtKind::EnumDecl(e) => &e.members,
        other => panic!("expected a body declaration: {other:?}"),
    };
    assert_eq!(members.len(), 1, "`{owner}`: {members:?}");
    assert!(
        members[0].doc.is_some(),
        "the run documents the member: {:?}",
        members[0]
    );
    let ClassMemberKind::TypeAlias(alias) = &members[0].kind else {
        panic!("expected a type alias member: {:?}", members[0]);
    };
    assert_eq!(text(&map, id, alias.name.span), "Meta");
    assert!(
        matches!(alias.ty.kind, TypeKind::Atom(TypeAtom::Shape(_))),
        "{alias:?}"
    );
    assert!(alias.doc.is_none(), "the member carries the run: {alias:?}");
}

/// A class body owns aliases (`rule:types/type-alias`), by the same production
/// the file-scope form uses, and the `///` run above one attaches to the member
/// as it does to any other.
#[test]
fn a_type_alias_is_a_class_member() {
    assert_type_alias_member("class Order");
}

/// The other two bodies with a class-shaped name answer the same way: one rule
/// for every body is what `rule:types/type-alias` states, so nothing about the
/// member differs between the three.
#[test]
fn a_type_alias_is_an_interface_and_an_enum_member() {
    assert_type_alias_member("interface Priced");
    assert_type_alias_member("enum Status");
}

/// An enum's cases still parse as cases beside an alias: `type` is contextual,
/// and only the `Name =` after it tells the declaration from a case whose own
/// name is being spelled.
#[test]
fn an_enum_case_named_beside_an_alias_is_still_a_case() {
    let (s, diags) =
        parse_stmt_with_diags("enum Status { type Pair = array<int>; Active, Banned }");
    assert!(!diags.has_errors(), "{diags:?}");
    let StmtKind::EnumDecl(e) = s.kind else {
        panic!("expected an enum decl: {s:?}");
    };
    assert_eq!(e.cases.len(), 2, "{:?}", e.cases);
    assert_eq!(e.members.len(), 1, "{:?}", e.members);
}

/// A constant declares its type like every other binding, so PHP 8.3's
/// untyped spelling is refused where it is written — and only there: a
/// top-level `const` is already `E0216` whole, and one with no visibility is
/// already `E0122`, so neither collects a second code for one rewrite.
#[test]
fn a_class_constant_without_a_type_is_e0246() {
    let (_, diags) = parse_stmt_with_diags("class C { public const LIMIT = 9; }");
    let codes: Vec<_> = diags.iter().filter_map(|d| d.code).collect();
    assert_eq!(codes, vec![code::E_CONSTANT_WITHOUT_TYPE], "{diags:?}");

    let (_, diags) = parse_stmt_with_diags("class C { public const int LIMIT = 9; }");
    assert!(!diags.has_errors(), "{diags:?}");

    let (_, diags) = parse_stmt_with_diags("const FOO = 1;");
    let codes: Vec<_> = diags.iter().filter_map(|d| d.code).collect();
    assert!(
        !codes.contains(&code::E_CONSTANT_WITHOUT_TYPE),
        "a top-level `const` is refused whole: {diags:?}"
    );
}

/// An anonymous class is refused at `new class` and then parsed whole, so the
/// members inside it are checked in the same run and nothing downstream meets
/// a half-built declaration. `rule:classes/a-type-is-declared-at-file-scope`
/// is the refusal; the shape below is what the parser still builds.
#[test]
fn anonymous_class_as_new_target_is_e0244() {
    let (s, diags) =
        parse_stmt_with_diags("$x = new class (1) implements Comparable { public int $n = 1; };");
    let codes: Vec<_> = diags.iter().filter_map(|d| d.code).collect();
    assert_eq!(
        codes,
        vec![code::E_ANONYMOUS_CLASS_UNSUPPORTED],
        "{diags:?}"
    );
    let StmtKind::Expr(e) = s.kind else {
        panic!("expected an expression statement: {s:?}");
    };
    let ExprKind::Assign { sides, .. } = e.kind else {
        panic!("expected an assignment: {e:?}");
    };
    let value = sides.value;
    let ExprKind::New { target, args, .. } = value.kind else {
        panic!("expected a `new`: {value:?}");
    };
    let NewTarget::AnonClass(decl) = target else {
        panic!("expected an anonymous class target: {target:?}");
    };
    assert_eq!(decl.implements.len(), 1);
    assert_eq!(decl.members.len(), 1);
    assert!(matches!(args, CallArgs::List(list) if list.len() == 1));
}

#[test]
fn toplevel_function_and_const_are_rejected() {
    let (s, diags) = parse_stmt_with_diags("function greet(): void {}");
    assert!(
        diags
            .iter()
            .any(|d| d.code == Some(code::E_TOPLEVEL_FUNCTION_UNSUPPORTED))
    );
    assert!(matches!(s.kind, StmtKind::TopLevelFunction(_)));

    let (s, diags) = parse_stmt_with_diags("const FOO = 1;");
    assert!(
        diags
            .iter()
            .any(|d| d.code == Some(code::E_TOPLEVEL_CONST_UNSUPPORTED))
    );
    let StmtKind::TopLevelConst(consts) = s.kind else {
        panic!("expected a rejected top-level const: {s:?}");
    };
    assert_eq!(consts.len(), 1);

    // An anonymous function statement (`fn`) is unaffected — only the
    // named, top-level `function` declaration above is rejected.
    parse_stmt_ok("fn () => 1;");
}

// ========================================================================
// `parse_file`: the whole-file HTML/code round trip
// ========================================================================

#[test]
fn a_pure_code_file_has_no_inline_html() {
    let stmts = parse_file_ok("<?nvs echo 1;");
    assert_eq!(stmts.len(), 1);
    assert!(matches!(stmts[0].kind, StmtKind::Echo(_)));
}

#[test]
fn leading_html_before_the_open_tag_is_kept_verbatim() {
    let mut map = SourceMap::new();
    let id = map.add("t.nvs", "hello <?nvs echo 1;");
    let mut diags = Diagnostics::new();
    let stmts = parse_file(map.file(id), &mut diags);
    assert!(!diags.has_errors());

    let StmtKind::InlineHtml(span) = stmts[0].kind else {
        panic!("expected leading inline HTML: {:?}", stmts[0]);
    };
    assert_eq!(map.file(id).span_text(span), Some("hello "));
    assert!(matches!(stmts[1].kind, StmtKind::Echo(_)));
}

#[test]
fn php_open_tag_is_diagnosed_naming_nvs_tag() {
    let mut map = SourceMap::new();
    let id = map.add("t.nvs", "<?php echo 1; ?>".to_string());
    let mut diags = Diagnostics::new();
    let stmts = parse_file(map.file(id), &mut diags);
    assert!(diags.has_errors());
    assert!(
        diags
            .iter()
            .any(|d| d.code == Some(code::E_PHP_OPEN_TAG_UNSUPPORTED))
    );
    // The tag is rejected, but the code after it still parses as code —
    // not misread as inline HTML.
    assert!(matches!(stmts[0].kind, StmtKind::Echo(_)));
}

/// `cargo fuzz run parse` found this exact byte sequence — minimized to
/// a `switch` keyword followed by nothing resembling `case`/`default`/
/// `}` — spinning forever and growing `cases`/`body` without bound
/// instead of terminating, because neither `parse_switch`'s case loop
/// nor a case body's own statement loop had the force-progress guard
/// [`Parser::parse_block`]'s copy has (see the module docs' "Error
/// recovery" section). If this regresses, the test hangs rather than
/// fails cleanly — same as the bug itself did.
#[test]
fn a_malformed_switch_does_not_hang_or_grow_without_bound() {
    let mut map = SourceMap::new();
    let id = map.add("t.nvs", "<?=\n\0\0switch]]\0\0w]]]]\n".to_string());
    let mut diags = Diagnostics::new();
    let stmts = parse_file(map.file(id), &mut diags);
    assert!(diags.has_errors());
    assert!(
        stmts.len() < 1000,
        "runaway recovery: {} statements",
        stmts.len()
    );
}

/// `cargo fuzz run parse` also found deeply nested parens overflowing
/// the native call stack outright — not a hang, an immediate crash,
/// since unlike the `switch` case above this recursion is entirely
/// well-formed at every level (`parse_type_operand`/`parse_low_or`
/// legitimately calling back into themselves), so no force-progress
/// guard applies. [`Parser::enter_recursive`] bounds it instead. This
/// input is two full orders of magnitude past the limit; if the guard
/// regresses, this crashes the test process rather than failing it
/// cleanly.
///
/// Under Miri the input is one level past [`MAX_RECURSION_DEPTH`]. What Miri
/// checks here is the parse that runs once the guard has tripped, and one
/// level past the limit trips it. The native run keeps the larger input,
/// because the stack it guards is a native one.
#[test]
fn extremely_deep_nesting_does_not_overflow_the_stack() {
    let depth = if cfg!(miri) {
        MAX_RECURSION_DEPTH as usize + 1
    } else {
        10_000
    };
    for opener in ['(', '['] {
        let closer = if opener == '(' { ')' } else { ']' };
        let mut src = String::from("<?nvs $x = ");
        src.extend(std::iter::repeat_n(opener, depth));
        src.push('1');
        src.extend(std::iter::repeat_n(closer, depth));
        src.push(';');
        let mut map = SourceMap::new();
        let id = map.add("t.nvs", src);
        let mut diags = Diagnostics::new();
        let stmts = parse_file(map.file(id), &mut diags);
        assert!(diags.has_errors());
        assert!(!stmts.is_empty());
    }
}

/// A type declared in a class body, a `new` target's chain and a run of
/// `tainted` or `secret` each count as nesting, so a long run of any of them is
/// an error and no stack overflow.
#[cfg_attr(
    miri,
    ignore = "it parses nine runs nested to the limit, which takes Miri more than half an hour"
)]
#[test]
fn a_long_run_of_nested_declarations_links_or_qualifiers_is_refused() {
    for (before, unit) in [
        ("", "class "),
        ("", "interface "),
        ("", "enum A { public "),
        ("", "class A { enum "),
        ("", "extend A { "),
        ("$x = new $a", "[0]"),
        ("$x = new $a", "->b"),
        ("", "tainted "),
        ("", "secret "),
    ] {
        let mut map = SourceMap::new();
        let id = map.add("t.nvs", format!("<?nvs {before}{}", unit.repeat(10_000)));
        let mut diags = Diagnostics::new();
        let _ = parse_file(map.file(id), &mut diags);
        assert!(diags.has_errors(), "{unit:?} was accepted");
    }
}

/// `int|` repeated reads to its end at each word, because each word starts a
/// trial. A parse that may stop ends at the first error that stays, so it asks
/// a few times and not once per word.
#[test]
fn a_parse_that_may_stop_ends_at_the_first_error_that_stays() {
    let mut map = SourceMap::new();
    let id = map.add("t.nvs", format!("<?nvs {}", "int|".repeat(5_000)));
    let mut diags = Diagnostics::first_error_only();
    let mut asked = 0;
    let stmts = parse_file_within(map.file(id), &mut diags, &mut |_| {
        asked += 1;
        true
    });
    assert!(stmts.is_some(), "an error is an answer, and no stop");
    assert!(diags.has_errors());
    assert!(asked < 40, "asked {asked} times");
}

/// A long postfix chain (`$x[0][0][0]...`) builds an equally long
/// `Box`-nested `Expr` through a *loop*, not recursion, so it survives
/// parsing regardless — but the resulting structure used to grow
/// without bound, and a fuzz-run investigation found that overflowing
/// the stack in the very first ordinary recursive walk over it
/// afterwards (originally `nvs ast`'s pretty-printer). Confirms the
/// chain itself gets folded back to a bounded depth: this walks the
/// `Index`/`base` links by hand (not `{:#?}`, to keep the test's own
/// assertion from being exactly the kind of unbounded recursive walk
/// this is guarding against) and checks it stops within the guard's limit.
///
/// The chain is one link past [`MAX_RECURSION_DEPTH`]. Each link charges the
/// guard's counter, so this chain trips it, and an unfolded chain would be
/// one link deeper than the assertion allows.
#[test]
fn a_long_postfix_chain_is_folded_back_to_a_bounded_depth() {
    let links = MAX_RECURSION_DEPTH + 1;
    let mut src = String::from("<?nvs $x");
    for i in 0..links {
        src.push_str(&format!("[{i}]"));
    }
    src.push(';');
    let mut map = SourceMap::new();
    let id = map.add("t.nvs", src);
    let mut diags = Diagnostics::new();
    let stmts = parse_file(map.file(id), &mut diags);
    assert!(diags.has_errors());

    let StmtKind::Expr(mut e) = stmts[0].kind.clone() else {
        panic!("expected an expression statement: {:?}", stmts[0]);
    };
    let mut depth = 0u32;
    while let ExprKind::Index { base, .. } = e.kind {
        e = *base;
        depth += 1;
    }
    assert!(
        depth <= MAX_RECURSION_DEPTH,
        "chain was not folded back: depth {depth}"
    );
}

#[test]
fn a_file_that_never_opens_a_tag_is_all_inline_html() {
    let stmts = parse_file_ok("just some text, no code at all");
    assert_eq!(stmts.len(), 1);
    assert!(matches!(stmts[0].kind, StmtKind::InlineHtml(_)));
}

#[test]
fn closing_and_reopening_a_tag_mid_block_is_legal() {
    // `if ($x) { ?>html<?nvs }` — PHP allows leaving code mode inside a
    // block; the `}` that closes the `if` is itself back in code mode.
    let stmts = parse_file_ok("<?nvs if ($x) { ?>html<?nvs } ?>tail");
    let StmtKind::If { arms, .. } = &stmts[0].kind else {
        panic!("expected an if: {:?}", stmts[0]);
    };
    let then = &arms[0].then;
    let StmtKind::Block(block) = &then.kind else {
        panic!("expected a block body: {then:?}");
    };
    assert!(
        block
            .stmts
            .iter()
            .any(|s| matches!(s.kind, StmtKind::InlineHtml(_))),
        "expected inline HTML inside the block: {block:?}"
    );
    let StmtKind::InlineHtml(_) = stmts.last().unwrap().kind else {
        panic!("expected trailing inline HTML: {:?}", stmts.last());
    };
}

#[test]
fn short_echo_tag_is_sugar_for_echo() {
    let stmts = parse_file_ok("<?= $name ?>");
    let StmtKind::Echo(exprs) = &stmts[0].kind else {
        panic!("expected an echo: {:?}", stmts[0]);
    };
    assert_eq!(exprs.len(), 1);
}

#[test]
fn short_echo_tag_semicolon_before_close_tag_is_optional_but_allowed() {
    parse_file_ok("<?= $name ?>");
    parse_file_ok("<?= $name; ?>");
}

// ========================================================================
// `autoload` — `rule:programs/autoload`
// ========================================================================

/// The call form, spelled the way `rule:programs/autoload` writes it: one path
/// or a list, then a bag with a `prefix` and the features. The parser keeps
/// every key with its span and its value, and judges no key's name.
#[test]
fn an_autoload_call_parses() {
    let mut map = SourceMap::new();
    let id = map.add(
        "t.nvs",
        r"<?nvs
autoload('./', {prefix: 'Framework', code: true});
autoload(['../vendor/acme/lib', '../vendor/acme/compat'], {prefix: 'Acme\Legacy', code: true,});
autoload('../../*/src', {routes: true, colour: false});
",
    );
    let mut diags = Diagnostics::new();
    let stmts = parse_file(map.file(id), &mut diags);
    assert!(!diags.has_errors(), "unexpected diagnostics: {diags:?}");
    assert_eq!(stmts.len(), 3);

    let StmtKind::AutoloadDecl(one) = &stmts[0].kind else {
        panic!("expected an autoload decl: {:?}", stmts[0]);
    };
    assert!(!one.listed);
    assert_eq!(text(&map, id, one.prefix.expect("a prefix")), "'Framework'");
    assert_eq!(one.paths.len(), 1);
    assert_eq!(text(&map, id, one.paths[0]), "'./'");
    assert_eq!(one.keys.len(), 1);
    assert_eq!(text(&map, id, one.keys[0].name), "code");
    assert_eq!(text(&map, id, one.keys[0].span), "code: true");
    assert!(one.keys[0].value);

    let StmtKind::AutoloadDecl(two) = &stmts[1].kind else {
        panic!("expected an autoload decl: {:?}", stmts[1]);
    };
    assert!(two.listed);
    assert_eq!(
        text(&map, id, two.prefix.expect("a prefix")),
        r"'Acme\Legacy'"
    );
    assert_eq!(two.paths.len(), 2);
    assert_eq!(text(&map, id, two.paths[1]), "'../vendor/acme/compat'");

    let StmtKind::AutoloadDecl(three) = &stmts[2].kind else {
        panic!("expected an autoload decl: {:?}", stmts[2]);
    };
    assert_eq!(three.prefix, None);
    assert_eq!(text(&map, id, three.paths[0]), "'../../*/src'");
    let keys: Vec<(&str, bool)> = three
        .keys
        .iter()
        .map(|key| (text(&map, id, key.name), key.value))
        .collect();
    assert_eq!(keys, [("routes", true), ("colour", false)]);
}

/// The keyword form is one parse error per line. The error's help and its
/// fix write the same line as a call with the features the old line meant.
/// `discover` and `links` stay ordinary names everywhere else.
#[test]
fn the_old_autoload_syntax_does_not_parse_and_shows_the_call_form() {
    let mut map = SourceMap::new();
    let id = map.add(
        "t.nvs",
        r"<?nvs
autoload 'Acme\Legacy' from '../vendor/acme/lib', '../vendor/acme/compat';
autoload links discover 'Framework' from '../../*/src';
autoload discover '../*/src';
autoload 'App';
$registry->discover();
$page->links();
",
    );
    let mut diags = Diagnostics::new();
    let stmts = parse_file(map.file(id), &mut diags);
    assert_eq!(stmts.len(), 6);
    assert_eq!(diags.iter().count(), 4, "{diags:?}");
    let every = "code: true, routes: true, commands: true, tests: true, discoverable: true, \
                 links: true";
    let calls = [
        Some(format!(
            r"autoload(['../vendor/acme/lib', '../vendor/acme/compat'], {{ prefix: 'Acme\Legacy', {every} }});"
        )),
        Some("autoload('../../*/src', { prefix: 'Framework', links: true });".to_owned()),
        Some(format!("autoload('../*/src', {{ {every} }});")),
        None,
    ];
    for ((stmt, diag), call) in stmts.iter().zip(diags.iter()).zip(calls) {
        assert!(matches!(stmt.kind, StmtKind::Error), "{stmt:?}");
        assert_eq!(diag.code, Some(code::E_EXPECTED_TOKEN), "{diag:?}");
        let help = diag.notes.join("\n");
        let fix = diag.suggestions.first().map(|fix| fix.replacement.clone());
        match call {
            Some(call) => {
                assert!(help.contains(&call), "{help}");
                assert_eq!(fix, Some(call));
                assert_eq!(diag.suggestions[0].span, stmt.span);
            }
            None => {
                assert!(
                    help.contains("autoload('../src', { prefix: 'App', code: true });"),
                    "{help}"
                );
                assert_eq!(fix, None);
            }
        }
    }
    assert!(matches!(stmts[4].kind, StmtKind::Expr(_)));
    assert!(matches!(stmts[5].kind, StmtKind::Expr(_)));
}

/// `rule:programs/autoload`: `routePath` takes a quoted string, kept as the
/// declaration's `route_path`. A second one is kept as a key, so the map
/// reports it as a key written twice.
#[test]
fn a_route_path_is_a_quoted_string_and_a_second_is_a_key() {
    let mut map = SourceMap::new();
    let id = map.add(
        "t.nvs",
        r"<?nvs
autoload('../src', {prefix: 'App', routePath: '/{class}', code: true, routePath: '/x'});
",
    );
    let mut diags = Diagnostics::new();
    let stmts = parse_file(map.file(id), &mut diags);
    assert!(!diags.has_errors(), "{diags:?}");
    let StmtKind::AutoloadDecl(decl) = &stmts[0].kind else {
        panic!("expected an autoload decl: {:?}", stmts[0]);
    };
    let route_path = decl.route_path.expect("a routePath");
    assert_eq!(text(&map, id, route_path.value), "'/{class}'");
    assert_eq!(text(&map, id, route_path.name), "routePath");
    let names: Vec<&str> = decl
        .keys
        .iter()
        .map(|key| text(&map, id, key.name))
        .collect();
    assert_eq!(names, ["code", "routePath"]);
}

/// A feature written as anything but `true` or `false` is
/// `E_AUTOLOAD_PATH_NOT_WRITTEN_DIRECTLY` at the value, and the rest of the
/// line still parses.
#[test]
fn a_feature_value_not_written_directly_is_reported_at_the_value() {
    let mut map = SourceMap::new();
    let id = map.add(
        "t.nvs",
        r"<?nvs
autoload('../src', {prefix: 'App', code: $on, routes: true});
",
    );
    let mut diags = Diagnostics::new();
    let stmts = parse_file(map.file(id), &mut diags);
    assert_eq!(diags.iter().count(), 1, "{diags:?}");
    assert!(
        diags
            .iter()
            .all(|d| d.code == Some(code::E_AUTOLOAD_PATH_NOT_WRITTEN_DIRECTLY)),
        "{diags:?}"
    );
    let primary = diags
        .iter()
        .next()
        .and_then(|d| d.labels.first())
        .map(|l| l.span);
    assert_eq!(text(&map, id, primary.expect("a label")), "$on");
    let StmtKind::AutoloadDecl(decl) = &stmts[0].kind else {
        panic!("expected an autoload decl: {:?}", stmts[0]);
    };
    assert_eq!(decl.keys.len(), 1);
    assert_eq!(text(&map, id, decl.keys[0].name), "routes");
}

/// `rule:programs/autoload`'s literal-only restriction, which is `require`'s
/// (`rule:statements/require-is-the-only-inclusion-construct`): a path assembled at run time could not contribute to a map
/// built at compile time. Each spelling reports once — a malformed
/// declaration is swallowed through its `;` rather than also failing on the
/// token the parser stopped at.
#[test]
fn an_autoload_path_that_is_not_a_literal_is_a_compile_error() {
    for src in [
        "autoload($dir, {prefix: 'App', code: true});",
        "autoload('./' . $sub, {prefix: 'App', code: true});",
        "autoload(\"$root/*/src\", {code: true});",
        "autoload('./', {prefix: \"App{$n}\", code: true});",
    ] {
        let (stmt, diags) = parse_stmt_with_diags(src);
        assert!(
            diags
                .iter()
                .any(|d| d.code == Some(code::E_AUTOLOAD_PATH_NOT_WRITTEN_DIRECTLY)),
            "expected E_AUTOLOAD_PATH_NOT_WRITTEN_DIRECTLY for {src:?}: {diags:?}"
        );
        assert_eq!(diags.iter().count(), 1, "for {src:?}: {diags:?}");
        assert!(
            matches!(stmt.kind, StmtKind::Error),
            "expected error recovery for {src:?}: {stmt:?}"
        );
    }
}

/// A call owes a path before its bag. Both misses are parse errors, and the
/// line is not kept.
#[test]
fn an_autoload_call_owes_a_path() {
    for src in ["autoload();", "autoload({prefix: 'App', code: true});"] {
        let (stmt, diags) = parse_stmt_with_diags(src);
        assert!(diags.has_errors(), "expected an error for {src:?}");
        assert!(
            matches!(stmt.kind, StmtKind::Error),
            "expected error recovery for {src:?}: {stmt:?}"
        );
    }
}

/// `rule:attributes/attach-sites-and-forms` has one form, `Name(field: value)`,
/// and a name written with no list at all attaches an empty literal rather
/// than a second kind of attribute.
#[test]
fn a_named_attribute_and_a_listless_one_carry_one_anon_object_payload() {
    let s = parse_stmt_ok(
        "#[Route(path: \"/users\", method: \"GET\"), Tag(tag: 1)] \
         #[Audit] \
         class UserController {}",
    );
    let StmtKind::ClassDecl(class) = s.kind else {
        panic!("expected a class decl: {s:?}");
    };
    assert_eq!(class.attributes.len(), 2);
    let named = &class.attributes[0].attributes[0];
    assert!(named.name.is_some());
    assert_eq!(named.fields.len(), 2);
    let second = &class.attributes[0].attributes[1];
    assert!(second.name.is_some());
    assert_eq!(second.fields.len(), 1);
    let listless = &class.attributes[1].attributes[0];
    assert!(listless.name.is_some());
    assert!(listless.fields.is_empty());
}

/// An attribute payload is `rule:types/anonymous-object`'s literal without its braces, so it
/// takes that literal's rules rather than an argument list's: a positional
/// value has no field name to be, in either form.
#[test]
fn an_attribute_payload_has_no_positional_field() {
    for src in [
        "#[Route(\"/users\")] class C {}",
        "#[{\"/users\"}] class C {}",
    ] {
        let (_, diags) = parse_stmt_with_diags(src);
        assert!(diags.has_errors(), "expected an error for {src:?}");
    }
}

/// The named form's name may be `Owner::Name`, an alias declared in `Owner`'s
/// body (`rule:attributes/attach-sites-and-forms`): the owner is the name and
/// the alias is the member, and the payload follows as for a plain name.
#[test]
fn an_attribute_name_may_be_an_owner_member() {
    let s = parse_stmt_ok("#[Shop\\Page::Meta(title: \"x\"), Page::Tag] class C {}");
    let StmtKind::ClassDecl(class) = s.kind else {
        panic!("expected a class decl: {s:?}");
    };
    let [with_list, listless] = class.attributes[0].attributes.as_slice() else {
        panic!("expected two attributes: {class:?}");
    };
    assert!(with_list.name.is_some() && with_list.member.is_some());
    assert_eq!(with_list.fields.len(), 1);
    assert!(listless.member.is_some());
    assert_eq!(listless.written_name(), Some(listless.payload));
}

/// A malformed attribute group is one error, and the declaration after it
/// parses: the rest of the group is skipped up to its own `]`, or up to the
/// declaration's first keyword when the `]` is missing.
#[test]
fn a_malformed_attribute_group_is_one_error() {
    for src in [
        "#[Page::] class C {}",
        "#[Page::Meta(title: \"x\"] class C {}",
        "#[Page::Meta(title: \"x\") Page::Meta(title: \"y\")] class C {}",
        "#[Page::Meta(title: [1, 2]) extra] class C {}",
        "#[Page::Meta(title: \"x\") class C {}",
    ] {
        let (stmt, diags) = parse_stmt_with_diags(src);
        assert_eq!(diags.iter().count(), 1, "for {src:?}: {diags:?}");
        assert!(
            matches!(stmt.kind, StmtKind::ClassDecl(_)),
            "expected the class to parse for {src:?}: {stmt:?}"
        );
    }
}

/// `rule:classes/a-constructor-return-carries-no-value`: the object
/// under construction is the result, so only the *value* is refused — a bare
/// `return;` still leaves early, and a `return` that belongs to a body nested
/// inside the constructor leaves that body instead.
#[test]
fn a_constructor_return_carries_no_value() {
    let refused = "class C { public function constructor() { return 1; } }";
    let (_, diags) = parse_stmt_with_diags(refused);
    let codes: Vec<_> = diags.iter().filter_map(|d| d.code).collect();
    assert_eq!(codes, vec![code::E_CONSTRUCTOR_RETURN_CARRIES_A_VALUE]);

    for src in [
        // The early exit the rule keeps.
        "class C { public function constructor() { return; } }",
        // An anonymous function's own body, and an ordinary method's.
        "class C { public function constructor() { $f = fn() => 1; } }",
        "class C { public function value(): int { return 1; } }",
        // A method declared inside the constructor's body does not inherit it.
        "class C { public function constructor() { class D { public function v(): int { return 1; } } } }",
    ] {
        let (_, diags) = parse_stmt_with_diags(src);
        assert!(
            !diags
                .iter()
                .any(|d| d.code == Some(code::E_CONSTRUCTOR_RETURN_CARRIES_A_VALUE)),
            "{src}: {diags:?}"
        );
    }
}

/// A `readonly` property with a hook is refused at the hook, and the same hook
/// on a property that is not `readonly` is not.
#[test]
fn a_readonly_property_has_no_hook() {
    let (_, diags) =
        parse_stmt_with_diags("class C { public readonly int $n { get => $this->n; } }");
    let codes: Vec<_> = diags.iter().filter_map(|d| d.code).collect();
    assert_eq!(codes, vec![code::E_READONLY_PROPERTY_WITH_HOOK]);

    let (_, diags) = parse_stmt_with_diags("class C { public int $n { get => $this->n; } }");
    assert!(!diags.has_errors(), "{diags:?}");
}

/// `rule:classes/a-readonly-property-declares-no-default`: a property
/// whose single assignment is its own default is a per-instance constant, and
/// `const` already spells one. The refusal lands on the value, and a property
/// that is not `readonly` keeps its default.
#[test]
fn a_readonly_property_declares_no_default() {
    let (_, diags) = parse_stmt_with_diags("class C { public readonly int $n = 1; }");
    let codes: Vec<_> = diags.iter().filter_map(|d| d.code).collect();
    assert_eq!(codes, vec![code::E_READONLY_PROPERTY_WITH_DEFAULT]);

    for src in [
        "class C { public int $n = 1; }",
        "class C { public readonly int $n; }",
    ] {
        let (_, diags) = parse_stmt_with_diags(src);
        assert!(!diags.has_errors(), "{src}: {diags:?}");
    }
}

/// The members of the one class or interface `src` declares.
fn owner_members(src: &str) -> Vec<ClassMember> {
    match parse_stmt_ok(src).kind {
        StmtKind::ClassDecl(class) => class.members,
        StmtKind::InterfaceDecl(interface) => interface.members,
        other => panic!("expected a class or an interface: {other:?}"),
    }
}

#[test]
fn an_enum_is_a_member_of_a_class_body() {
    // `rule:enums/class-scoped-enum`: the body owns the enum, beside a
    // property that uses it, and the member is the file-scope declaration.
    let members = owner_members(
        "final class Order { \
             /// Where an order is.\n\
             #[Meta] enum Status: uint { Open, Paid = 4, } \
             public Status $status = Status::Open; \
         }",
    );
    assert_eq!(members.len(), 2);
    let ClassMemberKind::Enum(decl) = &members[0].kind else {
        panic!("expected an enum member: {:?}", members[0]);
    };
    assert_eq!(decl.cases.len(), 2);
    assert!(decl.backing.is_some());
    assert_eq!(decl.attributes.len(), 1);
    assert!(
        members[0].doc.is_some(),
        "the `///` run hangs on the member"
    );
    assert!(decl.doc.is_none());
    assert!(matches!(members[1].kind, ClassMemberKind::Property(_)));
}

#[test]
fn an_enum_is_a_member_of_an_interface_body() {
    let members = owner_members(
        "interface Shipment { enum Carrier { Post, Courier } \
             public function carrier(): Carrier; }",
    );
    assert_eq!(members.len(), 2);
    assert!(matches!(&members[0].kind, ClassMemberKind::Enum(d) if d.cases.len() == 2));
}

#[test]
fn a_modifier_in_front_of_a_member_enum_is_refused() {
    // One `E0133`, and the declaration is kept.
    let (s, diags) = parse_stmt_with_diags("class Order { private enum Status { Open } }");
    let codes: Vec<_> = diags.iter().filter_map(|d| d.code).collect();
    assert_eq!(
        codes,
        vec![code::E_TYPE_ALIAS_TAKES_NO_MODIFIER_OR_ATTRIBUTE]
    );
    let StmtKind::ClassDecl(class) = s.kind else {
        panic!("expected a class decl: {s:?}");
    };
    assert!(matches!(class.members[0].kind, ClassMemberKind::Enum(_)));
}

#[test]
fn a_use_of_a_class_member_is_one_diagnostic_and_imports_nothing() {
    let (s, diags) = parse_stmt_with_diags("use Shop\\Order::Status;");
    let codes: Vec<_> = diags.iter().filter_map(|d| d.code).collect();
    assert_eq!(codes, vec![code::E_IMPORT_ALIAS_UNSUPPORTED]);
    assert!(matches!(s.kind, StmtKind::Error), "{s:?}");
}

#[test]
fn a_class_or_interface_in_a_class_body_is_one_diagnostic() {
    for src in [
        "class Order { class Line { public int $n = 1; } public int $id = 0; }",
        "class Order { final class Line {} }",
        "interface Shop { interface Basket { public function size(): int; } }",
    ] {
        let (s, diags) = parse_stmt_with_diags(src);
        let codes: Vec<_> = diags.iter().filter_map(|d| d.code).collect();
        assert_eq!(
            codes,
            vec![code::E_NESTED_TYPE_DECLARATION_UNSUPPORTED],
            "{src}"
        );
        assert!(
            matches!(s.kind, StmtKind::ClassDecl(_) | StmtKind::InterfaceDecl(_)),
            "{src}: the owner still parses"
        );
    }
}

/// `rule:types/class-reference`: `class<` after a modifier starts a property's
/// type. It is not a nested class declaration.
#[test]
fn a_class_reference_property_in_a_class_body_parses() {
    let s = parse_stmt_ok(
        "class Zoo { public class<Animal> $kind = Dog::class; private static ?class<Animal> $last = null; }",
    );
    let StmtKind::ClassDecl(class) = s.kind else {
        panic!("expected a class decl: {s:?}");
    };
    assert_eq!(class.members.len(), 2, "{:?}", class.members);
    assert!(
        class
            .members
            .iter()
            .all(|member| matches!(member.kind, ClassMemberKind::Property(_))),
        "{:?}",
        class.members
    );
}

#[test]
fn an_enum_in_an_enum_body_is_one_diagnostic() {
    let (s, diags) = parse_stmt_with_diags("enum Status { Open, enum Reason { Late } Paid }");
    let codes: Vec<_> = diags.iter().filter_map(|d| d.code).collect();
    assert_eq!(codes, vec![code::E_ENUM_MEMBER_UNSUPPORTED]);
    let StmtKind::EnumDecl(decl) = s.kind else {
        panic!("expected an enum decl: {s:?}");
    };
    assert_eq!(decl.cases.len(), 2, "the cases around it are kept");
    assert!(decl.members.is_empty(), "the refused enum is not kept");
}

#[test]
fn a_type_reaches_a_case_of_a_class_scoped_enum() {
    let s = parse_stmt_ok(
        "class Label { public function of(Shop\\Order::Status::Paid|Order::Status $s): void {} }",
    );
    let StmtKind::ClassDecl(class) = s.kind else {
        panic!("expected a class decl: {s:?}");
    };
    let ClassMemberKind::Method(m) = &class.members[0].kind else {
        panic!("expected a method: {:?}", class.members[0]);
    };
    let Some(TypeKind::Union(atoms)) = m.params[0].ty.as_ref().map(|t| &t.kind) else {
        panic!("expected a union: {:?}", m.params[0].ty);
    };
    assert!(matches!(
        atoms[0].kind,
        TypeKind::Atom(TypeAtom::MemberCase(..))
    ));
    assert!(matches!(
        atoms[1].kind,
        TypeKind::Atom(TypeAtom::Member(..))
    ));
}

#[test]
fn an_expression_chains_two_double_colons_to_a_case() {
    // `Order::Status::Paid` in value position is a constant read on a
    // constant read; which one is the owned enum is the checker's question.
    let e = parse_ok("Order::Status::Paid");
    let ExprKind::ClassConstAccess { class, .. } = e.kind else {
        panic!("expected a class constant access: {e:?}");
    };
    assert!(matches!(
        class,
        crate::ast::ClassTarget::Expr(inner) if matches!(inner.kind, ExprKind::ClassConstAccess { .. })
    ));
}

#[test]
fn a_member_enum_is_walked_with_its_cases() {
    let tree = crate::walk::of_source(
        "t.nvs",
        "<?nvs\nfinal class Order {\n    enum Status { Open, Paid }\n}\n",
    )
    .expect("parses");
    let decl = tree
        .descendants()
        .into_iter()
        .find(|n| n.kind == "EnumDecl")
        .expect("the member enum is a node");
    let kinds: Vec<_> = decl.children.iter().map(|n| n.kind).collect();
    assert_eq!(kinds, vec!["EnumCase", "EnumCase"]);
    assert!(decl.name.is_some());
}

/// Asserts `src` parses as one statement reporting `E0247` exactly `times`
/// times, so a refusal reported twice for one name cannot pass.
fn assert_reserved(src: &str, times: usize) {
    let (_, diags) = parse_stmt_with_diags(src);
    let found = diags
        .iter()
        .filter(|d| d.code == Some(code::E_RESERVED_FOR_FUTURE_USE))
        .count();
    assert_eq!(found, times, "{src:?}: {diags:?}");
}

/// `rule:statements/let-and-is-are-reserved`: neither word names a class, an
/// interface, an enum, an enum case, a constant or a `type` alias.
#[test]
fn let_and_is_name_no_declaration() {
    for word in ["let", "is"] {
        assert_reserved(&format!("class {word} {{}}"), 1);
        assert_reserved(&format!("interface {word} {{}}"), 1);
        assert_reserved(&format!("enum {word} {{ A }}"), 1);
        assert_reserved(&format!("enum E {{ {word} }}"), 1);
        assert_reserved(&format!("class C {{ public const int {word} = 1; }}"), 1);
        assert_reserved(&format!("type {word} = int;"), 1);
    }
    // The upper-case spelling is an ordinary name, as for every reserved word.
    parse_stmt_ok("class Is {}");
    parse_stmt_ok("class Let {}");
}

/// `rule:statements/let-and-is-are-reserved`: a method is a function for this
/// rule, and a parameter is refused by its name after the `$`.
#[test]
fn let_and_is_name_no_method_and_no_parameter() {
    for word in ["let", "is"] {
        assert_reserved(
            &format!("class C {{ public static function {word}(): int {{ return 1; }} }}"),
            1,
        );
        assert_reserved(
            &format!("interface I {{ public function {word}(): int; }}"),
            1,
        );
        assert_reserved(
            &format!("class C {{ public function run(int ${word}): int {{ return 1; }} }}"),
            1,
        );
        assert_reserved(
            &format!("class C {{ public function constructor(public int ${word}) {{}} }}"),
            1,
        );
    }
    // A name that only starts with either word is not reserved.
    parse_stmt_ok(
        "class C { public static function isEven(int $isSet, int $letter): bool { return true; } }",
    );
}

/// Parses `src` as a whole file, returning its map, its statements and every
/// diagnostic.
fn parse_whole(src: &str) -> (SourceMap, nvs_diagnostics::SourceId, Vec<Stmt>, Diagnostics) {
    let mut map = SourceMap::new();
    let id = map.add("t.nvs", src.to_owned());
    let mut diags = Diagnostics::new();
    let stmts = parse_file(map.file(id), &mut diags);
    (map, id, stmts, diags)
}

/// The codes `src` reports, in order.
fn codes_of(src: &str) -> Vec<&'static str> {
    let (_, _, _, diags) = parse_whole(src);
    diags
        .iter()
        .filter_map(|d| d.code.map(|code| code.as_str()))
        .collect()
}

/// `rule:attributes/an-attribute-is-declared-with-its-sites`: a file-scope
/// declaration keeps `repeatable`, its name, each site word with its span, its
/// fields and the `///` doc of the declaration and of each field.
#[test]
fn an_attribute_declaration_at_file_scope() {
    let (map, id, stmts, diags) = parse_whole(
        "<?nvs\n/// Adds an index.\nrepeatable attribute Index on class, method {\n    \
         /// The columns.\n    columns: string,\n    unique?: bool,\n}\n",
    );
    assert!(!diags.has_errors(), "{diags:?}");
    let StmtKind::AttributeDecl(decl) = &stmts[0].kind else {
        panic!("expected an attribute declaration: {stmts:?}");
    };
    assert!(decl.doc.is_some());
    assert_eq!(
        decl.repeatable.map(|s| text(&map, id, s)),
        Some("repeatable")
    );
    assert_eq!(text(&map, id, decl.name.span), "Index");
    let sites: Vec<_> = decl.sites.iter().map(|w| w.site).collect();
    assert_eq!(sites, [AttributeSite::Class, AttributeSite::Method]);
    assert_eq!(text(&map, id, decl.sites[1].span), "method");
    assert_eq!(decl.fields.len(), 2);
    assert!(decl.fields[0].required && !decl.fields[1].required);
    assert!(decl.fields[0].doc.is_some() && decl.fields[1].doc.is_none());
    assert!(text(&map, id, decl.body).starts_with('{'));
}

/// A class or interface body owns an attribute declaration, and the run above
/// it hangs on the member. `attribute` stays a name a program may use.
#[test]
fn an_attribute_declaration_in_a_class_and_an_interface_body() {
    for owner in ["abstract class Storable", "interface Exportable"] {
        let (map, id, stmts, diags) = parse_whole(&format!(
            "<?nvs\n{owner} {{\n    /// Sets a column.\n    \
             attribute Column on property, parameter {{ name: string }}\n}}\n"
        ));
        assert!(!diags.has_errors(), "`{owner}`: {diags:?}");
        let members = match &stmts[0].kind {
            StmtKind::ClassDecl(class) => &class.members,
            StmtKind::InterfaceDecl(iface) => &iface.members,
            other => panic!("expected a body declaration: {other:?}"),
        };
        assert!(members[0].doc.is_some());
        let ClassMemberKind::Attribute(decl) = &members[0].kind else {
            panic!("expected an attribute member: {:?}", members[0]);
        };
        assert_eq!(text(&map, id, decl.name.span), "Column");
        assert!(decl.repeatable.is_none() && decl.doc.is_none());
    }
    assert!(codes_of("<?nvs\nclass attribute {}\n$attribute = 1;\n").is_empty());
}

/// A `///` run above a field of any shape type is that field's doc, and is
/// never reported as documenting nothing.
#[test]
fn a_doc_comment_above_a_shape_field_is_its_doc() {
    let (_, _, stmts, diags) =
        parse_whole("<?nvs\ntype Address = {\n    /// The street.\n    street: string,\n};\n");
    assert!(diags.is_empty(), "{diags:?}");
    let StmtKind::TypeAliasDecl(alias) = &stmts[0].kind else {
        panic!("expected an alias: {stmts:?}");
    };
    let TypeKind::Atom(TypeAtom::Shape(fields)) = &alias.ty.kind else {
        panic!("expected a shape: {alias:?}");
    };
    assert!(fields[0].doc.is_some());
}

/// `E0140`: the bare `#[{…}]` is one error, and the class after it parses.
#[test]
fn the_bare_attribute_form_is_one_error() {
    assert_eq!(codes_of("<?nvs\n#[{a: 1}]\nclass Box {}\n"), ["E0140"]);
    let (_, _, stmts, _) = parse_whole("<?nvs\n#[{a: 1}]\nclass Box {}\n");
    assert!(matches!(stmts[0].kind, StmtKind::ClassDecl(_)), "{stmts:?}");
}

/// `E0141`: a missing `on`, an empty list and a word that is not a site are
/// each one error, and the declaration is kept.
#[test]
fn an_attribute_declaration_needs_its_sites() {
    assert_eq!(codes_of("<?nvs\nattribute A { a: int }\n"), ["E0141"]);
    assert_eq!(codes_of("<?nvs\nattribute A on { a: int }\n"), ["E0141"]);
    assert_eq!(
        codes_of("<?nvs\nattribute A on class, any { a: int }\n"),
        ["E0141"]
    );
    let (_, _, stmts, _) = parse_whole("<?nvs\nattribute A on class, any { a: int }\n");
    let StmtKind::AttributeDecl(decl) = &stmts[0].kind else {
        panic!("expected an attribute declaration: {stmts:?}");
    };
    assert_eq!(decl.sites.len(), 1);
    assert_eq!(decl.fields.len(), 1);
}

/// `E0142`: an enum body declares no attribute, and the case after it parses.
#[test]
fn an_enum_body_declares_no_attribute() {
    let src =
        "<?nvs\nenum Color: int {\n    attribute Shade on class { a: int }\n    Red = 1,\n}\n";
    assert_eq!(codes_of(src), ["E0142"]);
    let (_, _, stmts, _) = parse_whole(src);
    let StmtKind::EnumDecl(decl) = &stmts[0].kind else {
        panic!("expected an enum: {stmts:?}");
    };
    assert_eq!(decl.cases.len(), 1);
    assert!(decl.members.is_empty());
}

/// `E0133`: an attribute declaration takes no modifier and no attribute group.
#[test]
fn an_attribute_declaration_takes_no_decoration() {
    assert_eq!(
        codes_of("<?nvs\nclass C {\n    public attribute A on class { a: int }\n}\n"),
        ["E0133"]
    );
    assert_eq!(
        codes_of("<?nvs\n#[Meta]\nattribute A on class { a: int }\n"),
        ["E0133"]
    );
}

/// `rule:classes/an-extend-block-adds-members-to-a-type`: the target, its
/// bound parameters, the name after `as` and the class body, with and without
/// a leading attribute group.
#[test]
fn extend_block_parses_its_target_and_name() {
    let src = "extend Core\\ObjectMap<K, V> as Index { \
                   public function first(): ?V { return null; } \
                   public const int LIMIT = 10; \
               }";
    let s = parse_stmt_ok(src);
    let StmtKind::ExtendDecl(decl) = s.kind else {
        panic!("expected an extend block: {s:?}");
    };
    let width = |span: Span| span.end - span.start;
    assert_eq!(
        width(decl.target.span),
        u32::try_from("Core\\ObjectMap".len()).unwrap()
    );
    assert_eq!(decl.type_params.len(), 2);
    assert_eq!(width(decl.name.span), u32::try_from("Index".len()).unwrap());
    assert_eq!(decl.members.len(), 2);
    assert!(matches!(decl.members[0].kind, ClassMemberKind::Method(_)));
    assert!(matches!(decl.members[1].kind, ClassMemberKind::Const(_)));

    let s = parse_stmt_ok("#[Core\\Deprecated] extend Shop\\Order as Totals { }");
    let StmtKind::ExtendDecl(decl) = s.kind else {
        panic!("expected an attributed extend block: {s:?}");
    };
    assert_eq!(decl.attributes.len(), 1);
    assert!(decl.type_params.is_empty());
    assert!(decl.members.is_empty());

    let (_, diags) = parse_stmt_with_diags("extend Shop\\Order { }");
    assert!(diags.has_errors(), "a block with no `as` name is an error");

    let codes = codes_of("<?nvs\nclass A { extend Shop\\Order as B { } }\n");
    assert_eq!(
        codes,
        ["E0233"],
        "a block in a class body is a nested declaration"
    );
}

/// `extend` is contextual: only a statement that starts with it and a second
/// name is a block, so a method, a property, a variable and a call keep it.
#[test]
fn extend_block_word_stays_an_identifier_elsewhere() {
    for src in [
        "$extend = 1;",
        "$box->extend($other);",
        "Shop::extend();",
        "$a = $b->extend;",
    ] {
        let s = parse_stmt_ok(src);
        assert!(
            !matches!(s.kind, StmtKind::ExtendDecl(_)),
            "`{src}` is no block: {s:?}"
        );
    }
    let s =
        parse_stmt_ok("class Box { public int $extend = 0; public function extend(): void {} }");
    let StmtKind::ClassDecl(class) = s.kind else {
        panic!("expected a class: {s:?}");
    };
    assert_eq!(class.members.len(), 2);
}
