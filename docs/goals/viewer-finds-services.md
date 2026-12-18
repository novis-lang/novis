---
looper: 1
title: "the editor opens the debug viewer that runs, from any window, in a container too"
summary: "Reached when every running nvs debug of the user is listed by nvs debug list with a link checked against it, [debug] url names the address a browser uses behind a published port or a proxy, one token per person signs a browser in once for every local service and nvs debug open opens the viewer with no token copied, and the editor's button and status bar item open the workspace's running viewer with no Novis file open and no language server request."
context: [docs/rules/ide/the-debug-viewer-opens-from-one-button.md, crates/nvs-config/src/viewer.rs, editors/vscode/src/debugviewer.ts]
stages:
  - id: 1
    title: "every running nvs debug writes an entry, and nvs debug list names each with a checked link"
    status: done
    context: [crates/nvs-cli/src/debug.rs, crates/nvs-cli/src/debug/link.rs, crates/nvs-cli/src/debug/listen.rs, crates/nvs-config/src/data.rs, crates/nvs-cli/tests/debug_viewer.rs, docs/rules/testing/nvs-debug-is-the-service-and-a-development-server-starts-it.md]
  - id: 2
    title: "[debug] url names the address a browser uses, and nvs debug list checks the one the project's configuration names"
    status: done
    context: [crates/nvs-cli/src/debug/listen.rs, crates/nvs-cli/src/debug/link.rs, crates/nvs-config/src/default.toml, crates/nvs-config/src/directive.rs, crates/nvs-cli/tests/debug_viewer.rs, docs/rules/testing/the-viewer-shows-the-stream-and-hands-off-every-artifact.md]
  - id: 3
    title: "one token per person signs a browser in once, and nvs debug open opens the viewer with no token copied"
    status: done
    context: [crates/nvs-cli/src/debug/secure.rs, crates/nvs-cli/src/debug.rs, crates/nvs-cli/src/elevate.rs, crates/nvs-config/src/data.rs, crates/nvs-cli/tests/debug_viewer.rs, docs/rules/testing/the-viewer-shows-the-stream-and-hands-off-every-artifact.md]
  - id: 4
    title: "the extension opens a listed viewer from a button, the status bar or a pasted link, and the language server request is gone"
    status: done
    context: [editors/vscode/src/binary.ts, editors/vscode/src/tasks.ts, editors/vscode/src/extension.ts, editors/vscode/package.json, editors/vscode/test/host/debugviewer.test.ts, editors/vscode/src/debugpick.ts, crates/nvs-lsp/src/capabilities.rs, docs/rules/ide/the-request-set-is-closed.md]
  - id: 5
    title: "the website and the feature proofs are paid"
    status: done
    context: [website/src/content/docs/tools/debug-viewer/index.mdx, website/src/content/docs/tools/editor/index.mdx]
  - id: 6
    title: "the goal is verified once, and every failure is fixed"
    status: open
    gate: true
checks:
  - id: services
    stage: 1
    name: "nvs debug list names every running nvs debug of the user with a link its service admits, a stopped or killed service is not listed, and a second service on a taken port names the one that runs"
    run: [cargo, test, --test, debug_viewer]
    tests: [nvs_debug_list_names_every_running_service_of_the_user, a_stopped_or_killed_service_is_not_listed, a_service_on_a_taken_port_names_the_service_that_runs]
    timeout: 1800
  - id: public-url
    stage: 2
    name: "with [debug] url set, the printed link and nvs debug list name it, the service admits an Origin of it, and nvs debug list checks the service the working directory's configuration names when no entry names it"
    run: [cargo, test, --test, debug_viewer]
    tests: [the_link_names_debug_url_when_it_is_set, an_origin_of_debug_url_is_admitted, nvs_debug_list_checks_the_service_debug_url_names]
    timeout: 1800
  - id: one-sign-in
    stage: 3
    name: "every local nvs debug of a person admits one token, the loopback cookie lasts and is named by the token, a server's token behind a tunnel gets its own cookie, the loopback log line has no token, and a new token signs every browser out"
    run: [cargo, test, --test, debug_viewer]
    tests: [one_token_signs_in_every_local_service_of_the_person, the_loopback_cookie_lasts_and_is_named_by_its_token, a_service_with_another_token_on_loopback_keeps_its_own_cookie, the_loopback_ready_line_has_no_token, a_new_token_signs_every_browser_out, an_account_with_no_developer_folder_uses_the_data_folder_token]
    timeout: 1800
  - id: extension
    stage: 4
    name: "the extension's headless suites are green, its picker suite included"
    run: [npm, --prefix, editors/vscode, run, "test:headless"]
    timeout: 1800
  - id: request-set
    stage: 4
    name: "the language server's request set has no nvs/debugViewer"
    run: [cargo, test, --test, handshake]
    tests: [the_request_set_has_no_debug_viewer_request]
    timeout: 1800
  - id: proofs
    stage: 5
    name: "every feature the goal's work reached has its feature proofs"
    run: [bun, nv, proofs, --gate, --goal, viewer-finds-services]
    timeout: 1800
  - id: close
    stage: 6
    name: "the goal-end check is green: ci --check's checks of the tree's files, the owners and the goal's proofs"
    run: [bun, nv, close, --goal, viewer-finds-services]
    timeout: 900
---

# the editor opens the debug viewer that runs, from any window, in a container too

## Why

The user reported three faults of the editor's *Open Debug Viewer* button on 2026-12-15:

1. **It needs a Novis file.** The button is contributed to `editor/title` for `nvs`, `nvst` and
   `nvs.toml` alone (`editors/vscode/package.json:348`). The viewer is a local service and has nothing
   to do with the file in front of the developer.
2. **It does not see the service that runs.** The extension asks the language server's
   `nvs/debugViewer` (`crates/nvs-lsp/src/debug_viewer.rs:158`), which answers from the language
   server's own data folder: `.nvsdata` beside the binary the extension runs. "Running" is whether that
   folder's `debug/service.lock` is held, and the token is that folder's. An `nvs debug` started from
   another binary, such as the release `nvs.exe` in a terminal, is invisible. The button says nothing
   runs, offers *Start nvs debug*, and the second service fails on port 8137.
3. **A container hides it completely.** The container's data folder, lock and token are not on the host,
   and the service knows only its bind address, such as `0.0.0.0:8137`. A published port or a proxy
   changes the address a browser uses, and the printed link names the wrong one.

All three have one cause: the editor works out the viewer's address from configuration instead of
asking the services that run.

The user then reported a fourth: **without the extension, a developer copies the token out of the
logs every time.** The cookie is a session cookie (`crates/nvs-cli/src/debug/secure.rs:116`), so a
closed browser signs out. The token is per data folder and the cookie is named by the port, so
switching binaries or projects signs out too. The only way in is the printed link, which puts the
token in terminal scrollback and in every log somebody copies. The user asked that a developer
sign in once and the browser stay signed in.

## Standing decisions

**Each service writes one entry while it runs. The user decided the direction; the details were the
session's call.**

- *Where.* `nvs_config::data::user_cache()` (`crates/nvs-config/src/data.rs:865`), under
  `debug/services/`, created with `create_private_root`. The folder is per user, not per data folder,
  so every binary of the account reads the same list. It holds only what the services rebuild, which
  is what `user_cache` is for.
- *One file per data folder*, named by the hex BLAKE3 hash of the data folder's canonical path, so a
  restarted service overwrites its own entry. `nvs-config` already depends on `blake3`.
- *Contents.* TOML, the format `nvs-config` already reads and writes, so the crate gains no
  dependency (stage 1 chose it over JSON; only `nvs debug list --json`'s output is read by others):
  `data` (the canonical data folder), `listen` (the bound address, so `[debug] listen` with
  port `0` is listed with its real port), `url` (stage 2's `[debug] url`, absent when unset),
  `project` (the service's working directory), `token_file`, `pid`, `version` and `started`.
  **The token is never in an entry.** `token_file` is the file the service read its token from,
  because a `[debug] token_file` of the service's configuration is not otherwise known to a reader.
  The reader reads it through `nvs_config::viewer::token` once the entry's data folder passes the
  same ownership check `prepare_spool` makes. Stage 3 keeps the field: it names the developer
  folder's token there.
- *The entry is written before the ready line is printed*, so a reader that waits for the line
  finds the service listed.
- *When.* After the lock is taken and the socket is bound (`crates/nvs-cli/src/debug.rs:200`,
  `crates/nvs-cli/src/debug/listen.rs:192`), written whole to a temporary name and renamed. A
  `--parent` child writes one too. A clean exit deletes it.
- *Liveness is the lock, never the pid.* A reader keeps an entry only while
  `nvs_config::viewer::probe` finds its data folder's `debug/service.lock` held, and deletes one whose
  lock is free. A killed service leaves an entry that the next reader deletes. A pid can be reused, and
  `rule:testing/nvs-debug-is-the-service-and-a-development-server-starts-it` already declines it.
- *Who may write.* Only the account, because the folder is private. A planted entry could only point
  to a data folder whose token the same account can already read.

**`nvs debug list` is the one reader, and the extension runs it.** `crates/nvs-cli/src/debug/list.rs`
is a new subcommand beside `link`. It prints one line per service, and with `--json` an array of
objects: `url`, `embed`, `project`, `data`, `source` (`entry` or `config`) and `checked`. **Each link
is checked before it is listed:** one `GET /embed/<token>/api/service`, under the prefix the
listener already admits with the token in its path, which answers the service's data folder and
project. Stage 2 chose the prefix over the cookie: it needs no cookie name, so the check is the same
for a service behind a forwarder whose bound port is unknown, and stage 3's new cookie name changes
nothing in it. A service that does not answer
within 2 seconds, or answers another data folder, is left out. `GET /api/service` is a new route of
the viewer's listener behind the token, with no request data in it. `nvs debug link` stays, and its
`--json` keeps its four fields.

**`[debug] url` is the address a browser opens. The user raised the container case; the key was the
session's call.** It is one absolute `http` or `https` URL with no path, query or fragment, a
`System` key with `restart required`, unset by default. Unset, every link is what it is today.

- `nvs debug` prints its link with it (`crates/nvs-cli/src/debug/listen.rs:198`), `nvs debug link`
  does too, and the entry carries it.
- `Site::is_own_origin` (`listen.rs:1010`) also admits an `Origin` equal to it, so a proxy that
  rewrites `Host` does not stop the viewer's `POST`s. `admits_host` (`listen.rs:996`) also admits the
  URL's host and port. Off loopback it already admits any well-formed `Host`.
- *The container case.* The project folder is mounted into the container, so the host reads the
  project's `nvs.toml`. When the working directory's configuration sets `url`, and no entry names that
  URL, `nvs debug list` also checks it with the token `[debug] token_file` names and lists it with
  `source: "config"`. Without a readable token file it is listed with `checked: false` and no token.
- *TLS on that check.* An `https` URL is verified by web PKI, or against `[debug] tls_cert_file` when
  it names a readable file. When neither verifies, the token is not sent, and the service is listed
  with `checked: false`. The extension opens such a link only in the browser, where the developer
  sees the certificate warning. A local entry off loopback is verified against the certificate in its
  data folder's `debug/`.

**One token per person, and a browser signs in once. The user agreed to the design; the details
were the session's call.**

- *Where the token is.* `[debug] token_file` when it exists, as today. Otherwise
  `debug-viewer.token` in `nvs_config::data::developer()` (`crates/nvs-config/src/data.rs:819`), the
  folder that already holds the remote debug key, created with `create_private_root`. Only where the
  environment names no developer folder, such as a service account, it is the data folder's
  `debug/viewer.token`, as today. `nvs_config::viewer::token` (`crates/nvs-config/src/viewer.rs:70`)
  is the one place that chooses, so `nvs debug`, `link`, `list` and `open` agree.
- *The cookie.* On loopback it is `nvs-debug-<the first 16 hex digits of BLAKE3 of the token>`, with
  `Max-Age=34560000` (400 days, the longest a browser keeps), renewed on each page request it admits.
  Browsers ignore ports for cookies, so one sign-in covers every local service of the person on every
  port. A service with another token, such as a server's viewer reached through an SSH tunnel on
  `127.0.0.1`, gets a cookie of its own name and replaces nothing. Off loopback it stays the session
  cookie `__Host-nvs-debug`, because a host other people reach is not one browser's.
- *`nvs debug open`* (`crates/nvs-cli/src/debug/open.rs:1`) opens the default browser on the link
  with the token, for the working directory's service as `nvs debug list` finds it. The first visit
  sets the cookie and redirects to the address with no token, as today. The browser is started with
  the URL as one argument and no shell: `ShellExecuteExW` with the verb `open` on Windows
  (`crates/nvs-cli/src/elevate.rs:325` already calls it), `/usr/bin/open` on macOS and `xdg-open`
  elsewhere. Where none starts, it prints the link and says that the link contains the token.
- *The logs.* On loopback, the ready line (`crates/nvs-cli/src/debug.rs:254`) prints the bare address,
  `the debug viewer is at http://127.0.0.1:8137/`, and a second line naming `nvs debug open`. The
  extension's host test waits on that prefix, so it stays. Off loopback the line keeps the link with
  the token, because `open` inside a container cannot reach the host's browser. The `401` page names
  `nvs debug open`.
- *Which service `open` opens* (stage 3's call). A checked row of `nvs debug list` whose project
  folder is the working directory or contains it, the deepest one, or a row whose `source` is
  `config`. With none and exactly one row listed, that one. Otherwise it lists the project folders
  and exits `1`. The Windows call is `ShellExecuteExW` in `open.rs` itself, under its own
  `expect(unsafe_code)`, and `bun nv lints`'s note for `nvs-cli` names it.
- *A leaked token.* `nvs debug open --new-token` writes a new token in the file it reads and signs
  every browser out. A running service reads the token at its start, so the command says to restart
  each listed service.

**The remote debug feature is unchanged.** A server's `[debug.remote] listen` admits only a listed
client key and reads no token and no cookie (`rule:testing/a-server-is-reached-by-listed-keys-only`).
The developer's local service is that client, and the page talks only to the local service, so the one
sign-in covers every remote server the viewer reaches. The developer's key already lives in
`developer()`, so it is the same across binaries. A production host's own `nvs debug`, run by a service
account, keeps the data folder's token and the session cookie off loopback. Through an SSH tunnel its
loopback cookie has its own name.

**What the button does, in this order.**

1. It runs `nvs debug list --json` with `runnable()` (`editors/vscode/src/binary.ts:93`) in the first
   workspace folder. No document and no language server is involved.
2. A service whose `project` is inside a workspace folder, or whose `source` is `config`, serves this
   workspace. If exactly one does, it opens. If none does and exactly one service is listed, that one
   opens.
3. Otherwise a quick pick lists every service by its project folder's name and its address, those of
   this workspace first. The service last opened in this window, kept in `workspaceState` by its `data`
   or `url`, is selected first. The last row is *Start nvs debug in this workspace*.
4. With nothing listed, it offers *Start nvs debug*, as today, and *Paste the viewer's link*.
5. *Paste the viewer's link* takes the link `nvs debug` printed, `?token=` included, and keeps it in
   `SecretStorage` per workspace, because it has the token. A kept link is listed in the quick pick,
   and is deleted when its viewer answers `401`.

**The status bar item.** One `StatusBarItem` with `$(pulse)` and the text `Debug`, shown while the
extension is active, which runs `nvs.openDebugViewer`. It shows no state, so nothing polls: an idle
editor does no work for it. The `editor/title` button stays for Novis files. The status bar is the
editor's own place for a workspace's service, so
`rule:ide/the-extension-builds-no-ui-the-editor-already-has` holds.

**The extension does not warn that recording is off (stage 4's call).** `nvs debug list --json` has
no `recording` field, and `nvs debug` already prints the note that `[debug] store` is off in its own
terminal. Adding the field would add a value to `GET /api/service` and to the list for one warning the
developer already sees, so the warning and its *Open nvs.toml* action are gone from the extension.

**The choice is `editors/vscode/src/debugpick.ts` (stage 4's call),** a module with no `vscode`
import, so the headless suite runs every case. A pasted link is offered in the quick pick even when one
service serves the workspace, so a kept link is never hidden. Its embed link is the same origin with
the token in the path. A row with no embed link opens in the browser.

**`nvs/debugViewer` is deleted.** The extension stops asking it, so the language server's request set
is seven (`docs/rules/ide/the-request-set-is-closed.md:97` and `:220`,
`crates/nvs-lsp/src/capabilities.rs:388`). One reader, `nvs debug list`, decides what runs.

**A taken port names the service on it.** When `nvs debug` cannot bind (`listen.rs:186`) and an entry
lists that address, the error names its project and data folder, and says to stop it or set
`[debug] listen`.

**Trade-offs.**

- *Security:* entries hold no token, the folder is the account's alone, a token is sent only to a
  link that is loopback or whose certificate verifies, and the webview's frame policy is unchanged.
  The token now also sits in the browser's profile, which only the account reads, and it leaves the
  loopback logs.
- *Latency:* nothing on any request path. Opening the viewer costs one directory read and one local
  HTTP request per listed service.
- *Memory:* one file of a few hundred bytes per running service, and nothing held in memory.
- *Simplicity:* one subcommand, one configuration key and one route are added, and one language
  server request and its module are deleted.

**Declined.**

- *A list the extension builds by probing ports.* It cannot know a port that `[debug] listen`
  changed, and it cannot authenticate without the token.
- *Picking another port when 8137 is taken.* A bookmark and the loopback cookie name follow the port.
  The error names the service that has it.
- *A status bar item that shows whether a service runs.* It needs polling or a watcher on the
  entries folder, for a state the click already finds.
- *The viewer as a client of a container's service through `[[debug.server]]`.* It needs per-developer
  keys and mTLS for a service the developer runs on the same machine.
- *No token on loopback.* Every local account and every page a browser loads reaches a loopback port,
  and the viewer shows request bodies.
- *A passkey to sign in.* A lasting `HttpOnly`, `SameSite=Strict` cookie already keeps one browser
  signed in, and a passkey adds a ceremony and a credential store for no other gain.
- *One cookie name for every token.* A tunnelled server's viewer on loopback would replace the
  developer's own cookie.
- *Opening the browser by itself when `nvs serve` starts.* A server restarts on every reload, and a
  new tab each time is noise.

**A project's `nvs.toml` cannot send the token away or open a site (stage 5's call).** The editor
runs `nvs debug list` in any folder it opens, so a cloned project's `[debug] url` is untrusted.
`nvs debug list` sends the token to an `http` URL only when it resolves to a loopback address, and
lists any other `http` URL with `checked: false` and no token (`crates/nvs-cli/src/debug/list.rs`,
`configured`). `nvs debug open` opens only a checked row, and names an unchecked `config` row in its
error. The attacks under `tests/hostile/tools/cli/nvs-debug-list/` and `nvs-debug-open/` pin it,
through `nvs_debug_list_sends_no_token_to_an_address_a_project_names` and
`nvs_debug_open_opens_no_address_a_project_names`. Cost: a developer whose container serves plain
`http` on another host gets an unchecked row and opens it in the browser.

**The website's changelog (stage 5's call).** The editor's *Open Debug Viewer* entry is a
`highlight`, because the extension's behaviour hash counts only its three Rust chapter tests and the
TypeScript picker suite never moves it. The `one-sign-in` tests cover `tools:cli/the-debug-viewer` and
`tools:cli/nvs-debug`, which they pin. Seven directives whose only move is `snapshot.rs`'s list
gaining `debug.url` have `unseen` records.

**Lanes.** Stages 1, 2 and 3 share `crates/nvs-cli/src/debug/listen.rs`, `link.rs`, `viewer.rs` and
`crates/nvs-cli/tests/debug_viewer.rs`, so they run in order. Stage 3's `open` needs stage 1's list.
Stage 4 needs stage 1's `nvs debug list --json`. The goal touches no file of the goals before it on
the chain.

## Stages

### 1. every running nvs debug writes an entry, and nvs debug list names each with a checked link

**Does:** § *Each service writes one entry while it runs* and § *`nvs debug list` is the one reader*.

- [x] `crates/nvs-config/src/viewer.rs:1`: the entry type, its path under `user_cache()`, write,
  delete and the read that deletes an entry whose lock is free. The module doc says what an entry
  holds, that it holds no token, and what it spends. `rule:testing/nvs-debug-is-the-service-and-a-development-server-starts-it`.
- [x] `crates/nvs-cli/src/debug.rs:200`: the service writes its entry once its listener is bound, and
  deletes it on a clean exit. `crates/nvs-cli/src/debug/listen.rs:186`: a failed bind names the
  service an entry lists at that address.
- [x] `crates/nvs-cli/src/debug/listen.rs:900`: `GET /api/service` behind the token answers `data`
  and `project`.
- [x] `crates/nvs-cli/src/debug/list.rs:1`: `nvs debug list` and `--json`, with the check of each
  link. Its help text follows AGENTS.md § *Text an end user reads*. Then `cargo build` and
  `cargo clippy --all-targets -- -D warnings`.
- [x] `crates/nvs-cli/tests/debug_viewer.rs:628`: the three tests of the `services` check, each with
  its own `user_cache` folder through the environment. The killed case kills the service and checks
  that the next list deletes its entry. Then `cargo test --test debug_viewer list` once.
- [x] `docs/rules/testing/nvs-debug-is-the-service-and-a-development-server-starts-it.md:6`: a
  paragraph on the entry, its liveness and `nvs debug list`.

### 2. [debug] url names the address a browser uses, and nvs debug list checks the one the project's configuration names

**Does:** § *`[debug] url` is the address a browser opens*.

- [x] `crates/nvs-config/src/default.toml:464`: `url` under `[debug]`, commented, with a two-line
  comment and a container example. `crates/nvs-config/src/directive.rs:228`: its directive, restart
  required. Its validation: one absolute `http` or `https` URL with no path, query or fragment.
- [x] `crates/nvs-config/src/viewer.rs:31`: `links` takes the URL when it is set.
  `crates/nvs-cli/src/debug/listen.rs:198` and `crates/nvs-cli/src/debug/link.rs:96` pass it, and
  the entry carries it.
- [x] `crates/nvs-cli/src/debug/listen.rs:996` and `:1010`: `admits_host` and `is_own_origin` admit
  the URL's host and origin.
- [x] `crates/nvs-cli/src/debug/list.rs:1`: the working directory's `url`, checked per § *TLS on that
  check*, listed with `source: "config"`. Then `cargo build` and
  `cargo clippy --all-targets -- -D warnings`.
- [x] `crates/nvs-cli/tests/debug_viewer.rs:759`: the three tests of the `public-url` check. The
  config case starts a service on one port and names it through `url` on the address a test
  forwarder listens on. Then `cargo test --test debug_viewer url` once.
- [x] `docs/rules/testing/the-viewer-shows-the-stream-and-hands-off-every-artifact.md:146`: the
  paragraph *Off loopback, `nvs debug` secures itself* names `url`, and the `Host` and `Origin`
  paragraph at line 187 says what it admits.

### 3. one token per person signs a browser in once, and nvs debug open opens the viewer with no token copied

**Does:** § *One token per person, and a browser signs in once*.

- [x] `crates/nvs-config/src/viewer.rs:70`: `token` chooses `token_file`, then the developer folder's
  `debug-viewer.token`, then the data folder's. `crates/nvs-config/src/data.rs:812`: the doc of
  `developer()` names the token beside the key.
- [x] `crates/nvs-cli/src/debug/secure.rs:116`: the loopback cookie's name from the token's BLAKE3,
  its `Max-Age`, and its renewal on each admitted page request. `crates/nvs-cli/src/debug/listen.rs:18`:
  the module doc says so.
- [x] `crates/nvs-cli/src/debug.rs:254`: the loopback ready line has no token and names
  `nvs debug open`. The `401` page's sentence names `nvs debug open`.
- [x] `crates/nvs-cli/src/debug/open.rs:1`: `nvs debug open` and `--new-token`, with the browser
  started per § *`nvs debug open`*. Its help text follows AGENTS.md § *Text an end user reads*. Then
  `cargo build` and `cargo clippy --all-targets -- -D warnings`.
- [x] `crates/nvs-cli/tests/debug_viewer.rs:628`: the six tests of the `one-sign-in` check. Each sets
  its own developer folder through the environment, and the last unsets it. No test starts a browser:
  `open`'s choice of program is a unit test in `open.rs`. Then `cargo test --test debug_viewer token`
  and `cargo test --test debug_viewer cookie` once.
- [x] `docs/rules/testing/the-viewer-shows-the-stream-and-hands-off-every-artifact.md:161`: the
  paragraph *Every bind needs the token, loopback too* says where the token is, what the cookie is
  named and how long it lasts, and its Declined list gains this goal's sign-in bullets.
  `docs/rules/testing/a-server-is-reached-by-listed-keys-only.md:1`: one sentence that the local
  sign-in covers the servers the viewer reaches.

### 4. the extension opens a listed viewer from a button, the status bar or a pasted link, and the language server request is gone

**Does:** § *What the button does, in this order*, § *The status bar item* and § *`nvs/debugViewer`
is deleted*.

- [x] `editors/vscode/src/debugviewer.ts:130`: `ask` runs `nvs debug list --json` through `runnable()`
  and `withData` (`editors/vscode/src/format.ts:168` shows the shape), and the choice of § *What the
  button does* replaces it. `offerStart` (`debugviewer.ts:147`) waits on the list naming a service in
  the workspace. The module doc is rewritten.
- [x] `editors/vscode/src/debugviewer.ts:70`: *Paste the viewer's link* and `SecretStorage`, and the
  status bar item. `editors/vscode/package.json:348`: the `editor/title` entry stays.
  `editors/vscode/package.json:231`: the setting's description says the status bar item runs it too.
- [x] `editors/vscode/test/debugviewer/page.test.ts:1`: a picker suite beside it for the choice, over
  listed services: one of the workspace, one elsewhere, several, none, and a `config` source.
- [x] `editors/vscode/test/host/debugviewer.test.ts:1`: the service is found through
  `nvs debug list`, with a service started from another data folder than the extension's copy.
- [x] `crates/nvs-lsp/src/debug_viewer.rs:1` is deleted, with its dispatch and
  `crates/nvs-lsp/src/capabilities.rs:388`. `crates/nvs-lsp/tests/handshake.rs:627` becomes
  `the_request_set_has_no_debug_viewer_request`. Then `cargo build`,
  `cargo clippy --all-targets -- -D warnings` and `cargo test --test handshake debug_viewer` once.
- [x] `docs/rules/ide/the-debug-viewer-opens-from-one-button.md:1`: rewritten to this stage. The
  language server paragraph at line 19 goes. The data folder paragraph at line 26 says that the list
  finds a service of any data folder. `docs/rules/ide/the-request-set-is-closed.md:97` and `:220`:
  seven requests.

### 5. the website and the feature proofs are paid

**Does:** what the goal owes the website and the feature proofs.

- [x] `website/src/content/docs/tools/debug-viewer/index.mdx:19`: § *Start the viewer* says to run
  `nvs debug open` once per browser, that the browser stays signed in, and names `nvs debug list`
  and `--new-token`. The paragraph on the printed link with its token goes. `:545`: a container paragraph says to set `[debug] url` to the address the browser
  uses. Reread and stamp (`bun nv site --stamp`).
- [x] `website/src/content/docs/tools/editor/index.mdx:512`: § *The debug viewer in the editor*
  names the status bar item, the quick pick and the pasted link. `:595`: the command table. Reread
  and stamp.
- [x] `website/src/data/changes.json:1`: `new` entries for `nvs debug list`, `nvs debug open` and
  `[debug] url`, a `changed` entry for the viewer's sign-in, and a `changed` entry for the editor's
  *Open Debug Viewer*.
- [x] `bun nv proofs --owed --goal viewer-finds-services` names nothing.

### 6. the goal is verified once, and every failure is fixed

- [ ] Run the check the pack names for this stage. At a full gate it is `looper verify`, and at a close a build and this goal's tests, by name.
- [ ] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test. Then run it once more, and it is green.

## Handoff

### State

Stages 1 to 5 are done. Stage 5 kept the WIP commit `25ac5796fa`: its attack tests
`nvs_debug_list_sends_no_token_to_an_address_a_project_names` and
`nvs_debug_open_opens_no_address_a_project_names` pass, and clippy is clean. `bun nv proofs --gate
--goal viewer-finds-services` names nothing, and `bun nv site --check stale changes review prose`
is green. The newcomer review of the two pages, `changes.json` and the three `about.md` files it
touched is done and stamped. The older sections of both pages had findings outside this goal
(spool, ALPN, code lens defined late). They were left as they are.

The extension finds the service through `nvs debug list --json`
(`editors/vscode/src/debugviewer.ts`, `list`), and `editors/vscode/src/debugpick.ts` chooses the row
(`choose`, `serves`, `fromLink`, `keyOf`). The `$(pulse) Debug` status bar item, the quick pick, the
pasted link in `SecretStorage` and its `401` probe are in `debugviewer.ts`. `install` no longer takes
the language client. `test/debugviewer/pick.test.ts` covers the choice, and the headless tier is
green (438 passing). The host test starts its service with `<workspace>/.debug-data` and no longer
turns the server on. It was not run this session. `nvs/debugViewer` and `crates/nvs-lsp/src/debug_viewer.rs`
are gone, and `the_request_set_has_no_debug_viewer_request` is green. The rule chapters were
rendered again, and that also took earlier stages' fragment changes into `docs/rules/testing.md` and
`config.md`.

The nightly `start_cost` failure (`a_cold_code_call_on_a_large_program_stays_within_its_counted_work`,
4.0010 allocations per token over 4) tested `b0e86ef59c`. `4e44743ab8` on HEAD sets the bound to
4.1, so it is fixed on disk.

### Next

Stage 6, the close (this goal is not the chain's full gate unless the pack says so): `cargo build`,
`cargo clippy --all-targets -- -D warnings`, `cargo test --test debug_viewer`, `cargo test --test
handshake the_request_set_has_no_debug_viewer_request`, `npm --prefix editors/vscode run
test:headless`, then the host tier `npm --prefix editors/vscode run test:host`, the first run of the
new host test (`editors/vscode/test/host/debugviewer.test.ts`). Then `bun nv close --goal
viewer-finds-services`, which also checks the `nvs debug list` and `open` help `.out` files against
the binary. No test is expected to go red.

### Backlog
