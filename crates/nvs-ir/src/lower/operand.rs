//! `rule:expressions/an-operand-keeps-its-value-while-later-operands-run`:
//! the one place that decides whether a borrowed operand needs a reference of
//! its own, given the expressions lowered after it and before its consumer
//! reads it.
//!
//! Part of [`super`]'s one `impl Lowering`, under the rule [`super::expr`]'s
//! header states.
//!
//! A borrowed read is one `Lowering::aliasing_read` judges a borrow: the value is in a durable
//! slot (a local, a property, an element, a static property) and this frame
//! holds no reference to it. That is free and sound for as long as nothing
//! between the read and its use can replace the slot. [`Lowering::hold_borrowed`]
//! is asked once per operand with the expressions that follow it, and when one
//! of them can free the slot it takes the reference then, so the consumer
//! treats the value as fresh and stages it like a literal.
//!
//! **What it spends:** one non-atomic increment and one decrement per held
//! operand, per evaluation. A read followed only by inert operands
//! ([`Lowering::is_inert`]) pays nothing.

use nvs_syntax::ast::{Arg, CallArgs, Expr, ExprKind, StringPart};
use nvs_types::expr_table::FormatPiece;
use rustc_hash::FxHashSet;

use super::{ArgOwnership, Env, Lowering};
use crate::Ty;
use crate::ids::{BlockId, ValueId};
use crate::ir::InstKind;
use crate::{span_text, strip_sigil};

/// The expressions lowered after an operand and before its consumer reads it:
/// a list of expressions, the values of written arguments, and the holes of a
/// string's parts, read in that order.
///
/// It borrows each from the tree it came from, so a call's arguments or a
/// string's holes are judged with no list of their own. **Cost:** none; it is
/// seven words on the stack.
#[derive(Clone, Copy, Default)]
pub(crate) struct Later<'a> {
    exprs: &'a [&'a Expr],
    args: &'a [Arg],
    holes: &'a [StringPart],
    /// Program code runs after the expressions and is none of them
    /// ([`Self::then_code`]).
    runs_code: bool,
}

impl<'a> Later<'a> {
    /// Nothing is lowered after the operand.
    pub(crate) const NONE: Later<'static> = Later {
        exprs: &[],
        args: &[],
        holes: &[],
        runs_code: false,
    };

    /// The same expressions, and with `runs_code` also program code that no
    /// expression among them shows: the `toString` a conversion calls, the
    /// `initProperty` a store's own root read calls, the `get` hooks a shape
    /// test calls, another task at the poll of an element test, or what a `Core` member runs while it still reads its
    /// arguments ([`super::ArgSig::runs_code`]). It can replace shared storage
    /// and it can throw. It can never write a local of this frame.
    pub(crate) fn then_code(self, runs_code: bool) -> Self {
        Self {
            runs_code: self.runs_code || runs_code,
            ..self
        }
    }

    /// Whether [`Self::then_code`] named code after the expressions.
    pub(crate) fn runs_code(self) -> bool {
        self.runs_code
    }

    /// The expressions of `exprs`.
    pub(crate) fn exprs(exprs: &'a [&'a Expr]) -> Self {
        Self {
            exprs,
            ..Self::default()
        }
    }

    /// The values of the written arguments `args`.
    pub(crate) fn args(args: &'a [Arg]) -> Self {
        Self {
            args,
            ..Self::default()
        }
    }

    /// The holes of `parts`; a text part lowers nothing.
    pub(crate) fn holes(holes: &'a [StringPart]) -> Self {
        Self {
            holes,
            ..Self::default()
        }
    }

    /// Whether nothing runs after the operand.
    pub(crate) fn is_empty(self) -> bool {
        !self.runs_code && self.iter().next().is_none()
    }

    /// Each expression, in the order it lowers.
    pub(crate) fn iter(self) -> impl Iterator<Item = &'a Expr> {
        self.exprs
            .iter()
            .copied()
            .chain(self.args.iter().map(|arg| &arg.value))
            .chain(self.holes.iter().filter_map(|part| match part {
                StringPart::Expr(e) => Some(e),
                StringPart::Text(_) => None,
            }))
    }
}

impl<'a> From<&'a Vec<&'a Expr>> for Later<'a> {
    fn from(exprs: &'a Vec<&'a Expr>) -> Self {
        Self::exprs(exprs)
    }
}

/// Every consumer that lowers operands and reads them only after the later
/// ones have run. Each passes its own variant to [`Lowering::hold_borrowed`],
/// and `nvs-codegen`'s `borrowed_reads` test builds one program per entry of
/// [`OperandSite::ALL`], so a consumer moved to the one judgment is a
/// consumer the matrix proves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum OperandSite {
    /// An operand of a `.` spine, read by the one `Concat` after the last.
    Concat,
    /// A hole of a double-quoted string or heredoc, read by the join after
    /// the last hole.
    StringHole,
    /// An operand of a binary operator that reads both sides only once the
    /// second is lowered: `==`, `!=`, an ordering or arithmetic row over a
    /// tag, and a carrier's `+`.
    Binary,
    /// A `match` subject, read by every label's comparison.
    MatchSubject,
    /// An argument a call borrows, read by the call after the last argument:
    /// a `Core` member's argument, and each field of its options bag.
    Argument,
    /// An argument of a call through a `callable` value, and the callable
    /// itself, read by the call after the last argument.
    CallableArgument,
    /// The base of an element read, read by the element read after its key.
    IndexBase,
    /// The left operand of `<`, `<=`, `>`, `>=` or `<=>` over two objects,
    /// read by `compareTo` after the right one.
    Ordering,
    /// The receiver of a `Core` member, read by the call after the last
    /// argument. A user method's receiver is transferred and retained when
    /// it is read, so it needs no hold.
    Receiver,
    /// The receiver of `$o->$name` or `$o->{expr}`, read by the property
    /// read after the name.
    KeyedReceiver,
    /// The receiver of a property store, `$a->b->c = e`, written after the
    /// value runs. A shape and a keyed store's receiver are the same site.
    StoreReceiver,
    /// The receiver of the array an element store writes, `$o->arr[k] = e`
    /// and `$o->arr[] = e`, and of a compound store's target: the array is
    /// read and written after the keys and the value run.
    StoreBase,
    /// A key of an element store, `$m[$o->key] = e`, or the name of a keyed
    /// property store, stored after the later keys and the value run.
    StoreKey,
    /// The subject of `is` and of a shape conversion, read by the test after
    /// the class side of `$x is $cls` or an earlier field's `get` hook ran, or
    /// another task ran between two elements.
    TypeTest,
    /// The array a destructuring takes apart, read again after each key.
    Destructure,
    /// The subject of a `...` that is not the first entry of an array literal
    /// or a variadic tail. An entry it copies may replace an earlier one, and
    /// the release of that value may run a `finally`.
    Spread,
}

impl OperandSite {
    /// Every site, in the order the matrix test runs them.
    pub const ALL: &'static [OperandSite] = &[
        OperandSite::Concat,
        OperandSite::StringHole,
        OperandSite::Binary,
        OperandSite::MatchSubject,
        OperandSite::Argument,
        OperandSite::CallableArgument,
        OperandSite::IndexBase,
        OperandSite::Ordering,
        OperandSite::Receiver,
        OperandSite::KeyedReceiver,
        OperandSite::StoreReceiver,
        OperandSite::StoreBase,
        OperandSite::StoreKey,
        OperandSite::TypeTest,
        OperandSite::Destructure,
        OperandSite::Spread,
    ];

    /// Whether the site is a store's, which `nvs-codegen`'s `borrowed_stores`
    /// test proves; every other site is `borrowed_reads`'s.
    #[must_use]
    pub fn is_store(self) -> bool {
        matches!(
            self,
            OperandSite::StoreReceiver | OperandSite::StoreBase | OperandSite::StoreKey
        )
    }
}

/// Who owns an operand once [`Lowering::borrowed_operand`] has judged it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OperandOwner {
    /// A fresh value this frame owns, such as a call's result.
    Fresh,
    /// A borrow the durable slot still owns, and nothing later can free it.
    Slot,
    /// A borrow a later operand could free: retained at its read, so this
    /// frame owns it like a fresh value.
    Held,
}

/// Where a borrowed read's storage lives, which decides what can free it.
enum ReadRoot<'s> {
    /// A property, a static property, or a staged target: storage code outside
    /// this frame can replace, so any operand that runs code can free it.
    Shared,
    /// A local, or an element chain rooted at one with no property in it:
    /// only an operand that writes this local can free it.
    Local(&'s str),
    /// A binding no expression can write, such as an anonymous function's
    /// self-name.
    Frame,
}

impl Lowering<'_> {
    /// Whether `e` reads storage some durable slot still owns, so a value
    /// taken from it needs a retain before anything else can own it too —
    /// [`super::is_aliasing_read`]'s syntactic judgment, plus the one case that
    /// judgment cannot make from syntax alone.
    ///
    /// `$obj->prop` *looks* like a slot read at every hooked and unhooked
    /// property alike, but a property with an `rule:classes/property-hooks` `get` hook is a
    /// **call**: its result is a fresh, already-owned value, exactly like any
    /// other call's, and retaining it would leak one reference per read. Only
    /// `nvs_types`' resolution can tell the two apart, which is why this is a
    /// method on the lowering rather than a free function over the AST —
    /// every retain decision in this file goes through it.
    ///
    /// The second case a syntactic judgment cannot make is the *base*: a slot
    /// is only durable if whatever holds it is. `$m->make()->name` reads a
    /// field of an object nothing else owns, so
    /// [`Lowering::lower_property_access`] retains the value it reads and
    /// releases the object underneath it — the whole expression is a fresh
    /// producer, exactly like the call inside it, and a consumer that
    /// retained it again would leak one reference per read. `$a["k"]->name`
    /// is still an aliasing read, because the base is.
    ///
    /// `$m->rows()["0"]` is the same shape over an array's element rather than
    /// an object's slot, and [`Lowering::lower_index`] answers it identically,
    /// so the recursion below covers both spellings of "reads a slot of
    /// something nothing else owns".
    ///
    /// An element read whose key can free its borrowed base is the third
    /// case: [`Lowering::lower_index`] holds the base while the key runs, so
    /// it retains the element and releases the base, exactly as it does for a
    /// fresh base ([`Lowering::index_base_held`]).
    ///
    /// A read that reports to `onPropertyGet` is the fourth: the observer can
    /// replace the property, so the read takes a reference of its own before
    /// the observer runs ([`Self::owned_property_read`]).
    ///
    /// A read that may call `initProperty` through a receiver it can replace
    /// is the fifth: the read holds that receiver and gives its value a
    /// reference of its own ([`Self::init_can_free`]).
    ///
    /// Private to this module, so no consumer judges a read without naming
    /// what follows it: [`Self::sole_operand_borrowed`] is the read with
    /// nothing lowered after it, and [`Self::borrowed_operand`] and
    /// [`Self::borrowed_arg`] judge the rest.
    fn aliasing_read(&self, e: &Expr) -> bool {
        // A staged sub-expression of an assignment target is a borrow of a
        // value this frame's own temporaries stack (or a durable slot) already
        // owns — see `Self::staged_targets`. It answers `true` whatever its
        // syntax was, which is what stops the second read of a rewritten
        // `$t = $t ⊕ e` releasing a receiver the first read still needs.
        if self.staged(e.span).is_some() {
            return true;
        }
        // Parentheses group and never change what an expression *is*
        // (`nvs_syntax::ast::Expr::unparenthesized`), so every question below
        // is asked of what they wrap: `($a)` aliases the local exactly as `$a`
        // does, and answering `false` here for one would make
        // `array<string> $b = ($a);` release the array twice. The staged
        // lookup runs on both spans because a rewritten target's staged
        // sub-expression is recorded under the span it was *written* with.
        let e = e.unparenthesized();
        if self.staged(e.span).is_some() {
            return true;
        }
        // `rule:types/anonymous-function-self-name`'s self-name reads the invoke's own receiver, a binding
        // this frame's `Env` holds for the whole body — so a call through it
        // borrows exactly as `$f(...)` borrows the local `$f`, and answering
        // `false` here would have the call release a receiver the rest of the
        // body still needs. Asked before the syntactic judgment because a bare
        // name is not one of its shapes, and only the checker's record tells
        // this one from the `E0319` every other bare name is.
        if matches!(
            self.exprs.lookup(e.span),
            Some(nvs_types::expr_table::ExprInfo::AnonFnSelf)
        ) {
            return true;
        }
        if !super::is_aliasing_read(&e.kind) {
            return false;
        }
        if self
            .exprs
            .lookup(e.span)
            .is_some_and(|record| self.owned_property_read(record, e.span))
        {
            return false;
        }
        // An erased or keyed read gives a reference its consumer owns, whether
        // a slot or a `get` hook gave the value (`nvs_runtime`'s
        // `nvs_object_slot_get`), so it is a fresh producer like a call.
        if matches!(
            self.exprs.lookup(e.span),
            Some(
                nvs_types::expr_table::ExprInfo::ShapeProperty { .. }
                    | nvs_types::expr_table::ExprInfo::KeyedProperty { .. }
            )
        ) {
            return false;
        }
        match &e.kind {
            ExprKind::PropertyAccess { object, .. } => {
                let object = object.expr();
                self.aliasing_read(&object) && !(self.finds_unset(e) && self.init_can_free(&object))
            }
            ExprKind::Index { base, index } => {
                self.aliasing_read(base)
                    && index
                        .as_deref()
                        .is_none_or(|key| !self.index_base_held(base, key))
            }
            _ => true,
        }
    }

    /// Whether the property read at `span`, recorded as `record`, gives a
    /// reference its consumer owns: a `get` hook's result, or a value whose
    /// read reports to `onPropertyGet`. A union's read is one on every arm
    /// where it is one on any ([`Lowering::lower_union_member`]).
    ///
    /// A silenced read ([`Lowering::silenced_gets`]) reports nothing, so it is
    /// asked about while it is still silenced, as the read was lowered.
    pub(crate) fn owned_property_read(
        &self,
        record: &nvs_types::expr_table::ExprInfo,
        span: nvs_diagnostics::Span,
    ) -> bool {
        use nvs_types::expr_table::ExprInfo;
        match record {
            ExprInfo::HookedProperty { get: Some(_), .. } => true,
            ExprInfo::HookedProperty { observer, .. } | ExprInfo::Property { observer, .. } => {
                observer.is_some() && !self.silenced_gets.contains(&span)
            }
            ExprInfo::UnionMember { arms } => arms
                .iter()
                .any(|(_, arm)| self.owned_property_read(arm, span)),
            _ => false,
        }
    }

    /// Whether reading the property `x` can call `initProperty` first: its slot
    /// may have no value yet
    /// (`rule:classes/late-init-initializes-on-the-first-read`), in one class
    /// of the union it reads through at least.
    pub(crate) fn finds_unset(&self, x: &Expr) -> bool {
        self.any_property_record(x, &|class, name| {
            self.exprs.read_may_find_unset(class, name)
        })
    }

    /// Whether the `initProperty` a read through `object` calls can free
    /// `object`: it is a borrow of storage outside this frame.
    ///
    /// The read then holds it until it has its value, and gives the value a
    /// reference of its own. A staged receiver needs no hold here, because
    /// [`Self::hold_store_receiver`] and [`Lowering::lower_union_member`] held
    /// it when they staged it.
    pub(crate) fn init_can_free(&self, object: &Expr) -> bool {
        self.staged(object.span).is_none()
            && self.staged(object.unparenthesized().span).is_none()
            && self.aliasing_read(object)
            && matches!(self.read_root(object), ReadRoot::Shared)
    }

    /// Whether `e`, the one operand its consumer reads, is a borrow of a
    /// durable slot ([`Self::aliasing_read`]).
    ///
    /// For a consumer that lowers nothing between this read and its use, so
    /// nothing can free the slot while the value is in flight.
    pub(crate) fn sole_operand_borrowed(&self, e: &Expr) -> bool {
        self.aliasing_read(e)
    }

    /// Who owns the operand `e`, lowered to `(v, ty)`, once the expressions in
    /// `later` are judged: [`Self::aliasing_read`], then [`Self::hold_borrowed`].
    ///
    /// A [`OperandOwner::Held`] operand has its retain emitted into `cur`, and
    /// the consumer stages it while `later` runs and treats it as fresh after.
    pub(crate) fn borrowed_operand(
        &mut self,
        site: OperandSite,
        e: &Expr,
        (v, ty): (ValueId, Ty),
        later: Later<'_>,
        cur: BlockId,
    ) -> OperandOwner {
        if !self.aliasing_read(e) {
            return OperandOwner::Fresh;
        }
        if !ty.is_refcounted() || self.hold_borrowed(site, e, v, later, cur) {
            return OperandOwner::Slot;
        }
        OperandOwner::Held
    }

    /// Whether the operand `e`, whose value `v` this frame borrows, stays a
    /// borrow once the expressions in `later` have run.
    ///
    /// `true` means nothing in `later` can free it, and the consumer reads the
    /// slot's own reference. `false` means one of them can: this emits the
    /// retain into `cur`, and the consumer stages `v` exactly as it stages a
    /// fresh value, so its sweep and every landing block release it.
    ///
    /// Asked only of a value the consumer already judged a borrow; every
    /// refcounted value is a pointer, so the retain is always well formed.
    pub(crate) fn hold_borrowed(
        &mut self,
        site: OperandSite,
        e: &Expr,
        v: ValueId,
        later: Later<'_>,
        cur: BlockId,
    ) -> bool {
        if later.is_empty() || !self.site_can_free(site, e, later) {
            return true;
        }
        self.emit_retain(cur, v);
        false
    }

    /// Whether an expression in `later` can free the operand `e` read at
    /// `site`. [`Self::later_can_free`] judges every site but a store's
    /// receiver.
    ///
    /// A receiver rooted at a local is freed only by a later operand that
    /// writes the local. A move cannot free it: the store reads the receiver
    /// after `later` runs, so the ownership pass keeps it live across them.
    /// So `$this->o = $this->o . $x` holds no extra reference to `$this`.
    fn site_can_free(&self, site: OperandSite, e: &Expr, later: Later<'_>) -> bool {
        match (site, self.read_root(e)) {
            (OperandSite::StoreReceiver | OperandSite::StoreBase, ReadRoot::Local(name)) => {
                later.iter().any(|x| self.writes_local(x, name))
            }
            _ => self.later_can_free(e, later),
        }
    }

    /// Whether lowering the plain read `e` again after `later` has run can give
    /// another value: `later` can write a slot on its path, an inner key's
    /// included. `$names[$o->k]` is rooted at a local, and `later` can still
    /// replace `$o->k`.
    pub(crate) fn reread_can_differ(&self, e: &Expr, later: Later<'_>) -> bool {
        if later.is_empty() || self.staged(e.span).is_some() {
            return false;
        }
        let e = e.unparenthesized();
        self.site_can_free(OperandSite::StoreBase, e, later)
            || match &e.kind {
                ExprKind::Index { base, index } => {
                    self.reread_can_differ(base, later)
                        || index
                            .as_deref()
                            .is_some_and(|key| self.reread_can_differ(key, later))
                }
                ExprKind::PropertyAccess { object, .. } => {
                    self.reread_can_differ(&object.expr(), later)
                }
                _ => false,
            }
    }

    /// The `aliasing` answer [`Self::account_for_arg`] takes for the argument
    /// `e`, lowered to `(v, ty)` and followed by the arguments in `later`.
    ///
    /// A transferred argument is retained as soon as it is read, so it needs
    /// no hold. A borrowed one is held by [`Self::hold_borrowed`] when a later
    /// argument can free it, and is then accounted as a fresh value.
    pub(crate) fn borrowed_arg(
        &mut self,
        site: OperandSite,
        e: &Expr,
        (v, ty): (ValueId, Ty),
        ownership: ArgOwnership,
        later: Later<'_>,
        cur: BlockId,
    ) -> bool {
        if !self.aliasing_read(e) {
            return false;
        }
        if ownership == ArgOwnership::Transferred || !ty.is_refcounted() {
            return true;
        }
        self.hold_borrowed(site, e, v, later, cur)
    }

    /// Stages the subject `e` of a `...`, lowered to `(v, ty)`, where this
    /// frame owns a reference to it: a fresh value, or a borrow the copy can
    /// free.
    ///
    /// `replaces` is whether the array under construction may have an entry
    /// at a key that is not an integer. The copy then replaces it, and its
    /// release may run a `finally` that writes the storage `e` was read from.
    /// With no such entry the copy releases nothing, and the borrow is free.
    pub(crate) fn stage_spread_subject(
        &mut self,
        e: &Expr,
        (v, ty): (ValueId, Ty),
        replaces: bool,
        cur: BlockId,
    ) {
        let later = Later::NONE.then_code(replaces);
        let owner = self.borrowed_operand(OperandSite::Spread, e, (v, ty), later, cur);
        if ty.is_refcounted() && owner != OperandOwner::Slot {
            self.own_temporary(v);
        }
    }

    /// Holds the receiver of the slot a store writes while `later` runs, and
    /// stages it, so the store reads and writes the object it began with.
    ///
    /// `target` is the store's target: `$o->p`, or an element path whose root
    /// is `$o->arr`. The receiver is `$o`. It is lowered and retained here only
    /// when it is a borrow a later operand can free, and is then this frame's
    /// temporary: the caller's `temporaries_mark` and `staged_mark` bracket
    /// releases and unstages it. Every other receiver is left to be lowered
    /// where the store reads it, which costs nothing.
    ///
    /// A root property that may have no value yet is read by the store itself,
    /// and that read can call `initProperty`, so it counts as later code.
    pub(crate) fn hold_store_receiver(
        &mut self,
        site: OperandSite,
        target: &Expr,
        later: Later<'_>,
        env: &mut super::Env,
        cur: &mut BlockId,
    ) {
        let mut root = target.unparenthesized();
        while let ExprKind::Index { base, .. } = &root.kind {
            root = base.unparenthesized();
        }
        let ExprKind::PropertyAccess {
            object,
            nullsafe: false,
            ..
        } = &root.kind
        else {
            return;
        };
        let object = object.expr();
        let object: &Expr = &object;
        let later = later.then_code(self.finds_unset(root));
        if later.is_empty()
            || self.staged(object.span).is_some()
            || !self.aliasing_read(object)
            || !self.site_can_free(site, object, later)
        {
            return;
        }
        let (v, ty) = self.lower_expr(object, None, env, cur);
        if ty.is_refcounted() && !self.hold_borrowed(site, object, v, later, *cur) {
            self.own_temporary(v);
        }
        self.stage(object.span, v, ty);
    }

    /// [`Self::emit_fallible`] for a call that only reads `operand`, lowered to
    /// `(v, from)`, and gives a value with a reference of its own. An operand no
    /// slot owns is staged while the call is emitted, so it is released on the
    /// edge a throw takes and on the normal one.
    pub(crate) fn emit_reading(
        &mut self,
        operand: &Expr,
        (v, from): (ValueId, Ty),
        b: BlockId,
        ty: Ty,
        kind: InstKind,
        env: &Env,
    ) -> (ValueId, Ty) {
        let mark = self.temporaries_mark();
        let borrowed = self.sole_operand_borrowed(operand);
        self.account_for_arg(v, from, ArgOwnership::Borrowed, borrowed, b);
        let out = self.emit_fallible(b, ty, kind, env);
        self.release_temporaries_since(mark, b);
        out
    }

    /// Holds the key `e` of an element store, lowered to `(v, ty)` with its
    /// `aliasing` answer, while `later` runs: the later keys and the value.
    /// Gives the `aliasing` answer the store uses from then on.
    ///
    /// A held key becomes this frame's temporary and is released with the
    /// store's other temporaries, on the edge a throw in `later` takes too.
    /// Its answer is `true`, so the store still retains the reference the array
    /// keeps.
    ///
    /// A fresh key is held only where `later` can throw ([`Self::can_throw`]),
    /// as any code [`Later::then_code`] names can. A string literal is not: it
    /// has no reference to lose.
    ///
    /// **What it spends:** one retain and one release for a fresh key beside a
    /// value that runs code, and no memory.
    #[must_use]
    pub(crate) fn hold_store_key(
        &mut self,
        e: &Expr,
        (v, ty, aliasing): (ValueId, Ty, bool),
        later: Later<'_>,
        cur: BlockId,
    ) -> bool {
        if !ty.is_refcounted() {
            return aliasing;
        }
        let held = if aliasing {
            !self.hold_borrowed(OperandSite::StoreKey, e, v, later, cur)
        } else {
            !matches!(e.unparenthesized().kind, ExprKind::Str(_))
                && (later.runs_code || later.iter().any(|x| self.can_throw(x)))
        };
        if held {
            self.own_temporary(v);
        }
        aliasing || held
    }

    /// Whether the borrowed base of `base[key]` is held while `key` runs.
    ///
    /// [`Self::lower_index`] holds it through [`Self::hold_borrowed`], whose
    /// answer is this one, and [`Self::aliasing_read`] reads it to call such
    /// an element read a fresh producer: the element is retained before the
    /// held base is released. Every index base is an array or a tag, so it is
    /// always refcounted and the two never disagree.
    pub(crate) fn index_base_held(&self, base: &Expr, key: &Expr) -> bool {
        self.later_can_free(base, Later::exprs(&[key]))
    }

    /// Whether converting `e`, lowered to `ty`, to a `string` can run program
    /// code: a `toString` the static class resolves to, or the one
    /// `nvs_runtime::stringify` finds on the runtime class of an `object` or
    /// a union. A `Core` class renders in native code and runs none.
    ///
    /// [`Self::is_inert`] judges syntax and calls `$o` inert, so a join asks
    /// this once each piece is lowered, before its conversion runs.
    pub(crate) fn conversion_runs_code(&self, e: &Expr, ty: Ty) -> bool {
        match ty {
            Ty::Tagged => true,
            Ty::Object => self
                .exprs
                .to_string_call(e.span)
                .is_none_or(|call| nvs_types::core_symbol_of(&call.class, &call.method).is_none()),
            _ => false,
        }
    }

    /// [`Self::conversion_runs_code`] for the right side `e` of a `.=`, asked
    /// before it is lowered: the target's receiver and keys are held before it
    /// runs. A form whose representation is not known here gives `true`, and
    /// each of those runs code as an expression already.
    pub(crate) fn suffix_runs_code(&self, e: &Expr, env: &Env) -> bool {
        use nvs_types::expr_table::ExprInfo;
        let read = e.unparenthesized();
        let ty = match &read.kind {
            ExprKind::Null
            | ExprKind::Bool(_)
            | ExprKind::Int(_)
            | ExprKind::Float(_)
            | ExprKind::Duration(_)
            | ExprKind::Str(_) => return false,
            // An `inout` variable is bound to a slot, whose value's
            // representation is not the binding's.
            ExprKind::Variable(span) => env
                .get(strip_sigil(span_text(self.src, *span)))
                .map(|&(_, ty)| ty)
                .filter(|ty| *ty != Ty::Ref),
            ExprKind::PropertyAccess { .. }
            | ExprKind::StaticPropertyAccess { .. }
            | ExprKind::Index { .. } => match self.exprs.lookup(read.span) {
                Some(
                    ExprInfo::Property { ty, .. }
                    | ExprInfo::StaticProperty { ty, .. }
                    | ExprInfo::Index { elem_ty: ty, .. },
                ) => Some(super::erase_checked_ty(*ty, self.checked_types)),
                _ => None,
            },
            _ => None,
        };
        ty.is_none_or(|ty| self.conversion_runs_code(e, ty))
    }

    /// Holds every borrowed `string` piece a join has already read, before a
    /// later piece's conversion runs a `toString` that could free it
    /// ([`Self::conversion_runs_code`]).
    ///
    /// Each pair is a piece and whether nothing is staged for it. A held
    /// piece is retained, staged on [`Self::owned_temporaries`] and reported
    /// as staged, so the join's sweep and every landing block release it. A
    /// held leading piece records its slot in `leading`, so the join hands
    /// that reference to `Concat` as it does for a fresh leading piece.
    ///
    /// **What it spends:** one non-atomic increment and one decrement per
    /// borrowed piece, only in a join with an `object` or union piece after it.
    pub(crate) fn hold_earlier_pieces(
        &mut self,
        pieces: &mut [(crate::ir::ConcatPart, bool)],
        leading: &mut Option<usize>,
        cur: BlockId,
    ) {
        use crate::ir::PartKind;
        for (i, (part, borrowed)) in pieces.iter_mut().enumerate() {
            if !*borrowed || !matches!(part.kind, PartKind::Str | PartKind::HtmlText) {
                continue;
            }
            self.emit_retain(cur, part.value);
            if i == 0 {
                *leading = Some(self.temporaries_mark());
            }
            self.own_temporary(part.value);
            *borrowed = false;
        }
    }

    /// Whether an expression in `later` can free the storage `e` reads.
    ///
    /// A read rooted at a local is freed by a later operand that writes the
    /// local, and by one that is not inert and names it. The second is a move:
    /// the ownership pass moves a local passed by value, spread, joined or
    /// handed to a `Core` member when nothing reads it again, and the callee
    /// may free the array the earlier read borrowed from.
    ///
    /// Two locals bound to one value are one value to that pass, so a later
    /// operand that names either can move it ([`Self::record_shared_names`]).
    fn later_can_free(&self, e: &Expr, later: Later<'_>) -> bool {
        match self.read_root(e) {
            ReadRoot::Shared => later.runs_code || later.iter().any(|x| !self.is_inert(x)),
            ReadRoot::Local(name) => later.iter().any(|x| {
                self.writes_local(x, name)
                    || (!self.is_inert(x)
                        && (self.names_local(x, name)
                            || self
                                .shared_with(name)
                                .iter()
                                .any(|other| self.names_local(x, other))))
            }),
            ReadRoot::Frame => false,
        }
    }

    /// Records that `name` is about to be bound to `v`, which every local in
    /// `env` that already has it then shares.
    ///
    /// The groups only grow, and one is for the whole function, so a name
    /// bound to another value since stays in its group. That only adds a
    /// retain. An operand that adds a name to the group of `$a` names a local
    /// of that group itself, so the answer of [`Self::later_can_free`] is the
    /// same before and after that operand is lowered.
    ///
    /// **What it spends:** one walk over the bound locals per refcounted bind
    /// while compiling, and nothing per request.
    pub(crate) fn record_shared_names(&mut self, env: &Env, name: &str, v: ValueId) {
        for (other, &(bound, _)) in env {
            if bound != v || &**other == name {
                continue;
            }
            let mut group = vec![super::local_name(name), other.clone()];
            self.shared_names.retain_mut(|names| {
                let meets = names.iter().any(|n| group.contains(n));
                if meets {
                    for n in names.drain(..) {
                        if !group.contains(&n) {
                            group.push(n);
                        }
                    }
                }
                !meets
            });
            self.shared_names.push(group);
        }
    }

    /// The locals that share a value with `name` somewhere in this function,
    /// `name` included, or none.
    fn shared_with(&self, name: &str) -> &[std::rc::Rc<str>] {
        self.shared_names
            .iter()
            .find(|names| names.iter().any(|n| &**n == name))
            .map_or(&[], Vec::as_slice)
    }

    /// Whether the source of `x` names the local `name` anywhere inside it,
    /// an anonymous function's capture and an interpolated hole included.
    ///
    /// It scans the text, so a `$name` inside a single-quoted string also
    /// counts. That only adds a retain, and the scan needs no list of
    /// expression kinds that a new kind could miss.
    fn names_local(&self, x: &Expr, name: &str) -> bool {
        let text = span_text(self.src, x.span).as_bytes();
        let name = name.as_bytes();
        let ident = |b: u8| b == b'_' || b.is_ascii_alphanumeric() || b >= 0x80;
        text.iter().enumerate().any(|(i, &b)| {
            b == b'$'
                && text[i + 1..].starts_with(name)
                && text
                    .get(i + 1 + name.len())
                    .is_none_or(|&next| !ident(next))
        })
    }

    fn read_root(&self, e: &Expr) -> ReadRoot<'_> {
        if self.staged(e.span).is_some() {
            return ReadRoot::Shared;
        }
        let e = e.unparenthesized();
        if self.staged(e.span).is_some() {
            return ReadRoot::Shared;
        }
        match &e.kind {
            ExprKind::Variable(span) => ReadRoot::Local(strip_sigil(span_text(self.src, *span))),
            ExprKind::Index { base, .. } => self.read_root(base),
            ExprKind::PropertyAccess { .. } | ExprKind::StaticPropertyAccess { .. } => {
                ReadRoot::Shared
            }
            _ if matches!(
                self.exprs.lookup(e.span),
                Some(nvs_types::expr_table::ExprInfo::AnonFnSelf)
            ) =>
            {
                ReadRoot::Frame
            }
            // Any other borrow is judged as shared storage: the safe answer.
            _ => ReadRoot::Shared,
        }
    }

    /// Whether `x` writes the local `name`: an assignment, a compound
    /// assignment, `++`, `--` or an `inout` argument anywhere inside it.
    /// [`Self::collect_reassigned_in_expr`] is the one scan for that, and the
    /// loop header's phis read the same answer.
    pub(crate) fn writes_local(&self, x: &Expr, name: &str) -> bool {
        let mut seen = FxHashSet::default();
        let mut out = Vec::new();
        self.collect_reassigned_in_expr(x, &mut seen, &mut out);
        out.iter().any(|n| n == name)
    }

    /// Whether `test` holds for the declaring class and the name of the
    /// property `x` reads, or for one class of the union it reads through.
    fn any_property_record(&self, x: &Expr, test: &dyn Fn(&str, &str) -> bool) -> bool {
        use nvs_types::expr_table::ExprInfo;
        let of = |record: &ExprInfo| match record {
            ExprInfo::Property { class, name, .. }
            | ExprInfo::HookedProperty { class, name, .. } => test(&class.shared(), name),
            _ => false,
        };
        match self.exprs.lookup(x.span) {
            Some(ExprInfo::UnionMember { arms }) => arms.iter().any(|(_, arm)| of(arm)),
            Some(record) => of(record),
            None => false,
        }
    }

    /// Whether lowering `x` can throw. That is every expression that is not
    /// inert ([`Self::is_inert`]), and of the inert ones an element read, whose
    /// key may be absent, and a property read through an object that may be
    /// revoked (`rule:classes/revocable-objects`).
    fn can_throw(&self, x: &Expr) -> bool {
        if self.staged(x.span).is_some() {
            return false;
        }
        match &x.kind {
            ExprKind::Paren(inner) => self.can_throw(inner),
            ExprKind::Index { .. } => true,
            ExprKind::PropertyAccess { object, .. } => {
                !self.is_inert(x)
                    || self.can_throw(&object.expr())
                    || self.any_property_record(x, &|class, _| {
                        self.exprs.may_be_revocable_class(class)
                    })
            }
            _ => !self.is_inert(x),
        }
    }

    /// Whether lowering `x` can run no program code and write no storage, so
    /// that no borrowed read before it can be freed while it runs.
    ///
    /// A staged expression, a literal, a local, and a plain read of a property, a static property
    /// or an element whose base and key are themselves inert. A property with
    /// a `get` hook or an observer runs a call, which [`Self::aliasing_read`]
    /// already tells apart, and a slot with no value yet runs `initProperty`
    /// (`rule:classes/late-init-initializes-on-the-first-read`). Every other kind is listed with the answer `false`, and the
    /// last arm is the `#[non_exhaustive]` tax: a kind added to `nvs-syntax`
    /// is judged able to run code until somebody lists it here.
    pub(crate) fn is_inert(&self, x: &Expr) -> bool {
        // A staged expression was evaluated before the target that names it,
        // and lowering it again reads the staged value and runs nothing.
        if self.staged(x.span).is_some() {
            return true;
        }
        match &x.kind {
            ExprKind::Null
            | ExprKind::Bool(_)
            | ExprKind::Int(_)
            | ExprKind::Float(_)
            | ExprKind::Duration(_)
            | ExprKind::Str(_)
            | ExprKind::Variable(_) => true,
            ExprKind::Paren(inner) => self.is_inert(inner),
            ExprKind::PropertyAccess { object, .. } => {
                self.aliasing_read(x) && self.is_inert(&object.expr()) && !self.finds_unset(x)
            }
            ExprKind::StaticPropertyAccess { .. } => self.aliasing_read(x),
            ExprKind::Index {
                base,
                index: Some(key),
            } => self.aliasing_read(x) && self.is_inert(base) && self.is_inert(key),
            ExprKind::Index { index: None, .. }
            | ExprKind::Interpolated(_)
            | ExprKind::HtmlTemplate(_)
            | ExprKind::ConstFetch(_)
            | ExprKind::SelfExpr
            | ExprKind::StaticExpr
            | ExprKind::ParentExpr
            | ExprKind::ArrayLiteral(_)
            | ExprKind::Unary { .. }
            | ExprKind::PreIncDec { .. }
            | ExprKind::PostIncDec { .. }
            | ExprKind::Binary { .. }
            | ExprKind::Assign { .. }
            | ExprKind::Ternary(_)
            | ExprKind::Conversion { .. }
            | ExprKind::TypeTest { .. }
            | ExprKind::Call { .. }
            | ExprKind::MethodCall { .. }
            | ExprKind::StaticCall { .. }
            | ExprKind::ClassConstAccess { .. }
            | ExprKind::ClassNameConst { .. }
            | ExprKind::New { .. }
            | ExprKind::Clone(_)
            | ExprKind::Fn(_)
            | ExprKind::Match { .. }
            | ExprKind::Catch { .. }
            | ExprKind::Yield { .. }
            | ExprKind::YieldFrom(_)
            | ExprKind::Print(_)
            | ExprKind::Throw(_)
            | ExprKind::Isset(_)
            | ExprKind::IsInit(_)
            | ExprKind::Empty(_)
            | ExprKind::Exit(_)
            | ExprKind::SpawnScript { .. }
            | ExprKind::Await(_)
            | ExprKind::Require { .. }
            | ExprKind::AnonObject(_)
            | ExprKind::Error(_) => false,
            _ => false,
        }
    }

    /// The arguments the pieces in `rest` lower, in the order they lower them:
    /// what a `Core\Str::format` argument is read after.
    pub(crate) fn later_format_arguments<'e>(
        rest: &[FormatPiece],
        args: &'e [Arg],
    ) -> Vec<&'e Expr> {
        rest.iter()
            .filter_map(|piece| match piece {
                FormatPiece::Text(_) => None,
                FormatPiece::Argument(argument)
                | FormatPiece::Integer { argument, .. }
                | FormatPiece::Converted { argument, .. }
                | FormatPiece::Rendered { argument, .. } => args.get(*argument),
            })
            .map(|arg| &arg.value)
            .collect()
    }

    /// The expressions of `parts` from index `from` on: the holes a string's
    /// earlier hole is read after.
    pub(crate) fn later_holes(parts: &[StringPart], from: usize) -> Later<'_> {
        Later::holes(parts.get(from..).unwrap_or_default())
    }

    /// The written arguments of `args`, in the order they lower: what a
    /// receiver is read after. A method reference writes none.
    pub(crate) fn call_arg_exprs(args: &CallArgs) -> Later<'_> {
        match args {
            CallArgs::List(list) => Later::args(list),
            CallArgs::MethodRef => Later::NONE,
        }
    }
}
