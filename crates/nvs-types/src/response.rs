//! `rule:security/response-body-is-one-typed-member`
//! 's sixth row: one response has one body writer.
//!
//! The rule replaces `Core\Response::write` with five typed members, each owning one
//! body shape and setting its own `Content-Type`, and then makes "`echo` and a
//! typed writer on the same response" a compile error — "they disagree about
//! the body's type and its `Content-Type`, and silently letting the last one
//! win is how a JSON endpoint acquires an HTML prelude". This module is that
//! error, and it is the reason nothing at run time adjudicates between two
//! declarations: `nvs_stdlib::response`'s own doc says a body member declares
//! and then writes, with no arbitration, because the disagreement cannot reach
//! it.
//!
//! **Checked where a response is statically certain, which is a `#[Route]`
//! handler and nothing else.** `rule:tooling/echo-always-has-a-sink` binds
//! `echo` by *context*, not by syntax: the same method body writes a response
//! body under an HTTP request and a terminal sink under `nvs run`, and which one
//! a given body runs as is a run-time fact for every body but one.
//! `rule:routing/matched-once-before-the-handler` matches a request to a
//! `#[Route]` handler and to nothing else, so a handler is a response body by
//! declaration and the rule has something to be about. Everywhere else is left
//! alone rather than refused on suspicion: a `#[Command]` method, a `#[Test]`
//! method or a `.nvst` case that writes both is a CLI program, where a body
//! member's declaration is inert (`nvs_stdlib::response` § *A body goes out
//! verbatim, and off a request the declaration is inert*) and there is no
//! response for two writers to disagree over. Refusing those would refuse
//! programs that have no response to be wrong about, and the corpus already
//! pins the shared-output behaviour they rely on
//! (`tests/conformance/core/a-response-body-member-and-echo-share-one-output.nvst`).
//!
//! **A mount's entry script is the one response this refusal does not reach,
//! and `rule:tooling/echo-always-has-a-sink`'s default answers it instead.**
//! `rule:http-server/a-request-resolves-in-five-steps`'s steps 4 and 5 run a
//! `.nvs` file's *top-level frame* as the request body, so an entry that echoes
//! a page and also calls a body member is the sixth row and is not refused
//! here. That is the bound the scope above costs, and it is held rather
//! than closed: the same file is one compiled unit whether the server ran it or
//! `nvs run` did, so a static refusal there would refuse the CLI use of every
//! such file, and the fact that would tell the two apart — a declaration that a
//! file is an entry — is not one the language has. The entry-script half of
//! the sixth row is therefore defined behaviour rather than an arbitration: `echo`
//! means `text/html`, and a body member written beside it wins the
//! `Content-Type` it declared last.
//!
//! **The reach inside a handler is that handler's own body**, anonymous functions
//! written in it included — an anonymous function writes the same response, and
//! [`crate::expr::calls::check_anon_fn`] checks its body inline, so the two
//! writers meet here with nothing added. A helper *method* the handler calls is
//! not seen: which bodies reach a handler is a whole-program question and this
//! is a body-local rule, deliberately, for [`crate::links`]'s opposite reason —
//! a rule that needs the call graph cannot be answered where it is written.
//!
//! **Two typed members in one handler are refused here too, and one member
//! called twice is not.** What the rule says is that a body has one writer, so
//! the disagreement needs two *different* writers to exist: `sendText` then `sendJson`
//! declares the body's type twice over, while `sendText` then `sendText` declares one
//! thing twice and is a handler writing its whole body one way. The corpus
//! depends on that second half — a body member written in a loop is an
//! ordinary program — so the roster is compared by the writer's name and never
//! by the call site.
//!
//! **The roster spans two classes.** A body written over time has a spelling
//! on each of `rule:concurrency/two-doors-one-isolate`'s doors, and
//! `Core\Response::startStream` and `Core\Sse::startStream` open the same cell and
//! declare a content type each — so `echo` beside either is the same
//! disagreement, and the two of them together are two writers of one body.
//!
//! **The same roster, widened by the head members, is what a
//! callable passed to `Core\Html::later` may not call** (`rule:core-classes/html-later`).
//! That refusal is armed by the `later` call rather than by a `#[Route]`
//! handler, because the runtime throws `LogicError` for it on every host, so a
//! `.nvst` case or a CLI program meets it too. See [`is_later`].
//!
//! **A callable passed to `Core\Task::runAfterResponse` may not call any of them
//! either** (`rule:concurrency/deferred-work-cannot-write-the-response`), with
//! the same lexical reach and its own code, because the response is already on
//! the wire when it runs. See [`is_after_response`].

use nvs_diagnostics::{Diagnostic, Span, code};
use nvs_hir::QName;
use nvs_syntax::ast::MethodMember;

use crate::{Ctx, Env};

/// Every member that writes the body, as the `Core` class it is spelled on and
/// the name a call spells.
///
/// `rule:security/response-body-is-one-typed-member`'s table first, in its own
/// order, and every row of it is a registered member of
/// `nvs_stdlib::registry`'s `Core\Response`. A row here costs nothing while a
/// member is being landed either way: an unregistered name is reported as
/// `E0405` *beside* this refusal rather than instead of it.
///
/// The two `startStream` rows are not that table's: a body written over time is
/// `rule:concurrency/a-stream-that-outlives-its-request-is-a-connection`'s
/// subject, and it has one spelling on each of
/// `rule:concurrency/two-doors-one-isolate`'s doors. Both belong here for this
/// rule's own reason — each writes the body and declares a content type, so
/// `echo` beside either is the same disagreement about what the response
/// carries, reached through the machinery already here rather than through a
/// second rule that would have to agree with this one. The class is carried
/// beside the name because of them: every other row is a `Core\Response`
/// member, and a name list could not tell `Core\Sse::startStream` from an
/// unrelated `startStream` on some other `Core` class.
const BODY_MEMBERS: [(&str, &str); 7] = [
    ("Response", "sendHtml"),
    ("Response", "sendJson"),
    ("Response", "sendText"),
    ("Response", "sendBytes"),
    ("Response", "sendFile"),
    ("Response", "startStream"),
    ("Sse", "startStream"),
];

/// What has written the body of the body being checked, so far.
///
/// One of these is installed per method body by [`entering_body`] and put back
/// afterwards by [`crate::check`]. `armed` is the module doc's scope decision
/// held as a field rather than asked at each site: whether a body is a response
/// is a question about the *declaration*, and asking it once at the top is what
/// keeps the two note sites free of it.
#[derive(Default)]
pub(crate) struct BodyWriters {
    /// Whether this body is a `#[Route]` handler's, and so has a response.
    armed: bool,
    /// The first `echo` statement or run of page text in it, and the label
    /// naming which of the two it is.
    echo: Option<(Span, &'static str)>,
    /// The first body-writing member call in it, and the label naming it —
    /// the label rather than the bare name, because two writers are told apart
    /// by which member they are and the roster spans two classes.
    member: Option<(Span, String)>,
    /// Whether the conflict has already been reported for this body. One report
    /// per body: a handler that echoes in a loop and declares a body once has
    /// made one mistake, and a diagnostic per `echo` describes it no better.
    reported: bool,
    /// Whether a `Core\Html::later` call's arguments are being checked — see
    /// [`is_later`].
    pub(crate) in_later: bool,
    /// Whether a `Core\Task::runAfterResponse` call's arguments are being checked
    /// — see [`is_after_response`].
    pub(crate) in_after_response: bool,
    /// The body reads this handler's body wrote — see
    /// [`crate::routes::note_body_read`].
    bodies: Vec<crate::routes::RequestBody>,
    /// The methods this body calls and whether it reads the whole request
    /// body, for every body and not only a handler's — see
    /// [`crate::routes::check_helper_reads`].
    calls: crate::routes::MethodCalls,
}

impl BodyWriters {
    /// Whether this body is a `#[Route]` handler's.
    pub(crate) const fn armed(&self) -> bool {
        self.armed
    }

    /// Records one body read, once however often the body writes it.
    pub(crate) fn note_body(&mut self, body: crate::routes::RequestBody) {
        if !self.bodies.contains(&body) {
            self.bodies.push(body);
        }
    }

    /// The body reads recorded so far, taken out.
    pub(crate) fn take_bodies(&mut self) -> Vec<crate::routes::RequestBody> {
        std::mem::take(&mut self.bodies)
    }

    /// Records one resolved call this body makes, to `owner::method`, once per callee. The
    /// callee shares both names, so recording it allocates nothing but the list's room.
    pub(crate) fn note_call(&mut self, owner: &QName, method: &std::sync::Arc<str>) {
        let known = self
            .calls
            .callees
            .iter()
            .any(|(known_owner, known_method)| known_owner == owner && known_method == method);
        if !known {
            self.calls.callees.push((owner.clone(), method.clone()));
        }
    }

    /// Records that this body reads the whole request body.
    pub(crate) const fn note_read(&mut self) {
        self.calls.reads = true;
    }

    /// The calls recorded so far, taken out, each callee once.
    pub(crate) fn take_calls(&mut self) -> crate::routes::MethodCalls {
        let mut calls = std::mem::take(&mut self.calls);
        calls.callees.sort_unstable_by(crate::routes::callee_order);
        calls.callees.dedup();
        calls
    }
}

/// The members that change the response head, which a callable passed to
/// `Core\Html::later` or to `Core\Task::runAfterResponse` may not call:
/// [`BODY_MEMBERS`], plus these.
///
/// The same list as `nvs_stdlib::response::head_open`'s callers, plus
/// `sendSlotted`, whose `Ctx::make_slotted` throws in a slot because the main
/// script is over. Each throws `LogicError` inside a slot at run time; this is
/// the half of `rule:core-classes/html-later`'s refusal the checker can see.
///
/// Every `Core\Session` write is here, not only the ones that send a cookie.
/// A write to a session that already has a cookie needs no header, but it
/// throws at run time all the same, because a write that worked only for a
/// signed-in visitor would pass on a development machine and fail for a new
/// visitor in production. `get` and `getSecret` stay allowed: a read never
/// sends a header.
const HEAD_MEMBERS: [(&str, &str); 14] = [
    ("Response", "setStatus"),
    ("Response", "sendSlotted"),
    ("Response", "setHeader"),
    ("Response", "redirect"),
    ("Response", "addCookie"),
    ("Session", "regenerate"),
    ("Session", "setShortLived"),
    ("Session", "setLongLived"),
    ("Session", "setShortLivedSecret"),
    ("Session", "setLongLivedSecret"),
    ("Session", "remove"),
    ("Session", "clearShortLived"),
    ("Session", "clearLongLived"),
    ("Session", "clearAll"),
];

/// Whether `qname::member` is `Core\Html::later`, whose argument list is
/// checked with [`BodyWriters::in_later`] set.
///
/// The whole list rather than the callable alone: the options beside it are
/// `Markup` values, so a head member written there is already a type error,
/// and one flag over the list keeps the call site a single swap. The reach is
/// lexical, like the body-writer rule's — an anonymous function written in place, and the
/// anonymous functions nested in it. A callable held in a variable, or a method it
/// calls, is left to the run-time `LogicError`.
pub(crate) fn is_later(qname: &QName, member: &str) -> bool {
    qname.is_core()
        && qname.segment_count() == 2
        && qname.short_name() == "Html"
        && member == "later"
}

/// Whether `qname::member` is `Core\Task::runAfterResponse`, whose argument list
/// is checked with [`BodyWriters::in_after_response`] set.
///
/// The reach is [`is_later`]'s: the whole argument list, lexically. A callable
/// held in a variable, or a method it calls, is left to the run-time
/// `LogicError`.
pub(crate) fn is_after_response(qname: &QName, member: &str) -> bool {
    qname.is_core()
        && qname.segment_count() == 2
        && qname.short_name() == "Task"
        && member == "runAfterResponse"
}

/// A resolved `Core\Class::member(...)` call, refused when it changes the
/// response inside a callable passed to `Core\Html::later` or to
/// `Core\Task::runAfterResponse`.
pub(crate) fn reject_response_change(qname: &QName, member: &str, span: Span, env: &mut Env<'_>) {
    let writers = &env.body_writers;
    if !(writers.in_later || writers.in_after_response)
        || !qname.is_core()
        || qname.segment_count() != 2
    {
        return;
    }
    let class = qname.short_name();
    if !BODY_MEMBERS
        .iter()
        .chain(HEAD_MEMBERS.iter())
        .any(|(owner, name)| *owner == class && *name == member)
    {
        return;
    }
    // A session write sends no header to a session that already has its cookie, so the
    // message names what it changes, and the run-time error is the same for every visitor.
    let changes = if class == "Session" {
        "the session"
    } else {
        "the response"
    };
    if env.body_writers.in_after_response {
        env.diags.report(
            Diagnostic::error(
                code::E_DEFERRED_WRITES_THE_RESPONSE,
                format!(
                    "`Core\\{class}::{member}` changes {changes}, and a callable passed to \
                     `Core\\Task::runAfterResponse` runs after the response was sent"
                ),
            )
            .with_primary(span, format!("this call changes {changes}"))
            .with_help("make this call in the main script, before `Core\\Task::runAfterResponse`"),
        );
        return;
    }
    env.diags.report(
        Diagnostic::error(
            code::E_LATER_CHANGES_THE_RESPONSE_HEAD,
            format!(
                "`Core\\{class}::{member}` changes {changes}, and a callable passed to \
                 `Core\\Html::later` cannot do that"
            ),
        )
        .with_primary(span, format!("this call changes {changes}"))
        .with_help("make this call in the main script, before or after `Core\\Html::later`"),
    );
}

/// The state to install for `m`'s body — armed for a `#[Route]` handler, inert
/// for every other method.
///
/// Reads the attribute through [`crate::testing::attribute_named`], which is
/// the nominal match [`crate::routes`] uses for the same question, so a
/// userland `#[Route]` that does not resolve to `Core\Route` arms nothing here
/// for the same reason it contributes no route there.
pub(crate) fn entering_body(m: &MethodMember, ctx: &Ctx<'_>, env: &Env<'_>) -> BodyWriters {
    BodyWriters {
        armed: crate::testing::attribute_named(&m.attributes, crate::derive::ROUTE, ctx, env)
            .is_some(),
        ..BodyWriters::default()
    }
}

/// [`note_echo`]'s label for an `echo` statement, `<?= ?>` included.
pub(crate) const ECHO: &str = "`echo`";
/// [`note_echo`]'s label for a run of text outside `<?nvs … ?>`, which writes
/// the response body exactly as `echo` does.
pub(crate) const PAGE_TEXT: &str = "the HTML outside `<?nvs ?>`";

/// An `echo` statement, or a run of page text, in the body being checked;
/// `label` is [`ECHO`] or [`PAGE_TEXT`].
///
/// Called from [`crate::locals::check_stmt`]'s `Echo` and `InlineHtml` arms
/// with the statement's own span, which is what the label points at: the
/// operand is where `rule:security/secret-sinks-refuse`'s secret refusal
/// points, because there the *value* is the mistake, and here the writer is.
pub(crate) fn note_echo(span: Span, label: &'static str, env: &mut Env<'_>) {
    if !env.body_writers.armed || env.body_writers.reported {
        return;
    }
    if let Some((member_span, member)) = env.body_writers.member.clone() {
        report(span, label, member_span, &member, env);
        return;
    }
    env.body_writers.echo.get_or_insert((span, label));
}

/// A resolved `Core\Class::member(...)` call in the body being checked.
///
/// Called from [`crate::expr::calls::infer_static_call`] for every static call
/// whose class side resolved, rather than only for `Core` ones: the class test
/// is one comparison and keeping it here is what makes `rule:security/response-body-is-one-typed-member`'s roster
/// readable in one place.
pub(crate) fn note_body_member(qname: &QName, member: &str, span: Span, env: &mut Env<'_>) {
    if !env.body_writers.armed || env.body_writers.reported {
        return;
    }
    let Some(label) = body_member_label(qname, member) else {
        return;
    };
    if let Some((echo, echo_label)) = env.body_writers.echo {
        report(span, &label, echo, echo_label, env);
        return;
    }
    if let Some((first, first_label)) = env.body_writers.member.clone() {
        // Two *different* writers of one body, which the module doc separates
        // from one writer called twice: the same member declaring the same
        // content type again has said nothing new, and a handler writing its
        // body in a loop is an ordinary program.
        if first_label != label {
            report(span, &label, first, &first_label, env);
        }
        return;
    }
    env.body_writers.member = Some((span, label));
}

/// `` `Core\Response::sendJson` ``, quoted for a message — `None` where
/// `qname::member` is not one of [`BODY_MEMBERS`].
fn body_member_label(qname: &QName, member: &str) -> Option<String> {
    if !qname.is_core() || qname.segment_count() != 2 {
        return None;
    }
    let class = qname.short_name();
    BODY_MEMBERS
        .iter()
        .any(|(owner, name)| *owner == class && *name == member)
        .then(|| format!("`Core\\{class}::{member}`"))
}

/// The refusal, pointing at the writer that made the body ambiguous and at the
/// one that was already there.
///
/// The *second* writer takes the primary span because it is the one whose
/// removal leaves a body with a single type — the first is a complete program
/// on its own — and both are named in the message so a reader who sees only the
/// first line knows which two writers are meant.
fn report(second: Span, second_label: &str, first: Span, first_label: &str, env: &mut Env<'_>) {
    env.body_writers.reported = true;
    env.diags.report(
        Diagnostic::error(
            code::E_ECHO_BESIDE_A_BODY_MEMBER,
            format!(
                "a response has one body, and this handler writes it with both {first_label} \
                 and {second_label}"
            ),
        )
        .with_primary(second, format!("{second_label} writes the body here"))
        .with_secondary(first, format!("{first_label} already wrote it here"))
        .with_help(
            "write the whole body one way: `echo` alone is the inline-HTML page and means \
             `text/html`, and a body member sets its own `Content-Type` for everything the \
             response carries",
        ),
    );
}
