Durable background jobs live in one jobs table and one dead-letter table, in a connection the
operator names in `[queue]`. The runtime owns that schema **as a value** — a `Core\Db\Schema`
converged by `nvs queue migrate`, an explicit operator command — which is one description of the two
tables rather than one per dialect. A hand-written DDL list per backend is one chance to drift per
backend, and the backend nobody wrote is indistinguishable from one nobody supports.

**At most one *pending* job per dedupe key, and what enforces it is a plain column under a plain
unique key.** The jobs table carries `dedupe_pending`, which the statements maintain: it holds the
job's `dedupe_key` while the job is pending and `null` once it is claimed, succeeded, cancelled or
dead-lettered. `dedupe_key` names the queue and the key together
(`rule:concurrency/a-tag-groups-jobs-and-a-key-dedupes-them`). A partial index (`… where state = 0`) and a stored generated column each say the same
thing, and neither is in `rule:core-classes/schema-is-a-value`'s vocabulary — they are two dialects'
answers to one requirement, which is exactly what a schema value exists to stop being. A null
collides with nothing on any of the five, because a unique key's nulls are distinct on every backend
(`rule:core-classes/a-unique-key-reads-nulls-as-distinct`) — four give it directly and SQL Server
through the filtered index its emitter writes — so the guarantee is one guarantee, stated once, on
every backend `Core\Queue` runs a statement against.

That is the queue reading a property of the vocabulary rather than the queue asking for one. The
alternative — a `not null` column with a generated token per released row — is refused for a reason
that outlives any one backend: such a column cannot be added to a table that already holds rows, so
it would be a schema no existing deployment could converge to, while a nullable one arrives as a
`Safe` step.

**The unique key, and no lock, decides which of two pushes of one key stores its job.** A keyed push
reads the key and then inserts, and the read takes no lock on any backend. A `for update` or
`updlock, holdlock` over an absent key locks the gap the key would occupy, and two pushes that each
held that gap then waited on the other's: a deadlock every time two pushes of one new key met. So
two such pushes both insert, and the unique key admits one:

- **PostgreSQL** runs one statement, whose insert carries `on conflict (dedupe_pending) do nothing`.
  The loser inserts nothing and gets no error, and a second statement reads the winner's job. No
  error means no aborted transaction, so this holds inside the caller's transaction as well.
- **MySQL, MariaDB and SQL Server** run the read and the insert in one transaction, or one savepoint
  inside the caller's. The loser's insert is refused with a unique violation, or with a deadlock
  behind an entry a claim has just cleared, and the push runs the pair again
  (`rule:concurrency/a-tag-groups-jobs-and-a-key-dedupes-them`). Inside the caller's transaction on
  MySQL and MariaDB that second read is a locking read (`lock in share mode`): the transaction's
  plain reads see the snapshot its first read took, and the winner committed after it.

**Both tables carry a nullable `token` column**, the job's 16 random bytes as 32 lower-case hex
characters (`rule:concurrency/queue-members`). Text and not binary, because every value the
queue binds goes out as text on all four drivers, and hex has one written form per byte string, so a
case-insensitive collation still compares two tokens exactly. Nullable for `dedupe_pending`'s reason:
`nvs queue migrate` adds it to a live queue as a `Safe` step. A null never equals a token, so a row
written before the column matches no `Queue\Id`. The dead-letter move copies it, so a buried job's Id
still reads `Dead`.

**Two names are one queue only when their bytes are equal, on every backend.** The usual collation of
MySQL, MariaDB and SQL Server takes `mail`, `Mail` and `máil` as one text, while the `queue.purge` grant
names one queue exactly. So on these three a queue's name and a tag are stored in a form that no
collation folds: every byte but `a-z`, `0-9`, `-`, `_`, `.`, `:` and `/` is `%` and two hex digits, so
`Mail` is stored as `%4dail`. A form longer than the column is `%-` and the SHA-256 of the name.
PostgreSQL and SQLite compare text exactly and store the name as it is. `stored_name` in
`crates/nvs-stdlib/src/queue.rs` is the one writer.

- **Speed.** One pass over a short name per statement. The indexes and the statements stay as they are.
- **Usability.** An operator who reads the table on these three sees the stored form. `nvs queue`, the
  debug viewer and every member show the name the program wrote.
- **Rows an older Novis wrote.** The worker claims with the stored text itself, so a waiting job still
  runs. `jobs`, `stats` and `purge` do not find such a row when its name has other characters.

**Applications on one queue database share its queues.** A queue's name has no application in it, so two
applications that both push to `default` push to one queue, and each job runs under its own script's
blocks. Give each application its own queue names, or its own database, where a purge of one must not
reach the other.

DDL is an injection sink and a privileged act, so **the runtime never issues it implicitly**, not at
boot and not from a request; applying the plan takes `db.schema` like any other DDL
(`rule:core-classes/schema-apply-capability`). A server whose queue database is behind that schema
does not create what is missing: it refuses to serve and names `nvs queue migrate`. That makes the
migrate command one more operator step a deployment has to get right, and implicit DDL from a running
server is worse in every way that matters here.

It may be the application's own database, and that is the recommended configuration, because a
transactional enqueue — the property the whole design rests on — requires it. A separate queue
database is permitted and silently gives up that property, which is why the documentation says so at
the point the option is offered. The cost of the recommended configuration is write load on the
application's primary database, and that cost is the reason `[queue] connection` is a setting at all.

**Declined:**
- **A runtime-owned durable log on disk.** It ties a job to one machine's disk, so a second instance
  cannot see it and a rescheduled container loses it, and durability becomes the runtime's to prove
  rather than the database's to provide.
- **`Core\Cache` as the store.** It must always be correct to find nothing in the cross-request store
  (`rule:concurrency/cross-request-state-is-explicit`), which is right for a cache and disqualifying
  for a job somebody is waiting on.
- **`insert ignore` on MySQL and MariaDB.** It turns every error of the insert into a warning, not
  only the duplicate, so a real failure would return a job that was never stored.
- **A binary collation on the two columns.** Every live queue would need a rewrite of its table, and
  collations are outside the schema vocabulary (`rule:core-classes/schema-vocabulary-is-closed`).
- **A second, exact comparison beside the indexed one.** The roster groups the names by the collation, so
  a worker would be told `Mail` alone and the jobs of `mail` would wait for ever.
- **A table lock or an advisory lock per key around the push.** Every push would wait on every
  other push of any key, or pay a round trip for the lock, to settle a race the unique key settles.
- **Creating the tables at boot or on first use.** DDL is a privileged act an operator takes, never one
  a running server takes on its own.
