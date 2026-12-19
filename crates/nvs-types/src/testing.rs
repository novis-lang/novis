//! `rule:testing/test-attribute`'s `#[Test]` attribute: what its payload may hold.
//!
//! `rule:testing/bench-counters`' `#[Bench]` is collected here too, as a [`TestCase`] with
//! [`TestCase::bench`] set: a bench has a test's shape, fixtures, hooks and inheritance, and
//! differs only in its options ([`BENCH_OPTIONS`]) and in which run calls it.
//!
//! `#[Test]` is one of [`crate::derive::ATTRIBUTES`]' compiler-recognized
//! names, which is what makes it matched **nominally** rather than by the
//! shape it satisfies — so it names no `type` alias for
//! [`crate::attributes`]'s `rule:attributes/attach-sites-and-forms` to check
//! the literal against, and the payload is checked here instead. A test is
//! marked by an attribute the compiler acts on, not by a spelling convention,
//! which is the position `rule:core-api/identifier-casing` takes everywhere
//! else.
//!
//! # The option roster is the shape
//!
//! `rule:testing/test-attribute` writes the payload as `{skip?: string, at?: string, seed?: int,
//! db?: string, server?: bool, retries?: int, because?: string, timeout?: string,
//! tags?: array<string>}` — **every**
//! field optional. That cannot be a [`crate::ty::Ty::Shape`] target: `rule:types/shape-type`'s width subtyping requires every field the target names to be present
//! in the literal, so a shape of nine fields would refuse the bare `#[Test]`
//! that rule's own example writes. It is `rule:core-api/shape-rules` R2's options-bag rule
//! instead, which is the one this shape actually wants: a field the roster
//! does not name is refused (`E_UNKNOWN_OPTION`), a field it does name is
//! checked against that option's own type, one written twice is refused, and
//! an absent field is simply absent. [`OPTIONS`] is that roster's one home,
//! names and types together, so the help text and the check cannot disagree
//! about what an option is.
//!
//! The one rule that roster *cannot* state is a dependency between two of its
//! fields, every field being admitted on its own and all of them optional:
//! `rule:testing/runner-is-strict`'s `retries:` charges a written `because:`, and
//! [`check_retries_state_a_reason`] is where that is refused
//! ([`code::E_TEST_RETRIES_WITHOUT_REASON`]), once the payload has been
//! walked rather than at either field.
//!
//! Two of `rule:testing/test-attribute`'s compile errors fall out of the types rather than needing a
//! rule of their own: `#[Test(skip: true)]` is a `bool` where `skip` declares
//! a `string`, which is `rule:testing/runner-is-strict`'s "a skip states a reason" said by the type, and
//! a misspelled option is the unknown-option refusal rather than an option
//! silently doing nothing.
//!
//! # The shape a test method must have
//!
//! The other four of `rule:testing/test-attribute`'s six compile errors are about the *declaration*
//! rather than the payload, and all four are decided in [`check_class_tests`]
//! because that walk is already holding each member's [`MethodMember`]: a
//! `#[Test]` that is `static`, that is not `public`, that returns anything
//! but `void`, or that has no body. [`check_method_shape`] is their one home,
//! and they share one code ([`code::E_TEST_METHOD_SHAPE`]) because they are
//! one question asked once — the runner constructs the class and calls the
//! member with no arguments and no result, so a `static` member has no
//! receiver for `rule:testing/fixtures` and `rule:testing/data-rows`'s `#[Fixture]` to be installed on, a non-`public` one
//! cannot be called from outside its class at all, a returned value has
//! nowhere to go, and an `abstract` one has no code to call. The fifth, two
//! `#[Test]` methods sharing one name, is `E_DUPLICATE_DECLARATION` — the same
//! code the option written twice already draws, one mistake drawing one code
//! — and the sixth is the roster's own type check above.
//!
//! Each is read off the **resolved** [`crate::signatures::MethodSig`] rather
//! than off the modifier list a second time, so an omitted visibility keyword
//! reads as `public` here exactly as it does everywhere else and is left to
//! the `E_MISSING_VISIBILITY` `nvs_syntax::casing` already reports, rather
//! than being named twice under two codes. `rule:testing/test-attribute`'s remaining bullet — a
//! parameter no `#[Fixture]` supplies and no data row fills — is
//! [`resolve_injections`] below, which is the one pass holding both rosters.
//! Two parameter *shapes* are refused by these codes rather than by that one,
//! because no roster would make either injectable:
//! [`reject_uninjectable_parameters`] owns which and why.
//!
//! # `rule:testing/fixtures`'s `#[Fixture]` roster is the second table, keyed by type
//!
//! A fixture is built **once, in the parent isolate**, and injected into each
//! test that declares a parameter of its type, so what a roster of them has to
//! record is the *type* each one supplies — [`Fixture`] is one row, and
//! [`check_fixture_shape`] is where the declaration is held to being able to
//! supply one at all. Its three refusals are [`code::E_FIXTURE_METHOD_SHAPE`]
//! and are the inverse of [`check_method_shape`]'s: a fixture that is not
//! `static` has no instance to be built against, since `rule:testing/runner-is-strict` gives each test
//! its own and that is the opposite of once; a non-`public` one cannot be
//! called from outside its class; and one returning `void` supplies nothing.
//! The fourth is a member carrying **both** markers, which is one method
//! claiming to be two things whose shapes contradict.
//!
//! `#[Fixture]` is matched nominally exactly as `#[Test]` is
//! ([`crate::derive::FIXTURE`]), and carries no payload at all: what it
//! supplies is its return type, so a field written on it is
//! [`code::E_UNKNOWN_OPTION`] rather than an option that quietly does
//! nothing.
//!
//! Two fixtures of one class returning **one** type is the roster's own
//! refusal rather than a shape one — `rule:testing/fixtures` resolves by type, so it is one
//! declaration made twice — and it is decidable here, with no parameter
//! anywhere in it.
//!
//! # The injection is resolved once the whole class is collected
//!
//! [`resolve_injections`] is `rule:testing/fixtures`'s by-type resolution and runs *after* the
//! walk above, because a test may be written above the fixture that supplies
//! it. What each parameter resolves to is recorded as an order on the row
//! ([`TestCase::params`], [`Fixture::fixtures`]) so the runner reads one
//! rather than re-deriving it below a crate that holds no types; a parameter
//! nothing supplies is [`code::E_FIXTURE_PARAMETER_UNSUPPLIED`] and a fixture
//! that requires itself is [`code::E_FIXTURE_CYCLE`].
//!
//! # `rule:testing/data-rows`'s data rows are the second answer, and they resolve by name
//!
//! `#[TestWith(...)]` ([`crate::derive::TEST_WITH`]) is the one recognized
//! attribute that may repeat on a declaration, each occurrence being a row and
//! each row its own reported case. Its payload is checked against no shape and
//! no roster of option names: what it is matched against is the *parameter
//! list of the method it is attached to*, by name and by type, which is why it
//! is checked here rather than in [`crate::attributes`] — that pass holds one
//! attribute and this walk holds the member.
//!
//! So [`resolve_parameters`] answers both questions in one place, and asks the
//! row one first: a row names a parameter of *this* method while a fixture
//! answers every method of the class at once, so the more specific of the two
//! wins a parameter both could fill. `rule:testing/data-rows`'s "each parameter's source is
//! unambiguous" is that precedence, and [`Injection`] is what it is recorded
//! as. One rule `rule:testing/data-rows` does not write out falls out of each row being a case:
//! every row of one method fills the same parameters, because the parameters a
//! method declares do not vary row by row — a row omitting a field its
//! siblings supply is [`code::E_TEST_ROW_FIELD`] along with every other way a
//! row can fail to describe its method.
//!
//! # The table is built while checking, and rides in [`crate::ExprTypeTable`]
//!
//! `rule:testing/test-attribute`'s "the compiler collects every `#[Test]` into a table" is
//! [`check_class_tests`], run from [`crate::check`]'s own walk for
//! [`crate::derive::check_class_derive`]'s reason exactly: which `Name` a
//! `#[Test]` is depends on the namespace and the import set, and that walk is
//! the only pass holding both. Discovery therefore costs nothing at startup —
//! there is no directory scan and no reflection, because the answer was
//! settled when the program was compiled.
//!
//! It rides in [`crate::ExprTypeTable`] beside the derived codecs, keyed by
//! **class label**, for the reason that table's own
//! [`record_codec`](crate::ExprTypeTable::record_codec) records: the fact is
//! about a *declaration* rather than about an AST node, and `nvs-ir` is
//! handed this table and not the signature table. Each option is folded to
//! the same [`ConstArg`] a parameter default is folded to, through the very
//! function that folds one, so a `#[Test]` option is never a second literal
//! grammar.

use nvs_diagnostics::{Diagnostic, Span, code};
use nvs_hir::QName;
use nvs_syntax::ast::{
    AnonObjectField, Attribute, AttributeGroup, BinaryOp, ClassDecl, ClassMemberKind, MethodMember,
    Visibility,
};

use crate::defaults::ConstArg;
use crate::expr_table::ArgSlot;
use crate::ty::{Ty, TypeId};
use crate::{Ctx, Env, span_text};

// The record's codec of each type (`crate::record`). A changed field or
// variant moves `crate::record::FORMAT`.
crate::record::codec_struct!(TestCase {
    method,
    span,
    options,
    params,
    rows,
    bench,
});
crate::record::codec_struct!(Fixture {
    method,
    declared_in,
    ty,
    fixtures,
});
crate::record::codec_struct!(InlineSnapshot {
    span,
    expected,
    owner,
});
crate::record::codec_enum!(Injection {
    0 => Fixture(name),
    1 => Row,
});

/// What one roster entry declares — [`OPTIONS`] here, and
/// [`crate::commands`]' and [`crate::routes`]' rosters through the same type,
/// because a second copy of three variants is how two attributes come to
/// disagree about what `int` means.
///
/// Three scalar rows, because `rule:testing/test-attribute`'s shape names three types, and three that are
/// not scalars at all: `rule:attributes/payload-is-a-compile-time-constant` admits an enum case in a payload and
/// `rule:routing/route-attribute`'s `method` is one, `rule:attributes/access-payload` declares a field whose
/// type is `mixed` on purpose, and `rule:testing/tags-and-shards-select-what-runs`'s `tags` is a list of
/// strings. A seventh row is a decision about what some attribute may carry and belongs in the
/// section that decides it before it belongs here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OptionTy {
    Str,
    Int,
    Bool,
    /// `array<string>`, whose elements are each a constant string.
    StrList,
    /// One enum, by fully-qualified name — the type of an option whose value
    /// is a case of it.
    Enum(&'static str),
    /// No declared type at all — `rule:types/declaration`'s
    /// one unchecked position, and `rule:attributes/access-payload`'s `allow`.
    ///
    /// The value is still `rule:attributes/payload-is-a-compile-time-constant`'s compile-time constant, which
    /// [`crate::attributes::check_attribute`] has asked before any roster is
    /// read. The narrower rule that it *names* something belongs to the module
    /// declaring the roster, because it is a rule about one option rather than
    /// about a type — [`crate::routes::check_access`] is where it lives.
    Mixed,
}

impl OptionTy {
    /// The type a value at this option is placed at, or `None` where there is
    /// no type to place it at: [`Self::Mixed`], which is that by declaration,
    /// and a row naming an enum this program declares nowhere.
    ///
    /// The second is `None` rather than a diagnostic, because a roster is a
    /// *static* table
    /// and the enum it names may be one the tree does not have yet. **No row
    /// is in that state today** — `Core\Http\Method` was, and landed as
    /// `nvs_stdlib::router::METHOD` — so this arm is what a row added ahead of
    /// its enum gets rather than something a program can reach: the value is
    /// checked as the compile-time constant `rule:attributes/payload-is-a-compile-time-constant` already requires, and
    /// placed at nothing. A diagnostic here would report a gap in *this* crate
    /// against the source that tripped over it.
    pub(crate) fn intern(self, env: &mut Env<'_>) -> Option<TypeId> {
        let scalar = match self {
            Self::Str => Ty::String,
            Self::Int => Ty::Int,
            Self::Bool => Ty::Bool,
            Self::StrList => {
                let string = env.interner.string();
                return Some(env.interner.array(string));
            }
            // `rule:attributes/access-payload`'s `mixed`: the value is checked as a constant and
            // then placed at nothing, which is the whole of what `mixed` asks.
            Self::Mixed => return None,
            Self::Enum(name) => {
                let qname = QName::parse(name);
                let backing = env.enums.get(&qname)?.backing;
                return Some(env.interner.enum_(qname, backing));
            }
        };
        Some(env.interner.intern(scalar))
    }

    /// The spelling a help text names this option's type by — the enum's own
    /// qualified name for [`Self::Enum`], which is what an author has to
    /// write a case of.
    pub(crate) fn describe(self) -> &'static str {
        match self {
            Self::Str => "string",
            Self::Int => "int",
            Self::Bool => "bool",
            Self::StrList => "array<string>",
            Self::Mixed => "mixed",
            Self::Enum(name) => name,
        }
    }
}

/// `rule:testing/test-attribute`'s option shape, in the order that section writes it. Every
/// one is optional, so this roster says which names are admitted and at what
/// type — never which are required.
pub(crate) const OPTIONS: &[(&str, OptionTy)] = &[
    ("skip", OptionTy::Str),
    ("at", OptionTy::Str),
    ("seed", OptionTy::Int),
    ("db", OptionTy::Str),
    ("server", OptionTy::Bool),
    ("retries", OptionTy::Int),
    ("because", OptionTy::Str),
    ("timeout", OptionTy::Str),
    ("tags", OptionTy::StrList),
    ("env", OptionTy::StrList),
];

/// `rule:testing/bench-counters`' option shape for `#[Bench]`: `skip` and `because`, at the
/// types [`OPTIONS`] gives them. A bench runs once, because its counts are the same on every
/// run, so no option repeats it.
pub(crate) const BENCH_OPTIONS: &[(&str, OptionTy)] =
    &[("skip", OptionTy::Str), ("because", OptionTy::Str)];

/// `rule:testing/mutation-testing`'s option shape for `#[NoMutate]`: one `because`, which
/// [`check_no_mutate_payload`] requires.
pub(crate) const NO_MUTATE_OPTIONS: &[(&str, OptionTy)] = &[("because", OptionTy::Str)];

/// One `#[Test]` method of one class — `rule:testing/test-attribute`'s table, one row at a
/// time.
#[derive(Clone, Debug)]
pub struct TestCase {
    /// The method's own name, exactly as declared. `rule:testing/test-attribute`: nothing
    /// about a test is inferred from this spelling.
    pub method: String,
    /// Where the method's name is written — the span every refusal about this
    /// row already points at, kept on the row rather than in a side table.
    ///
    /// The checker holds it anyway, and a consumer below this crate cannot
    /// recover it: a class label and a method name say nothing about which file
    /// the two were declared in. A report that locates a test, and an editor
    /// that opens one, both resolve it through the `SourceMap` their caller
    /// holds, which is the only thing that turns a byte offset into a line.
    pub span: Span,
    /// The options written on the attribute, folded, in source order. An
    /// option the author left out is absent rather than defaulted — what a
    /// missing `retries` means is the runner's question and not this table's.
    pub options: Vec<(String, ConstArg)>,
    /// `rule:testing/fixtures` and `rule:testing/data-rows`'s injection, resolved: where each declared parameter's
    /// value comes from, in **parameter order**.
    ///
    /// An *order* rather than a set, because the runner passes values
    /// positionally and re-deriving which source answers which parameter
    /// would mean re-doing the by-type and by-name resolution below a crate
    /// that holds no types. Empty for the parameterless test `rule:testing/test-attribute`'s own example
    /// writes, which is what makes a program that declares no fixture and no
    /// row pay nothing for this.
    pub params: Vec<Injection>,
    /// `rule:testing/data-rows`'s data rows, one per `#[TestWith(...)]` attached to the method, in
    /// source order — each of them **parameter-length**, holding a value at
    /// exactly the positions [`Self::params`] marks [`Injection::Row`].
    ///
    /// Parameter-length rather than only as long as the fields written, so the
    /// runner walks one list per call rather than joining two: position `i` is
    /// answered by `params[i]`, and a `Row` there reads this row's own `i`.
    /// Empty for a test with no rows at all, which is the one call `rule:testing/test-attribute`
    /// describes.
    pub rows: Vec<Vec<Option<ConstArg>>>,
    /// Whether the method is a `#[Bench]` rather than a `#[Test]`
    /// (`rule:testing/bench-counters`). A plain `nvs test` runs only the rows where this is
    /// `false`, and `nvs test --bench` only the rows where it is `true`.
    pub bench: bool,
}

/// Where one declared parameter's value comes from — `rule:testing/data-rows`'s "each
/// parameter's source is unambiguous because fixtures resolve by type and
/// rows by name".
///
/// A name is the more specific of the two, so a parameter some row names is a
/// [`Self::Row`] even where a `#[Fixture]` supplies its type as well: the row
/// was written against *this* method's parameter list, while a fixture answers
/// every method of the class at once.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Injection {
    /// The named `#[Fixture]` method of the same class, built once (`rule:testing/fixtures`).
    Fixture(String),
    /// This case's own data row (`rule:testing/data-rows`), read at the same position.
    Row,
}

/// One `#[Fixture]` method of one class — `rule:testing/fixtures`'s roster, one row at a
/// time.
#[derive(Clone, Debug)]
pub struct Fixture {
    /// The method's own name, exactly as declared. Nothing about a fixture is
    /// inferred from this spelling: `rule:testing/fixtures` resolves a request for one by
    /// **type**, and the name is what a diagnostic points at.
    pub method: String,
    /// The label of the class that declares the method, whose compiled
    /// function the runner calls. A subclass that inherits the fixture names
    /// its ancestor here (`rule:testing/hook-inheritance`).
    pub declared_in: String,
    /// What the method returns, which is what it supplies. This is the key of
    /// the whole roster, so it is the declared return type interned — a
    /// parameter asking for a fixture is matched against it with the same
    /// [`TypeId`] equality every other type question in this crate uses.
    pub ty: TypeId,
    /// What *this* fixture's own parameters resolve to, in parameter order —
    /// `rule:testing/fixtures`'s "a fixture may itself declare fixture parameters", read by the
    /// runner as a build order. A cycle among these is
    /// [`code::E_FIXTURE_CYCLE`], and the row a cycle was reported for carries
    /// an empty list, so what rides across is always a graph that can be
    /// built.
    pub fixtures: Vec<String>,
}

/// One `#[TestWith(...)]` as written, before it has been matched against
/// anything: the payload's own span, which is what a refusal about the *row*
/// points at, and its fields, which is what a refusal about one value points
/// into.
struct RawRow {
    span: Span,
    fields: Vec<AnonObjectField>,
}

/// Every `#[Test]` and `#[Fixture]` method `decl` declares, recorded into
/// [`crate::ExprTypeTable`] under `class`'s label.
///
/// A no-op — not even a row — for a class carrying neither, which is what
/// makes a program that declares no tests pay nothing for this pass beyond
/// the walk it already makes over the members.
///
/// The two rosters are collected in **one** walk rather than in a pass each,
/// because they are two questions about one member list: a method carrying
/// both markers is refused here at all, and that refusal is not one either
/// pass could make alone.
///
/// A subclass's own parameters resolve against the fixtures it inherits as
/// well, which [`crate::test_inherit::check_class`] returns. The inherited rows
/// join the recorded tables once every class is checked
/// ([`crate::test_inherit::merge`]).
pub(crate) fn check_class_tests(decl: &ClassDecl, class: &QName, ctx: &Ctx<'_>, env: &mut Env<'_>) {
    record_no_mutate(decl, class, ctx, env);
    let mut cases: Vec<TestCase> = Vec::new();
    let mut case_rows: Vec<Vec<RawRow>> = Vec::new();
    let mut fixtures: Vec<Fixture> = Vec::new();
    let mut fixture_spans: Vec<Span> = Vec::new();
    let mut properties: Vec<crate::property::PropertyCase> = Vec::new();
    let inherited = crate::test_inherit::check_class(decl, class, ctx, env);
    for member in &decl.members {
        let ClassMemberKind::Method(m) = &member.kind else {
            continue;
        };
        let test = attribute_named(&m.attributes, crate::derive::TEST, ctx, env);
        let fixture = attribute_named(&m.attributes, crate::derive::FIXTURE, ctx, env);
        let property = attribute_named(&m.attributes, crate::derive::PROPERTY, ctx, env);
        let bench = attribute_named(&m.attributes, crate::derive::BENCH, ctx, env);
        let rows = rows_attached(&m.attributes, ctx, env);
        if crate::test_hooks::is_hook(m, ctx, env) {
            // `crate::test_hooks` checks a hook, and refuses one that is also a
            // test or a fixture, so it is in neither roster here.
            report_stray_rows(&rows, "is a hook", env);
            continue;
        }
        if let Some(attr) = property {
            // `rule:testing/property-testing`'s property is a test whose arguments are
            // generated, so a second marker on it is one method claiming two shapes, and
            // a data row would fill a parameter the generator already fills.
            let method = span_text(env.src, m.name).to_owned();
            report_stray_rows(&rows, "is a `#[Property]`", env);
            let other = if test.is_some() {
                Some("#[Test]")
            } else if bench.is_some() {
                Some("#[Bench]")
            } else if fixture.is_some() {
                Some("#[Fixture]")
            } else {
                None
            };
            if let Some(other) = other {
                report_shape(
                    m,
                    "#[Property]",
                    &method,
                    &format!("is also a `{other}`"),
                    "a property test is called with generated values, so a method is a \
                     `#[Property]` or a `#[Test]`. Keep one of the two attributes",
                    env,
                );
                continue;
            }
            check_method_shape(m, &method, "#[Property]", class, env);
            if properties
                .iter()
                .any(|case: &crate::property::PropertyCase| case.method == method)
            {
                continue;
            }
            if let Some(case) = crate::property::collect(m, &method, attr, class, env) {
                properties.push(case);
            }
            continue;
        }
        if test.is_none() && bench.is_none() && fixture.is_none() {
            // `rule:testing/data-rows` attaches a row to a `#[Test]`, and to nothing else: what a
            // row is matched against is that method's parameter list, and a
            // method the runner never calls has no call for one to fill. A
            // marker that silently did nothing is the mistake the whole
            // recognized roster exists to prevent.
            report_stray_rows(&rows, "is not a `#[Test]`", env);
            continue;
        }
        let method = span_text(env.src, m.name).to_owned();
        if bench.is_some() && (test.is_some() || fixture.is_some()) {
            // A bench runs only under `--bench` and a test only without it, so one method
            // cannot be both. A fixture builds a value, and a bench measures work.
            let (other, help) = if test.is_some() {
                (
                    "#[Test]",
                    "`nvs test --bench` runs a benchmark and `nvs test` runs a test, so keep \
                     one of the two attributes",
                )
            } else {
                (
                    "#[Fixture]",
                    "a fixture builds a value for other methods, and a benchmark counts its own \
                     work, so keep one of the two attributes",
                )
            };
            report_shape(
                m,
                "#[Bench]",
                &method,
                &format!("is also a `{other}`"),
                help,
                env,
            );
            continue;
        }
        if test.is_some() && fixture.is_some() {
            // The two shapes are inverted — `rule:testing/test-attribute`'s test is an instance method
            // returning nothing, `rule:testing/fixtures`'s fixture a `static` one returning
            // something — so a member carrying both is not two facts about it
            // but one contradiction, and neither roster gets a row rather
            // than one roster getting a row the other has just refused.
            report_fixture_shape(
                m,
                &method,
                "is also a `#[Test]`",
                "a fixture builds the value a test takes, so a method is one or the other",
                env,
            );
            continue;
        }
        if let Some(attr) = fixture {
            // A fixture is built **once** for the whole class, so a row — one
            // case per row — has nothing here to vary.
            report_stray_rows(&rows, "is a `#[Fixture]`", env);
            check_fixture_payload(attr, env);
            let Some(ty) = check_fixture_shape(m, &method, class, env) else {
                continue;
            };
            let prior = fixtures
                .iter()
                .find(|already| already.ty == ty)
                .map(|already| already.method.clone())
                .or_else(|| {
                    inherited
                        .iter()
                        .find(|(_, supplied, _)| *supplied == ty)
                        .map(|(name, _, owner)| format!("{owner}::{name}"))
                });
            if let Some(prior) = prior {
                let described = env.interner.describe(ty);
                env.diags.report(
                    Diagnostic::error(
                        code::E_DUPLICATE_DECLARATION,
                        format!(
                            "`{class}` declares two `#[Fixture]` methods returning `{described}`"
                        ),
                    )
                    .with_primary(m.name, format!("`{prior}` already supplies `{described}`"))
                    .with_help(
                        "a parameter gets the fixture that returns its type. With two fixtures of \
                         one type, the parameter has no single fixture. Delete one of them",
                    ),
                );
                continue;
            }
            fixtures.push(Fixture {
                method,
                declared_in: class.to_string(),
                ty,
                fixtures: Vec::new(),
            });
            fixture_spans.push(m.name);
            continue;
        }
        let (attr, marker, roster) = match (test, bench) {
            (Some(attr), _) => (attr, "#[Test]", OPTIONS),
            (None, Some(attr)) => (attr, "#[Bench]", BENCH_OPTIONS),
            (None, None) => continue,
        };
        check_method_shape(m, &method, marker, class, env);
        // A second method of one name is already `E0304` from
        // `crate::signatures`, so it is skipped here with no second report.
        if cases.iter().any(|case| case.method == method) {
            continue;
        }
        let options = fold_options(&attr.fields.clone(), roster, env);
        let rows = match bench {
            // A bench runs once, so a data row has no second call to fill.
            Some(_) => {
                report_stray_rows(&rows, "is a `#[Bench]`", env);
                Vec::new()
            }
            None => rows,
        };
        cases.push(TestCase {
            method,
            span: m.name,
            options,
            params: Vec::new(),
            rows: Vec::new(),
            bench: bench.is_some(),
        });
        case_rows.push(rows);
    }
    let inherited: Vec<(String, TypeId)> = inherited
        .into_iter()
        .map(|(name, ty, _)| (name, ty))
        .collect();
    resolve_injections(
        class,
        &mut cases,
        &case_rows,
        &mut fixtures,
        &fixture_spans,
        &inherited,
        env,
    );
    if !cases.is_empty() {
        env.exprs.record_tests(class.to_string(), cases);
    }
    if !fixtures.is_empty() {
        env.exprs.record_fixtures(class.to_string(), fixtures);
    }
    if !properties.is_empty() {
        env.exprs.record_properties(class.to_string(), properties);
    }
}

/// `rule:testing/fixtures`'s resolution, for one class: every `#[Test]` and `#[Fixture]`
/// parameter matched **by type** against the roster the walk above collected.
///
/// It is a second pass over the two rosters rather than a step inside that
/// walk, and for one reason: a test may be declared **above** the fixture that
/// supplies it, which is how `rule:testing/fixtures`'s own worked example is not written but is
/// the first thing a reader will try. Resolving as the walk descends would
/// answer that one "nothing supplies `Schema`" and the same file with the
/// members swapped "here it is", which is a rule about source order and not
/// about types.
///
/// What each parameter resolves to is recorded as an **order** on the row
/// ([`TestCase::params`]), because the runner passes values positionally and
/// nothing below this crate holds a [`TypeId`] to redo the match against.
///
/// `rule:testing/data-rows`'s data rows fill a parameter by *name* and are the second answer this
/// refusal consults, so a parameter **neither** roster reaches is refused
/// outright rather than left to a runner that would call the method with a
/// hole in its argument list. A name is the more specific of the two, so a
/// row wins a parameter a fixture's type would also have answered.
fn resolve_injections(
    class: &QName,
    cases: &mut [TestCase],
    case_rows: &[Vec<RawRow>],
    fixtures: &mut [Fixture],
    fixture_spans: &[Span],
    inherited: &[(String, TypeId)],
    env: &mut Env<'_>,
) {
    if cases.is_empty() && fixtures.is_empty() {
        return;
    }
    let roster: Vec<(String, TypeId)> = fixtures
        .iter()
        .map(|fixture| (fixture.method.clone(), fixture.ty))
        .chain(inherited.iter().cloned())
        .collect();
    for (index, span) in fixture_spans.iter().enumerate() {
        let method = fixtures[index].method.clone();
        let (params, _) =
            resolve_parameters(class, &method, "#[Fixture]", *span, &roster, &[], env);
        // A `#[Fixture]` is resolved against no rows at all — `rule:testing/data-rows` attaches one
        // to a `#[Test]`, and `check_class_tests` has already refused every
        // other member carrying the marker — so every position here is a
        // fixture's, and the other arm is an internal-consistency check on
        // that call rather than a shape a program can have.
        fixtures[index].fixtures = params
            .into_iter()
            .map(|source| match source {
                Injection::Fixture(name) => name,
                Injection::Row => {
                    unreachable!("a `#[Fixture]` is resolved against no data rows")
                }
            })
            .collect();
    }
    reject_fixture_cycles(class, fixtures, fixture_spans, env);
    for (index, case) in cases.iter_mut().enumerate() {
        let rows = case_rows.get(index).map_or(&[][..], Vec::as_slice);
        let (params, rows) = resolve_parameters(
            class,
            &case.method,
            if case.bench { "#[Bench]" } else { "#[Test]" },
            case.span,
            &roster,
            rows,
            env,
        );
        case.params = params;
        case.rows = rows;
    }
}

/// One marked method's parameters, each resolved to the source that fills it
/// — the `#[Fixture]` method supplying its type (`rule:testing/fixtures`), or this method's own
/// data rows naming it (`rule:testing/data-rows`) — plus those rows folded, parameter-length.
///
/// The fixture match is [`TypeId`] equality, which is `rule:testing/fixtures`'s "resolution is by
/// type" exactly: an interned type is the same id wherever it is written, so a
/// parameter declaring the fixture's own return type is the one that resolves
/// and a subtype of it deliberately is not — a fixture supplies *a* type, and
/// admitting an assignable one would make two fixtures able to answer one
/// parameter, which is the very ambiguity the duplicate refusal above exists
/// to prevent. The row match is by **name**, and it is asked first: a row is
/// written against this method's own parameter list while a fixture answers
/// every method of the class at once, so the more specific of the two wins.
///
/// Nothing partial rides across. A refusal anywhere — a row field naming no
/// parameter, a value that is not a literal of that parameter's type, a row
/// omitting a field its siblings supply, a parameter neither roster reaches —
/// answers with two empty lists, so what [`crate::ExprTypeTable`] holds is
/// always a call the runner can make.
///
/// A method the signature table has no row for resolves to nothing, for
/// [`check_method_shape`]'s reason. The span a parameter's own refusal points
/// at is the method's name rather than the parameter's: a
/// [`crate::signatures::MethodSig`] records no per-parameter span, and the
/// declaration is what the author has to change either way. A row's own
/// refusals point into the row, which is where they are written.
fn resolve_parameters(
    class: &QName,
    method: &str,
    marker: &str,
    span: Span,
    roster: &[(String, TypeId)],
    rows: &[RawRow],
    env: &mut Env<'_>,
) -> (Vec<Injection>, Vec<Vec<Option<ConstArg>>>) {
    let Some(sig) = env
        .signatures
        .get(class)
        .and_then(|class_sig| class_sig.methods.get(method))
    else {
        return (Vec::new(), Vec::new());
    };
    let params = sig.params.clone();
    let names = sig.param_names.clone();
    let position_of = |want: &str| names.iter().position(|name| name == want);
    let describe = |position: usize| {
        names.get(position).map_or_else(
            || format!("parameter {}", position + 1),
            |name| format!("${name}"),
        )
    };

    // `rule:testing/data-rows`'s rows, field by field: each names a parameter, and its value is a
    // literal of that parameter's declared type or the row is not one for this
    // method at all.
    let mut ok = true;
    let mut folded: Vec<Vec<Option<ConstArg>>> = vec![vec![None; params.len()]; rows.len()];
    let mut written: Vec<Vec<bool>> = vec![vec![false; params.len()]; rows.len()];
    for (index, row) in rows.iter().enumerate() {
        for field in &row.fields {
            let name = span_text(env.src, field.name).to_owned();
            let Some(position) = position_of(&name) else {
                report_row_field(
                    field.span,
                    format!("`{method}` declares no parameter `${name}`"),
                    "each field of a data row fills the parameter with the same name. Write the \
                     parameter's name, or declare the parameter",
                    env,
                );
                ok = false;
                continue;
            };
            if written[index][position] {
                env.diags.report(
                    Diagnostic::error(
                        code::E_DUPLICATE_DECLARATION,
                        format!("the data row field `{name}` is given twice"),
                    )
                    .with_primary(field.span, "already set above"),
                );
                ok = false;
                continue;
            }
            written[index][position] = true;
            // A value `rule:attributes/payload-is-a-compile-time-constant` has already refused as computed is not then
            // judged against the parameter's type: the author is told about
            // the value they wrote before they are told what it failed to
            // satisfy.
            if !crate::attributes::is_constant(&field.value) {
                ok = false;
                continue;
            }
            let declared = params[position];
            // A parameter type that did not resolve has reported already, and a
            // row value cannot be judged against it.
            if env.interner.is_error(declared) {
                ok = false;
                continue;
            }
            if let Some(value) = crate::defaults::literal_default(&field.value, declared, env) {
                folded[index][position] = Some(value);
            } else {
                let want = env.interner.describe(declared);
                let parameter = describe(position);
                report_row_field(
                    field.span,
                    format!(
                        "the data row field `{name}` is not a `{want}` value written directly in the code, which is what \
                         `{parameter}` is declared as"
                    ),
                    "each field of a data row fills the parameter with the same name. The \
                     value must have the parameter's type",
                    env,
                );
                ok = false;
            }
        }
    }

    // A parameter one row names is filled by every row: the parameters a
    // method declares do not vary row by row, so a row leaving one out
    // describes a call that cannot be made.
    let by_row: Vec<bool> = (0..params.len())
        .map(|position| written.iter().any(|row| row[position]))
        .collect();
    for (index, row) in rows.iter().enumerate() {
        for position in 0..params.len() {
            if !by_row[position] || written[index][position] {
                continue;
            }
            let parameter = describe(position);
            report_row_field(
                row.span,
                format!("this data row of `{method}` gives no `{parameter}`, which another does"),
                "each row is its own test case, so every row fills the same parameters. Add the \
                 field to this row. Or remove it from the other rows, and fill the parameter \
                 with a `#[Fixture]`",
                env,
            );
            ok = false;
        }
    }

    // A method whose rows have already been refused is not then told which
    // parameter that left unfilled: a field naming no parameter takes its
    // parameter's answer away with it, so the second diagnostic is the first
    // one seen from the other end. The author fixes the row.
    if !ok {
        return (Vec::new(), Vec::new());
    }

    let mut resolved = Vec::with_capacity(params.len());
    for (position, ty) in params.iter().enumerate() {
        if by_row[position] {
            resolved.push(Injection::Row);
            continue;
        }
        if let Some((supplier, _)) = roster.iter().find(|(_, supplies)| supplies == ty) {
            resolved.push(Injection::Fixture(supplier.clone()));
            continue;
        }
        // A parameter type that did not resolve has reported already, and no
        // fixture can be found for it (`rule:types/one-mistake-reports-once`).
        if env.interner.is_error(*ty) {
            return (Vec::new(), Vec::new());
        }
        let described = env.interner.describe(*ty);
        let parameter = describe(position);
        env.diags.report(
            Diagnostic::error(
                code::E_FIXTURE_PARAMETER_UNSUPPLIED,
                format!(
                    "nothing supplies `{parameter}` of the {marker} method `{method}`, which \
                     `{class}` declares as `{described}`"
                ),
            )
            .with_primary(span, format!("`{parameter}` asks for `{described}`"))
            // `rule:testing/data-rows` attaches a row to a `#[Test]` and to nothing else, so the
            // second answer is offered only where it can be taken: naming it
            // to a `#[Fixture]`'s parameter would be a fix that is itself
            // refused.
            .with_help(if marker == "#[Test]" {
                format!(
                    "declare a `public static` `#[Fixture]` method in this class that returns \
                     `{described}`. Or write a `#[TestWith({parameter}: ...)]` row on the method"
                )
            } else {
                format!(
                    "declare a `public static` `#[Fixture]` method in this class that returns \
                     `{described}`"
                )
            }),
        );
        return (Vec::new(), Vec::new());
    }
    (resolved, folded)
}

/// One [`code::E_TEST_ROW_FIELD`] — `rule:testing/data-rows`'s "by name and by type", wherever a
/// row and the method it is attached to fail to line up.
fn report_row_field(at: Span, message: String, help: &str, env: &mut Env<'_>) {
    env.diags.report(
        Diagnostic::error(code::E_TEST_ROW_FIELD, message)
            .with_primary(at, "this data row does not describe the method it is on")
            .with_help(help.to_owned()),
    );
}

/// Every `#[TestWith(...)]` attached to one member, in source order — `rule:testing/data-rows`'s
/// "each row is its own reported case" is what makes this the one recognized
/// name that may repeat on a declaration.
fn rows_attached(groups: &[AttributeGroup], ctx: &Ctx<'_>, env: &Env<'_>) -> Vec<RawRow> {
    groups
        .iter()
        .flat_map(|group| &group.attributes)
        .filter(|attr| crate::derive::attribute_is(attr, crate::derive::TEST_WITH, ctx, env))
        .map(|attr| RawRow {
            span: attr.payload,
            fields: attr.fields.clone(),
        })
        .collect()
}

/// `rule:testing/data-rows` attaches a data row to a `#[Test]` method and to nothing else: this is
/// every other member carrying one, refused where the marker is written. Each of those
/// methods refuses a second `#[Test]` marker, so the help moves the row and never adds one.
///
/// A marker that quietly did nothing is what `rule:core-classes/derive-attribute`'s closed, recognized
/// roster exists to prevent — an attribute the compiler acts on either acts or
/// says why it cannot.
fn report_stray_rows(rows: &[RawRow], did: &str, env: &mut Env<'_>) {
    for row in rows {
        report_row_field(
            row.span,
            format!("this `#[TestWith]` is on a method that {did}"),
            "a `#[TestWith]` row is a test case of a `#[Test]` method. Move the row to a \
             `#[Test]` method, or delete it",
            env,
        );
    }
}

/// `rule:testing/fixtures`'s last sentence: a fixture may declare fixture parameters of its own,
/// and a cycle among them is a compile error
/// ([`code::E_FIXTURE_CYCLE`]).
///
/// A cycle is reported once, at the row where the walk closes it and naming
/// the whole chain, and every row on it then has its own dependencies
/// **cleared** — which both stops the same cycle being reported once per
/// member and keeps what rides across in [`crate::ExprTypeTable`] a graph the
/// runner can build in some order. The compile fails on the diagnostic in any
/// case; the clearing is what makes that table's own invariant true rather
/// than true-because-nobody-reads-it.
fn reject_fixture_cycles(
    class: &QName,
    fixtures: &mut [Fixture],
    spans: &[Span],
    env: &mut Env<'_>,
) {
    let index_of = |name: &str| fixtures.iter().position(|row| row.method == name);
    let mut deps: Vec<Vec<usize>> = fixtures
        .iter()
        .map(|row| {
            row.fixtures
                .iter()
                .filter_map(|name| index_of(name))
                .collect()
        })
        .collect();
    while let Some(chain) = first_cycle(&deps) {
        let named: Vec<&str> = chain
            .iter()
            .map(|&node| fixtures[node].method.as_str())
            .collect();
        let closes = chain[0];
        let path = format!("{} -> {}", named.join(" -> "), named[0]);
        let at = spans.get(closes).copied().unwrap_or(spans[0]);
        env.diags.report(
            Diagnostic::error(
                code::E_FIXTURE_CYCLE,
                format!("`{class}`'s `#[Fixture]` methods require each other: {path}"),
            )
            .with_primary(at, "this fixture is needed to build itself")
            .with_help(
                "a fixture is built before the parameter it fills, so these fixtures cannot be \
                 built in any order. Move the shared value into a fixture of its own",
            ),
        );
        for node in chain {
            deps[node].clear();
            fixtures[node].fixtures.clear();
        }
    }
}

/// The first cycle a depth-first walk of `deps` closes, as the chain of nodes
/// on it starting at the one it returns to — or `None` for an acyclic graph.
fn first_cycle(deps: &[Vec<usize>]) -> Option<Vec<usize>> {
    /// Not started, on the current path, finished — the three colours the walk
    /// distinguishes, since only a back edge to a node still *on the path* is
    /// a cycle.
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Colour {
        Fresh,
        OnPath,
        Done,
    }

    fn walk(
        node: usize,
        deps: &[Vec<usize>],
        colour: &mut [Colour],
        path: &mut Vec<usize>,
    ) -> Option<Vec<usize>> {
        colour[node] = Colour::OnPath;
        path.push(node);
        for &next in &deps[node] {
            if colour[next] == Colour::OnPath {
                let from = path.iter().position(|&on| on == next).unwrap_or(0);
                return Some(path[from..].to_vec());
            }
            if colour[next] == Colour::Fresh
                && let Some(found) = walk(next, deps, colour, path)
            {
                return Some(found);
            }
        }
        path.pop();
        colour[node] = Colour::Done;
        None
    }

    let mut colour = vec![Colour::Fresh; deps.len()];
    for start in 0..deps.len() {
        if colour[start] != Colour::Fresh {
            continue;
        }
        let mut path = Vec::new();
        if let Some(found) = walk(start, deps, &mut colour, &mut path) {
            return Some(found);
        }
    }
    None
}

/// The recognized attribute `want` attached to one member, or `None`. The
/// nominal match is [`crate::derive::attribute_is`]', so one roster answers
/// "is this that attribute" for every recognized name.
pub(crate) fn attribute_named<'a>(
    groups: &'a [AttributeGroup],
    want: &str,
    ctx: &Ctx<'_>,
    env: &Env<'_>,
) -> Option<&'a Attribute> {
    groups
        .iter()
        .flat_map(|group| &group.attributes)
        .find(|attr| crate::derive::attribute_is(attr, want, ctx, env))
}

/// `rule:testing/fixtures`'s declaration-shape refusals, for one `#[Fixture]` method,
/// and the type it supplies when there is one.
///
/// Read off the resolved signature for [`check_method_shape`]'s reason
/// exactly. `None` — no row at all — for a fixture with nothing to supply: a
/// method the signature table has no row for, which `nvs_syntax` is already
/// refusing, and one returning `void`, which has no type for `rule:testing/fixtures`'s by-type
/// resolution to key on, and one returning the error type, which has reported
/// already and names no type either. The other two refusals still record their row, so
/// that a test asking for the type is answered by the fixture the author
/// plainly wrote rather than by a second diagnostic saying nothing supplies
/// it.
fn check_fixture_shape(
    m: &MethodMember,
    method: &str,
    class: &QName,
    env: &mut Env<'_>,
) -> Option<TypeId> {
    let signatures = env.signatures;
    let sig = signatures
        .get(class)
        .and_then(|class_sig| class_sig.methods.get(method))?;
    let return_ty = sig.return_ty;
    let is_static = sig.is_static;
    let visibility = sig.visibility;
    if !is_static {
        report_fixture_shape(
            m,
            method,
            "is not `static`",
            "a fixture is built once for the whole class, so declare it `static`",
            env,
        );
    }
    if visibility != Visibility::Public {
        report_fixture_shape(
            m,
            method,
            "is not `public`",
            "the runner builds a fixture from outside its class, so declare it `public`",
            env,
        );
    }
    reject_uninjectable_parameters(m, method, sig, &report_fixture_shape, env);
    if matches!(env.interner.get(return_ty), Ty::Void) {
        report_fixture_shape(
            m,
            method,
            "returns `void`",
            "a fixture is injected by its type, so declare the type it builds",
            env,
        );
        return None;
    }
    // A return type that did not resolve has reported already. It supplies no
    // type, so two such fixtures are not reported as two of one type
    // (`rule:types/one-mistake-reports-once`).
    if env.interner.is_error(return_ty) {
        return None;
    }
    Some(return_ty)
}

/// One [`code::E_FIXTURE_METHOD_SHAPE`], worded from what the declaration did.
fn report_fixture_shape(m: &MethodMember, method: &str, did: &str, help: &str, env: &mut Env<'_>) {
    env.diags.report(
        Diagnostic::error(
            code::E_FIXTURE_METHOD_SHAPE,
            format!("the `#[Fixture]` method `{method}` {did}"),
        )
        .with_primary(m.name, did)
        .with_help(help.to_owned()),
    );
}

/// `#[Fixture]` carries no payload at all — `rule:testing/fixtures` writes it bare, and what it
/// supplies is its return type rather than anything written on the marker.
///
/// So the roster [`OPTIONS`] is for `#[Test]` has no counterpart here, and a
/// field is refused by the same [`code::E_UNKNOWN_OPTION`] a misspelt
/// `#[Test]` option draws: it is the same mistake, an option that does
/// nothing, and silence is the one answer that would let it look as though it
/// had.
fn check_fixture_payload(attr: &Attribute, env: &mut Env<'_>) {
    for field in &attr.fields {
        let name = span_text(env.src, field.name).to_owned();
        env.diags.report(
            Diagnostic::error(
                code::E_UNKNOWN_OPTION,
                format!("`{name}` is not an option of `#[Fixture]`"),
            )
            .with_primary(field.span, "no such option")
            .with_help("`#[Fixture]` takes none: what it supplies is its declared return type"),
        );
    }
}

/// `rule:testing/test-attribute`'s four declaration-shape refusals, for one `#[Test]` method.
///
/// All four are read off the resolved signature rather than off `m`'s own
/// modifier list, for the reason this module's docs give: an omitted
/// visibility keyword is already `E_MISSING_VISIBILITY` and reads as `public`
/// everywhere else, so re-deriving it here would name one mistake twice. `m`
/// is still what carries the span the diagnostic points at — the method's own
/// name, since a `Modifier` records no span of its own and the body is not
/// what any of these is about.
///
/// A method the signature table has no row for is left alone: it is either
/// a name `nvs_syntax` is already refusing or a duplicate of one, and there is
/// nothing here that a second diagnostic about its shape would add.
fn check_method_shape(
    m: &MethodMember,
    method: &str,
    marker: &str,
    class: &QName,
    env: &mut Env<'_>,
) {
    let signatures = env.signatures;
    let Some(sig) = signatures
        .get(class)
        .and_then(|class_sig| class_sig.methods.get(method))
    else {
        return;
    };
    if sig.is_static {
        report_shape(
            m,
            marker,
            method,
            "is `static`",
            "a test is run against a fresh instance, so drop the `static`",
            env,
        );
    }
    if sig.visibility != Visibility::Public {
        report_shape(
            m,
            marker,
            method,
            "is not `public`",
            "the runner calls a test from outside its class, so declare it `public`",
            env,
        );
    }
    if !matches!(env.interner.get(sig.return_ty), Ty::Void) {
        let returned = env.interner.describe(sig.return_ty);
        report_shape(
            m,
            marker,
            method,
            &format!("returns `{returned}`"),
            "the runner does not use a returned value, so declare `: void`",
            env,
        );
    }
    if !sig.has_body {
        report_shape(
            m,
            marker,
            method,
            "has no body",
            "the runner calls a test, so drop the `abstract` and write its body",
            env,
        );
    }
    reject_uninjectable_parameters(
        m,
        method,
        sig,
        &|m, method, did, help, env| report_shape(m, marker, method, did, help, env),
        env,
    );
}

/// The two parameter *shapes* `rule:testing/fixtures` and `rule:testing/data-rows`'s injection cannot fill, for a `#[Test]`
/// or a `#[Fixture]` alike — reported through whichever of the two shape
/// codes the marker owns, `report` being that choice.
///
/// A variadic tail is packed into an array at the **call site** and an `inout`
/// parameter is written back there, and the site here is a runner supplying
/// one value per parameter from a roster keyed by type: neither the packing
/// nor the write-back has anywhere to happen. It is the same limit
/// [`code::E_DELEGATE_MEMBER_NOT_FORWARDABLE`] already names for `rule:classes/delegation-by-property`'s
/// synthesized forward, arrived at from the other side, and it is a shape
/// refusal rather than a resolution one because no roster would make either
/// spelling injectable.
fn reject_uninjectable_parameters(
    m: &MethodMember,
    method: &str,
    sig: &crate::signatures::MethodSig,
    report: &dyn Fn(&MethodMember, &str, &str, &str, &mut Env<'_>),
    env: &mut Env<'_>,
) {
    if sig.variadic {
        report(
            m,
            method,
            "declares a variadic parameter",
            "a value is injected per declared parameter, so write each one out",
            env,
        );
    }
    if sig.inout.iter().any(|is_inout| *is_inout) {
        report(
            m,
            method,
            "declares an `inout` parameter",
            "an injected value has no caller's storage to be written back to, so drop the \
             `inout`",
            env,
        );
    }
}

/// One [`code::E_TEST_METHOD_SHAPE`], worded from what the declaration did and
/// naming the marker it carries, `#[Test]` or `#[Property]`.
fn report_shape(
    m: &MethodMember,
    marker: &str,
    method: &str,
    did: &str,
    help: &str,
    env: &mut Env<'_>,
) {
    env.diags.report(
        Diagnostic::error(
            code::E_TEST_METHOD_SHAPE,
            format!("the `{marker}` method `{method}` {did}"),
        )
        .with_primary(m.name, did)
        .with_help(help.to_owned()),
    );
}

/// One payload's options, folded to constants in source order.
///
/// Silent throughout: [`check_payload`] has already reported every field this
/// cannot fold — an unknown option, a value of the wrong type, a value that
/// is not constant at all — so a second diagnostic here would name one
/// mistake twice. What it cannot fold it simply omits.
pub(crate) fn fold_options(
    fields: &[AnonObjectField],
    roster: &[(&str, OptionTy)],
    env: &mut Env<'_>,
) -> Vec<(String, ConstArg)> {
    let mut folded = Vec::with_capacity(fields.len());
    for field in fields {
        let name = span_text(env.src, field.name).to_owned();
        let Some((_, ty)) = roster.iter().find(|(option, _)| *option == name) else {
            continue;
        };
        let Some(declared) = ty.intern(env) else {
            continue;
        };
        // `eval_const_value` rather than `literal_default`, because `tags` is an array and
        // `literal_default` folds no array but the empty one.
        if let Some(value) = crate::defaults::eval_const_value(&field.value, declared, None, env) {
            folded.push((name, value));
        }
    }
    folded
}

/// One `#[Test]` payload, checked against [`OPTIONS`].
///
/// Called only for a payload [`crate::attributes`] has already proved
/// constant, for that module's own reason: the author is told about a value
/// they wrote before they are told what it failed to satisfy.
pub(crate) fn check_payload(fields: &[AnonObjectField], ctx: &Ctx<'_>, env: &mut Env<'_>) {
    crate::attributes::check_roster("Test", OPTIONS, fields, ctx, env);
    check_retries_state_a_reason(fields, env);
    check_option_values(fields, env);
}

/// `rule:testing/mutation-testing`'s `#[NoMutate]`, recorded for the class when the class carries
/// it and for each method that carries it, under the labels the lowering names them by.
fn record_no_mutate(decl: &ClassDecl, class: &QName, ctx: &Ctx<'_>, env: &mut Env<'_>) {
    if attribute_named(&decl.attributes, crate::derive::NO_MUTATE, ctx, env).is_some() {
        env.exprs.record_no_mutate(class.to_string());
    }
    for member in &decl.members {
        let ClassMemberKind::Method(m) = &member.kind else {
            continue;
        };
        if attribute_named(&m.attributes, crate::derive::NO_MUTATE, ctx, env).is_some() {
            let label = format!("{class}::{}", span_text(env.src, m.name));
            env.exprs.record_no_mutate(label);
        }
    }
}

/// One `#[NoMutate]` payload: its roster is [`NO_MUTATE_OPTIONS`], its `because:` must be
/// written, and it is held to what [`check_option_values`] holds a test's reason to.
pub(crate) fn check_no_mutate_payload(attr: &Attribute, ctx: &Ctx<'_>, env: &mut Env<'_>) {
    crate::attributes::check_roster("NoMutate", NO_MUTATE_OPTIONS, &attr.fields, ctx, env);
    check_option_values(&attr.fields, env);
    if attr
        .fields
        .iter()
        .any(|field| span_text(env.src, field.name) == "because")
    {
        return;
    }
    env.diags.report(
        Diagnostic::error(
            code::E_TEST_OPTION_VALUE,
            "`#[NoMutate]` is given with no `because`",
        )
        .with_primary(attr.span, "no reason is given")
        .with_help("write the reason: `#[NoMutate(because: \"only formats a log line\")]`"),
    );
}

/// One `#[Bench]` payload, checked against [`BENCH_OPTIONS`], its reasons held to what
/// [`check_option_values`] holds a test's to.
pub(crate) fn check_bench_payload(fields: &[AnonObjectField], ctx: &Ctx<'_>, env: &mut Env<'_>) {
    crate::attributes::check_roster("Bench", BENCH_OPTIONS, fields, ctx, env);
    check_option_values(fields, env);
}

/// `rule:testing/runner-is-strict`'s reasons and retry count, held to a
/// value that says something: a `skip:` or `because:` that is empty states no
/// reason, and a `retries:` below 1 retries nothing. `rule:testing/a-test-has-a-wall-time-limit`'s
/// `timeout:` is read as `nvs.toml` reads a duration ([`timeout_nanos`]), and a zero limit would
/// fail every run. A `rule:testing/tags-and-shards-select-what-runs` tag that is empty is a label no
/// `--tag` can name. An `env:` key is a variable's name, so a list without keys, an empty name and
/// a name with a character other than a letter, a digit or `_` set no variable a program means to
/// read (`rule:testing/test-attribute`).
///
/// The roster checks each value's type and not its value, so this reads the
/// folded constants. A value of the wrong type is the roster's error already,
/// and folds to nothing here.
pub(crate) fn check_option_values(fields: &[AnonObjectField], env: &mut Env<'_>) {
    let string = env.interner.string();
    let int = env.interner.int();
    let tags = env.interner.array(string);
    for field in fields {
        let option = span_text(env.src, field.name).to_owned();
        let (fault, help) = match option.as_str() {
            "skip" | "because" => match crate::defaults::literal_default(&field.value, string, env)
            {
                Some(crate::defaults::ConstArg::Str(text)) if text.trim().is_empty() => (
                    "is empty, so it gives no reason",
                    "write the reason in the text, such as `\"needs a network\"`",
                ),
                _ => continue,
            },
            "retries" => match crate::defaults::literal_default(&field.value, int, env) {
                Some(crate::defaults::ConstArg::Int(count)) if count < 1 => (
                    "is below 1, so a failed test never runs again",
                    "write 1 or more. To run the test only once, remove `retries:` and `because:`",
                ),
                _ => continue,
            },
            "timeout" => match crate::defaults::literal_default(&field.value, string, env) {
                Some(crate::defaults::ConstArg::Str(text)) => match timeout_nanos(&text) {
                    Some(0) => (
                        "is zero, so the test always fails",
                        "write a duration longer than zero, such as `\"5s\"` or `\"250ms\"`",
                    ),
                    Some(_) => continue,
                    None => (
                        "is not a duration",
                        "write a number and a unit, such as `\"5s\"`, `\"250ms\"` or `\"2m\"`",
                    ),
                },
                _ => continue,
            },
            "tags" => match crate::defaults::eval_const_value(&field.value, tags, None, env) {
                Some(crate::defaults::ConstArg::Array(entries))
                    if entries.iter().any(|(_, tag)| {
                        matches!(tag, crate::defaults::ConstArg::Str(text) if text.trim().is_empty())
                    }) =>
                {
                    (
                        "has an empty tag, which `--tag` cannot select",
                        "write a word for each tag, such as `[\"slow\", \"db\"]`",
                    )
                }
                _ => continue,
            },
            "env" => match crate::defaults::eval_const_value(&field.value, tags, None, env) {
                Some(crate::defaults::ConstArg::Array(entries))
                    if entries.iter().any(|(name, _)| !is_env_name(name)) =>
                {
                    (
                        "has a key that is not a variable name",
                        "write each variable as a name and a value, such as \
                         `[\"APP_MODE\" => \"test\"]`. A name starts with a letter or `_`. \
                         It has only letters, digits and `_`",
                    )
                }
                _ => continue,
            },
            _ => continue,
        };
        env.diags.report(
            Diagnostic::error(code::E_TEST_OPTION_VALUE, format!("`{option}:` {fault}"))
                .with_primary(field.value.span, "this value")
                .with_help(help),
        );
    }
}

/// Whether `name` is an `env:` key a program can read back: an ASCII letter or `_`, then letters,
/// digits and `_`. A list's own keys, `"0"` onward, are not, which is how a list without keys is
/// refused.
fn is_env_name(name: &str) -> bool {
    let mut bytes = name.bytes();
    bytes
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic() || first == b'_')
        && bytes.all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}

/// `timeout:`'s text as nanoseconds, read the way `nvs.toml` reads `[limits] wall_time`
/// ([`nvs_config::Quantity::parse`]), so the two cannot disagree about what `"5s"` means.
/// `None` for text that is not a duration.
#[must_use]
pub fn timeout_nanos(text: &str) -> Option<u64> {
    let written = nvs_config::Setting::Text(text.to_owned());
    match nvs_config::Quantity::parse("timeout", nvs_config::Unit::Duration, &written) {
        Ok(nvs_config::Quantity::Nanos(nanos)) => Some(nanos),
        _ => None,
    }
}

/// `rule:testing/runner-is-strict`'s other half of the retry bullet: `retries:` requires `because:`.
///
/// The roster above cannot say this. An options bag admits each field on its
/// own and every one of them is optional, which is exactly what lets the bare
/// `#[Test]` parse — so a *dependency* between two of them is a rule about the
/// payload as a whole and is checked once it has been walked. It is the one
/// `rule:testing/runner-is-strict` bullet that is worth a diagnostic rather than a convention: a retry is
/// sometimes the right engineering call and always a claim about the world,
/// and the reason is what a reader of the attribute has in place of the run
/// that produced it.
fn check_retries_state_a_reason(fields: &[AnonObjectField], env: &mut Env<'_>) {
    let named = |option: &str| {
        fields
            .iter()
            .find(|field| span_text(env.src, field.name) == option)
    };
    let (Some(retries), None) = (named("retries"), named("because")) else {
        return;
    };
    env.diags.report(
        Diagnostic::error(
            code::E_TEST_RETRIES_WITHOUT_REASON,
            "`retries` is given with no `because`",
        )
        .with_primary(retries.span, "retried for no stated reason")
        .with_help(
            "a test that passes only after a retry is reported as flaky. Write the reason for \
             the retries: `#[Test(retries: 2, because: \"real DNS\")]`",
        ),
    );
}

/// One written `Core\Test::assertMatchesInline(…, "…")`, as `rule:testing/inline-snapshots`'s
/// `nvs test --update` needs it: **where the snapshot literal is**, which is
/// the one fact nothing at run time can supply.
///
/// A helper is called with a value and never with the expression that built
/// it, so `nvs_runtime::SnapshotMismatch` can only say what the snapshot *was*
/// and what it should have been. This row is the other half of that join, and
/// it is collected here rather than searched for in the source afterwards for
/// `rule:testing/inline-snapshots`'s own workflow's sake: a snapshot is written empty and filled by the
/// updater, and `""` occurs in every file.
#[derive(Clone, Debug)]
pub struct InlineSnapshot {
    /// The `$expected` literal's own span, delimiters included — exactly the
    /// bytes the updater replaces.
    pub span: Span,
    /// What that literal folds to. The join key, because it is the only part
    /// of the literal a run can see.
    pub expected: String,
    /// The `Class::method` this call is written inside, or `None` where it is
    /// not inside a method at all.
    ///
    /// Stamped by `crate::check::check_method` once the body has been
    /// walked, rather than read here: this is an *expression* walk and the
    /// declaration it is inside is not one of the things it is handed. It
    /// narrows the join to the test that produced the mismatch, which is what
    /// keeps two snapshots that both start out `""` tellable apart.
    pub owner: Option<String>,
}

/// `Core\Test::assertThrows`'s `$expected` is a `C::class` written at the
/// call, and `C` is a class of the `Throwable` tree
/// ([`code::E_ASSERT_THROWS_CLASS`], `rule:testing/assertions-are-typed`).
///
/// The parameter stays a `string`, since `C::class` is one
/// (`rule:types/class-reference`), so the check is here, at the written
/// argument, beside [`note_inline_snapshot`]. A string or a variable is
/// refused because a misspelt name would fail only when the test runs. A
/// class outside the tree is refused because nothing throws it. A
/// `static::class` is refused too, since its class is known only at run time.
/// A side that does not resolve was already reported by
/// `crate::expr::members::check_class_name_const`.
pub(crate) fn reject_unwritten_thrown_class(
    owner: &QName,
    member: &str,
    args: &nvs_syntax::ast::CallArgs,
    ctx: &Ctx<'_>,
    env: &mut Env<'_>,
) {
    if member != "assertThrows"
        || !owner.is_core()
        || owner.segment_count() != 2
        || owner.short_name() != "Test"
    {
        return;
    }
    let nvs_syntax::ast::CallArgs::List(list) = args else {
        return;
    };
    let named = list.iter().find(|arg| {
        arg.name
            .is_some_and(|name| span_text(env.src, name).trim_end_matches(':').trim() == "expected")
    });
    let positional = || list.iter().filter(|arg| arg.name.is_none()).nth(1);
    let Some(arg) = named.or_else(positional) else {
        return;
    };
    let class = match &arg.value.kind {
        nvs_syntax::ast::ExprKind::ClassNameConst { class }
            if !arg.spread && !matches!(class, nvs_syntax::ast::ClassTarget::StaticTy(_)) =>
        {
            class
        }
        _ => {
            env.diags.report(
                Diagnostic::error(
                    code::E_ASSERT_THROWS_CLASS,
                    "`Core\\Test::assertThrows` needs the error class written as `C::class`",
                )
                .with_primary(arg.value.span, "this is not a written `::class`")
                .with_help(
                    "write the class you expect, such as `RuntimeError::class`. The compiler \
                     then checks that the class exists and is an error class",
                ),
            );
            return;
        }
    };
    let Some(qname) = crate::expr::resolve_class(class, ctx, env) else {
        return;
    };
    // A name that is declared nowhere is `nvs_hir`'s `E0303` already.
    let declared = env.graph.get(&qname).is_some()
        || env.symbols.get(&qname).is_some()
        || qname.is_reserved_global_interface();
    if !declared || crate::expr::quals::is_throwable_shaped(&qname, env.signatures, env.graph) {
        return;
    }
    env.diags.report(
        Diagnostic::error(
            code::E_ASSERT_THROWS_CLASS,
            format!("`{qname}` is not an error class, so it is never thrown"),
        )
        .with_primary(
            arg.value.span,
            "`assertThrows` can never pass with this class",
        )
        .with_help(
            "name `Throwable` or a class that extends it, such as `RuntimeError::class` or \
             `LogicError::class`",
        ),
    );
}

/// The two operands of `Core\Test`'s four ordering members are a pair the
/// member's own operator can order (`rule:testing/assertions-are-typed`).
///
/// Both parameters are one type variable, which says nothing about order, so
/// the check is here, at the written arguments, with the operator's own
/// verdict and diagnostics
/// ([`crate::expr::operators::reject_unordered_pair`]). A type known only at
/// run time passes, as it does beside the operator, and the member throws
/// there. A `$limit` that is not a `$actual` was already reported as a type
/// mismatch, so it is not reported twice.
pub(crate) fn reject_unordered_arguments(
    owner: &QName,
    member: &str,
    args: &nvs_syntax::ast::CallArgs,
    arg_types: &[TypeId],
    slots: &[ArgSlot],
    env: &mut Env<'_>,
) {
    let op = match member {
        "assertGreaterThan" => BinaryOp::Gt,
        "assertGreaterThanOrEqual" => BinaryOp::GtEq,
        "assertLessThan" => BinaryOp::Lt,
        "assertLessThanOrEqual" => BinaryOp::LtEq,
        _ => return,
    };
    if !owner.is_core() || owner.segment_count() != 2 || owner.short_name() != "Test" {
        return;
    }
    let list = crate::expr::args::call_list(args);
    let filling = |param| {
        let index = slots
            .iter()
            .position(|slot| *slot == ArgSlot::Param(param))?;
        Some((list.get(index)?.value.span, *arg_types.get(index)?))
    };
    let (Some((actual_span, actual)), Some((limit_span, limit))) = (filling(0), filling(1)) else {
        return;
    };
    if !crate::expr::is_assignable(limit, actual, env.interner, env.graph, env.signatures) {
        return;
    }
    let span = actual_span.to(limit_span);
    crate::expr::operators::reject_unordered_pair(op, actual, limit, span, env);
}

/// The parameters of the `Core\Test` member `member` whose value a failure
/// prints, and whose declared type (`T` or `mixed`) admits a `secret`.
///
/// `assertNotNull` and `assertCount` are absent because they print no value,
/// and `assertContains` prints its needle alone. The text members are absent
/// because their parameter type refuses a `secret` already. `assertCalled`'s
/// `with` is an option, which [`reject_secret_assertion_argument`] reads on
/// its own.
fn printed_params(member: &str) -> &'static [usize] {
    match member {
        "assertSame"
        | "assertEquals"
        | "assertEqualsDeep"
        | "assertNotSame"
        | "assertNotEquals"
        | "assertGreaterThan"
        | "assertGreaterThanOrEqual"
        | "assertLessThan"
        | "assertLessThanOrEqual" => &[0, 1],
        "assertNull" | "assertMatchesInline" => &[0],
        "assertContains" => &[1],
        _ => &[],
    }
}

/// A `Core\Test` assertion refuses a `secret` value it would print
/// (`rule:security/secret-sinks-refuse`, `rule:testing/assertions-are-typed`).
///
/// A call-site rule for `quals::reject_secret_debug_argument`'s reason: `T` and
/// `mixed` both admit a `secret`, and the run time cannot tell one from plain
/// text. A `secret` property of an object is redacted in the message and is not
/// refused. `assertCalled`'s `with` is read off [`Env::secret_options`], because
/// a bag has no value of its own. A `...` argument may fill any parameter, so
/// one that contains a `secret` is refused.
///
/// One call is reported once, at its first such argument: the second operand is
/// typed against the first, so a plain literal beside a `secret` reads as one.
pub(crate) fn reject_secret_assertion_argument(
    owner: &QName,
    member: &str,
    args: &nvs_syntax::ast::CallArgs,
    arg_types: &[TypeId],
    slots: &[ArgSlot],
    env: &mut Env<'_>,
) {
    if !owner.is_core() || owner.segment_count() != 2 || owner.short_name() != "Test" {
        return;
    }
    let printed = printed_params(member);
    let bag = member == "assertCalled";
    if printed.is_empty() && !bag {
        return;
    }
    let list = crate::expr::args::call_list(args);
    for ((arg, &ty), slot) in list.iter().zip(arg_types).zip(slots) {
        if bag && let nvs_syntax::ast::ExprKind::AnonObject(fields) = &arg.value.kind {
            for field in fields {
                let name = span_text(env.src, field.name);
                if name.trim_end_matches(':').trim() == "with"
                    && env.secret_options.contains(&field.value.span)
                {
                    report_secret_assertion(member, field.value.span, env);
                    return;
                }
            }
            continue;
        }
        let prints = match slot {
            ArgSlot::Param(index) => printed.contains(index),
            ArgSlot::Spread(_) => !printed.is_empty(),
            ArgSlot::Unresolved => false,
        };
        if prints && crate::expr::type_contains_secret(ty, env.interner) {
            report_secret_assertion(member, arg.value.span, env);
            return;
        }
    }
}

/// [`reject_secret_assertion_argument`]'s one diagnostic.
fn report_secret_assertion(member: &str, span: Span, env: &mut Env<'_>) {
    env.diags.report(
        Diagnostic::error(
            code::E_SECRET_DEBUG_ARGUMENT,
            format!(
                "a `secret` value cannot be passed to `Core\\Test::{member}`, because a failed \
                 check prints it"
            ),
        )
        .with_primary(span, "this value is `secret`")
        .with_help(
            "to compare without printing, write `Core\\Test::assertTrue($actual == $expected)`. \
             To print the value anyway, call `Core\\Secret::reveal($value, \"reason\")` first",
        ),
    );
}

/// Records `rule:testing/inline-snapshots`'s row for a `Core\Test::assertMatchesInline` whose `$expected`
/// is a written literal, and does nothing for every other call.
///
/// The hook [`crate::expr::calls::infer_static_call`] reaches after the target
/// has resolved, beside the other rules that read a `Core` call's own written
/// arguments. A computed expectation records nothing rather than being
/// refused: the member's contract is a `string` and one built at run time is a
/// legal — if pointless — way to reach it, so what it loses is only the
/// ability to be rewritten, which the runner then says out loud.
pub(crate) fn note_inline_snapshot(
    owner: &QName,
    member: &str,
    args: &nvs_syntax::ast::CallArgs,
    env: &mut Env<'_>,
) {
    if member != "assertMatchesInline"
        || !owner.is_core()
        || owner.segment_count() != 2
        || owner.short_name() != "Test"
    {
        return;
    }
    let nvs_syntax::ast::CallArgs::List(list) = args else {
        return;
    };
    // `expected:` written by name fills the same parameter, and is read the
    // same way `crate::capability` reads its one — a spread is not a written
    // argument at all and leaves this call unrecorded.
    let named = list.iter().find(|arg| {
        arg.name
            .is_some_and(|name| span_text(env.src, name) == "expected")
    });
    let Some(arg) = named.or_else(|| {
        list.iter()
            .filter(|arg| !arg.spread && arg.name.is_none())
            .nth(1)
    }) else {
        return;
    };
    let declared = env.interner.intern(Ty::String);
    let Some(ConstArg::Str(expected)) = crate::defaults::literal_default(&arg.value, declared, env)
    else {
        return;
    };
    env.exprs.record_inline_snapshot(InlineSnapshot {
        span: arg.value.span,
        expected,
        owner: None,
    });
}

#[cfg(test)]
mod tests {
    use nvs_diagnostics::{Code, Diagnostics, SourceMap, code};
    use nvs_hir::resolve_file;
    use nvs_syntax::parse_file;

    use crate::ty::TypeInterner;

    /// The error codes of `body`, written in a method beside the classes the
    /// ordering test names.
    fn errors(body: &str) -> Vec<Code> {
        let src = format!(
            "<?nvs\n\
             class Price implements Comparable {{\n\
             \x20 function compareTo(self $other): int {{ return 0; }}\n\
             }}\n\
             class SalePrice extends Price {{}}\n\
             class Plain {{}}\n\
             class T {{\n\
             \x20 function m(mixed $any, string $text, ?int $maybe, float $ratio): void {{\n\
             \x20\x20 {body}\n\
             \x20 }}\n\
             }}\n"
        );
        let mut map = SourceMap::new();
        let file = map.add("t.nvs", &src);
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
            .iter()
            .filter(|diag| diag.is_error())
            .filter_map(|diag| diag.code)
            .collect()
    }

    /// Each ordering member takes the pairs its operator takes and refuses the
    /// rest at the arguments, with the operator's own code and once per call.
    // covers: Core\Test::assertGreaterThan, Core\Test::assertGreaterThanOrEqual
    // covers: Core\Test::assertLessThan, Core\Test::assertLessThanOrEqual
    #[test]
    fn ordering_members_refuse_a_pair_the_operator_cannot_order() {
        let pairs: [(&str, Option<Code>); 12] = [
            ("1, 2", None),
            ("$ratio, 0.5", None),
            ("true, false", None),
            ("$any, $any", None),
            ("$maybe, 3", None),
            ("new Price(), new Price()", None),
            ("limit: 2, actual: 1", None),
            ("$text, \"b\"", Some(code::E_ORDERING_HAS_NO_ROW)),
            (
                "limit: \"b\", actual: $text",
                Some(code::E_ORDERING_HAS_NO_ROW),
            ),
            ("[1], [2]", Some(code::E_ORDERING_HAS_NO_ROW)),
            (
                "new Plain(), new Plain()",
                Some(code::E_COMPARISON_REQUIRES_COMPARABLE),
            ),
            (
                "new Price(), new SalePrice()",
                Some(code::E_COMPARISON_REQUIRES_COMPARABLE),
            ),
        ];
        for member in [
            "assertGreaterThan",
            "assertGreaterThanOrEqual",
            "assertLessThan",
            "assertLessThanOrEqual",
        ] {
            for (args, wanted) in pairs {
                assert_eq!(
                    errors(&format!("Core\\Test::{member}({args});")),
                    Vec::from_iter(wanted),
                    "{member}({args})"
                );
            }
            // A `$limit` of another type is one type mismatch, not two errors.
            assert_eq!(
                errors(&format!("Core\\Test::{member}(1, $text);")).len(),
                1,
                "{member}"
            );
        }
    }
}
