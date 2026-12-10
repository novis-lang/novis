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

**Memory:** nothing beyond the job itself: one boxed closure and its owned parameters per transaction
in flight, O(in-flight). It does less work than one handoff per statement
(`rule:programs/less-work-is-taken`).

**Declined:**
- **A larger pool bound.** It moves the point where writers fill the pool. It does not remove it.
- **A busy handler that gives up at once.** A writer would then fail instead of waiting its turn.
- **A lock wait parked on the core instead of a pool thread.** SQLite's busy wait is inside the C
  call, so it cannot be parked.
