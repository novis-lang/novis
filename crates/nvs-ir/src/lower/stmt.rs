//! Statement lowering — the dispatch every statement kind goes through, plus assignment and `unset`.
//!
//! Part of [`super`]'s one `impl Lowering`, split across this directory so a
//! session editing one area does not carry the rest in context. The methods
//! are `pub(crate)`, so they reach across these modules and no further.

use super::*;

/// The branch a `??=` opens over a target that has a value
/// ([`Lowering::open_kept_value`]): the block that keeps it, the environment
/// both blocks start from, and the temporaries the storing block owns above.
struct KeptValue {
    keep: BlockId,
    env: Env,
    temporaries: usize,
}

impl<'a> Lowering<'a> {
    /// [`lower_script`]'s own walk: like [`Self::lower_stmts`], but over a
    /// file's top level, where a *declaration* is not part of the frame at
    /// all (a class's methods are lowered separately, one [`lower_method`]
    /// call each) and a `namespace X { ... }` block's body is — a namespace
    /// scopes names, not storage, so its statements share this one frame.
    /// The unbraced `namespace X;` form declares no statements of its own,
    /// so it is skipped like any other declaration; the statements that
    /// follow it are siblings and are reached by the ordinary loop.
    pub(crate) fn lower_script_stmts(
        &mut self,
        stmts: &'a [Stmt],
        cur: &mut BlockId,
        env: &mut Env,
    ) {
        for stmt in stmts {
            if self.is_terminated(*cur) {
                break;
            }
            match &stmt.kind {
                StmtKind::NamespaceDecl(NamespaceDecl {
                    body: Some(block), ..
                }) => self.lower_script_stmts(&block.stmts, cur, env),
                StmtKind::NamespaceDecl(_)
                | StmtKind::UseDecl(_)
                | StmtKind::ClassDecl(_)
                | StmtKind::InterfaceDecl(_)
                | StmtKind::EnumDecl(_)
                | StmtKind::ExtendDecl(_)
                | StmtKind::TypeAliasDecl(_)
                | StmtKind::AttributeDecl(_)
                // `rule:programs/no-runtime-autoload`'s `autoload` map is read by `nvs_hir` while the
                // `require`/autoload graph is being built, long before any of
                // this — so at file scope it is a declaration like the rest of
                // this list and emits nothing, in the entry point exactly as
                // in the bootstrap file a conformance case usually puts it.
                | StmtKind::AutoloadDecl(_)
                | StmtKind::TopLevelFunction(_)
                | StmtKind::TopLevelConst(_) => {}
                _ => self.lower_stmt(stmt, cur, env),
            }
        }
    }
    /// Lowers a statement list into `cur`, stopping early once `cur` is
    /// sealed (dead code after a `return` inside the list is simply never
    /// lowered — nothing downstream needs it modeled).
    pub(crate) fn lower_stmts(&mut self, stmts: &'a [Stmt], cur: &mut BlockId, env: &mut Env) {
        for stmt in stmts {
            if self.is_terminated(*cur) {
                break;
            }
            self.lower_stmt(stmt, cur, env);
            // Every `inout $x` argument is copied back at its own call, so the
            // list is empty again by the time the statement ends. A leftover
            // means some call site lowered an argument list without flushing
            // its own `pending_refs_mark` — an internal inconsistency rather
            // than an unsupported program. See `Self::pending_refs`.
            assert!(
                self.pending_refs.is_empty(),
                "nvs-ir: an `inout $x` argument staged inside the statement at {:?} was never \
                 copied back — every site that lowers an argument list is expected to flush \
                 its own staging mark once its call has returned; see \
                 `lower::Lowering::pending_refs`",
                stmt.span
            );
        }
    }
    pub(crate) fn lower_stmt(&mut self, stmt: &'a Stmt, cur: &mut BlockId, env: &mut Env) {
        let stmt_id = self.ids.next_stmt(stmt.span);
        self.note_catches(stmt_id);
        self.cur_stmt_span = stmt.span;
        self.emit_stmt_marker(*cur, stmt_id, env);
        match &stmt.kind {
            StmtKind::LocalDecl {
                ty: Some(decl_ty),
                name: local_name,
                value: Some(value),
            } => {
                let expected = lower_decl_type(decl_ty, self.exprs, self.checked_types);
                let (v, actual) = self.lower_expr(value, Some(expected), env, cur);
                let v = self.coerce(*cur, v, actual, expected, env);
                let lname = strip_sigil(span_text(self.src, *local_name)).to_owned();
                self.bind_local(*cur, env, lname, v, expected, value);
            }
            // `rule:types/var-inference`: `var $x = expr;` — no declared type at all, so there
            // is no `expected` to check `value` against. `lower_expr` already
            // synthesizes a type from the expression alone whenever `expected`
            // is `None` (a bare integer literal defaults to `Ty::Int`, etc.) —
            // exactly the same rule `nvs_types::locals::check_stmt`'s own
            // `None` arm applies (`check_expr(value, None, ...)` before fixing
            // the binding to whatever came back), so this just reuses that
            // path and binds the local to the type `lower_expr` returns
            // instead of a type read off the AST. The parser/checker both
            // guarantee `value` is present whenever `ty` is `None` — see
            // `StmtKind::LocalDecl`'s own doc comment — and a bare
            // array-literal initializer whose elements do not share one type
            // is already a checker error, so it never reaches this arm.
            StmtKind::LocalDecl {
                ty: None,
                name: local_name,
                value: Some(value),
            } => {
                let (v, ty) = self.lower_expr(value, None, env, cur);
                let lname = strip_sigil(span_text(self.src, *local_name)).to_owned();
                self.bind_local(*cur, env, lname, v, ty, value);
            }
            // `int $x;` — a declaration with no initializer, which `rule:types/declaration` makes a complete statement: the type is fixed here and the
            // value arrives on some later line. There is nothing to emit,
            // because `nvs_types::locals`' definite-assignment pass is what
            // guarantees no path reads the name before an assignment reaches
            // it (reading one that may not have is `E0403`) — so the whole
            // statement *is* the type, remembered for the assignment that
            // will bind it. See `Lowering::declared_tys` for why remembering
            // it is not optional.
            StmtKind::LocalDecl {
                ty: Some(decl_ty),
                name: local_name,
                value: None,
            } => {
                let declared = lower_decl_type(decl_ty, self.exprs, self.checked_types);
                let lname = strip_sigil(span_text(self.src, *local_name)).to_owned();
                self.declared_tys.insert(lname, declared);
            }
            // A bare `;`. PHP parses one wherever a statement is legal and it
            // does nothing there; so does this, and the `StmtMarker` above
            // has already given it the source position a debugger would want.
            StmtKind::Empty => {}
            StmtKind::Expr(e) => self.lower_expr_stmt(e, env, cur),
            // See `Self::release_all_locals`'s own doc comment for why a
            // bare `$name` return expression is excluded from the exit
            // sweep rather than retained: its value transfers out instead of
            // being copied. A property read has no local slot to exclude
            // from that sweep at all — the field's own storage keeps its
            // reference regardless of what this function does — so it needs
            // an explicit retain here instead, the same `is_aliasing_read`
            // judgment `Self::bind_local`/`Self::lower_call_args` already
            // apply at their own boundary.
            // `rule:iteration/one-way-only`: a generator's body has no return value, so
            // `return;` means "the sequence ends here" — the same exit
            // running off the end takes. `nvs_types` reports E0447 for a
            // `return expr;` in one, which is why this ignores `value`
            // rather than lowering it.
            StmtKind::Return(_) if self.generator.is_some() => {
                self.run_pending_finallys(cur, env);
                if !self.is_terminated(*cur) {
                    self.finish_generator(*cur, env);
                }
            }
            StmtKind::Return(value) => {
                // `return $local;` hands the binding's own reference straight
                // out rather than retaining it here and releasing it below —
                // `release_all_locals` skips the name instead. An `inout $x`
                // parameter is the one binding that cannot play: it is a
                // `Ty::Ref` cell, so `release_all_locals` was never going to
                // release it (the caller's copy-back owns that reference), and
                // exempting it would only lose the retain the read below owes,
                // handing the caller a value with no owner at all. See
                // `Ty::Ref` and `Lowering::pending_refs`.
                //
                // Nor does a local with a `finally` still to run: the body may
                // write the local, and the function returns the value from
                // before. So the value takes a reference of its own, which
                // costs one retain and one release on such a return alone.
                let finally_pending = self.try_stack.iter().any(|frame| frame.finally.is_some());
                let except = value.as_ref().filter(|_| !finally_pending).and_then(|v| {
                    if let ExprKind::Variable(span) = &v.kind {
                        let name = strip_sigil(span_text(self.src, *span)).to_owned();
                        match env.get(name.as_str()) {
                            Some(&(_, Ty::Ref)) => None,
                            _ => Some(name),
                        }
                    } else {
                        None
                    }
                });
                let ret_ty = self.ret_ty;
                let v = if let Some(value_expr) = value.as_ref() {
                    let (rv, rty) = self.lower_expr(value_expr, Some(ret_ty), env, cur);
                    if except.is_none()
                        && rty.is_refcounted()
                        && self.sole_operand_borrowed(value_expr)
                    {
                        self.emit_retain(*cur, rv);
                    }
                    Some(self.coerce(*cur, rv, rty, ret_ty, env))
                } else {
                    None
                };
                // Every enclosing `finally` runs before the frame is left —
                // see `run_pending_finallys` for why each exit lowers its own
                // copy of the body. The value is this frame's temporary while
                // they run, so one that throws releases it.
                let mark = self.temporaries_mark();
                if let Some(v) = v
                    && finally_pending
                    && ret_ty.is_refcounted()
                {
                    self.own_temporary(v);
                }
                self.run_pending_finallys(cur, env);
                self.forget_temporaries_since(mark);
                if !self.is_terminated(*cur) {
                    self.release_all_locals(*cur, env, except.as_deref());
                    self.seal(*cur, Terminator::Return(v));
                }
            }
            StmtKind::Block(b) => self.lower_stmts(&b.stmts, cur, env),
            StmtKind::If { arms, else_ } => {
                self.lower_if(arms, else_.as_deref(), cur, env);
            }
            StmtKind::While { cond, body } => self.lower_while(cond, body, cur, env),
            StmtKind::DoWhile { body, cond } => self.lower_do_while(body, cond, cur, env),
            StmtKind::For {
                init,
                cond,
                step,
                body,
            } => self.lower_for(init, cond, step, body, cur, env),
            StmtKind::Foreach {
                subject,
                key,
                value,
                value_inout,
                body,
            } => self.lower_foreach(subject, key.as_ref(), value, *value_inout, body, cur, env),
            StmtKind::Switch { subject, cases } => self.lower_switch(subject, cases, cur, env),
            // `rule:classes/unset-is-refused-on-a-property` leaves exactly one `unset` target standing — an
            // array element — and `nvs_types::expr::check_unset_target`
            // already rejected a declared property, so anything else reaching
            // here is a shape this slice does not lower.
            StmtKind::Unset(targets) => {
                for target in targets {
                    self.lower_unset(target, env, cur);
                }
            }
            StmtKind::Break(level) => self.lower_break(level, cur, env),
            StmtKind::Continue(level) => self.lower_continue(level, cur, env),
            StmtKind::Echo(operands) => self.lower_echo(operands, cur, env),
            StmtKind::Try {
                body,
                catches,
                finally,
            } => self.lower_try(body, catches, finally.as_ref(), cur, env),
            StmtKind::InlineHtml(span) => self.lower_inline_html(*span, cur, env),
            StmtKind::Destructure { target, value } => {
                self.lower_destructure(target, value, cur, env);
            }
            // `rule:types/grammar`.3's destructuring lowers one arm above, and
            // what is left is the roster: every `StmtKind` a body can hold is
            // spelled out here, and each remaining shape is one the front end
            // already refuses where it is written. The arm names the code that
            // does the refusing rather than claiming a lowering gap, so the
            // guarantee is checked against a conformance case expecting it
            // (`crates/nvs-ir/tests/refusals.rs`).
            //
            // `var $x;` — `var` reads its type off the initializer and has
            // nothing else to read one off, so the parser requires the `=`
            // where it would be (`rule:types/var-inference`). The `LocalDecl`
            // shapes that carry a type, a value or both lower above.
            StmtKind::LocalDecl {
                ty: None,
                value: None,
                ..
            } => guarded_by!(
                code::E_EXPECTED_TOKEN,
                "`var` with no initializer has no type to lower — the parser requires the `=`"
            ),
            // `global`, `goto` and a function-scope `static` are each reported
            // at the statement the parser built, so none reaches a compilation
            // that lowers (`rule:statements/no-function-static-and-no-global`
            // for the two storage shapes).
            StmtKind::Global(_) => guarded_by!(
                code::E_GLOBAL_UNSUPPORTED,
                "`global` reaches outside its own frame, which nothing that lowers does"
            ),
            StmtKind::StaticLocal { .. } => guarded_by!(
                code::E_STATIC_LOCAL_UNSUPPORTED,
                "a function-scope `static` is not a storage class this compiler has"
            ),
            StmtKind::Goto(_) => guarded_by!(
                code::E_GOTO_UNSUPPORTED,
                "`goto` names an edge no structured control-flow graph carries"
            ),
            // A free function or constant is refused at every scope by
            // `nvs_hir::members` (`rule:classes/no-free-functions-or-constants`).
            StmtKind::TopLevelFunction(_) => guarded_by!(
                code::E_TOPLEVEL_FUNCTION_UNSUPPORTED,
                "every function is a method, so a free one never reaches a body"
            ),
            StmtKind::TopLevelConst(_) => guarded_by!(
                code::E_TOPLEVEL_CONST_UNSUPPORTED,
                "every constant belongs to a class, so a free one never reaches a body"
            ),
            // The declarations. At file scope `lower_script_stmts` above skips
            // them; anywhere else `nvs_types::locals`' walk, which is reached
            // only from inside a body, reports this code. The decision is
            // `rule:classes/a-type-is-declared-at-file-scope`, since PHP's
            // "declared when the statement runs" has no reading a static
            // table built before any code runs can give it.
            StmtKind::ClassDecl(_)
            | StmtKind::InterfaceDecl(_)
            | StmtKind::EnumDecl(_)
            | StmtKind::ExtendDecl(_)
            | StmtKind::NamespaceDecl(_)
            | StmtKind::UseDecl(_)
            | StmtKind::AutoloadDecl(_)
            | StmtKind::TypeAliasDecl(_)
            | StmtKind::AttributeDecl(_) => guarded_by!(
                code::E_NESTED_TYPE_DECLARATION_UNSUPPORTED,
                "a declaration inside a body is refused there — only file scope carries one"
            ),
            // The last two are engine invariants rather than refusals, so
            // neither has a code to name. `Error` is error recovery's
            // placeholder, and a compilation that reported a parse error never
            // reaches lowering. The wildcard reaches no variant at all: it is
            // there because `StmtKind` is `#[non_exhaustive]`, which makes Rust
            // ask for one however many arms a cross-crate match spells out.
            StmtKind::Error => unreachable!(
                "a parse error was reported before lowering, so its recovery placeholder \
                 never reaches this dispatch"
            ),
            _ => unreachable!(
                "every `StmtKind` has an arm above; this one is `#[non_exhaustive]`'s, and \
                 nothing the parser builds occupies it"
            ),
        }
    }
    /// An expression used as its own statement — either `$x = expr;` (routed
    /// to [`Self::lower_reassignment`]) or a call/`new` invoked purely for
    /// its side effect with no assignment at all, e.g. `doSomething();`, the
    /// ordinary way to invoke a `void`-returning method. The latter shares no
    /// machinery with [`Self::bind_local`]'s declare/reassign policy — there
    /// is no local slot for the produced value to occupy, and nothing else in
    /// the function will ever bind or return it — so it is lowered for
    /// whatever it does and its result, if any, is released immediately when
    /// [`Ty::is_refcounted`] (a `void`-returning call has nothing to
    /// release). The receiver of a discarded instance call is not released
    /// here: [`Ty::Object`] isn't refcounted yet at all (see the crate docs'
    /// known gaps), independent of whether the call itself is a statement or
    /// bound to something.
    ///
    /// Every arm below is a shape with accounting of its own; anything else
    /// is evaluated for its effects and discarded by the last arm, so this
    /// dispatch refuses nothing — an expression with no lowering is named by
    /// [`Self::lower_expr`]'s own dispatch instead, which points at the
    /// expression rather than at the statement wrapping it.
    pub(crate) fn lower_expr_stmt(&mut self, e: &Expr, env: &mut Env, cur: &mut BlockId) {
        match &e.kind {
            ExprKind::Assign {
                op: AssignOp::Assign,
                by_ref: false,
                ..
            } => self.lower_reassignment(e, env, cur),
            ExprKind::Assign {
                op,
                by_ref: false,
                sides,
            } if op.binary_op().is_some() => {
                let (target, value) = (&sides.target, &sides.value);
                let binop = op.binary_op().expect("guarded by the arm's own condition");
                self.lower_compound_assignment(e, binop, op.defaults(), target, value, env, cur);
            }
            ExprKind::MethodCall { .. } | ExprKind::StaticCall { .. } | ExprKind::New { .. } => {
                let (v, ty) = self.lower_expr(e, None, env, cur);
                if ty.is_refcounted() {
                    self.emit_release(*cur, v);
                }
            }
            // PHP 8 makes `throw` an expression, and Novis keeps that grammar in
            // both positions: this arm is the statement one, where the sealed
            // block *is* the end of the statement, and `lower_expr`'s own
            // `Throw` arm is `$n ?? throw …`, which adds the unreachable
            // continuation block an expression's caller still writes into.
            ExprKind::Throw(inner) => self.lower_throw(inner, env, cur),
            // `exit;` / `exit(…);` — the whole construct is the one helper
            // call `Self::lower_exit` emits. The `never`-typed value it hands
            // back is a dead `ConstInt`, and `Ty::Int` is not refcounted, so
            // there is nothing to discard here.
            ExprKind::Exit(arg) => {
                self.lower_exit(arg.as_deref(), env, cur);
            }
            // `rule:iteration/generators`'s suspension point. Only the statement position
            // is lowered, for `throw`'s reason above: `yield` produces
            // nothing a surrounding expression could consume
            // (`rule:iteration/one-way-only` gives a generator no `send()`), so there
            // is no other position worth
            // having.
            ExprKind::Yield {
                key: None,
                value: Some(v),
            } => self.lower_yield(v, env, cur),
            // `rule:statements/require-is-the-only-inclusion-construct`'s statement form: a call to the required file's own
            // script frame. The graph is walked at compile time
            // (`nvs_hir::resolve_program`), so the target's *declarations*
            // are already in this same `crate::ir::Program` and nothing here
            // resolves a name — what the site still owes is the required
            // file's own top-level statements, which run here, in source
            // order, exactly where the `require` is written.
            //
            // The frame is the file's, not this one's: declarations cross a
            // `require` and variables do not (`rule:statements/a-required-file-shares-declarations-not-locals`), which
            // is what `nvs_types::locals` already checks each file's body
            // under. It is called every time the statement is reached, PHP's
            // own answer for `require` as opposed to `require_once` — the
            // walk loads each file once, but that is a *compile*-time fact.
            //
            // A path with no target is a literal in a source with no folder,
            // and the site throws there (`Self::lower_unloaded_require`). A
            // path that is not statically known, a literal naming nothing
            // loadable, and one closing a cycle are each a diagnostic and never
            // reach lowering. The value form —
            // `$c = require 'config.nvs';` — is this same call with its result
            // kept, one file over in `Self::lower_expr`.
            ExprKind::Require { path } => {
                if let Some(target) = self.exprs.require_target(path.span).cloned() {
                    // The frame returns whatever the file's own `return`
                    // handed back, or `rule:statements/a-require-expression-is-mixed`'s
                    // `1` where it never returned at
                    // all, and the statement form reads neither — but the
                    // value is still this frame's to release, exactly as a
                    // discarded anonymous object's is.
                    let (v, ty) = self.emit_fallible(
                        *cur,
                        Ty::Tagged,
                        InstKind::Call {
                            target,
                            receiver: None,
                            args: crate::ir::Args::new(),
                        },
                        env,
                    );
                    if ty.is_refcounted() {
                        self.emit_release(*cur, v);
                    }
                } else {
                    self.lower_unloaded_require(path, env, cur);
                }
            }
            // `rule:types/anonymous-object`'s parenthesized reading, and every other one.
            // `nvs_syntax`'s `parse_statement_inner` commits a
            // statement-initial `{` to a *block*, so a discarded shape
            // literal has to be written `({ a: 1 });` — which arrives here
            // wrapped. Parentheses say nothing about what a statement means,
            // so this unwraps and dispatches again rather than duplicating
            // any arm above.
            // `rule:types/arithmetic`'s `± 1`, over the target's own numeric type. Both
            // spellings are the same statement — see `Self::lower_incdec_stmt`
            // for why the prefix/postfix distinction has nothing to say here.
            ExprKind::PreIncDec { op, expr: target }
            | ExprKind::PostIncDec { op, expr: target } => {
                self.lower_incdec_stmt(e, *op, target, env, cur);
            }
            ExprKind::Paren(inner) => self.lower_expr_stmt(inner, env, cur),
            // A value built and immediately discarded. `new` above is the
            // same shape and the same one line of accounting: the literal is
            // a fresh producer, so this frame owns the only reference to it
            // and releases it here. Worth lowering at all only because
            // `rule:types/anonymous-object` names it — the statement is a no-op with
            // an allocation in it,
            // and the checker has already reported anything wrong inside.
            ExprKind::AnonObject(_) => {
                let (v, ty) = self.lower_expr(e, None, env, cur);
                if ty.is_refcounted() {
                    self.emit_release(*cur, v);
                }
            }
            // `print "…";` — the same write `echo` emits, with the `1` PHP
            // answers left unread. See `Self::lower_print`.
            ExprKind::Print(operand) => {
                self.lower_print(operand, env, cur);
            }
            // `isset($a);` on its own line answers a [`Ty::Bool`] nobody
            // reads, which is why it is here rather than left to the panic:
            // its operands are still *evaluated*, so a subscript key writing
            // a local (`isset($a[$i++]);`) writes it exactly where PHP does.
            // Nothing to release — see `Self::lower_isset_operand`, which
            // already accounts for every operand it reads.
            ExprKind::Isset(operands) => {
                self.lower_isset(operands, env, cur);
            }
            // `empty($x);` — the same discarded `Ty::Bool`, and here for the
            // same reason: `Self::lower_not` still evaluates the operand, so
            // `empty($a[$i++]);` writes `$i` exactly where PHP writes it, and
            // it already releases a fresh operand itself.
            ExprKind::Empty(operand) => {
                self.lower_not(operand, env, cur);
            }
            // Every other expression, evaluated for what it does with its
            // value discarded — `$a[$i++];`, `$obj->prop;`, `$x;`, `1 + 2;`,
            // a discarded `match`. Each one runs for its effects, which is
            // the same rule the `isset`, `empty` and
            // `AnonObject` arms above already spell out one shape at a
            // time; those stay because each carries an accounting note of its
            // own, not because this could not cover them.
            //
            // Refusing an effect-free one instead — the "expression result
            // unused" a stricter language reports — is not taken, and the
            // reason is that "has no effect" is not a property this slice can
            // decide: a property read runs the hook `rule:classes/property-hooks` gives it, a
            // subscript key runs whatever the key expression does, and a call
            // is buried inside half of these. So every expression statement
            // is evaluated, and the residue that genuinely does nothing costs
            // one dead instruction the backend drops.
            //
            // The release is `Self::sole_operand_borrowed`'s judgment, not a blanket
            // one: `$x;` hands back the local's own value and releasing that
            // would be a release of a reference this frame never took, while
            // `$m->rows()["0"];` is a fresh producer whose only reference is
            // the one being discarded here. A shape with no lowering at all
            // is still refused one level down, by `lower_expr`'s own
            // dispatch, which names the expression rather than the statement
            // wrapping it.
            _ => {
                let (v, ty) = self.lower_expr(e, None, env, cur);
                if ty.is_refcounted() && !self.sole_operand_borrowed(e) {
                    self.emit_release(*cur, v);
                }
            }
        }
    }
    /// `$x ⊕= e;` — rewritten into the `$x = $x ⊕ e;` it means and handed
    /// straight to [`Self::lower_reassignment`], so every target that crate
    /// can already assign to (a local, a compile-time-known property, an
    /// array element) gains its compound form at once, with that function's
    /// retain-before-release ordering unchanged. [`AssignOp::binary_op`] is
    /// the one home of the operator pairing; `nvs_types::expr`'s
    /// `check_compound_assign` types the same rewrite, so the synthesized
    /// [`ExprKind::Binary`] node carries the *assignment's* own span — the
    /// span the checker recorded any [`ExprInfo`] under (`??=` records an
    /// [`ExprInfo::Coalesce`] there) — while both operands keep their real
    /// ones.
    ///
    /// The rewrite lowers the target expression twice, once as the read and
    /// once as the write, which is why [`is_reevaluable_target`] gates it:
    /// for a local, `$this`, or a property/element path over those, a second
    /// evaluation is the same load and observes the same value, but
    /// `f()->count += 1` would call `f()` twice where PHP calls it once.
    ///
    /// **`.=` appends in place on a `string` local, a plain `string` property,
    /// a `string` static property and a `string` element.** The rewrite would
    /// be correct for each, but its `InstKind::Concat` can only build a fresh
    /// buffer and copy the whole accumulation into it, so `$out .= $piece` in
    /// a loop is quadratic in the number of appends. A local takes
    /// [`Self::lower_string_append`], and a `??.=` takes it too: a local whose
    /// representation is a plain string can never be `null`. A property, a
    /// static property and an element take [`Self::lower_slot_append`], which
    /// says which of them keep the rewrite. See [`InstKind::StrAppend`] and
    /// [`Helper::ArrayStrAppendThrough`].
    ///
    /// **Open gap:** the rewrite reads its target before `e` runs. The
    /// in-place append and `rule:expressions/an-operand-keeps-its-value-while-later-operands-run`
    /// read it after. So a guarded, hooked or observed `string` property
    /// appends to the old string where `e` assigns that same property, and a
    /// plain one appends to the new string.
    ///
    /// # Panics
    ///
    /// Panics naming the target when it is not one [`is_reevaluable_target`]
    /// accepts.
    #[expect(
        clippy::too_many_arguments,
        reason = "the assignment's own parts plus the lowering context; a struct would buy its \
                  one call site nothing"
    )]
    pub(crate) fn lower_compound_assignment(
        &mut self,
        e: &Expr,
        op: BinaryOp,
        defaults: bool,
        target: &Expr,
        value: &Expr,
        env: &mut Env,
        cur: &mut BlockId,
    ) {
        if op == BinaryOp::Concat
            && let ExprKind::Variable(name_span) = &target.kind
        {
            let name = strip_sigil(span_text(self.src, *name_span)).to_owned();
            // A `Ty::Ref` binding (`inout $x`) names the caller's slot rather than
            // an SSA value, so it is not a holder this can re-point; it falls
            // through to the rewrite, which stores through the address.
            // The append reads the binding before `value` runs, so a value that
            // writes the local takes the rewrite below, which holds the read.
            if let Some(&(current, Ty::Str)) = env.get(name.as_str())
                && !self.writes_local(value, &name)
            {
                self.lower_string_append(name, current, value, env, cur);
                return;
            }
        }
        if op == BinaryOp::Concat && !defaults && self.lower_slot_append(target, value, env, cur) {
            return;
        }
        self.lower_read_modify_write(e.span, target, op, defaults, Some(value), false, env, cur);
    }
    /// `$o->p .= e;` and `Class::$p .= e;` where the slot is a plain `string`
    /// slot: one [`InstKind::StrAppend`] between the slot's load and its
    /// store, so an unshared buffer grows in place. Answers `false`, having
    /// lowered nothing, for every other target, which keeps the rewrite.
    ///
    /// A plain property slot has the erased type [`Ty::Str`], no hook, no
    /// `PropertyGuard`, no observer of either kind, a value at every read
    /// (`nvs_types::ExprTypeTable::read_may_find_unset`), and a
    /// class known while compiling (`rule:classes/property-observer-pipeline`), so its
    /// write is the bare `FieldSet` [`Self::lower_store`] emits. A static
    /// `string` property is a `StaticGet` and a `StaticSet` and nothing else.
    ///
    /// The receiver is lowered first and the suffix second, left to right. A
    /// receiver the suffix can free is retained across it, as
    /// [`Self::lower_store`]'s property arm holds one. The slot is read after
    /// the suffix and its value retained for the append, which consumes one
    /// reference. The store reads the old value again and releases it after,
    /// as every store does. This decides nothing: the ownership pass lends the
    /// slot to the append ([`InstKind::consumes`]) and removes the retain, the
    /// second read and the release, so an unshared string grows in place.
    /// With in-place changes off, the append always copies.
    ///
    /// A suffix read from a property, a static property or an element is
    /// retained across the append and released after it. That storage may be
    /// the target itself, as in `$this->out .= $this->out`, and the retain
    /// makes its count two, so the append copies. A local suffix needs no
    /// retain: a local that shares the target already counts as a holder.
    ///
    /// **What it spends:** nothing per request, and two calls fewer per append.
    fn lower_slot_append(
        &mut self,
        target: &Expr,
        value: &Expr,
        env: &mut Env,
        cur: &mut BlockId,
    ) -> bool {
        let target = target.unparenthesized();
        match &target.kind {
            ExprKind::PropertyAccess {
                object,
                nullsafe: false,
                ..
            } => {
                let Some(ExprInfo::Property {
                    class,
                    name,
                    ty,
                    observer: None,
                    change: None,
                    guard: None,
                    ..
                }) = self.member_record(target.span)
                else {
                    return false;
                };
                let class = class.shared();
                let name = name.clone();
                if erase_checked_ty(*ty, self.checked_types) != Ty::Str
                    || self.exprs.read_may_find_unset(&class, &name)
                {
                    return false;
                }
                let mark = self.temporaries_mark();
                let (object_v, receiver_ty) = self.lower_expr(&object.expr(), None, env, cur);
                let (object_v, receiver_ty) = self.untag_receiver(object_v, receiver_ty, *cur);
                let owner = self.borrowed_operand(
                    OperandSite::StoreReceiver,
                    &object.expr(),
                    (object_v, receiver_ty),
                    Later::exprs(&[value]).then_code(self.suffix_runs_code(value, env)),
                    *cur,
                );
                if receiver_ty.is_refcounted() && owner != OperandOwner::Slot {
                    self.own_temporary(object_v);
                }
                // `rule:classes/revocable-objects`: checked once the receiver is
                // held, before the suffix is computed, as a plain write is.
                self.emit_revoked_check(*cur, object_v, receiver_ty, &class, env);
                let suffix = self.slot_append_parts(value, env, cur);
                let (old, _) = self.emit(
                    *cur,
                    Ty::Str,
                    InstKind::FieldGet {
                        object: object_v,
                        class: class.clone(),
                        field: name.clone(),
                    },
                );
                self.emit_retain(*cur, old);
                let (appended, _) = self.emit(
                    *cur,
                    Ty::Str,
                    InstKind::StrAppend {
                        target: old,
                        suffix,
                    },
                );
                let (held, _) = self.emit(
                    *cur,
                    Ty::Str,
                    InstKind::FieldGet {
                        object: object_v,
                        class: class.clone(),
                        field: name.clone(),
                    },
                );
                self.emit_field_set(*cur, object_v, class, name, appended);
                self.emit_release(*cur, held);
                self.release_temporaries_since(mark, *cur);
                true
            }
            ExprKind::StaticPropertyAccess { .. } => {
                let (class, name, slot_ty) = self.static_property_of(target);
                if slot_ty != Ty::Str {
                    return false;
                }
                let mark = self.temporaries_mark();
                let suffix = self.slot_append_parts(value, env, cur);
                let (old, _) = self.emit(
                    *cur,
                    Ty::Str,
                    InstKind::StaticGet {
                        class: class.clone(),
                        name: name.clone(),
                    },
                );
                self.emit_retain(*cur, old);
                let (appended, _) = self.emit(
                    *cur,
                    Ty::Str,
                    InstKind::StrAppend {
                        target: old,
                        suffix,
                    },
                );
                let (held, _) = self.emit(
                    *cur,
                    Ty::Str,
                    InstKind::StaticGet {
                        class: class.clone(),
                        name: name.clone(),
                    },
                );
                self.emit_static_set(*cur, class, name, appended);
                self.emit_release(*cur, held);
                self.release_temporaries_since(mark, *cur);
                true
            }
            ExprKind::Index {
                base,
                index: Some(index),
            } => self.lower_element_append(target, base, index, value, env, cur),
            _ => false,
        }
    }
    /// `$a[$i]["html"] .= e;` where the element type is `string`: one
    /// [`Helper::ArrayStrAppendThrough`] call at any depth, whose result
    /// [`Self::write_back_array`] stores back. Answers `false`, having lowered
    /// nothing, where the target keeps the rewrite.
    ///
    /// The root is a local, a static property, or a property with no
    /// `PropertyGuard` and no observer of either kind. A guard is given the new
    /// element, an observer the whole new array, and a change observer needs the
    /// old element compared with the new one, so each needs the new value as a
    /// value of its own, and the rewrite builds it. An inner append has no row to
    /// append to and keeps the rewrite, which throws as a read does.
    ///
    /// The receiver, every key and the suffix are lowered once, left to
    /// right, as [`Self::lower_store`]'s `Index` arm lowers them, and the root
    /// is read last. The call borrows the keys and the suffix.
    fn lower_element_append(
        &mut self,
        target: &Expr,
        base: &Expr,
        index: &Expr,
        value: &Expr,
        env: &mut Env,
        cur: &mut BlockId,
    ) -> bool {
        let Some(ExprInfo::Index { elem_ty, .. }) = self.exprs.lookup(target.span) else {
            return false;
        };
        if erase_checked_ty(*elem_ty, self.checked_types) != Ty::Str {
            return false;
        }
        let mut key_exprs: Vec<&Expr> = vec![index];
        let mut root = base.unparenthesized();
        while let ExprKind::Index { base: inner, index } = &root.kind {
            let Some(key) = index.as_deref() else {
                return false;
            };
            key_exprs.push(key);
            root = inner.unparenthesized();
        }
        key_exprs.reverse();
        let plain_root = match &root.kind {
            ExprKind::Variable(_) | ExprKind::StaticPropertyAccess { .. } => true,
            ExprKind::PropertyAccess {
                nullsafe: false, ..
            } => matches!(
                self.member_record(root.span),
                Some(ExprInfo::Property {
                    observer: None,
                    change: None,
                    guard: None,
                    ..
                })
            ),
            _ => false,
        };
        if !plain_root {
            return false;
        }
        let temporaries = self.temporaries_mark();
        let addresses = self.staged_mark();
        let mut later = key_exprs.clone();
        later.push(value);
        let converts = self.suffix_runs_code(value, env);
        // The keys are read after the root too, whose read may initialize it.
        let runs_code = converts || self.finds_unset(root);
        self.stage_target_address(root, Later::exprs(&later).then_code(runs_code), env, cur);
        self.hold_store_receiver(
            OperandSite::StoreBase,
            root,
            Later::exprs(&later).then_code(converts),
            env,
            cur,
        );
        let mut keys = Vec::with_capacity(key_exprs.len());
        for (i, key) in key_exprs.iter().enumerate() {
            let (key_v, key_ty, key_aliasing) = self.lower_array_key(key, env, cur);
            let key_aliasing = self.hold_store_key(
                key,
                (key_v, key_ty, key_aliasing),
                Later::exprs(&later[i + 1..]).then_code(runs_code),
                *cur,
            );
            keys.push((key_v, key_ty, key_aliasing));
        }
        let suffix = self.append_suffix(value, env, cur);
        let (root_v, _) = self.lower_expr(root, None, env, cur);
        let last = keys.pop();
        let inner: Vec<_> = keys.into_iter().map(Some).collect();
        // A plain slot's array takes a reference of its own for the call, and
        // the ownership pass lends it the slot's instead.
        let retained = self.lendable_root(root);
        if retained {
            self.emit_retain(*cur, root_v);
        }
        let written = self.emit_write_through(
            Helper::ArrayStrAppendThrough,
            (root_v, retained),
            &inner,
            last,
            Some(suffix),
            env,
            cur,
        );
        // An append to a `string` element releases no value that runs code.
        let root_ref = if retained {
            RootRef::Retained
        } else {
            RootRef::Taken
        };
        self.write_back_array(root, written, root_ref, None, env, cur);
        self.unstage_to(addresses);
        self.release_temporaries_since(temporaries, *cur);
        true
    }
    /// The suffix of an append into a property, a static property or an
    /// element, converted to a `string` and owned by this frame unless it is
    /// a local's value. See [`Self::lower_slot_append`] for why a read of any
    /// other storage is retained.
    fn append_suffix(&mut self, value: &Expr, env: &mut Env, cur: &mut BlockId) -> ValueId {
        let (suffix, aliasing) = self.concat_operand(value, env, cur);
        let local = matches!(value.unparenthesized().kind, ExprKind::Variable(_));
        if aliasing && !local {
            self.emit_retain(*cur, suffix);
        }
        if !aliasing || !local {
            self.own_temporary(suffix);
        }
        suffix
    }
    /// The suffix of an append into a plain property or static property, as
    /// the parts [`InstKind::StrAppend`] writes. An element append takes one
    /// `string` suffix, through [`Self::append_suffix`] alone.
    fn slot_append_parts(
        &mut self,
        value: &Expr,
        env: &mut Env,
        cur: &mut BlockId,
    ) -> Vec<ConcatPart> {
        match self.append_parts(value, env, cur) {
            Some(parts) => parts,
            None => vec![ConcatPart::str(self.append_suffix(value, env, cur))],
        }
    }
    /// An interpolation or a `.` chain lowered to the parts an append writes
    /// into its target, or `None`, having lowered nothing, for any other
    /// suffix.
    ///
    /// Each fresh part is staged on [`Self::owned_temporaries`], and the
    /// caller releases it after the append. A borrowed part is not retained:
    /// the runtime compares each part with the target and copies when one is
    /// the target. A suffix that comes to one borrowed string is retained and
    /// staged, as [`Self::append_suffix`] does, because one string part takes
    /// `nvs_str_append`, which makes no such compare.
    ///
    /// **What it spends:** nothing per request. The join's string is never
    /// made, and an `int` or `uint` is written as digits with no string.
    fn append_parts(
        &mut self,
        value: &Expr,
        env: &mut Env,
        cur: &mut BlockId,
    ) -> Option<Vec<ConcatPart>> {
        let value = value.unparenthesized();
        let (pieces, _) = match &value.kind {
            ExprKind::Interpolated(parts) => {
                self.interpolated_pieces(parts, value.span, true, env, cur)
            }
            ExprKind::Binary {
                op: BinaryOp::Concat,
                ..
            } => {
                let mut operands = Vec::new();
                Self::flatten_concat(value, &mut operands);
                self.concat_pieces(&operands, true, env, cur)
            }
            _ => return None,
        };
        if let [(only, true)] = pieces[..]
            && only.kind == PartKind::Str
        {
            self.emit_retain(*cur, only.value);
            self.own_temporary(only.value);
        }
        Some(pieces.into_iter().map(|(part, _)| part).collect())
    }
    /// `$x++;` / `--$x;` — `rule:types/arithmetic`'s `± 1` over the target's own numeric
    /// type, through the same read-modify-write `$x += 1;` takes.
    ///
    /// **Prefix and postfix are the same statement.** The two differ only in
    /// which of the read-modify-write's two values the surrounding
    /// *expression* sees, and an expression statement sees neither — so this
    /// does not distinguish them, and `tests/conformance/lang/`'s
    /// `an-increment-answers-the-same-in-either-position` is what holds them
    /// together. Used *as a value* (`$y = $x++;`) the two do differ, and
    /// [`Self::lower_expr`]'s own arms pick between them — see
    /// [`Self::lower_incdec`], which both positions share.
    pub(crate) fn lower_incdec_stmt(
        &mut self,
        e: &Expr,
        op: IncDecOp,
        target: &Expr,
        env: &mut Env,
        cur: &mut BlockId,
    ) {
        self.lower_incdec(e, op, target, env, cur);
    }
    /// `$x++` / `--$x` in either position: `rule:types/arithmetic`'s `± 1` over the
    /// target's own numeric type, answering `(old, old_ty, new, new_ty)`.
    ///
    /// The whole read-modify-write is [`Self::lower_read_modify_write`], the
    /// one `$x += 1;` already takes, so the target's address is computed once
    /// however the increment was written; all this adds is `rule:types/arithmetic`'s
    /// choice of operator. Which of the two values a caller keeps is the only
    /// difference between the prefix and postfix spellings, and between an
    /// expression statement (neither) and a value position (one).
    pub(crate) fn lower_incdec(
        &mut self,
        e: &Expr,
        op: IncDecOp,
        target: &Expr,
        env: &mut Env,
        cur: &mut BlockId,
    ) -> (ValueId, Ty, ValueId, Ty) {
        let op = match op {
            IncDecOp::Inc => BinaryOp::Add,
            IncDecOp::Dec => BinaryOp::Sub,
        };
        self.lower_read_modify_write(e.span, target, op, false, None, false, env, cur)
    }
    /// `$t ⊕= e;` and `$t++;` alike: read the target, combine, write it back,
    /// answering `(old, new)` for a position that wants one of them.
    ///
    /// The combine is still the `$t = $t ⊕ e` rewrite — this crate has one
    /// binary-operator lowering and it takes an [`Expr`] — but the target's
    /// **address** is computed before the rewrite is built rather than by it:
    /// every sub-expression that cannot be re-read is lowered once and staged
    /// ([`Self::stage_target_address`]), so `Box::make()->count += 1` calls
    /// `make()` once where the rewrite writes its receiver down twice. The
    /// read itself is staged the same way, which is also how an increment
    /// learns the representation to emit its `1` at.
    ///
    /// # Panics
    ///
    /// The assertion below has **no shape that reaches it**, and the proof is
    /// three gates deep rather than one, which is why it is asserted rather
    /// than assumed. `nvs_syntax`'s `Parser::require_write_target` admits
    /// exactly a variable, a subscript, a property and a static property as a
    /// write target (`E0105` for anything else, an increment included), and
    /// `nvs_types::expr::assign::check_write_target` then refuses the nullsafe
    /// property (`E0479`) and the element write whose root is not a place
    /// (`E0700`). Of what survives, a variable and a `Class::$prop` are
    /// re-readable on their own, and the two composite shapes each carry
    /// exactly one level that is not — the property's receiver, the
    /// subscript's base and key — which [`Self::stage_target_address`] has
    /// just staged. A target that trips it therefore reports a gate that
    /// admitted a shape it does not model, not a lowering gap.
    ///
    /// `extra_owner` is [`Self::lower_store`]'s, passed straight through: the
    /// `new` half is the value that landed in the target, so a value position
    /// consuming it needs a reference of its own.
    ///
    /// `defaults` is `??+=`, `??-=` and `??.=`
    /// (`rule:expressions/defaulting-assignment`): the read is guarded as
    /// under `??=`, and the operator's left operand is `$t ?? d` rather than
    /// `$t`, with `d` a constant staged at the target's representation. That
    /// `??` is lowered by [`Self::lower_coalesce`] from the entry
    /// `nvs_types` recorded under [`AssignOp::defaulted_read_span`].
    #[expect(
        clippy::too_many_arguments,
        reason = "the rewrite's own inputs plus the two `lower_store` needs; a struct would buy \
                  its three call sites nothing"
    )]
    pub(crate) fn lower_read_modify_write(
        &mut self,
        span: Span,
        target: &Expr,
        op: BinaryOp,
        defaults: bool,
        rhs: Option<&Expr>,
        extra_owner: bool,
        env: &mut Env,
        cur: &mut BlockId,
    ) -> (ValueId, Ty, ValueId, Ty) {
        let temporaries = self.temporaries_mark();
        let addresses = self.staged_mark();
        // The target's own order: the root's receiver, every key left to right,
        // then the right-hand side. Each part a later one can replace is held,
        // so the target is read from and written to the same slot. What the
        // root's own read runs is later code too, and for the receiver of an
        // element so is the guard the store calls.
        let mut later: Vec<&Expr> = Vec::new();
        let mut root = target.unparenthesized();
        while let ExprKind::Index { base, index } = &root.kind {
            later.extend(index.as_deref());
            root = base.unparenthesized();
        }
        later.reverse();
        let keys = later.len();
        later.extend(rhs);
        let runs_code = self.root_read_runs_code(root)
            || (op == BinaryOp::Concat && rhs.is_some_and(|rhs| self.suffix_runs_code(rhs, env)));
        let guarded = keys > 0 && self.element_is_guarded(root);
        let all = Later::exprs(&later).then_code(runs_code || guarded);
        self.stage_target_address(root, all, env, cur);
        self.hold_store_receiver(OperandSite::StoreBase, target, all, env, cur);
        for i in 0..keys {
            let after = Later::exprs(&later[i + 1..]).then_code(runs_code);
            self.stage_key(later[i], after, env, cur);
        }
        assert!(
            self.reevaluable_target(target),
            "nvs-ir stages a compound assignment's target address before rewriting it to \
             `$x = $x op e`, which leaves every target the two phases in front of this admit \
             re-evaluable — a local and a `Class::$prop` on their own, a property or an element \
             path because the one level of it that is not was just staged. {:?} arrived anyway, \
             so `nvs_syntax`'s `Parser::require_write_target` or \
             `nvs_types::expr::assign::check_write_target` admitted a shape it does not model; \
             see this function's own doc comment for the whole proof",
            target.kind
        );
        let reads = self.staged_mark();
        // `??=` and the three defaulting operators read their target the way
        // `??` reads its left operand, so an absent key at any level gives
        // `null`. Only the read is guarded: the write below lowers the same
        // levels as the plain `=` does, which builds a row that is not there.
        let outer = std::mem::replace(
            &mut self.reading_guarded_target,
            op == BinaryOp::Coalesce || defaults,
        );
        // An element target's root property reports no `onPropertyGet`: the
        // store below reports the whole array once (`Self::silenced_gets`).
        let silenced = self.silence_root_get(target);
        let (old, old_ty) = self.lower_expr(target, None, env, cur);
        self.reading_guarded_target = outer;
        // A read through a `get` hook or past an observer is a fresh producer,
        // and the staged entry below is a borrow, so this frame owns the value
        // and releases it with the other temporaries. A value position takes
        // its own reference to a kept one (`Self::close_kept_value`). Judged
        // while the root is still silenced, as it was read.
        let kept_old = op == BinaryOp::Coalesce && !defaults;
        if old_ty.is_refcounted() && !self.sole_operand_borrowed(target) {
            self.own_temporary(old);
        }
        self.silenced_gets.truncate(silenced);
        self.stage(target.span, old, old_ty);
        let kept = kept_old
            .then(|| self.open_kept_value(old, old_ty, target.span, env, cur))
            .flatten();
        // An increment's `1` has no source span to build an `ExprKind::Int`
        // from, so it is emitted here — at the representation the read just
        // reported, since `rule:types/arithmetic` gives `int ⊕ int` and `uint ⊕ uint`
        // their own rows and refuses the mixed pair — and staged like the rest
        // of the address. `one` exists only to outlive the borrow below.
        let one;
        let rhs = match rhs {
            Some(rhs) => rhs,
            None => {
                let span = self.synthetic_span();
                let v = self.emit_const_one(*cur, old_ty);
                self.stage(span, v, old_ty);
                one = Expr {
                    kind: ExprKind::Int(span),
                    span,
                };
                &one
            }
        };
        let (lhs, hint) = if defaults {
            self.defaulted_read(target, op, rhs.span, *cur)
        } else {
            (target.clone(), old_ty)
        };
        let combined = Expr {
            kind: ExprKind::binary(op, lhs, rhs.clone()),
            span,
        };
        let (new, new_ty) = self.lower_expr(&combined, Some(hint), env, cur);
        // The read and the `1` are dropped before the write: the store lowers
        // the target's own sub-expressions again — which is where a plain `=`
        // lowers its own — and those are the entries that have to still be
        // standing when it does.
        self.unstage_to(reads);
        let (new, new_ty) =
            self.lower_store(target, &Stored::Value(new, new_ty), extra_owner, env, cur);
        let (new, new_ty) = match kept {
            Some(kept) => {
                self.close_kept_value(kept, old, old_ty, new, new_ty, extra_owner, env, cur)
            }
            None => (new, new_ty),
        };
        self.unstage_to(addresses);
        self.release_temporaries_since(temporaries, *cur);
        (old, old_ty, new, new_ty)
    }
    /// Opens the test that makes `$t ??= e` store only when `$t` is `null`
    /// or absent (`rule:classes/property-observer-pipeline`). A target that
    /// has a value keeps it, so no guard, `set` hook or observer runs, and `e`
    /// is not evaluated.
    ///
    /// This leaves `cur` on the block that stores, and
    /// [`Self::close_kept_value`] joins it with the block that keeps. A target
    /// whose representation cannot be `null` opens nothing and always stores.
    /// The cost is one `null` test, which the rewritten `$t ?? e` already made.
    fn open_kept_value(
        &mut self,
        old: ValueId,
        old_ty: Ty,
        span: Span,
        env: &Env,
        cur: &mut BlockId,
    ) -> Option<KeptValue> {
        let is_null = match old_ty {
            Ty::Tagged => {
                self.emit(*cur, Ty::Bool, InstKind::IsNull { operand: old })
                    .0
            }
            Ty::ClassDesc => {
                let word = self.class_desc_word(old, old_ty, *cur);
                let (zero, _) = self.emit(*cur, Ty::Int, InstKind::ConstInt(0));
                self.emit(
                    *cur,
                    Ty::Bool,
                    InstKind::BinOp {
                        op: BinOp::Eq,
                        lhs: word,
                        rhs: zero,
                    },
                )
                .0
            }
            _ => return None,
        };
        let store = self.new_block();
        let keep = self.new_block();
        let store_edge = self.ids.next_edge(span);
        let keep_edge = self.ids.next_edge(span);
        self.seal(
            *cur,
            Terminator::Branch {
                cond: is_null,
                then_block: store,
                then_edge: store_edge,
                else_block: keep,
                else_edge: keep_edge,
            },
        );
        *cur = store;
        Some(KeptValue {
            keep,
            env: self.fork_env(env),
            temporaries: self.temporaries_mark(),
        })
    }
    /// Joins the two blocks [`Self::open_kept_value`] opened, giving the
    /// assignment's value: the stored one, or the kept one at the same
    /// representation.
    ///
    /// Every temporary the store made is released on its own block, since the
    /// keeping block never made it. The kept value is a borrow of the target,
    /// as every staged read is, so a value position gets its own reference.
    #[expect(
        clippy::too_many_arguments,
        reason = "the open branch, both values with their representations, and the lowering \
                  context; a struct would buy its one call site nothing"
    )]
    fn close_kept_value(
        &mut self,
        kept: KeptValue,
        old: ValueId,
        old_ty: Ty,
        new: ValueId,
        new_ty: Ty,
        extra_owner: bool,
        env: &mut Env,
        cur: &mut BlockId,
    ) -> (ValueId, Ty) {
        self.release_temporaries_since(kept.temporaries, *cur);
        let stored = *cur;
        let merge = self.new_block();
        self.seal(stored, Terminator::Jump(merge));
        let mut keep_env = self.fork_env(&kept.env);
        let keep_v = if old_ty == Ty::Tagged && new_ty != Ty::Tagged {
            self.emit(kept.keep, new_ty, InstKind::Untag { operand: old })
                .0
        } else {
            self.coerce(kept.keep, old, old_ty, new_ty, &mut keep_env)
        };
        if extra_owner && new_ty.is_refcounted() {
            self.emit_retain(kept.keep, keep_v);
        }
        self.seal(kept.keep, Terminator::Jump(merge));
        self.merge_into(
            merge,
            vec![(kept.keep, keep_env), (stored, std::mem::take(env))],
            &Env::default(),
            env,
        );
        let (value, _) = self.emit(
            merge,
            new_ty,
            InstKind::Phi {
                incoming: vec![(kept.keep, keep_v), (stored, new)],
            },
        );
        *cur = merge;
        (value, new_ty)
    }
    /// The `$t ?? d` a defaulting assignment applies its operator to, and the
    /// representation of `d`, which is the operator's left operand whenever
    /// `$t` is `null` or absent.
    ///
    /// `d` is the zero of the representation `nvs_types` recorded for `$t`
    /// without `null`. A tagged one is a `mixed` or a union target, and
    /// takes the `int` `0`, or the `string` `""` under `.`, which is what the
    /// checker joined that union with. The zero is emitted here and staged
    /// under [`Self::synthetic_span`], as an increment's `1` is.
    fn defaulted_read(
        &mut self,
        target: &Expr,
        op: BinaryOp,
        value: Span,
        cur: BlockId,
    ) -> (Expr, Ty) {
        let read_span = AssignOp::defaulted_read_span(target.span, value);
        let non_null = match self.exprs.lookup(read_span) {
            Some(ExprInfo::Coalesce { non_null, .. }) => {
                erase_checked_ty(*non_null, self.checked_types)
            }
            _ => panic!(
                "nvs-ir: a defaulting assignment at {read_span:?} has no recorded `??` — \
                 `nvs_types::expr::assign::defaulted_read` records one under \
                 `AssignOp::defaulted_read_span` for every one it checks"
            ),
        };
        let (ty, kind) = match non_null {
            Ty::Int => (Ty::Int, InstKind::ConstInt(0)),
            Ty::Uint => (Ty::Uint, InstKind::ConstUint(0)),
            Ty::Float => (Ty::Float, InstKind::ConstFloat(0.0)),
            Ty::Decimal => (
                Ty::Decimal,
                InstKind::ConstDecimal {
                    negative: false,
                    mantissa: 0,
                    scale: 0,
                },
            ),
            Ty::Str => (Ty::Str, InstKind::ConstStr(String::new())),
            _ if op == BinaryOp::Concat => (Ty::Str, InstKind::ConstStr(String::new())),
            _ => (Ty::Int, InstKind::ConstInt(0)),
        };
        let (zero, _) = self.emit(cur, ty, kind);
        let zero_span = self.synthetic_span();
        self.stage(zero_span, zero, ty);
        let read = Expr {
            kind: ExprKind::binary(
                BinaryOp::Coalesce,
                target.clone(),
                Expr {
                    kind: ExprKind::Int(zero_span),
                    span: zero_span,
                },
            ),
            span: read_span,
        };
        (read, ty)
    }
    /// The `1` an increment adds or subtracts, at the target's own
    /// representation.
    ///
    /// `rule:types/arithmetic` gives each numeric type its own arithmetic row and
    /// refuses a mixed-signedness pair outright, so the literal is emitted as
    /// the operand it will be paired with rather than as a default `int`.
    ///
    /// Anything else takes `int`, which is what a written `$x += 1` puts on
    /// the right — so a target `nvs_types` could not pin down (a `mixed`, a
    /// `?int`) is refused in the same place, and with the same message, that
    /// spelling is already refused in. Every target it *can* pin down and that
    /// is not numeric is E0474 and never reaches here.
    fn emit_const_one(&mut self, cur: BlockId, ty: Ty) -> ValueId {
        let (ty, kind) = match ty {
            Ty::Uint => (Ty::Uint, InstKind::ConstUint(1)),
            Ty::Float => (Ty::Float, InstKind::ConstFloat(1.0)),
            Ty::Decimal => (
                Ty::Decimal,
                InstKind::ConstDecimal {
                    negative: false,
                    mantissa: 1,
                    scale: 0,
                },
            ),
            _ => (Ty::Int, InstKind::ConstInt(1)),
        };
        self.emit(cur, ty, kind).0
    }
    /// Lowers, once, every sub-expression of `target` the `$t = $t ⊕ e`
    /// rewrite would otherwise evaluate twice, and stages the results — see
    /// [`Self::staged_targets`].
    ///
    /// Only what [`Self::reevaluable_target`] refuses, and a key an expression
    /// in `later` can change ([`Self::stage_key`]), is staged, so every other
    /// target emits exactly the instructions it would with no staging at all.
    /// A refcounted value no slot owns goes on [`Self::owned_temporaries`], and
    /// so does a borrow `later` can free, once retained: this frame owes its
    /// release, on the throwing edge as much as the normal one.
    ///
    /// `later` is what runs after `target`'s own address and before the store.
    fn stage_target_address(
        &mut self,
        target: &Expr,
        later: Later<'_>,
        env: &mut Env,
        cur: &mut BlockId,
    ) {
        match &target.kind {
            ExprKind::PropertyAccess { object, .. } => {
                let object = object.expr();
                self.stage_address_of(&object, later, env, cur);
                // A receiver that a `get` hook, an observed read or an erased
                // read gives is this frame's own, so it is read once and
                // staged. A later level would otherwise read it again, and
                // nothing would release either one.
                if !self.sole_operand_borrowed(&object) {
                    self.stage_value_of(OperandSite::StoreBase, &object, later, env, cur);
                }
            }
            ExprKind::Index { base, index } => {
                let after: Vec<&Expr> = index.as_deref().into_iter().chain(later.iter()).collect();
                let after = Later::exprs(&after).then_code(later.runs_code());
                self.stage_address_of(base, after, env, cur);
                if let Some(index) = index {
                    self.stage_key(index, later, env, cur);
                }
            }
            _ => {}
        }
    }
    /// One receiver or base: staged when it cannot be re-read, walked into
    /// when it can — so a `$this->a->b` path stages nothing at all.
    ///
    /// A property or an element level is **always** walked into rather than
    /// staged, whether or not it is re-readable on its own. What has to be
    /// evaluated once is the receiver underneath it; the level itself names a
    /// *slot*, and staging its value would hide that slot from
    /// [`Self::write_back_array`], which re-points the holder by lowering the
    /// receiver again. Staging the read instead of the receiver would make
    /// `$b->self()->rows["k"] .= "x"` call `self()` twice — once for the read
    /// and once for the write-back — where PHP calls it once.
    fn stage_address_of(&mut self, e: &Expr, later: Later<'_>, env: &mut Env, cur: &mut BlockId) {
        let e = e.unparenthesized();
        if self.staged(e.span).is_some() {
            return;
        }
        match &e.kind {
            ExprKind::PropertyAccess {
                nullsafe: false, ..
            }
            | ExprKind::Index { .. } => {
                self.stage_target_address(e, later, env, cur);
            }
            _ if self.reevaluable_target(e) => self.stage_target_address(e, later, env, cur),
            _ => self.stage_value_of(OperandSite::StoreBase, e, later, env, cur),
        }
    }
    /// Whether reading `root`, the slot a store's path begins at, runs program
    /// code: a `get` hook, an observer, or `initProperty`.
    fn root_read_runs_code(&self, root: &Expr) -> bool {
        self.finds_unset(root)
            || self
                .exprs
                .lookup(root.span)
                .is_some_and(|record| self.owned_property_read(record, root.span))
    }
    /// One key of a target. It is staged when a second lowering could give
    /// another value: it is no plain read, its read runs a `get` hook or an
    /// observer, or an expression in `later` can replace what it reads
    /// ([`Self::reread_can_differ`]).
    fn stage_key(&mut self, key: &Expr, later: Later<'_>, env: &mut Env, cur: &mut BlockId) {
        if matches!(key.kind, ExprKind::Int(_) | ExprKind::Str(_))
            || self.staged(key.span).is_some()
            || (self.pure_key(key)
                && self.sole_operand_borrowed(key)
                && !self.reread_can_differ(key, later))
        {
            return;
        }
        self.stage_value_of(OperandSite::StoreKey, key, later, env, cur);
    }
    /// Lowers `e` once and stages its value. A borrow that `later` can free is
    /// retained first, and this frame then owns it as it owns a fresh value.
    fn stage_value_of(
        &mut self,
        site: OperandSite,
        e: &Expr,
        later: Later<'_>,
        env: &mut Env,
        cur: &mut BlockId,
    ) {
        let (v, ty) = self.lower_expr(e, None, env, cur);
        let owner = self.borrowed_operand(site, e, (v, ty), later, *cur);
        if ty.is_refcounted() && owner != OperandOwner::Slot {
            self.own_temporary(v);
        }
        self.stage(e.span, v, ty);
    }

    /// `$s .= e;` where `$s` is a plain `Ty::Str` local — one
    /// [`InstKind::StrAppend`] that appends into `$s`'s own buffer whenever
    /// nothing else holds it, rather than the rewrite's `Concat` copying the
    /// whole accumulation into a fresh one.
    ///
    /// **No retain and no release of either operand**, which is
    /// [`Self::write_back_array`]'s bookkeeping exactly: the instruction
    /// consumes the local's one reference and yields the one that replaces it
    /// in the same `Env` slot, so `env.insert` is the entire write-back.
    /// [`InstKind::StrAppend`]'s own doc comment owns that protocol.
    ///
    /// An interpolation or a `.` chain is appended as its parts
    /// ([`Self::append_parts`]), so no joined string is made. Any other
    /// suffix goes through [`Self::concat_operand`], so a scalar is
    /// converted to a `string` first and staged on
    /// [`Self::owned_temporaries`] when no durable slot owns it — the same
    /// treatment, and the same throwing-edge safety, [`Self::lower_concat`]
    /// gives its two operands.
    fn lower_string_append(
        &mut self,
        name: String,
        target: ValueId,
        value: &Expr,
        env: &mut Env,
        cur: &mut BlockId,
    ) {
        let mark = self.temporaries_mark();
        let suffix = match self.append_parts(value, env, cur) {
            Some(parts) => parts,
            None => {
                let (suffix, aliasing) = self.concat_operand(value, env, cur);
                if !aliasing {
                    self.own_temporary(suffix);
                }
                vec![ConcatPart::str(suffix)]
            }
        };
        let (appended, _) = self.emit(*cur, Ty::Str, InstKind::StrAppend { target, suffix });
        self.release_temporaries_since(mark, *cur);
        self.write_through_element(*cur, env, &name, appended, Ty::Str);
        env.bind(&name, (appended, Ty::Str));
    }
    /// `$x = expr;` or `$obj->prop = expr;` as a bare expression statement —
    /// SSA renaming needs no join logic here, only a fresh binding in `env`
    /// (a local target) or a [`InstKind::FieldSet`] (a property target).
    ///
    /// `$s = $s . e …` reaches [`Self::lower_store`] as every store does. The
    /// ownership pass moves `$s`'s reference into the concatenation, so it
    /// writes into `$s`'s buffer (`crate::ownership`).
    ///
    /// The one shape that does not is `$page = $page + $b` on a sink carrier,
    /// which [`Self::lower_carrier_self_append`] grows in place.
    pub(crate) fn lower_reassignment(&mut self, e: &Expr, env: &mut Env, cur: &mut BlockId) {
        let ExprKind::Assign {
            op: AssignOp::Assign,
            sides,
            by_ref: false,
        } = &e.kind
        else {
            unreachable!("Self::lower_expr_stmt only routes a plain `AssignOp::Assign` here");
        };
        let (target, value) = (&sides.target, &sides.value);
        if let ExprKind::Variable(name_span) = &target.kind {
            let name = strip_sigil(span_text(self.src, *name_span)).to_owned();
            // The shape below reads the binding before the value runs and
            // hands its reference on, so a value that writes the local takes
            // the general store instead, which reads the binding after the
            // value.
            if let Some(&(current, Ty::Object)) = env.get(name.as_str())
                && let ExprKind::Binary {
                    op: BinaryOp::Add,
                    operands,
                } = &value.kind
                && matches!(&operands.lhs.kind, ExprKind::Variable(span)
                    if strip_sigil(span_text(self.src, *span)) == name)
                && !self.writes_local(&operands.rhs, &name)
                && let Some(ExprInfo::CarrierComposition { append, .. }) =
                    self.exprs.lookup(value.span)
            {
                let pair = (&operands.lhs, &operands.rhs);
                self.lower_carrier_self_append(name, current, append, pair, env, cur);
                return;
            }
        }
        self.lower_store(target, &Stored::Expr(value), false, env, cur);
    }
    /// `$page = $page + $b;` where `$page` is a plain local holding a sink
    /// carrier — `rule:core-classes/html-auto-escape`'s `Markup + Markup` or
    /// `Text + Text` through the carrier's `append` symbol, which writes into
    /// `$page`'s own object whenever `$page` is its one owner.
    ///
    /// The call borrows both operands, as every `CoreCall` does, and answers a
    /// reference of its own: the same object grown in place, or a new one. The
    /// binding's old reference is released after the call and the binding is
    /// re-pointed at the answer, so an in-place answer ends at one owner again.
    /// A throw leaves by the call's error edge before the release, with the
    /// binding still owning what it owned.
    ///
    /// Statement position only: this re-points the holder and has no value to
    /// hand back. A loop of these is linear in the bytes appended, where the copy
    /// [`Self::lower_carrier_concat`] makes is quadratic.
    fn lower_carrier_self_append(
        &mut self,
        name: String,
        current: ValueId,
        append: &'static str,
        (lhs, rhs): (&Expr, &Expr),
        env: &mut Env,
        cur: &mut BlockId,
    ) {
        // `current` stays the binding's value while `rhs` runs, because
        // `Self::lower_reassignment` takes this path only when `rhs` does not
        // write the local.
        let (rv, _) = self.lower_expr(rhs, Some(Ty::Object), env, cur);
        let operands = [
            (self.sole_operand_borrowed(lhs), current),
            (self.sole_operand_borrowed(rhs), rv),
        ];
        let (answer, _) = self.lower_carrier_concat(append, operands, env, cur);
        self.emit_release(*cur, current);
        self.write_through_element(*cur, env, &name, answer, Ty::Object);
        env.bind(&name, (answer, Ty::Object));
    }
    /// The same assignment in **value** position — `int $b = ($a = 2);`, and
    /// the right-associative chain `$a = $b = 0;` where the inner one is the
    /// outer one's right-hand side.
    ///
    /// The answer is the value **written**, at the target's own declared
    /// representation rather than at whatever the right-hand side produced:
    /// `nvs_types::expr::assign::check_assign` types the whole expression as
    /// the target's declared type, so a `float $f = ($n = 1);` over an `int`
    /// `$n` sees the `int` the binding took, and every representation
    /// question below has one answer. [`Self::lower_store`] is what already
    /// knows that value, per target kind, which is why it hands it back.
    ///
    /// A compound spelling (`$e += 4`, `$s .= "x"`) answers PHP's own choice,
    /// the value *after* the operation, and takes
    /// [`Self::lower_read_modify_write`] — the identical rewrite the statement
    /// form takes, so the target's address is still computed exactly once.
    /// The one thing it does not reuse is
    /// [`Self::lower_compound_assignment`]'s `.=`-on-a-`string`-local fast
    /// path: [`Self::lower_string_append`] re-points the holder in place and
    /// has no value to hand back, and a `.=` in value position is rare enough
    /// that the general rewrite — which is correct for it — is the right trade
    /// against a second append lowering.
    ///
    /// **Unlike an increment, this owes a retain.** `rule:types/arithmetic` leaves an
    /// increment only non-refcounted targets, but an assignment's target is
    /// any declared type at all, and the value that landed is owned by the
    /// binding, the field, the slot or the array entry it landed in. This
    /// expression is a *fresh producer* to everything above it —
    /// [`is_aliasing_read`] does not list [`ExprKind::Assign`], so no consumer
    /// will retain it — so it hands back a second owner, which is
    /// `lower_store`'s `extra_owner` and not a retain emitted here; that
    /// function's doc comment owns why the difference matters.
    ///
    /// No [`Self::flush_ref_writebacks`] call, and none is owed: an `inout $n`
    /// argument staged inside the right-hand side is copied back at its own
    /// call, before this assignment's value is even in hand.
    ///
    /// # Panics
    ///
    /// Panics for `$a = &$b`, which no position lowers — the statement form
    /// reaches [`Self::lower_expr_stmt`]'s own unsupported-shape panic by the
    /// same route.
    pub(crate) fn lower_assign_expr(
        &mut self,
        e: &Expr,
        op: AssignOp,
        target: &Expr,
        value: &Expr,
        env: &mut Env,
        cur: &mut BlockId,
    ) -> (ValueId, Ty) {
        match op.binary_op() {
            Some(binop) => {
                let (_, _, new, new_ty) = self.lower_read_modify_write(
                    e.span,
                    target,
                    binop,
                    op.defaults(),
                    Some(value),
                    true,
                    env,
                    cur,
                );
                (new, new_ty)
            }
            None => self.lower_store(target, &Stored::Expr(value), true, env, cur),
        }
    }

    /// Tests `value`, about to be written to `object`'s property `name`,
    /// which `class` declares, against the type the receiver's run-time class
    /// gives the property, and throws a `LogicError` when it does not fit
    /// (`rule:classes/a-covariant-type-is-checked-where-a-value-enters`). The
    /// checker records which writes need it. `value` is `(value, its type,
    /// whether this frame owns it)`, and an owned one is released if the test
    /// throws.
    ///
    /// Costs one helper call per such write, which reads the slot codegen
    /// gives it and makes one tag or class test. The narrower type is in the
    /// receiver's class descriptor, so the test does not depend on which
    /// subclass narrows the property.
    pub(crate) fn emit_covariant_property_check(
        &mut self,
        object: ValueId,
        (class, name): (&str, &str),
        (value, ty, owned): (ValueId, Ty, bool),
        env: &mut Env,
        cur: &mut BlockId,
    ) {
        let mark = self.temporaries_mark();
        if owned && ty.is_refcounted() {
            self.own_temporary(value);
        }
        let tagged = self.coerce(*cur, value, ty, Ty::Tagged, env);
        let (slot, _) = self.emit(
            *cur,
            Ty::Int,
            InstKind::FieldSlot {
                class: class.into(),
                field: name.into(),
            },
        );
        self.emit_fallible(
            *cur,
            Ty::Tagged,
            InstKind::HelperCall {
                helper: Helper::CovariantPropertyChecked,
                args: crate::ir::Args::from([object, slot, tagged]),
            },
            env,
        );
        self.forget_temporaries_since(mark);
    }
    /// The write half of [`Self::lower_reassignment`]: everything about
    /// *where* the value lands, with what lands there left to [`Stored`].
    ///
    /// Split out because a read-modify-write has no right-hand-side
    /// expression to hand this — its value is already in a register by the
    /// time the store runs ([`Self::lower_read_modify_write`]). The target's
    /// own sub-expressions are lowered *here*, at their own point in the
    /// evaluation order, so a plain `=` emits exactly the instructions that
    /// order calls for and nothing more; for the
    /// read-modify-write path they are staged
    /// ([`Self::staged_targets`]) and this second lowering costs nothing and
    /// runs nothing twice.
    ///
    /// Hands back **the value that landed**, at the target's own declared
    /// representation rather than at whatever the right-hand side produced —
    /// which is what an assignment in *value* position answers
    /// ([`Self::lower_assign_expr`]). A statement-position caller ignores it.
    ///
    /// `extra_owner` asks for that value to arrive owning one reference of
    /// the caller's own, and is a parameter rather than a retain the caller
    /// emits afterwards because one arm has no "afterwards" to emit it in: an
    /// `rule:classes/property-hooks` `set` hook is a **call**, the argument convention
    /// transfers the reference to it, and what the hook then does with the
    /// value is the hook's business — so a retain emitted after that call can
    /// be reading a value the hook already released. Every other arm leaves
    /// the target itself owning the value and would be safe either way; they
    /// take the same parameter so the rule is one rule.
    pub(crate) fn lower_store(
        &mut self,
        target: &Expr,
        stored: &Stored<'_>,
        extra_owner: bool,
        env: &mut Env,
        cur: &mut BlockId,
    ) -> (ValueId, Ty) {
        match &target.kind {
            ExprKind::Variable(name_span) => {
                let lname = strip_sigil(span_text(self.src, *name_span)).to_owned();
                // An `inout $x` parameter names the caller's staged slot, not an SSA
                // binding: the write is a store through the address, so SSA
                // renaming has nothing to do and `env` is left alone. The
                // retain/load-old/release/store sequence is `Self::bind_local`'s
                // own policy against a slot instead of an `Env` entry — see
                // `Ty::Ref` and `InstKind::RefStore`.
                if let Some(&(slot, Ty::Ref)) = env.get(lname.as_str()) {
                    let pointee = self.pointee_of(&lname);
                    let (v, vty, aliasing) = self.lower_stored(stored, Some(pointee), env, cur);
                    // Into the slot's representation first, so the retain
                    // below lands on the value that is stored: a scalar
                    // variable written into a `mixed` slot arrives as its own
                    // `Int`/`Float`/`Bool`, and a refcount on that is the
                    // internal error `nvs-codegen` reserves for exactly this.
                    let v = self.coerce(*cur, v, vty, pointee, env);
                    if pointee.is_refcounted() && aliasing {
                        self.emit_retain(*cur, v);
                    }
                    if pointee.is_refcounted() && extra_owner {
                        self.emit_retain(*cur, v);
                    }
                    // Store, then release, for the property arm's reason.
                    let old_v = pointee
                        .is_refcounted()
                        .then(|| self.emit(*cur, pointee, InstKind::RefLoad { slot }).0);
                    self.emit_ref_store(*cur, slot, v);
                    if let Some(old_v) = old_v {
                        self.emit_release(*cur, old_v);
                    }
                    (v, pointee)
                } else {
                    // A local declared without an initializer has no `Env`
                    // entry until this assignment makes one, and its declared
                    // type is still what the value has to arrive as — see
                    // `Lowering::declared_tys`, which is why the fallback is
                    // an `or_else` and not the other order.
                    let expected = env
                        .get(lname.as_str())
                        .map(|&(_, t)| t)
                        .or_else(|| self.declared_tys.get(&lname).copied());
                    let (v, ty, aliasing) = self.lower_stored(stored, expected, env, cur);
                    // `rule:types/var-inference` fixes a local's type at its declaration, so an
                    // existing binding's representation wins over whatever the
                    // right-hand side produced -- otherwise a `?int` local
                    // reassigned an `int` would silently change shape, and the
                    // next phi over it would merge two representations.
                    let (v, ty) = match expected {
                        Some(want) => (self.coerce(*cur, v, ty, want, env), want),
                        None => (v, ty),
                    };
                    if ty.is_refcounted() && extra_owner {
                        self.emit_retain(*cur, v);
                    }
                    self.bind_local_value(*cur, env, lname, v, ty, aliasing);
                    (v, ty)
                }
            }
            // `$obj->prop = expr;` — the receiver's declaring class comes
            // from `self.exprs`, exactly like `ExprKind::PropertyAccess`'s
            // own read-side lowering in `Self::lower_expr`: `check_assign`'s
            // general (non-plain-local) arm in `nvs_types::expr` routes the
            // target through the ordinary `check_property_access`, which
            // records the same `ExprInfo::Property` entry a read would, keyed
            // by the `PropertyAccess` expression's own span — i.e. `target.span`
            // here. Refcounting mirrors `Self::bind_local`'s local-slot policy,
            // adapted to a field with no `Env` entry to consult before the
            // overwrite: retain the new value first (if it's an aliasing read,
            // same `is_aliasing_read` judgment), read the field's previous
            // value back with a `FieldGet`, store, and only then release the
            // old value. Retain before release, same order `bind_local` uses,
            // so a self-assignment (`$obj->prop = $obj->prop;`) never observes
            // a transient zero refcount; store before release, so a `finally`
            // the release runs in a dying generator reads the new value and
            // never the freed one.
            ExprKind::PropertyAccess {
                object,
                nullsafe,
                property,
            } => {
                // A *nullsafe* target never arrives here, and never will:
                // `?->` yields `null` where the receiver is `null` and `null`
                // is not a place, so `nvs_types::expr::assign`'s
                // `check_write_target` refuses `$a?->b = v` as `E0479` where
                // it is written — PHP's own "can't use nullsafe operator in
                // write context". The alternative was never a lowering rule
                // but an assignment that silently does nothing on one path,
                // which is why this asserts the checker's answer rather than
                // naming a shape still to be lowered.
                assert!(
                    !*nullsafe,
                    "nvs-ir: a nullsafe property assignment target (`?->`) at {:?} reached \
                     lowering, so it wasn't checked with the same rules — \
                     `nvs_types::expr::assign`'s `check_write_target` refuses that as `E0479`",
                    target.span
                );
                // A `set` hook (`rule:classes/property-hooks`) makes the write a call, exactly
                // the way a `get` hook makes the read one — same receiver
                // slot, same ownership convention, and the assigned value as
                // the accessor's one ordinary argument. A property with only
                // a `get` hook still writes its own slot: Novis's hooked
                // properties are always backed, so there is a slot to write
                // (`nvs_types::signatures::PropertyHooks` owns that
                // decision).
                //
                // An `rule:types/erased-member-access` shape target is neither: it has no
                // declaring class to name and no hook to call, so it takes
                // the name-keyed write its own read mirrors and leaves before
                // the class machinery below. That arm is also the erased
                // receiver's — a plain `object` and a `mixed` both record the
                // same variant — so that rule's write half, incoming-value check
                // included, is here rather than in the `panic!` below, which
                // has no reachable target at all.
                // `guarded` is a read's question and is never set on a write
                // target — a name the concrete class does not carry is a
                // throw on this side whatever the read side was written
                // under, which is `nvs_runtime::nvs_object_slot_set`'s own
                // "never creates a field" half.
                if let Some(ExprInfo::ShapeProperty {
                    name,
                    slot,
                    ty,
                    erased,
                    ..
                }) = self.exprs.lookup(target.span)
                {
                    let field = super::expr::ShapeField {
                        name: name.clone(),
                        slot: *slot,
                        ty: *ty,
                        erased: *erased,
                        span: target.span,
                    };
                    return self.lower_shape_property_assign(
                        &object.expr(),
                        &field,
                        stored,
                        extra_owner,
                        env,
                        cur,
                    );
                }
                // `rule:types/property-key-access`'s `$obj->$key = v`, whose name arrives as a
                // value: that rule makes it `rule:types/erased-member-access`'s checked erased
                // store with
                // the name taken from the key, so it leaves before the class
                // machinery below for the shape target's reason and one more —
                // there is no name here to ask about a hook with.
                if let Some(ExprInfo::KeyedProperty { ty, .. }) = self.exprs.lookup(target.span) {
                    let ty = *ty;
                    return self.lower_keyed_property_assign(
                        &object.expr(),
                        property,
                        ty,
                        stored,
                        extra_owner,
                        env,
                        cur,
                    );
                }
                // `rule:types/a-member-every-class-of-a-union-declares`: one
                // branch per class, each the write that class alone makes.
                if let Some(ExprInfo::UnionMember { arms }) = self.member_record(target.span) {
                    return self.lower_union_member(
                        &object.expr(),
                        false,
                        arms,
                        false,
                        target,
                        env,
                        cur,
                        |this, env, cur| this.lower_store(target, stored, extra_owner, env, cur),
                    );
                }
                let (class, name, ty, set, observer, change, guard) =
                    match self.member_record(target.span) {
                        Some(ExprInfo::Property {
                            class,
                            name,
                            ty,
                            observer,
                            change,
                            guard,
                            ..
                        }) => (
                            class,
                            name,
                            *ty,
                            None,
                            observer.clone(),
                            change.clone(),
                            guard.clone(),
                        ),
                        Some(ExprInfo::HookedProperty {
                            class,
                            name,
                            ty,
                            set,
                            observer,
                            change,
                            guard,
                            ..
                        }) => (
                            class,
                            name,
                            *ty,
                            set.as_deref().map(std::sync::Arc::from),
                            observer.clone(),
                            change.clone(),
                            guard.clone(),
                        ),
                        _ => panic!(
                            "nvs-ir: a property assignment target at {:?} has no entry in the \
                          typed-expression table, so it was not checked with the same table — \
                          `nvs_types::expr::members::check_property_member` records one for every \
                          access it returns from and refuses the rest, and its own doc comment \
                          carries that proof",
                            target.span
                        ),
                    };
                let field_ty = erase_checked_ty(ty, self.checked_types);
                let class_label = class.shared();
                let field_name = name.clone();
                let observed_name = name.clone();
                if let Some(label) = set {
                    let (object_v, receiver_ty) = self.lower_expr(&object.expr(), None, env, cur);
                    // A narrowed `?T` receiver arrives tagged — see
                    // `Lowering::untag_receiver`, which the read side reaches
                    // through `open_nullsafe`.
                    let (object_v, receiver_ty) = self.untag_receiver(object_v, receiver_ty, *cur);
                    // The hook takes over the receiver's reference. A fresh
                    // receiver has one, and a borrowed one takes it here. It
                    // belongs to this frame until the hook is called, and a
                    // throw before that releases it.
                    let receiver_mark = self.temporaries_mark();
                    if receiver_ty.is_refcounted() {
                        if self.sole_operand_borrowed(&object.expr()) {
                            self.emit_retain(*cur, object_v);
                        }
                        self.own_temporary(object_v);
                    }
                    // `rule:classes/revocable-objects`: checked once the
                    // receiver is held, before the value is computed.
                    self.emit_revoked_check(*cur, object_v, receiver_ty, &class_label, env);
                    let (v, vty, aliasing) = self.lower_stored(stored, Some(field_ty), env, cur);
                    // Coerce first, retain second: the retain has to land on
                    // the value that is stored, and a scalar variable written
                    // into a `mixed` field arrives as its own `Int`/`Float`/
                    // `Bool` until this widens it.
                    let v = self.coerce(*cur, v, vty, field_ty, env);
                    let aliasing =
                        self.hold_guarded_value(guard.is_some(), v, field_ty, aliasing, *cur);
                    if self.exprs.is_covariant_write(target.span) {
                        self.emit_covariant_property_check(
                            object_v,
                            (&class_label, &field_name),
                            (v, field_ty, !aliasing),
                            env,
                            cur,
                        );
                    }
                    // `rule:classes/late-init-initializes-on-the-first-read`'s
                    // plain write stores into the backing slot and calls no
                    // guard, no hook and no observer. Only a `lateinit`
                    // property takes the split, and everything up to the
                    // join below is the ordinary write.
                    let plain = self
                        .exprs
                        .is_lateinit_property(&class_label, &field_name)
                        .then(|| {
                            let (was_init, _) = self.emit(
                                *cur,
                                Ty::Bool,
                                InstKind::FieldIsInit {
                                    object: object_v,
                                    class: class_label.clone(),
                                    field: field_name.clone(),
                                },
                            );
                            let split = self.open_plain_split(was_init, target.span, env, cur);
                            (split, class_label.clone(), field_name.clone())
                        });
                    // `PropertyGuard` runs before the `set` hook, with the
                    // caller's value.
                    if let Some(calls) = guard {
                        self.emit_guard_call(
                            *cur,
                            object_v,
                            receiver_ty,
                            &observed_name,
                            Some((v, field_ty, !aliasing)),
                            None,
                            calls.set.as_deref(),
                            env,
                        );
                    }
                    self.forget_temporaries_since(receiver_mark);
                    // The second reference, which a value position takes. It is
                    // taken before the call, because the hook takes over the
                    // first one, and is this frame's until the write is done:
                    // a throw out of the hook or the observer releases it.
                    if field_ty.is_refcounted() && extra_owner {
                        self.emit_retain(*cur, v);
                        self.own_temporary(v);
                    }
                    let hook_mark = self.temporaries_mark();
                    // The hook takes over the receiver's reference, and it may
                    // be the last one, so a step after the hook needs its own.
                    let after_hook = observer.is_some() || change.is_some();
                    if after_hook && receiver_ty.is_refcounted() {
                        self.emit_retain(*cur, object_v);
                        self.own_temporary(object_v);
                    }
                    // `onPropertyChanged` compares what the hook stored with the
                    // value before it. The hook replaces that value, so this
                    // frame holds it until the comparison.
                    let before_mark = self.temporaries_mark();
                    let before = change.as_ref().map(|_| {
                        let before = self.emit_slot_state(
                            object_v,
                            &class_label,
                            &field_name,
                            field_ty,
                            *cur,
                        );
                        if field_ty.is_refcounted() {
                            self.emit_retain(*cur, before.0);
                            self.own_temporary(before.0);
                        }
                        before
                    });
                    if field_ty.is_refcounted() && aliasing {
                        self.emit_retain(*cur, v);
                    }
                    self.emit_fallible(
                        *cur,
                        Ty::Void,
                        InstKind::Call {
                            target: label,
                            receiver: Some(object_v),
                            args: crate::ir::Args::from([v]),
                        },
                        env,
                    );
                    // `rule:classes/property-observer-pipeline`: the observer is told "the value the hook
                    // actually committed, not necessarily the caller's
                    // original argument", so this reads the backing slot back
                    // rather than reusing `v`. A hooked property is always
                    // backed (`nvs_types::signatures::PropertyHooks` owns that
                    // decision), so there is always a slot to read, and a
                    // `set` hook that commits somewhere else has committed
                    // nothing here — which is what the slot then says.
                    let changed = change.as_deref().zip(before).map(|(call, before)| {
                        let after = self.emit_slot_state(
                            object_v,
                            &class_label,
                            &field_name,
                            field_ty,
                            *cur,
                        );
                        let changed = self.emit_slot_changed(
                            before,
                            after,
                            field_ty,
                            call.equality,
                            target.span,
                            env,
                            cur,
                        );
                        (call, changed)
                    });
                    self.release_temporaries_since(before_mark, *cur);
                    if after_hook {
                        let (committed, _) = self.emit(
                            *cur,
                            field_ty,
                            InstKind::FieldGet {
                                object: object_v,
                                class: class_label,
                                field: field_name,
                            },
                        );
                        self.emit_after_write(
                            (object_v, receiver_ty),
                            &observed_name,
                            (committed, field_ty),
                            observer.as_deref(),
                            changed,
                            target.span,
                            env,
                            cur,
                        );
                    }
                    self.release_temporaries_since(hook_mark, *cur);
                    self.forget_temporaries_since(receiver_mark);
                    // The plain write takes the value as the hook call would,
                    // and releases the receiver reference the hook would have
                    // taken over. The slot had no value, so nothing old is
                    // released.
                    if let Some((split, class, field)) = plain {
                        if field_ty.is_refcounted() && aliasing {
                            self.emit_retain(split.plain, v);
                        }
                        if field_ty.is_refcounted() && extra_owner {
                            self.emit_retain(split.plain, v);
                        }
                        self.emit_field_set(split.plain, object_v, class, field, v);
                        if receiver_ty.is_refcounted() {
                            self.emit_release(split.plain, object_v);
                        }
                        self.close_plain_split(split, env, cur);
                    }
                    (v, field_ty)
                } else {
                    let (object_v, receiver_ty) = self.lower_expr(&object.expr(), None, env, cur);
                    let (object_v, receiver_ty) = self.untag_receiver(object_v, receiver_ty, *cur);
                    // A receiver that is a fresh producer — `Box::make()->name = v`
                    // — has no other owner, so this frame releases it after the
                    // store, and a throw before that releases it too. A borrowed
                    // receiver the value or the guard can replace is held the
                    // same way, so the store writes the object it read.
                    let receiver_mark = self.temporaries_mark();
                    let owner = self.borrowed_operand(
                        OperandSite::StoreReceiver,
                        &object.expr(),
                        (object_v, receiver_ty),
                        Later::exprs(stored.later()).then_code(guard.is_some()),
                        *cur,
                    );
                    let fresh_receiver = receiver_ty.is_refcounted() && owner != OperandOwner::Slot;
                    if fresh_receiver {
                        self.own_temporary(object_v);
                    }
                    // `rule:classes/revocable-objects`: checked once the
                    // receiver is held, before the value is computed.
                    self.emit_revoked_check(*cur, object_v, receiver_ty, &class_label, env);
                    let (v, vty, aliasing) = self.lower_stored(stored, Some(field_ty), env, cur);
                    // Coerce first, retain second — the arm above says why.
                    let v = self.coerce(*cur, v, vty, field_ty, env);
                    let aliasing =
                        self.hold_guarded_value(guard.is_some(), v, field_ty, aliasing, *cur);
                    if self.exprs.is_covariant_write(target.span) {
                        self.emit_covariant_property_check(
                            object_v,
                            (&class_label, &field_name),
                            (v, field_ty, !aliasing),
                            env,
                            cur,
                        );
                    }
                    // `rule:classes/late-init-initializes-on-the-first-read`'s
                    // plain write is told apart by the slot's state before the
                    // store, so only a guarded, observed or change-observed
                    // `lateinit` write takes it.
                    let was_init = ((observer.is_some() || change.is_some() || guard.is_some())
                        && self.exprs.is_lateinit_property(&class_label, &field_name))
                    .then(|| {
                        self.emit(
                            *cur,
                            Ty::Bool,
                            InstKind::FieldIsInit {
                                object: object_v,
                                class: class_label.clone(),
                                field: field_name.clone(),
                            },
                        )
                        .0
                    });
                    // `PropertyGuard` runs before anything is stored, so a
                    // throw leaves the old value in the slot.
                    if let Some(calls) = guard {
                        let unless_plain = was_init.map(|was_init| {
                            self.open_unless_plain(was_init, target.span, env, cur)
                        });
                        self.emit_guard_call(
                            *cur,
                            object_v,
                            receiver_ty,
                            &observed_name,
                            Some((v, field_ty, !aliasing)),
                            None,
                            calls.set.as_deref(),
                            env,
                        );
                        if let Some(open) = unless_plain {
                            self.close_unless_plain(open, env, cur);
                        }
                    }
                    // Compared after the guard, which may write the property
                    // itself, and before the store releases the old value. A
                    // fresh value is this frame's until the store, so a throw
                    // from the comparison releases it.
                    let changed = change.as_deref().map(|call| {
                        let mark = self.temporaries_mark();
                        if field_ty.is_refcounted() && !aliasing {
                            self.own_temporary(v);
                        }
                        let before = self.emit_slot_state(
                            object_v,
                            &class_label,
                            &field_name,
                            field_ty,
                            *cur,
                        );
                        let changed = self.emit_slot_changed(
                            before,
                            (v, None),
                            field_ty,
                            call.equality,
                            target.span,
                            env,
                            cur,
                        );
                        self.forget_temporaries_since(mark);
                        (call, changed)
                    });
                    if field_ty.is_refcounted() && aliasing {
                        self.emit_retain(*cur, v);
                    }
                    // The second reference, which a value position takes, is this
                    // frame's until the observers have run.
                    let extra_mark = self.temporaries_mark();
                    if field_ty.is_refcounted() && extra_owner {
                        self.emit_retain(*cur, v);
                        self.own_temporary(v);
                    }
                    let old_v = field_ty.is_refcounted().then(|| {
                        self.emit(
                            *cur,
                            field_ty,
                            InstKind::FieldGet {
                                object: object_v,
                                class: class_label.clone(),
                                field: field_name.clone(),
                            },
                        )
                        .0
                    });
                    self.emit_field_set(*cur, object_v, class_label, field_name, v);
                    let observed = observer.is_some() || changed.is_some();
                    let held = self.temporaries_mark();
                    if observed && field_ty.release_runs_code() {
                        self.hold_observed_write(
                            (!fresh_receiver).then_some((object_v, receiver_ty)),
                            (!extra_owner).then_some((v, field_ty)),
                            *cur,
                        );
                    }
                    if let Some(old_v) = old_v {
                        self.emit_release(*cur, old_v);
                    }
                    // `rule:classes/property-observer-pipeline`'s steps after the store. With no `set` hook the slot
                    // store *is* the commit, so `v` is exactly the committed
                    // value and no read-back is owed.
                    if observed {
                        let unless_plain = was_init.map(|was_init| {
                            self.open_unless_plain(was_init, target.span, env, cur)
                        });
                        self.emit_after_write(
                            (object_v, receiver_ty),
                            &observed_name,
                            (v, field_ty),
                            observer.as_deref(),
                            changed,
                            target.span,
                            env,
                            cur,
                        );
                        if let Some(open) = unless_plain {
                            self.close_unless_plain(open, env, cur);
                        }
                    }
                    self.release_temporaries_since(held, *cur);
                    self.forget_temporaries_since(extra_mark);
                    if fresh_receiver {
                        self.forget_temporaries_since(receiver_mark);
                        self.emit_release(*cur, object_v);
                    }
                    (v, field_ty)
                }
            }
            // `Class::$prop = expr;` — the same sequence the field arm above
            // ends with, minus every step that needs a receiver: retain the
            // new value if it is an aliasing read, read the slot's previous
            // value back, store, then release the old value. Retain before
            // release, so `Class::$p = Class::$p;` never observes a transient
            // zero; store before release, for the field arm's reason.
            ExprKind::StaticPropertyAccess { .. } => {
                let (class, name, slot_ty) = self.static_property_of(target);
                let (v, vty, aliasing) = self.lower_stored(stored, Some(slot_ty), env, cur);
                // Coerce first, retain second — the property arms say why.
                let v = self.coerce(*cur, v, vty, slot_ty, env);
                if slot_ty.is_refcounted() && aliasing {
                    self.emit_retain(*cur, v);
                }
                if slot_ty.is_refcounted() && extra_owner {
                    self.emit_retain(*cur, v);
                }
                let old_v = slot_ty.is_refcounted().then(|| {
                    self.emit(
                        *cur,
                        slot_ty,
                        InstKind::StaticGet {
                            class: class.clone(),
                            name: name.clone(),
                        },
                    )
                    .0
                });
                self.emit_static_set(*cur, class, name, v);
                if let Some(old_v) = old_v {
                    self.emit_release(*cur, old_v);
                }
                (v, slot_ty)
            }
            // `$arr[$i] = expr;` — the element's declared type comes from
            // `self.exprs`, exactly like the read side above (`check_assign`'s
            // general arm routes the target back through the same
            // `check_expr`/`ExprKind::Index` path, so it records the same
            // `ExprInfo::Index` entry a read would, keyed by `target.span`).
            // Unlike a property write, there is no previous value to read
            // back and release here — see `InstKind::ArraySet`'s own doc
            // comment for why an array key may or may not already be
            // present, so this bundles the whole replace-or-insert into one
            // instruction rather than a get/release pair. `base[] = expr;`
            // (`index` is `None`) — PHP's append syntax — lowers to
            // `InstKind::ArrayAppend` instead: see that variant's own doc
            // comment for why no key is lowered or even computed here at all,
            // unlike every other `Index`-target write.
            //
            // Both instructions *yield* the array that now holds the entry
            // (`rule:types/arrays`'s copy-on-write separation produces a different
            // allocation), so the write is not finished until the base's
            // holder has been re-pointed at that result —
            // `Self::write_back_array` does exactly that, and its own doc
            // comment owns why no retain or release goes with it.
            //
            // A *nested* target (`$grid[0][1] = v`) flattens to its root and
            // one key per level. The root and each key are lowered exactly
            // once, as PHP evaluates them. The whole chain is then one
            // `Helper::ArrayWriteThrough` call (`Self::emit_write_through`):
            // the runtime walks the levels under each parent's borrow, copies
            // a level only where its count is above one, and builds an absent
            // row with the write that needs it. The call returns the root to
            // store back, so `Self::write_back_array` ends a nested write as
            // it ends a single-level one. The call borrows its keys, so no key
            // is retained for it, and a fresh key is released after it.
            //
            // An intermediate level may itself be an append (`$g[][0] = 1;`),
            // PHP's "start a fresh row and write into it". It has no key to
            // lower, so it travels as `null` in the key chain, and the runtime
            // appends a fresh row there. The *read* syntax `$a[]` is `E0481`
            // in `nvs_types`, and a base that declares no element type is
            // `E0482` there, so neither reaches this arm from source.
            ExprKind::Index { base, index } => {
                let Some(ExprInfo::Index { elem_ty, .. }) = self.exprs.lookup(target.span) else {
                    panic!(
                        "nvs-ir: an array-index assignment target at {:?} has no resolved \
                         element type recorded in the typed-expression table — `nvs_types` \
                         refuses a base that declares none as `E0482`, so this body was not \
                         checked with the same table",
                        target.span
                    );
                };
                let elem_ty = erase_checked_ty(*elem_ty, self.checked_types);
                // `$grid[0][1]` flattens to the root `$grid` and the levels
                // `$grid[0]` (whose key is `0`) and the target itself (whose
                // key is `1`, and which is not in `levels`).
                let mut levels: Vec<&Expr> = Vec::new();
                let mut root = base.unparenthesized();
                while let ExprKind::Index { base: inner, .. } = &root.kind {
                    levels.push(root);
                    root = inner.unparenthesized();
                }
                levels.reverse();
                // `E0700` leaves the root a place, so the only thing under it
                // that can run user code is a receiver — and
                // `Self::write_back_array` lowers that receiver a *second*
                // time, to re-point the slot it names. Staging it here is what
                // keeps `$b->self()->rows["k"] = "y"` calling `self()` once,
                // the count PHP has. A write arriving from
                // `Self::lower_read_modify_write` has already staged it, and
                // `Self::stage_target_address` then finds the entry and adds
                // nothing; the release below is the same bracket that function
                // puts around the whole rewrite, one scope in.
                let temporaries = self.temporaries_mark();
                let addresses = self.staged_mark();
                // What runs after the root's receiver, in order: every key,
                // then the value. A borrowed receiver or key one of them can
                // free is held until the store
                // (`rule:expressions/an-operand-keeps-its-value-while-later-operands-run`).
                let mut later: Vec<&Expr> = levels
                    .iter()
                    .filter_map(|level| match &level.kind {
                        ExprKind::Index { index, .. } => index.as_deref(),
                        _ => None,
                    })
                    .chain(index.as_deref())
                    .collect();
                later.extend_from_slice(stored.later());
                let initializes = self.finds_unset(root);
                // The guard and the root's own read run before the write-back
                // lowers the receiver again.
                let all = Later::exprs(&later)
                    .then_code(self.root_read_runs_code(root) || self.element_is_guarded(root));
                self.stage_target_address(root, all, env, cur);
                self.hold_store_receiver(OperandSite::StoreBase, root, all, env, cur);
                // Every key, then the value, then the array: left to right,
                // each exactly once, and every retain deferred until nothing
                // that can throw is left to lower. The array is read last, so
                // a value that replaces it is written into the array that is
                // there when the store runs. An intermediate level that is an
                // *append* (`$g[][0] = 1;`) has no key, and is a `None` below.
                // The array's read may call `initProperty`, so a borrowed key
                // and a borrowed value are held across it.
                let mut keys_lowered = 0;
                let mut inner_keys: Vec<Option<(ValueId, Ty, bool)>> =
                    Vec::with_capacity(levels.len());
                // Each key with its representation, `None` for an append, in
                // path order: the `$keys` a `PropertyGuard` is given.
                let mut guard_keys: Vec<Option<(ValueId, Ty)>> =
                    Vec::with_capacity(levels.len() + 1);
                for level in &levels {
                    let ExprKind::Index { index, .. } = &level.kind else {
                        unreachable!("only an `Index` is pushed onto `levels`")
                    };
                    let key = match index {
                        None => None,
                        Some(key) => {
                            keys_lowered += 1;
                            let (key_v, key_ty, key_aliasing) = self.lower_array_key(key, env, cur);
                            let key_aliasing = self.hold_store_key(
                                key,
                                (key_v, key_ty, key_aliasing),
                                Later::exprs(&later[keys_lowered..]).then_code(initializes),
                                *cur,
                            );
                            guard_keys.push(Some((key_v, key_ty)));
                            Some((key_v, key_ty, key_aliasing))
                        }
                    };
                    if key.is_none() {
                        guard_keys.push(None);
                    }
                    inner_keys.push(key);
                }
                let mut outer_key = match index {
                    None => None,
                    Some(index) => {
                        keys_lowered += 1;
                        let (key_v, key_ty, key_aliasing) = self.lower_array_key(index, env, cur);
                        let key_aliasing = self.hold_store_key(
                            index,
                            (key_v, key_ty, key_aliasing),
                            Later::exprs(&later[keys_lowered..]).then_code(initializes),
                            *cur,
                        );
                        guard_keys.push(Some((key_v, key_ty)));
                        Some((key_v, key_ty, key_aliasing))
                    }
                };
                if outer_key.is_none() {
                    guard_keys.push(None);
                }
                let (v, vty, mut aliasing) = self.lower_stored(stored, Some(elem_ty), env, cur);
                // The reference the array keeps, taken early, so it costs
                // nothing more.
                if initializes && aliasing && vty.is_refcounted() {
                    self.emit_retain(*cur, v);
                    aliasing = false;
                }
                // A fresh key and a fresh value are this frame's while the array
                // is read, so a read that throws releases them.
                let value_mark = self.temporaries_mark();
                self.own_fresh(inner_keys.iter().chain([&outer_key]).flatten());
                self.own_fresh([&(v, vty, aliasing)]);
                let silenced = self.silence_root_get(target);
                let (root_v, _) = self.lower_expr(root, None, env, cur);
                self.silenced_gets.truncate(silenced);
                self.forget_temporaries_since(value_mark);
                // Into the element's representation before any retain, for
                // the reason the `inout` arm above states: `$mixed[] = $n`
                // with `int $n` is otherwise a refcount on a plain integer.
                let v = self.coerce(*cur, v, vty, elem_ty, env);
                let guarded = self.element_is_guarded(root);
                let aliasing = self.hold_guarded_value(guarded, v, elem_ty, aliasing, *cur);
                // The guard runs program code, which can replace the property
                // the root array and a borrowed key were read from. Each one
                // is retained and staged while it runs. A key's retain is the
                // reference the array keeps, so it is not made again below.
                let held = self.temporaries_mark();
                if guarded {
                    self.emit_retain(*cur, root_v);
                    self.own_temporary(root_v);
                    let keys = inner_keys.iter_mut().chain(std::iter::once(&mut outer_key));
                    for (key_v, _, key_aliasing) in keys.flatten() {
                        if *key_aliasing {
                            self.emit_retain(*cur, *key_v);
                            *key_aliasing = false;
                        }
                    }
                    self.own_fresh(inner_keys.iter().chain([&outer_key]).flatten());
                }
                // `PropertyGuard` runs before any row is touched, with the
                // new element and its key path.
                self.emit_element_guard(
                    root,
                    root_v,
                    &guard_keys,
                    Some((v, elem_ty, !aliasing)),
                    env,
                    cur,
                );
                // The store writes the array the property has once the guard
                // has run, so the root is read again. The guard may have revoked
                // the object, so a fresh value is staged for that read too. The
                // held reference is released before that read: an unchanged array
                // is then not shared when `ArraySet` writes it, and a `finally`
                // the release runs is no part of the window between the read and
                // the store, so the ownership pass can lend the slot.
                let root_v = if guarded {
                    self.forget_temporary(held);
                    self.emit_release(*cur, root_v);
                    self.own_fresh([&(v, elem_ty, aliasing)]);
                    let silenced = self.silence_root_get(target);
                    let (current, _) = self.lower_expr(root, None, env, cur);
                    self.silenced_gets.truncate(silenced);
                    self.forget_temporaries_since(held);
                    current
                } else {
                    root_v
                };
                // Compared after the guard, which may write the property
                // itself, and before any row is touched. The compare ends in a
                // block of its own, so the root is read again in the block that
                // stores it: the ownership pass lends a slot's array to a write
                // in one block only, and an array that is not lent is copied.
                let mut root_v = root_v;
                let mut changed = None;
                if let Some(equality) = self.element_change_of(root) {
                    let keys: Option<Vec<_>> = inner_keys
                        .iter()
                        .copied()
                        .chain(std::iter::once(outer_key))
                        .collect();
                    changed = Some(match keys {
                        Some(keys) => {
                            let answer = self.emit_element_changed(
                                root_v,
                                &keys,
                                (v, elem_ty, aliasing),
                                equality,
                                target.span,
                                env,
                                cur,
                            );
                            let mark = self.temporaries_mark();
                            self.own_fresh(&keys);
                            self.own_fresh([&(v, elem_ty, aliasing)]);
                            let silenced = self.silence_root_get(target);
                            (root_v, _) = self.lower_expr(root, None, env, cur);
                            self.silenced_gets.truncate(silenced);
                            self.forget_temporaries_since(mark);
                            answer
                        }
                        // An append adds a key, so it is always a change.
                        None => self.emit(*cur, Ty::Bool, InstKind::ConstBool(true)).0,
                    });
                }
                if elem_ty.is_refcounted() && aliasing {
                    self.emit_retain(*cur, v);
                }
                // The second reference, which a value position takes, is this
                // frame's until the write is done: a refused append, a failed
                // nested write and a throw out of an observer release it.
                let extra = self.temporaries_mark();
                let extra_owner = elem_ty.is_refcounted() && extra_owner;
                if extra_owner {
                    self.emit_retain(*cur, v);
                    self.own_temporary(v);
                }
                // A write into a plain slot: the array is the slot's, so the
                // write takes a reference of its own, and the ownership pass
                // lends it the slot's instead when nothing can see the slot
                // in between. A refused append or a failed nested write
                // leaves the array with the caller, so its error edge
                // releases that reference. Any other slot gives the write its
                // own reference, with a hold on where the write can release a
                // generator. An append releases no element.
                let replaces = outer_key.is_some() && elem_ty.release_runs_code();
                let root_ref = self.root_ref(root, replaces, env);
                let retained = root_ref == RootRef::Retained;
                match root_ref {
                    RootRef::Retained => self.emit_retain(*cur, root_v),
                    RootRef::Held => self.emit_release_hold(*cur, true),
                    RootRef::Taken => {}
                }
                let written = if inner_keys.is_empty() {
                    // One level: the array instruction consumes its key, so a
                    // borrowed one is retained for it.
                    match outer_key {
                        None => {
                            let mark = self.temporaries_mark();
                            if retained {
                                self.own_temporary(root_v);
                            }
                            let written = self.emit_array_append(*cur, root_v, v, env);
                            self.forget_temporaries_since(mark);
                            written
                        }
                        Some((key_v, _, key_aliasing)) => {
                            if key_aliasing {
                                self.emit_retain(*cur, key_v);
                            }
                            self.emit_array_set(*cur, root_v, key_v, v)
                        }
                    }
                } else {
                    self.emit_write_through(
                        Helper::ArrayWriteThrough,
                        (root_v, retained),
                        &inner_keys,
                        outer_key,
                        Some(v),
                        env,
                        cur,
                    )
                };
                self.write_back_array(root, written, root_ref, changed, env, cur);
                if extra_owner {
                    self.forget_temporary(extra);
                }
                self.unstage_to(addresses);
                self.release_temporaries_since(temporaries, *cur);
                (v, elem_ty)
            }
            other => unreachable!(
                "nvs-ir reaches an assignment target of kind {other:?} only if both gates above \
                 it let one through, and neither can — this is an invariant, not a gap. \
                 `nvs_syntax`'s `is_assignable` admits a local, a subscript, a property and a \
                 static property and refuses every other kind where it is written (`E0105`), for \
                 `=`, `⊕=` and an increment alike; \
                 `nvs_types::expr::assign::check_write_target` then refuses a subscript chain \
                 whose root is not a place (`E0700`). `ExprKind::Error` is the one kind those \
                 two admit and this match does not, and a body holding a parse error is never \
                 lowered"
            ),
        }
    }
    /// The [`Helper::ArrayWriteThrough`] call of a nested element write, the
    /// [`Helper::ArrayStrAppendThrough`] call of an element append, or the
    /// [`Helper::ArrayUnsetThrough`] call of a nested `unset`, and the array
    /// it gives to store back. `inner` is one key per level between the root
    /// and the target, `None` for an append, and `last` is the target's own
    /// key. `v` is the value, whose reference a write consumes, the suffix,
    /// which an append borrows, or `None` for an `unset`.
    ///
    /// The call borrows every key, so a fresh key becomes this statement's
    /// temporary and is released after the call, and on its error edge. One
    /// inner key travels as itself, and no inner level as `null`. A deeper
    /// chain or an inner append travels as an array of keys, in which `null`
    /// is an append. That array is a temporary of its own. **What it spends:**
    /// one small array per write at depth three or more, freed by the same
    /// statement.
    ///
    /// `retained` says the caller retained the root for the call, as a write
    /// into a slot the ownership pass may lend does. A failure leaves the
    /// root with the caller, so the root is this statement's temporary across
    /// the call and its error edge releases that reference.
    #[expect(
        clippy::too_many_arguments,
        reason = "the call's own operands plus the lowering context; a struct would buy its \
                  three call sites nothing"
    )]
    fn emit_write_through(
        &mut self,
        helper: Helper,
        (root_v, retained): (ValueId, bool),
        inner: &[Option<(ValueId, Ty, bool)>],
        last: Option<(ValueId, Ty, bool)>,
        v: Option<ValueId>,
        env: &mut Env,
        cur: &mut BlockId,
    ) -> ValueId {
        let root_slot = self.temporaries_mark();
        if retained {
            self.own_temporary(root_v);
        }
        for (key_v, key_ty, key_aliasing) in inner.iter().flatten().chain(last.iter()) {
            if key_ty.is_refcounted() && !key_aliasing {
                self.own_temporary(*key_v);
            }
        }
        let inner_v = match inner {
            [] => self.emit(*cur, Ty::Null, InstKind::ConstNull).0,
            [Some((key_v, _, _))] => *key_v,
            _ => {
                let mut entries = Vec::with_capacity(inner.len());
                for (i, key) in inner.iter().enumerate() {
                    let entry = match *key {
                        // The array keeps its own reference to each key.
                        Some((key_v, key_ty, _)) => {
                            if key_ty.is_refcounted() {
                                self.emit_retain(*cur, key_v);
                            }
                            key_v
                        }
                        None => self.emit(*cur, Ty::Null, InstKind::ConstNull).0,
                    };
                    entries.push((i.to_string(), entry));
                }
                let (keys, _) = self.emit(*cur, Ty::Array, InstKind::ArrayNew { entries });
                self.own_temporary(keys);
                keys
            }
        };
        let last_v = match last {
            Some((key_v, _, _)) => key_v,
            None => self.emit(*cur, Ty::Null, InstKind::ConstNull).0,
        };
        let args = match v {
            Some(v) => crate::ir::Args::from([root_v, inner_v, last_v, v]),
            None => crate::ir::Args::from([root_v, inner_v, last_v]),
        };
        let written = self
            .emit_fallible(*cur, Ty::Array, InstKind::HelperCall { helper, args }, env)
            .0;
        if retained {
            self.forget_temporary(root_slot);
        }
        written
    }

    /// Whether writing `v` at the end of the path `keys` of the array `root_v`
    /// changes that element, as a [`Ty::Bool`]: the key is not there yet, or its
    /// value differs from `v` by `==` (`rule:expressions/equality-semantics`).
    ///
    /// Every read here borrows. A level whose key is missing gives `null`, and
    /// so does every read below it, so nothing is built and no row is copied.
    /// A `null` element is told from a missing key by one
    /// [`InstKind::ArrayHasKey`], which runs only where the element's type has a
    /// `null` and the read gave one.
    ///
    /// A fresh `v` and each fresh key are this frame's temporaries while the
    /// helpers run, because each helper has an error edge.
    ///
    /// **What it spends:** one element read per level and one comparison, in a
    /// class that implements `PropertyChangeObserver`. It allocates nothing.
    #[expect(
        clippy::too_many_arguments,
        reason = "the path and the value it is compared with, the row they compare \
                  under, and the span, env and block every lowering threads"
    )]
    fn emit_element_changed(
        &mut self,
        root_v: ValueId,
        keys: &[(ValueId, Ty, bool)],
        (v, elem_ty, aliasing): (ValueId, Ty, bool),
        equality: ChangeEquality,
        span: Span,
        env: &mut Env,
        cur: &mut BlockId,
    ) -> ValueId {
        let mark = self.temporaries_mark();
        for &(fresh, ty, aliasing) in keys.iter().chain([&(v, elem_ty, aliasing)]) {
            if ty.is_refcounted() && !aliasing {
                self.own_temporary(fresh);
            }
        }
        // `row` is the array the last key is read in, and `old` the element.
        let mut row = root_v;
        let mut old = root_v;
        for (depth, &(key, ..)) in keys.iter().enumerate() {
            row = old;
            let kind = if depth == 0 {
                InstKind::ArrayGet {
                    array: row,
                    key,
                    absent: AbsentKey::Null,
                }
            } else {
                InstKind::HelperCall {
                    helper: Helper::ValueIndexOptionalGet,
                    args: crate::ir::Args::from([row, key]),
                }
            };
            (old, _) = self.emit_fallible(*cur, Ty::Tagged, kind, env);
        }
        let &(last, ..) = keys.last().expect("an element path has at least one key");

        let (is_null, _) = self.emit(*cur, Ty::Bool, InstKind::IsNull { operand: old });
        let mut null = self.new_block();
        let mut value = self.new_block();
        let join = self.new_block();
        let null_edge = self.ids.next_edge(span);
        let value_edge = self.ids.next_edge(span);
        self.seal(
            *cur,
            Terminator::Branch {
                cond: is_null,
                then_block: null,
                then_edge: null_edge,
                else_block: value,
                else_edge: value_edge,
            },
        );
        let when_null = if matches!(elem_ty, Ty::Tagged | Ty::Null) {
            let has_key = self.emit_has_key(row, last, env, null);
            self.emit_slot_changed(
                (old, Some(has_key)),
                (v, None),
                elem_ty,
                equality,
                span,
                env,
                &mut null,
            )
        } else {
            self.emit(null, Ty::Bool, InstKind::ConstBool(true)).0
        };
        let when_value = match elem_ty {
            // An `array<null>` has no other element, so no value reaches here.
            Ty::Null => self.emit(value, Ty::Bool, InstKind::ConstBool(true)).0,
            Ty::Tagged => self.emit_value_changed(old, v, elem_ty, equality, env, &mut value),
            _ => {
                let (old, _) = self.emit(value, elem_ty, InstKind::Untag { operand: old });
                self.emit_value_changed(old, v, elem_ty, equality, env, &mut value)
            }
        };
        self.seal(null, Terminator::Jump(join));
        self.seal(value, Terminator::Jump(join));
        *cur = join;
        self.forget_temporaries_since(mark);
        self.emit(
            join,
            Ty::Bool,
            InstKind::Phi {
                incoming: vec![(null, when_null), (value, when_value)],
            },
        )
        .0
    }

    /// Whether `array` has an entry at `key`, as a [`Ty::Bool`]. It borrows
    /// both. It never throws, and its error edge is the one every helper call
    /// carries for an uncatchable fault.
    fn emit_has_key(
        &mut self,
        array: ValueId,
        key: ValueId,
        env: &mut Env,
        cur: BlockId,
    ) -> ValueId {
        self.emit_fallible(cur, Ty::Bool, InstKind::ArrayHasKey { array, key }, env)
            .0
    }

    /// How an element write or an element `unset` whose root is `root` compares
    /// the element, or `None` when no class the receiver may have implements
    /// `PropertyChangeObserver`.
    ///
    /// Through a union of classes the element is compared once, before the
    /// lowering branches on the class, and [`Self::write_back_array`] makes the
    /// call in the arm of each class that implements the interface.
    fn element_change_of(&self, root: &Expr) -> Option<ChangeEquality> {
        let of = |record: &ExprInfo| match record {
            ExprInfo::Property {
                change: Some(call), ..
            } => Some(call.equality),
            _ => None,
        };
        match self.member_record(root.span)? {
            ExprInfo::UnionMember { arms } => arms.iter().find_map(|(_, arm)| of(arm)),
            record => of(record),
        }
    }

    /// The `PropertyGuard` check before an element write or an element
    /// `unset`, when `root` is a property of a class that implements
    /// `PropertyGuard`. Every other root emits nothing.
    ///
    /// `keys` is the path in order, each key with its representation and
    /// `None` for an append. [`Helper::GuardKeyPath`] turns it into the
    /// `array<string>` the guard gets, an append becoming the index it will
    /// write. The receiver is lowered again here, as
    /// [`Self::write_back_array`] lowers it, so a staged one is not evaluated
    /// twice. Through a union of classes the check is one branch per class,
    /// and the arm of a class with no guard is empty.
    fn emit_element_guard(
        &mut self,
        root: &Expr,
        root_v: ValueId,
        keys: &[Option<(ValueId, Ty)>],
        value: Option<(ValueId, Ty, bool)>,
        env: &mut Env,
        cur: &mut BlockId,
    ) {
        if !self.element_is_guarded(root) {
            return;
        }
        if let ExprKind::PropertyAccess { object, .. } = &root.kind
            && let Some(ExprInfo::UnionMember { arms }) = self.member_record(root.span)
        {
            self.lower_union_member(
                &object.expr(),
                false,
                arms,
                false,
                root,
                env,
                cur,
                |this, env, cur| {
                    this.emit_element_guard(root, root_v, keys, value, env, cur);
                    (root_v, Ty::Void)
                },
            );
            return;
        }
        let Some((object, name, calls)) = self.element_guard_of(root) else {
            return;
        };
        let name = name.clone();
        let fallback = if value.is_some() {
            calls.set.clone()
        } else {
            calls.unset.clone()
        };
        let (object_v, receiver_ty) = self.lower_expr(&object, None, env, cur);
        let (object_v, receiver_ty) = self.untag_receiver(object_v, receiver_ty, *cur);
        // `ArrayNew` takes over one reference per entry, and each key is
        // still needed by the write itself.
        let mut entries = Vec::with_capacity(keys.len());
        for (i, key) in keys.iter().enumerate() {
            let entry = match *key {
                Some((key_v, key_ty)) => {
                    if key_ty.is_refcounted() {
                        self.emit_retain(*cur, key_v);
                    }
                    key_v
                }
                None => self.emit(*cur, Ty::Null, InstKind::ConstNull).0,
            };
            entries.push((i.to_string(), entry));
        }
        let (raw, _) = self.emit(*cur, Ty::Array, InstKind::ArrayNew { entries });
        // A runtime helper always carries an error edge, though this one never
        // fails: every argument it cannot read is an empty path.
        let (path, _) = self.emit_fallible(
            *cur,
            Ty::Array,
            InstKind::HelperCall {
                helper: Helper::GuardKeyPath,
                args: crate::ir::Args::from([root_v, raw]),
            },
            env,
        );
        self.emit_release(*cur, raw);
        self.emit_guard_call(
            *cur,
            object_v,
            receiver_ty,
            &name,
            value,
            Some(path),
            fallback.as_deref(),
            env,
        );
    }
    /// Whether an element write's root `root` is a slot the ownership pass
    /// can lend to the write: an `array` property of one class, or an `array`
    /// static property. The write then retains
    /// the root's read, and [`Self::write_back_array`] reads the old value
    /// again and releases it around its store, as every other replacement of
    /// a slot does. A guarded root is read again after its guard runs, and
    /// that read is the one retained. A `lateinit` root is initialized in
    /// blocks of its own, and its read and its store share the block after.
    ///
    /// A union receiver keeps the lowering's store, which consumes the
    /// reference the root's read gave with no retain. It reads the root in
    /// one block per class and stores it back in another, and the pass lends
    /// only a read and a store in one block. Nothing between that read and
    /// the store runs program code, so the slot is never read or replaced
    /// while the write has its reference.
    ///
    /// The release of the old element is the one exception: it can run the
    /// `finally` of a generator, so [`Self::root_ref`] puts a hold around the
    /// write.
    fn lendable_root(&self, root: &Expr) -> bool {
        let root = root.unparenthesized();
        match &root.kind {
            ExprKind::PropertyAccess {
                nullsafe: false, ..
            } => {
                let Some(ExprInfo::Property { ty, .. }) = self.member_record(root.span) else {
                    return false;
                };
                erase_checked_ty(*ty, self.checked_types) == Ty::Array
            }
            ExprKind::StaticPropertyAccess { .. } => self.static_property_of(root).2 == Ty::Array,
            _ => false,
        }
    }
    /// Which reference an element write or `unset` into `root` consumes.
    /// `replaces` says it may release an old element that is or holds a
    /// generator, whose `finally` could replace the slot in the middle of the
    /// write. A plain local needs no hold, because no other code reaches it.
    fn root_ref(&self, root: &Expr, replaces: bool, env: &Env) -> RootRef {
        if self.lendable_root(root) {
            return RootRef::Retained;
        }
        let local = match &root.unparenthesized().kind {
            ExprKind::Variable(name) => !matches!(
                env.get(strip_sigil(span_text(self.src, *name))),
                Some(&(_, Ty::Ref))
            ),
            _ => false,
        };
        if replaces && !local {
            RootRef::Held
        } else {
            RootRef::Taken
        }
    }
    /// Whether an element write or an element `unset` whose root is `root`
    /// runs a `PropertyGuard`. Through a union of classes this is `true` when
    /// any one of them has a guard.
    fn element_is_guarded(&self, root: &Expr) -> bool {
        let of = |record: &ExprInfo| matches!(record, ExprInfo::Property { guard: Some(_), .. });
        match self.member_record(root.span) {
            Some(ExprInfo::UnionMember { arms }) => arms.iter().any(|(_, arm)| of(arm)),
            Some(record) => of(record),
            None => false,
        }
    }
    /// The receiver, the property name and the `PropertyGuard` calls of an
    /// element write whose root `root` is a guarded property of one class, or
    /// `None` when no guard runs. Inside one arm of a union
    /// [`Self::member_record`] gives that class's record.
    fn element_guard_of<'e>(
        &self,
        root: &'e Expr,
    ) -> Option<(
        std::borrow::Cow<'e, Expr>,
        &'a std::sync::Arc<str>,
        &'a nvs_types::expr_table::GuardCalls,
    )> {
        let ExprKind::PropertyAccess { object, .. } = &root.kind else {
            return None;
        };
        let Some(ExprInfo::Property {
            name,
            guard: Some(calls),
            ..
        }) = self.member_record(root.span)
        else {
            return None;
        };
        Some((object.expr(), name, calls))
    }

    /// Stages each fresh refcounted value of `parts`, a store's keys or its
    /// value with their representations and `aliasing` answers, while a step
    /// that can throw runs before the store takes them over.
    fn own_fresh<'p>(&mut self, parts: impl IntoIterator<Item = &'p (ValueId, Ty, bool)>) {
        for (v, ty, aliasing) in parts {
            if ty.is_refcounted() && !aliasing {
                self.own_temporary(*v);
            }
        }
    }

    /// Takes this frame's own reference to a borrowed value a store is about
    /// to hand a `PropertyGuard`, and returns its new `aliasing` answer.
    ///
    /// The guard is program code. It can replace the storage the value was
    /// read from, which frees the value before the store retains it. So the
    /// retain the store makes for a borrowed value is made here, before the
    /// guard, and the value is then this frame's like a fresh one: the guard
    /// stages it while it runs, and the store takes this reference over.
    /// **What it spends:** nothing more. The store pays the same one retain,
    /// earlier.
    fn hold_guarded_value(
        &mut self,
        guarded: bool,
        v: ValueId,
        ty: Ty,
        aliasing: bool,
        cur: BlockId,
    ) -> bool {
        if guarded && aliasing && ty.is_refcounted() {
            self.emit_retain(cur, v);
            return false;
        }
        aliasing
    }

    /// The representation of one intermediate level of a nested
    /// array-element write target — `$grid[0]` in `$grid[0][1] = v` — read
    /// out of the typed-expression table exactly as the write's own element
    /// type is, since the checker records an [`ExprInfo::Index`] entry per
    /// `Index` node whether it was reached as a read or as a target.
    ///
    /// Neither of the two refusals below has a reachable target, and the
    /// reason is one fact each, both owned by `nvs_types::expr`'s
    /// `ExprKind::Index` arm — which is the only producer of an
    /// [`ExprInfo::Index`] entry there is.
    ///
    /// **No entry at all.** That arm records one exactly where the base's type
    /// is a `Ty::Array`, and every path it records nothing on has reported a
    /// diagnostic: `E0482` for a base with no element type, or nothing extra
    /// because the base itself already reported, or nothing extra because the
    /// chain's root is a write target `check_write_target` is refusing in the
    /// same breath (`E0479`, `E0478`, `E0480`, `E0700`). A body holding a
    /// diagnostic is never lowered, so a level reaching here has an entry.
    ///
    /// **An entry whose element type is not an array.** *Intermediate* is what
    /// makes this hold: the level above was checked with this one as its base,
    /// and it resolved — otherwise the paragraph above would have stopped the
    /// program — so this level's type was a `Ty::Array` there. This level's
    /// type *is* the `elem_ty` recorded here, with one exception that cannot
    /// arise: a `??`-guarded read is typed with its `null` dropped, and
    /// `nvs_types::Env::coalesce_guarded` is filled only from a `??`'s own left
    /// operand, which is a read. `??=` guards its target's read through a mark
    /// in the typed-expression table that only the read consults
    /// ([`Self::reading_guarded_target`]), so its levels' entries are the
    /// ordinary ones — `array<?array<int>> $g; $g["0"]["1"] ??= 5;` is `E0482`
    /// like the plain `=` it is spelled out of.
    ///
    /// # Panics
    ///
    /// On either, as an invariant this crate asserts rather than a gap it
    /// leaves open.
    fn row_ty_of(&self, level: &Expr) -> Ty {
        let Some(ExprInfo::Index { elem_ty, .. }) = self.exprs.lookup(level.span) else {
            unreachable!(
                "nvs-ir reaches an intermediate level of a nested array-index assignment \
                 target at {:?} with no resolved element type recorded in the typed-expression \
                 table only if `nvs_types::expr`'s `ExprKind::Index` arm both declined to \
                 record one and reported nothing, and it never does — see this function's own \
                 doc comment for which path leaves which diagnostic",
                level.span
            );
        };
        let row_ty = erase_checked_ty(*elem_ty, self.checked_types);
        assert!(
            row_ty == Ty::Array,
            "nvs-ir: an intermediate level of a nested array-index assignment target at {:?} \
             lowered to {row_ty:?} rather than an array, so there is nothing for the level \
             above it to write back into — the level above it was checked with this one as \
             its base and resolved, which is only possible where this one is an array",
            level.span
        );
        row_ty
    }
    /// `unset($a[$k]);` — the one `unset` target `rule:classes/unset-is-refused-on-a-property` leaves
    /// standing, lowered to [`InstKind::ArrayUnset`] at one level and to one
    /// [`Helper::ArrayUnsetThrough`] call at any other depth. Both are written
    /// back through the same [`Self::write_back_array`] an element *write*
    /// uses, since removing an entry separates a shared array exactly the way
    /// writing one does.
    ///
    /// Every key is borrowed rather than stored, which inverts
    /// [`Self::lower_reassignment`]'s `Index`-target retain: an aliasing key
    /// needs nothing, and a freshly converted one is this frame's own
    /// single-owner temporary and is released once the removal has read it.
    ///
    /// **A nested target flattens exactly as a nested write does**
    /// ([`Self::lower_store`]'s `Index` arm), down to the one root that has a
    /// holder. The runtime then walks the rows where they are stored, so no
    /// row gains a reference and an unshared one is never copied. It throws
    /// where a level's key is absent, as a read does: a removal that first
    /// creates the row it removes from is an entry neither PHP nor Novis puts
    /// there.
    ///
    /// **What it spends:** nothing per request. A chain of three levels or
    /// more builds one small array of keys, freed by the same statement.
    ///
    /// # Panics
    ///
    /// A [`guarded_by!`] naming `E0234` for any other `unset` operand:
    /// `nvs_types::expr::check_unset_target` is the one home of what an operand
    /// may be, and it refuses every other spelling where it is written — a
    /// declared property as `E0413`
    /// (`rule:classes/unset-is-refused-on-a-property`), and everything from a
    /// bare local to a subscript of a temporary as that code.
    pub(crate) fn lower_unset(&mut self, target: &Expr, env: &mut Env, cur: &mut BlockId) {
        let ExprKind::Index {
            base,
            index: Some(index),
        } = &target.kind
        else {
            guarded_by!(
                code::E_UNSET_TARGET_NOT_AN_ELEMENT,
                "nvs-ir reached `unset` on {:?}. `rule:classes/unset-is-refused-on-a-property` \
                 leaves one operand standing — an element of an array a local, a property or a \
                 static property holds, including at depth — and \
                 `nvs_types::expr::check_unset_target` refuses every other spelling where it is \
                 written, a declared property as `E0413` and the rest as this code",
                target.kind
            );
        };
        // `$grid["r"]["1"]` flattens to the root `$grid` and the levels
        // `$grid["r"]` (whose key is `"r"`) and the target itself (whose key
        // is `"1"`, and which is not in `levels`) — the same flatten
        // [`Self::lower_store`]'s `Index` arm does, and for the same reason:
        // only the root has a holder to be written back to.
        let mut levels: Vec<&Expr> = Vec::new();
        let mut root = base.unparenthesized();
        while let ExprKind::Index { base: inner, .. } = &root.kind {
            levels.push(root);
            root = inner.unparenthesized();
        }
        levels.reverse();
        // The root's receiver is staged, as [`Self::lower_store`]'s `Index`
        // arm stages it: the guard and [`Self::write_back_array`] each lower
        // it again, and `unset($b->self()->rows["k"])` calls `self()` once.
        // It and every borrowed key are held as that arm holds them, across
        // the later keys and the read of a root that may have no value yet.
        let temporaries = self.temporaries_mark();
        let addresses = self.staged_mark();
        let later: Vec<&Expr> = levels
            .iter()
            .filter_map(|level| match &level.kind {
                ExprKind::Index { index, .. } => index.as_deref(),
                _ => None,
            })
            .chain([&**index])
            .collect();
        let initializes = self.finds_unset(root);
        let all = Later::exprs(&later)
            .then_code(self.root_read_runs_code(root) || self.element_is_guarded(root));
        self.stage_target_address(root, all, env, cur);
        self.hold_store_receiver(OperandSite::StoreBase, root, all, env, cur);
        // Every key, left to right and each exactly once, before the root is
        // read, as an element write lowers them: a key's expression may run
        // program code that replaces the root. A freshly built key — a
        // rendered subscript, a literal — is this frame's own reference with
        // nowhere else to be found, and the descent below is fallible at every
        // level, so each goes on `Self::owned_temporaries` for as long as
        // something can throw over it.
        let keys_mark = self.temporaries_mark();
        let mut inner_keys: Vec<Option<(ValueId, Ty, bool)>> = Vec::with_capacity(levels.len());
        let mut guard_keys: Vec<Option<(ValueId, Ty)>> = Vec::with_capacity(levels.len() + 1);
        for (i, level) in levels.iter().enumerate() {
            let ExprKind::Index {
                index: Some(key), ..
            } = &level.kind
            else {
                panic!(
                    "nvs-ir: an `unset` target's level at {:?} is the append spelling `$a[]`, \
                     which `nvs_types` reports as `E0481` wherever it is not a plain `=`'s own \
                     target",
                    level.span
                );
            };
            let (key_v, key_ty, key_aliasing) = self.lower_array_key(key, env, cur);
            // A held key is this frame's from here on, as a fresh one is.
            let key_aliasing = key_aliasing
                && (!key_ty.is_refcounted()
                    || self.hold_borrowed(
                        OperandSite::StoreKey,
                        key,
                        key_v,
                        Later::exprs(&later[i + 1..]).then_code(initializes),
                        *cur,
                    ));
            if key_ty.is_refcounted() && !key_aliasing {
                self.own_temporary(key_v);
            }
            guard_keys.push(Some((key_v, key_ty)));
            inner_keys.push(Some((key_v, key_ty, key_aliasing)));
        }
        // [`InstKind::ArrayUnset`] takes a `string` key alone, and the nested
        // call takes every key as it is.
        let (key_v, key_ty, mut key_aliasing) = if levels.is_empty() {
            let (key_v, key_aliasing) = self.lower_rendered_array_key(index, env, cur);
            (key_v, Ty::Str, key_aliasing)
        } else {
            self.lower_array_key(index, env, cur)
        };
        if key_aliasing && key_ty.is_refcounted() {
            let read = Later::NONE.then_code(initializes);
            key_aliasing = self.hold_borrowed(OperandSite::StoreKey, index, key_v, read, *cur);
        }
        if key_ty.is_refcounted() && !key_aliasing {
            self.own_temporary(key_v);
        }
        guard_keys.push(Some((key_v, key_ty)));
        let silenced = self.silence_root_get(target);
        let (root_v, root_ty) = self.lower_expr(root, None, env, cur);
        self.silenced_gets.truncate(silenced);
        assert!(
            root_ty == Ty::Array,
            "nvs-ir: an `unset` target's root lowered to {root_ty:?} rather than an array — \
             `nvs_types` refuses a base that declares no element type as `E0482`, so this body \
             was not checked with the same table"
        );
        // `PropertyGuard` sees the removal before the descent, while every
        // key is still on the stack a throw releases. The guard runs program
        // code, which can replace the property the root and a borrowed key
        // were read from, so each is held while it runs and the root is read
        // again once its held reference is released. A key held here is
        // released or stored as a fresh one would be.
        let guarded = self.element_is_guarded(root);
        let root_v = if guarded {
            self.emit_retain(*cur, root_v);
            let held = self.temporaries_mark();
            self.own_temporary(root_v);
            let keys = inner_keys
                .iter_mut()
                .flatten()
                .map(|(key_v, _, aliasing)| (*key_v, aliasing))
                .chain(std::iter::once((key_v, &mut key_aliasing)));
            for (held_key, aliasing) in keys {
                if *aliasing {
                    self.emit_retain(*cur, held_key);
                    self.own_temporary(held_key);
                    *aliasing = false;
                }
            }
            self.emit_element_guard(root, root_v, &guard_keys, None, env, cur);
            self.forget_temporary(held);
            self.emit_release(*cur, root_v);
            let silenced = self.silence_root_get(target);
            let (current, _) = self.lower_expr(root, None, env, cur);
            self.silenced_gets.truncate(silenced);
            current
        } else {
            root_v
        };
        // `onPropertyChanged` reports a removal only where the key existed. It
        // is tested on the last row before the root is retained, and the root
        // is read again, so the read the ownership pass lends has the removal
        // as its one use. Each row is borrowed, and a level is an ordinary
        // element read: [`AbsentKey::Throws`], as the removal itself throws.
        let mut root_v = root_v;
        let mut changed = None;
        if self.element_change_of(root).is_some() {
            let mut row = root_v;
            for (level, (level_key, ..)) in levels.iter().zip(inner_keys.iter().flatten()) {
                let row_ty = self.row_ty_of(level);
                (row, _) = self.emit_fallible(
                    *cur,
                    row_ty,
                    InstKind::ArrayGet {
                        array: row,
                        key: *level_key,
                        absent: AbsentKey::Throws,
                    },
                    env,
                );
            }
            changed = Some(self.emit_has_key(row, key_v, env, *cur));
            let silenced = self.silence_root_get(target);
            (root_v, _) = self.lower_expr(root, None, env, cur);
            self.silenced_gets.truncate(silenced);
        }
        // A plain slot's array takes a reference of its own for the removal,
        // and the ownership pass lends it the slot's instead. Any other slot
        // gives the removal its own reference, with a hold on.
        let root_ref = self.root_ref(root, true, env);
        let retained = root_ref == RootRef::Retained;
        match root_ref {
            RootRef::Retained => self.emit_retain(*cur, root_v),
            RootRef::Held => self.emit_release_hold(*cur, true),
            RootRef::Taken => {}
        }
        // A one-level removal cannot throw, so its key leaves the stack and is
        // released by hand. The nested call can, and `Self::emit_write_through`
        // stages the root and each fresh key across it itself.
        self.forget_temporaries_since(keys_mark);
        let written = if levels.is_empty() {
            let (written, _) = self.emit(
                *cur,
                Ty::Array,
                InstKind::ArrayUnset {
                    array: root_v,
                    key: key_v,
                },
            );
            if !key_aliasing {
                self.emit_release(*cur, key_v);
            }
            written
        } else {
            self.emit_write_through(
                Helper::ArrayUnsetThrough,
                (root_v, retained),
                &inner_keys,
                Some((key_v, key_ty, key_aliasing)),
                None,
                env,
                cur,
            )
        };
        self.write_back_array(root, written, root_ref, changed, env, cur);
        self.unstage_to(addresses);
        self.release_temporaries_since(temporaries, *cur);
    }
    /// `rule:types/grammar`.3's `[int $a, string $b] = $pair;` — a run of element
    /// reads off one subject, and nothing else at all.
    ///
    /// Every leaf is the subscript it is spelled out of: `$pair[0]`,
    /// `$pair[1]`, or `$pair[k]` where the element writes a `k =>`. So a
    /// missing key **throws** exactly as that subscript would
    /// ([`AbsentKey::Throws`], `rule:types/absent-storage-is-never-a-zero-value`'s divergence — PHP warns
    /// and binds `null`), a leaf binds exactly as
    /// [`StmtKind::LocalDecl`]'s own arm binds an initializer, and the
    /// element read is at the *element's* representation rather than the
    /// leaf's: `nvs_types::locals` records that type under the leaf's own
    /// span as the same [`ExprInfo::Index`] entry a subscript gets, and
    /// [`Self::coerce`] takes it from there to the declared one, which is
    /// how `[float $f] = $ints;` widens where `rule:types/conversion` says it does.
    ///
    /// **The subject is lowered once**, whatever the pattern's depth, and a
    /// nested target reads through the borrowed element rather than a copy
    /// of it. A fresh producer (`[int $a] = rows();`) is staged on the
    /// owned-temporaries stack for the whole statement, so a throw out of
    /// any element read drops it on the way — [`Self::lower_index`]'s rule,
    /// one statement wider — and so is a rendered key, which is why the
    /// mark is taken before the subject and released only at the end. A
    /// borrowed subject that a key can replace is held the same way, once for
    /// every depth of the pattern: a held array keeps its nested rows.
    ///
    /// A leaf's *position* is its index in the pattern, `[, int $b]`'s
    /// skipped slot included, and a `k =>` element occupies one like any
    /// other rather than renumbering what follows it. PHP refuses to mix the
    /// two spellings in one pattern at all, so nothing observable rides on
    /// which answer this gives the mixture.
    pub(crate) fn lower_destructure(
        &mut self,
        target: &'a DestructureTarget,
        value: &'a Expr,
        cur: &mut BlockId,
        env: &mut Env,
    ) {
        let mark = self.temporaries_mark();
        let (subject_v, subject_ty) = self.lower_expr(value, None, env, cur);
        assert!(
            subject_ty == Ty::Array,
            "nvs-ir destructures only an `array<T>` — got {subject_ty:?}; a value that names no \
             element type is `E0482` at `nvs_types::locals`, so this body was not checked"
        );
        let mut keys = Vec::new();
        Self::destructure_keys(target, &mut keys);
        let owner = self.borrowed_operand(
            OperandSite::Destructure,
            value,
            (subject_v, subject_ty),
            Later::exprs(&keys),
            *cur,
        );
        if owner != OperandOwner::Slot {
            self.own_temporary(subject_v);
        }
        self.lower_destructure_target(target, subject_v, cur, env);
        self.release_temporaries_since(mark, *cur);
    }
    /// Every key `target` writes, at every depth, in the order they lower.
    fn destructure_keys<'e>(target: &'e DestructureTarget, keys: &mut Vec<&'e Expr>) {
        for element in &target.elements {
            match element {
                DestructureElement::Leaf { key, .. } => keys.extend(key),
                DestructureElement::Nested { key, target, .. } => {
                    keys.extend(key);
                    Self::destructure_keys(target, keys);
                }
                _ => {}
            }
        }
    }
    /// One level of [`Self::lower_destructure`]'s pattern, against the array
    /// that level takes apart. Recurses for a nested target, whose own
    /// subject is the element just read.
    fn lower_destructure_target(
        &mut self,
        target: &'a DestructureTarget,
        subject: ValueId,
        cur: &mut BlockId,
        env: &mut Env,
    ) {
        for (position, element) in target.elements.iter().enumerate() {
            match element {
                DestructureElement::Skip => {}
                DestructureElement::Leaf {
                    key,
                    ty,
                    name,
                    span,
                    ..
                } => {
                    let decl_ty = ty.as_ref().expect(
                        "nvs_types reports E0101 for a destructuring leaf with no declared type",
                    );
                    let declared = lower_decl_type(decl_ty, self.exprs, self.checked_types);
                    let elem_ty = self.destructured_element_ty(*span);
                    let v =
                        self.read_destructured(subject, key.as_ref(), position, elem_ty, cur, env);
                    let (v, elem_ty) = self.widen_marked_binding(*span, v, elem_ty, env, *cur);
                    let v = self.coerce(*cur, v, elem_ty, declared, env);
                    let lname = strip_sigil(span_text(self.src, *name)).to_owned();
                    // The read borrows the entry the array still owns, so the
                    // binding takes a reference of its own — the same
                    // `is_aliasing_read` answer `Self::bind_local` computes
                    // for a `$a = $pair["0"];` written out by hand.
                    self.bind_local_value(*cur, env, lname, v, declared, true);
                }
                DestructureElement::Nested { key, target, .. } => {
                    let nested = self.read_destructured(
                        subject,
                        key.as_ref(),
                        position,
                        Ty::Array,
                        cur,
                        env,
                    );
                    self.lower_destructure_target(target, nested, cur, env);
                }
                _ => {}
            }
        }
    }
    /// The representation a destructuring leaf's element read answers in,
    /// which is the element type of the array being taken apart and not the
    /// leaf's own declared type — see [`Self::lower_destructure`].
    fn destructured_element_ty(&self, span: Span) -> Ty {
        let Some(ExprInfo::Index { elem_ty, .. }) = self.exprs.lookup(span) else {
            panic!(
                "nvs-ir: a destructuring leaf at {span:?} has no element type recorded in the \
                 typed-expression table — `nvs_types::locals` records one for every leaf it \
                 accepts, so this body was not checked with the same table"
            );
        };
        erase_checked_ty(*elem_ty, self.checked_types)
    }
    /// One element read out of a destructuring subject: `subject[key]`, or
    /// `subject[position]` where the element writes no key.
    ///
    /// A rendered key is staged rather than released here, for
    /// [`Self::lower_index`]'s reason — the read below can throw, and the
    /// landing block releases the stack the whole statement opened.
    fn read_destructured(
        &mut self,
        subject: ValueId,
        key: Option<&'a Expr>,
        position: usize,
        result_ty: Ty,
        cur: &mut BlockId,
        env: &mut Env,
    ) -> ValueId {
        let key_v = match key {
            Some(key) => {
                let (key_v, key_ty, key_aliasing) = self.lower_array_key(key, env, cur);
                if key_ty.is_refcounted() && !key_aliasing {
                    self.own_temporary(key_v);
                }
                key_v
            }
            None => {
                let index = i64::try_from(position)
                    .expect("a destructuring pattern has far fewer than i64::MAX elements");
                self.emit(*cur, Ty::Int, InstKind::ConstInt(index)).0
            }
        };
        self.emit_fallible(
            *cur,
            result_ty,
            InstKind::ArrayGet {
                array: subject,
                key: key_v,
                absent: AbsentKey::Throws,
            },
            env,
        )
        .0
    }
    /// Whether lowering `e` twice observes the same value and runs no side
    /// effect the second time — the precondition
    /// [`Self::lower_read_modify_write`]'s rewrite needs, since `$t ⊕= e`
    /// becomes `$t = $t ⊕ e` with the target appearing on both sides.
    ///
    /// A **staged** sub-expression qualifies whatever it was written as: its
    /// second lowering is a lookup in [`Self::staged_targets`] and runs
    /// nothing at all, which is the whole reason that table exists. Beyond
    /// that, a local read (`$this` is one, spelled as an ordinary variable), a
    /// `Class::$prop` static and a property or element path built over those
    /// are the shapes that
    /// qualify: each is a load, and a `get` hook (`rule:classes/property-hooks`) still runs
    /// exactly once because the write side of a property assignment never
    /// reads its own target back through the hook. A nullsafe path, or
    /// anything else that can run user code where staging did not reach it, is
    /// refused rather than silently duplicated.
    fn reevaluable_target(&self, e: &Expr) -> bool {
        let e = e.unparenthesized();
        if self.staged(e.span).is_some() {
            return true;
        }
        match &e.kind {
            ExprKind::Variable(_) => true,
            // `Class::$prop` is re-readable for free and is the one target
            // here that needs no staging at all: `Self::static_property_of`
            // answers the whole `(declaring class, name, representation)`
            // triple out of the typed-expression table, so the class part is
            // a *name* rather than a sub-expression — there is nothing to
            // evaluate once, and nothing that could run user code a second
            // time. `self::`/`static::`/`parent::` included, since name
            // resolution has already turned each of them into the declaring
            // class's label.
            ExprKind::StaticPropertyAccess { .. } => true,
            ExprKind::PropertyAccess {
                object,
                nullsafe: false,
                ..
            } => self.reevaluable_target(&object.expr()),
            ExprKind::Index { base, index } => {
                self.reevaluable_target(base) && index.as_ref().is_none_or(|i| self.pure_key(i))
            }
            _ => false,
        }
    }
    /// Whether an array key expression can be lowered twice — the same
    /// question [`Self::reevaluable_target`] asks of a target, widened by the
    /// literal forms a key is usually written as.
    fn pure_key(&self, e: &Expr) -> bool {
        matches!(e.kind, ExprKind::Int(_) | ExprKind::Str(_)) || self.reevaluable_target(e)
    }
}
