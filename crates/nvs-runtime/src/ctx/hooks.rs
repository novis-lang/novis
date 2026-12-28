//! The user code a limit, an uncaught throw, a shutdown or the request's end
//! runs.
//!
//! The callables a context holds for the length of one request:
//! `rule:errors/handler-script`'s limit handler,
//! its uncaught handler, `Core\Signal::onShutdown`'s handler, the exit hooks a
//! program registers, and
//! `rule:concurrency/after-response-outlives-the-connection`'s
//! deferred work.
//!
//! They share a shape, which is why they share a file: each runs *after*
//! something outside the program's control has happened, so each is entered
//! from a place the program did not write, and each has to answer what happens
//! when the handler itself breaches. [`Ctx::run_limit_handler`] and
//! [`Ctx::abandon_exit_hook`] are the two places that answer it.
//!
//! [`Ctx::run_shutdown_handler`] is the one of them that is not a failure: the
//! request keeps running afterwards, so it widens no ceiling and reserves
//! nothing, and what it costs comes out of the budget the request still has.

use super::*;

impl Ctx {
    /// Takes ownership of the callable `Core\Fatal::onLimit` registered —
    /// `rule:errors/on-limit`'s
    /// tier 1.
    ///
    /// **Last registration wins, and there is no unregister but the request
    /// ending.** The rule gives the tier one handler, not a chain: a ladder whose
    /// first rung ran an unbounded list of handlers out of one reserved slice
    /// would have to decide what a second handler sees after the first
    /// exhausted it, and "zero retries" is `rule:errors/escalation-ladder`'s answer to every such
    /// question. So a second call releases the first callable here, which is
    /// also what makes this the one place with both the reference and the
    /// request's lifetime in hand.
    ///
    /// The caller passes an **owned** reference; every `Core` helper's
    /// arguments are borrowed from the call frame, so the one in
    /// `nvs_stdlib::fatal` retains before it calls this.
    #[expect(
        unsafe_code,
        reason = "this context owned the reference it is replacing, having \
                  been handed it by exactly one earlier call"
    )]
    pub fn set_limit_handler(&mut self, handler: Value) {
        let previous = std::mem::replace(&mut self.limit_handler, handler);
        // SAFETY: `limit_handler` holds one owned reference or null, and
        // nothing else points at it — the field is private and handed out only
        // by the borrowing accessor below.
        unsafe { previous.release() };
    }

    /// The registered handler, **borrowed** — `null` when nothing registered
    /// one, which is every request that never called `Core\Fatal::onLimit`.
    ///
    /// No reference is handed over, exactly as [`Self::isolate_argument`] hands
    /// none over. The ladder calls through this rather than taking the value,
    /// because a breach does not end the registration: it is the request ending
    /// that does.
    #[must_use]
    pub fn limit_handler(&self) -> Value {
        self.limit_handler
    }

    /// The first limit that stopped this request, and `None` while none has.
    ///
    /// Recorded by [`Self::run_limit_handler`], which every breach passes
    /// through whether or not a handler is registered, and read once the
    /// request has ended: the completion carries it
    /// ([`crate::host::Failure::limit`]) to a door that may run the gate's
    /// `failed` in a fresh isolate.
    #[must_use]
    pub fn limit_reached(&self) -> Option<Limit> {
        self.limit_reached
    }

    /// Whether a member's boundary contained a panic in this request, which stopped it with a
    /// `FATAL`. A recorded request files it as a `fault` event (`crate::spool::FaultCause::of`).
    #[must_use]
    pub fn panicked(&self) -> bool {
        self.panicked
    }

    /// Notes that a member's boundary contained a panic in this request.
    pub(crate) fn note_panic(&mut self) {
        self.panicked = true;
    }

    /// Whether this request registered a tier-1 handler at all.
    ///
    /// The question the ladder asks first, and the reason it is a method rather
    /// than a comparison at each call site: a `null` slot is the encoding of
    /// "none", and nothing outside this file should know that.
    #[must_use]
    pub fn has_limit_handler(&self) -> bool {
        self.limit_handler.tag() != Some(crate::Tag::Null)
    }

    /// Takes ownership of the callable `Core\Fatal::onUncaughtThrow` registered
    /// — `rule:errors/on-uncaught-throw`'s
    /// tier 2.
    ///
    /// [`Self::set_limit_handler`]'s contract exactly, and deliberately: last
    /// registration wins, there is no unregister but the request ending, and
    /// the caller passes an **owned** reference because a `Core` helper's
    /// arguments are borrowed from a call frame this one outlives. The two
    /// tiers differ in what fires them and in what the handler is handed, never
    /// in how a registration is held.
    #[expect(
        unsafe_code,
        reason = "this context owned the reference it is replacing, having \
                  been handed it by exactly one earlier call"
    )]
    pub fn set_uncaught_handler(&mut self, handler: Value) {
        let previous = std::mem::replace(&mut self.uncaught_handler, handler);
        // SAFETY: `uncaught_handler` holds one owned reference or null, and
        // nothing else points at it — the field is private and never handed
        // out, since the only reader is `Self::run_uncaught_handler`.
        unsafe { previous.release() };
    }

    /// Whether this request registered a tier-2 handler at all.
    ///
    /// [`Self::has_limit_handler`]'s reason for being a method rather than a
    /// comparison: a `null` slot is the encoding of "none", and nothing outside
    /// this file should know that.
    #[must_use]
    pub fn has_uncaught_handler(&self) -> bool {
        self.uncaught_handler.tag() != Some(crate::Tag::Null)
    }

    /// Runs `rule:errors/on-uncaught-throw`'s
    /// tier 2 over `thrown`, if this request registered one.
    ///
    /// **The handler is handed the real exception object**, not a report built
    /// from it, which is the one way this differs from
    /// [`Self::run_limit_handler`]'s array. The rule says why: this is the request's
    /// own root rather than an isolate boundary
    /// `rule:security/isolate-shares-nothing` has to
    /// copy across, so the object the program threw is still the object it
    /// threw, with its own class, message and backtrace reachable by the
    /// ordinary members. A handler declaring no parameter still runs, for
    /// [`Self::run_limit_handler`]'s reason.
    ///
    /// **No ceiling moves.** Tier 2 has no reserved slice — see
    /// [`Self::uncaught_handler`] — so a request that reached the root with its
    /// budget nearly spent runs this handler out of what is left, and a handler
    /// that exhausts it breaches like any other code.
    ///
    /// **The registration is taken out of the slot on the way in**, exactly as
    /// [`Self::run_limit_handler`] takes tier 1's: that is the whole of "zero
    /// retries" here too, since a handler that throws reaches an isolate root
    /// of its own inside [`crate::script`] and would otherwise find itself.
    ///
    /// Whatever the handler leaves behind is dropped, and a throw or a fault of
    /// its own is abandoned where it stands — `rule:errors/escalation-ladder`
    /// retries no tier, so it drops to tier 3
    /// (`rule:errors/handler-script`), and what tier 3 is handed is still the throw that got here. The
    /// pending status is cleared for that reason: the request reports the
    /// failure that reached the root, never the one its reporter had.
    ///
    /// **Running does not suppress the tiers below.** `rule:errors/handler-script` is the shared
    /// catch-all and the floor beneath it is `rule:errors/log-write`'s record of a request that
    /// died, so an operator's pipeline does not lose one because the
    /// application registered a handler — which is also how tier 1 already
    /// behaves, since every caller of [`Self::run_limit_handler`] records its
    /// breach afterwards regardless.
    #[expect(
        unsafe_code,
        reason = "this context owned the reference it just took out of the \
                  slot, and owns the answer the call produced"
    )]
    pub fn run_uncaught_handler(&mut self, thrown: &Thrown) {
        if !self.has_uncaught_handler() {
            return;
        }
        // `Value::default()` is the null this leaves behind, which is the
        // encoding of "nothing registered" `Self::has_uncaught_handler` reads.
        let handler = std::mem::take(&mut self.uncaught_handler);
        // Borrowed: the reference keeping the object alive across the call is
        // the caller's `Thrown`, and `crate::call_callable` takes one of its own
        // for the callee to release.
        let answer = crate::call_callable(self, handler, &[thrown.as_value()]);
        // Zero retries, and the failure the request reports is the one that
        // reached the root — so a handler's own throw ends here rather than
        // travelling on as this request's status.
        // The error is freed as it is, because a copy of its message has no use.
        drop(self.pending.take());
        // SAFETY: the slot held one owned reference, which this frame now
        // holds. An `Ok` answer is a fresh value this frame owns, and releasing
        // a `null` — which is what a `void` callable returns — is a no-op. The
        // exception itself is not released here: this frame never owned a
        // reference to it.
        unsafe {
            if let Ok(answer) = answer {
                answer.release();
            }
            handler.release();
        }
    }

    /// Appends `hook` to
    /// `rule:observability/script-on-exit`
    /// 's end-of-script queue — what `Core\Script::onExit` does, which is
    /// register and run nothing.
    ///
    /// The caller passes an **owned** reference, exactly as
    /// [`Self::set_limit_handler`] takes one and for the same reason: a `Core`
    /// helper's arguments are borrowed from a call frame this registration
    /// outlives. Nothing is replaced — see [`Self::exit_hooks`] for why a queue
    /// rather than a slot, and [`Self::run_exit_hooks`] for what a registration
    /// made *during* the drain joins.
    ///
    /// A hook the memory limit has no room for is released, and the request ends
    /// at its next poll ([`crate::budget::push_asked`]).
    pub fn push_exit_hook(&mut self, hook: Value) {
        if let Err(hook) = crate::budget::push_asked(&mut self.exit_hooks, hook) {
            #[expect(unsafe_code, reason = "the caller handed this function the reference")]
            unsafe {
                hook.release();
            }
        }
    }

    /// How many hooks the end-of-script queue holds — what a test asserts a
    /// registration against, and the reason [`Self::exit_hooks`] is private.
    #[must_use]
    pub fn exit_hook_count(&self) -> usize {
        self.exit_hooks.len()
    }

    /// Whether the queue has already had its one drain — `rule:observability/three-endings-fire-the-exit-queue`.
    #[must_use]
    pub fn exit_hooks_drained(&self) -> bool {
        self.exit_hooks_drained
    }

    /// Runs the end-of-script queue FIFO, handing each hook `report` — `rule:observability/three-endings-fire-the-exit-queue` and `rule:observability/a-hook-observes-and-never-steers`
    /// .
    ///
    /// **Which endings reach here is not this method's question.**
    /// `rule:observability/a-fatal-and-a-cancellation-run-no-exit-hook`'s `FATAL`
    /// and cancellation never fire the queue, and the one place that decides is
    /// `nvs_stdlib::script::run_exit_hooks`, which is also where the report is
    /// built — a `Core` instance is that crate's to lay out. This end owns the
    /// queue and its ordering rules, and nothing else.
    ///
    /// **Once.** A second call runs nothing, however it is reached:
    /// `rule:observability/three-endings-fire-the-exit-queue` says the
    /// queue runs at most once per script, and a drain that reached an ending
    /// twice would be a second ending the report was never fixed for.
    ///
    /// **A hook registered by a hook joins the tail of the same drain**, which
    /// is why this walks by index instead of taking the vec:
    /// `rule:observability/a-hook-observes-and-never-steers` names that
    /// case, and a queue drained into a local would silently drop it.
    ///
    /// `report` is **borrowed** — the caller keeps the only reference and every
    /// hook is handed the same object, so all of them observe one report rather
    /// than one each.
    ///
    /// Whatever a hook answers is dropped, and a hook that fails is abandoned
    /// where it stands with the queue continuing — [`Self::abandon_exit_hook`]
    /// is the home of that rule's failure readings.
    #[expect(
        unsafe_code,
        reason = "the queue owns one reference per registration and this is the \
                  frame that gives every one of them back, plus whatever each \
                  hook answered"
    )]
    pub fn run_exit_hooks(&mut self, report: Value) {
        if self.exit_hooks_drained {
            return;
        }
        self.exit_hooks_drained = true;
        let ending_status = self.exit_code();
        let mut index = 0;
        while index < self.exit_hooks.len() {
            let hook = self.exit_hooks[index];
            index += 1;
            match crate::call_callable(self, hook, &[report]) {
                // SAFETY: an `Ok` answer is a fresh value this frame owns, and
                // releasing the `null` a `void` callable answers is a no-op.
                Ok(answer) => unsafe { answer.release() },
                Err(fault) => {
                    // An `exit` writes the status it names before it unwinds,
                    // so the refusal puts back the one the ending was fixed
                    // with; otherwise the process would exit with the hook's.
                    if matches!(fault, crate::Fault::Pending(status) if status == crate::EXITED) {
                        self.set_exit_code(ending_status);
                    }
                    if !self.abandon_exit_hook(&fault) {
                        break;
                    }
                }
            }
        }
        // SAFETY: the queue holds exactly one reference per registration and
        // nothing else points at it — the hooks are the caller's only through
        // `Self::push_exit_hook`, which hands its reference over.
        for hook in std::mem::take(&mut self.exit_hooks) {
            unsafe { hook.release() };
        }
    }

    /// Reports one failed exit hook and answers whether the drain continues —
    /// `rule:observability/a-hook-observes-and-never-steers`.
    ///
    /// The readings that rule gives, and only the last stops the queue:
    ///
    /// - **A throw** is written to the same record `Core\Log` writes, through
    ///   [`crate::floor`], and abandoned — the rule's "logged with the request's
    ///   trace id rather than swallowed", which is
    ///   `rule:concurrency/nothing-is-still-running-when-a-call-returns`
    ///   's rule for a second throw and [`crate::deferred`]'s reading of it
    ///   for after-response work.
    /// - **An `exit`** is the rule's refusal: a hook that could end the script would
    ///   suppress every hook behind it, so the status it named is dropped and
    ///   the `RuntimeError` that section names is reported in its place.
    /// - **A `Core\Script::finish()`** is that refusal for the same reason and
    ///   with more to suppress: the ending is already fixed, and the queue *is*
    ///   what a finish delays the end of, so a hook allowed to raise the marker
    ///   would cut short the very drain it is running inside. It arrives as a
    ///   throw rather than as a status of its own — [`crate::is_finish`] is what
    ///   separates the two — and leaves the same `RuntimeError` behind.
    /// - **A `FATAL`** is the one that stops the drain. The rule's last sentence: a
    ///   limit breach inside a hook is a `FATAL` like any other, the ladder
    ///   takes over and the rest of the queue never runs — so the pending state
    ///   is left as the breach recorded it and marked as a `FATAL`, which
    ///   [`Self::stopped_at_its_end`] reads after the drain.
    fn abandon_exit_hook(&mut self, fault: &crate::Fault) -> bool {
        match fault {
            crate::Fault::Pending(status) if *status == crate::FATAL => {
                self.mark_pending_fatal();
                return false;
            }
            crate::Fault::Pending(status) if *status == crate::EXITED => self.set_pending(
                "`exit` inside a `Core\\Script::onExit` hook: a hook observes the ending it was \
                 given and cannot choose another",
            ),
            crate::Fault::Pending(status)
                if *status == crate::THROWN
                    && self
                        .pending_class()
                        .as_deref()
                        .is_some_and(crate::is_finish) =>
            {
                // The marker is released here rather than left for the take
                // below: `set_pending` overwrites the slot and releases nothing
                // it displaces, so the object the hook raised would otherwise
                // outlive every reference to it.
                drop(self.take_thrown());
                self.set_pending(
                    "`Core\\Script::finish()` inside a `Core\\Script::onExit` hook: a hook \
                     observes the ending it was given and cannot choose another",
                );
            }
            // The callee already recorded what failed; that is the whole of what
            // this variant means.
            crate::Fault::Pending(_) => {}
            crate::Fault::Thrown(class, message) => self.set_pending_as(*class, message.clone()),
            // `Fault` is `#[non_exhaustive]`, and the remaining variants reach
            // a callable call only as `crate::call_callable`'s own two engine
            // faults — a value that is not a callable, or one declaring more
            // parameters than the one report there is to offer. The fault's own
            // words go into the message and never its `Debug`, because a
            // program's log reads it and a Rust variant name means nothing there.
            crate::Fault::Fatal(message) | crate::Fault::ThrownWithSlots(_, message, _) => {
                self.set_pending(format!("a `Core\\Script::onExit` hook failed: {message}"));
            }
        }
        let thrown = self.take_thrown();
        let mut record = crate::floor::uncaught(&thrown);
        record
            .envelope
            .fields
            .push(("origin".to_owned(), crate::floor::text("exit-hook")));
        crate::floor::report(self, &record);
        true
    }

    /// Registers `callable` to run once this request's own frame has returned —
    /// `rule:concurrency/after-response-outlives-the-connection`
    /// , and [`mod@crate::deferred`] owns when that is on a host with no
    /// response.
    ///
    /// The caller passes an **owned** reference, exactly as
    /// [`Self::set_limit_handler`] takes one and for the same reason: a
    /// helper's arguments are borrowed from the call frame and this one
    /// outlives it. A refused registration hands the reference back by leaving
    /// it with the caller, which is then what releases it.
    ///
    /// `deadline_nanos` is `rule:concurrency/deferred-is-bounded-by-two-directives`'s
    /// `deadline` already resolved — the option the
    /// call named, or [`Self::deferred_deadline`] — and `0` is no deadline.
    ///
    /// **Two refusals, and the caller keeps the reference on both.**
    /// [`crate::deferred::DeferError::Sealed`] is
    /// `rule:concurrency/only-the-request-registers-deferred-work` — this
    /// context is a child, and deferred work may not defer more.
    /// [`crate::deferred::DeferError::AtCapacity`] is
    /// `rule:concurrency/a-full-deferred-executor-throws`'s cap, asked here
    /// because this is where a *tree* first becomes one of the ones a core is
    /// holding open. Both become a `RuntimeError` at the call site, while there
    /// is still a request to decide what to do about it.
    ///
    /// # Errors
    ///
    /// The two above, and nothing else: a registration that gets past them is
    /// queued. One the memory limit has no room for is released and is `Ok`,
    /// because the request ends at its next poll ([`crate::budget::push_asked`]).
    pub fn defer(
        &mut self,
        callable: Value,
        deadline_nanos: u64,
    ) -> Result<(), crate::deferred::DeferError> {
        if self.deferred.is_none() {
            return Err(crate::deferred::DeferError::Sealed);
        }
        // Only the first registration takes a slot: what the cap counts is
        // trees, so a request that defers twenty callables is one tree held open
        // exactly as a request that defers one is.
        if !self.holds_deferred_slot {
            let cap = self.deferred_max_concurrent();
            if !crate::deferred::take_tree_slot(cap) {
                return Err(crate::deferred::DeferError::AtCapacity { cap });
            }
            self.holds_deferred_slot = true;
        }
        let queue = self
            .deferred
            .as_mut()
            .expect("the queue was there a line ago");
        let work = crate::deferred::Deferred {
            callable,
            deadline_nanos,
        };
        if let Err(refused) = crate::budget::push_asked(queue, work) {
            #[expect(unsafe_code, reason = "the caller handed this function the reference")]
            unsafe {
                refused.callable.release();
            }
        }
        Ok(())
    }

    /// Gives back the slot this tree holds against `[deferred] max_concurrent`, if it has one.
    ///
    /// Called at the end of the drain ([`crate::deferred::run_deferred`]) and
    /// once more as the context goes down, for the tree that never drained at
    /// all. Idempotent, because those two are not exclusive: a request that ran
    /// its work still reaches its own teardown afterwards.
    pub(crate) fn release_deferred_slot(&mut self) {
        if self.holds_deferred_slot {
            self.holds_deferred_slot = false;
            crate::deferred::give_back_tree_slot();
        }
    }

    /// Whether this request registered any after-response work.
    #[must_use]
    pub fn has_deferred(&self) -> bool {
        self.deferred
            .as_ref()
            .is_some_and(|queue| !queue.is_empty())
    }

    /// Takes the whole queue and **seals** it, so nothing registered afterwards
    /// extends the drain — [`mod@crate::deferred`]'s *the queue is a leaf*.
    ///
    /// Each entry carries one reference the caller then owes; both callers are
    /// in this crate, which is why this hands the values out at all rather than
    /// running them here.
    pub(crate) fn take_deferred(&mut self) -> Vec<crate::deferred::Deferred> {
        self.deferred.take().unwrap_or_default()
    }

    /// The printed default for [`Self::deferred_max_concurrent`], for a tree
    /// that writes no `[deferred] max_concurrent` of its own.
    const DEFAULT_DEFERRED_MAX_CONCURRENT: u64 = nvs_config::defaults::DEFERRED_MAX_CONCURRENT;

    /// `[deferred] max_concurrent` — how many request trees this core may hold
    /// open for after-response work at once
    /// (`rule:concurrency/deferred-is-bounded-by-two-directives`).
    ///
    /// 256 where nothing is written, which is the number `rule:concurrency/deferred-is-bounded-by-two-directives` prints
    /// beside the directive. A written `0` is honoured rather than corrected:
    /// it says this deployment does not want after-response work at all, and
    /// the refusal a call then gets names the directive it would have to
    /// change.
    #[must_use]
    pub fn deferred_max_concurrent(&self) -> u64 {
        let Some(written) = self
            .config
            .as_ref()
            .and_then(|config| config.get("deferred.max_concurrent"))
        else {
            return Self::DEFAULT_DEFERRED_MAX_CONCURRENT;
        };
        let setting = nvs_config::Setting::Text(written);
        match nvs_config::Quantity::parse(
            "deferred.max_concurrent",
            nvs_config::Unit::Count,
            &setting,
        ) {
            Ok(nvs_config::Quantity::Count(count)) => count,
            _ => Self::DEFAULT_DEFERRED_MAX_CONCURRENT,
        }
    }

    /// `[deferred] deadline` in nanoseconds, or `0` when the tree names none —
    /// the default a call that names no `deadline` of its own inherits
    /// (`rule:concurrency/deferred-is-bounded-by-two-directives`).
    #[must_use]
    pub fn deferred_deadline(&self) -> u64 {
        let Some(written) = self
            .config
            .as_ref()
            .and_then(|config| config.get("deferred.deadline"))
        else {
            return 0;
        };
        let setting = nvs_config::Setting::Text(written);
        match nvs_config::Quantity::parse("deferred.deadline", nvs_config::Unit::Duration, &setting)
        {
            Ok(nvs_config::Quantity::Nanos(nanos)) => nanos,
            _ => 0,
        }
    }

    /// Runs `rule:errors/on-limit`'s tier-1 handler, if this request registered one — the last thing a
    /// program gets to do about a resource limit, and it happens *before* the
    /// breach is recorded as the `FATAL` the ladder goes on to print.
    ///
    /// **The slot is cleared before the call and not after, and that is the
    /// whole of "zero retries".** A handler runs with the limit still breached,
    /// so it reaches this ladder again from inside itself at its first helper
    /// call ([`crate::run_helper`]) or its first safepoint poll
    /// ([`nvs_safepoint`]); both ask [`Self::has_limit_handler`] first, so
    /// taking the registration out of the slot on the way in is what makes that
    /// second breach find nothing and fall straight through to the next tier.
    /// Expressing the rule as an ownership move rather than as a flag is what
    /// stops it from depending on any path remembering to unset one.
    ///
    /// Whatever the handler leaves behind is dropped here. It answers nothing
    /// by its signature, and a throw or a fault of its own is abandoned where
    /// it stands: the breach that got here is what the request reports, so the
    /// caller records *its* fault after this returns, over any pending status
    /// the handler set.
    ///
    /// It is handed `rule:errors/on-limit`'s `LimitReport`: one array, whose `limit` key names the
    /// limit that stopped the request in the spelling [`Limit::name`] owns. A
    /// handler declaring no parameter still runs — [`crate::call_callable`] trims
    /// the call to the arity the callable recorded — so the report costs nothing
    /// to a program that does not read it beyond the allocations building it.
    ///
    /// **Inside an abandoned generator's `finally` it runs nothing and keeps the
    /// registration.** The handler may read any slot, and one may name freed
    /// memory then ([`Ctx::unwinding`]). The breach ends that `finally` alone.
    /// A request still over its limit is stopped at its next poll, and the
    /// handler runs there.
    #[expect(
        unsafe_code,
        reason = "this context owned the reference it just took out of the \
                  slot, owns the report it built, and owns the answer the call \
                  produced"
    )]
    pub fn run_limit_handler(&mut self, limit: Limit) {
        self.limit_reached.get_or_insert(limit);
        if !self.has_limit_handler() || self.runs_an_abandoned_finally() {
            return;
        }
        // `Value::default()` is the null this leaves behind, which is the
        // encoding of "nothing registered" [`Self::has_limit_handler`] reads.
        let handler = std::mem::take(&mut self.limit_handler);
        // `rule:errors/on-limit`'s reserved slice, added back for exactly the length of the call,
        // and both halves of it are added back whichever limit got here: a
        // handler stopped by the CPU-time flag still allocates to say so, and
        // one stopped by the memory cap still takes time to write it.
        // The handler is entered with the ceiling already breached, so without
        // this it could not allocate a byte or reach a single `Core` member —
        // every one of them asks [`crate::run_helper`]'s question first — and a
        // tier that can say nothing is not a tier. Restored afterwards because
        // the reserve is the handler's and not the request's: what the ladder
        // records next is the breach ordinary execution reached.
        let ordinary = self.memory_limit;
        let reserve = self.fatal_reserve;
        if ordinary != 0 {
            self.memory_limit = ordinary.saturating_add(reserve);
            // Spent, not merely lent: a handler that breaches *again* is one
            // that exhausted the whole budget, and the message it fails with
            // should say so rather than name a slice still being held for it.
            self.fatal_reserve = 0;
        }
        // The ceiling above is a number two readers share, and the allocator is
        // the one that would otherwise be left holding the old one: it refuses
        // against the armed threshold rather than against this field, so a
        // handler lent the reserve here and refused every allocation there is a
        // tier that says nothing. [`Self::arm_memory_ceiling`] is the mirror,
        // and it is put back with the ceiling at the foot of this call.
        self.arm_memory_ceiling();
        // The verdict half of the same slice, and the reason a wider ceiling is
        // not enough on its own. A request stopped by a *refusal* holds fewer
        // bytes than its ceiling — the ones it asked for were never handed over
        // — so what stops it is a flag rather than a reading, and a handler
        // entered still carrying it would be stopped by it at the first `Core`
        // member it reached, which is [`crate::run_helper`]'s question. Taken
        // for the length of the call exactly as the CPU flag below is, and put
        // back for the same reason the reserve is: what the ladder records next
        // is the breach ordinary execution reached.
        let refused = crate::budget::take_refusal();
        // The third half of the same slice, and the one a widened ceiling and a
        // taken verdict together still do not buy. The pre-check in front of an
        // allocation refuses against the *balance*, which a request that
        // reached here is already past — so without this the report below is an
        // array of empty strings and the handler cannot allocate the one byte
        // it needs to read it, which is the tier saying nothing by another
        // route. What bounds the slice instead is the counting ceiling: the
        // widened threshold is compared behind every allocation, and
        // `rule:errors/escalation-ladder`'s zero retries are what a handler
        // overrunning it meets. It covers the
        // report alone, and closes before the handler is called.
        let reporting = crate::budget::Reporting::begin();
        // The CPU half, and the reason it is a *flag* edit as well as a ceiling
        // edit. A handler entered under [`SafepointFlags::CPU_LIMIT`] would be
        // stopped again by the very flag it was entered under, at its own first
        // back edge, before anything raised it a second time — so the slice a
        // ceiling on its own buys is zero wide however many nanoseconds it
        // names. Lowering the flag for the length of the call is what makes the
        // slice `fatal_reserve_time` wide instead: the timer watching this
        // request re-raises it when the thread's clock passes the widened
        // ceiling, which is exactly the handler overrunning its slice, and
        // `rule:errors/escalation-ladder`'s zero retries already say what
        // happens to one that does.
        //
        // Only what was lowered is raised again. A handler reached by the memory
        // branch never had the flag set, and setting it on the way out would
        // stop the *next* poll of a request that never went near its CPU
        // ceiling.
        let cpu_ordinary = self.cpu_limit;
        let cpu_reserve = self.fatal_reserve_time;
        let stopped_for_cpu = self.safepoint_flags().contains(SafepointFlags::CPU_LIMIT);
        if cpu_ordinary != 0 {
            // The slice starts where the handler does. The sampler wakes at the
            // earliest time the tree could cross its ceiling, so it notices a
            // crossing a little after it happens, and that time is the
            // request's. So the widened ceiling is measured from what the tree
            // has spent now. Published, because the sampler compares the tree's charge
            // with the published ceiling and raises the flag again past it.
            let spent = self.cpu_time_spent().map_or(0, |spent| {
                u64::try_from(spent.as_nanos()).unwrap_or(u64::MAX)
            });
            self.cpu_limit = cpu_ordinary.max(spent).saturating_add(cpu_reserve);
            self.publish_cpu_limit();
            // Spent, not merely lent, for [`Self::fatal_reserve`]'s reason.
            self.fatal_reserve_time = 0;
            // A sweep that read the ceiling from before the line above can
            // raise the flag after the line below lowers it. The poll lowers
            // such a raise while the tree is under the widened ceiling
            // ([`Self::in_cpu_slice`]).
            self.cpu_slice_open = true;
        }
        if stopped_for_cpu {
            self.lower_safepoint(SafepointFlags::CPU_LIMIT);
        }
        // The wall-time and output halves, for the CPU flag's reason: the
        // handler is a function, and its entry is a poll either flag would stop
        // it at. The wall-time slice opens here, before the flag is lowered, so
        // it is counted from the handler's entry: a raise that lands inside it
        // is lowered at the poll, and the first raise past its end stops the
        // handler. `nvs run`'s `wall` module raises at that end, and
        // `nvs_host::watchdog`'s sweep raises on every pass. A stop found by a
        // sleep that ended at the deadline raised no flag, and opens the slice
        // too. The output flag is raised again by the handler's own first
        // write, since the request is still over its ceiling.
        let stopped_for_wall = self.safepoint_flags().contains(SafepointFlags::WALL_TIME);
        let stopped_for_output = self
            .safepoint_flags()
            .contains(SafepointFlags::OUTPUT_LIMIT);
        let wall_slice = stopped_for_wall || limit == Limit::WallTime;
        if wall_slice {
            self.open_wall_slice();
        }
        self.lower_safepoint(SafepointFlags::WALL_TIME | SafepointFlags::OUTPUT_LIMIT);
        // The other word of a CPU or wall-time stop. Its clock expires the
        // deadline beside the flag, and a member that works through its input,
        // such as an encode or a sort, reads that word and no flag. Left
        // expired, it would end the handler at its first such call. The clock
        // expires it again at the end of the slice, so a long call inside the
        // handler is still stopped there.
        let deadline_passed = self.deadline.swap(0, std::sync::atomic::Ordering::Relaxed) != 0;
        // Built here rather than by either caller, and *after* the reserve is
        // in force: it allocates, and a report the ladder could not afford to
        // build would be a tier that says nothing for the same reason a handler
        // that cannot allocate is. A widened ceiling is not enough on its own
        // for the same reason the verdict above is not — the pre-check in front
        // of every string this array holds refuses against the balance, which a
        // request that reached here is already past. [`crate::budget::Reporting`]
        // is what the *runtime's* allocations are lent; the handler's own body
        // runs after it is closed and is measured like any other program.
        let mut report = crate::NvsArray::new();
        report.set(crate::NvsStr::new(b"limit"), Value::text(limit.name()));
        let report = Value::array(report);
        // User code never runs inside the reserve (`rule:errors/on-limit`): the
        // handler's body is measured against the widened ceiling armed above,
        // so a handler that allocates without bound is refused at the end of
        // its slice.
        drop(reporting);
        let answer = crate::call_callable(self, handler, &[report]);
        if wall_slice {
            self.close_wall_slice();
        }
        self.memory_limit = ordinary;
        self.fatal_reserve = reserve;
        self.arm_memory_ceiling();
        crate::budget::restore_refusal(refused);
        self.cpu_slice_open = false;
        self.cpu_limit = cpu_ordinary;
        self.publish_cpu_limit();
        self.fatal_reserve_time = cpu_reserve;
        if stopped_for_cpu {
            self.request_safepoint(SafepointFlags::CPU_LIMIT);
        }
        if stopped_for_wall {
            self.request_safepoint(SafepointFlags::WALL_TIME);
        }
        if stopped_for_output {
            self.request_safepoint(SafepointFlags::OUTPUT_LIMIT);
        }
        // Also where a flag stopped the request before its clock had expired the
        // word: that store may have landed in the slice and been lowered there.
        if deadline_passed || stopped_for_cpu || stopped_for_wall {
            self.expire_deadline();
        }
        // SAFETY: the slot held one owned reference, which this frame now
        // holds; `call_callable` took its own of every slot for the callee to
        // release, so the report's reference here is still this frame's however
        // the call went. An `Ok` answer is a fresh value this frame owns, and
        // releasing a `null` — which is what a `void` callable returns — is a
        // no-op.
        unsafe {
            if let Ok(answer) = answer {
                answer.release();
            }
            report.release();
            handler.release();
        }
    }

    /// Takes ownership of the callable `Core\Signal::onShutdown` registered —
    /// what this request runs when the process is asked to stop.
    ///
    /// [`Self::set_limit_handler`]'s contract exactly, and for its reasons:
    /// last registration wins, there is no unregister but the request ending,
    /// and the caller passes an **owned** reference because a `Core` helper's
    /// arguments are borrowed from a call frame this one outlives.
    #[expect(
        unsafe_code,
        reason = "this context owned the reference it is replacing, having \
                  been handed it by exactly one earlier call"
    )]
    pub fn set_shutdown_handler(&mut self, handler: Value) {
        let previous = std::mem::replace(&mut self.shutdown_handler, handler);
        // SAFETY: `shutdown_handler` holds one owned reference or null, and
        // nothing else points at it — the field is private and this file is the
        // only place that writes it.
        unsafe { previous.release() };
    }

    /// Whether this request registered a shutdown handler at all.
    ///
    /// [`Self::has_limit_handler`]'s question over the third slot, and a method
    /// for its reason: a `null` slot is the encoding of "none", and nothing
    /// outside this file should know that.
    #[must_use]
    pub fn has_shutdown_handler(&self) -> bool {
        self.shutdown_handler.tag() != Some(crate::Tag::Null)
    }

    /// Runs the registered shutdown handler, once, and lets the request carry
    /// on.
    ///
    /// **This is the whole of what a signal delivery does to Novis code.** A
    /// delivery raises [`SafepointFlags::SHUTDOWN`] and returns; the handler
    /// itself is entered from [`nvs_safepoint`] between two Novis statements,
    /// as ordinary code on the request's own stack, with every `Core` member
    /// reachable and nothing about the frame it runs in a signal context.
    ///
    /// **Once, because the slot is taken rather than borrowed.** A drain begins
    /// once per process, so a second delivery has nothing left to say, and a
    /// handler re-entered at its own first back edge would be the CPU-limit
    /// mistake [`Self::run_limit_handler`] lowers a flag to avoid.
    ///
    /// No reserve, no widened ceiling and no report: the request has not
    /// breached anything and is not ending, so the handler runs under what the
    /// request still has, exactly as [`Self::run_uncaught_handler`] does and for
    /// a stronger version of the same reason. A handler that throws or that
    /// exhausts the budget is stopped by the ladder that already owns those two
    /// answers.
    #[expect(
        unsafe_code,
        reason = "this context owned the reference it just took out of the \
                  slot, and owns the answer the call produced"
    )]
    pub fn run_shutdown_handler(&mut self) {
        if !self.has_shutdown_handler() {
            return;
        }
        // `Value::default()` is the null this leaves behind, which is the
        // encoding of "nothing registered" [`Self::has_shutdown_handler`] reads.
        let handler = std::mem::take(&mut self.shutdown_handler);
        let answer = crate::call_callable(self, handler, &[]);
        // SAFETY: the slot held one owned reference, which this frame now
        // holds; `call_callable` took its own for the callee to release, so this
        // frame's is still this frame's however the call went. An `Ok` answer is
        // a fresh value this frame owns, and releasing a `null` — which is what
        // a `void` callable returns — is a no-op.
        unsafe {
            if let Ok(answer) = answer {
                answer.release();
            }
            handler.release();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::object::{ClassTable, MethodRow, NvsObj};

    thread_local! {
        /// The temporary directory the hook below is asked about — the one the
        /// script was handed and the one its context will sweep.
        static WATCHED: std::cell::RefCell<Option<std::path::PathBuf>> =
            const { std::cell::RefCell::new(None) };
        /// What the hook found there, or `None` if it never ran at all — which
        /// is a distinct failure from finding the directory already gone.
        static STILL_STANDING: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
    }

    /// The `Core\Script::onExit` hook the case below registers: it looks for
    /// the temporary directory the script was handed and records whether it was
    /// still standing when the queue ran.
    #[expect(
        unsafe_code,
        reason = "`call_callable` passes the receiver and each parameter live, \
                  every one of them retained for this callee to release, and \
                  the address of a live `Value` for the result — neither is \
                  expressible in the signature compiled code calls through"
    )]
    unsafe extern "C" fn looks_for_the_directory(
        _ctx: *mut Ctx,
        args: *const Value,
        out: *mut Value,
    ) -> i32 {
        // The receiver and the one report parameter, given back exactly as a
        // compiled callee's exit sweep gives them back.
        for slot in 0..2 {
            // SAFETY: `call_callable` passed two live values and retained each.
            unsafe { (*args.add(slot)).release() };
        }
        let standing = WATCHED.with_borrow(|watched| {
            watched
                .as_ref()
                .expect("the case named a directory before running the queue")
                .is_dir()
        });
        STILL_STANDING.with(|seen| seen.set(Some(standing)));
        // SAFETY: the caller passed the address of a live `Value` to answer
        // into, and `void` is a `null` there.
        unsafe { *out = Value::null() };
        crate::abi::OK
    }

    thread_local! {
        /// The callable tables [`hook_of`] built on this thread, one per
        /// `invoke` address. They are freed when the thread ends.
        static HOOK_TABLES: std::cell::RefCell<
            std::collections::HashMap<*const u8, Box<ClassTable>>,
        > = std::cell::RefCell::new(std::collections::HashMap::new());
    }

    /// The one-class table of a callable whose `invoke` is `invoke`.
    fn hook_table(invoke: crate::abi::NvsFn) -> ClassTable {
        let mut table = ClassTable::new();
        let id = table.define("{callable}", &["arity", "params"], &[]);
        #[expect(
            unsafe_code,
            reason = "each row's address is a function of this test that reads the slots \
                      the row declares, or one nothing here calls"
        )]
        unsafe {
            table.set_methods(
                id,
                vec![MethodRow {
                    name: crate::callable::CALLABLE_INVOKE.into(),
                    code: invoke as *const u8,
                    // Read off the object's own two slots below rather than off
                    // this row — `crate::call_callable` says so.
                    arity: 0,
                    param_tags: 0,
                    param_names: Default::default(),
                    param_types: Default::default(),
                    public: true,
                    protected: false,
                    native: false,
                    param_classes: Default::default(),
                    param_checks: Default::default(),
                    is_static: false,
                    by_reference: false,
                    declaring: None,
                }],
            );
        }
        table.set_callable(id);
        table
    }

    /// A callable value declaring one parameter whose `invoke` is a plain Rust
    /// function.
    ///
    /// [`crate::call_callable`] reads only the arity slot, the parameter tags
    /// slot, and the `invoke` method's address in its class off a callable — so
    /// a test needs no compiler in front of it to register a hook. Everything else in `nvs_ir::lower::lower_anon_fn`'s representation
    /// is captured state, and a native callback captures nothing.
    ///
    /// The table is built once per `invoke` on each thread and kept in
    /// [`HOOK_TABLES`], because a descriptor's *address* is its identity and it
    /// must outlive every instance made from it. It is freed when the thread
    /// ends, after the test has dropped every context that held a hook.
    fn hook_of(invoke: crate::abi::NvsFn) -> Value {
        let desc = HOOK_TABLES.with_borrow_mut(|tables| {
            let table = tables
                .entry(invoke as *const u8)
                .or_insert_with(|| Box::new(hook_table(invoke)));
            let id = table.id_of("{callable}").expect("the table defines it");
            table.desc(id)
        });
        #[expect(
            unsafe_code,
            reason = "the table lives in `HOOK_TABLES` until the thread ends, and \
                      every instance made from it is released before — \
                      `NvsObj::new`'s whole obligation"
        )]
        let object = unsafe { NvsObj::new(desc) };
        object.set_field(crate::callable::CALLABLE_ARITY_SLOT, Value::int(1));
        object.set_field(
            crate::callable::CALLABLE_PARAM_TAGS_SLOT,
            Value::int(i64::from(crate::callable::CALLABLE_PARAM_TAG_ANY)),
        );
        Value::object(object)
    }

    /// `rule:core-classes/temporary-directory-sweep`'s ordering against `rule:observability/script-on-exit`'s
    /// queue, asserted from the one side that can observe it: the last user
    /// code still finds the directory it was handed, and the teardown behind it
    /// is what takes it away.
    ///
    /// Both halves are the test. A sweep that ran *before* the queue would
    /// leave the hook looking at nothing, and a sweep that never ran would
    /// leave the directory standing after the context is gone — either failure
    /// alone passes an assertion that names only the other.
    #[test]
    fn the_sweep_runs_after_the_on_exit_queue() {
        let dir = nvs_repo::scratch("exit-hook");
        let standing = dir.join("standing");
        std::fs::create_dir(&standing).expect("the scratch directory exists");
        WATCHED.with_borrow_mut(|watched| *watched = Some(standing.clone()));

        let mut ctx = Ctx::buffered();
        ctx.track_temporary_dir(standing.clone());
        ctx.push_exit_hook(hook_of(looks_for_the_directory));
        ctx.run_exit_hooks(Value::null());

        assert_eq!(
            STILL_STANDING.with(std::cell::Cell::get),
            Some(true),
            "a hook is user code, and `rule:core-classes/temporary-directory-sweep` puts the sweep after all of it"
        );

        drop(ctx);
        assert!(
            !standing.exists(),
            "and the context's teardown, which is every ending at once, is what sweeps it"
        );
    }

    thread_local! {
        /// How many times [`overruns_its_slice`] has been entered. A second
        /// entry is the retry [`Ctx::run_limit_handler`] takes the slot out to
        /// make impossible, and a count is the only thing that can see one.
        static ENTRIES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
        /// Whether [`SafepointFlags::CPU_LIMIT`] was still raised when the
        /// handler was entered. `true` is a slice zero nanoseconds wide however
        /// wide the ceiling beside it was made, and it is also the reading of a
        /// handler that never ran.
        static FLAG_ON_ENTRY: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
        /// The CPU ceiling in force inside the handler — the widened one, which
        /// is the half of the slice a flag edit on its own does not buy.
        static SEEN_CEILING: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
        /// What the handler's own poll answered once the flag was raised on it
        /// again. `None` is a poll that was never made.
        static OVERRUN_STATUS: std::cell::Cell<Option<i32>> = const { std::cell::Cell::new(None) };
    }

    /// A limit handler that spends its whole widened slice: it reads what it
    /// was entered with, raises the CPU flag on itself the way the watchdog
    /// does when the thread's clock passes the widened ceiling, and then reaches
    /// a back edge.
    ///
    /// The status it answers is the poll's, because a handler stopped by a
    /// `FATAL` is one that returns it — there is nothing else it may do.
    #[expect(
        unsafe_code,
        reason = "`call_callable` passes the receiver and each parameter live, \
                  every one of them retained for this callee to release, and \
                  the address of a live `Value` for the result — plus the \
                  context pointer compiled code is called with, live for this \
                  call by the ABI it arrives under"
    )]
    unsafe extern "C" fn overruns_its_slice(
        ctx: *mut Ctx,
        args: *const Value,
        out: *mut Value,
    ) -> i32 {
        // The receiver and the one report parameter, given back exactly as
        // [`looks_for_the_directory`] gives them back.
        for slot in 0..2 {
            // SAFETY: `call_callable` passed two live values and retained each.
            unsafe { (*args.add(slot)).release() };
        }
        ENTRIES.with(|entries| entries.set(entries.get() + 1));
        {
            // SAFETY: the caller passed a context valid for this call.
            let ctx = unsafe { &mut *ctx };
            FLAG_ON_ENTRY
                .with(|flag| flag.set(ctx.safepoint_flags().contains(SafepointFlags::CPU_LIMIT)));
            SEEN_CEILING.with(|ceiling| ceiling.set(ctx.cpu_limit()));
            ctx.request_safepoint(SafepointFlags::CPU_LIMIT);
        }
        // SAFETY: the same context, and the borrow above ends here.
        let status = unsafe { crate::nvs_safepoint(ctx) };
        OVERRUN_STATUS.with(|seen| seen.set(Some(status)));
        // SAFETY: the caller passed the address of a live `Value` to answer
        // into, and a handler carrying a `FATAL` out answers nothing.
        unsafe { *out = Value::null() };
        status
    }

    /// Each of the three handler slots has one reference to the last value it
    /// was given, and gives back the one before it.
    #[test]
    fn a_replaced_handler_of_each_kind_is_released_once() {
        let kinds: [fn(&mut Ctx, Value); 3] = [
            Ctx::set_limit_handler,
            Ctx::set_uncaught_handler,
            Ctx::set_shutdown_handler,
        ];
        for (kind, set) in kinds.into_iter().enumerate() {
            let first = crate::NvsStr::new(b"the first handler, long enough for the heap");
            let second = crate::NvsStr::new(b"the second handler, long enough for the heap");
            let mut ctx = Ctx::buffered();
            set(&mut ctx, Value::bytes(first.clone()));
            assert_eq!(first.refcount(), 2, "slot {kind} has the first");
            set(&mut ctx, Value::bytes(second.clone()));
            assert_eq!(first.refcount(), 1, "slot {kind} gave the first back");
            assert_eq!(second.refcount(), 2, "slot {kind} has the second");
            drop(ctx);
            assert_eq!(second.refcount(), 1, "slot {kind} is released with it");
        }
    }

    /// `rule:errors/on-limit`'s zero-retry rule, asked of the handler that
    /// nothing else can stop: a request stopped by the CPU-time flag runs its
    /// handler with that flag lowered and its ceiling widened, and a handler
    /// that spends the widened ceiling too is stopped rather than started
    /// again.
    ///
    /// Four readings are the test, because the failure each one names passes an
    /// assertion over the others. A flag still raised on entry is a slice zero
    /// nanoseconds wide, whatever the ceiling beside it says; a ceiling that is
    /// still the ordinary one is a slice nothing consults. An entry count of
    /// two is the handler restarted by its own breach. And a poll inside the
    /// handler answering `OK` is a handler that overran and was let carry on.
    #[test]
    fn the_limit_handler_runs_once_and_is_not_re_entered_when_it_overruns() {
        let mut ctx = Ctx::buffered();
        ctx.set_cpu_limit(1_000);
        ctx.set_fatal_reserve_time(9_000);
        ctx.set_limit_handler(hook_of(overruns_its_slice));
        ctx.request_safepoint(SafepointFlags::CPU_LIMIT);

        #[expect(unsafe_code, reason = "exercising the compiled-code entry point")]
        let status = unsafe { crate::nvs_safepoint(&raw mut ctx) };

        assert_eq!(
            status,
            crate::FATAL,
            "the request is stopped, and as a `FATAL`"
        );
        assert_eq!(
            ENTRIES.with(std::cell::Cell::get),
            1,
            "the slot is taken on the way in, so a handler breaching again finds nothing to enter"
        );
        assert!(
            !FLAG_ON_ENTRY.with(std::cell::Cell::get),
            "a handler entered under the flag that stopped the request is stopped at its own first \
             back edge, which is a slice zero nanoseconds wide"
        );
        assert_eq!(
            SEEN_CEILING.with(std::cell::Cell::get),
            10_000,
            "the reserve is added to the ceiling for the length of the call"
        );
        assert_eq!(
            OVERRUN_STATUS.with(std::cell::Cell::get),
            Some(crate::FATAL),
            "and a handler that spends the widened ceiling meets the flag a second time"
        );
        assert!(
            !ctx.has_limit_handler(),
            "the registration is spent, not borrowed"
        );
        assert!(
            ctx.safepoint_flags().contains(SafepointFlags::CPU_LIMIT),
            "what was lowered for the call is raised again after it"
        );
    }
}
