//! Seeding the checker's signature table with the members of every
//! compiler-declared global interface.
//!
//! [`nvs_hir::interfaces`] is the one home for *which* global interfaces the
//! compiler declares and what type parameters each takes; this is the one
//! place all twelve — `Comparable`, `Stringable`, `Parses`, `PropertyObserver`,
//! `PropertyChangeObserver`, `PropertyGuard`, `LateInit`, `Revocable`,
//! `Iterable<T>`, `Iterator<T>`, `KeyedIterable<K, V>` and
//! `KeyedIterator<K, V>` — become member
//! signatures, in exactly the
//! [`ClassSignature`](crate::signatures::ClassSignature) shape
//! [`crate::error_lib`] gives the exception tree and [`crate::core_lib`]
//! gives `Core`. After this point `resolve_method` finds
//! `Iterator::advance` the way it finds `Animal::name`.
//!
//! The module keeps the name it had when `rule:iteration/two-interfaces`'s two iteration
//! interfaces were the only ones seeded here; the two older ones joined them
//! rather than getting a second seeding path, because one roster with two
//! places to look is how the halves drift.
//!
//! # Why the members are written here and not in `nvs-hir`
//!
//! `current(): T` needs a [`TypeId`] for `T`, and `iterate(): Iterator<T>`
//! needs one for a generic class applied to it — neither exists outside this
//! crate's interner. The parameter *names* are read back off
//! [`nvs_hir::interfaces::type_params`] rather than spelled again here, so
//! the two halves cannot drift: rename `T` there and every signature below
//! follows.
//!
//! # `compareTo`'s parameter is `Comparable`, and that is `self` here
//!
//! `rule:classes/comparable` writes the
//! member as `compareTo(self $other): int`, and `self` in the declaration
//! this seeds *is* `Comparable` — an implementation narrows it to its own
//! class. Nothing is lost by
//! the wider seeded spelling: the rule that two operands of an ordering
//! operator must be the *same* class is enforced at the operator instead
//! ([`crate::expr::operators`]), where both operands' static types are in
//! hand, and never by this parameter.
//!
//! # Every member but three is bodiless, and that is what makes them dispatch
//!
//! [`MethodSig::has_body`] is false for every member here except
//! `Parses::tryParse`, `Revocable::revoke` and `Revocable::isRevoked`. That is
//! not bookkeeping: a call resolving to a bodiless
//! declaration has no compiled function to name, so it dispatches on the
//! receiver's runtime class — which is precisely what driving a cursor whose
//! concrete class the loop never knows requires.
//!
//! `revoke` and `isRevoked` are run by the runtime, and no class may declare
//! them (`rule:classes/revocable-objects`). `tryParse` is the one
//! `rule:classes/interface-default-methods` default a class may replace, and
//! `rule:expressions/try-parse` is why: `tryParse` **is**
//! `parse` with the throw caught, so an interface that required both members
//! would hand every implementor the two-implementations-of-one-predicate
//! failure that rule exists to forbid. Carrying it as a default makes the
//! drift unwritable rather than discouraged, and [`crate::conformance`] then
//! owes nothing for it.
//!
//! # Conformance is checked, and this is what asked for it
//!
//! A class claiming `implements Iterator<int>` and forgetting `advance` would
//! end in a dispatch to nothing rather than in a call the author wrote by
//! hand — which is why [`crate::conformance`] exists and why it landed
//! alongside the iteration pair. That module owns the rule and its
//! exemptions, and it reads this table: seeding `compareTo` and `toString`
//! here is what makes `class Money implements Comparable {}` owe a body,
//! which it always should have.

use nvs_hir::QName;
use nvs_hir::interfaces::{
    COMPARABLE, ITERABLE, ITERATOR, KEYED_ITERABLE, KEYED_ITERATOR, LATE_INIT, PARSES,
    PROPERTY_CHANGE_OBSERVER, PROPERTY_GUARD, PROPERTY_OBSERVER, REVOCABLE, STRINGABLE,
};
use rustc_hash::FxHashMap;

use crate::signatures::{MethodSig, SignatureTable};
use crate::ty::{TypeId, TypeInterner};

/// The reference card of `Revocable` (`member` is `None`) or of one of its
/// two members, and `None` for any other member.
///
/// The cards sit beside the seeding below, as `rule:core-api/reference-card`
/// keeps a card beside its declaration. `Revocable` has no registry row, so
/// this is the one home of what a hover shows for it (`nvs_lsp::hover`).
#[must_use]
pub fn revocable_card(member: Option<&str>) -> Option<&'static str> {
    match member {
        None => Some(
            "An object that can be revoked. After `revoke()`, the object is removed from every \
             `Core\\ObjectMap`, `Core\\ObjectSet` and `Core\\Heap`, and any other use of it throws \
             `RevokedObjectError`.",
        ),
        Some("revoke") => Some(
            "Revokes this object and removes it from every `Core\\ObjectMap`, `Core\\ObjectSet` \
             and `Core\\Heap`. After that, a property read or a method call throws \
             `RevokedObjectError`. A second call does nothing.",
        ),
        Some("isRevoked") => Some("Returns `true` if `revoke()` was called on this object."),
        Some(_) => None,
    }
}

/// Adds `Comparable`, `Stringable`, `Parses`, `PropertyObserver`,
/// `PropertyChangeObserver`, `PropertyGuard`, `LateInit`, `Revocable`,
/// `Iterable<T>`, `Iterator<T>` and their two keyed twins to `table`.
///
/// Called once, alongside [`crate::core_lib::seed`] and
/// [`crate::error_lib::seed`], at the head of
/// [`build_signatures`](crate::signatures::build_signatures).
pub(crate) fn seed(table: &mut SignatureTable, interner: &mut TypeInterner) {
    let comparable = interner.class(QName::parse(COMPARABLE));
    let int_ty = interner.int();
    table.seed_class(
        QName::parse(COMPARABLE),
        FxHashMap::default(),
        [(
            "compareTo".to_owned(),
            // `rule:classes/comparable` writes `compareTo(self $other): int`.
            bodiless(&["other"], vec![comparable], int_ty),
        )]
        .into_iter()
        .collect(),
    );

    let string_ty = interner.string();
    table.seed_class(
        QName::parse(STRINGABLE),
        FxHashMap::default(),
        [("toString".to_owned(), bodiless(&[], Vec::new(), string_ty))]
            .into_iter()
            .collect(),
    );

    // `Parses`, written as `nvs_hir::interfaces::PARSES`'s doc spells it:
    // `parse(tainted string $s): static` and `format(): tainted string`
    // required, `tryParse(tainted string $s): ?static` carried as a default. The text at every binding site
    // arrived from outside the process, so the contract says `tainted` rather
    // than letting each implementor discover it (`rule:security/tainted-sources`); the object it
    // answers carries no taint, because taint is a property of `string` and
    // `bytes` and not of a class (`rule:security/tainted-qualifier`).
    let parses = interner.class(QName::parse(PARSES));
    let tainted_string_ty = interner.tainted_string();
    let null_ty = interner.null();
    let maybe_parses = interner.make_union([parses, null_ty]);
    let mut parse = bodiless(&["s"], vec![tainted_string_ty], parses);
    // `static` interns to the declaring class exactly as `crate::lower` interns
    // a written one, and `returns_static` is the bit that makes `Slug::parse`
    // answer `Slug` at the call site — see `MethodSig::returns_static`.
    parse.is_static = true;
    parse.returns_static = true;
    parse.return_binds_static = true;
    // `tryParse`'s `?static` binds nothing: a call can only reach it through
    // the interface itself, so the nullable is interned over the interface's
    // own class and a call site has no other class to put there. `returns_static`
    // stays false because an implementor answering `?Slug` is not dropping a
    // promise (`E0404`). `has_body` is what makes an implementor owe nothing for
    // this member, and what lets one declare its own. It does not make the
    // interface's own body reachable through an implementor: nothing declares a
    // reserved interface in source, so `nvs_hir::members` finds no entry to
    // inherit and `Slug::tryParse($s)` is `E0309`.
    let mut try_parse = bodiless(&["s"], vec![tainted_string_ty], maybe_parses);
    try_parse.is_static = true;
    try_parse.has_body = true;
    // `format(): tainted string`, required, on the instance: the text `parse`
    // reads, written back. It is what `Core\Router::url` and
    // `Core\Uri::buildQuery` write for the value. It answers `tainted string`
    // because most implementors keep the text `parse` was given, and both
    // writers launder it by encoding. An implementor whose text is clean
    // declares `format(): string`, the narrower return.
    let format = bodiless(&[], Vec::new(), tainted_string_ty);
    table.seed_class(
        QName::parse(PARSES),
        FxHashMap::default(),
        [
            ("parse".to_owned(), parse),
            ("tryParse".to_owned(), try_parse),
            ("format".to_owned(), format),
        ]
        .into_iter()
        .collect(),
    );

    // `rule:classes/property-observer`'s pair, written exactly as that rule
    // spells it. `$value` is `mixed` because one observer sees properties of
    // every type, which is the boundary shape `rule:types/conversion` reserves
    // `mixed` for; both return `void` because an observer reports and does not
    // decide.
    let void_ty = interner.void();
    let mixed_ty = interner.mixed();
    table.seed_class(
        QName::parse(PROPERTY_OBSERVER),
        FxHashMap::default(),
        [
            (
                "onPropertyGet".to_owned(),
                bodiless(&["name", "value"], vec![string_ty, mixed_ty], void_ty),
            ),
            (
                "onPropertySet".to_owned(),
                bodiless(&["name", "value"], vec![string_ty, mixed_ty], void_ty),
            ),
        ]
        .into_iter()
        .collect(),
    );

    // `PropertyChangeObserver`'s one member, with the shape of
    // `onPropertySet`: it is told the same committed value, and only when that
    // value differs from the old one.
    table.seed_class(
        QName::parse(PROPERTY_CHANGE_OBSERVER),
        FxHashMap::default(),
        [(
            "onPropertyChanged".to_owned(),
            bodiless(&["name", "value"], vec![string_ty, mixed_ty], void_ty),
        )]
        .into_iter()
        .collect(),
    );

    // `PropertyGuard`'s pair. `$keys` is the key path of an element write and
    // `[]` for a whole write; both return `void`, because a guard stops a write
    // by throwing and never changes the value.
    let string_array_ty = interner.array(string_ty);
    table.seed_class(
        QName::parse(PROPERTY_GUARD),
        FxHashMap::default(),
        [
            (
                "beforePropertySet".to_owned(),
                bodiless(
                    &["name", "value", "keys"],
                    vec![string_ty, mixed_ty, string_array_ty],
                    void_ty,
                ),
            ),
            (
                "beforePropertyUnset".to_owned(),
                bodiless(&["name", "keys"], vec![string_ty, string_array_ty], void_ty),
            ),
        ]
        .into_iter()
        .collect(),
    );

    // `rule:classes/late-init-initializes-on-the-first-read`'s one member. It
    // returns `void`: the read that called it reads the slot again.
    table.seed_class(
        QName::parse(LATE_INIT),
        FxHashMap::default(),
        [(
            "initProperty".to_owned(),
            bodiless(&["name"], vec![string_ty], void_ty),
        )]
        .into_iter()
        .collect(),
    );

    let bool_ty = interner.bool_ty();
    // `rule:classes/revocable-objects`' two members, whose cards are
    // [`revocable_card`]'s. Each has a body, so an
    // implementor owes nothing for it. The runtime runs both, and
    // `crate::conformance::reject_revocable_redeclaration` stops a class from
    // declaring either again.
    let mut revoke = bodiless(&[], Vec::new(), void_ty);
    revoke.has_body = true;
    let mut is_revoked = bodiless(&[], Vec::new(), bool_ty);
    is_revoked.has_body = true;
    table.seed_class(
        QName::parse(REVOCABLE),
        FxHashMap::default(),
        [
            ("revoke".to_owned(), revoke),
            ("isRevoked".to_owned(), is_revoked),
        ]
        .into_iter()
        .collect(),
    );

    let iterator_elem = elem_var(ITERATOR, interner);
    table.seed_class(
        QName::parse(ITERATOR),
        FxHashMap::default(),
        [
            ("advance".to_owned(), bodiless(&[], Vec::new(), bool_ty)),
            (
                "current".to_owned(),
                bodiless(&[], Vec::new(), iterator_elem),
            ),
        ]
        .into_iter()
        .collect(),
    );

    let iterable_elem = elem_var(ITERABLE, interner);
    let cursor = interner.generic_class(QName::parse(ITERATOR), vec![iterable_elem]);
    table.seed_class(
        QName::parse(ITERABLE),
        FxHashMap::default(),
        [("iterate".to_owned(), bodiless(&[], Vec::new(), cursor))]
            .into_iter()
            .collect(),
    );

    // `rule:iteration/keyed-interfaces`'s pair. The cursor shares `advance` and
    // `current` with `Iterator<T>`, so one class may implement both when `T`
    // is `V`, and adds `key()`.
    let (cursor_key, cursor_value) = key_value_vars(KEYED_ITERATOR, interner);
    table.seed_class(
        QName::parse(KEYED_ITERATOR),
        FxHashMap::default(),
        [
            ("advance".to_owned(), bodiless(&[], Vec::new(), bool_ty)),
            ("key".to_owned(), bodiless(&[], Vec::new(), cursor_key)),
            (
                "current".to_owned(),
                bodiless(&[], Vec::new(), cursor_value),
            ),
        ]
        .into_iter()
        .collect(),
    );

    let (keyed_key, keyed_value) = key_value_vars(KEYED_ITERABLE, interner);
    let keyed_cursor =
        interner.generic_class(QName::parse(KEYED_ITERATOR), vec![keyed_key, keyed_value]);
    table.seed_class(
        QName::parse(KEYED_ITERABLE),
        FxHashMap::default(),
        [(
            "iterateKeyed".to_owned(),
            bodiless(&[], Vec::new(), keyed_cursor),
        )]
        .into_iter()
        .collect(),
    );
}

/// The interned type variables standing for `interface`'s key and value
/// parameters, in that order: [`elem_var`]'s twin for the keyed pair.
///
/// Panics if the roster gives it anything other than exactly two, for
/// [`elem_var`]'s reason.
fn key_value_vars(interface: &str, interner: &mut TypeInterner) -> (TypeId, TypeId) {
    let params = nvs_hir::interfaces::type_params(interface)
        .unwrap_or_else(|| panic!("`{interface}` is not on the reserved-interface roster"));
    let [key, value] = params else {
        panic!("`{interface}` should declare exactly two type parameters, got {params:?}")
    };
    (interner.type_var(*key), interner.type_var(*value))
}

/// The interned type variable standing for `interface`'s sole type parameter.
///
/// Panics if the roster gives it anything other than exactly one — the two
/// *generic* entries are the only ones it is called for, and a
/// silently-wrong element type would be far worse than a build that stops.
fn elem_var(interface: &str, interner: &mut TypeInterner) -> TypeId {
    let params = nvs_hir::interfaces::type_params(interface)
        .unwrap_or_else(|| panic!("`{interface}` is not on the reserved-interface roster"));
    let [name] = params else {
        panic!("`{interface}` should declare exactly one type parameter, got {params:?}")
    };
    interner.type_var(*name)
}

/// One interface method in the shape most of this roster's members take: an
/// instance member, declared without a default, answering a type of its own
/// rather than the called class. `Parses`' pair starts here too and flips the
/// three bits it differs in, which keeps the fields nothing varies in — the
/// visibility, the empty `param_quals`, the absent defaults — written once.
///
/// `names` is the parameter list the rule declaring the interface writes, one per
/// entry of `params`: being callable by name is `rule:core-api/shape-rules` R2's rule for
/// `Core` but the *language's* rule for everything (`rule:types/arrays`), so a
/// reserved interface is not the one surface a `name:` cannot reach.
///
/// `pub(crate)` for [`crate::core_lib`], whose `Core` interfaces a program
/// implements (`nvs_stdlib::registry::CoreContract`) are members of exactly
/// this shape.
pub(crate) fn bodiless(names: &[&str], params: Vec<TypeId>, return_ty: TypeId) -> MethodSig {
    debug_assert_eq!(
        names.len(),
        params.len(),
        "a reserved interface member names one parameter per slot"
    );
    MethodSig {
        inout: vec![false; params.len()].into(),
        covariant: std::sync::Arc::default(),
        // A reserved interface is declared by its own rule, not by a registry
        // row, so nothing classified it — see `MethodSig::param_quals`.
        param_quals: std::sync::Arc::default(),
        param_text: std::sync::Arc::default(),
        core_class: None,
        rare: None,
        defaults: vec![None; params.len()].into(),
        param_names: names.iter().map(|name| (*name).to_owned()).collect(),
        params: params.into(),
        variadic: false,
        return_ty,
        // `rule:iteration/concrete-generic-implements`'s two interfaces answer `T` and `bool`, never the
        // called class — see `MethodSig::returns_static`.
        returns_static: false,
        return_binds_static: false,
        // Overridden for `Parses`, whose pair is `public static`.
        is_static: false,
        interface_private: false,
        visibility: nvs_syntax::ast::Visibility::Public,
        has_body: false,
        generator: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::signatures::resolve_method;
    use nvs_diagnostics::{Diagnostics, SourceMap};
    use nvs_hir::{ClassGraph, resolve_file};
    use nvs_syntax::parse_file;

    fn seeded() -> (SignatureTable, TypeInterner) {
        let mut table = SignatureTable::new();
        let mut interner = TypeInterner::new();
        seed(&mut table, &mut interner);
        (table, interner)
    }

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

    #[test]
    fn the_cursor_declares_its_two_members() {
        let (table, interner) = seeded();
        let graph = ClassGraph::default();
        let (owner, advance) =
            resolve_method(&QName::parse(ITERATOR), "advance", &table, &graph).expect("advance");
        assert_eq!(owner.to_string(), ITERATOR);
        assert_eq!(interner.describe(advance.return_ty), "bool");
        assert!(advance.params.is_empty());

        let (_, current) =
            resolve_method(&QName::parse(ITERATOR), "current", &table, &graph).expect("current");
        assert!(current.is_generic(&interner));
    }

    #[test]
    fn the_keyed_cursor_declares_its_three_members() {
        let (table, interner) = seeded();
        let graph = ClassGraph::default();
        let cursor = QName::parse(KEYED_ITERATOR);
        let (_, advance) = resolve_method(&cursor, "advance", &table, &graph).expect("advance");
        assert_eq!(interner.describe(advance.return_ty), "bool");
        let (_, key) = resolve_method(&cursor, "key", &table, &graph).expect("key");
        assert_eq!(interner.describe(key.return_ty), "K");
        let (_, current) = resolve_method(&cursor, "current", &table, &graph).expect("current");
        assert_eq!(interner.describe(current.return_ty), "V");

        let (_, keyed) = resolve_method(
            &QName::parse(KEYED_ITERABLE),
            "iterateKeyed",
            &table,
            &graph,
        )
        .expect("iterateKeyed");
        assert_eq!(interner.describe(keyed.return_ty), "KeyedIterator<K, V>");
    }

    #[test]
    fn iterate_returns_a_cursor_over_the_same_element_type() {
        let (table, interner) = seeded();
        let graph = ClassGraph::default();
        let (_, sig) =
            resolve_method(&QName::parse(ITERABLE), "iterate", &table, &graph).expect("iterate");
        assert_eq!(interner.describe(sig.return_ty), "Iterator<T>");
        assert!(sig.is_generic(&interner));
    }

    /// `rule:classes/comparable`'s `compareTo(self $other): int`, with `self` seeded as
    /// `Comparable` — see this module's docs for why the wider spelling costs
    /// nothing.
    #[test]
    fn comparable_declares_its_ordering_member() {
        let (table, interner) = seeded();
        let graph = ClassGraph::default();
        let (owner, sig) = resolve_method(&QName::parse(COMPARABLE), "compareTo", &table, &graph)
            .expect("compareTo");
        assert_eq!(owner.to_string(), COMPARABLE);
        assert_eq!(interner.describe(sig.return_ty), "int");
        let [param] = sig.params[..] else {
            panic!(
                "`compareTo` takes exactly one parameter, got {:?}",
                sig.params
            )
        };
        assert_eq!(interner.describe(param), COMPARABLE);
    }

    /// `rule:classes/stringable`'s `toString(): string`.
    #[test]
    fn stringable_declares_its_conversion_member() {
        let (table, interner) = seeded();
        let graph = ClassGraph::default();
        let (owner, sig) = resolve_method(&QName::parse(STRINGABLE), "toString", &table, &graph)
            .expect("toString");
        assert_eq!(owner.to_string(), STRINGABLE);
        assert_eq!(interner.describe(sig.return_ty), "string");
        assert!(sig.params.is_empty());
    }

    /// The gap this closes: a parameter declared at the interface type had no
    /// member to resolve, so the call was `E0405` on a member the interface
    /// plainly declares.
    #[test]
    fn a_stringable_parameter_can_call_to_string() {
        let diags = check_src(
            "<?nvs\n\
             class Render {\n\
             public function label(Stringable $s): string { return $s->toString(); }\n\
             }\n",
        );
        assert!(!diags.has_errors(), "{diags:?}");
    }

    #[test]
    fn no_reserved_interface_declares_a_default_body() {
        let (table, _) = seeded();
        for (interface, member) in [
            (COMPARABLE, "compareTo"),
            (STRINGABLE, "toString"),
            (ITERATOR, "advance"),
            (ITERATOR, "current"),
            (ITERABLE, "iterate"),
        ] {
            let sig = &table.get(&QName::parse(interface)).expect("seeded").methods[member];
            assert!(!sig.has_body, "`{interface}::{member}` should be bodiless");
            assert!(!sig.is_static);
        }
    }
}
