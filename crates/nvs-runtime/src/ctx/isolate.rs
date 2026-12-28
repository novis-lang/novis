//! Static-property storage, and the ways a context makes another one.
//!
//! `rule:statements/storage-that-outlives-a-call` makes a static
//! property's slot request-scoped: [`Ctx::install_statics`] materializes one
//! per declared default when the request is armed and [`Ctx`]'s `Drop` releases
//! them, so nothing outlives the request that wrote it.
//!
//! The constructors are here because they are the same question asked of
//! a *tree* of contexts.
//! `rule:security/isolate-shares-nothing` gives a tree one
//! ceiling to divide, so [`Ctx::child`], [`Ctx::isolate`],
//! [`Ctx::method_isolate`] and [`Ctx::handler_isolate`] each decide what the
//! new context shares with its root and what it starts fresh — and the statics
//! are the largest thing it does *not* share. They are also the one thing
//! [`Ctx::method_isolate`] has to arm for itself, `rule:security/isolate-shares-nothing`'s method entry being the only child
//! that runs its parent's unit.
//!
//! The kind of run a context is ([`RunKind`]) is decided here too, for the
//! same reason: each constructor states it for the context it makes, and a
//! host that builds a job, a scheduled fire or a test overwrites it once
//! before the program runs.

use super::*;

/// What kind of run a context is: one value per row of
/// `rule:tooling/echo-always-has-a-sink`'s table, in that table's order.
///
/// [`Ctx::run_kind`] is the one reader. Two of the seven are never stored:
/// [`Self::Request`] and [`Self::Connection`] are read from what makes a
/// context one, so a host that forgets to store a kind cannot make a request
/// read as a command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum RunKind {
    /// An HTTP request: the context has an [`Inbound`].
    Request,
    /// A CLI program — a script's main task or a `#[Command]` method. What
    /// [`Ctx::new`] stores.
    Command,
    /// A `spawn script` child, a method entry or a tier-3 limit handler. What
    /// [`Ctx::isolate`] and [`PlacedIsolate::build`] store.
    Isolate,
    /// A `[[schedule]]` fire.
    Schedule,
    /// A queued job's attempt.
    Job,
    /// A `#[Test]` method under `nvs test`.
    Test,
    /// A connection isolate from either upgrade door: the context has a peer
    /// socket or a connection event stream.
    Connection,
}

impl RunKind {
    /// Whether this kind of run is server work: a request, a connection, a
    /// scheduled run or a queued job. Server work takes
    /// [`nvs_config::defaults::LIMITS_CPU_TIME`] where `[limits] cpu_time` is not
    /// written, and a CLI program and a test take no CPU ceiling
    /// (`rule:config/no-configuration-file-is-a-complete-configuration`).
    /// [`Self::Isolate`] is not on the list: a child takes whatever the run it
    /// was spawned in is ([`nvs_config::Request::serves`]).
    #[must_use]
    pub fn is_server_work(self) -> bool {
        matches!(
            self,
            Self::Request | Self::Connection | Self::Schedule | Self::Job
        )
    }
}

impl Ctx {
    /// What kind of run this context is.
    ///
    /// [`RunKind::Request`] whenever an [`Inbound`] is set and
    /// [`RunKind::Connection`] whenever a peer or a connection event stream is
    /// attached, whatever was stored; otherwise the kind the constructor or the
    /// host stored. Two pointer tests and one load.
    #[must_use]
    pub fn run_kind(&self) -> RunKind {
        if self.inbound().is_some() {
            RunKind::Request
        } else if self.has_peer() || self.has_event_stream_connection() {
            RunKind::Connection
        } else {
            self.run_kind
        }
    }

    /// Stores the kind of run this context is, for a host that built it for a
    /// job, a scheduled fire or a test. Written once, before the program runs.
    /// It cannot hide a request or a connection: [`Self::run_kind`] reads
    /// those two from the context itself. A kind that is server work makes the
    /// configuration server work too ([`Self::now_serving`]).
    pub fn set_run_kind(&mut self, kind: RunKind) {
        self.run_kind = kind;
        if kind.is_server_work() {
            self.now_serving();
        }
    }

    /// Stores the app folder of the entry file this run started from
    /// ([`nvs_config::app::folder`]), which a capability default reads beside
    /// whether the run is server work. Written once by the host, after
    /// [`Self::set_config`] and before the program runs. It lives on the
    /// configuration, as server work does, so every isolate of the tree takes
    /// it with the configuration it copies. A context with no configuration
    /// stores nothing: it grants nothing either.
    pub fn set_app_folder(&mut self, folder: std::sync::Arc<std::path::Path>) {
        if let Some(config) = self.config.as_mut() {
            config.set_folder(folder);
        }
    }

    /// Moves `rule:concurrency/a-connection-is-a-root-isolate`
    /// 's socket onto the connection isolate's own context.
    ///
    /// Written once, by `nvs_host::Isolate::over_socket`, before the isolate's
    /// program runs and after the server framed the upgrade — which is the same
    /// point [`Ctx::set_inbound`] is written at, and here for the same reason:
    /// a context that had to reach back for one of these would be reaching into
    /// a request that has ended.
    ///
    /// Nothing clears it. The socket lives as long as the isolate does and
    /// closes when this context is dropped, so a connection that exceeds a
    /// limit is closed with a defined code ([`crate::peer::Closing::Faulted`])
    /// through the ordinary
    /// teardown rather than through a second path that has to agree with it.
    /// [`crate::peer`] is the home of the seam itself.
    pub fn set_peer(&mut self, peer: Box<dyn crate::peer::PeerSocket>) {
        self.peer = Some(peer);
        self.now_serving();
    }

    /// The socket, for the isolate that has one.
    ///
    /// `None` everywhere else, and that is what makes `Core\Socket::current()`
    /// a refusal outside a connection rather than a rule to remember: an
    /// ordinary request, a `spawn script` child and a CLI program each answer
    /// it, because none of them was handed a peer.
    pub fn peer(&mut self) -> Option<&mut (dyn crate::peer::PeerSocket + 'static)> {
        self.peer.as_deref_mut()
    }

    /// Whether this context is a connection's, without borrowing the socket.
    #[must_use]
    pub fn has_peer(&self) -> bool {
        self.peer.is_some()
    }

    /// Keeps the debug record of the connection this context runs. Written once, by
    /// `nvs_host::Isolate::start`, and only where the upgrading request is recorded. It is dropped
    /// with this context, which writes its `close` line.
    pub fn record_connection(&mut self, connection: crate::spool::Connecting) {
        self.connection = Some(Box::new(connection));
    }

    /// Counts one frame of this context's connection, where it is recorded. One branch
    /// everywhere else.
    #[inline]
    pub fn connection_frame(&mut self, way: crate::spool::FrameWay, bytes: &[u8]) {
        if let Some(connection) = self.connection.as_deref_mut() {
            connection.frame(way, bytes);
        }
    }

    /// Notes why this context's connection is closing, where it is recorded. The first cause
    /// noted is kept.
    pub fn connection_closing(&mut self, cause: crate::spool::CloseCause, message: Option<&str>) {
        if let Some(connection) = self.connection.as_deref_mut() {
            connection.closing(cause, message);
        }
    }

    /// Queues one topic delivery for this connection — `rule:concurrency/a-connection-is-a-loop`'s second
    /// source. `rule:core-classes/topic`'s bus reaches the same queue through the
    /// [`crate::peer::Inbox`] handle [`Self::inbox`] answers with, so this is
    /// the seam for a caller holding the *context* rather than the
    /// publisher's own route.
    ///
    /// The queue is on the context rather than on the socket because the two
    /// sources are not the same kind of thing: the peer is a descriptor this
    /// isolate owns, and a delivery is a value another task published. Putting
    /// it here is what lets `Core\Socket::receive()` be the **one** wait
    /// `rule:concurrency/receive-is-the-one-wait`
    /// specifies without the framing layer learning that topics exist.
    ///
    /// The delivery carries encoded bytes, and [`crate::peer::Delivery`] owns
    /// why. The subscriber's `receive()` decodes what [`Self::take_delivery`]
    /// returns.
    ///
    /// A connection already parked in `Core\Socket::receive()` is woken by the
    /// push: its wait left a [`crate::peer::Interrupt`] on the queue through
    /// [`crate::peer::Inbox::wake_on`], and the push fires it. An event
    /// stream's wait registers a plain wake there the same way.
    ///
    /// **Answers `false` when the queue is full** — `rule:core-classes/topic`'s
    /// bound, which [`crate::peer::Inbox::push`] owns.
    pub fn deliver(&mut self, delivery: crate::peer::Delivery) -> bool {
        self.deliveries
            .get_or_insert_with(|| std::rc::Rc::new(crate::peer::Inbox::default()))
            .push(delivery)
    }

    /// Whether this connection missed a delivery and is to be closed — `rule:core-classes/topic`'s bound, as the one question `Core\Socket::receive()` asks before it
    /// waits on anything.
    ///
    /// `false` for every context that never subscribed to a topic, with no
    /// queue made: the answer is the same either way, and an ordinary request
    /// pays one null check for it.
    #[must_use]
    pub fn inbox_overflowed(&self) -> bool {
        self.deliveries
            .as_ref()
            .is_some_and(|inbox| inbox.overflowed())
    }

    /// This connection's delivery queue, if it has one — the handle
    /// `Core\Socket::receive()` leaves its wake on before it parks.
    ///
    /// `None` for every context that never subscribed to a topic, which is
    /// every context that is not a connection's and most that are. It does
    /// **not** make the queue: a wait on a context nothing can publish to
    /// should cost no allocation, and it has nothing to be woken by.
    #[must_use]
    pub fn deliveries(&self) -> Option<std::rc::Rc<crate::peer::Inbox>> {
        self.deliveries.clone()
    }

    /// The oldest queued delivery.
    ///
    /// `None` when the bus has nothing waiting. It does not make the queue,
    /// for the reason [`Self::deliveries`] does not.
    #[must_use]
    pub fn take_delivery(&mut self) -> Option<crate::peer::Delivery> {
        self.deliveries.as_ref().and_then(|inbox| inbox.pop())
    }

    /// This connection's delivery queue, made if it has none yet — `rule:core-classes/topic`'s subscriber table is what asks, and holds the [`std::rc::Weak`]
    /// half of what this answers.
    ///
    /// A handle rather than the values themselves, because a subscription
    /// outlives every call that touches it: `subscribe` runs on the connection
    /// isolate's own task, and the publish that fills the queue runs on
    /// another. [`crate::peer::Inbox`] owns the ownership rule, including why
    /// the table's reference is weak and why nothing has to unsubscribe when a
    /// connection ends.
    ///
    /// Cost is one small allocation, charged to the first connection that
    /// subscribes or is published to and released with its context — never to
    /// an ordinary request, which never reaches this.
    ///
    /// Each call records this context's memory limit on the queue, which bounds
    /// the bytes it holds ([`crate::peer::Inbox::push`]).
    #[must_use]
    pub fn inbox(&mut self) -> std::rc::Rc<crate::peer::Inbox> {
        let limit = self.memory_limit;
        let inbox = std::rc::Rc::clone(
            self.deliveries
                .get_or_insert_with(|| std::rc::Rc::new(crate::peer::Inbox::default())),
        );
        inbox.bind(limit);
        inbox
    }

    /// Makes `inbox` this connection's delivery queue, the one [`Self::inbox`]
    /// would otherwise make on first use.
    ///
    /// For a host that watches the queue from outside the connection's task
    /// and has to hold it before that task's context exists: `nvs run`'s
    /// publisher asks it whether the program is waiting. Written before the
    /// program's first statement, so there is no earlier queue whose
    /// deliveries this could drop.
    pub fn set_inbox(&mut self, inbox: std::rc::Rc<crate::peer::Inbox>) {
        debug_assert!(
            self.deliveries.is_none(),
            "a delivery queue is set before anything subscribes"
        );
        self.deliveries = Some(inbox);
    }

    /// Arms this request's static-property storage: one slot per entry in
    /// `defaults`, in that order, each materialized from its declared
    /// initializer.
    ///
    /// **Every embedder calls this before running any of a unit's code**, and
    /// the call is `nvs_codegen::Unit::install_in`'s job rather than an
    /// embedder's own — a unit's slot *numbering* is what the compiled code
    /// baked in, so the vector handed here has to be the one that unit
    /// produced. Calling it twice re-runs the initializers and releases the
    /// previous slots, which is what makes a `Ctx` reusable across requests.
    ///
    /// The initializers are constants (`nvs_types::defaults::ConstArg`), so
    /// arming a request runs no user code and cannot fail or throw — the whole
    /// reason a static's initializer is restricted to one. A `None` entry is a
    /// static `rule:classes/definite-property-initialization` required no default of (a nullable or `lateinit`
    /// one) and starts the request at `null`.
    ///
    /// **The list is shared, not borrowed, and that is the whole of how a
    /// method entry works.** Arming a context and being able to arm a *child*
    /// of it for the same unit are one operation rather than two things to keep
    /// in step: [`Self::method_isolate`] re-materializes these same recipes for
    /// `rule:security/isolate-shares-nothing`'s
    /// `Class::method` isolate, whose code is the parent's unit's and so has no
    /// path a resolver could compile. Cost is one atomic increment per arming,
    /// against a list `nvs_codegen::Unit` already owns — atomic because that
    /// unit is one per program and read by every core.
    pub fn install_statics(&mut self, defaults: std::sync::Arc<[Option<FieldDefault>]>) {
        self.release_statics();
        let mut store: Box<[Value]> = defaults
            .iter()
            .map(|default| {
                default
                    .as_ref()
                    .map_or_else(Value::null, FieldDefault::materialize)
            })
            .collect::<Vec<_>>()
            .into_boxed_slice();
        // The pointer is taken before the move, and stays valid across it:
        // moving a `Box` moves the three words, never the heap buffer.
        self.statics = store.as_mut_ptr();
        self.statics_store = store;
        self.unit_statics = Some(defaults);
    }

    /// Arms this context with this core's constant arrays of the unit whose
    /// recipes are `recipes` ([`crate::ConstantArrays`]). The core builds them
    /// where it has not yet, which a server core has already done when it took
    /// the version. **What it spends:** one search of the core's short table and
    /// one reference count per arming.
    pub fn install_constant_arrays(&mut self, recipes: &std::sync::Arc<[FieldDefault]>) {
        self.constant_arrays = if recipes.is_empty() {
            None
        } else {
            Some(crate::ConstantArrays::on_this_core(recipes))
        };
    }

    /// The constant arrays this context was armed with, whose recipes a child
    /// running the same code is armed with on its own core.
    #[must_use]
    pub fn constant_arrays(&self) -> Option<&std::rc::Rc<crate::ConstantArrays>> {
        self.constant_arrays.as_ref()
    }

    /// The recipes of [`Self::constant_arrays`], which a child on another
    /// thread is armed with ([`Self::install_constant_arrays`]).
    #[must_use]
    pub fn constant_recipes(&self) -> Option<std::sync::Arc<[FieldDefault]>> {
        self.constant_arrays
            .as_ref()
            .map(|set| std::sync::Arc::clone(set.recipes()))
    }

    /// Arms this context with a program version's call table: the address of
    /// each function, class descriptor and base number its code reaches
    /// through the table, by slot. Code placed per source file under
    /// `[opcache] incremental` loads every such address from here, so the
    /// code of a file that did not change is the same in every version.
    ///
    /// The table is shared with the unit, not copied, and a child of this
    /// context that runs the same unit's code gets it with the statics
    /// recipes. Cost is one atomic increment per arming.
    pub fn install_calls(&mut self, table: std::sync::Arc<[usize]>) {
        self.calls = table.as_ptr();
        self.unit_calls = Some(table);
    }

    /// The call table this context was armed with ([`Self::install_calls`]),
    /// as a handle a child is armed with. `None` for a unit placed as one
    /// mapping.
    #[must_use]
    pub fn unit_calls(&self) -> Option<std::sync::Arc<[usize]>> {
        self.unit_calls.clone()
    }

    /// The recipes this context was armed with, as a **handle that outlives
    /// this borrow** — what [`Self::method_isolate`] hands a child, for a
    /// caller that will arm a context it is not holding yet.
    ///
    /// [`Self::method_isolate`] answers the case where the parent *is* the
    /// spawning context. A connection is the case where it is not:
    /// `rule:concurrency/a-connection-is-a-root-isolate`
    /// makes it a **root** isolate started from the connection's own context,
    /// which never ran the unit and so has nothing to re-materialize from — so
    /// the recipes have to be taken here, inside the request that prepared the
    /// upgrade, and carried in the program that arms the child. `nvs_stdlib`'s
    /// `socket` module owns why that preparation happens on this side at all.
    ///
    /// `None` for a context that was never armed, which is a unit declaring no
    /// static property and a bare embedder alike — [`Self::install_statics`]
    /// owns why those two are one answer.
    ///
    /// Cost is one atomic increment, against a list `nvs_codegen::Unit`
    /// already owns.
    #[must_use]
    pub fn unit_statics(&self) -> Option<std::sync::Arc<[Option<FieldDefault>]>> {
        self.unit_statics.clone()
    }

    /// How many static-property slots this request holds — the length
    /// [`Ctx::install_statics`] was last armed with.
    #[must_use]
    pub fn statics_len(&self) -> usize {
        self.statics_store.len()
    }

    /// A context for a **child task of this request** — what `nvs-host` hands
    /// [`crate::host::Job`] when it runs a group.
    ///
    /// `rule:concurrency/a-child-belongs-to-the-calling-task`
    /// 's children "share the request", and this is the one place that
    /// sharing is decided: `nvs-host`'s `group` module doc is the home of *why*
    /// each field is on the side of the line it is on, because it is the only
    /// code that builds one.
    ///
    /// **The static-property base is shared by aliasing it**, which is the
    /// whole point. Compiled code loads a static through [`Self::statics`]
    /// inline, so a child with its own store would give the request two copies
    /// of every static and `Gauge::$live += 1` inside a child would be
    /// invisible outside it. The child's own `statics_store` stays empty, so
    /// its [`Drop`] releases nothing the parent owns — there is exactly one
    /// owner of those slots and it is still the parent.
    ///
    /// **The memory budget is the request's**, zero point and ceiling both, so
    /// a task's reading is the whole request's on this core and a task past
    /// `[limits] memory` is stopped at its own next poll. The parent is usually
    /// parked in the group while its children run, so its polls stop nothing.
    ///
    /// Everything a *task* owns rather than a request starts fresh: the output
    /// buffer, the capture stack, the assertion ledger, the pending failure,
    /// the yielder and the stack bounds — the yielder and the bounds because
    /// the child will run on a stack of its own that this context has never
    /// seen. So does the diagnostic sink, which starts at
    /// [`OutputSink::Stderr`] like any fresh context's: an [`OutputSink`] is
    /// not `Clone`, and a redirected one is a test reading its own dumps back
    /// rather than a property of the request.
    ///
    /// **The configuration crosses including the parent's overlay**, exactly as
    /// it does for [`Self::isolate`] and for that constructor's reason: `rule:security/isolate-shares-nothing`'s
    /// table calls the overlay "derived, never shared: a copy of the parent's
    /// *effective* config, which the spawn may narrow", so a child starts from
    /// the values in force where it was spawned rather than from the file. The
    /// direction is what matters and it is a security one — a capability is
    /// narrowed and never widened, [`crate::capability::granted`] reads this
    /// field, and a child re-reading the snapshot alone would hand back a
    /// capability its parent had dropped. A `Core\Config::set` the *child* makes
    /// is the child's own, because the copy is a copy: nothing in
    /// [`nvs_config::Request`] is shared but the snapshot underneath it.
    ///
    /// **What it spends:** one `Ctx` per in-flight child, freed when that child
    /// ends, plus one `Arc` clone of the origin and one of the
    /// snapshot with one `String` pair per key the parent had set. O(in-flight)
    /// and not O(children ever spawned), per
    /// `rule:programs/memory-priority`.
    ///
    /// # Safety
    ///
    /// `self` must outlive the returned context, and no code may run on the
    /// child after `self` is gone: the child holds a bare pointer into this
    /// context's static-property storage and nothing in the type expresses
    /// that. Until the child ends, the parent must not replace that storage
    /// ([`Self::install_statics`], [`Self::release_statics`]) and must hold no
    /// Rust reference into it while the child runs. Compiled code of both
    /// writes the slots, on one core and never at the same time.
    /// `nvs-host`'s group runner discharges it structurally — the call
    /// does not return until no child is still running
    /// (`rule:concurrency/nothing-is-still-running-when-a-call-returns`), and a parent torn
    /// down first cancels every child, which the scheduler tears down without
    /// resuming it.
    #[must_use]
    #[expect(
        unsafe_code,
        reason = "that the parent outlives the child and leaves its statics in place is a \
                  fact about the caller's control flow and cannot be expressed in the \
                  signature"
    )]
    pub unsafe fn child(&self) -> Self {
        // A fresh buffer, but not necessarily a fresh *sink*: `rule:concurrency/one-scheduler`'s task
        // is part of this request rather than a context of its own, so it is
        // still answering whatever this one is answering and `rule:tooling/echo-always-has-a-sink`'s
        // first row still applies to it. An isolate reaches the same conclusion
        // by the third row, and `nvs_host::Isolate` is where that is read.
        let output = if matches!(self.output, OutputSink::Body(_)) {
            OutputSink::Body(Vec::new())
        } else {
            OutputSink::Buffer(Vec::new())
        };
        // The tree's state and the deadline word are this request's, so the
        // task is made over them and allocates neither. The deadline is the
        // word, not its value: a task of this request is bounded by this
        // request's wall time and by no clock of its own. See the field doc.
        let mut child = Self::sharing(
            output,
            std::sync::Arc::clone(&self.tree),
            std::sync::Arc::clone(&self.deadline),
            crate::trace_context::TraceContext::started(),
        );
        // Request-wide, and therefore shared or copied. The kind of run is
        // copied as the parent reads it, so a task of a request or of a
        // connection is that run too, though it has no inbound and no peer.
        child.run_kind = self.run_kind();
        // A task a test starts belongs to that test, so its assertions are
        // kept for the test's ledger.
        child.owned_by_test = self.owned_by_test;
        // The test clock is the tree's, so a task's sleep moves the clock its
        // parent and siblings read (`rule:testing/task-tree-and-virtual-clock`).
        child.fixed_clock = self.fixed_clock.clone();
        child.test_env = self.test_env.clone();
        child.test_records = self.test_records.clone();
        child.statics = self.statics;
        // A task runs on its request's core and runs the same code, so it reads
        // the core's constant arrays the request was armed with.
        // **Cost:** one reference count per spawn.
        child.constant_arrays.clone_from(&self.constant_arrays);
        // And the call table, because code placed per source file under
        // `[opcache] incremental` loads every call's address from it. A task, a
        // `Core\Html::later` slot and after-response work all run on a context
        // made here. Without the table, their first call reads address zero.
        // The handle is carried too, so an isolate the task starts is armed
        // with it ([`Self::method_isolate`], [`Self::placed_isolate`]).
        // **Cost:** one reference count per spawn, and nothing for a unit
        // placed as one mapping.
        if let Some(table) = self.unit_calls.clone() {
            child.install_calls(table);
        }
        child.debug = self.debug;
        child.debug_ceiling = self.debug;
        child.stmt_hits = self.stmt_hits.clone();
        child.run_hits = self.run_hits.clone();
        child.query_sites = self.query_sites.clone();
        child.run_profile = self.run_profile.clone();
        child.debug_sinks = self.child_sinks();
        child.origin = self.origin.clone();
        child.module_links = self.module_links.clone();
        // The effective configuration, overlay included — see the doc above for
        // why the copy goes this way round and not through the snapshot alone.
        child.config = self.config.clone();
        // And the `grants:` narrowing laid over it: a task is part of its
        // request, so it may ask for no capability the request gave up.
        // **Cost:** one `Arc` clone per spawn.
        child.grant_filter = self.grant_filter.clone();
        // The copy site table is the program's, so the task shares it. The task counts nothing:
        // only the request's own context writes a `copies` record, so counts kept here would be
        // read by nobody.
        child.copy_sites = self.copy_sites.clone();
        child.runtime_error_class = self.runtime_error_class.clone();
        // One word, and the table behind it is the process's, so a task
        // resolves by name everything the request it belongs to could.
        child.core_classes = self.core_classes;
        // The program's route and command tables, because a task runs the
        // request's program. Without them, `Core\Router::url` of a method
        // reference passed as a value throws in a task, and `Core\Router::match`
        // returns `null`. **Cost:** two reference counts per spawn.
        child.routes.clone_from(&self.routes);
        // And the extension set the program was compiled against, because a task's
        // first call may be the request's first.
        child.unit_extensions.clone_from(&self.unit_extensions);
        child.commands.clone_from(&self.commands);
        // The safepoint word is the tree's, which the task was made over: a
        // task is part of this request, so a stop that reaches the request
        // reaches the task whether it was spawned before the flag was raised or
        // after it. This call also marks the task as off the tree's root.
        child.share_safepoint_with(self);
        // The memory reading and its ceiling the same way: a task allocates on
        // the core's balance its request is measured on, so it reads that
        // balance from the request's zero point and is stopped at the request's
        // ceiling. A task with a zero point of its own would read only what it
        // allocated, under no ceiling at all.
        child.memory_base = self.memory_base;
        child.memory_limit = self.memory_limit;
        child.fatal_reserve = self.fatal_reserve;
        // **Armed here, after the safepoint word above**, because the allocator
        // refuses only what is armed. [`Self::sharing`] armed nothing on this
        // stack, and the scheduler's `leave_this_stack` and
        // `arm_on_this_stack` carry whatever the context armed onto the task's
        // stack. Without this line, that is nothing, and a task's allocation is
        // refused by no ceiling and only seen at the next poll, after it was
        // made. **Cost:** one arm per spawn, nothing per allocation.
        child.arm_memory_ceiling();
        // The response ceiling by the same reasoning: a task's writes are
        // counted on the core's total the request reads from its own zero
        // point, so a task polls the request's reading against the request's
        // `max_output`, and a slot writing past it fails the request.
        child.output_base = self.output_base;
        child.output_limit = self.output_limit;
        // Sealed rather than empty: `rule:concurrency/after-response-outlives-the-connection`'s queue is the *request's*, and
        // one on a child would be drained by nobody and released when the child
        // ended. `crate::deferred` is the one home for that rule and for why a
        // refusal is the only honest answer to a registration nothing would run.
        child.deferred = None;
        // `rule:core-classes/html-later`'s token is the request's, so a slot a
        // task registers carries the same one; the slots themselves are the
        // task's own.
        child.later = self
            .later
            .as_ref()
            .map(|slots| Box::new(slots.sharing_token()));
        // A task a slot starts is still inside the slot, so the head stays
        // closed to it.
        child.in_later = self.in_later;
        // A task deferred work starts runs after the response too.
        child.in_deferred = self.in_deferred;
        // Its children end with it, and their report says so.
        child.task_child = true;
        // A slot and after-response work are children started once the main
        // script is over, so `Core\Response::sendSlotted()` throws in them too.
        child.main_ended = self.main_ended;
        // A slot reads the request's session, and so does a task it starts.
        child.lent_session = self.lent_session.clone();
        // A task reads the same objects as its request, so it sees the same
        // `initProperty` calls in flight and waits for one another task runs.
        // Its own calls are its own (`late_init`'s module doc).
        child.late_table = std::cell::OnceCell::from(std::rc::Rc::clone(self.late_table()));
        child
    }

    /// A context for an **isolate** — the other half of the pair
    /// [`Ctx::child`] opens, and the one place the two part.
    ///
    /// `rule:statements/an-isolate-has-its-own-statics`:
    /// an isolate's arena is an ownership root of its own, so its
    /// static-property base is **its own** rather than an alias of this
    /// request's. That single difference is the whole of `rule:security/isolate-shares-nothing`'s "globals,
    /// class statics and runtime-defined constants are fresh", and it is why
    /// this constructor is safe where [`Ctx::child`] is `unsafe`: nothing in
    /// the returned context points into this one, so there is no
    /// parent-outlives-child obligation for a caller to discharge.
    ///
    /// The store starts **empty**, not merely fresh. Slot numbering is the
    /// child unit's, baked into the code that will run here, so the caller arms
    /// it with that unit's own defaults through
    /// [`install_statics`](Ctx::install_statics) — which is
    /// `nvs_codegen::Unit::install_in`'s job, exactly as it is for a request.
    /// A child whose entry is a *method* has no second unit and therefore no
    /// second `install_in`, so it is built by [`Self::method_isolate`] instead.
    ///
    /// What crosses is what `rule:security/isolate-shares-nothing`'s table calls request-wide and immutable:
    /// the debug flags, the origin, the runtime error class table (compiled
    /// code, shared by design), the deadline word and the safepoint word, since
    /// a budget is accounted at the root of the request tree and never per
    /// isolate. Both cross as the *word* and not as its value — one store stops
    /// the whole tree, whenever in the child's life it happens — and
    /// [`Self::deadline`]'s and [`Self::safepoint`]'s field docs own why a
    /// copy was the wrong half of that. The output sink is the caller's,
    /// because `output: 'capture'` and `output: 'inherit'` differ in nothing
    /// else.
    ///
    /// **The memory ceiling crosses as what is left of it, and that is what
    /// makes the budget the tree's.**
    /// `rule:security/isolate-shares-nothing`'s table charges a child's memory and a child's output to the
    /// root, and both counters are the thread's ([`crate::budget`]) with the
    /// child's own zero point taken here by [`Self::new`]: a child reads back
    /// its own share, and the root's base predates every child so its reading
    /// holds all of them at once. What bounds the child is therefore the root's
    /// ceiling less what the tree had already spent — the number
    /// [`PlacedIsolate`] hands a child built on another core — and the
    /// threshold that arming writes is *absolute*, so this child's base plus its
    /// remainder is the root's base plus the root's ceiling. It is armed on the
    /// child rather than left standing on the root because a root parked in a
    /// join polls nothing: a refusal at the allocation that asks is the only
    /// thing between a runaway child and the machine
    /// (`rule:security/isolate-budget-is-the-trees`). A child handed a ceiling
    /// of its own — [`Self::set_memory_limit`], [`Self::set_output_limit`] —
    /// narrows itself further and can never widen the tree.
    ///
    /// A thread's balance says all of that only while the tree is one core's.
    /// The child that is *not* — one placed on another core, made through
    /// [`Self::join_tree`] rather than here — publishes its share into the
    /// counters its tree shares ([`TreeState`]), and a reading taken on the
    /// root's core adds them. That is the same division in a second place
    /// rather than a second budget: the arithmetic is still one tree's, and the
    /// pair exists because a thread-local cannot be read from the thread that
    /// did not open it.
    ///
    /// **What it spends:** one `Ctx` per in-flight isolate plus its own statics
    /// store once armed, both freed when that isolate ends. O(in-flight), per
    /// `rule:programs/memory-priority`.
    #[must_use]
    pub fn isolate(&self, output: OutputSink) -> Self {
        self.isolate_in_trace(output, crate::trace_context::TraceContext::started())
    }

    /// [`Self::isolate`] in a trace that is already decided, such as the one
    /// the door read for a served request. The child draws no ids.
    ///
    /// **What it spends:** what [`Self::isolate`] does, less three draws from
    /// the thread's random generator.
    #[must_use]
    pub fn isolate_in_trace(
        &self,
        output: OutputSink,
        trace_context: crate::trace_context::TraceContext,
    ) -> Self {
        let mut isolate = self.copied_to_isolate(output, trace_context);
        isolate.deadline = std::sync::Arc::clone(&self.deadline);
        isolate.share_safepoint_with(self);
        // After the word above, and that order is load-bearing for
        // [`PlacedIsolate::build`]'s reason: the setter below arms the
        // allocator with this context's safepoint address beside the number,
        // and until the line above ran that address was a fresh word of this
        // child's own, which nothing in the tree would ever poll.
        // The rest of the output ceiling, because this context may poll
        // nothing while the child writes: one that waits in a join does not.
        // A child that is the root of its tree takes the whole ceiling
        // instead ([`Self::take_tree_output_limit`]). No CPU ceiling: the
        // watchdog stops the tree at the root's.
        isolate.hold_to_tree(Remains {
            memory: remaining(self.memory_limit, self.memory_used()),
            output: remaining(self.output_limit, self.output_used()),
            cpu: 0,
        });
        // **Not** sealed, unlike [`Self::child`], and the difference is the one
        // `rule:concurrency/after-response-outlives-the-connection` draws: an isolate runs a whole program, so the frame
        // that produced its answer returning is a trigger it has, where a
        // `Core\Task` child's returning is not the end of anything a response
        // could be. `Self::new` above already gave this context its queue and
        // `nvs_host::isolate`'s completion path is what drains it.
        isolate
    }

    /// A context that is the root of a tree of its own, with everything
    /// `rule:security/isolate-shares-nothing` calls request-wide copied into
    /// it, and with no ceiling. The two callers decide the rest:
    /// [`Self::isolate_in_trace`] joins the tree of `self`, and
    /// [`Self::handler_isolate`] keeps the new one.
    fn copied_to_isolate(
        &self,
        output: OutputSink,
        trace_context: crate::trace_context::TraceContext,
    ) -> Self {
        let mut isolate = Self::in_trace(output, trace_context);
        // Whatever the parent is: a `spawn script` child of a request is not
        // that request, and a host that runs this child as something else
        // stores that after.
        isolate.run_kind = RunKind::Isolate;
        // Request-wide, and therefore copied. `statics` is deliberately absent:
        // it stays null until this context is armed with the child unit's own
        // defaults, which is the difference this constructor exists for.
        isolate.debug = self.debug;
        isolate.debug_ceiling = self.debug;
        isolate.stmt_hits = self.fresh_hits();
        isolate.run_hits = self.run_hits.clone();
        isolate.run_profile = self.run_profile.clone();
        isolate.debug_sinks = self.child_sinks();
        isolate.origin = self.origin.clone();
        isolate.module_links = self.module_links.clone();
        // The configuration **including the parent's overlay**, so a child
        // starts from the values in force where it was spawned rather than from
        // the file. That is the direction `rule:security/isolate-shares-nothing`'s table wants: a parent that
        // narrowed a limit for itself has narrowed it for the tree beneath it,
        // and a child re-reading the snapshot would silently widen it back.
        isolate.config = self.config.clone();
        // And the grant narrowing laid over it, for the same reason one line
        // up: a parent held to a shorter list of capabilities has narrowed the
        // tree beneath it, and a child that started from the overlay alone
        // would read back the names its parent gave up.
        isolate.grant_filter = self.grant_filter.clone();
        // One deeper than whatever spawned it, and carrying the same ceiling.
        // The ceiling is *copied* rather than re-read out of the configuration
        // this constructor just cloned, for the reason the overlay crosses at
        // all: a parent that narrowed its own recursion ceiling has narrowed it
        // for the tree beneath it, and a child re-reading the file would widen
        // it back. Saturating because a depth that reached `u32::MAX` is past
        // every ceiling anyone could write, so the arithmetic has no answer the
        // refusal above it would treat differently.
        isolate.script_depth = self.script_depth.saturating_add(1);
        isolate.max_script_depth = self.max_script_depth;
        isolate.runtime_error_class = self.runtime_error_class.clone();
        // `rule:security/isolate-shares-nothing` is about *this request's* state, and the
        // `Core` classes are neither: they are one table the whole process
        // reads, so the child is handed the same word rather than booting
        // without one and refusing a payload its parent could read.
        isolate.core_classes = self.core_classes;
        // The reserve is a slice of the ceiling each caller sets: a child
        // stopped at its ceiling with no reserve would have nothing left to
        // report the breach with (`rule:errors/on-limit`).
        isolate.fatal_reserve = self.fatal_reserve;
        isolate
    }

    /// The shared writes [`Self::isolate`] makes when it copies this context, two for each
    /// shared value it holds: the configuration's snapshot first, then every other value that
    /// another request may hold too. The deadline is left out, because it is this tree's own.
    /// A server counts them for `nvs_diagnostics::shared`, which this crate cannot reach.
    #[cfg(debug_assertions)]
    #[must_use]
    pub fn isolate_copies(&self) -> (u64, u64) {
        let some = |held: bool| if held { 2 } else { 0 };
        (
            some(self.config.is_some()),
            some(self.run_hits.is_some())
                + some(self.run_profile.is_some())
                + some(self.grant_filter.is_some())
                + some(self.runtime_error_class.is_some()),
        )
    }

    /// [`Self::isolate`] for `rule:security/isolate-shares-nothing`'s
    /// **method entry** — a child running a `static` method of the unit *this*
    /// context is already running, rather than another file.
    ///
    /// The one difference from the sibling above is that this constructor arms
    /// the child's statics itself, and it can only do that here: slot numbering
    /// is the *parent's* unit's, so the child unit's own `install_in` — which is
    /// what arms a path entry, from inside the resolver's program — has nothing
    /// to run and no unit to run it from. Everything else about the child is
    /// unchanged, including that the store is **fresh**: `rule:security/isolate-shares-nothing` keeps class
    /// statics unshared whichever form the entry took, and re-materializing the
    /// recipes rather than aliasing the parent's slots is that rule.
    ///
    /// A context that was never armed through [`Self::install_statics`] has no
    /// recipes to hand over and yields a child with an empty store, which is
    /// [`Self::isolate`] exactly. That is the honest answer rather than a
    /// failure: a unit declaring no static property arms an empty list, and the
    /// two are indistinguishable to the compiled code either would run.
    ///
    /// **What it spends:** [`Self::isolate`]'s, plus one materialized slot per
    /// static property the parent's unit declares — the same store a path entry
    /// pays for its own unit, and released with the child.
    #[must_use]
    pub fn method_isolate(&self, output: OutputSink) -> Self {
        let mut isolate = self.isolate(output);
        if let Some(defaults) = self.unit_statics.clone() {
            isolate.install_statics(defaults);
        }
        isolate.constant_arrays.clone_from(&self.constant_arrays);
        if let Some(table) = self.unit_calls.clone() {
            isolate.install_calls(table);
        }
        // The unit's route and command tables, because the child runs this
        // unit's code: compiled and immutable, so shared as the error class
        // table is. The extension set the code was compiled against goes with
        // them. A path entry runs another unit and takes none of the three.
        isolate.routes.clone_from(&self.routes);
        isolate.unit_extensions.clone_from(&self.unit_extensions);
        isolate.commands.clone_from(&self.commands);
        isolate
    }

    /// The memory ceiling [`Self::handler_isolate`] runs under where
    /// `[log] handler_reserve_memory` states none.
    ///
    /// 16 MiB, and a flat number rather than [`Self::reserve_within`]'s
    /// proportion, because there is no ceiling to take a proportion *of*:
    /// `rule:errors/on-limit`'s slice is carved out of the request's own `[limits] memory`,
    /// while `rule:errors/handler-script`'s is the engine's and is the same whatever the request was
    /// allowed. The size is what a whole `.nvs` costs rather than what a
    /// message costs — this reserve compiles and runs a program, where the tier-1 reserve
    /// runs a callable the request already loaded — and 16 MiB is spent here
    /// under `rule:programs/memory-priority`'s
    /// ordering: a handler that cannot report is a failure nobody hears about.
    pub const DEFAULT_HANDLER_RESERVE_MEMORY: usize =
        nvs_config::defaults::LOG_HANDLER_RESERVE_MEMORY;

    /// The CPU ceiling [`Self::handler_isolate`] runs under where
    /// `[log] handler_reserve_time` states none.
    ///
    /// Five seconds, on [`Self::reserve_time_within`]'s reasoning and not its
    /// number: a handler's time is bounded by what writing its report blocks
    /// on, which is a log target or a socket. The number is larger than the tier-1
    /// reserve's 50 ms for the reason the memory half is larger — this one compiles a
    /// script first — and it is a ceiling on a report, not a budget for work.
    pub const DEFAULT_HANDLER_RESERVE_TIME: u64 =
        nvs_config::defaults::nanos(nvs_config::defaults::LOG_HANDLER_RESERVE_TIME);

    /// A context for `rule:errors/handler-script`'s **tier-3 handler** — [`Self::isolate`] with the failing request's
    /// budget left behind.
    ///
    /// The tier's one deliberate exception to `rule:security/isolate-shares-nothing`:
    /// an ordinary isolate spends the tree's budget, which is exactly wrong for
    /// the one isolate whose job is to report that the tree ran out of it.
    /// Everything `rule:security/isolate-shares-nothing` calls request-wide still crosses — the sibling above
    /// is the one home of that list — and these part from it:
    ///
    /// - **A tree of its own**, with its own safepoint word and deadline. A
    ///   time limit that stopped the request leaves its flags raised in the
    ///   request's tree, so a handler in that tree would end at its first poll,
    ///   for precisely the failure it was configured to report. The handler is
    ///   the root of its tree and states the tree's CPU ceiling and
    ///   `wall_time`, which counts from here. `nvs_host::Isolate::start`
    ///   publishes the tree to the core's watchdog, which stops the handler at
    ///   either limit. The debugger's stop handler is copied, so a breakpoint
    ///   in a handler script still stops it.
    /// - **Its own ceilings** — [`Self::DEFAULT_HANDLER_RESERVE_MEMORY`] and
    ///   [`Self::DEFAULT_HANDLER_RESERVE_TIME`], or what the two directives
    ///   state — where an ordinary isolate is held to what is left of its
    ///   tree's. Exceeding one is
    ///   `rule:errors/escalation-ladder`'s "no retry" and nothing else: the handler fails, `nvs-host`'s
    ///   `ladder::escalate` answers `false`, and tier 4 writes the record.
    /// - **A fresh script depth**, because a chain that reached
    ///   `[limits] max_script_depth` is itself one of the failures this handler
    ///   reports, and inheriting the depth would refuse the report on the
    ///   grounds of the thing being reported. What that ceiling guards against
    ///   is guarded here by `nvs_host::ladder`'s thread-local instead, since
    ///   this is the only spawn on the path.
    ///
    /// **What it spends:** nothing between failures. The reserve is a ceiling,
    /// not an allocation, exactly as `[limits] fatal_reserve_memory` is —
    /// the rule's "sized once per worker" is the value's *shape*, a number that
    /// does not vary with the request, and not a pre-allocation. In flight it
    /// is one more `Ctx` with its tree's state, which is [`Self::new`]'s
    /// accounting.
    #[must_use]
    pub fn handler_isolate(&self, output: OutputSink) -> Self {
        let mut handler =
            self.copied_to_isolate(output, crate::trace_context::TraceContext::started());
        handler.script_depth = 0;
        handler.set_debug_stop(self.debug_stop());
        // Written as the handler's spawn record, so a handler script that
        // refreshes its limits keeps the reserve and not the failing tree's
        // remainder.
        handler.hold_to_tree(Remains {
            memory: self
                .configured_handler_reserve()
                .unwrap_or(Self::DEFAULT_HANDLER_RESERVE_MEMORY),
            output: 0,
            cpu: self
                .configured_handler_reserve_time()
                .unwrap_or(Self::DEFAULT_HANDLER_RESERVE_TIME),
        });
        handler.publish_cpu_limit();
        handler.publish_wall_time();
        handler
    }

    /// [`Self::isolate`]'s copy list, as a value that **crosses a thread** —
    /// what a child placed `on: "worker"` is built from on the core that runs
    /// it.
    ///
    /// The two halves of one constructor, split where the thread boundary is:
    /// this one reads the parent, [`PlacedIsolate::build`] writes the child, and
    /// the parent's `Ctx` is never reachable from the far side
    /// (`rule:concurrency/a-wake-never-moves-a-task`). The sub-cap the child
    /// runs under is computed **here**, against what remains of the tree's
    /// budget at the spawn, which is what
    /// `rule:security/isolate-budget-is-the-trees` means by tighter than what
    /// remains and never wider.
    ///
    /// That reading is also what lets a spawn site's own `limits:` and `grants:`
    /// cross with the child. [`PlacedIsolate::narrowed_by`] attaches them and
    /// [`Self::narrow_under`] applies them over there, against the three
    /// ceilings resolved here — which are the whole of what [`Self::narrow`]
    /// reads a parent for, so the far core needs no parent to hold a child to
    /// what was written beside it.
    #[must_use]
    pub fn placed_isolate(&self) -> PlacedIsolate {
        let remains = self.remains();
        PlacedIsolate {
            debug: self.debug,
            stmt_hits: self.fresh_hits(),
            run_hits: self.run_hits.clone(),
            run_profile: self.run_profile.clone(),
            origin: self.origin.clone(),
            module_links: self.module_links.clone(),
            config: self.config.clone(),
            grant_filter: self.grant_filter.clone(),
            script_depth: self.script_depth.saturating_add(1),
            max_script_depth: self.max_script_depth,
            runtime_error_class: self.runtime_error_class.clone(),
            core_classes: self.core_classes,
            unit_statics: self.unit_statics.clone(),
            unit_constants: self.constant_recipes(),
            unit_calls: self.unit_calls.clone(),
            unit_routes: self.routes.clone(),
            unit_extensions: self.unit_extensions.clone(),
            unit_commands: self.commands.clone(),
            deadline: std::sync::Arc::clone(&self.deadline),
            tree: self.tree_handle(),
            memory_limit: remains.memory,
            output_limit: remains.output,
            cpu_limit: remains.cpu,
            fatal_reserve: self.fatal_reserve,
            narrowing: crate::host::Narrowing::default(),
            task: None,
        }
    }

    /// Holds `child` — an isolate this context just made — to what the spawn
    /// site wrote beside it, and to nothing wider.
    ///
    /// The same-core half of one narrowing. All it adds to
    /// [`Self::narrow_under`] is the reading of what this tree has already
    /// spent, which is the one thing a child built on another core cannot take
    /// for itself: there the same numbers cross in [`PlacedIsolate`], resolved
    /// by [`Self::placed_isolate`] where the parent could still be read.
    pub fn narrow(&self, child: &mut Self, narrowing: &crate::host::Narrowing) {
        child.narrow_under(narrowing, self.remains());
    }

    /// What is left of this context's three ceilings, in the units they are
    /// written in — what a sub-cap is clamped against, and what a child placed
    /// on another core is handed in place of the parent that holds them.
    fn remains(&self) -> Remains {
        Remains {
            memory: remaining(self.memory_limit, self.memory_used()),
            output: remaining(self.output_limit, self.output_used()),
            cpu: self.cpu_limit,
        }
    }

    /// Stores `decided` as this context's spawn record and arms it — the one
    /// writer of [`Self::spawn_clamp`] (`rule:security/isolate-budget-is-the-trees`).
    ///
    /// The memory bound is stored as an absolute balance on this thread, so it
    /// still means what the tree had left after the baseline moves. The depth
    /// is the [`Self::max_script_depth`] in force when the record is written.
    /// The ceilings are set to `decided` exactly, and the allocator is armed
    /// last, through the setter, after the tree's safepoint word is in place.
    fn hold_to_tree(&mut self, decided: Remains) {
        let memory = (decided.memory != 0).then(|| {
            let bytes = isize::try_from(decided.memory).unwrap_or(isize::MAX);
            self.memory_base.saturating_add(bytes)
        });
        self.spawn_clamp = Some(SpawnClamp {
            memory,
            output: decided.output,
            cpu: decided.cpu,
            depth: self.max_script_depth,
        });
        self.output_limit = decided.output;
        self.cpu_limit = decided.cpu;
        self.set_memory_limit(decided.memory);
    }

    /// Gives this context — a child of `parent` that is the root of its request
    /// tree — the whole of the output ceiling `parent` states, and takes that
    /// ceiling out of the spawn record.
    ///
    /// For a served request, an upgraded connection, a scheduled run and a
    /// queued job. The host that started one runs no program, so nothing else
    /// would stop it at `[limits] max_output`. No program spawned it either, so
    /// its `Core\Config::set("max_output", …)` moves the ceiling within
    /// `[limits.hard]`, which the record would not allow. A narrowing is applied
    /// after this call and writes the record again ([`Self::narrow`]).
    ///
    /// **What it spends:** two stores per root isolate.
    pub fn take_tree_output_limit(&mut self, parent: &Self) {
        self.output_limit = parent.output_limit;
        if let Some(clamp) = self.spawn_clamp.as_mut() {
            clamp.output = 0;
        }
    }

    /// Lowers each ceiling a refresh just read to the spawn record, where this
    /// context has one. [`Self::refresh_limits`] calls it before it arms the
    /// allocator, so a `Core\Config::set` or `::restore` in a spawned script
    /// never raises a ceiling above what the spawn decided.
    ///
    /// **What it spends:** one subtraction and four compares per refresh, and
    /// one branch for a context no spawn made.
    pub(super) fn clamp_to_spawn(&mut self) {
        let Some(clamp) = self.spawn_clamp else {
            return;
        };
        if let Some(balance) = clamp.memory {
            // Floored at one byte for [`remaining`]'s reason: a record already
            // spent must stay a ceiling and never read as no ceiling.
            let left = usize::try_from(balance.saturating_sub(self.memory_base))
                .unwrap_or(0)
                .max(1);
            self.memory_limit = tighter(self.memory_limit, left);
        }
        self.output_limit = tighter(self.output_limit, clamp.output);
        self.cpu_limit = tighter(self.cpu_limit, clamp.cpu);
        self.max_script_depth = tighter(self.max_script_depth, clamp.depth);
    }

    /// Holds **this** context to `narrowing`, clamped against ceilings a caller
    /// already resolved rather than against a parent it can reach.
    ///
    /// **Two narrowings, two mechanisms, one word.** A sub-cap goes through this
    /// context's own configuration overlay, because `nvs_config::Request::set`
    /// already refuses a value wider than the one in force whoever writes it —
    /// one reader for the number a spawn site writes and the number the file
    /// writes, rather than a second one grown beside it. What that overlay
    /// cannot know is what the tree has already *spent*, so the ceilings it
    /// resolves are clamped against `remains`, and that clamp is the whole of
    /// what `rule:security/isolate-budget-is-the-trees` means by
    /// tighter than what remains. A grant list is an intersection instead: a
    /// grant is a list and not a quantity, and the overlay this context
    /// inherited is still asked underneath it, so a name the parent lacks stays
    /// lacking.
    ///
    /// The resolved sub-cap is folded into the spawn record
    /// ([`Self::hold_to_tree`]), so a later `Core\Config::restore` in the child
    /// takes the overlay back and leaves the sub-cap in force. The refresh
    /// already clamps to the record the constructor wrote, which is what keeps
    /// a copied [`Self::max_script_depth`] from being read wider out of the
    /// file. A child holding no configuration takes no sub-cap at all — there
    /// is no ceiling in force for one to be tighter than.
    fn narrow_under(&mut self, narrowing: &crate::host::Narrowing, remains: Remains) {
        if !narrowing.limits.is_empty() && self.config.is_some() {
            if let Some(config) = self.config.as_mut() {
                for (key, written) in &narrowing.limits {
                    // The refusal is the answer: a sub-cap wider than what is in
                    // force leaves the inherited ceiling standing, which is the
                    // direction that fails closed. `Core\Config::set` reports
                    // the same refusal to a program that can read one, and a
                    // spawn site has nothing to read it with.
                    let _narrowed = config.set(key, written);
                }
            }
            self.refresh_limits();
            self.hold_to_tree(Remains {
                memory: tighter(self.memory_limit, remains.memory),
                output: tighter(self.output_limit, remains.output),
                cpu: tighter(self.cpu_limit, remains.cpu),
            });
        }
        if let Some(names) = &narrowing.grants {
            self.restrict_grants(names);
        }
    }

    /// Narrows what `child` may ask a capability for to the names it was given,
    /// intersected with whatever narrowing it already inherited.
    ///
    /// A name no capability has is dropped rather than refused: it grants
    /// nothing, and dropping it from a list that only ever narrows fails closed.
    /// The names are the spelling `nvs.toml` grants them under, which is the one
    /// spelling either side of this has to learn.
    fn restrict_grants(&mut self, names: &[String]) {
        let asked = names
            .iter()
            .filter_map(|name| nvs_config::capability::Cap::parse(name));
        let kept: Vec<nvs_config::capability::Cap> = match &self.grant_filter {
            Some(held) => asked.filter(|cap| held.contains(cap)).collect(),
            None => asked.collect(),
        };
        self.grant_filter = Some(kept.into());
    }

    /// Whether `cap` survives the `grants:` narrowing this context carries —
    /// `true` for one that carries none.
    ///
    /// Asked *beside* the configuration's own answer and never instead of it
    /// ([`crate::capability::granted`]): this list can only ever subtract, so a
    /// capability the overlay does not hold is not granted by appearing in it.
    #[must_use]
    pub fn grants_allow(&self, cap: nvs_config::capability::Cap) -> bool {
        self.grant_filter
            .as_ref()
            .is_none_or(|kept| kept.contains(&cap))
    }

    /// Runs `body` with `word` as the own-file word a read door compares
    /// (`rule:packaging/a-package-carries-only-its-source-and-what-it-lists`),
    /// and restores the word that was there when it returns, `Err` or `Ok`.
    ///
    /// The `Core\IO` read members call this with the word their call site was
    /// compiled with. A word of `0` approves nothing.
    pub fn with_own_file<T>(&mut self, word: i64, body: impl FnOnce(&mut Self) -> T) -> T {
        let before = std::mem::replace(&mut self.own_file, word);
        let answer = body(self);
        self.own_file = before;
        answer
    }

    /// Whether a read running now carries an own-file word at all.
    #[must_use]
    pub(crate) const fn has_own_file(&self) -> bool {
        self.own_file & nvs_config::capability::OWN_FILE_WORD != 0
    }

    /// Whether the own-file word of the read running now approves the file at
    /// `resolved`, a path [`nvs_config::capability::resolved`] gave.
    #[must_use]
    pub(crate) fn owns_file(&self, resolved: &std::path::Path) -> bool {
        self.has_own_file() && self.own_file == nvs_config::capability::own_file_word(resolved)
    }

    /// The same narrowing as a list — what a `grants:` left this context able to
    /// ask for, and `None` for one no spawn narrowed.
    ///
    /// [`Self::grants_allow`] answers the question a door asks, and this answers
    /// the one a caller that is going to *carry* the narrowing asks:
    /// `Core\Queue::push` records it with the job so the isolate that runs the
    /// job is held to it
    /// (`rule:concurrency/a-jobs-budget-and-grants-are-recorded-at-enqueue`).
    /// Handing the list out widens nothing — the names are the parent's own, and
    /// applying them anywhere still goes through
    /// [`crate::capability::granted`], which asks the configuration underneath.
    #[must_use]
    pub fn grant_filter(&self) -> Option<&[nvs_config::capability::Cap]> {
        self.grant_filter.as_deref()
    }

    /// The base of the static-property storage compiled code loads inline —
    /// the word at [`STATICS_OFFSET`], handed out rather than re-derived.
    ///
    /// Null before [`Ctx::install_statics`] has run, which is safe because a
    /// unit declaring no static emits no instruction that reads it. It is
    /// handed out because the callers that want it cannot reach the field:
    /// `nvs-host`'s group runner, which gives a child the *same* base so a
    /// request has one copy of every static rather than one per task
    /// ([`Ctx::child`]), and a test asserting that it did.
    #[must_use]
    pub fn statics_base(&self) -> *mut Value {
        self.statics
    }

    /// Releases every armed slot and disarms the pointer beside them.
    ///
    /// Each slot owns exactly one reference — [`FieldDefault::materialize`]
    /// hands one over and a static write releases what it overwrote — so this
    /// is one release per slot, never a scan of what compiled code did with
    /// them.
    #[expect(
        unsafe_code,
        reason = "a slot's owned reference is released exactly once here; the \
                  slots were materialized by `install_statics` and no other \
                  owner of them exists"
    )]
    pub(super) fn release_statics(&mut self) {
        let store = std::mem::replace(&mut self.statics_store, Vec::new().into_boxed_slice());
        self.statics = std::ptr::null_mut();
        for value in store.into_vec() {
            unsafe { value.release() };
        }
    }

    /// Takes ownership of the value that crossed into this isolate, so that
    /// releasing the isolate releases it too.
    ///
    /// This is where [`crate::script::Program`]'s "the argument is
    /// transferred" lands. A program is handed one reference and has to put it
    /// somewhere `rule:security/isolate-teardown-is-a-drain-then-a-sweep`
    /// 's wholesale release will reach; this context *is* that ownership
    /// root, so this is the one place with both the reference and the lifetime
    /// in hand. Calling it twice releases what it replaces, and a context that
    /// is never handed one holds `null` and releases nothing.
    ///
    /// The child's own surface for *reading* it is `Core\Script::arguments()`, and
    /// `nvs_stdlib::script`'s module doc is the one home of what that answers.
    /// It reads through [`Self::isolate_argument`] and retains, so this slot
    /// stays the only owner however often the child asks.
    #[expect(
        unsafe_code,
        reason = "this context owned the reference it is replacing, having \
                  been handed it by exactly one earlier call"
    )]
    pub fn set_isolate_argument(&mut self, value: Value) {
        let previous = std::mem::replace(&mut self.isolate_argument, value);
        // SAFETY: `isolate_argument` holds one owned reference or null, and
        // nothing else points at it — the field is private and handed out only
        // by the borrowing accessor below.
        unsafe { previous.release() };
    }

    /// The value that crossed into this isolate, **borrowed**.
    ///
    /// No reference is handed over, exactly as reading any other slot hands
    /// none over: a caller that keeps the value retains it first.
    #[must_use]
    pub fn isolate_argument(&self) -> Value {
        self.isolate_argument
    }
}

/// What a core other than this one is handed to build a placed child's root
/// context — [`Ctx::placed_isolate`]'s answer and [`Self::build`]'s input.
///
/// Every field is a plain value or an [`Arc`](std::sync::Arc) whose contents
/// every core already reads: the request tree's shared state, the deadline word,
/// the configuration snapshot and the compiled unit's class table and
/// static-property recipes. That is the whole of why an isolate's context can be
/// made on a core the spawn never ran on, and it is also the boundary — nothing
/// reachable from a [`Value`] is in here, because a refcount is non-atomic and
/// the argument crosses as bytes instead
/// (`rule:concurrency/on-worker-runs-the-child-on-another-core`).
///
/// **What it spends** (`rule:programs/memory-priority`): one of these per
/// placement in flight, holding one atomic increment on each of those handles
/// and on the parent's origin string, released when the child's context is
/// built.
#[derive(Debug)]
pub struct PlacedIsolate {
    debug: DebugFlags,
    stmt_hits: Option<std::sync::Arc<StmtHits>>,
    run_hits: Option<std::sync::Arc<StmtHits>>,
    run_profile: Option<std::sync::Arc<crate::Profiler>>,
    origin: Option<std::sync::Arc<str>>,
    module_links: Option<std::sync::Arc<nvs_config::mount::Links>>,
    config: Option<nvs_config::Request>,
    grant_filter: Option<std::sync::Arc<[nvs_config::capability::Cap]>>,
    script_depth: u32,
    max_script_depth: u32,
    runtime_error_class: Option<ErrorClass>,
    core_classes: Option<crate::ctx::CoreClasses>,
    unit_statics: Option<std::sync::Arc<[Option<FieldDefault>]>>,
    /// The recipes of the parent's constant arrays. The child's core builds its
    /// own set from them, or takes the one it already has.
    unit_constants: Option<std::sync::Arc<[FieldDefault]>>,
    unit_calls: Option<std::sync::Arc<[usize]>>,
    /// The parent unit's route and command tables and its extension set, which only
    /// [`Self::build_method`] installs, as [`Ctx::method_isolate`] does.
    unit_routes: Option<std::sync::Arc<crate::routes::Routes>>,
    unit_extensions: Option<crate::ctx::ExtensionHost>,
    unit_commands: Option<std::sync::Arc<crate::commands::CommandTable>>,
    deadline: std::sync::Arc<std::sync::atomic::AtomicU64>,
    tree: std::sync::Arc<TreeState>,
    memory_limit: usize,
    output_limit: usize,
    cpu_limit: u64,
    fatal_reserve: usize,
    narrowing: crate::host::Narrowing,
    /// The child's place in its tree's count of running tasks, claimed by the
    /// parent where it placed the child ([`Ctx::claim_task`]) and held by the
    /// context [`Self::build`] makes.
    task: Option<super::TaskSlot>,
}

impl PlacedIsolate {
    /// Holds the child this seed builds to what the spawn site wrote beside it,
    /// the way `crate::host::Narrowing` reaches a same-core child through
    /// `nvs-host`'s `Isolate::narrowed_by`.
    ///
    /// It is carried rather than applied because the context it narrows does not
    /// exist yet: [`Self::build`] makes it on the far core and narrows it there,
    /// against the ceilings this seed already resolved.
    #[must_use]
    pub fn narrowed_by(mut self, narrowing: crate::host::Narrowing) -> Self {
        self.narrowing = narrowing;
        self
    }

    /// Carries the child's place in its tree's count of running tasks to the
    /// core that builds it, where [`Self::build`] hands it to the child's
    /// context.
    #[must_use]
    pub fn holding(mut self, slot: super::TaskSlot) -> Self {
        self.task = Some(slot);
        self
    }

    /// Builds the child's root context, **on the core that will run it**.
    ///
    /// [`Ctx::isolate`]'s body from the other side of the thread boundary, and
    /// the differences from it are the three things being on another core
    /// changes. The tree is joined through [`Ctx::join_tree`] rather than shared
    /// from a parent that is not here, so the child polls the word the root
    /// polls and publishes its share into the counters the root reads. The
    /// sub-cap is *armed*, where a same-core child leaves the ceiling to the
    /// root's own polls: the root cannot see this thread's balance, so what
    /// bounds the child is the number it was handed where it was placed. And the
    /// zero points are this thread's, taken by [`Ctx::new`] below, which is what
    /// makes the share this context publishes its own rather than the far
    /// thread's whole history.
    ///
    /// [`Self::narrowed_by`]'s narrowing lands here for that same reason.
    /// [`Ctx::narrow`] reads a parent only for what its tree has already spent,
    /// and this seed carries that reading, so the spawn site's `limits:` and
    /// `grants:` hold a child on a core the spawn never ran on.
    #[must_use]
    pub fn build(self, output: OutputSink) -> Ctx {
        let remains = Remains {
            memory: self.memory_limit,
            output: self.output_limit,
            cpu: self.cpu_limit,
        };
        let mut child = Ctx::new(output);
        child.run_kind = RunKind::Isolate;
        child.debug = self.debug;
        child.debug_ceiling = self.debug;
        child.stmt_hits = self.stmt_hits;
        child.run_hits = self.run_hits;
        child.debug_sinks =
            DebugSinks::for_child(self.run_profile.as_ref(), &DebugSinks::default());
        child.run_profile = self.run_profile;
        child.origin = self.origin;
        child.module_links = self.module_links;
        child.config = self.config;
        child.grant_filter = self.grant_filter;
        child.script_depth = self.script_depth;
        child.max_script_depth = self.max_script_depth;
        child.runtime_error_class = self.runtime_error_class;
        child.core_classes = self.core_classes;
        child.deadline = self.deadline;
        child.fatal_reserve = self.fatal_reserve;
        child.task_slot = self.task;
        // Before the ceiling below, and that order is load-bearing:
        // [`Ctx::arm_memory_ceiling`] arms the allocator with this context's
        // safepoint address beside the number, and until the tree is joined that
        // address is this context's own fresh word — which nothing in the tree
        // would ever poll.
        child.join_tree(self.tree);
        child.hold_to_tree(remains);
        // After the record above rather than before it, because a sub-cap is
        // only ever tighter: what it clamps is the number just armed, and
        // `remains` is what the parent had left when it placed this child. A
        // seed carrying no narrowing leaves every line of this untouched.
        child.narrow_under(&self.narrowing, remains);
        child
    }

    /// [`Self::build`] for `rule:security/isolate-shares-nothing`'s **method
    /// entry**, which arms its own statics from the parent's unit —
    /// [`Ctx::method_isolate`] across the same boundary.
    ///
    /// The recipes cross because the compiled unit owns them and every core
    /// reads that unit; what the child gets is a store of its own materialized
    /// from them here, which is the same freshness a same-core method entry
    /// gets. A seed carrying none yields [`Self::build`] exactly, for the reason
    /// [`Ctx::method_isolate`] gives: a unit declaring no static property arms an
    /// empty list, and the two are indistinguishable to the code either would
    /// run.
    #[must_use]
    pub fn build_method(self, output: OutputSink) -> Ctx {
        let defaults = self.unit_statics.clone();
        let constants = self.unit_constants.clone();
        let table = self.unit_calls.clone();
        let routes = self.unit_routes.clone();
        let extensions = self.unit_extensions.clone();
        let commands = self.unit_commands.clone();
        let mut child = self.build(output);
        child.routes = routes;
        child.unit_extensions = extensions;
        child.commands = commands;
        if let Some(defaults) = defaults {
            child.install_statics(defaults);
        }
        if let Some(recipes) = constants {
            child.install_constant_arrays(&recipes);
        }
        if let Some(table) = table {
            child.install_calls(table);
        }
        child
    }
}

/// What a spawn decided a child may spend — [`Ctx::hold_to_tree`]'s record,
/// which every refresh of the child's ceilings is clamped to
/// (`rule:security/isolate-budget-is-the-trees`).
#[derive(Clone, Copy, Debug)]
pub(super) struct SpawnClamp {
    /// The memory ceiling as an absolute balance on the child's thread, or
    /// `None` for no ceiling.
    memory: Option<isize>,
    /// The output ceiling in bytes, `0` for none.
    output: usize,
    /// The CPU ceiling in nanoseconds, `0` for none.
    cpu: u64,
    /// The script depth ceiling, `0` for none.
    depth: u32,
}

/// What is left of a context's three ceilings at a spawn, in the units they are
/// written in — [`Ctx::remains`]'s answer.
///
/// A value rather than a second reading of the parent, because the context a
/// placed child is narrowed in is built on a core the parent is not reachable
/// from (`rule:concurrency/a-wake-never-moves-a-task`). The numbers are resolved
/// where they can be read and cross in [`PlacedIsolate`] beside everything else
/// the far core builds from, which is what lets one narrowing have one
/// implementation on both sides of the boundary.
#[derive(Clone, Copy, Debug)]
struct Remains {
    memory: usize,
    output: usize,
    cpu: u64,
}

/// What is left of `limit` once `used` is taken off it, in the unit the ceiling
/// is written in — the sub-cap a child placed on another core runs under.
///
/// `0` in and `0` out, because that is the sentinel for a tree under no ceiling
/// at all. Everything else floors at **one** rather than at zero: a tree that
/// has already spent its whole budget must hand its child a cap it cannot
/// allocate under, and zero is the one number that would instead read as
/// permission to allocate without bound.
fn remaining(limit: usize, used: usize) -> usize {
    if limit == 0 {
        return 0;
    }
    limit.saturating_sub(used).max(1)
}

/// The tighter of two ceilings written in one unit, where `0` is the sentinel
/// for no ceiling at all and so loses to every number beside it.
///
/// [`Ctx::narrow`]'s clamp, and the reason a plain `min` is wrong here: an
/// uncapped side spells itself the smallest number there is, so `min` would read
/// "no ceiling" as the tightest ceiling of all and stop a child that nothing was
/// bounding.
fn tighter<T: Ord + Default>(one: T, other: T) -> T {
    if one == T::default() {
        return other;
    }
    if other == T::default() {
        return one;
    }
    one.min(other)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `rule:security/isolate-shares-nothing`'s "child output against the root's `max_output`", as the two
    /// readings that sentence implies: a child re-bases at `Ctx::new` and so
    /// reads back only its own bytes, while the root's base predates the child
    /// and its reading holds both. The child stops at what the root had left
    /// when it was spawned, which is the write that takes the root past its
    /// own ceiling.
    #[test]
    fn an_isolates_output_is_charged_to_it_and_to_the_root_at_once() {
        let mut root = Ctx::buffered();
        root.set_output_limit(16);
        root.write_output(b"1234").expect("a buffer");
        assert_eq!(root.output_used(), 4);
        assert!(!root.over_output_limit());

        let mut child = root.isolate(OutputSink::Buffer(Vec::new()));
        child.write_output(b"567890").expect("a buffer");
        assert_eq!(child.output_used(), 6, "its own share, and only that");
        assert_eq!(root.output_used(), 10, "the child's bytes are the root's");
        assert!(!root.over_output_limit());

        child.write_output(b"1234567").expect("a buffer");
        assert_eq!(child.output_limit(), 12, "what the root had left");
        assert!(child.over_output_limit());
        assert!(
            root.over_output_limit(),
            "17 bytes written beneath a ceiling of 16"
        );
        assert!(root.output_breach().is_some());
    }

    /// A connection counts each of its requests from zero, so the next one may
    /// write as much as the first.
    #[test]
    fn a_connections_next_request_has_the_whole_output_limit() {
        let mut connection = Ctx::buffered();
        connection.set_output_limit(16);
        for _ in 0..3 {
            connection.reroot();
            assert_eq!(connection.output_used(), 0);
            let mut request = connection.isolate(OutputSink::Buffer(Vec::new()));
            request.take_tree_output_limit(&connection);
            request.write_output(&[b'x'; 16]).expect("a buffer");
            assert!(!request.over_output_limit());
            request.write_output(b"x").expect("a buffer");
            assert!(request.over_output_limit());
        }
    }

    #[test]
    fn installing_statics_materializes_one_slot_per_declared_default() {
        let mut ctx = Ctx::new(OutputSink::Buffer(Vec::new()));
        assert_eq!(ctx.statics_len(), 0);
        ctx.install_statics(std::sync::Arc::from(vec![
            Some(FieldDefault::Int(3)),
            Some(FieldDefault::Str("hi".to_owned())),
            None,
        ]));
        assert_eq!(ctx.statics_len(), 3);
        // Re-arming is what a second request on a reused context does: the
        // previous slots are released, never leaked, and the initializers run
        // again rather than the writes of the request before carrying over.
        ctx.install_statics(std::sync::Arc::from(vec![
            Some(FieldDefault::Int(3)),
            Some(FieldDefault::Str("hi".to_owned())),
            None,
        ]));
        assert_eq!(ctx.statics_len(), 3);
    }

    /// A static slot and the argument slot each have one reference, which the
    /// next value or the context's end gives back once.
    #[test]
    fn a_replaced_static_or_argument_is_released_once() {
        let text = crate::NvsStr::new(b"a static long enough to be on the heap");
        let recipes: std::sync::Arc<[Option<FieldDefault>]> =
            std::sync::Arc::from(vec![None, Some(FieldDefault::Int(3))]);
        let mut ctx = Ctx::new(OutputSink::Sink);
        for _ in 0..2 {
            ctx.install_statics(std::sync::Arc::clone(&recipes));
            assert_eq!(text.refcount(), 1, "arming releases the slots before it");
            #[expect(
                unsafe_code,
                reason = "slot 0 is in the store and has `null`, which needs no release"
            )]
            // SAFETY: as the reason says. Compiled code writes a static the same way.
            unsafe {
                *ctx.statics_base() = Value::bytes(text.clone());
            }
        }
        ctx.set_isolate_argument(Value::bytes(text.clone()));
        assert_eq!(text.refcount(), 3);
        ctx.set_isolate_argument(Value::int(1));
        assert_eq!(text.refcount(), 2, "the next argument releases the first");
        ctx.set_isolate_argument(Value::bytes(text.clone()));
        drop(ctx);
        assert_eq!(text.refcount(), 1, "the context's end releases both");
    }

    /// `rule:security/isolate-shares-nothing`'s method entry: the child runs the *parent's* unit, so the
    /// recipes the parent was armed with are what arm it — fresh slots at the
    /// parent's own numbering, and no resolver in the path.
    #[test]
    fn a_method_isolate_arms_its_own_slots_from_the_parents_unit() {
        let mut parent = Ctx::new(OutputSink::Buffer(Vec::new()));
        parent.install_statics(std::sync::Arc::from(vec![
            Some(FieldDefault::Int(3)),
            Some(FieldDefault::Str("hi".to_owned())),
        ]));

        let child = parent.method_isolate(OutputSink::Buffer(Vec::new()));
        assert_eq!(
            child.statics_len(),
            2,
            "the parent's unit declares two, and the child runs that unit"
        );
        assert_ne!(
            child.statics_base(),
            parent.statics_base(),
            "fresh, not aliased: `rule:security/isolate-shares-nothing` keeps class statics unshared"
        );
        // A plain isolate is the other file's, and stays empty until that
        // file's own unit arms it.
        let other = parent.isolate(OutputSink::Buffer(Vec::new()));
        assert_eq!(other.statics_len(), 0);

        // A grandchild works for the same reason the child does: arming a
        // context is what hands it the recipes, so the chain does not run out.
        let grandchild = child.method_isolate(OutputSink::Buffer(Vec::new()));
        assert_eq!(grandchild.statics_len(), 2);

        // And a context nobody armed hands over nothing rather than failing —
        // indistinguishable from a unit that declares no static property.
        let bare = Ctx::new(OutputSink::Buffer(Vec::new()));
        assert_eq!(bare.method_isolate(OutputSink::Sink).statics_len(), 0);
    }

    /// A stand-in for the compiled `static` method an `rule:security/isolate-shares-nothing` method entry
    /// names: it answers with how many static slots the context it was called
    /// on holds, which is the one thing such a child has to have been given
    /// before its first statement runs.
    ///
    /// The exit sweep is the callee's ([`crate::dispatch`]): slot 0 is the
    /// called class and the row declares no parameter, so releasing that one is
    /// the whole of it.
    #[expect(
        unsafe_code,
        reason = "a compiled callee's signature is `NvsFn`, which is a raw \
                  pointer contract with no safe spelling -- this is the same \
                  hand-written stand-in `nvs_stdlib::command`'s dispatch tests \
                  use, and `call_at` guarantees both pointers for the length of \
                  the call"
    )]
    unsafe extern "C" fn monthly(ctx: *mut Ctx, args: *const Value, out: *mut Value) -> i32 {
        // SAFETY: `call_at` hands a callee its caller's context and a slot
        // buffer holding the receiver, both live for this call and neither
        // aliased while it runs.
        unsafe {
            let slots = (*ctx).statics_len();
            (*args).release();
            *out = Value::int(i64::try_from(slots).unwrap_or(-1));
        }
        crate::OK
    }

    /// The item this constructor exists for: a child whose entry is
    /// `Reports::monthly(...)` reaches the class that method is declared in
    /// with no resolver in the path, because the *class table* crossed with the
    /// context and the *statics* were armed from the parent's own recipes.
    /// `crate::script`'s module doc is the home of why those two are the whole
    /// handle.
    #[test]
    #[expect(
        unsafe_code,
        reason = "each call passes no argument, and `monthly` declares no parameter"
    )]
    fn a_method_isolate_reaches_the_class_its_entry_is_declared_in() {
        let mut classes = crate::ClassTable::new();
        let id = classes.define("Reports", &[] as &[&str], &[]);
        #[expect(
            unsafe_code,
            reason = "each row's address is a function of this test that reads the slots \
                      the row declares, or one nothing here calls"
        )]
        unsafe {
            classes.set_methods(
                id,
                vec![crate::MethodRow {
                    name: "monthly".into(),
                    code: (monthly as crate::NvsFn) as *const u8,
                    arity: 0,
                    param_tags: 0,
                    param_names: Default::default(),
                    param_types: Default::default(),
                    public: true,
                    protected: false,
                    native: false,
                    param_classes: Default::default(),
                    param_checks: Default::default(),
                    is_static: true,
                    by_reference: false,
                    declaring: None,
                }],
            );
        }

        let mut parent = Ctx::new(OutputSink::Buffer(Vec::new()));
        parent.set_runtime_error_class(crate::ErrorClass::new(std::sync::Arc::new(classes), id));
        parent.install_statics(std::sync::Arc::from(vec![Some(FieldDefault::Int(3)), None]));

        let mut child = parent.method_isolate(OutputSink::Buffer(Vec::new()));
        let answer = unsafe { crate::call_static(&mut child, "Reports::monthly", &[]) }
            .expect("the stand-in does not throw")
            .expect("the parent's class table crossed, so the label resolves");
        assert_eq!(
            answer.as_int(),
            Some(2),
            "the method ran on a context armed with the parent unit's two slots"
        );

        // The contrast is the point: a *path* entry's isolate carries the same
        // class table — it is a clone of the parent's until its own unit's
        // `install_in` replaces it — and deliberately no statics, because the
        // slot numbering it will run under is the other unit's.
        let mut other = parent.isolate(OutputSink::Buffer(Vec::new()));
        let answer = unsafe { crate::call_static(&mut other, "Reports::monthly", &[]) }
            .expect("the stand-in does not throw")
            .expect("the label resolves there too");
        assert_eq!(
            answer.as_int(),
            Some(0),
            "nothing armed it, and nothing may"
        );

        // A label naming a class this unit does not declare is `None` rather
        // than a throw, which is what lets a spawn report `rule:security/isolate-shares-nothing`'s failure as
        // a value.
        assert!(
            unsafe { crate::call_static(&mut child, "Ledger::monthly", &[]) }
                .expect("no throw")
                .is_none()
        );
    }

    /// `rule:security/isolate-shares-nothing`'s "one ceiling to divide": the flag is the tree's own word, so
    /// the store reaches a child built before the timer fired. The child here
    /// is spawned first because that is the order a copied flag would answer
    /// wrongly, where spawning afterwards would pass either way.
    #[test]
    fn expiring_a_deadline_reaches_a_child_spawned_before_the_timer_fired() {
        let root = Ctx::buffered();
        let early = root.isolate(OutputSink::Sink);
        assert!(!early.deadline_expired());

        root.expire_deadline();
        assert!(early.deadline_expired(), "the child stops with the tree");
        assert!(
            root.isolate(OutputSink::Sink).deadline_expired(),
            "and so does one spawned afterwards",
        );
    }

    /// A peer that never sends and accepts everything — enough to make a
    /// context a connection's.
    #[derive(Debug)]
    struct QuietPeer;

    impl crate::peer::PeerSocket for QuietPeer {
        fn receive(&mut self) -> Result<Option<crate::peer::PeerFrame>, crate::peer::PeerError> {
            Ok(None)
        }

        fn send(&mut self, _frame: crate::peer::PeerFrame) -> Result<(), crate::peer::PeerError> {
            Ok(())
        }

        fn close(&mut self, _why: crate::peer::Closing) {}
    }

    #[test]
    fn a_new_context_is_a_command() {
        assert_eq!(Ctx::buffered().run_kind(), RunKind::Command);
        assert_eq!(Ctx::new(OutputSink::Sink).run_kind(), RunKind::Command);
    }

    /// Whatever the parent is — a command, a request, a job — the child a
    /// constructor makes is an isolate, by each of the four ways one is made.
    #[test]
    fn an_isolate_made_from_any_context_is_an_isolate() {
        let command = Ctx::buffered();
        let mut request = Ctx::buffered();
        request.set_inbound(Inbound::new("GET", "/", ""));
        let mut job = Ctx::buffered();
        job.set_run_kind(RunKind::Job);
        for parent in [&command, &request, &job] {
            assert_eq!(
                parent.isolate(OutputSink::Sink).run_kind(),
                RunKind::Isolate
            );
            assert_eq!(
                parent.method_isolate(OutputSink::Sink).run_kind(),
                RunKind::Isolate
            );
            assert_eq!(
                parent.handler_isolate(OutputSink::Sink).run_kind(),
                RunKind::Isolate,
                "a limit handler has no request of its own"
            );
            assert_eq!(
                parent.placed_isolate().build(OutputSink::Sink).run_kind(),
                RunKind::Isolate
            );
        }
    }

    /// The inbound decides it, so a host that stored another kind — or none —
    /// cannot make a request read as anything else, and a task of the request
    /// is the request too.
    #[test]
    fn a_context_answering_a_request_is_a_request_whatever_kind_was_stored() {
        for stored in [
            RunKind::Command,
            RunKind::Job,
            RunKind::Test,
            RunKind::Isolate,
        ] {
            let mut ctx = Ctx::buffered();
            ctx.set_run_kind(stored);
            ctx.set_inbound(Inbound::new("GET", "/", ""));
            assert_eq!(ctx.run_kind(), RunKind::Request, "stored {stored:?}");
        }
        let mut request = Ctx::buffered();
        request.set_inbound(Inbound::new("GET", "/", ""));
        // SAFETY: `task` is dropped at the end of this scope, before `request`,
        // and nothing runs on it.
        #[expect(unsafe_code, reason = "the child is dropped before its parent")]
        let task = unsafe { request.child() };
        assert_eq!(task.run_kind(), RunKind::Request);
    }

    /// A task runs its request's code on its request's core, so it reads the
    /// same constant arrays. Unarmed, it would read every slot as `[]`.
    #[test]
    fn a_task_reads_its_requests_constant_arrays() {
        let mut request = Ctx::buffered();
        request.install_constant_arrays(&std::sync::Arc::from(vec![FieldDefault::Array(vec![(
            "0".to_owned(),
            FieldDefault::Int(1),
        )])]));
        // SAFETY: `task` is dropped at the end of this scope, before `request`,
        // and nothing runs on it.
        #[expect(unsafe_code, reason = "the child is dropped before its parent")]
        let task = unsafe { request.child() };
        let (ours, theirs) = (
            request.constant_arrays().expect("armed"),
            task.constant_arrays().expect("the task is armed too"),
        );
        assert!(std::rc::Rc::ptr_eq(ours, theirs));
    }

    /// A task runs its request's code, and code placed per source file loads
    /// every call's address from the call table at [`crate::CALLS_OFFSET`]. A
    /// task without it reads address zero at its first call. Its own children
    /// get the handle from it, so the task carries that too.
    #[test]
    fn a_task_reads_its_requests_call_table() {
        let mut request = Ctx::buffered();
        let table: std::sync::Arc<[usize]> = std::sync::Arc::from(vec![0x1000_usize, 0x2000]);
        request.install_calls(std::sync::Arc::clone(&table));
        // SAFETY: `task` is dropped at the end of this scope, before `request`,
        // and nothing runs on it.
        #[expect(unsafe_code, reason = "the child is dropped before its parent")]
        let task = unsafe { request.child() };
        assert_eq!(
            task.calls,
            table.as_ptr(),
            "the word compiled code loads is the request's table"
        );
        let handle = task.unit_calls().expect("the task carries the handle");
        assert!(std::sync::Arc::ptr_eq(&handle, &table));
        let isolate = task.method_isolate(OutputSink::Buffer(Vec::new()));
        assert_eq!(
            isolate.calls,
            table.as_ptr(),
            "and so does an isolate it starts"
        );

        // A unit placed as one mapping has no table, and its task has none either.
        let plain = Ctx::buffered();
        // SAFETY: as above.
        #[expect(unsafe_code, reason = "the child is dropped before its parent")]
        let task = unsafe { plain.child() };
        assert!(task.calls.is_null());
        assert!(task.unit_calls().is_none());
    }

    /// Every way a context makes another one carries its tree's app folder
    /// and server work, which is what a capability default reads. A
    /// configuration that replaces the one a context has keeps the folder.
    #[test]
    fn an_isolate_takes_its_trees_app_folder_and_run() {
        let folder: std::sync::Arc<std::path::Path> = std::path::Path::new("/srv/www/shop").into();
        let mut job = Ctx::buffered();
        job.set_config(std::sync::Arc::new(nvs_config::Snapshot::default()));
        job.set_app_folder(std::sync::Arc::clone(&folder));
        job.set_run_kind(RunKind::Job);
        let wanted = nvs_config::capability::Run::server(Some(&folder));
        let run_of = |ctx: &Ctx| ctx.config().map(|config| config.run().serving);
        let folder_of = |ctx: &Ctx| ctx.config().and_then(nvs_config::Request::folder).cloned();
        for child in [
            job.isolate(OutputSink::Sink),
            job.method_isolate(OutputSink::Sink),
            job.handler_isolate(OutputSink::Sink),
            job.placed_isolate().build(OutputSink::Sink),
        ] {
            assert_eq!(run_of(&child), Some(wanted.serving));
            assert_eq!(folder_of(&child).as_deref(), wanted.folder);
        }
        // SAFETY: `task` is dropped at the end of this scope, before `job`,
        // and nothing runs on it.
        #[expect(unsafe_code, reason = "the child is dropped before its parent")]
        let task = unsafe { job.child() };
        assert_eq!(folder_of(&task).as_deref(), wanted.folder);
        drop(task);

        job.set_config(std::sync::Arc::new(nvs_config::Snapshot::default()));
        assert_eq!(
            job.config().map(nvs_config::Request::run),
            Some(wanted),
            "a new snapshot keeps the run's folder and server work"
        );
    }

    #[test]
    fn a_context_with_a_socket_or_an_upgraded_event_stream_is_a_connection() {
        let mut socket = Ctx::buffered();
        socket.set_run_kind(RunKind::Isolate);
        socket.set_peer(Box::new(QuietPeer));
        assert_eq!(socket.run_kind(), RunKind::Connection);

        let mut stream = Ctx::buffered();
        stream.mark_event_stream(EventStreamDoor::Connection);
        assert_eq!(stream.run_kind(), RunKind::Connection);

        // An event stream that is a response's own body makes no connection.
        let mut own = Ctx::buffered();
        own.mark_event_stream(EventStreamDoor::Response);
        assert_eq!(own.run_kind(), RunKind::Command);
    }
}
