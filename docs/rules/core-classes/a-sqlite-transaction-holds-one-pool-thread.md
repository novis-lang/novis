A SQLite transaction the runtime writes runs as **one job on the blocking pool**, from its `BEGIN` to
its end. `nvs_db::SqliteConn::in_one_job` takes the connection's lock on one pool thread, runs
`BEGIN IMMEDIATE`, runs every statement of the transaction against the locked connection with no
handoff of its own, and commits or rolls back on the same thread. The session store's write-back, the
queue's outermost push with a key and its statement pairs, and the worker's claim and dead-letter move
each take it.

**Why.** SQLite has one writer, and a writer that waits for the lock waits inside the C call, on a
pool thread. A transaction that sent one job per statement gave up its thread between statements. On
a core with many writers, the waiting writers then filled the pool, and the lock holder's next
statement queued behind them for a thread. The holder could not commit, and the waiters timed out with
`Deadlock`. One job per transaction keeps the holder's thread from its `BEGIN` to its end, so the
lock is always released, and the waiters each get it in turn.

**What the job keeps.** The connection's busy state is set for the job and cleared after it, as the
separate calls set it. The `BEGIN` and the end each return a span, and every statement inside makes
its own, which the caller names after the job, so the trace events are unchanged. The busy timeout is
the one filed on the connection before the job. The job's memory charge and CPU time return to the
request as every job's do (`rule:http-server/a-core-is-never-blocked-on-a-syscall`). A refused
`COMMIT` rolls back, so the connection never stays inside a transaction after the call. A panic in
the steps rolls back before it is carried to the caller.

**A nested level is not a job.** A queue push inside the request's own transaction opens a savepoint
on the connection, because its lock is already held by the transaction around it.

**A transaction a program opens keeps one pinned pool thread.** `Core\Db::runTransaction` runs
program code between its statements, so it cannot be one closure. Its outermost `BEGIN` takes a
thread with `nvs_host::blocking::pin` first, and runs on it. Every statement, savepoint, `COMMIT` and
`ROLLBACK` of the transaction then runs on that thread, and the thread goes back to the pool when the
outermost level ends. A `db:` test's transaction takes it the same way. The thread takes the
connection's lock inside each statement and holds nothing between them, so a reset and a busy
timeout filed on the core never wait for it. A thread is taken before the `BEGIN` runs, so a wait for
a free thread never holds a lock. A refused `BEGIN` gives the thread back at once. A request that
ends with its transaction open gives it back at the pool's reset, or when the connection is dropped.
A `queryEach` inside the transaction still takes a second thread for its walk.

**Memory:** nothing beyond the job itself: one boxed closure and its owned parameters per transaction
in flight, O(in-flight). It does less work than one handoff per statement
(`rule:programs/less-work-is-taken`). A pinned transaction holds one pool thread above the core's bound
for as long as it is open, which ends with its request: O(in-flight) too
(`rule:http-server/a-core-is-never-blocked-on-a-syscall`).

**Declined:**
- **A larger pool bound.** It moves the point where writers fill the pool. It does not remove it.
- **A busy handler that gives up at once.** A writer would then fail instead of waiting its turn.
- **A lock wait parked on the core instead of a pool thread.** SQLite's busy wait is inside the C
  call, so it cannot be parked.
