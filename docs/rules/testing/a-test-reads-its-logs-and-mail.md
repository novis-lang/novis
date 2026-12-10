`Core\Test::logs(): array<Core\Test\LogRecord>` returns every log record written since the test
started, by the test, its requests and its runs, in the order written. `Core\Test\LogRecord` has
`level(): string`, `message(): string` and `fields(): array<mixed>`. Records still reach their `[log]
target`, so a test's report and a run's log file read the same. What it spends: the records of one
test, freed with it.

**Under `nvs test`, `Core\Mail` sends nothing.** `Core\Mail::send` keeps the message and opens no
connection, and `Core\Test::sentMail(): array<Core\Test\SentMail>` returns the messages sent since
the test started, by the test, its requests and its runs, in the order sent. `Core\Test\SentMail`'s
members are the fields `Core\Mail::send` takes, read back, and what it wrote: `messageId()`,
`fromName()`, `inReplyTo()`, `references()`, `unsubscribe()`, `isAutoSubmitted()`, `bounceTag()`, and
`attachments()`, each a `Core\Mail\Attachment` with `name()`, `type()`, `bytes()` and `isInline()`.
`html()` is the HTML as sent, its CSS inlined, and `text()` the plain text as sent, built from the
HTML where the program gave none. A `[mail.<name>] capture = true` block keeps its mail the same way
outside a test (`rule:core-classes/mail-transport`). It is the reason an outbound HTTP call is
answered from a table in a test (`rule:testing/an-outbound-call-is-answered-from-a-table`): a test
never reaches a real person. What it spends: the messages of one test, freed with it.

**A test can make a send fail.** `Core\Test::answerMail(string $reply, { lost: bool })` makes the next
`Core\Mail::send` in the test throw the `Core\Mail\SendError` that `$reply`, such as `451 4.7.1 try
again later`, gives as if the server sent it after the final `.` (`rule:core-classes/mail-send-error`).
`lost: true` gives the `Unknown` case instead, a connection lost before any reply. Each call adds one
answer, and each send takes the oldest one left; once none is left, sends are captured again. A
failed send is not kept in `sentMail`. `$reply` is one line that starts with a 4xx or 5xx code, and
with `lost: true` it is `''`; any other `$reply`, and a call outside `nvs test`, throws a
`LogicError`, because each is an answer no send could meet. What it spends: the answers of one
test, freed with it.

**Under `nvs test`, `Core\Queue::push` stores nothing.** It keeps the job in the test's list and
opens no connection, and `Core\Test::pushedJobs(): array<Core\Test\PushedJob>` returns the jobs
pushed since the test started, by the test, its requests and its runs, in the order pushed.
`Core\Test\PushedJob` reads back what `push` took and what it returned: `id()`, `queue()`,
`script()`, `arguments()`, `key()`, `tag()` and `runAt()`. The arguments, the `[queue]` block and
the grants are checked as in production. A keyed push dedupes within the test's list as it would
against the jobs table: a push whose `key` an earlier job of the test has returns that job, and the
list has it once. No worker runs a kept job; a test that wants a job's effect runs its script with
`Core\Test::run`. No setting turns this off, because a test that reaches the real queue is the bug
this closes, as one that sends real mail is. A `.nvst` conformance case is not a test's run, and its
push reaches the table. What it spends: the jobs of one test, freed with it.

A test that reads mail opens an `[imap.<name>] directory` block, a folder of `.eml` files, because an
`[imap.<name>]` server block is opened under `nvs test` like any other network door
(`rule:core-classes/imap`).

What a request or a run wrote crosses back into the test as a copy, because nothing crosses an
isolate boundary by reference (`rule:security/isolate-shares-nothing`).

**Declined:**
- **A fake for `Core\Process`.** A program that runs a command wraps it in its own class, and
  `Core\Test::double` replaces that class (`rule:testing/doubles`).
- **Running a pushed job in process under `nvs test`.** A test would run work it never asked for,
  and a job that calls a service would reach it.
- **Status, cancel and stats answered from the test's list.** They read the jobs table, and a test
  of the table's own behaviour is a Rust test against a real database.
- **Running a `[[schedule]]` row from a test.** `spawn script` runs the script the row names, so a
  test reaches the same code without a scheduler.
