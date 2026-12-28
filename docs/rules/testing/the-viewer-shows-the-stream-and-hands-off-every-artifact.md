The viewer renders the correlated request stream and the log, and every artifact that an existing
tool already renders is handed to that tool rather than drawn.

It is held to the standard of a tool every developer keeps open all day: it is the window a Novis
developer watches their program through, so it is fast at any size of index, works from the keyboard
alone, and never shows a value in a way that runs it. A view that is slow, a list that jumps while it
is read, or a link that stops working after a restart is a bug in this rule's sense, not a polish item.

A profile is handed to speedscope in the format `rule:observability/speedscope-timeline-export`
already commits to, and a coverage report to whatever reads Clover or lcov. A coverage **heatmap**
over source is drawn, because that is a per-line background over text rather than a viewer. This is
`rule:ide/the-extension-builds-no-ui-the-editor-already-has`'s test applied rather than set aside:
where a renderer exists, feed it. The live, correlated request stream is the one thing here that has
no incumbent in any ecosystem, which is the whole of the exception. The boundary is written as a rule
because the failure mode of an in-house dashboard is that it slowly grows a second copy of every tool
the project deliberately did not build.

**The request is the primary object.** The main view lists requests — method, route, status,
duration, query count, dump count and whether it threw — and one opens to its own timeline: the
calls, queries, spawns, garbage-collection pauses, dumps and log lines of that request on one time
axis. The flat filterable stream and the application's log are the second and third views, not the
front page. A request is keyed by its trace id and the span id the server drew for it
(`rule:observability/a-trace-id-exists-for-every-request`), because an inbound `traceparent` can give
two requests one trace id. The response carries both in its `traceresponse` header unless
`[trace] response_header = false`, so pasting that header's value, or a bare trace id, into the
viewer's search opens the request it names.

**Two filters name what only the server knows.** The request list's *Refused* chip lists the
refused requests, all of them or one cause, on the `refused=` link parameter
(`rule:testing/a-refused-request-names-its-cause`), and a refused row shows its cause after its
path. The Logs page's *Server* select lists the lines the server wrote about itself, all of them or
one source, on the `server=` link parameter (`rule:testing/the-debug-stream-reaches-the-service-through-the-disk`).

**The baseline every view has.** The live view follows new records and pauses at a keystroke or
when the developer scrolls away from the newest row, and a paused view counts what arrived without
moving what is on screen. Every view and every request has a link that survives a restart of the
service and a reload of the tab: `/requests/<trace id>/<span id>`, and a filter is part of its view's
link. Every action is reachable from the keyboard, `?` lists the keys, and lists and value trees
follow the WAI-ARIA listbox and tree patterns. A dark and a light theme follow the browser's
`prefers-color-scheme` and can be fixed in the viewer's settings, both at WCAG AA contrast. A long list
keeps only the rows on screen in the DOM, so the browser's cost does not grow with the index.

**Every view sits in one frame.** A left rail lists the views, Requests, Runs, Routes, Queries,
Outbound, Code, Errors, Logs, Debug, Mail, Schedule and Stream, with Settings at its foot, and shows on Errors the count of
groups seen since the tab opened and on Debug the count of debug records recorded since then. Below 900 pixels the rail shows its icons alone. A top bar holds the logo, the search box, the
live state and the theme button. The live state is one pill: *Live* with the replay target's port
when a server started the service, *Recording stopped* when the service runs alone, and the warning
colour with a count when records were lost (`rule:testing/a-bad-line-degrades-and-a-bad-file-is-quarantined`).

**One key map.** `viewer/src/keys.ts` is the map every view registers its keys with, so no key is
bound twice, and the `?` dialog prints it. `Ctrl+K` (`Cmd+K` on macOS) opens the command palette:
the views, the saved filters, the actions of the page and the search. `/` focuses the search box, and
`t` is *Make a test*. The theme has no key of its own: it is the top bar's button, a palette action
and a setting.

Seven features complete it, each with its own rule: full-text search with saved filters
(`rule:testing/the-viewer-searches-every-record-and-saves-a-filter`), exceptions grouped by class and
site (`rule:testing/an-exception-is-one-row-per-class-and-site`), comparing two requests and replaying
one (`rule:testing/two-requests-compare-and-a-replay-asks-first`), every `file:line` opening in the
editor (`rule:testing/a-site-in-the-viewer-opens-in-the-editor`), a request's page of tabs
(`rule:testing/a-request-page-shows-what-was-recorded-and-runs-none-of-it`), the answers per route and
per statement (`rule:testing/the-viewer-answers-per-route-and-per-statement`), and the frame the
editor opens it in (`rule:testing/the-viewer-is-framed-only-by-the-editor-under-a-token-path`). How
it looks is `rule:testing/the-viewer-wears-the-websites-palette`.

**A fault is listed beside the exceptions.** The Errors page has two tabs, *Exceptions* and
*Faults*, and the tab is part of its link (`/exceptions?tab=faults&cause=<cause>`). *Faults* reads
`GET /api/faults`: each `fault` event, newest first, with its cause, its message, its time and a
link to the request or run it happened in. A cause filter keeps one of `panic`, `memory_limit`,
`cpu_time`, `timeout`, `output_limit` and `tls`. The page reads the partial `events_fault` index, so
it reads no other event.

**Copies and coverage have a view across requests.** The Code page has two tabs, *Coverage* and
*Copies*, and the tab is part of its link (`/code?tab=copies`). *Coverage* draws the heatmap a
request's page draws, over each file's line counts summed by `GET /api/coverage/summary` from the
newest 200 coverage records, at most 500 files. Each file names the newest record that has it, and
the page reads the file's text with `GET /api/source?coverage=<id>`, so the summed view reads no
path the request's view could not. *Copies* lists `GET /api/copies`: each copy site and reason of
the newest 20,000 copy rows, at most 200, the most copies first, with its copies, its entries or
bytes, its requests and its reason's help. Each answer says when it read only the newest rows.

**A dump is found without knowing its request.** A `dump` record in the stream carries its value
tree and its `elided` flag, so a dump's row shows its value on one line after its site and its detail
shows the whole tree, or says that the value was too large to keep. The Debug page, `/debug`, lists
every record a `Core\Debug` call leaves, across every request and run: a dump, a profile and a trace.
Its Newest tab is every such record newest first, live, filtered by kind, call site, route and words
in a dumped value. Each row names its call site and its request or its run, a profile and a trace
show their file, and a profile opens the way the request page opens one. A profile or a trace an
older build wrote has no call site, and shows in Newest alone. Its By site tab is one row per kind
and call site with its count, its first and last time and a dump site's newest value, and a row opens
Newest at that site and kind. By site groups dumps, profiles and traces by the call that made them:
`dump`, `startProfile` or `startTrace`. The rail's Debug count reads the count endpoint below, so it
is exact at any number. The per-site counts are an
index table its triggers keep at ingest and at every deletion
(`rule:testing/the-debug-index-holds-what-the-viewer-reads-for-a-bounded-time`), so neither tab ever
reads a whole table. `GET /api/debug/count?since=<us>` gives the exact number of debug records
written after a time, counted on each table's time index. `GET /api/debug`, `GET /api/debug/sites`
and the count are `crates/nvs-cli/src/debug/calls.rs`. **What it spends:** in the index, one row per
kind and call site and one `_site` index entry per dump, profile and trace; in the browser, the rows
loaded so far, and for the rail's count one count read again at most once a second while records
arrive, which reads one range of each time index on the service.

The value tree the browser receives is already finite — `rule:errors/record-transformations` bounded
it with elision and resolved every repeat to an identity before it was written — so a repeat renders
as a link to the node it names and expansion needs no fetch. Children are built from data already
loaded.

**The front end is TypeScript and Solid**, in the repository's top-level `viewer/` folder, a Bun
workspace of the root package so the root `bun.lock` pins it. `solid-js` is its one runtime
dependency, at a caret range. Bun bundles it into one JavaScript file and one CSS file, with a
bundler plugin running Solid's JSX preset at build time, because Bun's own JSX transform has only the
React-style runtimes. The two files are committed under `viewer/dist/`, `bun nv viewer --check`
rebuilds them and fails on any byte difference, and the crate that serves `nvs debug` embeds them with
`include_bytes!`. A Rust build therefore never runs Bun, and the bytes in a binary are the reviewed
ones. Solid's licence is reproduced in the notice the binary carries
(`rule:packaging/the-third-party-notice-is-generated-never-written-by-hand`). A second runtime
dependency is a change to this rule, because each one ships in every binary. The viewer ships no
font: it draws with the system's own
(`rule:testing/the-viewer-wears-the-websites-palette`).

**One set of shared components.** `viewer/src/ui/` holds every piece two views use: `List`, the one
virtual list with its selection, row keys, follow and pause, and `Chip`, `Method`, `Status`, `Tabs`,
`Dialog`, `Toast`, `Empty`, `Tile`, `Spark`, `Meter`, `Icon` and `Site`. A view's file holds its
columns and its data, never list mechanics. The stylesheet is split by layer under
`viewer/src/styles/`, `tokens.css`, `base.css`, `ui.css` and one file per view, and imported from
`main.tsx`, so the bundle is still one CSS file.

The browser talks to one JSON API on the same listener. The Rust side owns its shapes: a test writes a
fixture from a real index, the TypeScript types are checked against that fixture by `tsc`, and the
browser tests run against it, so the two halves cannot drift without a failing build.

**The listener is the service's own.** The viewer is a subcommand, `nvs debug`, binds
`127.0.0.1:8137` by default, a fixed port so a link outlives a restart, and is never mounted on the
application's listener: there every path-normalization bug and proxy misconfiguration would become
disclosure, and a reserved path prefix would collide with the compile-time route table. `[debug]
listen` and `nvs debug --listen` move it. A taken port stops a service started by hand with a message
naming both; a service a development server started with `--parent` says the same as a warning and
ingests on without the viewer, because the server's records still need it. It is `hyper` and
`rustls`, both already in the binary, so it adds no HTTP or TLS crate. `nvs debug` has no core, so each
connection has a thread of its own whose reads and writes block, bounded in count, in read time and in
write time, and `hyper` is driven by `nvs_host::block_on`. `half_close` keeps `hyper` from reading
while it writes, so an event stream waits on the watermark alone. A connection answers one request
and closes, so a proxy that reads the end of a request elsewhere than `hyper` cannot move an answer to
another client. It costs a browser one connection per request, and off loopback a TLS handshake each.
The page is one `<div id="app">`
with `/viewer.css` and `/viewer.js`, served for every path outside `/api/`.
`crates/nvs-cli/src/debug/listen.rs` is the listener.

**Off loopback, `nvs debug` secures itself.** `[debug] listen` is the one key a container needs. With
an address off loopback, `nvs debug` generates a self-signed certificate with `rcgen`, already in the
graph, and a random token, keeps both in the data folder's `debug/` directory, private to the
service's account, and prints a URL that carries the token. The browser warns about the certificate
once. `[debug] tls_cert_file`, `tls_key_file` and `token_file` are optional overrides for someone who
brings their own, and boot does not fail when they are absent: the viewer falls back to the
generated certificate and warns that browsers warn about it, naming `[debug] tls_cert_file`. At
start, a certificate that has expired, expires within 14 days or is not for the bind address gets a
warning naming its date or its names. A bind off loopback never serves plain HTTP. A connection
whose first byte is an ASCII letter, not the `0x16` a TLS record starts with, gets a plain-text `400`
that says to open the `https://` address, and a failed handshake writes one line to stderr with the
client's address and the cause, at most one a minute
(`rule:security/a-failed-tls-connection-names-its-fix`).
`crates/nvs-cli/src/debug/secure.rs` makes and loads the certificate and the token.

**`[debug] url` is the address a browser opens**, when a published port or a proxy puts the viewer
somewhere other than the bound address. It is one absolute `http` or `https` URL with no path, query
or fragment, checked where it is written (`nvs_config::viewer::validate`), and unset by default.
`nvs debug` and `nvs debug link` print their link with it, and the service's entry carries it, so
`nvs debug list` links the service there. A project whose `nvs.toml` sets it names a service the host
cannot see, such as one in a container: when no entry names the URL, `nvs debug list` checks it with
the token `[debug] token_file` names and lists it with `source: "config"`. An `https` URL is verified
by the web's certificate authorities or against `[debug] tls_cert_file`, and the token is sent only
after the certificate verifies. An `http` URL gets the token only when its host resolves to a
loopback address: the editor runs `nvs debug list` in any workspace it opens, and a cloned project's
`nvs.toml` could otherwise send the developer's token in the clear to a host it names. Without a
readable token file, a certificate that verifies or a loopback `http` host, the URL is listed with
`checked: false` and no token, and `nvs debug open` opens only a checked row, so it never starts a
browser on an address nobody checked. Every check asks `GET /api/service` under the embed
prefix, so it carries the token in its path and needs no cookie. **What it spends:** one string per
service and one request per `nvs debug list`, nothing on a request path. Declined: a list the editor
builds by probing ports, because it cannot know a port `[debug] listen` changed or authenticate
without the token.

**Every bind needs the token, loopback too.** A loopback port is open to every local account and to
every page a browser on the host loads, and the viewer's API reads the spool's request data.

- *Where the token is.* `[debug] token_file` when it exists. Otherwise one token per person:
  `debug-viewer.token` in the developer's folder (`nvs_config::data::developer`), the folder that
  already holds the remote debug key, created private the first time. Only where the environment
  names no developer folder, such as a service account, it is the data folder's `debug/viewer.token`.
  `nvs_config::viewer::token` is the one place that chooses, so `nvs debug`, `link`, `list`, `open`
  and the language server agree. It is read at each start, so an open tab survives a restart.
- *The sign-in.* A link with `?token=` sets a cookie and redirects to the same path, and a request
  with neither the query token nor the cookie answers `401` before any route, the page and an
  unmatched path included. The `401` sentence names `nvs debug open`. The cookie is `HttpOnly`,
  `SameSite=Strict` and `Path=/` everywhere.
- *The cookie on loopback* is `nvs-debug-<the first 16 hex digits of the token's BLAKE3>`, with
  `Max-Age=34560000` (400 days, the longest a browser keeps one), set again on each page it admits.
  A browser sends a loopback cookie to every port, so one sign-in covers every local service of the
  person, and a service with another token, such as a server's viewer through an SSH tunnel, sets a
  cookie of its own name and replaces none. *Off loopback* it is the session cookie
  `__Host-nvs-debug`, `Secure`, because a host other people reach is not one browser's.
  **The limit:** the cookie's value is the token, so every other local server the person opens in
  that browser at `localhost` or the same address reads it, whichever port it has. Such a server can
  then open the viewer if it reaches the viewer's port. A cookie value derived from the token gives
  the same access. A host name of the viewer's own under `.localhost` is declined: not every browser
  resolves it, and a hostile server can send the browser to that name at its own port.
- *The browser's arguments.* Every account of a Linux or macOS computer reads the arguments of every
  process, so no program is started with the token in one. On Linux `nvs debug open` asks the
  service for a code (`POST /api/sign-in-code`) and starts `xdg-open` with `/?once=<code>`. The code
  works once, for 60 s, and only from a socket of the account that asked, which
  `/proc/net/tcp` and `tcp6` name, or of root. A code alone is not enough, because another account
  can read it and be faster than the browser. The account that asked is compared and not the
  service's own, so a service of root or of a service account still admits the person. Where the
  kernel names no account, or `[debug] url` puts a proxy or a published port in between, no browser
  is started and the link is printed. On macOS `osascript` reads the link from its standard input.
  On Windows another account cannot read a process's arguments. A click on a printed link may still
  start a browser with the token in its arguments. **What it spends:** at most 16 codes per service.
  Declined: a private file that sends the browser on, because a browser from a snap cannot read a
  hidden folder, and the `SameSite=Strict` cookie is not sent after a visit that starts at a file.
- *The logs.* On loopback the ready line names the bare address and a second line names
  `nvs debug open`, which opens the default browser signed in, with no shell, and
  `nvs debug open --new-token` writes a new token, which signs every browser out once each service
  restarts. Off loopback the line keeps the link with the token, because `open` inside a container
  cannot reach the host's browser.

TLS stays off loopback only, and no setting is added. **What it spends:** one constant-time
comparison per viewer request and one token file per person, nothing on an application's request
path. The token also sits in the browser's profile, which only the account reads, and it leaves the
loopback logs. Declined: a peer-credential check, because TCP has none on every platform. Declined: a
token made new at each start, because it signs an open tab out at each restart of a development
server.

**A remote server is reached through the local service, never by the page.** The listener above is
the developer's own. A server's `[debug.remote] listen` is a second listener of that server's `nvs
debug`, which a browser never reaches: it admits only a client certificate whose key `[debug.remote]
keys` lists, and has no token and no cookie
(`rule:testing/a-server-is-reached-by-listed-keys-only`). The developer's local service is that
client, and serves what it reads to the page under the same API shapes, so the page's policy of no
other origin stays and the private key never reaches the browser. The page picks a server from
`[[debug.server]]` and the developer's own entries
(`rule:testing/the-project-lists-its-debug-servers`).

Because it is a browser-facing local listener, `Host` and `Origin` are
allowlisted against DNS rebinding. On loopback a `Host` names `localhost` or a loopback address with
the bound port, or `[debug] url`'s host and port. Off loopback a published port and a container's
name change the host a browser uses, so any well-formed `Host` passes and the token cookie decides,
which a rebound name never carries. An `Origin` that is sent must be the page's own, the bound
scheme and the admitted `Host`, or `[debug] url`'s origin, which a proxy that rewrites `Host` leaves
the browser sending. A request that changes anything needs one and a
JSON body, and every page is sent with a `Content-Security-Policy` that admits no inline script, no
inline style, no `eval` and no other origin. Its renderer builds DOM rather than assigning markup: no
value from a record reaches `innerHTML`, and Solid's compiled templates are constant strings fixed at
build time. It runs no Novis code.

The viewer is pushed a watermark as server-sent events on `/api/events`
(`rule:testing/the-ingester-runs-whether-or-not-anyone-is-looking`): the ingest loop publishes the
last committed batch after every pass that read something, and a stream sends the newest number it
has not sent, or a comment every 15 seconds so a closed tab is found. Every list is a page keyed on
that sequence, so reading the newest page costs the same with a hundred requests in the index as with
a million.

The viewer's settings — the theme, the editor link, path mappings and saved filters — are one file
beside the index in the data folder, outside the index, so discarding and re-ingesting the index keeps
them, and a restart on the same port finds them.

- **Memory:** the two bundled files are read-only data in every binary, and a server process never
  pages them in, because only `nvs debug` reaches them. `nvs debug` holds one read connection to the
  index, one thread per open connection up to 64, and one sequence number per open tab. The browser
  holds one page of rows and the request it shows.

The JSON API is `crates/nvs-cli/src/debug/api.rs`, with search, replay, the settings file and the
to-test hand-off in `search.rs`, `replay.rs`, `settings.rs` and `to_test.rs` beside it, and the
listener's route table names every `/api/` path; any other is a `404`. The views are
`viewer/src/views/`, and `crates/nvs-cli/tests/debug_api.rs` writes the fixtures under
`viewer/test/fixtures/` that `viewer/test/api.test.ts` checks the types against. The VS Code extension
reads the lcov file `nvs test` writes (`editors/vscode/src/report.ts`).

**Declined:**
- **Fetching a value tree lazily as the developer expands it.** The tree is already bounded before it
  is written, so a fetch per expansion would add round trips and server-side state to make a bounded
  thing safe again.
- **Building the bundle from a Cargo build script.** Every Rust build, on every CI leg and every
  contributor's machine, would need Bun and the viewer's dependencies installed.
- **A second runtime dependency for a virtual list, a chart, an icon set or a component kit.** Each
  one ships in every binary and widens what the notice and the audit cover. The viewer draws them with
  Solid.
- **A WebSocket for the watermark.** The push is one integer in one direction, and server-sent events
  carry it over the same HTTP connection with no upgrade and no framing to keep correct.
- **A port chosen at random on each start.** Every link and every open tab would break on a restart.
- **No token on loopback.** Every local account and every page a browser loads reaches a loopback
  port, and the viewer shows request bodies.
- **A passkey to sign in.** A lasting `HttpOnly`, `SameSite=Strict` cookie already keeps one browser
  signed in, and a passkey adds a ceremony and a credential store for no other gain.
- **One cookie name for every token.** A tunnelled server's viewer on loopback would replace the
  developer's own cookie.
- **A cookie named by the port.** One sign-in would cover one port, and a person signs in again for
  each service.
- **Opening the browser by itself when `nvs serve` starts.** A server restarts on every reload, and a
  new tab each time is noise.
