What a watchdog report does is **report and shed, never kill**: the affected core takes no new work because it runs nothing, and `max_in_flight` accounts for its share as unavailable so the remaining cores are not asked to carry a ceiling that assumes it (`rule:http-server/admission-is-arithmetic-not-a-number`). The wedged core also leaves the live count the accept share divides by, so the cores still turning take its part of new connections (`rule:http-server/the-accept-fan-out-is-one-worker-per-core`). The watchdog reads the in-flight deadline each worker already keeps, so a worker pays nothing for being watched.

Admission subscribes to the watchdog's report and grows no detector of its own
(`crates/nvs-server/src/admit.rs`). Every sweep writes how many cores are watched, how many are wedged
and each core's own flag. The count refuses at `max_in_flight` less the wedged cores' share, so one
wedged core of two halves it. The sweep that finds the core turning again clears both, and its share
returns within one interval. A request pays one thread-local read and three relaxed loads for it, and
the process holds two counts and one flag per core.

**The core that admits is never counted as wedged.** Admission runs on the core the request arrived on,
so that core is turning whatever its flag says. Its flag is cleared only by the next sweep, so after a
helper call longer than the margin (`rule:http-server/time-is-bounded-inside-a-helper`) the flag stays
up for one interval after the core turned again. Admission leaves its own core out of the wedged count,
so the requests in that interval are admitted, and a server of one core is never left with a ceiling of
zero by its own recovery.

Killing is not available and the rule does not pretend otherwise. A thread cannot be safely killed in-process, and the process boundary that would make it possible is the one `rule:http-server/the-residue-is-one-named-fault-class` declines. The one process-level end this leaves is the service manager's own, and it is not this rule's kill: a
unit with `WatchdogSec=` set stops a process that has stopped pinging, and
`rule:packaging/the-generated-unit-is-hardened` gates that ping on this rule's detector — withheld only
where **no** core is turning, which is a process with nothing left to shed onto and nothing still
serving to be ended. Detection without a kill is still worth its cost: a wedged core that is reported degrades a service measurably, while a wedged core that is silent looks like a capacity problem for as long as anyone is willing to add capacity.

**Declined:**
- **Refusing a request on a core the watchdog reported.** A wedged core runs no admission, so the
  refusal fired only in the interval after the core had turned again. It answered `503` with the cause
  `capacity` to the first requests after a long helper call, while memory and the count both had room.
- **Re-reading the core's deadline at admission to tell a stale flag from a live one.** A core that
  admits is turning, so the answer is known without the read, and the code would keep a path that
  never refuses.
