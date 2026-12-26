`Core\Queue` is eight members, each asked about a job by its receipt or about a queue by its name:
`push`, `status`, `cancel` and `stats` are the four a request asks and take no capability, and
`delete`, `purge`, `jobs` and `retry` are the operator's four and take `queue.purge`.
`push(string $script, {…})` answers a `Queue\Id` — a receipt that carries its queue with it, not the
row's primary key — and `status`, `cancel`, `delete` and `retry` are asked with that receipt rather
than with a number a caller would have to carry a queue name beside. `stats`, `purge` and `jobs` are
asked about a *queue*, because what they watch or change is a population rather than a job. `stats`
answers a `Queue\Stats` whose counters are members read out of one statement, so they describe one
instant rather than several. They are what is waiting, what a worker holds and what the jobs still in
the queue have attempted, then how deep the dead-letter table is and what the jobs in it attempted
before they were buried: every attempt is in exactly one of the two sums, because a job's attempts
move with its row.

**`status` returns a `Core\Queue\JobStatus`**, the whole situation of one job, read by one statement
over both tables. Its members are `state(): Core\Queue\State`, `attempts(): int`, `maximumAttempts():
int`, `nextRunAt(): ?Core\Time\Instant` (set only while `Pending`), `failedAt(): ?Core\Time\Instant`
(set only while `Dead`), `lastError(): ?Core\Queue\AttemptError`, the newest `errors` entry
(`rule:concurrency/attempts-are-finite-and-a-dead-letter-is-kept`), and `id(): Core\Queue\Id`, the
receipt of the job. `Core\Queue\AttemptError` has `errorClass(): string`, `message(): tainted string`,
`startedAt(): Core\Time\Instant` and `retryAfter(): ?Core\Time\Duration`. The message is `tainted`
because a mail or HTTP server can have written part of it. A deleted job and a forged Id throw the
same error. What it spends: one object per call, plus the last `errors` entry, which is capped, and
one Id.

**`jobs(string $queue, Core\Queue\State $state, int $limit)` lists a queue's jobs in one state,
newest first**, as an `array<Core\Queue\JobStatus>`. `State::Dead` reads the dead-letter table and
every other state the jobs table. `$limit` is required and is `1` to `1000`; any other value throws a
`LogicError` at the call, so a listing is always a bounded page. **It takes `queue.purge`**, because
each record carries the job's receipt and a receipt is what `cancel` and `delete` act on: a request
that could list another request's jobs could stop them. What it spends: one statement and at most
`$limit` rows, each one `JobStatus` with its error and its Id.

**`retry(Queue\Id $job): bool` moves one dead job back to the jobs table as pending**, matched by its
id, queue and token as `delete` matches it, in one statement or one transaction. The job keeps its id,
so every receipt for it still works, and its script, arguments, tag, token, attempt ceiling, backoff,
grants, limits and `errors` array. Its attempts are `0`, it is due now and no worker holds it. It
answers `false` when no dead job matches, which is the answer a second `retry` gets. A job pushed with
a `key` gets the key back only while no pending job holds it; otherwise it is pending without one, so
a retry never fails on the dedupe key. It takes `queue.purge` for `delete`'s reason: it changes the
record of another job. The dead-letter table keeps `grants` and `limits` for this member, because a
job whose row records no narrowing runs at the worker's ceiling and a retried job must not run wider
than it was pushed (`rule:concurrency/a-jobs-budget-and-grants-are-recorded-at-enqueue`).

**`nvs queue list` and `nvs queue retry` are the same two acts for the operator.** `nvs queue list
--state <state> [--queue <name>] [--limit N]` prints one line per job, newest first: its id, its
attempts as `used/ceiling`, and the first line of its last error. `--queue` defaults to `default` and
`--limit` to `50`, within `jobs`' bounds. `nvs queue retry <id> [--queue <name>]` moves one dead job
back and exits `1` when the queue has no dead job with that id. Both run on the connection `nvs queue
migrate` opens, as the operator, so neither asks `queue.purge`, and the retry names the job by its id
and queue with no token: it reads the token, then sends `retry`'s own move. They send `jobs`' and
`retry`'s own statements, so a command and a member act on the same rows. The error text is the
program's, so every control, line-separator and `Bidi_Control` character in it prints as its escape.

**A `Queue\Id` is the row number, the queue and a random token.** `push` draws 16 bytes from the
operating system's secure generator for each job and writes them into the row, and the Id carries
them. `status`, `cancel`, `delete` and `retry` match the row on all three in one statement, so a
changed or guessed Id finds no job, and the answer is the one a deleted job gets. The Id has a string
form that a later request parses back, so a program can hand it to a client. **Who may use an Id is
the app's check**: the app stores the string beside its own record of who started the job, and looks
it up by the string and the signed-in user before it calls `status` or `cancel`. The token makes a
guessed Id useless; it does not say whose job it is. `Core\Queue\Id::parse` and `tryParse` take a
`tainted` string, since the string comes back from a client, and the Id has no text a program can read
but `toString`, a plain `string` built from checked parts. No answer tells a forged Id from a deleted
job: one statement serves both, so the time taken is the same too. What it spends: 32 bytes of text
per row in each table, and one more slot per Id.

Declined: row numbers as the whole Id, because they count up and one missed ownership check exposes
every job; a signature under a configured key, because a leaked key forges every Id and rotating it
breaks every Id already handed out; a hash of the token in the row, because a deduped `push` must
return the pending job's Id and so needs the token back; an `owner` option on `push`, because the
owner is a fact only the app knows; `jobs` without the grant, because its answer is other jobs'
receipts; a default `$limit` on `jobs`, because a listing names the page it wants; and a `retry` that
fails when its key is held, because the operator asked for the job to run and the key only dedupes
pushes.

The shape is `rule:core-api/shape-rules` throughout: subject first, one trailing options shape,
nothing mutates, failure throws, absence is `?T`. `push`'s options are the job's own — its queue, its
earliest run time, its attempt ceiling, its backoff base, a dedupe `key` that admits at most one
pending job per key of its queue, a `tag` that names a group instead
(`rule:concurrency/a-tag-groups-jobs-and-a-key-dedupes-them`), and the isolate's limits and grants
(`rule:concurrency/a-jobs-budget-and-grants-are-recorded-at-enqueue`).

**The operator's four take a capability, and the request's four do not.** `delete` and `purge` can
destroy the record that work existed (`rule:concurrency/queue-deletion-is-explicit-and-bounded`),
`jobs` hands out other jobs' receipts, and `retry` changes another job's record. `push` takes none
because it names no block and so has nothing for a grant to be about, and `status`, `cancel` and
`stats` read or release what the caller already holds a receipt for.
