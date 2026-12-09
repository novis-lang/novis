| Context | `echo` writes to | Carrier |
|---|---|---|
| an HTTP request | the response body | `Core\Html\Markup`, auto-escaping (`rule:core-classes/html-auto-escape`) |
| a CLI program — a `#[Command]` method or a script's main task | stdout | `Cli\Text`, substituting (`rule:tooling/terminal-output-is-a-sink`) |
| a `spawn script` isolate | its own output buffer, or the parent's stream under `output: 'inherit'` | the parent's carrier (`rule:security/isolate-output-is-captured`) |
| a scheduled script, a job worker, a `#[Test]` method | that run's captured output | `Cli\Text` |
| a connection isolate, from either `upgrade` door | that connection's captured output | `Cli\Text` |
| `Core\Task::runAfterResponse` work of a request, and of a `spawn script` child whose answer is handed back before the work runs | one log record per registration, written when that registration ends, at `info`, on the tree's trace id, with the text in an `output` field | `Cli\Text` |

A program reads which row it is in with `Core\Env::context()`, whose seven cases are these rows with
the fourth split into `Schedule`, `Job` and `Test` (`rule:core-classes/env-context`). The last row
is not a case: after-response work answers the case of the run that registered it.

**After-response work writes to the log where its output may not reach the response, or where
nobody reads it any more.** Under `nvs run` the script's output is still stdout, so the work's lines
follow the script's once it ends. A request's response is never changed by its work
(`rule:concurrency/deferred-work-cannot-write-the-response`). So every request logs the work's
output, and that includes a request made by `Core\Test::request`, which waits for its work: its
response is the one a server sends, and only the wait differs. A `spawn script` child on a host with
no scheduler runs its work before it hands its answer back, so there the work's output follows the
child's own output, on that child's row. On a server the response is already on the wire, so the
log is the one place an operator can find the text. A registration that wrote nothing writes no
record. Its buffer is a plain one, because no escaping
can help text that never reaches a page, and it is freed when the record is written.

**The `output` field has at most 64 KiB of the text, and `output_bytes` the length of all of it.**
The cut moves back to the start of a character. A log line is read by tools that cap a line's
length, and one registration that prints a megabyte would otherwise be a megabyte line. The buffer is
already in memory, so the cut costs nothing and writes less. A registration that throws is logged
the same way, with what it printed before the throw, beside the throw's own record.

**The last row is not the Declined routing of `echo` to `Core\Log`.** No single `echo` becomes a
record. One registration's whole captured text becomes one record, the way a scheduled run's
captured output goes into that run's log line.

**A connection isolate takes the default sink because it is not a request.** The request that
upgraded it ended (`rule:concurrency/a-connection-is-a-root-isolate`), so nothing attaches the HTML
sink to the root that replaced it, and a socket connection and an event-stream connection are one row
rather than two — the door decides what the program may do, never where its `echo` lands
(`rule:concurrency/two-doors-one-isolate`). A request that answers with a *streamed* body is the
opposite case and stays on row one: it is still an HTTP request, so the HTML sink is still attached,
and `echo` beside the member writing that body does not compile
(`rule:security/response-body-is-one-typed-member`).

**The terminal sink is the default; the HTML sink is attached by an HTTP request and by nothing
else.** That is the fail-closed direction, for the terminal sink's own reason: its substitution is
uniform rather than tty-dependent precisely because a CI log is written to a pipe and read by a human
later, which is exactly what a scheduled run's and a job worker's output is. A context with no
attached sink does not exist, so `echo` never has an undefined meaning — and where the meaning had to
be chosen, it was chosen to neutralize.

The same table selects a rendering (`rule:errors/renderings`): the sink in force decides not only
where a log record, a dump, a trace or a diagnostic goes but whether it is drawn as plaintext, JSON or
HTML, so no call site names a format. It also gives `Core\Out::capture` its answer
(`rule:security/capture-answers-the-carrier`), and it is why a JSON body is `Response::sendJson` rather
than an `echo` the HTML sink would escape into corruption
(`rule:security/response-body-is-one-typed-member`).

**Declined:**
- **Routing `echo` to `Core\Log` in a context with no response and no tty.** It silently reshapes free
  text into the structured writer, and a scheduled script's output is read by an operator in a terminal
  often enough that the terminal sink's neutralization is the property that matters there.
- **Making `echo` a compile error in a context with no sink.** The terminal default leaves no such
  context, and an error for a construct with a safe, obvious meaning is friction that buys no security.
