//! Call lowering: argument ownership, `rule:core-api/shape-rules` R2's options bag flattened at the site, an `inout $x` argument staged and written back, `$fn(...)` through the one helper a `Core` member's callback already takes, and `rule:classes/delegation-by-property`'s `by $field` forward, which is a whole synthesized function rather than a lowered call.
//!
//! Part of [`super`]'s one `impl Lowering`, split across this directory so a
//! session editing one area does not carry the rest in context. The methods
//! are `pub(crate)` so they reach across these modules and no further, which
//! is the reach a single-file `lower` would give them.

use super::*;
use crate::lower::expr::ReceiverProof;

impl<'a> Lowering<'a> {
    /// Lowers a resolved call's/`new`'s argument list against `param_tys` —
    /// the already-resolved parameter types from
    /// `nvs_types::expr_table::ResolvedCall` — placing each written argument at
    /// the ABI position of the parameter it fills rather than at its own place
    /// in the list. Which parameter that is comes from [`ArgSig::arg_slots`],
    /// which owns why this crate cannot work it out itself. An argument whose
    /// expected type [`Ty::is_refcounted`] and whose source expression
    /// [`is_aliasing_read`] (a bare variable or a compile-time-known property
    /// read) is retained
    /// before the call — the callee's own parameter is bound into its `Env`
    /// exactly like a local (see [`lower_method`]) and released at its own
    /// exit by [`Lowering::release_all_locals`], so this retain is the
    /// caller-side half of a balanced pair, symmetric with what
    /// [`Lowering::bind_local`] already does for a local declaration. A
    /// fresh literal, `new`, or a call's own result passed directly as an
    /// argument needs no retain: it already has exactly one owner, which
    /// simply transfers into the callee's parameter slot.
    ///
    /// An `inout $x` parameter's argument is **staged** instead (see [`Ty::Ref`]):
    /// the holder's current value is read, retained, copied into a fresh
    /// one-cell slot, and that slot's address is what the callee receives.
    /// The matching copy-back is parked in [`Self::pending_refs`] for
    /// [`Self::flush_ref_writebacks`] to emit once the call has returned.
    /// `ownership` does not apply to one: a staged argument is neither
    /// borrowed nor transferred, it is copied, and the retain that pays for
    /// the copy-back's release is emitted unconditionally rather than only for
    /// an aliasing read.
    ///
    /// # Panics
    ///
    /// Panics naming the shape for anything this crate trusts
    /// `nvs_types::check_program` to have refused before it ever got here: an
    /// argument that reached no parameter at all, more arguments than `sig`
    /// has parameters, a parameter no argument filled and that has no default,
    /// or a by-reference argument that is neither a bare local nor a
    /// compile-time-known property — that last one a [`guarded_by!`] naming
    /// `E0439`, which `nvs_types::expr::args::check_inout_arg` raises at the
    /// call site.
    ///
    /// The method-reference sentinel panics too, and its roster is closed:
    /// `rule:types/callable-values`'s member spellings record
    /// `nvs_types::expr_table::ExprInfo::CallableRef` rather than `Call`, so
    /// [`super::expr`]'s call arms never dispatch here for one, and the shapes
    /// that name no member are diagnostics where they are written
    /// (`E0732` for a `mixed` receiver, `E0740` for `new C(...)`).
    ///
    /// # A `name:` argument
    ///
    /// Evaluation stays in **written** order — a named argument's own side
    /// effects happen where the call site wrote it — while the value it
    /// produces lands at its parameter's position, so the callee's typed slots
    /// are filled in declaration order however the call spelled them. The
    /// checker guarantees the shape this rests on: at most one argument per
    /// fixed parameter, and every positional argument before the first `name:`
    /// or `...` one, so nothing here has to refuse a mapping.
    ///
    /// # A variadic tail
    ///
    /// A variadic signature's last parameter takes every remaining argument
    /// at once, as one array — see [`Self::lower_variadic_tail`], which owns
    /// the shape and the ownership rule. Everything before it is lowered
    /// exactly as a fixed parameter, defaults included.
    ///
    /// # Omitted arguments
    ///
    /// A call may stop short of `sig`'s parameter list, and with a `name:` in
    /// play it may skip one in the middle: every fixed parameter no argument
    /// filled is materialized from its own default by
    /// [`Self::emit_const_arg`], in declaration order and after every written
    /// argument has been lowered, so the callee still receives exactly one
    /// value per parameter.
    pub(crate) fn lower_call_args(
        &mut self,
        args: &CallArgs,
        sig: &ArgSig,
        checked_types: &TypeInterner,
        ownership: ArgOwnership,
        env: &mut Env,
        cur: &mut BlockId,
    ) -> LoweredArgs {
        let CallArgs::List(list) = args else {
            panic!(
                "nvs-ir: a resolved call/`new` reached argument lowering with \
                 {args:?} where a written argument list belongs — this crate trusts \
                 nvs_types::check_program to have settled every other shape. The \
                 roster is closed: `rule:types/callable-values`'s `Class::method` and \
                 `$obj->method(...)` record `ExprInfo::CallableRef` and never reach \
                 this function, `$m->method(...)` on a `mixed` receiver is `E0732`, \
                 and `new C(...)` is `E0740`"
            );
        };
        // A variadic signature's last parameter is not one ABI argument per
        // written argument: it is one array holding all of them, built below.
        // `fixed` is how many parameters still map one-to-one.
        let fixed = match sig.variadic {
            true => sig.param_tys.len() - 1,
            false => sig.param_tys.len(),
        };
        assert_eq!(
            list.len(),
            sig.arg_slots.len(),
            "nvs-ir: a resolved call records one argument slot per written argument — \
             nvs_types is trusted to have mapped every one of them"
        );
        // One entry per fixed parameter, at its own ABI position — `None` until
        // some argument fills it, and a `Vec` rather than a value because
        // `rule:core-api/options-bag`'s bag flattens into one value per declared option.
        // Each argument written at its own parameter's place, the common call: the arguments
        // are lowered in the order of their parameters, so each goes straight into the list,
        // with no list per argument.
        let in_order = list.len() <= fixed
            && sig
                .arg_slots
                .iter()
                .enumerate()
                .all(|(i, slot)| matches!(*slot, ArgSlot::Param(index) if index == i));
        if in_order {
            let mut out = LoweredArgs {
                values: crate::ir::Args::with_capacity(fixed),
                ..LoweredArgs::default()
            };
            for (i, arg) in list.iter().enumerate() {
                let before = out.values.len();
                self.lower_fixed_arg(
                    (arg, Later::args(&list[i + 1..]).then_code(sig.runs_code)),
                    i,
                    sig,
                    checked_types,
                    ownership,
                    env,
                    cur,
                    &mut out,
                );
                if let [value] = out.values[before..] {
                    let span = arg.value.unparenthesized().span;
                    if self.exprs.callback_is_proven(span) {
                        out.proven.push(value);
                    }
                    if self.exprs.is_plain_array(arg.value.span) {
                        out.plain.push(value);
                    }
                }
            }
            for index in list.len()..fixed {
                self.lower_default_arg(index, sig, checked_types, ownership, env, cur, &mut out);
            }
            if sig.variadic {
                self.lower_variadic_tail(&[], fixed, sig, ownership, env, cur, &mut out);
            }
            return out;
        }
        let mut filled: Vec<Option<LoweredArgs>> = (0..fixed).map(|_| None).collect();
        let mut tail = Vec::new();
        let mut proven = Vec::new();
        let mut plain = Vec::new();
        for (i, (arg, slot)) in list.iter().zip(sig.arg_slots.iter()).enumerate() {
            let index = match *slot {
                ArgSlot::Param(index) | ArgSlot::Spread(index) => index,
                ArgSlot::Unresolved => panic!(
                    "nvs-ir: a written argument reached no parameter — this crate trusts \
                     nvs_types::check_program already reported it"
                ),
            };
            // Everything from the variadic parameter onward is one array,
            // built once below out of every argument written into it.
            if index >= fixed {
                tail.push(arg);
                continue;
            }
            let mut one = LoweredArgs::default();
            self.lower_fixed_arg(
                (arg, Later::args(&list[i + 1..]).then_code(sig.runs_code)),
                index,
                sig,
                checked_types,
                ownership,
                env,
                cur,
                &mut one,
            );
            if let [value] = one.values[..]
                && self
                    .exprs
                    .callback_is_proven(arg.value.unparenthesized().span)
            {
                proven.push(value);
            }
            if let [value] = one.values[..]
                && self.exprs.is_plain_array(arg.value.span)
            {
                plain.push(value);
            }
            filled[index] = Some(one);
        }
        assert!(
            sig.variadic || tail.is_empty(),
            "nvs-ir: a resolved call passes more arguments than its signature has parameters — \
             this crate trusts nvs_types::check_program already enforced arity"
        );
        let mut out = LoweredArgs {
            proven,
            plain,
            ..LoweredArgs::default()
        };
        for (index, one) in filled.into_iter().enumerate() {
            match one {
                Some(one) => out.values.extend(one.values),
                None => {
                    self.lower_default_arg(
                        index,
                        sig,
                        checked_types,
                        ownership,
                        env,
                        cur,
                        &mut out,
                    );
                }
            }
        }
        if sig.variadic {
            self.lower_variadic_tail(&tail, fixed, sig, ownership, env, cur, &mut out);
        }
        out
    }

    /// One written argument, lowered against the fixed parameter at `index` —
    /// which is the parameter its `ArgSlot` named, not its own place in the
    /// list. Everything it produces goes into `out`, which is that parameter's
    /// own slice of the ABI argument list and nothing else's. `later` is every
    /// argument written after it and the code the callee runs, which
    /// [`Self::borrowed_arg`] judges it by.
    #[expect(
        clippy::too_many_arguments,
        reason = "the same context `lower_call_args` itself threads; splitting it into a struct \
                  would buy one call site nothing"
    )]
    fn lower_fixed_arg(
        &mut self,
        (arg, later): (&nvs_syntax::ast::Arg, Later<'_>),
        index: usize,
        sig: &ArgSig,
        checked_types: &TypeInterner,
        ownership: ArgOwnership,
        env: &mut Env,
        cur: &mut BlockId,
        out: &mut LoweredArgs,
    ) {
        // `rule:core-api/shape-rules` R2's options bag, and `rule:core-api/shape-flattens-at-the-abi`'s shape parameter with
        // it: not one argument but one *per slot of the merged list*, so
        // neither ever reaches `erase_checked_ty` — a shape has no IR type at
        // all. See [`Self::lower_options_arg`].
        // The merged list and never the arms: which arm the literal selected is
        // a checking question `nvs-types` has already settled, and the ABI is
        // one argument per merged slot whichever arm that was.
        if let CheckedTy::CoreShape(shape) = checked_types.get(sig.param_tys[index]) {
            let options = shape.fields.clone();
            let defaults = shape_fills(&sig.defaults, index);
            self.lower_options_arg(
                Some((&arg.value, later)),
                &options,
                defaults,
                checked_types,
                ownership,
                env,
                cur,
                out,
            );
            return;
        }
        // A `Core` parameter declared as a union has no single IR
        // representation to expect, and needs none: the helper's slot is a
        // tagged `Value` that `nvs-codegen` writes from the *argument's* own
        // representation. See `ArgSig::helper`, which owns why the same
        // declaration on a compiled Novis function is not lowerable.
        let expected = match sig.expectation(index, checked_types) {
            Some(expected) => expected,
            None => {
                let (v, ty) = self.lower_expr(&arg.value, None, env, cur);
                let site = OperandSite::Argument;
                let aliasing = self.borrowed_arg(site, &arg.value, (v, ty), ownership, later, *cur);
                self.account_for_arg(v, ty, ownership, aliasing, *cur);
                out.values.push(v);
                return;
            }
        };
        if sig.is_inout(index) {
            out.values
                .push(self.stage_ref_arg(&arg.value, expected, env, cur));
            return;
        }
        let (v, ty) = self.lower_expr(&arg.value, Some(expected), env, cur);
        let site = OperandSite::Argument;
        let aliasing = self.borrowed_arg(site, &arg.value, (v, ty), ownership, later, *cur);
        self.account_for_arg(v, ty, ownership, aliasing, *cur);
        // A parameter declared wider than the argument -- `?T` or another
        // union -- is `Ty::Tagged`, so the argument is widened into the slot's
        // representation here. `Self::coerce` transfers whatever ownership
        // `account_for_arg` just settled, so the order of the two does not
        // matter.
        let v = self.coerce(*cur, v, ty, expected, env);
        out.values.push(v);
    }

    /// The fixed parameter at `index`, which no written argument filled,
    /// materialized from its own recorded default.
    #[expect(
        clippy::too_many_arguments,
        reason = "the same context `lower_call_args` itself threads; splitting it into a struct \
                  would buy one call site nothing"
    )]
    pub(crate) fn lower_default_arg(
        &mut self,
        index: usize,
        sig: &ArgSig,
        checked_types: &TypeInterner,
        ownership: ArgOwnership,
        env: &mut Env,
        cur: &mut BlockId,
        out: &mut LoweredArgs,
    ) {
        let default = sig.defaults[index].as_ref().unwrap_or_else(|| {
            panic!(
                "nvs-ir: parameter {index} was filled by no argument at a call site and has no \
                 default — this crate trusts nvs_types::check_program already enforced arity"
            )
        });
        // A bag omitted whole is every one of its options taking its own
        // default, in the same declared order a written one flattens in —
        // which is exactly what `lower_options_arg` does with no written
        // literal, so it is reached rather than repeated here. Going through
        // it is also what gives an omitted option the same widening into its
        // declared slot that a written one gets.
        if let nvs_types::ConstArg::Options(options) = default {
            let CheckedTy::CoreShape(shape) = checked_types.get(sig.param_tys[index]) else {
                panic!(
                    "nvs-ir: parameter {index} carries an options-bag default but its declared \
                     type is not an options bag — nvs_types is trusted to record the two together"
                );
            };
            self.lower_options_arg(
                None,
                &shape.fields,
                options,
                checked_types,
                ownership,
                env,
                cur,
                out,
            );
            return;
        }
        // The parameter's own erased type, for the one constant whose IR type
        // the position rather than the value decides: an enum case, folded to
        // its backing integer by `nvs_types::defaults`.
        let position = erase_checked_ty(sig.param_tys[index], checked_types);
        let (v, ty) = self.emit_const_arg(default, Some(position), env, *cur);
        // A materialized default is always freshly built, never a read of
        // storage someone else owns — so `aliasing` is `false` here by
        // construction.
        self.account_for_arg(v, ty, ownership, false, *cur);
        out.values.push(v);
    }

    /// `rule:core-api/shape-rules`'s variadic tail as the single ABI argument it becomes: every
    /// argument from parameter `fixed` onward collected into one fresh
    /// `array<T>`, keyed `"0"`, `"1"`, … in written order.
    ///
    /// The array is what `nvs_stdlib::registry::CoreTy::Variadic` promises the
    /// helper — a `Tag::Array` in a fixed `args: [N]` slot — so a variadic
    /// member costs one allocation per call and needs no second calling
    /// convention. A call that writes no trailing argument still passes an
    /// array, empty rather than absent, so the body has one shape to read.
    ///
    /// Ownership follows [`ir::InstKind::ArrayNew`]'s own rule rather than
    /// [`Self::account_for_arg`]'s: the array *durably owns* each element the
    /// way a callee's parameter slot does, so a refcounted element that is an
    /// [`Lowering::sole_operand_borrowed`] is retained before it is stored, and the
    /// array itself is the one value accounted at the call boundary — a fresh
    /// producer, hence this frame's temporary to release once the call has
    /// returned.
    ///
    /// # A `...` argument
    ///
    /// A spread hands over an array whose *entries* become arguments, so it is
    /// one [`ir::InstKind::ArraySpread`] into the tail array rather than one
    /// entry of it: how many arrived is the subject's own run-time length, and
    /// there is no lowering-time key to give them. `nvs_runtime::nvs_array_spread`
    /// owns which of the subject's keys survive (`rule:types/arrays`) and it is PHP's
    /// unpacking rule as well as PHP's array-literal one — an integer-looking
    /// key is renumbered under the tail's own append counter, so
    /// `f(...$xs, ...$ys)` concatenates, and a string key is preserved, which
    /// is what a `string`-keyed unpack lands in PHP's variadic parameter too.
    ///
    /// The written-out entries keep their single `ArrayNew` because they are
    /// always a *prefix*: a positional argument cannot follow a `...`, and a
    /// `name:` never reaches the variadic parameter at all
    /// (`nvs_types::expr::args::map_arguments` rules 1 and 3). So a call with
    /// no spread emits that one instruction and nothing beside it.
    ///
    /// The subject is **borrowed** by the copy and the half-built array is
    /// named by nothing, so both go on [`Self::owned_temporaries`] while the
    /// copies run — the array re-pointed after each one, and handed back to
    /// [`Self::account_for_arg`] at the end.
    #[expect(
        clippy::too_many_arguments,
        reason = "the same context `lower_call_args` itself threads; splitting it into a struct \
                  would buy one call site nothing"
    )]
    pub(crate) fn lower_variadic_tail(
        &mut self,
        rest: &[&nvs_syntax::ast::Arg],
        fixed: usize,
        sig: &ArgSig,
        ownership: ArgOwnership,
        env: &mut Env,
        cur: &mut BlockId,
        out: &mut LoweredArgs,
    ) {
        let expected = sig.expectation(fixed, self.checked_types);
        let (array, plain) = self.lower_args_as_judged_array(rest, expected, env, cur);
        self.account_for_arg(array, Ty::Array, ownership, false, *cur);
        // A tail of scalars and plain arrays is itself plain, so a `Core` member
        // such as `Core\Arr::append($a['k'], 1)` stays quiet and its subject is
        // lent (`crate::effects::object_operands`).
        if plain {
            out.plain.push(array);
        }
        out.values.push(array);
    }

    /// [`Self::lower_args_as_judged_array`]'s array alone.
    fn lower_args_as_array(
        &mut self,
        rest: &[&nvs_syntax::ast::Arg],
        expected: Option<Ty>,
        env: &mut Env,
        cur: &mut BlockId,
    ) -> ValueId {
        self.lower_args_as_judged_array(rest, expected, env, cur).0
    }

    /// A run of written arguments, built into one `array<T>` keyed `"0"`,
    /// `"1"`, … in written order, with each `...` argument's own entries
    /// flattened in at the position it was written.
    ///
    /// The shape both variadic call sites share: a resolved call's variadic
    /// tail ([`Self::lower_variadic_tail`], which owns what the array *means*
    /// there) and a call through a `callable` that wrote a `...`
    /// ([`Self::lower_callable_call`], where it is the whole argument list).
    /// `expected` is the element type to widen each written-out entry into, and
    /// is `None` at the second site: `rule:types/anonymous-function` gives `callable` no parameter
    /// list, so there is nothing to widen towards.
    ///
    /// The returned array is a **fresh producer** and is left accounted to
    /// nobody: each caller decides whether it is an argument
    /// ([`Self::account_for_arg`]) or its own temporary, and one of the two has
    /// to happen or the allocation leaks.
    ///
    /// The `bool` is whether no entry may be an object or hold one: every
    /// written argument is a scalar or a plain array, and every spread subject
    /// is a plain array.
    fn lower_args_as_judged_array(
        &mut self,
        rest: &[&nvs_syntax::ast::Arg],
        expected: Option<Ty>,
        env: &mut Env,
        cur: &mut BlockId,
    ) -> (ValueId, bool) {
        let mut plain = true;
        // Every argument written out one by one is a prefix of the tail: a
        // positional argument cannot follow a `...` (`nvs_types`' E0488) and a
        // `name:` never reaches the variadic parameter at all, so the first
        // spread is where the lowering-time keys stop.
        let spread_from = rest.iter().position(|arg| arg.spread).unwrap_or(rest.len());
        // Each element is staged until `ArrayNew` takes it, exactly as an array
        // literal's are: a later argument that throws must release the earlier ones.
        let mark = self.temporaries_mark();
        let mut entries = Vec::with_capacity(spread_from);
        for (index, arg) in rest[..spread_from].iter().enumerate() {
            let (v, ty) = self.lower_expr(&arg.value, expected, env, cur);
            plain &= !crate::effects::may_be_an_object(
                Some(&ty),
                self.exprs.is_plain_array(arg.value.span),
            );
            if ty.is_refcounted() && self.sole_operand_borrowed(&arg.value) {
                self.emit_retain(*cur, v);
            }
            // The element is stored as a whole `nvs_runtime::Value`, so it is
            // widened into the parameter's own representation here exactly as
            // a fixed argument is — `Self::coerce` is ownership-transparent,
            // so the retain above still pays for what lands in the array.
            let v = match expected {
                Some(expected) => self.coerce(*cur, v, ty, expected, env),
                None => v,
            };
            if ty.is_refcounted() {
                self.own_transferred_temporary(v);
            }
            entries.push((index.to_string(), v));
        }
        self.forget_transferred_since(mark);
        let (mut array, _) = self.emit(*cur, Ty::Array, InstKind::ArrayNew { entries });
        if spread_from < rest.len() {
            // The tail array is named by no local while the copies run, and
            // `ArraySpread` can throw, so it is this frame's temporary and is
            // re-pointed after every write — exactly what an array literal
            // containing a spread does with the array it is building.
            let slot = self.temporaries_mark();
            self.own_temporary(array);
            for (index, arg) in rest[spread_from..].iter().enumerate() {
                assert!(
                    arg.spread,
                    "nvs-ir: a positional argument follows a `...` in a variadic tail — \
                     this crate trusts nvs_types::check_program already reported it as E0488"
                );
                let mark = self.temporaries_mark();
                // The subject is *borrowed* by the copy, so a freshly-built one
                // is this frame's to release on whichever edge the copy takes.
                let (subject, subject_ty) = self.lower_expr(&arg.value, None, env, cur);
                plain &= subject_ty == Ty::Array && self.exprs.is_plain_array(arg.value.span);
                // The written arguments have integer keys, which no spread
                // writes again, so only an earlier spread's entry is replaced.
                self.stage_spread_subject(&arg.value, (subject, subject_ty), index > 0, *cur);
                array = self
                    .emit_fallible(
                        *cur,
                        Ty::Array,
                        InstKind::ArraySpread {
                            array,
                            subject,
                            owned: false,
                        },
                        env,
                    )
                    .0;
                self.retarget_temporary(slot, array);
                self.release_temporaries_since(mark, *cur);
            }
            // The finished array is the caller's from here, exactly as the
            // no-spread one beside it is.
            self.forget_temporary(slot);
        }
        (array, plain)
    }

    /// Which frame owes a release for one lowered argument, and whether it has
    /// to take a reference first — the caller-side half of the refcount
    /// protocol, in one table:
    ///
    /// * A **borrowed** argument some other binding already owns (`aliasing`)
    ///   is that binding's to release, not this call site's.
    /// * A **borrowed** argument this expression built — an anonymous function, a
    ///   nested call's result, a concatenation, a materialized default — has
    ///   exactly one owner, and it is this frame.
    /// * A **transferred** argument is released by the callee's own exit sweep
    ///   either way, from the moment the call is emitted; a copy of storage
    ///   someone else owns needs a second reference first, a freshly built
    ///   value does not. Until that instruction exists it is still this
    ///   frame's, so it is staged too, under
    ///   [`TemporaryKind::Transferred`].
    ///
    /// Shared by the written arguments, the materialized defaults and each
    /// flattened option, so a bag's options are accounted exactly as the
    /// arguments beside them are.
    ///
    /// Everything it stages goes on [`Self::owned_temporaries`] rather than
    /// into a list the caller gets back: a later argument's own call can throw
    /// before this call is ever emitted, and [`Self::landing_block`] has to be
    /// able to find it.
    pub(crate) fn account_for_arg(
        &mut self,
        v: ValueId,
        ty: Ty,
        ownership: ArgOwnership,
        aliasing: bool,
        cur: BlockId,
    ) {
        if !ty.is_refcounted() {
            return;
        }
        match (ownership, aliasing) {
            (ArgOwnership::Borrowed, true) => {}
            (ArgOwnership::Borrowed, false) => self.own_temporary(v),
            (ArgOwnership::Transferred, aliasing) => {
                if aliasing {
                    self.emit_retain(cur, v);
                }
                self.own_transferred_temporary(v);
            }
        }
    }
    /// Flattens one `rule:core-api/shape-rules` R2 options bag into `out`: one value per option
    /// `options` declares, in that declared order — the written field's value
    /// where the call site gave one, the option's own default where it did
    /// not.
    ///
    /// `written` is the anonymous object the call site passed, or `None` for a
    /// bag omitted entirely. This is why an options argument has to be a
    /// literal at the call site (`nvs_types` reports `E_OPTIONS_NOT_AN_ANON_OBJECT`
    /// for anything else): the flattening is per-option and static, so there
    /// is nothing to read a variable's fields out of. Nothing below this line
    /// — not `nvs-codegen`, not the helper convention a `Core` member is
    /// reached through — learns that bags exist, exactly as nothing learns
    /// that defaults do ([`Self::emit_const_arg`]).
    ///
    /// # Panics
    ///
    /// Panics if `written` is not an anonymous object, or if an option has
    /// neither a written field nor a default: both are shapes
    /// `nvs_types::check_program` and `nvs_types::core_lib` are trusted to
    /// have made impossible.
    #[expect(
        clippy::too_many_arguments,
        reason = "the call-lowering context `Self::lower_call_args` already \
                  threads — expectation, ownership, environment, block — plus \
                  the bag's own two halves; bundling them into a struct would \
                  be one type used at one call site"
    )]
    pub(crate) fn lower_options_arg(
        &mut self,
        written: Option<(&Expr, Later<'_>)>,
        options: &[nvs_types::CoreShapeField],
        defaults: &[(String, nvs_types::ConstArg)],
        checked_types: &TypeInterner,
        ownership: ArgOwnership,
        env: &mut Env,
        cur: &mut BlockId,
        out: &mut LoweredArgs,
    ) {
        let later_args = written.map_or(Later::NONE, |(_, later)| later);
        let fields: Vec<(String, &Expr)> = match written.map(|(expr, _)| expr) {
            Some(expr) => match &expr.kind {
                ExprKind::AnonObject(fields) => fields
                    .iter()
                    .map(|field| (span_text(self.src, field.name).to_owned(), &field.value))
                    .collect(),
                other => panic!(
                    "nvs-ir: an options argument lowered from {other:?} rather than an object \
                     literal — nvs_types::check_program is trusted to have reported \
                     E_OPTIONS_NOT_AN_ANON_OBJECT for anything else"
                ),
            },
            None => Vec::new(),
        };
        // The written fields in the order they are lowered, which is the
        // options' declared order. A field's later operands are the fields
        // after it here, then the arguments after the bag.
        let lowered: Vec<&Expr> = options
            .iter()
            .filter_map(|option| fields.iter().find(|(field, _)| *field == option.name))
            .map(|(_, value)| *value)
            .chain(later_args.iter())
            .collect();
        let mut next = 0;
        for option in options {
            let name = &option.name;
            // Each flattened option is widened into the slot its *declared*
            // type erases to, exactly as a positional argument is. A helper's
            // slot is a whole `Value` and would take either representation
            // (`ArgSig::helper`), so for a `Core` member this is the identity;
            // a compiled Novis function's slot is typed, and `Throwable|null`
            // being `Ty::Tagged` is what makes the exception constructor's
            // `{previous}` bag reach it at all.
            let expected = erase_checked_ty(option.ty, checked_types);
            if let Some((_, value)) = fields.iter().find(|(field, _)| field == name) {
                let (v, ty) = self.lower_expr(value, Some(expected), env, cur);
                next += 1;
                let later = Later::exprs(&lowered[next..]).then_code(later_args.runs_code());
                let site = OperandSite::Argument;
                let aliasing = self.borrowed_arg(site, value, (v, ty), ownership, later, *cur);
                self.account_for_arg(v, ty, ownership, aliasing, *cur);
                let v = self.coerce(*cur, v, ty, expected, env);
                out.values.push(v);
                continue;
            }
            let default = defaults
                .iter()
                .find(|(option, _)| option == name)
                .map(|(_, value)| value)
                .unwrap_or_else(|| {
                    panic!(
                        "nvs-ir: the option `{name}` was omitted at a call site and has no \
                         default — nvs_types::core_lib is trusted to record one per declared \
                         option"
                    )
                });
            let (v, ty) = self.emit_const_arg(default, Some(expected), env, *cur);
            self.account_for_arg(v, ty, ownership, false, *cur);
            let v = self.coerce(*cur, v, ty, expected, env);
            out.values.push(v);
        }
    }
    /// Materializes one omitted parameter's default as an ordinary constant in
    /// `cur`.
    ///
    /// This is the whole of Novis's default-argument mechanism at the IR level,
    /// which is the point of evaluating a default at signature collection
    /// rather than in the callee (`nvs_types::defaults` owns why): every
    /// compiled function keeps exactly one arity, so nothing below this line —
    /// not the `rule:errors/propagation` call ABI, not `nvs-codegen`, not the helper
    /// convention a `Core` member is reached through — learns that defaults
    /// exist at all.
    ///
    /// A `ConstArg::Str` is the same `InstKind::ConstStr` a written string
    /// literal lowers to.
    /// `ConstArg::Bytes` is that entry under `Ty::Bytes` — one allocation,
    /// one tag apart — and it is the only way a `bytes` constant enters a
    /// program at all, since the language has no `bytes` literal.
    ///
    /// `ConstArg::Built` is the one entry that emits a **call** rather than a
    /// constant — an instance has no constant form, so what an `rule:classes/no-free-functions-or-constants` class
    /// constant of instance type inlines is the `Core` member that produces
    /// one. It is therefore the one entry that can fail, and it carries
    /// `rule:errors/propagation`'s error edge like any other call.
    ///
    /// `position` is the IR type of the slot the constant is being emitted
    /// into, where the caller has one, and it decides exactly one thing: an
    /// integer constant landing in a [`Ty::Enum`] slot is emitted **as that
    /// enum**. `nvs_types::defaults` folds `Mode::Fast` to the case's backing
    /// integer and loses the name doing it, so without the position an omitted
    /// enum argument would be the one value in the IR whose type disagrees
    /// with the parameter it fills — the same `InstKind::ConstInt` a written
    /// `Mode::Fast` lowers to ([`Self::lower_expr`]'s enum-case arm), under
    /// [`Ty::Int`]. The bits are identical either way ([`Ty::Enum`]'s own
    /// doc), which is why this is a typing rule rather than a conversion, and
    /// `crates/nvs-ir/tests/parameter_defaults.rs` is what holds it.
    ///
    /// `None` where the constant is its own position: a folded array's entries
    /// and a shape's fields are placed by their own containers, and an inlined
    /// class constant is the expression.
    pub(crate) fn emit_const_arg(
        &mut self,
        default: &nvs_types::ConstArg,
        position: Option<Ty>,
        env: &mut Env,
        cur: BlockId,
    ) -> (ValueId, Ty) {
        if let nvs_types::ConstArg::Built { symbol, args } = default {
            // `Zone::UTC`, and every constant built the same way, is a written
            // zone: one immortal instance and no call.
            if *symbol == "nvs_core_time_zone_of"
                && let [nvs_types::ConstArg::Str(id)] = args.as_slice()
            {
                return self.emit(cur, Ty::Object, InstKind::ConstZone(id.clone()));
            }
            let mark = self.temporaries_mark();
            // A `Core` member *borrows* its arguments (`InstKind::CoreCall`),
            // and each of these was freshly materialized here, so this frame
            // is the only owner — a `Const::Str` argument leaks without this,
            // once per use site of the constant. Staged the same way a written
            // argument is, so the builder's own failure edge drops them too.
            let values: crate::ir::Args = args
                .iter()
                .map(|arg| {
                    let (v, ty) = self.emit_const_arg(arg, None, env, cur);
                    self.account_for_arg(v, ty, ArgOwnership::Borrowed, false, cur);
                    v
                })
                .collect();
            let built = self.emit_fallible(
                cur,
                Ty::Object,
                InstKind::CoreCall {
                    symbol,
                    args: values,
                    subject: None,
                    proven: 0,
                    plain: 0,
                },
                env,
            );
            self.release_temporaries_since(mark, cur);
            return built;
        }
        let (ty, kind) = match default {
            nvs_types::ConstArg::Null => (Ty::Null, InstKind::ConstNull),
            // Already tagged, and that is the point: an omitted *nullable*
            // option's slot has to hold something a written `null` cannot,
            // and `Tag::Unset` is it (`InstKind::ConstUnset`). Emitting it as
            // `Ty::Tagged` also makes the widening below the identity, since
            // a nullable option's declared slot erases to `Ty::Tagged` too.
            nvs_types::ConstArg::NeverWritten => (Ty::Tagged, InstKind::ConstUnset),
            nvs_types::ConstArg::Bool(b) => (Ty::Bool, InstKind::ConstBool(*b)),
            nvs_types::ConstArg::Int(v) => (Ty::Int, InstKind::ConstInt(*v)),
            nvs_types::ConstArg::Uint(v) => (Ty::Uint, InstKind::ConstUint(*v)),
            // A case is its backing integer under `Ty::Enum`, the type a
            // written `Mode::Fast` lowers to, so a case inside a folded array
            // or shape is stored under the enum tag with no position to say so.
            nvs_types::ConstArg::EnumInt(v) => (Ty::Enum(EnumRepr::Int), InstKind::ConstInt(*v)),
            nvs_types::ConstArg::EnumUint(v) => (Ty::Enum(EnumRepr::Uint), InstKind::ConstUint(*v)),
            nvs_types::ConstArg::Float(v) => (Ty::Float, InstKind::ConstFloat(*v)),
            &nvs_types::ConstArg::Decimal {
                negative,
                mantissa,
                scale,
            } => (
                Ty::Decimal,
                InstKind::ConstDecimal {
                    negative,
                    mantissa,
                    scale,
                },
            ),
            nvs_types::ConstArg::Str(s) => (Ty::Str, InstKind::ConstStr(s.clone())),
            nvs_types::ConstArg::Bytes(b) => (Ty::Bytes, InstKind::ConstBytes(b.clone())),
            // `= Foo::class` at a `class<T>` parameter: the descriptor constant
            // `Foo::class as class<T>` folds to, with no name string built.
            nvs_types::ConstArg::ClassRef(class) => (
                Ty::ClassDesc,
                InstKind::ClassDescConst {
                    class: class.shared(),
                },
            ),
            // The same instruction a written `[]` lowers to — an empty
            // `ArrayNew` is already the fixed-shape array literal's own zero case
            // (`InstKind::ArrayNew`'s doc comment), so an omitted `array<T>`
            // argument and a written one produce the identical value with the
            // identical single natural owner.
            nvs_types::ConstArg::EmptyArray => (
                Ty::Array,
                InstKind::ArrayNew {
                    entries: Vec::new(),
                },
            ),
            // A bag has no single constant to emit — it is one per option, so
            // its own two call sites expand it before reaching here.
            nvs_types::ConstArg::Options(_) => panic!(
                "nvs-ir: an options bag has no IR constant of its own; \
                 `Lowering::lower_options_arg` expands it per option"
            ),
            // The same, one level further: a shape parameter is written at
            // every call site (`ConstArg::RequiredShape`), so reaching here
            // means an argument the arity check should already have demanded
            // was treated as omitted.
            nvs_types::ConstArg::RequiredShape(_) => panic!(
                "nvs-ir: a shape parameter has no IR constant of its own and is never omitted; \
                 `Lowering::lower_options_arg` expands its written literal per slot"
            ),
            // Handled above, before the constant table: it is a call.
            nvs_types::ConstArg::Built { .. } => unreachable!(),
            // `rule:attributes/retrieval-folds-while-checking`'s folded retrieval. Both build a value out of
            // several, so neither is one instruction and both return early.
            nvs_types::ConstArg::Shape(fields) => {
                return self.emit_const_shape(fields, env, cur);
            }
            // A constant array with a recipe is read from the program's table, built once
            // per core (`InstKind::ConstArray`). One with a class reference inside has no
            // recipe and is built here, entry by entry.
            nvs_types::ConstArg::Array(entries) => {
                match super::value_default(default).filter(|_| !entries.is_empty()) {
                    Some(recipe) => (
                        Ty::Array,
                        InstKind::ConstArray {
                            recipe: Box::new(recipe),
                        },
                    ),
                    None => {
                        let mut values = Vec::with_capacity(entries.len());
                        for (key, entry) in entries {
                            let (value, _) = self.emit_const_arg(entry, None, env, cur);
                            values.push((key.clone(), value));
                        }
                        (Ty::Array, InstKind::ArrayNew { entries: values })
                    }
                }
            }
        };
        // The one thing the position decides. A `Core` member's enum default
        // arrives as a plain integer constant (`nvs_types::core_lib`), and is
        // emitted here under the enum type the slot declares. A case's backing
        // integer and the enum it is a case of are the same bits (`Ty::Enum`'s
        // own doc), so nothing is converted.
        let ty = match (position, &kind) {
            (Some(Ty::Enum(repr @ EnumRepr::Int)), InstKind::ConstInt(_))
            | (Some(Ty::Enum(repr @ EnumRepr::Uint)), InstKind::ConstUint(_)) => Ty::Enum(repr),
            _ => ty,
        };
        self.emit(cur, ty, kind)
    }

    /// An `rule:types/anonymous-object`
    /// shape value, materialized from a constant rather than from a written
    /// literal — `rule:attributes/retrieval-folds-while-checking`'s fold is the one producer.
    ///
    /// Deliberately the same synthesized class a written literal of the same
    /// field set gets ([`super::shape_class_label`], keyed on the sorted
    /// names), so a retrieved payload and a hand-written `{ path: "/x" }` are
    /// one class with one layout: `nvs_types` matched the payload against the
    /// caller's shape structurally, and two classes for one shape would make
    /// the field offsets they agree on a coincidence.
    ///
    /// No retain on any field: every value here is a constant this call just
    /// emitted, so each is a fresh producer whose one reference the slot takes
    /// — the written literal's [`Self::sole_operand_borrowed`] question has no
    /// expression to ask about and no borrowed operand to ask it of.
    fn emit_const_shape(
        &mut self,
        fields: &[(String, nvs_types::ConstArg)],
        env: &mut Env,
        cur: BlockId,
    ) -> (ValueId, Ty) {
        let mut sorted: Vec<String> = fields.iter().map(|(name, _)| name.clone()).collect();
        sorted.sort();
        sorted.dedup();
        let class = super::shape_class_label(&sorted);
        let (obj, _) = self.emit_fallible(
            cur,
            Ty::Object,
            InstKind::New {
                class: class.as_str().into(),
                ctor: None,
                args: crate::ir::Args::new(),
            },
            env,
        );
        let mut reprs: FxHashMap<&str, Ty> = FxHashMap::default();
        for (name, value) in fields {
            let (value, ty) = self.emit_const_arg(value, None, env, cur);
            reprs.insert(name.as_str(), ty);
            self.emit_field_set(cur, obj, class.as_str().into(), name.as_str().into(), value);
        }
        let reprs = sorted
            .iter()
            .map(|name| reprs[name.as_str()])
            .collect::<Vec<_>>();
        self.record_shape_class(class, sorted, reprs);
        (obj, Ty::Object)
    }
    /// `$fn(...)` —
    /// `rule:types/anonymous-function`'s
    /// callable, called through the variable holding it.
    ///
    /// One [`Helper::CallCallable`], with the callable at `args[0]` and its
    /// arguments after it in written order — which is
    /// `nvs_runtime::call_callable`, the same entry point every `Core` member
    /// taking a `callable` already reaches, so a callable invoked from Novis
    /// takes no second path into a compiled body. It is deliberately **not**
    /// an [`InstKind::Call`]: a bare `callable` carries no parameter list
    /// (`rule:types/callable-signature`), so
    /// there is no resolved target to name, no per-argument expected type to
    /// lower against and no arity to check, and the callable object's own
    /// `invoke` answers all three at run time.
    ///
    /// Ownership is [`Self::account_for_arg`]'s borrowed column, the callable
    /// itself included: `call_callable` retains everything it passes and the
    /// callee's exit sweep releases that, so this frame keeps owning exactly
    /// what it lowered. Whatever the expression built is released after the
    /// call, and on the error edge by the landing block — the shape a `Core`
    /// member's arguments already have.
    ///
    /// # A `...` argument
    ///
    /// A spread makes the argument *count* the subject's own run-time length,
    /// and [`Helper::CallCallable`]'s count is a literal in the emitted call —
    /// `nvs-codegen` writes it beside the argument slot. So a call site that
    /// wrote one goes through [`Helper::CallCallableArray`] instead, with the
    /// whole list built into one array by [`Self::lower_args_as_array`], which
    /// is the same array a resolved call's variadic tail already is. That
    /// array is one more borrowed argument, so this frame releases it on both
    /// edges exactly as it releases everything else it built here.
    ///
    /// # `$f(...)`
    ///
    /// The method-reference sentinel makes no call at all.
    /// `rule:types/callable-values` gives `callable` exactly one
    /// inhabitant, a callable object, so `$f(...)` already names the value a reference
    /// to `$f` would have to produce and the answer is that callable itself,
    /// pinned by
    /// `tests/conformance/lang/a-method-reference-of-a-callable-is-that-callable.nvst`.
    /// It is handed on as a fresh owner: one retain where the callee borrowed a
    /// slot this frame does not own, and none where the callee already produced
    /// one, which is [`Self::sole_operand_borrowed`]'s judgment everywhere else in this
    /// file.
    ///
    /// # Panics
    ///
    /// Panics for a `name:` argument — `rule:types/anonymous-function` gives
    /// `callable` no parameter list, so there is no parameter for a name to fill
    /// and `nvs_types` refuses one where it is written (`E0712`).
    pub(crate) fn lower_callable_call(
        &mut self,
        call: &Expr,
        callee: &Expr,
        args: &CallArgs,
        env: &mut Env,
        cur: &mut BlockId,
    ) -> (ValueId, Ty) {
        let list = match args {
            CallArgs::List(list) => list,
            CallArgs::MethodRef => {
                let (anon_fn, callable_ty) = self.lower_expr(callee, None, env, cur);
                if callable_ty.is_refcounted() && self.sole_operand_borrowed(callee) {
                    self.emit_retain(*cur, anon_fn);
                }
                return (anon_fn, callable_ty);
            }
        };
        // `rule:types/callable-signature`: the checker records this on the
        // call's own span, and only where the callee's type named its
        // parameters — so its *absence* is what keeps every other site on the
        // dynamic path. Read out whole here, because the borrow of the check
        // run's table ends where this statement does and the frame is mutated
        // below.
        let proven = match self.exprs.lookup(call.span) {
            Some(ExprInfo::CallThroughSignature { params, ret }) => Some((params.clone(), *ret)),
            _ => None,
        };
        // Before the callable, not before the argument list: a freshly built
        // one — `(fn (): int => 7)()` — is this frame's temporary too, and an
        // argument that throws while it is in flight has to drop it.
        let mark = self.temporaries_mark();
        // The callable and each argument are judged against the arguments
        // written after them, which can replace the slot they were read from.
        let site = OperandSite::CallableArgument;
        let borrowed = ArgOwnership::Borrowed;
        let (anon_fn, callable_ty) = self.lower_expr(callee, None, env, cur);
        let aliasing = self.borrowed_arg(
            site,
            callee,
            (anon_fn, callable_ty),
            borrowed,
            Later::args(list),
            *cur,
        );
        self.account_for_arg(anon_fn, callable_ty, borrowed, aliasing, *cur);
        let mut values = crate::ir::Args::from([anon_fn]);
        assert!(
            list.iter().all(|arg| arg.name.is_none()),
            "nvs-ir: a `name:` argument reached a call through a `callable` — this crate trusts \
             nvs_types::check_program already reported it as E0712"
        );
        // A `...` makes the argument *count* a run-time fact, which the one
        // helper whose count is a literal in the emitted call cannot carry. So
        // the whole list becomes one array instead, and the other helper reads
        // its length — see `Helper::CallCallableArray`.
        let helper = match list.iter().any(|arg| arg.spread) {
            true => {
                let rest: Vec<&nvs_syntax::ast::Arg> = list.iter().collect();
                let array = self.lower_args_as_array(&rest, None, env, cur);
                self.account_for_arg(array, Ty::Array, ArgOwnership::Borrowed, false, *cur);
                values.push(array);
                Helper::CallCallableArray
            }
            false => match &proven {
                // The proof spent on the arguments. Each one reaches the callee
                // in the representation its *declared* parameter names, because
                // `nvs_runtime::callable`'s `check_param_tags` — the one thing
                // this helper does not run — is also what widened an `int` into
                // a `float` parameter, and nothing else would.
                Some((params, _)) => {
                    assert_eq!(
                        list.len(),
                        params.len(),
                        "nvs-ir: a proven call through a `callable` signature was recorded for a \
                         list of a different length — nvs_types::expr::calls records \
                         `ExprInfo::CallThroughSignature` only where the counts agree"
                    );
                    for (i, (arg, param)) in list.iter().zip(params.iter()).enumerate() {
                        let (v, ty) = self.lower_expr(&arg.value, None, env, cur);
                        let later = Later::args(&list[i + 1..]);
                        let aliasing =
                            self.borrowed_arg(site, &arg.value, (v, ty), borrowed, later, *cur);
                        let want = erase_checked_ty(*param, self.checked_types);
                        let v = self.coerce(*cur, v, ty, want, env);
                        self.account_for_arg(v, want, borrowed, aliasing, *cur);
                        values.push(v);
                    }
                    Helper::CallCallableProven
                }
                None => {
                    for (i, arg) in list.iter().enumerate() {
                        let (v, ty) = self.lower_expr(&arg.value, None, env, cur);
                        let later = Later::args(&list[i + 1..]);
                        let aliasing =
                            self.borrowed_arg(site, &arg.value, (v, ty), borrowed, later, *cur);
                        self.account_for_arg(v, ty, borrowed, aliasing, *cur);
                        values.push(v);
                    }
                    Helper::CallCallable
                }
            },
        };
        // `Ty::Tagged` is what the callee writes into the out slot whatever it
        // declares, and `mixed` is the only answer the checker has for a call
        // whose target it cannot name — `nvs_types::expr`'s own `ExprKind::Call`
        // arm.
        let (value, ty) = self.emit_fallible(
            *cur,
            Ty::Tagged,
            InstKind::HelperCall {
                helper,
                args: values,
            },
            env,
        );
        // The proof spent on the result: a proven site's callee declared what
        // it answers, so the slot is read at that representation here rather
        // than left for every consumer to narrow one `mixed` at a time.
        // `Ty::Void` names no register at all and `Ty::Tagged` is already what
        // the slot holds, so neither of those moves.
        let narrowed = proven
            .map(|(_, ret)| erase_checked_ty(ret, self.checked_types))
            .filter(|repr| !matches!(repr, Ty::Tagged | Ty::Void));
        let called = match narrowed {
            Some(repr) => (self.coerce(*cur, value, ty, repr, env), repr),
            None => (value, ty),
        };
        self.release_temporaries_since(mark, *cur);
        called
    }
    /// `$m->method(...)` on a **`mixed`** receiver —
    /// `rule:types/erased-member-access`'s
    /// deferral applied to a call, which
    /// [`crate::ir::Helper::CallErasedMethod`] owns the convention for.
    ///
    /// One helper, with the receiver at `args[0]` still **tagged** — nothing
    /// proved it holds an object, so the tag test is the runtime's — the
    /// member name at `args[1]` as an immortal `string` constant, and every
    /// argument in written order packed into one array at `args[2]`. It is
    /// deliberately not an [`InstKind::Call`] nor an [`InstKind::CallVirtual`]:
    /// there is no resolved target to name, no signature to lower each
    /// argument against and no arity to check against, and the receiver's own
    /// class descriptor answers all three when the call runs.
    ///
    /// The arguments are packed rather than passed one per slot for
    /// [`Self::lower_callable_call`]'s `...` reason, and here it holds for
    /// *every* site: a helper's argument count is a literal `nvs-codegen`
    /// writes beside the slot, while what this call site wrote is judged
    /// against a callee chosen when it runs. So one shape carries both the
    /// spread and the plain list, and the array is the same one a variadic
    /// tail already is.
    ///
    /// Ownership is [`Self::lower_callable_call`]'s throughout — the borrowed
    /// column for the receiver and for the array, released on both edges by
    /// this frame — and the name needs no accounting at all, an
    /// `InstKind::ConstStr` being an immortal address in the unit's data
    /// section rather than an allocation.
    ///
    /// # Panics
    ///
    /// Panics naming any shape `nvs_types` is trusted to have settled first: a
    /// `name:` argument (`E0712`) and an `inout` one (`E0714`), neither of
    /// which the deferral can express, and the method-reference sentinel,
    /// which is `rule:types/callable-values`'s `$m->method(...)` and names a callable *value*
    /// rather than making a call — refused where it is written (`E0732`),
    /// because a callable carries its callee and the deferral has none to
    /// carry. No program constructs any of the three, so each is an engine
    /// invariant rather than a shape the language still refuses.
    ///
    /// `member` is the method's name and the call's span, under which the
    /// checker records the call's restricted-act list.
    pub(crate) fn lower_erased_method_call(
        &mut self,
        object: &Expr,
        nullsafe: bool,
        member: (&str, nvs_diagnostics::Span),
        args: &CallArgs,
        env: &mut Env,
        cur: &mut BlockId,
    ) -> (ValueId, Ty) {
        let (name, span) = member;
        let CallArgs::List(list) = args else {
            panic!(
                "nvs-ir: a call through a `mixed` receiver reached lowering with \
                 {args:?} where a written argument list belongs — `ExprInfo::ErasedCall` \
                 is recorded only for the non-sentinel branch, `rule:types/callable-values`'s \
                 `$m->method(...)` being refused where it is written (`E0732`), so no \
                 program constructs this"
            );
        };
        assert!(
            list.iter().all(|arg| arg.name.is_none() && !arg.inout),
            "nvs-ir: a `name:` or `inout` argument reached a call through a `mixed` receiver — \
             this crate trusts nvs_types::check_program already reported it as E0712/E0714"
        );
        // Before the receiver, not before the argument list: a freshly built
        // receiver is this frame's temporary too, and an argument that throws
        // while it is in flight has to drop it.
        let mark = self.temporaries_mark();
        // `ReceiverProof::Erased`: no `Untag` is emitted, so the whole tagged
        // value travels to the helper and the tag test is made there.
        let (object_v, receiver_ty, guard) =
            self.open_nullsafe(object, nullsafe, ReceiverProof::Erased, env, cur);
        // The arguments can replace the slot the receiver was read from.
        let borrowed = ArgOwnership::Borrowed;
        let receiver = (object_v, receiver_ty);
        let aliasing = self.borrowed_arg(
            OperandSite::Argument,
            object,
            receiver,
            borrowed,
            Later::args(list),
            *cur,
        );
        self.account_for_arg(object_v, receiver_ty, borrowed, aliasing, *cur);
        // Once the receiver is this frame's to release, and before the
        // arguments run: a call through a typed receiver does not compile at
        // all, so no argument runs there either.
        self.restricted_erased_act(*cur, span, object_v, name, 0, env);
        let (member, _) = self.emit(*cur, Ty::Str, InstKind::ConstStr(name.to_owned()));
        let rest: Vec<&nvs_syntax::ast::Arg> = list.iter().collect();
        let array = self.lower_args_as_array(&rest, None, env, cur);
        self.account_for_arg(array, Ty::Array, ArgOwnership::Borrowed, false, *cur);
        // `Ty::Tagged` because `mixed` is the only answer the checker has for
        // a call whose target it cannot name — `nvs_types::expr::calls`'
        // `ExprInfo::ErasedCall` arm.
        let (v, ty) = self.emit_fallible(
            *cur,
            Ty::Tagged,
            InstKind::HelperCall {
                helper: Helper::CallErasedMethod,
                args: crate::ir::Args::from([object_v, member, array]),
            },
            env,
        );
        self.release_temporaries_since(mark, *cur);
        self.close_nullsafe(guard, v, ty, env, cur)
    }

    /// `$fn->bindTo($obj)`, `$fn->bind($obj)` and `$fn->call($obj, ...)` —
    /// `nvs_types`' `ExprInfo::CallableRebind`.
    ///
    /// All three emit [`Helper::BindCallable`] on the callable and the first
    /// argument, and `bind`/`bindTo` give its result. `call` then calls that
    /// result with the rest of the arguments, exactly as
    /// [`Self::lower_callable_call`]'s dynamic path calls a callable, and the
    /// bound copy is a temporary this frame frees after the call.
    ///
    /// The receiver stays tagged ([`ReceiverProof::Erased`]): the helper tests
    /// that it is a callable, so a `?->` needs only the `null` test.
    ///
    /// # Panics
    ///
    /// Panics for the method-reference sentinel, for which `nvs_types`
    /// records nothing, and for an empty list, which it refuses as `E0402`.
    pub(crate) fn lower_callable_rebind(
        &mut self,
        object: &Expr,
        nullsafe: bool,
        call: bool,
        args: &CallArgs,
        env: &mut Env,
        cur: &mut BlockId,
    ) -> (ValueId, Ty) {
        let CallArgs::List(list) = args else {
            panic!(
                "nvs-ir: a callable rebind reached lowering with {args:?} where a written \
                 argument list belongs — nvs_types records `ExprInfo::CallableRebind` only \
                 for a list"
            );
        };
        let (this_arg, rest) = list.split_first().unwrap_or_else(|| {
            panic!(
                "nvs-ir: a callable rebind reached lowering with no argument — nvs_types \
                 refuses that as E0402"
            )
        });
        let mark = self.temporaries_mark();
        let (anon_fn, callable_ty, guard) =
            self.open_nullsafe(object, nullsafe, ReceiverProof::Erased, env, cur);
        // The callable is read by the bind, after the first argument, and each
        // later argument by the call, after the ones written after it.
        let site = OperandSite::CallableArgument;
        let borrowed = ArgOwnership::Borrowed;
        let first = [&this_arg.value];
        let aliasing = self.borrowed_arg(
            site,
            object,
            (anon_fn, callable_ty),
            borrowed,
            Later::exprs(&first),
            *cur,
        );
        self.account_for_arg(anon_fn, callable_ty, borrowed, aliasing, *cur);
        let (this_v, this_ty) = self.lower_expr(&this_arg.value, None, env, cur);
        let aliasing = self.sole_operand_borrowed(&this_arg.value);
        self.account_for_arg(this_v, this_ty, borrowed, aliasing, *cur);
        let (bound, bound_ty) = self.emit_fallible(
            *cur,
            Ty::Object,
            InstKind::HelperCall {
                helper: Helper::BindCallable,
                args: crate::ir::Args::from([anon_fn, this_v]),
            },
            env,
        );
        if !call {
            self.release_temporaries_since(mark, *cur);
            return self.close_nullsafe(guard, bound, bound_ty, env, cur);
        }
        self.account_for_arg(bound, bound_ty, ArgOwnership::Borrowed, false, *cur);
        let mut values = crate::ir::Args::from([bound]);
        let helper = if rest.iter().any(|arg| arg.spread) {
            let rest: Vec<&nvs_syntax::ast::Arg> = rest.iter().collect();
            let array = self.lower_args_as_array(&rest, None, env, cur);
            self.account_for_arg(array, Ty::Array, ArgOwnership::Borrowed, false, *cur);
            values.push(array);
            Helper::CallCallableArray
        } else {
            for (i, arg) in rest.iter().enumerate() {
                let (v, ty) = self.lower_expr(&arg.value, None, env, cur);
                let later = Later::args(&rest[i + 1..]);
                let aliasing = self.borrowed_arg(site, &arg.value, (v, ty), borrowed, later, *cur);
                self.account_for_arg(v, ty, borrowed, aliasing, *cur);
                values.push(v);
            }
            Helper::CallCallable
        };
        let (v, ty) = self.emit_fallible(
            *cur,
            Ty::Tagged,
            InstKind::HelperCall {
                helper,
                args: values,
            },
            env,
        );
        self.release_temporaries_since(mark, *cur);
        self.close_nullsafe(guard, v, ty, env, cur)
    }
    /// Records `v` as a reference this frame owns and nothing else can find —
    /// see [`Self::owned_temporaries`], which owns the whole protocol.
    pub(crate) fn own_temporary(&mut self, v: ValueId) {
        self.owned_temporaries.push((v, TemporaryKind::Owned));
    }
    /// Records `v` as a reference this frame holds only until the call it was
    /// staged for is emitted — see [`TemporaryKind::Transferred`], and
    /// [`Self::forget_transferred_since`], which is its normal edge.
    pub(crate) fn own_transferred_temporary(&mut self, v: ValueId) {
        self.owned_temporaries.push((v, TemporaryKind::Transferred));
    }
    /// The height of [`Self::owned_temporaries`] before a call's arguments are
    /// lowered — what [`Self::release_temporaries_since`] releases back down
    /// to once the call has been emitted.
    ///
    /// Taken **before the receiver**, not before the argument list: a
    /// freshly-built receiver is this frame's temporary too, and an argument
    /// that throws while it is in flight has to drop it.
    pub(crate) fn temporaries_mark(&self) -> usize {
        self.owned_temporaries.len()
    }
    /// Releases every temporary staged since `mark` into `cur`, in the order
    /// they were staged — the normal edge of the call that borrowed them.
    ///
    /// The error edge is [`Self::landing_block`]'s, and it releases the same
    /// values off the same stack: one set of temporaries, two exits, which is
    /// why nothing here is handed a list to keep in step with.
    ///
    /// It reads the stack in place and truncates it after, so it makes no list.
    pub(crate) fn release_temporaries_since(&mut self, mark: usize, cur: BlockId) {
        for at in mark..self.owned_temporaries.len() {
            let (v, kind) = self.owned_temporaries[at];
            // A transferred entry reaching here at all means its own call site
            // did not forget it, and this edge is a normal one — so the call
            // was emitted and its callee already owns the reference. Dropping
            // it is the backstop; releasing it would be the double drop.
            if kind == TemporaryKind::Owned {
                self.emit_release(cur, v);
            }
        }
        self.owned_temporaries.truncate(mark);
    }
    /// Drops every [`TemporaryKind::Transferred`] entry staged since `mark`
    /// without releasing it, the owned ones staged beside them keeping their
    /// place — the normal edge of a call whose arguments the callee now owns.
    ///
    /// Run immediately *before* the call is emitted, not after it and not at
    /// the end of the enclosing statement. The callee's exit sweep releases a
    /// transferred parameter on the callee's *throwing* edge as much as on its
    /// normal one, so the call's own fault edge — built by
    /// [`Self::emit_fallible`], and therefore from whatever is on the stack at
    /// that moment — must already be past them. Everything fallible that
    /// *evaluated* them is behind that point, which is what leaves the leaking
    /// window covered and this one empty.
    ///
    /// The kept entries move down in place, so it makes no list.
    pub(crate) fn forget_transferred_since(&mut self, mark: usize) {
        let mut kept = mark;
        for at in mark..self.owned_temporaries.len() {
            let entry = self.owned_temporaries[at];
            if entry.1 != TemporaryKind::Transferred {
                self.owned_temporaries[kept] = entry;
                kept += 1;
            }
        }
        self.owned_temporaries.truncate(kept);
    }
    /// Drops every entry staged since `mark` **without** releasing it — the
    /// one expression whose in-flight temporary is its own answer.
    ///
    /// [`Self::lower_interpolation`] accumulates through the stack, so the
    /// last `Concat`'s result is still on it when the expression finishes;
    /// from there it is the caller's value, released wherever that caller
    /// puts it. Everything else releases.
    pub(crate) fn forget_temporaries_since(&mut self, mark: usize) {
        self.owned_temporaries.truncate(mark);
    }
    /// Re-points the temporary staged at `slot` — an array under
    /// construction, after a write that consumed its reference and yielded
    /// another name for the same one.
    ///
    /// The one temporary whose *value* changes while later temporaries sit
    /// above it on the stack, so it is addressed by index rather than through
    /// [`Self::forget_temporaries_since`]: truncating down to it would drop an
    /// element's own in-flight temporary without releasing it. Skipping the
    /// re-point would be worse than untidy — a write that separated a shared
    /// array released the reference the old name held, so a landing block
    /// still naming it would release it twice.
    pub(crate) fn retarget_temporary(&mut self, slot: usize, v: ValueId) {
        self.owned_temporaries[slot].0 = v;
    }
    /// Removes the temporary staged at `slot` **without** releasing it, the
    /// entries above it keeping their order — [`Self::forget_temporaries_since`]
    /// for one entry that is no longer the top of the stack, which is what a
    /// finished array literal's own result is.
    pub(crate) fn forget_temporary(&mut self, slot: usize) {
        self.owned_temporaries.remove(slot);
    }
    /// The value staged for `span`, if any — [`Self::staged_targets`] searched
    /// innermost first, which is the whole read side of that table.
    pub(crate) fn staged(&self, span: Span) -> Option<(ValueId, Ty)> {
        self.staged_targets
            .iter()
            .rev()
            .find(|(s, ..)| *s == span)
            .map(|&(_, v, ty)| (v, ty))
    }
    /// Records `(v, ty)` as the already-lowered value of the expression at
    /// `span` — see [`Self::staged_targets`], which owns the protocol.
    pub(crate) fn stage(&mut self, span: Span, v: ValueId, ty: Ty) {
        self.staged_targets.push((span, v, ty));
    }
    /// The height of [`Self::staged_targets`] — the mark
    /// [`Self::unstage_to`] winds back to.
    pub(crate) fn staged_mark(&self) -> usize {
        self.staged_targets.len()
    }
    /// Drops every staging recorded since `mark`. Never releases anything: a
    /// staged entry is a borrow, and whatever owns the value it names —
    /// [`Self::owned_temporaries`], or a durable slot — is what releases it.
    pub(crate) fn unstage_to(&mut self, mark: usize) {
        self.staged_targets.truncate(mark);
    }
    /// A span no expression in this file can carry: empty, one past the last
    /// byte a `u32` offset can name.
    ///
    /// The two things staged under it are an increment's implicit `1` and a
    /// defaulting assignment's zero ([`Self::lower_read_modify_write`]), whose
    /// span is never *read* —
    /// [`Self::lower_expr`] answers from [`Self::staged_targets`] before it
    /// looks at the expression's kind, so the `ExprKind::Int` wrapped around
    /// it never cooks any digits.
    pub(crate) fn synthetic_span(&self) -> Span {
        Span::at(self.src.id(), u32::MAX)
    }
    /// Stages one by-reference argument, returning the [`Ty::Ref`] the callee
    /// is handed — see [`Ty::Ref`], which owns the representation, and
    /// [`Self::lower_call_args`], which owns why `ownership` does not reach
    /// here.
    ///
    /// The holder's receiver (for a property) is lowered exactly once, here,
    /// and remembered in the [`RefHolder`] so the copy-back re-uses it rather
    /// than evaluating it a second time.
    pub(crate) fn stage_ref_arg(
        &mut self,
        arg: &Expr,
        ty: Ty,
        env: &mut Env,
        cur: &mut BlockId,
    ) -> ValueId {
        let mut held = None;
        let object_mark = self.temporaries_mark();
        let (holder, init) = match &arg.kind {
            ExprKind::Variable(name_span) => {
                let name = strip_sigil(span_text(self.src, *name_span)).to_owned();
                let (v, _) = self.lower_expr(arg, Some(ty), env, cur);
                (RefHolder::Local(name), v)
            }
            // `rule:types/a-member-every-class-of-a-union-declares`: the read
            // and the copy-back each test the receiver's class.
            ExprKind::PropertyAccess { object, .. }
                if matches!(
                    self.exprs.lookup(arg.span),
                    Some(ExprInfo::UnionMember { .. })
                ) =>
            {
                let Some(ExprInfo::UnionMember { arms }) = self.exprs.lookup(arg.span) else {
                    unreachable!("the guard above matched a union member");
                };
                let mut field = std::sync::Arc::<str>::default();
                let arms: Vec<(String, String)> = arms
                    .iter()
                    .map(|(tested, record)| {
                        let ExprInfo::Property { class, name, .. } = record else {
                            panic!(
                                "nvs-ir: the by-reference argument at {:?} goes through a union \
                                 whose class `{tested}` gives the property a hook, and nvs_types' \
                                 `check_inout_arg` is expected to have refused it",
                                arg.span
                            );
                        };
                        field.clone_from(name);
                        (tested.to_string(), class.to_string())
                    })
                    .collect();
                let (object_v, object_ty) =
                    self.hold_ref_object(&object.expr(), &mut held, env, cur);
                // `rule:classes/revocable-objects`: checked once, before the
                // read, when one arm's class may be revocable.
                if let Some(tested) = arms
                    .iter()
                    .map(|(tested, _)| tested.clone())
                    .find(|tested| self.exprs.may_be_revocable_class(tested))
                {
                    self.emit_revoked_check(*cur, object_v, object_ty, &tested, env);
                }
                let read = self.branch_on_union_class(
                    object_v,
                    &arms,
                    Some(ty),
                    arg.span,
                    cur,
                    |this, block, class| {
                        if this.exprs.read_may_find_unset(class, &field) {
                            this.emit_never_written_guard(
                                object_v, class, &field, ty, arg.span, env, block,
                            );
                        }
                        let (v, _) = this.emit(
                            *block,
                            ty,
                            InstKind::FieldGet {
                                object: object_v,
                                class: class.into(),
                                field: field.clone(),
                            },
                        );
                        Some(v)
                    },
                );
                let Some(v) = read else {
                    unreachable!("a read with a type joins its arms in one value");
                };
                (
                    RefHolder::UnionField {
                        object: object_v,
                        arms,
                        field,
                        span: arg.span,
                    },
                    v,
                )
            }
            ExprKind::PropertyAccess { object, .. } => {
                let Some(ExprInfo::Property { class, name, .. }) = self.exprs.lookup(arg.span)
                else {
                    panic!(
                        "nvs-ir: the by-reference argument at {:?} is a property with no \
                         resolved declaring class recorded in the typed-expression table — \
                         either it wasn't checked with the same table, or its receiver erased \
                         to a shape/plain `object` (`rule:types/erased-member-access`); nvs_types' \
                         `check_inout_arg` is expected to have refused both",
                        arg.span
                    );
                };
                let class = class.shared();
                let field = name.clone();
                let (object_v, object_ty) =
                    self.hold_ref_object(&object.expr(), &mut held, env, cur);
                // `rule:classes/revocable-objects`: an `inout` property is read
                // here and written back after the call, and both check.
                self.emit_revoked_check(*cur, object_v, object_ty, &class, env);
                // A slot with no value yet is read as every other read of it is
                // (`rule:classes/an-unwritten-property-read-throws`).
                if self.exprs.read_may_find_unset(&class, &field) {
                    self.emit_never_written_guard(object_v, &class, &field, ty, arg.span, env, cur);
                }
                let (v, _) = self.emit(
                    *cur,
                    ty,
                    InstKind::FieldGet {
                        object: object_v,
                        class: class.clone(),
                        field: field.clone(),
                    },
                );
                (
                    RefHolder::Field {
                        object: object_v,
                        class,
                        field,
                    },
                    v,
                )
            }
            other => guarded_by!(
                code::E_INOUT_ARG_NOT_A_PLACE,
                "nvs-ir reached by-reference argument staging from {other:?}. The callee writes \
                 back through the reference, so the argument has to name storage that outlives \
                 the call, and `nvs_types::expr::args::check_inout_arg` refuses every other \
                 operand at the call site — an array element among them, which \
                 `rule:types/arrays`'s copy-on-write separation leaves no stable address"
            ),
        };
        // The staging retain: from here the slot owns one reference of its
        // own, which `Self::write_back_holder`'s release pays back. See
        // `Ty::Ref`'s refcounting section.
        if ty.is_refcounted() {
            self.emit_retain(*cur, init);
        }
        let (slot, _) = self.emit(*cur, Ty::Ref, InstKind::RefSlot { init });
        // From here the staged entry owns the object: every landing block
        // releases it, and `Self::flush_ref_writebacks` after the copy-back.
        self.forget_temporaries_since(object_mark);
        self.pending_refs.push(StagedRef {
            holder,
            slot,
            ty,
            held,
        });
        slot
    }
    /// Lowers the object of an `inout` property argument and takes this
    /// frame's reference to it, in `held` and on [`Self::owned_temporaries`].
    ///
    /// The copy-back uses the object after the call, and a later argument, the
    /// callee or an earlier copy-back can replace the variable or property it
    /// was read from. `$this` is the one object nothing can replace, so it is
    /// used as it is.
    fn hold_ref_object(
        &mut self,
        object: &Expr,
        held: &mut Option<ValueId>,
        env: &mut Env,
        cur: &mut BlockId,
    ) -> (ValueId, Ty) {
        let (v, ty) = self.lower_expr(object, None, env, cur);
        let (v, ty) = self.untag_receiver(v, ty, *cur);
        let is_this = matches!(&object.unparenthesized().kind, ExprKind::Variable(name)
            if span_text(self.src, *name) == "$this");
        if ty.is_refcounted() && !is_this {
            if self.sole_operand_borrowed(object) {
                self.emit_retain(*cur, v);
            }
            self.own_temporary(v);
            *held = Some(v);
        }
        (v, ty)
    }
}

/// One `rule:classes/delegation-by-property` `implements I by $field;` forward, built as a whole
/// [`Function`] — the shape `nvs_types::expr_table::Delegation` decided.
///
/// It is a synthesized **method** rather than a rewrite of the call site, and
/// that is the decision in it: a receiver typed as the interface dispatches on
/// its runtime class, so a rewrite would forward `$post->touch()` and leave
/// `$timestamped->touch()` reaching nothing. `lower_program` adds the same
/// name to the class's method table, which is what that dispatch reads.
///
/// The body is `rule:classes/delegation-by-property`'s own one-liner,
/// `return $this->field->method(...);`: read
/// the field, retain it (a field read borrows, and
/// [`InstKind::CallVirtual`] transfers its receiver), then the call, then the
/// return. The call is late-bound with **no fallback** — the field's declared
/// type is the interface, whose member has no body to name — so the target is
/// whatever the field's runtime class answers, which is the whole point of
/// delegating to it.
///
/// Ownership is the ordinary compiled-method convention: every parameter is
/// transferred in, each argument is transferred straight on to the callee, and
/// `$this` is the one reference this frame owes a release for — on the normal
/// exit and again in the landing block, since a throwing callee already owns
/// what it was handed.
///
/// **`never_written` splits the entry block in two**, and it is
/// `rule:classes/an-unwritten-property-read-throws` reaching the one read this function makes. A `lateinit` delegate field
/// (`rule:classes/lateinit`) is the only one `E0720` admits that no constructor is obliged to
/// fill, and dispatching on what the slot then holds is not a null-receiver
/// bug one call down but an unbounded recursion: [`InstKind::ClassDescOf`] on
/// a slot holding nothing reads the *forwarding* class back and the forward
/// calls itself until the stack is gone. So the read is guarded exactly as a
/// written `$w->logger` is — `Lowering::emit_never_written_guard` owns the
/// argument for why the test is the tag. Its unset edge is the same erased
/// read, so a forward over a `lateinit` field in a `LateInit` class calls
/// `initProperty` first (`rule:classes/late-init-initializes-on-the-first-read`),
/// and otherwise throws the `LogicError` `rule:classes/an-unwritten-property-read-throws`
/// defines.
///
/// A throw from that read, and a stop at the entry poll, are the places this
/// function's ownership is not the callee's: no call runs, so their landing
/// block releases every argument it was transferred, where the callee would
/// have, and `$this`.
///
/// `None` only when the parameter list is longer than an ABI slot index can
/// count. Every type it declares erases — including a compiler-owned
/// interface's type variable, which reaches [`super::erase_checked_ty`] here
/// and nowhere else, since a forward is written against the interface's own
/// signature rather than against a call site that substituted it.
pub(crate) fn delegation_forward(
    delegation: &nvs_types::Delegation,
    checked_types: &TypeInterner,
    never_written: bool,
    check_revoked: bool,
) -> Option<Function> {
    let mut ids = IdGen::default();
    let entry = ids.next_block();
    let landing = ids.next_block();
    let this = ids.next_value();
    let inner = ids.next_value();
    let desc = ids.next_value();

    let plain = |kind: InstKind| Inst {
        result: None,
        ty: None,
        kind,
        on_error: None,
        raise_site: None,
    };
    let defines = |result: ValueId, ty: Ty, kind: InstKind| Inst {
        result: Some(result),
        ty: Some(ty),
        kind,
        on_error: None,
        raise_site: None,
    };

    let mut entry_block = entry;
    let mut params = vec![Ty::Object];
    let mut args = crate::ir::Args::default();
    let mut insts = vec![defines(this, Ty::Object, InstKind::Param(0))];
    // What a call by name checks each argument against, as for a written
    // method. The caller has the class layouts and resolves it.
    let mut pending = Vec::with_capacity(delegation.params.len());
    for (at, param) in delegation.params.iter().enumerate() {
        let covariant = delegation.covariant.get(at).copied().unwrap_or(false);
        // The method called tests a `covariant` parameter, and it needs the tag
        // of the value the caller passed.
        let ty = if covariant {
            Ty::Tagged
        } else {
            super::erase_checked_ty(*param, checked_types)
        };
        pending.push((!covariant).then_some(*param));
        let value = ids.next_value();
        // `at + 1`: slot zero is the receiver, exactly as an ordinary
        // instance method's is.
        insts.push(defines(
            value,
            ty,
            InstKind::Param(u32::try_from(at + 1).ok()?),
        ));
        params.push(ty);
        args.push(value);
    }
    // The block a stop before the call takes: the entry poll's, and the
    // unwritten-property read's below. No call ran, so each argument's
    // transferred reference is this frame's to pay back, and so is `$this`.
    let stopped = ids.next_block();
    let mut released: Vec<Inst> = args
        .iter()
        .zip(params.iter().skip(1))
        .filter(|(_, param)| param.is_refcounted())
        .map(|(&arg, _)| plain(InstKind::Release { operand: arg }))
        .collect();
    released.push(plain(InstKind::Release { operand: this }));
    let stopped_block = BasicBlock {
        id: stopped,
        insts: released.into(),
        term: Terminator::Propagate {
            frame: crate::ir::FrameLabel::whole(&delegation.frame),
        },
    };
    let mut guard_blocks = Vec::new();
    // The entry poll, once every parameter is bound (`rule:errors/stack-depth`).
    insts.push(Inst {
        result: None,
        ty: None,
        kind: InstKind::Safepoint,
        on_error: Some(stopped),
        raise_site: None,
    });
    // `rule:classes/an-unwritten-property-read-throws`'s guard, which splits the entry block: an unguarded
    // forward keeps the single entry block the rest of this function builds.
    if never_written {
        let is_init = ids.next_value();
        let unset = ids.next_block();
        let body = ids.next_block();
        insts.push(defines(
            is_init,
            Ty::Bool,
            InstKind::FieldIsInit {
                object: this,
                class: delegation.class.as_str().into(),
                field: delegation.field.as_str().into(),
            },
        ));
        let entry_insts = std::mem::take(&mut insts);
        let written_edge = ids.next_edge(delegation.span);
        let unset_edge = ids.next_edge(delegation.span);
        guard_blocks.push(BasicBlock {
            id: entry,
            insts: entry_insts.into(),
            term: Terminator::Branch {
                cond: is_init,
                then_block: body,
                then_edge: written_edge,
                else_block: unset,
                else_edge: unset_edge,
            },
        });
        // The erased read, as `Lowering::emit_never_written_guard`'s unset
        // branch is: the runtime calls `initProperty` where the object's class
        // implements `LateInit`, and throws the `LogicError` where it does
        // not or where the slot is still unset after the call. The value it
        // returns is owned and not used, so it is released at once, because
        // the body reads the slot again.
        let initialized = ids.next_value();
        guard_blocks.push(BasicBlock {
            id: unset,
            insts: vec![
                Inst {
                    result: Some(initialized),
                    ty: Some(Ty::Object),
                    kind: InstKind::SlotGet {
                        object: this,
                        field: delegation.field.clone(),
                        slot: 0,
                        absent: AbsentKey::Throws,
                    },
                    on_error: Some(stopped),
                    raise_site: None,
                },
                plain(InstKind::Release {
                    operand: initialized,
                }),
            ]
            .into(),
            term: Terminator::Jump(body),
        });
        entry_block = body;
    }
    insts.push(defines(
        inner,
        Ty::Object,
        InstKind::FieldGet {
            object: this,
            class: delegation.class.as_str().into(),
            field: delegation.field.as_str().into(),
        },
    ));
    // `rule:classes/revocable-objects`: a revoked delegate throws before the
    // call. The delegate is borrowed from `$this`, so the stop releases the
    // arguments and `$this` alone. A forward has no call site, so the message
    // names the class.
    if check_revoked {
        let site = ids.next_value();
        insts.push(defines(
            site,
            Ty::ClassDesc,
            InstKind::SourceConst {
                source: None,
                restricted: None,
            },
        ));
        insts.push(Inst {
            result: None,
            ty: None,
            kind: InstKind::CheckRevoked {
                object: inner,
                site,
            },
            on_error: Some(stopped),
            raise_site: None,
        });
    }
    insts.push(plain(InstKind::Retain { operand: inner }));
    insts.push(defines(
        desc,
        Ty::ClassDesc,
        InstKind::ClassDescOf { object: inner },
    ));
    let ret = super::erase_checked_ty(delegation.return_ty, checked_types);
    // A `void` member has no value to define, so the call defines none and the
    // exit is `return;` — the same split every other `void` call already makes.
    let answer = (ret != Ty::Void).then(|| ids.next_value());
    insts.push(Inst {
        result: answer,
        ty: answer.map(|_| ret),
        kind: InstKind::CallVirtual {
            lsb: desc,
            method: delegation.method.as_str().into(),
            fallback: None,
            receiver: Some(inner),
            args,
        },
        on_error: Some(landing),
        raise_site: None,
    });
    insts.push(plain(InstKind::Release { operand: this }));

    let (stmt_spans, edge_spans) = ids.into_spans();
    let mut blocks = guard_blocks;
    blocks.extend([
        BasicBlock {
            id: entry_block,
            insts: insts.into(),
            term: Terminator::Return(answer),
        },
        BasicBlock {
            id: landing,
            insts: vec![plain(InstKind::Release { operand: this })].into(),
            term: Terminator::Propagate {
                frame: crate::ir::FrameLabel::whole(&delegation.frame),
            },
        },
        stopped_block,
    ]);
    Some(Function {
        name: format!("{}::{}", delegation.class, delegation.method).into(),
        params,
        ret,
        blocks,
        entry,
        stmt_spans,
        edge_spans,
        debug_slots: None,
        debug_returns_secret: true,
        debug_catches: Vec::new(),
        own_entry_loops: Vec::new(),
        form_candidates: Vec::new(),
        form_infos: Vec::new(),
        stub: None,
        param_checks: crate::ir::ParamChecks {
            pending,
            ..crate::ir::ParamChecks::default()
        },
    })
}
