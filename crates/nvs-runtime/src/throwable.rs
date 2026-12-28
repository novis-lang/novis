//! The pending-exception value, and the primitives compiled code calls to
//! raise, inspect and re-take one.
//!
//! # An exception is an ordinary object
//!
//! `Throwable` is the root of a small class tree whose members are
//! *readonly properties* — `message`, `previous`, `backtrace`, `location` —
//! not `getX()` accessors, and user classes extend it directly. So an
//! exception is a [`crate::NvsObj`] like any other: allocated by
//! `nvs_object_new`, refcounted by `nvs_object_retain`/`nvs_object_release`,
//! read by an ordinary `FieldGet`. There is no second representation here, and
//! no `Ty::Throwable` in the IR.
//!
//! What survives is the part the *runtime* owns: which object is pending, and
//! growing its backtrace as a throw travels. Both need to reach two slots of
//! an object they otherwise know nothing about, which is what [`MESSAGE_SLOT`]
//! and friends are for.
//!
//! # The slot indices are load-bearing
//!
//! `crate::object` lays a subclass's slots out *after* its parent's, and
//! `Throwable` is the root of every exception class in existence — so
//! `message` is slot 0 and `backtrace` slot 2 for `LogicError`, for a user's
//! `ConfigError extends Throwable`, and for anything else that can be thrown.
//! `nvs_hir::errors::PROPERTIES` is the one home for that order; the constants
//! below restate the indices this crate needs because `nvs-runtime`
//! depends on nothing (see [`crate`]'s own docs), and
//! `nvs-codegen`'s `the_runtime_and_the_compiler_agree_on_every_throwable_slot`
//! is the test that holds the two together.
//!
//! # The backtrace is the raise's own frame, then the ones it unwinds out of
//!
//! [`Thrown::capture_site`] writes the raising frame at the raise, from the
//! site the `throw` was compiled with, and [`nvs_trace_push`] adds one more
//! label from the *error* path of each compiled frame the throw then travels
//! out of — never from a push/pop record kept on the way in. That is the whole
//! reason `rule:errors/propagation` can claim a
//! call costs a compare-and-branch: a frame-record scheme would move the cost
//! onto the success path, which is the path that runs. What a raise spends
//! instead is one rendered label, once, which is
//! `rule:errors/throw-is-not-slower`'s stated price.
//!
//! That first frame is provisional. A site blob names the enclosing member and
//! never the label a script frame carries, so the compiler's own rendering
//! replaces it ([`Thrown::replace_innermost_frame`]) the moment the throw
//! leaves the frame that raised it, and the trace holds each frame exactly
//! once. It stands where the throw never leaves — a `catch` in the raising
//! frame, the one place no landing block pushes anything (`nvs_ir`'s
//! `Terminator::Catch`) — so an exception caught beside its own `throw`
//! carries that frame rather than an empty trace.
//!
//! Every raise names the frame it happened in, by one of two routes. A `throw`
//! and a checked operator's inline raise ([`nvs_raise_new`]) each carry the
//! site of the statement they were compiled in and render the frame
//! themselves. A helper raising its own [`crate::Fault`] carries no site, so
//! [`nvs_raise_site`] renders it instead — called on that same never-pushes
//! edge, from the statement whose call failed, and writing only where nothing
//! already named a frame, so an exception arriving from a callee passes
//! through untouched.
//!
//! Two things no raise produces. The frames *below* it: PHP snapshots the
//! whole stack at construction, and matching that needs a walk of Novis's own
//! frame chain. And the `location` of a helper's fault that *propagates* out
//! of the frame it was raised in — that trace opens at the frame it unwound
//! out of, as it always has, while the property stays empty, because a pushed
//! label is a rendering rather than the datum a `location` is read back from,
//! and the datum reaches that frame only through an operand on the helper
//! ABI's own signature: a cost on the path where the call succeeds, which is
//! the one `rule:errors/throw-is-not-slower` prices.

use crate::ctx::Ctx;
use crate::object::{ClassDesc, NvsObj, ObjHeader};
use crate::{NvsArray, Value};

/// One backtrace frame, taken apart from the label the throw pushed.
///
/// A frame is *one label* on the wire — `nvs_ir::Lowering::frame_label` renders
/// `Class::member() at file:line` into the compiled unit's data section and
/// [`nvs_trace_push`] appends it — so the parts are read back here rather than
/// pushed one by one. That is what keeps `rule:errors/throw-is-not-slower`'s
/// claim about the success path: a frame costs the error path a pointer and a
/// length, and nothing at all is spent on the path that returns.
///
/// A label that does not carry a site — one the runtime pushed for itself —
/// keeps the whole of it as [`Self::function`], and [`Self::label`] hands that
/// same text back unchanged.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Frame {
    /// The member the frame was running — `Class::member`, or a script's own
    /// label — without the `()` a rendering adds.
    pub function: String,
    /// The file it was written in, absent for a label that carries no site.
    pub file: Option<String>,
    /// Its one-based line, on the same terms.
    pub line: Option<u32>,
}

impl Frame {
    /// `label` taken apart, in the one form a pushed frame has.
    #[must_use]
    pub fn of(label: &str) -> Self {
        let Some((function, site)) = label.split_once("() at ") else {
            return Self {
                function: label.to_owned(),
                file: None,
                line: None,
            };
        };
        let (file, line) = match site.rsplit_once(':') {
            Some((file, line)) => match line.parse() {
                Ok(line) => (file, Some(line)),
                Err(_) => (site, None),
            },
            None => (site, None),
        };
        Self {
            function: function.to_owned(),
            file: Some(file.to_owned()),
            line,
        }
    }

    /// The frame as the label it was pushed as — [`Self::of`]'s inverse, which
    /// is what `#0`-first renderings of a trace are built from.
    #[must_use]
    pub fn label(&self) -> String {
        match (&self.file, self.line) {
            (Some(file), Some(line)) => format!("{}() at {file}:{line}", self.function),
            (Some(file), None) => format!("{}() at {file}", self.function),
            (None, _) => self.function.clone(),
        }
    }

    /// The frame as `rule:errors/record-producers`'s node, `depth` frames out
    /// from the throw.
    #[must_use]
    pub fn node(&self, depth: usize) -> nvs_render::Node {
        nvs_render::Node::Frame {
            depth,
            function: nvs_render::Rendered::new(&self.function),
            file: self.file.clone(),
            line: self.line,
        }
    }
}

/// The slot `Throwable::$message` occupies — see this module's docs.
pub const MESSAGE_SLOT: usize = 0;
/// The slot `Throwable::$previous` occupies.
pub const PREVIOUS_SLOT: usize = 1;
/// The slot `Throwable::$backtrace` occupies.
pub const BACKTRACE_SLOT: usize = 2;
/// What a frame with no enclosing member is called in a backtrace: the label
/// the compiler names a program's own top-level statements with.
///
/// Restated here for the reason the slot indices above are — this crate depends
/// on nothing — and `nvs_ir::lower::ENTRY_SCRIPT_LABEL` is its one home;
/// `nvs-codegen`'s `the_runtime_and_the_compiler_spell_a_script_frame_alike` is
/// what holds the two together. A site blob carries the enclosing member and
/// never a frame label ([`crate::source`]), so this is the spelling
/// [`Thrown::capture_site`] renders a file-scope `throw` under, until the frame
/// it is leaving pushes its own.
pub const ENTRY_SCRIPT_FRAME: &str = "<script>";
/// The slot `Throwable::$location` occupies.
pub const LOCATION_SLOT: usize = 3;

/// How many slots any exception class has at minimum — every one of the four
/// above. A descriptor with fewer is not an exception class, and every
/// operation here refuses it rather than reading past the allocation.
pub const SLOT_COUNT: usize = 4;

/// The slot `ParseError::$issues` occupies — the one property that class
/// declares beyond the root's own
/// (`rule:core-classes/derive-reports-every-field`).
///
/// `ParseError` inherits exactly [`SLOT_COUNT`] slots and adds this one, so a
/// descriptor with more than [`SLOT_COUNT`] fields is the only shape it can
/// take. `nvs_hir::errors::ISSUES_SLOT` is the compiler's copy, and
/// `nvs-codegen`'s `the_runtime_and_the_compiler_agree_on_every_throwable_slot`
/// is what holds the two together.
pub const ISSUES_SLOT: usize = SLOT_COUNT;

/// The slot `Core\Db\DbError::$kind` occupies —
/// `rule:core-classes/db-error`'s normalised condition,
/// which `nvs_stdlib::db`'s `statement_failure` fills through
/// [`Ctx::raise_with_slots`].
///
/// Equal to [`ISSUES_SLOT`] and derived the same way rather than from it: these
/// are unrelated siblings that each declare one property beyond the root's own,
/// so each first own slot lands immediately after [`SLOT_COUNT`], and writing
/// either in terms of the other would make an accident look like a rule. `nvs_hir::errors::KIND_SLOT` is the compiler's copy, held to this one
/// by `nvs-codegen`'s `the_runtime_and_the_compiler_agree_on_every_throwable_slot`.
pub const KIND_SLOT: usize = SLOT_COUNT;

/// The slot `Core\Db\DbError::$sqlState` occupies — the five-character code the
/// server sent, beside the [`KIND_SLOT`] normalised from it
/// (`rule:core-classes/db-error`).
///
/// Derived from [`KIND_SLOT`] where that constant is deliberately *not* derived
/// from [`ISSUES_SLOT`]: these two are properties of one class in declaration
/// order, which is a rule, where those are unrelated siblings that merely
/// coincide. `nvs_hir::errors::SQL_STATE_SLOT` is the compiler's copy, held to
/// this one by `nvs-codegen`'s
/// `the_runtime_and_the_compiler_agree_on_every_throwable_slot`.
pub const SQL_STATE_SLOT: usize = KIND_SLOT + 1;

/// The slot `Core\Db\DbError::$driverCode` occupies — the vendor integer, where
/// the driver has one.
///
/// It is `null` on PostgreSQL and always will be: the `SQLSTATE` *is* that
/// server's code, and `nvs_db::ServerError` owns why a second integer invented
/// to fill the shape would be a value with no meaning. The slot exists ahead of
/// the driver that fills it because `rule:core-classes/db-error` fixes the property order, and one added
/// later would move every slot after it.
/// `nvs_hir::errors::DRIVER_CODE_SLOT` is the compiler's copy.
pub const DRIVER_CODE_SLOT: usize = KIND_SLOT + 2;

/// The slot `Core\Db\DbError::$constraint` occupies — the constraint the
/// server's condition names, where it names one
/// (`rule:core-classes/db-error`).
///
/// `nvs_db::ServerError::constraint` is where PostgreSQL's comes from, and it
/// is `Option` there for the same reason this is `?string` here: a unique
/// violation names the index it broke, where a syntax error or a permission
/// has no constraint to name. So `null` is the ordinary answer rather than a
/// driver that has not caught up.
/// `nvs_hir::errors::CONSTRAINT_SLOT` is the compiler's copy, held to this one
/// by `nvs-codegen`'s
/// `the_runtime_and_the_compiler_agree_on_every_throwable_slot`.
pub const CONSTRAINT_SLOT: usize = KIND_SLOT + 3;

/// The slot `Core\Db\DbError::$sql` occupies — the statement that was refused,
/// as the program wrote it (`rule:core-classes/db-error`).
///
/// That rule lets the text ride the throw where it lets no bound value ride it: the
/// SQL is developer-authored and the values are the request's, which is
/// `rule:security/secret-qualifier`'s
/// line and not a judgement made here. It is `?string` because a refusal is not
/// always *of* a statement a caller spelled — `rule:core-classes/db-transactions`'s `BEGIN`, `COMMIT` and
/// `SAVEPOINT` are this runtime's own text — and an unwritten slot already
/// reads `null`. `nvs_hir::errors::SQL_SLOT` is the compiler's copy, held to
/// this one by `nvs-codegen`'s
/// `the_runtime_and_the_compiler_agree_on_every_throwable_slot`.
pub const SQL_SLOT: usize = KIND_SLOT + 4;

/// The slot `Core\Db\DbError::$serverMessage` occupies — the sentence the
/// server wrote, as a `tainted` string (`rule:core-classes/db-error`).
///
/// `message` never holds that sentence: a server's text can quote a bound
/// value, and `message` is plain. `bind::statement_failure` in `nvs-stdlib`
/// writes this slot only for a statement that bound no value, so an unwritten
/// slot reads `null`. `nvs_hir::errors::SERVER_MESSAGE_SLOT` is the compiler's
/// copy, held to this one by `nvs-codegen`'s
/// `the_runtime_and_the_compiler_agree_on_every_throwable_slot`.
pub const SERVER_MESSAGE_SLOT: usize = KIND_SLOT + 5;

/// The slot `Core\Ldap\LdapError::$kind` occupies — the condition of
/// `rule:core-classes/ldap-error`, which `nvs_stdlib::ldap::fault_of` fills.
///
/// Equal to [`KIND_SLOT`] for that constant's reason and not derived from it:
/// the two classes are siblings. `nvs_hir::errors::LDAP_KIND_SLOT` is the
/// compiler's copy, held to this one by `nvs-codegen`'s
/// `the_runtime_and_the_compiler_agree_on_every_throwable_slot`.
pub const LDAP_KIND_SLOT: usize = SLOT_COUNT;

/// The slot `Core\Ldap\LdapError::$code` occupies — the LDAP result code a
/// server sent, left unwritten (and so `null`) where the client found the
/// failure itself. `nvs_hir::errors::LDAP_CODE_SLOT` is the compiler's copy.
pub const LDAP_CODE_SLOT: usize = LDAP_KIND_SLOT + 1;

/// The slot `Core\Mail\SendError::$kind` occupies — whether the same send works
/// later (`rule:core-classes/mail-send-error`). `nvs_stdlib::mail`'s `send_error`
/// fills it and the four after it.
///
/// Equal to [`KIND_SLOT`] for that constant's reason: `IOError` above the class
/// declares nothing. `nvs_hir::errors::SEND_ERROR_KIND_SLOT` is the compiler's
/// copy, held to this one by `nvs-codegen`'s
/// `the_runtime_and_the_compiler_agree_on_every_throwable_slot`.
pub const SEND_ERROR_KIND_SLOT: usize = SLOT_COUNT;

/// The slot `Core\Mail\SendError::$retryAfter` occupies, a `?Core\Time\Duration`.
/// `nvs_hir::errors::SEND_ERROR_RETRY_AFTER_SLOT` is the compiler's copy.
pub const SEND_ERROR_RETRY_AFTER_SLOT: usize = SEND_ERROR_KIND_SLOT + 1;

/// The slot `Core\Mail\SendError::$code` occupies, the reply code or `0`.
/// `nvs_hir::errors::SEND_ERROR_CODE_SLOT` is the compiler's copy.
pub const SEND_ERROR_CODE_SLOT: usize = SEND_ERROR_KIND_SLOT + 2;

/// The slot `Core\Mail\SendError::$status` occupies, the enhanced status or
/// `null`. `nvs_hir::errors::SEND_ERROR_STATUS_SLOT` is the compiler's copy.
pub const SEND_ERROR_STATUS_SLOT: usize = SEND_ERROR_KIND_SLOT + 3;

/// The slot `Core\Mail\SendError::$rejected` occupies, the refused addresses.
/// `nvs_hir::errors::SEND_ERROR_REJECTED_SLOT` is the compiler's copy.
pub const SEND_ERROR_REJECTED_SLOT: usize = SEND_ERROR_KIND_SLOT + 4;

/// The slot `Core\Queue\TryLater::$retryAfter` occupies, a `?Core\Time\Duration`
/// (`rule:concurrency/attempts-are-finite-and-a-dead-letter-is-kept`).
/// `RuntimeError` above the class declares nothing, so it is [`SLOT_COUNT`].
/// `nvs_hir::errors::TRY_LATER_RETRY_AFTER_SLOT` is the compiler's copy.
pub const TRY_LATER_RETRY_AFTER_SLOT: usize = SLOT_COUNT;

/// The slot of a `Core\Time\Duration` that holds its nanoseconds.
/// `nvs_stdlib::time`'s `NANOS_SLOT` is the home, and its test
/// `the_runtime_reads_a_duration_at_its_nanos_slot` holds this copy to it.
pub const DURATION_NANOS_SLOT: usize = 0;

/// `Core\Mail\SendError`, by name, for [`Thrown::retry`].
const SEND_ERROR_NAME: &str = "Core\\Mail\\SendError";

/// `Core\Queue\TryLater`, by name, for [`Thrown::retry`].
const TRY_LATER_NAME: &str = "Core\\Queue\\TryLater";

/// `Core\Queue\GiveUp`, by name, for [`Thrown::retry`].
const GIVE_UP_NAME: &str = "Core\\Queue\\GiveUp";

/// The `Core\Mail\SendError::Kind::TryLater` ordinal. `nvs_stdlib::mail`'s
/// `SEND_ERROR_KIND` is the home, and `nvs_stdlib`'s test
/// `the_runtime_reads_the_try_later_ordinal` holds this copy to it.
pub const SEND_KIND_TRY_LATER: i64 = 0;

/// `Core\Db\DbError`, by name, for [`Thrown::retry`].
const DB_ERROR_NAME: &str = "Core\\Db\\DbError";

/// The `Core\Db\DbError::Kind::Deadlock` and `SerializationFailure` ordinals.
/// `nvs_stdlib::db`'s `ERROR_KIND` is the home, and `nvs_stdlib`'s test
/// `the_runtime_reads_the_conflict_ordinals` holds these copies to it.
pub const DB_KIND_DEADLOCK: i64 = 4;
/// See [`DB_KIND_DEADLOCK`].
pub const DB_KIND_SERIALIZATION_FAILURE: i64 = 5;

/// The hint a deadlock or a serialization failure gives a queued job: one
/// second. The other transaction needs a moment to finish, and a retry at once
/// would most likely meet it again. The queue's own backoff still applies when
/// it is longer.
pub const CONFLICT_RETRY_MS: u64 = 1_000;

/// The length of the `Core\Time\Duration` in `value`, in whole milliseconds and
/// rounded up so a wait is never shorter than the duration, or `None` for
/// `null`, a value that is not a `Duration`, or a length that is not positive.
fn duration_millis(value: Value) -> Option<u64> {
    let ptr = value.obj_ptr()?;
    #[expect(
        unsafe_code,
        reason = "the value is a slot of a live exception this caller borrows, so \
                  the object it points at is live for the call; the handle is never \
                  dropped, so no reference is released"
    )]
    // SAFETY: as the reason says.
    let obj = std::mem::ManuallyDrop::new(unsafe { NvsObj::from_raw(ptr) });
    if obj.class_name() != "Core\\Time\\Duration" || !(DURATION_NANOS_SLOT < obj.field_count()) {
        return None;
    }
    let nanos = u64::try_from(obj.field(DURATION_NANOS_SLOT).as_int()?).ok()?;
    (nanos > 0).then(|| nanos.div_ceil(1_000_000))
}

/// The slot `Core\Db\RolledBack::$reason` occupies —
/// `rule:core-classes/db-transactions`'s abandoned transaction,
/// worded by the program that abandoned it.
///
/// Equal to [`ISSUES_SLOT`] and [`KIND_SLOT`], and derived the same way rather
/// than from either: unrelated classes each declaring one property beyond the
/// root's own is a coincidence of arithmetic, not a rule any of them shares. `nvs_hir::errors::REASON_SLOT` is the compiler's copy, held to this
/// one by `nvs-codegen`'s
/// `the_runtime_and_the_compiler_agree_on_every_throwable_slot`.
///
/// Unlike its siblings this slot's value **is the message**: that rule gives
/// `rollBack` one string and it is both what the exception says and what the
/// property holds, so [`Thrown::new_as`] seeds it rather than making every
/// thrower pass the same text twice.
pub const REASON_SLOT: usize = SLOT_COUNT;

/// The class `Core\Script::finish()` raises, as the name a [`Thrown`] carries.
///
/// `nvs_hir::errors::FINISH_MARKER` is the home of this spelling and of what the
/// class is: a second, parentless root of the exception tree that no `catch` arm
/// matches. The name is restated here for the reason the slot indices above are
/// — `nvs-runtime` depends on nothing (see [`crate`]'s own docs) — and
/// `nvs_types`'s `the_marker_the_runtime_classifies_by_is_the_one_the_compiler_declares`
/// holds the two spellings together.
pub const FINISH_MARKER_NAME: &str = r"Core\Script\Finished";

/// Whether the class that reached a root is the marker [`FINISH_MARKER_NAME`]
/// names rather than a `Throwable` a program could have caught.
///
/// **The one home of that question**, asked by every host that classifies an
/// ending: `nvs-cli` for a `nvs run`, `nvs_host::isolate` for a served request,
/// and `nvs_stdlib::script::run_exit_hooks` for the report. A finish is an
/// ordinary end that travels the throw path, so a host answering `true` here
/// skips the uncaught-throw handler, the escalation ladder and the failure
/// report, and keeps the status its own success path would have given.
///
/// **In this crate rather than beside the registry row that declares the
/// member**, because of the two hosts that ask only one can name `nvs-stdlib`:
/// that crate depends on `nvs-host` for `Core\Http\Client`'s socket, so an edge
/// back would close a cycle. `nvs_stdlib::script` re-exports both of these,
/// which is the spelling every caller outside the host uses.
///
/// It takes the *name* rather than the object because a host asks before it
/// takes anything: [`Ctx::pending_class`] answers while the exception is still
/// pending, which is what leaves the real one in place for the ladder.
#[must_use]
pub fn is_finish(class: &str) -> bool {
    class == FINISH_MARKER_NAME
}

/// Which of the `Core\Error` tree's classes a runtime helper's failure lands in.
///
/// A closed enum rather than a `&'static str` a helper writes, for
/// `nvs_stdlib::registry::CoreTy`'s reason: a misspelled class name would be
/// a silent *runtime* miss — the `catch` clause that was meant to handle it
/// simply would not match — rather than a compile error. The roster is
/// `nvs_hir::errors::TREE`'s exception rows below `Throwable`, since a helper
/// that means "anything at all" means [`Self::Runtime`] — the `Core\Error` tree,
/// plus the classes the rules add to it ([`Self::TestFailure`] among them).
/// That table's other root, the finish marker, is not a failure and is raised
/// by no helper, so it has no entry here.
///
/// `nvs-runtime` depends on nothing (see [`crate`]'s own docs), so the names
/// below restate `nvs_hir::errors::TREE`'s; `nvs-codegen`'s
/// `every_thrown_class_is_in_the_compiler_s_exception_tree` is the test that
/// holds the two together, exactly as
/// `the_runtime_and_the_compiler_agree_on_every_throwable_slot` holds the slot
/// order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum ThrownClass {
    /// `RuntimeError` — "the world said no", which is what a helper failure
    /// with nothing more specific to say is, and the class
    /// [`Ctx::set_runtime_error_class`] installs.
    #[default]
    Runtime,
    /// `LogicError` — a bug in the program: a bad argument, a bad state, a
    /// bad index.
    Logic,
    /// `IOError` — a file, socket or process failed.
    Io,
    /// `ParseError` — input did not match a format this code declared, which
    /// is what `Core\Json::decode` and `Core\Time\DateTime::parse` answer with.
    Parse,
    /// `TimeoutError` — a deadline passed.
    Timeout,
    /// `RecursionError` — the call stack passed
    /// `rule:errors/on-limit`'s
    /// *soft* depth. The hard limit beneath it is a `FATAL` and is not in
    /// this roster at all, because no `catch` ever sees one.
    Recursion,
    /// `ArithmeticError` — overflow (`rule:types/declaration`), division by zero.
    Arithmetic,
    /// `Core\Test\Failure` — a failed assertion
    /// (`rule:testing/failure-ledger`), which that section makes an ordinary `Throwable` precisely so a
    /// composite assertion, a retry wrapper or a test *of* an assertion can
    /// intercept one by name.
    ///
    /// `Core\Test\Failure`, [`Self::CliNotInteractive`], [`Self::DbError`],
    /// [`Self::DbRolledBack`], [`Self::LdapError`] and [`Self::MailSendError`] are the entries in
    /// this roster whose names
    /// are namespaced; `nvs_hir::errors::TREE` says why they are classes in the
    /// tree rather than `nvs_stdlib::registry` rows, and nothing here has to
    /// care, the lookup below being by name either way.
    TestFailure,
    /// `Core\Cli\NotInteractive` — a prompt with no controlling terminal to
    /// read and no default to fall back on
    /// (`rule:tooling/a-prompt-is-a-core-member`).
    ///
    /// A throw rather than a block is the whole of that section's second rule,
    /// and it is `rule:http-server/an-unsafe-or-unbounded-default-is-a-defect`'s
    /// "no spelling for an unbounded wait" on a second surface.
    CliNotInteractive,
    /// `Core\Db\DbError` — the database refused a statement, a connection or a
    /// commit (`rule:core-classes/db-error`): every
    /// failure `Core\Db` reports that the program did not itself choose.
    ///
    /// One class rather than ten, because that rule normalises the condition into a
    /// `kind` instead of naming a type per condition — some of those boundaries
    /// are a driver's rather than the language's. That `kind` is [`KIND_SLOT`]
    /// on the object, beside the raw `sqlState` it was normalised from and the
    /// rest of the row `nvs_hir::errors::OWN_PROPERTIES` declares; the message
    /// next to them is one the rule requires to carry no bound value.
    DbError,
    /// `Core\Db\RolledBack` — a transaction the program itself rolled back
    /// (`rule:core-classes/db-transactions`), propagated out of
    /// the callable that owned it.
    ///
    /// It is not a driver failure and deliberately not the same class as one:
    /// a `catch` distinguishing "I gave up" from "the database said no" is the
    /// whole reason `Core\Db` puts two names in the tree rather than one.
    /// Its `reason` slot is filled by the message the throw carries, which
    /// `nvs_ir::lower::exception`'s synthesized constructor does — there is no
    /// second field for a helper here to write.
    DbRolledBack,
    /// `Core\Ldap\LdapError` — a directory refused an operation, or could not
    /// be reached (`rule:core-classes/ldap-error`). One class with a `kind` at
    /// [`LDAP_KIND_SLOT`] and the result `code` at [`LDAP_CODE_SLOT`], for the
    /// reason [`Self::DbError`] is one class.
    LdapError,
    /// `Core\Mail\SendError` — a mail server or the network failed a send
    /// (`rule:core-classes/mail-send-error`). An `IOError`, with a `kind` at
    /// [`SEND_ERROR_KIND_SLOT`] and the four properties after it.
    MailSendError,
    /// `Core\DeprecatedError` — a use of deprecated code under
    /// `[errors] deprecated = "throw"`
    /// (`rule:errors/a-use-of-deprecated-code-may-log-or-throw`). A
    /// `LogicError`, and [`crate::nvs_deprecated_use`] is its one thrower.
    Deprecated,
    /// `ExtensionError` — an extension's guest trapped
    /// (`rule:packaging/a-guest-crash-throws`). A `RuntimeError` whose message
    /// names the extension, the export and the trap.
    Extension,
    /// `RevokedObjectError` — a use of a revoked object
    /// (`rule:classes/revocable-objects`). A `LogicError`, and
    /// [`crate::revoke::nvs_throw_revoked`] is its one thrower.
    Revoked,
}

impl ThrownClass {
    /// The class's name, as `nvs_hir::errors::TREE` spells it.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Runtime => "RuntimeError",
            Self::Logic => "LogicError",
            Self::Io => "IOError",
            Self::Parse => "ParseError",
            Self::Timeout => "TimeoutError",
            Self::Recursion => "RecursionError",
            Self::Arithmetic => "ArithmeticError",
            Self::TestFailure => "Core\\Test\\Failure",
            Self::CliNotInteractive => "Core\\Cli\\NotInteractive",
            Self::DbError => "Core\\Db\\DbError",
            Self::DbRolledBack => "Core\\Db\\RolledBack",
            Self::LdapError => "Core\\Ldap\\LdapError",
            Self::MailSendError => "Core\\Mail\\SendError",
            Self::Deprecated => "Core\\DeprecatedError",
            Self::Extension => "ExtensionError",
            Self::Revoked => "RevokedObjectError",
        }
    }

    /// Every class in the roster — what a guard test iterates.
    pub const ALL: &'static [Self] = &[
        Self::Runtime,
        Self::Logic,
        Self::Io,
        Self::Parse,
        Self::Timeout,
        Self::Recursion,
        Self::Arithmetic,
        Self::TestFailure,
        Self::CliNotInteractive,
        Self::DbError,
        Self::DbRolledBack,
        Self::LdapError,
        Self::MailSendError,
        Self::Deprecated,
        Self::Extension,
        Self::Revoked,
    ];
}

/// One owned reference to a pending exception object.
///
/// Exists so [`crate::Ctx`] can hold a raw `*mut ObjHeader` without either
/// leaking it or hand-writing a release at every early return — the same job
/// [`NvsObj`] does, except that this one may be *null*, which is the state a
/// failure with no object behind it (a helper fault whose class was never
/// installed) leaves.
#[derive(Debug)]
pub struct Thrown {
    /// Null, or one owned reference.
    ptr: *mut ObjHeader,
}

impl Thrown {
    /// Builds a fresh exception of `class` carrying `message`, with an empty
    /// backtrace — what a helper's bare-message failure is promoted to, and
    /// what `nvs run --fault-inject` produces.
    ///
    /// Returns a null [`Thrown`] if `class` is null or describes fewer than
    /// [`SLOT_COUNT`] slots, which is the "no exception class was installed"
    /// case [`Ctx::set_runtime_error_class`] documents.
    ///
    /// # Safety
    ///
    /// `class` must be null or refer to a live class descriptor that outlives
    /// every instance made from it. It must describe `Throwable` or a class
    /// that extends it, because only the number of its slots is compared, and
    /// the first [`SLOT_COUNT`] are written as `Throwable`'s.
    #[must_use]
    #[expect(
        unsafe_code,
        reason = "the descriptor's liveness is the caller's obligation and \
                  cannot be expressed in the signature"
    )]
    #[deny(
        clippy::expect_used,
        clippy::unwrap_used,
        clippy::panic,
        clippy::unreachable,
        clippy::indexing_slicing,
        clippy::arithmetic_side_effects
    )]
    pub unsafe fn new(class: *const ClassDesc, message: &str) -> Self {
        #[expect(unsafe_code, reason = "forwarding this function's own contract")]
        unsafe {
            Self::new_as(class, ThrownClass::Runtime, message, &[])
        }
    }

    /// [`Self::new`], plus the properties a class below the root declares:
    /// `extra` names each slot and its value, and each value is written there
    /// when the descriptor is wide enough to have it.
    ///
    /// A thrower with nothing to put in a slot passes `&[]`, and the class
    /// then seeds its own. `ParseError::$issues` becomes an empty array, since
    /// the property is declared `array<Issue>` rather than `?array<Issue>` and
    /// reading `null` out of it would be a type the checker ruled out;
    /// `Core\Db\RolledBack::$reason` becomes the message, which is the same
    /// text its synthesized constructor stores (`nvs_ir`'s `ExtraInit::Message`)
    /// and so the only value at which the two ways of building that class
    /// agree. **A seeded default is not a missing value**: with these two, every
    /// property that is not `?T` is written, except in `Core\Db\DbError`,
    /// `Core\Ldap\LdapError` and `Core\Mail\SendError`. Nothing here knows
    /// their values, so their throwers always give the slots.
    /// `thrown` rather than the descriptor's name decides that: a name compare
    /// on every promotion would put a string equality on the throw path, and a
    /// user's `class ConfigError extends Throwable { public int $code; }` also
    /// has a fifth slot — one that must **not** be seeded here. An `extra` that
    /// names a slot is the caller's own statement about a class it resolved,
    /// so it is written without consulting `thrown` at all.
    ///
    /// Takes over every value's reference; releases the ones with no such slot
    /// to go in (a null or too-narrow descriptor, which is
    /// [`Ctx::set_runtime_error_class`]'s "nothing installed" case).
    ///
    /// # Safety
    ///
    /// `class` must be null or refer to a live class descriptor that outlives
    /// every instance made from it. It must describe `Throwable` or a class
    /// that extends it, because only the number of its slots is compared.
    /// Each of `extra`'s values must be one whose
    /// reference is being transferred here, and of the type the class declares
    /// for its slot. The caller names slots of a class it resolved itself,
    /// because nothing here compares a type. For a class with a property that
    /// is not `?T` and that this does not seed, `extra` names that slot. A slot
    /// left out holds `null`, and compiled code would read it as the declared
    /// type.
    #[must_use]
    #[expect(
        unsafe_code,
        reason = "the descriptor's liveness and the value's reference are both \
                  the caller's obligation and cannot be expressed in the signature"
    )]
    #[deny(
        clippy::expect_used,
        clippy::unwrap_used,
        clippy::panic,
        clippy::unreachable,
        clippy::indexing_slicing,
        clippy::arithmetic_side_effects
    )]
    pub unsafe fn new_as(
        class: *const ClassDesc,
        thrown: ThrownClass,
        message: &str,
        extra: &[(usize, Value)],
    ) -> Self {
        let count = if class.is_null() {
            0
        } else {
            #[expect(unsafe_code, reason = "the caller guarantees the descriptor is live")]
            unsafe {
                (*class).field_count()
            }
        };
        if count < SLOT_COUNT {
            for &(_, value) in extra {
                #[expect(
                    unsafe_code,
                    reason = "the caller transferred this reference and there is \
                              no slot to hand it on to"
                )]
                unsafe {
                    value.release();
                }
            }
            return Self::none();
        }
        #[expect(
            unsafe_code,
            reason = "the caller guarantees the descriptor outlives the instance"
        )]
        let obj = unsafe { NvsObj::new(class) };
        obj.set_field(MESSAGE_SLOT, Value::text(message));
        obj.set_field(BACKTRACE_SLOT, Value::array(NvsArray::new()));
        obj.set_field(LOCATION_SLOT, Value::text(""));
        if extra.is_empty() {
            match thrown {
                ThrownClass::Parse if count > ISSUES_SLOT => {
                    obj.set_field(ISSUES_SLOT, Value::array(NvsArray::new()));
                }
                // The property is the message, so a thrower that has one has
                // both. Without this a `Core\Db\RolledBack` raised here reads
                // `$reason` as `null` while a hand-built one carries the text,
                // which is `nvs_ir`'s `ExtraInit::Message` seeding the
                // synthesized constructor — two spellings of one class
                // answering differently.
                ThrownClass::DbRolledBack if count > REASON_SLOT => {
                    obj.set_field(REASON_SLOT, Value::text(message));
                }
                _ => {}
            }
        } else {
            for &(slot, value) in extra {
                if count > slot {
                    obj.set_field(slot, value);
                } else {
                    #[expect(
                        unsafe_code,
                        reason = "the caller transferred this reference and this \
                                  class declares no slot to hand it on to"
                    )]
                    unsafe {
                        value.release();
                    }
                }
            }
        }
        Self {
            ptr: obj.into_raw(),
        }
    }

    /// The absent exception — what a failure with no object behind it holds.
    #[must_use]
    pub const fn none() -> Self {
        Self {
            ptr: std::ptr::null_mut(),
        }
    }

    /// Whether there is no object here at all.
    #[must_use]
    pub const fn is_none(&self) -> bool {
        self.ptr.is_null()
    }

    /// Takes over one reference to `ptr`, which may be null.
    ///
    /// # Safety
    ///
    /// `ptr` must be null or refer to a live object allocation whose
    /// reference is being transferred here. The object is a `Throwable`: its
    /// first [`SLOT_COUNT`] slots are that class's, because the methods here
    /// and a `catch` read them by position. The object's class table must live
    /// as long as this value, because its safe methods and its drop read the
    /// class. A [`Ctx`] holds the table of its unit and drops it after its own
    /// pending exception.
    #[must_use]
    #[expect(
        unsafe_code,
        reason = "reclaiming a reference is the caller's obligation to state"
    )]
    pub const unsafe fn from_raw(ptr: *mut ObjHeader) -> Self {
        Self { ptr }
    }

    /// Gives the reference back, leaving nothing behind to release.
    #[must_use]
    pub fn into_raw(self) -> *mut ObjHeader {
        let ptr = self.ptr;
        std::mem::forget(self);
        ptr
    }

    /// The exception **as a value**, borrowed — `null` where there is no object
    /// at all.
    ///
    /// No reference is handed over, exactly as [`crate::Ctx::limit_handler`]
    /// hands none over: what keeps the object alive across the borrower's use
    /// of it is the reference this `Thrown` is still holding. Its one caller is
    /// [`crate::Ctx::run_uncaught_handler`], which is
    /// `rule:errors/on-uncaught-throw`'s
    /// "the **real `Throwable` object**, not copied data" — so this is
    /// deliberately not a constructor that copies anything.
    #[must_use]
    pub fn as_value(&self) -> Value {
        if self.ptr.is_null() {
            return Value::null();
        }
        Value::from_obj_ptr(self.ptr)
    }

    /// A borrowed handle on the object, or `None` if there is none.
    ///
    /// [`std::mem::ManuallyDrop`] because [`NvsObj::from_raw`] takes over a
    /// reference this value still owns.
    fn borrow(&self) -> Option<std::mem::ManuallyDrop<NvsObj>> {
        if self.ptr.is_null() {
            return None;
        }
        #[expect(
            unsafe_code,
            reason = "the pointer is non-null and this value owns a reference \
                      to it; the handle is never dropped, so the reference is \
                      not released twice"
        )]
        Some(std::mem::ManuallyDrop::new(unsafe {
            NvsObj::from_raw(self.ptr)
        }))
    }

    /// The descriptor of the class this exception was built from, or null for
    /// an absent one — what a by-name conformance test reads its ancestry off.
    #[must_use]
    pub fn class_desc(&self) -> *const ClassDesc {
        self.borrow().map_or(std::ptr::null(), |obj| obj.class())
    }

    /// The rendered name of that class, or `rule:errors/escalation-ladder`'s
    /// generic `Error` where there is no descriptor to read.
    ///
    /// Here rather than beside either caller: `nvs_host::isolate` names the
    /// class of a failed isolate's throw and [`crate::floor`] names it in the
    /// tier-4 record, and the `unsafe` deref both need is this crate's to
    /// state — its unsafe policy is the reason it owns the raw handle at all.
    #[must_use]
    pub fn class_name(&self) -> String {
        let desc = self.class_desc();
        if desc.is_null() {
            return "Error".to_owned();
        }
        #[expect(
            unsafe_code,
            reason = "the descriptor is not null, and it is live as long as this value: \
                      `Self::from_raw` and `NvsObj::new` both require it"
        )]
        unsafe {
            (*desc).name().to_owned()
        }
    }

    /// The exception's `message` property, as an owned string.
    ///
    /// Empty for an absent exception, or for one whose slot somehow does not
    /// hold a string — a diagnostic path never gets to be the thing that
    /// crashes.
    #[must_use]
    pub fn message(&self) -> String {
        self.with_message(|bytes| String::from_utf8_lossy(bytes).into_owned())
    }

    /// [`Self::message`] for a report, cut as [`crate::floor::bounded`] cuts it.
    /// The copy is small, so it asks no memory limit.
    #[must_use]
    pub fn report_message(&self) -> String {
        self.with_message(|bytes| crate::floor::bounded(bytes).into_owned())
    }

    /// [`Self::message`] where the running request can afford the copy, and
    /// [`Self::report_message`] where it cannot. For a caller that gives the
    /// message to a program, which gets it whole within the limit.
    #[must_use]
    pub fn affordable_message(&self) -> String {
        let length = self.message_len();
        if crate::budget::headroom().is_none_or(|room| length <= room) {
            self.message()
        } else {
            self.report_message()
        }
    }

    /// How many bytes the `message` property has, read with no copy.
    pub(crate) fn message_len(&self) -> usize {
        self.with_message(<[u8]>::len)
    }

    /// Calls `read` with the bytes of the `message` property, which are empty in
    /// the cases [`Self::message`] names.
    fn with_message<R>(&self, read: impl FnOnce(&[u8]) -> R) -> R {
        let Some(obj) = self.borrow() else {
            return read(&[]);
        };
        if obj.field_count() < SLOT_COUNT {
            return read(&[]);
        }
        let slot = obj.field(MESSAGE_SLOT);
        read(slot.as_str_bytes().unwrap_or_default())
    }

    /// The exception's `location` property, `file:line`, as an owned string.
    ///
    /// Empty where the raise named no site, and for the reasons
    /// [`Self::message`] is empty.
    #[must_use]
    pub fn location(&self) -> String {
        self.field(LOCATION_SLOT)
            .and_then(|slot| {
                slot.as_str_bytes()
                    .map(|bytes| String::from_utf8_lossy(bytes).into_owned())
            })
            .unwrap_or_default()
    }

    /// Field slot `slot` of this exception, or `None` where there is nothing
    /// to read it from — the borrow-shaped read of a property beyond the four
    /// [`SLOT_COUNT`] every `Throwable` has.
    ///
    /// The bound is the **same `count > slot` guard [`Self::new_as`] writes
    /// through**, and for the same reason: a class narrower than the property
    /// being asked about never had it, so the answer is "nothing here" rather
    /// than the panic [`NvsObj::field`] raises on an out-of-range slot. A slot
    /// index is only meaningful against a class that declares it — `KIND_SLOT`
    /// and `ISSUES_SLOT` are the same number — so a caller reaches this
    /// through [`crate::Ctx::pending_slot`], which asks the class question
    /// first.
    ///
    /// **No reference is taken.** The value is good only while this `Thrown`
    /// is alive, exactly as [`NvsObj::field`] states it; a caller keeping one
    /// past that owes a [`Value::retain`] of its own. Handing the reference
    /// out instead would make the one caller that reads an `int` back release
    /// a scalar to stay balanced.
    #[must_use]
    pub fn field(&self, slot: usize) -> Option<Value> {
        let obj = self.borrow()?;
        (obj.field_count() > slot).then(|| obj.field(slot))
    }

    /// The retry hint this exception gives a queued job, or `None` where it
    /// gives none (`rule:concurrency/attempts-are-finite-and-a-dead-letter-is-kept`).
    ///
    /// Read on the child's side, so the hint crosses the isolate as data and
    /// the object never does (`rule:security/isolate-shares-nothing`). Four
    /// classes give one, and each is sealed, so the name is the whole test:
    ///
    /// - `Core\Mail\SendError` of kind `TryLater` gives its `retryAfter`, and
    ///   of kind `Rejected` or `Unknown` gives [`crate::host::Retry::GiveUp`].
    /// - `Core\Queue\TryLater` gives its `retryAfter`, or nothing where it is
    ///   `null`.
    /// - `Core\Queue\GiveUp` gives [`crate::host::Retry::GiveUp`].
    /// - `Core\Db\DbError` of kind `Deadlock` or `SerializationFailure` gives
    ///   [`CONFLICT_RETRY_MS`], and of any other kind gives nothing.
    ///
    /// A program's own class gives nothing: a job that wants a hint throws
    /// one of the two queue errors.
    #[must_use]
    pub fn retry(&self) -> Option<crate::host::Retry> {
        use crate::host::Retry;
        match self.class_name().as_str() {
            DB_ERROR_NAME => {
                let kind = self.field(KIND_SLOT)?.bits();
                [DB_KIND_DEADLOCK, DB_KIND_SERIALIZATION_FAILURE]
                    .into_iter()
                    .any(|ordinal| Value::enum_int(ordinal).bits() == kind)
                    .then_some(Retry::After(CONFLICT_RETRY_MS))
            }
            SEND_ERROR_NAME => {
                let kind = self.field(SEND_ERROR_KIND_SLOT)?;
                if kind.bits() != Value::enum_int(SEND_KIND_TRY_LATER).bits() {
                    return Some(Retry::GiveUp);
                }
                self.field(SEND_ERROR_RETRY_AFTER_SLOT)
                    .and_then(duration_millis)
                    .map(Retry::After)
            }
            TRY_LATER_NAME => self
                .field(TRY_LATER_RETRY_AFTER_SLOT)
                .and_then(duration_millis)
                .map(Retry::After),
            GIVE_UP_NAME => Some(crate::host::Retry::GiveUp),
            _ => None,
        }
    }

    /// The sentence an uncaught `Core\Queue\TryLater` or `Core\Queue\GiveUp`
    /// adds to its message, or `None` for every other class.
    ///
    /// Both change the retry only when a queued job throws them, and anywhere
    /// else they are ordinary errors
    /// (`rule:concurrency/attempts-are-finite-and-a-dead-letter-is-kept`). The
    /// sentence is true in both places, so the uncaught record needs no
    /// knowledge of where it was thrown.
    #[must_use]
    pub fn queue_note(&self) -> Option<&'static str> {
        match self.class_name().as_str() {
            TRY_LATER_NAME => Some(
                "`Core\\Queue\\TryLater` sets when a queued job runs again. Thrown anywhere \
                 else, it is an ordinary error.",
            ),
            GIVE_UP_NAME => Some(
                "`Core\\Queue\\GiveUp` moves a queued job to the dead-letter table. Thrown \
                 anywhere else, it is an ordinary error.",
            ),
            _ => None,
        }
    }

    /// The `backtrace` property rendered `#0`-first, the form
    /// `nvs run`'s uncaught report prints.
    ///
    /// The `#N ` prefix is applied here rather than stored, so a frame label
    /// never has to know its own depth at the point it is pushed.
    #[must_use]
    pub fn trace_as_string(&self) -> String {
        let mut out = String::new();
        for (index, frame) in self.frames().iter().enumerate() {
            if index > 0 {
                out.push('\n');
            }
            out.push('#');
            out.push_str(&index.to_string());
            out.push(' ');
            out.push_str(&frame.label());
        }
        out
    }

    /// The throw's own declared properties — the ones its class adds past the
    /// [`SLOT_COUNT`] every `Throwable` has — as
    /// `rule:errors/diagnostic-record`'s named nodes, with a `secret` one
    /// redacted.
    ///
    /// The root's own four are not among them: `message` and `location` are
    /// envelope keys of the record built from this, and `backtrace` is its
    /// frames, so carrying them here would be the same datum twice in one
    /// record. What is left is what a user's own `ConfigError` declared, and
    /// `ParseError`'s `issues` — the part of a failure that no other key holds.
    #[must_use]
    pub fn properties(&self) -> Vec<(String, nvs_render::Node)> {
        crate::record::properties_past(self.as_value(), SLOT_COUNT)
    }

    /// Whether the exception's class adds a property past the [`SLOT_COUNT`]
    /// every `Throwable` has. It reads no slot.
    #[must_use]
    pub fn adds_properties(&self) -> bool {
        self.borrow()
            .is_some_and(|obj| obj.field_count() > SLOT_COUNT)
    }

    /// Every backtrace frame, innermost first, taken apart from the label it
    /// was pushed as.
    #[must_use]
    pub fn frames(&self) -> Vec<Frame> {
        self.innermost_frames(usize::MAX)
    }

    /// The first `most` frames of [`Self::frames`].
    #[must_use]
    pub fn innermost_frames(&self, most: usize) -> Vec<Frame> {
        let mut out = Vec::new();
        self.each_label(most, |label| {
            out.push(Frame::of(&String::from_utf8_lossy(label)));
        });
        out
    }

    /// [`Self::frames`] where the running request can afford them and a
    /// [`nvs_render::Node`] of each, and the innermost `fewest` where it cannot.
    ///
    /// It asks for the room without a refusal ([`crate::budget::headroom`]), as
    /// [`crate::floor::affordable`] does, because a shorter trace breaks no limit.
    #[must_use]
    pub fn affordable_frames(&self, fewest: usize) -> Vec<Frame> {
        // The list has its old block beside the new one while it grows, and a
        // label is copied into the frame, into its node and once between.
        const EACH: usize = 3 * size_of::<Frame>() + size_of::<nvs_render::Node>();
        if let Some(room) = crate::budget::headroom() {
            let mut needed = 0_usize;
            self.each_label(usize::MAX, |label| {
                needed = needed.saturating_add(EACH.saturating_add(label.len().saturating_mul(4)));
            });
            if needed > room {
                return self.innermost_frames(fewest);
            }
        }
        self.frames()
    }

    /// Calls `read` with the label of each frame, innermost first, for at most
    /// `most` of them.
    fn each_label(&self, most: usize, mut read: impl FnMut(&[u8])) {
        let Some(obj) = self.borrow() else {
            return;
        };
        if obj.field_count() < SLOT_COUNT {
            return;
        }
        let Some(array) = obj.field(BACKTRACE_SLOT).array_ptr() else {
            return;
        };
        #[expect(
            unsafe_code,
            reason = "the slot holds one reference the object owns; the handle \
                      is never dropped, so that reference is not released here"
        )]
        let handle = std::mem::ManuallyDrop::new(unsafe { NvsArray::from_raw(array) });
        let (mut slot, mut left) = (0, most);
        while left > 0
            && let Some(found) = handle.next_slot(slot)
        {
            if let Some(value) = handle.value_at(found)
                && let Some(bytes) = value.as_str_bytes()
            {
                read(bytes);
                left -= 1;
            }
            slot = found + 1;
        }
    }

    /// The frames and the `previous` chain a recorded uncaught exception keeps, each under its
    /// bound (`rule:testing/a-recorded-exception-keeps-its-frames-and-never-a-value`). A frame is
    /// its function and site alone, so no value of the program is copied. The chain is walked
    /// through the `previous` property, the nearest cause first, and stops at the first value
    /// that is not an object.
    ///
    /// **What it spends:** per call, at most [`crate::spool::FRAMES_MAX`] frames for the
    /// exception and for each of at most [`crate::spool::PREVIOUS_MAX`] links. Its one caller
    /// copies them only for an uncaught exception under `[debug] store`.
    #[must_use]
    pub fn stack(&self) -> crate::spool::Stack {
        use crate::spool::{Link, PREVIOUS_MAX, Stack};
        let (frames, frames_cut) = Stack::bounded(self.spool_frames());
        let mut stack = Stack {
            frames,
            frames_cut,
            ..Stack::default()
        };
        let mut cause = self.field(PREVIOUS_SLOT).and_then(Value::obj_ptr);
        while let Some(ptr) = cause {
            if stack.previous.len() == PREVIOUS_MAX {
                stack.previous_cut = true;
                break;
            }
            // A borrowed view: the object that holds this `previous` keeps it alive, and the
            // view is never dropped, so no reference is taken or released.
            let link = std::mem::ManuallyDrop::new(Self { ptr });
            let location = link.location();
            let (file, line) = match location.rsplit_once(':') {
                Some((file, line)) => (Some(file.to_owned()), line.parse().ok()),
                None => (None, None),
            };
            let (frames, frames_cut) = Stack::bounded(link.spool_frames());
            stack.previous.push(Link {
                class: link.class_name(),
                message: link.report_message(),
                file,
                line,
                frames,
                frames_cut,
            });
            cause = link.field(PREVIOUS_SLOT).and_then(Value::obj_ptr);
        }
        stack
    }

    /// [`Self::frames`] in the spool's shape, up to the one past
    /// [`crate::spool::FRAMES_MAX`] that says the trace is longer.
    fn spool_frames(&self) -> Vec<crate::spool::Frame> {
        self.innermost_frames(crate::spool::FRAMES_MAX + 1)
            .into_iter()
            .map(|frame| crate::spool::Frame {
                function: frame.function,
                file: frame.file,
                line: frame.line,
            })
            .collect()
    }

    /// Whether the `backtrace` property already names a frame.
    ///
    /// The one question [`Ctx::seed_raise_site`] asks. A pending exception
    /// with no frame at all is one no raise rendered a site for and no frame
    /// has been unwound out of, which is exactly a helper's own
    /// [`crate::Fault`] on its way to a `catch` in the frame that called the
    /// helper. Anything else already names where it came from, and a second
    /// label would name a frame twice.
    ///
    /// An object too narrow to hold a backtrace, or a slot holding something
    /// that is not an array, answers `false` on the same terms
    /// [`Self::frames`] returns nothing on: there is no frame there to find.
    #[must_use]
    #[deny(
        clippy::expect_used,
        clippy::unwrap_used,
        clippy::panic,
        clippy::unreachable,
        clippy::indexing_slicing,
        clippy::arithmetic_side_effects
    )]
    pub fn has_frame(&self) -> bool {
        let Some(obj) = self.borrow() else {
            return false;
        };
        if obj.field_count() < SLOT_COUNT {
            return false;
        }
        let Some(array) = obj.field(BACKTRACE_SLOT).array_ptr() else {
            return false;
        };
        #[expect(
            unsafe_code,
            reason = "the slot holds one reference the object owns; the handle \
                      is never dropped, so that reference is not released here"
        )]
        let handle = std::mem::ManuallyDrop::new(unsafe { NvsArray::from_raw(array) });
        handle.count() > 0
    }

    /// Runs `write` over the `backtrace` property's array, in place, and
    /// answers whether it was reached at all.
    ///
    /// The field's own reference is *moved out* of the slot and back in, so
    /// the array's refcount stays at one and copy-on-write never separates —
    /// retaining it first would copy the whole trace once per frame the throw
    /// unwinds through.
    ///
    /// An object with too few fields, or a slot holding something that is not
    /// an array, is left exactly as it stands and answers `false`.
    #[deny(
        clippy::expect_used,
        clippy::unwrap_used,
        clippy::panic,
        clippy::unreachable,
        clippy::indexing_slicing,
        clippy::arithmetic_side_effects
    )]
    fn with_backtrace(&self, write: impl FnOnce(&mut NvsArray)) -> bool {
        let Some(obj) = self.borrow() else {
            return false;
        };
        if obj.field_count() < SLOT_COUNT {
            return false;
        }
        let held = obj.take_field(BACKTRACE_SLOT);
        let Some(array) = held.array_ptr() else {
            // Not an array: put back exactly what was there, unchanged.
            obj.set_field(BACKTRACE_SLOT, held);
            return false;
        };
        #[expect(
            unsafe_code,
            reason = "`take_field` transferred the slot's own reference here, \
                      and `into_raw` hands it straight back to the slot"
        )]
        let mut handle = unsafe { NvsArray::from_raw(array) };
        write(&mut handle);
        obj.set_field(BACKTRACE_SLOT, Value::from_array_ptr(handle.into_raw()));
        true
    }

    /// Appends one frame label to the `backtrace` property, in place, and
    /// answers whether the property is an array.
    ///
    /// A `backtrace` that `Core\Serialize::decode` or the program built may have
    /// the largest integer key, so it has no next key. The label is dropped
    /// then. This runs inside a primitive, where a panic ends the process.
    #[deny(
        clippy::expect_used,
        clippy::unwrap_used,
        clippy::panic,
        clippy::unreachable,
        clippy::indexing_slicing,
        clippy::arithmetic_side_effects
    )]
    pub fn push_frame(&self, label: &str) -> bool {
        self.with_backtrace(|frames| {
            if frames.has_next_key() {
                frames.append(Value::text(label));
            }
        })
    }

    /// Overwrites the innermost frame with `label` — how the compiler's own
    /// rendering of the raising frame supersedes the provisional one
    /// [`Self::capture_site`] wrote, rather than naming that frame twice.
    ///
    /// Appends where there is no frame to overwrite, so a caller that reaches
    /// this for an exception the raise seeded nothing on still records the
    /// frame it was called with.
    #[deny(
        clippy::expect_used,
        clippy::unwrap_used,
        clippy::panic,
        clippy::unreachable,
        clippy::indexing_slicing,
        clippy::arithmetic_side_effects
    )]
    pub fn replace_innermost_frame(&self, label: &str) {
        self.with_backtrace(|frames| {
            let value = Value::text(label);
            match frames
                .count()
                .checked_sub(1)
                .and_then(|innermost| i64::try_from(innermost).ok())
            {
                Some(innermost) => frames.set_index(innermost, value),
                None => frames.append(value),
            }
        });
    }

    /// Fills the `location` property and the innermost backtrace frame from the
    /// carrier the `throw` that is raising this object was compiled with, and
    /// answers whether that frame was written.
    ///
    /// **The throw site, not the construction site** — the same choice the
    /// backtrace beside it already makes, and this module's own header says
    /// why. A rethrow of the same object is a second site and moves it.
    ///
    /// The frame is the raise's own, rendered in the spelling
    /// [`nvs_trace_push`] pushes and off the same decoded datum the location
    /// comes from, so the two cannot disagree about where the throw was. It is
    /// provisional, and [`Self::replace_innermost_frame`] is what supersedes
    /// it; the module header is the whole of why.
    ///
    /// A null carrier leaves both properties exactly as they stand: a `catch`
    /// matching no clause hands the very same reference onward rather than
    /// raising anywhere of its own, and an exception the runtime built for
    /// itself has no site at all — a producer with no source omits the field
    /// rather than rendering it empty
    /// (`rule:errors/a-record-names-where-it-was-produced`).
    ///
    /// **What it spends:** one rendered label and the string the array takes
    /// over, per raise that carries a site, and nothing per frame the throw
    /// then travels through (`rule:errors/throw-is-not-slower`).
    ///
    /// # Safety
    ///
    /// `blob` is null or an address [`crate::source::encode`]'s bytes were
    /// baked at, which is [`crate::source::decode`]'s whole contract.
    #[expect(
        unsafe_code,
        reason = "the blob's liveness is the caller's obligation to state — it is a compiled unit's own data section"
    )]
    #[deny(
        clippy::expect_used,
        clippy::unwrap_used,
        clippy::panic,
        clippy::unreachable,
        clippy::indexing_slicing,
        clippy::arithmetic_side_effects
    )]
    pub unsafe fn capture_site(&self, blob: *const u8) -> bool {
        let Some(obj) = self.borrow() else {
            return false;
        };
        if obj.field_count() < SLOT_COUNT {
            return false;
        }
        // SAFETY: forwarding this function's own contract unchanged — the
        // caller says the blob is null or the bytes a unit baked.
        let Some(source) = (unsafe { crate::source::decode(blob) }) else {
            return false;
        };
        let rendered = crate::source::location(&source);
        obj.set_field(LOCATION_SLOT, Value::text(&rendered));
        self.push_frame(&format!(
            "{}() at {rendered}",
            source.member.as_deref().unwrap_or(ENTRY_SCRIPT_FRAME)
        ))
    }
}

impl Drop for Thrown {
    fn drop(&mut self) {
        if self.ptr.is_null() {
            return;
        }
        #[expect(
            unsafe_code,
            reason = "this value owned exactly one reference to a live \
                      allocation, and this is the one place it is given up. The \
                      release reads the class, which `Self::from_raw` requires to \
                      be live until here"
        )]
        unsafe {
            drop(NvsObj::from_raw(self.ptr));
        }
    }
}

// ---------------------------------------------------------------------------
// The primitives compiled code calls
// ---------------------------------------------------------------------------
//
// Same split `crate::string`'s own primitives are on, for the same reason:
// none of these can fail, so none of them wears `rule:errors/propagation`'s checked-return
// shape. Every one is `extern "C"` and never `extern "C-unwind"`.

/// Makes `thrown` this request's pending exception — what Novis's `throw`
/// lowers to, immediately before the frame branches to its own cleanup path.
///
/// Takes ownership of the reference it is handed: `nvs_ir::lower` retains an
/// aliasing `throw $e;` operand first, exactly the way it retains any other
/// value copied into a second durable slot.
///
/// `source` is the throw's own site, as `nvs_ir::ir::InstKind::SourceConst`
/// carries it, and fills the object's `location` and its innermost backtrace
/// frame through [`Thrown::capture_site`] before the context takes it. The zero
/// word is a raise that is no site of its own, and leaves both standing — along
/// with the mark that says the frame already there is still the provisional one
/// ([`Ctx::raise_sited`]).
///
/// # Safety
///
/// `ctx` must be non-null, aligned and valid for the duration of the call;
/// `thrown` must be null or refer to a live instance of a `Throwable` class
/// whose reference is being transferred here, and the class must live as long
/// as [`Thrown::from_raw`] says, which it does where the table is the one `ctx`
/// has; and `source` must be null or an address [`crate::source::encode`]'s
/// bytes were baked at.
#[expect(
    unsafe_code,
    reason = "compiled code passes the context and exception pointers plus an \
              address in its own data section; the contract cannot be \
              expressed in the signature"
)]
#[deny(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::unreachable,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects
)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nvs_raise(ctx: *mut Ctx, thrown: *mut ObjHeader, source: *const u8) {
    #[expect(
        unsafe_code,
        reason = "the caller guarantees every pointer is valid, that the \
                  exception's reference is being transferred, and that its class \
                  outlives the context's pending exception"
    )]
    unsafe {
        let thrown = Thrown::from_raw(thrown);
        let seeded = thrown.capture_site(source);
        // A raise with no site is a `catch` matching nothing, which hands the
        // same exception onward.
        (*ctx).raise_sited(thrown, seeded, !source.is_null());
    }
}

/// Builds an exception of `class` carrying `message` and makes it this
/// request's pending one — [`nvs_raise`] for a throw compiled code raises by
/// itself, with no Novis `new` behind it.
///
/// The callers are `nvs-codegen`'s checked arithmetic operators, such as `%`
/// with a zero divisor, which must throw `ArithmeticError` rather than trap
/// the process. Such a site has no Novis expression to construct the exception from and no helper
/// call to carry a [`crate::Fault`] out of — the operator is inline machine
/// code — so it names the class itself: compiled code already knows the
/// descriptor's address as a constant, and passes it. (A helper *can* name a
/// class of its own, [`crate::Fault::thrown_as`]; only the bare-message form
/// is promoted to `RuntimeError`, through [`Ctx::set_runtime_error_class`]'s
/// anchor.)
///
/// A null or too-small `class` leaves the pending failure with no object
/// behind it, exactly as [`Thrown::new`] documents; the status the caller
/// returns is unaffected.
///
/// `source` is that operator's own site, as `nvs_ir::ir::Inst::raise_site`
/// carries it and [`nvs_raise`]'s third operand carries a `throw`'s, and it
/// fills the object's `location` and its innermost backtrace frame through
/// [`Thrown::capture_site`] — so a `catch` beside the arithmetic reads the
/// frame it happened in rather than an empty trace. The zero word is a raise
/// with no site of its own, which is [`Ctx::raise`]'s case unchanged.
///
/// # Safety
///
/// `ctx` must be non-null, aligned and valid for the duration of the call;
/// `class` must be null or refer to a live class descriptor that outlives the
/// instance made from it, of `Throwable` or a class that extends it;
/// `message` must be valid for reads of `len` bytes, or
/// `len` must be zero; and `source` must be null or an address
/// [`crate::source::encode`]'s bytes were baked at.
#[expect(
    unsafe_code,
    reason = "compiled code passes the context and descriptor pointers plus a \
              pointer, a length and a site carrier into its own data section"
)]
#[deny(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::unreachable,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects
)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nvs_raise_new(
    ctx: *mut Ctx,
    class: *const ClassDesc,
    message: *const u8,
    len: usize,
    source: *const u8,
) {
    #[expect(
        unsafe_code,
        reason = "the caller guarantees `message` is valid for `len` bytes; \
                  the zero-length case is split out because `from_raw_parts` \
                  rejects a null pointer even for an empty slice"
    )]
    let bytes = unsafe {
        if len == 0 {
            &[][..]
        } else {
            std::slice::from_raw_parts(message, len)
        }
    };
    let text = String::from_utf8_lossy(bytes);
    #[expect(
        unsafe_code,
        reason = "the caller guarantees the descriptor outlives the instance and \
                  extends `Throwable`"
    )]
    let thrown = unsafe { Thrown::new(class, &text) };
    #[expect(
        unsafe_code,
        reason = "the caller guarantees `ctx` is valid and that `source` is \
                  null or bytes a compiled unit baked"
    )]
    unsafe {
        // One decode, two readers — the `location` property and the label the
        // backtrace opens with
        // (`rule:errors/a-record-names-where-it-was-produced`). A raise handed
        // no site renders neither and takes [`Ctx::raise`], so the provisional
        // mark left by whatever failed before it goes with that failure.
        if thrown.capture_site(source) {
            (*ctx).raise_sited(thrown, true, true);
        } else {
            (*ctx).raise(thrown);
        }
    }
}

/// Renders the frame a pending failure was raised in, for the one shape that
/// otherwise records none: a failure caught in the very frame it happened in.
///
/// Every other frame label in a backtrace is pushed by a frame the exception
/// *leaves* ([`nvs_trace_push`]), and a raise compiled code makes renders its
/// own ([`Thrown::capture_site`]). A helper raising its bare [`crate::Fault`]
/// does neither, so a `catch` beside the call that failed would read an empty
/// trace and no `location`. `nvs-codegen` emits this call on the catchable
/// edge of a landing site inside a `try` — `nvs_ir::ir::InstKind::SeedRaiseSite`
/// — where `source` is the carrier for the statement whose call failed.
///
/// It writes only where nothing else did: a `throw` or a checked operator in
/// this same frame already named itself, and an exception that arrived from a
/// callee already names that callee's frame. [`Ctx::seed_raise_site`] is the
/// whole of that judgment.
///
/// **What it spends:** on the caught edge only, one decode of the carrier and
/// one rendered label, and nothing at all on the path where the call
/// succeeded (`rule:errors/throw-is-not-slower`).
///
/// # Safety
///
/// `ctx` must be non-null, aligned and valid for the duration of the call, and
/// `source` must be null or an address [`crate::source::encode`]'s bytes were
/// baked at.
#[expect(
    unsafe_code,
    reason = "compiled code passes its context pointer and a carrier into its \
              own data section"
)]
#[deny(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::unreachable,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects
)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nvs_raise_site(ctx: *mut Ctx, source: *const u8) {
    #[expect(
        unsafe_code,
        reason = "the caller guarantees `ctx` is valid and that `source` is \
                  null or bytes a compiled unit baked"
    )]
    unsafe {
        (*ctx).seed_raise_site(source);
    }
}

/// Records one more frame a pending `THROWN` has unwound out of — called only
/// from a compiled frame's error path, and the authoritative half of the
/// backtrace's mechanism: the first call after a raise replaces the label that
/// raise rendered for itself, and every one after it appends.
///
/// A non-`THROWN` `status` is ignored: a resource-limit or internal failure is
/// not a `Throwable` at all
/// (`rule:errors/escalation-ladder`), so it has
/// no backtrace to grow.
///
/// # Safety
///
/// `ctx` must be non-null, aligned and valid for the duration of the call, and
/// `label` must be valid for reads of `len` bytes, or `len` must be zero.
#[expect(
    unsafe_code,
    reason = "compiled code passes the context pointer plus a pointer and a \
              length into its own data section"
)]
#[deny(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::unreachable,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects
)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nvs_trace_push(ctx: *mut Ctx, label: *const u8, len: usize, status: i32) {
    if status != crate::THROWN {
        return;
    }
    #[expect(
        unsafe_code,
        reason = "the caller guarantees `ctx` is valid and `label` is valid \
                  for `len` bytes; the zero-length case is split out because \
                  `from_raw_parts` rejects a null pointer even for an empty \
                  slice"
    )]
    unsafe {
        let bytes = if len == 0 {
            &[][..]
        } else {
            std::slice::from_raw_parts(label, len)
        };
        (*ctx).push_frame(&String::from_utf8_lossy(bytes));
    }
}

/// [`nvs_trace_push`] for a label that ends just before its line: the frame is
/// `label` followed by `line` in decimal.
///
/// Code placed per source file keeps every line out of its bytes, so its
/// label stops at `file:` and the line comes from the function's base line,
/// which the loader writes, plus the statement's offset from it.
///
/// # Safety
///
/// [`nvs_trace_push`]'s.
#[expect(
    unsafe_code,
    reason = "compiled code passes the context pointer plus a pointer and a \
              length into its own data section"
)]
#[deny(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::unreachable,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects
)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nvs_trace_push_line(
    ctx: *mut Ctx,
    label: *const u8,
    len: usize,
    line: i64,
    status: i32,
) {
    if status != crate::THROWN {
        return;
    }
    #[expect(
        unsafe_code,
        reason = "the caller guarantees `ctx` is valid and `label` is valid \
                  for `len` bytes; the zero-length case is split out because \
                  `from_raw_parts` rejects a null pointer even for an empty \
                  slice"
    )]
    unsafe {
        let bytes = if len == 0 {
            &[][..]
        } else {
            std::slice::from_raw_parts(label, len)
        };
        (*ctx).push_frame(&format!("{}{line}", String::from_utf8_lossy(bytes)));
    }
}

/// Hands the pending exception to a `catch` clause's dispatch, clearing it
/// from the context — `nvs_ir::InstKind::TakeThrown`'s entry point.
///
/// The caller owns the returned reference and must eventually release it.
/// It may be **null**: a helper's bare-message failure has no object behind
/// it unless [`Ctx::set_runtime_error_class`] installed a class to build one
/// from. Every operation a `catch` dispatch performs on the result is
/// null-tolerant — `nvs_object_is_class` answers `false`, so no clause
/// matches and the throw is re-raised unchanged.
///
/// # Safety
///
/// `ctx` must be non-null, aligned and valid for the duration of the call.
#[expect(
    unsafe_code,
    reason = "compiled code passes the context pointer; the contract cannot be \
              expressed in the signature"
)]
#[deny(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::unreachable,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects
)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nvs_take_thrown(ctx: *mut Ctx) -> *mut ObjHeader {
    #[expect(unsafe_code, reason = "the caller guarantees `ctx` is valid")]
    let thrown = unsafe { (*ctx).take_thrown() };
    thrown.into_raw()
}

crate::nvs_helper! {
    /// `nvs_ir::Helper::FinishReplaces`: `Core\Script::finish()` and an error
    /// meet in a `finally`, and the finish wins
    /// (`rule:statements/no-return-leaves-a-finally`). `args[0]` is the object
    /// that goes no further. An error is reported ([`Ctx::report_replaced`]),
    /// so it does not end without a trace. An object that is no `Throwable`,
    /// such as a second finish marker, has nothing to report. The caller keeps
    /// the reference, and `Ok` is `null`.
    ///
    /// **What it spends** (`rule:programs/memory-priority`): one walk of the
    /// class's conformance list and one log record, only where an error and a
    /// finish meet.
    fn nvs_finish_replaces(ctx, args: [1]) {
        let Some(ptr) = args[0].obj_ptr().filter(|ptr| !ptr.is_null()) else {
            return Ok(Value::null());
        };
        #[expect(
            unsafe_code,
            reason = "the caller owns a reference to this object, so it and its descriptor are live"
        )]
        let class = unsafe { &*NvsObj::class_of(ptr) };
        if !class.conforms_to_name("Throwable") {
            return Ok(Value::null());
        }
        // Never dropped, because the caller owns the reference.
        #[expect(
            unsafe_code,
            reason = "the object is live for the call, as above, and the test above found that \
                      its class is under `Throwable`"
        )]
        let lost = std::mem::ManuallyDrop::new(unsafe { Thrown::from_raw(ptr) });
        ctx.report_replaced(&lost);
        Ok(Value::null())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::object::ClassTable;

    use nvs_render::Source;

    /// The [`SLOT_COUNT`] slots in slot order, spelled the way
    /// `nvs_types::error_lib` declares them.
    const SLOT_NAMES: [&str; SLOT_COUNT] = ["message", "previous", "backtrace", "location"];

    /// A class table shaped like the seeded exception tree: `Throwable` with
    /// its four slots, and one subclass of it with none of its own.
    fn tree() -> (ClassTable, *const ClassDesc, *const ClassDesc) {
        let mut table = ClassTable::new();
        let root = table.define("Throwable", &SLOT_NAMES, &[]);
        let leaf = table.define("LogicError", &SLOT_NAMES, &[root]);
        let (root, leaf) = (table.desc(root), table.desc(leaf));
        (table, root, leaf)
    }

    #[test]
    fn a_fresh_exception_has_its_message_and_an_empty_trace() {
        let (_table, root, _) = tree();
        #[expect(unsafe_code, reason = "the table outlives the instance")]
        let e = unsafe { Thrown::new(root, "boom") };
        assert_eq!(e.message(), "boom");
        assert_eq!(e.trace_as_string(), "");
    }

    /// The `location` property as a program reads it.
    fn location_of(e: &Thrown) -> String {
        let held = e
            .field(LOCATION_SLOT)
            .expect("every exception class declares a location slot");
        let bytes = held.as_str_bytes().expect("the slot holds a string");
        String::from_utf8_lossy(bytes).into_owned()
    }

    /// The site a `throw` is compiled with, as `nvs-codegen` bakes it.
    fn site() -> Source {
        Source {
            file: "app/Http/Handler.nvs".to_owned(),
            line: 118,
            member: Some("Handler::respond".to_owned()),
        }
    }

    /// `rule:errors/a-record-names-where-it-was-produced`: the property the
    /// synthesized constructor leaves empty is filled by the raise, from the
    /// carrier the `throw` handed it.
    #[test]
    fn a_thrown_object_reports_a_location_rather_than_an_empty_string() {
        let (_table, _, leaf) = tree();
        let mut ctx = Ctx::buffered();
        #[expect(unsafe_code, reason = "the table outlives the instance")]
        let e = unsafe { Thrown::new(leaf, "boom") };
        assert_eq!(location_of(&e), "");
        let blob = crate::source::encode(&site());
        #[expect(
            unsafe_code,
            reason = "driving the primitive compiled code calls, with this frame's own blob"
        )]
        // SAFETY: the context is this frame's, the exception's one reference is
        // transferred, and the blob outlives the call.
        unsafe {
            nvs_raise(&raw mut ctx, e.into_raw(), blob.as_ptr());
        }
        let raised = ctx.take_thrown();
        assert_eq!(location_of(&raised), "app/Http/Handler.nvs:118");
    }

    /// One construction with two readers: the property a `catch` reads and the
    /// `source` a record producer puts on its envelope come off the same bytes,
    /// so they cannot disagree about where something happened.
    #[test]
    fn the_location_and_a_record_produced_at_the_same_site_agree() {
        let (_table, _, leaf) = tree();
        let mut ctx = Ctx::buffered();
        #[expect(unsafe_code, reason = "the table outlives the instance")]
        let e = unsafe { Thrown::new(leaf, "boom") };
        let blob = crate::source::encode(&site());
        #[expect(
            unsafe_code,
            reason = "driving the primitive compiled code calls, with this frame's own blob"
        )]
        // SAFETY: as above — and the same blob is then read the way a producer
        // reads its own argument 0.
        let produced = unsafe {
            nvs_raise(&raw mut ctx, e.into_raw(), blob.as_ptr());
            crate::source::decode(blob.as_ptr())
        };
        let produced = produced.expect("the bytes a unit bakes decode to the datum");
        assert_eq!(produced, site());
        assert_eq!(
            location_of(&ctx.take_thrown()),
            crate::source::location(&produced)
        );
    }

    /// A raise that is no site of its own — a `catch` matching no clause hands
    /// the very same reference onward — leaves the first throw's answer
    /// standing rather than clearing it.
    #[test]
    fn a_raise_with_no_site_leaves_the_location_the_first_throw_wrote() {
        let (_table, _, leaf) = tree();
        let mut ctx = Ctx::buffered();
        #[expect(unsafe_code, reason = "the table outlives the instance")]
        let e = unsafe { Thrown::new(leaf, "boom") };
        let blob = crate::source::encode(&site());
        #[expect(
            unsafe_code,
            reason = "driving the primitive compiled code calls, with this frame's own blob"
        )]
        // SAFETY: as above, and the second raise is handed the zero word the
        // way an unmatched `catch` is compiled to.
        unsafe {
            nvs_raise(&raw mut ctx, e.into_raw(), blob.as_ptr());
            let onward = ctx.take_thrown();
            nvs_raise(&raw mut ctx, onward.into_raw(), std::ptr::null());
        }
        assert_eq!(location_of(&ctx.take_thrown()), "app/Http/Handler.nvs:118");
    }

    /// `rule:errors/throw-is-not-slower`: the raise renders its own frame, so
    /// the one place no landing block ever pushes a label — a `catch` in the
    /// frame that raised — reads a trace naming that frame rather than an empty
    /// one.
    #[test]
    fn a_throw_caught_in_the_frame_that_raised_it_carries_that_frame() {
        let (_table, _, leaf) = tree();
        let mut ctx = Ctx::buffered();
        #[expect(unsafe_code, reason = "the table outlives the instance")]
        let e = unsafe { Thrown::new(leaf, "boom") };
        let blob = crate::source::encode(&site());
        #[expect(
            unsafe_code,
            reason = "driving the primitive compiled code calls, with this frame's own blob"
        )]
        // SAFETY: the context is this frame's, the exception's one reference is
        // transferred, and the blob outlives the call.
        unsafe {
            nvs_raise(&raw mut ctx, e.into_raw(), blob.as_ptr());
        }
        assert_eq!(
            ctx.take_thrown().trace_as_string(),
            "#0 Handler::respond() at app/Http/Handler.nvs:118"
        );
    }

    /// The label a compiled frame pushes **replaces** the one the raise
    /// rendered for that same frame, and it is the compiler's that survives: a
    /// site blob carries the enclosing member and never the label a script
    /// frame is compiled with.
    #[test]
    fn the_first_frame_a_throw_leaves_replaces_the_one_the_raise_rendered() {
        let (_table, _, leaf) = tree();
        let mut ctx = Ctx::buffered();
        #[expect(unsafe_code, reason = "the table outlives the instance")]
        let e = unsafe { Thrown::new(leaf, "boom") };
        let blob = crate::source::encode(&Source {
            file: "app/main.nvs".to_owned(),
            line: 11,
            member: None,
        });
        #[expect(
            unsafe_code,
            reason = "driving the primitive compiled code calls, with this frame's own blob"
        )]
        // SAFETY: as above — a `throw` at file scope, whose site names no
        // member at all.
        unsafe {
            nvs_raise(&raw mut ctx, e.into_raw(), blob.as_ptr());
        }
        ctx.push_frame("app/main.nvs#3$script() at app/main.nvs:11");
        assert_eq!(
            ctx.take_thrown().trace_as_string(),
            "#0 app/main.nvs#3$script() at app/main.nvs:11"
        );
    }

    /// Only the first: every frame after the one the throw was raised in is
    /// appended, so a trace climbing two frames names both.
    #[test]
    fn a_frame_further_out_is_appended_after_the_raises_own() {
        let (_table, _, leaf) = tree();
        let mut ctx = Ctx::buffered();
        #[expect(unsafe_code, reason = "the table outlives the instance")]
        let e = unsafe { Thrown::new(leaf, "boom") };
        let blob = crate::source::encode(&site());
        #[expect(
            unsafe_code,
            reason = "driving the primitive compiled code calls, with this frame's own blob"
        )]
        // SAFETY: as above.
        unsafe {
            nvs_raise(&raw mut ctx, e.into_raw(), blob.as_ptr());
        }
        ctx.push_frame("Handler::respond() at app/Http/Handler.nvs:118");
        ctx.push_frame("Router::dispatch() at app/Router.nvs:40");
        assert_eq!(
            ctx.take_thrown().trace_as_string(),
            "#0 Handler::respond() at app/Http/Handler.nvs:118\n\
             #1 Router::dispatch() at app/Router.nvs:40"
        );
    }

    #[test]
    fn frames_are_numbered_in_push_order() {
        let (_table, _, leaf) = tree();
        #[expect(unsafe_code, reason = "the table outlives the instance")]
        let e = unsafe { Thrown::new(leaf, "traced") };
        e.push_frame("Deep::inner() at t.nvs:4");
        e.push_frame("Deep::outer() at t.nvs:8");
        assert_eq!(
            e.trace_as_string(),
            "#0 Deep::inner() at t.nvs:4\n#1 Deep::outer() at t.nvs:8"
        );
        assert_eq!(e.frames().len(), 2);
    }

    #[test]
    fn growing_the_backtrace_never_separates_the_array() {
        // The append path moves the slot's own reference out and back, so the
        // array stays uniquely owned — otherwise every frame would copy the
        // whole trace.
        let (_table, root, _) = tree();
        #[expect(unsafe_code, reason = "the table outlives the instance")]
        let e = unsafe { Thrown::new(root, "m") };
        for i in 0..64 {
            e.push_frame(&format!("f{i}"));
        }
        let frames = e.frames();
        assert_eq!(frames.len(), 64);
        assert_eq!(frames[0].label(), "f0");
        assert_eq!(frames[63].label(), "f63");
    }

    /// An exception of `class` whose `previous` is `cause`, which it takes over.
    fn caused(class: *const ClassDesc, message: &str, cause: Thrown) -> Thrown {
        let previous = Value::from_obj_ptr(cause.into_raw());
        #[expect(
            unsafe_code,
            reason = "the table outlives the instance, and `previous`'s reference is handed over"
        )]
        unsafe {
            Thrown::new_as(
                class,
                ThrownClass::Runtime,
                message,
                &[(PREVIOUS_SLOT, previous)],
            )
        }
    }

    /// `rule:testing/a-recorded-exception-keeps-its-frames-and-never-a-value`: a throw three
    /// frames deep records the three, innermost first, as functions and sites.
    #[test]
    fn a_three_deep_throw_records_three_frames() {
        let (_table, _, leaf) = tree();
        #[expect(unsafe_code, reason = "the table outlives the instance")]
        let e = unsafe { Thrown::new(leaf, "deep") };
        e.push_frame("Stock::take() at src/Stock.nvs:18");
        e.push_frame("Orders::create() at src/Orders.nvs:42");
        e.push_frame("app/main.nvs#1$script() at app/main.nvs:3");
        let stack = e.stack();
        let sites: Vec<_> = stack
            .frames
            .iter()
            .map(|frame| (frame.function.as_str(), frame.file.as_deref(), frame.line))
            .collect();
        assert_eq!(
            sites,
            [
                ("Stock::take", Some("src/Stock.nvs"), Some(18)),
                ("Orders::create", Some("src/Orders.nvs"), Some(42)),
                ("app/main.nvs#1$script", Some("app/main.nvs"), Some(3)),
            ]
        );
        assert!(!stack.frames_cut);
        assert!(stack.previous.is_empty() && !stack.previous_cut);
    }

    /// A chain of two causes records both, the nearest first, each with its own frames.
    #[test]
    fn a_chain_of_two_records_both_links() {
        let (_table, root, leaf) = tree();
        #[expect(unsafe_code, reason = "the table outlives the instance")]
        let inner = unsafe { Thrown::new(root, "no row") };
        inner.push_frame("Stock::row() at src/Stock.nvs:11");
        let middle = caused(root, "stock failed", inner);
        let outer = caused(leaf, "order failed", middle);
        outer.push_frame("Orders::create() at src/Orders.nvs:42");
        let stack = outer.stack();
        assert_eq!(stack.frames.len(), 1);
        let links: Vec<_> = stack
            .previous
            .iter()
            .map(|link| {
                (
                    link.class.as_str(),
                    link.message.as_str(),
                    link.frames.len(),
                )
            })
            .collect();
        assert_eq!(
            links,
            [("Throwable", "stock failed", 0), ("Throwable", "no row", 1)]
        );
        assert_eq!(stack.previous[1].frames[0].function, "Stock::row");
        assert!(!stack.previous_cut);
    }

    /// 65 frames record the innermost 64 and say so, and a chain of nine records the nearest
    /// eight and says so.
    #[test]
    fn a_stack_past_its_bounds_is_cut() {
        let (_table, root, _) = tree();
        #[expect(unsafe_code, reason = "the table outlives the instance")]
        let deep = unsafe { Thrown::new(root, "deep") };
        for i in 0..65 {
            deep.push_frame(&format!("f{i}() at t.nvs:{i}"));
        }
        let stack = deep.stack();
        assert_eq!(stack.frames.len(), crate::spool::FRAMES_MAX);
        assert_eq!(stack.frames[63].function, "f63");
        assert!(stack.frames_cut);

        #[expect(unsafe_code, reason = "the table outlives the instance")]
        let mut chain = unsafe { Thrown::new(root, "cause 0") };
        for i in 1..=9 {
            chain = caused(root, &format!("cause {i}"), chain);
        }
        let stack = chain.stack();
        assert_eq!(stack.previous.len(), crate::spool::PREVIOUS_MAX);
        assert_eq!(stack.previous[0].message, "cause 8");
        assert!(stack.previous_cut);
    }

    #[test]
    fn an_absent_exception_answers_every_query_without_reading_anything() {
        let none = Thrown::none();
        assert!(none.is_none());
        assert_eq!(none.message(), "");
        assert_eq!(none.trace_as_string(), "");
        assert!(none.frames().is_empty());
        none.push_frame("ignored");
    }

    /// [`Thrown::field`] answers under the same bound [`Thrown::new_as`]
    /// writes under, so the two agree about which classes have a fifth slot:
    /// what was written can be read back, and a class that never had one says
    /// so rather than panicking.
    #[test]
    fn a_fifth_slot_reads_back_only_where_the_class_declares_one() {
        const WIDE: [&str; SLOT_COUNT + 1] =
            ["message", "previous", "backtrace", "location", "kind"];
        let mut table = ClassTable::new();
        let root = table.define("Throwable", &SLOT_NAMES, &[]);
        let wide = table.define("Core\\Db\\DbError", &WIDE, &[root]);
        let narrow = table.define("LogicError", &SLOT_NAMES, &[root]);
        let (wide, narrow) = (table.desc(wide), table.desc(narrow));
        #[expect(unsafe_code, reason = "the table outlives both instances")]
        let (refused, plain) = unsafe {
            (
                Thrown::new_as(
                    wide,
                    ThrownClass::DbError,
                    "refused",
                    &[(KIND_SLOT, Value::int(5))],
                ),
                Thrown::new_as(narrow, ThrownClass::Logic, "bad call", &[]),
            )
        };
        assert_eq!(refused.field(KIND_SLOT).and_then(Value::as_int), Some(5));
        assert!(
            plain.field(KIND_SLOT).is_none(),
            "a class with only the four slots has nothing at the fifth"
        );
        assert!(Thrown::none().field(KIND_SLOT).is_none());
        assert_eq!(refused.field(MESSAGE_SLOT).and_then(Value::as_int), None);
    }

    /// A thrower with nothing to hand over still leaves every non-`?T`
    /// property written: `Core\Db\RolledBack::$reason` is the message, which
    /// is what its synthesized constructor stores, and the class next to it
    /// with the same slot number is left alone.
    #[test]
    fn a_class_that_seeds_its_own_slot_gets_it_without_a_thrower_naming_one() {
        const WIDE: [&str; SLOT_COUNT + 1] =
            ["message", "previous", "backtrace", "location", "reason"];
        let mut table = ClassTable::new();
        let root = table.define("Throwable", &SLOT_NAMES, &[]);
        let rolled_back = table.define("Core\\Db\\RolledBack", &WIDE, &[root]);
        let db_error = table.define("Core\\Db\\DbError", &WIDE, &[root]);
        let (rolled_back, db_error) = (table.desc(rolled_back), table.desc(db_error));
        #[expect(unsafe_code, reason = "the table outlives both instances")]
        let (abandoned, refused) = unsafe {
            (
                Thrown::new_as(rolled_back, ThrownClass::DbRolledBack, "no stock", &[]),
                Thrown::new_as(db_error, ThrownClass::DbError, "no stock", &[]),
            )
        };
        let reason = abandoned
            .field(REASON_SLOT)
            .expect("the class declares a fifth slot");
        assert_eq!(reason.as_str_bytes(), Some(&b"no stock"[..]));
        assert!(
            refused
                .field(KIND_SLOT)
                .is_some_and(|kind| kind.as_int().is_none()),
            "a kind is the thrower's to pass; nothing seeds it"
        );
    }

    #[test]
    fn a_class_with_too_few_slots_is_refused_rather_than_written_past() {
        let mut table = ClassTable::new();
        let narrow = table.define("NotAnException", &["message"], &[]);
        #[expect(unsafe_code, reason = "the table outlives the call")]
        let e = unsafe { Thrown::new(table.desc(narrow), "boom") };
        assert!(e.is_none());
    }
}
