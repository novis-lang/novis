//! Per-class property and method signatures — what property, method-call and
//! `new` expression typing read: `nvs_hir::members` checks only whether a
//! member *exists*, never what type it has, since that needs this crate's type
//! table.
//!
//! [`build_signatures`] walks a file once, ahead of any body-checking, the
//! same shape [`crate::check::check_program`] itself walks (mirroring
//! `nvs_hir::members`'s own two-pass split): a property's declared type and
//! a method's parameter/return types are lowered the same way
//! `check::check_method` lowers a method body's own parameters, into a
//! [`SignatureTable`] every method body is then checked against.
//! [`resolve_property`]/[`resolve_method`] look a name up on a class and,
//! failing that, walk its `extends`/`implements` ancestors via
//! [`nvs_hir::ClassGraph`] — the same ancestor walk
//! `nvs_hir::members::member_declared` already does for existence-only
//! checking.
//!
//! **A class constant declared with no annotation takes its type from the value
//! [`crate::consts`] folded it to**, and an ineligible value with no annotation
//! is `mixed` — [`ConstSig`] owns that rule.
//!
//! **A promoted constructor parameter is an ordinary property here**
//! (`rule:classes/promotion-is-constructor-only`): `record_promoted_properties`
//! records the type the parameter declares and the level its keyword names, so
//! [`property_visibility`] answers a `constructor(private int $x)` exactly as
//! it answers a written declaration and [`is_visible_from`] is reached for
//! both, while `nvs_hir::members`'s own table records the name for the
//! existence-only half. A keyword on any other method's parameter promotes
//! nothing and is refused (`reject_promotion_outside_constructor`).
//!
//! **A variadic parameter's slot holds the type of *each* trailing argument,
//! and the arity rule is [`MethodSig::variadic`] beside it.** A tail is not a
//! type of its own on this side: [`MethodSig::param_at`] matches every argument
//! from that position onward against the element, which is the check
//! [`crate::expr`] performs, so nothing here spells the tail's own `array<T>`.
//! The body is handed the one array the call site packed, and `crate::check` is
//! where that binding wraps the element type once.

use nvs_diagnostics::{Diagnostic, Diagnostics, SourceFile, Span, code};
use nvs_hir::{ClassGraph, QName, SymbolKind};
use nvs_stdlib::registry::{ParamText, Qual};
use nvs_syntax::ast::{
    ClassMember, ClassMemberKind, Modifier, NamespaceDecl, PropertyMember, Stmt, StmtKind, Type,
    TypeAtom, TypeKind, Visibility,
};
use rustc_hash::{FxHashMap, FxHashSet};
use std::sync::Arc;

use crate::lower::{lower_optional_type, lower_type};
use crate::ty::{Ty, TypeId};
use crate::{Ctx, Env, span_text, strip_sigil};

/// One method's own declared shape: its parameters' types, in declaration
/// order, and its return type. Never includes an inherited override —
/// walking through `extends`/`implements` to find one is [`resolve_method`]'s
/// job, not this type's.
#[derive(Clone, Debug)]
pub struct MethodSig {
    /// Each parameter's declared type (`mixed` for one written with none —
    /// already diagnosed elsewhere).
    ///
    /// This list and its five parallel lists ([`Self::param_names`],
    /// [`Self::inout`], [`Self::covariant`], [`Self::defaults`] and
    /// [`Self::param_text`]) are shared slices, because every resolved call
    /// keeps them ([`crate::expr_table::ResolvedCall`]). A call site takes six
    /// reference-count increments and no allocation, where it once copied six
    /// vectors. **Cost:** one refcount header per non-empty list per signature,
    /// 16 bytes each, and none per call.
    pub params: Arc<[TypeId]>,
    /// Each parameter's own name without the `$`, positionally — one entry per
    /// [`Self::params`] entry, for **every** signature this crate builds.
    ///
    /// There is no "nameless signature" case left to spell, and `rule:core-api/shape-rules` R2 is
    /// why: a `Core` row's names come from
    /// `nvs_stdlib::registry::CoreMethod::names` through [`crate::core_lib`],
    /// the synthesized `Throwable` constructor's from [`crate::error_lib`],
    /// and a reserved interface's from the rule that declares it
    /// ([`crate::iter_lib`]). So a `name:` that reaches no parameter is one
    /// refusal — `E_UNKNOWN_ARG_NAME` — wherever it is written, and a member
    /// taking no parameters names an empty list rather than nothing at all.
    ///
    /// Read it through [`Self::param_index`] rather than indexed directly, so
    /// the "a variadic tail cannot be filled by name" rule stays in one place.
    pub param_names: Arc<[String]>,
    /// Whether each parameter is declared `inout $x`, positionally — one entry per
    /// [`Self::params`] entry, read through [`Self::is_inout`] rather than
    /// indexed directly so the variadic rule stays in one place.
    ///
    /// A parallel list rather than a field on a per-parameter struct because
    /// every existing consumer reads [`Self::params`] positionally already
    /// (see [`Self::param_at`]), and an `inout` parameter is rare enough that
    /// turning one list of `TypeId`s into a list of `Param`s would rewrite
    /// every one of those call sites to buy nothing.
    pub inout: Arc<[bool]>,
    /// Whether each parameter is declared `covariant`, positionally, and
    /// **empty** for a signature that declares none, which is every signature
    /// but a user method's. Read through [`Self::is_covariant`]
    /// (`rule:classes/a-covariant-type-is-checked-where-a-value-enters`).
    pub covariant: Arc<[bool]>,
    /// Whether the last parameter is `...$x` — every argument from that
    /// position onward is checked against its type instead of requiring an
    /// exact count.
    pub variadic: bool,
    /// Each parameter's already-evaluated default, positionally — one entry
    /// per [`Self::params`] entry, `None` for a parameter a call must supply.
    /// [`crate::defaults`] owns what a default may be and why it is evaluated
    /// here rather than in the callee.
    ///
    /// One entry is present without making its parameter optional, and it is
    /// the only exception: a
    /// [`ConstArg::RequiredShape`](crate::defaults::ConstArg::RequiredShape)
    /// records `rule:core-api/shape-flattens-at-the-abi`'s per-field fills for a shape parameter a call
    /// must still write. That is why [`Self::required`] is the one reader
    /// allowed to answer "is this parameter optional" off this list.
    ///
    /// A parallel list for [`Self::inout`]'s reason, and read through
    /// [`Self::required`] rather than scanned at each call site.
    pub defaults: Arc<[Option<crate::defaults::ConstArg>]>,
    /// What the member does with each parameter's qualifier — `rule:security/unclassified-parameter-refuses-tainted`'s
    /// classification, positionally, and **empty** for a signature that is not
    /// a `Core` row.
    ///
    /// Empty rather than a vector of some default, because "unclassified" and
    /// "`Contagious`" are different answers: the judgement belongs to the
    /// registry row that wrote it ([`nvs_stdlib::registry::Qual`] holds the
    /// rule a class is classified by), and a user-declared method's parameters
    /// have never been classified at all. A `Core` row fills one entry per
    /// [`Self::params`] entry from `nvs_stdlib::registry::CoreTy::classification`,
    /// `None` where the parameter's type carries no mark.
    ///
    /// A parallel list for [`Self::inout`]'s reason, shared as [`Self::params`]
    /// is so a clone of the signature copies none of it, and read through
    /// [`Self::qual_at`] so the variadic rule stays in one place. The checker
    /// asks this question of a whole argument, so an options bag's entry is
    /// `None`, and one on an `array<…>` element is carried only when it is
    /// `Contagious`, `Launder` or `Neutral` — the registry's `classification`
    /// owns why. Each option's own mark is on its
    /// [`CoreShapeField::qual`](crate::ty::CoreShapeField::qual), and
    /// `crate::expr::args::check_options_arg` reads it.
    pub param_quals: Arc<[Option<Qual>]>,
    /// What each parameter's text names, positionally — `rule:programs/relative-paths-resolve-from-their-file`'s
    /// mark, read through [`Self::text_at`]. **Empty** means every parameter is
    /// [`ParamText::Plain`], which is the answer for every signature that
    /// marks nothing.
    ///
    /// A `Core` row fills it from `nvs_stdlib::registry::CoreMethod::param_text`;
    /// a user method marks a parameter [`ParamText::Path`] with `#[Core\Path]`.
    /// `crate::paths` is the one reader: it resolves a relative string literal
    /// written at a [`ParamText::Path`] parameter.
    pub param_text: Arc<[ParamText]>,
    /// The `Core` class whose row this is, and `None` for every other
    /// signature. A `tainted` argument refused at a [`Qual::Sink`] parameter
    /// reads it to name the launderers of that class
    /// (`crate::core_lib::sink_launderers`), and only once it is refused, so
    /// a call that checks costs nothing more.
    ///
    /// It stays out of [`Self::rare`] because every `Core` row has one, and
    /// a box per row would cost one allocation for each.
    pub core_class: Option<&'static str>,
    /// The facts only a generic `Core` row, an extension method or a few
    /// user methods have, and `None` for every other signature. Read through
    /// [`Self::rare`], which returns an empty [`RareSig`] for `None`, and
    /// written through [`Self::rare_mut`].
    ///
    /// They are boxed because a class's method map keeps a `MethodSig` in
    /// every bucket, empty or full, and these five fields were 112 bytes of
    /// its 248. **Cost:** one allocation for each signature that has one of
    /// them, and 104 bytes less for every signature, in every bucket.
    pub rare: Option<Box<RareSig>>,
    /// The declared return type (`mixed` if omitted).
    pub return_ty: TypeId,
    /// Whether the declaration writes `static` as its **return type** — late
    /// static binding (`rule:statements/static-is-a-member-modifier`), seen as
    /// a type rather than as a dispatch.
    ///
    /// `static` means the class the *call* named, which
    /// [`crate::lower::lower_type`] cannot intern: inside the body it has no
    /// choice but the declaring class, and that is sound there (every called
    /// class is one). At a call site the called class *is* known, so
    /// `crate::expr::calls` answers `Leaf` for `Leaf::make()` on a
    /// `Base::make(): static`, through [`Self::bound_to`] and
    /// [`Self::return_binds_static`]. This bit is the exact spelling alone,
    /// which an interface's implementor must keep (`E0404`).
    ///
    /// # Why the body is refused rather than the hole pinned
    ///
    /// Substituting the called class is only sound if the body actually
    /// produces one. `Base::make(): static { return new self(); }` type-checks
    /// against the declaring class and would then hand a `Leaf`-typed binding
    /// a `Base`; PHP raises a `TypeError` there at run time and Novis has no
    /// such check below the type system, so `crate::check` refuses the body
    /// instead (`E0741`). The three alternatives were weighed and each is
    /// worse: interning `static` as a *distinct* type is the principled fix
    /// and rewrites every consumer of a `TypeId`; setting this bit only for a
    /// body that provably forwards would weaken a call site silently, which
    /// `rule:types/declaration` exists to prevent; and accepting the hole would
    /// break that rule to keep the compiler simple, which no ordering allows.
    ///
    /// [`crate::expr_table::ResolvedCall`] deliberately keeps the *declared*
    /// return type rather than the substituted one: `nvs-ir` reads that record
    /// for a representation, and a class and its subclass erase to the same
    /// `Ty::Object`.
    pub returns_static: bool,
    /// Whether the return type binds `static` to the class a call names. True
    /// for every return [`Self::returns_static`] is true for, and also for a
    /// `?static`, a `static[]` or any other type [`static_use`] admits.
    /// `crate::check` holds the body to the same promise (`E0741`).
    pub return_binds_static: bool,
    /// Whether the declaration carries the `static` modifier — `rule:statements/static-is-a-member-modifier`'s
    /// one surviving meaning of the keyword.
    ///
    /// Recorded because a call's *shape* does not settle it: `parent::method()`
    /// and `self::method()` are written like a static call but invoke an
    /// instance method with the enclosing `$this` whenever the target is not
    /// static, which is how a subclass constructor reaches its parent's. A
    /// consumer that got this wrong would pass `null` where the callee expects
    /// a receiver.
    pub is_static: bool,
    /// Whether this is a `private` interface method (`rule:classes/interface-private-methods`) —
    /// declared with the `private` modifier inside an `interface`, not a
    /// `class`. Kept alongside [`Self::visibility`], which records the same
    /// keyword, because `rule:classes/interface-private-methods` is a *different* rule than `rule:core-api/written-visibility`'s
    /// level with the same name: a private interface method is not part of
    /// that interface's contract, so it is never reachable outside that
    /// interface's own method bodies, not even from an implementing class —
    /// and its diagnostic says so, which is why
    /// `crate::expr::members::check_method_visibility` reports it and stops
    /// rather than reporting both.
    pub interface_private: bool,
    /// `rule:core-api/written-visibility`'s level, as this declaration wrote it — `public` where
    /// nothing did, which is every synthesized and `Core`-installed method
    /// (only user source can write a keyword at all) and every user
    /// declaration `nvs_syntax::check_declarations` is already refusing with
    /// `E_MISSING_VISIBILITY`.
    ///
    /// Stored on the signature rather than in a side map the way
    /// [`ClassSignature::property_visibility`] is, because a method's
    /// signature is already the thing every call site holds: `resolve_method`
    /// hands back the declaring [`QName`] with it, and those two together are
    /// exactly what [`is_visible_from`] asks for.
    pub visibility: Visibility,
    /// Whether the declaration carries a *body* — false for an `abstract`
    /// method and for an interface method declared without a default
    /// (`rule:classes/interface-default-methods`).
    ///
    /// Recorded for the same reason [`Self::is_static`] is: the call site
    /// cannot see it. A call resolving to a bodiless declaration has no
    /// compiled function to name, so it must dispatch on the receiver's
    /// runtime class instead — which is exactly what an interface default
    /// method calling back into the contract it declares
    /// (`$this->name()` inside `Greets::greet`) does.
    pub has_body: bool,
    /// Whether the declaration's body holds a `yield`, so a call returns a
    /// generator's state object (`rule:iteration/generators`). `false` for every
    /// signature that is not a user-declared method with a body.
    ///
    /// Recorded because a call site's type cannot say it: a generator returns an
    /// `Iterator<T>`, which a program's own classes implement too. The one reader
    /// is `crate::expr::members::reject_generator_clone`.
    pub generator: bool,
}

/// A signature's rare facts, kept behind [`MethodSig::rare`]. Every field's
/// empty value is what a signature without the box has.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RareSig {
    /// Which parameters carry `#[Core\Router\Target]` and
    /// `#[Core\Router\Params]` (`rule:routing/a-route-target-parameter-is-checked-like-a-link`),
    /// read by [`crate::route_params::declared_slots`]. `None` for every
    /// signature that marks no `Target`, which is every signature but some
    /// user methods'. A `Core` row never carries either mark.
    ///
    /// It is read off the signature a call resolves to, as
    /// [`MethodSig::param_text`] is, so an override neither inherits nor needs it.
    pub route_slots: Option<crate::route_params::RouteSlots>,
    /// The type parameters a **call site** must write, in the order its
    /// `<...>` list binds them — `["T"]` for `Core\Json::decodeAs<T>`, and
    /// empty for everything else.
    ///
    /// Only a `Core` member registered through [`crate::core_lib`] can have
    /// any: `rule:types/declaration` parks user-declared generics, so
    /// [`build_signatures`] always writes an empty list here. It is *not* the
    /// list of every variable the signature mentions — an inferred one
    /// ([`nvs_stdlib::registry::CoreTy::Var`]) is bound from an argument's
    /// type and is deliberately not writable, so the two kinds are separated
    /// at the registry and stay separated here.
    /// Each name is shared, so a call's bindings copy no text.
    pub type_params: Vec<std::sync::Arc<str>>,
    /// Each bounded inferred variable and the type it must fit — `("T",
    /// int|float|decimal)` for `Core\Math::abs`, and empty for everything
    /// else. `nvs_stdlib::registry::CoreTy::Bounded` owns the rule;
    /// `crate::expr::args`' `check_generic_args` applies it after binding.
    pub type_bounds: Vec<(std::sync::Arc<str>, TypeId)>,
    /// What a call answers when an argument at a [`Qual::Contagious`]
    /// parameter carried `tainted`, when the signature says so itself; `None`
    /// answers `crate::expr::quals::tainted_result` of [`MethodSig::return_ty`].
    ///
    /// A `Core` member that decodes a document into its written class writes
    /// that class (`crate::core_lib`'s `decodes_a_document`), and the decode
    /// site carries the mark into the class's text fields.
    ///
    /// An extension method writes one too, a built-in component's engine
    /// included (`rule:security/extension-contagion`): its declared return with
    /// `tainted` on every `string` and `bytes`, the fields of a shape included,
    /// which `tainted_result` does not reach into.
    /// `crate::ext_lib` owns why a shape is reached there and nowhere else, and
    /// leaves it `None` for a return with no `string` or `bytes` in it, which
    /// refuses a `tainted` argument as every such signature does. A `Some`
    /// admits one (`crate::expr::quals::admits_tainted_argument_at`).
    pub contagious_return: Option<TypeId>,
    /// Which parameters bind `static` to the class a call names, positionally,
    /// and **empty** when none does. [`static_use`] decides each one, and
    /// [`MethodSig::bound_to`] applies them at a call.
    pub params_bind_static: Vec<bool>,
}

/// What [`MethodSig::rare`] returns for a signature with no box.
static NO_RARE: RareSig = RareSig {
    route_slots: None,
    type_params: Vec::new(),
    type_bounds: Vec::new(),
    contagious_return: None,
    params_bind_static: Vec::new(),
};

impl RareSig {
    /// This set in a box, or `None` when every field is empty, so a
    /// signature without a rare fact allocates nothing.
    #[must_use]
    pub fn boxed(self) -> Option<Box<Self>> {
        (self != NO_RARE).then(|| Box::new(self))
    }
}

impl MethodSig {
    /// The signature's rare facts, empty when it has none.
    #[must_use]
    pub fn rare(&self) -> &RareSig {
        self.rare.as_deref().unwrap_or(&NO_RARE)
    }

    /// The signature's rare facts to write, boxed on the first write.
    pub fn rare_mut(&mut self) -> &mut RareSig {
        self.rare.get_or_insert_with(Box::default)
    }

    /// How many arguments a call must supply — the number of leading
    /// parameters with no [`Self::defaults`] entry.
    ///
    /// Derived rather than stored so it cannot disagree with `defaults`.
    /// `E_PARAM_DEFAULT_ORDER` makes "leading" exact: a required parameter
    /// after an optional one is refused at the declaration, so the two are
    /// never interleaved and this count is also the index of the first
    /// optional parameter.
    ///
    /// A **variadic** tail never counts, whatever its `defaults` entry says:
    /// `...$rest` already accepts zero arguments, so it carries no default to
    /// be optional *by*, and counting it would make every call to
    /// `Core\Str::format` look one argument short.
    ///
    /// A [`ConstArg::RequiredShape`](crate::defaults::ConstArg::RequiredShape)
    /// entry does not end the leading run either: `rule:core-api/shape-flattens-at-the-abi`'s fill list is
    /// a property of the parameter's *type* — what a written literal's missing
    /// keys pass — and a parameter that carries one is written at every call
    /// site. `Self::defaults`' own docs name this as its one exception.
    #[must_use]
    pub fn required(&self) -> usize {
        let leading = self
            .defaults
            .iter()
            .take_while(|default| {
                matches!(
                    default,
                    None | Some(crate::defaults::ConstArg::RequiredShape(_))
                )
            })
            .count();
        match self.variadic {
            true => leading.min(self.params.len().saturating_sub(1)),
            false => leading,
        }
    }

    /// The parameter type at `index`, following the variadic rule: every
    /// argument from the last parameter's position onward is checked against
    /// that parameter's own type. `None` for an index past a non-variadic
    /// signature's parameters, which the arity check has already reported.
    #[must_use]
    pub fn param_at(&self, index: usize) -> Option<TypeId> {
        if self.variadic && index >= self.params.len().saturating_sub(1) {
            return self.params.last().copied();
        }
        self.params.get(index).copied()
    }

    /// The index a `name:` argument fills, or `None` where the name reaches
    /// no parameter a call may fill by name.
    ///
    /// The variadic tail is deliberately excluded: it is one `array<T>` built
    /// at the call site out of the arguments written into it, so a name has
    /// nowhere to be recorded there — which is the one reason a name that *is*
    /// in [`Self::param_names`] still answers `None`.
    #[must_use]
    pub fn param_index(&self, name: &str) -> Option<usize> {
        let index = self.param_names.iter().position(|p| p == name)?;
        let fillable = match self.variadic {
            true => self.params.len().saturating_sub(1),
            false => self.params.len(),
        };
        (index < fillable).then_some(index)
    }

    /// Whether the parameter at `index` is declared `inout $x`, following the same
    /// variadic rule [`Self::param_at`] does — every argument from a variadic
    /// parameter's position onward binds the way that parameter declares.
    /// `false` for an index past a non-variadic signature's parameters, which
    /// the arity check has already reported.
    #[must_use]
    pub fn is_inout(&self, index: usize) -> bool {
        if self.variadic && index >= self.inout.len().saturating_sub(1) {
            return self.inout.last().copied().unwrap_or(false);
        }
        self.inout.get(index).copied().unwrap_or(false)
    }

    /// Whether the parameter at `index` is declared `covariant`, the same way
    /// [`Self::is_inout`] reads `inout`. `false` for every parameter of a
    /// signature whose [`Self::covariant`] is empty.
    #[must_use]
    pub fn is_covariant(&self, index: usize) -> bool {
        if self.variadic && index >= self.covariant.len().saturating_sub(1) {
            return self.covariant.last().copied().unwrap_or(false);
        }
        self.covariant.get(index).copied().unwrap_or(false)
    }

    /// `rule:security/unclassified-parameter-refuses-tainted`'s classification of the parameter an argument at `index`
    /// fills — `None` where this signature is not a `Core` row, or where that
    /// parameter's type carries no classification.
    ///
    /// The variadic rule is [`Self::is_inout`]'s: every argument from the
    /// tail's position onward fills the tail, so it answers the tail's own
    /// classification rather than nothing at all.
    #[must_use]
    pub fn qual_at(&self, index: usize) -> Option<Qual> {
        if self.variadic && index >= self.param_quals.len().saturating_sub(1) {
            return self.param_quals.last().copied().flatten();
        }
        self.param_quals.get(index).copied().flatten()
    }

    /// Whether a `tainted` argument reaches this call's result from anywhere
    /// inside it: a shape's field, an object's property or `mixed`
    /// (`rule:security/extension-contagion`). That is an extension method
    /// whose result has text in it, the one signature that writes its own
    /// [`RareSig::contagious_return`] and is not a `Core` row. Its native code
    /// builds the result from everything it was handed, so a contagious
    /// argument is read with the classifier's full answer
    /// (`crate::expr::args`' `carries_contagion`), and admitted with the same
    /// reach (`crate::expr::quals::untainted_toward`). A `Core` row reads
    /// an argument only as far as its own row says.
    #[must_use]
    pub fn reads_whole_arguments(&self) -> bool {
        self.core_class.is_none() && self.rare().contagious_return.is_some()
    }

    /// What the text of the parameter filled by argument position `index`
    /// names — [`Self::param_text`]'s entry, with a variadic tail answering for
    /// every position from its own onward, and [`ParamText::Plain`] wherever
    /// the vector says nothing.
    #[must_use]
    pub fn text_at(&self, index: usize) -> ParamText {
        if self.variadic
            && !self.param_text.is_empty()
            && index >= self.param_text.len().saturating_sub(1)
        {
            return self.param_text.last().copied().unwrap_or_default();
        }
        self.param_text.get(index).copied().unwrap_or_default()
    }

    /// Whether any parameter is declared `inout $x` — the cheap test a call site
    /// runs before doing any by-reference work at all.
    #[must_use]
    pub fn has_inout(&self) -> bool {
        self.inout.iter().any(|&r| r)
    }

    /// Whether this signature mentions a type variable anywhere — the test
    /// that decides whether a call site needs [`crate::generics`] at all.
    /// Always false for a user-declared signature: `rule:types/declaration` parks
    /// user-declared generics, so only a `Core` member registered through
    /// [`crate::core_lib`] can answer true.
    #[must_use]
    pub fn is_generic(&self, interner: &crate::ty::TypeInterner) -> bool {
        self.params
            .iter()
            .chain(std::iter::once(&self.return_ty))
            .any(|id| crate::generics::mentions_type_var(*id, interner))
    }

    /// This signature with `bindings` applied to every parameter and to the
    /// return type — see [`crate::generics`] for the binding rule and for why
    /// an unbound variable becomes `mixed`.
    #[must_use]
    pub(crate) fn substituted(
        self,
        bindings: &crate::generics::Bindings,
        interner: &mut crate::ty::TypeInterner,
    ) -> Self {
        let mut out = Self {
            params: self
                .params
                .iter()
                .map(|id| crate::generics::substitute(*id, bindings, interner))
                .collect(),
            return_ty: crate::generics::substitute(self.return_ty, bindings, interner),
            ..self
        };
        if let Some(rare) = out.rare.as_deref_mut()
            && let Some(id) = rare.contagious_return
        {
            rare.contagious_return = Some(crate::generics::substitute(id, bindings, interner));
        }
        out
    }

    /// This signature as a call on `called` sees it, when `declaring` declares
    /// it: each position that binds `static` has the declaring class replaced
    /// by `called` ([`bind_static`]). A variadic tail's one entry covers every
    /// trailing argument, because [`Self::params`] holds the element type.
    #[must_use]
    pub(crate) fn bound_to(
        &self,
        declaring: &QName,
        called: TypeId,
        interner: &mut crate::ty::TypeInterner,
    ) -> Self {
        let mut out = self.clone();
        let binds_static = &self.rare().params_bind_static;
        if binds_static.iter().any(|binds| *binds) {
            out.params = self
                .params
                .iter()
                .zip(binds_static.iter().chain(std::iter::repeat(&false)))
                .map(|(ty, binds)| {
                    if *binds {
                        bind_static(*ty, declaring, called, interner)
                    } else {
                        *ty
                    }
                })
                .collect();
        }
        if self.return_binds_static {
            out.return_ty = bind_static(self.return_ty, declaring, called, interner);
        }
        out
    }

    /// Whether any position of this signature binds `static` at a call.
    #[must_use]
    pub fn binds_static(&self) -> bool {
        self.return_binds_static || self.rare().params_bind_static.iter().any(|b| *b)
    }
}

/// Which of a property's two `rule:classes/property-hooks` hooks a declaration actually
/// writes with a body. A property with neither has no entry in
/// [`ClassSignature::hooked_properties`] at all.
///
/// # Every hooked property is still *backed*
///
/// PHP 8.4 splits hooked properties into "backed" (some hook body mentions
/// `$this->thatSameProperty`, so the slot is kept) and "virtual" (no hook
/// mentions it, so the slot is dropped). Novis keeps the slot either way —
/// [`crate::layout`] gives every declared property a slot, hooked or not —
/// which is why nothing here records backedness. The trade is one machine
/// word per instance for a property whose hooks never touch storage, bought
/// against an AST walk over every hook body, a second layout rule, and a
/// second legality rule for what a hook body may say. AGENTS.md's priority
/// ordering puts simplicity above footprint and names exactly this shape of
/// trade; the word is per *instance* of a class that declares a virtual
/// hooked property, so it is O(in-flight objects), not O(traffic).
///
/// The observable consequence is that a hooked property always has somewhere
/// to store: `$this->p = v` inside the declaring class stores into that slot
/// and a `get` hook reading `$this->p` sees it, whether or not PHP would
/// have called the property virtual. From *outside* the declaring class a
/// `get`-only property is read-only — `expr::assign`'s
/// `reject_get_only_hook_write` owns that rule and why it is scope-shaped
/// rather than backedness-shaped, which is the one place `rule:classes/property-hooks`'s
/// "same as PHP 8.4" is narrower than PHP.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PropertyHooks {
    /// A `get` hook with a body is declared.
    pub get: bool,
    /// A `set` hook with a body is declared.
    pub set: bool,
}

/// The label the compiled function for `class`'s `$name` property hook is
/// emitted under — `Ns\Class::$prop::get`.
///
/// Spelled here rather than at either end so a hook's *definition* (recorded
/// by [`crate::check`] through `ExprTypeTable::record_method`) and its *call*
/// site (`ExprInfo::HookedProperty`) agree by construction, exactly the
/// reason `ExprTypeTable::method_label` exists for an ordinary method. The
/// `$` is what keeps a hook label out of any method's namespace: a class name
/// never contains `::`, so `A::$b::get` can only ever be a hook.
#[must_use]
pub fn hook_label(class: &QName, name: &str, kind: nvs_syntax::ast::PropertyHookKind) -> String {
    let accessor = match kind {
        nvs_syntax::ast::PropertyHookKind::Get => "get",
        nvs_syntax::ast::PropertyHookKind::Set => "set",
    };
    format!("{class}::${name}::{accessor}")
}

/// The label of an accessor `nvs-ir` compiles for a stored property an
/// `extend` block adds (`rule:classes/an-added-property-lives-in-one-hidden-slot`):
/// `Block::$p::get#entry`. It reads or writes the property's entry in its
/// object's added slot. A hook written in the block keeps its [`hook_label`],
/// so the two never share a label.
#[must_use]
pub fn entry_label(block: &QName, name: &str, kind: nvs_syntax::ast::PropertyHookKind) -> String {
    format!("{}#entry", hook_label(block, name, kind))
}

/// The declaring class's label back out of a [`hook_label`] — `Ns\Class` for
/// `Ns\Class::$prop::get`. `None` for any string that is not a hook label.
///
/// The inverse lives beside the spelling for the same reason the spelling is
/// centralised at all: `nvs-ir` has to name the field a `set => expr;` hook
/// stores into, and it holds the hook's label but has no `QName` machinery of
/// its own to rebuild one from. Splitting here keeps both halves of the
/// format in one file, so a change to it cannot leave the two disagreeing.
#[must_use]
pub fn hook_label_class(label: &str) -> Option<&str> {
    let (class, rest) = label.split_once("::$")?;
    (rest.ends_with("::get") || rest.ends_with("::set")).then_some(class)
}

/// One class/interface/enum's own directly-declared property types and
/// method signatures — never anything pulled in via `extends`/`implements`;
/// walking those is [`resolve_property`]/[`resolve_method`]'s job, done at
/// check time.
#[derive(Clone, Debug, Default)]
pub struct ClassSignature {
    /// Instance property types, keyed by name with the `$` sigil stripped.
    pub properties: FxHashMap<Arc<str>, TypeId>,
    /// This declaration's own properties' **read** visibility (`rule:core-api/asymmetric-visibility-is-a-pair`:
    /// the plain keyword of an asymmetric pair is the read half, and
    /// `private(set)`'s write half is a separate rule this map does not
    /// model). Read through [`property_visibility`], never directly — a
    /// property with no entry is `public`, which is what a `Core` class
    /// installed through [`SignatureTable::seed_class`] and every synthesized
    /// declaration is, since only user source can write a level at all.
    pub property_visibility: FxHashMap<String, Visibility>,
    /// This declaration's own properties that write a `(set)` half, such as
    /// `public private(set)`, by name. Read through
    /// [`property_set_visibility`]. A write through a union of classes
    /// compares it across the classes
    /// (`rule:types/a-member-every-class-of-a-union-declares`).
    pub property_set_visibility: FxHashMap<String, Visibility>,
    /// This declaration's own properties that carry an `rule:classes/property-hooks` hook
    /// block, by name — see [`PropertyHooks`]. A property with no hooks, or
    /// whose hooks are all bodiless (an abstract hook in an interface), is
    /// absent.
    pub hooked_properties: FxHashMap<String, PropertyHooks>,
    /// This declaration's own properties that carry a written `= expr`
    /// default, already evaluated into the constant every fresh instance's
    /// slot is written with — name and value, in declaration order.
    ///
    /// Own properties only, exactly like every other map here: an inherited
    /// property's default belongs to the class that declared it, and the two
    /// are joined against the flattened slot order in `nvs_ir::lower`, which
    /// is the one place both this table and `crate::layout`'s slots are in
    /// hand. `crate::defaults` owns what a default may be and where it ends up
    /// at run time; a `static` property is excluded, since it occupies no
    /// instance slot for anything to be written into — it takes
    /// [`Self::static_properties`] instead.
    pub property_defaults: Vec<(String, crate::defaults::ConstArg)>,
    /// This declaration's own `static` properties — **every one of them**, in
    /// declaration order, each with its evaluated initializer.
    ///
    /// Separate from [`Self::property_defaults`] because the two are joined
    /// against different things: an instance default is written into a slot of
    /// the flattened *layout*, and a static's is materialized once per request
    /// into `nvs_runtime::Ctx`'s own slot vector (that module's docs own the
    /// lifetime). A static property is never inherited into a second slot —
    /// `Sub::$count` and `Base::$count` are the one storage PHP makes them —
    /// so this is read per declaring class and never flattened.
    ///
    /// Every static appears, initializer or not: this is what `nvs_ir::lower`
    /// enumerates the program's slots from, so a static missing here has no
    /// storage at all. A `None` initializer is one `rule:classes/definite-property-initialization` required no
    /// default of — a nullable or `lateinit` static — and its slot starts each
    /// request at `null`, the same "an absent default is the zeroed slot"
    /// convention an instance property already has.
    pub static_properties: Vec<(String, Option<crate::defaults::ConstArg>)>,
    /// Method signatures, keyed by method name. A resolved call shares the key
    /// ([`crate::expr_table::ResolvedCall::method`]), so it copies no name.
    /// **What it spends:** a 16-byte reference-count header per declared method.
    pub methods: FxHashMap<Arc<str>, MethodSig>,
    /// This declaration's own properties that `rule:classes/definite-property-initialization` requires a
    /// constructor to definitely assign: non-nullable (`TypeInterner::is_nullable`
    /// is false), no inline default, and a backing slot something reads. A
    /// hooked property's slot is read when it has no `get` hook, or when a hook
    /// names `$this->prop` other than as an `=` target; a property whose hooks
    /// compute its value reads none. A `lateinit` property is
    /// also excluded (`rule:classes/lateinit-restrictions`: it is exempt from this obligation by
    /// design, not merely by accident of shape). Name, declaration span, in
    /// declaration order.
    pub required_properties: Vec<(String, Span)>,
    /// The hooked properties in [`Self::required_properties`] only because
    /// this declaration writes a `set` hook and no `get` hook, so a plain read
    /// reads the slot. [`own_required_properties`] drops one whose ancestor
    /// declares a `get` hook for it, since that hook is what a read runs.
    pub read_without_get: FxHashSet<String>,
    /// This declaration's own properties declared `lateinit` (`rule:classes/lateinit-restrictions`),
    /// by name. Never includes one pulled in from an `extends`/`implements`
    /// ancestor — `crate::lateinit` walks those in.
    pub lateinit_properties: FxHashSet<String>,
    /// This declaration's own properties declared `readonly` (`rule:classes/lateinit-restrictions`),
    /// by name, a promoted constructor parameter's included. Own properties
    /// only, like every other map here: the modifier is written where the
    /// property is declared, so [`property_is_readonly`] asks this of the
    /// declaring class [`resolve_property_owned`] found and never of the class
    /// a write happened to name.
    pub readonly_properties: FxHashSet<String>,
    /// Whether the declaration was written `final` — no class may name it as
    /// its superclass ([`class_is_final`]).
    pub is_final: bool,
    /// This declaration's own methods written `final`, by name — no subclass
    /// may redeclare one ([`method_is_final`]).
    ///
    /// A set beside [`Self::methods`] rather than a flag on [`MethodSig`] for
    /// the reason [`Self::readonly_properties`] is one: the modifier is a fact
    /// about the *declaration*, asked only where a subclass's own member is
    /// being weighed against its ancestors', while a `MethodSig` is what every
    /// call site matches arguments against and is built by four seeding
    /// modules that have no modifier to report.
    pub final_methods: FxHashSet<String>,
    /// This declaration's own `implements` entries, in source order, each
    /// with the concrete type arguments it fixed (`rule:iteration/concrete-generic-implements`). Empty
    /// arguments for every interface but `Iterable`/`Iterator`, which is
    /// every interface in the language today except those two.
    ///
    /// [`nvs_hir::ClassGraph`] already records *which* interfaces a class
    /// implements, and is the right table for a reachability question. This
    /// one exists because the arguments need [`TypeId`]s, which `nvs-hir` has
    /// no interner for — so a question like "what does a `foreach` over a
    /// `Counter` yield" is answered here and the plain "does `Counter` reach
    /// `Iterable` at all" stays there.
    pub implements: Vec<(QName, Vec<TypeId>)>,
    /// This declaration's own instance methods whose whole body is
    /// `return $this->p;`, each with the name of `p`. The instance call reads
    /// it to record the property read a direct call of one is lowered as
    /// (`crate::expr_table::ResolvedCall::reads_property`).
    pub property_getters: FxHashMap<String, String>,
    /// This declaration's own class constants (`rule:classes/no-free-functions-or-constants`),
    /// by name — the type a *read* of one answers with, and the value that
    /// read is emitted as. Own declarations only, exactly like every other map
    /// here; [`resolve_const`] walks the ancestors.
    pub constants: FxHashMap<String, ConstSig>,
    /// Whether this class is a loaded extension's, seeded by [`crate::ext_lib`] from its manifest.
    /// A call to one of its methods is a call of the export's trampoline, not of a compiled
    /// Novis function ([`crate::expr_table::ResolvedCall::extension`]).
    pub extension: bool,
    /// On a built-in component's manifest class, the component's name and the class's card,
    /// which names the public class a program calls instead. A call to it from outside the
    /// component's own Novis source does not compile
    /// (`rule:packaging/a-components-engine-class-is-internal`).
    pub engine: Option<(String, String)>,
    /// On a loaded extension's manifest class, the capabilities its manifest's `requests` imply,
    /// in [`nvs_config::Cap::ALL`]'s order. A call to any of its methods needs each of them on the
    /// calling namespace's `[grants]` line (`rule:security/extension-grants-are-an-intersection`).
    pub requests: Vec<nvs_config::Cap>,
    /// On an `extend` block's entry, the type it adds members to
    /// (`rule:classes/an-extend-block-adds-members-to-a-type`). A call of an
    /// added member carries it as [`crate::expr_table::ResolvedCall::added_to`].
    pub added_to: Option<QName>,
    /// On an `extend` block's entry for a generic `Core` class, the names
    /// the block binds the class's type parameters to, in order. A call
    /// substitutes the receiver's type arguments for them.
    pub added_params: Vec<String>,
    /// On an `extend` block's entry, each stored property it adds, in the
    /// order the block declares them. A stored added property's index in its
    /// object's added slot counts these (`crate::extend::added_index`).
    pub added_stored: Vec<String>,
}

/// What the whole program says about one declaration, which the declaration
/// alone cannot: the marks [`mark_program`] writes once every file is
/// collected, and an interface's default methods, which a test double may
/// override.
///
/// A [`SignatureTable`] keeps them beside its [`ClassSignature`]s, never in
/// one. So a folded table shares each file's signatures with the file's part
/// and copies none to mark it.
#[derive(Clone, Debug, Default)]
pub(crate) struct Marks {
    /// This declaration's own method names that some *subtype* redeclares —
    /// the set that decides whether `$obj->m()` can be bound to a compiled
    /// label at all, or has to dispatch on the receiver's runtime class.
    ///
    /// Filled by [`mark_overridden_methods`] once the whole table is
    /// collected, because the question is about declarations this one has
    /// never heard of: a class cannot know who extends it. Empty for the
    /// overwhelming majority of classes, which is the point — an
    /// instance call only pays for a name lookup where the language
    /// actually admits two answers (`nvs_ir::ir::InstKind::CallVirtual`).
    pub overridden_methods: FxHashSet<Arc<str>>,
    /// This declaration's own constant names that some *subtype* declares
    /// again: the set that decides whether a `static::NAME` that resolves to
    /// this declaration is inlined as its value, or reads the called class's
    /// table at run time.
    ///
    /// Filled by [`mark_overridden_methods`] beside the method set, for the same
    /// reason: a class cannot know who extends it.
    pub redeclared_constants: FxHashSet<String>,
    /// For each method name a receiver of this class can call, the one class
    /// whose body every instantiable class at or below this one runs, or
    /// `None` where two of them run different bodies or one runs none.
    ///
    /// Filled by [`mark_sole_bodies`] once the whole table is collected. A
    /// name no instantiable class at or below this one answers is absent. A
    /// call site asks it through [`SignatureTable::sole_body`] for the
    /// receiver's static class, so an override in a sibling class leaves a
    /// call through this class direct. **What it spends:** one map entry for
    /// each class and each method name it can answer, while compiling only.
    /// Each key shares the declaring signature's own method name.
    pub sole_bodies: FxHashMap<Arc<str>, Option<QName>>,
}

/// One class constant, as a **read** of it sees it: the type
/// `Class::CONST` answers with, and the value it is emitted as.
///
/// Collected here rather than in [`crate::consts`] because both halves need
/// the interner, and [`crate::consts::build_const_table`] deliberately runs
/// before the first annotation is interned — `rule:types/constant-in-type-position`'s `Foo::TYPE_A` in
/// *type* position is folded there, out of the written literal alone, and that
/// pass has to be complete before this one begins. So the two tables answer
/// two different questions about the same declaration and neither is a copy of
/// the other: that one holds what the written value folds to, this one holds
/// what the declaration's own annotation says a use of it *is*.
#[derive(Clone, Debug)]
pub struct ConstSig {
    /// The constant's declared type.
    ///
    /// The written annotation where there is one — a class constant's type is
    /// optional per PHP 8.3 and [`nvs_syntax`] accepts it absent, so the other
    /// two rows are not hypothetical. With none written, the type of the value
    /// [`crate::consts`] folded it to, which is the closest thing to a
    /// declaration the source contains; and `mixed` where that fold produced
    /// [`crate::consts::ConstValue::Ineligible`], since an `array` or object
    /// constant has no type this table could name.
    pub ty: TypeId,
    /// The constant's value, already placed in [`Self::ty`] by
    /// [`crate::defaults::eval_const_value`] — which is
    /// [`crate::defaults::literal_default`], the same routine that places a
    /// property default in its own declared type, plus the array literal a
    /// constant may be and a default may not. So `const uint MAX = 3;` yields a
    /// [`crate::defaults::ConstArg::Uint`] rather than an `Int` for `nvs-ir` to
    /// emit at the wrong representation, and `const array<int> ROWS = [1, 2];`
    /// yields the [`crate::defaults::ConstArg::Array`] `nvs-ir` lowers to one
    /// `nvs_ir::ir::InstKind::ArrayNew`.
    ///
    /// `None` for a value with no constant form at all — a *nested* reference
    /// to another class's constant, an enum case, or `Foo::class`, none of
    /// which has a constant emitter. A read of one is
    /// `code::E_CLASS_CONST_NO_CONSTANT_FORM`, reported by
    /// [`crate::expr::members`] so that `nvs-ir`'s `ClassConstAccess` arm is
    /// never reached with nothing to lower.
    pub value: Option<crate::defaults::ConstArg>,
    /// Whether the declaration already reported that its value does not have
    /// its type (`reject_const_value_of_another_type`). A read of such a
    /// constant is then not a second diagnostic about the same mistake.
    pub refused: bool,
    /// The written visibility, `public` where none is written.
    /// [`crate::expr::members`] checks a read against it with
    /// [`is_visible_from`], as it checks a property.
    pub visibility: Visibility,
}

/// The member lookups of the file a partial check is walking on this thread,
/// while it records, and the address of the [`SignatureTable`] they are
/// recorded for. Every lookup goes through [`resolve_method_ref`],
/// [`resolve_property_owned`] or [`resolve_const_owned`], so recording there
/// sees every one without a caller passing anything.
///
/// It lives with the thread and not in the table, because the language
/// server's workers read one table at once (`crate::partial::Signatures`), and
/// each records the lookups of its own walk. A lookup in another table on the
/// same thread records nothing, as it did when each table kept its own.
/// **Cost:** one thread-local read per lookup, and nothing kept.
struct Recording {
    table: std::cell::Cell<usize>,
    uses: std::cell::RefCell<Option<nvs_hir::Uses>>,
}

thread_local! {
    static RECORDING: Recording = const {
        Recording {
            table: std::cell::Cell::new(0),
            uses: std::cell::RefCell::new(None),
        }
    };
}

/// A table is read by every worker of the language server at once.
const _: () = {
    const fn shared<T: Send + Sync>() {}
    shared::<SignatureTable>();
};

/// Every declaration's own [`ClassSignature`], keyed by its [`QName`].
///
/// The native declarations — `Core`, the error classes and the iteration
/// interfaces — are a frozen `base` that [`crate::core_lib::base`] builds once
/// per process and every check reads. A `Core` class in it is built on its
/// first lookup ([`crate::core_lib::Natives`]). A program's own declarations go in
/// `by_class`. A base entry that a check has to change, such as an overridden
/// method mark, is copied into `by_class` first, and from then on that copy
/// is the one the check reads.
#[derive(Clone, Debug, Default)]
pub struct SignatureTable {
    base: Option<&'static crate::core_lib::Natives>,
    /// What each file's declarations looked up while their types were
    /// lowered, filled only when [`build_signatures`] records. A partial
    /// check adds a walked file's set to its [`crate::FileOutput`]. A fold
    /// shares each part's set ([`Self::absorb`]). **What it spends:** a
    /// 16-byte reference-count header per file.
    pub(crate) uses: FxHashMap<nvs_diagnostics::SourceId, Arc<nvs_hir::Uses>>,
    /// What each member's declaration looked up while its types and its
    /// value were lowered, keyed by the member as `Owner::name`, `Owner::$name`
    /// or `Owner::NAME`. Filled only when [`build_signatures`] records. A
    /// lookup that finds the member records these too, because a constant's
    /// value is inlined at each read and a parameter's type is checked at each
    /// call. So `B = self::A` read in another file is a use of `A` as well.
    /// A fold shares each part's key and set. **What it spends:** a 16-byte
    /// reference-count header per member, on its key and on its set.
    member_reads: FxHashMap<Arc<str>, Arc<nvs_hir::Uses>>,
    /// Each declaration's own signatures. A fold shares a part's signature
    /// with the part ([`Self::absorb`]), and a write copies one only while a
    /// part shares it. **What it spends:** a 16-byte reference-count header
    /// per class.
    by_class: FxHashMap<QName, Arc<ClassSignature>>,
    /// What the whole program says about each declaration ([`Marks`]).
    marks: FxHashMap<QName, Marks>,
    property_default_types: Vec<(Span, TypeId)>,
    /// The name of every instance property some class declares `covariant`.
    /// A write to a property whose name is not here is never tested, which
    /// keeps the test's class walk off every other write. See
    /// [`Self::is_narrowed`].
    narrowed_properties: FxHashSet<String>,
    /// The namespace of every loaded third-party extension's class, whose carried source is a
    /// package and holds only what a `[grants]` line names
    /// (`rule:packaging/an-extension-package-carries-two-payloads`). A built-in component's is
    /// not here. See [`Self::is_third_party_source`].
    third_party_namespaces: Vec<String>,
}

impl SignatureTable {
    /// An empty table.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Starts recording member lookups, for the walk of one file.
    pub(crate) fn record_lookups(&self) {
        let me = self.address();
        RECORDING.with(|recording| {
            recording.table.set(me);
            *recording.uses.borrow_mut() = Some(nvs_hir::Uses::recording());
        });
    }

    /// Stops recording member lookups, and returns what was recorded since
    /// [`Self::record_lookups`].
    pub(crate) fn take_lookups(&self) -> Option<nvs_hir::Uses> {
        let me = self.address();
        RECORDING.with(|recording| {
            if recording.table.get() != me {
                return None;
            }
            recording.table.set(0);
            recording.uses.borrow_mut().take()
        })
    }

    /// This table's address, which names it in [`RECORDING`].
    fn address(&self) -> usize {
        std::ptr::from_ref(self).addr()
    }

    /// Runs `record` on the lookups this thread records for this table, and
    /// returns `None` when it records none.
    fn recording<R>(&self, record: impl FnOnce(&mut nvs_hir::Uses) -> R) -> Option<R> {
        let me = self.address();
        RECORDING.with(|recording| {
            if recording.table.get() != me {
                return None;
            }
            recording.uses.borrow_mut().as_mut().map(record)
        })
    }

    /// The text `Owner::name` of `owner`'s member `name` as one shared string:
    /// the key its reads are kept under when the table records, or a new one.
    pub(crate) fn member_label(&self, owner: &QName, name: &str) -> Arc<str> {
        let key = [owner.as_str(), "::", name];
        let kept = (!self.member_reads.is_empty())
            .then(|| {
                nvs_hir::qname::with_joined(key.into_iter(), |key| {
                    self.member_reads
                        .get_key_value(key)
                        .map(|(symbol, _)| Arc::clone(symbol))
                })
            })
            .flatten();
        kept.unwrap_or_else(|| owner.member_shared(name))
    }

    /// Records a lookup of `member` on `receiver` that found it on `owner`,
    /// or found nothing. `sigil` is `$` for a property and empty otherwise.
    fn note_lookup(&self, receiver: &QName, owner: Option<&QName>, sigil: &str, member: &str) {
        self.recording(|uses| {
            let bare = member.trim_start_matches('$');
            nvs_hir::qname::with_joined([sigil, bare].into_iter(), |member| match owner {
                Some(owner) => {
                    let key = [owner.as_str(), "::", member];
                    let found = (!self.member_reads.is_empty())
                        .then(|| {
                            nvs_hir::qname::with_joined(key.into_iter(), |key| {
                                self.member_reads.get_key_value(key)
                            })
                        })
                        .flatten();
                    let Some((symbol, reads)) = found else {
                        uses.member_through(receiver, owner, member);
                        return;
                    };
                    // The declared member's own symbol, shared.
                    uses.member_symbol(symbol);
                    if receiver != owner {
                        uses.missed_member(Some(receiver), member);
                    }
                    uses.absorb_from(reads);
                }
                None => uses.missed_member(Some(receiver), member),
            });
        });
    }

    /// The signatures of a class the program declares, read without
    /// recording a use. `None` for a `Core` class.
    pub(crate) fn declared(&self, qname: &QName) -> Option<&ClassSignature> {
        self.by_class.get(qname).map(Arc::as_ref)
    }

    /// One declaration's own signatures, if any were collected under this
    /// name.
    #[must_use]
    pub fn get(&self, qname: &QName) -> Option<&ClassSignature> {
        // A `Core` class's signatures are its registry row, seeded from the whole registry, so a
        // lookup here is the program's use of that row, and of every class its members' types
        // name.
        if nvs_footprint::enabled() && qname.is_core() {
            nvs_stdlib::registry::record_signature(qname.as_str());
        }
        // A walk that reads a class's signatures depends on its header, the
        // safe default for any read the member lookups do not name.
        if !qname.is_core() {
            self.recording(|uses| uses.class(qname));
        }
        self.by_class
            .get(qname)
            .map(Arc::as_ref)
            .or_else(|| self.base.and_then(|base| base.get(qname)))
    }

    /// Every declaration in the table, name and signatures, in no particular
    /// order — the whole-table view [`mark_overridden_methods`] needs, since
    /// "does anything extend me" is not a question the extended class's own
    /// entry can answer.
    ///
    /// A `Core` class is here only once this table has copied it. It has no
    /// properties and no supertype a program declares, and its `secret`
    /// returns are [`Self::core_secret_returns`].
    pub fn iter(&self) -> impl Iterator<Item = (&QName, &ClassSignature)> {
        let base = self
            .base
            .into_iter()
            .flat_map(crate::core_lib::Natives::eager)
            .filter(|(qname, _)| !self.by_class.contains_key(*qname));
        self.by_class
            .iter()
            .map(|(qname, sig)| (qname, &**sig))
            .chain(base)
    }

    /// Each `Core` class's methods whose return type is `secret`, by the
    /// class's label. Empty for a table with no frozen base, whose `Core`
    /// classes [`Self::iter`] gives.
    pub(crate) fn core_secret_returns(&self) -> &[(Arc<str>, Arc<[String]>)] {
        self.base
            .map_or(&[], crate::core_lib::Natives::secret_returns)
    }

    /// A table whose native declarations are `base`, with nothing of a
    /// program's own in it yet.
    pub(crate) fn over(base: &'static crate::core_lib::Natives) -> Self {
        Self {
            base: Some(base),
            ..Self::default()
        }
    }

    /// Every entry this table holds itself, for [`crate::core_lib::base`] to
    /// freeze.
    pub(crate) fn into_classes(self) -> FxHashMap<QName, ClassSignature> {
        self.by_class
            .into_iter()
            .map(|(qname, sig)| (qname, Arc::unwrap_or_clone(sig)))
            .collect()
    }

    /// Every entry this table holds itself, each in the `Arc` a later table
    /// shares ([`Self::seed_shared`]).
    pub(crate) fn into_shared_classes(self) -> Vec<(QName, Arc<ClassSignature>)> {
        self.by_class.into_iter().collect()
    }

    /// Puts `sig` in as `qname`'s entry, shared with whoever else holds it.
    /// Only [`crate::ext_lib`] calls it, for a built-in component's class.
    pub(crate) fn seed_shared(&mut self, qname: QName, sig: Arc<ClassSignature>) {
        self.by_class.insert(qname, sig);
    }

    /// Every property initializer written in the program, paired with the
    /// declared type it is written into.
    ///
    /// Keyed by the *initializer's* span rather than the annotation's, because
    /// the one consumer asks at the expression: a `secret` property's default
    /// is bytes an editor conceals
    /// (`rule:ide/redaction-covers-bytes-only`), and the walk that
    /// answers that reaches the default as a node and never sees the
    /// annotation at all.
    ///
    /// **Kept here rather than recorded straight into the expression table,
    /// and that is the whole point of it.** Signature collection lowers its
    /// annotations against a throwaway [`crate::expr_table::ExprTypeTable`]
    /// (see [`build_signatures`]) so that nothing it interns reaches
    /// `nvs-ir`. Handing it the real table instead would be the one-line
    /// version of this, and it would also put every property annotation's span
    /// under [`crate::expr_table::ExprTypeTable::declared_ty`] — which
    /// `nvs_ir::lower::lower_decl_type` consults *first*, so a property
    /// annotation would silently start taking a different lowering path than
    /// it takes today. This vector crosses the seam carrying only what the
    /// editor asked for.
    pub fn property_default_types(&self) -> &[(Span, TypeId)] {
        &self.property_default_types
    }

    /// Whether some class declares an instance property named `property`
    /// `covariant` (`rule:classes/a-covariant-type-is-checked-where-a-value-enters`).
    #[must_use]
    pub fn is_narrowed(&self, property: &str) -> bool {
        self.narrowed_properties.contains(property)
    }

    /// Records that some class declares the instance property `property`
    /// `covariant`.
    pub(crate) fn record_narrowed(&mut self, property: String) {
        self.narrowed_properties.insert(property);
    }

    /// The classes this table declares itself, with no native one. For a
    /// file's part (`crate::partial`), the classes the file declares.
    pub(crate) fn own_classes(&self) -> impl Iterator<Item = &QName> {
        self.by_class.keys()
    }

    /// What `id`'s declarations looked up while their types were lowered.
    pub(crate) fn uses_of(&self, id: nvs_diagnostics::SourceId) -> Option<&nvs_hir::Uses> {
        self.uses.get(&id).map(|uses| &**uses)
    }

    /// Adds one file's part to this table, as collecting the file into it
    /// would have written it. Each class's signature is the part's own, shared.
    /// The fold's caller has checked that no class of the part is in this
    /// table already.
    pub(crate) fn absorb(&mut self, part: &Self) {
        for (qname, sig) in &part.by_class {
            self.by_class.insert(qname.clone(), Arc::clone(sig));
        }
        for (qname, marks) in &part.marks {
            self.marks.insert(qname.clone(), marks.clone());
        }
        for (symbol, uses) in &part.member_reads {
            self.member_reads
                .insert(Arc::clone(symbol), Arc::clone(uses));
        }
        self.property_default_types
            .extend_from_slice(&part.property_default_types);
        self.narrowed_properties
            .extend(part.narrowed_properties.iter().cloned());
        for (id, uses) in &part.uses {
            self.uses.insert(*id, Arc::clone(uses));
        }
    }

    /// Whether two parts of one file give the passes after the collection
    /// ([`mark_program`]) the same input: the same classes, each with the same
    /// methods and whether each has a body, and the same constants, and the
    /// same members and `covariant` properties.
    pub(crate) fn same_shape(&self, other: &Self) -> bool {
        self.by_class.len() == other.by_class.len()
            && self.by_class.iter().all(|(qname, sig)| {
                other.by_class.get(qname).is_some_and(|theirs| {
                    sig.methods.len() == theirs.methods.len()
                        && sig.methods.iter().all(|(name, method)| {
                            theirs
                                .methods
                                .get(name)
                                .is_some_and(|other| other.has_body == method.has_body)
                        })
                        && sig.constants.len() == theirs.constants.len()
                        && sig
                            .constants
                            .keys()
                            .all(|name| theirs.constants.contains_key(name))
                })
            })
            && self.member_reads.len() == other.member_reads.len()
            && self
                .member_reads
                .keys()
                .all(|symbol| other.member_reads.contains_key(symbol))
            && self.narrowed_properties == other.narrowed_properties
    }

    /// Puts the part of the file `id` in place of the part this table was
    /// folded with, which [`same_shape`](Self::same_shape) found has the same
    /// shape. Each class keeps the [`Marks`] this table gave it, since their
    /// input did not move.
    pub(crate) fn replace(&mut self, id: nvs_diagnostics::SourceId, part: &Self) {
        for (qname, sig) in &part.by_class {
            self.by_class.insert(qname.clone(), Arc::clone(sig));
        }
        for (symbol, uses) in &part.member_reads {
            self.member_reads
                .insert(Arc::clone(symbol), Arc::clone(uses));
        }
        self.property_default_types
            .retain(|(span, _)| span.file != id);
        self.property_default_types
            .extend_from_slice(&part.property_default_types);
        match part.uses.get(&id) {
            Some(uses) => {
                self.uses.insert(id, Arc::clone(uses));
            }
            None => {
                self.uses.remove(&id);
            }
        }
    }

    /// Whether `owner`'s own declaration of `method` can be reached by a
    /// receiver whose runtime class answers `method` with different code —
    /// see [`Marks::overridden_methods`].
    #[must_use]
    pub fn is_overridden(&self, owner: &QName, method: &str) -> bool {
        self.marks_read(owner, method)
            .is_some_and(|marks| marks.overridden_methods.contains(method))
    }

    /// The [`Marks`] of `owner`, read for its method or constant `member`,
    /// and the one way to read them. The read is a use of `owner`, as reading
    /// its signatures is, a read of every class at or below it
    /// ([`nvs_hir::Uses::below`]), and a read of which of those classes
    /// declare `member` ([`nvs_hir::Uses::below_member`]): every mark is
    /// about `member` in classes below `owner`, which `owner`'s own rows do
    /// not name. So a mark another file's class changes moves the read of
    /// every check that took it, and a member added under another name moves
    /// none.
    fn marks_read(&self, owner: &QName, member: &str) -> Option<&Marks> {
        let _ = self.get(owner);
        self.recording(|uses| {
            uses.below(owner);
            uses.below_member(owner, member);
        });
        self.marks.get(owner)
    }

    /// Records a read of every class at or below `owner`
    /// ([`nvs_hir::Uses::below`]), for an answer that depends on which classes
    /// extend or implement it. A `Core` owner is recorded too, since a
    /// program's class may extend one.
    pub(crate) fn record_below(&self, owner: &QName) {
        self.recording(|uses| uses.below(owner));
    }

    /// Records a read of every class the program declares
    /// ([`nvs_hir::Uses::every_class`]).
    pub(crate) fn record_every_class(&self) {
        self.recording(nvs_hir::Uses::every_class);
    }

    /// Records a read of whether a class `qname` is declared, and of its
    /// header where it is, for an answer that depends on whether a name is a
    /// class. A name no class has is a use too, so a class declared later
    /// under it moves the read.
    pub(crate) fn record_class(&self, qname: &QName) {
        if !qname.is_core() {
            self.recording(|uses| uses.class(qname));
        }
    }

    /// Records a read of the package and the features of the file that
    /// declares `qname` ([`nvs_hir::Uses::file_of`]), for an answer that
    /// depends on where another program places that file.
    pub(crate) fn record_file_of(&self, qname: &QName) {
        if !qname.is_core() {
            self.recording(|uses| uses.file_of(qname));
        }
    }

    /// Records a read of the attributes on every method the program declares
    /// ([`nvs_hir::Uses::method_attributes`]).
    pub(crate) fn record_method_attributes(&self) {
        self.recording(nvs_hir::Uses::method_attributes);
    }

    /// Records a read of every class declared in `namespace` or in a
    /// namespace below it ([`nvs_hir::Uses::namespace`]).
    pub(crate) fn record_namespace(&self, namespace: &str) {
        self.recording(|uses| uses.namespace(namespace));
    }

    /// Records a read of `owner`'s own list of properties and of each of
    /// them, for a walk that reads every property a class declares.
    pub(crate) fn record_properties(&self, owner: &QName) {
        if owner.is_core() {
            return;
        }
        self.recording(|uses| {
            uses.properties(owner);
            if let Some(sig) = self.by_class.get(owner) {
                for name in sig.properties.keys() {
                    let bare = name.trim_start_matches('$');
                    nvs_hir::qname::with_joined(["$", bare].into_iter(), |member| {
                        uses.member(owner, member);
                    });
                }
            }
        });
    }

    /// Whether `owner` itself declares the method `name`, recorded as a use
    /// of that method where it does and as a read of `owner`'s list of
    /// members where it does not.
    pub(crate) fn declares_method(&self, owner: &QName, name: &str) -> bool {
        let declared = self
            .get(owner)
            .is_some_and(|own| own.methods.contains_key(name));
        if !owner.is_core() {
            self.recording(|uses| {
                if declared {
                    uses.member(owner, name);
                } else {
                    uses.members(owner);
                }
            });
        }
        declared
    }

    /// Records a read of `owner`'s list of members and a use of each of its
    /// own members, for a read of what is written on every member of a
    /// class, such as its attributes.
    pub(crate) fn record_members(&self, owner: &QName) {
        if owner.is_core() {
            return;
        }
        self.recording(|uses| {
            uses.class(owner);
            uses.members(owner);
            if let Some(sig) = self.by_class.get(owner) {
                for name in sig.methods.keys() {
                    uses.member(owner, name);
                }
                for name in sig.properties.keys() {
                    let bare = name.trim_start_matches('$');
                    nvs_hir::qname::with_joined(["$", bare].into_iter(), |member| {
                        uses.member(owner, member);
                    });
                }
            }
        });
    }

    /// The [`Marks`] of `qname`, made on first use.
    fn marks_of(&mut self, qname: QName) -> &mut Marks {
        self.marks.entry(qname).or_default()
    }

    /// The class whose body of `method` every instantiable class at or below
    /// `receiver` runs, or `None` where that is not one body — see
    /// [`Marks::sole_bodies`]. A body found is a use of that class's
    /// `method`, because a direct call of it is lowered against its
    /// signature.
    #[must_use]
    pub fn sole_body(&self, receiver: &QName, method: &str) -> Option<&QName> {
        let body = self
            .marks_read(receiver, method)
            .and_then(|marks| marks.sole_bodies.get(method))
            .and_then(Option::as_ref)?;
        if !body.is_core() {
            self.recording(|uses| uses.member(body, method));
        }
        Some(body)
    }

    /// The property `owner`'s own `method` returns as its whole body — see
    /// [`ClassSignature::property_getters`].
    #[must_use]
    pub fn property_getter(&self, owner: &QName, method: &str) -> Option<&str> {
        self.get(owner)
            .and_then(|sig| sig.property_getters.get(method))
            .map(String::as_str)
    }

    /// Whether some subtype of `owner` declares the constant `name` again, so
    /// that a `static::name` resolved to `owner` can read a different value.
    /// See [`Marks::redeclared_constants`].
    #[must_use]
    pub fn is_constant_redeclared(&self, owner: &QName, name: &str) -> bool {
        self.marks_read(owner, name)
            .is_some_and(|marks| marks.redeclared_constants.contains(name))
    }

    /// Gives `qname`'s method map room for `methods` methods, so a class's own walk fills it
    /// with one allocation. Only an entry this table owns alone and whose map is still empty
    /// takes the room. A folded signature another part shares is left as it is, because
    /// reserving in it would copy it. A class with no entry yet makes a fresh one, unless the
    /// table's base has the class.
    fn reserve_fresh_methods(&mut self, qname: &QName, methods: usize) {
        if methods == 0 {
            return;
        }
        if let Some(sig) = self.by_class.get_mut(qname) {
            if let Some(sig) = Arc::get_mut(sig)
                && sig.methods.is_empty()
            {
                sig.methods.reserve(methods);
            }
            return;
        }
        if self.base.is_some_and(|base| base.get(qname).is_some()) {
            return;
        }
        let mut fresh = ClassSignature::default();
        fresh.methods.reserve(methods);
        self.by_class.insert(qname.clone(), Arc::new(fresh));
    }

    fn entry(&mut self, qname: QName) -> &mut ClassSignature {
        let base = self.base;
        Arc::make_mut(self.by_class.entry(qname).or_insert_with_key(|qname| {
            Arc::new(
                base.and_then(|base| base.get(qname))
                    .cloned()
                    .unwrap_or_default(),
            )
        }))
    }

    /// Installs a whole class's properties and method signatures at once,
    /// with no constructor obligations — the one shape a *native* declaration
    /// has, since [`crate::core_lib`] and [`crate::error_lib`] are the only
    /// callers and neither has source text to collect from. Deliberately not
    /// a general insertion point: everything else goes through
    /// [`build_signatures`]'s own walk.
    ///
    /// `required_properties` stays empty on purpose. `rule:classes/definite-property-initialization`'s obligation is
    /// a check on a *written* constructor, and neither caller has one — a
    /// `Core` class has no state at all, and `Throwable`'s constructor is
    /// synthesized by `nvs_ir::lower`.
    pub(crate) fn seed_class(
        &mut self,
        qname: QName,
        properties: FxHashMap<Arc<str>, TypeId>,
        methods: FxHashMap<String, MethodSig>,
    ) {
        let entry = self.entry(qname);
        entry.properties = properties;
        entry.methods = methods
            .into_iter()
            .map(|(name, sig)| (name.into(), sig))
            .collect();
    }

    /// Records that every property [`seed_class`](Self::seed_class) gave `qname` is `readonly`.
    /// [`crate::error_lib`] calls it: `Throwable`'s properties are written by the synthesized
    /// constructor and by nothing after it (`rule:classes/readonly-is-written-once`).
    /// [`crate::core_lib`] calls it for a `Core` class's properties, which no program writes.
    pub(crate) fn seed_readonly(&mut self, qname: QName) {
        let entry = self.entry(qname);
        entry.readonly_properties = entry
            .properties
            .keys()
            .map(|name| name.to_string())
            .collect();
    }

    /// Records that a seeded class implements `interface` at `args` — the
    /// [`ClassSignature::implements`] half of [`seed_class`](Self::seed_class),
    /// which [`resolve_iteration_element`] and [`resolve_interface_args`] read.
    ///
    /// Separate from `seed_class` because only `Core`'s iterable classes have
    /// anything to say here (`nvs_stdlib::registry::ITERABLES`), and threading
    /// an empty vector through every other seeded class would say nothing four
    /// hundred times.
    pub(crate) fn seed_implements(&mut self, qname: QName, interface: QName, args: Vec<TypeId>) {
        self.entry(qname).implements.push((interface, args));
    }

    /// Installs a seeded class's constants. Only [`crate::ext_lib`] calls it:
    /// a `Core` constant is read from its registry row where it is written
    /// ([`crate::core_lib::constant`]), and an extension's has no row to read.
    pub(crate) fn seed_constants(&mut self, qname: QName, constants: FxHashMap<String, ConstSig>) {
        self.entry(qname).constants = constants;
    }

    /// Records that `qname` is a loaded extension's class. Only [`crate::ext_lib`] calls it.
    pub(crate) fn seed_extension(&mut self, qname: QName) {
        self.entry(qname).extension = true;
    }

    /// Records that `qname` is the manifest class of the built-in component `component`, whose
    /// card is `help`. Only [`crate::ext_lib`] calls it.
    pub(crate) fn seed_engine(&mut self, qname: QName, component: String, help: String) {
        self.entry(qname).engine = Some((component, help));
    }

    /// Records the capabilities `qname`'s manifest requests imply. Only [`crate::ext_lib`] calls it.
    pub(crate) fn seed_requests(&mut self, qname: QName, requests: Vec<nvs_config::Cap>) {
        self.entry(qname).requests = requests;
    }

    /// Records `namespace` as a third-party extension's own. Only [`crate::ext_lib`] calls it.
    pub(crate) fn seed_third_party_namespace(&mut self, namespace: String) {
        self.third_party_namespaces.push(namespace);
    }

    /// Whether code in `namespace` is at or under a loaded third-party extension's namespace.
    /// The compare ignores ASCII case, so a namespace written in another case is held too. Cost:
    /// one compare per loaded third-party extension.
    #[must_use]
    pub fn is_third_party_source(&self, namespace: &str) -> bool {
        let namespace = namespace.strip_prefix('\\').unwrap_or(namespace);
        self.third_party_namespaces.iter().any(|own| {
            namespace
                .get(..own.len())
                .is_some_and(|head| head.eq_ignore_ascii_case(own))
                && (namespace.len() == own.len() || namespace[own.len()..].starts_with('\\'))
        })
    }

    /// The capabilities a call to a method of `qname` needs when it is a loaded extension's
    /// manifest class, and an empty list for every other class.
    #[must_use]
    pub fn extension_requests(&self, qname: &QName) -> &[nvs_config::Cap] {
        self.get(qname).map_or(&[], |sig| sig.requests.as_slice())
    }

    /// The component and the card of `qname` when it is a built-in component's manifest class —
    /// [`ClassSignature::engine`].
    #[must_use]
    pub fn engine(&self, qname: &QName) -> Option<(&str, &str)> {
        self.get(qname)
            .and_then(|sig| sig.engine.as_ref())
            .map(|(component, help)| (component.as_str(), help.as_str()))
    }

    /// Whether `qname` is a loaded extension's class — [`ClassSignature::extension`].
    #[must_use]
    pub fn is_extension(&self, qname: &QName) -> bool {
        self.get(qname).is_some_and(|sig| sig.extension)
    }
}

/// Builds a [`SignatureTable`] for every class/interface/enum declared in
/// any file of the program, lowering every property/parameter/return type
/// through the same [`nvs_hir::AliasTable`]/[`nvs_hir::SymbolTable`] a method body's own types
/// go through.
///
/// The whole [`crate::ProgramFile`] slice is collected before
/// [`mark_overridden_methods`] runs, because an override is a fact about the
/// *program*: a subclass in a `require`d file overriding a method declared in
/// the entry file is exactly the case a per-file table would answer wrong,
/// and it decides `Call` against `CallVirtual` in `nvs-ir`.
///
/// This writes into its own `table` return value rather than `env.signatures`
/// — the [`Env`] this function builds internally points `signatures` at an
/// unrelated, empty placeholder (never read during collection, only during
/// later body-checking), which is what lets this run *before* the table it
/// produces exists: [`crate::Env`] borrows `interner`/`diags` mutably, and a
/// `SignatureTable` under active construction can't also be borrowed
/// immutably through the same `Env` at once.
#[expect(
    clippy::too_many_arguments,
    reason = "the check's whole-program tables, and whether a partial check records its lookups"
)]
pub fn build_signatures(
    files: &[crate::ProgramFile<'_>],
    module: &nvs_hir::Module,
    enums: &crate::enums::EnumTable,
    consts: &crate::consts::ConstTable,
    extensions: &[std::sync::Arc<nvs_ext::manifest::Manifest>],
    record: bool,
    interner: &mut crate::ty::TypeInterner,
    diags: &mut Diagnostics,
) -> SignatureTable {
    let mut table = seeded(extensions, interner);
    for file in files {
        let uses = collect_file(
            file, files, module, enums, consts, record, &mut table, interner, diags,
        );
        if let Some(uses) = uses {
            table.uses.insert(file.src.id(), Arc::new(uses));
        }
    }
    mark_program(&mut table, &module.graph);
    table
}

/// A table with the native declarations and the loaded extension set in it,
/// and none of the program's own. It is where [`build_signatures`] starts, and
/// the table a fold of the files' parts starts from (`crate::partial`).
pub(crate) fn seeded(
    extensions: &[std::sync::Arc<nvs_ext::manifest::Manifest>],
    interner: &mut crate::ty::TypeInterner,
) -> SignatureTable {
    // `Core` first, so a user declaration can never be collected under a name
    // the stdlib already owns without the later insertion being visible. A
    // fresh interner reads the process's frozen copy, and so does one an
    // earlier check layered over it, which an editor keeps across checks. One
    // that already has types in it and no base would give the native types
    // other ids, so it seeds its own.
    // The built-in components' classes are built once per process. A fresh
    // interner sits on the types they name, so their ids hold in it.
    let built_ins = crate::ext_lib::BuiltIns::of(extensions);
    let mut table = if interner.is_empty() || interner.is_layered() {
        let base = crate::core_lib::base();
        if interner.is_empty() {
            interner.layer_over(built_ins.map_or(&base.interner, |built| &built.interner));
        }
        SignatureTable::over(&base.classes)
    } else {
        let mut table = SignatureTable::default();
        crate::core_lib::seed_natives(&mut table, interner);
        table
    };
    // The loaded extension set next, still ahead of every user declaration. It
    // is the configuration's and not the binary's, so it is a layer over the
    // frozen base rather than part of it — see `crate::ext_lib`. An interner
    // that does not sit on the built-in classes' types seeds them itself.
    let rest = match built_ins {
        Some(built) if interner.sits_on(&built.interner) => built.seed(&mut table),
        _ => 0,
    };
    crate::ext_lib::seed(&mut table, interner, &extensions[rest..]);
    table
}

/// Collects the signatures `file` declares into `table`, and returns what
/// their types looked up when `record` is set.
///
/// What it writes depends on the file's own declarations, on the names they
/// look up, and on the interner. It reads nothing `table` already holds, so a
/// file collected into an empty table gives what it gives in one pass over
/// the whole program (`crate::partial`).
#[expect(
    clippy::too_many_arguments,
    reason = "build_signatures's inputs, for one file"
)]
pub(crate) fn collect_file(
    file: &crate::ProgramFile<'_>,
    files: &[crate::ProgramFile<'_>],
    module: &nvs_hir::Module,
    enums: &crate::enums::EnumTable,
    consts: &crate::consts::ConstTable,
    record: bool,
    table: &mut SignatureTable,
    interner: &mut crate::ty::TypeInterner,
    diags: &mut Diagnostics,
) -> Option<nvs_hir::Uses> {
    let (symbols, aliases, graph) = (&module.symbols, &module.aliases, &module.graph);
    let placeholder = SignatureTable::default();
    // Same placeholder idea as `signatures` above: signature collection only
    // ever lowers property/parameter/return *type annotations*, never a call
    // expression, so nothing during this pass ever records into `exprs`.
    let mut placeholder_exprs = crate::expr_table::ExprTypeTable::default();
    // And the same for `rule:routing/table-is-opt-in`'s rows: they are collected by
    // `crate::check`'s per-class walk, which is a later pass than this one.
    let mut placeholder_routes = crate::routes::RouteTable::default();
    let mut placeholder_commands = crate::commands::CommandTable::default();
    let mut placeholder_links = Vec::new();
    // And again: this pass reaches no `#[Json\Derive]` class body, so the
    // sites it would collect are none and the vector is never read.
    let mut placeholder_codec_sites = Vec::new();
    // And once more: a `queryAs<T>` and a `jsonAs<T>` are expressions too.
    let mut placeholder_row_sites = Vec::new();
    let mut placeholder_json_sites = Vec::new();
    let mut placeholder_decode_sites = Vec::new();
    let mut placeholder_encode_sites = Vec::new();
    let mut placeholder_cap_sites = Vec::new();
    let mut placeholder_operator_sites = Vec::new();
    // Same again: `rule:attributes/a-retrieval-matches-the-declaration-it-names`'s retrieval is an expression, and this pass
    // checks none, so the table it reads is empty here rather than built twice.
    let empty_attributes = crate::retrieval::AttributeTable::default();
    let empty_deprecations = crate::deprecated::Deprecations::default();
    let empty_test_code = crate::test_code::TestCode::default();
    let mut file_uses = if record {
        nvs_hir::Uses::recording()
    } else {
        nvs_hir::Uses::off()
    };
    let mut env = Env {
        symbols,
        aliases,
        graph,
        signatures: &placeholder,
        enums,
        consts,
        attributes: &empty_attributes,
        deprecations: &empty_deprecations,
        test_code: &empty_test_code,
        // This pass checks no expression, so it records no site, and the
        // placeholder lists beside it are here for the same reason.
        cap_sites: &mut placeholder_cap_sites,
        operator_sites: &mut placeholder_operator_sites,
        packages: None,
        features: None,
        restricted: None,
        src: file.src,
        stmts: file.stmts,
        files,
        interner: &mut *interner,
        exprs: &mut placeholder_exprs,
        routes: &mut placeholder_routes,
        commands: &mut placeholder_commands,
        links: &mut placeholder_links,
        codec_sites: &mut placeholder_codec_sites,
        row_sites: &mut placeholder_row_sites,
        json_sites: &mut placeholder_json_sites,
        decode_sites: &mut placeholder_decode_sites,
        encode_sites: &mut placeholder_encode_sites,
        uses: &mut file_uses,
        diags: &mut *diags,
        anon_fn_seq: 0,
        refused_exprs: 0,
        fn_self: None,
        exit_targets: Vec::new(),
        write_target_levels: FxHashMap::default(),
        unset_target: false,
        coalesce_guarded: FxHashSet::default(),
        method_name_args: FxHashSet::default(),
        method_ref_args: FxHashSet::default(),
        link_target_args: FxHashSet::default(),
        argument_element_types: rustc_hash::FxHashMap::default(),
        spawn_entry_args: FxHashSet::default(),
        extend_block: None,
        extend_type_params: Vec::new(),
        this_method: None,
        body_writers: crate::response::BodyWriters::default(),
        in_call_argument: false,
        secret_in_arguments: false,
        widened_element: None,
        secret_argument_calls: FxHashSet::default(),
        dispatched_literal: false,
        key_options: Vec::new(),
        positional_slots: Vec::new(),
        secret_options: FxHashSet::default(),
        contagious_bags: FxHashSet::default(),
        deprecated_uses: None,
        carriers: None,
        in_production_body: false,
        attribute_static: crate::lower::AttributeStatic::Declaration,
        in_attribute_body: false,
    };
    let uses = module.use_maps(file.src, file.stmts);
    collect_stmts(file.stmts, &[], &uses, table, &mut env);
    record.then_some(file_uses)
}

/// The passes over the whole collected table: which methods and constants a
/// subclass declares again, and which calls have one body. They run once the
/// program's last file is collected.
pub(crate) fn mark_program(table: &mut SignatureTable, graph: &ClassGraph) {
    mark_overridden_methods(table, graph);
    mark_sole_bodies(table, graph);
}

/// Fills every [`Marks::sole_bodies`] map, once the whole table is
/// collected.
///
/// Only an instantiable class ([`nvs_hir::ClassLinks::concrete`]) can be a
/// receiver's run-time class, so each one resolves every method name its
/// ancestors declare, through [`resolve_method_ref`], the walk the call site
/// and the run-time dispatch both take. The answer is merged into the class
/// and each of its ancestors: one body stays one body, and a second body or a
/// declaration with none makes it `None`. An enum has no entry in the graph,
/// and needs none: it extends nothing and implements nothing.
///
/// **A native class or interface gets no entry**, so a call through it stays
/// virtual. The program's classes are not all of its instances: the runtime
/// makes a generator's cursor and a `Core` collection's cursor as `Iterator`,
/// a `Core` value as `Stringable` or `Comparable`, and every error a helper
/// throws as one of the error classes. A program with one class of its own
/// implementing `Iterator` would otherwise call that class's `advance` with a
/// generator as `$this`.
fn mark_sole_bodies(table: &mut SignatureTable, graph: &ClassGraph) {
    let mut found: Vec<(QName, Arc<str>, Option<QName>)> = Vec::new();
    // One ancestor list and one name set serve every class: each is emptied, not
    // made again. A name is the signature's own `Arc`, so it is shared, not copied.
    let mut ancestors: Vec<&QName> = Vec::new();
    let mut names: FxHashSet<&Arc<str>> = FxHashSet::default();
    for (qname, _) in table.iter() {
        if !graph.get(qname).is_some_and(|links| links.concrete) || is_native(qname, table) {
            continue;
        }
        ancestors.clear();
        nvs_hir::find_in_ancestors(qname, graph, |ancestor| {
            ancestors.push(ancestor);
            None::<()>
        });
        names.clear();
        for ancestor in &ancestors {
            if let Some(sig) = table.get(ancestor) {
                names.extend(sig.methods.keys());
            }
        }
        for name in names.drain() {
            let body = resolve_method_ref(qname, name, table, graph)
                .filter(|(_, sig)| sig.has_body)
                .map(|(owner, _)| owner.clone());
            for ancestor in ancestors.iter().filter(|a| !is_native(a, table)) {
                found.push(((*ancestor).clone(), Arc::clone(name), body.clone()));
            }
        }
    }
    for (qname, name, body) in found {
        let entry = table.marks_of(qname).sole_bodies.entry(name);
        match entry {
            std::collections::hash_map::Entry::Vacant(slot) => {
                slot.insert(body);
            }
            std::collections::hash_map::Entry::Occupied(mut slot) => {
                if slot.get().as_ref() != body.as_ref() {
                    slot.insert(None);
                }
            }
        }
    }
}

/// Whether `qname` is a declaration the program does not own: a `Core` class,
/// a reserved interface such as `Iterator`, an error class, or an extension's
/// class. The runtime makes instances of these, so no class list of the
/// program's covers them ([`mark_sole_bodies`]).
fn is_native(qname: &QName, table: &SignatureTable) -> bool {
    qname.is_core()
        || qname.is_reserved_global_interface()
        || qname.is_reserved_global_class()
        || table.get(qname).is_some_and(|sig| sig.extension)
}

/// The property a method's whole body returns, when that body is exactly
/// `return $this->p;`, the method is an instance method, and it carries no
/// attribute that could wrap the call.
/// The shape is [`nvs_syntax::ast::returned_property`]'s, which the language
/// server's surface row of the method writes too, so a body that gains or
/// loses it moves the row of every reader of the method.
fn returned_property(m: &nvs_syntax::ast::MethodMember, src: &SourceFile) -> Option<String> {
    let (var, name) = nvs_syntax::ast::returned_property(m)?;
    (span_text(src, var) == "$this").then(|| span_text(src, name).to_owned())
}

/// Fills every [`Marks::overridden_methods`] and
/// [`Marks::redeclared_constants`] set, once the whole table is
/// collected.
///
/// The question — "can a call that statically resolves to `Owner::m` land on
/// a different body at run time" — is one no single declaration can answer,
/// because it is about subtypes it has never heard of. So it is asked here,
/// once per program, rather than per call site: `nvs_types::expr` records the
/// answer on every [`crate::expr_table::ResolvedCall`] it builds, and
/// `nvs-ir` reads it back to pick
/// [`InstKind::Call`](../../nvs_ir/ir/enum.InstKind.html) or `CallVirtual`.
///
/// A redeclaration counts whether or not it has a body of its own: an
/// `abstract` override still means a *further* subclass supplies one, and
/// over-marking only costs a name lookup, while under-marking calls the
/// wrong code. The ancestor's own declaration must have a body, though —
/// without one there is no static label to devirtualize *to*, and the call
/// already dispatches on the receiver for that separate reason.
///
/// Each class walks its ancestors once, through [`nvs_hir::find_in_ancestors`],
/// the same walk [`resolve_method`] takes, so the two agree on what "inherits
/// from" means. Every method and constant the class declares is looked up at
/// each ancestor. A constant counts whatever either value is, because the
/// question is only whether two declarations can answer one read.
fn mark_overridden_methods(table: &mut SignatureTable, graph: &ClassGraph) {
    let mut marks: Vec<(QName, Arc<str>)> = Vec::new();
    let mut const_marks: Vec<(QName, String)> = Vec::new();
    for (qname, sig) in table.iter() {
        // Most entries are native classes with no supertype in the program's
        // graph, and none of their methods can override anything.
        if graph
            .get(qname)
            .is_none_or(|links| links.extends.is_empty() && links.implements.is_empty())
        {
            continue;
        }
        // One walk over the ancestors serves every method the class declares.
        nvs_hir::find_in_ancestors(qname, graph, |ancestor| {
            if std::ptr::eq(ancestor, qname) {
                return None::<()>;
            }
            let found = table.get(ancestor)?;
            for name in sig.methods.keys() {
                if found
                    .methods
                    .get(name)
                    .is_some_and(|method| method.has_body)
                {
                    marks.push((ancestor.clone(), Arc::clone(name)));
                }
            }
            for name in sig.constants.keys() {
                if found.constants.contains_key(name) {
                    const_marks.push((ancestor.clone(), name.clone()));
                }
            }
            None
        });
    }
    for (qname, method) in marks {
        table.marks_of(qname).overridden_methods.insert(method);
    }
    for (qname, constant) in const_marks {
        table.marks_of(qname).redeclared_constants.insert(constant);
    }
}

fn collect_stmts(
    stmts: &[Stmt],
    namespace: &[String],
    uses: &nvs_hir::UseMaps,
    table: &mut SignatureTable,
    env: &mut Env<'_>,
) {
    let mut current_ns: std::borrow::Cow<'_, [String]> = std::borrow::Cow::Borrowed(namespace);

    for stmt in stmts {
        let current_imports = uses.before(stmt);
        match &stmt.kind {
            StmtKind::NamespaceDecl(NamespaceDecl { body, .. }) => {
                let new_ns = uses.namespace_of(stmt, env.src);
                match body {
                    Some(block) => {
                        collect_stmts(&block.stmts, &new_ns, uses, table, env);
                    }
                    None => {
                        current_ns = new_ns;
                    }
                }
            }
            StmtKind::UseDecl(_) => {}
            StmtKind::ClassDecl(decl) => {
                let qname = env
                    .symbols
                    .joined_name(&current_ns, span_text(env.src, decl.name.span));
                let ctx = Ctx {
                    namespace: &current_ns,
                    imports: current_imports,
                    current_class: Some(&qname),
                    current_hook: None,
                    generator_elem: None,
                    in_constructor: false,
                    in_anon_fn: false,
                    in_test_code: false,
                };
                // Before the members: `rule:iteration/concrete-generic-implements`'s type arguments are part
                // of the declaration's own shape, not of any one member's.
                let implements: Vec<(QName, Vec<TypeId>)> = decl
                    .implements
                    .iter()
                    .map(|clause| crate::lower::lower_implemented_interface(clause, &ctx, env))
                    .collect();
                table.entry(qname.clone()).implements = implements;
                table.entry(qname.clone()).is_final = decl.modifiers.contains(&Modifier::Final);
                collect_members(&decl.members, &qname, &ctx, table, env);
                collect_owned_enum_members(&decl.members, &qname, &ctx, table, env);
            }
            StmtKind::InterfaceDecl(decl) => {
                let qname = env
                    .symbols
                    .joined_name(&current_ns, span_text(env.src, decl.name.span));
                let ctx = Ctx {
                    namespace: &current_ns,
                    imports: current_imports,
                    current_class: Some(&qname),
                    current_hook: None,
                    generator_elem: None,
                    in_constructor: false,
                    in_anon_fn: false,
                    in_test_code: false,
                };
                collect_members(&decl.members, &qname, &ctx, table, env);
                collect_owned_enum_members(&decl.members, &qname, &ctx, table, env);
            }
            StmtKind::EnumDecl(decl) => {
                let qname = env
                    .symbols
                    .joined_name(&current_ns, span_text(env.src, decl.name.span));
                let ctx = Ctx {
                    namespace: &current_ns,
                    imports: current_imports,
                    current_class: Some(&qname),
                    current_hook: None,
                    generator_elem: None,
                    in_constructor: false,
                    in_anon_fn: false,
                    in_test_code: false,
                };
                collect_members(&decl.members, &qname, &ctx, table, env);
            }
            // An `extend` block's members, under the block's own key. `self`
            // in a signature names the extended type.
            StmtKind::ExtendDecl(decl) => {
                let block = QName::join(&current_ns, span_text(env.src, decl.name.span));
                let Some(target) = env.graph.block_target(&block).cloned() else {
                    continue;
                };
                let imports = crate::extend::imports_with_block(current_imports, &block);
                let ctx = Ctx {
                    namespace: &current_ns,
                    imports: &imports,
                    current_class: Some(&target),
                    current_hook: None,
                    generator_elem: None,
                    in_constructor: false,
                    in_anon_fn: false,
                    in_test_code: false,
                };
                let params = crate::extend::type_param_names(decl, env.src);
                let entry = table.entry(block.clone());
                entry.added_to = Some(target.clone());
                entry.added_params.clone_from(&params);
                entry.added_stored = decl
                    .members
                    .iter()
                    .filter_map(|member| match &member.kind {
                        nvs_syntax::ast::ClassMemberKind::Property(p)
                            if crate::extend::is_stored_added(p) =>
                        {
                            Some(strip_sigil(span_text(env.src, p.name)).to_owned())
                        }
                        _ => None,
                    })
                    .collect();
                let outer = std::mem::replace(&mut env.extend_type_params, params);
                collect_members(&decl.members, &block, &ctx, table, env);
                env.extend_type_params = outer;
                // A nested enum is the extended type's, `<Type>::<Enum>`.
                collect_owned_enum_members(&decl.members, &target, &ctx, table, env);
            }
            _ => {}
        }
    }
}

/// The one plain `public`/`protected`/`private` keyword a member declaration
/// carries, if it wrote one. [`Modifier::SetVisibility`] is deliberately not
/// read here: `private(set)` is the *write* half of `rule:core-api/asymmetric-visibility-is-a-pair`'s pair, and
/// the read half is always the plain keyword written alongside it.
///
/// `None` where nothing was written — which `nvs_syntax::check_declarations`
/// already reports as `E_MISSING_VISIBILITY`, so this only has to not invent
/// a level for source that is already being refused.
fn declared_set_visibility(modifiers: &[Modifier]) -> Option<Visibility> {
    modifiers.iter().find_map(|modifier| match modifier {
        Modifier::SetVisibility(level) => Some(*level),
        _ => None,
    })
}

/// The `(set)` half `owner::$name` was declared with, or `None` where the
/// declaration wrote none. `owner` is the declaring class
/// [`resolve_property_owned`] returned, as for [`property_visibility`].
#[must_use]
pub fn property_set_visibility(
    owner: &QName,
    name: &str,
    table: &SignatureTable,
) -> Option<Visibility> {
    table
        .get(owner)
        .and_then(|sig| sig.property_set_visibility.get(name).copied())
}

fn declared_visibility(modifiers: &[Modifier]) -> Option<Visibility> {
    modifiers.iter().find_map(|modifier| match modifier {
        Modifier::Public => Some(Visibility::Public),
        Modifier::Protected => Some(Visibility::Protected),
        Modifier::Private => Some(Visibility::Private),
        _ => None,
    })
}

/// The methods and constants of each enum a class or interface body declares,
/// under the enum's own key (`rule:enums/class-scoped-enum`,
/// `rule:enums/an-enum-body-takes-methods-and-constants`).
fn collect_owned_enum_members(
    members: &[ClassMember],
    owner: &QName,
    ctx: &Ctx<'_>,
    table: &mut SignatureTable,
    env: &mut Env<'_>,
) {
    for member in members {
        let ClassMemberKind::Enum(decl) = &member.kind else {
            continue;
        };
        let qname = QName::member(owner, span_text(env.src, decl.name.span));
        let ctx = Ctx {
            current_class: Some(&qname),
            ..*ctx
        };
        collect_members(&decl.members, &qname, &ctx, table, env);
    }
}

fn collect_members(
    members: &[ClassMember],
    qname: &QName,
    ctx: &Ctx<'_>,
    table: &mut SignatureTable,
    env: &mut Env<'_>,
) {
    // Needed only to decide `MethodSig::interface_private` below — a
    // `private` method modifier means something (`rule:classes/interface-private-methods`) exactly when
    // the enclosing declaration is an `interface`, not a `class`/`enum`.
    let is_interface = env
        .symbols
        .get(qname)
        .is_some_and(|sym| sym.kind == SymbolKind::Interface);
    reject_members_declared_twice(members, qname, env);
    if env.uses.is_on() {
        // At most one entry per member, so a file's part fills its map with one allocation.
        table.member_reads.reserve(members.len());
    }
    // Every method below inserts into this class's entry, so a fresh entry takes their room once.
    let methods = members
        .iter()
        .filter(|member| matches!(member.kind, ClassMemberKind::Method(_)))
        .count();
    table.reserve_fresh_methods(qname, methods);
    for member in members {
        // Each member's lookups go into a set of their own while it is
        // collected, so a lookup of the member can replay them.
        let reads = env
            .uses
            .is_on()
            .then(|| member_symbol(member, qname, env.src))
            .flatten();
        let file_uses = reads
            .is_some()
            .then(|| std::mem::replace(env.uses, nvs_hir::Uses::recording()));
        collect_member(member, qname, is_interface, ctx, table, env);
        if let (Some(symbol), Some(file_uses)) = (reads, file_uses) {
            let own = std::mem::replace(env.uses, file_uses);
            env.uses.absorb_from(&own);
            let own = if own.is_empty() {
                no_reads()
            } else {
                Arc::new(own)
            };
            table.member_reads.insert(symbol, own);
        }
    }
}

/// The reads of a member that reads nothing: one empty recording set for the
/// process, which every such member shares. **Cost:** one empty set, kept for
/// the life of the process.
fn no_reads() -> Arc<nvs_hir::Uses> {
    static EMPTY: std::sync::LazyLock<Arc<nvs_hir::Uses>> =
        std::sync::LazyLock::new(|| Arc::new(nvs_hir::Uses::recording()));
    Arc::clone(&EMPTY)
}

/// The symbol `member` is written as in a uses set (`nvs_hir::uses`), or
/// `None` for a member that is not a property, a method or a constant. The
/// symbol is one allocation, and a fold shares it.
fn member_symbol(member: &ClassMember, qname: &QName, src: &SourceFile) -> Option<Arc<str>> {
    let (sigil, name) = match &member.kind {
        ClassMemberKind::Property(p) => ("$", strip_sigil(span_text(src, p.name))),
        ClassMemberKind::Method(m) => ("", span_text(src, m.name)),
        ClassMemberKind::Const(c) => ("", span_text(src, c.name)),
        _ => return None,
    };
    let parts = [qname.as_str(), "::", sigil, name];
    Some(nvs_hir::qname::with_joined(
        parts.into_iter(),
        |text: &str| Arc::from(text),
    ))
}

/// Collects one member of `qname` into `table`.
fn collect_member(
    member: &ClassMember,
    qname: &QName,
    is_interface: bool,
    ctx: &Ctx<'_>,
    table: &mut SignatureTable,
    env: &mut Env<'_>,
) {
    match &member.kind {
        ClassMemberKind::Property(p) => {
            let ty = lower_type(&p.ty, ctx, env);
            let text = span_text(env.src, p.name);
            let name = strip_sigil(text).to_owned();
            let void_or_never = reject_void_or_never_property(p, ty, env);
            if p.covariant && p.modifiers.contains(&Modifier::Static) {
                report_misplaced_covariant(p.ty.span, "a static property", env);
            } else if p.covariant && p.modifiers.contains(&Modifier::Readonly) {
                report_misplaced_covariant(p.ty.span, "a `readonly` property", env);
            } else if p.covariant {
                table.record_narrowed(name.clone());
            }
            let is_lateinit = p.modifiers.contains(&Modifier::Lateinit);
            if is_lateinit {
                check_lateinit_property(p, env);
            }
            let hooks = declared_hooks(p);
            // A hooked property needs a value in its slot when something
            // reads the slot: a plain read where there is no `get` hook,
            // or a hook that reads `$this->name`. A property whose hooks
            // compute the value from other properties reads no slot.
            let reads_own_slot = p.hooks.is_none() || hooks_read_own_slot(p, &name, env.src);
            // A `set`-only redeclaration may inherit its parent's `get`
            // hook, which [`own_required_properties`] asks once every
            // class is known.
            let read_without_get = !reads_own_slot && hooks.set && !hooks.get;
            let slot_read = reads_own_slot || read_without_get;
            // A `void` or `never` property is already refused above, and
            // no value could initialize it or be its default.
            let required = p.default.is_none()
                && !void_or_never
                && slot_read
                && !is_lateinit
                && !env.interner.is_nullable(ty);
            let visibility = declared_visibility(&p.modifiers);
            // Evaluated here rather than at check time because this is
            // the one pass that holds the declared type and the written
            // expression together, and because it must happen exactly
            // once: `crate::defaults` reports a bad default, and a second
            // walk would report it twice.
            let default = p
                .default
                .as_ref()
                .filter(|_| !void_or_never)
                .and_then(|expr| crate::defaults::eval_property_default(expr, ty, ctx, env));
            // A `static` property occupies no instance slot, so its
            // constant goes to the other vector — the one
            // `nvs_runtime::Ctx` arms once per request rather than once
            // per `new`. See `ClassSignature::static_property_defaults`.
            let is_static_property = p.modifiers.contains(&Modifier::Static);
            // The initializer paired with the type it is written into —
            // see `SignatureTable::property_default_types` for why it is
            // collected here and not recorded into `env.exprs`, which this
            // pass deliberately points at a table that is thrown away.
            if let Some(default) = p.default.as_ref().filter(|_| !void_or_never) {
                table.property_default_types.push((default.span, ty));
            }
            let sig = table.entry(qname.clone());
            sig.properties.insert(Arc::from(name.as_str()), ty);
            if let Some(level) = visibility {
                sig.property_visibility.insert(name.clone(), level);
            }
            if let Some(level) = declared_set_visibility(&p.modifiers) {
                sig.property_set_visibility.insert(name.clone(), level);
            }
            if hooks != PropertyHooks::default() {
                sig.hooked_properties.insert(name.clone(), hooks);
            }
            if is_static_property {
                sig.static_properties.push((name.clone(), default));
            } else if let Some(default) = default {
                sig.property_defaults.push((name.clone(), default));
            }
            // A static property is deliberately **not** an `rule:classes/definite-property-initialization`
            // obligation: its storage is the request's rather than any
            // instance's, so no constructor can discharge one and the
            // declaration is the only place it can be initialized. Same
            // test, its own diagnostic, and reported here because this is
            // the pass that holds the type and the written default
            // together.
            if required && is_static_property {
                env.diags.report(
                    Diagnostic::error(
                        code::E_UNINITIALIZED_PROPERTY,
                        format!(
                            "the static property `${name}` has no initializer, and no \
                                 constructor can give it one"
                        ),
                    )
                    .with_primary(p.name, "never initialized")
                    .with_help(
                        "give it a value here (`= 0`), or declare it nullable so it starts \
                             each request at `null`",
                    ),
                );
            } else if required {
                sig.required_properties.push((name.clone(), p.name));
                if read_without_get {
                    sig.read_without_get.insert(name.clone());
                }
            }
            if p.modifiers.contains(&Modifier::Readonly) {
                sig.readonly_properties.insert(name.clone());
            }
            if is_lateinit {
                sig.lateinit_properties.insert(name);
            }
        }
        ClassMemberKind::Method(m) => {
            if let Some(property) = returned_property(m, env.src) {
                let method = span_text(env.src, m.name).to_owned();
                table
                    .entry(qname.clone())
                    .property_getters
                    .insert(method, property);
            }
            for p in &m.params {
                if p.modifiers.contains(&Modifier::Lateinit) {
                    env.diags.report(
                        Diagnostic::error(
                            code::E_LATEINIT_PROMOTED_PARAM,
                            "`lateinit` cannot be used on a constructor parameter",
                        )
                        .with_primary(p.name, "declared `lateinit` here")
                        .with_help(
                            "binding a parameter already assigns it — `lateinit` has \
                                 nothing left to defer",
                        ),
                    );
                }
            }
            // Each list is built straight into the signature's shared slice, one
            // allocation each, and a method with no parameters shares the empty one.
            let none = m.params.is_empty();
            let params: Arc<[TypeId]> = if none {
                Arc::default()
            } else {
                m.params
                    .iter()
                    .map(|p| lower_optional_type(p.ty.as_ref(), ctx, env))
                    .collect()
            };
            reject_void_or_never_params(&m.params, &params, env);
            let param_names: Arc<[String]> = if none {
                Arc::default()
            } else {
                m.params
                    .iter()
                    .map(|p| strip_sigil(span_text(env.src, p.name)).to_owned())
                    .collect()
            };
            let inout: Arc<[bool]> = if none {
                Arc::default()
            } else {
                m.params.iter().map(|p| p.inout).collect()
            };
            let covariant: Arc<[bool]> = if m.params.iter().any(|p| p.covariant) {
                m.params.iter().map(|p| p.covariant).collect()
            } else {
                Arc::default()
            };
            let param_text = crate::paths::declared_text(&m.params, ctx, env);
            let route_slots = crate::route_params::declared_slots(&m.params, ctx, env);
            let variadic = m.params.last().is_some_and(|p| p.variadic);
            let mut defaults = collect_defaults(&m.params, &params, ctx, env);
            crate::paths::resolve_defaults(&m.params, &param_text, &mut defaults, env);
            let return_ty = lower_optional_type(m.return_type.as_ref(), ctx, env);
            let returns_static = writes_static_return(m.return_type.as_ref());
            let mut params_bind_static: Vec<bool> = m
                .params
                .iter()
                .map(|p| static_use(p.ty.as_ref(), qname, env.src, true).binds)
                .collect();
            if !params_bind_static.contains(&true) {
                params_bind_static.clear();
            }
            let return_binds_static =
                static_use(m.return_type.as_ref(), qname, env.src, false).binds;
            let interface_private = is_interface && m.modifiers.contains(&Modifier::Private);
            let visibility = declared_visibility(&m.modifiers).unwrap_or(Visibility::Public);
            let is_static = m.modifiers.contains(&Modifier::Static);
            let name = span_text(env.src, m.name);
            if m.modifiers.contains(&Modifier::Final) {
                table
                    .entry(qname.clone())
                    .final_methods
                    .insert(name.to_owned());
            }
            // A `Core\Test::double` of this interface, or of one that extends it, may give
            // its own body for a public default method (`rule:testing/doubles`). The
            // double's class is made at run time, so no declaration in the graph says so,
            // and [`mark_overridden_methods`] cannot see it. A call that resolves to the
            // default body therefore always looks at the receiver's class. **What it
            // spends:** one method lookup per call to an interface's default method.
            if is_interface && m.body.is_some() && !interface_private && !is_static {
                table
                    .marks_of(qname.clone())
                    .overridden_methods
                    .insert(Arc::from(name));
            }
            if name == "constructor" {
                for p in m.params.iter().filter(|p| p.covariant) {
                    if !p.is_promoted() {
                        report_misplaced_covariant(
                            p.span,
                            "a constructor parameter that is not a property",
                            env,
                        );
                    } else if p.modifiers.contains(&Modifier::Readonly) {
                        report_misplaced_covariant(p.span, "a `readonly` property", env);
                    } else {
                        table.record_narrowed(strip_sigil(span_text(env.src, p.name)).to_owned());
                    }
                }
                record_promoted_properties(&m.params, &params, qname, table, env);
            } else {
                reject_promotion_outside_constructor(&m.params, name, env);
            }
            table.entry(qname.clone()).methods.insert(
                name.into(),
                MethodSig {
                    params,
                    param_names,
                    inout,
                    covariant,
                    variadic,
                    defaults: crate::ty::shared_list(defaults),
                    // `rule:security/unclassified-parameter-refuses-tainted` classifies a registry row's parameters,
                    // and nothing classifies a user-declared one — see
                    // `MethodSig::param_quals`.
                    param_quals: Arc::default(),
                    param_text,
                    // `rule:types/declaration`: a user-declared method
                    // has no type parameters to write.
                    core_class: None,
                    rare: RareSig {
                        route_slots,
                        params_bind_static,
                        ..RareSig::default()
                    }
                    .boxed(),
                    return_ty,
                    returns_static,
                    return_binds_static,
                    is_static,
                    interface_private,
                    visibility,
                    has_body: m.body.is_some(),
                    generator: m
                        .body
                        .as_ref()
                        .is_some_and(nvs_syntax::ast::is_generator_body),
                },
            );
        }
        // `rule:classes/no-free-functions-or-constants`'s class constant. Evaluated here for the reason a
        // property default is evaluated here — this is the one pass that
        // holds the declared type and the written value together — and
        // typed here because the alternative, `crate::consts`, runs before
        // there is an interner to intern an annotation with. See
        // [`ConstSig`].
        ClassMemberKind::Const(c) => {
            let name = span_text(env.src, c.name).to_owned();
            let ty = match &c.ty {
                Some(written) => lower_type(written, ctx, env),
                None => folded_const_ty(qname, &name, env),
            };
            let value = crate::defaults::eval_const_value(&c.value, ty, Some(ctx), env);
            // An unannotated constant is already `E0246`, and its type is
            // read off the value, so only a written type is checked.
            let refused = value.is_none()
                && c.ty.is_some()
                && reject_const_value_of_another_type(c, &name, ty, env);
            let visibility = declared_visibility(&c.modifiers).unwrap_or(Visibility::Public);
            table.entry(qname.clone()).constants.insert(
                name,
                ConstSig {
                    ty,
                    value,
                    refused,
                    visibility,
                },
            );
        }
        ClassMemberKind::Error => {}
        _ => {}
    }
}

/// Records each promoted constructor parameter (`constructor(public int $n)`,
/// [`nvs_syntax::ast::Param::is_promoted`]) as a property of `qname`, with the
/// type the parameter declares and the visibility its keyword names.
///
/// This is the whole of what "a promoted parameter *is* a property" means on
/// this side: [`resolve_property`] answers it, so a `$this->n` read, an
/// `$obj->n` access, an `rule:core-api/written-visibility` visibility check and `rule:classes/delegation-by-property`'s
/// `check_delegate_field` all see it with no case of their own.
/// [`crate::layout`] gives it the slot, and `nvs_ir::lower` emits the store.
///
/// Three of the maps beside `properties` are deliberately left alone.
/// **`required_properties`** is `rule:classes/definite-property-initialization`'s obligation, and a promoted
/// parameter discharges it by construction — the store is emitted from the
/// binding rather than written in the body, so there is nothing for a
/// constructor to be checked against. **`property_defaults`** holds what a
/// `new` arms a slot with before the constructor runs, and a promoted
/// parameter's `= expr` is the *parameter's* default, applied at the call
/// site by [`collect_defaults`] and stored by the same assignment every other
/// argument is. **`hooked_properties`** has no spelling to record: a
/// parameter list has nowhere to write a hook body.
fn record_promoted_properties(
    params: &[nvs_syntax::ast::Param],
    types: &[TypeId],
    qname: &QName,
    table: &mut SignatureTable,
    env: &mut Env<'_>,
) {
    for (p, &ty) in params.iter().zip(types) {
        if !p.is_promoted() {
            continue;
        }
        let name = strip_sigil(span_text(env.src, p.name)).to_owned();
        let sig = table.entry(qname.clone());
        sig.properties.insert(Arc::from(name.as_str()), ty);
        if p.modifiers.contains(&Modifier::Readonly) {
            sig.readonly_properties.insert(name.clone());
        }
        if let Some(level) = declared_set_visibility(&p.modifiers) {
            sig.property_set_visibility.insert(name.clone(), level);
        }
        if let Some(level) = declared_visibility(&p.modifiers) {
            sig.property_visibility.insert(name, level);
        }
    }
}

/// `E0304` at the second declaration of a property, method or constant name
/// in one member list, in source order. Each name has one slot or one body,
/// so the second would replace the first or reach code generation as a
/// duplicate. A promoted parameter of the
/// `constructor` is a property declaration at its own position, so it
/// collides with a property written before or after the constructor.
///
/// Properties, methods and constants are three name spaces: `$x`, `x()` and
/// `X` never collide with each other. Names compare exactly, because names
/// are case-sensitive (`rule:classes/names-resolve-case-sensitively`).
fn reject_members_declared_twice(members: &[ClassMember], qname: &QName, env: &mut Env<'_>) {
    let mut properties: FxHashMap<&str, Span> = FxHashMap::default();
    let mut methods: FxHashMap<&str, Span> = FxHashMap::default();
    let mut constants: FxHashMap<&str, Span> = FxHashMap::default();
    let src = env.src;
    let mut twice: Vec<(&'static str, String, Span, Span)> = Vec::new();
    for member in members {
        match &member.kind {
            ClassMemberKind::Property(p) => {
                let name = strip_sigil(span_text(src, p.name));
                if let Some(&first) = properties.get(name) {
                    twice.push(("property", format!("${name}"), p.name, first));
                } else {
                    properties.insert(name, p.name);
                }
            }
            ClassMemberKind::Method(m) => {
                let name = span_text(src, m.name);
                if let Some(&first) = methods.get(name) {
                    twice.push(("method", format!("{name}()"), m.name, first));
                } else {
                    methods.insert(name, m.name);
                }
                if name != "constructor" {
                    continue;
                }
                for p in m.params.iter().filter(|p| p.is_promoted()) {
                    let name = strip_sigil(span_text(src, p.name));
                    if let Some(&first) = properties.get(name) {
                        twice.push(("property", format!("${name}"), p.name, first));
                    } else {
                        properties.insert(name, p.name);
                    }
                }
            }
            ClassMemberKind::Const(c) => {
                let name = span_text(src, c.name);
                if let Some(&first) = constants.get(name) {
                    twice.push(("constant", name.to_owned(), c.name, first));
                } else {
                    constants.insert(name, c.name);
                }
            }
            _ => {}
        }
    }
    for (kind, name, at, first) in twice {
        env.diags.report(
            Diagnostic::error(
                code::E_DUPLICATE_DECLARATION,
                format!("`{qname}` declares the {kind} `{name}` twice"),
            )
            .with_primary(at, "declared again here")
            .with_secondary(first, "first declared here")
            .with_help(format!(
                "a class has one {kind} of each name. Delete one of the two declarations, or \
                 give one of them another name"
            )),
        );
    }
}

/// `E0742` for a property declared `void` or `never`, and whether it reported
/// one. `rule:types/grammar` makes both return-only: no value has either type,
/// so the property could never be given one. The caller then skips the
/// default and the initialization obligation, which would report the same
/// mistake a second time under another code.
fn reject_void_or_never_property(p: &PropertyMember, ty: TypeId, env: &mut Env<'_>) -> bool {
    let atom = match env.interner.get(ty) {
        Ty::Void => "void",
        Ty::Never => "never",
        _ => return false,
    };
    env.diags.report(
        Diagnostic::error(
            code::E_VOID_OR_NEVER_OUTSIDE_RETURN,
            format!("`{atom}` is a return type only, and this is a property"),
        )
        .with_primary(p.ty.span, format!("declared `{atom}` here"))
        .with_help(
            "no value has this type, so the property could never have a value. Write the type \
             of the value the property contains",
        ),
    );
    true
}

/// `E0401` at a class constant whose value is a constant of another type than
/// the one it declares: `const uint W = -1;` or `const int S = "a";`, and
/// whether it reported one. The value is folded with no declared type, and a
/// value that folds there but not at the declared type does not fit it.
///
/// A value that folds at neither is left to the read, which reports `E0792`
/// for a value with no constant form ([`crate::expr::members`]). So is a
/// declared type the literal grid does not place a value in, such as `mixed`,
/// `bytes`, a shape or a class: [`crate::defaults::eval_const_value`] gives
/// `None` there for a value that fits too.
fn reject_const_value_of_another_type(
    c: &nvs_syntax::ast::ConstMember,
    name: &str,
    declared: TypeId,
    env: &mut Env<'_>,
) -> bool {
    if !placed_by_the_literal_grid(declared, env)
        || crate::defaults::fold_constant_value(&c.value, None, env).is_none()
    {
        return false;
    }
    let want = env.interner.describe(declared);
    let Some(diag) = crate::expr::assign::type_mismatch(
        &[declared],
        format!("the value of the constant `{name}` does not have its declared type `{want}`"),
        env,
    ) else {
        return false;
    };
    env.diags.report(
        diag.with_primary(c.value.span, format!("this value is not of type `{want}`"))
            .with_help("write a value of the declared type, or change the type of the constant"),
    );
    true
}

/// Whether every part of `ty` is a type [`crate::defaults::literal_default`]
/// places a written value in: a scalar, a `string`, a single value, `null`,
/// and an array or a union of those.
fn placed_by_the_literal_grid(ty: TypeId, env: &Env<'_>) -> bool {
    match env.interner.get(ty) {
        Ty::Null
        | Ty::Bool
        | Ty::True
        | Ty::False
        | Ty::Int
        | Ty::Uint
        | Ty::Float
        | Ty::Decimal
        | Ty::String
        | Ty::TaintedString
        | Ty::SecretString
        | Ty::SecretTaintedString
        | Ty::SingleValueString(_)
        | Ty::SingleValueInt(_) => true,
        Ty::Array(element, _) => placed_by_the_literal_grid(*element, env),
        Ty::Union(members) => members.iter().all(|&m| placed_by_the_literal_grid(m, env)),
        _ => false,
    }
}

/// `rule:types/grammar`: `void` and `never` are return-only, so neither is a parameter.
///
/// Read off the *lowered* type rather than the written spelling, so a `type`
/// alias resolving to one is refused with the same code as the keyword — and
/// so a qualifier or a `?` wrapper, neither of which can produce `Ty::Void` or
/// `Ty::Never` at the top level, is left to the rules that already own it.
///
/// Here rather than in [`crate::check`] because that pass returns early for an
/// abstract method and an interface signature, and the declaration is just as
/// uncallable without a body.
fn reject_void_or_never_params(
    params: &[nvs_syntax::ast::Param],
    lowered: &[TypeId],
    env: &mut Env<'_>,
) {
    for (p, &ty) in params.iter().zip(lowered) {
        let atom = match env.interner.get(ty) {
            Ty::Void => "void",
            Ty::Never => "never",
            _ => continue,
        };
        let span = p.ty.as_ref().map_or(p.name, |t| t.span);
        let why = match atom {
            "void" => "`void` is the absence of a value, so no argument satisfies it",
            _ => "`never` is the empty type, so no argument satisfies it",
        };
        env.diags.report(
            Diagnostic::error(
                code::E_VOID_OR_NEVER_OUTSIDE_RETURN,
                format!("`{atom}` is a return type only, and this is a parameter"),
            )
            .with_primary(span, format!("declared `{atom}` here"))
            .with_help(format!(
                "{why} — a method declaring one can never be called. Write the type the \
                 argument actually has, or drop the parameter"
            )),
        );
    }
}

/// `E0882` for a `covariant` written on `what`, where no value of a wider type
/// can enter: a constructor parameter, a static or `readonly` property and an
/// anonymous function's parameter
/// (`rule:classes/a-covariant-type-is-checked-where-a-value-enters`).
pub(crate) fn report_misplaced_covariant(at: Span, what: &str, env: &mut Env<'_>) {
    env.diags.report(
        Diagnostic::error(
            code::E_COVARIANT_MISPLACED,
            format!("`covariant` cannot be used on {what}"),
        )
        .with_primary(at, "`covariant` is written here")
        .with_help(
            "`covariant` is for a parameter of a method that replaces a parent's method, and for \
             a property that a parent class declares. Remove it here",
        ),
    );
}

/// Refuses a visibility keyword on the parameter of a method that is not the
/// `constructor` (`E0722`), which is `rule:classes/delegation-by-property`'s own backlog line.
///
/// [`record_promoted_properties`] above is only ever reached from a
/// constructor, so the keyword written anywhere else declared nothing, took no
/// slot and was silently ignored — PHP refuses it, and so does this. The
/// judgement is [`nvs_syntax::ast::Param::is_promoted`]'s, unchanged: that
/// predicate deliberately does not ask which method encloses it, because that
/// is this caller's question and no other's.
///
/// Widening promotion to every method was never the alternative. A property is
/// a slot on an instance, armed once where the instance is made, and an
/// ordinary method has no such moment — it may be called any number of times,
/// or none.
fn reject_promotion_outside_constructor(
    params: &[nvs_syntax::ast::Param],
    method: &str,
    env: &mut Env<'_>,
) {
    for p in params {
        if !p.is_promoted() {
            continue;
        }
        let keyword = match declared_visibility(&p.modifiers) {
            Some(Visibility::Public) => "public",
            Some(Visibility::Protected) => "protected",
            Some(Visibility::Private) => "private",
            None => continue,
        };
        env.diags.report(
            Diagnostic::error(
                code::E_PROMOTED_PARAM_OUTSIDE_CONSTRUCTOR,
                format!(
                    "`{keyword}` on a parameter promotes it to a property, and only a \
                     `constructor` declares one"
                ),
            )
            .with_primary(p.span, format!("declared `{keyword}` on `{method}`"))
            .with_help(
                "drop the keyword — a parameter is a binding here. To declare a property, \
                 write it on the class or promote it in the `constructor`",
            ),
        );
    }
}

/// Evaluates every written `= expr` parameter default in `params` against its
/// own already-lowered type from `types`, and enforces the one ordering rule
/// they carry: no required parameter may follow an optional one.
///
/// The ordering check is here rather than in [`crate::defaults`] because it is
/// a property of the *list*, not of any one default — and it is what makes
/// [`MethodSig::required`] a count of leading entries rather than a scan.
/// A parameter whose default failed to evaluate is left required: the
/// diagnostic already fired, and treating it as optional would report a second
/// one at every call that omitted it.
///
/// A variadic parameter never carries a default — `...$rest` already accepts
/// zero arguments — so it is skipped rather than diagnosed for having none.
fn collect_defaults(
    params: &[nvs_syntax::ast::Param],
    types: &[TypeId],
    ctx: &Ctx<'_>,
    env: &mut Env<'_>,
) -> Vec<Option<crate::defaults::ConstArg>> {
    let mut out: Vec<Option<crate::defaults::ConstArg>> = Vec::with_capacity(params.len());
    let mut seen_optional = false;
    for (p, &ty) in params.iter().zip(types) {
        let Some(expr) = p.default.as_ref() else {
            if seen_optional && !p.variadic {
                env.diags.report(
                    Diagnostic::error(
                        code::E_PARAM_DEFAULT_ORDER,
                        "a parameter with no default cannot follow one that has a default",
                    )
                    .with_primary(p.name, "this parameter has no default")
                    .with_help(
                        "arguments are matched positionally, so nothing could ever reach this \
                         parameter without also supplying the optional one before it — move it \
                         ahead of them, or give it a default too",
                    ),
                );
            }
            out.push(None);
            continue;
        };
        seen_optional = true;
        out.push(crate::defaults::eval_param_default(expr, ty, ctx, env));
    }
    out
}

/// Which hooks `p` declares *with a body* — a bodiless `get;` in an
/// interface or abstract class declares a requirement, not code to call, so
/// it contributes nothing here.
/// Whether one of `p`'s hooks reads `$this->name`, the property's own backing
/// slot. Such a slot needs a value before the first read, as a plain property
/// does. A hook that computes the value from other properties reads no slot,
/// and neither does the target of a plain `$this->name = v`.
fn hooks_read_own_slot(p: &PropertyMember, name: &str, src: &SourceFile) -> bool {
    use nvs_syntax::ast::{AssignOp, Expr, ExprKind, MemberName, PropertyHookBody};
    use nvs_syntax::visit::{StmtChild, each_child_expr, each_child_of_stmt};
    fn is_slot(e: &Expr, name: &str, src: &SourceFile) -> bool {
        matches!(
            &e.kind,
            ExprKind::PropertyAccess {
                object,
                property: MemberName::Ident(span),
                ..
            } if crate::expr::is_this_receiver(&object.expr(), src)
                && strip_sigil(span_text(src, *span)) == name
        )
    }
    fn in_expr(e: &Expr, name: &str, src: &SourceFile) -> bool {
        if is_slot(e, name, src) {
            return true;
        }
        if let ExprKind::Assign {
            op: AssignOp::Assign,
            sides,
            ..
        } = &e.kind
            && is_slot(&sides.target, name, src)
        {
            return in_expr(&sides.value, name, src);
        }
        let mut found = false;
        each_child_expr(e, &mut |child| found = found || in_expr(child, name, src));
        found
    }
    fn in_stmt(s: &nvs_syntax::ast::Stmt, name: &str, src: &SourceFile) -> bool {
        let mut found = false;
        each_child_of_stmt(s, &mut |child| {
            found = found
                || match child {
                    StmtChild::Stmt(s) => in_stmt(s, name, src),
                    StmtChild::Expr(e) => in_expr(e, name, src),
                };
        });
        found
    }
    p.hooks.iter().flatten().any(|hook| match &hook.body {
        Some(PropertyHookBody::Expr(e)) => in_expr(e, name, src),
        Some(PropertyHookBody::Block(block)) => block.stmts.iter().any(|s| in_stmt(s, name, src)),
        None => false,
    })
}

fn declared_hooks(p: &PropertyMember) -> PropertyHooks {
    let mut out = PropertyHooks::default();
    for hook in p.hooks.iter().flatten() {
        if hook.body.is_none() {
            continue;
        }
        match hook.kind {
            nvs_syntax::ast::PropertyHookKind::Get => out.get = true,
            nvs_syntax::ast::PropertyHookKind::Set => out.set = true,
        }
    }
    out
}

/// Validates a `lateinit` property against `rule:classes/lateinit-restrictions`: every type is
/// admitted, and `readonly` beside it is refused. A promoted parameter is refused where promotion
/// is recorded.
fn check_lateinit_property(p: &PropertyMember, env: &mut Env<'_>) {
    if p.modifiers.contains(&Modifier::Readonly) {
        env.diags.report(
            Diagnostic::error(
                code::E_LATEINIT_READONLY_CONFLICT,
                "`lateinit` cannot be combined with `readonly`",
            )
            .with_primary(p.name, "both modifiers declared on this property")
            .with_help(
                "`readonly` requires assignment during construction; `lateinit` requires \
                 assignment after it — pick one",
            ),
        );
    }
}

/// Looks `name` up as a property on `qname`, falling back to walking its
/// `extends`/`implements` ancestors — the same shape
/// `nvs_hir::members::member_declared` already walks for existence-only
/// checking, generalised to return the type found rather than a bool.
#[must_use]
pub fn resolve_property(
    qname: &QName,
    name: &str,
    table: &SignatureTable,
    graph: &ClassGraph,
) -> Option<TypeId> {
    resolve_property_owned(qname, name, table, graph).map(|(_, ty)| ty)
}

/// [`resolve_property`], plus the [`QName`] that actually *declares* the
/// property — the receiver's own class, or whichever ancestor it inherited
/// the declaration from.
///
/// Separate from [`resolve_property`] because only one caller needs the
/// owner: a hooked property's compiled hook is labelled with its declaring
/// class ([`hook_label`]), the same way a method call names the class that
/// declares the method rather than the one the call was written on. A field
/// *slot* needs no such thing — [`crate::layout`] flattens an ancestor's
/// slots into every subclass, so a `FieldGet` names the receiver's own class.
#[must_use]
pub fn resolve_property_owned(
    qname: &QName,
    name: &str,
    table: &SignatureTable,
    graph: &ClassGraph,
) -> Option<(QName, TypeId)> {
    let found = nvs_hir::find_in_ancestors(qname, graph, |class| {
        let ty = *table.get(class)?.properties.get(name)?;
        Some((class, ty))
    })
    .map(|(owner, ty)| (owner.clone(), ty));
    table.note_lookup(qname, found.as_ref().map(|(owner, _)| owner), "$", name);
    found
}

/// The type of a class constant whose declaration writes no annotation: the
/// type of the value [`crate::consts`] folded it to, and `mixed` where that
/// fold produced [`crate::consts::ConstValue::Ineligible`] or nothing at all.
///
/// [`ConstSig::ty`] owns why this is a fallback rather than a diagnostic — an
/// unannotated `const` parses, so a read of one still has to answer something,
/// and the value's own type is the closest thing to a declaration the source
/// contains. A `string` constant answers `string` rather than
/// `rule:types/single-value-types`'s single-value type:
/// `rule:types/constant-in-type-position`'s fold is what a use in *type*
/// position gets, and a read is an ordinary expression.
fn folded_const_ty(qname: &QName, name: &str, env: &mut Env<'_>) -> TypeId {
    let (consts, graph) = (env.consts, env.graph);
    match consts.get(qname, name, graph) {
        Some(crate::consts::ConstValue::Str(_)) => env.interner.string(),
        Some(crate::consts::ConstValue::Int(_)) => env.interner.int(),
        Some(crate::consts::ConstValue::Bool(_)) => env.interner.bool_ty(),
        Some(crate::consts::ConstValue::Float(_)) => env.interner.float(),
        Some(crate::consts::ConstValue::Decimal { .. }) => env.interner.decimal(),
        Some(crate::consts::ConstValue::Ineligible) | None => env.interner.mixed(),
    }
}

/// Looks `name` up as a class constant on `qname`, falling back to walking its
/// `extends`/`implements` ancestors — [`resolve_property`]'s walk, for the
/// same reason [`crate::consts::ConstTable`]'s own lookup walks both edges: a
/// constant may be declared on an interface and reached through either link.
#[must_use]
pub fn resolve_const<'t>(
    qname: &QName,
    name: &str,
    table: &'t SignatureTable,
    graph: &ClassGraph,
) -> Option<&'t ConstSig> {
    resolve_const_owned(qname, name, table, graph).map(|(_, sig)| sig)
}

/// [`resolve_const`]'s walk with the class it stopped at, which is the class
/// that **declares** the constant and not the one the read was written on.
///
/// The distinction is [`resolve_property_owned`]'s: a name is what an
/// occurrence of a member is keyed by, and `Child::LIMIT` and `Parent::LIMIT`
/// are one declaration read two ways, so recording the written class would key
/// the read under a symbol nothing declares.
#[must_use]
pub fn resolve_const_owned<'t>(
    qname: &QName,
    name: &str,
    table: &'t SignatureTable,
    graph: &ClassGraph,
) -> Option<(QName, &'t ConstSig)> {
    // The classes walked so far, borrowed. A chain is a few classes long, so a scan finds a
    // repeat, and a constant the class itself declares allocates nothing.
    let mut seen = Vec::new();
    let found = resolve_const_rec(qname, name, table, graph, &mut seen);
    table.note_lookup(qname, found.as_ref().map(|(owner, _)| owner), "", name);
    found
}

fn resolve_const_rec<'t, 'g>(
    qname: &'g QName,
    name: &str,
    table: &'t SignatureTable,
    graph: &'g ClassGraph,
    seen: &mut Vec<&'g QName>,
) -> Option<(QName, &'t ConstSig)> {
    if seen.contains(&qname) {
        return None;
    }
    if let Some(sig) = table.get(qname)
        && let Some(found) = sig.constants.get(name)
    {
        return Some((qname.clone(), found));
    }
    let links = graph.get(qname)?;
    if links.extends.is_empty() && links.implements.is_empty() {
        return None;
    }
    seen.push(qname);
    links
        .extends
        .iter()
        .chain(links.implements.iter())
        .find_map(|parent| resolve_const_rec(parent, name, table, graph, seen))
}

/// The declared **read** visibility of `owner::$name` — `owner` being the
/// declaring class [`resolve_property_owned`] returned, not the class the
/// access was written on, since that is where the keyword is.
///
/// `public` where no entry exists, and that is not a default in `rule:core-api/written-visibility`'s
/// sense: a property with no entry is one no user declaration wrote, which
/// today means a `Core` class installed through [`SignatureTable::seed_class`].
#[must_use]
pub fn property_visibility(owner: &QName, name: &str, table: &SignatureTable) -> Visibility {
    table
        .get(owner)
        .and_then(|sig| sig.property_visibility.get(name).copied())
        .unwrap_or(Visibility::Public)
}

/// Whether `owner::$name` was declared `readonly` — `owner` being the
/// declaring class [`resolve_property_owned`] returned, for the same reason
/// [`property_visibility`] wants it: that is where the keyword is written, and
/// a subclass neither adds the modifier to an inherited property nor takes it
/// away.
///
/// `false` where no entry exists, which is every `Core` class and every
/// synthesized declaration — only user source can write the modifier at all.
#[must_use]
pub fn property_is_readonly(owner: &QName, name: &str, table: &SignatureTable) -> bool {
    table
        .get(owner)
        .is_some_and(|sig| sig.readonly_properties.contains(name))
}

/// Whether `qname` was declared `final` — the question a subclass's `extends`
/// clause asks, and the only one the modifier answers on a class.
#[must_use]
pub fn class_is_final(qname: &QName, table: &SignatureTable) -> bool {
    table.get(qname).is_some_and(|sig| sig.is_final)
}

/// Whether `owner::name` was declared `final` — `owner` being the class
/// [`resolve_method`] returned, since that is where the keyword is written.
///
/// Asked of an *ancestor* only: a class's own `final` method is a promise to
/// its subclasses and never a constraint on itself.
#[must_use]
pub fn method_is_final(owner: &QName, name: &str, table: &SignatureTable) -> bool {
    table
        .get(owner)
        .is_some_and(|sig| sig.final_methods.contains(name))
}

/// Whether a member declared at `level` on `owner` is reachable from code
/// written inside `accessing` — `None` for file scope, a plain function, or a
/// anonymous function's body that is not inside a class.
///
/// The question is asked of the **accessing** class and never of the
/// receiver's static type: `$other->secret` inside `Secret`'s own method is
/// legal precisely because visibility is a property of where the code is
/// written. `protected` reaches down an `extends`/`implements` chain via
/// [`nvs_hir::implements_interface`] — the same ancestor walk
/// [`resolve_property_owned`] used to find the declaration in the first
/// place — and never up one: a superclass does not see a subclass's members.
#[must_use]
pub fn is_visible_from(
    level: Visibility,
    owner: &QName,
    accessing: Option<&QName>,
    graph: &ClassGraph,
) -> bool {
    match level {
        Visibility::Public => true,
        Visibility::Private => accessing == Some(owner),
        Visibility::Protected => accessing
            .is_some_and(|from| from == owner || nvs_hir::implements_interface(from, owner, graph)),
    }
}

/// [`is_visible_from`] for the body `ctx` is checking, which also admits test code reaching a
/// `private` or `protected` member of a class declared in the file being checked
/// (`rule:testing/private-in-the-same-file`).
///
/// The file is the one that declares `owner`, read off its symbol, so a test in another file is
/// held to the public contract even where it extends the class. A non-test method in the same
/// file is held to [`is_visible_from`] alone. Test code never reaches a build
/// (`rule:testing/tests-never-reach-a-build`), so what it is admitted to here is never reachable
/// from a request.
pub(crate) fn is_visible_here(
    level: Visibility,
    owner: &QName,
    ctx: &crate::Ctx<'_>,
    env: &Env<'_>,
) -> bool {
    // Inside an `extend` block the place is the block, never its type.
    let accessing = env.extend_block.as_ref().or(ctx.current_class);
    is_visible_from(level, owner, accessing, env.graph)
        || (ctx.in_test_code
            && env
                .symbols
                .get(owner)
                .is_some_and(|symbol| symbol.decl_span.file == env.src.id()))
}

/// Which `rule:classes/property-hooks` hooks the property `owner::$name` declares — `owner`
/// being the *declaring* class [`resolve_property_owned`] returned, not the
/// class the access was written on. [`PropertyHooks::default`] (neither hook)
/// for an ordinary stored property.
#[must_use]
pub fn hooks_of(owner: &QName, name: &str, table: &SignatureTable) -> PropertyHooks {
    table
        .get(owner)
        .and_then(|sig| sig.hooked_properties.get(name).copied())
        .unwrap_or_default()
}

/// Whether a declaration's written return type is exactly the `static` atom —
/// what [`MethodSig::returns_static`] records, and the one spelling `rule:statements/static-is-a-member-modifier`'s late static binding takes.
///
/// Read off the *written* type rather than the lowered one, because lowering
/// is precisely what loses the distinction: [`crate::lower::lower_type`]
/// interns `static` and `self` to the same class. A `?static`, an
/// `array<static>` or a union is not this: [`static_use`] reads those, and a
/// call binds them through [`MethodSig::return_binds_static`].
#[must_use]
pub(crate) fn writes_static_return(ty: Option<&Type>) -> bool {
    matches!(ty, Some(t) if matches!(t.kind, TypeKind::Atom(TypeAtom::StaticTy)))
}

/// Where a written parameter or return type uses `static`, as
/// [`static_use`] reads it off the declaration.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct StaticUse {
    /// A call binds `static` here to the class it names
    /// (`rule:statements/static-is-a-member-modifier`), through [`bind_static`].
    pub binds: bool,
    /// `static` is written inside a `property<…>`, so inside the body the value
    /// may name a property only the called subclass declares.
    pub in_key: bool,
    /// `static` is written directly among the parameters of the callable that
    /// is the parameter's own type, as in `callable(static)`. Inside the body
    /// the value is a plain `callable` ([`static_callback_as_callable`]).
    pub in_callable: bool,
}

/// Reads where `ty` writes `static`, for the class `declaring` that declares it.
///
/// [`crate::lower::lower_type`] interns `static` as the declaring class, and
/// [`bind_static`] rewrites every occurrence of that class. So a type that
/// also writes `self` or the declaring class's own name does not bind: the
/// rewrite could not tell the two apart, and the declaring class is the sound
/// answer for both.
///
/// `param` is true for a parameter's type. There a `static` written directly
/// among the parameters of the parameter's own callable binds, as in
/// `callable(static)`, `?callable(static, int)` and `callable(static)|null`
/// ([`StaticUse::in_callable`]). The body sees a plain `callable`, and only a
/// call that passes the called class is proven. Every deeper `static` among a
/// callable's parameters does not bind: in an `array<callable(static)>`, a
/// shape field, a nested callable, and a return type. The body could call
/// such a callable with an instance of the declaring class.
pub(crate) fn static_use(
    ty: Option<&Type>,
    declaring: &QName,
    src: &SourceFile,
    param: bool,
) -> StaticUse {
    #[derive(Default)]
    struct Walk {
        writes: bool,
        blocked: bool,
        in_key: bool,
        in_callable: bool,
    }
    fn visit(
        ty: &Type,
        in_param: bool,
        in_key: bool,
        short: &str,
        src: &SourceFile,
        out: &mut Walk,
    ) {
        match &ty.kind {
            TypeKind::Nullable(t) | TypeKind::Paren(t) => {
                visit(t, in_param, in_key, short, src, out)
            }
            TypeKind::Union(items) | TypeKind::Intersection(items) => {
                for t in items {
                    visit(t, in_param, in_key, short, src, out);
                }
            }
            TypeKind::Atom(atom) => match atom {
                TypeAtom::StaticTy => {
                    out.writes = true;
                    out.blocked |= in_param;
                    out.in_key |= in_key;
                }
                TypeAtom::SelfTy => out.blocked = true,
                TypeAtom::Name(name, args) => {
                    let text = span_text(src, name.span);
                    out.blocked |= text.rsplit('\\').next() == Some(short);
                    for t in args {
                        visit(t, in_param, in_key, short, src, out);
                    }
                }
                TypeAtom::Array(Some(t), key) => {
                    if let Some(key) = key {
                        visit(key, in_param, in_key, short, src, out);
                    }
                    visit(t, in_param, in_key, short, src, out);
                }
                TypeAtom::ClassRef(t) => {
                    visit(t, in_param, in_key, short, src, out);
                }
                TypeAtom::PropertyKey(t) | TypeAtom::PropertyPath(t) => {
                    visit(t, in_param, true, short, src, out);
                }
                TypeAtom::StringHoles { key, .. } => {
                    visit(key, in_param, in_key, short, src, out);
                }
                TypeAtom::Shape(fields) => {
                    for f in fields {
                        visit(&f.ty, in_param, in_key, short, src, out);
                    }
                }
                TypeAtom::CallableSig { params, ret } => {
                    for t in params {
                        visit(t, true, in_key, short, src, out);
                    }
                    visit(ret, in_param, in_key, short, src, out);
                }
                _ => {}
            },
            _ => {}
        }
    }
    let Some(ty) = ty else {
        return StaticUse::default();
    };
    let mut walk = Walk::default();
    let short = declaring.short_name();
    match top_callable(ty).filter(|_| param) {
        Some((params, ret)) => {
            for t in params {
                if is_static_atom(t) {
                    walk.writes = true;
                    walk.in_callable = true;
                } else {
                    visit(t, true, false, short, src, &mut walk);
                }
            }
            visit(ret, false, false, short, src, &mut walk);
        }
        None => visit(ty, false, false, short, src, &mut walk),
    }
    let binds = walk.writes && !walk.blocked;
    StaticUse {
        binds,
        in_key: binds && walk.in_key,
        in_callable: binds && walk.in_callable,
    }
}

/// The parameters and return of the callable `ty` is, through `?`, `( )` and
/// a union whose other members are all `null`.
fn top_callable(ty: &Type) -> Option<(&[Type], &Type)> {
    match &ty.kind {
        TypeKind::Nullable(t) | TypeKind::Paren(t) => top_callable(t),
        TypeKind::Union(items) => {
            let mut found = None;
            for t in items {
                match &t.kind {
                    TypeKind::Atom(TypeAtom::Null) => {}
                    _ if found.is_none() => found = Some(top_callable(t)?),
                    _ => return None,
                }
            }
            found
        }
        TypeKind::Atom(TypeAtom::CallableSig { params, ret }) => Some((params, ret)),
        _ => None,
    }
}

/// Whether `ty` is `static` or `?static`, through `( )`.
fn is_static_atom(ty: &Type) -> bool {
    match &ty.kind {
        TypeKind::Nullable(t) | TypeKind::Paren(t) => is_static_atom(t),
        TypeKind::Atom(TypeAtom::StaticTy) => true,
        _ => false,
    }
}

/// Which parameters of a parameter's own callable are `static`, left to right,
/// for a type [`static_use`] reports [`StaticUse::in_callable`] for.
pub(crate) fn static_callback_positions(ty: &Type) -> Vec<bool> {
    top_callable(ty).map_or_else(Vec::new, |(params, _)| {
        params.iter().map(is_static_atom).collect()
    })
}

/// `id` as a method body sees a parameter [`static_use`] reports
/// [`StaticUse::in_callable`] for: each written callable signature is a plain
/// `callable`, and a `null` member stays.
///
/// The caller passed a function for the class the call named, and the body
/// does not know which class that is. A call through the parameter in the
/// body is still proven where each `static` argument is the called class
/// (`crate::expr::calls::check_call_through_static_callback`).
pub(crate) fn static_callback_as_callable(
    id: TypeId,
    interner: &mut crate::ty::TypeInterner,
) -> TypeId {
    match interner.get(id).clone() {
        Ty::CallableSig { .. } => interner.callable(),
        Ty::Union(members) => {
            let members: Vec<TypeId> = members
                .iter()
                .map(|m| static_callback_as_callable(*m, interner))
                .collect();
            interner.make_union(members)
        }
        _ => id,
    }
}

/// `id` with every occurrence of the class `declaring` replaced by `to` — the
/// class a call names, for a position [`static_use`] says binds `static`.
///
/// The bare class is replaced, and so is each type argument of a generic
/// class, so `Core\ObjectMap<string, static>` binds as `array<static>` does.
/// The declaring class never carries arguments here, because [`static_use`]
/// blocks a type that writes its class's own name.
pub(crate) fn bind_static(
    id: TypeId,
    declaring: &QName,
    to: TypeId,
    interner: &mut crate::ty::TypeInterner,
) -> TypeId {
    match interner.get(id).clone() {
        Ty::Class(q, args) if &q == declaring && args.is_empty() => to,
        Ty::Class(q, args) if !args.is_empty() => {
            let args: Vec<TypeId> = args
                .iter()
                .map(|a| bind_static(*a, declaring, to, interner))
                .collect();
            interner.generic_class(q, args)
        }
        Ty::Array(elem, key) => {
            let elem = bind_static(elem, declaring, to, interner);
            interner.array_keyed(elem, key)
        }
        Ty::ClassRef(inner) => {
            let inner = bind_static(inner, declaring, to, interner);
            interner.class_ref(inner)
        }
        Ty::PropertyKey(inner) => {
            let inner = bind_static(inner, declaring, to, interner);
            interner.property_key(inner)
        }
        Ty::PropertyPath(inner) => {
            let inner = bind_static(inner, declaring, to, interner);
            interner.property_path(inner)
        }
        Ty::StringHoles { key, tainted } => {
            let key = bind_static(key, declaring, to, interner);
            interner.string_holes(key, tainted)
        }
        Ty::Union(members) => {
            let members: Vec<TypeId> = members
                .iter()
                .map(|m| bind_static(*m, declaring, to, interner))
                .collect();
            interner.make_union(members)
        }
        Ty::Intersection(members) => {
            let members: Vec<TypeId> = members
                .iter()
                .map(|m| bind_static(*m, declaring, to, interner))
                .collect();
            interner.make_intersection(members)
        }
        Ty::Shape(fields) => {
            let fields: Vec<crate::ty::ShapeField> = fields
                .iter()
                .map(|f| crate::ty::ShapeField {
                    name: f.name.clone(),
                    ty: bind_static(f.ty, declaring, to, interner),
                    required: f.required,
                })
                .collect();
            interner.shape(fields)
        }
        // A parameter's `callable(static)` binds its parameters too, and
        // [`static_use`] blocks every deeper `static` among them.
        Ty::CallableSig { params, ret } => {
            let params: Vec<TypeId> = params
                .iter()
                .map(|p| bind_static(*p, declaring, to, interner))
                .collect();
            let ret = bind_static(ret, declaring, to, interner);
            interner.callable_sig(params, ret)
        }
        _ => id,
    }
}

/// `id` as a method body sees a parameter whose `static` is written inside a
/// `property<…>` or a `propertyPath<…>`: each `property<C>` and
/// `propertyPath<C>` of the declaring class is a `string`.
///
/// The caller may pass a key or a path of a subclass, and the body does not
/// know which one, so the value is the name or the dotted path as text.
/// Converting it back with `as property<…>` or `as propertyPath<…>` is checked
/// at run time.
pub(crate) fn static_key_as_text(
    id: TypeId,
    declaring: &QName,
    interner: &mut crate::ty::TypeInterner,
) -> TypeId {
    match interner.get(id).clone() {
        Ty::PropertyKey(inner) | Ty::PropertyPath(inner) if matches!(interner.get(inner), Ty::Class(q, args) if q == declaring && args.is_empty()) => {
            interner.string()
        }
        // A `string<K>` over such a key is its text, for the same reason.
        Ty::StringHoles { key, tainted } if static_key_as_text(key, declaring, interner) != key => {
            crate::expr::quals::qualified_scalar(false, tainted, false, interner)
        }
        Ty::Array(elem, key) => {
            let elem = static_key_as_text(elem, declaring, interner);
            interner.array_keyed(elem, key)
        }
        Ty::Union(members) => {
            let members: Vec<TypeId> = members
                .iter()
                .map(|m| static_key_as_text(*m, declaring, interner))
                .collect();
            interner.make_union(members)
        }
        Ty::Shape(fields) => {
            let fields: Vec<crate::ty::ShapeField> = fields
                .iter()
                .map(|f| crate::ty::ShapeField {
                    name: f.name.clone(),
                    ty: static_key_as_text(f.ty, declaring, interner),
                    required: f.required,
                })
                .collect();
            interner.shape(fields)
        }
        _ => id,
    }
}

/// Looks `name` up as a method on `qname`, falling back to walking ancestors
/// the same way [`resolve_property`] does. Returns the [`QName`] that actually
/// declares it alongside a clone of its signature — the owner is needed by
/// [`crate::expr`] to enforce `rule:classes/interface-private-methods`'s private-interface-method
/// visibility rule (private is only visible from inside its own declaring
/// interface, never through whatever class or subinterface the lookup
/// started from), not just to type-check the call.
#[must_use]
pub fn resolve_method(
    qname: &QName,
    name: &str,
    table: &SignatureTable,
    graph: &ClassGraph,
) -> Option<(QName, MethodSig)> {
    resolve_method_ref(qname, name, table, graph).map(|(owner, sig)| (owner.clone(), sig.clone()))
}

/// [`resolve_method`], borrowed: the declaring class and its signature, read
/// in place. A caller that only reads the signature uses this one, and copies
/// neither the name nor the signature.
#[must_use]
pub fn resolve_method_ref<'a>(
    qname: &'a QName,
    name: &str,
    table: &'a SignatureTable,
    graph: &'a ClassGraph,
) -> Option<(&'a QName, &'a MethodSig)> {
    let found = nvs_hir::find_in_ancestors(qname, graph, |class| {
        Some((class, table.get(class)?.methods.get(name)?))
    });
    table.note_lookup(qname, found.map(|(owner, _)| owner), "", name);
    found
}

/// What a `foreach` over an instance of `qname` yields, and which of
/// `rule:iteration/two-interfaces`'s two interfaces says so — `None` when
/// `qname` reaches neither.
///
/// Walks `extends`/`implements` exactly as [`resolve_method`] does, looking
/// at each declaration's own [`ClassSignature::implements`] for an entry
/// naming `Iterable` or `Iterator`. `Iterable` wins when a class somehow
/// reaches both, since driving a fresh cursor is the safer of the two: an
/// `Iterator` is single-pass, so a second `foreach` over the same value would
/// silently see nothing.
///
/// The type argument is what makes this a signature-table question rather
/// than a [`nvs_hir::ClassGraph`] one — that graph records *which* interfaces
/// a class reaches and has no interner to record the argument in.
#[must_use]
pub fn resolve_iteration_element(
    qname: &QName,
    table: &SignatureTable,
    graph: &ClassGraph,
) -> Option<(QName, TypeId)> {
    // An `Iterable` ends the walk. The first `Iterator` found on the way is the
    // fallback.
    let mut cursor: Option<(&QName, TypeId)> = None;
    let iterable = nvs_hir::find_in_ancestors(qname, graph, |class| {
        for (interface, args) in &table.get(class)?.implements {
            let Some(&elem) = args.first() else { continue };
            if !interface.is_reserved_global_interface() {
                continue;
            }
            if interface.short_name() == nvs_hir::interfaces::ITERABLE {
                return Some((interface, elem));
            }
            if interface.short_name() == nvs_hir::interfaces::ITERATOR {
                cursor.get_or_insert((interface, elem));
            }
        }
        None
    });
    iterable
        .or(cursor)
        .map(|(interface, elem)| (interface.clone(), elem))
}

/// What a `foreach` with a key binding over an instance of `qname` gives its
/// key and its value, and which of `rule:iteration/keyed-interfaces`'s two
/// interfaces says so — `None` when `qname` reaches neither.
///
/// [`resolve_iteration_element`]'s twin for the keyed pair, with the same
/// walk and the same choice: `KeyedIterable` wins over `KeyedIterator` when a
/// class reaches both, because a fresh cursor is the safer of the two.
#[must_use]
pub fn resolve_keyed_iteration(
    qname: &QName,
    table: &SignatureTable,
    graph: &ClassGraph,
) -> Option<(QName, TypeId, TypeId)> {
    let mut cursor: Option<(&QName, TypeId, TypeId)> = None;
    let iterable = nvs_hir::find_in_ancestors(qname, graph, |class| {
        for (interface, args) in &table.get(class)?.implements {
            let [key, value] = args[..] else { continue };
            if !interface.is_reserved_global_interface() {
                continue;
            }
            if interface.short_name() == nvs_hir::interfaces::KEYED_ITERABLE {
                return Some((interface, key, value));
            }
            if interface.short_name() == nvs_hir::interfaces::KEYED_ITERATOR {
                cursor.get_or_insert((interface, key, value));
            }
        }
        None
    });
    iterable
        .or(cursor)
        .map(|(interface, key, value)| (interface.clone(), key, value))
}

/// The concrete type arguments `qname` fixed for `target` — `Some(vec![])`
/// when it reaches `target` at no arguments at all, `None` when it does not
/// reach it.
///
/// [`nvs_hir::hierarchy::implements_interface`] answers the *reachability*
/// half of the same question and is the right table for it; this one exists
/// for [`ClassSignature::implements`]'s reason — the arguments need
/// [`TypeId`]s `nvs-hir` has no interner for. So `Nums implements
/// Iterator<int>` is reachable-from-`Iterator` there and `[int]` here, which
/// is what lets [`crate::expr::is_assignable`] accept a `Nums` where an
/// `Iterator<int>` is declared and refuse it where an `Iterator<string>` is.
#[must_use]
pub fn resolve_interface_args(
    qname: &QName,
    target: &QName,
    table: &SignatureTable,
    graph: &ClassGraph,
) -> Option<Vec<TypeId>> {
    nvs_hir::find_in_ancestors(qname, graph, |class| {
        // An ancestor that *is* `target` fixed no arguments. `qname` itself is
        // asked only for what it declares.
        if class == target && !std::ptr::eq(class, qname) {
            return Some(Vec::new());
        }
        let sig = table.get(class)?;
        let (_, args) = sig.implements.iter().find(|(name, _)| name == target)?;
        Some(args.clone())
    })
}

/// Every property `qname`'s own constructor must definitely assign per
/// `rule:classes/definite-property-initialization`: exactly `qname`'s own [`ClassSignature::required_properties`].
/// Deliberately excludes `extends`/`implements`: an inherited property is
/// discharged by calling `parent::constructor(...)`, not by assigning it a
/// second time — see `crate::ctor_init`.
///
/// Before `rule:classes/no-traits`,
/// this also flattened in every used trait's own required properties
/// (recursively, through nested trait-use); that ancestor walk is gone along
/// with traits themselves — a `by`-target field used for delegation is an
/// ordinary declared property of `qname` itself, already covered by
/// `required_properties` with no special case needed (`rule:classes/no-traits`'s own
/// amendment to `rule:classes/definite-property-initialization`).
///
/// A `set`-only redeclaration whose ancestor declares a `get` hook for the
/// property is left out: a read runs that inherited hook, not the slot.
#[must_use]
pub fn own_required_properties(
    qname: &QName,
    table: &SignatureTable,
    graph: &ClassGraph,
) -> Vec<(String, Span)> {
    let Some(sig) = table.get(qname) else {
        return Vec::new();
    };
    sig.required_properties
        .iter()
        .filter(|(name, _)| {
            !sig.read_without_get.contains(name)
                || !ancestor_has_get_hook(qname, name, table, graph)
        })
        .cloned()
        .collect()
}

/// Whether a class `qname` extends, at any depth, declares a `get` hook for
/// the property `name`.
fn ancestor_has_get_hook(
    qname: &QName,
    name: &str,
    table: &SignatureTable,
    graph: &ClassGraph,
) -> bool {
    let mut seen = FxHashSet::default();
    let mut queue: Vec<&QName> = graph
        .get(qname)
        .map(|links| links.extends.iter().collect())
        .unwrap_or_default();
    while let Some(ancestor) = queue.pop() {
        if !seen.insert(ancestor.clone()) {
            continue;
        }
        if table
            .get(ancestor)
            .and_then(|sig| sig.hooked_properties.get(name))
            .is_some_and(|hooks| hooks.get)
        {
            return true;
        }
        if let Some(links) = graph.get(ancestor) {
            queue.extend(links.extends.iter());
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use nvs_diagnostics::SourceMap;
    use nvs_hir::resolve_file;
    use nvs_syntax::parse_file;

    use super::*;
    use crate::ty::TypeInterner;

    fn build(src: &str) -> (SignatureTable, nvs_hir::Module, TypeInterner, Diagnostics) {
        let mut map = SourceMap::new();
        let file = map.add("t.nvs", src);
        let mut diags = Diagnostics::new();
        let stmts = parse_file(map.file(file), &mut diags);
        assert!(!diags.has_errors(), "fixture failed to parse: {diags:?}");
        let module = resolve_file(&stmts, map.file(file), &mut diags);
        assert!(!diags.has_errors(), "fixture failed to resolve: {diags:?}");
        let mut interner = TypeInterner::new();
        let files = [crate::ProgramFile {
            src: map.file(file),
            stmts: &stmts,
        }];
        let enums = crate::enums::build_enum_table(&files, &module, &[], &mut diags);
        let consts = crate::consts::build_const_table(&files, &module);
        let table = build_signatures(
            &files,
            &module,
            &enums,
            &consts,
            &[],
            false,
            &mut interner,
            &mut diags,
        );
        (table, module, interner, diags)
    }

    #[test]
    fn a_property_type_is_recorded() {
        let (table, _module, interner, _diags) = build("<?nvs\nclass Foo { public int $count; }\n");
        let ty = table
            .get(&QName::parse("Foo"))
            .and_then(|sig| sig.properties.get("count"))
            .copied()
            .expect("property recorded");
        assert_eq!(interner.describe(ty), "int");
    }

    #[test]
    fn a_method_signature_is_recorded() {
        let (table, _module, interner, _diags) =
            build("<?nvs\nclass Foo { function greet(string $name): bool { return true; } }\n");
        let sig = table
            .get(&QName::parse("Foo"))
            .and_then(|sig| sig.methods.get("greet"))
            .expect("method recorded");
        assert!(!sig.variadic);
        assert_eq!(interner.describe(sig.params[0]), "string");
        assert_eq!(interner.describe(sig.return_ty), "bool");
    }

    /// The whole point of [`mark_overridden_methods`]: a declaration nothing
    /// redeclares stays bindable to its label, and one something does is
    /// marked no matter how many levels down the redeclaration is, or whether
    /// the two are related by `extends` or by `implements`.
    #[test]
    fn a_method_is_marked_overridden_only_where_something_overrides_it() {
        let (table, _module, _interner, _diags) = build(
            "<?nvs
             interface Shape { function area(): int; function label(): string { return \"s\"; } }
             interface Named { function name(): string { return \"n\"; } static function make(): int { return 1; } }
             class Root { function kind(): string { return \"root\"; }              function alone(): int { return 1; } }
             class Middle extends Root {}
             class Leaf extends Middle { function kind(): string { return \"leaf\"; } }
             class Plain implements Shape { function area(): int { return 1; } }
             class Loud implements Shape { function area(): int { return 2; }              function label(): string { return \"l\"; } }
",
        );
        assert!(table.is_overridden(&QName::parse("Root"), "kind"));
        assert!(!table.is_overridden(&QName::parse("Root"), "alone"));
        assert!(!table.is_overridden(&QName::parse("Leaf"), "kind"));
        // `Middle` declares nothing at all, so it owns no entry to mark.
        assert!(!table.is_overridden(&QName::parse("Middle"), "kind"));
        assert!(table.is_overridden(&QName::parse("Shape"), "label"));
        // `area` is bodiless, so it already dispatches; marking it would say
        // nothing a caller does not already know.
        assert!(!table.is_overridden(&QName::parse("Shape"), "area"));
        // No class overrides `Named::name`, and a double made at run time still may.
        // A double replaces no static method.
        assert!(table.is_overridden(&QName::parse("Named"), "name"));
        assert!(!table.is_overridden(&QName::parse("Named"), "make"));
    }

    #[test]
    fn a_property_is_resolved_through_an_ancestor() {
        let (table, module, interner, _diags) =
            build("<?nvs\nclass Base { public int $count; }\nclass Sub extends Base {}\n");
        let ty = resolve_property(&QName::parse("Sub"), "count", &table, &module.graph)
            .expect("inherited property resolves");
        assert_eq!(interner.describe(ty), "int");
    }

    #[test]
    fn a_method_is_resolved_through_an_ancestor() {
        let (table, module, interner, _diags) = build(
            "<?nvs\nclass Base { function hello(): int { return 1; } }\nclass Sub extends Base {}\n",
        );
        let (owner, sig) = resolve_method(&QName::parse("Sub"), "hello", &table, &module.graph)
            .expect("inherited method resolves");
        assert_eq!(owner, QName::parse("Base"));
        assert_eq!(interner.describe(sig.return_ty), "int");
    }

    #[test]
    fn an_undeclared_member_does_not_resolve() {
        let (table, module, _interner, _diags) = build("<?nvs\nclass Foo {}\n");
        assert!(resolve_property(&QName::parse("Foo"), "missing", &table, &module.graph).is_none());
        assert!(resolve_method(&QName::parse("Foo"), "missing", &table, &module.graph).is_none());
    }

    // ------------------------------------------------------------------
    // Parameter defaults -- see `crate::defaults` for the accepted set.
    // ------------------------------------------------------------------

    fn sig_of(table: &SignatureTable, class: &str, method: &str) -> MethodSig {
        table
            .get(&QName::parse(class))
            .and_then(|sig| sig.methods.get(method))
            .expect("method recorded")
            .clone()
    }

    #[test]
    fn a_parameter_default_is_evaluated_once_into_the_declared_type() {
        let (table, _module, _interner, diags) = build(
            "<?nvs\nclass Box {\n  function scale(int $n, uint $by = 3, float $bias = -1.5, \
             string $tag = \"x\\ty\", bool $on = true): void {}\n}\n",
        );
        assert!(!diags.has_errors(), "{diags:?}");
        let sig = sig_of(&table, "Box", "scale");
        assert_eq!(sig.required(), 1);
        assert_eq!(
            sig.defaults.to_vec(),
            vec![
                None,
                Some(crate::defaults::ConstArg::Uint(3)),
                Some(crate::defaults::ConstArg::Float(-1.5)),
                // Cooked through the one escape grammar, not a second one.
                Some(crate::defaults::ConstArg::Str("x\ty".to_owned())),
                Some(crate::defaults::ConstArg::Bool(true)),
            ]
        );
    }

    #[test]
    fn a_method_with_no_defaults_requires_every_parameter() {
        let (table, _module, _interner, _diags) =
            build("<?nvs\nclass Box { function pair(int $a, int $b): void {} }\n");
        let sig = sig_of(&table, "Box", "pair");
        assert_eq!(sig.required(), 2);
        assert_eq!(sig.defaults.to_vec(), vec![None, None]);
    }

    /// A named constant folds at a parameter exactly as it does at a property,
    /// and the declared type still decides: the case is accepted where the
    /// parameter declares its enum, and a class constant reaches a `uint`
    /// parameter as `crate::defaults`'s grid places it.
    #[test]
    fn a_parameter_default_takes_an_enum_case_and_a_class_constant() {
        let (table, _module, _interner, diags) = build(
            "<?nvs\nenum Mode { Off = 0, Fast = 3 }\nclass Limits { public const int COUNT = 12; }\n\
             class Box {\n  function run(Mode $m = Mode::Fast, int $n = Limits::COUNT, \
             uint $span = Limits::COUNT): void {}\n}\n",
        );
        assert!(!diags.has_errors(), "{diags:?}");
        let sig = sig_of(&table, "Box", "run");
        assert_eq!(sig.required(), 0);
        assert_eq!(
            sig.defaults.to_vec(),
            vec![
                // The case's backing value, folded as a case
                // (`rule:enums/representation`), not as its ordinal.
                Some(crate::defaults::ConstArg::EnumInt(3)),
                Some(crate::defaults::ConstArg::Int(12)),
                Some(crate::defaults::ConstArg::Uint(12)),
            ]
        );
    }

    /// The declared type refuses a case of another enum, which is the half a
    /// fixture asserting only the accepted rows would miss.
    #[test]
    fn a_parameter_default_refuses_a_case_of_another_enum() {
        let (_table, _module, _interner, diags) = build(
            "<?nvs\nenum Mode { Fast = 3 }\nenum Speed { Slow = 1 }\n\
             class Box { function run(Mode $m = Speed::Slow): void {} }\n",
        );
        assert!(
            diags
                .iter()
                .any(|d| d.code == Some(code::E_PARAM_DEFAULT_NOT_LITERAL)),
            "{diags:?}"
        );
    }

    #[test]
    fn a_non_literal_parameter_default_is_refused() {
        let (_table, _module, _interner, diags) =
            build("<?nvs\nclass Box { function scale(int $n = 1 + 1): void {} }\n");
        assert!(
            diags
                .iter()
                .any(|d| d.code == Some(code::E_PARAM_DEFAULT_NOT_LITERAL)),
            "{diags:?}"
        );
    }

    /// `= null` is a constant of any type that admits a `null` and of no other
    /// — `crate::defaults`'s own doc owns the rule. Both sides are asserted
    /// here because the arm was added to a grid: a declared type that admits no
    /// `null` still refuses it along with every other constant of the wrong
    /// type.
    #[test]
    fn a_null_parameter_default_needs_a_type_that_admits_null() {
        let (_table, _module, _interner, diags) =
            build("<?nvs\nclass Box { function scale(?int $n = null): void {} }\n");
        assert!(
            !diags
                .iter()
                .any(|d| d.code == Some(code::E_PARAM_DEFAULT_NOT_LITERAL)),
            "{diags:?}"
        );

        let (_table, _module, _interner, diags) =
            build("<?nvs\nclass Box { function scale(int $n = null): void {} }\n");
        assert!(
            diags
                .iter()
                .any(|d| d.code == Some(code::E_PARAM_DEFAULT_NOT_LITERAL)),
            "{diags:?}"
        );
    }

    #[test]
    fn a_default_of_the_wrong_type_is_refused() {
        let (_table, _module, _interner, diags) =
            build("<?nvs\nclass Box { function scale(int $n = \"three\"): void {} }\n");
        assert!(
            diags
                .iter()
                .any(|d| d.code == Some(code::E_PARAM_DEFAULT_NOT_LITERAL)),
            "{diags:?}"
        );
    }

    #[test]
    fn a_required_parameter_after_an_optional_one_is_refused() {
        let (_table, _module, _interner, diags) =
            build("<?nvs\nclass Box { function scale(int $a = 1, int $b): void {} }\n");
        assert!(
            diags
                .iter()
                .any(|d| d.code == Some(code::E_PARAM_DEFAULT_ORDER)),
            "{diags:?}"
        );
    }

    /// A variadic tail takes zero arguments already, so it is not "a required
    /// parameter after an optional one" — the one shape the ordering rule has
    /// to let through.
    #[test]
    fn a_variadic_tail_after_an_optional_parameter_is_accepted() {
        let (_table, _module, _interner, diags) =
            build("<?nvs\nclass Box { function scale(int $a = 1, int ...$rest): void {} }\n");
        assert!(!diags.has_errors(), "{diags:?}");
    }

    // ------------------------------------------------------------------
    // `rule:classes/lateinit-restrictions` -- `lateinit`'s four rejected shapes.
    // ------------------------------------------------------------------

    #[test]
    fn a_lateinit_class_typed_property_is_excluded_from_required_properties() {
        let (table, _module, _interner, diags) =
            build("<?nvs\nclass Logger {}\nclass Widget { public lateinit Logger $logger; }\n");
        assert!(!diags.has_errors(), "{diags:?}");
        let sig = table
            .get(&QName::parse("Widget"))
            .expect("signature recorded");
        assert!(sig.lateinit_properties.contains("logger"));
        assert!(sig.required_properties.is_empty());
    }

    #[test]
    fn lateinit_takes_a_scalar_an_array_and_a_nullable_type() {
        let (table, _module, _interner, diags) = build(
            "<?nvs\nclass Logger {}\nclass Widget {\n  public lateinit int $count;\n  \
             public lateinit array<string> $tags;\n  public lateinit ?Logger $logger;\n}\n",
        );
        assert!(!diags.has_errors(), "{diags:?}");
        let sig = table
            .get(&QName::parse("Widget"))
            .expect("signature recorded");
        for name in ["count", "tags", "logger"] {
            assert!(sig.lateinit_properties.contains(name), "{name}");
        }
        assert!(sig.required_properties.is_empty());
    }

    #[test]
    fn lateinit_on_a_promoted_parameter_is_diagnosed() {
        let (_table, _module, _interner, diags) = build(
            "<?nvs\nclass Logger {}\nclass Widget {\n  function constructor(public lateinit Logger $logger) {}\n}\n",
        );
        assert!(
            diags
                .iter()
                .any(|d| d.code == Some(code::E_LATEINIT_PROMOTED_PARAM)),
            "{diags:?}"
        );
    }

    #[test]
    fn lateinit_combined_with_readonly_is_diagnosed() {
        let (_table, _module, _interner, diags) = build(
            "<?nvs\nclass Logger {}\nclass Widget { public lateinit readonly Logger $logger; }\n",
        );
        assert!(
            diags
                .iter()
                .any(|d| d.code == Some(code::E_LATEINIT_READONLY_CONFLICT)),
            "{diags:?}"
        );
    }
}
