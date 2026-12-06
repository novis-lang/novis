`Core\Queue` is `push`, `status`, `cancel` and `stats` — the four members a request asks, and the four
that take no capability. `push(string $script, {…})`
answers a `Queue\Id` — a receipt that carries its queue with it, not the row's primary key — and
`status` and `cancel` are asked with that receipt rather than with a number a caller would have to
carry a queue name beside. `stats` is the odd one out on purpose: it is asked about a *queue*, because
what wants watching is a population rather than a job, and it answers a `Queue\Stats` whose five
counters are members read out of one statement, so they describe one instant rather than five. Those
five are what is waiting, what a worker holds and what the jobs still in the queue have attempted,
then how deep the dead-letter table is and what the jobs in it attempted before they were buried:
every attempt is in exactly one of the two sums, because a job's attempts move with its row.

**`status` returns a `?Core\Queue\JobStatus`**, the whole situation of one job, read by one statement
over both tables. Its members are `state(): Core\Queue\State`, `attempts(): int`, `maximumAttempts():
int`, `nextRunAt(): ?Core\Time\Instant` (set only while `Pending`), `failedAt(): ?Core\Time\Instant`
(set only while `Dead`) and `lastError(): ?Core\Queue\AttemptError`, the newest `errors` entry
(`rule:concurrency/attempts-are-finite-and-a-dead-letter-is-kept`). `Core\Queue\AttemptError` has
`errorClass(): string`, `message(): tainted string`, `startedAt(): Core\Time\Instant` and
`retryAfter(): ?Core\Time\Duration`. The message is `tainted` because a mail or HTTP server can have
written part of it. A deleted job and a forged Id still give `null`. What it spends: one object per
call, plus the last `errors` entry, which is capped.

**A `Queue\Id` is the row number, the queue and a random token.** `push` draws 16 bytes from the
operating system's secure generator for each job and writes them into the row, and the Id carries
them. `status`, `cancel` and `delete` match the row on all three in one statement, so a changed or
guessed Id finds no job, and the answer is the one a deleted job gets. The Id has a string form that
a later request parses back, so a program can hand it to a client. **Who may use an Id is the app's
check**: the app stores the string beside its own record of who started the job, and looks it up by
the string and the signed-in user before it calls `status` or `cancel`. The token makes a guessed Id
useless; it does not say whose job it is. `Core\Queue\Id::parse` and `tryParse` take a `tainted`
string, since the string comes back from a client, and the Id has no text a program can read but
`toString`, a plain `string` built from checked parts. No answer tells a forged Id from a deleted
job: one statement serves both, so the time taken is the same too. What it spends: 32 bytes of text per row in each table,
and one more slot per Id.

Declined: row numbers as the whole Id, because they count up and one missed ownership check exposes
every job; a signature under a configured key, because a leaked key forges every Id and rotating it
breaks every Id already handed out; a hash of the token in the row, because a deduped `push` must
return the pending job's Id and so needs the token back; and an `owner` option on `push`, because the
owner is a fact only the app knows.

The shape is `rule:core-api/shape-rules` throughout: subject first, one trailing options shape,
nothing mutates, failure throws, absence is `?T`. `push`'s options are the job's own — its queue, its
earliest run time, its attempt ceiling, its backoff base, a dedupe `key` that admits at most one
pending job per key, a `tag` that names a group instead
(`rule:concurrency/a-tag-groups-jobs-and-a-key-dedupes-them`), and the isolate's limits and grants
(`rule:concurrency/a-jobs-budget-and-grants-are-recorded-at-enqueue`).

**Removing a row is not one of these four**, and the two members that do it —
`rule:concurrency/queue-deletion-is-explicit-and-bounded`'s `delete` and `purge` — sit beside them
rather than among them. They are the operator's half of the class: the only members that take a
capability, because they are the only ones that can destroy the record that work existed. `push` takes
none because it names no block and so has nothing for a grant to be about, and `status`, `cancel` and
`stats` read or release what the caller already holds a receipt for.
