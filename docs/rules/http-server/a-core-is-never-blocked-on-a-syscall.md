The runtime is one single-threaded scheduler pinned per core, and a request never migrates. A blocking syscall on that thread stalls every coroutine pinned to the same core — the requests that lose are the neighbours, and they did nothing. A socket read is *not* one of those syscalls: the stream parks the coroutine and hands the core back (`rule:concurrency/the-reactor-reports-readiness`, `rule:concurrency/the-parking-contract`), which is the cheaper mechanism and the one to reach for whenever the kernel can report the wait.

**Filesystem calls, name resolution, and waiting on a child process go to the blocking pool**; the reactor thread issues no call that can block on external state. The pool is **bounded at twice the core count**, per worker, and never grows with requests served. A thread that an open SQLite transaction or a `queryEach` keeps, and a thread that waits for something outside the program, are outside that bound, as the last two paragraphs before *Declined* say. The handoff costs microseconds against operations that cost milliseconds, and what it avoids is an entire core idle for the same interval.

**Static serving is one of them.** The server's file lookup and open (`OnDisk`) each hand their whole body to the pool as one job: the `stat`, the canonical path and a link's walk for a path a mount selects, and the `stat`, the open and the `fstat` for the file it sends. A file body reads each 64 KiB chunk as one job, with the file moved in and back, and its first job seeks to the range's start. That covers a static mount, the default document, a miss that reaches the entry and the file a `Core\Response::sendFile` names. What it spends: one hand-off per path asked and one per chunk sent. A request under `static = true` pays one to three hand-offs before its program runs.

**A cold compile is one of them.** A request for a program with no compiled unit reads the entry file and compiles it as jobs on its core's pool, and every caller behind that compile parks on its core without a pool thread (`rule:config/an-edit-reaches-the-next-request-without-a-restart`). Those jobs run through `run_for_process`, so their CPU time and leftover memory are the process's, not the request's.

**A job's CPU time is the request's.** The pool thread reads its own CPU clock before and after each job, and each answer a pinned thread gives, and the task adds the difference to its request's charge when the answer lands. `[limits] cpu_time` then counts a slow statement or a large file hashed off the core exactly as it counts the same work on it (`rule:security/isolate-budget-is-the-trees`). That is two clock reads per job, and one more word per published request tree.

**A job its task gave up on in the queue is skipped.** A task that waits with a deadline stops
waiting when the deadline passes, and marks the job abandoned. The pool thread reads that mark before
it runs the job: an abandoned job frees what it holds, releases its thread and sends its wake, and its
body never runs. So a queue of abandoned work does not hold the pool's threads past the requests that
queued it. A job that has started still runs to its end. What it spends: one uncontended lock per job
on the pool thread.

**At most 128 jobs per worker run on after their task left.** A name lookup cannot be stopped, so one
whose caller reached its time limit keeps its thread until the system's resolver gives up. Its request
may have ended, so no bound of requests counts it. While a worker has 128 of them, `run_until` starts no
job. A lookup with a time limit then throws a `RuntimeError` at once that says why. A lookup with no
time limit still runs, because its request waits for it and is counted. What it spends: at most 128
thread stacks per worker, those of the lookups in flight when the count was reached, and one
uncontended lock per call with a deadline.

The bound is stated because the default it replaces is not: an unbounded pool of threads that each reserve a stack is a footprint that grows with a workload's blocking fan-out rather than with its concurrency. What the pool spends, per `rule:programs/memory-priority`: at most that many OS thread stacks per worker, resident only in what a job touches, plus one boxed Rust `FnOnce` per job in flight.

**A kept thread is outside the bound.** An open SQLite transaction and an open `queryEach` each keep one
thread, and the program runs its own code between their statements. That code can wait for a slow
client or another server. Inside the bound, a few such requests would keep every thread, and every
other request of the worker that reads a file would wait for them. So the pool may have one thread more
for each one that is open, and a thread above the bound ends when one of them does. What it spends: one
thread stack for each open transaction or walk, and `[db.<name>.pool] max` caps those.

**So is a wait for something outside the program.** A child process, a pipe of one, the program's
standard input, a name lookup and a SQLite statement each wait for as long as another side likes. The
statement waits for the write lock of another request. Such a job calls
`nvs_host::blocking::outside_the_bound` before it waits, and its thread is outside the bound until the
job ends. A job that reads or writes a file stays inside it. What it spends: one uncontended lock per
such job, and one thread stack for each one that waits while the pool is full. A child process costs far
more than the thread that waits for it, and it runs before the wait starts.

**Declined:**
- **An abandoned lookup counts inside the bound again.** A slow name server would then take every thread
  of the bound, and every file read of the worker would wait for it.
- **A lookup past the 128 waits for a place.** Its request would wait for a name server that already
  does not reply. An error at once lets the program go on.
- **A larger fixed bound for the kept threads.** It moves the point where they fill the pool. It does
  not remove it.
- **A SQLite statement leaves the bound only once it meets a lock.** SQLite calls a busy handler at that
  moment, but a handler of our own replaces the busy timeout, and every deadline would need a second
  mechanism. A statement that meets no lock costs one uncontended lock of the pool instead.
- **`io_uring` for the blocking paths.** It is faster and would remove the handoff rather than bound it,
  but it is a second I/O model on one platform only, in a workspace that keeps its runtime dependency
  surface narrow. Simplicity outweighs it until a measurement says otherwise.
