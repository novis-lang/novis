A value outlives the request that made it only by being **put into a named store**. There is no
ambient place to leave one: no shared segment, no cross-request superglobal, no static that survives
a request, and no process-wide table a later request can read.

`Core\Cache` is the sanctioned exception, and it is a member per tier — each handing back a store,
none taking a flag — so the choice a program made is visible in review rather than buried in an
argument list. The memory tier is a **cache and not a store** — it must always be correct to find
nothing there — and anything whose value is relied upon uses the shared tier
(`rule:concurrency/the-memory-tier-cannot-hold-what-must-be-coherent`).

The test is **what a program relies on**, not where bytes live. Per-core state derived from its own
inputs and unreadable by any program is not cross-request state: a compiled-pattern memo is
observable only as speed, and a metrics registry holds approximate aggregates that no program can
read and nothing decides on. Both are capped and neither grows with the requests served, and a
store's bytes stay off every request's reading by the balance
`rule:concurrency/a-cross-request-stores-bytes-are-its-own-balance` describes.

**Every value of the implementation that can outlive a request is in one register.** Many requests
share one thread, so a value left on the thread or in the process can change the next reply.
`data/shared-state.json` has one row for each `thread_local!` value and each changeable `static` of
the shipped crates: what it has, how long it lives and what resets it. A new one owes a row, and a row
with the life `request` names its reset. That reset runs on a normal end, a thrown error, a limit, a
cancel and a panic, so it is a guard's `Drop` or the end of the request itself. A value that is set
while a task waits is saved and put back around the wait.
`bun nv shared-state --check` holds the register to the sources, and `tools/nv/cmd/shared-state.ts`
says what counts as a site.

Declined: a comment at each site in place of the register, because no check can read it as data.
