//! `rule:types/anonymous-function`'s anonymous functions, lowered to an object of a synthesized class with one field per capture.
//!
//! Part of [`super`]'s one `impl Lowering`, split across this directory so a
//! session editing one area does not carry the rest in context. The methods
//! are `pub(crate)` so they reach across these modules and no further, which
//! is the reach a single-file `lower` would give them.

use super::*;

/// The [`Env`] name a generator's `advance()`/`current()` frame holds its own
/// receiver — the state object — under. Present so the ordinary exit sweep
/// ([`Lowering::release_all_locals`]) and every landing block release it
/// without a special case; excluded from spilling, since a field of the state
/// object pointing at the state object is a cycle with nothing to say.
/// The reserved `Env` name a callable's `invoke` binds its own captured-
/// environment object under — the receiver, so that
/// [`Lowering::release_all_locals`] releases it at every exit with no
/// callable-specific cleanup path. `#` cannot appear in an Novis identifier, so
/// it can never collide with a capture or a parameter.
pub(crate) const FN_SELF: &str = "fn#self";

/// One anonymous function met while lowering a body, waiting for its own function
/// to be built — see [`lower_anon_fn`].
///
/// Shares its [`FnExpr`] with the tree: the literal is an `Arc` in
/// `ExprKind::Fn`, so keeping it here takes a count and copies no subtree. A
/// borrow would have to live as long as [`Lowering`]'s own lifetime parameter,
/// which every `lower_expr` call site would then thread.
pub(crate) struct PendingAnonFn {
    /// The environment class's label.
    pub(crate) class: String,
    /// The literal itself.
    pub(crate) fn_expr: std::sync::Arc<FnExpr>,
    /// Every captured binding, in the order `nvs_types` recorded it — which
    /// is the field order of the class above, so the two sides agree by
    /// construction rather than by both sorting the same way.
    pub(crate) captures: Vec<(String, Ty)>,
    /// What the body produces.
    pub(crate) ret: Ty,
    /// The label of the class the body's `$this` was checked against, or
    /// `None` for an anonymous function that does not use `$this`. It becomes the `this`
    /// slot's [`crate::ir::Class::field_classes`] entry, which is what
    /// `nvs_runtime::callable::bind_callable` tests a new `$this` against.
    pub(crate) this_class: Option<String>,
    /// Where the literal was written. The key `nvs_types::ExprTypeTable`
    /// recorded this anonymous function's `callable(...)` conformance under, and the only
    /// one both sides hold: the class label above is this crate's own name for
    /// the site and never reaches the checker.
    pub(crate) span: Span,
}

/// The [`FN_PARAM_TAGS`] word for `fn_expr` — one nibble per declared
/// parameter, in declaration order, least significant first.
///
/// Read at the *literal*, where the declared types are still in hand, and
/// stored in the object the literal builds; that constant owns the encoding
/// and why the object carries it at all. This half is the *lowering* of each
/// declared type — the packing itself is [`super::pack_param_tags`], shared
/// with the method row `nvs-codegen` writes for the same reader.
///
/// # Panics
///
/// Reading each parameter through [`callable_param_ty`], exactly as
/// [`lower_anon_fn`] reads the same list.
pub(crate) fn param_tags_word(
    fn_expr: &FnExpr,
    exprs: &ExprTypeTable,
    checked_types: &TypeInterner,
) -> i64 {
    let word = super::pack_param_tags(
        fn_expr
            .params
            .iter()
            .map(|p| callable_param_ty(p, exprs, checked_types).0),
    );
    // A sixteenth parameter puts a nibble in the sign bit. The slot holds the
    // same 64 bits whichever way they are read, and the reader takes them
    // apart nibble by nibble.
    i64::from_ne_bytes(word.to_ne_bytes())
}

/// Lowers every pending anonymous function, and every anonymous function
/// *those* bodies contain, to exhaustion — then every [`PendingCallable`] met
/// along the way.
///
/// The two travel together because an anonymous function's body may write a
/// method reference and a thunk body may not write anything at all: draining the
/// anonymous functions first is what makes `callables` complete by the time the second
/// loop starts, so neither list needs a second pass.
pub(crate) fn drain_anon_fns(
    mut pending: Vec<PendingAnonFn>,
    mut callables: Vec<PendingCallable>,
    src: &SourceFile,
    exprs: &ExprTypeTable,
    checked_types: &TypeInterner,
    enums: &EnumTable,
) -> (Vec<Function>, Vec<crate::ir::Class>) {
    let mut functions = Vec::new();
    let mut classes = Vec::new();
    while let Some(next) = pending.pop() {
        let (function, synthesized, more, more_callables) =
            lower_anon_fn(&next, src, exprs, checked_types, enums);
        functions.push(function);
        classes.extend(synthesized);
        pending.extend(more);
        callables.extend(more_callables);
    }
    for next in &callables {
        let (function, synthesized) = lower_callable(next, src, exprs, checked_types, enums);
        functions.push(function);
        classes.extend(synthesized);
    }
    (functions, classes)
}

/// Lowers one anonymous function's body to the `invoke` method of its own
/// captured-environment class — `rule:types/anonymous-function` and
/// `rule:types/implicit-capture`.
///
/// # The representation
///
/// A callable **is an object**, of a class with no source declaration: one
/// field per captured binding, one method, no supertypes. That is the whole
/// design, and it is a reuse decision rather than a new mechanism —
/// refcounting, field slots, class descriptors and the indirect call through
/// [`nvs_runtime::nvs_class_method`] all already exist for ordinary objects,
/// and a callable needs exactly those and nothing else. The alternative, a
/// dedicated code-pointer-plus-environment header, would be a second
/// refcounted heap shape for the runtime to know about, a second thing
/// `nvs_runtime::object::dismantle` has to sweep, and a second call path in
/// `nvs-codegen` — for no capability the object shape does not already have.
///
/// The cost is stated rather than hidden: one heap allocation per evaluation
/// of an anonymous function, plus one 16-byte slot per captured binding, plus a
/// method-table lookup per call through it. An anonymous function that captures nothing
/// still allocates; folding that case to a shared singleton is a real
/// optimisation, and deliberately not taken here, because the allocation is
/// what makes every callable value uniform for the caller.
///
/// The receiver is parameter 0, exactly as it is for a declared method, so
/// the callable's own environment reaches its body through the same
/// [`InstKind::Param`] any method's `$this` does — and calling one is an
/// ordinary Novis method call at the ABI level, which is what lets a native
/// `Core` member invoke a callable with no callable-specific entry point.
///
/// # Ownership
///
/// The literal site retains every capture it stores, so the environment
/// object owns one reference per field for as long as it lives; `invoke`
/// retains again when it reads one back into a local, and
/// [`Lowering::release_all_locals`] pays that back at every exit. The
/// receiver is bound in `Env` under [`FN_SELF`] for exactly that reason: a
/// callee owns its parameters, and putting it in `Env` is what makes the
/// existing sweep release it rather than needing a callable-specific one.
///
/// # Panics
///
/// Panics naming the shape for an anonymous function the checker recorded no
/// [`ExprInfo::AnonFn`] for, and for a parameter with no declared type.
///
/// The assert on an `inout $x` parameter is an internal-consistency check rather
/// than a gap: `callable` carries no parameter list for a call site to read
/// (`rule:types/callable-is-the-only-function-type`), so `nvs_types::expr::calls` refuses one as `E0493` and
/// nothing that reaches here declares one.
///
/// # Returns
///
/// The environment class first, then one per `rule:types/anonymous-object` anonymous object the
/// body wrote — [`Lowering::shapes`], which has nowhere else to travel.
pub(crate) fn lower_anon_fn(
    pending: &PendingAnonFn,
    src: &SourceFile,
    exprs: &ExprTypeTable,
    checked_types: &TypeInterner,
    enums: &EnumTable,
) -> (
    Function,
    Vec<crate::ir::Class>,
    Vec<PendingAnonFn>,
    Vec<PendingCallable>,
) {
    let PendingAnonFn {
        class,
        fn_expr,
        captures,
        ret,
        this_class,
        span,
    } = pending;
    let label = super::member_label(class, FN_INVOKE);
    let mut low = Lowering::of_method(&label, src, *ret, exprs, checked_types, enums);
    let entry = low.new_block();
    let mut cur = entry;

    let (self_v, _) = low.emit(entry, Ty::Object, InstKind::Param(0));
    let mut env = Env::default();
    env.bind(FN_SELF, (self_v, Ty::Object));
    let mut param_tys = vec![Ty::Object];

    // The captures first, so a parameter of the same name — which shadows one,
    // per `nvs_types::expr::calls::check_anon_fn` — overwrites it rather than the
    // other way round.
    for (name, ty) in captures {
        let (v, _) = low.emit(
            entry,
            *ty,
            InstKind::FieldGet {
                object: self_v,
                class: class.as_str().into(),
                field: name.as_str().into(),
            },
        );
        if ty.is_refcounted() {
            low.emit_retain(entry, v);
        }
        // A captured `$this` is this frame's receiver: a `self::m()` call to
        // an instance method with no body dispatches on its class, through
        // `Lowering::lsb`, as it does in the method that made the anonymous function.
        if name == "this" {
            low.this = Some(v);
        }
        env.bind(name, (v, *ty));
    }

    // Every parameter is bound in `entry` — `InstKind::Param` is an
    // entry-block instruction — and the class checks run afterwards, from
    // `cur`, so that each one's throw path sees the *whole* parameter list in
    // `env` and releases the frame rather than the prefix bound so far.
    let mut class_checks: Vec<(usize, ValueId, String, Span)> = Vec::new();
    // What a bare `callable` call checks each argument against, from the
    // `invoke` row (`rule:types/callable-signature`).
    let mut declared = Vec::with_capacity(fn_expr.params.len());
    for (i, p) in fn_expr.params.iter().enumerate() {
        assert!(
            !p.inout,
            "an anonymous function with an `inout $x` parameter reached lowering: its type is \
             `callable` and carries no parameter list, so there is no call site that could \
             know to stage the cell — `nvs_types::expr::calls` refuses this where it is \
             written, as `E0493`"
        );
        let (ty, class, ty_span) = callable_param_ty(p, exprs, checked_types);
        declared.push(
            match &p.ty {
                Some(decl_ty) => exprs.declared_ty(decl_ty.span),
                None => exprs.declared_ty(p.name),
            }
            .filter(|_| !p.variadic && !p.covariant),
        );
        let index = u32::try_from(i + 1).expect("far more parameters than a call could ever take");
        let pname = strip_sigil(span_text(src, p.name)).to_owned();
        let (v, _) = low.emit(entry, ty, InstKind::Param(index));
        if let Some(class) = class {
            class_checks.push((i, v, class, ty_span));
        }
        env.bind(&pname, (v, ty));
        param_tys.push(ty);
    }
    // The entry poll, once the captures and every parameter are bound, so a
    // stop here releases them (`rule:errors/stack-depth`).
    low.emit_safepoint(entry, &env);
    for (i, value, class, span) in class_checks {
        cur = check_param_class(&mut low, cur, i, value, &class, span, &mut env);
    }

    match &fn_expr.body {
        // An expression body is an implicit `return` (`rule:types/anonymous-function`), lowered
        // through the same path `StmtKind::Return` uses: retain if the value
        // is a borrowed read, release the frame's locals, return. A body that
        // is a `void` call, as in `fn (): void => Log::write($line)`, has no
        // value: the id `lower_expr` hands back for it is defined by nothing,
        // so the frame returns nothing, exactly as a block body does.
        FnBody::Expr(body) => {
            let (v, ty) = low.lower_expr(body, Some(*ret), &mut env, &mut cur);
            if ty.is_refcounted() && low.sole_operand_borrowed(body) {
                low.emit_retain(cur, v);
            }
            low.release_all_locals(cur, &env, None);
            let value = (ty != Ty::Void).then_some(v);
            low.seal(cur, Terminator::Return(value));
        }
        FnBody::Block(block) => {
            low.lower_stmts(&block.stmts, &mut cur, &mut env);
            if !low.is_terminated(cur) {
                low.release_all_locals(cur, &env, None);
                low.seal(cur, Terminator::Return(None));
            }
        }
    }

    let more = std::mem::take(&mut low.anon_fns);
    // `rule:types/callable-values`'s `(...)` written inside an anonymous function's body has the same nowhere
    // else to go — see `Lowering::callables`.
    let more_callables = std::mem::take(&mut low.callables);
    // An anonymous object written *inside* an anonymous function's body synthesizes its class
    // here rather than in the enclosing function, so it rides out beside the
    // environment class — see `Lowering::shapes`.
    let shapes = std::mem::take(&mut low.shapes);
    let own_entry_loops = std::mem::take(&mut low.own_entry_loops);
    let form_candidates = std::mem::take(&mut low.form_candidates);
    let form_infos = std::mem::take(&mut low.form_infos);
    // The frame label is this function's name, so the two share one string.
    let fn_name = std::sync::Arc::clone(&low.fn_label);
    let (blocks, stmt_spans, edge_spans, debug_slots, debug_catches) = low.finish();
    (
        Function {
            name: fn_name,
            params: param_tys,
            ret: *ret,
            blocks,
            entry,
            stmt_spans,
            edge_spans,
            debug_slots,
            debug_catches,
            own_entry_loops,
            form_candidates,
            form_infos,
            stub: None,
            param_checks: crate::ir::ParamChecks {
                pending: declared,
                ..crate::ir::ParamChecks::default()
            },
            debug_returns_secret: super::may_return_secret(fn_expr.return_type.as_ref()),
        },
        std::iter::once(crate::ir::Class {
            label: class.clone(),
            // `FN_ARITY` first and `FN_PARAM_TAGS` second, always — a native
            // caller reads both by index, not by name, so a capture's slot is
            // its position in this list plus two. See those constants.
            fields: [FN_ARITY.to_owned(), FN_PARAM_TAGS.to_owned()]
                .into_iter()
                .chain(captures.iter().map(|(n, _)| n.clone()))
                .collect(),
            // A callable's environment is never a `SlotSet` receiver: it has no
            // shape type and no erased view reaches it. See `ir::Class`.
            field_reprs: Vec::new(),
            secret_fields: Vec::new(),
            secret_returns: Vec::new(),
            // Left empty on `secret_fields`' terms: a capture is not a declared
            // property, so no keyword decided either bit — and an unreachable
            // slot reading as unreadable is the direction `field_is_public`
            // wants.
            public_fields: Vec::new(),
            protected_fields: Vec::new(),
            readonly_fields: Vec::new(),
            lateinit_fields: Vec::new(),
            constants: Vec::new(),
            attributes: Vec::new(),
            // And for the same reason again: a capture's type was written on
            // the variable it closes over, not on a property declaration.
            field_types: Vec::new(),
            // Only the `this` slot names a class: the one a rebind's new
            // `$this` must be an instance of, because the body reads it at
            // that class's layout. Every other slot is `None`, and an anonymous function
            // that does not use `$this` leaves the list empty.
            field_classes: match this_class {
                Some(label) => [None, None]
                    .into_iter()
                    .chain(
                        captures
                            .iter()
                            .map(|(n, _)| (n == "this").then(|| vec![label.as_str().into()])),
                    )
                    .collect(),
                None => Vec::new(),
            },
            // A capture's type was written on the variable, so there is no
            // declared type to check beyond the `this` slot's class above.
            field_checks: Vec::new(),
            // The marker `rule:types/callable-values`'s `$x is callable`
            // walks for — see `super::CALLABLE_MARKER` — and one more per
            // written signature this literal satisfies, which is the same walk
            // one step more specific. The checker decided the second set,
            // keyed by this literal's span; `nvs_types::callables` is why.
            conforms: std::iter::once(super::CALLABLE_MARKER.to_owned())
                .chain(exprs.callable_markers_at(*span).iter().cloned())
                .collect(),
            // Public: a callable's environment class is unspellable, so nothing
            // can name this member at all except the runtime's own call path.
            // Neither parameter roster is filled either: the body is the
            // literal's, and the row is synthesized —
            // `nvs_types::layout::ClassLayout::methods`' empty case.
            methods: vec![(
                FN_INVOKE.into(),
                class.as_str().into(),
                true,
                false,
                [].into(),
                [].into(),
            )],
            // Nor a property to hook: every slot is a capture.
            hooks: Vec::new(),
            // An anonymous function is not a declaration and carries no attribute, and
            // every one of its slots is written by the factory that builds it.
            codec: Vec::new(),
            db_codec: Vec::new(),
            ctor_arity: 0,
            defaults: Vec::new(),
            // What `nvs_runtime::ClassDesc::is_callable` answers with, and the
            // one test `call_callable` and `rule:classes/graph-copy`'s walk
            // make: the `invoke` above is a method name a program may also
            // declare, so neither reader may look for it.
            is_callable: true,
            no_instances: false,
            parent: None,
        })
        .chain(shapes)
        .collect(),
        more,
        more_callables,
    )
}

/// The class an annotation names and a run-time test can compare against, or
/// `None` where nothing can check it. The same question is asked by a callable
/// parameter's entry check below and by
/// [`Lowering::lower_checked_downcast`](super::Lowering::lower_checked_downcast),
/// `rule:types/unions-and-mixed`'s checked way out of `mixed`. `nvs_types` refuses the `None`
/// case at the conversion (`E0711`), so the downcast's `None` is a
/// conversion this crate has no lowering for rather than a shape it declines.
///
/// The declaration has to be a class *name* and nothing wider: `object`, a
/// shape and `?C` alike erase to a representation that names no class — a `?C`
/// through [`Ty::Tagged`], which is why the nullable spelling still accepts
/// anything an object-or-null slot can hold. See
/// [`super::param_tag_nibble`] for the four-bit half of the same question.
///
/// A `Core` class answers on the same terms as a declared one, for the roster
/// `nvs_types::expr::testable_core_class` holds: a registered class with
/// instances, whose descriptor is the process-wide one
/// `nvs_stdlib::class_descriptors` publishes and `nvs_codegen`'s
/// `emit_class_test` relocates against, or a namespaced exception class, which
/// `nvs_types::layout` lays into the unit's own table like any other. Asking
/// that one predicate rather than restating the roster is what keeps this pass
/// and the checker from disagreeing about which names have a descriptor. A
/// `Core` **namespace** class is on neither table and answers `None`, which the
/// checker has already refused at the conversion.
///
/// `Core\Html\Markup` is on the roster and reaches this function, and the lift
/// is unaffected: `rule:core-classes/html-auto-escape` admits a `string` given as a
/// string literal and nothing computed, so a lift's operand is a [`Ty::Str`] and only a
/// [`Ty::Tagged`] one takes the downcast arm.
pub(crate) fn declared_class(
    ty: &Type,
    exprs: &ExprTypeTable,
    checked_types: &TypeInterner,
) -> Option<String> {
    let id = exprs.declared_ty(ty.span)?;
    match checked_types.get(id) {
        // `QName` is destructured here rather than passed on: `nvs-hir` is a
        // dev-dependency of this crate, so a helper naming the type in its
        // signature would not compile.
        CheckedTy::Class(qname, _)
            if !qname.is_core() || nvs_types::expr::testable_core_class(qname) =>
        {
            Some(qname.to_string())
        }
        _ => None,
    }
}

/// The class check one class-declared callable parameter runs at the body's
/// first block, returning the block the body continues in.
///
/// `nvs_runtime::callable::check_param_tags` compares representations, and a
/// four-bit nibble has no room for a class label, so every class name arrives
/// as the same "an object" — a lie a named-class binding then reads and writes
/// at a *fixed offset*, which is a type confusion rather than a wrong answer.
/// `rule:types/callable-signature` says why the
/// callable's entry is the boundary that pays: one
/// `nvs_runtime::object::NvsObj::is_instance_of` per class-declared parameter
/// per call, in the one position nothing else looked, rather than a name-keyed
/// fetch at every named-class property access in every program.
///
/// The refusal is the sentence `check_param_tags` already writes, with the
/// declared class where a representation would be. What arrived is *not*
/// named: no IR instruction reads an object's class name — the runtime's
/// `nvs_object_class_name` has no [`InstKind`] wrapping it — and adding one to
/// widen a message is a new value shape for a diagnostic's sake. The rule
/// names that as the message's known limit.
fn check_param_class(
    low: &mut Lowering<'_>,
    cur: BlockId,
    index: usize,
    value: ValueId,
    class: &str,
    span: Span,
    env: &mut Env,
) -> BlockId {
    // An anonymous function's body has no enclosing statement of its own, so the
    // parameter's annotation is what `Lowering::source` reads — the anonymous function's
    // own line, rather than the file's first — for the carrier a throw here
    // hands the raise and for `Lowering::frame_label` alike.
    low.cur_stmt_span = span;
    let (is_instance, _) = low.emit(
        cur,
        Ty::Bool,
        InstKind::ClassTest {
            value,
            class: TestedClass::Named(class.to_owned()),
        },
    );
    let body = low.new_block();
    let refused = low.new_block();
    let body_edge = low.ids.next_edge(span);
    let refused_edge = low.ids.next_edge(span);
    low.seal(
        cur,
        Terminator::Branch {
            cond: is_instance,
            then_block: body,
            then_edge: body_edge,
            else_block: refused,
            else_edge: refused_edge,
        },
    );
    let (message, _) = low.emit(
        refused,
        Ty::Str,
        InstKind::ConstStr(format!(
            "argument {} to a `callable` must be of type {class}, another class given",
            index + 1
        )),
    );
    // Argument 2 is the `{previous}` bag flattened to its own `null` default,
    // widened into the `Ty::Tagged` slot the option's `Throwable|null` erases
    // to — the same list `Lowering::lower_match`'s unmatched throw builds by
    // hand, and for the same reason.
    let (absent, _) = low.emit(refused, Ty::Null, InstKind::ConstNull);
    let absent = low.coerce(refused, absent, Ty::Null, Ty::Tagged, env);
    let (exception, _) = low.emit_fallible(
        refused,
        Ty::Object,
        InstKind::New {
            class: "LogicError".into(),
            ctor: Some(THROWABLE_CTOR.into()),
            args: crate::ir::Args::from([message, absent]),
        },
        env,
    );
    let source = low.throw_source(refused);
    let landing = low.landing_block(env);
    low.seal(
        refused,
        Terminator::Throw {
            value: exception,
            source,
            landing,
        },
    );
    body
}

/// The reserved field an **instance** method reference's object holds its
/// target's receiver under — `$obj->method(...)` and the `self::method(...)`
/// spelling of a non-`static` member alike
/// (`rule:types/callable-values`).
///
/// Absent from a static target's class, which has nothing to remember: its
/// called class is a compile-time constant the thunk materializes for itself.
/// Named like [`FN_ARITY`] so no declaration can collide with it, and placed
/// **last** so a native reader's slot arithmetic over the reserved fields
/// ahead of it — [`FN_ARITY`], [`FN_PARAM_TAGS`] and
/// [`FN_PARAM_NAMES`](crate::lower::FN_PARAM_NAMES) — is the one those
/// constants already state. Nothing reads this field by index: the thunk
/// reads it by name, so a reserved field placed in front of it costs a
/// sentence here and no code anywhere.
pub(crate) const FCC_RECV: &str = "fcc#recv";

/// The field a `$cls::f(...)` method reference stores the descriptor `$cls`
/// held in, for its thunk to dispatch on. It is placed last for [`FCC_RECV`]'s
/// reason, and the two never share an object: that target is always `static`.
pub(crate) const FCC_DESC: &str = "fcc#desc";

/// The private class constant a forwarding thunk's class carries: the target's
/// `Class::method`, rendered as `nvs_types::routes::Route::handler` renders a
/// handler. `nvs_runtime::CALLABLE_TARGET` restates the name.
///
/// `Core\Router::url` and its two siblings read it when a method reference
/// reaches them as a value, and find the route by it
/// (`rule:routing/link-target-and-params-are-checked`). A constant rather than a
/// field because it is the same for every evaluation of one written reference:
/// it costs one row in the class descriptor per reference site, and nothing per
/// evaluation. `#` cannot start a declared name, so no constant collides with it.
pub(crate) const FN_TARGET: &str = "fn#target";

/// One `Class::method(...)`/`$obj->method(...)` met while lowering a body,
/// waiting for the thunk that forwards it — see [`lower_callable`].
///
/// Owns its [`ResolvedCall`] for [`PendingAnonFn`]'s reason: the borrow would
/// have to live as long as the source file's lifetime, and a call's resolved
/// facts are a small clone taken once per written `(...)`.
pub(crate) struct PendingCallable {
    /// The synthesized class's label, unique within the compiled unit — the
    /// enclosing frame's own label plus this site's index, so two files
    /// naming the same member still get two labels and no `Function` in
    /// [`crate::ir::Program`] is written twice.
    pub(crate) class: String,
    /// What the thunk's body does with its arguments.
    pub(crate) target: ThunkTarget,
    /// Each parameter's representation, positional and already lowered —
    /// the thunk's own parameter list past its receiver, and the word
    /// [`FN_PARAM_TAGS`] packs at the site.
    pub(crate) params: Vec<Ty>,
    /// Where the `(...)` was written, for the frame label and for the class
    /// check of a class-declared parameter. A thunk has no statement of its
    /// own, exactly as an anonymous function's body has none.
    pub(crate) span: Span,
}

/// What a [`PendingCallable`]'s `invoke` does: forward to the member a
/// `(...)` named, or build one class, which is what each row's `make` of
/// `rule:programs/constructors` does.
pub(crate) enum ThunkTarget {
    /// `rule:types/callable-values`'s forwarding call.
    Forward {
        /// The member the `(...)` named.
        call: ResolvedCall,
        /// Whether the target takes a receiver — `!ResolvedCall::is_static`,
        /// decided at the site and recorded so the thunk and the object's
        /// field list cannot disagree about whether [`FCC_RECV`] exists.
        takes_receiver: bool,
        /// Whether the class side was a `class<T>` value, so [`FCC_DESC`]
        /// exists and the thunk dispatches on the descriptor it holds.
        through_class_reference: bool,
    },
    /// `new class(<the thunk's arguments>)`, with the constructor's own
    /// defaults filling every parameter past them.
    Build {
        /// The class to allocate.
        class: String,
        /// Its constructor, resolved for exactly as many arguments as the
        /// thunk takes, or `None` for a class that declares none.
        ctor: Option<ResolvedCall>,
        /// The thunk's parameter types as the checker holds them — `C`'s,
        /// which is what a class-declared parameter is checked against.
        param_tys: Vec<TypeId>,
    },
}

/// Lowers one method reference to the `invoke` method of a class
/// synthesized for that one site — `rule:types/callable-values`, on top of
/// [`lower_anon_fn`]'s representation and adding nothing to it.
///
/// # Why a thunk rather than another call shape
///
/// `rule:types/anonymous-function` makes `callable` the one type of every callable value, so the *value* a
/// `(...)` produces has to be the same object every anonymous function produces:
/// [`FN_ARITY`], [`FN_PARAM_TAGS`], and one `invoke` the runtime reaches
/// through the method table. Given that, the cheapest correct body for that
/// `invoke` is the forwarding call this builds — every argument passed
/// straight through, the receiver read back out of [`FCC_RECV`] — and the
/// alternative, teaching `nvs_runtime::call_callable` to dispatch on a second
/// callable shape carrying a method row instead of a code pointer, is a second
/// callable representation for every native caller to know about. The cost is
/// stated rather than hidden: one extra compiled function per written
/// `(...)`, and one extra call frame per invocation through one.
///
/// # What the thunk captures, and what it does not
///
/// An instance target's receiver is stored **by value at the point the
/// `(...)` is evaluated**, which is `rule:types/implicit-capture`'s rule for a capture and the
/// answer PHP's own first-class callable syntax gives. A static target's
/// called class is baked in as an [`InstKind::ClassDescConst`] instead. Through
/// a class reference, `$cls::f(...)`, the descriptor `$cls` holds is stored in
/// [`FCC_DESC`] at the same point, and the thunk dispatches on it as the direct
/// call `$cls::f()` does.
///
/// **`static::method(...)` binds the declaring class, not the frame's called
/// class.** The checker records `ResolvedCall::static_class` only for a
/// written class name, and a class descriptor is not a value a field slot can
/// hold — so the one spelling whose late static binding would have to survive
/// past the site is bound early. `self::`/`parent::` are unaffected, since
/// both mean the declaring class already. This is the whole of what this
/// lowering does not answer; it is a divergence worth a redesign rather than
/// a bug in the shape.
///
/// # Ownership
///
/// The thunk owns each of its own parameters, as any callee does, and hands
/// that ownership straight on: a compiled target is passed transferred
/// arguments and releases them itself, and a `Core` helper borrows, so the
/// thunk keeps them as owned temporaries and releases them after the call.
/// The receiver is a borrowed read out of a field, so it is retained before
/// it is passed. The callable object itself is bound under [`FN_SELF`], which
/// is what makes [`Lowering::release_all_locals`] release it at every exit.
///
/// # A thunk that builds
///
/// [`ThunkTarget::Build`] is the same object and the same frame, with a `new`
/// where the forwarding call is: each argument is widened into the
/// constructor's slot and transferred to it, the constructor's defaults fill
/// the parameters past the thunk's own, and the frame answers the object.
///
/// # What a `void` target hands back
///
/// Nothing, by the same seal every other `void` frame uses — a
/// `Terminator::Return(None)`, as `lower_method` writes when a body runs out
/// of statements. A `void` call *defines* no value, [`Ty::Void`] having no
/// register representation at all (`nvs_codegen::ty::clif_ty`), so returning
/// the call's result names an operand nothing defines; the split is the one
/// [`super::call`]'s delegation thunk already makes.
///
/// The caller still receives a value, and it is `null`:
/// `nvs_runtime::abi::call` pre-sets the `out` slot it hands a compiled
/// function, and a frame that returns nothing leaves it as it found it. So
/// `$f()` over a `void` target answers `null` — what calling that method
/// directly in a value position would answer — rather than a second
/// representation for a caller to test for. Returning an explicit
/// `InstKind::ConstNull` instead would produce the same value through an
/// instruction, and would make this the one thunk whose shape differs from
/// the method it names.
pub(crate) fn lower_callable(
    pending: &PendingCallable,
    src: &SourceFile,
    exprs: &ExprTypeTable,
    checked_types: &TypeInterner,
    enums: &EnumTable,
) -> (Function, Vec<crate::ir::Class>) {
    let PendingCallable {
        class,
        target,
        params,
        span,
    } = pending;
    let (ret, takes_receiver, through_class_reference) = match target {
        ThunkTarget::Forward {
            call,
            takes_receiver,
            through_class_reference,
        } => (
            erase_checked_ty(call.return_ty, checked_types),
            *takes_receiver,
            *through_class_reference,
        ),
        ThunkTarget::Build { .. } => (Ty::Object, false, false),
    };
    // A method of an enum takes the case's integer as its receiver, and a `0`
    // in slot 0 when it is static (`super::lower_method_of`).
    let enum_receiver = match target {
        ThunkTarget::Forward { call, .. } => {
            enums
                .get(call.receiver_class())
                .map(|info| match info.backing {
                    nvs_types::EnumBacking::Int => crate::ty::EnumRepr::Int,
                    nvs_types::EnumBacking::Uint => crate::ty::EnumRepr::Uint,
                })
        }
        ThunkTarget::Build { .. } => None,
    };
    let label = super::member_label(class, FN_INVOKE);
    let mut low = Lowering::of_method(&label, src, ret, exprs, checked_types, enums);
    let entry = low.new_block();
    let mut cur = entry;
    // A thunk has no statement of its own, so the `(...)` is what
    // `Lowering::frame_label` and a throw location render — the site the
    // reader wrote, rather than the file's first line.
    low.cur_stmt_span = *span;

    let (self_v, _) = low.emit(entry, Ty::Object, InstKind::Param(0));
    let mut env = Env::default();
    env.bind(FN_SELF, (self_v, Ty::Object));
    let mut param_tys = vec![Ty::Object];

    // Everything the target is handed is staged as an owned temporary first,
    // so a class check's refusal below releases the whole argument list
    // rather than the prefix bound so far. Which way it is *un*staged is what
    // the calling conventions differ in, at the bottom.
    let mark = low.temporaries_mark();
    let receiver = takes_receiver.then(|| {
        let recv_ty = enum_receiver.map_or(Ty::Object, Ty::Enum);
        let (v, _) = low.emit(
            entry,
            recv_ty,
            InstKind::FieldGet {
                object: self_v,
                class: class.as_str().into(),
                field: FCC_RECV.into(),
            },
        );
        // A case is an integer: nothing to retain, and nothing to revoke.
        if enum_receiver.is_some() {
            return v;
        }
        // A field read borrows: the object keeps its own reference, so the
        // one the callee will release has to be a new one.
        low.emit_retain(entry, v);
        low.own_temporary(v);
        // `rule:classes/revocable-objects`: a method reference checks its
        // object each time it is called, not when it is made. `revoke` and
        // `isRevoked` check nothing, as a direct call of either does.
        if let ThunkTarget::Forward { call, .. } = target {
            let class = call.receiver_class().as_str();
            let intrinsic = class == "Revocable" && matches!(&*call.method, "revoke" | "isRevoked");
            if !intrinsic {
                low.emit_revoked_check(entry, v, Ty::Object, class, &env);
            }
        }
        v
    });

    let mut args = crate::ir::Args::with_capacity(params.len());
    let mut class_checks: Vec<(usize, ValueId, String)> = Vec::new();
    // What a bare `callable` call checks each argument against, from the
    // `invoke` row. A forwarded method's variadic tail and its `covariant`
    // parameters are left to the method's own entry.
    let mut pending = Vec::with_capacity(params.len());
    for (i, ty) in params.iter().enumerate() {
        let index = u32::try_from(i + 1).expect("far more parameters than a call could ever take");
        let (v, _) = low.emit(entry, *ty, InstKind::Param(index));
        let declared = match target {
            ThunkTarget::Forward { call, .. } => call.param_tys[i],
            ThunkTarget::Build { param_tys, .. } => param_tys[i],
        };
        let checked = match target {
            ThunkTarget::Forward { call, .. } => {
                !(call.variadic && i + 1 >= call.param_tys.len())
                    && !call.covariant.get(i).copied().unwrap_or(false)
            }
            ThunkTarget::Build { .. } => true,
        };
        pending.push(checked.then_some(declared));
        if let Some(class) = checked_class(declared, checked_types) {
            class_checks.push((i, v, class));
        }
        if ty.is_refcounted() {
            low.own_temporary(v);
        }
        args.push(v);
        param_tys.push(*ty);
    }
    // The entry poll, once every argument is staged, so a stop here releases
    // them and the receiver (`rule:errors/stack-depth`).
    low.emit_safepoint(entry, &env);
    // The same guarantee an anonymous function's own parameters get, and for the
    // same reason: `FN_PARAM_TAGS` has four bits per parameter and no room
    // for a class label, so a named-class parameter is checked here or not at
    // all. See `check_param_class`.
    for (i, value, class) in class_checks {
        cur = check_param_class(&mut low, cur, i, value, &class, *span, &mut env);
    }

    let call = match target {
        ThunkTarget::Forward { call, .. } => call,
        ThunkTarget::Build {
            class: built, ctor, ..
        } => {
            let value = build_thunk_body(
                &mut low,
                built,
                ctor.as_ref(),
                args,
                params,
                mark,
                &mut env,
                &mut cur,
            );
            low.release_all_locals(cur, &env, None);
            low.seal(cur, Terminator::Return(Some(value)));
            let mut classes = vec![thunk_class(class, false, false, None, *span, exprs)];
            classes.append(&mut low.shapes);
            // The frame label is this function's name, so the two share one string.
            let fn_name = std::sync::Arc::clone(&low.fn_label);
            let (blocks, stmt_spans, edge_spans, debug_slots, debug_catches) = low.finish();
            return (
                Function {
                    name: fn_name,
                    params: param_tys,
                    ret,
                    blocks,
                    entry,
                    stmt_spans,
                    edge_spans,
                    debug_slots,
                    debug_catches,
                    own_entry_loops: Vec::new(),
                    form_candidates: Vec::new(),
                    form_infos: Vec::new(),
                    stub: None,
                    param_checks: crate::ir::ParamChecks {
                        pending,
                        ..crate::ir::ParamChecks::default()
                    },
                    debug_returns_secret: true,
                },
                classes,
            );
        }
    };
    let core_symbol = nvs_types::core_symbol_of(&call.class, &call.method);
    // The parameters the reference left out, a `Core` options bag and
    // anything after it, pass the defaults a direct call that omits them
    // passes. A `Core` member borrows them and a compiled one takes them
    // over, as for the thunk's own parameters.
    let ownership = match core_symbol {
        Some(_) => ArgOwnership::Borrowed,
        None => ArgOwnership::Transferred,
    };
    pass_omitted_defaults(&mut low, call, &mut args, ownership, &mut env, &mut cur);
    let value = if let Some(symbol) = core_symbol {
        // A Tier 0 `Core` member borrows every argument, receiver included,
        // so what this frame staged it also releases — see `InstKind::CoreCall`.
        let written = nvs_types::core_takes_written_class(call.class.as_str(), &call.method)
            .then(|| low.written_type_constants(cur, call));
        // Staged after the thunk's temporaries mark, so the release below
        // covers it — `Lowering::written_enum_constant` owns the slot.
        let written_enum = nvs_types::core_takes_written_enum(call.class.as_str(), &call.method)
            .then(|| low.written_enum_constant(cur, call));
        // `nvs_stdlib::registry::ROUTE_ATTRIBUTE_MEMBERS`' leading array, which
        // the checker folded at the reference as it does at a call.
        let route_attributes =
            nvs_types::core_takes_route_attributes(call.class.as_str(), &call.method)
                .then(|| low.route_attributes_constant(cur, call, &mut env));
        // A producer reached through a callable reference is handed the zero
        // word rather than this thunk's own position: the record is produced
        // wherever the callable is later invoked, and the line that wrote the
        // reference is not that place. `rule:errors/a-record-names-where-it-was-produced`
        // omits the field rather than naming somewhere the program did not
        // produce a record.
        let source = nvs_types::core_takes_source(call.class.as_str(), &call.method).then(|| {
            low.emit(
                cur,
                Ty::ClassDesc,
                InstKind::SourceConst {
                    source: None,
                    restricted: None,
                },
            )
            .0
        });
        // A member on `nvs_stdlib::registry::CALL_SITE_MEMBERS` reached through
        // a callable reference is inside no class, for the reason the producer
        // above is handed the zero word: the act happens wherever the callable
        // is later invoked, and the line that wrote the reference is not that
        // place. Outside is the answer that fails closed, which is what makes
        // the zero word right here rather than merely convenient.
        // A `[[restrict]]` table still holds there: the reference's
        // restricted-act list names every restricted member, since the place
        // the callable is invoked from is not known.
        let site = nvs_types::core_takes_call_site(call.class.as_str(), &call.method).then(|| {
            let restricted = exprs.restricted_acts(*span).cloned();
            low.emit(
                cur,
                Ty::ClassDesc,
                InstKind::SourceConst {
                    source: None,
                    restricted,
                },
            )
            .0
        });
        // A `Core\Db` member, or one on `nvs_stdlib::registry::RECORDED_SITE_MEMBERS`,
        // reached through a callable reference is handed the zero id, which names no
        // site: the call happens wherever the callable is later invoked
        // (`nvs_stdlib::registry::QUERY_SITE_MEMBERS`).
        let query_site =
            nvs_types::core_records_site(call.class.as_str(), &call.method).then(|| {
                low.emit(
                    cur,
                    Ty::Int,
                    InstKind::QuerySiteConst {
                        site: None,
                        plain_binds: false,
                    },
                )
                .0
            });
        // A member on `nvs_stdlib::registry::PREPARED_MEMBERS` reached through a
        // callable reference prepared nothing: the thunk's own arguments arrive
        // when the callable is later invoked, so there is no written literal
        // here to have read. The zero word is the answer for a computed pattern
        // either way, which is what makes this the ordinary case rather than a
        // hole — `Lowering::prepared_constant` owns why the slot is written.
        let prepared =
            nvs_types::core_takes_prepared(call.class.as_str(), &call.method).then(|| {
                low.emit(cur, Ty::Int, InstKind::PreparedConst { fact: None })
                    .0
            });
        // A callable reference binds no `T`, so a member on
        // `nvs_stdlib::registry::PATH_GRAPH_MEMBERS` is handed the empty
        // string, which it throws for.
        let path_graph = nvs_types::core_takes_path_graph(call.class.as_str(), &call.method)
            .then(|| low.path_graph_constant(cur, None));
        let args = prepared
            .into_iter()
            .chain(source)
            .chain(written.into_iter().flatten())
            .chain(written_enum)
            .chain(route_attributes)
            .chain(receiver)
            .chain(args)
            .chain(path_graph)
            .chain(site)
            .chain(query_site)
            .collect::<crate::ir::Args>();
        let (v, _) = low.emit_fallible(
            cur,
            ret,
            InstKind::CoreCall {
                symbol,
                args,
                subject: None,
                proven: 0,
                plain: 0,
            },
            &env,
        );
        low.release_temporaries_since(mark, cur);
        v
    } else {
        let target = call.label().clone();
        let kind = match receiver {
            // An instance target dispatches on the receiver's own class
            // wherever the label would name the wrong function — the rule
            // `Lowering::lower_method_call` states in full.
            Some(receiver) if !call.has_body || call.overridden => {
                let (lsb, _) = low.emit(
                    cur,
                    Ty::ClassDesc,
                    InstKind::ClassDescOf { object: receiver },
                );
                InstKind::CallVirtual {
                    lsb,
                    method: call.method.clone(),
                    fallback: call.has_body.then_some(target),
                    receiver: Some(receiver),
                    args,
                }
            }
            Some(receiver) => InstKind::Call {
                target,
                receiver: Some(receiver),
                args,
            },
            // A static target's slot 0 carries the called class, as it does
            // at an ordinary call site. `static_class` is the class the site
            // *wrote*; the declaring class stands in for the forwarding
            // spellings, which is this function's stated divergence.
            // Through a class reference the called class is the descriptor the
            // reference stored, and the call is the virtual one the direct
            // `$cls::f()` makes, with the declaration as its fallback.
            None if through_class_reference => {
                let (desc, _) = low.emit(
                    cur,
                    Ty::ClassDesc,
                    InstKind::FieldGet {
                        object: self_v,
                        class: class.as_str().into(),
                        field: FCC_DESC.into(),
                    },
                );
                InstKind::CallVirtual {
                    lsb: desc,
                    method: call.method.clone(),
                    fallback: call.has_body.then_some(target),
                    receiver: None,
                    args,
                }
            }
            // An enum's static method, and every static method an `extend`
            // block adds, take a `0` in slot 0.
            None if enum_receiver.is_some() || call.added_to().is_some() => {
                let (zero, _) = low.emit(cur, Ty::Int, InstKind::ConstInt(0));
                InstKind::Call {
                    target,
                    receiver: Some(zero),
                    args,
                }
            }
            None => {
                let called = call
                    .static_class
                    .as_ref()
                    .map_or_else(|| call.class.shared(), |class| class.shared());
                let (desc, _) = low.emit(
                    cur,
                    Ty::ClassDesc,
                    InstKind::ClassDescConst { class: called },
                );
                if call.has_body {
                    InstKind::Call {
                        target,
                        receiver: Some(desc),
                        args,
                    }
                } else {
                    InstKind::CallVirtual {
                        lsb: desc,
                        method: call.method.clone(),
                        fallback: None,
                        receiver: None,
                        args,
                    }
                }
            }
        };
        // From here the callee owns the receiver and every argument, and
        // releases them on its own throwing edge as on its normal one. They
        // were staged as owned rather than transferred, so all of them leave
        // this frame's stack before the call's fault edge is built; a fault
        // edge that still found them would release each one a second time.
        low.forget_temporaries_since(mark);
        let (v, _) = low.emit_fallible(cur, ret, kind, &env);
        v
    };

    low.release_all_locals(cur, &env, None);
    // A `void` target defines no value to return — see this function's own
    // doc comment for why the caller still sees `null`.
    low.seal(cur, Terminator::Return((ret != Ty::Void).then_some(value)));

    // A shape a thunk builds, such as the payloads a
    // `nvs_stdlib::registry::ROUTE_ATTRIBUTE_MEMBERS` member is handed, rides
    // out beside the thunk's class, as an anonymous function's does.
    let mut classes = vec![thunk_class(
        class,
        takes_receiver,
        through_class_reference,
        Some(call.label().to_string()),
        *span,
        exprs,
    )];
    classes.append(&mut low.shapes);
    // The frame label is this function's name, so the two share one string.
    let fn_name = std::sync::Arc::clone(&low.fn_label);
    let (blocks, stmt_spans, edge_spans, debug_slots, debug_catches) = low.finish();
    (
        Function {
            name: fn_name,
            params: param_tys,
            ret,
            blocks,
            entry,
            stmt_spans,
            edge_spans,
            debug_slots,
            debug_catches,
            own_entry_loops: Vec::new(),
            form_candidates: Vec::new(),
            form_infos: Vec::new(),
            stub: None,
            param_checks: crate::ir::ParamChecks {
                pending,
                ..crate::ir::ParamChecks::default()
            },
            debug_returns_secret: true,
        },
        classes,
    )
}

/// Appends to `args` the default of every parameter of `call` past the ones
/// the thunk takes, through [`Lowering::lower_default_arg`]. So an omitted
/// options bag flattens into one constant per option, exactly as at a direct
/// call that does not write it. `nvs_types::method_ref_arity` makes sure each
/// of these parameters has a default.
fn pass_omitted_defaults(
    low: &mut Lowering<'_>,
    call: &ResolvedCall,
    args: &mut crate::ir::Args,
    ownership: ArgOwnership,
    env: &mut Env,
    cur: &mut BlockId,
) {
    let sig = ArgSig::of(call);
    let checked_types = low.checked_types;
    let mut rest = LoweredArgs::default();
    for index in args.len()..sig.param_tys.len() {
        low.lower_default_arg(index, &sig, checked_types, ownership, env, cur, &mut rest);
    }
    args.extend(rest.values);
}

/// [`ThunkTarget::Build`]'s body: `new built(<args>)`, with `ctor`'s defaults
/// past them, answering the object.
///
/// Each argument is the thunk's own parameter, staged as an owned temporary
/// since `mark`, and is widened into the constructor's slot the way
/// [`Lowering::lower_call_args`] widens a written one. The constructor takes
/// every one of them over, so they leave the stack unreleased before the
/// `new` is emitted — [`lower_callable`]'s compiled-target rule.
#[expect(
    clippy::too_many_arguments,
    reason = "the thunk's frame state, threaded the way `lower_call_args` threads it"
)]
fn build_thunk_body(
    low: &mut Lowering<'_>,
    built: &str,
    ctor: Option<&ResolvedCall>,
    args: crate::ir::Args,
    params: &[Ty],
    mark: usize,
    env: &mut Env,
    cur: &mut BlockId,
) -> ValueId {
    let mut values = crate::ir::Args::with_capacity(args.len());
    if let Some(call) = ctor {
        let sig = ArgSig::of(call);
        let checked_types = low.checked_types;
        for (i, v) in args.into_iter().enumerate() {
            let value = match sig.expectation(i, checked_types) {
                Some(expected) => low.coerce(*cur, v, params[i], expected, env),
                None => v,
            };
            values.push(value);
        }
        let fixed = sig.param_tys.len() - usize::from(sig.variadic);
        let mut rest = LoweredArgs::default();
        for index in values.len()..fixed {
            low.lower_default_arg(
                index,
                &sig,
                checked_types,
                ArgOwnership::Transferred,
                env,
                cur,
                &mut rest,
            );
        }
        if sig.variadic {
            low.lower_variadic_tail(
                &[],
                fixed,
                &sig,
                ArgOwnership::Transferred,
                env,
                cur,
                &mut rest,
            );
        }
        values.extend(rest.values);
    }
    low.forget_temporaries_since(mark);
    let (v, _) = low.emit_fallible(
        *cur,
        Ty::Object,
        InstKind::New {
            class: built.into(),
            ctor: ctor.map(|call| call.label().clone()),
            args: values,
        },
        env,
    );
    v
}

/// The name of the static method `create()` calls on a class a
/// `Core\Program::classes` query lists, for a `C` with the parameter types
/// `params` (`rule:programs/classes`).
///
/// The name is `create#` and a digest of each parameter type as
/// [`TypeInterner::describe`] renders it. A query and a `create()` call in two
/// files render the same text for the same `C`, whatever ids their types have.
/// `FxHasher` has no seed, so the name is the same in every compile. A source
/// declaration never names a method with a `#`, and `Core\Reflect` lists no
/// method whose name has one.
pub(crate) fn found_create_method(params: &[TypeId], checked_types: &TypeInterner) -> String {
    use std::hash::Hasher;
    let mut hasher = rustc_hash::FxHasher::default();
    for &param in params {
        hasher.write(checked_types.describe(param).as_bytes());
        hasher.write_u8(0);
    }
    format!("create#{:016x}", hasher.finish())
}

/// The static method `create()` calls for one class a query lists and one `C`
/// (`rule:programs/classes`): `new class(<its arguments>)`, with the
/// constructor's defaults filling every parameter past them.
///
/// Its parameter 0 is the called class, as every static method's is, and its
/// other parameters are `C`'s. It is [`build_thunk_body`] in a frame of its
/// own: no callable object, and nothing to check, because every call of it is
/// a typed `create()` the checker already held to `C`. It returns the shape
/// classes a default argument made.
pub(crate) fn lower_found_create(
    maker: &nvs_types::FoundMaker,
    method: &str,
    src: &SourceFile,
    exprs: &ExprTypeTable,
    checked_types: &TypeInterner,
    enums: &EnumTable,
) -> (Function, Vec<crate::ir::Class>) {
    let class = maker.class.to_string();
    let label = super::member_label(&class, method);
    let mut low = Lowering::of_method(&label, src, Ty::Object, exprs, checked_types, enums);
    let entry = low.new_block();
    let mut cur = entry;
    low.cur_stmt_span = maker.span;
    let mut env = Env::default();
    // The called class: a descriptor is not counted, so nothing releases it.
    low.emit(entry, Ty::ClassDesc, InstKind::Param(0));
    let mut param_tys = vec![Ty::ClassDesc];
    let params: Vec<Ty> = maker
        .params
        .iter()
        .map(|&id| erase_checked_ty(id, checked_types))
        .collect();
    let mark = low.temporaries_mark();
    let mut args = crate::ir::Args::with_capacity(params.len());
    for (i, ty) in params.iter().enumerate() {
        let index = u32::try_from(i + 1).expect("far more parameters than a call could ever take");
        let (v, _) = low.emit(entry, *ty, InstKind::Param(index));
        if ty.is_refcounted() {
            low.own_temporary(v);
        }
        args.push(v);
        param_tys.push(*ty);
    }
    // The entry poll, once every argument is staged, so a stop here releases
    // them (`rule:errors/stack-depth`).
    low.emit_safepoint(entry, &env);
    let value = build_thunk_body(
        &mut low,
        &class,
        maker.ctor.as_ref(),
        args,
        &params,
        mark,
        &mut env,
        &mut cur,
    );
    low.release_all_locals(cur, &env, None);
    low.seal(cur, Terminator::Return(Some(value)));
    let shapes = std::mem::take(&mut low.shapes);
    let fn_name = std::sync::Arc::clone(&low.fn_label);
    let (blocks, stmt_spans, edge_spans, debug_slots, debug_catches) = low.finish();
    (
        Function {
            name: fn_name,
            params: param_tys,
            ret: Ty::Object,
            blocks,
            entry,
            stmt_spans,
            edge_spans,
            debug_slots,
            debug_catches,
            own_entry_loops: Vec::new(),
            form_candidates: Vec::new(),
            form_infos: Vec::new(),
            stub: None,
            param_checks: crate::ir::ParamChecks::default(),
            debug_returns_secret: false,
        },
        shapes,
    )
}

/// The class a [`PendingCallable`] synthesizes: [`FN_ARITY`],
/// [`FN_PARAM_TAGS`] and [`FN_PARAM_NAMES`], [`FCC_RECV`] where the target
/// takes a receiver, [`FCC_DESC`] where it was reached through a class
/// reference, [`FN_TARGET`] where it forwards to a method, and the one
/// `invoke`.
fn thunk_class(
    class: &str,
    takes_receiver: bool,
    through_class_reference: bool,
    target: Option<String>,
    span: Span,
    exprs: &ExprTypeTable,
) -> crate::ir::Class {
    crate::ir::Class {
        label: class.to_owned(),
        // `FN_ARITY` first and `FN_PARAM_TAGS` second, as for every
        // callable — a native caller reads both by index — then
        // `FN_PARAM_NAMES`, which only a method reference has, and
        // `FCC_RECV` last. Nothing reads the receiver by index, so where
        // it lands is a comment's problem and not a reader's; see those
        // constants.
        fields: [
            FN_ARITY.to_owned(),
            FN_PARAM_TAGS.to_owned(),
            FN_PARAM_NAMES.to_owned(),
        ]
        .into_iter()
        .chain(takes_receiver.then(|| FCC_RECV.to_owned()))
        .chain(through_class_reference.then(|| FCC_DESC.to_owned()))
        .collect(),
        field_reprs: Vec::new(),
        secret_fields: Vec::new(),
        secret_returns: Vec::new(),
        public_fields: Vec::new(),
        protected_fields: Vec::new(),
        readonly_fields: Vec::new(),
        lateinit_fields: Vec::new(),
        constants: target
            .map(|target| nvs_types::ClassConstant {
                name: FN_TARGET.to_owned(),
                public: false,
                protected: false,
                secret: false,
                name_span: None,
                value: Some(nvs_types::ConstArg::Str(target)),
            })
            .into_iter()
            .collect(),
        attributes: Vec::new(),
        field_types: Vec::new(),
        field_classes: Vec::new(),
        field_checks: Vec::new(),
        // A method reference is a callable, so it carries the same
        // edges an anonymous function's class does — the one every callable has
        // and one per written signature it satisfies, read back at the
        // span the `(...)` was written at.
        conforms: std::iter::once(super::CALLABLE_MARKER.to_owned())
            .chain(exprs.callable_markers_at(span).iter().cloned())
            .collect(),
        methods: vec![(
            FN_INVOKE.into(),
            (*class).into(),
            true,
            false,
            [].into(),
            [].into(),
        )],
        // Nor a property to hook: every slot is a capture.
        hooks: Vec::new(),
        codec: Vec::new(),
        db_codec: Vec::new(),
        ctor_arity: 0,
        defaults: Vec::new(),
        // A method reference is a callable over its target, so it
        // carries the bit an anonymous function's class carries.
        is_callable: true,
        no_instances: false,
        parent: None,
    }
}

/// One anonymous function parameter's lowered type, the class it must be checked against
/// where it names one, and the span a failure points at.
///
/// A parameter that wrote its type is read off that annotation, exactly as a
/// declaration's is. One that left it out took its type from the position the
/// literal was written in (`rule:types/anonymous-function-parameter-inference`), and
/// `nvs_types::expr::calls::check_anon_fn` recorded the answer under the
/// parameter's own name — the only span an unannotated parameter has. The
/// checker refuses the literal outright where it could not answer, so an
/// unrecorded one here is a bug in that pass rather than a program.
fn callable_param_ty(
    p: &nvs_syntax::ast::Param,
    exprs: &ExprTypeTable,
    checked_types: &TypeInterner,
) -> (Ty, Option<String>, Span) {
    match &p.ty {
        Some(decl_ty) => (
            lower_decl_type(decl_ty, exprs, checked_types),
            declared_class(decl_ty, exprs, checked_types),
            decl_ty.span,
        ),
        None => {
            let id = exprs.declared_ty(p.name).unwrap_or_else(|| {
                panic!(
                    "`rule:types/anonymous-function-parameter-inference`: an unannotated anonymous function parameter \
                     carries the type the checker inferred for it, recorded under its name"
                )
            });
            (
                erase_checked_ty(id, checked_types),
                checked_class(id, checked_types),
                p.name,
            )
        }
    }
}

/// [`declared_class`]'s question asked of an *already-checked* type rather
/// than of a `Type` AST node — a resolved call's parameter type, which is a
/// [`TypeId`] out of `nvs_types`' own interner and has no local declaration
/// this crate could read instead. Same answer, same `Core` exclusion, same
/// reason.
fn checked_class(id: TypeId, checked_types: &TypeInterner) -> Option<String> {
    match checked_types.get(id) {
        CheckedTy::Class(qname, _) if !qname.is_core() => Some(qname.to_string()),
        _ => None,
    }
}
