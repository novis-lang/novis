A cancelled task is torn down by the runtime where it parked. **No `catch` clause runs, no
`finally`-shaped cleanup runs, and no registered handler runs.** Native teardown still runs, because
none of it is script: the arena is dropped, refcounts are released, an open transaction is rolled
back by its own drop, an open file is closed.

Cancellation is therefore **not a `Throwable`** and cannot be caught, exactly as a resource-limit
report is not one. There are three ways to be cancelled — a sibling threw, a deadline expired, or
the parent died, which for a served request includes a client disconnecting when its method is
listed in `cancel_on_disconnect` or its `disconnect_grace` runs out
(`rule:http-server/a-request-outlives-a-client-that-goes-away`) — and all three mean the request is
already failing. Running arbitrary user cleanup there means running unbudgeted code
inside a failure, which is how a timeout becomes a hang, and a `catch (Throwable)` that swallowed a
cancellation would do exactly that.

**A cancelled parent runs nothing after its `await`.** A task that waits for a `spawn script` child
stops the child first and waits until it has ended. The request then ends at the `await` itself, on
the same core and across cores.

**A cancelled request ends at the member that waited.** Many waits cannot return at the notice: a file
read or a SQLite statement on the blocking pool runs to its end, and a socket read gives its driver an
I/O error. So the scheduler records the notice on the request's context as it resumes the task. When the
member returns, its value is released or its error is dropped, and the request stops. A member that calls
a callback after such a wait is stopped at the callback's first member call. It costs two loads per
member call.

The consequence to learn: **work that must happen does not go in a cancellable task's cleanup.** It
goes inside the transaction that made it necessary, in
`rule:concurrency/after-response-outlives-the-connection`'s deferred work, or in a durable queue.

**Declined:**
- **Cancellation as a catchable `Throwable`.** It is familiar and lets a `finally` clean up, and it
  runs unbudgeted code inside a failure, which `rule:errors/escalation-ladder` refuses at every tier.
- **A narrow cleanup hook that runs on cancellation.** It would need a reserved budget and a
  zero-retry rule of its own, the way the ladder's tiers have one. That is a new mechanism with its
  own argument to win, and it is not offered as an exception to this rule.
