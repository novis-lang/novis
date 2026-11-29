---
looper: 1
title: "the debug viewer reaches the project's servers, and a developer arms a capture on one for a moment"
summary: "Reached when a developer's local viewer connects to every server the project lists under [[debug.server]] and to its own entries, each over TLS 1.3 with mutual authentication: the developer presents a key the server's [debug.remote] keys lists, and the viewer checks the server against the fingerprint the project pins or against the certificate of its domain; a connection without a listed key ends in the handshake, before any HTTP is read; a server is reached on its own debug port, and through the proxy on its port 443 by the ALPN protocol nvs-debug/1; a production nvs serve with [debug.remote] starts its own debug service; a developer arms a capture from the viewer for a route pattern, a session, a header match, a share of requests or everything, up to the ceiling [debug.remote] allow names and for at most its max_window, and it ends on its own; Core\\Debug::recordIfArmed records a request only while a developer armed its point; a capture on a production server keeps bodies and dumped values with every credential replaced; every connection, arm and end is logged with the key's name and the viewer shows who captures; servers of one group are armed together and their lists merge; nvs debug key and nvs debug fingerprint print the two halves a team commits; and the rules, the feature proofs, the attacks and the website say so."
context: [crates/nvs-cli/src/debug.rs, crates/nvs-cli/src/debug/listen.rs, crates/nvs-cli/src/debug/secure.rs, crates/nvs-cli/src/reload_endpoint.rs, docs/rules/testing/writing-a-debug-record-to-disk-is-its-own-gate.md]
stages:
  - id: 1
    title: the rules say how a viewer reaches a server, who may connect, and what an armed capture records
    status: done
    context: [docs/rules/testing/writing-a-debug-record-to-disk-is-its-own-gate.md, docs/rules/testing/the-viewer-shows-the-stream-and-hands-off-every-artifact.md, docs/rules/testing/nvs-debug-is-the-service-and-a-development-server-starts-it.md]
  - id: 2
    title: "nvs.toml reads [debug.remote] and [[debug.server]], and nvs debug key and nvs debug fingerprint print the two halves a team commits"
    status: done
    context: [crates/nvs-config/src/default.toml, crates/nvs-config/src/tree.rs, crates/nvs-config/src/data.rs, crates/nvs-cli/src/debug/secure.rs]
  - id: 3
    title: a server's debug service accepts only listed keys over mutual TLS, logs each connection, and a production nvs serve starts it
    status: done
    context: [crates/nvs-cli/src/debug/listen.rs, crates/nvs-cli/src/debug/secure.rs, crates/nvs-cli/src/debug.rs, crates/nvs-cli/src/serve.rs]
  - id: 4
    title: a capture is armed through the server's endpoint, records only what it matches, and ends on its own
    status: done
    context: [crates/nvs-cli/src/reload_endpoint.rs, crates/nvs-server/src/spooled.rs, crates/nvs-runtime/src/spool.rs, crates/nvs-stdlib/src/debug.rs]
  - id: 5
    title: "the server's service arms, lists and ends captures for a remote developer, and the demo shows one"
    status: done
    context: [crates/nvs-cli/src/debug/listen.rs, crates/nvs-cli/src/reload_cmd.rs, crates/nvs-cli/examples/debug_demo.rs]
  - id: 6
    title: "the local service is a client to each listed server, pins its fingerprint, and merges a group's lists"
    status: done
    context: [crates/nvs-cli/src/debug/api.rs, crates/nvs-cli/src/debug/listen.rs, crates/nvs-cli/src/debug/settings.rs]
  - id: 7
    title: the viewer switches between servers, arms a capture, and shows who captures
    status: done
    context: [viewer/src/api.ts, viewer/src/views/settings.tsx, viewer/src/views/health.tsx]
  - id: 8
    title: a server is reached through the proxy on its port 443 by ALPN
    status: done
    context: [crates/nvs-config/src/debug_remote.rs, crates/nvs-cli/src/debug/remote.rs, crates/nvs-cli/src/debug/secure.rs]
  - id: 9
    title: the feature proofs and the attacks of every feature the goal reached
    status: done
    context: [docs/agent/testing.md, docs/agent/prose.md]
  - id: 10
    title: the help, the reference and the website say how a developer debugs a server
    status: done
    context: [docs/agent/prose.md, website/src/data/changes.json, website/src/content/docs/tools/debug-viewer/index.mdx]
  - id: 11
    title: "the goal is verified once, and every failure is fixed"
    status: open
    gate: true
checks:
  - id: debug-keys
    stage: 2
    name: "[debug.remote] and [[debug.server]] parse and refuse a malformed key or fingerprint, and nvs debug key prints the same public key on every run"
    run: [cargo, test, debug_remote_config]
    timeout: 1800
  - id: listed-keys-only
    stage: 3
    name: "a client with a listed key reads the API, a client with another key or none ends in the handshake with no HTTP read, and each connection writes a log record with the key's name"
    run: [cargo, test, remote_debug_listed_keys_only]
    timeout: 1800
  - id: capture-window
    stage: 4
    name: "an armed capture records the requests it matches and no other, never past the ceiling, stops at its window, and Core\\Debug::recordIfArmed records only while its point is armed"
    run: [cargo, test, capture_window]
    timeout: 1800
  - id: remote-client
    stage: 6
    name: "the local service reads a listed server through its pinned fingerprint, refuses a server whose fingerprint changed, and merges a group's lists in time order"
    run: [cargo, test, remote_debug_client]
    timeout: 1800
  - id: alpn-route
    stage: 8
    name: "a connection that offers nvs-debug/1 through a proxy on a shared port reaches the debug service only with a listed key, every other connection goes on as before, and listen = \"app\" is refused with that route"
    run: [cargo, test, debug_alpn_route]
    timeout: 1800
  - id: proofs
    stage: 9
    name: "every feature the goal's work reaches has its feature proofs"
    run: [bun, nv, proofs, --gate, --goal, viewer-reaches-servers]
    timeout: 600
  - id: close
    stage: 11
    name: "the goal-end check is green: ci --check's checks of the tree's files, the owners and the goal's proofs"
    run: [bun, nv, close, --goal, viewer-reaches-servers]
    timeout: 900
---

# the debug viewer reaches the project's servers, and a developer arms a capture on one for a moment

## Why

The user's two cases. **A developer's machine** turns on "record everything" (`[debug] store`), and
the viewer shows it, as it does today. **A server** does not record by default. A developer wants to
record one thing for a moment: one route, one user, or everything for a few minutes, from a button in
the viewer or from a call at the top of a route.

The user's design: the developer's local viewer connects to the debug port of any of the project's
servers, and switches between them. A server gives the API, and only a developer's machine runs the
viewer. The port is either inside a company network behind its firewall, or public, for somebody on a
hosting service. Either way the connection is encrypted and nobody without access gets in, even when
the port is reachable. The user added that the servers are known in advance, so the project lists
them and a developer picks one.

**Where it starts.**

- `nvs debug` is its own process and never mounted on the application's listener
  (`crates/nvs-cli/src/debug.rs:1`, `rule:testing/the-viewer-shows-the-stream-and-hands-off-every-artifact`).
  Off loopback it already serves TLS with a self-signed `rcgen` certificate and one shared token
  (`crates/nvs-cli/src/debug/secure.rs:1`). The token is a bearer secret in a URL: no identity per
  person, no revocation per person, and the HTTP parser is reached before the token is checked.
- A development `nvs serve` starts `nvs debug --parent` (`crates/nvs-cli/src/debug.rs:291`). A
  production one starts nothing.
- `[debug] store` is off by default and subtract-only: no code and no directive turns it on
  (`rule:testing/writing-a-debug-record-to-disk-is-its-own-gate`). A production record keeps no
  headers and no body (`docs/examples/config/debug-store/about.md:12`), and
  `viewer-sees-everything` stage 14 adds that it keeps no dumped value.
- A running server already has a local endpoint in the data folder's `run/` that only its own
  account or an administrator reaches, one line each way (`crates/nvs-cli/src/reload_endpoint.rs:1`).
- `rustls` 0.23.46 is in the graph (`Cargo.toml:344`), with client authentication, and `rcgen` makes
  certificates already.

## Standing decisions

**The user's calls.**
- The viewer runs on the developer's machine, and a server only gives the API.
- A developer connects to many servers and switches between them in the viewer.
- Every debug connection is encrypted and authenticated, on a closed network and on a public port.
- A developer can turn on "record everything" on a server from the viewer, once the connection is
  safe.
- Recording on a server is for a moment, or from a call at the top of a route.
- The project lists its servers in advance, and a developer picks one from that list.
- **An armed capture on a production server may keep bodies and dumped values**, up to what
  `[debug.remote] allow` names, with every credential replaced. Outside a capture, a production
  record keeps what `viewer-sees-everything` stage 14 says: no headers, no body, no dumped value.

**Each server keeps its own records, and the local service is a client (my call).** The server's
`nvs debug` holds its index, as every service does. The developer's local `nvs debug` connects to
the remote API and serves the results to the browser under the same API shapes. Production data
stays on the server, under its `index_age` and `index_max`, and never fills a laptop. The private key
never reaches the browser, and the page's policy of no other origin stays. Every view works on a
remote server with no change but a server selector.

**Mutual TLS with a key per developer (my call).** TLS 1.3 only.
- **A developer's key** is one Ed25519 key pair, made once by `nvs debug key` in the developer's own
  Novis folder, outside every project, private to their account. An `Explore` subagent finds whether
  `nvs` already keeps a folder per user. Where none exists, it is the platform's configuration folder:
  `%APPDATA%\nvs`, `~/Library/Application Support/nvs`, `$XDG_CONFIG_HOME/nvs`. `nvs debug key`
  prints the public half as `ed25519:<base64>`.
- **The client presents a self-signed certificate** `rcgen` makes around that key. A custom
  `rustls` client verifier accepts it when its public key equals one in `[debug.remote] keys`, and
  ignores every other field of the certificate. Raw public keys (RFC 7250, which 0.23.46 supports) are
  declined: they negotiate the server's certificate type in the same exchange, and a server with a
  real certificate for its domain must keep presenting it.
- **A client with no listed key ends in the handshake.** No HTTP byte is read before the key is
  checked, so on a public port the code an attacker reaches is the TLS handshake alone.
- **The server is checked** against the `fingerprint` its `[[debug.server]]` entry pins, the SHA-256
  of its certificate's public key. An entry without one is checked by the web's certificate
  authorities against its host name. A mismatch never connects, and its error names the entry's line
  to change. There is no "trust it the first time". Even a forged server certificate gains an
  attacker nothing but showing fake data: the client's TLS 1.3 signature covers that one handshake,
  so it cannot be relayed to the real server.
- **No token and no cookie on a remote connection.** The key is the identity, and a request carries
  its key's name to the audit log.

**The keys and the servers are in the project's `nvs.toml` (my call).** Everything in them is
public, so a team commits them, and git history is the record of who could reach which server.
- `[debug.remote]` is read by a server: `listen` (an address, with no default; see below), `keys` (a list of `{ name, key }`), `allow` (a subset of `requests`, `headers`, `bodies`,
  `dumps`, `queries`; default `["requests", "queries"]`) and `max_window` (default `"15m"`). The block
  is `Reloadable`: a removed key ends its open connections at the reload.
- `[[debug.server]]` is read only by the local service: `name`, `address`, `group` (optional) and
  `fingerprint` (optional). A server ignores it, so one file serves both.
- A developer's own entries are kept in the viewer's settings file (`crates/nvs-cli/src/debug/settings.rs`),
  marked as their own. The project's entries are shown as *from the project* and cannot be changed in
  the viewer.
- `nvs debug fingerprint`, run on the server, prints the `fingerprint = "sha256:..."` line, and the
  server writes the same line to its log at start, for a host where nobody has a shell.

**The remote listener has no default port, and nothing on it names Novis (the user's question, my
call).** A `[debug.remote]` block without `listen` stops the start, and the error names both
choices: a port the operator picks, or `"app"`. The operator writes that port in the firewall and in
`[[debug.server]]` anyway, so a default saves nothing, and it would give every scan of the internet
one port to try for every Novis server. A port alone is not the protection: a scan of all 65535
ports of one host takes minutes. The protection is that nothing past the TLS handshake answers
without a listed key. So a failed handshake ends with the same generic alert whatever the cause, and
the server's certificate carries only its host names. `rcgen::generate_simple_self_signed` writes
the subject `rcgen self signed cert` (`crates/nvs-cli/src/debug/secure.rs:128`), which a scanner can
search for, so the remote certificate and the off-loopback local one set an empty subject. The local
viewer keeps `127.0.0.1:8137`: loopback is not reachable from the network, and its links and the
editor need a fixed port.

**A production `nvs serve` with `[debug.remote]` starts its own service (my call).** It starts
`nvs debug --parent` as a development server does, so a host that runs one process gets the remote
API with no second service to install. A server without `[debug.remote]` starts nothing, as today.

**A capture is armed through the server's own endpoint (my call).** The server's `nvs debug` sends
`capture 1 <json>\n` on the endpoint in `run/` (`crates/nvs-cli/src/reload_endpoint.rs:15`), which
only the server's account reaches. A capture has an id, the key name that armed it, a scope, what it
records, an end time and an optional request count.
- **Scopes:** `everything`, a route pattern, a session id, a header name and value, a share of
  requests in percent, and a named point (below). The user's id was dropped (stage 4, below).
- **The ceiling:** what it records is a subset of `allow`, and its window is at most `max_window`.
  A request beyond either is refused with the key that limits it.
- **It ends on its own** at its end time, at its count, at a reload that removes its key, and at a
  disarm. A server restart ends every capture. Nothing is persisted.
- **On the request path,** a server with no capture armed reads one atomic generation number per
  request and goes on. A request a capture matches records as a development request does, with the
  capture's subset, and its record names the capture's id.
- **Credentials are replaced in every capture**, as `viewer-sees-everything` stage 14 replaces them
  in development: the four credential headers and the credential fields of a form or JSON body.

**`Core\Debug::recordIfArmed(string $point): bool` (my call, for the user's "a call at the top of a
route").** It does nothing until a developer arms a capture with the scope `point` and that name, and
returns whether this request is now recorded. Code names where to record, and only the viewer or the
operator decides when. That keeps `rule:testing/writing-a-debug-record-to-disk-is-its-own-gate`'s
reason intact: no request, and no code an attacker reaches, turns recording on. It was designed as
`captureIfArmed`, and `bun nv names --check` refused that: a member that returns `bool` starts with
a predicate or an effect verb, and `record` is one. The point is a `Qual::Sink` parameter, so a
tainted name does not compile and a request cannot pick the point it reaches. **The developer types the point's name in the viewer (stage 11).** The design listed
the points the index has seen, but a point writes nothing until it is armed, so the index sees
only points already armed once. A list would need a scan of the program's source, a new mechanism
for a convenience, so simplicity wins and the rule says the name is typed.

**A group is armed together and its lists merge (my call).** Servers that share a `group` sit behind
one load balancer, so a request may reach any of them. Arming a group arms each server, and a list
reads each server's page and merges them by time. A server that does not answer is shown as missing,
and the rest are still shown.

**Every connection, arm and end is logged (my call).** Each is a `Log` record with source `remote`
and the key's name, on the server, so it is in the server's index with its window. The viewer shows
a banner on every connected viewer while any capture on that server is armed, with who armed it and
when it ends.

**ALPN at the proxy on 443, not on the application's port (my call, stage 8, replacing the design
this goal started with).** The design was `listen = "app"`: the application's TLS accept would
read the ClientHello and give one that offers `nvs-debug/1` the debug `ServerConfig`. Stage 8 found
that the application server has no TLS accept. `rule:http-server/two-deployments-and-nothing-a-proxy-owns`
keeps TLS, SNI and ALPN out of it, and every deployment runs behind a proxy that owns 443. So:
- The developer's client offers the ALPN protocol `nvs-debug/1`
  (`nvs_config::debug_remote::ALPN`). A proxy that reads the ClientHello without ending TLS
  (nginx `ssl_preread`, HAProxy `req.ssl_alpn`) sends it to `[debug.remote] listen`, and every
  other connection on as before. The handshake, the key, the pin and the one alert stay end to end.
- The remote listener sets no ALPN protocol and ignores the offer. Answering would give a scanner
  that offers `h2` a second alert, `no_application_protocol`.
- `listen = "app"` is refused as a value that is not an address, and the help names the route.
  `nvs debug fingerprint --cert <file>` stays: it prints the line of any certificate.
- Declined: a TLS listener in the application server (certificate loading and ALPN on the request
  path, against a shipped rule), and a Novis router on 443 (a hop on every request). The rule's
  Declined list says so.
- Costs nothing on the server. The client sends 12 more bytes per handshake.

**What it costs** (`rule:programs/memory-priority`).
- A server with no `[debug.remote]`: nothing.
- A server with it and no capture armed: one atomic load per request, the service process, and one
  thread per remote connection inside the existing bound of 64.
- An armed capture: what a development request records, for the requests it matches, inside the
  index's `index_max`, freed with the request on the request path.
- The local service: one TLS connection per open server, and one page of rows per server of a group
  while a list merges.

**Declined, for the rules' Declined lists:**
- **A relay service between a server and a developer.** It is new infrastructure, and it would be a
  party that sees the traffic.
- **A server pushing its records to a developer's machine.** Production data would spread onto laptops.
- **The shared token and cookie for a remote server.** No identity per person, and the HTTP parser is
  reached before the check.
- **Raw public keys**, above.
- **Code that turns recording on.** `Core\Debug::recordIfArmed` only answers an armed point.
- **The viewer writing new servers into `nvs.toml`.** It would change project files on its own. It
  shows the lines to copy.
- **A server list for a whole company, outside the project.** A developer's own entries cover it.
- **A capture that survives a restart.** A capture is for a moment, and a restart ends it.

**Which certificate the remote service presents (my call, stage 2).** `[debug] tls_cert_file` and
`tls_key_file` where both exist, as the off-loopback viewer reads them, and otherwise
`debug/remote.crt` and `remote.key` in the data folder, generated once with an empty subject and no
names and kept, so a pin outlives a restart (`secure::remote_files`). Stage 3 serves that pair, and
`nvs debug fingerprint` prints its line. With `listen = "app"` the application's certificate is
presented, so the command stops and names `--cert <file>`, which prints the line of any PEM file.

**What the configuration crate refuses beyond the stage's list (my call, stage 2).** One public key
under two names, because the audit log names a connection by its key; two `[[debug.server]]`
entries with one name; an `address` with no port; a `listen` with port 0; a `max_window` of 0 or
`false`. A `[debug.remote]` that sets no key is no block, because the shipped file writes the header
live. `debug.remote` is `Reload`, `debug.remote.listen` is `Boot`, and `debug.server` is `Boot`,
since only the developer's service reads it, once at start. `allow` and `max_window` defaults are
rows of the one defaults table, under `Scope::Written("debug.remote")`.

**What a remote connection reaches, and how the service learns of a reload (my call, stage 3).**
- Only `GET` and `HEAD` under `/api/`, without `/api/settings`, which is the developer's own file.
  An `Origin` is refused, because the client is a developer's `nvs debug` and never a browser.
  Stage 5 adds the capture routes, and `POST /api/replay` and `/api/index/discard` stay local:
  a replay or a discard on a production server is not a remote developer's to start.
- Every refusal of a presented certificate is one `rustls::Error::General`, so it ends with
  `handshake_failure`. A client with no certificate gets `certificate_required`, which TLS 1.3
  requires. The rule says so.
- The service is not reached by the server's reload, so it takes the configuration files' stamps
  every `crate::reload::CHECK` itself (`listen::reload_keys`) and swaps the keys in its `Gate`. That
  costs one thread and a `stat` per file every two seconds, only with `[debug.remote]`.
- A connection's end and a refused key are `remote` records too, as the rule's audit paragraph
  says. A refused key's record names the presented key, at most once a minute with a count.
- A production child is never given the replay target.

**Where the capture table lives, and what the endpoint says (my call, stage 4).**
- `nvs_config::capture`, because `nvs_config::Request` carries a request's `Grant` into every isolate
  it starts, and the server, the stdlib and `nvs-cli` all reach the crate. The table is process
  state beside `limits::resolved`, not configuration.
- Each scope is matched where the request knows what it names: `everything`, a header and a share at
  the door, a route once its pattern matched (`spooled::route_capture`, in the server's request
  loop once the handler matched), a session once the program opens it (`session::opened_under`,
  only for an id the store issued), and a point at `recordIfArmed`. A request keeps the first
  grant it gets. A grant that comes after the door records what follows it, so a session capture
  misses the queries run before the program read the session. The reference says so.
- **No scope for a signed-in user's id.** No `Core` class signs a user in, so the runtime never
  learns one, and a call that told it would be code naming whom to record, which the gate's
  reason keeps out. A session id or a point the program reaches only for that user records the
  same requests, so the scope bought nothing that simplicity does not pay for. The rule's
  Declined list says so.
- **The index keeps no capture id yet.** The `request` line names it, and the integration tests
  read the index by path. Stage 5 or 7 adds it to the index where the viewer needs it.
- A share is a turn counter per capture, `turn % 100 < percent`, so no random number is drawn.
- `LINE` is 4096 bytes, for a header value in a scope. A third line, `captures 1`, lists the armed
  captures and takes the ended ones, so the service logs each end once with its reason (`window`,
  `count`, `disarm`, `key_removed`). A server with no `[debug.remote]` refuses every arm.
- A successful reload, timed or by `nvs reload`, ends the captures of every key it removed
  (`Process::reported`).

**How the service's capture routes name a capture and a key (my call, stage 5).**
- `POST /api/captures` sends `capture 1` to every `nvs serve` of the data folder, because a
  folder may run more than one during a swap and each keeps its own table. A capture's id in
  the API is `<pid>-<n>`, the server's process id and its own id, so `DELETE /api/captures/<id>`
  reaches the one server that armed it. The reply lists each server's id or refusal, and is a
  `409` when none armed.
- The local viewer arms under the key name `local`. Its token is the account's that runs the
  service, and no key names a person there. A body that names a `key` is a `400`.
- Ends are logged by whichever reader takes them: a `GET /api/captures`, a disarm, or the one
  thread (`captures::Poll`) that lists every `crate::reload::CHECK` while any capture is armed.

**How the local service reaches a server (my call, stage 6).**
- `crates/nvs-cli/src/debug/remote.rs` is the client. A query's `server=<name>` or `group=<name>`
  picks where an `/api/` route goes, and the route keeps its path and shape. `GET /api/servers`
  and `/api/settings` stay local. `/api/events` is not sent: a remote view reads its list again
  with `since=`, so the local service holds no long connection to a server.
- One request is one connection with `Connection: close`, read to its end within
  `PROFILE_MAX` and 1 MiB. No pool: a developer reads a server at the speed of a click, and a pool
  would be state to bound and to end on a key change. The answer is parsed with `httparse`, which
  `hyper` already links.
- A group merges `GET /api/requests` (by `start_us`) and `GET /api/captures`, and `POST
  /api/captures` arms each server. No row is dropped, so each server's `older` stays its cursor,
  and `before.<name>=<id>` reaches that server as `before`. Every other route on a group is a
  `400`. Its servers are read at once, one thread each.
- A developer's own entry with a name the project lists is hidden by the project's, and
  `GET /api/servers` names it under `hidden`. The rule said "two rows", but a request names a server
  by its name alone, so two rows with one name could not both be reached. The rule now says so.
- The client never creates the developer's key. Without one, `GET /api/servers` gives `key: null`
  and a request to a server is a `502` that names `nvs debug key`.

**How the viewer shows a server (my call, stage 7).**
- **The query key is `remote=<name>`, not `server=`.** The stream's `server=all` and
  `server=<source>` already filter the server's own log lines, so stage 6's `server=` sent the
  Logs page to a server named `all`. `group=` was free and stays.
- The chosen server is a signal in `viewer/src/target.ts`, kept in `sessionStorage` per tab, and
  `api.ts`'s `get` and `send` add `remote=` to every path but `/api/servers` and
  `/api/settings`. A change raises the router's `version`, so the view loads again.
- A remote view polls `GET /api/requests?limit=1` every 2 s and passes its `watermark` on when it
  rose, in place of `/api/events`. The live pill shows the server's name.
- **A group is a page of its own (`/groups/<name>`), never the chosen target.** Only the request
  list and the captures merge on a group, so every other view would be a `400` there. The page
  shows the merged newest page, the missing servers and the armed captures, and arms with the
  narrowest ceiling of its servers. A click on a request chooses its server. It reads no older
  page: a server's own view pages its history.
- **`GET /api/captures` names the `ceiling`** (`allow`, `max_window_seconds`, or `null`), read by
  the `captures 1` line from the running `[debug.remote]`, so the dialog offers only what the
  server allows. The server still checks every arm.
- The banner polls `GET /api/captures` every 2 s while a tab is open, one endpoint connection per
  `nvs serve` of the folder. The `remote` log is the Logs page with `server=remote`, which the
  filter now offers.
- The fixtures `servers.json` and `captures.json` are written by
  `crates/nvs-cli/tests/remote_debug_client.rs`'s group case, not `debug_api.rs`, because a
  capture list needs running servers with `[debug.remote]`, and that case has them.

**Where the stage 9 attacks live (my call, stage 9).** A file under `tests/hostile/` is a Novis
program, and a program has no TLS client that presents a key. So the two attacks on the wire stay
Rust tests: a client with an unlisted key or none is `remote_debug_listed_keys_only`, and a server
whose fingerprint changed is `remote_debug_client`. Each hostile program attacks what a program
reaches: it tries to give itself a key, widen `allow` or `max_window`, move `listen`, replace a
server's `fingerprint` or `address`, or arm its own point. A point from the request is an
`expect-refusal` case, because it does not compile.

**Lanes.** Stage 1 goes first. Stage 2 is the configuration crate alone. Stages 3 to 6 each need
stage 2, and run in order because each changes `crates/nvs-cli/src/debug/` or what it sends to.
Stage 7 touches only `viewer/` and runs as a side goal once stage 6 is committed. Stage 8 needs
stage 3 and touches `nvs-host` and `nvs-server`, so it can run beside stages 4 to 7. Stage 4 was
split in two after two sessions: stage 4 is the request path, stage 5 the service's routes and the
demo. Stage 4 changes `spool.rs` and
`spooled.rs`, which `viewer-sees-everything` changes too, so this goal starts after that one is
reached: its gate is that `docs/goals/viewer-sees-everything.md` no longer exists.

**What stops it.** One attempt per item and two sessions per stage, counted in `### State`. A stage
that does not close in two sessions writes what holds it in the handoff, and the next session splits
it. **A change that reads any HTTP byte from a remote connection before its key is checked, records
outside a capture's ceiling, or lets a request or its code arm a capture stops and is redesigned
before it lands.** No item is added to a stage after it starts.

## Stages

### 1. the rules say how a viewer reaches a server, who may connect, and what an armed capture records

**Split:** none, one session.

- [x] `docs/rules/testing/a-server-is-reached-by-listed-keys-only.md:1`: a new rule with the
  decisions above on mutual TLS, the keys, the fingerprint, the audit log and the Declined list, and
  its row in the topic JSON (`bun nv rules --render`).
- [x] `docs/rules/testing/a-capture-is-armed-for-a-window.md:1`: a new rule with the capture, its
  scopes, its ceiling, its end, `Core\Debug::recordIfArmed`, what it costs and its Declined list.
- [x] `docs/rules/testing/the-project-lists-its-debug-servers.md:1`: a new rule for `[[debug.server]]`,
  the developer's own entries and the group.
- [x] `docs/rules/testing/writing-a-debug-record-to-disk-is-its-own-gate.md:1`: an armed capture is
  the one way a record is written where `store` is off, and code still never turns it on.
- [x] `docs/rules/testing/the-viewer-shows-the-stream-and-hands-off-every-artifact.md:1` and
  `docs/rules/testing/nvs-debug-is-the-service-and-a-development-server-starts-it.md:1`: the remote
  listener, and a production server with `[debug.remote]` starts the service.
- [x] `bun nv rules --render --check` is green.

### 2. nvs.toml reads [debug.remote] and [[debug.server]], and nvs debug key and nvs debug fingerprint print the two halves a team commits

- [x] `crates/nvs-config/src/default.toml:1` and `crates/nvs-config/src/tree.rs:1`: `[debug.remote]`
  with `listen`, `keys`, `allow` and `max_window`, `Reloadable`, and `[[debug.server]]` with `name`,
  `address`, `group` and `fingerprint`. A key that is not `ed25519:` and 32 bytes of base64, a
  fingerprint that is not `sha256:` and 32 bytes, an `allow` name outside the five and two keys with
  one name each stop the start where they are written. A `[debug.remote]` block without `listen`
  stops the start, and the error names a port of the operator's choice and `"app"`.
- [x] The developer's Novis folder: an `Explore` subagent first finds whether `nvs` keeps a folder
  per user, as `file.rs:NN` and one line each. `crates/nvs-config/src/data.rs` gets the path.
- [x] `nvs debug key` makes the key pair once, private to the account, and prints the public half.
  `nvs debug fingerprint` prints the server's line. Both in `crates/nvs-cli/src/debug/secure.rs`.
- [x] Rust tests, each named with `debug_remote_config`. The check `debug-keys` runs them.

### 3. a server's debug service accepts only listed keys over mutual TLS, logs each connection, and a production nvs serve starts it

- [x] `crates/nvs-cli/src/debug/secure.rs:1`: the remote `ServerConfig`, TLS 1.3 only, with a client
  verifier that compares the certificate's public key to `keys` in constant time and keeps the name.
  Every failed handshake ends with the same alert. The remote certificate and the off-loopback local
  one have an empty subject and only the host names (`secure.rs:128`).
- [x] `crates/nvs-cli/src/debug/listen.rs:1`: `[debug.remote] listen` binds beside `[debug] listen`.
  A request on it skips the token and the cookie and carries its key's name. A reload that removes a
  key ends its connections.
- [x] Each connection writes a `Log` record with source `remote` and the key's name.
- [x] `crates/nvs-cli/src/serve.rs:1`: a production server with `[debug.remote]` starts
  `nvs debug --parent` (`crates/nvs-cli/src/debug.rs:291`), and the server writes its fingerprint
  line to its log at start.
- [x] Rust tests, each named with `remote_debug_listed_keys_only`, over real sockets: a listed key
  reads `GET /api/requests`, another key and no key end in the handshake, and the log record exists.
  The check `listed-keys-only` runs them, and `bun nv linux-test` runs them in WSL once.

### 4. a capture is armed through the server's endpoint, records only what it matches, and ends on its own

**Split:** none, one session. It is what was open of the request path when the stage was split.

- [x] `crates/nvs-cli/src/reload_endpoint.rs:1`: the `capture 1 <json>` and `disarm 1 <id>` lines,
  read within `LINE`, and the reply with the capture's id or the key that limits it.
- [x] The server's capture table: one atomic generation number read per request, the matcher for each
  scope, the end time and count, and the request's record named with the capture's id.
  - [x] `crates/nvs-config/src/capture.rs`: the table, `GENERATION`, a matcher per scope, the end at
    the window, the count, a disarm and a removed key, with five `capture_window_*` unit tests.
  - [x] `nvs_config::Request` carries a `Grant`, and `debug_store` is on under one unless the tree
    writes `store = false` or the request turned it off.
  - [x] The door calls `capture::at_door`, the route match `at_route`, and the session
    `for_session`. The door's call is done (`spooled::door_capture`). The `user` scope is dropped
    (standing decision).
  - [x] `spool::Store` carries the grant's `Keeps` and id, and the `request` line names the id.
- [x] `crates/nvs-stdlib/src/debug.rs:1`: `Core\Debug::recordIfArmed(string $point): bool`, and its
  reference card.
- [x] A capture records bodies and dumped values only where `allow` names them, with every credential
  replaced.
- [x] Rust tests, each named with `capture_window`, over a real server armed through its endpoint.
  The check `capture-window` runs them.

### 5. the server's service arms, lists and ends captures for a remote developer, and the demo shows one

**Split:** none, one session. It was stage 4's second half.

- [x] `POST /api/captures`, `DELETE /api/captures/<id>` and `GET /api/captures` on the service, which
  send the endpoint's lines and log each arm and end with the key's name.
- [x] `Site::answer` carries a remote connection's key name, and `remote_admit` admits the capture
  routes on it.
- [x] `crates/nvs-cli/examples/debug_demo.rs`: a capture and its records, and the demo app calls
  `Core\Debug::recordIfArmed`.
- [x] Rust tests, each named with `capture_window`, through the service's routes.

### 6. the local service is a client to each listed server, pins its fingerprint, and merges a group's lists

- [x] `crates/nvs-cli/src/debug/api.rs:1`: `/api/servers` lists the project's entries and the
  developer's own. Every other route takes `?server=<name>` and is sent to that server over mutual
  TLS with the developer's key.
  - [x] `crates/nvs-cli/src/debug/remote.rs`: `Servers`, built from the snapshot at start, with
    `list` for `GET /api/servers`.
  - [x] `Site::route` sends an `/api/` route with `server=` or `group=` through `Servers::send`,
    after the local checks, and `forwarded` passes the answer's type and attachment name on.
  - [x] The client presents an `rcgen` certificate around the key `nvs debug key` made, and never
    creates one.
- [x] The fingerprint or the web's authorities check the server, and a mismatch is an error that
  names the entry's line.
  - [x] `Pinned` checks the SPKI SHA-256 and keeps what the server presented.
  - [x] `entry_line` finds the entry's `fingerprint` line, and the error names it and both values.
- [x] A group's list reads one page from each server and merges them by time, and a server that does
  not answer is named as missing.
  - [x] `GET /api/requests` and `GET /api/captures` merge, `POST /api/captures` arms each server.
  - [x] `before.<name>` and `since.<name>` reach one server as its own cursor.
- [x] `crates/nvs-cli/src/debug/settings.rs:1`: the developer's own entries.
- [x] Rust tests, each named with `remote_debug_client`, against a service started in the test. The
  check `remote-client` runs them.
  - [x] Four unit tests in `remote.rs` and two in `crates/nvs-cli/tests/remote_debug_client.rs`.

### 7. the viewer switches between servers, arms a capture, and shows who captures

**Split:** none, one session. Every string a user reads follows § *Text an end user reads* in
AGENTS.md.

- [x] `viewer/src/api.ts:1`: the server selector on every call.
  - [x] `target.ts` keeps the choice, and `get`, `send` and `profileDownload` add `remote=`.
  - [x] A remote view polls its watermark, and the pill follows the chosen server.
- [x] The rail lists *This machine*, the project's servers and groups, and the developer's own.
  - [x] `views/servers.tsx`'s `ServerRail`, and *Add a server* saves to `PUT /api/settings`.
  - [x] A group opens `/groups/<name>` (`views/captures.tsx`'s `GroupView`).
- [x] A capture dialog: scope, what to record within `allow`, the window within `max_window`, and a
  *Record everything* button that arms the whole ceiling for the whole window.
  - [x] `GET /api/captures` names the server's `ceiling`.
  - [x] `ArmDialog` on `/captures` and on a group's page.
- [x] The banner with who captures and when it ends, and a page with the server's `remote` log.
- [x] The errors for a key the server does not list and a fingerprint that changed, each naming the
  fix: the line to add to the server's `keys`, or the line to change in `[[debug.server]]`.
- [x] Browser tests under `viewer/test/` against fixtures `crates/nvs-cli/tests/debug_api.rs` writes.
  - [x] `remote_debug_client.rs` writes `servers.json` and `captures.json` (decision above).
  - [x] `viewer/test/servers.browser.test.ts`, four cases, and `api.test.ts` checks the fixtures.

### 8. a server is reached through the proxy on its port 443 by ALPN

The items as first written split the application's own TLS accept, which does not exist (the
standing decision *ALPN at the proxy on 443*). Each item below is the same promise, kept at the proxy.

- [x] `crates/nvs-cli/src/debug/remote.rs`'s `client_config` offers `nvs-debug/1`
  (`nvs_config::debug_remote::ALPN`), so a proxy on 443 routes by one comparison of the hello's ALPN
  list, and every other hello goes on as before.
  - [x] The constant in `nvs-config`, shared by the client and the help.
  - [x] The remote listener's `remote_config` ignores the offer, and its doc says why.
- [x] The proxy passes the TLS bytes through, so the handshake runs end to end, and no Novis process
  parses a byte of the application's traffic. `listen = "app"` is refused, and its help names the
  route (`debug_remote.rs`, `listen.rs`, `secure.rs`, `serve.rs`, `default.toml`, the rule).
  - [x] `"app"` removed from the parser, the listener, `nvs debug fingerprint` and the start's log line.
  - [x] The rule and the shipped file describe the proxy route, and the Declined list names `"app"`.
- [x] Rust tests, each named with `debug_alpn_route`: the refused `"app"`
  (`nvs-config`'s `debug_remote::tests`) and a proxy built in the test that routes by ALPN
  (`remote_debug_client.rs`). Both passed once. `bun nv linux-test` ran them in WSL once.

### 9. the feature proofs and the attacks of every feature the goal reached

**Split:** one writing subagent per feature `bun nv proofs --owed --goal viewer-reaches-servers`
names, side by side, and none of them builds. Each gets § *Text an end user reads* in AGENTS.md and
the feature's current proofs. The session builds and runs `bun nv proofs --comments` over every new or
changed `.nvs` once they all end.

- [x] `docs/examples/config/debug-remote/about.md:1` and `docs/examples/config/debug-server/about.md:1`,
  in the shape of `docs/examples/config/debug-store/`.
  - [x] `debug-remote`, `debug-remote-listen` and `debug-server`: `about.md`, one example with its `.out`.
  - [x] `debug-remote-listen`'s conformance case with its `covers:` marker.
- [x] `Core\Debug::recordIfArmed`: its `about.md`, examples, tests and bench.
  - [x] `about.md`, three examples with their `.out`, and the bench.
  - [x] `docs/reference/core/Debug.md` names it in the introduction.
- [x] Attacks under `tests/hostile/`: a client with an unlisted key, a request that tries to arm a
  capture for itself, a capture that asks past the ceiling, and a server whose fingerprint changed.
  - [x] A program that gives itself a key or a wider `allow` and `max_window` (`config/debug-remote`).
  - [x] A program that moves the listener (`config/debug-remote-listen`).
  - [x] A program that replaces a server's fingerprint or address (`config/debug-server`).
  - [x] A request that arms its own point, and one whose point comes from the request and does
    not compile (`core/Debug/recordIfArmed`).
- [x] `bun nv proofs --owed --goal viewer-reaches-servers` names nothing, and the check `proofs` is
  green. Each feature it names is paid here, new or changed, listed above or not.
  - [x] Each new or changed `.nvs` passes `bun nv proofs --comments`, and `proofs --run` over the goal is green.
  - [x] The stale perf of `Core\Debug` and `Core\Session` is measured again with `--record-perf`.
  - [x] The help of `debug.remote.listen`, `recordIfArmed` and `FileTransfer\Entry::modifiedAt` is reviewed and stamped.

### 10. the help, the reference and the website say how a developer debugs a server

- [x] `website/src/content/docs/tools/debug-viewer/index.mdx:1` gets a section on servers. It says
  the two halves a team commits, the two ways to reach a server, and a capture and what it keeps.
  It names the SSH tunnel where a load balancer ends TLS. Reread and stamped (`bun nv site --stamp`).
- [x] The help of `nvs debug key` and `nvs debug fingerprint`.
- [x] `docs/reference/tools/20-config.md`: `[debug.remote]` and `[[debug.server]]` link to their pages.
- [x] `website/src/data/changes.json`: `new` entries for `[debug.remote]`, `[[debug.server]]`,
  `nvs debug key`, `nvs debug fingerprint` and `Core\Debug::recordIfArmed`, and a `changed` entry
  for `nvs debug`.
- [x] `bun nv site --check stale` and `changes` are green.

### 11. the goal is verified once, and every failure is fixed

- [x] The newcomer review, [prose.md](../agent/prose.md) § *A newcomer reads it*, over every page,
  `about.md` and help text this goal changed, and `bun nv site --check review` is green.
- [x] `bun nv viewer --demo --no-open` shows a capture and its records.
- [x] Run the check the pack names for this stage. At a full gate it is `looper verify`. At a
  close it is a build and the tests this goal wrote, by name.
- [x] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test. Then run it once more, and it is green.

## Handoff

### State

Stage 11's two failures from verify 3 are fixed: `registry_build` (`814d1bacc7`) and
`serve_reload` (`df1ec8c78b`). **Verify 4 (`looper verify`) is green** (718 s), so item 3 is
ticked. The goal-end checks after it were red, and some are fixed:
- Fixed: `curve25519-dalek` 5.1.0 for the new RUSTSEC-2026-0620 (`4f54f5add6`), a broken rustdoc
  link in `debug/listen.rs` (`2e548647e8`), and on `/tools/debug-viewer/` the two TOML examples
  with `...` keys that did not parse, the `ssh` fence's `skip=`, four paragraphs over six
  sentences, its questions rewritten for servers and stamped, and `render --website` run
  (`b2eac6196e`).
- Running when this session ended: `bun nv proofs --record-perf --group 'Core\Arr'`, log
  `.agent-tmp/perf.log`. All 57 owed proofs were `Core\Arr` perf records, stale since
  `65489fe38d` changed `arr.rs`. `bun nv benches` is refused by the guard, and this narrower
  command was allowed. Its ledger change is not committed.
- **`serve_reload` is fixed (`df1ec8c78b`).** The code generator's pool lowered each thread to
  `BELOW_NORMAL` on Windows (`crates/nvs-codegen/src/pool.rs`). Windows runs a higher priority
  first, always, so with every core busy those threads ran only at the starvation boost after
  about 4 s, and so did the scope's join. That was the 3.0 to 4.1 s compile. Windows now keeps
  the caller's priority. Linux (nice +10) and macOS (utility QoS) share by weight and keep the
  lowering. Under 48 busy processes on 16 cores, an edit now takes about 0.95 s, at most 1.8 s,
  and the case passes in 60 s. Idle: 140 ms per edit, 8.5 s for the case. The rest under load is
  CPU share. A tried change, the waiting caller running queued jobs itself, did not move it and
  was reverted. `BOUND` is unchanged.

### Next

- Read `.agent-tmp/perf.log`. Where it ended green, commit the perf ledger's change. Otherwise
  run it again.
- Reread and stamp the texts the re-render made stale (`bun nv site --check stale`): the
  `about.md` and help of `directive:debug.remote`, `directive:debug.keep_temporary`,
  `Core\Debug::dump`, `tools:cli/the-debug-viewer` and `tools:server/what-reaches-a-running-server`,
  and the page `tools/debug-viewer/index.mdx`. Then `bun nv site --review --stamp
  website/src/content/docs/tools/debug-viewer/index.mdx` after a newcomer review.
- `site questions`: rewrite and stamp `/reference/core/debug/`,
  `/reference/core/filetransfer-entry/modifiedat/`, `/reference/config/debug/` and
  `/reference/config/the-blocks-the-binary-accepts/`. Write the owed questions of
  `/reference/core/debug/recordifarmed/` (`bun nv site --questions --owed core`). On Git Bash, a
  URL argument needs `MSYS_NO_PATHCONV=1`.
- `site changes`: a `changed` entry in `website/src/data/changes.json` for
  `tools:server/what-reaches-a-running-server`, whose tests moved.
- Then `bun nv ci --check` and `bun nv close --goal viewer-reaches-servers`, each red fixed,
  and write `DONE`.
- **The nightly 46256794684 is covered.** Its proofs, file_scan, clippy and Miri causes were fixed
  in `8dbdeba373` and `42d1f4ca75`, 111 commits after the run's `2d3b8043d1`.

Tests that may go red: a CI macOS run of `a_served_compare_case_allocates_its_recorded_count` if
macOS also lost three allocations differently. On Windows CI, `serve_reload` now takes about 1 s
per edit under load, well inside `BOUND`.

### Earlier state

- **`registry_build` is fixed (`814d1bacc7`).** The five cases each booted a cold copy of
  `apps/registry` at once and went past `BOOT` under load. A static `BOOTING` lock now holds from
  the spawn to `listening on`, so the first boot fills the binary's cache.
- **FTPS is fixed (`e994137ff8`).** `fb0fa4f056` gave each TLS connection its own resolver, and
  `rustls` resumes only under the resolver that stored a session, so no outbound connection
  resumed. One shared `Recording` and `diagnosis::Watching` fix it, pinned by
  `a_second_connection_under_one_configuration_resumes_the_first_session`.
- **The nightly 46256794684 is covered:** `8dbdeba373` and `42d1f4ca75` fixed four of its five
  causes. `65489fe38d` changed the path of the fifth, `Arr/sort/03`'s CPU time on Linux.
- The `json-api` allocation count is 160, and 161 on macOS, the old difference and not measured.

### Backlog

- A server list shared across a company's projects, if a team asks for one.
