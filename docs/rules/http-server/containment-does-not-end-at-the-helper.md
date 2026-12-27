`rule:errors/propagation`'s `nvs_helper!` wrapper contains a panic raised beneath a JIT frame. Code that runs on a worker with no request beneath it — the accept loop, the HTTP reader, the compiled-unit cache index — is outside it. So **the worker task's root is wrapped in `catch_unwind` as well**, applied by the task-spawning helper rather than written per call site, for the same reason `nvs_helper!` exists: a shape carries the obligation, so a future task cannot omit it by not knowing about it.

Two outcomes, split on whether a request owns the fault:

- **Beneath a request root** — the request fails through the escalation ladder as an internal panic, which `rule:errors/panics-bypass-user-code` routes past user code. The worker continues; its other in-flight requests are untouched, because everything the failing request owned is in an arena released wholesale (`rule:security/arena-is-an-ownership-root`).
- **Outside any request** — there is nothing to charge it to and the state that faulted is shared, so the worker is **retired**: it stops accepting, its in-flight requests finish under the existing drain, and a replacement is started. After an internal panic the runtime's own state is what cannot be trusted, and that reading applies to shared state as it does to request state.

An accept loop is the exception, because its state is its own and is built again at each start. A panic in the loop of `[server] listen` or of `[metrics] listen` is written to the log, and the same task starts the loop again after 100 ms (`kept_accepting`, `crates/nvs-cli/src/serve.rs`). The connections it had accepted go on.

The server's other loops go on in the same way. A pass of the schedule ticker that panics is written to the log, and the next pass starts after 100 ms with the same roster (`tick_on_this_core`, `crates/nvs-server/src/schedule.rs`). A push of `[metrics]` or `[trace]`, the sealing of the debug spool and the freeing of replaced programs each start again after 100 ms (`kept_until_drained`, `crates/nvs-cli/src/serve.rs`). The task that follows a reload for the exporters keeps the ones it has.

A queue worker starts again after five seconds with a new connection (`kept_claiming`, `crates/nvs-cli/src/worker.rs`). The job it had claimed is claimed again after `[queue] visibility`, and that attempt counts, so a job that causes such a panic each time ends in the dead-letter table. The task that follows a reload of `[queue]` keeps the running workers, which are its children, and tries the same configuration again after a second (`Crew::keep`).

The task that starts placed work on a core receives again after 100 ms (`kept_receiving`, `crates/nvs-host/src/worker.rs`), on a serving core and on one `nvs run` started. The children it had placed go on, and a placement it had not begun waits for the next run. The one it was starting when it panicked is answered as stopped.

This costs nothing on the path that does not panic, and is one wrap per *task* rather than per call.

**Declined:**
- **`panic = "abort"` plus a supervisor.** Simpler than the outer wrap and the teardown rules combined, but
  it turns every containable runtime bug into a process kill, which is the guarantee this rule exists to
  strengthen (`rule:http-server/no-path-reaches-abort`).
