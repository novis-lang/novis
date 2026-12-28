//! Seeding the checker's signature table with `Core`.
//!
//! `nvs_stdlib::registry` is the one home for what a `Core` member's signature
//! *is*; this is the one place that turns it into the same
//! [`ClassSignature`] a user-declared class
//! produces. Everything after that point is unchanged machinery:
//! `resolve_method` finds `Core\Arr::count` the way it finds `Animal::name`,
//! the arity and assignability checks are the same ones, and the recorded
//! `ResolvedCall` has the same shape — which is the whole reason to seed a
//! table rather than special-case `Core` at each call site.
//!
//! Two properties fall out of that and are worth naming, because a
//! special-cased design would have had to state them:
//!
//! * A `Core` member is `static` and never `private` — [`seed`] sets both, so
//!   `Core\Arr::count($a)` is the only reachable spelling and
//!   `$a->count()` resolves to nothing, as `rule:core-api/shape-rules` R20 ("no operation is
//!   reachable two ways") requires.
//! * A name or a member `nvs_stdlib` does not register does not exist. The
//!   registry is the whole roster of `Core`, so an *unregistered* class's
//!   member is knowably wrong — `Core\Env::EOL` is `E0405` where it is written
//!   rather than a panic in `nvs-ir`, which is the crate that would otherwise
//!   have to lower a call with no target. The bare name is checked too:
//!   [`importable`] is the roster a `use` and a type annotation are checked
//!   against.

use nvs_hir::QName;
use nvs_hir::interfaces::{COMPARABLE, ITERABLE, ITERATOR, KEYED_ITERABLE, PARSES};
use nvs_stdlib::registry::{CLASSES, Const, CoreTy, OPTIONS_NAME, Qual};
use std::sync::{Arc, OnceLock};

use rustc_hash::FxHashMap;

use crate::defaults::ConstArg;
use crate::signatures::{ClassSignature, MethodSig, SignatureTable};
use crate::ty::{CoreName, TypeId, TypeInterner};

/// The native declarations every check starts from, built once per process.
pub(crate) struct Base {
    /// `Core`, the error classes and the iteration interfaces, by name.
    pub(crate) classes: Natives,
    /// Every type a native signature names, and nothing else. It has every
    /// `Core` class's types before the first class is built, so a class built
    /// later adds no type and changes no id.
    pub(crate) interner: TypeInterner,
}

/// The native classes by name: the error classes, the iteration interfaces and
/// `Core`'s interfaces and contracts built at once, and each `Core` class built
/// on its first [`Natives::get`].
///
/// # What it costs
///
/// A one-line program names no `Core` class. Building all 187 cost 14,477 of the
/// start's 16,572 `core` allocations, and interning their types cost the rest.
/// Each class now costs its share on its first use, once per process. It spends
/// one `OnceLock` per `Core` class, and the classes built stay for the process.
pub(crate) struct Natives {
    eager: FxHashMap<QName, ClassSignature>,
    /// Each `Core` class's index in `CLASSES`, and its signatures once built.
    core: FxHashMap<QName, (usize, OnceLock<ClassSignature>)>,
    /// Each `Core` class's methods whose return type is `secret`, by the class's
    /// label, sorted by name. Only classes with one are here. Each is shared,
    /// so a check's table records it with no copy.
    secret_returns: Vec<(Arc<str>, Arc<[String]>)>,
}

impl std::fmt::Debug for Natives {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Natives")
            .field("eager", &self.eager.len())
            .field("core", &self.core.len())
            .finish_non_exhaustive()
    }
}

impl Natives {
    /// The native class `qname`'s signatures, building a `Core` class's on its
    /// first lookup in the process.
    pub(crate) fn get(&'static self, qname: &QName) -> Option<&'static ClassSignature> {
        if let Some(found) = self.eager.get(qname) {
            return Some(found);
        }
        let (index, built) = self.core.get(qname)?;
        Some(built.get_or_init(|| build_class(&CLASSES[*index])))
    }

    /// Every native class built at once. A `Core` class is not here: it has no
    /// properties and no supertype a program declares, and its `secret` returns
    /// are [`Self::secret_returns`].
    pub(crate) fn eager(&self) -> impl Iterator<Item = (&QName, &ClassSignature)> {
        self.eager.iter()
    }

    /// Each `Core` class's methods whose return type is `secret`, by the
    /// class's label.
    pub(crate) fn secret_returns(&self) -> &[(Arc<str>, Arc<[String]>)] {
        &self.secret_returns
    }
}

/// The process's one [`Base`], built by the first check that needs it.
///
/// Every input is the binary's own registry, so every check would build the
/// same table. Building it once moves it out of every check after the first,
/// which matters most to `nvs lsp`, where each analysis is a check. It spends
/// one copy of the table for the life of the process, the same size as the
/// copy each check used to build and free.
pub(crate) fn base() -> &'static Base {
    static BASE: OnceLock<Base> = OnceLock::new();
    BASE.get_or_init(|| {
        let mut interner = TypeInterner::new();
        let secret_returns = intern_core_types(&mut interner);
        let mut table = SignatureTable::default();
        seed_interfaces(&mut table, &mut interner);
        crate::error_lib::seed(&mut table, &mut interner);
        crate::iter_lib::seed(&mut table, &mut interner);
        let core = CLASSES
            .iter()
            .enumerate()
            .map(|(index, class)| (QName::parse(class.name), (index, OnceLock::new())))
            .collect();
        Base {
            classes: Natives {
                eager: table.into_classes(),
                core,
                secret_returns,
            },
            interner,
        }
    })
}

/// [`nvs_hir::resolve_ref_in`]'s name. A `Core` class nothing in the program
/// declares shares the name this process's table of `Core` classes keeps, so
/// a written `Core\Arr` builds no name.
#[must_use]
pub fn resolve_ref_in(
    text: &str,
    namespace: &[String],
    imports: &FxHashMap<String, QName>,
    symbols: &nvs_hir::SymbolTable,
) -> QName {
    if !text.contains('\\')
        && let Some(target) = imports.get(text)
    {
        return target.clone();
    }
    // The name has the same text whether or not it is declared, so it records no read.
    nvs_hir::with_resolved(text, namespace, imports, |name| {
        if !QName::text_is_core(name) {
            return symbols.name_of(name);
        }
        let natives = &base().classes;
        let shared = natives
            .core
            .get_key_value(name)
            .map(|(qname, _)| qname)
            .or_else(|| natives.eager.get_key_value(name).map(|(qname, _)| qname));
        shared.map_or_else(|| symbols.name_of(name), QName::clone)
    })
}

/// Interns every type a `Core` class's signatures name, in the order
/// [`seed_class`] lowers them, and returns each class's methods whose return
/// type is `secret`.
fn intern_core_types(interner: &mut TypeInterner) -> Vec<(Arc<str>, Arc<[String]>)> {
    let _quiet = nvs_footprint::Quiet::new();
    let mut secret_returns = Vec::new();
    for class in CLASSES {
        let mut secret = Vec::new();
        for method in class
            .members()
            .chain(nvs_stdlib::registry::constructor_of(class.name))
        {
            for param in method.params {
                lower_param(param, interner);
            }
            for (_, bound) in method.bounded() {
                lower(bound, interner);
            }
            let returns = lower(&method.return_ty, interner);
            copied_keys(method, returns, interner);
            // Only a member that keys its subject or its result interns more types. Every other
            // member's types are the ones lowered above, so none of them is lowered twice.
            if !method.params.is_empty() && keys_its_subject(method) {
                let mut params: Vec<TypeId> = method
                    .params
                    .iter()
                    .map(|param| lower_param(param, interner))
                    .collect();
                let mut returned = returns;
                case_keys(method, &mut params, &mut returned, interner);
                let mut slots = [params[0], returned];
                keep_keys(method, &mut slots, interner);
            }
            if crate::expr::type_contains_secret(returns, interner) {
                secret.push(method.name.to_owned());
            }
        }
        if let Some(elem) = nvs_stdlib::registry::iterable_element(class.name) {
            lower(elem, interner);
        }
        for property in class.properties {
            let ty = lower(&property.ty, interner);
            readable(ty, interner);
        }
        if !secret.is_empty() {
            secret.sort();
            secret.dedup();
            secret_returns.push((QName::parse(class.name).shared(), secret.into()));
        }
    }
    secret_returns
}

/// One `Core` class's signatures, the same entry [`seed`] gives it, lowered
/// over the frozen base's types.
///
/// # Panics
///
/// Panics if a type the class names was not interned by [`intern_core_types`].
/// Its id would name no type in the base, so a wrong signature is the
/// alternative. `every_core_class_builds_over_the_frozen_types` builds each one.
fn build_class(class: &'static nvs_stdlib::registry::CoreClass) -> ClassSignature {
    let _quiet = nvs_footprint::Quiet::new();
    let mut interner = TypeInterner::new();
    interner.layer_over(&base().interner);
    let mut table = SignatureTable::default();
    seed_class(&mut table, class, &mut interner);
    let qname = QName::parse(class.name);
    for interface in nvs_stdlib::registry::INTERFACES {
        if interface
            .implementors
            .iter()
            .any(|implementor| *implementor == qname.as_str())
        {
            table.seed_implements(qname.clone(), QName::parse(interface.name), Vec::new());
        }
    }
    assert_eq!(
        interner.own_len(),
        0,
        "`{}` names a type the base did not intern",
        class.name
    );
    table.into_classes().remove(&qname).unwrap_or_default()
}

/// Builds the process's [`base`] now, if no check has built it yet.
///
/// The first check builds it anyway, at the same cost. A debug build of `nvs`
/// calls this before its check, so `--count` gives the base a phase of its own.
pub fn build_base() {
    let _ = base();
}

/// Adds every native declaration to `table`: `Core`, then the error classes,
/// then the iteration interfaces.
pub(crate) fn seed_natives(table: &mut SignatureTable, interner: &mut TypeInterner) {
    seed(table, interner);
    crate::error_lib::seed(table, interner);
    crate::iter_lib::seed(table, interner);
}

/// Adds every `nvs_stdlib::registry::CLASSES` entry to `table`.
///
/// Reached through [`seed_natives`], so a `Core` signature is in place before
/// the first user declaration is collected and long before any body is
/// checked.
pub(crate) fn seed(table: &mut SignatureTable, interner: &mut TypeInterner) {
    // Every class is seeded for every program, so the lookups the seeding makes are no program's
    // use of a class; `SignatureTable::get` records the ones a program makes.
    let _quiet = nvs_footprint::Quiet::new();
    for class in CLASSES {
        seed_class(table, class, interner);
    }
    seed_interfaces(table, interner);
    // Each `Core` interface's implementors get the edge `crate::expr::assign`'s
    // class rule reads. No arguments: none of them is generic.
    for interface in nvs_stdlib::registry::INTERFACES {
        for implementor in interface.implementors {
            table.seed_implements(
                QName::parse(implementor),
                QName::parse(interface.name),
                Vec::new(),
            );
        }
    }
}

/// Adds one `nvs_stdlib::registry::CLASSES` entry to `table`, with every edge
/// but the ones a `Core` interface's roster gives it.
fn seed_class(
    table: &mut SignatureTable,
    class: &'static nvs_stdlib::registry::CoreClass,
    interner: &mut TypeInterner,
) {
    {
        let qname = QName::parse(class.name);
        let mut methods = FxHashMap::default();
        for (method, is_static) in class
            .methods
            .iter()
            .map(|method| (method, true))
            .chain(class.instance.iter().map(|method| (method, false)))
        {
            let mut sig = method_sig(method, is_static, interner);
            sig.core_class = Some(class.name);
            if decodes_a_document(class.name, method.name) {
                let return_ty = sig.return_ty;
                sig.rare_mut().contagious_return = Some(return_ty);
            }
            methods.insert(method.name.to_owned(), sig);
        }
        // A `Core` class is constructible only where
        // `nvs_stdlib::registry::CONSTRUCTORS` says so, and that roster's row
        // is a `CoreMethod` like any other — so `new Core\Heap<T>($by)` is
        // arity- and type-checked by exactly the machinery every other `Core`
        // call goes through, rather than by a second rule reachable only from
        // `new`. It is an *instance* member, because the receiver a compiled
        // call would pass is the instance being built; nothing resolves it as
        // a static one.
        if let Some(new) = nvs_stdlib::registry::constructor_of(class.name) {
            let mut sig = method_sig(new, false, interner);
            sig.core_class = Some(class.name);
            methods.insert(new.name.to_owned(), sig);
        }
        // A `Core` instance's slots are `nvs-stdlib`'s layout rather than a
        // surface a program reads, so `$match->groups` is an unknown member and
        // `$match->groups()` is the member. The one exception is the class's
        // `properties` roster, every entry read-only: only
        // `Core\Program\FoundClass` fills it (`rule:programs/classes`).
        let properties: FxHashMap<Arc<str>, TypeId> = class
            .properties
            .iter()
            .map(|property| {
                let ty = lower(&property.ty, interner);
                (Arc::from(property.name), readable(ty, interner))
            })
            .collect();
        let read_only = !properties.is_empty();
        table.seed_class(qname.clone(), properties, methods);
        if read_only {
            table.seed_readonly(qname.clone());
        }
        // `rule:classes/comparable`'s `Comparable`, which a `Core` class satisfies by carrying
        // the member rather than by naming the interface —
        // `nvs_stdlib::registry::implements_comparable` owns why, and seeding
        // it here is what lets `$a < $b` reach the same
        // `crate::expr::operators::object_comparison_result` a user class's
        // `implements Comparable` reaches. No arguments: the interface takes
        // none (`nvs_hir::interfaces::RESERVED`).
        if nvs_stdlib::registry::implements_comparable(class.name) {
            table.seed_implements(qname.clone(), QName::parse(COMPARABLE), Vec::new());
        }
        // `rule:expressions/try-parse`'s pair, read as `Parses` on exactly the
        // same terms: `nvs_stdlib::registry::implements_parses` asks the rows
        // because a `Core` class has no `implements` clause to write, and this
        // is the one place the edge a binding site names the interface at gets
        // written. No arguments — `Parses` takes none
        // (`nvs_hir::interfaces::RESERVED`).
        if nvs_stdlib::registry::implements_parses(class.name) {
            table.seed_implements(qname.clone(), QName::parse(PARSES), Vec::new());
        }
        // The one thing a `Core` class says about a hierarchy, and it says it
        // to `foreach`: `nvs_stdlib::registry::ITERABLES` is the roster, and a
        // row's element may be one of the class's own type variables, which
        // `crate::expr::iteration` substitutes the receiver's arguments into.
        if let Some(elem) = nvs_stdlib::registry::iterable_element(class.name) {
            let elem = lower(elem, interner);
            table.seed_implements(qname.clone(), QName::parse(ITERABLE), vec![elem]);
        }
        // `rule:iteration/keyed-interfaces`: the classes a loop with a key
        // binding walks, at the key and value the row names.
        if let Some((key, value)) = nvs_stdlib::registry::keyed_iterable_entry(class.name) {
            let (key, value) = (lower(key, interner), lower(value, interner));
            table.seed_implements(qname, QName::parse(KEYED_ITERABLE), vec![key, value]);
        }
    }
}

/// Adds `Core`'s interfaces and contracts to `table`, with no edge to a `Core`
/// class.
fn seed_interfaces(table: &mut SignatureTable, interner: &mut TypeInterner) {
    // `nvs_stdlib::registry::CoreInterface`'s roster: the interface is an entry
    // with its members' signatures. [`seed`] adds each implementor's edge.
    for interface in nvs_stdlib::registry::INTERFACES {
        let qname = QName::parse(interface.name);
        let methods = interface
            .members()
            .map(|method| (method.name.to_owned(), method_sig(method, false, interner)))
            .collect();
        table.seed_class(qname, FxHashMap::default(), methods);
    }
    // `nvs_stdlib::registry::CoreContract`'s roster: the interfaces a program's
    // own class implements. Each member is bodiless, as a reserved global
    // interface's are (`crate::iter_lib`), so `crate::conformance` requires it
    // of every implementing class and a call on the interface dispatches on the
    // value's class. The edges to a program's class come from its own
    // `implements` clauses. A contract's own edge to each parent is seeded
    // here, which `crate::expr::assign` reads to accept it where the parent is
    // expected. The class graph cannot hold that edge, because `nvs-hir`
    // cannot see this roster, so the parents' members are seeded onto the
    // contract too: `crate::conformance` and a call on the contract then find
    // them without walking the graph.
    for contract in nvs_stdlib::registry::CONTRACTS {
        let methods = contract_members(contract)
            .into_iter()
            .map(|member| {
                let params = member
                    .params
                    .iter()
                    .map(|param| lower(param, interner))
                    .collect();
                let return_ty = lower(&member.return_ty, interner);
                (
                    member.name.to_owned(),
                    crate::iter_lib::bodiless(member.names, params, return_ty),
                )
            })
            .collect();
        let qname = QName::parse(contract.name);
        table.seed_class(qname.clone(), FxHashMap::default(), methods);
        for parent in contract.parents {
            table.seed_implements(qname.clone(), QName::parse(parent), Vec::new());
        }
    }
}

/// Every member `contract` declares, then every member of each of its parents,
/// transitively. A member a nearer contract declares wins over a parent's of
/// the same name.
fn contract_members(
    contract: &'static nvs_stdlib::registry::CoreContract,
) -> Vec<&'static nvs_stdlib::registry::ContractMethod> {
    let mut members: Vec<&'static nvs_stdlib::registry::ContractMethod> = Vec::new();
    let mut pending = vec![contract];
    while let Some(next) = pending.pop() {
        for member in next.members {
            if !members.iter().any(|seen| seen.name == member.name) {
                members.push(member);
            }
        }
        pending.extend(
            next.parents
                .iter()
                .filter_map(|parent| nvs_stdlib::registry::contract(parent)),
        );
    }
    members
}

/// The classes that implement the `Core` interface `qname`, or `None` when
/// `qname` names no `Core` interface (`nvs_stdlib::registry::CoreInterface`).
///
/// A value is an instance of one of these and never of the interface itself,
/// so `nvs-ir` lowers `$v is Core\Db\Queryable` as one class test per entry.
#[must_use]
pub fn interface_implementors(qname: &QName) -> Option<&'static [&'static str]> {
    nvs_stdlib::registry::interface(qname.as_str()).map(|found| found.implementors)
}

/// Every name a program may import or write as a type from `Core`, spelled as
/// source writes it: each class, interface and enum
/// (`nvs_stdlib::registry::type_names`), each `Core` exception of
/// [`nvs_hir::errors::TREE`] and each compiler attribute of
/// [`crate::derive::ATTRIBUTES`] (`rule:core-api/reserved-namespace`).
///
/// It is what a front end passes as `nvs_hir::CoreRoster::Names`'s `imports`,
/// a copy of the list [`is_importable`] reads.
#[must_use]
pub fn importable() -> Vec<&'static str> {
    nvs_footprint::every_class();
    importable_names().to_vec()
}

/// Whether `qname` is one of [`importable`]'s names, matched without regard to
/// ASCII case as `nvs_hir::CoreRoster` matches. A type annotation naming a
/// `Core` type is checked against it. The list is built once per process.
#[must_use]
pub fn is_importable(qname: &QName) -> bool {
    let written = qname.as_str();
    nvs_footprint::class(written);
    importable_names()
        .iter()
        .any(|name| name.eq_ignore_ascii_case(written))
}

/// [`importable`]'s names, built on the first call.
fn importable_names() -> &'static [&'static str] {
    static NAMES: OnceLock<Vec<&'static str>> = OnceLock::new();
    NAMES.get_or_init(build_importable)
}

/// [`importable`]'s list, read from the three tables it names.
fn build_importable() -> Vec<&'static str> {
    let mut names = nvs_stdlib::registry::type_names();
    names.extend(
        nvs_hir::errors::TREE
            .iter()
            .map(|(name, _)| *name)
            .filter(|name| QName::parse(name).is_core()),
    );
    names.extend(crate::derive::ATTRIBUTES);
    names
}

/// Whether `owner::method` builds its written class out of a document it is
/// handed, such as `Core\Json::decodeAs<T>`'s `$json`.
///
/// Such a member's contagious parameter admits a `tainted` argument, and the
/// class it builds is what the call answers
/// (`RareSig::contagious_return`). The class carries the mark through its
/// fields: `crate::expr::quals::converts_outside_text` makes a tainted argument
/// outside text, so the decode site asks every text field to be `tainted`. A
/// row and a test double read no document, so neither is one.
fn decodes_a_document(owner: &str, method: &str) -> bool {
    nvs_stdlib::registry::takes_written_class(owner, method)
        && !crate::derive::hydrates_a_row(owner)
        && !crate::derive::stands_in_for_a_class(owner)
}

/// The type a call of `method` returns, with `tainted` on its text when the
/// row's [`nvs_stdlib::registry::TextOrigin`] says the text comes from outside
/// or says nothing (`rule:security/tainted-sources`). A `Derived` or `Clean`
/// row returns the type it writes, and a `tainted` argument at a contagious
/// parameter still taints it at the call.
fn return_of(method: &nvs_stdlib::registry::CoreMethod, interner: &mut TypeInterner) -> TypeId {
    let written = lower(&method.return_ty, interner);
    if method.text.always_tainted() && method.return_ty.has_plain_text() {
        crate::expr::quals::tainted_result(written, interner)
    } else {
        written
    }
}

/// Whether [`keep_keys`] or [`case_keys`] rewrites `method`'s types: it is on
/// `nvs_stdlib::arr::KEEPS_KEYS`, `ENUM_KEYS` or `CASE_KEYS`. Every other
/// member's signature is its written types alone, so [`intern_core_types`]
/// lowers them once.
fn keys_its_subject(method: &nvs_stdlib::registry::CoreMethod) -> bool {
    nvs_stdlib::arr::KEEPS_KEYS.contains(&method.symbol)
        || nvs_stdlib::arr::ENUM_KEYS.contains(&method.symbol)
        || nvs_stdlib::arr::CASE_KEYS.contains(&method.symbol)
}

/// One registry row as the checker's own signature.
/// Keys `slots`, a member's subject and its result, by one variable when the
/// member keeps its subject's keys, which an `array<E, T>` subject then binds
/// to `E`. `nvs_stdlib::arr::KEEPS_KEYS` owns why. A member on
/// `nvs_stdlib::arr::ENUM_KEYS` keys its subject alone, and the call binds its
/// key from it ([`enum_key_of_subject`]). [`intern_core_types`] and
/// [`method_sig`] both call it, so the frozen base has every type a signature
/// names.
fn keep_keys(
    method: &nvs_stdlib::registry::CoreMethod,
    slots: &mut [TypeId; 2],
    interner: &mut TypeInterner,
) {
    let keeps = nvs_stdlib::arr::KEEPS_KEYS.contains(&method.symbol);
    // A member that only gives keys out keys its subject alone, so the call
    // can tell an `array<E, T>` subject from a string-keyed one.
    let gives = nvs_stdlib::arr::ENUM_KEYS.contains(&method.symbol);
    if !keeps && !gives {
        return;
    }
    let key = interner.type_var(nvs_stdlib::registry::ARRAY_KEY_VAR);
    let count = if keeps { slots.len() } else { 1 };
    for slot in &mut slots[..count] {
        if let Some(elem) = interner.array_element(*slot) {
            *slot = interner.array_keyed(elem, Some(key));
        }
    }
}

/// Writes the value a member on `nvs_stdlib::arr::CASE_KEYS` turns into a key
/// as `nvs_stdlib::registry::CASE_KEY_VAR`, and keys the result by it.
/// `groupBy`'s value is its callback's result, and `flip`'s is the subject's
/// element. `flip`'s result element is `nvs_stdlib::registry::ARRAY_KEY_VAR`
/// too, the subject's key, which [`keep_keys`] writes on the subject. Each
/// variable comes back with the type the row wrote, its bound: a call that
/// does not bind it to an enum gets that type (`check_generic_args`).
/// `nvs_stdlib::arr::CASE_KEYS` owns why that is sound.
fn case_keys(
    method: &nvs_stdlib::registry::CoreMethod,
    params: &mut [TypeId],
    return_ty: &mut TypeId,
    interner: &mut TypeInterner,
) -> Vec<(std::sync::Arc<str>, TypeId)> {
    use nvs_stdlib::registry::{ARRAY_KEY_VAR, CASE_KEY_VAR};
    if !nvs_stdlib::arr::CASE_KEYS.contains(&method.symbol) {
        return Vec::new();
    }
    let case_key = interner.type_var(CASE_KEY_VAR);
    let mut bounds = Vec::new();
    let flip = method.symbol == "nvs_core_arr_flip";
    if flip {
        if let Some(elem) = params
            .first()
            .and_then(|first| interner.array_element(*first))
        {
            params[0] = interner.array(case_key);
            bounds.push((CASE_KEY_VAR.into(), elem));
        }
    } else if let Some(callback) = params.get(1).copied()
        && let crate::ty::Ty::CallableSig { params: taken, ret } = interner.get(callback).clone()
    {
        params[1] = interner.callable_sig_shared(taken, case_key);
        bounds.push((CASE_KEY_VAR.into(), ret));
    }
    if let Some(elem) = interner.array_element(*return_ty) {
        let elem = if flip {
            bounds.push((ARRAY_KEY_VAR.into(), elem));
            interner.type_var(ARRAY_KEY_VAR)
        } else {
            elem
        };
        *return_ty = interner.array_keyed(elem, Some(case_key));
    }
    bounds
}

/// Whether the bounded variable `name` keeps only an enum binding, and is its
/// bound for any other: the two variables [`case_keys`] writes.
pub(crate) fn binds_only_an_enum(name: &str) -> bool {
    name == nvs_stdlib::registry::CASE_KEY_VAR || name == nvs_stdlib::registry::ARRAY_KEY_VAR
}

/// The enum `E` a call binds `nvs_stdlib::registry::KEY_VAR` to, when
/// `declared` is a subject [`keep_keys`] keyed and `actual`, the argument's
/// type, is an `array<E, T>`. `None` for any other parameter or argument, and
/// the key is then a `string`. `nvs_stdlib::arr::ENUM_KEYS` owns why that is
/// sound.
pub(crate) fn enum_key_of_subject(
    declared: TypeId,
    actual: TypeId,
    interner: &TypeInterner,
) -> Option<TypeId> {
    let key = interner.array_enum_key(declared)?;
    let crate::ty::Ty::TypeVar(name) = interner.get(key) else {
        return None;
    };
    if &**name != nvs_stdlib::registry::ARRAY_KEY_VAR {
        return None;
    }
    interner.array_enum_key(actual)
}

/// A parameter of a row, lowered. Each array it writes takes the keys of any
/// array (`nvs_stdlib::registry::ANY_KEY_VAR`): a member that gives keys back
/// says so on its result, so `Core\Arr::sum` takes an
/// `array<tainted string, int>`.
fn lower_param(param: &CoreTy, interner: &mut TypeInterner) -> TypeId {
    let ty = lower(param, interner);
    let any = interner.type_var(nvs_stdlib::registry::ANY_KEY_VAR);
    crate::expr::quals::with_plain_keys_as(ty, any, interner)
}

/// `return_ty` with the key of each array in it written as
/// `nvs_stdlib::registry::COPIED_KEY_VAR`, for a member on
/// `nvs_stdlib::arr::COPIES_KEYS`. Any other member's is unchanged.
fn copied_keys(
    method: &nvs_stdlib::registry::CoreMethod,
    return_ty: TypeId,
    interner: &mut TypeInterner,
) -> TypeId {
    if !nvs_stdlib::arr::COPIES_KEYS.contains(&method.symbol) {
        return return_ty;
    }
    let copied = interner.type_var(nvs_stdlib::registry::COPIED_KEY_VAR);
    crate::expr::quals::with_plain_keys_as(return_ty, copied, interner)
}

fn method_sig(
    method: &nvs_stdlib::registry::CoreMethod,
    is_static: bool,
    interner: &mut TypeInterner,
) -> MethodSig {
    let mut params: Vec<TypeId> = method
        .params
        .iter()
        .map(|param| lower_param(param, interner))
        .collect();
    let written = return_of(method, interner);
    let mut return_ty = copied_keys(method, written, interner);
    let case_bounds = case_keys(method, &mut params, &mut return_ty, interner);
    if let Some(first) = params.first().copied() {
        let mut slots = [first, return_ty];
        keep_keys(method, &mut slots, interner);
        [params[0], return_ty] = slots;
    }
    MethodSig {
        params: params.into(),
        // No `Core` member returns `static`: the registry has no
        // spelling for it, and a `Core` class is never extended —
        // see `MethodSig::returns_static`.
        returns_static: false,
        return_binds_static: false,
        // `rule:core-api/shape-rules` R2: every `Core` parameter is callable by the registry's
        // `$name`. The row carries one name per positional slot and none
        // for a trailing bag, so `param_names` re-aligns them to `params`
        // — see its own docs for why the bag's entry is made there.
        param_names: param_names(method).into(),
        // `rule:security/unclassified-parameter-refuses-tainted`'s classification, carried rather than dropped.
        // `lower` interns a `Text`/`Blob` parameter at its plain type
        // on purpose — what a member *does* with a qualifier is not
        // what the argument *is* — so this is the one place the row's
        // judgement reaches the checker. See `MethodSig::param_quals`.
        param_quals: method.params.iter().map(qual_of).collect(),
        // `rule:core-api/shape-rules` R7: nothing in `Core` mutates its subject, so
        // no `Core` parameter is ever by-reference. Not a gap in
        // the registry — a property of the convention.
        inout: vec![false; method.params.len()].into(),
        covariant: std::sync::Arc::default(),
        // The last parameter's own shape says it — a
        // `CoreTy::Variadic` there and nowhere else, which that
        // variant's docs hold. `MethodSig::params` keeps the
        // *element* type in that slot, which is what
        // `MethodSig::param_at` hands every argument from that
        // position onward.
        variadic: method.variadic().is_some(),
        defaults: defaults_of(method).into(),
        // The registry's own first-appearance order, never
        // recomputed here — see `CoreMethod::written`.
        core_class: None,
        rare: crate::signatures::RareSig {
            type_params: method
                .written()
                .into_iter()
                .map(std::sync::Arc::from)
                .collect(),
            type_bounds: method
                .bounded()
                .into_iter()
                .map(|(name, bound)| (std::sync::Arc::from(name), lower(bound, interner)))
                .chain(case_bounds)
                .collect(),
            ..crate::signatures::RareSig::default()
        }
        .boxed(),
        return_ty,
        // A `Core` member is reachable exactly one way (`rule:core-api/shape-rules`
        // R20): a static one through its class name, an instance
        // one through a value. The registry states which by which
        // roster the row is written in — see
        // `nvs_stdlib::registry::CoreClass::instance`.
        is_static,
        interface_private: false,
        // Every registered row is part of `Core`'s surface — the
        // registry has no way to write an internal one, so there
        // is nothing here for `rule:core-api/written-visibility`'s levels to say.
        visibility: nvs_syntax::ast::Visibility::Public,
        // Native Rust behind a helper symbol, not a compiled Novis
        // function — but it is code, so a call never needs to go
        // looking for an override.
        has_body: true,
        generator: false,
        // `CoreMethod::param_text` is the row's answer, read once per
        // positional parameter; a trailing bag's options are marked on the
        // shape's fields instead (`CoreShapeField::text`).
        param_text: (0..method.positional().len())
            .map(|index| method.param_text(index))
            .collect(),
    }
}

/// The symbol a resolved `Core` call is reachable at, or `None` if `qname`
/// names no registered class or interface, or `method` no registered member.
///
/// `nvs-ir` reads this to lower a resolved static call whose target is a
/// `Core` member into the helper-shaped instruction that reaches it — the one
/// piece of a `Core` call that is genuinely not the same as a user-declared
/// one, since there is no compiled Novis function to name. A `Core` interface's
/// member has the symbol every implementor declares it under, so a call on
/// one is the same helper call.
#[must_use]
pub fn symbol_of(qname: &QName, method: &str) -> Option<&'static str> {
    let name = qname.as_str();
    if let Some(interface) = nvs_stdlib::registry::interface(name) {
        return interface
            .members()
            .find(|candidate| candidate.name == method)
            .map(|found| found.symbol);
    }
    let class = nvs_stdlib::registry::class(name)?;
    class
        .members()
        .find(|candidate| candidate.name == method)
        .map(|found| found.symbol)
}

/// A `Core` class constant's declared type and its value, or `None` if
/// `qname` names no registered class or `name` no constant on it.
///
/// The counterpart of [`symbol_of`] for the one member kind that is not a
/// call: a constant is `rule:classes/no-free-functions-or-constants`'s
/// "every constant is a class constant", and `rule:enums/no-class-machinery`'s inlining rule for
/// an enum case is the one it follows — so what a consumer gets back is the
/// *value*, materialized at the use site, with no storage anywhere.
///
/// Not seeded into [`SignatureTable`] the way a method is, even though a
/// user-declared constant now takes a [`crate::signatures::ConstSig`] row
/// there: seeding would mean interning every `Core` class's constants whether
/// or not a program names one, where this resolves the single row a written
/// `Core\Math::PI` asks for. This is read directly by `crate::expr::members`'
/// `ClassConstAccess` arm, which is the one place a constant is resolved at
/// all.
#[must_use]
pub(crate) fn constant(
    qname: &QName,
    name: &str,
    interner: &mut TypeInterner,
) -> Option<(TypeId, ConstArg)> {
    let found = nvs_stdlib::registry::class(qname.as_str())?.constant(name)?;
    Some((lower(&found.ty, interner), lower_const(&found.value)))
}

/// Which of `member`'s parameters takes a method reference, if any does —
/// `nvs_stdlib::registry::CoreTy::MethodRef`, read back off the row that
/// declared it.
///
/// This is what admits `Mailer::send` as an expression: that spelling is an
/// undefined constant everywhere else in the language, and stays one, so the
/// set of positions it means anything at is exactly the set of registry
/// parameters written with that variant. `crate::expr::calls` asks before it
/// checks a static call's arguments, and `crate::expr::members` reads the
/// answer back at the argument itself.
///
/// The index is a *parameter* index, which is the same index the argument list
/// is walked by — an options bag is one parameter, and no bag may hold a method
/// reference, since a bag's fields are values a call site writes.
#[must_use]
pub(crate) fn method_ref_param(qname: &QName, member: &str) -> Option<usize> {
    nvs_stdlib::registry::class(qname.as_str())?
        .members()
        .find(|row| row.name == member)?
        .params
        .iter()
        .position(|ty| matches!(ty, CoreTy::MethodRef))
}

/// Whether `qname` names a class this crate seeded — the question
/// [`crate::expr`] asks about a `new` target and about the implicit
/// constructor's arity, both of which are answered by the registry's own row
/// rather than by the class's members. A *member* reference asks nothing here:
/// the registry is the whole roster of `Core`, so a miss is a miss whether or
/// not the class is registered ([`seed`]'s own docs).
#[must_use]
pub(crate) fn is_registered(qname: &QName) -> bool {
    nvs_stdlib::registry::class(qname.as_str()).is_some()
}

/// Whether `qname` names a `Core` class a value can be an instance of —
/// [`nvs_stdlib::class_has_instances`] over a resolved name.
///
/// [`is_registered`]'s narrower twin, and the pair is the whole of what this
/// crate knows about a `Core` class's identity. A **namespace** class is
/// registered and has no instances, so `Core\Str::upper($s)` resolves while
/// `$x is Core\Str` names nothing a value is ever one of; a class with
/// instances has the descriptor `nvs_stdlib::class_descriptors` publishes, and
/// the test is the walk `nvs-codegen` already emits for a declared class.
#[must_use]
pub(crate) fn has_instances(qname: &QName) -> bool {
    nvs_stdlib::class_has_instances(qname.as_str())
}

/// A registry row's end-aligned `CoreMethod::defaults` as the per-parameter
/// [`MethodSig::defaults`] the checker and `nvs-ir` read — a run of `None` for
/// the required parameters, then one entry per declared default.
///
/// The two spellings differ on purpose: the registry states the shorter one
/// because a `Core` row is written by hand, and the signature table states the
/// positional one because every consumer indexes it by parameter. This is the
/// one place that has to agree with `CoreMethod::defaults`' own alignment
/// rule, which is why the slice is taken from the end rather than the start.
///
/// A trailing options bag gets its entry **synthesized** here from the bag's
/// own [`CoreOption::default`](nvs_stdlib::registry::CoreOption::default)s
/// rather than read from `defaults`, which is what makes the bag optional
/// without a registry row ever saying so twice — see
/// `nvs_stdlib::registry::CoreTy::Options`.
///
/// A [`CoreTy::Shape`](nvs_stdlib::registry::CoreTy::Shape) parameter gets its
/// entry synthesized the same way, from [`shape_fills`], and this is the one
/// place `rule:core-api/shape-flattens-at-the-abi`'s fills are recorded. Which *variant* carries them is
/// the parameter's own optionality and nothing else: a shape a call must write
/// takes [`ConstArg::RequiredShape`], which
/// [`MethodSig::required`](crate::signatures::MethodSig::required) skips, and
/// an optional one — no registry row declares one yet — takes
/// [`ConstArg::Options`], because for an omittable parameter the fills *are*
/// what an omitting call passes. Either way the row's own `defaults` entry for
/// that slot is not read: a shape has no single constant to be defaulted to.
fn defaults_of(method: &nvs_stdlib::registry::CoreMethod) -> Vec<Option<ConstArg>> {
    let positional = method.positional().len();
    let required = positional - method.defaults.len();
    (0..method.params.len())
        .map(|index| {
            if index == positional {
                let options = method
                    .options()
                    .expect("an index past the positional parameters is the options bag");
                return Some(ConstArg::Options(
                    options
                        .iter()
                        .map(|option| (option.name.to_owned(), lower_const(&option.default)))
                        .collect(),
                ));
            }
            if let CoreTy::Shape(arms) = &method.params[index] {
                let fills = shape_fills(arms);
                return Some(match index >= required {
                    true => ConstArg::Options(fills),
                    false => ConstArg::RequiredShape(fills),
                });
            }
            index
                .checked_sub(required)
                .map(|offset| lower_const(&method.defaults[offset]))
        })
        .collect()
}

/// A registry row's `CoreMethod::names` as the per-parameter
/// [`MethodSig::param_names`] every consumer indexes — one entry per
/// [`MethodSig::params`] entry, so an index into either names the same slot.
///
/// The two spellings differ for one reason, and it is the shape
/// [`defaults_of`] already has: `names` is aligned to
/// `CoreMethod::positional`, because a trailing options bag has no per-row
/// name to record — its one name is [`OPTIONS_NAME`] for every member that
/// has one, which is a property of *being* a bag rather than a per-row
/// choice. This is the one place that entry is materialized.
///
/// A variadic tail keeps its entry, so the alignment holds for every row.
/// `rule:core-api/shape-rules` R2 says a name never reaches one, and
/// [`MethodSig::param_index`](crate::signatures::MethodSig::param_index) is
/// where that is enforced — for a `Core` row on exactly the terms a
/// user-declared method gets.
fn param_names(method: &nvs_stdlib::registry::CoreMethod) -> Vec<String> {
    // `every_registry_row_names_one_parameter_per_positional_slot` holds this
    // over the whole registry; asserted again here because a name resolves to
    // a slot by *index*, so two lists of different lengths would bind an
    // argument to the wrong parameter rather than refuse it.
    debug_assert_eq!(
        method.names.len(),
        method.positional().len(),
        "`{}` names {} of its {} positional parameter(s)",
        method.name,
        method.names.len(),
        method.positional().len(),
    );
    let mut names: Vec<String> = method.names.iter().map(|name| (*name).to_owned()).collect();
    if method.options().is_some() {
        names.push(OPTIONS_NAME.to_owned());
    }
    names
}

/// One registry default into the checker's own [`ConstArg`] — the same
/// translation [`lower`] performs for a type, and for the same reason.
///
/// Public for `nvs-ir`, which emits the defaults of a member no written call
/// resolved to: a fast form of the table of cheaper forms.
#[must_use]
pub fn lower_const(value: &Const) -> ConstArg {
    match *value {
        Const::Null => ConstArg::Null,
        Const::NeverWritten => ConstArg::NeverWritten,
        Const::Bool(b) => ConstArg::Bool(b),
        Const::Int(v) => ConstArg::Int(v),
        Const::Uint(v) => ConstArg::Uint(v),
        Const::Float(v) => ConstArg::Float(v),
        Const::Str(s) => ConstArg::Str(s.to_owned()),
        Const::Bytes(b) => ConstArg::Bytes(b.to_vec()),
        Const::EmptyArray => ConstArg::EmptyArray,
        // A `Core` member's enum default is the case's backing integer, the same value the
        // enum table hands `nvs-ir` for a written `Core\Arr::Order::Asc`. The call site
        // emits it under the enum type the parameter declares (`nvs_ir::lower::emit_const_arg`),
        // so the argument is a case. Resolved here rather than written into the row so the
        // two cannot disagree.
        Const::EnumCase(name, case) => ConstArg::Int(
            nvs_stdlib::registry::core_enum(name)
                .and_then(|found| {
                    found
                        .cases
                        .iter()
                        .find(|(candidate, _)| *candidate == case)
                })
                .map(|(_, value)| *value)
                .unwrap_or_else(|| {
                    panic!("nvs-stdlib defaults an option to `{name}::{case}`, which it does not register")
                }),
        ),
        // An instance has no constant form, so what is carried across is the
        // call that builds one — `nvs_stdlib::registry::Const::Built` owns why
        // that is still an inlined constant.
        Const::Built { symbol, args } => ConstArg::Built {
            symbol,
            args: args.iter().map(lower_const).collect(),
        },
        // `Const` is `#[non_exhaustive]`: a variant this arm has not learned
        // yet has no safe `ConstArg` to become, so it fails loudly here rather
        // than silently defaulting a parameter to the wrong value. Both tables
        // are in this workspace, so reaching it is a build-time oversight.
        ref other => panic!("nvs-types has no ConstArg for the registry default {other:?}"),
    }
}

/// The classification a registry parameter carries, or `None` for a parameter
/// whose type has no cell to write one in.
///
/// A variadic tail answers its element's, for [`lower`]'s reason: the tail is
/// an arity rule rather than a type of its own, so every argument from that
/// position onward is checked against — and classified by — the element.
fn qual_of(ty: &CoreTy) -> Option<Qual> {
    match ty {
        CoreTy::Variadic(elem) => qual_of(elem),
        // Which spellings carry one is the registry's own question and this is
        // not a second answer to it: every other walk here reads a row, and a
        // leaf list restated on this side is how the two drift. That is also
        // why a union and an array need nothing here — the registry folds a
        // union's arms into the parameter's mark and reads a contagious array
        // element through the array, so this reads a declared classification
        // whatever the parameter's type. What this adds is the variadic rule
        // above, which the registry has no reason to know. An options bag as a
        // whole is unclassified, for the reason `MethodSig::param_quals`
        // records, and a `None` refuses a qualified argument exactly as `Sink`
        // does. Each option's own mark is read here too, one option at a time,
        // and lands on its `CoreShapeField`.
        _ => ty.classification(),
    }
}

/// A launderer a refused `tainted` argument is pointed at: its name as
/// `Class::member`, and whether `Class::member($value)` is a whole call.
pub(crate) struct SinkLaunderer {
    pub(crate) name: String,
    pub(crate) one_argument: bool,
}

/// The launderers of `class`'s own sinks: every row of the class with a
/// [`Qual::Launder`] parameter. `rule:security/launderers-are-sink-named`
/// puts a sink's launderer on the class that owns the sink, so this is the
/// roster read from the side of the sink. `Core\Taint` names every sink and
/// so names none here.
///
/// It runs only for a diagnostic, once an argument is refused.
pub(crate) fn sink_launderers(class: &str) -> Vec<SinkLaunderer> {
    if class == r"Core\Taint" {
        return Vec::new();
    }
    let Some(row) = nvs_stdlib::registry::class(class) else {
        return Vec::new();
    };
    let statics = row.methods.iter().map(|method| (method, true));
    let instance = row.instance.iter().map(|method| (method, false));
    statics
        .chain(instance)
        .filter(|(method, _)| {
            method
                .params
                .iter()
                .any(|param| qual_of(param) == Some(Qual::Launder))
        })
        .map(|(method, is_static)| SinkLaunderer {
            name: format!("{}::{}", row.name, method.name),
            one_argument: is_static && method.params.len() == 1,
        })
        .collect()
}

/// The id `key`'s type was interned at, or `intern`'s id, recorded under `key`.
///
/// The first lowering of a `Core` name parses it and interns its type, as
/// [`lower`] always did, so the order of interning and every id stay the same.
/// Every later one, in the pre-pass and in each class [`build_class`] builds,
/// is one lookup in the interner's name table.
fn named(
    interner: &mut TypeInterner,
    key: CoreName,
    intern: impl FnOnce(&mut TypeInterner) -> TypeId,
) -> TypeId {
    if let Some(id) = interner.core_name(key) {
        return id;
    }
    let id = intern(interner);
    interner.record_core_name(key, id);
    id
}

/// One registry type into an interned one. The registry's enum is
/// deliberately smaller than [`crate::ty::Ty`] — see its own docs — so this
/// is a total match with no failure case.
/// A `Core` property's type as a program reads it: each [`CoreTy::Shape`],
/// which lowers to the call-site [`crate::ty::Ty::CoreShape`], becomes the
/// [`crate::ty::Ty::Shape`] a value is read through, so `$m->member` reads a
/// field of an entry of `FoundClass::matches`. A shape inside an `array<…>`
/// is reached; every other type is returned unchanged.
fn readable(ty: TypeId, interner: &mut TypeInterner) -> TypeId {
    match interner.get(ty).clone() {
        crate::ty::Ty::CoreShape(shape) => {
            let fields = shape
                .fields
                .iter()
                .map(|field| crate::ty::ShapeField {
                    name: field.name.clone(),
                    ty: field.ty,
                    required: field.required,
                })
                .collect();
            interner.shape(fields)
        }
        crate::ty::Ty::Array(elem, None) => {
            let elem = readable(elem, interner);
            interner.array(elem)
        }
        _ => ty,
    }
}

fn lower(ty: &CoreTy, interner: &mut TypeInterner) -> TypeId {
    match ty {
        CoreTy::Bool => interner.bool_ty(),
        CoreTy::Int => interner.int(),
        CoreTy::Uint => interner.uint(),
        CoreTy::Float => interner.float(),
        CoreTy::Decimal => interner.decimal(),
        // A classification describes what the member does with the argument,
        // never what the argument is: `nvs_stdlib::registry::Qual` and the
        // interner's own `tainted`/`secret` are different questions, and these
        // two lower to exactly what their unclassified spellings lower to.
        //
        // The classification is not dropped: `method_sig` puts the row's
        // `Qual` on `MethodSig::param_quals`, and `qual_of` next to it is what
        // reads it out. This arm interns the *type*, and the two are separate
        // questions on purpose.
        //
        // It **is** read back at the call: `crate::expr::args`' `check_arg`
        // asks `MethodSig::qual_at` for the parameter's mark and
        // `crate::expr::quals`' `admits_tainted_argument`/
        // `admits_secret_argument` decide from it — `Sink` refuses a qualified
        // argument, `Neutral`, `Launder` and `Reveal` admit one, and
        // `Contagious` admits one exactly where the result can carry the
        // qualifier back out.
        //
        // **What has no mark is a nested spelling.** `qual_of` answers `None`
        // for an options bag's members and for an `array<text>` whose element
        // is a sink or unclassified, and `None` refuses a qualified argument
        // exactly as `Sink` does. A `CoreTy::Union` answers the mark its arms
        // declare, so `Core\Regex`'s `Pattern|string` parameters are a sink
        // because their text arm is written that way —
        // `nvs_stdlib::registry::CoreTy::Union` owns that rule and what two
        // disagreeing arms answer — and an array with a contagious, laundered
        // or neutral element answers that mark, which `CoreTy::classification`
        // owns.
        // A path or a class name is a mark on the text and not a second type:
        // `nvs_stdlib::registry::ParamText` owns what reads it, and none of
        // that changes what a caller may pass.
        CoreTy::Str
        | CoreTy::Text(_)
        | CoreTy::Path(_)
        | CoreTy::Program(_)
        | CoreTy::ClassName(_) => interner.string(),
        // Untainted, as `Text` is: the classification admits a tainted
        // argument, and `crate::expr::quals`' `untainted` reads the argument
        // down to this before it is compared.
        CoreTy::StringHoles(key, _) => {
            let key = lower(key, interner);
            interner.string_holes(key, false)
        }
        CoreTy::PropertyPath(root) => {
            let root = lower(root, interner);
            interner.property_path(root)
        }
        // `rule:security/isolate-shares-nothing`'s entry operand accepts two written shapes and is a
        // *syntactic* rule over them, so there is no declared type that states
        // it: `string` would report the accepted `Chat::run(...)` as a
        // mismatch, and `string|callable` would name a variable holding a
        // callable as accepted. It interns as the type that reports nothing
        // and `super::expr::isolate`'s `check_entry` states the whole rule,
        // exactly as `Core\Debug::dump`'s `mixed` leaves its own refusal to
        // the call site. `nvs_stdlib::registry::CoreTy::Entry` owns why.
        CoreTy::Entry => interner.mixed(),
        CoreTy::Bytes | CoreTy::Blob(_) => interner.bytes(),
        // The one pair that carries a *qualifier* rather than a
        // classification, so unlike every other spelling above it interns as a
        // qualified atom — `CoreTy::SecretBytes`'s own docs are the home of why
        // that is a different thing from a `Qual` and what it buys in return
        // position. Nothing about the admission rules changes: a plain `bytes`
        // argument still reaches this parameter, because `super::assign` widens
        // onto a qualifier bit and never off one.
        CoreTy::SecretBytes | CoreTy::SecretBlob(_) => interner.secret_bytes(),
        // The same arm on the text base, and the two rows that need it are
        // `Core\Crypto::deriveKey`'s parameter and `Core\Cache\Store::getSecret`'s
        // return. A password is `secret` where a key is, and a parameter spelled
        // `string` would refuse one outright, because `super::assign` narrows
        // through no qualifier bit and the marks that admit a `secret` argument
        // are `rule:core-classes/secret-reveal`'s two classes wide; a return
        // spelled this way is a promise instead, which is what the unclassified
        // half of the pair exists for.
        CoreTy::SecretStr | CoreTy::SecretText(_) => interner.secret_string(),
        // The same pair of questions as the arm above, on the other axis: this
        // is a qualifier and not a classification, so it interns qualified.
        // `rule:security/verification-does-not-launder` is what needs it — a verified signature does not
        // launder, and the only way to say that of a *result* is to type the
        // result. A `Qual::Contagious` parameter would have made the claims
        // tainted exactly when the token already was, which is the property
        // that rule reads like an oversight for not having.
        CoreTy::TaintedStr => interner.tainted_string(),
        // The same arm on the octet axis, and it interns qualified for the same
        // reason: `Core\Request::bodyStream` hands back the bytes of the body
        // `body()` already types `tainted string`, one chunk at a time.
        CoreTy::TaintedBytes => interner.tainted_bytes(),
        // Both axes at once, for the arms above's reasons taken together:
        // `rule:tooling/a-prompt-is-a-core-member`'s prompt answers a password that is confidential and came
        // from outside, and only a qualified result type can say both.
        CoreTy::SecretTaintedStr => interner.secret_tainted_string(),
        // The same arm on the octet axis. Both of these are written in an
        // options bag as well as in return position, and there they are the
        // *only* way to admit a qualifier: `qual_of` above answers `None` for an
        // option, so `Core\Http\Client`'s body keys say in the type what a
        // parameter would have said with a [`Qual`].
        CoreTy::SecretTaintedBytes => interner.secret_tainted_bytes(),
        CoreTy::Void => interner.void(),
        CoreTy::Array(elem) => {
            let elem = lower(elem, interner);
            interner.array(elem)
        }
        // A variadic tail is not a type of its own: `MethodSig` records the
        // arity rule in its `variadic` flag, and the parameter slot holds the
        // type *each* trailing argument is checked against. So this unwraps
        // rather than interning anything.
        CoreTy::Variadic(elem) => lower(elem, interner),
        // Both variable kinds intern as the same `Ty::TypeVar`: they differ
        // only in where the binding comes from, and `RareSig::type_params`
        // is where that difference is recorded.
        CoreTy::Var(name)
        | CoreTy::Bounded(name, _)
        | CoreTy::Written(name)
        | CoreTy::WrittenReturning(name, _) => interner.type_var(*name),
        // An array key, bound at each call by `crate::expr::args`'
        // `check_generic_args` to `string` or `tainted string`.
        // `nvs_stdlib::registry::CoreTy::Key` owns why.
        CoreTy::Key => interner.type_var(nvs_stdlib::registry::KEY_VAR),
        CoreTy::Callable => interner.callable(),
        // A `Core`-owned enum is interned exactly as a declared one is —
        // `crate::enums` has already seeded the same name into its own table,
        // so the backing type asked for here is the one every other consumer
        // reads back.
        CoreTy::Enum(name) => named(interner, CoreName::Enum(name), |interner| {
            interner.enum_(QName::parse(name), crate::enums::EnumBacking::Int)
        }),
        // `rule:types/enum-case-type`'s narrowed case type, interned exactly as a source-
        // written `Core\Hash::Digest::Sha256` in type position is — `crate::lower`
        // reaches the same `enum_case` for that spelling, so the union a
        // registry row builds out of these and one a program could write are
        // the same interned id.
        CoreTy::EnumCase(name, case) => {
            named(interner, CoreName::EnumCase(name, case), |interner| {
                let qname = QName::parse(name);
                interner.enum_case(qname, crate::enums::EnumBacking::Int, *case)
            })
        }
        CoreTy::ShapeOfCallables(name) => interner.shape_of_callables(*name),
        // Lowered field-wise, so a variable a registry row wrote inside a
        // callback's signature is the same `Ty::TypeVar` the member's other
        // parameters intern to — which is what lets `crate::generics`
        // substitute the call's own bindings through it and hand
        // `crate::expr::calls`' `check_anon_fn` an expected type naming
        // `User` rather than `T`. `Ty::CallableSig` owns why this is a type
        // rather than a binding site like the two arms above it.
        CoreTy::CallableSig(params, ret) => {
            let params: Vec<TypeId> = params.iter().map(|param| lower(param, interner)).collect();
            let ret = lower(ret, interner);
            interner.callable_sig(params, ret)
        }
        // A `Core`-owned instance is an ordinary class type from here on, for
        // the reason the enum arm above is an ordinary enum type: `seed` has
        // already put the class in this very table, so `resolve_method` finds
        // `$match->text()` through the machinery `$animal->name()` goes
        // through, and `nvs-ir` lowers the value to `Ty::Object`.
        //
        // **A generic one is interned at its own type variables**, never bare.
        // `Core\ObjectSet::union` answers `CoreTy::Instance(NAME)`, and what an
        // instance of a generic class *is* is that class at some arguments —
        // so writing none of them is what made `$set->union($other)` answer a
        // bare `Core\ObjectSet` and lose the element the receiver was built at.
        // Every site that reaches one then fixes the variable the way it fixes
        // any other: an instance member through
        // `crate::expr::args::substitute_receiver_args`, a written
        // `new Core\ObjectSet<Tag>()` through the type arguments themselves.
        CoreTy::Instance(name) => named(interner, CoreName::Instance(name), |interner| {
            let qname = QName::parse(name);
            match nvs_stdlib::registry::class_type_params(name) {
                Some(params) => {
                    let args: Vec<TypeId> = params
                        .iter()
                        .map(|param| interner.type_var(*param))
                        .collect();
                    interner.generic_class(qname, args)
                }
                None => interner.class(qname),
            }
        }),
        // The same class type, at the arguments the row wrote rather than at
        // the class's own variables — `nvs_stdlib::registry::CoreTy::InstanceAt`
        // owns why a member that *produces* a generic instance needs its own
        // spelling. Nothing is checked here: the arity against the roster is
        // `every_instance_type_names_a_registered_class`'s, in the crate that
        // owns the roster, and by the time a row reaches this it holds.
        CoreTy::InstanceAt(name, args) => {
            let key = CoreName::InstanceAt(name, args.as_ptr() as usize, args.len());
            named(interner, key, |interner| {
                let qname = QName::parse(name);
                let args: Vec<TypeId> = args.iter().map(|arg| lower(arg, interner)).collect();
                interner.generic_class(qname, args)
            })
        }
        // `rule:iteration/foreach-subjects`'s three iterable shapes, interned as the union of all
        // three — [`CoreTy::Iterated`] owns why an `array<T>` is one of them
        // and how a helper reads the argument back. The two interface members
        // are the same generic class types [`crate::iter_lib`] seeds, so a
        // user class implementing `Iterable<int>` satisfies this parameter
        // through the ordinary `class_satisfied` rule rather than through
        // anything this arm has to know about.
        CoreTy::Iterated(elem) => {
            let elem = lower(elem, interner);
            let array = interner.array(elem);
            let iterable = interner.generic_class(QName::parse(ITERABLE), vec![elem]);
            let iterator = interner.generic_class(QName::parse(ITERATOR), vec![elem]);
            interner.make_union([array, iterable, iterator])
        }
        // Canonicalized by the interner, unlike an options bag: a union has no
        // ABI order to preserve, so `int|string` and `string|int` are one type
        // here exactly as they are when written in source.
        CoreTy::Union(members) => {
            let members: Vec<TypeId> = members
                .iter()
                .map(|member| lower(member, interner))
                .collect();
            interner.make_union(members)
        }
        // `?T` is `null|T` and nothing else — the checker has no separate
        // nullable type, so a registry row's `?T` and a source-written `?T`
        // are the *same* interned id, and everything downstream (assignability,
        // `??`, `nvs_ir::erase_checked_ty`'s `Ty::Tagged`) meets one shape.
        CoreTy::Nullable(inner) => {
            let inner = lower(inner, interner);
            let null = interner.null();
            interner.make_union([null, inner])
        }
        // `rule:types/single-value-types`'s integer atom, which the interner already has: the
        // registry variant exists only so a row can *write* one, and there is
        // nothing to translate beyond the value itself.
        CoreTy::SingleValueInt(value) => interner.single_value_int(*value),
        // The registry's order is kept, not sorted: it is the order the bag
        // flattens into ABI arguments. `Ty::CoreShape` owns why.
        CoreTy::Options(options) => {
            let options = options
                .iter()
                .map(|option| {
                    (
                        option.name.to_owned(),
                        lower(&option.ty, interner),
                        qual_of(&option.ty),
                        option.ty.param_text(),
                    )
                })
                .collect();
            interner.options(options)
        }
        // `rule:core-api/shape-flattens-at-the-abi`'s ABI, built here and nowhere else: the arms in
        // declaration order, each arm's fields in declaration order, a name
        // already emitted skipped. See [`merge_shape_arms`].
        CoreTy::Shape(arms) => {
            let shape = crate::ty::CoreShape {
                fields: merge_shape_arms(arms, interner).into(),
                arms: arms
                    .iter()
                    .map(|arm| lower_arm(arm, interner).into())
                    .collect(),
            };
            interner.core_shape(shape)
        }
        // The top of the instance half of the lattice, and the one spelling a
        // registry row has for "structured, whatever its declaration says":
        // `crate::expr::is_assignable` satisfies it with a class instance and
        // with a shape, so `Core\Jwt::signObject`'s claims are checked at the
        // call rather than in the helper.
        CoreTy::Object => interner.object(),
        // A method reference *is* the method's name by the time anything holds
        // it — `crate::expr::members` folds `Mailer::send` to that constant
        // where it is written — so the type here is the type of what arrives.
        // What keeps a plain `string` out of the position is not this type but
        // [`method_ref_param`], which is asked before the argument is checked
        // at all. `nvs_stdlib::registry::CoreTy::MethodRef` owns why.
        CoreTy::MethodRef => interner.string(),
        // Transparent: the member's own type, with the alias's name kept for
        // a message. `nvs_stdlib::registry::CoreTy::Alias` owns why the
        // member's type is wrapped rather than the alias's own.
        CoreTy::Alias(name, inner) => {
            let id = lower(inner, interner);
            interner.name_alias(id, name);
            id
        }
        // Transparent: the mark is read through `MethodSig::param_text`, and
        // the type is the wrapped one.
        CoreTy::Dispatched(inner) | CoreTy::Keys(_, inner) => lower(inner, interner),
        // `Mixed` and anything a later registry variant adds: `mixed` is the
        // registry's own "unchecked position" spelling, and is the only safe
        // answer for a variant this arm has not learned yet, since `Ty` and
        // `CoreTy` are both `#[non_exhaustive]`.
        _ => interner.mixed(),
    }
}

/// What a program's own `Core\Bytes::Source` is: the alias's type, with its
/// name kept for a message. `crate::lower` calls it where `Owner::Name` names
/// a `Core` alias, after a source alias and before an enum.
pub(crate) fn lower_core_alias(
    alias: &nvs_stdlib::registry::CoreAlias,
    interner: &mut TypeInterner,
) -> TypeId {
    let id = lower(&alias.ty, interner);
    interner.name_alias(id, alias.name);
    id
}

/// `rule:core-api/shape-flattens-at-the-abi`'s merged field list: the arms in declaration order, each arm's
/// fields in declaration order, a name a previous arm already emitted skipped.
///
/// A name more than one arm declares occupies **one** slot whose type is the
/// union of what those arms declare for it — that is what lets `Db\Settings`'s
/// `driver` arrive as one `Driver` value the helper switches on rather than as
/// one slot per arm.
///
/// A key is required of the merged parameter only where **every** arm requires
/// it. A key an arm does not declare at all is one that arm's call site
/// legitimately omits, so treating "required in the arm that has it" as
/// required of the parameter would refuse every other arm's literal.
fn merge_shape_arms(
    arms: &[&'static [nvs_stdlib::registry::CoreField]],
    interner: &mut TypeInterner,
) -> Vec<crate::ty::CoreShapeField> {
    let mut merged: Vec<crate::ty::CoreShapeField> = Vec::new();
    for (name, declared) in merged_arm_fields(arms) {
        let mut ty = lower(&declared[0].ty, interner);
        for field in &declared[1..] {
            let next = lower(&field.ty, interner);
            ty = interner.make_union([ty, next]);
        }
        let required = arms.iter().all(|arm| {
            arm.iter()
                .any(|other| other.name == name && other.default.is_none())
        });
        merged.push(crate::ty::CoreShapeField {
            name: name.to_owned(),
            ty,
            required,
            // The first arm that declares the name, which is the slot's own
            // declaration order: `rule:core-api/shape-flattens-at-the-abi` merges
            // the *type* of a name two arms share and nothing merges a
            // classification, because a name classified two ways would be one
            // ABI slot with two rules. No
            // registry row writes one, and `SETTINGS`' shared `driver`,
            // `timeZone` and `timeout` classify nothing at all.
            qual: qual_of(&declared[0].ty),
            // The first arm's for the classification's reason: a name marked
            // two ways would be one slot with two readings.
            text: declared[0].ty.param_text(),
        });
    }
    merged
}

/// One arm's own fields, lowered — `rule:core-api/shape-arms-are-disjoint`'s half of
/// [`crate::ty::CoreShape`], where [`merge_shape_arms`] builds the merged list
/// `rule:core-api/shape-flattens-at-the-abi` describes.
///
/// A field is required of its arm exactly where it declares no default, which
/// is `CoreField::default` read the way [`merge_shape_arms`] reads it. The
/// merge can only say that where *every* arm agrees, and saying it per arm is
/// the whole of what arm selection needs that the merged list cannot give it.
fn lower_arm(
    arm: &'static [nvs_stdlib::registry::CoreField],
    interner: &mut TypeInterner,
) -> Vec<crate::ty::CoreShapeField> {
    arm.iter()
        .map(|field| crate::ty::CoreShapeField {
            name: field.name.to_owned(),
            ty: lower(&field.ty, interner),
            required: field.default.is_none(),
            qual: qual_of(&field.ty),
            text: field.ty.param_text(),
        })
        .collect()
}

/// One slot of `rule:core-api/shape-flattens-at-the-abi`'s merged list per entry, in the order the list
/// flattens, carrying every arm declaration behind that slot: the arms in
/// declaration order, each arm's fields in declaration order, a name a
/// previous arm already emitted folded into the slot it already has.
///
/// The order is stated here once because two things describe the same
/// flattening — [`merge_shape_arms`] builds the checked type's fields and
/// [`shape_fills`] the constant each slot takes — and a parameter whose type
/// and whose fills disagreed about slot order would pass every argument one
/// position out.
fn merged_arm_fields(
    arms: &[&'static [nvs_stdlib::registry::CoreField]],
) -> Vec<(&'static str, Vec<&'static nvs_stdlib::registry::CoreField>)> {
    let mut merged: Vec<(&'static str, Vec<&'static nvs_stdlib::registry::CoreField>)> = Vec::new();
    for arm in arms {
        for field in *arm {
            match merged.iter_mut().find(|(name, _)| *name == field.name) {
                Some((_, declared)) => declared.push(field),
                None => merged.push((field.name, vec![field])),
            }
        }
    }
    merged
}

/// `rule:core-api/shape-flattens-at-the-abi`'s fill list: one constant per slot of [`merged_arm_fields`]'s
/// order — the first declaring arm's own default where it has one, and `null`
/// for a field belonging to an arm the caller did not write.
///
/// Every slot gets an entry, including the required ones, because the list is
/// read per *call site*: a key required by the arm the caller wrote is filled
/// by the literal and never reaches here, and the same key is a key some other
/// arm's call site does not write at all. So "no default" is `null` rather than
/// an absence — which is also why a shape field is never nullable
/// (`rule:core-api/shape-flattens-at-the-abi`), so that `null` cannot be mistaken for a written one.
fn shape_fills(arms: &[&'static [nvs_stdlib::registry::CoreField]]) -> Vec<(String, ConstArg)> {
    merged_arm_fields(arms)
        .into_iter()
        .map(|(name, declared)| {
            let fill = declared
                .iter()
                .find_map(|field| field.default.as_ref())
                .map_or(ConstArg::Null, lower_const);
            (name.to_owned(), fill)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::signatures::resolve_method;
    use crate::ty::Ty;
    use nvs_hir::ClassGraph;
    use nvs_stdlib::registry::CoreField;

    /// The written shape of one class's signatures, in a form two interners
    /// compare equal on: each method's parameter and return types described,
    /// and each edge's interface and arguments.
    fn written(sig: &ClassSignature, interner: &TypeInterner) -> Vec<String> {
        let mut lines: Vec<String> = sig
            .methods
            .iter()
            .map(|(name, method)| {
                let params: Vec<String> = method
                    .params
                    .iter()
                    .map(|param| interner.describe(*param))
                    .collect();
                format!(
                    "{name}({}) -> {} static={} contagious={}",
                    params.join(", "),
                    interner.describe(method.return_ty),
                    method.is_static,
                    method.rare().contagious_return.is_some(),
                )
            })
            .collect();
        lines.sort();
        lines.extend(sig.implements.iter().map(|(interface, args)| {
            let args: Vec<String> = args.iter().map(|arg| interner.describe(*arg)).collect();
            format!("implements {interface}<{}>", args.join(", "))
        }));
        lines
    }

    /// Every `Core` class built on first use has the signatures the whole-table
    /// seed gives it, and names no type the base did not intern first, which
    /// `build_class` asserts.
    #[test]
    fn every_core_class_builds_over_the_frozen_types() {
        let mut eager = SignatureTable::default();
        let mut interner = TypeInterner::new();
        seed(&mut eager, &mut interner);
        let base = base();
        let mut secret = Vec::new();
        for class in CLASSES {
            let qname = QName::parse(class.name);
            let built = base
                .classes
                .get(&qname)
                .expect("every `Core` class is in the base");
            let seeded = eager.get(&qname).expect("every `Core` class is seeded");
            assert_eq!(
                written(built, &base.interner),
                written(seeded, &interner),
                "`{}` built on first use differs from its seeded entry",
                class.name
            );
            let mut names: Vec<String> = seeded
                .methods
                .iter()
                .filter(|(_, method)| {
                    crate::expr::type_contains_secret(method.return_ty, &interner)
                })
                .map(|(name, _)| name.to_string())
                .collect();
            if !names.is_empty() {
                names.sort();
                secret.push((qname.shared(), Arc::<[String]>::from(names)));
            }
        }
        assert_eq!(base.classes.secret_returns(), secret.as_slice());
    }

    /// `rule:core-api/shape-flattens-at-the-abi`'s ABI, held over a two-arm shape because no registry row
    /// declares one yet: the arms in declaration order, a name a previous arm
    /// already emitted taking **one** slot whose type is the union of what the
    /// arms declare for it, and a key required only where every arm requires
    /// it. Written here rather than over `Core\Db::open` so it still holds when
    /// that row's arms change.
    #[test]
    fn a_shapes_arms_merge_in_declaration_order_and_deduplicate_by_name() {
        const SERVER: &[CoreField] = &[
            CoreField {
                name: "driver",
                ty: CoreTy::Str,
                default: None,
            },
            CoreField {
                name: "host",
                ty: CoreTy::Str,
                default: None,
            },
            CoreField {
                name: "port",
                ty: CoreTy::Int,
                default: Some(Const::Int(5432)),
            },
        ];
        const FILE: &[CoreField] = &[
            CoreField {
                name: "driver",
                ty: CoreTy::Int,
                default: None,
            },
            CoreField {
                name: "path",
                ty: CoreTy::Str,
                default: None,
            },
        ];

        let mut interner = TypeInterner::new();
        let id = lower(&CoreTy::Shape(&[SERVER, FILE]), &mut interner);
        let Ty::CoreShape(shape) = interner.get(id) else {
            panic!("a `CoreTy::Shape` lowers to a `Ty::CoreShape`");
        };
        let fields = &shape.fields;
        // `rule:core-api/shape-arms-are-disjoint`'s half, which the merge deliberately cannot state: each
        // arm keeps its own keys, its own types and its own required flags, so
        // `host` is required *of the server arm* where the merged list below
        // has to call it optional.
        assert_eq!(
            shape
                .arms
                .iter()
                .map(|arm| arm
                    .iter()
                    .map(|f| (f.name.as_str(), f.required))
                    .collect::<Vec<_>>())
                .collect::<Vec<_>>(),
            [
                vec![("driver", true), ("host", true), ("port", false)],
                vec![("driver", true), ("path", true)],
            ],
        );
        assert_eq!(
            fields.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(),
            ["driver", "host", "port", "path"],
            "the arms in declaration order, `driver` deduplicated to one slot",
        );
        // `driver` is declared and required by both arms; `host` and `path` are
        // required by one arm each, and the *other* arm's call site legitimately
        // omits them, so neither is required of the parameter.
        assert_eq!(
            fields.iter().map(|f| f.required).collect::<Vec<_>>(),
            [true, false, false, false],
        );
        assert_eq!(
            interner.describe(fields[0].ty),
            "string|int",
            "the shared key's slot is the union of the arms' declarations",
        );
    }

    /// `rule:core-api/shape-flattens-at-the-abi`'s fill list, and the reason it is a variant of its own: a
    /// shape parameter records what its unwritten slots pass *and* stays
    /// required, which a `ConstArg::Options` entry could not do — `required`
    /// reads optionality off this vector, so a bag-shaped entry here would let
    /// a call omit the whole parameter. Over the same two-arm fixture the
    /// merge test uses, because no registry row declares a shape yet.
    #[test]
    fn a_required_shape_records_its_fills_without_becoming_optional() {
        const SERVER: &[CoreField] = &[
            CoreField {
                name: "driver",
                ty: CoreTy::Str,
                default: None,
            },
            CoreField {
                name: "port",
                ty: CoreTy::Int,
                default: Some(Const::Int(5432)),
            },
        ];
        const FILE: &[CoreField] = &[
            CoreField {
                name: "driver",
                ty: CoreTy::Int,
                default: None,
            },
            CoreField {
                name: "path",
                ty: CoreTy::Str,
                default: None,
            },
        ];
        const OPEN: nvs_stdlib::registry::CoreMethod = nvs_stdlib::registry::CoreMethod {
            name: "open",
            names: &["settings"],
            params: &[CoreTy::Shape(&[SERVER, FILE])],
            defaults: &[],
            return_ty: CoreTy::Bool,
            text: nvs_stdlib::registry::TextOrigin::Unmarked,
            symbol: "nvs_core_shape_fixture_open",
            doc: None,
        };

        let mut interner = TypeInterner::new();
        let sig = method_sig(&OPEN, true, &mut interner);
        assert_eq!(
            sig.required(),
            1,
            "a shape parameter carrying its fills is still written at every call site",
        );
        let Some(ConstArg::RequiredShape(fills)) = &sig.defaults[0] else {
            panic!("a required shape's fills are a `RequiredShape` entry, not a bag's");
        };
        // The merged list's own order (`merged_arm_fields`), one entry per
        // slot: `port`'s own default, and `null` for a key belonging to an arm
        // the caller did not write.
        assert_eq!(
            fills,
            &vec![
                ("driver".to_owned(), ConstArg::Null),
                ("port".to_owned(), ConstArg::Int(5432)),
                ("path".to_owned(), ConstArg::Null),
            ],
        );
        // The type and the fills describe one flattening, so a slot is the
        // same slot in both — the invariant `merged_arm_fields` exists for.
        let Ty::CoreShape(shape) = interner.get(sig.params[0]) else {
            panic!("a `CoreTy::Shape` parameter lowers to a `Ty::CoreShape`");
        };
        assert_eq!(
            shape
                .fields
                .iter()
                .map(|f| f.name.as_str())
                .collect::<Vec<_>>(),
            fills
                .iter()
                .map(|(name, _)| name.as_str())
                .collect::<Vec<_>>(),
        );
    }

    /// `rule:security/tainted-sources`' return mark: a row with no mark and a `Source` row answer
    /// their text `tainted`, and a `Derived` or `Clean` row answers the type it writes.
    #[test]
    fn a_row_with_no_text_mark_returns_tainted_text() {
        use nvs_stdlib::registry::{CoreMethod, TextOrigin};
        const fn row(text: TextOrigin) -> CoreMethod {
            CoreMethod {
                name: "read",
                names: &[],
                params: &[],
                defaults: &[],
                return_ty: CoreTy::Nullable(&CoreTy::Array(&CoreTy::Str)),
                text,
                symbol: "nvs_core_text_mark_fixture_read",
                doc: None,
            }
        }
        let mut interner = TypeInterner::new();
        for (text, tainted) in [
            (TextOrigin::Unmarked, true),
            (TextOrigin::Source, true),
            (TextOrigin::Derived, false),
            (TextOrigin::Clean("The fixture says so."), false),
        ] {
            let sig = method_sig(&row(text), true, &mut interner);
            assert_eq!(
                crate::expr::quals::carries_tainted(sig.return_ty, &interner),
                tainted,
                "a row marked {text:?} answers the wrong `tainted` bit",
            );
        }
    }

    #[test]
    fn a_registered_member_resolves_with_its_declared_shape() {
        let mut interner = TypeInterner::new();
        let mut table = SignatureTable::new();
        seed(&mut table, &mut interner);

        let (owner, sig) = resolve_method(
            &QName::parse(r"Core\Arr"),
            "count",
            &table,
            &ClassGraph::default(),
        )
        .expect("Core\\Arr::count is registered");
        assert_eq!(owner.to_string(), r"Core\Arr");
        assert!(sig.is_static);
        assert!(!sig.variadic);
        assert_eq!(sig.params.len(), 1);
        assert_eq!(interner.describe(sig.params[0]), "array<T>");
        assert_eq!(interner.describe(sig.return_ty), "uint");
    }

    /// `rule:security/unclassified-parameter-refuses-tainted`'s classification is the row's own judgement, so the
    /// signature the checker resolves has to *carry* it — `lower` interns a
    /// `Text`/`Blob` parameter at its plain type, and dropping the mark there
    /// is what left the whole surface refusing an argument it is meant to
    /// accept. Counted over every registered member rather than read off one
    /// row, so a fill that collapsed every parameter to one answer fails here
    /// while still looking right on any single line.
    #[test]
    fn every_registered_parameter_carries_its_classification_into_its_signature() {
        let mut interner = TypeInterner::new();
        let (mut contagious, mut sink, mut neutral) = (0_usize, 0_usize, 0_usize);
        for class in CLASSES {
            for method in class.members() {
                let sig = method_sig(method, true, &mut interner);
                assert_eq!(
                    sig.param_quals.len(),
                    sig.params.len(),
                    "{}::{} carries one classification slot per parameter",
                    class.name,
                    method.name
                );
                for (slot, param) in method.params.iter().enumerate() {
                    assert_eq!(
                        sig.param_quals[slot],
                        qual_of(param),
                        "{}::{} parameter {slot}",
                        class.name,
                        method.name
                    );
                    match sig.param_quals[slot] {
                        Some(Qual::Contagious) => contagious += 1,
                        Some(Qual::Sink) => sink += 1,
                        Some(Qual::Neutral) => neutral += 1,
                        _ => {}
                    }
                }
            }
        }
        assert!(
            contagious > 0 && sink > 0 && neutral > 0,
            "all three of the marks a row can write reach a signature \
             (contagious {contagious}, sink {sink}, neutral {neutral})"
        );
    }

    /// The same sweep, two marks further. `rule:security/unclassified-parameter-refuses-tainted` has **four**
    /// classifications and the test above proves only three of them arrive, so
    /// a [`Qual::Launder`] that stopped being lowered would leave every
    /// laundering row refusing the argument it exists to accept — and the only
    /// symptom would be a `Core\Regex::quote` call that no longer compiles.
    /// `rule:core-classes/secret-reveal`'s [`Qual::Reveal`] is the fifth and answers on the other
    /// axis, and it is counted here now that `Core\Secret`'s rows write it: a
    /// mark that stopped being lowered would leave the one escape hatch every
    /// `secret` refusal's help text names refusing its own argument.
    ///
    /// The second half is `rule:core-api/shape-rules` R11's four grammars, asked of the registry
    /// rather than of one row: each of the classes that owns one has to carry a
    /// sink somewhere in its rows, so a class whose pattern parameter lost its
    /// mark fails here while every case over the other three still passes.
    #[test]
    fn every_mark_a_row_can_write_reaches_a_signature() {
        let mut interner = TypeInterner::new();
        let (mut contagious, mut sink, mut neutral, mut launder, mut reveal) =
            (0_usize, 0, 0, 0, 0);
        let mut sinks_by_class: Vec<&'static str> = Vec::new();
        for class in CLASSES {
            for method in class.members() {
                let sig = method_sig(method, true, &mut interner);
                for qual in sig.param_quals.iter().flatten() {
                    match qual {
                        Qual::Contagious => contagious += 1,
                        Qual::Sink => {
                            sink += 1;
                            sinks_by_class.push(class.name);
                        }
                        Qual::Neutral => neutral += 1,
                        Qual::Launder => launder += 1,
                        // The fifth mark is the `secret` axis's, and
                        // `nvs_stdlib::secret`'s two rows are the only ones
                        // that may write it — `nvs_stdlib::registry`'s `Qual`
                        // doc comment is the home of why.
                        Qual::Reveal => reveal += 1,
                    }
                }
            }
        }
        assert!(
            contagious > 0 && sink > 0 && neutral > 0 && launder > 0 && reveal > 0,
            "all five marks reach a signature (contagious {contagious}, sink {sink}, \
             neutral {neutral}, launder {launder}, reveal {reveal})"
        );

        // A `Core\Time` pattern is declared on three classes — `DateTime`,
        // `Date` and `TimeOfDay` — so the grammar is named by its prefix and
        // not by one of them.
        //
        // The `secret` axis's own roster is asked separately, in
        // `reveal_and_the_password_helpers_are_the_only_launderers_of_secret`.
        for grammar in [r"Core\Regex", r"Core\Str", r"Core\Bytes", r"Core\Time"] {
            assert!(
                sinks_by_class.iter().any(|name| name.starts_with(grammar)),
                "`rule:core-api/shape-rules` R11's {grammar} grammar carries a sink somewhere in its rows, \
                 among {sinks_by_class:?}"
            );
        }
    }

    /// `rule:core-classes/secret-reveal`, asked of the whole registry rather than of one row: which
    /// parameters may be handed a `secret` at all?
    ///
    /// [`Qual::Reveal`] is the only mark that admits one, and the roster of
    /// members that write it is **four rows across two classes** —
    /// `Core\Secret`, whose two members are the escape hatch itself, and
    /// `Core\Password`, whose `hash` and `verify` are the one operation that
    /// takes a password and answers something deliberately not a password
    /// (`nvs_stdlib::registry`'s `Qual` doc comment is the home of why the
    /// roster is closed at two).
    ///
    /// Asserted as a **set**, because a third class quietly gaining the mark is
    /// invisible from any one row: every individual `Reveal` looks exactly like
    /// the four legitimate ones, and the whole confidentiality claim is that
    /// there are no others. A member added here on purpose fails this test and
    /// is meant to — the edit that adds it is the edit that decides the roster
    /// grew.
    #[test]
    fn reveal_and_the_password_helpers_are_the_only_launderers_of_secret() {
        use crate::expr::quals::admits_secret_argument;
        use std::collections::BTreeSet;

        let mut interner = TypeInterner::new();
        let mut launderers: BTreeSet<(&'static str, &'static str)> = BTreeSet::new();
        for class in CLASSES {
            for method in class.members() {
                let sig = method_sig(method, true, &mut interner);
                if sig
                    .param_quals
                    .iter()
                    .flatten()
                    .any(|qual| matches!(qual, Qual::Reveal))
                {
                    launderers.insert((class.name, method.name));
                }
            }
        }
        assert_eq!(
            launderers,
            BTreeSet::from([
                (r"Core\Password", "hash"),
                (r"Core\Password", "verify"),
                (r"Core\Secret", "reveal"),
                (r"Core\Secret", "revealBytes"),
            ]),
            "the roster of members that may be handed a `secret` is closed"
        );

        // The other half of the claim, and the reason the set above is the
        // whole answer: no other mark admits a `secret`, so a row that wanted
        // to launder one quietly would have to write `Reveal` and land in it.
        for qual in [Qual::Contagious, Qual::Sink, Qual::Neutral, Qual::Launder] {
            assert!(
                !admits_secret_argument(Some(qual)),
                "{qual:?} refuses a `secret` argument"
            );
        }
        assert!(
            !admits_secret_argument(None),
            "an unclassified parameter refuses a `secret` argument"
        );
        assert!(admits_secret_argument(Some(Qual::Reveal)));
    }

    /// `rule:security/launderers-are-sink-named`'s escape hatch, asked the way the test above asks `rule:core-classes/secret-reveal`'s: as a **closed set** rather than of the one row.
    ///
    /// [`Qual::Launder`] obliges a doc comment naming the sink the row launders
    /// for, and `Core\Taint`'s two rows — `assertTrusted` and its `bytes` form
    /// `assertTrustedBytes` — are the ones that name all of them instead. `nvs_stdlib::registry`'s `Qual` doc comment argues why,
    /// and holds that exception **on the roster rather than on the mark** —
    /// exactly as `Qual::Reveal`'s two-class roster is held rather than spelled
    /// into a variant. This is the `tainted` twin of that roster, and there is
    /// nowhere else it could live: a second general-purpose hatch is invisible
    /// from any one row, since every individual `Launder` looks exactly like
    /// the sink-named ones.
    ///
    /// A doc comment cannot be read from here, so the property asserted is the
    /// structural one a general-purpose hatch has and a sink-named launderer
    /// does not: **its class is nothing else, and its answer is a plain
    /// `string` or plain `bytes`.** `Core\Html`, `Core\Uri` and `Core\Regex` each launder for
    /// the sink their other members are about, so a `Launder` row there is a
    /// member of a domain. `Core\Cli\Text` is the near miss the second half
    /// exists for — its whole roster is `Launder` rows, and they answer the
    /// terminal's *carrier*, which makes them constructors for that sink rather
    /// than an escape from every sink (`nvs_stdlib::html`'s
    /// `every_launderer_for_an_auto_escaping_sink_answers_a_carrier` is where
    /// that reading is argued, against `rule:security/launderer-answers-a-carrier`'s table).
    #[test]
    fn the_launderer_that_names_no_sink_is_one_class() {
        use std::collections::BTreeSet;

        let mut interner = TypeInterner::new();
        let mut hatches: BTreeSet<(&'static str, &'static str)> = BTreeSet::new();
        for class in CLASSES {
            let mut whole_class: BTreeSet<(&'static str, &'static str)> = BTreeSet::new();
            let mut every_row_is_one = false;
            for method in class.members() {
                let sig = method_sig(method, true, &mut interner);
                let launders = sig
                    .param_quals
                    .iter()
                    .flatten()
                    .any(|qual| matches!(qual, Qual::Launder));
                let plain = interner.describe(sig.return_ty);
                if !launders || (plain != "string" && plain != "bytes") {
                    every_row_is_one = false;
                    break;
                }
                every_row_is_one = true;
                whole_class.insert((class.name, method.name));
            }
            if every_row_is_one {
                hatches.extend(whole_class);
            }
        }

        assert_eq!(
            hatches,
            BTreeSet::from([
                (r"Core\Taint", "assertTrusted"),
                (r"Core\Taint", "assertTrustedBytes"),
            ]),
            "the roster of launderers that answer for every sink is closed at one class —`rule:security/launderers-are-sink-named` \
             makes laundering sink-named and names a single exception, and a second class here is \
             the generic `sanitize()` that section exists to refuse"
        );
    }

    /// A `tainted` argument refused at a sink is pointed at the launderers of
    /// the sink's own class (`rule:security/launderers-are-sink-named`), and
    /// `Core\Taint` names none of them, since it answers for every sink.
    #[test]
    fn a_sink_names_the_launderers_of_its_own_class() {
        let names = |class: &str| {
            sink_launderers(class)
                .into_iter()
                .map(|launderer| (launderer.name, launderer.one_argument))
                .collect::<Vec<_>>()
        };
        assert_eq!(names(r"Core\IO"), [(r"Core\IO::within".to_owned(), false)]);
        assert_eq!(
            names(r"Core\Regex"),
            [(r"Core\Regex::quote".to_owned(), true)]
        );
        assert!(names(r"Core\Taint").is_empty());
        assert!(names(r"Core\NoSuchClass").is_empty());
    }

    /// `rule:security/verification-does-not-launder`, which reads like an oversight and is a decision: a
    /// verified signature proves origin, not safety for any sink, so
    /// `Core\Jwt::verify`'s claims come back **`tainted`** — and the one
    /// signature check in the language that does the opposite is the cookie,
    /// which laundered a value the application itself sealed.
    ///
    /// Asked as a **pair of sets** rather than of the two rows, for
    /// `reveal_and_the_password_helpers_are_the_only_launderers_of_secret`'s
    /// reason. A member that promises `tainted` is invisible from any row but
    /// its own, and the whole content of the rule is that a *third* signature
    /// verifier cannot quietly join the laundering side: a row that wanted to
    /// would have to write `Qual::Launder`, and one that wanted to drop the
    /// promise would have to stop writing `CoreTy::TaintedStr`. Both edits
    /// land here.
    ///
    /// **The promising side is six, and only one of them is a signature.**
    /// `Core\Http\Response::text` answers `tainted string` because a reply is
    /// bytes another host chose, and pinning an address settles which host they
    /// came from rather than what is in them — `rule:security/tainted-qualifier`'s roster, which
    /// `nvs_stdlib::http`'s module doc argues from. `Core\Env::get` and
    /// `Core\Env::all` are the other two, and the plainest reading of that same
    /// roster: the environment is outside the program's own text, so a value
    /// out of it is untrusted however the operator wrote it, and a variable
    /// holding a URL still has to reach `Core\Http::allowUrl`. `Core\Cli::ask`
    /// and `Core\Cli::askSecret` are the last two and the same reading again —
    /// `rule:tooling/a-prompt-is-a-core-member`'s
    /// prompts answer what a person typed at a terminal, which is outside the
    /// program exactly as a request body is, and `secret`'s answer carries the
    /// other axis as well because a password is confidential *and* untrusted.
    /// `Core\Cli::arguments` is the seventh and the same reading a third time:
    /// its raw word list came off a command line somebody else wrote,
    /// so a path or a URL built out of one passes its own launderer first, and
    /// the qualifier sits on the *element* because the array itself is the
    /// program's own. `Core\IO::stdin` is the eighth, and the one member of its
    /// class whose answer is marked: every other read in `Core\IO` names a path
    /// the program chose, while standard input is a descriptor somebody else
    /// attached, so what comes back is as much the invoker's as a command-line
    /// word is. `Core\Request::path` is the ninth and the least surprising of
    /// them — every value the server and request classes answer that came
    /// from outside the process is marked, and a request path is the
    /// canonical one. `header`, `headers` and `cookie` are the tenth, eleventh
    /// and twelfth, and the same sentence read three more times: a field line
    /// and a cookie are what a client sent. `headers` puts the qualifier two
    /// levels down, a repeated field name being a list of values under one key
    /// and neither array able to carry it. `query` is the one member of that
    /// class deliberately *absent*: it answers `mixed`, because the bracket
    /// convention makes a value a `string` or a nested array and there is no
    /// tainted array to hold it, which `nvs_stdlib::request`'s module doc names
    /// as the hole it is. `body` is the thirteenth and the widest of them: the
    /// request's own bytes, undecoded, which is the least trusted thing any of
    /// these classes hands back and the one a program is most likely to want to
    /// parse — so the mark is what stands between it and a grammar sink. The
    /// fourteenth, fifteenth and sixteenth are `Core\Request\Part`'s three
    /// readers, and they are the same sentence read once more over a
    /// `multipart/form-data` body:
    /// `rule:http-server/a-part-is-a-file-iff-it-carries-a-filename`
    /// marks `filename` and `contentType`, and `name` is marked with them
    /// because a peer chooses the field name it sends back as freely as it
    /// chooses the other two — `nvs_stdlib::request`'s `PART` doc owns why all
    /// three are marked. `filename` is the one of the sixteen with
    /// a named launderer standing in front of it: it is a claim about a file on
    /// someone else's machine, and `Core\IO::within` is what turns one into a
    /// path here.
    /// The eighteenth and nineteenth are `Core\Router\Match`'s two capture
    /// readers, and they are the only rows here whose answer is a *union*: a
    /// capture is the segment text where the route declared `string` and the
    /// number the match already converted where it declared `int` or `uint`
    /// (`rule:routing/a-capture-narrows-to-a-closed-set`
    /// ), so the mark sits on the one arm that can carry an injection.
    /// `name()` is deliberately not among them, which is the same test read the
    /// other way — a route's declared name is the unit's own literal. The
    /// twentieth is `Core\Request\Mount::captures`, `rule:routing/a-request-reads-its-mount`'s glob
    /// captures of the mount serving the request, and its sibling `prefix()`
    /// is the same pairing read the other way again: every mount row was
    /// expanded against the disk at boot, so the prefix is the operator's text
    /// while which row a request selects is the peer's choice. The
    /// twenty-first and twenty-second are `Core\Socket\Message`'s two payload
    /// readers, and they are the same reading once more one layer out: a
    /// WebSocket frame is untrusted input off a network exactly as a request
    /// body is, which
    /// `rule:concurrency/a-connection-is-a-loop`
    /// states outright. They are the only rows here whose answer is
    /// *nullable*, because a message carries one payload kind and answers
    /// `null` for the other; the mark is on the arm that can carry one. Their
    /// siblings `topic()` and `value()` are deliberately absent, and that is
    /// the same test read the other way twice — a topic name is the one this
    /// connection subscribed under, and a delivery's value crossed an isolate
    /// boundary carrying whatever qualifiers it already had, which this row
    /// may not add to.
    /// The twenty-third, twenty-fourth and twenty-fifth are `Core\Request`'s
    /// three peer facts — `clientIp`, `scheme` and `host` — and they are the
    /// roster read from the far end of the wire: what a hop asserted about
    /// where a request came from is peer input, and passing
    /// `rule:http-server/trusted-proxies-is-empty-and-empty-reads-nothing`'s
    /// trust check makes it believable rather than this process's own fact.
    /// Two of the three answer a union for a reason none of the rows above
    /// share: a request can arrive with no address to report and can name no
    /// authority, so the mark sits on the arm that carries a value and the
    /// `null` says the fact is missing rather than empty.
    /// The twenty-sixth is `Core\Net\Stream::read`, and it is the first row here
    /// the program opened the door for itself: every other entry is something
    /// the runtime handed it. That changes nothing — a peer on the far end of a
    /// socket this program dialled is exactly as much somebody else as one that
    /// dialled in, and `Core\Request::body` is the same octets one layer up.
    /// It answers `bytes` rather than `string` because a socket carries octets
    /// and `rule:types/bytes` makes `string` valid UTF-8 by construction.
    /// After it comes `Core\Net\Datagram\Message::payload`, which is that row
    /// over the transport that has no connection: octets off a datagram socket
    /// are if anything less accountable, since nothing established who the
    /// sender was before they arrived. Its two siblings `host()` and `port()`
    /// are deliberately absent, and that absence is a decision rather than an
    /// omission — `Core\Net\Datagram::send`'s host is a sink and there is no
    /// launderer for an address, so a qualified answer there would be a
    /// datagram socket that could not reply. What guards a reply instead is the
    /// grant `send` asks of every address it is handed
    /// (`rule:security/net-address-policy`), and `nvs_stdlib::net`'s module doc
    /// is the home of that reading.
    /// The newest two are `Core\Zip`'s, and they are the roster read over a
    /// *container* rather than over a wire: an archive's entry names and an
    /// entry's octets were written by whoever built the archive, so both are
    /// qualified whatever the archive's own type was — which is the reading
    /// `Core\Jwt::verify`'s claims get, since a literal archive in a test is no
    /// safer than a downloaded one. `Core\Mime::detect` is deliberately absent
    /// beside them, and that is the same test read the other way: it answers a
    /// case of a closed enum, and a case carries no octet of its subject.
    /// The newest are `Core\Xml\Node`'s — `name`, `text`, `textContent`,
    /// `attributes`, `namespaceUri` and `source` — and they are the roster read over a
    /// *document*: what a
    /// parse answers is untrusted whatever the text handed to `Core\Xml::parse`
    /// was, so the mark is unconditional rather than contagious, and that is
    /// why the parameter is `Qual::Neutral` and not `Qual::Contagious`.
    /// `source()` is the same reading over a whole subtree: it is built out of
    /// the other three and writing them back out as one document launders none
    /// of them. Their siblings `kind()`, `children()`, `find()` and `findAll()`
    /// are deliberately absent, and that is the same test read the other way
    /// twice: a case of a closed enum carries no character of its document, and
    /// a child or a match is another node whose own members are already here.
    /// `Core\Jwe::decrypt` is the roster read over a payload only the holder of
    /// a key can see: decrypting proves who wrote it and never that it is safe
    /// for a sink, which is `Core\Jwt::verify`'s reading over confidentiality
    /// rather than over a signature. `Core\SignedCookie::open` is the same
    /// reading over a cookie: a program may seal a visitor's text, so a value
    /// it sealed itself is no safer than one it was handed.
    /// `Core\Http\Response`'s four are the roster read over a reply the program
    /// itself asked for: pinning an address settles which host sent the bytes
    /// and says nothing about what is in them, so the body carries the mark as
    /// text and as octets, and so does every header line — a `Location` or a
    /// `Content-Disposition` filename is attacker-shaped in exactly the way a
    /// body is. Their sibling `status()` is the deliberate absence, and it is
    /// this test read the other way once more: three digits carry nothing a
    /// sink can misread.
    /// `Core\Http\Stream`'s two and `Core\Http\Event`'s three are that same
    /// reply read as it arrives: the head's field lines carry the mark for the
    /// reason the buffered reply's do, and an event's `data`, `name` and `id`
    /// are the origin's text whatever the program did to ask for them. The
    /// streamed body itself is not here and is not a gap — it is the shape the
    /// paragraph below names.
    /// `Core\Http\TlsInfo`'s three are that reply read one layer further down: a
    /// certificate is bytes the other end wrote, and a session that verified the
    /// chain settled which host answered rather than what is written inside it,
    /// so the chain and the two names in its leaf carry the mark. Their siblings
    /// `version()`, `cipher()` and `isVerified()` are the deliberate absences, and
    /// they are two readings rather than one: the first two are cases of a closed
    /// set this end offered, and the third is this process reading back its own
    /// policy.
    /// `Core\Compress\Decompressor::finish` is the roster read over an
    /// incremental decompression, and it is `Core\Zip::read`'s reading on the
    /// class one door over: what a frame decompresses to is whatever the frame
    /// said it was. Its sibling `Core\Compress\Compressor::finish` is the
    /// deliberate absence, and it is not the contagion
    /// `Core\Compress::compress` carries either — a compressed frame is not a
    /// payload any sink reads as text, and the octets one could misread are
    /// recovered only by a decompression, which is here. The mark is
    /// unconditional rather than contagious for `Core\Xml\Node`'s reason: an
    /// instance carries no qualifier for two members to pass one between, so
    /// `add` cannot hand `finish` anything.
    /// `Core\Ldap\Entry`'s `string`, `strings`, `bytes` and `toArray` are the
    /// roster read over a directory: an attribute value is whatever the account
    /// that last wrote it put there, and a bound connection settles which
    /// server answered and nothing about the text. Their siblings `dn()` and
    /// `has()` are the deliberate absences: the DN is the server's own name for
    /// the entry it returned, and `has` returns a `bool`.
    /// `Core\Ldap\Entries::references` is on it too: a continuation reference
    /// is a URL the server chose, and following it is the program's decision.
    /// `Core\Ldap\Changes::cookie` is too: the server wrote its bytes.
    /// `Core\Ldap\Filter::toString` is the filter's text for a log, and a value
    /// inside it may be `tainted`. `Core\Ldap\Dn`'s `toString` and `rdnValue`
    /// are on it for the same reason: `of` and `child` launder a value into a
    /// `Dn`, and the text it gives back must not leave the DN sink unmarked.
    /// `Core\Storage::get` is on it because a stored value is whatever any
    /// earlier request wrote. `Core\WebPush\Subscription::endpoint` is on it
    /// because a browser wrote the URL, and `Core\WebPush::subscription`
    /// checked its scheme and nothing about where it points.
    /// `Core\Queue\AttemptError::message` is on it because a queued job's last
    /// error message is partly what a server wrote, such as an SMTP reply.
    /// Its sibling `errorClass` is the deliberate absence: it is the name of a
    /// class the program or `Core` declares. `Core\Random\Seeded`'s `bytes` and `token` are on
    /// it because their output is predictable, and the mark is what keeps it
    /// out of a parameter that takes a key or a token.
    /// All of them belong in this set for the reason the claims do: a member that
    /// promises `tainted` is invisible from every row but its own, so this is
    /// where a new arrival has to be looked at rather than waved through.
    ///
    /// **The tainted answers deliberately not here are one shape, and it is the
    /// shape this roster cannot see.** `Core\Request::bodyStream` and
    /// `Core\Http\Stream`'s `lines()` and `chunks()` answer an instance, and
    /// the mark is on what a `foreach` over it *binds* — written in
    /// `nvs_stdlib::registry::ITERABLES` rather than in a return type, exactly
    /// as `Core\Jwt::verify`'s is written on an array's element. So a member
    /// answering an `Iterable` whose element came from outside has two places to
    /// be looked at, and this one only covers the first.
    #[test]
    fn a_verified_signature_does_not_launder_its_claims() {
        use std::collections::BTreeSet;

        let mut interner = TypeInterner::new();
        let mut promises: BTreeSet<(&'static str, &'static str, String)> = BTreeSet::new();
        let mut launderers: BTreeSet<(&'static str, &'static str)> = BTreeSet::new();
        for class in CLASSES {
            for method in class.members() {
                let sig = method_sig(method, true, &mut interner);
                let answer = interner.describe(sig.return_ty);
                if answer.contains("tainted") {
                    promises.insert((class.name, method.name, answer));
                }
                if sig
                    .param_quals
                    .iter()
                    .flatten()
                    .any(|qual| matches!(qual, Qual::Launder))
                {
                    launderers.insert((class.name, method.name));
                }
            }
        }

        assert_eq!(
            promises,
            BTreeSet::from([
                // Every server on one shared store may write the value.
                (
                    r"Core\Cache\Store",
                    "getSecret",
                    "null|secret tainted string".to_owned(),
                ),
                (r"Core\Cli", "arguments", "array<tainted string>".to_owned(),),
                (r"Core\Cli", "ask", "tainted string".to_owned()),
                (r"Core\Cli", "askSecret", "secret tainted string".to_owned(),),
                (
                    r"Core\Compress\Decompressor",
                    "finish",
                    "tainted bytes".to_owned(),
                ),
                // The key may be one that a peer sent.
                (
                    r"Core\Crypto\PublicKey",
                    "write",
                    "tainted bytes".to_owned(),
                ),
                // The database server wrote its version text.
                (
                    r"Core\Db\Connection",
                    "serverVersion",
                    "tainted string".to_owned(),
                ),
                (r"Core\Db\Row", "bytes", "null|tainted bytes".to_owned()),
                (r"Core\Db\Row", "string", "null|tainted string".to_owned()),
                (r"Core\Env", "all", "array<tainted string>".to_owned()),
                (r"Core\Env", "get", "null|tainted string".to_owned()),
                (r"Core\Http\Event", "data", "tainted string".to_owned()),
                (r"Core\Http\Event", "id", "null|tainted string".to_owned(),),
                (r"Core\Http\Event", "name", "null|tainted string".to_owned(),),
                (r"Core\Http\Response", "bytes", "tainted bytes".to_owned(),),
                (
                    r"Core\Http\Response",
                    "header",
                    "null|tainted string".to_owned(),
                ),
                (
                    r"Core\Http\Response",
                    "headers",
                    "array<tainted string>".to_owned(),
                ),
                (r"Core\Http\Response", "text", "tainted string".to_owned(),),
                (
                    r"Core\Http\Stream",
                    "header",
                    "null|tainted string".to_owned(),
                ),
                (
                    r"Core\Http\Stream",
                    "headers",
                    "array<tainted string>".to_owned(),
                ),
                (r"Core\Http\TlsInfo", "issuer", "tainted string".to_owned(),),
                (
                    r"Core\Http\TlsInfo",
                    "peerChain",
                    "array<tainted string>".to_owned(),
                ),
                (r"Core\Http\TlsInfo", "subject", "tainted string".to_owned(),),
                // The server chose it from the list the program sent.
                (
                    r"Core\Http\Socket",
                    "protocol",
                    "null|tainted string".to_owned(),
                ),
                // The directory, the mail, the browser, the shared store and
                // whoever wrote the text of the id.
                (r"Core\Ldap\Sid", "bytes", "tainted bytes".to_owned()),
                (r"Core\Mail\Attachment", "src", "tainted string".to_owned()),
                (r"Core\Passkey\Credential", "id", "tainted bytes".to_owned()),
                (
                    r"Core\Passkey\Credential",
                    "publicKey",
                    "tainted bytes".to_owned(),
                ),
                (
                    r"Core\Session",
                    "getSecret",
                    "null|secret tainted string".to_owned(),
                ),
                (r"Core\Uuid", "toBytes", "tainted bytes".to_owned()),
                (r"Core\IO", "stdin", "tainted string".to_owned()),
                (r"Core\Jwe", "decrypt", "tainted string".to_owned()),
                (r"Core\Jwt", "verify", "array<tainted string>".to_owned()),
                (r"Core\Ldap\Entry", "bytes", "null|tainted bytes".to_owned()),
                (
                    r"Core\Ldap\Entry",
                    "string",
                    "null|tainted string".to_owned()
                ),
                (
                    r"Core\Ldap\Entry",
                    "strings",
                    "null|array<tainted string>".to_owned(),
                ),
                (
                    r"Core\Ldap\Entry",
                    "toArray",
                    "array<array<tainted bytes>>".to_owned(),
                ),
                (
                    r"Core\Ldap\Entries",
                    "references",
                    "array<tainted string>".to_owned(),
                ),
                (r"Core\Ldap\Changes", "cookie", "tainted bytes".to_owned()),
                (r"Core\Ldap\Filter", "toString", "tainted string".to_owned(),),
                // A value in a DN may have come from a request.
                (r"Core\Ldap\Dn", "rdnValue", "tainted string".to_owned()),
                (r"Core\Ldap\Dn", "toString", "tainted string".to_owned()),
                // The server wrote the identity it reports.
                (
                    r"Core\Ldap\Connection",
                    "whoami",
                    "tainted string".to_owned(),
                ),
                // An address, an attachment and a received message can each come
                // from outside, and a reader never removes a qualifier.
                (r"Core\Mail\Address", "address", "tainted string".to_owned()),
                (r"Core\Mail\Address", "name", "tainted string".to_owned()),
                (r"Core\Mail\Attachment", "bytes", "tainted bytes".to_owned()),
                (
                    r"Core\Mail\Attachment",
                    "name",
                    "null|tainted string".to_owned(),
                ),
                (r"Core\Mail\Attachment", "type", "tainted string".to_owned()),
                (
                    r"Core\Mail\Message",
                    "answers",
                    "null|tainted string".to_owned(),
                ),
                (
                    r"Core\Mail\Message",
                    "bounceTag",
                    "null|tainted string".to_owned(),
                ),
                (
                    r"Core\Mail\Message",
                    "header",
                    "array<tainted string>".to_owned(),
                ),
                (r"Core\Mail\Message", "html", "null|tainted string".to_owned()),
                (
                    r"Core\Mail\Message",
                    "inReplyTo",
                    "null|tainted string".to_owned(),
                ),
                (
                    r"Core\Mail\Message",
                    "messageId",
                    "null|tainted string".to_owned(),
                ),
                (r"Core\Mail\Message", "raw", "tainted bytes".to_owned()),
                (
                    r"Core\Mail\Message",
                    "references",
                    "array<tainted string>".to_owned(),
                ),
                (r"Core\Mail\Message", "subject", "tainted string".to_owned()),
                (r"Core\Mail\Message", "text", "null|tainted string".to_owned()),
                (
                    r"Core\Mail\ReportRecipient",
                    "address",
                    "tainted string".to_owned(),
                ),
                (
                    r"Core\Mail\ReportRecipient",
                    "diagnostic",
                    "null|tainted string".to_owned(),
                ),
                (
                    r"Core\Mail\ReportRecipient",
                    "status",
                    "tainted string".to_owned(),
                ),
                // The server writes its folder names.
                (
                    r"Core\Imap\Mailbox",
                    "folders",
                    "array<tainted string>".to_owned(),
                ),
                // A file server sends a file's bytes and the names in its listings.
                (
                    r"Core\FileTransfer\Connection",
                    "readBytes",
                    "tainted bytes".to_owned(),
                ),
                (r"Core\FileTransfer\Entry", "name", "tainted string".to_owned()),
                (r"Core\FileTransfer\Entry", "path", "tainted string".to_owned()),
                (
                    r"Core\FileTransfer\Entry",
                    "relativePath",
                    "tainted string".to_owned(),
                ),
                // A parsed node's text is tainted, and the answer cannot follow
                // one arm of its union parameter (`rule:core-classes/markdown-from-html`).
                (r"Core\Markdown", "fromHtml", "tainted string".to_owned()),
                (
                    r"Core\Net\Datagram\Message",
                    "payload",
                    "tainted bytes".to_owned(),
                ),
                (r"Core\Net\Stream", "read", "tainted bytes".to_owned()),
                // A child process wrote its own output.
                (
                    r"Core\Process\Handle",
                    "readStderr",
                    "null|tainted bytes".to_owned(),
                ),
                (
                    r"Core\Process\Handle",
                    "readStdout",
                    "null|tainted bytes".to_owned(),
                ),
                (r"Core\Process\Result", "stderr", "tainted bytes".to_owned()),
                (r"Core\Process\Result", "stdout", "tainted bytes".to_owned()),
                // A queued job's last error message: a server wrote part of it.
                (
                    r"Core\Queue\AttemptError",
                    "message",
                    "tainted string".to_owned(),
                ),
                // Seeded output is predictable, so a key or a token refuses it.
                (r"Core\Random\Seeded", "bytes", "tainted bytes".to_owned()),
                (r"Core\Random\Seeded", "token", "tainted string".to_owned()),
                (r"Core\Request", "body", "tainted string".to_owned()),
                (r"Core\Request", "bytes", "tainted bytes".to_owned()),
                (
                    r"Core\Request",
                    "clientIp",
                    "null|tainted string".to_owned(),
                ),
                (r"Core\Request", "cookie", "null|tainted string".to_owned(),),
                (r"Core\Request", "header", "null|tainted string".to_owned(),),
                (
                    r"Core\Request",
                    "headers",
                    "array<array<tainted string>>".to_owned(),
                ),
                (r"Core\Request", "host", "null|tainted string".to_owned(),),
                (r"Core\Request", "path", "tainted string".to_owned()),
                (
                    r"Core\Request",
                    "formField",
                    "null|tainted string".to_owned()
                ),
                (
                    r"Core\Request",
                    "formFields",
                    "array<tainted string>".to_owned(),
                ),
                (
                    r"Core\Request",
                    "queryParameter",
                    "null|tainted string".to_owned()
                ),
                (
                    r"Core\Request",
                    "queryParameters",
                    "array<tainted string>".to_owned(),
                ),
                (r"Core\Request", "queryString", "tainted string".to_owned()),
                (r"Core\Request", "scheme", "tainted string".to_owned()),
                (
                    r"Core\Request\Mount",
                    "captures",
                    "array<tainted string>".to_owned(),
                ),
                (
                    r"Core\Request\Part",
                    "contentType",
                    "tainted string".to_owned(),
                ),
                (
                    r"Core\Request\Part",
                    "filename",
                    "tainted string".to_owned(),
                ),
                (r"Core\Request\Part", "name", "tainted string".to_owned()),
                (r"Core\Request\Part", "readAll", "tainted bytes".to_owned(),),
                // The start of a part or of a body, read without consuming it.
                (r"Core\Request\Part", "peek", "tainted bytes".to_owned()),
                (
                    r"Core\Request\BodyStream",
                    "peek",
                    "tainted bytes".to_owned(),
                ),
                (
                    r"Core\Router\Match",
                    "parameter",
                    "uint|int|bool|null|decimal|Core\\Time\\Instant|tainted string|Core\\Time\\DateTime|Core\\Time\\Date|Core\\Time\\TimeOfDay|Core\\Uuid|Parses".to_owned(),
                ),
                (
                    r"Core\Router\Match",
                    "parameters",
                    "array<uint|int|bool|decimal|Core\\Time\\Instant|tainted string|Core\\Time\\DateTime|Core\\Time\\Date|Core\\Time\\TimeOfDay|Core\\Uuid|Parses>".to_owned(),
                ),
                (
                    r"Core\Signature",
                    "verify",
                    "array<tainted string>".to_owned(),
                ),
                (r"Core\SignedCookie", "open", "tainted string".to_owned()),
                (
                    r"Core\Socket\Message",
                    "bytes",
                    "null|tainted bytes".to_owned(),
                ),
                (
                    r"Core\Socket\Message",
                    "text",
                    "null|tainted string".to_owned(),
                ),
                // A stored value is whatever the program put there, from any source.
                (r"Core\Storage", "get", "null|tainted bytes".to_owned()),
                // A push subscription's endpoint is the URL a browser wrote.
                (
                    r"Core\WebPush\Subscription",
                    "endpoint",
                    "tainted string".to_owned(),
                ),
                (
                    r"Core\Xml\Node",
                    "attributes",
                    "array<tainted string>".to_owned(),
                ),
                (r"Core\Xml\Node", "name", "tainted string".to_owned()),
                (
                    r"Core\Xml\Node",
                    "namespaceUri",
                    "null|tainted string".to_owned(),
                ),
                (r"Core\Xml\Node", "source", "tainted string".to_owned()),
                (r"Core\Xml\Node", "text", "tainted string".to_owned()),
                (r"Core\Xml\Node", "textContent", "tainted string".to_owned()),
                (r"Core\Zip", "entries", "array<tainted string>".to_owned(),),
                (r"Core\Zip", "read", "tainted bytes".to_owned()),
            ]),
            "the roster of members whose *answer* is qualified `tainted` is closed — a \
             verified claim, a verified signature's payload, a decrypted payload, an \
             opened cookie, an outbound reply's body as text and as octets, the two readers of that \
             reply's header lines, the chain the peer it arrived from presented and \
             the two names written in that chain's leaf, a database row's text and \
             octets, the two environment \
             reads, the two prompts that answer what a person typed, the words the program \
             was started with, everything attached to its standard input, every read of \
             the request being answered, the three facts it arrived on, the three \
             declarations one of its uploaded parts made, the bytes of that part held \
             whole, the start of that part or of the request body read without consuming it, the two readers of the captures the matched route filled, the captures \
             of the mount serving the request, the two payloads a connection's peer \
             sent, what a socket the program opened itself read back, what one \
             datagram carried, the names and octets read out of an archive, the bytes of \
             a file a file server sent and the three names its listing gave, a stored \
             value read back, a queued job's last error message, since a server wrote \
             part of it, the two draws of a seeded generator, and \
             the strings a node of a parsed document answers with, its \
             namespace among them. \
             `content()` is not one of them and is not a gap: \
             its answer is a walk, and the `tainted bytes` is on the element `Iterable<T>` \
             yields. Where the answer is a \
             collection the \
             element type is what carries it, since `nvs_types` has no tainted array and a member \
             answering `array<mixed>` would have laundered every entry silently"
        );

        assert!(
            !launderers.contains(&(r"Core\Jwt", "verify")),
            "a JWT verification removes no qualifier from anything: the token's issuer is not \
             this application, and even a self-issued token routinely carries user input"
        );
        assert!(
            !launderers.contains(&(r"Core\Signature", "verify")),
            "a detached signature removes no qualifier either, and for a sharper reason than the \
             token above: its payload is meant to be read by whoever holds it, so the value a \
             program gets back is the value someone else put in"
        );
        assert!(
            !launderers.contains(&(r"Core\SignedCookie", "open")),
            "an opened cookie removes no qualifier: a program may seal a visitor's text, and the \
             tag proves the cookie came from this program, not that its value is safe for a sink"
        );
    }

    /// `rule:security/tainted-qualifier` asked as the **converse** of
    /// `a_verified_signature_does_not_launder_its_claims`, over the one class
    /// tree every request reads itself through. That test pins which members
    /// across the whole registry *promise* `tainted`, and a `Core\Request` row
    /// passes it by not being in the set at all. This one asks what is left
    /// over: every member of `Core\Request` and of the classes under it,
    /// partitioned by **how** its answer carries the peer's bytes, with the
    /// partition asserted rather than the marks.
    ///
    /// Three buckets carry the marked rows and the fourth is the one that
    /// does the work. A row answers qualified; or it answers a walk whose
    /// element is qualified, which is exactly the place the sibling test's own
    /// doc says it cannot see, since an `Iterable<T>`'s `T` is written in
    /// `nvs_stdlib::registry::ITERABLES` and not in the return type; or it
    /// answers a walk over another class in this same sweep, which hands the
    /// question on to that class's own rows rather than answering it. What is
    /// left is `plain`, and `plain` is what the exact-set assertion is for: a
    /// member added tomorrow that answers a bare `string` off the wire lands
    /// there and nowhere else, while a test naming the *marked* rows would
    /// never look at it.
    ///
    /// The sweep is taken by **prefix** rather than from a list of four class
    /// names, so a new class under the request — a trailer bag, a second body
    /// shape — joins it without anyone remembering to add it.
    ///
    /// **`query`, `post` and `json` are the plain rows that answer outside
    /// data with nowhere to put the mark**, and they are the hole this
    /// repository has already
    /// written down rather than an oversight: the bracket convention
    /// makes a value a `string` or a nested `array`, a decoded JSON document is
    /// that same array, `nvs_types` has no tainted array to hold either, so all
    /// three rows answer `mixed` and the mark has nowhere to sit —
    /// `nvs_stdlib::request`'s module doc owns why. They are one hole and not
    /// three: `rule:http-server/a-part-is-a-file-iff-it-carries-a-filename` gives a submitted form the parse a query string gets,
    /// so a tainted array would close all of them in the same edit. Naming them
    /// here is what makes closing it an edit to this assertion instead of a
    /// test that stays green across the fix. The other nine plain rows are not
    /// outside data at all: `method` has narrowed to a closed enum before
    /// anything can hold a payload, `isHead` is one bit derived from it,
    /// `saveTo` answers `void` because its bytes went to a file rather than to
    /// the caller, and `route` answers an instance of a class *outside* this
    /// prefix — `Core\Router\Match`, whose two capture readers are marked and
    /// are checked by the sibling test above. That last one is the third shape
    /// this sweep cannot see on its own, beside the two the buckets handle: a
    /// row handing the question to a class the prefix does not reach. `mount`
    /// is the same shape read the *inside* way: it answers
    /// `Core\Request\Mount`, which the prefix does reach, so that class's own
    /// rows are swept here — the marked `captures()` and the plain `prefix()`
    /// and `name()`, which are plain because a mount row is the operator's text,
    /// expanded against the disk at boot rather than derived from the URL
    /// (`rule:http-server/a-path-is-never-derived-from-a-url`
    /// ).
    ///
    /// **`jsonAs`, `queryAs` and `postAs` are the fourth shape, and the only
    /// rows whose type is not `Core`'s at all.** Each answers the `T` its call
    /// site wrote, so there is no return type for the mark to sit on and no row
    /// in any sweep to check: `rule:security/derived-codec-qualifiers` puts the
    /// question on that type's own declared fields, at the call site that
    /// decodes. What they hydrate is outside data like `json()`'s document, and
    /// the three are plain here for a different reason — not that the mark has
    /// nowhere to go, but that where it goes is a declaration this compiler
    /// never wrote.
    #[test]
    fn every_request_member_returning_outside_data_returns_it_tainted() {
        use nvs_stdlib::registry::iterable_element;
        use std::collections::BTreeSet;

        let mut interner = TypeInterner::new();
        let mut marked: BTreeSet<(&'static str, &'static str, String)> = BTreeSet::new();
        let mut walks_marked_elements: BTreeSet<(&'static str, &'static str, String)> =
            BTreeSet::new();
        let mut hands_on: BTreeSet<(&'static str, &'static str, String)> = BTreeSet::new();
        let mut plain: BTreeSet<(&'static str, &'static str, String)> = BTreeSet::new();
        for class in CLASSES.iter().filter(|class| {
            class.name == r"Core\Request" || class.name.starts_with(r"Core\Request\")
        }) {
            for method in class.members() {
                let sig = method_sig(method, true, &mut interner);
                let answer = interner.describe(sig.return_ty);
                if answer.contains("tainted") {
                    marked.insert((class.name, method.name, answer));
                    continue;
                }
                let element = match &method.return_ty {
                    CoreTy::Instance(name) => iterable_element(name),
                    _ => None,
                };
                if let Some(element) = element {
                    let described = {
                        let id = lower(element, &mut interner);
                        interner.describe(id)
                    };
                    if described.contains("tainted") {
                        walks_marked_elements.insert((class.name, method.name, described));
                    } else {
                        hands_on.insert((class.name, method.name, described));
                    }
                    continue;
                }
                plain.insert((class.name, method.name, answer));
            }
        }

        assert_eq!(
            plain,
            BTreeSet::from([
                (r"Core\Request", "isHead", "bool".to_owned()),
                (r"Core\Request", "method", r"Core\Http\Method".to_owned()),
                (r"Core\Request", "json", "mixed".to_owned()),
                (r"Core\Request", "jsonAs", "T".to_owned()),
                (r"Core\Request", "formFieldsAs", "T".to_owned()),
                (r"Core\Request", "queryParametersAs", "T".to_owned()),
                (
                    r"Core\Request",
                    "route",
                    r"null|Core\Router\Match".to_owned(),
                ),
                (r"Core\Request", "mount", r"Core\Request\Mount".to_owned(),),
                (r"Core\Request\Mount", "prefix", "string".to_owned()),
                (r"Core\Request\Mount", "name", "string|null".to_owned()),
                (r"Core\Request\Part", "saveTo", "void".to_owned()),
            ]),
            "the request tree's rows that answer an unqualified value are closed at eleven, and \
             ten of them have the mark somewhere other than the return type: a closed method \
             enum, the bit derived from it, the `void` of bytes that went to a file, the matched \
             route, whose own class carries the mark on the captures it hands back, the mount \
             serving the request, whose class does the same, and that class's own `prefix()` and \
             `name()` — a mount row is written by the operator and expanded against the disk at \
             boot (`rule:http-server/a-path-is-never-derived-from-a-url`), so a prefix and a name \
             are the operator's text and not the peer's — and `jsonAs`, `queryAs` and `postAs`, whose `T` \
             is a class or shape the call site wrote, so \
             `rule:security/derived-codec-qualifiers` asks for the mark on that type's \
             own declared fields. `json` is the tenth: its `mixed` carries no mark, and text taken \
             out of it is `tainted` by `rule:security/taint-propagation`, so a member added here \
             answering a bare `string` off the wire joins this set and is the thing it exists to \
             catch"
        );
        assert_eq!(
            walks_marked_elements,
            BTreeSet::from([
                (r"Core\Request", "bodyStream", "tainted bytes".to_owned()),
                (r"Core\Request\Part", "content", "tainted bytes".to_owned()),
            ]),
            "the two members whose mark is on what a `foreach` binds rather than on the return \
             type — the second place a qualifier can live, which the roster over return types \
             alone cannot see"
        );
        assert_eq!(
            hands_on,
            BTreeSet::from([(r"Core\Request", "files", r"Core\Request\Part".to_owned())]),
            "`files()` answers neither bytes nor a marked element: it walks a class this same \
             sweep covers, so `rule:http-server/an-upload-is-received-only-through-files`'s one way in is checked by the `Core\\Request\\Part` \
             rows above rather than by its own return type"
        );
        assert!(
            marked.len() >= 9,
            "the marked rows are the sibling test's closed set and are only counted here, to \
             keep this partition total: {marked:?}"
        );
    }

    /// `rule:security/outbound-url-is-a-sink`, asked as a **closed set** rather than of one row: across
    /// the whole registry, the only parameter that admits a `tainted` URL is
    /// the launderer's.
    ///
    /// The rule makes the URL parameter of every outbound member a sink, so a
    /// `tainted` operand is a diagnostic there exactly as at `Core\Db`'s query
    /// text. Asserted over every `$url` in `CLASSES` because that is the shape
    /// the rule actually has: a *second* member accepting an outbound URL is
    /// the thing this exists to catch, and it is invisible from any one row.
    /// A client member added tomorrow with `CoreTy::Text(Qual::Contagious)` at
    /// its URL — the spelling that reads most natural, since the URL is what
    /// the request is made of — fails here rather than at a review.
    ///
    /// The `names` column is what identifies the parameter, and `rule:core-api/shape-rules` R2
    /// makes that the registry's own signature column rather than a convention
    /// this test invented.
    #[test]
    fn an_outbound_url_parameter_refuses_a_tainted_operand() {
        use std::collections::BTreeSet;

        let mut interner = TypeInterner::new();
        let mut admitting: BTreeSet<(&'static str, &'static str)> = BTreeSet::new();
        let mut seen: BTreeSet<(&'static str, &'static str)> = BTreeSet::new();
        for class in CLASSES {
            for method in class.members() {
                let Some(at) = method.names.iter().position(|name| *name == "url") else {
                    continue;
                };
                seen.insert((class.name, method.name));
                let sig = method_sig(method, true, &mut interner);
                if crate::expr::quals::admits_tainted_argument(
                    sig.qual_at(at),
                    sig.return_ty,
                    &mut interner,
                ) {
                    admitting.insert((class.name, method.name));
                }
            }
        }

        assert!(
            seen.contains(&(r"Core\Http", "allowUrl")),
            "the roster is read off the `names` column, so a member spelling its URL parameter \
             something else would empty this test rather than fail it"
        );
        assert_eq!(
            admitting,
            BTreeSet::from([(r"Core\Http", "allowUrl")]),
            "an outbound URL is a sink (`rule:security/outbound-url-is-a-sink`) and \
             `Core\\Http::allowUrl` is the one door through it \
             (`rule:http-server/allow-url-pins-the-address`) — a second member admitting a \
             tainted URL is a second door, and the policy is only worth what the narrowest of \
             them enforces"
        );
    }

    /// `rule:http-server/allow-url-pins-the-address`'s load-bearing half: the launderer's answer is a **value**,
    /// not a laundered `string`.
    ///
    /// A `Qual::Launder` that returned `CoreTy::Str` would satisfy `rule:security/launderers-are-sink-named`
    /// completely and still be wrong here, because what it hands back is as
    /// resolvable as what went in — the check happens at one moment and the
    /// connection at another, and a second DNS answer in between is the
    /// rebinding attack. So the two halves are asserted together: the
    /// qualifier comes off, *and* what comes back is `Core\Http\Target`.
    ///
    /// The target's own emptiness is the third half. It has no members at all,
    /// so a program cannot read the approved address back out and rebuild a
    /// request around a different one; `nvs_stdlib::http`'s module doc is the
    /// home of why that is deliberate rather than unfinished.
    #[test]
    fn allow_url_pins_what_it_launders() {
        let mut interner = TypeInterner::new();
        let mut table = SignatureTable::new();
        seed(&mut table, &mut interner);

        let (owner, sig) = resolve_method(
            &QName::parse(r"Core\Http"),
            "allowUrl",
            &table,
            &ClassGraph::default(),
        )
        .expect("Core\\Http::allowUrl is registered");
        assert_eq!(owner.to_string(), r"Core\Http");
        assert_eq!(sig.params.len(), 1);

        assert_eq!(
            sig.qual_at(0),
            Some(Qual::Launder),
            "`rule:security/launderers-are-sink-named`'s narrow, sink-named launderer — this one for the outbound sink"
        );
        assert!(
            crate::expr::quals::admits_tainted_argument(
                sig.qual_at(0),
                sig.return_ty,
                &mut interner
            ),
            "and it is the one outbound parameter that takes a tainted operand, since a URL that \
             needed no laundering would not be at this door"
        );

        let answer = interner.describe(sig.return_ty);
        assert_eq!(
            answer, r"Core\Http\Target",
            "the answer pins: it carries every address that was approved, so the connection is made \
             across that set and no second resolution can answer differently"
        );
        assert!(
            !answer.contains("string"),
            "a `string` answer would have removed the qualifier and left the rebinding gap open, \
             which is the failure `rule:http-server/allow-url-pins-the-address` exists to close"
        );

        let target = CLASSES
            .iter()
            .find(|class| class.name == r"Core\Http\Target")
            .expect("the launderer's answer is a registered class");
        assert!(
            target.members().next().is_none(),
            "and it exposes nothing: a member answering the pinned set would let a program \
             rebuild the request around an address nothing approved"
        );
        assert_eq!(target.slots, &["url", "addresses"]);
    }

    /// `rule:http-server/no-spelling-for-an-unbounded-wait`, asked of the lowered signature rather than of the row:
    /// **no member of `Core\Http\Client` can be told to wait forever.**
    ///
    /// The guarantee comes from the absence of a spelling, so what this asserts
    /// is that nothing has grown one. Every time bound lowers to exactly
    /// `Core\Time\Duration` — a `?Duration` would describe as
    /// `null|Core\Time\Duration` and fail here, and it is the one edit that
    /// would make `{ deadline: null }` compile — and every bound is left out by
    /// omitting it, which the rule makes inherit `[http.client]`'s own figure rather
    /// than remove the bound. A default of `0` or `-1` would be the unbounded
    /// spelling arriving as a *default*, which no call site would show.
    ///
    /// Asked over every member and every option rather than of `deadline`
    /// alone, because the rule is about the class: a sixth row added tomorrow
    /// with a bound of its own is exactly what this exists to catch, and it is
    /// invisible from any one row.
    #[test]
    fn no_client_member_accepts_an_unbounded_timeout() {
        use nvs_stdlib::registry::Const;

        const BOUNDS: &[&str] = &["deadline", "connectTimeout", "retryBackoff"];

        let mut interner = TypeInterner::new();
        let client = CLASSES
            .iter()
            .find(|class| class.name == r"Core\Http\Client")
            .expect("the client is a registered class");
        assert!(
            client.members().next().is_some(),
            "a class with no members would pass every assertion below vacuously"
        );

        let mut seen: Vec<&'static str> = Vec::new();
        for method in client.members() {
            let Some(CoreTy::Options(options)) = method.params.last() else {
                panic!("{}::{} has no options bag", client.name, method.name);
            };
            for option in *options {
                assert!(
                    !matches!(option.ty, CoreTy::Nullable(_)),
                    "{}::{}'s `{}` is nullable, and `null` at a bound is the unbounded wait \
                     `rule:http-server/no-spelling-for-an-unbounded-wait` has no spelling for",
                    client.name,
                    method.name,
                    option.name
                );
                if !BOUNDS.contains(&option.name) {
                    continue;
                }
                seen.push(option.name);
                let bound = lower(&option.ty, &mut interner);
                assert_eq!(
                    interner.describe(bound),
                    r"Core\Time\Duration",
                    "{}::{}'s `{}` is not a plain `Duration`",
                    client.name,
                    method.name,
                    option.name
                );
                assert!(
                    matches!(option.default, Const::Null),
                    "{}::{}'s `{}` defaults to something other than *not given*, so a call \
                     that omits it would carry a bound this test cannot see",
                    client.name,
                    method.name,
                    option.name
                );
            }
        }

        seen.sort_unstable();
        seen.dedup();
        assert_eq!(
            seen,
            {
                let mut want = BOUNDS.to_vec();
                want.sort_unstable();
                want
            },
            "every bound the unbounded-wait rule names is one this test read; a renamed one \
             would empty the check rather than fail it"
        );
    }

    /// `rule:core-classes/process-run`, asked of the resolved signature the way a call site asks
    /// it: **neither half** of what `Core\Process::run` is handed can carry a
    /// tainted value into the child, and the two halves are refused by
    /// different mechanisms. `$path` is a [`Qual::Sink`], so a
    /// `tainted string` is refused at the parameter. `$argv`'s elements carry
    /// no mark of their own and need none — [`qual_of`] reads no nested
    /// classification — because `array<tainted string>` is simply a different
    /// type from the `array<string>` the row declares, which the ordinary
    /// argument check refuses without a qualifier rule at all.
    ///
    /// The second half is the one worth a test: a reader who knows only that
    /// the elements are unclassified would conclude the argv is the hole, and
    /// what closes it is the interner rather than [`Qual`].
    #[test]
    fn a_tainted_path_or_argv_element_is_a_compile_time_diagnostic() {
        let mut interner = TypeInterner::new();
        let mut table = SignatureTable::new();
        seed(&mut table, &mut interner);

        let (owner, sig) = resolve_method(
            &QName::parse(r"Core\Process"),
            "run",
            &table,
            &ClassGraph::default(),
        )
        .expect("Core\\Process::run is registered");
        assert_eq!(owner.to_string(), r"Core\Process");
        // The path, the argv, and the options bag `rule:core-classes/process-options` adds.
        assert_eq!(sig.params.len(), 3);

        assert_eq!(
            sig.qual_at(0),
            Some(Qual::Sink),
            "a program's name is an instruction, so the path is a sink — `rule:core-classes/process-run`"
        );
        assert!(
            !crate::expr::quals::admits_tainted_argument(
                sig.qual_at(0),
                sig.return_ty,
                &mut interner
            ),
            "and a sink admits no tainted argument, which is the diagnostic"
        );

        assert_eq!(
            interner.describe(sig.params[1]),
            "array<string>",
            "the argv is an array of plain strings"
        );
        assert_eq!(
            sig.qual_at(1),
            None,
            "an argv's element is not contagious, so the array parameter carries no mark"
        );
        let tainted = interner.tainted_string();
        let tainted_argv = interner.array(tainted);
        assert_ne!(
            sig.params[1], tainted_argv,
            "`array<tainted string>` is not the declared `array<string>`, so an argv built out of \
             request data is refused by the argument check rather than by a qualifier rule"
        );
    }

    /// `rule:security/metric-label-refuses-tainted`, asked of the resolved
    /// signature the way a call site asks it — and refused by the same two
    /// mechanisms `Core\Process::run`'s two halves are. `$name` is a
    /// [`Qual::Sink`], so a `tainted string` is refused at the parameter. A
    /// label **value** carries no mark of its own once the bag is lowered,
    /// because [`qual_of`] reads no nested classification: what refuses it is
    /// that `array<tainted string>` is a different type from the
    /// `array<string>` the option declares, which the ordinary argument check
    /// makes without a qualifier rule at all.
    ///
    /// Asked of all three verbs, because unbounded cardinality is a property of
    /// the series rather than of the verb that wrote it: a bag that lost the
    /// declaration on one member would leave one spelling of the same mistake
    /// compiling while the other two still refused it.
    #[test]
    fn a_tainted_metrics_label_value_is_a_compile_time_diagnostic() {
        let mut interner = TypeInterner::new();
        let mut table = SignatureTable::new();
        seed(&mut table, &mut interner);

        for (member, bag) in [
            ("increment", "{ by?: uint, labels?: array<string> }"),
            ("observe", "{ labels?: array<string> }"),
            ("setGauge", "{ labels?: array<string> }"),
        ] {
            let (owner, sig) = resolve_method(
                &QName::parse(r"Core\Metrics"),
                member,
                &table,
                &ClassGraph::default(),
            )
            .expect("every Core\\Metrics verb is registered");
            assert_eq!(owner.to_string(), r"Core\Metrics");

            assert_eq!(
                sig.qual_at(0),
                Some(Qual::Sink),
                "{member}'s series name is a name and not text a request wrote, so it is a sink"
            );
            assert!(
                !crate::expr::quals::admits_tainted_argument(
                    sig.qual_at(0),
                    sig.return_ty,
                    &mut interner
                ),
                "and a sink admits no tainted argument, which is the diagnostic"
            );

            let options = *sig
                .params
                .last()
                .expect("every verb carries its labels bag");
            assert_eq!(
                interner.describe(options),
                bag,
                "{member}'s bag declares its label values plain"
            );
        }

        // The half that closes the label value, and the one worth asserting: a
        // reader who knows only that the values are unclassified would conclude
        // the bag is the hole, and what closes it is the interner.
        let tainted = interner.tainted_string();
        let tainted_labels = interner.array(tainted);
        assert_ne!(
            interner.describe(tainted_labels),
            "array<string>",
            "`array<tainted string>` is not the declared `array<string>`, so a user id or an \
             error message in a label is refused by the argument check"
        );
    }

    /// `rule:security/process-exec-capability`, held at the row rather than at the door: starting a
    /// program is a capability, it is the one `nvs.toml` spells `process.exec`,
    /// a host that configured nothing has granted it to nobody, and a request
    /// cannot widen it because no `capabilities` key is on
    /// [`nvs_config::settable::SETTABLE`].
    ///
    /// Enforcement is `nvs_runtime::capability::require`, inside the door — the
    /// table this reads is audit data and grants nothing, which
    /// `nvs_stdlib::registry::CAPABILITIES`' own docs state. What is asserted
    /// here is that the member is *on* it under the right capability, since a
    /// member reaching the operating system with no row is the shape that would
    /// go unreported.
    #[test]
    fn process_exec_is_deny_by_default() {
        let (_, _, cap) = *nvs_stdlib::registry::CAPABILITIES
            .iter()
            .find(|(class, member, _)| *class == r"Core\Process" && *member == "run")
            .expect("Core\\Process::run starts a program, so it carries a capability row");
        // `Some`, not just any row: `rule:testing/capability-completeness-test`'s
        // table now also carries `None` for a
        // member of a door-bearing class that reaches nothing, so "is on the
        // table" stopped being the same claim as "is declared as an effect".
        let cap = cap.expect("starting a program is an effect, so its row names a capability");
        assert_eq!(cap, nvs_config::Cap::ProcessExec);
        assert_eq!(
            nvs_config::Cap::parse("process.exec"),
            Some(nvs_config::Cap::ProcessExec),
            "and that is the spelling an operator writes in `nvs.toml`"
        );
        assert!(
            cap.grant(&nvs_config::tree::Capabilities::default())
                .is_none(),
            "a host that configured no capabilities has granted this one to nobody: deny by \
             default is the absence of a setting, not a setting that says no"
        );

        assert!(
            nvs_config::DIRECTIVES
                .iter()
                .any(|directive| directive.key == "capabilities"),
            "the capability block is a directive, so a reload knows what it takes"
        );
        assert_eq!(
            nvs_config::settable::how("capabilities.process.exec"),
            None,
            "and a request cannot change the grant it was started under"
        );
    }

    /// The same classification, read the way a call site reads it: through the
    /// seeded table and [`MethodSig::qual_at`], which is the only accessor a
    /// consumer may use.
    #[test]
    fn a_resolved_member_answers_its_parameters_classification() {
        let mut interner = TypeInterner::new();
        let mut table = SignatureTable::new();
        seed(&mut table, &mut interner);

        let (_, sig) = resolve_method(
            &QName::parse(r"Core\Str"),
            "join",
            &table,
            &ClassGraph::default(),
        )
        .expect("Core\\Str::join is registered");
        assert_eq!(
            sig.qual_at(0),
            Some(Qual::Contagious),
            "every part's bytes are in the answer, so the array's contagious element is the \
             parameter's mark"
        );
        assert_eq!(
            sig.qual_at(1),
            Some(Qual::Contagious),
            "the separator decides which bytes come back, so it is contagious"
        );
    }

    /// The three `Core` collections are the only `Core` classes that say anything
    /// about a hierarchy, and what they say is exactly what a `foreach` asks.
    /// A map yields its **keys**, so the element comes back as `K` and stays a
    /// variable until a receiver fixes it — `crate::expr::iteration` is what
    /// substitutes the subject's own arguments in.
    #[test]
    fn a_collection_implements_iterable_at_its_own_element() {
        let mut interner = TypeInterner::new();
        let mut table = SignatureTable::new();
        seed(&mut table, &mut interner);
        let graph = ClassGraph::default();

        let (interface, element) = crate::signatures::resolve_iteration_element(
            &QName::parse(r"Core\ObjectMap"),
            &table,
            &graph,
        )
        .expect("a map is iterable");
        assert_eq!(interface.to_string(), ITERABLE);
        assert_eq!(element, interner.type_var("K"));

        // `rule:iteration/keyed-interfaces`: the map reaches the keyed pair too.
        let (interface, key, value) = crate::signatures::resolve_keyed_iteration(
            &QName::parse(r"Core\ObjectMap"),
            &table,
            &graph,
        )
        .expect("a map is keyed");
        assert_eq!(interface.to_string(), KEYED_ITERABLE);
        assert_eq!(key, interner.type_var("K"));
        assert_eq!(value, interner.type_var("V"));

        let (_, element) = crate::signatures::resolve_iteration_element(
            &QName::parse(r"Core\Heap"),
            &table,
            &graph,
        )
        .expect("a heap is iterable");
        assert_eq!(element, interner.type_var("T"));

        assert!(
            crate::signatures::resolve_iteration_element(
                &QName::parse(r"Core\Arr"),
                &table,
                &graph
            )
            .is_none(),
            "a namespace class is not a `foreach` subject"
        );
    }

    /// `rule:expressions/try-parse`'s pair seeded as `Parses`, on the terms
    /// `Comparable` set: a `Core` class writes no `implements` clause, so
    /// `nvs_stdlib::registry::implements_parses` reads the rows and the edge is
    /// written here. What a binding site asks for is this edge and nothing
    /// else, so a class the predicate stops answering for stops being nameable
    /// there — which is why both halves are asserted.
    #[test]
    fn a_core_class_carrying_the_whole_parse_pair_implements_parses() {
        let mut interner = TypeInterner::new();
        let mut table = SignatureTable::new();
        seed(&mut table, &mut interner);
        let graph = ClassGraph::default();

        assert_eq!(
            crate::signatures::resolve_interface_args(
                &QName::parse(r"Core\Uuid"),
                &QName::parse(PARSES),
                &table,
                &graph
            ),
            Some(Vec::new()),
            "`Core\\Uuid` carries the pair, and `Parses` takes no type parameters"
        );
        assert!(
            crate::signatures::resolve_interface_args(
                &QName::parse(r"Core\Uri"),
                &QName::parse(PARSES),
                &table,
                &graph
            )
            .is_none(),
            "`Core\\Uri` carries a `parse`/`tryParse` pair that refuses a `tainted` argument, so \
             it is not an implementor — `nvs_stdlib::registry::implements_parses` owns why"
        );
    }

    /// [`CoreTy::Iterated`] is exactly `rule:iteration/foreach-subjects`'s three shapes, and the
    /// union it interns to is the one a program could have written out by
    /// hand — the property that keeps `Core\Arr::from($x)` accepting the same
    /// `$x` a `foreach` over it would.
    #[test]
    fn an_iterated_parameter_is_the_three_shapes_foreach_accepts() {
        let mut interner = TypeInterner::new();
        let lowered = lower(&CoreTy::Iterated(&CoreTy::Int), &mut interner);

        let int = interner.int();
        let array = interner.array(int);
        let iterable = interner.generic_class(QName::parse(ITERABLE), vec![int]);
        let iterator = interner.generic_class(QName::parse(ITERATOR), vec![int]);
        let expected = interner.make_union([array, iterable, iterator]);
        assert_eq!(lowered, expected);
    }

    /// The two variable kinds part company here and nowhere else: both lower
    /// to the same `Ty::TypeVar`, and only a `CoreTy::Written` one reaches
    /// `RareSig::type_params`, which is what `crate::expr` reads to decide
    /// whether a call site may write `<...>` at all.
    #[test]
    fn only_a_written_variable_becomes_a_call_site_type_parameter() {
        let mut interner = TypeInterner::new();
        let mut table = SignatureTable::new();
        seed(&mut table, &mut interner);

        let (_, sig) = resolve_method(
            &QName::parse(r"Core\Arr"),
            "count",
            &table,
            &ClassGraph::default(),
        )
        .expect("count is registered");
        assert!(sig.is_generic(&interner), "`count` mentions `T`");
        assert!(
            sig.rare().type_params.is_empty(),
            "but infers it from the subject"
        );

        let written = lower(&CoreTy::Written("T"), &mut interner);
        let inferred = lower(&CoreTy::Var("T"), &mut interner);
        assert_eq!(written, inferred);
    }

    /// The bag's two halves, both derived from one registry row: the
    /// parameter's type carries the option names and types, and its
    /// [`MethodSig::defaults`] entry carries each option's default. Nothing in
    /// `nvs_stdlib::registry` states either twice, so this is the one place
    /// they could disagree.
    #[test]
    fn an_options_bag_lowers_to_one_parameter_and_one_synthesized_default() {
        let mut interner = TypeInterner::new();
        let mut table = SignatureTable::new();
        seed(&mut table, &mut interner);

        let (_, sig) = resolve_method(
            &QName::parse(r"Core\Arr"),
            "range",
            &table,
            &ClassGraph::default(),
        )
        .expect("Core\\Arr::range is registered");
        assert_eq!(sig.params.len(), 3);
        assert_eq!(interner.describe(sig.params[2]), "{ step?: int }");
        // The bag is optional by construction: two arguments are required, so
        // `Core\Arr::range(1, 10)` is a legal call with no registry row saying
        // the bag has a default.
        assert_eq!(sig.required(), 2);
        assert_eq!(
            sig.defaults[2],
            Some(ConstArg::Options(vec![(
                "step".to_owned(),
                ConstArg::Int(1)
            )]))
        );
    }

    /// `Core\Task::map`'s callback is a written signature like every other
    /// one, so what the member hands it — the value and the key — reads back
    /// off the seeded row rather than out of a variable name beside an opaque
    /// `callable`. The key is the type variable `CoreTy::Key` lowers to, so a
    /// call whose array came from outside hands the callback a `tainted string`.
    #[test]
    fn a_callback_parameter_lowers_to_the_signature_the_row_writes() {
        let mut interner = TypeInterner::new();
        let mut table = SignatureTable::new();
        seed(&mut table, &mut interner);

        let (_, sig) = resolve_method(
            &QName::parse(r"Core\Task"),
            "map",
            &table,
            &ClassGraph::default(),
        )
        .expect("Core\\Task::map is registered");
        assert_eq!(sig.params.len(), 3);
        assert_eq!(interner.describe(sig.params[0]), "array<T>");
        assert_eq!(
            interner.describe(sig.params[1]),
            "callable(T, #key): U",
            "`rule:types/callable-signature`: the row says what the callback \
             receives, so the checker can place a literal against it. The key \
             is the key variable, which each call binds to `string` or `tainted string`"
        );
        assert_eq!(interner.describe(sig.return_ty), "array<U>");
        // Distinct from a bare `callable` all the same: that one is the top of
        // the lattice and constrains nothing.
        let plain = interner.callable();
        assert_ne!(sig.params[1], plain);
    }

    /// A written callback signature lowers to the interned type it spells, at
    /// the member's own variables — and substitutes field-wise rather than
    /// collapsing, which is the whole of what
    /// `rule:types/anonymous-function-parameter-inference` needs from a `Core` row: the
    /// expected type an unannotated `fn` parameter reads is this one with the
    /// call's bindings already applied.
    #[test]
    fn a_written_callback_signature_lowers_to_the_signature_it_spells() {
        const SIG: CoreTy =
            CoreTy::CallableSig(&[CoreTy::Var("T"), CoreTy::Str], &CoreTy::Var("U"));

        let mut interner = TypeInterner::new();
        let lowered = lower(&SIG, &mut interner);
        assert_eq!(interner.describe(lowered), "callable(T, string): U");

        // The id a source-written signature interns to, not a registry-only
        // shape beside it — the same property `?T` has above.
        let var_t = interner.type_var("T");
        let string = interner.string();
        let var_u = interner.type_var("U");
        let written = interner.callable_sig(vec![var_t, string], var_u);
        assert_eq!(lowered, written);

        // `T` becomes what the call bound it to and the unbound `U` becomes
        // `mixed`, exactly as they would anywhere else in the signature.
        let user = interner.class(QName::parse(r"App\User"));
        let mut bindings = crate::generics::Bindings::default();
        bindings.insert("T".into(), user);
        let substituted = crate::generics::substitute(lowered, &bindings, &mut interner);
        let mixed = interner.mixed();
        let expected = interner.callable_sig(vec![user, string], mixed);
        assert_eq!(substituted, expected);
    }

    /// `CoreTy::Nullable` is `null|T` and *is* the union the checker already
    /// had — the one property the whole `?T` half of `rule:expressions/nullable-conversion` rests on, since
    /// a registry row's `?string` and a source-written `?string` have to be
    /// one interned id for `??` and assignability to meet a single shape.
    /// `Core\Arr::firstKey` returns `?` of the key variable, which each call
    /// binds to `string` or `tainted string`. The `null|T` union is the same
    /// one either way.
    #[test]
    fn a_nullable_return_is_the_same_union_a_source_written_one_interns_to() {
        let mut interner = TypeInterner::new();
        let mut table = SignatureTable::new();
        seed(&mut table, &mut interner);

        let (_, sig) = resolve_method(
            &QName::parse(r"Core\Arr"),
            "firstKey",
            &table,
            &ClassGraph::default(),
        )
        .expect("Core\\Arr::firstKey is registered");
        let null = interner.null();
        let key = interner.type_var(nvs_stdlib::registry::KEY_VAR);
        let expected = interner.make_union([null, key]);
        assert_eq!(sig.return_ty, expected);
        assert_eq!(interner.describe(sig.return_ty), "null|#key");
    }

    /// `CoreTy::SingleValueInt` inside an option's union interns to exactly the
    /// two single-value types a source-written `4|6` would — which is what makes
    /// `Core\Validate::isIp($s, { version: 5 })` an `E0401` naming `4|6` rather
    /// than an `int` argument the member has to re-check at run time.
    ///
    /// The union is built here rather than compared against a `describe`
    /// string on purpose: a union orders its members by type id, so seeding a
    /// member anywhere could otherwise flip `4|6` to `6|4`.
    #[test]
    fn a_value_set_option_interns_to_its_two_single_value_types() {
        let mut interner = TypeInterner::new();
        let mut table = SignatureTable::new();
        seed(&mut table, &mut interner);

        let (_, sig) = resolve_method(
            &QName::parse(r"Core\Validate"),
            "isIp",
            &table,
            &ClassGraph::default(),
        )
        .expect("Core\\Validate::isIp is registered");

        let four = interner.single_value_int(4);
        let six = interner.single_value_int(6);
        let version = interner.make_union([four, six]);
        let expected = interner.options(vec![(
            "version".to_owned(),
            version,
            None,
            nvs_stdlib::registry::ParamText::Plain,
        )]);
        assert_eq!(sig.params[1], expected);
        // A literal is its own type, not the `int` it erases to — the whole
        // point of `rule:types/single-value-types` at this position.
        let int = interner.int();
        assert_ne!(version, int);
    }

    /// A nullable *element* type substitutes like any other: `first`'s `?T`
    /// carries the variable, so a call over `array<int>` answers `null|int`
    /// rather than the `mixed` an unbound variable would give.
    #[test]
    fn a_nullable_return_carrying_a_variable_still_substitutes() {
        let mut interner = TypeInterner::new();
        let mut table = SignatureTable::new();
        seed(&mut table, &mut interner);

        let (_, sig) = resolve_method(
            &QName::parse(r"Core\Arr"),
            "first",
            &table,
            &ClassGraph::default(),
        )
        .expect("Core\\Arr::first is registered");
        // Compared as an interned union rather than as its rendering: a union's
        // members are ordered by type id, so which of the two `describe` writes
        // first is decided by the order the whole registry happened to be
        // seeded in, and a member added to any other class can flip it.
        let null = interner.null();
        let var = interner.type_var("T");
        assert_eq!(sig.return_ty, interner.make_union([null, var]));
    }

    #[test]
    fn an_unregistered_member_resolves_to_nothing() {
        let mut interner = TypeInterner::new();
        let mut table = SignatureTable::new();
        seed(&mut table, &mut interner);
        assert!(
            resolve_method(
                &QName::parse(r"Core\Arr"),
                "nope",
                &table,
                &ClassGraph::default()
            )
            .is_none()
        );
    }

    #[test]
    fn a_registered_member_names_the_symbol_its_implementation_lives_at() {
        assert_eq!(
            symbol_of(&QName::parse(r"Core\Arr"), "count"),
            Some("nvs_core_arr_count")
        );
        assert_eq!(symbol_of(&QName::parse(r"Core\Arr"), "nope"), None);
        assert_eq!(symbol_of(&QName::parse("Animal"), "count"), None);
    }

    /// `Core\Csv::rows`' cells follow its source's taint.
    mod csv {
        use super::*;
        use crate::expr::args::carries_contagion;
        use crate::expr::quals::{admits_tainted_argument_at, contagious_result};
        use crate::expr_table::ArgSlot;

        /// A source of request bytes gives `Rows<tainted string>`, whose
        /// records are `array<tainted string>`, and a file gives plain cells.
        // covers: Core\Csv::rows
        #[test]
        fn csv_rows_from_tainted_chunks_gives_tainted_cells() {
            let mut interner = TypeInterner::new();
            let rows = CLASSES
                .iter()
                .find(|class| class.name == r"Core\Csv")
                .and_then(|class| class.members().find(|method| method.name == "rows"))
                .expect("`Core\\Csv::rows` is registered");
            let sig = method_sig(rows, true, &mut interner);
            assert_eq!(interner.describe(sig.return_ty), r"Core\Csv\Rows<string>");
            assert!(
                admits_tainted_argument_at(&sig, 0, &mut interner),
                "the source admits tainted bytes, since the cells can carry them"
            );

            let tainted = interner.tainted_bytes();
            let walk = interner.generic_class(QName::parse(ITERABLE), vec![tainted]);
            let chunks = interner.array(tainted);
            let part = interner.class(QName::parse(r"Core\Request\Part"));
            let body = interner.class(QName::parse(r"Core\Request\BodyStream"));
            for source in [walk, chunks, part, body, tainted] {
                assert!(
                    carries_contagion(&sig, &[ArgSlot::Param(0)], &[source], &interner),
                    "{} carries taint into the rows",
                    interner.describe(source)
                );
            }
            let file = interner.class(QName::parse(r"Core\IO\File"));
            assert!(
                !carries_contagion(&sig, &[ArgSlot::Param(0)], &[file], &interner),
                "a file carries no taint"
            );

            let result = contagious_result(Some(&sig), sig.return_ty, &mut interner);
            assert_eq!(interner.describe(result), r"Core\Csv\Rows<tainted string>");
            let Ty::Class(qname, args) = interner.get(result).clone() else {
                panic!("the rows are a class instance");
            };
            let element = lower(
                nvs_stdlib::registry::iterable_element(r"Core\Csv\Rows")
                    .expect("the rows are iterable"),
                &mut interner,
            );
            let record = crate::generics::with_class_args(&qname, &args, element, &mut interner);
            assert_eq!(interner.describe(record), "array<tainted string>");
        }
    }
}
