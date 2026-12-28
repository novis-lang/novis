Beside its changeability class, every directive carries a second field answering a different
question — not *who may set it* but *what applying a change requires*:

| Field | Meaning |
|---|---|
| `Reload` | a new snapshot is enough |
| `Boot` | applying it would rebind an OS resource or re-create the runtime |

The two are independent. A `System` directive may be `Reload` — a capability grant, `[limits.hard]`,
`[mode] ceiling` — and every `Runtime` and `RuntimeTighten` directive is `Reload` by construction,
since such a directive *is* a value read out of the snapshot. A registry that derived either field
from the other would re-create the conflation this field exists to end, so the census test fails if it
ever does.

**A key needs a restart only where applying it without one is not possible.** Every row of the
registry names exactly one proof of what applying a change to it does: a `Reload` row names a case
in which a running server takes the change and a real request sees it, and a `Boot` row names the
test in which the reload keeps the running value and reports the key. A directive added with
neither fails the census, which is what stops a subsystem from taking a value once at boot while
the reload report lists it as applied.

**A server's `Boot` keys are four: `[server] listen`, `[server] socket_mode`, `[server] workers` and
`[server] watchdog_margin`.** A port below 1024 needs a privilege the process dropped after it bound,
so `listen` cannot move in general. `socket_mode` is applied when a Unix listener is bound, so it
moves only with `listen`. `workers` sizes the runtime state each core holds. `watchdog_margin` is read
once, by the one watchdog the process builds when it starts. The registry keeps a row per key where a block's keys are
two apply classes: `[server]` is a `Reload` block row with `Boot` rows for its restart keys.

**`nvs debug`'s listener adds five more: `[debug] listen`, `url`, `tls_cert_file`, `tls_key_file`
and `token_file`.** `nvs debug` binds the viewer's address, reads the address a browser opens and
loads its certificate, key and token once, when it starts, and a server's reload never reaches that process. A change to any of them takes the
next start of `nvs debug`.

**Two more are `nvs debug`'s too: `[debug.remote] listen` and `[[debug.server]]`.** The service binds
the remote address once, when it starts, and a developer's service reads the server list once, when
it starts. The rest of `[debug.remote]` reloads: the service checks the configuration files itself,
and a removed key ends the connections open with it
(`rule:testing/a-server-is-reached-by-listed-keys-only`).

Everything else reloads, including the `[[extension]]` array and its pins, `opcache.validate` and its
rate cap, the per-app blocks, `[[schedule]]`, `[deferred] max_concurrent`, the whole of `[queue]`,
both observability blocks, and every `[imap.<name>]` and `[file_transfer.<name>]` block, which
`open` reads from the request's own snapshot. A `known_hosts_file` is read again by the reload that
publishes the block. A key that names a resource applies by building the new resource from
the published snapshot: work that began before the publish finishes on the old one, which is closed
after the last of it ends. A `[[schedule]]` firing already in flight runs to completion; the new set
arms from the next tick. A queue worker a new `workers` or `connection` stops writes back the job it
holds first, and the workers it starts claim on the new connection, whose storage the reload checks
before it publishes, as the boot does. A new `opcache.file_cache_dir` takes the next compile, and a
directory the ownership check refuses keeps the running one and is named in the log. A reload builds the outbound TLS client `[tls.client]` names, reading
its anchor files again, and installs it only when its anchors, version floor or key log differ from
the running client's. It reads every `tls_ca_file` in use again too, and `nvs reload` does both where no
key changed, because a file may have other certificates under the same name. The next connection is
judged by the new content. Every pool files a connection under one number for the process, which rises
with each such change (`nvs_runtime::pool::trust_generation`), so no pooled socket the old anchors
accepted serves a later call. A queue worker compares the same number before each claim and opens its
connection again where it changed. A job it has already claimed is written back on the old connection,
because the job would otherwise run twice. A block that
does not build keeps the running client and is named the same way. A `tls_ca_file` that does not parse
any more is not replaced by its old content: the next connection of its block throws an error that names
the file. A request dials the
`[cache.shared]` store its own snapshot names, and the schedule ticker opens its fleet lease again
when that block moves, so the next `fleet` fire takes its key in the new store. A changed `Boot` key
**does not take effect**: the published snapshot carries the running value forward, and the reload
names the key (`rule:config/a-reload-names-what-it-could-not-apply`).

State a subsystem derives from the configuration is derived again from each published snapshot,
once per publish and never per request: the security headers and CORS policy, the admission
ceiling, the unit cache's `[opcache]`, the schedule roster, each queue job's configuration, the
metrics and trace exporters, and the mount rows' origins. A rebuilt scrape socket is bound before the
old one closes, and an exporter change that cannot be followed is logged while the running exporter
keeps serving. A resource that cannot be built is logged by name with the reason, its key keeps its
running value and is reported as not applied, and the rest of the snapshot is published, so one
unreachable store does not hold back an unrelated change that may be a security fix.

- **Memory:** each replaced resource, such as a store, a connection pool or an exporter, lives until
  the last request or job using it ends. Bounded by what is in flight, never by the number of
  reloads. A change of the trusted certificates starts each connection pool again, with its own `max`,
  while the old connections wait unused for the end of their `lifetime`.

**Declined:**
- **Refusing the whole reload when one resource cannot be built.** An unreachable session database
  would then hold back a tightened header policy written in the same save.
