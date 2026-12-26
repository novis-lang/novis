//! The typed-expression table — what `nvs-ir` reads to lower a call, `new`, or
//! a member access. This crate publishes a persisted result that `nvs-ir`
//! reads back, so `nvs-ir` does not depend on `nvs-types` and does not
//! duplicate its resolution logic.
//!
//! # What this is, and why it's shaped this way
//!
//! [`expr::infer`](crate::expr::infer) already resolves a call's or `new`'s
//! target — walking [`crate::signatures::SignatureTable`] and
//! [`nvs_hir::ClassGraph`] to find the actual declaring class and its
//! [`crate::signatures::MethodSig`] — and returns only a
//! [`crate::ty::TypeId`]. [`ExprTypeTable`] is where
//! [`crate::check::check_program`] persists the resolution as well: one
//! [`ExprInfo`] entry per expression whose *resolved identity* (not just its
//! type) a later pass needs and cannot cheaply re-derive from the AST alone.
//!
//! This is a narrow, deliberately incomplete table — it exists to answer
//! exactly the questions `nvs-ir`'s widening needed answered, not to become a
//! second, general-purpose typed-AST. [`ExprInfo::Property`] shows the
//! pattern: a new question `nvs-ir` needs answered grows [`ExprInfo`] by one
//! variant, populated at its own `expr::infer`/`check_property_access`-style
//! call site, and does not replace this shape.
//!
//! # Why a lookup is keyed by [`nvs_diagnostics::Span`], not assignment order
//!
//! [`ExprId`] is a real, stable id — assigned once, in the order
//! [`crate::check::check_program`]'s single left-to-right AST walk first
//! records each entry, and never reused. But a consumer in another crate
//! (`nvs-ir`) cannot re-derive *that* order for itself: its own lowering walk
//! is a second, independently-shaped traversal of the same AST (for example,
//! it may skip a dynamic member-name sub-expression this crate's checker
//! still visits), so "the Nth entry this crate recorded" and "the Nth
//! call-shaped node `nvs-ir` visits" are not guaranteed to line up. The one
//! thing both crates *do* agree on without coordinating their walk order is
//! the source [`nvs_diagnostics::Span`] each AST node already carries — so
//! [`ExprTypeTable::lookup`] takes a span, not an id, and [`ExprId`] itself is
//! never constructed outside this module. This mirrors why `nvs-ir`'s own
//! [`ids`](../nvs_ir/ids/index.html) module numbers `StmtId`/`EdgeId` from a
//! *single* deterministic walk rather than letting two passes agree on
//! numbering independently — the same hazard, resolved the other way because
//! here the two walks unavoidably live in two different crates.
//!
//! # What it costs
//!
//! One [`ExprInfo`] (a resolved [`nvs_hir::QName`] plus a handful of already-
//! interned [`crate::ty::TypeId`]s) and one span-keyed hash-map entry per
//! recorded call/`new` in the compiled file — attributable to the request
//! that compiled it, freed with the rest of the check run's tables, and paid
//! once per compile rather than per request the compiled code later serves
//! (`rule:config/an-edit-reaches-the-next-request-without-a-restart`'s cache makes a compile a rare event, not a per-request cost).

use nvs_diagnostics::{BytePos, SourceId, Span};
use nvs_hir::QName;
use rustc_hash::{FxHashMap, FxHashSet};
use std::sync::Arc;

use crate::defaults::ConstArg;
use crate::ty::TypeId;

// The record's codec of the table (`crate::record`): its program rows, then its per-span
// facts, each written by an exhaustive destructuring. A changed field moves
// `crate::record::FORMAT`.
impl crate::record::Codec for ExprTypeTable {
    fn put(&self, w: &mut crate::record::Writer<'_>) {
        self.put_rows(w);
        self.put_facts(w);
    }

    fn take(r: &mut crate::record::Reader<'_>) -> Option<Self> {
        let mut table = Self::take_rows(r)?;
        table.take_facts(r)?;
        Some(table)
    }
}

impl ExprTypeTable {
    /// Writes the table's program rows: each field a pass over the whole program, another
    /// file's lowering or the runtime reads by a class label or by iterating it. The pattern has
    /// no `..`, so a new field does not compile until it is placed here or in
    /// [`put_facts`](Self::put_facts).
    pub(crate) fn put_rows(&self, w: &mut crate::record::Writer<'_>) {
        let Self {
            entries: _,
            by_span: _,
            methods: _,
            types: _,
            run_time_classes,
            locals: _,
            tested,
            concealed,
            provenance: _,
            ctor_accesses,
            callable_values,
            proven_callbacks: _,
            rare_rows,
            rare_facts: _,
            shared: _,
        } = self;
        crate::record::Codec::put(run_time_classes, w);
        crate::record::Codec::put(tested, w);
        crate::record::Codec::put(concealed, w);
        crate::record::Codec::put(ctor_accesses, w);
        crate::record::Codec::put(callable_values, w);
        crate::record::Codec::put(rare_rows, w);
    }

    /// Writes the table's per-span facts: each field the lowering of the file the span is in
    /// looks up by that span. No pass over the whole program reads one: the tested types it
    /// would iterate `entries` for are a row of their own (`tested`). A table with shared parts
    /// writes them folded into its own facts, so the record has every fact.
    pub(crate) fn put_facts(&self, w: &mut crate::record::Writer<'_>) {
        if self.shared.is_some() {
            self.unshared().put_facts(w);
            return;
        }
        let Self {
            entries,
            by_span,
            methods,
            types,
            run_time_classes: _,
            locals,
            tested: _,
            concealed: _,
            provenance,
            ctor_accesses: _,
            callable_values: _,
            proven_callbacks,
            rare_rows: _,
            rare_facts,
            shared: _,
        } = self;
        crate::record::put_unzipped(entries, w);
        crate::record::Codec::put(by_span, w);
        crate::record::Codec::put(methods, w);
        crate::record::Codec::put(types, w);
        crate::record::Codec::put(locals, w);
        crate::record::Codec::put(proven_callbacks, w);
        crate::record::Codec::put(provenance, w);
        crate::record::Codec::put(rare_facts, w);
    }

    /// Reads what [`put_rows`](Self::put_rows) wrote, with every fact empty.
    pub(crate) fn take_rows(r: &mut crate::record::Reader<'_>) -> Option<Self> {
        let mut table = Self::default();
        let Self {
            entries: _,
            by_span: _,
            methods: _,
            types: _,
            run_time_classes,
            locals: _,
            tested,
            concealed,
            provenance: _,
            ctor_accesses,
            callable_values,
            proven_callbacks: _,
            rare_rows,
            rare_facts: _,
            shared: _,
        } = &mut table;
        *run_time_classes = crate::record::Codec::take(r)?;
        *tested = crate::record::Codec::take(r)?;
        *concealed = crate::record::Codec::take(r)?;
        *ctor_accesses = crate::record::Codec::take(r)?;
        *callable_values = crate::record::Codec::take(r)?;
        *rare_rows = crate::record::Codec::take(r)?;
        Some(table)
    }

    /// Reads what [`put_facts`](Self::put_facts) wrote into this table, over its facts.
    pub(crate) fn take_facts(&mut self, r: &mut crate::record::Reader<'_>) -> Option<()> {
        let Self {
            entries,
            by_span,
            methods,
            types,
            run_time_classes: _,
            locals,
            tested: _,
            concealed: _,
            provenance,
            ctor_accesses: _,
            callable_values: _,
            proven_callbacks,
            rare_rows: _,
            rare_facts,
            shared: _,
        } = self;
        *entries = crate::record::take_unzipped(r)?;
        *by_span = crate::record::Codec::take(r)?;
        *methods = crate::record::Codec::take(r)?;
        *types = crate::record::Codec::take(r)?;
        *locals = crate::record::Codec::take(r)?;
        *proven_callbacks = crate::record::Codec::take(r)?;
        *provenance = crate::record::Codec::take(r)?;
        *rare_facts = crate::record::Codec::take(r)?;
        Some(())
    }
}
// The record's codec of each other type (`crate::record`). A changed field
// or variant moves `crate::record::FORMAT`.
crate::record::codec_tuple!(ExprId(index));
crate::record::codec_enum!(ExprInfo {
    0 => Call(call),
    1 => CallableRef(call),
    2 => AnonFnSelf,
    3 => CallThroughSignature { params, ret },
    4 => New { class, ctor, ty, keying },
    5 => NewDynamic { bound, ctor, ty },
    6 => ClassRefCall(call),
    7 => ErasedCall { name },
    8 => CallableRebind { call },
    9 => Property { class, name, ty, observer, change, guard, narrowed },
    10 => UnionMember { arms },
    11 => StaticProperty { class, name, ty },
    12 => HookedProperty { class, name, ty, get, set, observer, change, guard },
    13 => ShapeProperty { name, slot, ty, guarded, erased },
    14 => Index { elem_ty, guarded },
    15 => NarrowedRead { to },
    16 => Coalesce { non_null, result },
    18 => CarrierComposition { symbol, append },
    19 => TypeTest { tested },
    20 => ClassRefTest { base },
    21 => CalledClassTest { tested, nullable },
    22 => SettledTypeTest { answer },
    23 => ShapeConversion { shape },
    24 => EnumCase { value, enum_, case },
    25 => MatchCoversEveryCase,
    26 => CoreConst { value },
    27 => ClassConst { class, name, value, enum_backing },
    28 => ClassConstLate { redeclared, class, name, value, ty },
    29 => ClassNameOf,
    30 => ClassRefConst { class },
    31 => ClassRefOf,
    32 => PropertyKey { class, names },
    33 => PropertyPath { class, nodes },
    34 => StringHoles { whole, nodes },
    35 => KeyedProperty { class, ty },
    39 => RouteLink { call, link },
    40 => RouteIs { call, handler },
    41 => AnonFn { class, captures, return_ty },
    42 => ProgramClasses { classes, maker, attribute, ctors, matches },
    43 => FoundCreate { params, ret },
});
crate::record::codec_struct!(FoundMatch {
    member,
    target,
    payload,
});
crate::record::codec_enum!(FoundTarget {
    0 => Class,
    1 => Method,
    2 => Property,
});
crate::record::codec_struct!(FoundMaker {
    class,
    params,
    ctor,
    span,
});
crate::record::codec_enum!(CreateSite {
    0 => Query { found, span, needs },
    1 => Create { found, span },
});
crate::record::codec_struct!(RouteLinkFacts {
    pieces,
    absolute,
    signed,
    spellings,
    params_at,
    settings_at,
    handler,
});
crate::record::codec_struct!(AddedStored {
    get,
    set,
    index,
    default,
    lateinit,
});
crate::record::codec_struct!(UnresolvedCall {
    class,
    method,
    args,
    returns,
});
crate::record::codec_enum!(ForeachDrive {
    0 => Array,
    1 => Iterable,
    2 => Cursor,
    3 => KeyedIterable,
    4 => KeyedCursor,
});
crate::record::codec_struct!(ResolvedCall {
    class,
    method,
    param_tys,
    param_names,
    inout,
    covariant,
    variadic,
    defaults,
    is_static,
    return_ty,
    has_body,
    static_class,
    written_args,
    extension,
    overridden,
    direct,
    reads_property,
    arg_slots,
    param_text,
    label,
});
crate::record::codec_struct!(WrittenTypeArg {
    added_to,
    route_slots,
    written_class,
    written_class_is_list,
    written_called_class,
    written_shape,
    written_mixed,
    written_enum,
    route_attributes,
    path_graph,
    answered,
});
crate::record::codec_struct!(Prepared { literal, fact });
crate::record::codec_enum!(PreparedFact {
    0 => RegexTier(tier),
    1 => CldrPattern,
    2 => SecretDirective,
    3 => ApplicationCall,
    4 => CapGrants(grants),
    5 => OwnFile(file),
});
crate::record::codec_enum!(FormatPiece {
    0 => Text(text),
    1 => Argument(argument),
    2 => Integer { argument, kind },
    3 => Converted { argument, spec },
    4 => Rendered { argument, spec },
});
crate::record::codec_struct!(Delegation {
    class,
    method,
    field,
    params,
    covariant,
    return_ty,
    returns_secret,
    frame,
    span,
});
crate::record::codec_struct!(LocalBinding { name, ty, declared });
crate::record::codec_struct!(DeprecationCheck { message, at });
crate::record::codec_struct!(CapabilityGuard { message });
crate::record::codec_struct!(PromotedPipeline {
    observer,
    change,
    guard
});
crate::record::codec_struct!(ObserverCalls { get, set });
crate::record::codec_struct!(ChangeCall { changed, equality });
crate::record::codec_enum!(ChangeEquality {
    0 => Plain,
    1 => ValueSlots,
    2 => ConstantTime,
});
crate::record::codec_struct!(GuardCalls { set, unset });
crate::record::codec_struct!(PathNode { class, steps });
crate::record::codec_enum!(UrlPiece {
    0 => Literal(text),
    1 => Required(name),
    2 => Optional(name),
    3 => Rest(name),
});
crate::record::codec_struct!(EnumSpelling { capture, cases });
crate::record::codec_struct!(CallArg { ty, name, inout });
crate::record::codec_struct!(WrittenShape { label, codec });
crate::record::codec_struct!(PropertyRead {
    class,
    name,
    ty,
    observer,
});
crate::record::codec_enum!(ArgSlot {
    0 => Param(index),
    1 => Spread(index),
    2 => Unresolved,
});
crate::record::codec_struct!(CtorAccess {
    unassigned,
    before_parent,
});

/// A stable id for one [`ExprInfo`] recorded in an [`ExprTypeTable`] —
/// assigned in the order [`ExprTypeTable::record`] is first called for a
/// given expression. Never constructed outside this module; a consumer
/// recovers one only via [`ExprTypeTable::lookup`] — see the module docs for
/// why a span, not this id, is the lookup key across a crate boundary.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct ExprId(u32);

/// The inline shape a call site wrote as the type argument of a member on
/// `nvs_stdlib::registry::WRITTEN_CLASS_MEMBERS` — `Core\Arr::shapeAs<{ n: int }>`.
///
/// Two facts rather than one, because a shape's class and a shape's wire
/// contract are keyed differently and have to be: [`Self::label`] names the
/// class `nvs-ir` synthesizes, which is keyed on the sorted field *names*
/// alone, so `{ n: int }` and `{ n: string }` are one class and one label;
/// [`Self::codec`] is the span the type argument was written at, which is what
/// [`ExprTypeTable::shape_codec`] answers the per-field wire types under —
/// exactly the fact the label cannot tell apart.
#[derive(Clone, Debug)]
pub struct WrittenShape {
    /// `$shape{n}` — [`crate::derive::shape_class_label`] over the shape's
    /// sorted field names, which is the label `nvs-ir` registers the
    /// synthesized class under and an `InstKind::ClassDescConst` resolves.
    pub label: String,
    /// The type argument's own span, the key
    /// [`ExprTypeTable::shape_codec`] reads this shape's
    /// [`crate::derive::DerivedCodec`] back out under.
    pub codec: Span,
}

/// A statically resolved call target — an instance method call
/// (`$obj->method()`), a static call (`self::method()`/
/// `Class::method()`), or `new`'s own constructor invocation — whenever
/// [`crate::signatures::resolve_method`] found a declared signature for it.
/// Deliberately does not record *whether* it needs a receiver value at the
/// call site: that is a property of which [`nvs_syntax::ast::ExprKind`]
/// produced the entry (a method call needs one, a static call or a
/// constructor invocation does not), which the caller already knows from the
/// AST node it looked this entry up for.
#[derive(Clone, Debug)]
pub struct ResolvedCall {
    /// The class that actually declares the resolved method — the receiver's
    /// or `new` target's own class, or an ancestor it inherited the method
    /// from; never `self`/`static`/`parent` unresolved.
    pub class: QName,
    /// The method's own name: the signature's own key in
    /// [`crate::signatures::ClassSignature::methods`], shared, so a call site copies no name.
    pub method: std::sync::Arc<str>,
    /// Each parameter's declared type, positional — [`crate::signatures::MethodSig::params`].
    ///
    /// This list and the five after it are the signature's own shared lists,
    /// so recording a call allocates none of them. That doc says what they cost.
    pub param_tys: Arc<[TypeId]>,
    /// Each parameter's own name without the `$`, positional and one entry per
    /// [`Self::param_tys`] entry — [`crate::signatures::MethodSig::param_names`].
    ///
    /// Recorded here for the same reason [`Self::param_tys`] is: the names are
    /// a property of the *declaration* this call resolved to, and a consumer
    /// downstream of checking holds the call site rather than the signature
    /// table. `rule:security/isolate-shares-nothing`'s `arguments:` binding is the consumer — a
    /// method entry's child calls its target with the map's entries bound by
    /// name, and `nvs_ir::lower`'s `spawn_method_label` reads the names off
    /// this entry to emit them beside the label. `nvs_runtime::MethodRow` is
    /// not a second source: it carries arity and parameter tags, never names.
    pub param_names: Arc<[String]>,
    /// Which parameters are declared `inout $x`, positional —
    /// [`crate::signatures::MethodSig::inout`]. `rule:statements/inout-is-written-at-the-call` puts the word at
    /// the call site too, so `Adder::bump(inout $n)` does say which arguments
    /// these are — but it says it in the *source*, and `nvs-ir` lowers a
    /// resolved call rather than re-resolving one, so the agreement this
    /// checker enforced (`E0713`/`E0714`) is recorded here rather than
    /// re-derived from a signature `nvs-ir` no longer holds. It is what
    /// decides whether to stage a one-slot temporary and copy back — see
    /// `nvs_ir::ir::InstKind::RefSlot`.
    pub inout: Arc<[bool]>,
    /// Which parameters are declared `covariant`, positional, and empty when
    /// none is — [`crate::signatures::MethodSig::covariant`]. Read by the
    /// editor's signature row.
    pub covariant: Arc<[bool]>,
    /// Whether the last parameter is variadic — [`crate::signatures::MethodSig::variadic`].
    pub variadic: bool,
    /// Each parameter's evaluated default, positional —
    /// [`crate::signatures::MethodSig::defaults`]. Recorded for
    /// [`Self::inout`]'s reason, one step further: a call site's own syntax
    /// says nothing at all about a parameter it *omitted*, so `nvs-ir` has no
    /// way to know either that the callee has more parameters than there are
    /// arguments, or what to pass for them. It materializes one constant per
    /// missing trailing position from this list — see
    /// `nvs_types::defaults` for why the caller does that rather than the
    /// callee.
    pub defaults: Arc<[Option<crate::defaults::ConstArg>]>,
    /// Whether the resolved method is `static` —
    /// [`crate::signatures::MethodSig::is_static`], which owns the reason this
    /// has to be recorded rather than read off the call's own syntax.
    pub is_static: bool,
    /// The declared return type.
    pub return_ty: TypeId,
    /// Whether the resolved declaration has a body —
    /// [`crate::signatures::MethodSig::has_body`], which owns the reason this
    /// has to be recorded rather than read off the call's own syntax. A `false`
    /// here means [`Self::class`] names no compiled function at all, so the
    /// call has to dispatch on the receiver's runtime class.
    pub has_body: bool,
    /// The called class the call site *sets*, resolved — `Some` for a static
    /// call written with an explicit class (`LeafRegistry::make()`) and for
    /// `self::`/`parent::` inside an anonymous function's body, `None` for an instance call,
    /// for `self::`/`static::`/`parent::` in a method body, and for `new`'s
    /// own constructor invocation.
    ///
    /// Distinct from [`Self::class`], which is where the method is *declared*:
    /// `LeafRegistry::make()` resolves to `Registry::make`, and late static
    /// binding needs both — the declaring class to know which code to call,
    /// and the called class because that is what `static` means inside it.
    /// In a method body `self::`/`parent::`/`static::` forward the frame's
    /// called class, which is PHP's rule. An anonymous function's frame holds no
    /// called class, so there `self::` and `parent::` set the class the
    /// anonymous function is written in (`rule:statements/static-is-a-member-modifier`).
    ///
    /// Recorded rather than left to `nvs-ir` for [`ExprInfo::TypeTest`]'s
    /// reason: resolving a bare `LeafRegistry` against the active namespace
    /// and imports needs context only this crate and `nvs-hir` have.
    pub static_class: Option<QName>,
    /// What a member on one of the registry's written-type rosters needs from
    /// its call site's type argument, and `None` for every other call, which
    /// is nearly every call. [`Self::written`] reads it.
    ///
    /// One box rather than eight fields, so a call off those rosters pays one
    /// pointer for them: a `ResolvedCall` is about 120 bytes smaller, and a
    /// call on a roster makes one allocation more.
    pub written_args: Option<Box<WrittenTypeArg>>,
    /// Whether [`Self::class`] is a loaded extension's — [`crate::signatures::ClassSignature::extension`].
    /// `nvs-ir` lowers such a call to a direct call of the export's trampoline, because no
    /// compiled Novis function has the label `Self::class::Self::method`
    /// (`rule:packaging/extension-calls-are-statically-typed`).
    pub extension: bool,
    /// Whether some subtype of [`Self::class`] redeclares [`Self::method`],
    /// so a receiver's runtime class can answer it with different code than
    /// the label [`Self::class`] names —
    /// [`crate::signatures::SignatureTable::is_overridden`], recorded
    /// here for the same reason [`Self::inout`] is: it is a whole-program
    /// question about declarations the call site cannot see, and `nvs-ir`
    /// has no class graph to ask.
    ///
    /// `false` is the common case and the fast one — the call binds to a
    /// compiled label. `true` sends it through
    /// `nvs_ir::ir::InstKind::CallVirtual` with that label as the fallback.
    pub overridden: bool,
    /// The one class whose body of [`Self::method`] every instantiable class
    /// at or below the receiver's static class runs, where that is one body
    /// whose signature is the resolved one
    /// ([`crate::signatures::SignatureTable::sole_body`]). Set by the instance
    /// call arm alone. `nvs-ir` calls that body's label directly, even where
    /// [`Self::overridden`] or a missing body would otherwise dispatch.
    pub direct: Option<QName>,
    /// The property read a direct call is, where the one body is exactly
    /// `return $this->p;` and `p` has no hook. It is the record the body's
    /// own `$this->p` makes, so the read runs the same observer and the same
    /// unset test. Set beside [`Self::direct`].
    pub reads_property: Option<Box<PropertyRead>>,
    /// Which parameter each **written** argument fills, in the order the call
    /// site wrote them — one entry per [`nvs_syntax::ast::Arg`].
    ///
    /// For a plain positional list this is `[Param(0), Param(1), …]` and says
    /// nothing new. It exists for the two shapes where an argument's position
    /// is not its parameter's: `name: value` fills the parameter its name
    /// resolved to, and `...$rest` fills the variadic tail with the subject's
    /// own entries. `nvs-ir` cannot re-derive either — a name resolves against
    /// [`crate::signatures::MethodSig::param_names`], which the IR has no
    /// access to — so the mapping is settled once, here, by the checker that
    /// already had to do it to type the arguments at all.
    pub arg_slots: std::sync::Arc<[ArgSlot]>,
    /// What each parameter's text names, positionally —
    /// [`crate::signatures::MethodSig::param_text`], read through
    /// [`Self::text_at`]. Empty when no parameter is marked.
    ///
    /// Recorded for an editor rather than for `nvs-ir`: the checker has
    /// already resolved every written path it applies to
    /// (`Self::written_path`'s table), and a language server holds the call
    /// site and no signature table, so it reads the mark here to offer file
    /// names at a path parameter and class names at a class-name one. An
    /// empty list does not allocate, so a call to an unmarked method costs
    /// nothing.
    pub param_text: Arc<[nvs_stdlib::registry::ParamText]>,
    /// The callee's label, read through [`Self::label`]. Its first reader
    /// builds it, and every later reader shares it. A record does not keep it.
    pub label: CallLabel,
}

/// [`ResolvedCall::label`]'s text, built once, on its first read. Each file is
/// lowered two or three times, and every lowering and every IR call
/// instruction share the one string. A check that lowers nothing, such as an
/// editor's index, builds none.
///
/// **Cost:** 24 bytes per resolved call, and the label's text from its first
/// read until the table is freed.
#[derive(Clone, Debug, Default)]
pub struct CallLabel(std::sync::OnceLock<Arc<str>>);

impl crate::record::Codec for CallLabel {
    fn put(&self, _: &mut crate::record::Writer<'_>) {}
    fn take(_: &mut crate::record::Reader<'_>) -> Option<Self> {
        Some(Self::default())
    }
}

/// The facts of [`ResolvedCall::written_args`]: what a call site's first
/// type argument names, for the few `Core` members that need it at run time,
/// and the two facts only a method an `extend` block adds or a method with a
/// route parameter has.
#[derive(Clone, Debug, Default)]
pub struct WrittenTypeArg {
    /// The type an `extend` block adds this method to, when
    /// [`ResolvedCall::class`] is the block
    /// (`rule:classes/an-extend-block-adds-members-to-a-type`). The call is
    /// always direct, and its receiver in slot 0 is this type's: the object,
    /// the case's integer of an enum, or `0` for a static method.
    /// [`ResolvedCall::added_to`] reads it.
    pub added_to: Option<QName>,
    /// [`crate::signatures::RareSig::route_slots`], kept with the call so an
    /// editor reads which argument is a route and which its values from the
    /// call it already holds. `None` for a call of a method that marks no
    /// route parameter. [`ResolvedCall::route_slots`] reads it.
    pub route_slots: Option<crate::route_params::RouteSlots>,
    /// The class named by the **first written type argument**, for a member on
    /// `nvs_stdlib::registry::WRITTEN_CLASS_MEMBERS` — `Core\Json::decodeAs<User>`
    /// records `User`, and every other call records `None`.
    ///
    /// A type argument is erased like every other one
    /// (`rule:types/declaration`), so this
    /// is deliberately not "what `T` bound to": it is the one fact a *native*
    /// member needs that erasure removes, namely which class's
    /// `nvs_runtime::ClassDesc` to build an instance of. `nvs-ir` turns it
    /// into an `InstKind::ClassDescConst` ahead of the call's own arguments;
    /// that roster's docs own the ABI half.
    ///
    /// `Core\Json::decodeAs<array<User>>` records `User` too — the class is the
    /// *element's*, and [`Self::written_class_is_list`] is what tells the two
    /// apart.
    pub written_class: Option<QName>,
    /// Whether what was written — [`Self::written_class`] or
    /// [`Self::written_shape`] — was wrapped in an `array<...>`, so the member
    /// decodes a JSON array into one instance per element rather than the
    /// document into one instance.
    ///
    /// A separate field rather than a second `QName` because the native member
    /// needs a descriptor either way: erasure removes which class, and this
    /// removes nothing further — `array` has no descriptor to build. `nvs-ir`
    /// emits it as an `InstKind::ConstBool` in the slot after the descriptor.
    pub written_class_is_list: bool,
    /// Whether that type argument was written `static`, so the member builds
    /// the class the enclosing method was called on
    /// (`rule:statements/static-is-a-member-modifier`).
    /// [`Self::written_class`] is then the declaring class, which the call was
    /// checked against, and `nvs-ir` passes the frame's called-class
    /// descriptor in its place. `$db->queryAs<static>(...)` in `Model::find`,
    /// called as `Item::find(...)`, builds `Item` rows.
    pub written_called_class: bool,
    /// The **inline shape** written in that same first type argument, where
    /// what was written is a shape rather than a class —
    /// `Core\Arr::shapeAs<{ n: int }>` records `$shape{n}` and the span its wire
    /// contract is filed under.
    ///
    /// A field of its own rather than a second spelling of
    /// [`Self::written_class`], which is a [`QName`]: a shape's class is
    /// synthesized by `nvs-ir` and labelled `$shape{…}`, which no name can be.
    /// At most one of the two is `Some`, and a member off that roster records
    /// neither.
    pub written_shape: Option<WrittenShape>,
    /// Whether the type argument was `mixed`, which `Core\Json::decodeEach`
    /// alone takes: each element is read as `Core\Json::decode` reads a
    /// document, so there is no class to build.
    ///
    /// When it is `true`, [`Self::written_class`] and [`Self::written_shape`]
    /// are both `None`. `nvs-ir` emits a zero descriptor word, a `false` list
    /// flag and a zero contract word, so the member keeps its one ABI.
    pub written_mixed: bool,
    /// The **enum** a member on `nvs_stdlib::registry::WRITTEN_ENUM_MEMBERS`
    /// was written with — `Core\Router\Match::accessAs<App\Role>` records
    /// `App\Role`.
    ///
    /// A field of its own rather than a third spelling of
    /// [`Self::written_class`]: an enum has no `nvs_runtime::ClassDesc`, so
    /// `nvs-ir` hands the native member the name instead, as a `string` ahead
    /// of the receiver. `None` for every member off that roster, and for a call
    /// whose type argument `E0841` refused.
    pub written_enum: Option<QName>,
    /// The attribute payloads a member on
    /// `nvs_stdlib::registry::ROUTE_ATTRIBUTE_MEMBERS` was folded to —
    /// `Core\Router\Match::attribute<{ seconds: int }>` records one entry per
    /// method carrying a `#[Route]` whose attributes hold a payload satisfying
    /// the shape, keyed by that method's `Class::method` label and sorted by
    /// it ([`crate::match_attribute`]).
    ///
    /// A field of the call rather than an [`ExprInfo`] of its own, because one
    /// span carries one entry and the call still runs: `nvs-ir` lowers the
    /// receiver and the native member as for any other `Core` call, and hands
    /// this as an array ahead of the receiver. `None` for every member off that
    /// roster, and for a call the checker refused.
    pub route_attributes: Option<Vec<(String, ConstArg)>>,
    /// The classes the `propertyPath<T>` argument of a member on
    /// `nvs_stdlib::registry::PATH_GRAPH_MEMBERS` can reach, `T` first, read
    /// off the substituted parameter type — `Core\Reflect::steps($path)` over a
    /// `propertyPath<Order>` records `Order`'s graph. `nvs-ir` encodes it as
    /// `as propertyPath<T>`'s run-time check does and passes it last.
    ///
    /// `None` for every member off that roster, and for a call whose `T` bound
    /// to no class, which `nvs-ir` passes as the empty string.
    pub path_graph: Option<Vec<PathNode>>,
    /// Each method that the answers of a member on
    /// `nvs_stdlib::registry::ANSWERED_COUNT_MEMBERS` name, with how many
    /// parameters the interface declares for it. An answer may declare fewer,
    /// and the double has to release and record every argument of the call.
    /// `nvs-ir` encodes it as text and passes it last.
    ///
    /// `None` for every member off that roster, and for a call the checker
    /// refused.
    pub answered: Option<Vec<(String, u32)>>,
}

/// The facts a call off every written-type roster records: none.
static NO_WRITTEN_TYPE_ARG: WrittenTypeArg = WrittenTypeArg {
    added_to: None,
    route_slots: None,
    written_class: None,
    written_class_is_list: false,
    written_called_class: false,
    written_shape: None,
    written_mixed: false,
    written_enum: None,
    route_attributes: None,
    path_graph: None,
    answered: None,
};

impl ResolvedCall {
    /// The callee's label, `Shop\Cart::total`. The first call builds it in one
    /// allocation, and every later call shares that string.
    #[must_use]
    pub fn label(&self) -> &Arc<str> {
        self.label
            .0
            .get_or_init(|| self.class.member_shared(&self.method))
    }

    /// What the call site's type argument names, for a member on a
    /// written-type roster. Every field is empty for any other call.
    #[must_use]
    pub fn written(&self) -> &WrittenTypeArg {
        self.written_args.as_deref().unwrap_or(&NO_WRITTEN_TYPE_ARG)
    }

    /// The facts to write a type argument's fact into. The first call boxes
    /// them, so only a call on a roster calls this.
    pub fn written_mut(&mut self) -> &mut WrittenTypeArg {
        self.written_args.get_or_insert_with(Box::default)
    }

    /// Writes `value` into the field `field` picks, and boxes nothing when
    /// `value` is `None`, which a call off the roster always gives.
    pub fn note_written<T>(
        &mut self,
        value: Option<T>,
        field: impl FnOnce(&mut WrittenTypeArg) -> &mut Option<T>,
    ) {
        if let Some(value) = value {
            *field(self.written_mut()) = Some(value);
        }
    }

    /// The type of the receiver in slot 0: [`Self::added_to`] for a member an
    /// `extend` block adds, and [`Self::class`] for every other call.
    #[must_use]
    pub fn receiver_class(&self) -> &QName {
        self.added_to().unwrap_or(&self.class)
    }

    /// [`WrittenTypeArg::added_to`]: the type an `extend` block adds this
    /// method to, and `None` for every other call.
    #[must_use]
    pub fn added_to(&self) -> Option<&QName> {
        self.written().added_to.as_ref()
    }

    /// [`WrittenTypeArg::route_slots`]: which argument is a route and which
    /// its values, and `None` for a method that marks no route parameter.
    #[must_use]
    pub fn route_slots(&self) -> Option<crate::route_params::RouteSlots> {
        self.written().route_slots
    }

    /// What the text of the parameter filled by parameter index `index`
    /// names — [`crate::signatures::MethodSig::text_at`]'s answer, kept with
    /// the call.
    #[must_use]
    pub fn text_at(&self, index: usize) -> nvs_stdlib::registry::ParamText {
        if self.variadic
            && !self.param_text.is_empty()
            && index >= self.param_text.len().saturating_sub(1)
        {
            return self.param_text.last().copied().unwrap_or_default();
        }
        self.param_text.get(index).copied().unwrap_or_default()
    }
}

/// Which parameter one written argument fills — [`ResolvedCall::arg_slots`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ArgSlot {
    /// The parameter at this index takes this argument's own value: a
    /// positional argument at its own position, or a named one at the
    /// position its name resolved to.
    Param(usize),
    /// `...$rest`: the argument is an `array<T>` and *its entries* are
    /// appended to the variadic parameter at this index, which is always the
    /// last one.
    Spread(usize),
    /// The argument fills no parameter, and a diagnostic already said why.
    /// A consumer never sees one: `nvs-ir` runs only on a program that
    /// reported nothing.
    Unresolved,
}

/// One resolved expression a later pass (today, only `nvs-ir`) needs more
/// than just a [`TypeId`] for. `#[non_exhaustive]`: expect new variants as
/// The two labels `rule:classes/property-observer-pipeline`'s observer step dispatches through, recorded on
/// a property access whose receiver's class implements `PropertyObserver`.
///
/// The pipeline makes the observer a *second* step over every read and write of every
/// declared property, hooked or not, so it hangs off the access rather than
/// off the property: one entry answers both `ExprInfo::Property` and
/// `ExprInfo::HookedProperty`, and the consumer picks the half its direction
/// names.
///
/// Each label is the **statically resolved** `"Owner::onPropertyGet"`, present
/// only when that resolution has a body — exactly `ExprInfo::Call`'s
/// `has_body` convention, and for its reason: the call dispatches on the
/// receiver's runtime class (a subclass may override the observer), so the
/// label is `InstKind::CallVirtual`'s fallback and never its target.
/// [`crate::conformance`] is what makes both `Some` in practice; a class that
/// implements the interface and declares neither body is refused there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ObserverCalls {
    /// `onPropertyGet`'s fallback label — the read half of the pipeline.
    pub get: Option<String>,
    /// `onPropertySet`'s fallback label — the write half.
    pub set: Option<String>,
}

/// The `onPropertyChanged` call of a write, recorded on a property access whose
/// receiver's class implements `PropertyChangeObserver`.
///
/// It is recorded apart from [`ObserverCalls`] because a class may implement
/// either interface without the other, and only this one makes the write
/// compare the old value with the new one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChangeCall {
    /// `onPropertyChanged`'s fallback label, under [`ObserverCalls`]' own
    /// convention.
    pub changed: Option<String>,
    /// How two values of this property's declared type are compared, and two
    /// values of an element at any depth of it.
    pub equality: ChangeEquality,
}

/// The row of `rule:expressions/equality-semantics` a property's declared type
/// takes where its representation alone does not name it. A written `==` reads
/// these two facts from its own span, and a property write has no such span.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChangeEquality {
    /// The representation names the row.
    Plain,
    /// The type, or an element of it, may hold an instance of a value class, so
    /// two objects compare by their value slots ([`ExprTypeTable::compares_by_value`]).
    ValueSlots,
    /// The type carries `secret`, so two buffers compare in constant time
    /// ([`ExprTypeTable::compares_secret`]).
    ConstantTime,
}

/// The read of one property that a direct call of a method whose whole body
/// is `return $this->p;` is lowered as — [`ResolvedCall::reads_property`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PropertyRead {
    /// The class whose body the call runs, and the class the body's `$this`
    /// read names.
    pub class: QName,
    /// The property's own name, `$`-sigil not included, shared as
    /// [`ExprInfo::Property`]'s is.
    pub name: Arc<str>,
    /// The property's declared type, which is the method's return type.
    pub ty: TypeId,
    /// The observer the body's own read runs, as in [`ExprInfo::Property`].
    pub observer: Option<Box<ObserverCalls>>,
}

/// The two labels a `PropertyGuard` check dispatches through, recorded on a
/// property access whose receiver's class implements `PropertyGuard`.
///
/// The guard runs *before* the write, where [`ObserverCalls`] runs after it,
/// and it is recorded and dispatched the same way: each label is the
/// statically resolved `"Owner::beforePropertySet"`, present only when that
/// resolution has a body, and it is `InstKind::CallVirtual`'s fallback.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GuardCalls {
    /// `beforePropertySet`'s fallback label, for a whole or an element write.
    pub set: Option<String>,
    /// `beforePropertyUnset`'s fallback label, for an element `unset`.
    pub unset: Option<String>,
}

/// One class or array type a `rule:types/property-path` path can reach, as
/// [`ExprInfo::PropertyPath`] carries it to the run-time walk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PathNode {
    /// The class or array type, rendered, which the throw names.
    pub class: String,
    /// Each row, sorted by name, with the index of the node the next segment
    /// is looked up on. A class's rows are its public properties. An array's
    /// are `@key`, `@value` and its element class's rows, for the shorthand.
    /// `None` is a row the path cannot step past, because its type is not a
    /// class, a nullable class or an array, or because it is `@key`.
    pub steps: Vec<(String, Option<usize>)>,
}

/// One piece of `rule:routing/link-target-and-params-are-checked`'s resolved link, in path order and each carrying
/// its own leading `/`: concatenating them left to right rebuilds the route's
/// declared path with every capture substituted.
///
/// The route's `path` is **not** carried beside this.
/// `rule:routing/path-grammar` is read once, by [`crate::routes::link_pieces`],
/// and what crosses to `nvs-ir` is its answer: a fold and its runtime path are
/// one implementation, and a template the runtime re-parsed would be a second
/// copy of the path grammar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UrlPiece {
    /// A fixed segment, `/` included — compared byte for byte at match time
    /// (`rule:classes/names-resolve-case-sensitively`),
    /// so it is copied out exactly as declared.
    Literal(String),
    /// `{name}`: `/` and then `$params[name]`, percent-encoded — the link's
    /// launder for the URL-path sink.
    Required(String),
    /// `{name?}`: [`Self::Required`], or nothing at all — its `/` included —
    /// where `$params` holds no such key.
    Optional(String),
    /// `{name...}`: `/` and then `$params[name]`, whose own `/`s are the one
    /// thing not percent-encoded, because the path grammar gives this form every remaining
    /// segment rather than one.
    Rest(String),
}

/// One enum-spelled capture's conversion table: what run time writes for a case
/// that arrives as its backing integer.
///
/// `rule:routing/an-enum-capture-is-spelled-by-its-backing-value-or-its-case-name`
/// decides the spelling while compiling, and a **name**-spelled subset is the
/// half that leaves work over. A case carries no name at run time, only its
/// backing integer under an enum tag that names no enum
/// (`rule:enums/representation`), so a link would otherwise build `/s/1` for a
/// route whose segment is `/s/Sale`. A value-spelled subset gets no entry at all: the
/// decimal `nvs_runtime::value_to_string` already writes *is* its segment.
///
/// Not a check, and that is what makes it affordable at all — the set a link is
/// refused against is `crate::links`' and stays there, and these rows answer
/// only what a segment *is*. `nvs_stdlib::router`'s `substitute` owns the other
/// half of that distinction.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EnumSpelling {
    /// The capture's name, as the piece that substitutes it names it.
    pub capture: String,
    /// Every admitted case: its backing value in decimal — the text a `$params`
    /// entry holding the case arrives as — and the segment spelling it is
    /// written into the link as.
    pub cases: Vec<(String, String)>,
}

impl UrlPiece {
    /// A resolved link written out in the one format
    /// [`nvs_stdlib::router::link`] reads, which is that module's to define —
    /// this is the writing end of it and holds no second opinion about the
    /// spelling.
    ///
    /// A string rather than a structure because what carries it is an ordinary
    /// [`nvs_ir::InstKind::ConstStr`](../nvs_ir/ir/enum.InstKind.html) argument
    /// into the same `CoreCall` any other `Core` member takes, so the prepared
    /// artifact costs the instruction a literal would have cost anyway.
    ///
    /// **Every spelling row is written in front of the first path piece**, and
    /// the reader is why: `substitute` builds its answer as it walks, so a
    /// conversion table arriving after the capture it converts would arrive too
    /// late. One row per admitted case, each holding the capture it belongs to,
    /// so reading a row back stays a `split` of a fixed three fields.
    #[must_use]
    pub fn prepared(pieces: &[Self], spellings: &[EnumSpelling]) -> String {
        let mut out = String::new();
        for spelling in spellings {
            for (value, segment) in &spelling.cases {
                if !out.is_empty() {
                    out.push(nvs_stdlib::router::link::PIECE_SEPARATOR);
                }
                out.push(char::from(nvs_stdlib::router::link::SPELLING));
                out.push_str(&spelling.capture);
                out.push(nvs_stdlib::router::link::FIELD_SEPARATOR);
                out.push_str(value);
                out.push(nvs_stdlib::router::link::FIELD_SEPARATOR);
                out.push_str(segment);
            }
        }
        for piece in pieces {
            if !out.is_empty() {
                out.push(nvs_stdlib::router::link::PIECE_SEPARATOR);
            }
            let (tag, text) = match piece {
                Self::Literal(text) => (nvs_stdlib::router::link::LITERAL, text),
                Self::Required(name) => (nvs_stdlib::router::link::REQUIRED, name),
                Self::Optional(name) => (nvs_stdlib::router::link::OPTIONAL, name),
                Self::Rest(name) => (nvs_stdlib::router::link::REST, name),
            };
            out.push(char::from(tag));
            out.push_str(text);
        }
        out
    }
}

/// `nvs-ir` widens past what this first slice needed — see the module docs.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub enum ExprInfo {
    /// A resolved instance or static method call. Carried by an
    /// [`nvs_syntax::ast::ExprKind::MethodCall`] or
    /// [`nvs_syntax::ast::ExprKind::StaticCall`] whose receiver/class side
    /// resolved to a known signature.
    Call(Box<ResolvedCall>),
    /// `Foo::bar` / `$obj->method(...)` — `rule:types/callable-values`'s method
    /// reference, which *names* the resolved member rather than calling it,
    /// and whose value is a callable bound to it.
    ///
    /// Recorded *instead of* [`ExprInfo::Call`] for the same span, and
    /// carrying the same [`ResolvedCall`], because the two ends need exactly
    /// the same facts about the target and differ only in what they do with
    /// them: a call emits one, a reference captures one. A consumer tells them
    /// apart by the variant rather than by re-reading
    /// [`nvs_syntax::ast::CallArgs`] out of the AST, so the checker's reading
    /// of the sentinel is the only one.
    ///
    /// Only ever recorded when the member resolved. The three shapes that
    /// name no member are refused where they are written and record nothing:
    /// a `mixed` receiver (`E_METHOD_REF_ERASED_RECEIVER`, since a
    /// callable carries its callee with it and `rule:types/erased-member-access`'s run-time
    /// dispatch has no callee to carry), an erased `object`/shape receiver
    /// (`E_METHOD_ON_ERASED_RECEIVER`), and an unresolved class expression,
    /// which `nvs_hir::members` has already reported. So a consumer that
    /// finds no entry on a method reference's span is looking at a program
    /// that did not compile.
    ///
    /// `ResolvedCall::arg_slots` is empty here and means nothing: `(...)` is a
    /// sentinel, not an argument list, so there are no written arguments to
    /// map. Every other field is the one an ordinary call would carry,
    /// [`ResolvedCall::static_class`] included — `rule:types/callable-values` makes
    /// `static::helper` late-bound exactly as `static::helper()` is.
    CallableRef(Box<ResolvedCall>),
    /// A bare name in callee position that is
    /// `rule:types/anonymous-function-self-name`'s self-name — `fact` inside `fn fact(int $n): int => … fact($n - 1)`.
    ///
    /// Recorded on the **callee's** span, not the call's, because it is the
    /// resolution of that name and nothing else: the call around it is the
    /// ordinary call through a `callable`, and the enclosing
    /// [`nvs_syntax::ast::ExprKind::Call`] carries an entry of its own only
    /// where the callee's type names its parameters
    /// ([`Self::CallThroughSignature`]), which a self-name does not: the name
    /// resolves to the anonymous function being written, not to a declared `callable`.
    ///
    /// Carries nothing. The value the name resolves to is the invoke's own
    /// receiver, which the consumer already holds — `nvs_ir::lower::anon_fn`'s
    /// `FN_SELF` — so a field naming the anonymous function's class would be a
    /// second copy of a fact the frame being lowered *is*. A consumer that finds
    /// this on a span it is not lowering an anonymous function's body for is
    /// looking at a program that
    /// did not compile: the checker binds the name for one body only
    /// ([`crate::expr::calls::check_anon_fn`]).
    AnonFnSelf,
    /// `$f(...)` where `$f`'s type is `rule:types/callable-signature`'s written
    /// signature — the call site whose arguments are proven where they are
    /// written, recorded on the **call's** own span.
    ///
    /// A call through bare `callable` carries no entry, and that absence is the
    /// signal: nothing is proven there, so `nvs-ir` keeps the dynamic path and
    /// its per-argument tag check. Recorded only for a plain positional list,
    /// since a `...` makes the argument count a run-time fact and a `name:`
    /// argument is refused outright (`E0712`).
    ///
    /// Both halves are what the consumer cannot recompute. `params` is the
    /// representation each argument must reach the callee in, because
    /// `nvs_runtime::callable`'s `check_param_tags` — which is what widened an
    /// `int` into a `float` parameter — is exactly what this entry removes.
    /// `ret` is what the call answers, which `nvs-ir` otherwise reads as
    /// `mixed` for want of a resolved target to name.
    CallThroughSignature {
        /// The callee's declared parameter types, left to right: the
        /// signature's own list, shared.
        params: std::sync::Arc<[TypeId]>,
        /// The callee's declared return type.
        ret: TypeId,
    },
    /// `new Target(...)`. `ctor` is `None` for a class with no explicit
    /// `constructor`, so a consumer must handle a `New` entry with no
    /// resolved constructor rather than treating it as an error.
    New {
        /// The constructed class.
        class: QName,
        /// Its resolved `constructor`, if it declares one.
        ctor: Option<Box<ResolvedCall>>,
        /// The `new` expression's own result type — always `Ty::Class(class)`,
        /// recorded directly so a consumer never needs to re-intern it.
        ty: TypeId,
        /// How a `Core\ObjectMap` or `Core\ObjectSet` keys its store, from
        /// its first type argument: `Str` for exactly `string`, `Int` for
        /// exactly `int`, and `Chain` for every other type and every other
        /// class. `nvs-ir` passes it to `core_constructor_symbol`.
        keying: nvs_stdlib::registry::Keying,
    },
    /// `new $cls(...)` over a `class<T>` operand —
    /// `rule:types/class-reference-sites`'s dynamic form, and a variant of its own precisely because it
    /// cannot answer the question [`ExprInfo::New`] is built around. A `New`
    /// entry names **the class a layout comes from**, and here that is
    /// whichever implementor the descriptor in hand holds — a fact no compile
    /// has. Recording the bound as a `New` would lower an allocation of the
    /// base, silently and only for the one site where the base is the wrong
    /// answer.
    ///
    /// So the class allocated is not in this entry at all: it is the operand,
    /// which a consumer lowers to a class-descriptor value and hands to
    /// `nvs_ir::ir::InstKind::NewDynamic` as its `desc`, exactly as
    /// `new static()` hands that instruction late static binding's own
    /// descriptor. What is recorded here is the bound, which is what the site
    /// *checked* against.
    NewDynamic {
        /// The `class<T>` operand's bound — `T`, never the class allocated.
        bound: QName,
        /// `T`'s resolved `constructor`, if its chain declares one, and
        /// [`ExprInfo::New`]'s `ctor` in every other respect. Sound to check a
        /// call against even though the allocated class may declare its own,
        /// because `rule:classes/constructor-compatibility` refuses at this very site any implementor of
        /// `T` whose constructor is not compatible with it (`E0794`).
        ctor: Option<Box<ResolvedCall>>,
        /// The expression's own result type — always `Ty::Class(bound)`, which
        /// is `rule:types/class-reference-sites`' "resolves against `T`" as a
        /// consumer sees it.
        ty: TypeId,
    },
    /// `$cls::f` over a `class<T>` class side — `rule:types/class-reference-sites`'s second
    /// site, and an [`ExprInfo::Call`] in every field it carries.
    ///
    /// A variant of its own for [`ExprInfo::NewDynamic`]'s reason, one step
    /// on: a `Call`'s target is a label a consumer binds straight to, and
    /// binding to it here would run `T`'s body wherever the descriptor holds
    /// an implementor that overrides it. So the resolved call inside is `T`'s
    /// declaration used as the *fallback*, and the call itself dispatches on
    /// the descriptor the class side evaluates to.
    ///
    /// **The target is always `static`.** A class reference names a class and
    /// never an object, so there is no receiver an instance member could be
    /// reached through — including `$this`, which belongs to a class the
    /// reference has nothing to do with. [`crate::expr::calls`]'s
    /// static-call refusal is where that is reported.
    ///
    /// `$cls::f` written as `rule:expressions/method-reference`'s method
    /// reference records [`ExprInfo::CallableRef`] instead, like any other class
    /// side, with `T`'s declaration as the same fallback. `nvs-ir` tells it from
    /// a written class side with [`crate::is_written_class_side`], stores the
    /// descriptor `$cls` holds in the callable, and dispatches on it when the
    /// callable runs, so the reference calls what the direct call would.
    ClassRefCall(Box<ResolvedCall>),
    /// `$m->method(...)` on a **`mixed`** receiver — the one method call that
    /// resolves to no signature and is not refused where it is written.
    ///
    /// `rule:types/conversion` makes `mixed` the one unchecked position, so `rule:types/erased-member-access`'s deferral covers a call as well as a property access: which class
    /// is behind the handle, and whether there is one at all, is a run-time
    /// question, and `rule:types/erased-member-access` owns the convention
    /// that answers it — the receiver's own descriptor
    /// marshals the call, its method row carrying the callee's arity and
    /// parameter tags. Every *other* receiver naming no class is
    /// `E_METHOD_ON_ERASED_RECEIVER` instead, so an entry here is the checker
    /// saying "dispatch on the value" rather than "I could not tell".
    ///
    /// The **name** is all this carries, and it is all the dispatch reads:
    /// there is no signature to record an argument mapping from, which is why
    /// a `name:` argument is refused at the site
    /// (`E_NAMED_ARG_THROUGH_CALLABLE`) and every written argument fills its
    /// own position. Recorded rather than read back out of the source for
    /// [`Self::ShapeProperty`]'s reason: the fetch is keyed on the name, and
    /// one home for what that name is keeps the two ends from disagreeing.
    ErasedCall {
        /// The member name written at the call site.
        name: String,
    },
    /// `$fn->bindTo($obj)`, `$fn->bind($obj)` or `$fn->call($obj, ...)` on a
    /// `callable` receiver — `rule:types/callable-is-the-only-function-type`'s three
    /// builtin operations, which no class declares, so no [`ResolvedCall`]
    /// names them. `nvs-ir` lowers each to `nvs_ir::Helper::BindCallable`, and
    /// `call` then calls what that returns with the rest of the arguments.
    CallableRebind {
        /// `true` for `call`, `false` for `bind` and `bindTo`, which are the
        /// same operation under two names.
        call: bool,
    },
    /// A resolved property access (`$obj->prop`) whose receiver statically
    /// resolved to a known declaring class — a shape receiver and a
    /// plain-`object` one both record [`ExprInfo::ShapeProperty`] instead,
    /// since `rule:types/erased-member-access` gives neither a declaring class to name (see
    /// [`crate::expr::members::check_property_access`]'s own docs for that erasure).
    /// A consumer with no entry for a `PropertyAccess` span must treat it the
    /// same way the checker did: nothing compile-time-known to read.
    Property {
        /// The class that actually declares the property — the receiver's
        /// own class, or an ancestor it inherited the property from.
        class: QName,
        /// The property's own name, `$`-sigil not included. It is the
        /// signature's own shared name, so the lowering's field instructions
        /// share it and copy no text.
        name: Arc<str>,
        /// The property's declared type.
        ty: TypeId,
        /// `rule:classes/property-observer-pipeline`'s second step, or `None` when the receiver's class
        /// implements no `PropertyObserver` — see [`ObserverCalls`].
        observer: Option<Box<ObserverCalls>>,
        /// The call after a write that changed the value, or `None` when the
        /// receiver's class implements no `PropertyChangeObserver` — see
        /// [`ChangeCall`].
        change: Option<Box<ChangeCall>>,
        /// The check that runs before a write, or `None` when the receiver's
        /// class implements no `PropertyGuard` — see [`GuardCalls`].
        guard: Option<Box<GuardCalls>>,
        /// What a dominating test proved about this read of a `readonly`
        /// path, or `None` where nothing narrowed it — see
        /// `crate::locals`' narrowing section.
        ///
        /// Unlike [`ExprInfo::NarrowedRead`], this one is not trusted below
        /// the checker: `nvs-ir` tests the slot for `null` before it changes
        /// the value's representation to this type, and throws if it is.
        narrowed: Option<TypeId>,
    },
    /// A property access, read or write, or a method call through a receiver
    /// whose type is a union of classes that all share the member
    /// (`rule:types/a-member-every-class-of-a-union-declares`). It has one arm
    /// per class of the union, in the union's order, and each arm is the record
    /// the same access through that class alone makes: [`ExprInfo::Property`]
    /// or [`ExprInfo::HookedProperty`] for a property, [`ExprInfo::Call`] or
    /// [`ExprInfo::CallableRef`] for a call. `nvs-ir` tests the receiver's class
    /// for every arm but the last, and the last is the fall-through, because
    /// the checker proved the receiver is one of these classes.
    ///
    /// Costs one list of arms per access site, per compiled program.
    UnionMember {
        /// The receiver's class this arm is taken for, and that class's own
        /// record. A call's record names the *declaring* class, which may be
        /// an ancestor, so the class tested is carried beside it.
        arms: Vec<(QName, ExprInfo)>,
    },
    /// A resolved `Class::$prop` access, read or write — the static
    /// counterpart of [`ExprInfo::Property`], and recorded for the same reason:
    /// `nvs-ir` has no way of its own to turn the written class expression
    /// (`self`, `static`, `parent` or a name) into the label the storage is
    /// keyed on.
    ///
    /// `class` is the class that actually **declares** the property, not the
    /// one written at the access. That is what makes `Sub::$count` and
    /// `Base::$count` the one slot PHP makes them, with no flattening step
    /// anywhere below: the checker has already resolved the name through the
    /// class graph ([`crate::signatures::resolve_property_owned`]), so the
    /// label recorded here *is* the storage's identity.
    StaticProperty {
        /// The class that declares the property.
        class: QName,
        /// The property's own name, `$`-sigil not included.
        name: Arc<str>,
        /// The property's declared type.
        ty: TypeId,
    },
    /// A resolved access to a property that declares an `rule:classes/property-hooks` hook
    /// block — recorded *instead of* [`ExprInfo::Property`] for exactly the
    /// same `PropertyAccess` spans, read and write alike, so a consumer that
    /// only knows `Property` cannot silently lower a hooked access as a plain
    /// field touch.
    ///
    /// A hooked access is a **call**, not a field access: the accessor's body
    /// is compiled as an ordinary function under
    /// [`crate::signatures::hook_label`]'s label, and reading or writing the
    /// property invokes it with the receiver as its implicit `$this`. The
    /// two labels are carried rather than re-spelled by the consumer for
    /// [`ExprTypeTable::method_label`]'s reason — they have to agree with the
    /// definition side by construction.
    ///
    /// **Not** recorded for an access inside that property's own hook bodies:
    /// there, `$this->thatProperty` is the backing slot, which is what lets a
    /// `get` hook read what a `set` hook stored without recursing. Such an
    /// access records an ordinary [`ExprInfo::Property`] entry.
    HookedProperty {
        /// The class the access was written on — the same value
        /// [`ExprInfo::Property`] carries, and for the same reason: a field
        /// slot is named by the receiver's own class.
        class: QName,
        /// The property's own name, `$`-sigil not included.
        name: Arc<str>,
        /// The property's declared type — a `get` hook's return type and a
        /// `set` hook's parameter type both.
        ty: TypeId,
        /// The compiled `get` hook's label, or `None` if the property
        /// declares no `get` hook with a body — in which case a read is an
        /// ordinary slot read after all.
        get: Option<String>,
        /// The compiled `set` hook's label, or `None` if the property
        /// declares no `set` hook with a body — in which case a write is an
        /// ordinary slot write.
        set: Option<String>,
        /// `rule:classes/property-observer-pipeline`'s second step, or `None` when the receiver's class
        /// implements no `PropertyObserver`. A hooked property is **not**
        /// exempt from it — see [`ObserverCalls`].
        observer: Option<Box<ObserverCalls>>,
        /// The call after a write that changed the backing slot, or `None`
        /// when the receiver's class implements no `PropertyChangeObserver` —
        /// see [`ChangeCall`].
        change: Option<Box<ChangeCall>>,
        /// The check that runs before the `set` hook, or `None` when the
        /// receiver's class implements no `PropertyGuard` — see [`GuardCalls`].
        guard: Option<Box<GuardCalls>>,
    },
    /// A resolved property access whose receiver is an `rule:types/erased-member-access` **shape**
    /// that names the field — recorded *instead of* [`ExprInfo::Property`],
    /// because a shape value has no class at all: it is anonymous and
    /// methodless, so there is no declaring name for a consumer to resolve a
    /// layout through.
    ///
    /// What is carried instead is the field's **slot index**, which is its
    /// position in the shape's own field list. That list is sorted by name
    /// when the type is interned ([`crate::ty::TypeInterner::shape`]), and
    /// every producer of a shape value lays its slots out in the same order
    /// (`nvs_stdlib::instance::shape`'s roster is that side of the
    /// agreement), so the index resolved here is the offset the read
    /// actually needs — no layout table is consulted at all.
    ///
    /// A name the shape does *not* list, and a plain `object` receiver, are
    /// `rule:types/erased-member-access`'s fully **erased** half and record
    /// this same variant — the name is all an erased access has, and the name
    /// is what the fetch is keyed on either way. Both carry `slot: 0` and a
    /// `ty` of `mixed`: there is no static layout to hint from, so the runtime's
    /// by-name search answers or the erased access's catchable missing-name
    /// throw fires. A consumer therefore cannot read `slot` as a proven offset
    /// or `ty` as a proven type — only the *shape-listed* case is either, which
    /// is why neither is worth distinguishing at the consumer.
    ShapeProperty {
        /// The field's own name, `$`-sigil not included. What the runtime
        /// fetch is keyed on: `rule:types/erased-member-access` makes the read name-keyed, because
        /// [`Self::ShapeProperty::slot`] is only the layout of the receiver's
        /// *static* shape and a widened view's is not the value's own.
        name: String,
        /// The field's position in the shape's sorted field list — a hint the
        /// runtime tries first, not the answer. See `nvs_ir::InstKind::SlotGet`.
        slot: u32,
        /// The field's own declared type. Not the type the *expression* has:
        /// a guarded read of an optional field answers `?ty`, exactly as
        /// [`Self::Index`] records `elem_ty` and leaves the `null` to the
        /// consumer.
        ty: TypeId,
        /// Whether an absent field must answer `null` here rather than taking
        /// `rule:types/erased-member-access`'s throw — this access is under a
        /// `??`, an `isset` or an `empty`, and the name is one the receiver's
        /// shape marks optional or one an erased receiver cannot promise at
        /// all. [`Self::Index::guarded`] is the same bit one storage kind
        /// along, and carries the reasoning for both.
        ///
        /// A **required** field is never guarded whatever it is written
        /// under: `rule:types/shape-type` proves it present, so there is no
        /// absence for the mark to answer for and `$p->b ?? 0` on one is the
        /// short-circuit it already was.
        guarded: bool,
        /// Whether the receiver's static type does not list the field: a plain
        /// `object`, a `mixed`, or a shape asked for a name it does not have.
        /// A listed field's write needs no check of the value it stores,
        /// because a shape's field types are invariant
        /// (`rule:types/shape-type`). An erased write into an anonymous object
        /// does (`nvs_runtime::write_erased_property`).
        erased: bool,
    },
    /// A resolved array-element access (`$arr[$expr]`, read or write) whose
    /// base statically resolved to a known `Ty::Array` element type, **or**
    /// erased to `mixed` in a read position, where `rule:types/erased-member-access`'s deferral
    /// applies one storage kind along from a member access: the element type
    /// is `mixed` too, and `nvs-ir` picks
    /// [`nvs_ir::Helper::ValueIndexGet`](../../nvs_ir/ir/enum.Helper.html)
    /// over `InstKind::ArrayGet` off the base's own representation rather
    /// than off anything recorded here. Every other base — a scalar, an
    /// untested `?array<T>`, a union naming no array — is `E0482` where it
    /// is written and records nothing, and so is a `mixed` in a **write**
    /// target, whose copy-on-write separation has no holder to write back
    /// through. There is no element-access counterpart to
    /// [`ExprInfo::ShapeProperty`]'s erased half: a property has a written
    /// name to key a runtime fetch on and a subscript has only a value.
    /// Recorded
    /// for a read exactly like a write: `check_assign`'s general (non-plain-
    /// local) arm routes an assignment target back through the same
    /// [`crate::expr::check_expr`]/`ExprKind::Index` path a bare read takes,
    /// so both are keyed by the `Index` expression's own span, the same "one
    /// resolution, read or write" shape [`ExprInfo::Property`] already has.
    /// Unlike `Property`, no receiver identity needs recording alongside the
    /// type — an array has no declaring class for a consumer to name.
    Index {
        /// The element's declared type.
        elem_ty: TypeId,
        /// Whether this read is the left operand of a `??`, and so must
        /// answer an absent key with `null` rather than throwing.
        ///
        /// PHP's `??` is exactly *"absent or `null`, without the warning"*, so
        /// the guarded read is the one place `rule:types/absent-storage-is-never-a-zero-value`'s divergence
        /// is carved back out — a `$a["k"] ?? "d"` that threw would refuse the
        /// very spelling PHP offers for the safe read. Recorded here because
        /// the question is about the *expression tree*, which only this crate
        /// walks: `nvs-ir` sees one subscript at a time and would have to
        /// re-derive its parent to ask it. A guarded read's type is
        /// `?elem_ty`, which is what puts the `null` this promises inside the
        /// left operand's static type and stops
        /// [`ExprInfo::Coalesce`]'s lowering short-circuiting the whole `??`
        /// away.
        guarded: bool,
    },
    /// A read of a local a dominating `!= null` test **narrowed** — `$m`
    /// inside `if ($m != null) { … }`, where [`crate::locals`]' `narrow`
    /// proved the binding cannot be `null` on this path.
    ///
    /// Keyed by the [`nvs_syntax::ast::ExprKind::Variable`] read's own span,
    /// which carries no other entry, and it is the whole of what makes a
    /// narrowing usable below the checker. `nvs-ir` gives a `?T` local one
    /// `nvs_ir::ty::Ty::Tagged` slot whatever a condition later proves about
    /// it, so every *consumer* of such a read — a call receiver, a subscript
    /// base, a `foreach` subject, an argument — would otherwise have to narrow
    /// for itself, and one forgotten site is a cranelift rejection rather than
    /// a panic. Recording the fact at the read means it is discharged **once,
    /// where the value is produced**, leaving no site to forget:
    /// `nvs_ir::lower::Lowering::lower_expr`'s `Variable` arm is that one site.
    ///
    /// Recorded only where the narrowing actually changed the answer, so a
    /// read of an ordinary non-nullable binding carries no entry at all.
    NarrowedRead {
        /// What the test proved — the declared union with `null` dropped, or
        /// the type an `is` test named, and in either case exactly the
        /// type [`crate::locals::LocalScope::declared_ty`] answered this read
        /// with.
        to: TypeId,
    },
    /// `$a ?? $b`, keyed by the whole binary expression's own span.
    ///
    /// Recorded rather than left to `nvs-ir` because both types it needs are
    /// answers only this crate has. The left operand's representation is
    /// `nvs_ir::Ty::Tagged` by then — a `?T` erases everything but the tag —
    /// so lowering the non-`null` arm has to be *told* which representation to
    /// narrow to; and the result type is `null`-stripped-lhs unioned with rhs,
    /// which is a canonicalization only [`crate::ty::TypeInterner`] performs.
    Coalesce {
        /// The left operand's type with `null` removed — what the value holds
        /// on the arm where the tag says it is not `null`.
        non_null: TypeId,
        /// The whole expression's type: [`Self::Coalesce::non_null`] unioned
        /// with the right operand's.
        result: TypeId,
    },
    /// `$a + $b` over two sink carriers of the same kind, keyed by the `+`
    /// expression's own span —
    /// `rule:core-classes/html-auto-escape`'s `Markup + Markup` and
    /// `rule:tooling/styling-is-a-value-not-a-grammar`'s
    /// `Text + Text`, which [`crate::expr::operators`] admits as one rule.
    ///
    /// Carries the symbol rather than the class for the reason
    /// [`ExprTypeTable::compares_secret`] exists, one step further along: `nvs_ir::ty::Ty` erases a class to
    /// `Ty::Object`, so both carriers arrive at the lowering as the same pair
    /// of representations and the *presence* of an entry is no longer enough —
    /// there are two answers now, and which one is the checker's to say.
    CarrierComposition {
        /// The `nvs_ir::ir::InstKind::CoreCall` symbol the composition lowers
        /// to: [`crate::CORE_HTML_MARKUP_CONCAT`] or
        /// [`crate::CORE_CLI_TEXT_CONCAT`].
        symbol: &'static str,
        /// The symbol `$x = $x + …` lowers to instead, where `$x` is a local:
        /// [`crate::CORE_HTML_MARKUP_APPEND`] or [`crate::CORE_CLI_TEXT_APPEND`],
        /// which append into the left operand when `$x` is its one owner.
        append: &'static str,
    },
    /// `$x is T`, keyed by the *`is` expression's* own span: the type its
    /// right-hand side lowered to.
    ///
    /// Recorded only where the test does real work. A settled test folds to
    /// `true` or `false` and carries [`Self::SettledTypeTest`] instead, and a
    /// refused right-hand side has no type to carry
    /// (`crate::expr::type_test`) — so **this** variant on a span means the
    /// answer is a run-time `bool`, which is exactly the case a consumer has
    /// something to do about: narrowing on the true edge
    /// (`rule:types/narrowing`) and, for `nvs-ir`, a test to emit.
    ///
    /// **Recorded rather than left to the consumer**, which is this table's
    /// whole reason and the one every other variant's doc points back here
    /// for: the right-hand side is a written *type*, and lowering one places
    /// every name in it by the namespace and the imports of the site that
    /// wrote it and interns the result — context `nvs-ir` has neither, holding
    /// no [`crate::ty::TypeInterner`] at all and depending on neither this
    /// crate nor `nvs-hir` for the resolution.
    TypeTest {
        /// The type tested against, as [`crate::lower::lower_type`] interned
        /// it. Never a `void`, a `never` or a qualified atom: those are the
        /// right-hand sides `is` refuses.
        tested: TypeId,
    },
    /// `$x is $cls` — the value arm (`rule:types/type-test` § *The value arm*),
    /// keyed by the *`is` expression's* own span, and the third of the shapes
    /// an `is` can carry.
    ///
    /// Which variant is on the span is what tells a consumer the arm: this one
    /// means the class to test against arrives as a descriptor at run time, so
    /// `nvs-ir` lowers the operand rather than reading a type off the record,
    /// and [`crate::locals::narrow`] narrows the subject to the base below.
    ///
    /// Recorded for [`Self::TypeTest`]'s reason, one step narrower: the
    /// operand's `class<T>` is the checker's own type, and `T` is not something
    /// a crate holding no interner can read back off the expression.
    ClassRefTest {
        /// `T` of the operand's `class<T>` — what the subject narrows to on the
        /// true edge, the reference holding a `T` or an implementor of one.
        base: TypeId,
    },
    /// `$x is static` or `$x is ?static` in a class that is not `final`,
    /// keyed by the *`is` expression's* own span
    /// (`rule:statements/static-is-a-member-modifier`).
    ///
    /// `static` is the class the call names, which only the frame knows at run
    /// time, so `nvs-ir` tests the subject against the frame's called class
    /// and reads no class off the record. A variant of its own, and not
    /// [`Self::ClassRefTest`] with a flag: there the class arrives through an
    /// operand that `nvs-ir` lowers, and here there is no operand, and a
    /// `?static` also passes `null`. [`crate::locals::narrow`] narrows the
    /// subject to `tested` on the true edge.
    CalledClassTest {
        /// The declaring class, or `?` of it for `?static`, with the subject's
        /// qualifiers on it: what the true edge proves.
        tested: TypeId,
        /// `?static`: a `null` subject passes too.
        nullable: bool,
    },
    /// `$x is T` the checker **settled**, carrying the constant it folded to —
    /// the other half of [`Self::TypeTest`], and never recorded beside one.
    ///
    /// Which of the two variants an `is` expression carries is the whole of
    /// what a consumer needs to know about it: this one means there is no
    /// run-time test, so [`crate::locals::narrow`] narrows nothing (a target
    /// that would widen a binding folded to `true` and is here) and `nvs-ir`
    /// emits the constant rather than a comparison.
    ///
    /// The constant is recorded rather than re-derived because nothing below
    /// this crate can re-derive it: the fold is a question about the
    /// *checker's* types — `mixed` accepting everything, a union disjoint from
    /// a subject — and two settled tests whose subject and target erase to the
    /// same pair of representations can fold opposite ways
    /// (`?int $x; $x is int|null` against `$x is string|float`).
    SettledTypeTest {
        /// What the test answers, at every execution.
        answer: bool,
    },
    /// `$x as Shape`, keyed by the *`as` expression's* own span, where the
    /// operand does not already satisfy the shape: `rule:types/conversion`'s
    /// shape row, which is [`Self::TypeTest`]'s field walk with a throw on the
    /// false edge.
    ///
    /// Recorded for [`Self::TypeTest`]'s reason: the shape is a written type,
    /// and `nvs-ir` cannot intern one. An `as` into a shape the operand
    /// already satisfies records nothing and stays the free row.
    ShapeConversion {
        /// The shape the operand is tested against and narrowed to. Never one
        /// whose fields carry a qualifier: those keep `E0711`.
        shape: TypeId,
    },
    /// `EnumName::CaseName`, keyed by the whole access's own span.
    ///
    /// `rule:enums/no-class-machinery` makes a case "an integer constant, inlined at every use
    /// site" — so this is the *value*, resolved once by [`crate::enums`] and
    /// read back by `nvs-ir` as a plain constant. Recorded rather than left to
    /// the consumer for [`ExprInfo::TypeTest`]'s reason and one more: the
    /// enum's name needs namespace/import context only this crate has, and the
    /// auto-increment rule that gives an unwritten case its value needs the
    /// whole declaration in view.
    ///
    /// Never recorded for an ordinary `Class::CONST`, whose value travels in
    /// [`ExprInfo::ClassConst`] instead.
    /// The enum and the case are carried beside the value for
    /// [`ExprInfo::TypeTest`]'s reason a second time: `rule:types/single-value-types`'s guard
    /// row narrows a local to the case's own `Ty::EnumCase`, and *which* case
    /// a written `Mode::Read` names is a question about the namespace and the
    /// imports of the site that wrote it — context
    /// [`crate::locals::single_value_residue`] does not carry. The value alone
    /// cannot answer it: two cases of two enums may share one integer.
    EnumCase {
        /// The case's constant value, in its enum's backing type.
        value: crate::enums::EnumValue,
        /// The enum the case belongs to, fully resolved.
        enum_: QName,
        /// The case's own name.
        case: String,
    },
    /// A `match` over an enum with no `default` arm whose arms name every case,
    /// and `null` for a nullable enum
    /// (`rule:expressions/a-match-over-an-enum-covers-every-case`). Recorded at the
    /// `match` keyword alone ([`crate::expr::cover::match_keyword_span`]), so
    /// `nvs-ir` lowers no fallback throw for it: no value reaches that branch.
    MatchCoversEveryCase,
    /// A value the checker folded at a site that named **no constant of its
    /// own**: a `Foo::class`, an attribute retrieval
    /// (`rule:attributes/a-retrieval-matches-the-declaration-it-names`), a static call settled while
    /// checking. It carries the value for [`ExprInfo::EnumCase`]'s reason
    /// exactly: the answer is inlined at the use site, so there is no storage
    /// a consumer could read it back from, and the [`ConstArg`] here is the
    /// same shape a parameter default already lowers through.
    ///
    /// A written `Class::CONST` is [`Self::ClassConst`] instead, which carries
    /// the same value beside the two names the site wrote.
    CoreConst {
        /// The folded value, in the type the site was checked at.
        value: ConstArg,
    },
    /// `Class::CONST` as a program wrote it, keyed by the whole access's own
    /// span.
    ///
    /// `rule:classes/no-free-functions-or-constants`'s class constant, on a
    /// `Core` class and a user-declared one alike — `Core\Math::PI` and
    /// `Limits::MAX` are one shape here, since what the value came from is not
    /// a question a consumer of this entry asks. `crate::signatures::ConstSig`
    /// is where a user constant's value is placed in its declared type; the
    /// one shape that records nothing at all is a value with no constant form
    /// (`public const array<int> ROWS = [1, 2];`).
    ///
    /// The class and the name travel beside the value because the site that
    /// wrote them is the only place they survive: the constant is inlined, so
    /// a consumer reading this back has no declaration in hand to recover them
    /// from. `nvs_lsp::index` is who asks — a read is an occurrence of the
    /// constant it names, and a name is what an occurrence is keyed by. What
    /// it spends is one [`QName`] and one [`String`] per class-constant read,
    /// in the checked unit's table, released with the unit and nothing per
    /// request (`rule:programs/memory-priority`).
    ClassConst {
        /// The class that **declares** the constant, which is where an
        /// inherited one is reached from rather than the class the read wrote
        /// — [`crate::signatures::resolve_const_owned`]'s answer, and
        /// [`ExprInfo::Property`]'s rule for the same question.
        class: QName,
        /// The constant's own name, with no sigil, which is how `C::NAME` is
        /// told from the property `C::$name`.
        name: String,
        /// The constant's value, in its declared type.
        value: ConstArg,
        /// The backing of the enum the constant is declared as, or `None`
        /// for a constant of any other type. An enum-typed constant's value
        /// is its case's integer, and this is what tells `nvs-ir` to emit that
        /// integer as the enum rather than as an `int`.
        enum_backing: Option<crate::enums::EnumBacking>,
    },
    /// `static::NAME` — a class-constant read whose class is the one the call
    /// was made on, which is not known until the call runs
    /// (`rule:statements/static-is-a-member-modifier`), and so the one
    /// constant read that is inlined only where no class declares it again.
    ///
    /// Where one does, it is read differently from [`Self::ClassConst`]: `nvs-ir` takes the frame's
    /// called class (`Lowering::lsb`) and reads `name` off that descriptor's
    /// own constant table through `nvs_ir::ir::Helper::ClassConstant`, at the
    /// representation `ty` erases to. The table answers a tagged value, so a
    /// subclass's `int` redeclared over `int|string` is read as that union
    /// holding the `int`. `class` and `value` are the *declaring* class's,
    /// recorded for the editor — a read is an occurrence of the declaration
    /// it names. The value is emitted only where `redeclared` is false.
    ClassConstLate {
        /// Whether some class below `class` declares `name` again
        /// ([`crate::signatures::SignatureTable::is_constant_redeclared`]).
        /// Where none does, every called class answers `value`, so `nvs-ir`
        /// emits it as [`Self::ClassConst`] does and reads no table.
        redeclared: bool,
        /// The class that declares the constant the read resolves to when
        /// `static` is the declaring class — [`Self::ClassConst`]'s `class`.
        class: QName,
        /// The constant's own name, which is what the run-time read keys on.
        name: String,
        /// The declaring class's value, in its declared type.
        /// `nvs_types::expr::members` records this entry only for a value with
        /// a scalar form (`E0832`).
        value: ConstArg,
        /// The declaring class's declared type, which is the read's type. Each
        /// redeclaration's type is assignable to it without a conversion
        /// (`E0833`), so the called class's value fits its representation.
        ty: TypeId,
    },
    /// `static::class` and `$obj::class` — a `::class` whose answer is not
    /// known until the call runs, and the one shape that is *not* folded into
    /// an [`Self::CoreConst`] beside it.
    ///
    /// Both spellings are the same question asked of a class descriptor the
    /// frame already holds, which is why they share one entry: `static::class`
    /// reads the frame's late-static-binding class
    /// ([`nvs_ir::lower`'s `Lowering::lsb`](/crates/nvs-ir/src/lower/mod.rs)),
    /// and `$obj::class` reads the receiver's own
    /// ([`nvs_ir::ir::InstKind::ClassDescOf`](/crates/nvs-ir/src/ir.rs)).
    /// `nvs-ir` picks which by matching the class side's own `ExprKind`, so
    /// nothing about *which* descriptor needs recording here — what this entry
    /// carries is the fact that the checker accepted a run-time `::class` at
    /// all, which keeps `nvs-ir`'s folded arm a checker invariant rather than
    /// a guess.
    ///
    /// A `Foo::class`/`self::class`/`parent::class` never reaches this: those
    /// name a class the compiler resolves, so `rule:classes/no-free-functions-or-constants`'s "inlined at every use
    /// site" still holds for them and they stay [`Self::CoreConst`].
    ClassNameOf,
    /// `Foo::class`, `self::class` or `parent::class` written where a
    /// `class<T>` is expected — `rule:types/class-reference`'s placement. The
    /// expression is the class's descriptor, not its name, and the checker
    /// has already tested `class` against `T`.
    ///
    /// `nvs-ir` lowers it to the same descriptor constant `Foo::class as
    /// class<T>` folds to, with no name string built.
    ClassRefConst {
        /// The class the side names, resolved against the file's namespace
        /// and imports.
        class: QName,
    },
    /// `static::class` or `$obj::class` written where a `class<T>` is
    /// expected: the frame's late-static-binding class or the receiver's own
    /// class, as a descriptor. Which of the two is read off the class side's
    /// shape, for [`Self::ClassNameOf`]'s reason. The checker tested the
    /// enclosing class or the receiver's declared class against `T`, and the
    /// run-time class is that class or a subclass, so nothing is tested at
    /// run time.
    ClassRefOf,
    /// `as property<T>` / `as ?property<T>` over an operand that is **not** a
    /// written-out string —
    /// `rule:types/property-key`'s `string` and `property<U>` rows, with `T`'s
    /// public roster already resolved.
    ///
    /// Recorded because the roster is the one thing the erasure loses. A key's
    /// values are `T`'s public declared property names; `property<T>` erases to
    /// [`nvs_ir`'s `Ty::Str`](/crates/nvs-ir/src/ty.rs) because a key
    /// *is* a name, and `nvs-ir` holds no class table to re-derive the set
    /// from. So the set travels here and those two checked rows lower to the
    /// same compile-time-known membership chain `rule:types/enum-case-type`'s
    /// set of allowed values already does — one `BinOp::Eq` per name, and a
    /// throw where every one of them missed.
    ///
    /// Keyed by the **annotation's** span rather than by the conversion
    /// expression's, the way [`ExprTypeTable::declared_ty`] already is and for
    /// its reason: `nvs-ir` reaches the target through the `Type` node it holds
    /// (`nvs_ir::lower::Lowering::lower_conversion` takes `ty`, not the
    /// expression around it), and the operand's own span keeps whatever entry
    /// the operand itself earned. The two tables are separate maps, so a
    /// declared type and this entry share the span without either shadowing the
    /// other.
    ///
    /// A **written-out** operand records nothing at all: the checker decides `"email"
    /// as property<User>` where it is written, so it pays nothing at run time
    /// and there is no set for it to be tested against.
    PropertyKey {
        /// The class the key is bounded by, rendered — the throw names it, and
        /// nothing below the erasure could.
        class: String,
        /// `T`'s public declared property names, inherited ones included, in
        /// `crate::expr::members::public_property_names`' own order.
        names: Vec<String>,
    },
    /// `rule:types/property-path`'s `as propertyPath<T>` over an operand that is
    /// not written out: every class the path can reach from `T`, which is what
    /// the run-time walk reads one segment at a time. Keyed by the annotation's
    /// span for [`Self::PropertyKey`]'s reason, and recorded for no written-out
    /// operand for that variant's reason too.
    PropertyPath {
        /// `T`, rendered, which the throw names.
        class: String,
        /// The classes the path can reach. The first is `T`, and a step's
        /// index points into this list.
        nodes: Vec<PathNode>,
    },
    /// `rule:types/string-holes`'s `as string<K>` over an operand that is not
    /// written out: what each hole is checked against at run time. Keyed by
    /// the annotation's span for [`Self::PropertyKey`]'s reason.
    StringHoles {
        /// Whether a hole is matched whole against the first node's names,
        /// for a `property<T>` or a set of values, rather than walked as a
        /// path.
        whole: bool,
        /// The classes a path can reach, as [`Self::PropertyPath`] has them,
        /// or the one node of names or values.
        nodes: Vec<PathNode>,
    },
    /// `$obj->$key` / `$obj->{$expr}` —
    /// `rule:types/property-key-access`'s keyed access, read or write, whose member name arrives as a
    /// **value** when the statement runs.
    ///
    /// The dynamic-name counterpart of [`ExprInfo::Property`], recorded for
    /// that variant's reason: `nvs_ir::lower` reads a `PropertyAccess` back out
    /// of this table and has no fallback for a span with no entry. Keyed by the
    /// access expression's own span, like every other property entry.
    ///
    /// **Both directions lower to `rule:types/erased-member-access`'s erased
    /// access** — `rule:types/property-key-access`'s own decision: the name is
    /// resolved against the receiver's concrete descriptor at run time, so nothing here carries a
    /// slot to hint with. A key names one of `T`'s public properties and the
    /// receiver satisfies `T`, but *which* name it holds is exactly what is not
    /// known until the access runs. That is why the alternative — a closed-set
    /// chain over the roster, one comparison per name — buys nothing a
    /// descriptor lookup does not already do in one call.
    KeyedProperty {
        /// The class the key is bounded by, rendered: `T` of the operand's
        /// `property<T>`, which the receiver was checked to satisfy.
        class: String,
        /// The union of `T`'s public declared property types — what a read
        /// answers, and what a write must satisfy at least one member of.
        /// [`crate::ty::TypeInterner::mixed`] where `T` declares no
        /// public property at all, a class whose keys have no value.
        ty: TypeId,
    },
    /// `Core\Program::classes<T, C>(…)` — `rule:programs/classes`' query,
    /// already answered.
    ///
    /// Recorded *instead of* [`ExprInfo::Call`] for the same span, for
    /// [`crate::retrieval`]'s reason: one span carries one entry, and `nvs-ir`
    /// would otherwise lower the call it was told to replace.
    /// `nvs_stdlib::program` registers a body that aborts if one ever does.
    ProgramClasses {
        /// Every listed class, matching every filter, sorted by full name.
        classes: Vec<QName>,
        /// `C`, the callable type `create()` takes its arguments from.
        maker: TypeId,
        /// The declaration `withAttribute` names, or `None` without it.
        attribute: Option<QName>,
        /// One entry per `classes` entry: the `constructor` that `create()`
        /// calls, resolved as `new Class(<one argument per parameter of C>)`
        /// resolves it. `None` where the class declares no constructor, and
        /// where `create()` can never call it: without a written `C`, a
        /// constructor that needs arguments is an error at every `create()`
        /// call on a row of this query.
        ctors: Vec<Option<ResolvedCall>>,
        /// One entry per `classes` entry: each place `attribute` is written on
        /// that class, in `matches`' order. Empty lists without
        /// `withAttribute`.
        matches: Vec<Vec<FoundMatch>>,
    },
    /// `$class->create(...)` on a `Core\Program\FoundClass<T, C, A>` row —
    /// `rule:programs/classes`' `create()`, its arguments checked against
    /// `C`'s parameters.
    ///
    /// Recorded instead of [`Self::CallThroughSignature`]. `nvs-ir` does not
    /// lower it yet: the per-class function it calls is a later stage's.
    FoundCreate {
        /// `C`'s parameter types, left to right.
        params: std::sync::Arc<[TypeId]>,
        /// `T`, the type of the object `create()` returns.
        ret: TypeId,
    },
    /// `Core\Router::url`/`urlAbsolute`/`urlSigned` over a **literal** name
    /// that resolved to a declared route —
    /// `rule:routing/link-target-and-params-are-checked`'s link,
    /// with the lookup already made.
    ///
    /// Recorded *over* the [`ExprInfo::Call`] the same span already carries,
    /// rather than instead of it, and that is the difference from
    /// [`ExprInfo::ProgramClasses`]: the fold cannot run where the call is
    /// typed, because the route it names may be declared in a file the table's
    /// scan has not reached yet. So [`crate::links`] records the site during the
    /// walk and resolves it against the finished table afterwards, and the
    /// later recording wins the span (see [`ExprTypeTable::record`]). A
    /// *computed* name records nothing here and keeps its `Call`, which is how
    /// the link rule's "a computed `$name` throws" stays true.
    RouteLink {
        /// The resolved call this link is recorded over, copied out of the
        /// `Call` entry it takes the span from. Lowering reads the link and not
        /// this; it is here for a reader that asks which method the span calls,
        /// which is every editor request that follows a name. Boxed so the
        /// variant does not widen every entry; it spends one copy of the call
        /// per resolved link, per compile.
        call: Box<ResolvedCall>,
        /// What the link builds. Boxed for the same reason: inline, it made
        /// this the widest variant, and every entry of the table is as wide
        /// as the widest variant.
        link: Box<RouteLinkFacts>,
    },
    /// `Core\Router\Match::is` over a **written** method reference that
    /// resolved to a method with a route — [`ExprInfo::RouteLink`]'s fold for
    /// the match's one comparison, recorded over the call by [`crate::links`]
    /// for that variant's reason. The reference is never lowered: `nvs-ir`
    /// passes `handler` in its place, so an instance method needs no object.
    RouteIs {
        /// The resolved call this is recorded over, for the reader that asks
        /// which method the span calls, as [`ExprInfo::RouteLink`]'s `call` is.
        call: Box<ResolvedCall>,
        /// The `Class::method` label the reference names, as
        /// [`crate::routes::Route::handler`] writes it.
        handler: String,
    },
    /// A `rule:types/anonymous-function` `fn` anonymous function, keyed by its
    /// own span.
    ///
    /// Its *type* is [`crate::ty::Ty::Callable`] and says nothing
    /// about it — `rule:types/callable-is-the-only-function-type` keeps that type opaque, and `rule:types/callable-values` already
    /// fixed what may satisfy it. So everything lowering one needs is here
    /// instead: the class label `nvs-ir` synthesizes the anonymous function's captured
    /// environment as, the outer bindings that environment holds, and the
    /// value the body produces.
    ///
    /// Recorded rather than re-derived for [`ExprInfo::TypeTest`]'s reason
    /// twice over. The capture set is "exactly the outer variables its body
    /// reads" (`rule:types/implicit-capture`), which is a fact only the
    /// checker's own scope walk knows;
    /// and an expression body's return type is inferred from that body, which
    /// is the checker's job by definition.
    AnonFn {
        /// The label of the class `nvs-ir` synthesizes for this anonymous function's
        /// captured environment. Contains a `$`, which no Novis identifier may,
        /// so it can never collide with a declared class.
        class: String,
        /// Every outer binding the body reads or writes, in first-touch
        /// order — the field order of the class above. `$this` appears here
        /// under the name `this`, which is
        /// `rule:statements/an-anonymous-function-captures-this-only-where-it-uses-it`'s
        /// "an anonymous function binds `$this` only where the body uses it"
        /// falling straight out of `rule:types/implicit-capture` rather than
        /// needing a rule of its own.
        captures: Vec<(String, TypeId)>,
        /// The value the body produces — the declared return type, or, for an
        /// expression body with none written, the type inferred from that
        /// expression.
        return_ty: TypeId,
    },
}

/// What an [`ExprInfo::RouteLink`] builds: the route's path and what fills it.
#[derive(Clone, Debug)]
pub struct RouteLinkFacts {
    /// The named route's declared path, already split by
    /// `rule:routing/path-grammar`.
    pub pieces: Vec<UrlPiece>,
    /// `true` for `urlAbsolute`, which prepends `rule:routing/an-absolute-link-takes-a-configured-origin`'s configured
    /// origin in front of everything `url` builds.
    pub absolute: bool,
    /// The route's declared path pattern, for `urlSigned` alone, and
    /// `None` for the two members that sign nothing.
    ///
    /// The pattern reaches run time as a value of its own because it is
    /// what the signature is taken over: `rule:core-classes/router-signed-url`
    /// signs the mount-relative pattern and the parameters, and never the
    /// assembled path, since one compiled table serves at more than one
    /// mount and the prefix is the half a remount changes.
    pub signed: Option<String>,
    /// Every capture whose parameter narrows to a **name**-spelled enum
    /// subset, as the table run time converts its value with — empty for
    /// every other link, which is most of them.
    ///
    /// Here rather than inside a [`UrlPiece`] because it is not a property
    /// of the *path*: [`crate::routes::link_pieces`] reads the path grammar and
    /// the spelling comes off the handler's signature, so joining the two in
    /// one variant would make the only reading of that grammar answer a
    /// second question. [`crate::links`]' `spellings` is where they meet.
    pub spellings: Vec<EnumSpelling>,
    /// The written position of the argument that fills `$params`, and
    /// `None` where the call left it out and it is `[]`. A `name:` may
    /// write the arguments in any order, and lowering reads each one here.
    pub params_at: Option<usize>,
    /// The written position of the argument that fills `urlSigned`'s
    /// signing settings, and `None` for the two members that sign nothing.
    pub settings_at: Option<usize>,
    /// The route's handler, `Class::method`, for a link to a class in a folder
    /// with `links` and no `code`, and `None` for a route of this program. The
    /// server finds the mount that serves this handler; the compiler never
    /// reads a mount.
    pub handler: Option<String>,
}

/// Which of `rule:iteration/foreach-subjects`'s subject shapes a `foreach` is walking, and
/// therefore which loop `nvs-ir` emits.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ForeachDrive {
    /// An `array<T>`: walked slot by slot with no interface call and no
    /// allocation. The only shape with keys.
    Array,
    /// An `Iterable<T>`: `iterate()` is called once and the cursor it returns
    /// is driven. Wins over [`Self::Cursor`] when a class reaches both — see
    /// [`crate::signatures::resolve_iteration_element`] for why.
    Iterable,
    /// An `Iterator<T>`: driven directly, `advance()` then `current()`, with
    /// no `iterate()` call at all.
    Cursor,
    /// A `KeyedIterable<K, V>` (`rule:iteration/keyed-interfaces`):
    /// `iterateKeyed()` is called once and the keyed cursor it returns is
    /// driven, `advance()` then `key()` and `current()`. Wins over
    /// [`Self::KeyedCursor`] when a class reaches both, for
    /// [`Self::Iterable`]'s reason.
    KeyedIterable,
    /// A `KeyedIterator<K, V>`: driven directly, with no `iterateKeyed()` call.
    KeyedCursor,
}

/// What [`crate::intrinsics`]'s fold prepared at one call site, and where the
/// literal it read was written.
///
/// The two halves answer two different readers. `nvs-ir` reads [`Self::fact`]
/// and hands it to the member as `nvs_stdlib::registry::PREPARED_MEMBERS`'
/// constant; a test or a record reads [`Self::literal`] and slices the source
/// at it to name the pattern. Keeping the second span here rather than making
/// it the table's key is what lets the first reader look the entry up by the
/// only address it holds, which is the call's own span.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Prepared {
    /// The span of the literal preparation read — the pattern as it was
    /// written, quotes and escapes included.
    pub literal: Span,
    /// What reading it produced.
    pub fact: PreparedFact,
}

/// One preparation's durable answer — the closed set of facts a call site can
/// carry into the runtime.
///
/// A variant per *answer*, not per grammar row: what a member is handed is the
/// result of reading its literal, and two members reading one pattern language
/// hand over the same kind of thing. The set is closed for
/// `rule:expressions/intrinsic-list-is-closed`'s reason — an answer no roster
/// row produces is an answer no helper can be handed — and
/// `nvs_ir::ir::Prepared` is its twin on the other side of the channel.
///
/// **A fact, never an object.** A compiled regex is an `Rc` on one core's
/// thread-local cache, so what crosses is the tier it settled in and the
/// runtime spends what is left: `nvs_stdlib::registry::PREPARED_MEMBERS` owns
/// that bound in full.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PreparedFact {
    /// Which of `rule:core-classes/regex-two-tiers`'s two engines a literal
    /// pattern compiles on, settled by the same `nvs_stdlib::regex::validate`
    /// the refusal above it came from.
    RegexTier(nvs_stdlib::regex::Tier),
    /// That a literal CLDR date pattern is one `nvs_stdlib::cldr::validate`
    /// compiled while checking. It carries no payload because the compiled
    /// form *is* the payload and stays where it was built: what the member is
    /// told is that its pattern was written rather than assembled, which is
    /// what admits the text to that module's per-core cache.
    CldrPattern,
    /// That `Core\Config::get`'s literal name is a secret directive, so the
    /// call is typed `?secret string`. `crate::secret_directive` owns why the
    /// member needs to be told.
    SecretDirective,
    /// That the call is written in the application's own code. A
    /// `Core\Config::set` or `restore` may then set any settable key, raise a
    /// limit up to its ceiling, and restore any key
    /// (`crate::capability::record_config_set`). A member
    /// `nvs_stdlib::cap::takes_application` names may then run outside
    /// `nvs test` (`crate::capability::record_application_call`).
    ApplicationCall,
    /// The capabilities the call's namespace holds, as
    /// `nvs_stdlib::cap::grants_mask` encodes them, for a member
    /// `nvs_stdlib::cap::takes_grants` names.
    /// `crate::capability::prepare_grants` owns why the member needs to be
    /// told.
    CapGrants(u32),
    /// The `nvs_config::capability::own_file_word` of the package file a
    /// `Core\IO` read's literal path names.
    /// `crate::capability::own_file_word` owns why the member needs to be
    /// told.
    OwnFile(i64),
}

/// The throw a call compiles to where its package declared a capability
/// `optional` and its namespace's `[grants]` line does not list it
/// (`rule:security/optional-capability-degrades`). `nvs-ir` raises a
/// `RuntimeError` with [`Self::message`] before the call's arguments run.
/// `crate::capability::reject_ungranted_call` owns why it is decided while
/// compiling.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct CapabilityGuard {
    /// The error's message: the member, the capability, the namespace and the
    /// grant line that would allow the call.
    pub message: String,
}

/// One piece of a `Core\Str::format` call that `nvs-ir` lowers to a string
/// concatenation instead of a call.
///
/// The checker records a list of these for every constant template that
/// passes its checks, in one of two forms. When the placeholders read the
/// arguments once each, in written order, and none can throw, the list is
/// [`Self::Text`], [`Self::Argument`], [`Self::Integer`] and
/// [`Self::Converted`] pieces, and each argument is evaluated where its piece
/// is. Otherwise it is [`Self::Text`]
/// and [`Self::Rendered`] pieces alone, and every argument is evaluated
/// before the first piece, as the call evaluates them. Either way each
/// placeholder is rendered by `nvs_stdlib::format`'s own code or converts to
/// the same text, so the result cannot differ from the member's, and the
/// template is never parsed at run time.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum FormatPiece {
    /// Template text, with each `%%` already replaced by `%`.
    Text(String),
    /// The argument at this index of the call's argument list, converted to a
    /// `string` the way interpolation converts it. A plain `%d` over an `int`
    /// or a plain `%s` over an `int` or a `string`.
    Argument(usize),
    /// The `int` or `uint` argument at this index, written by the join as the
    /// placeholder packed into `kind` renders it, such as `%05d`. `kind` is
    /// the `nvs_runtime::StrPart::FORMAT` kind word
    /// `nvs_stdlib::format::integer_part` packed, so the placeholder is parsed
    /// once, here. An integer conversion, or `%s`, with any flag and a width
    /// or precision of at most four digits. None of those can throw.
    Integer {
        /// The index in the call's argument list.
        argument: usize,
        /// The packed placeholder, as the join's kind word.
        kind: u64,
    },
    /// The argument at this index, rendered by `nvs_stdlib::format`'s own code
    /// for the one placeholder `spec`, such as `%-10s`. A `%s` over a `string`
    /// with any flag and a width or precision of at most four digits, which
    /// cannot throw, so rendering it between two arguments is not observable.
    Converted {
        /// The index in the call's argument list.
        argument: usize,
        /// The placeholder as written, with no argument number.
        spec: String,
    },
    /// The argument at this index, already evaluated with every other
    /// argument, rendered by `nvs_stdlib::format`'s own code for the one
    /// placeholder `spec`. Any conversion over any value, so the render may
    /// throw, with the member's own message. An index may appear twice, or
    /// out of written order, where the template numbers its arguments.
    Rendered {
        /// The index in the call's argument list.
        argument: usize,
        /// The placeholder as written, with its argument number removed.
        spec: String,
    },
}

/// What one class's constructor finds unset where it reads or writes a
/// property through `$this`, keyed by that property. A hooked property's
/// access runs its hook with `$this`, so the slots its entry names are the
/// ones that hook can read before they are written. Built by
/// `crate::ctor_init::check_class_init` and read once by
/// `crate::check::record_pipeline_slots`, which drains the table.
pub(crate) type CtorAccesses = FxHashMap<String, CtorAccess>;

/// One property's entry in [`CtorAccesses`], joined over every access to it
/// the constructor makes, the parameter promotions first.
#[derive(Clone, Debug, Default)]
pub(crate) struct CtorAccess {
    /// The class's own slots that start unset and that some path has not
    /// written yet at one of the accesses.
    pub(crate) unassigned: Vec<String>,
    /// Some path reaches one of the accesses before `parent::constructor(...)`
    /// runs, so no inherited slot is written there yet.
    pub(crate) before_parent: bool,
}

/// One entry of a `Core\Program\FoundClass` row's `matches`: one place the
/// attribute of `withAttribute` is written on the class (`rule:programs/classes`).
#[derive(Clone, Debug, PartialEq)]
pub struct FoundMatch {
    /// The method or property name, and `''` for the class itself.
    pub member: String,
    /// Which kind of place the attribute is written on.
    pub target: FoundTarget,
    /// The payload, folded as `Core\Attributes::get` folds it.
    pub payload: ConstArg,
}

/// [`FoundMatch::target`]: the `target` string a `matches` entry carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FoundTarget {
    /// `'class'`: the class itself.
    Class,
    /// `'method'`: one of its methods, an inherited one included.
    Method,
    /// `'property'`: one of its properties, a promoted constructor parameter
    /// included.
    Property,
}

impl FoundTarget {
    /// The string a `matches` entry's `target` holds.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Class => "class",
            Self::Method => "method",
            Self::Property => "property",
        }
    }
}

/// One class a `Core\Program::classes` query lists, with the `C` its `create()`
/// takes: what `nvs-ir` makes that class's `create` method from
/// (`rule:programs/classes`).
///
/// A program row, so a reload that decodes none of the query file's per-span
/// facts still makes the method, and two queries with the same class and `C`
/// give two equal rows, which the link makes one method of. A class whose
/// constructor needs arguments `C` does not give has no row: a `create()` call
/// on such a query does not compile.
///
/// **Cost:** one row per listed class per query, per check.
#[derive(Clone, Debug)]
pub struct FoundMaker {
    /// The listed class.
    pub class: QName,
    /// `C`'s parameter types, left to right.
    pub params: std::sync::Arc<[TypeId]>,
    /// The constructor `create()` calls with them, resolved as
    /// `new Class(<one argument per parameter of C>)` resolves it, or `None`
    /// for a class that declares none.
    pub ctor: Option<ResolvedCall>,
    /// The query, for the frame label of the method.
    pub span: Span,
}

/// One call that `Core\Program::classes`' program-wide `create()` check joins
/// ([`crate::program::check_creates`]), kept as a program row because a row
/// may be created in another file than its query.
#[derive(Clone, Debug)]
pub enum CreateSite {
    /// A query without a written `C` that lists classes whose constructor
    /// needs arguments.
    Query {
        /// The row type, `Core\Program\FoundClass<T, C, A>`.
        found: TypeId,
        /// The query call.
        span: Span,
        /// Each listed class whose constructor needs an argument.
        needs: Vec<QName>,
    },
    /// A `create()` call on a row whose `C` takes no parameter.
    Create {
        /// The receiver's row type.
        found: TypeId,
        /// The `create()` call.
        span: Span,
    },
}

/// A call to a method its receiver's class does not declare, in the types the
/// checker computed for it, which an editor's *declare the method you called*
/// writes the declaration from
/// (`rule:ide/a-code-action-writes-only-what-is-already-determined`).
///
/// It is recorded only beside that call's `E0405`, so a program that compiles
/// has none. It costs a few short strings per such call.
///
/// # Decision: the table records it, and the diagnostic does not carry it
///
/// The entry is keyed by the `E0405`'s primary span, the receiver. A field on
/// `Diagnostic` would take that type to 128 bytes, and clippy's
/// `result_large_err` would then fail every `Result<_, Diagnostic>` in the
/// workspace. The table already keeps per-span side maps, and the editor reads
/// it as `analysed.exprs`. Only an instance call is recorded: a static call's
/// unknown method is `E0309` from `nvs-hir`, reported before any type is known.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnresolvedCall {
    /// The receiver's class, fully qualified.
    pub class: String,
    /// The method the call names.
    pub method: String,
    /// The arguments, in the order the call writes them.
    pub args: Vec<CallArg>,
    /// The type the call's context expects, as the checker prints it. `None`
    /// where the context expects none.
    pub returns: Option<String>,
}

/// One argument of an [`UnresolvedCall`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CallArg {
    /// The argument's type, as the checker prints it.
    pub ty: String,
    /// The name the call writes for it: a named argument's name, or the
    /// variable an argument is, without its `$`.
    pub name: Option<String>,
    /// Whether the call writes it `inout`.
    pub inout: bool,
}

/// A stored property an `extend` block adds
/// (`rule:classes/an-added-property-lives-in-one-hidden-slot`). Its value
/// lives in its object's added slot, at [`Self::index`] of the array the slot
/// holds. An access is recorded as [`ExprInfo::HookedProperty`] with the two
/// accessor labels below, so every read and write form reaches it as it
/// reaches a hooked property. `nvs-ir` compiles both accessors.
#[derive(Clone, Debug)]
pub struct AddedStored {
    /// The label of the accessor a read calls.
    pub get: String,
    /// The label of the accessor a write calls.
    pub set: String,
    /// The property's entry in the array the added slot holds. A class's
    /// ancestors' added properties come first, so an index holds for every
    /// subclass (`crate::extend::added_index`).
    pub index: usize,
    /// The declared default, which a read before the first write gives.
    pub default: Option<ConstArg>,
    /// Whether the property is `lateinit`: a read before the first write
    /// throws.
    pub lateinit: bool,
}

/// The most entries of room a thread keeps in each of [`PartSpare`]'s lists and maps.
const PART_SPARE_KEPT: usize = 4096;

/// The lists and maps of one file's table that [`ExprTypeTable::absorb_facts`] emptied,
/// which the thread's next [`ExprTypeTable::part`] fills. A file after the first then grows
/// no entry list and rehashes no span map until it is larger than every file before it.
struct PartSpare {
    entries: Vec<(Span, ExprInfo)>,
    by_span: FxHashMap<Span, ExprId>,
    methods: FxHashMap<Span, Arc<str>>,
    types: FxHashMap<Span, TypeId>,
    locals: Vec<(Span, Vec<LocalBinding>)>,
    proven_callbacks: FxHashSet<Span>,
}

impl PartSpare {
    /// Keeps these emptied lists for the thread's next part, unless one of them grew past
    /// [`PART_SPARE_KEPT`] entries of room.
    fn give_back(self) {
        if self.entries.capacity() <= PART_SPARE_KEPT
            && self.by_span.capacity() <= PART_SPARE_KEPT
            && self.methods.capacity() <= PART_SPARE_KEPT
            && self.types.capacity() <= PART_SPARE_KEPT
            && self.locals.capacity() <= PART_SPARE_KEPT
            && self.proven_callbacks.capacity() <= PART_SPARE_KEPT
        {
            PART_SPARE.set(Some(self));
        }
    }
}

thread_local! {
    /// The emptied lists of the last file's table this thread absorbed. **What it spends:**
    /// per thread that checks files, up to [`PART_SPARE_KEPT`] entries of room in each list
    /// and map (about 0.7 MiB), for as long as the thread lives.
    static PART_SPARE: std::cell::Cell<Option<PartSpare>> =
        const { std::cell::Cell::new(None) };
}

/// Frees the thread's spare table lists and maps.
pub(crate) fn free_spares() {
    PART_SPARE.take();
}

/// The name of the script frame holding `src`'s own top-level statements,
/// for every file but the entry, whose frame keeps the name its lowering's
/// caller gives it. A `require` site calls the frame by this name
/// ([`ExprTypeTable::record_require_target`]), and `nvs_ir` names the frame
/// with it.
///
/// **The name holds in every process.** It is `file#`, the first 128 bits of
/// a BLAKE3 digest in hex, and `$script`. The digest is over the file's
/// canonical path, or for a file with no path, its name in the source map and
/// its text, which is how a stored lowered part names the file too. A
/// [`nvs_diagnostics::SourceId`] comes from the order a process loaded its
/// files, so a name made from one and stored in a lowered part or a code
/// record names another file in the next process.
///
/// `#` and `$` are what make it unspellable, the same thing that keeps a
/// generator's `gen#unwind` out of a program's reach: no `Class::method`
/// label a source declaration can produce collides with one of these.
///
/// **Cost:** one BLAKE3 over the path per call, made once per `require`
/// site and once per required file's lowering.
#[must_use]
pub fn file_script_label(src: &nvs_diagnostics::SourceFile) -> std::sync::Arc<str> {
    use std::fmt::Write as _;
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"nvs script frame\0");
    match src.canonical() {
        Some(path) => {
            hasher.update(&[1]);
            hasher.update(path.as_os_str().as_encoded_bytes());
        }
        None => {
            hasher.update(&[0]);
            hasher.update(&src.name().len().to_le_bytes());
            hasher.update(src.name().as_bytes());
            hasher.update(&src.text_hash());
        }
    }
    let digest = hasher.finalize();
    let mut label = String::with_capacity(5 + 32 + 7);
    label.push_str("file#");
    for byte in &digest.as_bytes()[..16] {
        let _ = write!(label, "{byte:02x}");
    }
    label.push_str("$script");
    std::sync::Arc::from(label)
}

/// Whether `label` has the form [`file_script_label`] writes, which no method's
/// label has.
#[must_use]
pub fn is_file_script_label(label: &str) -> bool {
    label
        .strip_prefix("file#")
        .and_then(|rest| rest.strip_suffix("$script"))
        .is_some_and(|digest| {
            digest.len() == 32 && digest.bytes().all(|byte| byte.is_ascii_hexdigit())
        })
}

/// Every [`ExprInfo`] [`crate::check::check_program`] recorded this run,
/// looked up by the source span of the expression it describes. See the
/// module docs for the full design and why a span is the lookup key.
#[derive(Clone, Debug, Default)]
pub struct ExprTypeTable {
    /// Each entry beside the span it was recorded at, in id order. One list, so the two
    /// grow together and a doubling is one allocation, not two.
    entries: Vec<(Span, ExprInfo)>,
    by_span: FxHashMap<Span, ExprId>,
    methods: FxHashMap<Span, Arc<str>>,
    types: FxHashMap<Span, TypeId>,
    /// Whether a call of `Core\Test::double` or `Core\Test::partial` was
    /// checked. See [`Self::makes_classes_at_run_time`].
    run_time_classes: bool,
    locals: Vec<(Span, Vec<LocalBinding>)>,
    /// The type of each `is`, and of each `as` into a shape, in recording order. It repeats
    /// what [`Self::entries`] holds, so [`Self::tested_types`] reads no per-span fact: the
    /// whole-program pass that reads it runs where a file's facts are not decoded yet.
    /// Cost: one `TypeId` per type test, per check.
    tested: Vec<TypeId>,
    /// Every range of the checked files that is a `secret` value written into the program
    /// (`crate::redaction`), each file's computed from its own output when it is walked. A
    /// row, so a start that decodes no per-span fact of a file still conceals its secrets.
    /// Cost: one `Span` per concealed literal, per check and per file's record.
    concealed: Vec<Span>,
    /// Set only by [`Self::record_provenance`], which `nvs-lsp` alone calls
    /// (`rule:ide/a-hover-shows-where-a-tainted-or-secret-value-came-from`).
    /// `None` for every compile that runs or checks a program.
    provenance: Option<Box<crate::provenance::Provenance>>,
    ctor_accesses: FxHashMap<QName, CtorAccesses>,
    callable_values: FxHashMap<Span, TypeId>,
    proven_callbacks: FxHashSet<Span>,
    /// The program rows few files have, made on the first write (see [`Rare`]).
    rare_rows: Rare<RareRows>,
    /// The per-span facts few files have, made on the first write (see [`Rare`]).
    rare_facts: Rare<RareFacts>,
    /// The per-span facts of each kept file, shared with the output the check's cache keeps
    /// for it ([`Self::share_facts`]). `None` in a table that shares none.
    shared: Option<Box<SharedFacts>>,
}

/// The per-span facts of each kept file in an [`ExprTypeTable`], each in an `Arc` the check's
/// cache shares. A reader keyed by a span reads the table's own facts first, then the part of
/// the span's file, so a fact a pass over the whole program writes at a kept file's span wins.
/// A reader that walks every fact reads the table's own, then each part in the order the check
/// folded them.
///
/// **Cost:** one `Arc` and one map entry per kept file, per check, and one more hash lookup
/// when a reader looks up a kept file's span. A round copies one pointer per kept file where
/// it copied and rehashed every fact of that file.
///
/// Declined: keeping the merged table across rounds and removing a changed file's facts from
/// it, which needs each file's keys in every one of the rare maps and leaves holes in `entries`
/// that grow with edits.
#[derive(Clone, Debug, Default)]
struct SharedFacts {
    /// Each part beside its file, in the order the check folded them.
    parts: Vec<(nvs_diagnostics::SourceId, Arc<ExprTypeTable>)>,
    /// Each file's place in `parts`.
    by_file: FxHashMap<nvs_diagnostics::SourceId, usize>,
}

/// The program rows of an [`ExprTypeTable`] that most files leave empty.
#[derive(Clone, Debug, Default)]
struct RareRows {
    codecs: FxHashMap<String, crate::derive::DerivedCodec>,
    db_codecs: FxHashMap<String, crate::derive::DerivedCodec>,
    shape_codecs: FxHashMap<Span, crate::derive::DerivedCodec>,
    tests: FxHashMap<String, Vec<crate::testing::TestCase>>,
    fixtures: FxHashMap<String, Vec<crate::testing::Fixture>>,
    properties: FxHashMap<String, Vec<crate::property::PropertyCase>>,
    test_hooks: FxHashMap<String, crate::test_hooks::TestHooks>,
    test_code: FxHashSet<String>,
    /// The labels of the classes, interfaces and enums that carry `#[TestOnly]`. See
    /// [`Self::is_test_only_type`].
    test_only_types: FxHashSet<String>,
    no_mutate: FxHashSet<String>,
    test_lineages: Vec<(String, Vec<String>)>,
    inline_snapshots: Vec<crate::testing::InlineSnapshot>,
    property_defaults: FxHashMap<String, Vec<(String, crate::defaults::ConstArg)>>,
    property_types: FxHashMap<Arc<str>, Vec<(Arc<str>, TypeId)>>,
    secret_returns: FxHashMap<Arc<str>, Arc<[String]>>,
    secret_params: FxHashMap<Arc<str>, Vec<(String, u32)>>,
    property_keys: FxHashMap<String, Vec<(String, TypeId)>>,
    lateinit_properties: FxHashMap<String, Vec<String>>,
    pipeline_armed: FxHashMap<String, Vec<String>>,
    pipeline_guarded: FxHashMap<String, Vec<String>>,
    static_properties: FxHashMap<String, Vec<(String, Option<crate::defaults::ConstArg>)>>,
    setting_names: crate::setting_names::SettingNames,
    delegations: Vec<Delegation>,
    routes: crate::routes::RouteTable,
    commands: crate::commands::CommandTable,
    callable_markers: Vec<(TypeId, String)>,
    /// `rule:programs/classes`' queries and `create()` calls, which
    /// [`crate::program::check_creates`] joins once the walk ends.
    create_sites: Vec<CreateSite>,
    /// `rule:programs/classes`' listed classes with the `C` of their query,
    /// which `nvs-ir` makes each `create` method from.
    found_makers: Vec<FoundMaker>,
    shape_field_docs: FxHashMap<(TypeId, String), nvs_syntax::ast::DocComment>,
    /// `rule:classes/revocable-objects`'s set of names that may hold a
    /// revocable object, written once at the end of the check.
    revocable: crate::revocable::RevocableTypes,
}

/// The per-span facts of an [`ExprTypeTable`] that most files leave empty.
#[derive(Clone, Debug, Default)]
struct RareFacts {
    /// Each `extend` block's target, keyed by the span of the block's name.
    extend_targets: FxHashMap<Span, QName>,
    /// Each stored property an `extend` block adds, keyed by the span of its
    /// name: what `nvs-ir` compiles its two accessors from.
    added_stored: FxHashMap<Span, AddedStored>,
    unresolved_calls: FxHashMap<Span, UnresolvedCall>,
    float_widened: FxHashSet<Span>,
    unproven_throws: FxHashSet<Span>,
    value_equalities: FxHashSet<Span>,
    secret_equalities: FxHashSet<Span>,
    /// Call arguments that are arrays holding no object. See
    /// [`Self::is_plain_array`].
    plain_arrays: FxHashSet<Span>,
    guarded_target_reads: FxHashSet<Span>,
    covariant_writes: FxHashSet<Span>,
    never_stmts: FxHashSet<Span>,
    foreach: FxHashMap<Span, ForeachDrive>,
    to_string: FxHashMap<Span, ResolvedCall>,
    /// Each `require` site's target, by the target's [`file_script_label`].
    require_targets: FxHashMap<Span, std::sync::Arc<str>>,
    written_paths: FxHashMap<Span, String>,
    written_zones: FxHashMap<Span, String>,
    this_methods: FxHashMap<Span, String>,
    prepared: FxHashMap<Span, Prepared>,
    plain_binds: FxHashSet<Span>,
    restricted_acts: FxHashMap<Span, std::sync::Arc<[u8]>>,
    formats: FxHashMap<Span, Vec<FormatPiece>>,
    callable_conformance: FxHashMap<Span, Vec<String>>,
    attribute_names: Vec<(Span, QName)>,
    attribute_shapes: FxHashMap<Span, TypeId>,
    reflected_values: FxHashMap<Span, ConstArg>,
    /// The name's span of each class constant whose resolved type contains a
    /// `secret` ([`ExprTypeTable::is_secret_constant`]).
    secret_constants: FxHashSet<Span>,
    object_shapes: FxHashMap<Span, TypeId>,
    keyed_literals: FxHashMap<Span, TypeId>,
    deprecation_checks: FxHashMap<Span, Vec<DeprecationCheck>>,
    deprecated_entries: FxHashMap<Span, DeprecationCheck>,
    capability_guards: FxHashMap<Span, CapabilityGuard>,
    promoted_pipelines: FxHashMap<Span, PromotedPipeline>,
    literal_types: FxHashMap<Span, TypeId>,
    bare_arguments: FxHashMap<(Span, usize), TypeId>,
}

/// A group of an [`ExprTypeTable`]'s fields that most files leave empty, boxed on its first
/// write. A read of a group that was never written reads one empty group every table shares.
///
/// An empty map is 32 bytes whether or not it is ever filled, so a table that kept all its
/// fields inline was about 2.3 KB before its first record. With the rare fields here, an
/// empty table is 344 bytes. A field most files write, such as a class's
/// constructor accesses, stays in the table itself. A write through [`DerefMut`](std::ops::DerefMut) makes the
/// box, so a merge or a move tests for it first ([`Rare::made_mut`], [`Rare::into_inner`]).
///
/// **Cost:** one allocation for a table that writes a field of the group, and one pointer
/// read per access.
#[derive(Clone, Debug, Default)]
struct Rare<T>(Option<Box<T>>);

/// The one empty group of each kind, which [`Rare`] reads when it has no box.
trait EmptyGroup: Default + 'static {
    fn empty() -> &'static Self;
}

impl EmptyGroup for RareRows {
    fn empty() -> &'static Self {
        static EMPTY: std::sync::LazyLock<RareRows> = std::sync::LazyLock::new(RareRows::default);
        &EMPTY
    }
}

impl EmptyGroup for RareFacts {
    fn empty() -> &'static Self {
        static EMPTY: std::sync::LazyLock<RareFacts> = std::sync::LazyLock::new(RareFacts::default);
        &EMPTY
    }
}

impl<T> Rare<T> {
    /// The group, where a write made it.
    fn made_mut(&mut self) -> Option<&mut T> {
        self.0.as_deref_mut()
    }

    /// The group's box, where a write made it.
    fn into_inner(self) -> Option<Box<T>> {
        self.0
    }
}

impl<T: EmptyGroup> std::ops::Deref for Rare<T> {
    type Target = T;

    fn deref(&self) -> &T {
        self.0.as_deref().unwrap_or_else(|| T::empty())
    }
}

impl<T: EmptyGroup> std::ops::DerefMut for Rare<T> {
    fn deref_mut(&mut self) -> &mut T {
        self.0.get_or_insert_with(Box::default)
    }
}

/// A group is written as an `Option`: a table that never made it writes one byte.
impl<T: crate::record::Codec> crate::record::Codec for Rare<T> {
    fn put(&self, w: &mut crate::record::Writer<'_>) {
        crate::record::Codec::put(&self.0, w);
    }

    fn take(r: &mut crate::record::Reader<'_>) -> Option<Self> {
        Some(Self(crate::record::Codec::take(r)?))
    }
}

// Each field in order, by an exhaustive destructuring, so a new field does not compile
// until it is written here too.
impl crate::record::Codec for RareRows {
    fn put(&self, w: &mut crate::record::Writer<'_>) {
        let Self {
            codecs,
            db_codecs,
            shape_codecs,
            tests,
            fixtures,
            properties,
            test_hooks,
            test_code,
            test_only_types,
            no_mutate,
            test_lineages,
            inline_snapshots,
            property_defaults,
            property_types,
            secret_returns,
            secret_params,
            property_keys,
            lateinit_properties,
            pipeline_armed,
            pipeline_guarded,
            static_properties,
            setting_names,
            delegations,
            routes,
            commands,
            callable_markers,
            create_sites,
            found_makers,
            shape_field_docs,
            revocable,
        } = self;
        crate::record::Codec::put(codecs, w);
        crate::record::Codec::put(db_codecs, w);
        crate::record::Codec::put(shape_codecs, w);
        crate::record::Codec::put(tests, w);
        crate::record::Codec::put(fixtures, w);
        crate::record::Codec::put(properties, w);
        crate::record::Codec::put(test_hooks, w);
        crate::record::Codec::put(test_code, w);
        crate::record::Codec::put(test_only_types, w);
        crate::record::Codec::put(no_mutate, w);
        crate::record::Codec::put(test_lineages, w);
        crate::record::Codec::put(inline_snapshots, w);
        crate::record::Codec::put(property_defaults, w);
        crate::record::Codec::put(property_types, w);
        crate::record::Codec::put(secret_returns, w);
        crate::record::Codec::put(secret_params, w);
        crate::record::Codec::put(property_keys, w);
        crate::record::Codec::put(lateinit_properties, w);
        crate::record::Codec::put(pipeline_armed, w);
        crate::record::Codec::put(pipeline_guarded, w);
        crate::record::Codec::put(static_properties, w);
        crate::record::Codec::put(setting_names, w);
        crate::record::Codec::put(delegations, w);
        crate::record::Codec::put(routes, w);
        crate::record::Codec::put(commands, w);
        crate::record::Codec::put(callable_markers, w);
        crate::record::Codec::put(create_sites, w);
        crate::record::Codec::put(found_makers, w);
        crate::record::Codec::put(shape_field_docs, w);
        crate::record::Codec::put(revocable, w);
    }

    fn take(r: &mut crate::record::Reader<'_>) -> Option<Self> {
        Some(Self {
            codecs: crate::record::Codec::take(r)?,
            db_codecs: crate::record::Codec::take(r)?,
            shape_codecs: crate::record::Codec::take(r)?,
            tests: crate::record::Codec::take(r)?,
            fixtures: crate::record::Codec::take(r)?,
            properties: crate::record::Codec::take(r)?,
            test_hooks: crate::record::Codec::take(r)?,
            test_code: crate::record::Codec::take(r)?,
            test_only_types: crate::record::Codec::take(r)?,
            no_mutate: crate::record::Codec::take(r)?,
            test_lineages: crate::record::Codec::take(r)?,
            inline_snapshots: crate::record::Codec::take(r)?,
            property_defaults: crate::record::Codec::take(r)?,
            property_types: crate::record::Codec::take(r)?,
            secret_returns: crate::record::Codec::take(r)?,
            secret_params: crate::record::Codec::take(r)?,
            property_keys: crate::record::Codec::take(r)?,
            lateinit_properties: crate::record::Codec::take(r)?,
            pipeline_armed: crate::record::Codec::take(r)?,
            pipeline_guarded: crate::record::Codec::take(r)?,
            static_properties: crate::record::Codec::take(r)?,
            setting_names: crate::record::Codec::take(r)?,
            delegations: crate::record::Codec::take(r)?,
            routes: crate::record::Codec::take(r)?,
            commands: crate::record::Codec::take(r)?,
            callable_markers: crate::record::Codec::take(r)?,
            create_sites: crate::record::Codec::take(r)?,
            found_makers: crate::record::Codec::take(r)?,
            shape_field_docs: crate::record::Codec::take(r)?,
            revocable: crate::record::Codec::take(r)?,
        })
    }
}

// Each field in order, by an exhaustive destructuring, so a new field does not compile
// until it is written here too.
impl crate::record::Codec for RareFacts {
    fn put(&self, w: &mut crate::record::Writer<'_>) {
        let Self {
            extend_targets,
            added_stored,
            unresolved_calls,
            float_widened,
            unproven_throws,
            value_equalities,
            secret_equalities,
            plain_arrays,
            guarded_target_reads,
            covariant_writes,
            never_stmts,
            foreach,
            to_string,
            require_targets,
            written_paths,
            written_zones,
            this_methods,
            prepared,
            plain_binds,
            restricted_acts,
            formats,
            callable_conformance,
            attribute_names,
            attribute_shapes,
            reflected_values,
            secret_constants,
            object_shapes,
            keyed_literals,
            deprecation_checks,
            deprecated_entries,
            capability_guards,
            promoted_pipelines,
            literal_types,
            bare_arguments,
        } = self;
        crate::record::Codec::put(extend_targets, w);
        crate::record::Codec::put(added_stored, w);
        crate::record::Codec::put(unresolved_calls, w);
        crate::record::Codec::put(float_widened, w);
        crate::record::Codec::put(unproven_throws, w);
        crate::record::Codec::put(value_equalities, w);
        crate::record::Codec::put(secret_equalities, w);
        crate::record::Codec::put(plain_arrays, w);
        crate::record::Codec::put(guarded_target_reads, w);
        crate::record::Codec::put(covariant_writes, w);
        crate::record::Codec::put(never_stmts, w);
        crate::record::Codec::put(foreach, w);
        crate::record::Codec::put(to_string, w);
        crate::record::Codec::put(require_targets, w);
        crate::record::Codec::put(written_paths, w);
        crate::record::Codec::put(written_zones, w);
        crate::record::Codec::put(this_methods, w);
        crate::record::Codec::put(prepared, w);
        crate::record::Codec::put(plain_binds, w);
        crate::record::Codec::put(restricted_acts, w);
        crate::record::Codec::put(formats, w);
        crate::record::Codec::put(callable_conformance, w);
        crate::record::Codec::put(attribute_names, w);
        crate::record::Codec::put(attribute_shapes, w);
        crate::record::Codec::put(reflected_values, w);
        crate::record::Codec::put(secret_constants, w);
        crate::record::Codec::put(object_shapes, w);
        crate::record::Codec::put(keyed_literals, w);
        crate::record::Codec::put(deprecation_checks, w);
        crate::record::Codec::put(deprecated_entries, w);
        crate::record::Codec::put(capability_guards, w);
        crate::record::Codec::put(promoted_pipelines, w);
        crate::record::Codec::put(literal_types, w);
        crate::record::Codec::put(bare_arguments, w);
    }

    fn take(r: &mut crate::record::Reader<'_>) -> Option<Self> {
        Some(Self {
            extend_targets: crate::record::Codec::take(r)?,
            added_stored: crate::record::Codec::take(r)?,
            unresolved_calls: crate::record::Codec::take(r)?,
            float_widened: crate::record::Codec::take(r)?,
            unproven_throws: crate::record::Codec::take(r)?,
            value_equalities: crate::record::Codec::take(r)?,
            secret_equalities: crate::record::Codec::take(r)?,
            plain_arrays: crate::record::Codec::take(r)?,
            guarded_target_reads: crate::record::Codec::take(r)?,
            covariant_writes: crate::record::Codec::take(r)?,
            never_stmts: crate::record::Codec::take(r)?,
            foreach: crate::record::Codec::take(r)?,
            to_string: crate::record::Codec::take(r)?,
            require_targets: crate::record::Codec::take(r)?,
            written_paths: crate::record::Codec::take(r)?,
            written_zones: crate::record::Codec::take(r)?,
            this_methods: crate::record::Codec::take(r)?,
            prepared: crate::record::Codec::take(r)?,
            plain_binds: crate::record::Codec::take(r)?,
            restricted_acts: crate::record::Codec::take(r)?,
            formats: crate::record::Codec::take(r)?,
            callable_conformance: crate::record::Codec::take(r)?,
            attribute_names: crate::record::Codec::take(r)?,
            attribute_shapes: crate::record::Codec::take(r)?,
            reflected_values: crate::record::Codec::take(r)?,
            secret_constants: crate::record::Codec::take(r)?,
            object_shapes: crate::record::Codec::take(r)?,
            keyed_literals: crate::record::Codec::take(r)?,
            deprecation_checks: crate::record::Codec::take(r)?,
            deprecated_entries: crate::record::Codec::take(r)?,
            capability_guards: crate::record::Codec::take(r)?,
            promoted_pipelines: crate::record::Codec::take(r)?,
            literal_types: crate::record::Codec::take(r)?,
            bare_arguments: crate::record::Codec::take(r)?,
        })
    }
}

/// The guard and the observers a promoted constructor parameter's store runs,
/// recorded at the parameter's name for a class that implements
/// `PropertyGuard`, `PropertyObserver` or `PropertyChangeObserver`.
///
/// The store has no written `$this->x = $x;` to record an
/// [`ExprInfo::Property`] at, so the parameter's name carries what that
/// access would have carried (`rule:classes/property-guard-runs-before-the-write`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PromotedPipeline {
    /// `rule:classes/property-observer-pipeline`'s second step — see [`ObserverCalls`].
    pub observer: Option<Box<ObserverCalls>>,
    /// The call after the store, which is the slot's first and so always a
    /// change — see [`ChangeCall`].
    pub change: Option<Box<ChangeCall>>,
    /// The check before the store — see [`GuardCalls`].
    pub guard: Option<Box<GuardCalls>>,
}

/// What one runtime check of `rule:errors/a-use-of-deprecated-code-may-log-or-throw`
/// says: the text a `Core\DeprecatedError` carries, and where the use is
/// written for the log record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeprecationCheck {
    /// `W1003`'s message for this use.
    pub message: String,
    /// `file:line` of the use, or empty for a method's entry check, which no
    /// one use names.
    pub at: String,
}

/// One local variable, as the body that declared it left it.
///
/// A local's type is the one thing this crate resolves that it used to keep
/// nowhere a later pass could read: [`crate::locals::LocalScope`] is built per
/// body and dropped with it, and a *read* of a plain variable records no entry
/// of its own. `nvs_lsp::completion` is what needs it — the receiver of
/// `$u->` is a plain read, so without this there is nothing to resolve the
/// members off.
///
/// The alternative was an entry per variable read, which is the same fact
/// keyed the other way and costs a table row at every *occurrence* rather than
/// at every *declaration*; this crate's priority ordering spends
/// simplicity to protect compile latency, not the reverse. Nothing is copied
/// to build one: a scope is moved out of the frame that is being dropped
/// anyway, so what a compile pays is the memory held to the end of the check
/// run instead of to the end of the body — freed with the rest of this table,
/// and attributable to the compile that allocated it.
#[derive(Clone, Debug)]
pub struct LocalBinding {
    /// The name, `$`-sigil not included — [`crate::locals::LocalScope`] keys
    /// it that way and `ExprInfo::Property`'s `name` does too. It is the scope's own shared
    /// string, so recording a body's locals copies no name.
    pub name: Arc<str>,
    /// The type it was declared at, never a narrowing: a narrowing is a fact
    /// about one path and this is the binding.
    pub ty: TypeId,
    /// Where the declaration was written.
    pub declared: Span,
}

/// One synthesized `implements I by $field;` forward —
/// `rule:classes/delegation-by-property`'s "the compiler synthesizes, for every method the interface requires, a
/// one-line forward", resolved here and emitted in `nvs_ir::lower`.
///
/// It is resolved in this crate for the reason every other entry in this table
/// is: which members an interface requires, and which of them the class
/// already answers with a body, are questions about the signature table and
/// the class graph, neither of which `nvs-ir` holds. What rides across is the
/// finished decision — one record per method that needs a forward — so the
/// lowering is a shape with no resolution left in it.
///
/// It is a **method**, not a rewrite at the call site: a receiver typed as the
/// interface (`Timestamped $t = $post;`) dispatches on the runtime class, so
/// the forward has to be a real row in that class's method table or the
/// polymorphism delegation exists for does not work.
#[derive(Clone, Debug)]
pub struct Delegation {
    /// The delegating class's label, rendered as
    /// [`ExprTypeTable::method_label`]'s class half is.
    pub class: String,
    /// The forwarded method's own name.
    pub method: String,
    /// The property the forward reads its receiver out of, `$`-sigil not
    /// included — `by $field`'s own name.
    pub field: String,
    /// The forwarded method's parameter types, positionally. The forward
    /// declares exactly these and passes them straight on, so a call site's
    /// own defaults have already been filled by the time one arrives.
    pub params: Vec<TypeId>,
    /// Whether each of [`Self::params`] is declared `covariant`, or empty where
    /// none is. A call through a parent interface passes such a parameter a
    /// value of the wider type, so the forward reads it with its tag and
    /// leaves the test to the method it calls
    /// (`rule:classes/a-covariant-type-is-checked-where-a-value-enters`).
    pub covariant: Vec<bool>,
    /// The forwarded method's declared return type.
    pub return_ty: TypeId,
    /// Whether the method's return type contains a `secret` once the
    /// arguments of the class's `implements` clause are in it.
    /// [`Self::return_ty`] keeps the interface's type variables, so it does
    /// not say so for an `Iterator<secret string>`. `nvs_ir::lower` puts such
    /// a method on the class's list of methods that return a secret
    /// (`rule:security/secret-sinks-refuse`).
    pub returns_secret: bool,
    /// The `Class::method() at <file>:<line>` backtrace label the forward's
    /// error edge propagates under, rendered here because this is where the
    /// `by $field` clause's span can still be resolved to a line.
    pub frame: String,
    /// The `by $field` clause's own span — the nearest thing a synthesized
    /// forward has to a written position, and all it needs one for is the
    /// conditional edges of the `rule:classes/an-unwritten-property-read-throws` guard
    /// (`nvs_ir::lower::call::delegation_forward`).
    pub span: Span,
}

impl ExprTypeTable {
    /// An empty table — what a fresh [`crate::check::check_program`] run
    /// starts from.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// An empty table for one file's walk, which records provenance where
    /// this one does. [`crate::check::check_program_partial`] checks each file
    /// into one of these and folds it into the program's table with
    /// [`Self::absorb`], in file order. The part inherits the editor's switch
    /// and never turns it on itself.
    pub(crate) fn part(&self) -> Self {
        let mut part = Self::new();
        if let Some(spare) = PART_SPARE.take() {
            let PartSpare {
                entries,
                by_span,
                methods,
                types,
                locals,
                proven_callbacks,
            } = spare;
            part.entries = entries;
            part.by_span = by_span;
            part.methods = methods;
            part.types = types;
            part.locals = locals;
            part.proven_callbacks = proven_callbacks;
        }
        part.provenance = self.provenance.as_ref().map(|_| Box::default());
        part
    }

    /// Frees the spare room the entry and span lists grew while every file's
    /// part was absorbed. The check calls it once its walk has recorded its last
    /// entry, so the doubling room is not live for the rest of the compile.
    /// Shrinking a list frees its tail and copies no entry on the platform
    /// heaps Novis runs on.
    pub(crate) fn trim(&mut self) {
        self.entries.shrink_to_fit();
    }

    /// Moves every record of `part` into this table, after this table's own.
    ///
    /// An entry keeps its place in file order: its [`ExprId`] is moved past
    /// every entry this table already has. A map keyed by a span takes the
    /// part's records as they are, since no two files share a span. A map
    /// keyed by a class label takes the part's record over its own, which is
    /// what one walk over both files did: the later file's write won.
    ///
    /// Every field is named, so a field added to the table does not compile
    /// until it is folded here too.
    pub(crate) fn absorb(&mut self, mut part: Self) {
        let facts = part.take_facts_out();
        self.absorb_rows(part);
        self.absorb_facts(facts);
    }

    /// Folds the program rows of `part` into this table, as [`Self::absorb`] does. A rows-only
    /// table is what a stored record gives before its facts are decoded.
    pub(crate) fn absorb_rows(&mut self, part: Self) {
        let Self {
            entries: _,
            by_span: _,
            methods: _,
            types: _,
            run_time_classes,
            locals: _,
            tested,
            concealed,
            provenance: _,
            ctor_accesses,
            callable_values,
            proven_callbacks: _,
            rare_rows,
            rare_facts: _,
            shared: _,
        } = part;
        self.run_time_classes |= run_time_classes;
        self.tested.extend(tested);
        self.concealed.extend(concealed);
        self.ctor_accesses.extend(ctor_accesses);
        self.callable_values.extend(callable_values);
        let Some(mut theirs) = rare_rows.into_inner() else {
            return;
        };
        // The set of revocable names is the program's, written once at the end of the check.
        theirs.revocable = crate::revocable::RevocableTypes::default();
        // A table with no rare rows of its own takes the part's whole, which is what
        // extending each empty field gives.
        let Some(own) = self.rare_rows.made_mut() else {
            self.rare_rows = Rare(Some(theirs));
            return;
        };
        let RareRows {
            codecs,
            db_codecs,
            shape_codecs,
            tests,
            fixtures,
            properties,
            test_hooks,
            test_code,
            test_only_types,
            no_mutate,
            test_lineages,
            inline_snapshots,
            property_defaults,
            property_types,
            secret_returns,
            secret_params,
            property_keys,
            lateinit_properties,
            pipeline_armed,
            pipeline_guarded,
            static_properties,
            setting_names,
            delegations,
            routes,
            commands,
            callable_markers,
            create_sites,
            found_makers,
            shape_field_docs,
            revocable: _,
        } = *theirs;
        own.codecs.extend(codecs);
        own.db_codecs.extend(db_codecs);
        own.shape_codecs.extend(shape_codecs);
        own.tests.extend(tests);
        own.fixtures.extend(fixtures);
        own.properties.extend(properties);
        own.test_hooks.extend(test_hooks);
        own.test_code.extend(test_code);
        own.test_only_types.extend(test_only_types);
        own.no_mutate.extend(no_mutate);
        own.test_lineages.extend(test_lineages);
        own.inline_snapshots.extend(inline_snapshots);
        own.property_defaults.extend(property_defaults);
        own.property_types.extend(property_types);
        own.secret_returns.extend(secret_returns);
        own.secret_params.extend(secret_params);
        own.property_keys.extend(property_keys);
        own.lateinit_properties.extend(lateinit_properties);
        own.pipeline_armed.extend(pipeline_armed);
        own.pipeline_guarded.extend(pipeline_guarded);
        own.static_properties.extend(static_properties);
        own.setting_names.absorb(setting_names);
        own.delegations.extend(delegations);
        own.routes.absorb(routes);
        own.commands.absorb(commands);
        own.callable_markers.extend(callable_markers);
        own.create_sites.extend(create_sites);
        own.found_makers.extend(found_makers);
        for (key, doc) in shape_field_docs {
            own.shape_field_docs.entry(key).or_insert(doc);
        }
    }

    /// Folds the per-span facts of `part` into this table, as [`Self::absorb`] does. An entry's
    /// [`ExprId`] is moved past every entry this table already has.
    pub(crate) fn absorb_facts(&mut self, part: Self) {
        let Self {
            entries,
            by_span,
            methods,
            types,
            run_time_classes: _,
            locals,
            tested: _,
            concealed: _,
            provenance,
            ctor_accesses: _,
            callable_values: _,
            proven_callbacks,
            rare_rows: _,
            rare_facts,
            shared,
        } = part;

        if let Some(shared) = shared {
            for (file, facts) in shared.parts {
                self.push_shared(file, facts);
            }
        }
        let (mut entries, mut by_span, mut methods, mut types) = (entries, by_span, methods, types);
        let offset = u32::try_from(self.entries.len())
            .expect("far fewer than u32::MAX expressions are ever checked in one compilation");
        self.entries.append(&mut entries);
        self.by_span.extend(
            by_span
                .drain()
                .map(|(span, id)| (span, ExprId(id.0 + offset))),
        );
        self.methods.extend(methods.drain());
        self.types.extend(types.drain());
        let (mut locals, mut proven_callbacks) = (locals, proven_callbacks);
        self.locals.append(&mut locals);
        self.proven_callbacks.extend(proven_callbacks.drain());
        PartSpare {
            entries,
            by_span,
            methods,
            types,
            locals,
            proven_callbacks,
        }
        .give_back();
        if let (Some(own), Some(part)) = (self.provenance.as_mut(), provenance) {
            own.absorb(*part);
        }
        let Some(theirs) = rare_facts.into_inner() else {
            return;
        };
        // A table with no rare facts of its own takes the part's whole, which is what
        // extending each empty field gives.
        let Some(own) = self.rare_facts.made_mut() else {
            self.rare_facts = Rare(Some(theirs));
            return;
        };
        let RareFacts {
            extend_targets,
            added_stored,
            unresolved_calls,
            float_widened,
            unproven_throws,
            value_equalities,
            secret_equalities,
            plain_arrays,
            guarded_target_reads,
            covariant_writes,
            never_stmts,
            foreach,
            to_string,
            require_targets,
            written_paths,
            written_zones,
            this_methods,
            prepared,
            plain_binds,
            restricted_acts,
            formats,
            callable_conformance,
            attribute_names,
            attribute_shapes,
            reflected_values,
            secret_constants,
            object_shapes,
            keyed_literals,
            deprecation_checks,
            deprecated_entries,
            capability_guards,
            promoted_pipelines,
            literal_types,
            bare_arguments,
        } = *theirs;
        own.extend_targets.extend(extend_targets);
        own.added_stored.extend(added_stored);
        own.unresolved_calls.extend(unresolved_calls);
        own.float_widened.extend(float_widened);
        own.unproven_throws.extend(unproven_throws);
        own.value_equalities.extend(value_equalities);
        own.secret_equalities.extend(secret_equalities);
        own.plain_arrays.extend(plain_arrays);
        own.guarded_target_reads.extend(guarded_target_reads);
        own.covariant_writes.extend(covariant_writes);
        own.never_stmts.extend(never_stmts);
        own.foreach.extend(foreach);
        own.to_string.extend(to_string);
        own.require_targets.extend(require_targets);
        own.written_paths.extend(written_paths);
        own.written_zones.extend(written_zones);
        own.this_methods.extend(this_methods);
        own.prepared.extend(prepared);
        own.plain_binds.extend(plain_binds);
        own.restricted_acts.extend(restricted_acts);
        own.formats.extend(formats);
        own.callable_conformance.extend(callable_conformance);
        own.attribute_names.extend(attribute_names);
        own.attribute_shapes.extend(attribute_shapes);
        own.reflected_values.extend(reflected_values);
        own.secret_constants.extend(secret_constants);
        own.object_shapes.extend(object_shapes);
        own.keyed_literals.extend(keyed_literals);
        own.deprecation_checks.extend(deprecation_checks);
        own.deprecated_entries.extend(deprecated_entries);
        own.capability_guards.extend(capability_guards);
        own.promoted_pipelines.extend(promoted_pipelines);
        own.literal_types.extend(literal_types);
        own.bare_arguments.extend(bare_arguments);
    }

    /// Whether this table holds a per-span fact of its own, outside its shared parts.
    pub(crate) fn has_own_facts(&self) -> bool {
        !(self.entries.is_empty()
            && self.by_span.is_empty()
            && self.methods.is_empty()
            && self.types.is_empty()
            && self.locals.is_empty()
            && self.proven_callbacks.is_empty()
            && self.rare_facts.0.is_none())
    }

    /// Moves this table's own per-span facts into one part shared by `Arc`, kept under `file`,
    /// so a copy of the table copies one pointer for them ([`SharedFacts`]). Provenance stays
    /// in the table. A table with no fact of its own is left as it is.
    pub(crate) fn share_facts(&mut self, file: nvs_diagnostics::SourceId) {
        if !self.has_own_facts() {
            return;
        }
        let shared = self.shared.take();
        let mut facts = self.take_facts_out();
        self.shared = shared;
        self.provenance = facts.provenance.take();
        self.push_shared(file, Arc::new(facts));
    }

    /// Adds `facts` as the shared part of `file`. Where the table has one already, the two
    /// are folded into a new part, and the later one's facts win.
    fn push_shared(&mut self, file: nvs_diagnostics::SourceId, facts: Arc<Self>) {
        let shared = self.shared.get_or_insert_with(Box::default);
        if let Some(&at) = shared.by_file.get(&file) {
            let mut folded = (*shared.parts[at].1).clone();
            folded.fold_facts(Arc::unwrap_or_clone(facts));
            shared.parts[at].1 = Arc::new(folded);
            return;
        }
        shared.by_file.insert(file, shared.parts.len());
        shared.parts.push((file, facts));
    }

    /// A copy of this table with every shared part folded into its own facts, for a reader
    /// that needs them as one table: a record's writer and the canonical text.
    fn unshared(&self) -> Self {
        let mut merged = self.clone();
        if let Some(shared) = merged.shared.take() {
            for (_, part) in &shared.parts {
                merged.fold_facts((**part).clone());
            }
        }
        merged
    }

    /// The shared part of `file`, if the table has one.
    fn shared_part(&self, file: nvs_diagnostics::SourceId) -> Option<&Self> {
        let shared = self.shared.as_deref()?;
        shared.by_file.get(&file).map(|&at| &*shared.parts[at].1)
    }

    /// What `read` finds in this table's own facts, or else in the shared part of `span`'s
    /// file.
    fn read<'a, T>(&'a self, span: Span, read: impl Fn(&'a Self) -> Option<T>) -> Option<T> {
        read(self).or_else(|| self.shared_part(span.file).and_then(read))
    }

    /// Whether `test` holds of this table's own facts or of the shared part of `span`'s file.
    fn holds(&self, span: Span, test: impl Fn(&Self) -> bool) -> bool {
        test(self) || self.shared_part(span.file).is_some_and(test)
    }

    /// This table, then each shared part in the order the check folded them: every table a
    /// reader that walks every fact reads.
    fn parts(&self) -> impl Iterator<Item = &Self> {
        std::iter::once(self).chain(
            self.shared
                .iter()
                .flat_map(|shared| shared.parts.iter().map(|(_, part)| &**part)),
        )
    }

    /// Moves the per-span facts out of this table into a new one, shared parts included, and
    /// leaves the rows.
    pub(crate) fn take_facts_out(&mut self) -> Self {
        let mut facts = Self::default();
        let Self {
            entries,
            by_span,
            methods,
            types,
            run_time_classes: _,
            locals,
            tested: _,
            concealed: _,
            provenance,
            ctor_accesses: _,
            callable_values: _,
            proven_callbacks,
            rare_rows: _,
            rare_facts,
            shared,
        } = self;
        facts.shared = shared.take();
        facts.entries = std::mem::take(entries);
        facts.by_span = std::mem::take(by_span);
        facts.methods = std::mem::take(methods);
        facts.types = std::mem::take(types);
        facts.locals = std::mem::take(locals);
        facts.proven_callbacks = std::mem::take(proven_callbacks);
        facts.provenance = std::mem::take(provenance);
        facts.rare_facts = std::mem::take(rare_facts);
        facts
    }

    /// The per-span facts the third part of [`crate::FileOutput::encode_parts`] wrote, as a
    /// table with no program rows. `None` where the part does not decode whole.
    pub fn decode_facts(
        facts: &[u8],
        interner: &mut crate::TypeInterner,
        files: &[nvs_diagnostics::SourceId],
    ) -> Option<Self> {
        if interner.is_empty() {
            interner.layer_over(&crate::core_lib::base().interner);
        }
        let mut table = Self::new();
        crate::record::decode_with(facts, interner, files, |r| table.take_facts(r))?;
        table.ids_in_range().then_some(table)
    }

    /// Folds the per-span facts of `part` into this table, after every entry it has. A
    /// table whose rows were folded without their facts takes them here.
    ///
    /// An entry the check recorded over one of the part's spans after the walk, such as a
    /// route link over its call, keeps that span. It was recorded later than the part's own
    /// entry there, and the most recent recording wins the lookup ([`Self::record`]).
    pub fn fold_facts(&mut self, part: Self) {
        let later: Vec<(Span, ExprId)> = part
            .by_span
            .keys()
            .filter_map(|span| self.by_span.get(span).map(|id| (*span, *id)))
            .collect();
        self.absorb_facts(part);
        self.by_span.extend(later);
    }

    /// Whether every expression id the table holds names one of its entries,
    /// and each entry has its span. A decoded table that fails it is a miss
    /// (`crate::record`).
    pub(crate) fn ids_in_range(&self) -> bool {
        self.by_span
            .values()
            .all(|id| (id.0 as usize) < self.entries.len())
    }

    /// Every record of this table as text, in an order that does not depend
    /// on the order the records were made in.
    ///
    /// Two tables with the same records give the same text. A test compares
    /// a partial check with a whole one this way. Each map is listed sorted,
    /// and an entry is listed under its span, so an [`ExprId`] is not part
    /// of the text.
    #[must_use]
    pub fn canonical_text(&self) -> String {
        if self.shared.is_some() {
            return self.unshared().canonical_text();
        }
        fn sorted<T: std::fmt::Debug>(items: impl IntoIterator<Item = T>) -> Vec<String> {
            let mut lines: Vec<String> =
                items.into_iter().map(|item| format!("{item:?}")).collect();
            lines.sort();
            lines
        }
        let entries = sorted(
            self.by_span
                .iter()
                .map(|(span, id)| (span, &self.entries[id.0 as usize].1)),
        );
        let mut text = String::new();
        let mut section = |name: &str, lines: Vec<String>| {
            text.push_str(name);
            text.push('\n');
            for line in lines {
                text.push_str("  ");
                text.push_str(&line);
                text.push('\n');
            }
        };
        section("entries", entries);
        section("methods", sorted(&self.methods));
        section(
            "unresolved_calls",
            sorted(&self.rare_facts.unresolved_calls),
        );
        section("types", sorted(&self.types));
        section("float_widened", sorted(&self.rare_facts.float_widened));
        section("unproven_throws", sorted(&self.rare_facts.unproven_throws));
        section("proven_callbacks", sorted(&self.proven_callbacks));
        section(
            "value_equalities",
            sorted(&self.rare_facts.value_equalities),
        );
        section(
            "secret_equalities",
            sorted(&self.rare_facts.secret_equalities),
        );
        section("plain_arrays", sorted(&self.rare_facts.plain_arrays));
        if self.run_time_classes {
            section("run_time_classes", vec!["true".to_owned()]);
        }
        section(
            "guarded_target_reads",
            sorted(&self.rare_facts.guarded_target_reads),
        );
        section(
            "covariant_writes",
            sorted(&self.rare_facts.covariant_writes),
        );
        section("never_stmts", sorted(&self.rare_facts.never_stmts));
        section("foreach", sorted(&self.rare_facts.foreach));
        section("codecs", sorted(&self.rare_rows.codecs));
        section("db_codecs", sorted(&self.rare_rows.db_codecs));
        section("shape_codecs", sorted(&self.rare_rows.shape_codecs));
        section("tests", sorted(&self.rare_rows.tests));
        section("fixtures", sorted(&self.rare_rows.fixtures));
        section("properties", sorted(&self.rare_rows.properties));
        section("test_hooks", sorted(&self.rare_rows.test_hooks));
        section("test_code", sorted(&self.rare_rows.test_code));
        section("test_only_types", sorted(&self.rare_rows.test_only_types));
        section("no_mutate", sorted(&self.rare_rows.no_mutate));
        section("test_lineages", sorted(&self.rare_rows.test_lineages));
        section("inline_snapshots", sorted(&self.rare_rows.inline_snapshots));
        section(
            "property_defaults",
            sorted(&self.rare_rows.property_defaults),
        );
        section("property_types", sorted(&self.rare_rows.property_types));
        section("property_keys", sorted(&self.rare_rows.property_keys));
        section(
            "lateinit_properties",
            sorted(&self.rare_rows.lateinit_properties),
        );
        section("pipeline_armed", sorted(&self.rare_rows.pipeline_armed));
        section("pipeline_guarded", sorted(&self.rare_rows.pipeline_guarded));
        section("ctor_accesses", sorted(&self.ctor_accesses));
        section(
            "static_properties",
            sorted(&self.rare_rows.static_properties),
        );
        section("to_string", sorted(&self.rare_facts.to_string));
        section("require_targets", sorted(&self.rare_facts.require_targets));
        section("written_paths", sorted(&self.rare_facts.written_paths));
        section("written_zones", sorted(&self.rare_facts.written_zones));
        section("this_methods", sorted(&self.rare_facts.this_methods));
        section(
            "setting_names",
            vec![format!("{:?}", self.rare_rows.setting_names)],
        );
        section("prepared", sorted(&self.rare_facts.prepared));
        section("plain_binds", sorted(&self.rare_facts.plain_binds));
        section("restricted_acts", sorted(&self.rare_facts.restricted_acts));
        section("formats", sorted(&self.rare_facts.formats));
        section("delegations", sorted(&self.rare_rows.delegations));
        section("locals", sorted(&self.locals));
        section("routes", vec![format!("{:?}", self.rare_rows.routes)]);
        section("commands", vec![format!("{:?}", self.rare_rows.commands)]);
        section("callable_values", sorted(&self.callable_values));
        section("callable_markers", sorted(&self.rare_rows.callable_markers));
        section("create_sites", sorted(&self.rare_rows.create_sites));
        section("found_makers", sorted(&self.rare_rows.found_makers));
        section(
            "callable_conformance",
            sorted(&self.rare_facts.callable_conformance),
        );
        section("attribute_names", sorted(&self.rare_facts.attribute_names));
        section(
            "attribute_shapes",
            sorted(&self.rare_facts.attribute_shapes),
        );
        section(
            "reflected_values",
            sorted(&self.rare_facts.reflected_values),
        );
        section(
            "secret_constants",
            sorted(&self.rare_facts.secret_constants),
        );
        section("object_shapes", sorted(&self.rare_facts.object_shapes));
        section("keyed_literals", sorted(&self.rare_facts.keyed_literals));
        section("shape_field_docs", sorted(&self.rare_rows.shape_field_docs));
        section(
            "deprecation_checks",
            sorted(&self.rare_facts.deprecation_checks),
        );
        section(
            "deprecated_entries",
            sorted(&self.rare_facts.deprecated_entries),
        );
        section(
            "capability_guards",
            sorted(&self.rare_facts.capability_guards),
        );
        section(
            "promoted_pipelines",
            sorted(&self.rare_facts.promoted_pipelines),
        );
        section("literal_types", sorted(&self.rare_facts.literal_types));
        section("bare_arguments", sorted(&self.rare_facts.bare_arguments));
        section("revocable", sorted(self.rare_rows.revocable.names()));
        section(
            "provenance",
            vec![format!("{:?}", self.provenance.is_some())],
        );
        text
    }

    /// Makes the checker record where each `tainted` or `secret` value came
    /// from inside its method ([`crate::provenance`]). The editor calls this
    /// before the check, and nothing else does.
    pub fn record_provenance(&mut self) {
        self.provenance.get_or_insert_with(Box::default);
    }

    /// Whether [`Self::record_provenance`] was called on this table.
    #[must_use]
    pub fn records_provenance(&self) -> bool {
        self.provenance.is_some()
    }

    /// The path the checker recorded for the value at `span`, or `None`
    /// where it recorded none or the table records no provenance.
    #[must_use]
    pub fn taint_path(&self, span: Span) -> Option<&[crate::provenance::TaintStep]> {
        self.provenance.as_ref()?.path(span)
    }

    /// Every recorded path with the span of its value, empty where the table
    /// records no provenance.
    pub fn taint_paths(&self) -> impl Iterator<Item = (Span, &[crate::provenance::TaintStep])> {
        self.provenance.iter().flat_map(|prov| prov.paths())
    }

    pub(crate) fn provenance_mut(&mut self) -> Option<&mut crate::provenance::Provenance> {
        self.provenance.as_deref_mut()
    }

    /// How many expressions the checker typed — one per [`Self::record`],
    /// which is what `nvs check --count` reports as `exprs`.
    #[must_use]
    pub fn len(&self) -> usize {
        self.parts().map(|part| part.entries.len()).sum()
    }

    /// Whether the checker typed no expression at all.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.parts().all(|part| part.entries.is_empty())
    }

    /// Records `info` for the expression at `span`, returning its freshly
    /// assigned [`ExprId`]. [`crate::expr`] calls this at the same point it
    /// already resolved `info` for its own type-checking purposes — see the
    /// module docs for why nothing outside this crate ever constructs an
    /// entry directly. [`crate::locals`] has the one other call site, for
    /// the one thing that resolves an element type at a span holding no
    /// expression: a destructuring leaf, which gets the same
    /// [`ExprInfo::Index`] entry the subscript it is spelled out of would
    /// (see `walk_destructure_target`).
    ///
    /// If `span` was already recorded (not expected in the current single
    /// left-to-right walk, but not a correctness hazard either way), the new
    /// entry simply gets its own id and `by_span` is repointed at it — the
    /// most recent recording for a given span always wins the lookup.
    pub(crate) fn record(&mut self, span: Span, info: ExprInfo) -> ExprId {
        let id = ExprId(
            u32::try_from(self.entries.len())
                .expect("far fewer than u32::MAX expressions are ever checked in one compilation"),
        );
        if let ExprInfo::Call(call) | ExprInfo::CallableRef(call) = &info
            && call.class.as_str() == r"Core\Test"
            && matches!(&*call.method, "double" | "partial")
        {
            self.run_time_classes = true;
        }
        if let ExprInfo::TypeTest { tested } | ExprInfo::ShapeConversion { shape: tested } = &info {
            self.tested.push(*tested);
        }
        self.entries.push((span, info));
        self.by_span.insert(span, id);
        id
    }

    /// Whether the program calls `Core\Test::double` or `Core\Test::partial`.
    /// Each makes a class while the program runs, which implements the
    /// interface or overrides the methods it is given. No class graph lists
    /// it, so `nvs-ir` calls no instance method directly in such a program
    /// (`ResolvedCall::direct` and `ResolvedCall::reads_property` are read
    /// only when this is `false`). Only a test makes a double, so the
    /// program that loses the direct calls is a test run.
    #[must_use]
    pub fn makes_classes_at_run_time(&self) -> bool {
        self.run_time_classes
    }

    /// The [`ExprInfo`] recorded for the expression at `span`, if any — `None`
    /// both for a span nothing was ever recorded for and for one belonging to
    /// an expression shape this table doesn't cover yet (see [`ExprInfo`]'s
    /// own known-gaps note).
    #[must_use]
    pub fn lookup(&self, span: Span) -> Option<&ExprInfo> {
        self.read(span, |table| {
            table
                .by_span
                .get(&span)
                .map(|id| &table.entries[id.0 as usize].1)
        })
    }

    /// The [`ExprInfo::HookedProperty`] recorded for the property access at
    /// `span`, or the first one among the arms of an
    /// [`ExprInfo::UnionMember`] there. A place that has no address through a
    /// hooked property (an `inout` argument, an element write's root) has none
    /// through a union where one class hooks it either.
    pub fn hooked_property(&self, span: Span) -> Option<&ExprInfo> {
        match self.lookup(span)? {
            hooked @ ExprInfo::HookedProperty { .. } => Some(hooked),
            ExprInfo::UnionMember { arms } => arms
                .iter()
                .map(|(_, arm)| arm)
                .find(|arm| matches!(arm, ExprInfo::HookedProperty { .. })),
            _ => None,
        }
    }

    /// Whether a write of the property access at `span` runs a step of
    /// `rule:classes/property-observer-pipeline`: its class implements
    /// `PropertyGuard`, `PropertyObserver` or `PropertyChangeObserver`, or one
    /// class of an [`ExprInfo::UnionMember`] there does.
    pub(crate) fn property_write_runs_code(&self, span: Span) -> bool {
        let runs = |record: &ExprInfo| {
            matches!(
                record,
                ExprInfo::Property { observer, change, guard, .. }
                    if observer.is_some() || change.is_some() || guard.is_some()
            )
        };
        match self.lookup(span) {
            Some(ExprInfo::UnionMember { arms }) => arms.iter().any(|(_, arm)| runs(arm)),
            Some(record) => runs(record),
            None => false,
        }
    }

    /// Every entry recorded after the table held `mark` of them, in the order
    /// they were recorded — what one expression's check resolved, for a
    /// caller that took [`Self::len`] before it
    /// (`crate::deprecated`'s template check).
    pub(crate) fn since(&self, mark: usize) -> impl Iterator<Item = &ExprInfo> {
        self.since_at(mark).map(|(_, info)| info)
    }

    /// [`Self::since`], with the span each entry was recorded at — what one
    /// body's check resolved, for `crate::deprecated`'s use warning.
    pub(crate) fn since_at(&self, mark: usize) -> impl Iterator<Item = (Span, &ExprInfo)> {
        let entries: &[(Span, ExprInfo)] = self.entries.get(mark..).unwrap_or_default();
        entries.iter().map(|(span, info)| (*span, info))
    }

    /// Records what the name of one `#[Name(...)]` resolved to, at the span
    /// the name was written.
    ///
    /// A name is no expression, so it has no entry of its own; this is the
    /// one record an editor reads an attribute's target off, and
    /// [`crate::attributes`] writes it at the one place the name is resolved.
    pub(crate) fn record_attribute_name(&mut self, span: Span, name: QName) {
        self.rare_facts.attribute_names.push((span, name));
    }

    /// Records the shape a named attribute's alias resolved to, at the span of
    /// the whole attribute, which is the span of its `Attribute` node in the
    /// syntax index. An editor reads the field names and each field's type off
    /// it while the payload is still being written.
    pub(crate) fn record_attribute_shape(&mut self, span: Span, shape: TypeId) {
        self.rare_facts.attribute_shapes.insert(span, shape);
    }

    /// The shape the named attribute written at `span` resolved to, or `None`
    /// for a bare attribute, a compiler attribute and a name that resolved to
    /// no shape alias.
    #[must_use]
    pub fn attribute_shape(&self, span: Span) -> Option<TypeId> {
        self.read(span, |t| t.rare_facts.attribute_shapes.get(&span).copied())
    }

    /// Records the value a reflective read returns for the declaration at
    /// `span`: an attribute's payload under the span of the whole attribute, as
    /// a [`ConstArg::Shape`], and a class constant's value under the span of its
    /// name.
    ///
    /// Each is folded by [`crate::defaults::fold_constant_value`] in the scope
    /// the declaration was written in, the folder `Core\Attributes::get` uses
    /// (`rule:attributes/retrieval-folds-while-checking`), so the two readers
    /// return the same value. A declaration with no entry has no folded value.
    ///
    /// **Cost:** one [`ConstArg`] per attribute and per class constant, once per
    /// compiled unit, never per request.
    pub(crate) fn record_reflected_value(&mut self, span: Span, value: ConstArg) {
        self.rare_facts.reflected_values.insert(span, value);
    }

    /// Records that the class constant whose name is at `span` has a type that
    /// contains a `secret`, also through an alias, an array or a shape.
    ///
    /// **Cost:** one [`Span`] per such constant per compiled unit, never per
    /// request.
    pub(crate) fn record_secret_constant(&mut self, span: Span) {
        self.rare_facts.secret_constants.insert(span);
    }

    /// Whether [`Self::record_secret_constant`] recorded the constant at `span`.
    #[must_use]
    pub fn is_secret_constant(&self, span: Span) -> bool {
        self.holds(span, |t| t.rare_facts.secret_constants.contains(&span))
    }

    /// The value [`Self::record_reflected_value`] recorded at `span`, or `None`
    /// for a declaration whose value did not fold.
    #[must_use]
    pub fn reflected_value(&self, span: Span) -> Option<&ConstArg> {
        self.read(span, |t| t.rare_facts.reflected_values.get(&span))
    }

    /// Records the shape the position of the anonymous object written at
    /// `span` declares (`rule:types/shape-type`). An editor reads the keys
    /// and their docs off it. One entry per object literal at a shape
    /// position, while compiling only.
    pub(crate) fn record_object_shape(&mut self, span: Span, shape: TypeId) {
        self.rare_facts.object_shapes.insert(span, shape);
    }

    /// The shape the position of the anonymous object written at `span`
    /// declares, or `None` where it declares none.
    #[must_use]
    pub fn object_shape(&self, span: Span) -> Option<TypeId> {
        self.read(span, |t| t.rare_facts.object_shapes.get(&span).copied())
    }

    /// Records that the array literal at `span` is written where an
    /// `array<E, T>` is expected, as the enum `E`. An editor offers `E`'s cases
    /// at a key of it. One entry per such literal, while compiling only.
    pub(crate) fn record_keyed_literal(&mut self, span: Span, key: TypeId) {
        self.rare_facts.keyed_literals.insert(span, key);
    }

    /// The enum whose cases key the array literal written at `span`, or
    /// `None` where no `array<E, T>` is expected there.
    #[must_use]
    pub fn keyed_literal(&self, span: Span) -> Option<TypeId> {
        self.read(span, |t| t.rare_facts.keyed_literals.get(&span).copied())
    }

    /// Records the `///` run above the field `name` of a written shape type.
    ///
    /// The doc is not part of the interned type, because two shapes with the
    /// same fields are one type whatever their docs say. So the first written
    /// shape of that type with a doc on the field gives it. One entry per
    /// documented field, while compiling only.
    pub(crate) fn record_shape_field_doc(
        &mut self,
        shape: TypeId,
        name: String,
        doc: nvs_syntax::ast::DocComment,
    ) {
        self.rare_rows
            .shape_field_docs
            .entry((shape, name))
            .or_insert(doc);
    }

    /// The `///` run above the field `name` of the shape `shape`, when a
    /// written shape of that type documents it. Its spans name the file it
    /// was written in.
    #[must_use]
    pub fn shape_field_doc(
        &self,
        shape: TypeId,
        name: &str,
    ) -> Option<&nvs_syntax::ast::DocComment> {
        self.rare_rows
            .shape_field_docs
            .get(&(shape, name.to_owned()))
    }

    /// The declaration the attribute name written at `span` resolved to.
    ///
    /// A search of [`Self::attribute_names`], made once per attribute of a
    /// described class while lowering. It costs one comparison per resolved
    /// name, while compiling only.
    #[must_use]
    pub fn attribute_name_at(&self, span: Span) -> Option<&QName> {
        self.read(span, |t| {
            t.rare_facts
                .attribute_names
                .iter()
                .find(|(at, _)| *at == span)
                .map(|(_, name)| name)
        })
    }

    /// Every attribute name the checker resolved, with the span it was written
    /// at, in the order the walk reached them.
    pub fn attribute_names(&self) -> impl Iterator<Item = (Span, &QName)> {
        self.parts().flat_map(|t| {
            t.rare_facts
                .attribute_names
                .iter()
                .map(|(span, name)| (*span, name))
        })
    }

    /// Takes one finished body's local scope, keyed by the body's own span.
    ///
    /// Called by [`crate::check`] as each frame ends — that is the one moment
    /// the scope is complete, since declaration is function-scoped
    /// (`rule:types/declaration`) and a name declared in the last statement is
    /// a name the whole body has.
    pub fn record_locals(&mut self, body: Span, locals: Vec<LocalBinding>) {
        self.locals.push((body, locals));
    }

    /// Every body's locals, with the span of the body that declared them.
    ///
    /// Iterated rather than looked up: which of the bodies covering an offset
    /// a name belongs to is the consumer's question — an anonymous function's body is
    /// inside a method's and shares none of its bindings
    /// (`rule:types/anonymous-function`'s capture is by value), so a reader walks
    /// from the innermost outward and stops at the first body that declares
    /// the name it is after.
    pub fn local_scopes(&self) -> impl Iterator<Item = (Span, &[LocalBinding])> {
        self.parts().flat_map(|t| {
            t.locals
                .iter()
                .map(|(body, locals)| (*body, locals.as_slice()))
        })
    }

    /// The locals of every body of `file` that covers `offset`, innermost
    /// first. When none covers it, the widest body of `file` that starts
    /// before it, which is the script body an offset past its last statement
    /// still belongs to.
    pub fn bodies_at(&self, file: SourceId, offset: BytePos) -> Vec<&[LocalBinding]> {
        let scopes = || {
            self.local_scopes()
                .filter(move |(body, _)| body.file == file && body.start <= offset)
        };
        let mut bodies: Vec<(Span, &[LocalBinding])> =
            scopes().filter(|(body, _)| offset < body.end).collect();
        if bodies.is_empty() {
            bodies.extend(scopes().max_by_key(|(body, _)| body.end - body.start));
        }
        bodies.sort_by_key(|(body, _)| body.end - body.start);
        bodies.into_iter().map(|(_, locals)| locals).collect()
    }

    /// The type the binding `name` of `file` was declared with, `offset` being
    /// the position whose bodies are in scope.
    ///
    /// Innermost body first, and the first one that declares the name wins: an
    /// anonymous function's body is inside the body that wrote it and shares
    /// none of its bindings, so the enclosing body's entry is the right answer
    /// for a name the function captured and the wrong one for a name it
    /// declared itself.
    pub fn local_ty(&self, file: SourceId, name: &str, offset: BytePos) -> Option<TypeId> {
        self.bodies_at(file, offset)
            .into_iter()
            .find_map(|locals| locals.iter().find(|local| &*local.name == name))
            .map(|local| local.ty)
    }

    /// Every [`ExprInfo::AnonFn`] recorded this run, in the order the
    /// checker met each anonymous function — its environment class label, its
    /// capture list and its return type.
    ///
    /// The one accessor here that iterates rather than looks a span up:
    /// `nvs-ir` reaches an anonymous function through the expression it is
    /// lowering, but a test (and, later, anything that has to enumerate the
    /// synthesized classes) has no span to start from.
    pub fn anon_fns(&self) -> impl Iterator<Item = (&str, &Vec<(String, TypeId)>, TypeId)> {
        self.infos().filter_map(|info| match info {
            ExprInfo::AnonFn {
                class,
                captures,
                return_ty,
            } => Some((class.as_str(), captures, *return_ty)),
            _ => None,
        })
    }

    /// Records that the expression at `span` evaluates to a callable whose
    /// signature the checker interned as `sig` — an anonymous function, or one
    /// of `rule:types/callable-values`'s method references, those being the
    /// only expressions that make one.
    ///
    /// Keyed by the expression rather than by the class `nvs-ir` synthesizes for
    /// it, because a method reference's class is that crate's own name for
    /// a site and never reaches this one. `nvs-ir` is lowering the literal
    /// when it builds the class, so a span is the key both sides hold.
    pub(crate) fn record_callable_value(&mut self, span: Span, sig: TypeId) {
        self.callable_values.insert(span, sig);
    }

    /// Every expression that makes a callable, beside the signature it makes one
    /// of — [`crate::callables`]'s input, and the counterpart of
    /// [`Self::tested_types`].
    pub(crate) fn callable_values(&self) -> impl Iterator<Item = (Span, TypeId)> + '_ {
        self.callable_values.iter().map(|(span, sig)| (*span, *sig))
    }

    /// Every type an `is`, or an `as` into a shape, in this program asks a
    /// value to hold at run time. Iterates for
    /// [`Self::anon_fns`]' reason: the question is about the program rather
    /// than about one site, so there is no span to look up.
    pub(crate) fn tested_types(&self) -> impl Iterator<Item = TypeId> + '_ {
        self.tested.iter().copied()
    }

    /// Every range of the program's files that is a `secret` value written into it, in the
    /// order the files were checked. A snippet prints none of them.
    #[must_use]
    pub fn concealed(&self) -> &[Span] {
        &self.concealed
    }

    /// Records the ranges [`crate::redaction`] concealed in one checked file.
    /// [`crate::redaction::note_secret_text`] adds each text it finds during the walk.
    pub(crate) fn record_concealed(&mut self, spans: impl IntoIterator<Item = Span>) {
        self.concealed.extend(spans);
    }

    /// Takes the ranges recorded so far out of the table.
    pub(crate) fn take_concealed(&mut self) -> Vec<Span> {
        std::mem::take(&mut self.concealed)
    }

    /// Every entry the checker recorded, in id order.
    pub(crate) fn infos(&self) -> impl Iterator<Item = &ExprInfo> {
        self.parts()
            .flat_map(|t| t.entries.iter().map(|(_, info)| info))
    }

    /// Records one query or `create()` call for
    /// [`crate::program::check_creates`].
    pub(crate) fn record_create_site(&mut self, site: CreateSite) {
        self.rare_rows.create_sites.push(site);
    }

    /// Every query and `create()` call [`Self::record_create_site`] kept, in
    /// program order.
    pub(crate) fn create_sites(&self) -> &[CreateSite] {
        &self.rare_rows.create_sites
    }

    /// Records one class a query lists, with the `C` of its query.
    pub(crate) fn record_found_maker(&mut self, maker: FoundMaker) {
        self.rare_rows.found_makers.push(maker);
    }

    /// Every class a `Core\Program::classes` query lists, with the `C` of its
    /// query, in program order. Two queries with the same class and `C` give
    /// two equal entries.
    #[must_use]
    pub fn found_makers(&self) -> &[FoundMaker] {
        &self.rare_rows.found_makers
    }

    /// Records [`crate::callables`]' answer for one written signature: the
    /// marker class a test against it walks for, and the expressions whose
    /// callables conform to that marker.
    pub(crate) fn record_callable_conformance(
        &mut self,
        sig: TypeId,
        marker: String,
        conformers: &[Span],
    ) {
        for span in conformers {
            self.rare_facts
                .callable_conformance
                .entry(*span)
                .or_default()
                .push(marker.clone());
        }
        self.rare_rows.callable_markers.push((sig, marker));
    }

    /// The marker class a test against the written signature `sig` walks for,
    /// or `None` for a signature no `is` in this program tested — which is
    /// every signature in a program that writes no such test, the markers
    /// being emitted for the tests that need them and not for every type the
    /// interner holds.
    #[must_use]
    pub fn callable_sig_marker(&self, sig: TypeId) -> Option<&str> {
        self.rare_rows
            .callable_markers
            .iter()
            .find(|(tested, _)| *tested == sig)
            .map(|(_, marker)| marker.as_str())
    }

    /// Every marker class this program needs a descriptor for, in the order
    /// [`crate::callables`] resolved them.
    pub fn callable_sig_markers(&self) -> impl Iterator<Item = &str> {
        self.rare_rows
            .callable_markers
            .iter()
            .map(|(_, marker)| marker.as_str())
    }

    /// The marker classes the callable made at `span` conforms to — the
    /// supertypes `nvs-ir` gives that expression's synthesized class, beside the
    /// one every callable carries.
    #[must_use]
    pub fn callable_markers_at(&self, span: Span) -> &[String] {
        self.read(span, |t| {
            t.rare_facts
                .callable_conformance
                .get(&span)
                .map(Vec::as_slice)
        })
        .unwrap_or(&[])
    }

    /// Every literal that conforms to at least one marker, beside the markers
    /// it conforms to — the enumerating counterpart of
    /// [`Self::callable_markers_at`], for a consumer with no span to start
    /// from.
    pub fn callable_conformance(&self) -> impl Iterator<Item = (Span, &[String])> {
        self.parts().flat_map(|t| {
            t.rare_facts
                .callable_conformance
                .iter()
                .map(|(span, markers)| (*span, markers.as_slice()))
        })
    }

    /// Records the `Class::method` label of the method *declaration* whose
    /// own name sits at `span`. See [`Self::method_label`] for why a
    /// declaration is recorded in a table otherwise about expressions.
    pub(crate) fn record_method(&mut self, span: Span, label: Arc<str>) {
        self.methods.insert(span, label);
    }

    /// Records the type the `extend` block whose name sits at `span` adds
    /// members to.
    pub(crate) fn record_extend_target(&mut self, span: Span, target: QName) {
        self.rare_facts.extend_targets.insert(span, target);
    }

    /// The type the `extend` block whose name sits at `span` adds members to,
    /// or `None` for a block whose target did not resolve. `nvs-ir` reads it
    /// to compile each added method with its target's receiver.
    #[must_use]
    pub fn extend_target(&self, span: Span) -> Option<&QName> {
        self.read(span, |t| t.rare_facts.extend_targets.get(&span))
    }

    /// Records the stored added property whose name sits at `span`.
    pub(crate) fn record_added_stored(&mut self, span: Span, stored: AddedStored) {
        self.rare_facts.added_stored.insert(span, stored);
    }

    /// The stored property an `extend` block adds, whose name sits at `span`,
    /// or `None` for any other property. `nvs-ir` compiles its `get` and `set`
    /// accessors from it.
    #[must_use]
    pub fn added_stored(&self, span: Span) -> Option<&AddedStored> {
        self.read(span, |t| t.rare_facts.added_stored.get(&span))
    }

    /// Records that the expression at `span` uses deprecated code and checks
    /// `[errors] deprecated` where it runs. One expression may use more than
    /// one deprecated declaration, and each is its own check.
    pub(crate) fn record_deprecation_check(&mut self, span: Span, check: DeprecationCheck) {
        self.rare_facts
            .deprecation_checks
            .entry(span)
            .or_default()
            .push(check);
    }

    /// The checks the expression at `span` makes before it runs, in the order
    /// the checker found them. Empty for every expression that names no
    /// deprecated property, constant, case, class or parameter.
    #[must_use]
    pub fn deprecation_checks(&self, span: Span) -> &[DeprecationCheck] {
        self.read(span, |t| {
            t.rare_facts
                .deprecation_checks
                .get(&span)
                .map(Vec::as_slice)
        })
        .unwrap_or(&[])
    }

    /// Records that the call or method reference at `span` throws before it
    /// runs, because its capability is optional and not granted.
    pub(crate) fn record_capability_guard(&mut self, span: Span, guard: CapabilityGuard) {
        self.rare_facts.capability_guards.insert(span, guard);
    }

    /// The guard the expression at `span` throws, or `None` for every
    /// expression that is not an ungranted call to an optional capability.
    #[must_use]
    pub fn capability_guard(&self, span: Span) -> Option<&CapabilityGuard> {
        self.read(span, |t| t.rare_facts.capability_guards.get(&span))
    }

    /// Records that the method whose name sits at `span` is deprecated and
    /// checks `[errors] deprecated` on entry.
    pub(crate) fn record_deprecated_entry(&mut self, span: Span, check: DeprecationCheck) {
        self.rare_facts.deprecated_entries.insert(span, check);
    }

    /// The entry check of the method whose name sits at `span`, keyed as
    /// [`Self::method_label`] is, or `None` when the method is not deprecated.
    #[must_use]
    pub fn deprecated_entry(&self, span: Span) -> Option<&DeprecationCheck> {
        self.read(span, |t| t.rare_facts.deprecated_entries.get(&span))
    }

    /// Records the pipeline the promoted parameter whose name sits at `span`
    /// stores through.
    pub(crate) fn record_promoted_pipeline(&mut self, span: Span, pipeline: PromotedPipeline) {
        self.rare_facts.promoted_pipelines.insert(span, pipeline);
    }

    /// The guard and observer the promoted parameter whose name sits at
    /// `span` stores through, or `None` when its class implements neither.
    #[must_use]
    pub fn promoted_pipeline(&self, span: Span) -> Option<&PromotedPipeline> {
        self.read(span, |t| t.rare_facts.promoted_pipelines.get(&span))
    }

    /// The `Class::method` label of the method declaration whose name sits at
    /// `span` — the *definition* side of the same label [`ResolvedCall`]
    /// renders on the *call* side.
    ///
    /// This is the one entry here keyed by a declaration rather than an
    /// expression, and it is deliberate: the label has to be spelled from a
    /// fully-resolved [`QName`], and `nvs-ir` — which names the function it
    /// lowers — cannot compute one, because it does not depend on `nvs-hir`
    /// at all (see `nvs_ir::lower`'s module docs). Recording it here, at the
    /// point [`crate::check`] already holds the class's `QName`, is what
    /// makes a call's `target` and its callee's name agree *by construction*
    /// rather than by two crates spelling a namespace the same way.
    #[must_use]
    pub fn method_label(&self, span: Span) -> Option<&str> {
        self.read(span, |t| t.methods.get(&span).map(|label| &**label))
    }

    /// [`Self::method_label`] as the table's own shared string, so a reader that keeps
    /// the label copies no text.
    #[must_use]
    pub fn shared_method_label(&self, span: Span) -> Option<&Arc<str>> {
        self.read(span, |t| t.methods.get(&span))
    }

    /// Every method label [`Self::method_label`] answers for, in no order.
    pub fn method_labels(&self) -> impl Iterator<Item = &str> {
        self.parts()
            .flat_map(|t| t.methods.values().map(|label| &**label))
    }

    /// Records the call whose `E0405` has its primary label at `span`.
    pub(crate) fn record_unresolved_call(&mut self, span: Span, call: UnresolvedCall) {
        self.rare_facts.unresolved_calls.insert(span, call);
    }

    /// The call whose `E0405` has its primary label at `span`: the receiver
    /// of a method its class does not declare.
    #[must_use]
    pub fn unresolved_call(&self, span: Span) -> Option<&UnresolvedCall> {
        self.read(span, |t| t.rare_facts.unresolved_calls.get(&span))
    }

    /// Records the class labelled `label` as carrying `rule:core-classes/derive-attribute`'s derive
    /// attribute for `format`, with the field list [`crate::derive`] read off
    /// its declaration.
    ///
    /// One table per format rather than one keyed by both, because the two are
    /// read by different consumers for different reasons — the JSON half by
    /// `nvs_ir::lower::lower_file`, the row half by the driver work — and a
    /// class carrying both attributes has two independent contracts, one per
    /// format's own `Field` attribute.
    pub(crate) fn record_codec(
        &mut self,
        format: crate::derive::Format,
        label: String,
        codec: crate::derive::DerivedCodec,
    ) {
        match format {
            crate::derive::Format::Json => self.rare_rows.codecs.insert(label, codec),
            crate::derive::Format::Db => self.rare_rows.db_codecs.insert(label, codec),
        };
    }

    /// The derived JSON codec of the class labelled `label`, or `None` when it
    /// carries no `#[Json\Derive]`.
    ///
    /// Keyed by a class label rather than a span, for [`Self::method_label`]'s
    /// reason one step further: the fact is about a *declaration*, and the one
    /// consumer (`nvs_ir::lower::lower_file`, joining it against the slot order
    /// in `nvs_types::layout`) reaches it by label, never by AST node.
    #[must_use]
    pub fn codec(&self, label: &str) -> Option<&crate::derive::DerivedCodec> {
        self.rare_rows.codecs.get(label)
    }

    /// The derived row mapping of the class labelled `label`, or `None` when
    /// it carries no `#[Db\Derive]` — [`Self::codec`]'s counterpart, keyed the
    /// same way and for the same reason.
    ///
    /// `nvs_ir::lower` joins it to the slot order as `Class::db_codec`, which
    /// is what the generated `fromRow` reads.
    #[must_use]
    pub fn db_codec(&self, label: &str) -> Option<&crate::derive::DerivedCodec> {
        self.rare_rows.db_codecs.get(label)
    }

    /// Records the wire contract of the inline shape written at `span`, read
    /// off the type itself by [`crate::derive::shape_codec`].
    ///
    /// Keyed by the span the shape was **written** at rather than by the class
    /// label its fields produce, which is the one thing
    /// [`Self::record_codec`] cannot do here: a shape class is keyed on sorted
    /// field names alone, so `{ n: int }` and `{ n: string }` share `$shape{n}`
    /// while sharing no wire contract at all. So this is a fact about a call
    /// site, exactly as [`WrittenTypeArg::written_class`] is, and never one about
    /// a declaration.
    pub(crate) fn record_shape_codec(&mut self, span: Span, codec: crate::derive::DerivedCodec) {
        self.rare_rows.shape_codecs.insert(span, codec);
    }

    /// Every inline shape written on that roster this run, in no particular
    /// order — what [`Self::shape_codec`] answers one call site of.
    ///
    /// `nvs_ir::lower` builds the unit's table of wire contracts off this
    /// rather than off the call sites it lowered: a contract is program-global
    /// and a lowering is per function, so collecting here is what makes two
    /// call sites writing one shape share one table without a merge step. The
    /// order is a hash map's, so the caller that needs a stable one sorts.
    pub fn shape_codecs(&self) -> impl Iterator<Item = &crate::derive::DerivedCodec> {
        self.rare_rows.shape_codecs.values()
    }

    /// The wire contract of the inline shape written at `span`, or `None` where
    /// no call site on `nvs_stdlib::registry::WRITTEN_CLASS_MEMBERS` wrote one
    /// there — [`WrittenTypeArg::written_shape`] carries the span to ask with.
    #[must_use]
    pub fn shape_codec(&self, span: Span) -> Option<&crate::derive::DerivedCodec> {
        self.rare_rows.shape_codecs.get(&span)
    }

    /// Records `rule:testing/test-attribute`'s `#[Test]` table for the class labelled `label`,
    /// in declaration order — [`crate::testing::check_class_tests`] read it
    /// off that class's members.
    pub(crate) fn record_tests(&mut self, label: String, cases: Vec<crate::testing::TestCase>) {
        self.rare_rows.tests.insert(label, cases);
    }

    /// The `#[Test]` methods of the class labelled `label`, or `None` when it
    /// declares none.
    ///
    /// Keyed by a class label rather than a span, for [`Self::codec`]'s
    /// reason: the fact is about a *declaration*, and what consumes it is a
    /// test runner that asks "which methods does this class offer", never an
    /// AST node.
    #[must_use]
    pub fn tests(&self, label: &str) -> Option<&[crate::testing::TestCase]> {
        self.rare_rows.tests.get(label).map(Vec::as_slice)
    }

    /// Records one written `Core\Test::assertMatchesInline` — `rule:testing/inline-snapshots`'s
    /// updater material, appended as [`crate::testing::note_inline_snapshot`]
    /// reaches the call.
    ///
    /// A `Vec` and not a map: the key a consumer joins on is the snapshot's
    /// *text*, which is not unique by design — the updater's workflow starts every
    /// snapshot at `""` — so the table keeps every row and the runner is the
    /// one place that decides an ambiguous join is not rewritable.
    pub(crate) fn record_inline_snapshot(&mut self, row: crate::testing::InlineSnapshot) {
        self.rare_rows.inline_snapshots.push(row);
    }

    /// How many inline-snapshot rows have been recorded so far — the mark
    /// [`Self::own_inline_snapshots`] stamps from.
    pub(crate) fn inline_snapshot_mark(&self) -> usize {
        self.rare_rows.inline_snapshots.len()
    }

    /// Names `label` as the owner of every inline-snapshot row recorded at or after
    /// `mark` — `crate::check::check_method`'s one call, made once the body
    /// has been walked.
    ///
    /// Stamped afterwards rather than passed down: the expression walk that
    /// records a row is threaded a `Ctx` that knows the enclosing *class* and
    /// not the enclosing method, and a field for it would be one more thing
    /// every one of that struct's thirteen construction sites has to answer for
    /// a fact only this table wants.
    pub(crate) fn own_inline_snapshots(&mut self, mark: usize, label: &str) {
        let Some(rows) = self.rare_rows.made_mut() else {
            return;
        };
        for row in &mut rows.inline_snapshots[mark..] {
            row.owner = Some(label.to_owned());
        }
    }

    /// Every written `Core\Test::assertMatchesInline` in the program, in the
    /// order the walk reached them — `rule:testing/inline-snapshots`'s `nvs test --update` is the
    /// one consumer, and a program that writes no snapshot has none.
    #[must_use]
    pub fn inline_snapshots(&self) -> &[crate::testing::InlineSnapshot] {
        &self.rare_rows.inline_snapshots
    }

    /// Records `rule:testing/fixtures`'s `#[Fixture]` roster for the class labelled
    /// `label`, in declaration order — [`crate::testing::check_class_tests`]
    /// read it off that class's members, in the same walk that read the
    /// `#[Test]` table above, because the two are one question about one
    /// class and two walks could disagree about which members it has.
    pub(crate) fn record_fixtures(
        &mut self,
        label: String,
        fixtures: Vec<crate::testing::Fixture>,
    ) {
        self.rare_rows.fixtures.insert(label, fixtures);
    }

    /// The `#[Fixture]` methods of the class labelled `label`, or `None` when
    /// it declares none.
    ///
    /// Keyed by a class label for [`Self::tests`]' reason, and separate from
    /// that table because the two rosters answer different questions: which
    /// members are run, and which members supply a value to run them with. A
    /// class may declare either without the other.
    #[must_use]
    pub fn fixtures(&self, label: &str) -> Option<&[crate::testing::Fixture]> {
        self.rare_rows.fixtures.get(label).map(Vec::as_slice)
    }

    /// Records `rule:testing/property-testing`'s `#[Property]` methods of the class labelled
    /// `label`, in declaration order, read in the walk that read its `#[Test]` table.
    pub(crate) fn record_properties(
        &mut self,
        label: String,
        properties: Vec<crate::property::PropertyCase>,
    ) {
        self.rare_rows.properties.insert(label, properties);
    }

    /// The `#[Property]` methods of the class labelled `label`, or `None` when it declares
    /// none. Separate from [`Self::tests`] because a property's parameters are generated,
    /// and a test's are injected.
    #[must_use]
    pub fn properties(&self, label: &str) -> Option<&[crate::property::PropertyCase]> {
        self.rare_rows.properties.get(label).map(Vec::as_slice)
    }

    /// Records the test hooks of the class labelled `label` —
    /// [`crate::test_hooks::check_class_hooks`] read them off that class's
    /// members. A class that declares no hook has no entry.
    pub(crate) fn record_test_hooks(&mut self, label: String, hooks: crate::test_hooks::TestHooks) {
        self.rare_rows.test_hooks.insert(label, hooks);
    }

    /// The test hooks of the class labelled `label`, or `None` when it
    /// declares none. Keyed by a class label for [`Self::tests`]' reason.
    #[must_use]
    pub fn test_hooks(&self, label: &str) -> Option<&crate::test_hooks::TestHooks> {
        self.rare_rows.test_hooks.get(label)
    }

    /// Records that the method labelled `label` is test code
    /// (`rule:testing/tests-never-reach-a-build`): it carries `#[Test]`, `#[Fixture]` or one of
    /// the class hooks.
    pub(crate) fn record_test_code(&mut self, label: String) {
        self.rare_rows.test_code.insert(label);
    }

    /// Whether the method labelled `label` is test code, which `nvs run` and `nvs build` do not
    /// lower. Keyed by the method's `Class::method` label, the one
    /// [`Self::method_label`] answers for its declaration.
    #[must_use]
    pub fn is_test_code(&self, label: &str) -> bool {
        self.rare_rows.test_code.contains(label)
    }

    /// Whether any method or hook is test code, so a caller with no label yet builds
    /// none for a program that has none.
    #[must_use]
    pub fn has_test_code(&self) -> bool {
        !self.rare_rows.test_code.is_empty()
    }

    /// Records that the class, interface or enum labelled `label` carries `#[TestOnly]`
    /// (`rule:testing/a-test-only-declaration-is-test-code`).
    pub(crate) fn record_test_only_type(&mut self, label: String) {
        self.rare_rows.test_only_types.insert(label);
    }

    /// Whether the class, interface or enum labelled `label` carries `#[TestOnly]`, so `nvs run`
    /// and `nvs build` give it no class row. Every method of it is test code as well
    /// ([`Self::is_test_code`]).
    #[must_use]
    pub fn is_test_only_type(&self, label: &str) -> bool {
        !self.rare_rows.test_only_types.is_empty() && self.rare_rows.test_only_types.contains(label)
    }

    /// Records that the class or method labelled `label` carries
    /// `rule:testing/mutation-testing`'s `#[NoMutate]`.
    pub(crate) fn record_no_mutate(&mut self, label: String) {
        self.rare_rows.no_mutate.insert(label);
    }

    /// Whether the method or property hook labelled `label` makes no mutant:
    /// it, or the class its label starts with, carries `#[NoMutate]`.
    #[must_use]
    pub fn is_no_mutate(&self, label: &str) -> bool {
        if self.rare_rows.no_mutate.is_empty() {
            return false;
        }
        self.rare_rows.no_mutate.contains(label)
            || label
                .match_indices("::")
                .any(|(at, _)| self.rare_rows.no_mutate.contains(&label[..at]))
    }

    /// Records that the class labelled `label` inherits a marked method from
    /// one of `ancestors`, which are labels, nearest first. Read once, by
    /// [`crate::test_inherit::merge`], which takes them.
    pub(crate) fn record_test_lineage(&mut self, label: String, ancestors: Vec<String>) {
        self.rare_rows.test_lineages.push((label, ancestors));
    }

    /// Every lineage [`Self::record_test_lineage`] recorded, taken out of the
    /// table.
    pub(crate) fn take_test_lineages(&mut self) -> Vec<(String, Vec<String>)> {
        self.rare_rows
            .made_mut()
            .map(|rows| std::mem::take(&mut rows.test_lineages))
            .unwrap_or_default()
    }

    /// Replaces the class labelled `label`'s four test tables with the ones
    /// [`crate::test_inherit::merge`] built from it and its ancestors. An
    /// empty table leaves no entry.
    pub(crate) fn replace_test_tables(
        &mut self,
        label: &str,
        tests: Vec<crate::testing::TestCase>,
        properties: Vec<crate::property::PropertyCase>,
        fixtures: Vec<crate::testing::Fixture>,
        hooks: crate::test_hooks::TestHooks,
    ) {
        if let Some(rows) = self.rare_rows.made_mut() {
            rows.tests.remove(label);
            rows.properties.remove(label);
            rows.fixtures.remove(label);
            rows.test_hooks.remove(label);
        }
        if !tests.is_empty() {
            self.rare_rows.tests.insert(label.to_owned(), tests);
        }
        if !properties.is_empty() {
            self.rare_rows
                .properties
                .insert(label.to_owned(), properties);
        }
        if !fixtures.is_empty() {
            self.rare_rows.fixtures.insert(label.to_owned(), fixtures);
        }
        if hooks != crate::test_hooks::TestHooks::default() {
            self.rare_rows.test_hooks.insert(label.to_owned(), hooks);
        }
    }

    /// Removes the `#[Test]` and `#[Property]` tables of the class labelled `label`, so the
    /// runner runs none of them for that class: an abstract class, or a class of a package the
    /// program loads. Its fixtures and hooks stay for its subclasses to read.
    pub(crate) fn forget_tests(&mut self, label: &str) {
        if let Some(rows) = self.rare_rows.made_mut() {
            rows.tests.remove(label);
            rows.properties.remove(label);
        }
    }

    /// Records `rule:routing/table-is-opt-in`'s finished route table — every
    /// `#[Route]` in the program, collected across its files and already held to
    /// the compile errors of `rule:routing/route-attribute`,
    /// `rule:routing/path-grammar` and their siblings by
    /// [`crate::routes::check_table`].
    ///
    /// Written once, at the end of [`crate::check::check_program`], rather than
    /// row by row as the walk reaches each class: the two errors that are
    /// questions about the whole enumeration are reported over the collected
    /// rows, and a table that could be read back half-built would let a
    /// consumer see a program state no program is ever in.
    pub(crate) fn record_routes(&mut self, routes: crate::routes::RouteTable) {
        self.rare_rows.routes = routes;
    }

    /// Records `rule:classes/revocable-objects`'s set, once, at the end of
    /// [`crate::check::check_program`], as [`Self::record_routes`] does.
    pub(crate) fn record_revocable(&mut self, revocable: crate::revocable::RevocableTypes) {
        self.rare_rows.revocable = revocable;
    }

    /// Whether an access whose member resolved to the class or interface
    /// labelled `name` may reach a revocable object, so its use needs the
    /// revoked check (`rule:classes/revocable-objects`). See
    /// [`crate::revocable::RevocableTypes::contains`].
    #[must_use]
    pub fn may_be_revocable_class(&self, name: &str) -> bool {
        !self.rare_rows.revocable.is_empty()
            && self.rare_rows.revocable.contains(&QName::parse(name))
    }

    /// Whether any class of the program is revocable, so an access through
    /// `mixed`, `object` or a type variable needs the check.
    #[must_use]
    pub fn has_revocable(&self) -> bool {
        !self.rare_rows.revocable.is_empty()
    }

    /// `rule:routing/table-is-opt-in`'s route table, empty for a program declaring no `#[Route]`.
    ///
    /// This is the channel the table crosses to `nvs-ir` by, rather than a
    /// second return value on [`crate::check::check_program`], for the reason
    /// every other whole-program fact here crosses the same way: which member a
    /// name resolves to is a question about this crate's tables, and what rides
    /// across is the answer.
    #[must_use]
    pub fn routes(&self) -> &crate::routes::RouteTable {
        &self.rare_rows.routes
    }

    /// Whether this program builds an absolute link at all — `true` exactly
    /// when some `Core\Router::urlAbsolute` over a **literal** route name
    /// resolved against the table above.
    ///
    /// The question is `rule:routing/an-origin-is-per-mount-and-checked-at-boot`'s,
    /// asked of a mount's unit before the server binds anything: a program that
    /// links absolutely under a mount that resolves no origin would throw at
    /// the call, and a deployment learns that from a start that fails rather
    /// than from a sent message.
    ///
    /// A **computed** name is not one of these, and cannot be: it records no
    /// [`ExprInfo::RouteLink`] at all (that variant's doc owns why), so its
    /// origin is still a throw at the call. Which is the rule's own wording —
    /// the check is over a literal call — rather than a limit of this walk.
    #[must_use]
    pub fn links_absolutely(&self) -> bool {
        self.infos()
            .any(|info| matches!(info, ExprInfo::RouteLink { link, .. } if link.absolute))
    }

    /// Every handler this program links to in a folder with `links` and no `code`, sorted and once
    /// each: the `handler` of every [`ExprInfo::RouteLink`] that has one. The server finds the
    /// mount that serves each one at boot (`rule:routing/a-link-reaches-another-module`).
    #[must_use]
    pub fn module_links(&self) -> Vec<String> {
        let mut handlers: Vec<String> = self
            .infos()
            .filter_map(|info| match info {
                ExprInfo::RouteLink { link, .. } => link.handler.clone(),
                _ => None,
            })
            .collect();
        handlers.sort_unstable();
        handlers.dedup();
        handlers
    }

    /// Records `rule:tooling/commands-are-compiled`'s finished command table —
    /// every `#[Command]` in the program, collected across its files and already
    /// held to that rule's duplicate-name error by
    /// [`crate::commands::check_table`].
    ///
    /// [`Self::record_routes`]'s arrangement, for its reason: the error that is
    /// a question about the whole enumeration is reported over the collected
    /// rows, so a half-built table must not be readable at all.
    pub(crate) fn record_commands(&mut self, commands: crate::commands::CommandTable) {
        self.rare_rows.commands = commands;
    }

    /// `rule:tooling/commands-are-compiled`'s command table, empty for a program declaring no
    /// `#[Command]` — which is that section's "a program with no `#[Command]`
    /// builds no table" as a consumer sees it.
    #[must_use]
    pub fn commands(&self) -> &crate::commands::CommandTable {
        &self.rare_rows.commands
    }

    /// Every class that declares at least one `#[Test]` or `#[Property]`, sorted and once each,
    /// so that a consumer walking the whole table does so reproducibly for an unchanged
    /// program rather than in hash order.
    #[must_use]
    pub fn test_classes(&self) -> Vec<&str> {
        let mut labels: Vec<&str> = self
            .rare_rows
            .tests
            .keys()
            .chain(self.rare_rows.properties.keys())
            .map(String::as_str)
            .collect();
        labels.sort_unstable();
        labels.dedup();
        labels
    }

    /// Records the class labelled `label`'s **own** evaluated property
    /// defaults — [`crate::signatures::ClassSignature::property_defaults`],
    /// copied across at check time.
    ///
    /// Copied rather than read straight out of the signature table because
    /// `nvs-ir` is handed this table and not that one, and threading a second
    /// one through `lower_program` would change every caller for a fact that
    /// already has a home here beside [`Self::record_codec`].
    pub(crate) fn record_property_defaults(
        &mut self,
        label: String,
        defaults: Vec<(String, crate::defaults::ConstArg)>,
    ) {
        self.rare_rows.property_defaults.insert(label, defaults);
    }

    /// Records the class labelled `label`'s **own** `lateinit` properties
    /// (`rule:classes/lateinit-restrictions`) — [`crate::signatures::ClassSignature::lateinit_properties`],
    /// copied across at check time for [`Self::record_property_defaults`]'
    /// reason exactly.
    ///
    /// `nvs-ir` is the consumer and needs it twice, both for `rule:classes/an-unwritten-property-read-throws`'s
    /// never-written storage state: to arm such a slot with the marker at
    /// construction, and to guard the compiled read of one. Sorted here so
    /// that a lowered program is reproducible for an unchanged file, the
    /// signature's own set being a hash set.
    pub(crate) fn record_lateinit_properties(&mut self, label: String, mut names: Vec<String>) {
        names.sort();
        self.rare_rows.lateinit_properties.insert(label, names);
    }

    /// The class labelled `label`'s own `lateinit` properties, sorted —
    /// empty for the overwhelming majority of classes, which declare none.
    ///
    /// **Own only**, exactly as [`Self::property_defaults`] is: an inherited
    /// one is recorded under the class that declared it.
    #[must_use]
    pub fn lateinit_properties(&self, label: &str) -> &[String] {
        self.rare_rows
            .lateinit_properties
            .get(label)
            .map_or(&[], Vec::as_slice)
    }

    /// Whether the class labelled `label` declares `$name` `lateinit` itself
    /// — the per-property question [`Self::lateinit_properties`] answers per
    /// class, asked at a resolved property access, whose recorded class is
    /// already the *declaring* one.
    #[must_use]
    pub fn is_lateinit_property(&self, label: &str, name: &str) -> bool {
        self.lateinit_properties(label).iter().any(|p| p == name)
    }

    /// Records what the constructor `qname` declares finds unset at each
    /// `$this->prop` it reads or writes — see [`CtorAccesses`]. Every class
    /// declaration records an entry, an empty one when it declares no
    /// constructor body, so a missing entry means a class this program did
    /// not check.
    pub(crate) fn record_ctor_accesses(&mut self, qname: QName, accesses: CtorAccesses) {
        self.ctor_accesses.insert(qname, accesses);
    }

    /// Takes every entry [`Self::record_ctor_accesses`] recorded, once
    /// `crate::check::record_pipeline_slots` has every class's.
    pub(crate) fn take_ctor_accesses(&mut self) -> FxHashMap<QName, CtorAccesses> {
        std::mem::take(&mut self.ctor_accesses)
    }

    /// Records the slots a `new` of the class labelled `label` arms with the
    /// never-written marker, and the reads of them that test it first, for a
    /// class whose construction runs code from a property access — see
    /// `crate::check::record_pipeline_slots`. `armed` is `label`'s own
    /// flattened list, and `guarded` is added to under `label` and each class
    /// it extends, since a read may name any of them.
    pub(crate) fn record_pipeline_slots(&mut self, armed: Vec<(String, Vec<String>)>) {
        let Some((label, own)) = armed.first() else {
            return;
        };
        let mut own = own.clone();
        own.sort();
        self.rare_rows.pipeline_armed.insert(label.clone(), own);
        for (owner, mut names) in armed {
            let entry = self.rare_rows.pipeline_guarded.entry(owner).or_default();
            entry.append(&mut names);
            entry.sort();
            entry.dedup();
        }
    }

    /// The slots a `new` of the class labelled `label` arms with the
    /// never-written marker beside its `lateinit` ones. Flattened, so the
    /// class's own label is the only one to ask.
    #[must_use]
    pub fn pipeline_armed(&self, label: &str) -> &[String] {
        self.rare_rows
            .pipeline_armed
            .get(label)
            .map_or(&[], Vec::as_slice)
    }

    /// Whether the compiled read of `$name` through the class labelled
    /// `label` tests the slot's tag before it uses the value: a `lateinit`
    /// property, or a slot [`Self::pipeline_armed`] may leave unset while a
    /// constructor runs.
    #[must_use]
    pub fn read_may_find_unset(&self, label: &str, name: &str) -> bool {
        self.is_lateinit_property(label, name)
            || self
                .rare_rows
                .pipeline_guarded
                .get(label)
                .is_some_and(|names| names.binary_search_by(|p| p.as_str().cmp(name)).is_ok())
    }

    /// The class labelled `label`'s own property defaults, in declaration
    /// order — empty for a class that declares none, and for every class in a
    /// program that writes no `= expr` on a property.
    ///
    /// **Own only**: an inherited property's default is recorded under the
    /// class that declared it, so `nvs_ir::lower` walks a class's own entry
    /// and then its ancestors' — see [`Self::codec`] for why this is keyed by
    /// label.
    #[must_use]
    pub fn property_defaults(&self, label: &str) -> &[(String, crate::defaults::ConstArg)] {
        self.rare_rows
            .property_defaults
            .get(label)
            .map_or(&[], Vec::as_slice)
    }

    /// Records which file the `require` whose path expression is at `span`
    /// resolved to — `nvs_hir::Loaded::requires`, copied across by whoever
    /// ran both phases.
    ///
    /// This crate neither produces nor reads the fact: the `require` graph
    /// walk is the only place a written path is joined to a base directory,
    /// canonicalized and checked, and `nvs-ir` is the only consumer, needing
    /// it to call that file's own script frame at the site. It rides here
    /// for [`Self::record_property_defaults`]'s reason exactly — `nvs-ir` is
    /// handed this table and not `nvs-hir`'s output, and threading a second
    /// one through `lower_program` would change every caller (and every
    /// frame below it, a `require` being writable inside any body) for a
    /// fact that has a home beside the others here.
    ///
    /// The fact is the target's script frame name ([`file_script_label`]),
    /// not its id, so a stored record names the file the same way in every
    /// process.
    pub fn record_require_target(&mut self, span: Span, target: &nvs_diagnostics::SourceFile) {
        self.rare_facts
            .require_targets
            .insert(span, file_script_label(target));
    }

    /// Records the absolute path the relative string literal at `span` names —
    /// `rule:programs/relative-paths-resolve-from-their-file`, decided by
    /// [`crate::paths`] at the one place that sees both the literal and the
    /// parameter it fills.
    pub(crate) fn record_written_path(&mut self, span: Span, path: String) {
        self.rare_facts.written_paths.insert(span, path);
    }

    /// The absolute path `nvs-ir` lowers the expression at `span` to, or
    /// `None` for every other expression. Two kinds are recorded: a relative
    /// string literal at a path parameter, keyed by the literal's own span
    /// (what `nvs_syntax::ast::ExprKind::Str` carries), and a
    /// `Core\Path::thisFile` or `thisDirectory` call, keyed by the call's span.
    #[must_use]
    pub fn written_path(&self, span: Span) -> Option<&str> {
        self.read(span, |t| {
            t.rare_facts.written_paths.get(&span).map(String::as_str)
        })
    }

    /// Every resolved written path with the span it was written at, in no
    /// particular order — for a caller that wants to show them rather than
    /// lower one.
    pub fn written_paths(&self) -> impl Iterator<Item = (Span, &str)> + '_ {
        self.parts().flat_map(|t| {
            t.rare_facts
                .written_paths
                .iter()
                .map(|(span, path)| (*span, path.as_str()))
        })
    }

    /// Records the zone id a zone written as text names
    /// (`rule:core-classes/a-time-class-builds-its-own-values`). Decided by
    /// [`crate::zones`].
    pub(crate) fn record_written_zone(&mut self, span: Span, id: String) {
        self.rare_facts.written_zones.insert(span, id);
    }

    /// The zone id `nvs-ir` builds one immortal `Core\Time\Zone` from, or
    /// `None` for every other expression. Two kinds are recorded: a string
    /// literal at a `Zone` parameter, keyed by the literal's own span (what
    /// `nvs_syntax::ast::ExprKind::Str` carries), and `Zone::UTC`,
    /// `Zone::of` or `Zone::fixed` with a written argument, keyed by the
    /// expression's span.
    #[must_use]
    pub fn written_zone(&self, span: Span) -> Option<&str> {
        self.read(span, |t| {
            t.rare_facts.written_zones.get(&span).map(String::as_str)
        })
    }

    /// Records the method name a `Core\Reflect::thisMethod()` call at `span`
    /// is replaced with (`rule:classes/this-method-names-the-method-that-contains-it`).
    /// Decided by [`crate::this_method`]. A table of its own, because a
    /// `ClassConst` entry is read as a class constant by the language server,
    /// and the written-path table is read by the path checks.
    ///
    /// **Cost:** one `String` per call site while compiling, freed with the
    /// table. Nothing at run time.
    pub(crate) fn record_this_method(&mut self, span: Span, name: String) {
        self.rare_facts.this_methods.insert(span, name);
    }

    /// The method name `nvs-ir` lowers the `Core\Reflect::thisMethod()` call
    /// at `span` to, as a string constant, or `None` for every other expression.
    #[must_use]
    pub fn this_method(&self, span: Span) -> Option<&str> {
        self.read(span, |t| {
            t.rare_facts.this_methods.get(&span).map(String::as_str)
        })
    }

    /// The names the program passes to `Core\Config::setting` and `secret`, which
    /// `nvs config check` compares with the keys a tree writes. See
    /// [`crate::setting_names`].
    #[must_use]
    pub fn setting_names(&self) -> &crate::setting_names::SettingNames {
        &self.rare_rows.setting_names
    }

    /// The table [`crate::setting_names::record`] fills as the walk reaches each call.
    pub(crate) fn setting_names_mut(&mut self) -> &mut crate::setting_names::SettingNames {
        &mut self.rare_rows.setting_names
    }

    /// Records what [`crate::intrinsics`]'s fold prepared out of the literal a
    /// call at `call` was written with — the preparation of
    /// `rule:expressions/intrinsic-constant-arguments` settled while checking,
    /// rather than left for the first call to discover.
    ///
    /// [`Self::record_require_target`]'s reason for riding here, with one
    /// addition of its own: what preparation answers is a property of the text
    /// and not of the machine, so recording it once is not a cache that can go
    /// stale between this run and the run that reads it. `nvs-ir` is the only
    /// consumer, and a call with no entry is one whose argument was not a
    /// literal — the rule that nothing is refused for being dynamic applies
    /// to what is *recorded* just as it does to what is refused.
    ///
    /// **Filed under the call, and naming the literal.** The address is the
    /// call's own span because that is what `nvs-ir` holds when it lowers one
    /// (`nvs_stdlib::registry::PREPARED_MEMBERS`); [`Prepared::literal`] is the
    /// pattern's own span, which is what a reader of the record slices the
    /// source at.
    pub(crate) fn record_prepared(&mut self, call: Span, prepared: Prepared) {
        self.rare_facts.prepared.insert(call, prepared);
    }

    /// What the fold prepared for the call at `call`, or `None` for one it did
    /// not read — a dynamic argument, an argument moved out of position by a
    /// `...`, or a literal already refused.
    #[must_use]
    pub fn prepared(&self, call: Span) -> Option<Prepared> {
        self.read(call, |t| t.rare_facts.prepared.get(&call).copied())
    }

    /// Records that the statement call at `call` binds no `secret` value: no
    /// argument's type contains `secret`, and no `secret` value was written
    /// inside an argument (`rule:core-classes/db-error`). Only a call on
    /// `nvs_stdlib::registry::QUERY_SITE_MEMBERS` is recorded.
    pub(crate) fn record_plain_binds(&mut self, call: Span) {
        self.rare_facts.plain_binds.insert(call);
    }

    /// Whether the statement call at `call` was proved to bind no `secret`
    /// value. A call with no record is `false`, so the default is closed.
    #[must_use]
    pub fn plain_binds(&self, call: Span) -> bool {
        self.holds(call, |t| t.rare_facts.plain_binds.contains(&call))
    }

    /// Records the restricted-act list (`nvs_runtime::source::encode_restricted`)
    /// the `Core\Reflect\ClassInfo` call or callable reference at `span` carries
    /// to its call-site constant (`crate::restrict::record_acts`).
    pub(crate) fn record_restricted_acts(&mut self, span: Span, acts: std::sync::Arc<[u8]>) {
        self.rare_facts.restricted_acts.insert(span, acts);
    }

    /// The restricted-act list of the call or callable reference at `span`, or
    /// `None` where no `[[restrict]]` entry refuses an act there.
    #[must_use]
    pub fn restricted_acts(&self, span: Span) -> Option<&std::sync::Arc<[u8]>> {
        self.read(span, |t| t.rare_facts.restricted_acts.get(&span))
    }

    /// Records that the `Core\Str::format` call at `call` lowers to `pieces`.
    pub(crate) fn record_format(&mut self, call: Span, pieces: Vec<FormatPiece>) {
        self.rare_facts.formats.insert(call, pieces);
    }

    /// The pieces the `Core\Str::format` call at `call` lowers to, or `None`
    /// for a call that stays a call.
    #[must_use]
    pub fn format_pieces(&self, call: Span) -> Option<&[FormatPiece]> {
        self.read(call, |t| t.rare_facts.formats.get(&call).map(Vec::as_slice))
    }

    /// Every pattern this run settled a *tier* for, in no particular order —
    /// for a caller counting them rather than asking about one site. A
    /// preparation of another grammar answers no tier and is not one of them.
    pub fn regex_tiers(&self) -> impl Iterator<Item = nvs_stdlib::regex::Tier> + '_ {
        self.parts()
            .flat_map(|t| t.rare_facts.prepared.values())
            .filter_map(|prepared| match prepared.fact {
                PreparedFact::RegexTier(tier) => Some(tier),
                PreparedFact::CldrPattern
                | PreparedFact::SecretDirective
                | PreparedFact::ApplicationCall
                | PreparedFact::CapGrants(_)
                | PreparedFact::OwnFile(_) => None,
            })
    }

    /// The same settlements carrying the span each was read from, for a caller
    /// holding the source and wanting to *name* the patterns rather than count
    /// them — the span is the literal's own, so slicing the source at it gives
    /// the pattern back as it was written.
    pub fn regex_tier_sites(&self) -> impl Iterator<Item = (Span, nvs_stdlib::regex::Tier)> + '_ {
        self.parts()
            .flat_map(|t| t.rare_facts.prepared.values())
            .filter_map(|prepared| match prepared.fact {
                PreparedFact::RegexTier(tier) => Some((prepared.literal, tier)),
                PreparedFact::CldrPattern
                | PreparedFact::SecretDirective
                | PreparedFact::ApplicationCall
                | PreparedFact::CapGrants(_)
                | PreparedFact::OwnFile(_) => None,
            })
    }

    /// Records one synthesized `by $field` forward — see [`Delegation`], whose
    /// doc comment owns why the decision is taken here and emitted there.
    ///
    /// Keyed by nothing: a forward is a fact about a *declaration* rather than
    /// about an expression, and `nvs-ir` reads the whole list once while it
    /// builds the class table, so a map would only be a slower `Vec`.
    pub(crate) fn record_delegation(&mut self, delegation: Delegation) {
        self.rare_rows.delegations.push(delegation);
    }

    /// Every synthesized `by $field` forward the program owes, in the order
    /// the delegating classes were checked.
    #[must_use]
    pub fn delegations(&self) -> &[Delegation] {
        &self.rare_rows.delegations
    }

    /// The script frame name ([`file_script_label`]) of the file the
    /// `require` at `span` resolved to, or `None` for a path
    /// that is not a literal, names nothing loadable, or closes a cycle —
    /// each of which is already a diagnostic or `rule:statements/require-is-the-only-inclusion-construct`'s dynamic fallback,
    /// so the site has nothing to call.
    #[must_use]
    pub fn require_target(&self, span: Span) -> Option<&std::sync::Arc<str>> {
        self.read(span, |t| t.rare_facts.require_targets.get(&span))
    }

    /// Records the class labelled `label`'s **own** `static` properties and
    /// their evaluated initializers —
    /// [`crate::signatures::ClassSignature::static_properties`], copied across
    /// at check time for [`Self::record_property_defaults`]'s reason.
    pub(crate) fn record_static_properties(
        &mut self,
        label: String,
        statics: Vec<(String, Option<crate::defaults::ConstArg>)>,
    ) {
        self.rare_rows.static_properties.insert(label, statics);
    }

    /// The class labelled `label`'s own `static` properties, in declaration
    /// order — empty for a class that declares none.
    ///
    /// **Own only**, and unlike [`Self::property_defaults`] never joined with
    /// an ancestor's: `Sub::$count` and the `Base::$count` it inherits are one
    /// storage, held under `Base`'s label, so `nvs_ir::lower` enumerates each
    /// class's own entry and stops there.
    #[must_use]
    pub fn static_properties(&self, label: &str) -> &[(String, Option<crate::defaults::ConstArg>)] {
        self.rare_rows
            .static_properties
            .get(label)
            .map_or(&[], Vec::as_slice)
    }

    /// Records the class labelled `label`'s **own** declared property types,
    /// sorted by name — [`crate::signatures::ClassSignature::properties`],
    /// copied across at check time for [`Self::record_property_defaults`]'s
    /// reason, and sorted because the signature's own map has no order a
    /// build can reproduce.
    pub(crate) fn record_property_types(
        &mut self,
        label: Arc<str>,
        types: Vec<(Arc<str>, TypeId)>,
    ) {
        self.rare_rows.property_types.insert(label, types);
    }

    /// The class labelled `label`'s own declared property types, by name.
    ///
    /// **Own only**, joined against the flattened slot order the same way
    /// [`Self::property_defaults`] is — see `nvs_ir::lower`'s `field_slots`,
    /// which is what `rule:types/erased-member-access`'s erased *write* check is built out of: a
    /// name this list does not carry leaves that slot unchecked rather than
    /// mistyped.
    #[must_use]
    pub fn property_types(&self, label: &str) -> &[(Arc<str>, TypeId)] {
        self.rare_rows
            .property_types
            .get(label)
            .map_or(&[], Vec::as_slice)
    }

    /// Every class's declared property types, in no particular order:
    /// [`Self::property_types`] over every class at once.
    /// Records the class labelled `label`'s **own** methods whose declared
    /// return type carries `secret`, sorted by name. Both are shared, so a
    /// `Core` class's row, which every check records, allocates nothing.
    pub(crate) fn record_secret_returns(&mut self, label: Arc<str>, names: Arc<[String]>) {
        self.rare_rows.secret_returns.insert(label, names);
    }

    /// The class labelled `label`'s own methods whose declared return type
    /// carries `secret`, sorted by name.
    ///
    /// **Own only**, on [`Self::property_types`]' terms: `nvs_ir::lower` joins
    /// it against each flattened method's declaring class, so an override that
    /// returns a plain type is not on the list. `rule:security/secret-sinks-refuse`'s
    /// erased call is the one reader.
    #[must_use]
    pub fn secret_returns(&self, label: &str) -> &[String] {
        self.rare_rows
            .secret_returns
            .get(label)
            .map_or(&[], |names| &**names)
    }

    /// Records the parameters of the type labelled `label`'s **own** methods
    /// whose declared type carries `secret`: the method's name and the
    /// parameter's position, sorted.
    pub(crate) fn record_secret_params(&mut self, label: Arc<str>, params: Vec<(String, u32)>) {
        self.rare_rows.secret_params.insert(label, params);
    }

    /// The parameters of the type labelled `label`'s own methods whose declared
    /// type carries `secret`: the method's name and the parameter's position,
    /// sorted. A method with no body is here too, so an interface answers for
    /// every method it declares.
    #[must_use]
    pub fn secret_params(&self, label: &str) -> &[(String, u32)] {
        self.rare_rows
            .secret_params
            .get(label)
            .map_or(&[], Vec::as_slice)
    }

    pub(crate) fn all_property_types(&self) -> impl Iterator<Item = TypeId> + '_ {
        self.rare_rows
            .property_types
            .values()
            .flat_map(|types| types.iter().map(|(_, ty)| *ty))
    }

    /// Whether [`Self::property_keys`] already has the class labelled `label`.
    pub(crate) fn has_property_keys(&self, label: &str) -> bool {
        self.rare_rows.property_keys.contains_key(label)
    }

    /// Records the names a `property<T>` over the class labelled `label` may
    /// hold, each with the type it is declared at. See [`Self::property_keys`].
    pub(crate) fn record_property_keys(&mut self, label: String, keys: Vec<(String, TypeId)>) {
        self.rare_rows.property_keys.insert(label, keys);
    }

    /// `rule:types/property-key`'s set for the class labelled `label`: its
    /// public declared properties and its ancestors', sorted by name, each
    /// with its declared type.
    ///
    /// Recorded only for a class a written `property<T>` names, and for every
    /// class a written `propertyPath<T>` can reach from `T`, at an `as`
    /// conversion and at a string literal argument for a parameter whose type
    /// has such a member. `nvs_lsp::completion` offers these names inside
    /// those literals, one path segment at a time, and reads them here
    /// because the walk that makes the set needs the signature table, which
    /// the editor does not keep. Empty for every other class.
    #[must_use]
    pub fn property_keys(&self, label: &str) -> &[(String, TypeId)] {
        self.rare_rows
            .property_keys
            .get(label)
            .map_or(&[], Vec::as_slice)
    }

    /// Records how the `foreach` whose subject sits at `span` reaches its
    /// elements. See [`Self::foreach_drive`].
    pub(crate) fn record_foreach(&mut self, span: Span, drive: ForeachDrive) {
        self.rare_facts.foreach.insert(span, drive);
    }

    /// Which of `rule:iteration/foreach-subjects`'s three shapes the `foreach` subject at `span`
    /// turned out to be — `None` for a subject that erased to
    /// `mixed`/`iterable` or was already diagnosed as none of the three,
    /// which is the same "nothing compile-time-known" answer
    /// [`ExprInfo::Property`] gives an erased receiver.
    ///
    /// Its own map rather than an [`ExprInfo`] variant, and deliberately: a
    /// subject is an ordinary expression that has usually already recorded an
    /// entry of its own under exactly this span (`foreach (new Nums(5) as …)`
    /// records an [`ExprInfo::New`] there), and [`Self::record`] repoints
    /// `by_span` at the most recent entry. Two independent facts about one
    /// span need two maps; this is the same reason [`Self::record_method`]
    /// and [`Self::record_type`] have theirs.
    ///
    /// Recorded rather than left to `nvs-ir` for [`ExprInfo::TypeTest`]'s
    /// reason: reaching `Iterable` through a base class is a
    /// [`crate::signatures::resolve_iteration_element`] walk over
    /// [`nvs_hir::ClassGraph`], which `nvs-ir` does not depend on.
    #[must_use]
    pub fn foreach_drive(&self, span: Span) -> Option<ForeachDrive> {
        self.read(span, |t| t.rare_facts.foreach.get(&span).copied())
    }

    /// Records the resolved `toString()` the operand at `span` is implicitly
    /// converted through. See [`Self::to_string_call`].
    pub(crate) fn record_to_string(&mut self, span: Span, call: ResolvedCall) {
        self.rare_facts.to_string.insert(span, call);
    }

    /// The `Stringable::toString()` the object-typed operand at `span`
    /// stringifies through — `rule:classes/stringable`'s implicit conversion, resolved
    /// against the operand's own class, or `None` when the operand was not an
    /// object at all (every scalar row, which needs no call) or was already
    /// diagnosed as not implementing `Stringable`.
    ///
    /// Its own map rather than an [`ExprInfo`] variant, for
    /// [`Self::foreach_drive`]'s reason: the operand is an ordinary
    /// expression that usually already records an entry under exactly this
    /// span — `echo $registry->name()` records an [`ExprInfo::Call`] for the
    /// call *it* is, and the `toString` it then stringifies through is a
    /// second, independent fact about the same span.
    ///
    /// Recorded rather than left to `nvs-ir` for [`ExprInfo::TypeTest`]'s
    /// reason: an implicit conversion site is not a call expression, so the
    /// consumer has no call node to resolve, and walking
    /// [`nvs_hir::ClassGraph`] for the declaring class is not something that
    /// crate can do at all.
    #[must_use]
    pub fn to_string_call(&self, span: Span) -> Option<&ResolvedCall> {
        self.read(span, |t| t.rare_facts.to_string.get(&span))
    }

    /// Records the [`TypeId`] a *declared* type annotation at `span` resolved
    /// to. See [`Self::declared_ty`] for why.
    pub(crate) fn record_type(&mut self, span: Span, ty: TypeId) {
        self.types.insert(span, ty);
    }

    /// The resolved type of the annotation whose [`nvs_syntax::ast::Type`]
    /// node sits at `span` — a parameter's, a local declaration's, a `catch`
    /// clause's, or an `as` conversion's target.
    ///
    /// The second entry here keyed by a declaration rather than an expression,
    /// and for [`Self::method_label`]'s reason: `nvs-ir` lowers a declared
    /// type straight off the AST (`nvs_ir::lower::lower_decl_type`), which
    /// works for every atom that *is* its own answer — `int`, `array<T>`, a
    /// plain class name — but not for one whose meaning depends on
    /// resolution. An enum name is the first such atom: `rule:enums/closed-integer-type` makes
    /// `Rank $r` an integer binding, and telling that apart from `Dog $d`
    /// needs the symbol table, which `nvs-ir` does not have. So the
    /// resolution happens once, here, at the same
    /// [`crate::lower::lower_type`] call the checker already makes.
    #[must_use]
    pub fn declared_ty(&self, span: Span) -> Option<TypeId> {
        self.read(span, |t| t.types.get(&span).copied())
    }

    /// Records that the value expression at `span` is stored at a union that
    /// names `float` and not the value's own integer type. See
    /// [`Self::widens_to_float`].
    pub(crate) fn record_float_widening(&mut self, span: Span) {
        self.rare_facts.float_widened.insert(span);
    }

    /// Whether the value expression at `span` converts to `float` where it is
    /// stored: `3` at a `?float` or `float|string` position, or a `?int` at a
    /// `?float` one. The checker accepted it through the `int` → `float` row
    /// inside a union (`crate::expr::assign::note_float_widening`), and the
    /// erased representation of that union is a tagged value, so `nvs-ir`
    /// cannot see the conversion on its own: it would tag the integer as an
    /// integer. One span per stored value, held for the compile.
    #[must_use]
    pub fn widens_to_float(&self, span: Span) -> bool {
        self.holds(span, |t| t.rare_facts.float_widened.contains(&span))
    }

    /// Records that the type of the `throw` operand at `span` does not prove a
    /// `Throwable`. See [`Self::throw_is_unproven`].
    pub(crate) fn record_unproven_throw(&mut self, span: Span) {
        self.rare_facts.unproven_throws.insert(span);
    }

    /// Whether the `throw` operand at `span` may be an object outside the
    /// `Throwable` tree, as an `object` may. `nvs-ir` then tests the class in
    /// front of the raise, because the erased type is `Ty::Object` for a
    /// `RuntimeError` too and cannot say so. One span per such `throw`, held
    /// for the compile.
    #[must_use]
    pub fn throw_is_unproven(&self, span: Span) -> bool {
        self.holds(span, |t| t.rare_facts.unproven_throws.contains(&span))
    }

    /// Records that the anonymous function at `span`, an argument of a `Core`
    /// member call, takes every argument the member passes as it is passed
    /// (`crate::expr::assign::callback_is_proven`). See
    /// [`Self::callback_is_proven`].
    pub(crate) fn record_proven_callback(&mut self, span: Span) {
        self.proven_callbacks.insert(span);
    }

    /// Whether the anonymous function at `span` was proven against the
    /// `Core` member's callback signature it is passed at. `nvs-ir` marks
    /// such an argument, and the member then calls it without checking each
    /// argument's tag and type. One span per proven callback, held for the
    /// compile.
    #[must_use]
    pub fn callback_is_proven(&self, span: Span) -> bool {
        self.holds(span, |t| t.proven_callbacks.contains(&span))
    }

    /// Records that the equality at `span` has an operand whose static type
    /// may hold an instance of a `Core\Time` value class
    /// (`crate::expr::operators::may_hold_a_value_object`). See
    /// [`Self::compares_by_value`].
    pub(crate) fn record_value_equality(&mut self, span: Span) {
        self.rare_facts.value_equalities.insert(span);
    }

    /// Whether the equality at `span` — a written `==` or `!=`, a `match` arm
    /// or a `switch` label — may compare two instances of a value class. Two
    /// objects there compare through `nvs_runtime::identity`, which reads the
    /// value slots, in place of the inline address compare. A set beside the
    /// entries, because the span of a `match` arm is its expression's and
    /// already holds that expression's entry. One span per such equality,
    /// held for the compile.
    #[must_use]
    pub fn compares_by_value(&self, span: Span) -> bool {
        self.holds(span, |t| t.rare_facts.value_equalities.contains(&span))
    }

    /// Records that the equality at `span` has an operand whose static type
    /// carries `secret`. See [`Self::compares_secret`].
    pub(crate) fn record_secret_equality(&mut self, span: Span) {
        self.rare_facts.secret_equalities.insert(span);
    }

    /// Whether the equality at `span` — a written `==` or `!=`, a `match` arm
    /// or a `switch` label — has a `secret` operand on either side, so that
    /// `nvs-ir` compares the pair in constant time
    /// (`rule:security/secret-comparison-is-constant-time`). The checker answers
    /// it, because a `secret string` and a `string` are one representation in
    /// `nvs_ir::ty::Ty`. A set beside the entries for
    /// [`Self::compares_by_value`]'s reason. One span per such equality, held
    /// for the compile.
    #[must_use]
    pub fn compares_secret(&self, span: Span) -> bool {
        self.holds(span, |t| t.rare_facts.secret_equalities.contains(&span))
    }

    /// Records that the call argument at `span` is an array that holds no
    /// object at any depth (`crate::expr::members::is_plain_array`).
    pub(crate) fn record_plain_array(&mut self, span: Span) {
        self.rare_facts.plain_arrays.insert(span);
    }

    /// Whether the call argument at `span` is an array that holds no object
    /// at any depth. `nvs-ir` marks such an argument of a `Core` call, and
    /// the ownership pass then knows the member runs no program code through
    /// its elements. An argument not recorded counts as one that may hold an
    /// object. One span per such argument, held for the compile.
    #[must_use]
    pub fn is_plain_array(&self, span: Span) -> bool {
        self.holds(span, |t| t.rare_facts.plain_arrays.contains(&span))
    }

    /// Records that the level at `span` of a `??=` target is read guarded.
    /// See [`Self::is_guarded_target_read`].
    pub(crate) fn record_guarded_target_read(&mut self, span: Span) {
        self.rare_facts.guarded_target_reads.insert(span);
    }

    /// Whether the level at `span` — a subscript or a property of a `??=`
    /// target, at any depth — is read guarded when the operator reads its
    /// target (`rule:expressions/defaulting-assignment`): an absent key or a
    /// `null` base gives `null` there, as under a `??`.
    ///
    /// **Only the read asks this, and the write never does.** The read and the
    /// write of one target share the [`ExprInfo::Index`] entry at each span, and
    /// that entry stays the write's: its `guarded` bit is `false` and its
    /// element type keeps the `null` of a nullable row, so
    /// `array<?array<int>> $g; $g["0"]["1"] ??= 5;` is still `E0482`. Marking
    /// `crate::Env::coalesce_guarded` instead would type the shared entry as
    /// the read, and the write would then lose the `null` it is refused for.
    /// One span per level of each `??=` target, held for the compile.
    #[must_use]
    pub fn is_guarded_target_read(&self, span: Span) -> bool {
        self.holds(span, |t| t.rare_facts.guarded_target_reads.contains(&span))
    }

    /// Records that the property write whose target is at `span` can reach a
    /// slot that a subclass narrows with `covariant`. See
    /// [`Self::is_covariant_write`].
    pub(crate) fn record_covariant_write(&mut self, span: Span) {
        self.rare_facts.covariant_writes.insert(span);
    }

    /// Whether the property write whose target is at `span` tests the value
    /// against the type the receiver's run-time class declares
    /// (`rule:classes/a-covariant-type-is-checked-where-a-value-enters`). It
    /// is true when a subclass of the declaring class declares the property
    /// again at a type the declaring class's type does not fit. One span per
    /// such write, held for the compile.
    #[must_use]
    pub fn is_covariant_write(&self, span: Span) -> bool {
        self.holds(span, |t| t.rare_facts.covariant_writes.contains(&span))
    }

    /// Records that the expression statement at `span` is typed `never`.
    /// See [`Self::is_never_stmt`].
    pub(crate) fn record_never_stmt(&mut self, span: Span) {
        self.rare_facts.never_stmts.insert(span);
    }

    /// Whether the expression statement at `span` is typed `never` — a call
    /// to a `never` method or function, most often, and never a method call
    /// [`ResolvedCall::overridden`] dispatches. `crate::returns` counts
    /// one as leaving the frame the way a `throw` does, which is sound
    /// because `crate::check::check_body_exits` refuses a `never` body that
    /// reaches its own end. The span is the statement's expression, outer
    /// parentheses included. One span per such statement, held for the
    /// compile.
    #[must_use]
    pub(crate) fn is_never_stmt(&self, span: Span) -> bool {
        self.holds(span, |t| t.rare_facts.never_stmts.contains(&span))
    }

    /// Records the type the synthesis gave the array literal at `span`. See
    /// [`Self::literal_type`].
    pub(crate) fn record_literal_type(&mut self, span: Span, ty: TypeId) {
        self.rare_facts.literal_types.insert(span, ty);
    }

    /// The type `rule:types/var-inference`'s synthesis gives the bare array
    /// literal at `span`, where `var` declares it or loops over it:
    /// `array<T>` when its elements have the one type `T`, and `array<U>`,
    /// with `U` the elements' canonical union, when they have more. `None`
    /// for an empty literal, one with an element that reported its own
    /// error, and every literal `var` does not type.
    ///
    /// A refused union is recorded too, and is no binding's type. It is here
    /// for the editor, whose narrowing action writes it into an annotation a
    /// person approves (`rule:ide/narrow-an-annotation-to-its-literal`). One
    /// entry per `var` array literal, held for the compile.
    #[must_use]
    pub fn literal_type(&self, span: Span) -> Option<TypeId> {
        self.read(span, |t| t.rare_facts.literal_types.get(&span).copied())
    }

    /// Records the type of the argument the call at `call` passes to its
    /// parameter `param`, a parameter of a Novis method declared bare
    /// `callable` or `mixed`. See [`Self::bare_argument`].
    pub(crate) fn record_bare_argument(&mut self, call: Span, param: usize, ty: TypeId) {
        self.rare_facts.bare_arguments.insert((call, param), ty);
    }

    /// The type the call at `call` passes to parameter `param` of the Novis
    /// method it resolved to, where that parameter is declared bare
    /// `callable` or `mixed`. A single-value type is widened to its base.
    ///
    /// The editor reads it to write the type every caller passes
    /// (`rule:ide/a-code-action-writes-only-what-is-already-determined`), and
    /// no compile path does. One entry per argument at such a parameter, held
    /// for the compile.
    #[must_use]
    pub fn bare_argument(&self, call: Span, param: usize) -> Option<TypeId> {
        self.read(call, |t| {
            t.rare_facts.bare_arguments.get(&(call, param)).copied()
        })
    }
}

#[cfg(test)]
mod tests {
    use nvs_diagnostics::SourceMap;

    use super::*;

    fn span(n: u32) -> Span {
        let mut map = SourceMap::new();
        let file = map.add("t.nvs", "");
        Span::new(file, n, n + 1)
    }

    /// One entry is as wide as the widest variant, and the table holds one per recorded
    /// expression of every checked file. A call's resolution and a property's observer and
    /// guard are boxed, and so are a route link's facts, so the common entries stay small:
    /// 112 bytes, down from 448. A hooked property is now the widest variant.
    /// A call's resolution keeps its rare facts in a box of their own: its type-argument
    /// facts, the type an `extend` block adds a method to and a route's slots. Its argument
    /// slots are a shared list. Its label is built once and shared by every lowering. It is
    /// 232 bytes, down from about 380.
    /// A class's method map keeps a `MethodSig` in every bucket, empty or full, so its rare
    /// facts are boxed the same way (`RareSig`): 152 bytes, down from 248.
    #[test]
    #[cfg(target_pointer_width = "64")]
    fn an_entry_costs_a_bounded_number_of_bytes() {
        assert_eq!(std::mem::size_of::<ExprInfo>(), 112);
        assert_eq!(std::mem::size_of::<ResolvedCall>(), 232);
        assert_eq!(std::mem::size_of::<crate::signatures::MethodSig>(), 152);
    }

    #[test]
    fn an_empty_table_keeps_its_rare_fields_in_no_box() {
        assert_eq!(std::mem::size_of::<ExprTypeTable>(), 328);
        let mut table = ExprTypeTable::new();
        let ty = crate::ty::TypeInterner::new().int();
        let new = |ty| ExprInfo::New {
            class: QName::parse("Foo"),
            ctor: None,
            ty,
            keying: nvs_stdlib::registry::Keying::Chain,
        };
        table.record(span(1), new(ty));
        table.record(span(2), new(ty));
        table.record_type(span(2), ty);
        assert!(!table.is_plain_array(span(1)));
        assert!(table.rare_rows.0.is_none() && table.rare_facts.0.is_none());
        let mut program = ExprTypeTable::new();
        program.absorb(table.clone());
        assert!(program.rare_rows.0.is_none() && program.rare_facts.0.is_none());
        // A rare fact makes its box, and a merge into a table with none moves it.
        table.record_plain_array(span(3));
        program.absorb(table);
        assert!(program.is_plain_array(span(3)) && program.rare_rows.0.is_none());
        // Each merge appends the part's two entries.
        assert_eq!(program.len(), 4);
    }

    #[test]
    fn recording_and_looking_up_an_entry_round_trips() {
        let mut table = ExprTypeTable::new();
        let mut interner = crate::ty::TypeInterner::new();
        let ty = interner.int();
        table.record(
            span(0),
            ExprInfo::New {
                class: QName::parse("Foo"),
                ctor: None,
                ty,
                keying: nvs_stdlib::registry::Keying::Chain,
            },
        );
        assert!(matches!(
            table.lookup(span(0)),
            Some(ExprInfo::New { class, .. }) if class.as_str() == "Foo"
        ));
    }

    #[test]
    fn an_unrecorded_span_looks_up_to_nothing() {
        let table = ExprTypeTable::new();
        assert!(table.lookup(span(0)).is_none());
    }

    // The tests below drive the real `check_program` pipeline end to end,
    // rather than constructing an `ExprInfo` by hand — proving this module's
    // actual producer (`crate::expr::infer`) records the shape `nvs-ir`'s
    // consumer (next session's own widening) will read back.

    use nvs_diagnostics::Diagnostics;
    use nvs_hir::resolve_file;
    use nvs_syntax::ast::{ClassMemberKind, StmtKind};
    use nvs_syntax::parse_file;

    use crate::span_text;
    use crate::ty::TypeInterner;

    /// Parses `src`, checks it, and returns the table plus the span of `T`'s
    /// method `m`'s one and only statement's expression — the shape every
    /// fixture below uses to pin down exactly which `new`/call it means to
    /// inspect.
    fn check_and_find_expr_span(src: &str) -> (ExprTypeTable, Span) {
        let (exprs, span, diags) = check_fixture(src);
        assert!(!diags.has_errors(), "fixture failed to check: {diags:?}");
        (exprs, span)
    }

    /// [`check_and_find_expr_span`] without its "and it checked cleanly"
    /// assertion, for the one fixture whose whole point is the diagnostic.
    fn check_fixture(src: &str) -> (ExprTypeTable, Span, Diagnostics) {
        let mut map = SourceMap::new();
        let file = map.add("t.nvs", src);
        let mut diags = Diagnostics::new();
        let stmts = parse_file(map.file(file), &mut diags);
        assert!(!diags.has_errors(), "fixture failed to parse: {diags:?}");
        let module = resolve_file(&stmts, map.file(file), &mut diags);
        assert!(!diags.has_errors(), "fixture failed to resolve: {diags:?}");
        let mut interner = TypeInterner::new();
        let mut exprs = ExprTypeTable::new();
        crate::check_program(
            &[crate::ProgramFile {
                src: map.file(file),
                stmts: &stmts,
            }],
            &module,
            &mut interner,
            &mut exprs,
            &mut diags,
        );
        let src_file = map.file(file);
        let decl = stmts
            .iter()
            .find_map(|s| match &s.kind {
                StmtKind::ClassDecl(decl) if span_text(src_file, decl.name.span) == "T" => {
                    Some(decl)
                }
                _ => None,
            })
            .expect("fixture must declare a class `T`");
        let method = decl
            .members
            .iter()
            .find_map(|m| match &m.kind {
                ClassMemberKind::Method(method) if span_text(src_file, method.name) == "m" => {
                    Some(method)
                }
                _ => None,
            })
            .expect("`T` must declare a method `m`");
        let body = method.body.as_ref().expect("`m` must have a body");
        let stmt = body.stmts.first().expect("`m` must have one statement");
        let span = match &stmt.kind {
            StmtKind::Expr(e) => e.span,
            StmtKind::Return(Some(e)) => e.span,
            other => {
                panic!("fixture's statement must be a bare expression or return — got {other:?}")
            }
        };
        (exprs, span, diags)
    }

    #[test]
    fn a_new_with_a_constructor_records_the_resolved_call() {
        let (exprs, span) = check_and_find_expr_span(
            "<?nvs\nclass Foo {\n  function constructor(int $x) {}\n}\nclass T {\n  function m(): void {\n    new Foo(1);\n  }\n}\n",
        );
        let Some(ExprInfo::New { class, ctor, .. }) = exprs.lookup(span) else {
            panic!("expected a recorded `New` entry");
        };
        assert_eq!(class.to_string(), "Foo");
        let ctor = ctor.as_ref().expect("Foo declares a constructor");
        assert_eq!(&*ctor.method, "constructor");
        assert_eq!(ctor.param_tys.len(), 1);
    }

    #[test]
    fn a_new_with_no_constructor_records_no_resolved_ctor() {
        let (exprs, span) = check_and_find_expr_span(
            "<?nvs\nclass Foo {}\nclass T {\n  function m(): void {\n    new Foo();\n  }\n}\n",
        );
        let Some(ExprInfo::New { class, ctor, .. }) = exprs.lookup(span) else {
            panic!("expected a recorded `New` entry");
        };
        assert_eq!(class.to_string(), "Foo");
        assert!(ctor.is_none());
    }

    #[test]
    fn an_inherited_constructor_records_the_class_that_declares_it() {
        // `new Bar()` allocates a `Bar` and calls `Foo::constructor`. Naming
        // `Bar::constructor` instead leaves `nvs-codegen` looking for a
        // function the unit never compiled.
        let (exprs, span) = check_and_find_expr_span(
            "<?nvs\nclass Foo {\n  function constructor() {}\n}\nclass Bar extends Foo {}\nclass T {\n  function m(): void {\n    new Bar();\n  }\n}\n",
        );
        let Some(ExprInfo::New { class, ctor, .. }) = exprs.lookup(span) else {
            panic!("expected a recorded `New` entry");
        };
        assert_eq!(class.to_string(), "Bar");
        let ctor = ctor.as_ref().expect("Bar inherits a constructor");
        assert_eq!(ctor.class.to_string(), "Foo");
    }

    #[test]
    fn a_class_test_over_an_erased_subject_records_the_type_it_lowered() {
        let (exprs, span) = check_and_find_expr_span(
            "<?nvs\nclass Foo {}\nclass T {\n  function m(mixed $v): bool {\n    return $v is Foo;\n  }\n}\n",
        );
        assert!(
            matches!(exprs.lookup(span), Some(ExprInfo::TypeTest { .. })),
            "{:?}",
            exprs.lookup(span)
        );
    }

    /// A `Core` class a value can be an instance of is a written class name
    /// like any other: it resolves through the same namespace and import rules
    /// and is recorded in the same entry, so `nvs-ir` reads one shape and
    /// `nvs-codegen` relocates against the descriptor
    /// `nvs_stdlib::class_descriptors` publishes.
    #[test]
    fn a_core_class_on_the_right_of_is_records_a_type_test_like_any_other() {
        let (exprs, span) = check_and_find_expr_span(
            "<?nvs\nclass T {\n  function m(mixed $v): bool {\n    return $v is Core\\Time\\Date;\n  }\n}\n",
        );
        assert!(
            matches!(exprs.lookup(span), Some(ExprInfo::TypeTest { .. })),
            "{:?}",
            exprs.lookup(span)
        );
    }

    /// A value on the right of `is` that is not a `class<T>` records nothing
    /// *and* is refused where it is written: `rule:types/conversion` has no
    /// dynamic class names, so there is no entry for `nvs-ir` to read and no
    /// program that reaches it.
    #[test]
    fn a_value_on_the_right_of_is_that_names_no_class_records_nothing_and_is_refused() {
        let (exprs, span, diags) = check_fixture(
            "<?nvs\nclass Foo {}\nclass T {\n  function m(Foo $f, string $n): bool {\n    return $f is $n;\n  }\n}\n",
        );
        assert!(exprs.lookup(span).is_none());
        assert!(
            diags
                .iter()
                .any(|d| d.code == Some(nvs_diagnostics::code::E_DYNAMIC_CLASS_NAME)),
            "{diags:?}"
        );
    }

    #[test]
    fn a_static_call_records_the_resolved_call() {
        let (exprs, span) = check_and_find_expr_span(
            "<?nvs\nclass T {\n  static function make(): int { return 1; }\n  function m(): void {\n    self::make();\n  }\n}\n",
        );
        let Some(ExprInfo::Call(call)) = exprs.lookup(span) else {
            panic!("expected a recorded `Call` entry");
        };
        assert_eq!(call.class.to_string(), "T");
        assert_eq!(&*call.method, "make");
        assert!(call.param_tys.is_empty());
    }

    #[test]
    fn an_instance_method_call_records_the_resolved_call() {
        let (exprs, span) = check_and_find_expr_span(
            "<?nvs\nclass T {\n  function a(int $x): int { return $x; }\n  function m(): void {\n    $this->a(1);\n  }\n}\n",
        );
        let Some(ExprInfo::Call(call)) = exprs.lookup(span) else {
            panic!("expected a recorded `Call` entry");
        };
        assert_eq!(call.class.to_string(), "T");
        assert_eq!(&*call.method, "a");
        assert_eq!(call.param_tys.len(), 1);
    }

    /// `rule:types/callable-values`'s method reference names the member rather than
    /// calling it, so the same resolved facts are recorded under a variant a
    /// consumer cannot mistake for a call — see [`ExprInfo::CallableRef`].
    #[test]
    fn a_static_method_ref_records_the_resolved_target() {
        let (exprs, span) = check_and_find_expr_span(
            "<?nvs\nclass T {\n  static function make(int $x): int { return $x; }\n  function m(): callable {\n    return self::make;\n  }\n}\n",
        );
        let Some(ExprInfo::CallableRef(call)) = exprs.lookup(span) else {
            panic!("expected a recorded `CallableRef` entry");
        };
        assert_eq!(call.class.to_string(), "T");
        assert_eq!(&*call.method, "make");
        assert_eq!(call.param_tys.len(), 1);
        assert!(call.is_static);
        // `self::` forwards the caller's called class rather than setting one,
        // exactly as `self::make()` does — see `ResolvedCall::static_class`.
        assert!(call.static_class.is_none());
        // `(...)` is a sentinel, not an argument list: there is nothing to map.
        assert!(call.arg_slots.is_empty());
    }

    /// The other half of the same rule: an explicitly named class *sets* the
    /// called class, so `rule:types/callable-values`'s "late-bound, exactly like
    /// `static::class`" survives the reference.
    #[test]
    fn a_named_class_method_ref_records_its_static_class() {
        let (exprs, span) = check_and_find_expr_span(
            "<?nvs\nclass T {\n  static function make(): int { return 1; }\n  function m(): callable {\n    return T::make;\n  }\n}\n",
        );
        let Some(ExprInfo::CallableRef(call)) = exprs.lookup(span) else {
            panic!("expected a recorded `CallableRef` entry");
        };
        assert_eq!(
            call.static_class.as_ref().map(ToString::to_string),
            Some("T".to_owned())
        );
    }

    #[test]
    fn an_instance_method_ref_records_the_resolved_target() {
        let (exprs, span) = check_and_find_expr_span(
            "<?nvs\nclass T {\n  function a(int $x): int { return $x; }\n  function m(): callable {\n    return $this->a(...);\n  }\n}\n",
        );
        let Some(ExprInfo::CallableRef(call)) = exprs.lookup(span) else {
            panic!("expected a recorded `CallableRef` entry");
        };
        assert_eq!(call.class.to_string(), "T");
        assert_eq!(&*call.method, "a");
        assert!(!call.is_static);
    }

    /// `rule:types/type-test`'s `is callable(int): string` is answered by a
    /// marker class the tested signature names and the callables that conform
    /// to it, and the relation is `crate::expr::is_assignable`: this anonymous function
    /// declares a *wider* parameter than the test asks for, which is the
    /// direction a callable conversion makes sound, so it conforms.
    #[test]
    fn an_anon_fn_conforms_to_the_marker_of_every_signature_it_satisfies() {
        let (exprs, _span) = check_and_find_expr_span(
            "<?nvs\nclass T {\n  function m(mixed $v): bool {\n    return $v is callable(int): string;\n  }\n  function f(): callable {\n    return fn (mixed $n): string => \"x\";\n  }\n}\n",
        );
        assert_eq!(
            exprs.callable_sig_markers().collect::<Vec<_>>(),
            ["$callable(int): string"]
        );
        let conformance = exprs.callable_conformance().collect::<Vec<_>>();
        assert_eq!(conformance.len(), 1);
        assert_eq!(conformance[0].1, ["$callable(int): string"]);
    }

    /// The other half of the same relation, and why the marker is recorded
    /// whether or not anything satisfies it: an anonymous function returning the wrong
    /// type conforms to nothing, and the test still needs a descriptor to walk
    /// before it can answer `false`.
    #[test]
    fn an_anon_fn_whose_return_type_differs_conforms_to_no_marker() {
        let (exprs, _span) = check_and_find_expr_span(
            "<?nvs\nclass T {\n  function m(mixed $v): bool {\n    return $v is callable(int): string;\n  }\n  function f(): callable {\n    return fn (int $n): int => $n;\n  }\n}\n",
        );
        assert_eq!(
            exprs.callable_sig_markers().collect::<Vec<_>>(),
            ["$callable(int): string"]
        );
        assert_eq!(exprs.callable_conformance().count(), 0);
    }

    /// A callable carries its callee with it, so the one receiver `rule:types/erased-member-access`
    /// defers to run time has nothing to defer *to* — it is refused where it is
    /// written and records nothing, which is what makes "no entry on a
    /// method reference's span" mean "this program did not compile".
    #[test]
    fn a_method_ref_on_a_mixed_receiver_records_nothing_and_is_refused() {
        let (exprs, span, diags) = check_fixture(
            "<?nvs\nclass T {\n  function m(mixed $o): callable {\n    return $o->a(...);\n  }\n}\n",
        );
        assert!(exprs.lookup(span).is_none());
        assert!(
            diags
                .iter()
                .any(|d| d.code == Some(nvs_diagnostics::code::E_METHOD_REF_ERASED_RECEIVER)),
            "{diags:?}"
        );
    }

    #[test]
    fn a_property_access_through_a_known_class_records_the_resolved_property() {
        let (exprs, span) = check_and_find_expr_span(
            "<?nvs\nclass T {\n  public int $count = 0;\n  function m(): int {\n    return $this->count;\n  }\n}\n",
        );
        let Some(ExprInfo::Property { class, name, .. }) = exprs.lookup(span) else {
            panic!("expected a recorded `Property` entry");
        };
        assert_eq!(class.to_string(), "T");
        assert_eq!(&**name, "count");
    }

    /// `rule:classes/property-hooks`: a property that declares a hook records
    /// [`ExprInfo::HookedProperty`] *instead of* [`ExprInfo::Property`], so a
    /// consumer that only knows the latter cannot lower a hooked access as a
    /// plain field touch by accident. Both accessor labels ride along, since
    /// the same entry answers a read and a write.
    #[test]
    fn a_hooked_property_access_records_its_accessors_instead_of_the_slot() {
        let (exprs, span) = check_and_find_expr_span(concat!(
            "<?nvs\nclass T {\n",
            "  public int $hits;\n",
            "  public int $doubled { get => $this->hits * 2; set(int $v) { $this->hits = $v; } }\n",
            "  function constructor(int $hits) { $this->hits = $hits; }\n",
            "  function m(): int { return $this->doubled; }\n}\n",
        ));
        let Some(ExprInfo::HookedProperty {
            class,
            name,
            get,
            set,
            ..
        }) = exprs.lookup(span)
        else {
            panic!("expected a recorded `HookedProperty` entry");
        };
        assert_eq!(class.to_string(), "T");
        assert_eq!(&**name, "doubled");
        assert_eq!(get.as_deref(), Some("T::$doubled::get"));
        assert_eq!(set.as_deref(), Some("T::$doubled::set"));
    }

    /// The one place a hooked property is *not* a call: inside its own hooks,
    /// where `$this->p` is the backing slot. Without this the `get` hook
    /// below would call itself forever.
    #[test]
    fn a_hooked_property_read_inside_its_own_hook_records_the_plain_slot() {
        let (exprs, _span) = check_and_find_expr_span(concat!(
            "<?nvs\nclass T {\n",
            "  public int $n { get => $this->n + 1; }\n",
            "  function constructor() { $this->n = 0; }\n",
            "  function m(): int { return 0; }\n}\n",
        ));
        // The hook body's own `$this->n` is the plain slot. The constructor's
        // write is the one hooked access, outside the hook.
        let hooked = exprs
            .infos()
            .filter(|e| matches!(e, ExprInfo::HookedProperty { .. }))
            .count();
        let plain = exprs
            .infos()
            .filter(|e| matches!(e, ExprInfo::Property { name, .. } if &**name == "n"))
            .count();
        assert_eq!((hooked, plain), (1, 1));
    }

    /// The two classes of `Box|Circle` used by the union fixtures below. Both
    /// declare `$name` and `label()`, and neither is related to the other.
    const UNION_CLASSES: &str = concat!(
        "<?nvs\nclass Box {\n  public string $name = \"box\";\n",
        "  function label(): string { return \"b\"; }\n}\n",
        "class Circle {\n  public string $name = \"circle\";\n",
        "  function label(): string { return \"c\"; }\n}\n",
    );

    /// `rule:types/a-member-every-class-of-a-union-declares`: a read through
    /// `Box|Circle` records one arm per class, in the union's order, and each
    /// arm is the record a read through that class alone makes.
    #[test]
    fn a_property_read_through_a_union_records_one_arm_per_class() {
        let (exprs, span) = check_and_find_expr_span(&format!(
            "{UNION_CLASSES}class T {{\n  function m(Box|Circle $s): string {{\n    return \
             $s->name;\n  }}\n}}\n"
        ));
        let Some(ExprInfo::UnionMember { arms }) = exprs.lookup(span) else {
            panic!(
                "expected a union member record, got {:?}",
                exprs.lookup(span)
            );
        };
        let classes: Vec<String> = arms.iter().map(|(class, _)| class.to_string()).collect();
        assert_eq!(classes, ["Box", "Circle"]);
        for (class, arm) in arms {
            assert!(
                matches!(arm, ExprInfo::Property { class: owner, name, .. } if owner == class && &**name == "name"),
                "{arm:?}"
            );
        }
    }

    /// The call through the same union records each class's own call, so each
    /// arm names the method that class declares.
    #[test]
    fn a_method_call_through_a_union_records_each_class_call() {
        let (exprs, span) = check_and_find_expr_span(&format!(
            "{UNION_CLASSES}class T {{\n  function m(Box|Circle $s): string {{\n    return \
             $s->label();\n  }}\n}}\n"
        ));
        let Some(ExprInfo::UnionMember { arms }) = exprs.lookup(span) else {
            panic!(
                "expected a union member record, got {:?}",
                exprs.lookup(span)
            );
        };
        let targets: Vec<String> = arms
            .iter()
            .map(|(_, arm)| match arm {
                ExprInfo::Call(call) => format!("{}::{}", call.class, call.method),
                other => panic!("expected a call, got {other:?}"),
            })
            .collect();
        assert_eq!(targets, ["Box::label", "Circle::label"]);
    }

    /// A shape receiver has no declaring class either, but it does have a
    /// layout: `rule:types/erased-member-access`'s field read resolves to the field's position in
    /// the shape's *sorted* list, which is why `path` is slot 1 of
    /// `{path, message}` rather than slot 0.
    #[test]
    fn a_property_access_through_a_shape_receiver_records_its_slot() {
        let (exprs, span) = check_and_find_expr_span(
            "<?nvs\nclass T {\n  function m({path: string, message: string} $i): string {\n    return $i->path;\n  }\n}\n",
        );
        assert!(matches!(
            exprs.lookup(span),
            Some(ExprInfo::ShapeProperty { slot: 1, .. })
        ));
    }

    /// `rule:types/shape-type`'s optional field under a `??`: absence has an
    /// answer there, so the read is marked guarded and the entry says so. The
    /// span the helper hands back is the whole `??`, so the access is found by
    /// its variant instead.
    #[test]
    fn a_guarded_read_of_an_optional_field_records_it_as_guarded() {
        let (exprs, _span) = check_and_find_expr_span(
            "<?nvs\nclass T {\n  function m({a?: int} $p): int {\n    return $p->a ?? 0;\n  }\n}\n",
        );
        let entry = exprs
            .infos()
            .find(|e| matches!(e, ExprInfo::ShapeProperty { .. }))
            .expect("expected a recorded `ShapeProperty` entry");
        let ExprInfo::ShapeProperty { name, guarded, .. } = entry else {
            unreachable!("filtered to that variant")
        };
        assert_eq!((name.as_str(), *guarded), ("a", true));
    }

    /// The other half, and the one that says the bit is about *optionality*
    /// rather than about the `??`: a required field is proven present, so the
    /// same spelling over one leaves the read unguarded and `nvs-ir` keeps the
    /// throwing fetch.
    #[test]
    fn a_read_of_a_required_field_under_a_coalesce_is_not_guarded() {
        let (exprs, _span) = check_and_find_expr_span(
            "<?nvs\nclass T {\n  function m({a: int} $p): int {\n    return $p->a ?? 0;\n  }\n}\n",
        );
        assert!(
            exprs
                .infos()
                .any(|e| matches!(e, ExprInfo::ShapeProperty { guarded: false, .. })),
            "a required field's read must not be marked guarded"
        );
    }

    /// A name the shape does not list is erased exactly like a plain `object`
    /// receiver: `rule:types/erased-member-access` answers `mixed` and hints no slot, since whether
    /// the field is there at all is a runtime question. The name is still
    /// recorded — it is what the fetch is keyed on.
    #[test]
    fn a_property_access_naming_a_field_the_shape_lacks_records_the_name_alone() {
        let (exprs, span) = check_and_find_expr_span(
            "<?nvs\nclass T {\n  function m({path: string} $i): mixed {\n    return $i->nope;\n  }\n}\n",
        );
        let Some(ExprInfo::ShapeProperty { name, slot, .. }) = exprs.lookup(span) else {
            panic!("expected a recorded `ShapeProperty` entry");
        };
        assert_eq!((name.as_str(), *slot), ("nope", 0));
    }

    /// A plain `object`-typed receiver erases per `rule:types/erased-member-access` — there is no
    /// declaring class to record and no layout to hint from, so what is
    /// recorded is the written name and nothing else, which is exactly what
    /// the runtime fetch needs.
    #[test]
    fn a_property_access_through_a_plain_object_receiver_records_the_name_alone() {
        let (exprs, span) = check_and_find_expr_span(
            "<?nvs\nclass T {\n  function m(object $o): mixed {\n    return $o->x;\n  }\n}\n",
        );
        let Some(ExprInfo::ShapeProperty { name, slot, .. }) = exprs.lookup(span) else {
            panic!("expected a recorded `ShapeProperty` entry");
        };
        assert_eq!((name.as_str(), *slot), ("x", 0));
    }

    #[test]
    fn an_array_index_through_a_known_element_type_records_the_element_type() {
        let (exprs, span) = check_and_find_expr_span(
            "<?nvs\nclass T {\n  function m(array<int> $a): int {\n    return $a[0];\n  }\n}\n",
        );
        // The recorded `elem_ty` is a `TypeId` from `check_and_find_expr_span`'s
        // own internal interner, which it doesn't hand back — same reason the
        // `Property` test just above doesn't inspect its own `ty` field
        // either, only `class`/`name`. Matching the variant at all is what
        // proves `check_expr`'s `Index` arm actually resolved and recorded
        // something, rather than falling through to the `mixed`-erased case.
        assert!(matches!(exprs.lookup(span), Some(ExprInfo::Index { .. })));
    }

    /// An array subscript through a `mixed`-erased base is `rule:types/erased-member-access`'s
    /// deferral rather than a refusal: the entry is recorded with a `mixed`
    /// element type, and `nvs-ir` reads the base's *representation* to pick
    /// the tag-asking read (`nvs_ir::Helper::ValueIndexGet`) over the
    /// statically typed one. Nothing is diagnosed, because there is nothing
    /// the declared type could have answered.
    ///
    /// The base is a `mixed` parameter rather than the unannotated class
    /// constant this fixture used to reach for: a constant with no annotation
    /// now reads at the type of the value it folded to
    /// ([`crate::signatures::ConstSig`]), so `T::UNTYPED[0]` over `= 1` is an
    /// `int` subscript and belongs to the test below instead.
    #[test]
    fn an_array_index_through_a_mixed_base_defers_to_the_tag() {
        let (exprs, span, diags) = check_fixture(
            "<?nvs\nclass T {\n  function m(mixed $m): mixed {\n    return $m[0];\n  }\n}\n",
        );
        assert!(matches!(exprs.lookup(span), Some(ExprInfo::Index { .. })));
        assert_eq!(diags.iter().count(), 0);
    }

    /// The other side of that bound: a base whose *declared* type already
    /// answers "there is no array here" keeps `E0482` where it is written,
    /// because the deferral is what `mixed` is for and a type that has
    /// answered the question does not get to ask it again at run time.
    #[test]
    fn an_array_index_through_a_scalar_base_is_still_refused() {
        let (exprs, span, diags) = check_fixture(
            "<?nvs\nclass T {\n  function m(int $n): mixed {\n    return $n[0];\n  }\n}\n",
        );
        assert!(exprs.lookup(span).is_none());
        assert_eq!(diags.iter().count(), 1);
        assert_eq!(
            diags.iter().next().and_then(|d| d.code.as_ref()),
            Some(&nvs_diagnostics::code::E_SUBSCRIPT_ON_NON_ARRAY)
        );
    }
}
