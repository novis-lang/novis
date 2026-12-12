`Core\Db::statementCount(): int` returns how many statements the current request has run. It is the
number a test or a handler compares against a bound to catch a loop that runs one query per row. It
counts what `rule:observability/a-query-is-a-trace-event` records as `query` events: one per statement
that ends, counted where its span is filed, whether or not anything is tracing. So an `executeMany`
counts one, as the trace shows it, and a transaction counts its `BEGIN` and the command that ends it.
A statement the server refused files no event and is not counted. A queue member's statements count
the same way, each one it runs. The count never holds statement text or a value.

The count is one word on the request's context. A task's context starts at zero, and the group that
ran the task adds the task's count to its parent's when it collects the task, beside its output and
its assertions. The parent waits for every task before the call returns
(`rule:concurrency/nothing-is-still-running-when-a-call-returns`), so the count a handler reads after
`Core\Task::all` includes every statement its tasks ran. A task cancelled midway adds what it ran
before it stopped. A task torn down by a forced unwind adds nothing, because its body never reaches
the point that takes its count.

An isolate starts at zero and counts its own. A served request runs in an isolate of its own, so its
count is its own and does not grow across a keep-alive connection. A test case runs in its own
isolate (`rule:testing/isolate-per-test`), and so does a request `Core\Test::request` runs. A command
has no request, so the count is the program's.

**What it costs:** eight bytes per context, one add per statement, and one add per task as it ends.

**Declined:**
- **A per-statement listener, `onStatement`, with the connection name, the text and the duration.**
  It runs program code inside every statement, on the request path. The trace already records each
  statement with those fields, and it is inert unless asked for.
- **A count shared by the whole request tree through one atomic word.** It would let a task's
  statements show in the parent before the task ends. But the parent cannot read the count while a
  task it waits on still runs, and an atomic add on every statement pays for an ordering nobody reads.
- **Counting an attempt where the watch is built.** A transaction builds one watch for every command
  it runs, so a count per watch would read one where the trace shows three events.
