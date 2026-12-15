---
looper: 1
title: "the editor opens the debug viewer that runs, from any window, in a container too"
summary: "Reached when every running nvs debug of the user is listed by nvs debug list with a link checked against it, [debug] url names the address a browser uses behind a published port or a proxy, and the editor's button and status bar item open the workspace's running viewer with no Novis file open and no language server request."
context: [docs/rules/ide/the-debug-viewer-opens-from-one-button.md, crates/nvs-config/src/viewer.rs, editors/vscode/src/debugviewer.ts]
stages:
  - id: 1
    title: "every running nvs debug writes an entry, and nvs debug list names each with a checked link"
    status: open
    context: [crates/nvs-cli/src/debug.rs, crates/nvs-cli/src/debug/link.rs, crates/nvs-cli/src/debug/listen.rs, crates/nvs-config/src/data.rs, crates/nvs-cli/tests/debug_viewer.rs, docs/rules/testing/nvs-debug-is-the-service-and-a-development-server-starts-it.md]
  - id: 2
    title: "[debug] url names the address a browser uses, and nvs debug list checks the one the project's configuration names"
    status: open
    context: [crates/nvs-cli/src/debug/listen.rs, crates/nvs-cli/src/debug/link.rs, crates/nvs-config/src/default.toml, crates/nvs-config/src/directive.rs, crates/nvs-cli/tests/debug_viewer.rs, docs/rules/testing/the-viewer-shows-the-stream-and-hands-off-every-artifact.md]
  - id: 3
    title: "the extension opens a listed viewer from a button, the status bar or a pasted link, and the language server request is gone"
    status: open
    context: [editors/vscode/src/binary.ts, editors/vscode/src/tasks.ts, editors/vscode/src/extension.ts, editors/vscode/package.json, editors/vscode/test/host/debugviewer.test.ts, crates/nvs-lsp/src/debug_viewer.rs, crates/nvs-lsp/src/capabilities.rs, docs/rules/ide/the-request-set-is-closed.md]
  - id: 4
    title: "the website and the feature proofs are paid"
    status: open
    context: [website/src/content/docs/tools/debug-viewer/index.mdx, website/src/content/docs/tools/editor/index.mdx]
  - id: 5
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
  - id: extension
    stage: 3
    name: "the extension's headless suites are green, its picker suite included"
    run: [npm, --prefix, editors/vscode, run, "test:headless"]
    timeout: 1800
  - id: request-set
    stage: 3
    name: "the language server's request set has no nvs/debugViewer"
    run: [cargo, test, --test, handshake]
    tests: [the_request_set_has_no_debug_viewer_request]
    timeout: 1800
  - id: proofs
    stage: 4
    name: "every feature the goal's work reached has its feature proofs"
    run: [bun, nv, proofs, --gate, --goal, viewer-finds-services]
    timeout: 1800
  - id: close
    stage: 5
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

## Standing decisions

**Each service writes one entry while it runs. The user decided the direction; the details were the
session's call.**

- *Where.* `nvs_config::data::user_cache()` (`crates/nvs-config/src/data.rs:865`), under
  `debug/services/`, created with `create_private_root`. The folder is per user, not per data folder,
  so every binary of the account reads the same list. It holds only what the services rebuild, which
  is what `user_cache` is for.
- *One file per data folder*, named by the hex BLAKE3 hash of the data folder's canonical path, so a
  restarted service overwrites its own entry. `nvs-config` already depends on `blake3`.
- *Contents.* JSON: `data` (the data folder), `listen` (the bound address, so `[debug] listen` with
  port `0` is listed with its real port), `url` (stage 2's `[debug] url`, absent when unset),
  `project` (the service's working directory), `pid`, `version` and `started`. **The token is never
  in an entry.** The reader reads it from the entry's data folder through `nvs_config::viewer::token`,
  and that folder passes the same ownership check `prepare_spool` makes.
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
is checked before it is listed:** one `GET /api/service` with the token as the cookie the listener
already admits, which answers the service's data folder and project. A service that does not answer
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

**`nvs/debugViewer` is deleted.** The extension stops asking it, so the language server's request set
is seven (`docs/rules/ide/the-request-set-is-closed.md:97` and `:220`,
`crates/nvs-lsp/src/capabilities.rs:388`). One reader, `nvs debug list`, decides what runs.

**A taken port names the service on it.** When `nvs debug` cannot bind (`listen.rs:186`) and an entry
lists that address, the error names its project and data folder, and says to stop it or set
`[debug] listen`.

**Trade-offs.**

- *Security:* entries hold no token, the folder is the account's alone, a token is sent only to a
  link that is loopback or whose certificate verifies, and the webview's frame policy is unchanged.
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

**Lanes.** Stages 1 and 2 share `crates/nvs-cli/src/debug/listen.rs`, `link.rs` and
`crates/nvs-cli/tests/debug_viewer.rs`, so they run in order. Stage 3 needs stage 1's
`nvs debug list --json`. The goal touches no file of the goals before it on the chain.

## Stages

### 1. every running nvs debug writes an entry, and nvs debug list names each with a checked link

**Does:** § *Each service writes one entry while it runs* and § *`nvs debug list` is the one reader*.

- [ ] `crates/nvs-config/src/viewer.rs:1`: the entry type, its path under `user_cache()`, write,
  delete and the read that deletes an entry whose lock is free. The module doc says what an entry
  holds, that it holds no token, and what it spends. `rule:testing/nvs-debug-is-the-service-and-a-development-server-starts-it`.
- [ ] `crates/nvs-cli/src/debug.rs:200`: the service writes its entry once its listener is bound, and
  deletes it on a clean exit. `crates/nvs-cli/src/debug/listen.rs:186`: a failed bind names the
  service an entry lists at that address.
- [ ] `crates/nvs-cli/src/debug/listen.rs:900`: `GET /api/service` behind the token answers `data`
  and `project`.
- [ ] `crates/nvs-cli/src/debug/list.rs:1`: `nvs debug list` and `--json`, with the check of each
  link. Its help text follows AGENTS.md § *Text an end user reads*. Then `cargo build` and
  `cargo clippy --all-targets -- -D warnings`.
- [ ] `crates/nvs-cli/tests/debug_viewer.rs:628`: the three tests of the `services` check, each with
  its own `user_cache` folder through the environment. The killed case kills the service and checks
  that the next list deletes its entry. Then `cargo test --test debug_viewer list` once.
- [ ] `docs/rules/testing/nvs-debug-is-the-service-and-a-development-server-starts-it.md:6`: a
  paragraph on the entry, its liveness and `nvs debug list`.

### 2. [debug] url names the address a browser uses, and nvs debug list checks the one the project's configuration names

**Does:** § *`[debug] url` is the address a browser opens*.

- [ ] `crates/nvs-config/src/default.toml:464`: `url` under `[debug]`, commented, with a two-line
  comment and a container example. `crates/nvs-config/src/directive.rs:228`: its directive, restart
  required. Its validation: one absolute `http` or `https` URL with no path, query or fragment.
- [ ] `crates/nvs-config/src/viewer.rs:31`: `links` takes the URL when it is set.
  `crates/nvs-cli/src/debug/listen.rs:198` and `crates/nvs-cli/src/debug/link.rs:96` pass it, and
  the entry carries it.
- [ ] `crates/nvs-cli/src/debug/listen.rs:996` and `:1010`: `admits_host` and `is_own_origin` admit
  the URL's host and origin.
- [ ] `crates/nvs-cli/src/debug/list.rs:1`: the working directory's `url`, checked per § *TLS on that
  check*, listed with `source: "config"`. Then `cargo build` and
  `cargo clippy --all-targets -- -D warnings`.
- [ ] `crates/nvs-cli/tests/debug_viewer.rs:759`: the three tests of the `public-url` check. The
  config case starts a service on one port and names it through `url` on the address a test
  forwarder listens on. Then `cargo test --test debug_viewer url` once.
- [ ] `docs/rules/testing/the-viewer-shows-the-stream-and-hands-off-every-artifact.md:146`: the
  paragraph *Off loopback, `nvs debug` secures itself* names `url`, and the `Host` and `Origin`
  paragraph at line 187 says what it admits.

### 3. the extension opens a listed viewer from a button, the status bar or a pasted link, and the language server request is gone

**Does:** § *What the button does, in this order*, § *The status bar item* and § *`nvs/debugViewer`
is deleted*.

- [ ] `editors/vscode/src/debugviewer.ts:130`: `ask` runs `nvs debug list --json` through `runnable()`
  and `withData` (`editors/vscode/src/format.ts:168` shows the shape), and the choice of § *What the
  button does* replaces it. `offerStart` (`debugviewer.ts:147`) waits on the list naming a service in
  the workspace. The module doc is rewritten.
- [ ] `editors/vscode/src/debugviewer.ts:70`: *Paste the viewer's link* and `SecretStorage`, and the
  status bar item. `editors/vscode/package.json:348`: the `editor/title` entry stays.
  `editors/vscode/package.json:231`: the setting's description says the status bar item runs it too.
- [ ] `editors/vscode/test/debugviewer/page.test.ts:1`: a picker suite beside it for the choice, over
  listed services: one of the workspace, one elsewhere, several, none, and a `config` source.
- [ ] `editors/vscode/test/host/debugviewer.test.ts:1`: the service is found through
  `nvs debug list`, with a service started from another data folder than the extension's copy.
- [ ] `crates/nvs-lsp/src/debug_viewer.rs:1` is deleted, with its dispatch and
  `crates/nvs-lsp/src/capabilities.rs:388`. `crates/nvs-lsp/tests/handshake.rs:627` becomes
  `the_request_set_has_no_debug_viewer_request`. Then `cargo build`,
  `cargo clippy --all-targets -- -D warnings` and `cargo test --test handshake debug_viewer` once.
- [ ] `docs/rules/ide/the-debug-viewer-opens-from-one-button.md:1`: rewritten to this stage. The
  language server paragraph at line 19 goes. The data folder paragraph at line 26 says that the list
  finds a service of any data folder. `docs/rules/ide/the-request-set-is-closed.md:97` and `:220`:
  seven requests.

### 4. the website and the feature proofs are paid

**Does:** what the goal owes the website and the feature proofs.

- [ ] `website/src/content/docs/tools/debug-viewer/index.mdx:19`: § *Start the viewer* names
  `nvs debug list`. `:545`: a container paragraph says to set `[debug] url` to the address the browser
  uses. Reread and stamp (`bun nv site --stamp`).
- [ ] `website/src/content/docs/tools/editor/index.mdx:512`: § *The debug viewer in the editor*
  names the status bar item, the quick pick and the pasted link. `:595`: the command table. Reread
  and stamp.
- [ ] `website/src/data/changes.json:1`: a `new` entry for `nvs debug list`, a `new` entry for
  `[debug] url` and a `changed` entry for the editor's *Open Debug Viewer*.
- [ ] `bun nv proofs --owed --goal viewer-finds-services` names nothing.

### 5. the goal is verified once, and every failure is fixed

- [ ] Run the check the pack names for this stage. At a full gate it is `looper verify`, and at a close a build and this goal's tests, by name.
- [ ] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test. Then run it once more, and it is green.

## Handoff

### State

Written on 2026-12-15 from the user's report of the three faults in § *Why*. Nothing is built.

### Next

Stage 1, all six items in order, from `crates/nvs-config/src/viewer.rs:1`.

### Backlog
