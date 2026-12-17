The VS Code extension opens the debug viewer of a running `nvs debug` with one button or its status bar
item, in a panel of the editor or in the developer's browser, and the panel is a frame around the
viewer the service already serves.

**Two commands, one setting and one status bar item.** `nvs.openDebugViewer` (*Open Debug Viewer*) and
`nvs.openDebugViewerInBrowser` (*Open Debug Viewer in Browser*), and `nvs.debugViewer.openIn`,
`editor` by default or `browser`, which decides what the button does. The button is the first command
in `editor/title` for an `nvs` or `nvst` document and for `nvs.toml`, with the `pulse` icon. A
`StatusBarItem`, `$(pulse) Debug`, is shown while the extension is active and runs
`nvs.openDebugViewer`, so the viewer opens with no Novis file open. It shows no state, so nothing
polls; the status bar is the editor's own place for a workspace's service
(`rule:ide/the-extension-builds-no-ui-the-editor-already-has`). A second click reveals the open panel
rather than opening another.

**The panel is a frame.** It is one webview, `nvs.debugViewer`, whose page is one `<iframe>` of the
embed link and one nonce script that passes the three messages of
`rule:testing/the-viewer-is-framed-only-by-the-editor-under-a-token-path`. Its content security policy
admits that one frame source and that one script, and nothing may connect. The panel draws nothing of
its own (`rule:ide/the-extension-builds-no-ui-the-editor-already-has`). A file:line clicked in the
panel arrives as `open`, and the extension opens it in the editor when the file exists under a
workspace folder. A command that opens a path in the viewer, such as a lens, sends `go` to an open
panel, so no second tab opens.

**The extension learns what runs from `nvs debug list --json`,** run through `runnable()` in the first
workspace folder, so no document and no language server is involved. The list names every running
service of the user, of any data folder, each with a link its service admitted
(`rule:testing/nvs-debug-is-the-service-and-a-development-server-starts-it`). `src/debugpick.ts`
chooses, in this order: a service whose project folder is a workspace folder or inside one, or whose
`source` is `config`, opens when it is the only one; with none of the workspace and one listed, that one
opens; otherwise a quick pick lists every row, those of the workspace first and the one last opened in
this window, kept in `workspaceState`, first of all, with *Start nvs debug in this workspace* last. A
row with no embed link, such as a `config` row whose certificate did not verify, opens in the browser.
The browser command passes the link through `vscode.env.asExternalUri`, so a remote window opens the
forwarded address.

**With nothing listed**, the command offers *Start nvs debug*, which runs `nvs debug` as a task of the
`nvs` task type and lists again until a service of the workspace is listed, and *Paste the viewer's
link*. A pasted link is the one `nvs debug` printed, `?token=` included, and is kept in
`SecretStorage` per workspace because it has the token. A kept link is offered in the quick pick and
deleted when its viewer answers `401`. `nvs debug` itself prints the note that `[debug] store` is off,
so the extension does not repeat it.

**The host test opens the panel against a running service.** `test/host/debugviewer.test.ts` starts
`nvs debug` with a data folder that is not the extension's, runs the command, and waits for one webview
of type `nvs.debugViewer`; a second run opens no other. If VS Code stops drawing an `http://127.0.0.1`
frame in a webview, the panel is dropped, both commands open the browser, and this rule says so. The
choice is `test/debugviewer/pick.test.ts`'s, over one service of the workspace, one elsewhere,
several, none, a `config` row and a pasted link.

- **Memory:** one webview per window while the panel is open, holding a frame of the viewer. The
  viewer's own memory is the browser's, as in a tab.
- **Latency:** one `nvs debug list` process per click, which waits at most two seconds per service it
  checks. Nothing runs while the editor is idle.

**Declined:**
- **A viewer drawn by the extension.** It would be a second copy of the viewer to keep equal to the
  first.
- **A second button for the browser.** The setting decides what the one button does, and the browser
  command is in the command palette.
- **Starting the service without asking.** A service binds a port and reads the spool, and the
  developer chooses when that happens.
- **Asking the language server for the link (`nvs/debugViewer`).** The server knows only its own data
  folder, so it found no service of another data folder or in a container, and the button needed a
  Novis file open. `nvs debug list` is the one reader that decides what runs.
- **A status bar item that shows whether a service runs.** It needs polling or a watcher on the
  entries folder, for a state the click already finds.
