`[debug] store` decides whether debug records are persisted at all, is off by default, and can only
subtract — no run mode, no log level and no other directive turns it on.

It is deliberately not a reading of the run mode and deliberately not a level threshold. `[log] level`
is a legitimate operational dial whose production default is `Info` and which a tree may legally
raise to chase a bug; if the debug stream rode it, that ordinary action would silently begin
persisting complete typed dumps of request data. **A reasonable operational dial must not double as a
data-exposure switch.**

So this is a second gate read together with every ceiling already in force, and off wherever either
says off. `rule:testing/debug-mode-directive`'s reconnaissance argument does not weaken because a
second key said yes, and a tree that writes no `[debug]` block gets no debug stream at all. The key is
`RuntimeTighten`, as `[debug] mode` and `[debug] inline` are: a request may turn its own recording off,
and no code can turn it on. What it turns on is the spool
(`rule:testing/the-debug-stream-reaches-the-service-through-the-disk`); what a request's record holds
in `development` is `rule:testing/a-recorded-request-keeps-its-input-with-credentials-replaced`'s, and
which process starts the service is
`rule:testing/nvs-debug-is-the-service-and-a-development-server-starts-it`'s.

With the gate on, every request records its bounded span events (`query`, `http`, `spawn`) whatever
the sampling decision, because the spool is where they go. The unbounded `call` events still need the
`trace` probe bit (`rule:testing/debug-probes`).

With the gate off nothing reaches the disk, so a debug record that survives into a deployment costs
the predicted-not-taken branch `rule:testing/debug-probes` already pays and nothing further. The gate
sets no probe bit: `Ctx::records_spans` is the one reader besides the spool's writer, so a run with
`store` off has the probes of a run that writes no `[debug]` block.

**An armed capture is the one other way a record is written**
(`rule:testing/a-capture-is-armed-for-a-window`, designed and owned by goal
`viewer-reaches-servers`). On a server with `[debug.remote]`, a developer with
a listed key arms one for a scope and a window, and the requests it matches are spooled where `store`
is off. The gate's reason holds, because the arm comes from outside the request: no run mode, no log
level, no request and no code a request runs turns it on. `Core\Debug::captureIfArmed` only returns
whether a developer armed its point, and arms nothing. A request still turns its own recording off
with `[debug] store = false` in its tree, and a capture does not reach it.

**Every run the configuration reaches records:** a server's requests, its scheduled runs and its
queue jobs, and `nvs run` and `nvs test`. A command that shares the server's `nvs.toml` and should
record nothing is given a later `--config` with `store = false`, which the key's subtract-only
reading already honours.

**Declined:**
- **A second key that turns recording off for command runs alone.** A later `--config` with `store =
  false` already does it, and a second switch for the same gate is one more key every reader learns.
