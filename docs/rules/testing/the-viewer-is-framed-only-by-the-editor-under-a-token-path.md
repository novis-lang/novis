The debug service also serves the viewer under `/embed/<token>/`, a path that carries the token in
place of a cookie, and only a response under that path may be framed, and then only by the editor.

**A cookie cannot work in a frame.** A page framed by an editor's webview is cross-site to its frame,
so the browser neither stores nor sends the viewer's `SameSite=Strict` cookie there
(`rule:testing/the-viewer-shows-the-stream-and-hands-off-every-artifact`). The token therefore travels
in the path. The service serves the page, the two bundled files and the whole API under
`/embed/<token>/` as it serves them at the root, compares the token in constant time, and sets and
reads no cookie under that prefix. A wrong or missing token is `401`, as at the root.

**Two `frame-ancestors` values.** A response under the prefix carries `frame-ancestors
vscode-webview: vscode-file://vscode-app`. Every other response keeps `frame-ancestors 'none'`.
A browser checks every ancestor of a frame, and the desktop editor's own window, around its
webview, is `vscode-file://vscode-app`. With `vscode-webview:` alone the panel's frame is blocked.
No web page has either origin, so only the editor frames the viewer. Every other header the root
sends is sent under the prefix too, and an `Origin` there must be the listener's own or absent, as
at the root.

**The page finds its base path itself.** It reads the prefix from `location.pathname`, and the
router, every fetch and the event stream put it in front of each path, so one bundle serves both.
`Referrer-Policy: no-referrer` keeps the path out of every request the page makes, and the listener
writes no path to a log. The service's page names its two files under the prefix. A link a view
builds has no prefix: the router adds it to what enters the address bar and removes it from what
it reads. So, embedded, a click on a viewer link moves inside the page even with a modifier held,
because a new window would open the path without the prefix. Declined: the prefix in every link a
view builds, which is one more thing for every future view to remember.

**Embedded, the page and its frame exchange three messages and nothing else.**

| Message | From | Checked by |
|---|---|---|
| `{type: "open", file, line, column}` | the page, in place of following an editor link, and only when its base path is the embed prefix | the extension host opens the file only when it exists under a workspace folder, after the viewer's path mappings, and runs nothing |
| `{type: "theme", value}` | the panel, when the editor's theme changes | the page takes it only from `window.parent` with a `vscode-webview:` origin |
| `{type: "go", path}` | the panel, when a command opens a path in an open panel | the page takes it only from `window.parent` with a `vscode-webview:` origin, and only for a path its router reads |

The panel takes a message only from the frame's origin. The page sends `open` only to a
`vscode-webview:` origin: the one the panel's first accepted message came from, or else the frame's
ancestor in `location.ancestorOrigins`. With neither, a click sends nothing. So the panel sends its
theme once the frame has loaded. Embedded, every source site is a link, because the editor is there
to open it whatever the editor settings say.

**`nvs debug link` prints the link and starts nothing.** It reads `[debug] listen` and the token
file as the service does, prints the link with `?token=`, and says on standard error when no service
holds `debug/service.lock` or when `[debug] store` is off. `--json` prints `url`, `embed`,
`running` and `recording`. A missing token file is created exactly as the service creates it, so the
link is the one the next service accepts. `--listen` names the address a service was started with,
as `nvs debug --listen` does, and a port of `0` is an error, because no link exists before the
service picks its port. Whether a service runs is learned by taking the lock and letting it go at
once. A service starting in that instant would find it taken, so the service tries its lock five
times, 20 ms apart, before it says another one runs.

**Every sign-in is logged.** A request at the root whose `?token=` is accepted and sets the cookie is
a sign-in. The service writes it to the spool as a server `log` line from the `viewer` source, with
its time, the client's IP address and its `User-Agent` cut to 256 bytes, and never the token
(`crates/nvs-cli/src/debug/secure.rs`). `nvs debug` opens the spool for its own lines at start,
whatever `[debug] store` says, because it reads that spool already. `GET /api/sign-ins` lists the
newest 50, and the Settings page draws them, so a developer sees a sign-in that was not theirs. A
request under `/embed/<token>/` sets no cookie and is not a sign-in: the editor's frame presents the
token on every request. One token file is shared by every developer of the local viewer, so the
address and the browser are what tell two sign-ins apart.

- **Spends:** the token is in the frame's URL, where the page's own script can read it. That script
  can already read everything the token opens. One prefix test per viewer request. Per sign-in, one
  small sealed spool file and one `logs` row, gone with the index's window.

**Declined:**
- **A `SameSite=None` cookie.** It sends the token's cookie with a request from every site on the
  machine.
- **VS Code's Simple Browser.** It cannot pass a click back to the editor, and its frame is cross-site
  too.
- **Passing the API through the extension host.** It is a second transport to keep correct, beside
  the one the browser already uses.
