//! `rule:testing/in-process-request`'s
//! in-process request: the seam `Core\Test::request` reaches the unit under
//! test through.
//!
//! That rule asks for a request that runs through
//! `rule:routing/routes-are-compiled-not-registered`'s compiled table and the
//! real middleware chain with **no socket and no port**. Everything that needs
//! is on the two sides of this seam and on neither one alone: the carrier, the
//! table and the response are all `nvs-runtime`'s, while the *program* a
//! synthetic request is answered by is a compile product only the binary
//! holding the front end has — the same asymmetry [`crate::script`] exists for,
//! and this module is that module's shape applied to a second question.
//!
//! # What crosses, and what deliberately does not
//!
//! The implementor is handed one [`Inbound`] and answers with one [`Answered`]:
//! the [`crate::host::Completion`] a `spawn script` is collected as, because an
//! answered request *is* an isolate that ended, or the status a server's door
//! refuses the request with before any program runs. What does not cross is
//! the unit: a `Core` member may not hold a
//! `nvs_codegen::Unit`, that crate being above this one, so the implementor
//! runs the isolate on its own side and hands back only the answer.
//!
//! **The door refuses re-entry**, and that is a rule rather than a guard
//! against a test that loops. What answers a synthetic request is the entry the
//! application is served by, whose top-level statements are exactly what a
//! served request runs; a program whose top level calls `Core\Test::request`
//! would therefore answer its own request with another one, forever. `rule:errors/on-limit`'s script-depth ceiling would eventually stop it, but a depth breach
//! reports as an engine limit rather than as the mistake it is, so
//! [`answer`] refuses the second one at the door and says so. The same refusal
//! is what keeps a *served* request from making one: a request already being
//! answered has its own response, and a second one inside it would have nowhere
//! to go.
//!
//! **What it spends:** one pointer in a thread-local for the length of a run,
//! and one `Inbound` per call, released with the child's context. Nothing is
//! held between two calls.

use std::cell::Cell;
use std::collections::HashSet;
use std::sync::Arc;

use crate::host::Completion;
use crate::{Ctx, Inbound, ModuleLinks};

/// What a synthetic request was answered with.
#[derive(Debug)]
pub enum Answered {
    /// The door refused the request before the program ran: this status, with
    /// no body and no header, as `nvs-server`'s `Reply::status` answers.
    Door(u16),
    /// The request named an old path, and the door answered `308` with this
    /// `Location` and no body, as `nvs-server`'s `Reply::moved` answers
    /// (`rule:routing/a-moved-route-redirects`).
    Moved(String),
    /// The program ran.
    Ran {
        /// What crossed back from its isolate.
        completion: Box<Completion>,
        /// How the first of its after-response tasks failed, as
        /// `Class: message`, or `None` where none failed.
        after_response: Option<String>,
    },
}

/// What a `Core\Test::run` child left behind (`rule:testing/a-test-runs-a-command`).
#[derive(Debug, Default)]
pub struct Ran {
    /// The status `nvs run` would exit with: `n` for `exit(n)`, as its low
    /// byte, `1` for an uncaught error and `0` otherwise.
    pub exit_code: i64,
    /// What the child wrote to its standard output.
    pub stdout: Vec<u8>,
    /// What the child wrote to its standard error, an uncaught error's report
    /// last.
    pub stderr: Vec<u8>,
}

impl From<Completion> for Answered {
    fn from(completion: Completion) -> Self {
        Self::Ran {
            completion: Box::new(completion),
            after_response: None,
        }
    }
}

/// Whatever holds the unit a synthetic request is answered by.
///
/// Exactly one implementor is expected per binary that can compile a program —
/// `nvs-cli`'s test runner — and there is none in a served process, which is
/// [`answer`]'s [`AnswerError::NoUnit`] and is the fail-closed direction: a
/// member that could dispatch inside a live server would be a second door onto
/// the application, reachable from application code.
///
/// `Debug` is a supertrait, as [`crate::script::Resolver`]'s is, so that a type
/// that has one can derive it.
pub trait Answering: std::fmt::Debug {
    /// Runs one request through the unit under test and answers with what
    /// crossed back, or with the door's refusal where the server would refuse
    /// it before the program runs.
    ///
    /// `ctx` is the **caller's**, borrowed for the length of the call: the
    /// child's own context is built on the other side of this seam and is
    /// nothing the caller can reach, exactly as
    /// [`crate::host::Host::start_isolate`]'s is. The call suspends the calling
    /// task while the child runs, so control does not leave it with a request
    /// still being answered.
    ///
    /// **`rule:routing/matched-once-before-the-handler`
    /// 's match is the implementor's**, taken on `inbound` before the child
    /// starts. It is on this side because the table is a compile product of the
    /// unit the implementor holds, and the *caller's* context need not have one
    /// at all: a `#[Test]` method runs in an isolate of its own, which shares
    /// compiled code with the unit under test and nothing else — so a member
    /// matching against its own context's table would match against nothing and
    /// hand every request a `null` route. `rule:routing/matched-once-before-the-handler`'s
    /// "once, before any application code" still holds, and this is the one side
    /// that can honour it.
    ///
    /// # Errors
    ///
    /// The message a refusal is worded with — a program that would not compile,
    /// a child that could not be started. A child that *ran* and threw is not
    /// an error here: it is a [`Completion`] with `ok` false, which is
    /// `rule:security/isolate-shares-nothing`'s failure-is-a-value
    /// and is what a test asserting a handler's own error path reads.
    ///
    /// `links` is the table of the mount the request came through, which the
    /// child is given as a served request's isolate is
    /// (`rule:routing/a-link-reaches-another-module`). `None` where the unit
    /// links to no other module or the run has no mount table.
    fn answer(
        &self,
        ctx: &mut Ctx,
        inbound: Box<Inbound>,
        links: Option<Arc<ModuleLinks>>,
    ) -> Result<Answered, String>;

    /// Runs the unit's entry, the file `nvs run` runs, as a command program
    /// started with `arguments` and fed `stdin`, in a child isolate
    /// (`rule:testing/a-test-runs-a-command`). `ctx` is the caller's, as for
    /// [`Self::answer`].
    ///
    /// # Errors
    ///
    /// [`AnswerError::NoEntry`] for a unit with no such entry, which is the
    /// default, and [`AnswerError::Refused`] for a child that could not start.
    fn run(
        &self,
        ctx: &mut Ctx,
        arguments: Vec<String>,
        stdin: Vec<u8>,
    ) -> Result<Ran, AnswerError> {
        let _ = (ctx, arguments, stdin);
        Err(AnswerError::NoEntry)
    }

    /// The mount table of the configuration this run reads, with the handlers
    /// each row serves. `None` where the configuration writes no
    /// `[[server.mount]]`, or where the unit links to no other module and so
    /// nothing was compiled for it.
    fn mounts(&self) -> Option<&Mounts> {
        None
    }

    /// The handlers the unit under test links to in a folder with `links` and
    /// no `code`, as a served row's unit records them.
    fn module_links(&self) -> &[String] {
        &[]
    }
}

/// The mount table a test run reads, for `Core\Test::request`'s links to
/// another module (`rule:testing/in-process-request`).
///
/// It is the table `nvs serve` expands, and each row's handler set is read off
/// that row's compiled unit, so `nvs_config::mount::link` picks the row the
/// server picks.
///
/// Cost: one table per run, built only for a unit that links to another
/// module. It holds O(rows × routes) handler names.
#[derive(Debug, Default)]
pub struct Mounts {
    /// The expanded rows, in the server's order.
    pub rows: Vec<nvs_config::mount::Mounted>,
    /// The handlers each row serves as an ordinary route, in the rows' order. A
    /// row whose entry did not compile has an empty set.
    pub serves: Vec<HashSet<String>>,
}

impl Mounts {
    /// The link table of the row a request at `mount` on `host` came through,
    /// for the module links `handlers` names. `None` when no row has that
    /// prefix.
    ///
    /// The row is picked by its prefix, `/` for the empty one. Among rows with
    /// that prefix, the one whose host is `host` comes first, then the one with
    /// no host, then any. Each link is resolved by
    /// [`nvs_config::mount::links_of`], the function the server calls.
    ///
    /// `host` is the authority as the request wrote it, and it is read by
    /// [`nvs_config::mount::folded_host`], as the server's door reads it: the
    /// port, one trailing dot and the case do not change the row. A host the
    /// door refuses reaches no row, so it gives no table.
    #[must_use]
    pub fn links_for(
        &self,
        mount: &str,
        host: Option<&str>,
        handlers: &[String],
    ) -> Option<std::sync::Arc<crate::ModuleLinks>> {
        let prefix = if mount.is_empty() { "/" } else { mount };
        let host = match host.map(nvs_config::mount::folded_host) {
            Some(nvs_config::mount::Host::Refused) => return None,
            Some(nvs_config::mount::Host::Named(name)) => Some(name),
            Some(nvs_config::mount::Host::Absent) | None => None,
        };
        let rows = &self.rows;
        let at = |wanted: Option<&str>| {
            rows.iter()
                .position(|row| row.prefix == prefix && row.host.as_deref() == wanted)
        };
        let from = host
            .as_deref()
            .and_then(|host| at(Some(host)))
            .or_else(|| at(None))
            .or_else(|| rows.iter().position(|row| row.prefix == prefix))?;
        let serves =
            |at: usize, handler: &str| self.serves.get(at).is_some_and(|set| set.contains(handler));
        let (links, _unlinked) = nvs_config::mount::links_of(rows, &serves, from, handlers);
        Some(std::sync::Arc::new(links))
    }
}

/// Why [`answer`] has no completion to hand back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AnswerError {
    /// Nothing is installed on this thread — the caller is not inside a run
    /// that holds a unit under test.
    NoUnit,
    /// The caller is already answering a request, which the module doc's
    /// *the door refuses re-entry* paragraph is the whole of.
    Reentrant,
    /// The implementor refused, carrying its own message.
    Refused(String),
    /// A run was asked for from inside a run or a request
    /// (`rule:testing/a-test-runs-a-command`).
    InsideRun,
    /// The unit has no entry `nvs run` would run: a directory of programs,
    /// whose entry exists only to bring every file into the compile.
    NoEntry,
}

impl std::fmt::Display for AnswerError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoUnit => formatter.write_str(
                "there is no unit under test here — an in-process request is answered by the \
                 program a `nvs test` or `nvs run` invocation compiled, and this run has none",
            ),
            Self::Reentrant => formatter.write_str(
                "an in-process request may not be made from inside one — the program answering \
                 it is the same program that asked, so a second request would answer itself",
            ),
            Self::Refused(message) => formatter.write_str(message),
            Self::InsideRun => formatter.write_str(
                "a command run may not be started from inside a run or a request: only a test \
                 starts one",
            ),
            Self::NoEntry => formatter.write_str(
                "this test program has no entry `nvs run` would run: a folder of programs has \
                 none, so give `nvs test` the program's file",
            ),
        }
    }
}

thread_local! {
    /// The unit under test on this thread, or `None` when there is none.
    ///
    /// A `Cell` of a `Copy` wide pointer for [`crate::host`]'s reason: it is
    /// `const`-initialized and carries no destructor, which is this crate's
    /// rule for a thread-local rather than a preference.
    static CURRENT: Cell<Option<&'static dyn Answering>> = const { Cell::new(None) };
}

/// Restores whatever was installed before, when dropped. Private to this
/// module, for `crate::script`'s reason: a guard that left a [`scoped`] call
/// would publish a dead reference as it drops.
#[must_use = "the unit under test is uninstalled the moment this guard is dropped"]
struct Installed {
    previous: Option<&'static dyn Answering>,
}

impl Drop for Installed {
    fn drop(&mut self) {
        CURRENT.with(|slot| slot.set(self.previous.take()));
    }
}

/// Publishes `unit` as this thread's unit under test for as long as the guard
/// lives. [`scoped`] is the one way in from outside this module.
fn install(unit: &'static dyn Answering) -> Installed {
    let previous = CURRENT.with(|slot| slot.replace(Some(unit)));
    Installed { previous }
}

/// Publishes `unit` for the duration of `run`, and takes it back down however
/// `run` ends.
///
/// The shape a runner whose unit is **not** a `static` wants, and it exists for
/// [`crate::script::scoped`]'s reason: an implementor holds an `Rc`-shared
/// compiled unit, so it is `!Sync` and cannot live in a `static`, and leaking
/// one per process is a definite loss a valgrind sweep then reports. Nesting is
/// restoration, not replacement, as [`crate::script::scoped`]'s is.
///
/// **Never inside a task that parks.** Every task on the thread reads the slot,
/// so a unit installed by one task is the unit of every task that runs while it
/// is parked. A runner whose tasks need different units runs them on threads of
/// their own and installs each around the thread's whole loop
/// (`nvs_host::worker::Cores`). It is a memory rule too, and
/// [`crate::script::scoped`] says how the slot would get a dead reference. No
/// type states it, so each caller owes it.
pub fn scoped<R>(unit: &(dyn Answering + 'static), run: impl FnOnce() -> R) -> R {
    #[expect(
        unsafe_code,
        reason = "the widened reference is published into `CURRENT` and nowhere \
                  else, and `installed`'s `Drop` clears it before this function \
                  returns on either edge -- so it is never readable after \
                  `unit`'s own borrow ends. Nothing reachable from `run` can \
                  carry it back out: `answer` hands back a `Completion`, which \
                  owns its bytes and borrows nothing. A nested `scoped` inside \
                  `run` remembers this reference in its own frame, which ends \
                  before `run` does, because `Installed` is private and no \
                  caller can keep one. That holds while `run` does not park, \
                  which this function's doc asks of the caller: every caller \
                  installs around a thread's whole scheduler loop and never \
                  inside a task"
    )]
    // SAFETY: as the reason above states.
    let widened: &'static dyn Answering = unsafe { &*std::ptr::from_ref(unit) };
    let installed = install(widened);
    let answer = run();
    drop(installed);
    answer
}

/// Runs `inbound` through this thread's unit under test.
///
/// One call rather than a `with_current` every caller then unwraps twice: there
/// is exactly one thing anybody does with a unit under test, and every way of
/// not getting a completion is an [`AnswerError`] variant.
///
/// **This is where re-entry is refused**, ahead of asking whether anything is
/// installed at all, because the two answers would otherwise arrive in the
/// wrong order for the caller that hits both: a served request has no unit
/// under test *and* is already answering one, and the second is the fact that
/// explains it.
///
/// # Errors
///
/// [`AnswerError::Reentrant`] when `ctx` is already answering a request,
/// [`AnswerError::NoUnit`] when nothing is installed here, and
/// [`AnswerError::Refused`] carrying the implementor's own message otherwise.
///
/// `link` is called only where the unit links to another module and the run
/// has a mount table. It gets that table and the handlers, and returns the
/// links the child is given.
pub fn answer(
    ctx: &mut Ctx,
    inbound: Box<Inbound>,
    link: impl FnOnce(&Mounts, &[String]) -> Option<Arc<ModuleLinks>>,
) -> Result<Answered, AnswerError> {
    if ctx.inbound().is_some() {
        return Err(AnswerError::Reentrant);
    }
    let Some(unit) = CURRENT.with(Cell::get) else {
        return Err(AnswerError::NoUnit);
    };
    let handlers = unit.module_links();
    let links = match unit.mounts() {
        Some(mounts) if !handlers.is_empty() => link(mounts, handlers),
        _ => None,
    };
    unit.answer(ctx, inbound, links)
        .map_err(AnswerError::Refused)
}

/// Runs this thread's unit under test as a command program, started with
/// `arguments` and fed `stdin` (`rule:testing/a-test-runs-a-command`).
///
/// # Errors
///
/// [`AnswerError::InsideRun`] when `ctx` is answering a request or is the
/// child of a run, which is asked first for [`answer`]'s reason,
/// [`AnswerError::NoUnit`] when nothing is installed here, and the
/// implementor's own refusal otherwise.
pub fn run(ctx: &mut Ctx, arguments: Vec<String>, stdin: Vec<u8>) -> Result<Ran, AnswerError> {
    if ctx.inbound().is_some() || ctx.in_run() {
        return Err(AnswerError::InsideRun);
    }
    let Some(unit) = CURRENT.with(Cell::get) else {
        return Err(AnswerError::NoUnit);
    };
    unit.run(ctx, arguments, stdin)
}

/// Whether this thread has a unit under test, without running anything through
/// it.
#[must_use]
pub fn is_installed() -> bool {
    CURRENT.with(|slot| slot.get().is_some())
}

#[cfg(test)]
mod tests {
    use super::{
        AnswerError, Answered, Answering, Completion, Ctx, Inbound, answer, is_installed, scoped,
    };

    /// An implementor that answers every request with the same completion, so
    /// the tests below are about the seam and never about a program.
    #[derive(Debug)]
    struct Fixed(u16);

    impl Answering for Fixed {
        fn answer(
            &self,
            _ctx: &mut Ctx,
            inbound: Box<Inbound>,
            _links: Option<std::sync::Arc<crate::ModuleLinks>>,
        ) -> Result<Answered, String> {
            Ok(Answered::from(Completion {
                ok: true,
                value: crate::OwnedValue::null(),
                output: inbound.path().as_bytes().to_vec().into(),
                content_type: None,
                file_body: None,
                style_nonce: None,
                http: None,
                status: Some(self.0),
                headers: Vec::new(),
                error: None,
                wall: None,
                trace: Vec::new(),
                coverage: None,
                trace_sink: None,
                store: None,
                recorded: None,
            }))
        }
    }

    #[test]
    fn nothing_is_installed_until_a_scope_opens_one() {
        assert!(
            !is_installed(),
            "a bare thread already had a unit under test"
        );
        scoped(&Fixed(200), || {
            assert!(is_installed(), "a scope did not publish its unit");
        });
        assert!(!is_installed(), "a closed scope left its unit installed");
    }

    #[test]
    fn a_request_reaches_the_installed_unit_and_its_answer_comes_back() {
        let mut ctx = Ctx::new(crate::OutputSink::Sink);
        let answered = scoped(&Fixed(201), || {
            answer(
                &mut ctx,
                Box::new(Inbound::new("GET", "/users/1", "")),
                |_, _| None,
            )
        })
        .expect("the installed unit refused a request");
        let Answered::Ran { completion, .. } = answered else {
            panic!("the unit's door answered instead of its program");
        };
        assert_eq!(
            completion.status,
            Some(201),
            "the unit's status did not cross"
        );
        assert_eq!(
            completion.output, b"/users/1",
            "the unit was handed a different path from the one asked for"
        );
    }

    #[test]
    fn a_run_with_no_unit_under_test_is_told_so_rather_than_panicking() {
        let mut ctx = Ctx::new(crate::OutputSink::Sink);
        let refused = answer(&mut ctx, Box::new(Inbound::new("GET", "/", "")), |_, _| {
            None
        });
        assert_eq!(refused.unwrap_err(), AnswerError::NoUnit);
    }

    #[test]
    fn a_context_already_answering_a_request_is_refused_before_the_unit_is_asked() {
        let mut ctx = Ctx::new(crate::OutputSink::Sink);
        ctx.set_inbound(Inbound::new("GET", "/served", ""));
        let refused = scoped(&Fixed(200), || {
            answer(
                &mut ctx,
                Box::new(Inbound::new("GET", "/again", "")),
                |_, _| None,
            )
        });
        assert_eq!(
            refused.unwrap_err(),
            AnswerError::Reentrant,
            "a request inside a request was answered instead of refused"
        );
    }

    /// The status the unit under test answers with now, or `None` where there is none.
    fn installed_status() -> Option<u16> {
        let mut ctx = Ctx::new(crate::OutputSink::Sink);
        let inbound = Box::new(Inbound::new("GET", "/", ""));
        let Answered::Ran { completion, .. } = answer(&mut ctx, inbound, |_, _| None).ok()? else {
            panic!("the unit's door answered instead of its program");
        };
        completion.status
    }

    /// Each unit here is freed before the thread ends. A scope inside another one
    /// puts the outer unit back, and so does one that a panic ends, so no call reaches a unit that
    /// is gone.
    #[test]
    fn a_scope_puts_back_what_was_installed_before_also_after_a_panic() {
        let outer = Box::new(Fixed(201));
        scoped(&*outer, || {
            let inner = Box::new(Fixed(202));
            scoped(&*inner, || assert_eq!(installed_status(), Some(202)));
            drop(inner);
            assert_eq!(installed_status(), Some(201), "the outer unit is back");

            let ended = std::panic::catch_unwind(|| {
                let inner = Box::new(Fixed(203));
                scoped(&*inner, || panic!("the scope ends here"));
            });
            assert!(ended.is_err());
            assert_eq!(installed_status(), Some(201), "also after a panic");
        });
        drop(outer);
        assert_eq!(installed_status(), None, "no unit is left installed");
    }
}
