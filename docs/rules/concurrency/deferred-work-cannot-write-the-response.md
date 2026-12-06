The response is on the wire before deferred work runs, so **the deferred callable may not touch it**. Every
`Core` member that sets a status, a header, a cookie or a body, `Core\Response::sendSlotted` and every
`Core\Session` member that writes — `setShortLived`, `setLongLived`, `setShortLivedSecret`,
`setLongLivedSecret`, `remove`, `clearShortLived`, `clearLongLived`, `clearAll` and `regenerate` — is
refused in it: a compile error, `E0857`, where the call is written inside the anonymous function passed
to `Core\Task::runAfterResponse` or one nested in it, and a `LogicError` at run time otherwise — a callable
held in a variable, a method it calls, and every task the work starts. `Core\Request` and `Core\Server`
stay readable: it is still the same tree, and the request's own values are still there to read. `echo`
in deferred work is the work's own output and is not a response write. Where that output goes is
`rule:tooling/echo-always-has-a-sink`'s last row: for every request, `Core\Test::request`'s included,
one log record per registration on the request's trace id, so the response does not change; under
`nvs run`, stdout after the script's own output; for a `spawn script` child on a host with no
scheduler, the child's output, because there the caller waits for the work.

**A session read compiles there and throws.** `Core\Session::get` and `getSecret` are not refused by the
checker, because a read sends no header. But deferred work runs with no session: the request's session
was written back when its program ended, so the first session call in the work throws `LogicError`
(`rule:security/request-state-throws-in-an-isolate`). A value the work needs is read before
`Core\Task::runAfterResponse` is called and captured by the callable. That costs nothing past the response,
where a view of the session kept for the work would hold the record for as long as the work runs and
could show values another request has since changed.

**A session write is refused for every visitor, not only a new one.** A write may draw an identifier,
a short token or a cookie refresh, and each of those is a header. A rule that threw only where a header
was needed would pass on a signed-in development machine and throw in production for the first new
visitor. So every session write checks that the head is open before it changes anything.

The compile-time reach is lexical, the same as `Core\Html::later`'s closed head
(`rule:core-classes/html-later`), because which bodies a callable reaches is a whole-program question and
the run-time throw already covers the rest. The throw is read off one byte on the context that the drain
sets and every child task copies (`crates/nvs-runtime/src/deferred.rs`), so a request that defers nothing
pays one branch per response member.

An uncaught throw inside the deferred callable goes through the escalation ladder to the log, carrying the
scheduling request's trace id. **The request's `onUncaughtThrow` handler does not fire**: it was
request-local and that request's own execution is over. There is no response left for the throw to
affect, so the log is the whole of what it can reach.

`all` and `map` compose inside deferred work with no special case, because a deferred callable runs as an
ordinary task.
