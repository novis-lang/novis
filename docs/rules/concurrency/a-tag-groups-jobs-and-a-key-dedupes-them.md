`push`'s `tag` names a group of jobs and `key` admits at most one pending job, and they are two columns
because they are opposites at the point they touch. A tag exists to name **many** rows — a batch, a
tenant, an upload — so that something can later be said about all of them at once. A key exists to
admit **one**, enforced by the unique index over the released-when-claimed column
(`rule:core-classes/queue-storage-is-a-table`). Folding the two would cap every group at one pending
job, silently, at the enqueue that created it.

**A key belongs to its queue.** The same key in two queues is two jobs. Two parts of a program choose
their keys apart, and one key over the whole table would let a job of one queue stop a job of another:
the second push would store nothing and return an id that names no job. The two dedupe columns hold the
SHA-256 of the queue and the key as hex, so the unique key over one column covers both. Hex also
compares exactly under a case-insensitive collation, and it fits the column whatever the key's length.

- **Speed.** One hash per keyed push, beside a round trip to the database.
- **Usability.** An operator who reads the table sees no key text. The queue, the script and the tag
  are still readable.

A tag is inert on the request path. Nothing claims on it, nothing dedupes on it, and no statement a
worker runs reads it; it is written by `push`, indexed with its queue, and read by
`rule:concurrency/queue-deletion-is-explicit-and-bounded`'s `purge` alone. That is what keeps it a
column rather than a feature: a deployment that never purges pays one nullable column and one index
write per enqueue for it, and nothing else.

**Grouping is decided at enqueue, not at removal.** A caller that wants a batch deletable tags it when
it creates the batch, because nothing can group rows that were never grouped. That is a real cost to
the caller, and it puts the grouping decision in the source at the `push` that creates the group
rather than hiding it in the sweep that removes it.

**A keyed push that loses the race to another push of its key returns the pending job.** Two pushes of
one new key at the same moment both find nothing and both insert, and the unique key admits one
(`rule:core-classes/queue-storage-is-a-table` gives each backend's statements). Outside a transaction
of the caller's own, the loser treats a unique violation (PostgreSQL `23505`, MySQL `1062`, SQL Server
`2601`/`2627`), a deadlock (MySQL `1213`, PostgreSQL `40P01`, SQL Server `1205`) or a serialization
failure (`40001`) on its keyed insert as "another push of this key won". It reads the key again and
returns that job's id and token. If the read finds nothing, the winner's job has already left
`Pending`, and the push inserts again. It makes at most three attempts, and the third refusal throws.

Inside the caller's own transaction, a unique violation undoes only the push's savepoint and is
retried the same way. A deadlock or a serialization failure there is not: the server ended the whole
transaction, the caller's writes with it, and a push that repeated itself would commit its job
without them. It throws `Core\Db\DbError` with the server's kind, `Deadlock` or
`SerializationFailure` (`rule:core-classes/db-error`), and a message that says the transaction was
rolled back and can be run again. Both kinds are the ones `runTransaction`'s `retries` repeats.

- **Memory.** Nothing new is held.
- **Speed.** A push that loses a race pays one more round trip, or two. The common keyed push on MySQL,
  MariaDB and SQL Server is cheaper, because its read no longer locks.
- **Simplicity.** The promise of `key` holds with no change to its API, and the reason a keyed push
  throws shrinks to "the database refused it three times".

**Declined:**
- **A retry around the whole push in every case.** Inside the caller's transaction it would repeat a
  push whose transaction the server already rolled back, and commit it without the caller's writes.
- **Running pushed jobs' dedupe in the runtime instead of the database.** A second instance would not
  see it, and the unique key already gives the answer on every backend.
- **A predicate over the payload.** `args` is one JSON document in a text column, so selecting inside
  it is a different unindexed dialect on each of `rule:core-classes/db-one-api`'s backends, over the one
  table in the runtime that grows without bound. A tag gives the same result in one indexed column on
  every backend.
- **A unique key over the queue and the key as two columns.** `nvs queue migrate` never drops a key, so
  every live queue would keep the old one beside it, and the old one still refuses the second queue's job.
- **`key` as the group.** It would cap every group at one pending job (above).
