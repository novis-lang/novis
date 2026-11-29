// The surfaces this extension puts in an editor, asserted in a real one: the status item, the Tasks
// and the Problems panel behind them, the AST panel, the concealment of a `secret`, the
// completion offered in an `nvs.toml`, and a debug session stopped at a breakpoint.
//
// None of them can be observed anywhere else. A `LanguageStatusItem` and a decoration are sinks —
// `setDecorations` takes ranges and hands none back — which is why `activate` returns the read-only
// reading `src/surface.ts` defines and this suite reads it here rather than inferring it from a
// screenshot. Everything else is the editor's own API: `languages.getDiagnostics` for what reached the
// Problems panel, the tree provider for what the panel is showing.
//
// This file runs after `colour.test.ts` — Mocha loads the directory sorted — and that matters: the
// profile starts with `nvs.lsp.enable` false and the colour tier's third test is what turns it on, so a
// server is answering by the time the first test below reads the status item.

import * as assert from "node:assert/strict";
import * as vscode from "vscode";

import { Drawn, Surface } from "../../src/surface";
import { fixture, ID, open, until } from "./editor";

/** One of `secrets.nvs`'s two literals, which is how a concealed range is told from its neighbour. */
const FIRST = "sk-live-7c9f4d2b8a1e";
const SECOND = "correct horse battery staple";

/**
 * What the status item says right now, for a wait that is about to give up on it.
 *
 * Every state the client can be in is a sentence in this one place -- a binary it could not find, a
 * copy that would not start, a server outside its series -- so a timeout that reports it names the
 * reason rather than leaving a ledger with a deadline and nothing else.
 */
function said(reading: Surface): string {
  return reading.status === undefined
    ? "the status item was never created"
    : `${reading.status.text} -- ${reading.status.detail}`;
}

/** Where each range sits, as `line:from-to` -- the positions and never the bytes under them. */
function placed(ranges: readonly vscode.Range[]): string {
  return ranges.map((range) => `${range.start.line}:${range.start.character}-${range.end.character}`).join(" ");
}

/** The extension itself, for the version it was built with. */
function extension(): vscode.Extension<Surface> {
  const found = vscode.extensions.getExtension<Surface>(ID);
  assert.ok(found, `${ID} is not installed in this editor`);
  return found;
}

/**
 * What the client says about itself right now.
 *
 * `activate` answers the already-activated extension's exports, so this is the reading and not a
 * second activation; asking through it rather than through `exports` is what makes a test that runs
 * first still get one.
 */
async function surface(): Promise<Surface> {
  return extension().activate();
}

/** What was last drawn on the editor showing `document`, if anything has been drawn there yet. */
function drawn(reading: Surface, document: vscode.TextDocument): Drawn | undefined {
  return reading.drawn.find((editor) => editor.document === document.uri.toString());
}

/** The text under each range, which is what an assertion about a concealed range is really about. */
function covered(document: vscode.TextDocument, ranges: readonly vscode.Range[]): string[] {
  return ranges.map((range) => document.getText(range));
}

describe("the surfaces", () => {
  it("shows the server's health and version in the status item", async () => {
    await open("app.nvs");
    const reading = await surface();

    // The item carries one state word and one version, and both are the point: a client that spawned
    // nothing and a client answering are two different sentences in the same place
    // (`rule:ide/the-extension-builds-no-ui-the-editor-already-has`).
    const status = await until("the status item naming a running server", async () =>
      reading.status?.text.includes("lsp") === true ? reading.status : undefined, () => said(reading));
    assert.equal(status.severity, vscode.LanguageStatusSeverity.Information,
                 `the status item says ${status.text}`);
    const version = /nvs lsp (\d+)\.(\d+)\.\d+/.exec(status.text);
    assert.ok(version, `the status item says ${status.text}, which names no server version`);

    // The series is the client's own, because a server outside it is refused at `initialize` and
    // never reaches this state (`rule:ide/the-extension-refuses-a-binary-it-does-not-understand`).
    // So this asserts what the number *is*, not merely that there is one.
    const ours = String(extension().packageJSON.version).split(".");
    assert.deepEqual([version[1], version[2]], [ours[0], ours[1]],
                     `${status.text} is outside this client's ${ours[0]}.${ours[1]} series`);
  });

  it("restarts a server that is answering, and the new one answers with its commands", async () => {
    // A rebuilt binary and a changed setting both restart a running server. Every other restart in
    // this suite goes through `nvs.lsp.enable` false first, so it never starts a client while one is
    // running. The server declares refactoring commands, and each client registers them with VS Code,
    // which throws on an id that is already registered: a new client started beside the old one fails.
    await open("app.nvs");
    const reading = await surface();
    await until("the status item naming a running server", async () =>
      reading.status?.text.includes("nvs lsp") === true ? true : undefined, () => said(reading));

    // The command resolves once the restart has finished, whatever it came to.
    await vscode.commands.executeCommand("nvs.restartServer");
    assert.ok(reading.status?.text.includes("nvs lsp") === true, `after a restart, ${said(reading)}`);
    assert.equal(reading.status?.severity, vscode.LanguageStatusSeverity.Information, said(reading));
    const registered = await vscode.commands.getCommands(true);
    assert.ok(registered.includes("nvs.changeParameters"),
              "the restarted client did not register the server's nvs.changeParameters command");
  });

  it("runs nvs run as a task whose failure reaches the Problems panel", async () => {
    const document = await open("broken.nvs");

    // The server is withheld for this one, and that is the whole shape of the test: it publishes a
    // diagnostic for this file too, with the same `source` and the same code, so a Problems entry
    // while it is running says nothing about the Task. With it off, the only thing that can put one
    // there is the `$nvs` problemMatcher reading the task's output
    // (`rule:ide/tasks-carry-a-problem-matcher`).
    //
    // Both waits are load-bearing. The server is given until it has published for this file before it
    // is stopped, and stopping is given until what it published is gone: a stop that is still in
    // flight when the task runs would put its diagnostic beside the matcher's and the count below
    // would be reading two producers again.
    await until("the server publishing for a file that does not compile", async () =>
      vscode.languages.getDiagnostics(document.uri).length > 0 ? true : undefined);
    await vscode.workspace.getConfiguration().update("nvs.lsp.enable", false, vscode.ConfigurationTarget.Global);
    try {
      await until("the server's own diagnostics clearing", async () =>
        vscode.languages.getDiagnostics(document.uri).length === 0 ? true : undefined);

      const ended = new Promise<number | undefined>((resolve) => {
        const listening = vscode.tasks.onDidEndTaskProcess((event) => {
          if (event.execution.task.definition.type === "nvs") {
            listening.dispose();
            resolve(event.exitCode);
          }
        });
      });
      await vscode.commands.executeCommand("nvs.run");
      assert.notEqual(await ended, 0, "nvs run over a file that does not compile exited 0");

      const problems = await until("the problemMatcher publishing a diagnostic", async () => {
        const found = vscode.languages.getDiagnostics(document.uri);
        return found.length > 0 ? found : undefined;
      });
      assert.equal(problems.length, 1, `${problems.length} entries for a run with one error in it`);
      assert.equal(problems[0].code, "E0301");
      assert.equal(problems[0].severity, vscode.DiagnosticSeverity.Error);
      assert.match(problems[0].message, /\$missing/);
      // The matcher's second pattern is what carries the position, so this is the line the `-->`
      // named and not the line the first pattern matched on.
      assert.equal(document.lineAt(problems[0].range.start.line).text.includes("$missing"), true,
                   `the entry points at line ${problems[0].range.start.line + 1}, which is not the one with $missing on it`);
    } finally {
      await vscode.workspace.getConfiguration().update("nvs.lsp.enable", true, vscode.ConfigurationTarget.Global);
    }
  });

  it("renders the AST panel for a file that does not compile", async () => {
    const document = await open("broken.nvs");
    // The panel is off by default, and with it off the command only offers to turn it on.
    await vscode.workspace.getConfiguration().update("nvs.ast.enable", true, vscode.ConfigurationTarget.Global);
    try {
      await vscode.commands.executeCommand("nvs.showAst");
      const reading = await surface();

      // `nvs ast --json` is resilient by default and prints the tree it recovered whatever the
      // parser reported, which is the whole reason the panel is worth opening on this file at all
      // (`rule:ide/the-ast-panel-shells-out-to-the-cli`). A stump would satisfy "a tree appeared",
      // so what is asserted is the recovered statements themselves.
      const roots = await until("the AST panel drawing a tree", async () => {
        const tree = await reading.ast.getChildren(undefined);
        return tree !== null && tree !== undefined && tree.length > 0 ? tree : undefined;
      });
      assert.deepEqual(roots.map((node) => node.kind), ["File"]);

      const statements = await reading.ast.getChildren(roots[0]);
      assert.ok(statements, "the file node has no children");
      const kinds = statements.map((node) => node.kind);
      assert.ok(kinds.includes("LocalDecl"), `the declaration is missing from [${kinds.join(", ")}]`);

      // The node the error is about is there too, and it covers the text the diagnostic named.
      // The fixture is ASCII, so a byte span and a UTF-16 index are the same number here.
      const text = document.getText();
      const echo = statements.find((node) => node.kind === "Echo");
      assert.ok(echo, `no Echo statement in [${kinds.join(", ")}]`);
      assert.match(text.slice(echo.span[0], echo.span[1]), /\$missing/);
    } finally {
      await vscode.workspace.getConfiguration().update("nvs.ast.enable", undefined, vscode.ConfigurationTarget.Global);
    }
  });

  it("conceals both secrets on open and reveals exactly one", async () => {
    // The server is answering before the file is opened, on purpose: the test above restarts it,
    // and a file opened against a running client is the order a user gets. It is also the order
    // that once turned on which of the redaction ask and the client's own `didOpen` reached the
    // server first, since the server answers `[]` for a document it has nothing open for and that
    // answer is held; `src/redactions.ts` § `opened` is what settled it. So this waits for a state
    // the run is in rather than for a head start it needs.
    const reading = await surface();
    await until("the status item naming a running server", async () =>
      reading.status?.text.includes("lsp") === true ? true : undefined, () => said(reading));
    const document = await open("secrets.nvs");

    // Two literals, because one proves nothing: a reveal that uncovered the document would pass a
    // single-secret file (`rule:ide/reveal-is-explicit-and-window-local`). The ranges are the
    // server's answer, and this client knows nothing about which bytes are a credential
    // (`rule:ide/redaction-ranges-come-from-the-server`).
    const both = await until("both secret literals concealed", async () => {
      const editor = drawn(reading, document);
      return editor !== undefined && editor.concealed.length === 2 ? editor : undefined;
    }, () => {
      const editor = drawn(reading, document);
      const status = reading.status?.text ?? "no status item";
      return editor === undefined
        ? `nothing drawn on the editor showing secrets.nvs, and the status item says "${status}"`
        : `${editor.concealed.length} range(s) concealed at ${placed(editor.concealed) || "none"}, `
          + `${editor.marked.length} marked, and the status item says "${status}"`;
    });
    const texts = covered(document, both.concealed);
    assert.ok(texts.some((held) => held.includes(FIRST)), `the concealed ranges are ${texts.join(" | ")}`);
    assert.ok(texts.some((held) => held.includes(SECOND)), `the concealed ranges are ${texts.join(" | ")}`);

    const first = both.concealed.find((range) => document.getText(range).includes(FIRST));
    assert.ok(first, "the first literal is not concealed");
    await vscode.commands.executeCommand("nvs.revealSecret", {
      uri: document.uri.toString(),
      line: first.start.line,
      character: first.start.character,
    });

    const after = drawn(await surface(), document);
    assert.ok(after, "nothing is drawn on the editor that was drawn on a moment ago");
    const left = covered(document, after.concealed);
    assert.equal(left.length, 1, `${left.length} ranges left concealed: ${left.join(" | ")}`);
    assert.ok(left[0].includes(SECOND), `the range left concealed is ${left[0]}`);
  });

  it("completes an nvs.toml's keys from the server and leaves the file's language alone", async () => {
    // The one provider outside the `nvs` language (`rule:ide/the-extension-claims-nvs-only`). The
    // file is written here rather than shipped in the fixture, because a workspace holding one
    // activates the extension at start, and `colour.test.ts` needs it asleep until a `.nvs` opens.
    const reading = await surface();
    await until("the status item naming a running server", async () =>
      reading.status?.text.includes("lsp") === true ? true : undefined, () => said(reading));
    const uri = fixture("nvs.toml");
    await vscode.workspace.fs.writeFile(uri, new TextEncoder().encode("[limits]\nmemory = \"1G\"\n\n"));
    try {
      const document = await vscode.workspace.openTextDocument(uri);
      assert.notEqual(document.languageId, "nvs", "an nvs.toml was given the nvs language");
      const labels = await until("the keys of [limits] offered", async () => {
        const list = await vscode.commands.executeCommand<vscode.CompletionList>(
          "vscode.executeCompletionItemProvider", uri, new vscode.Position(2, 0));
        const found = list.items.map((item) => typeof item.label === "string" ? item.label : item.label.label);
        return found.includes("cpu_time") ? found : undefined;
      });
      // A key the section already sets is not offered a second time.
      assert.ok(!labels.includes("memory"), `memory is offered again: ${labels.join(", ")}`);
    } finally {
      await vscode.workspace.fs.delete(uri);
    }
  });

  it("decorates nothing for tainted at the default setting", async () => {
    const document = await open("secrets.nvs");
    assert.equal(vscode.workspace.getConfiguration("nvs").get<string>("taint.mark"), "off",
                 "the profile asks for a taint marker, so this is not the default state");

    // The fixture carries a `tainted` declaration, so the emptiness below is a decision rather than
    // an accident of there being nothing to mark: teaching does not get to write into the user's
    // editor by default (`rule:ide/tainted-has-no-default-decoration`).
    assert.match(document.getText(), /tainted string \$submitted/);
    const editor = drawn(await surface(), document);
    assert.ok(editor, "nothing is drawn on the editor showing the fixture");
    assert.deepEqual(covered(document, editor.marked), [],
                     "a taint decoration was handed a range at the default setting");
  });

  it("offers the download from the status item when no nvs is found", async () => {
    await open("app.nvs");
    const reading = await surface();

    // All three candidates are taken away: `nvs.path` names a file that is not there, `PATH` is
    // empty, and the throwaway profile has never installed a copy. The extension runs in this
    // process and reads `process.env.PATH` at every lookup, so emptying it here is the same as a
    // machine with no `nvs` on it (`rule:ide/the-extension-guides-an-install-and-never-bundles-one`).
    const settings = vscode.workspace.getConfiguration();
    const named = settings.inspect<string>("nvs.path")?.globalValue;
    const path = process.env.PATH;
    process.env.PATH = "";
    try {
      const missing = vscode.Uri.joinPath(fixture("."), "missing", "nvs").fsPath;
      await settings.update("nvs.path", missing, vscode.ConfigurationTarget.Global);
      const status = await until("the status item offering the download", async () =>
        reading.status?.command === "nvs.downloadBinary" ? reading.status : undefined, () => said(reading));
      assert.equal(status.severity, vscode.LanguageStatusSeverity.Error, `the status item says ${status.text}`);
      assert.match(status.detail, /Novis: Download nvs/);
    } finally {
      process.env.PATH = path;
      await settings.update("nvs.path", named, vscode.ConfigurationTarget.Global);
    }

    // The server comes back once the binary is found again, and a click is a restart again.
    const back = await until("the status item naming a running server", async () =>
      reading.status?.text.includes("lsp") === true ? reading.status : undefined, () => said(reading));
    assert.equal(back.command, "nvs.restartServer");
  });

  it("stops at a breakpoint set through the editor and shows the frame's variables", async () => {
    const document = await open("app.nvs");
    // `echo $total` is the file's last statement, so `$total` and the `secret` `$password` are set.
    const line = document.getText().split(/\r?\n/).findIndex((text) => text.startsWith("echo $total"));
    assert.ok(line >= 0, "the fixture has no `echo $total` line");
    const breakpoint = new vscode.SourceBreakpoint(new vscode.Location(document.uri, new vscode.Position(line, 0)));

    // The tracker sees what the adapter writes, so the stop is an event this test waits on and not
    // a poll of the call stack view.
    let stoppedThread: number | undefined;
    let ended = false;
    const tracking = vscode.debug.registerDebugAdapterTrackerFactory("nvs", {
      createDebugAdapterTracker: () => ({
        onDidSendMessage: (message: { type?: string; event?: string; body?: { threadId?: number } }) => {
          if (message.type === "event" && message.event === "stopped") {
            stoppedThread = message.body?.threadId;
          }
        },
      }),
    });
    const ending = vscode.debug.onDidTerminateDebugSession((session) => {
      ended ||= session.type === "nvs";
    });
    vscode.debug.addBreakpoints([breakpoint]);
    try {
      const started = await vscode.debug.startDebugging(vscode.workspace.workspaceFolders?.[0], {
        type: "nvs",
        request: "launch",
        name: "app.nvs",
        program: document.uri.fsPath,
      });
      assert.ok(started, "the nvs debug session did not start");
      const thread = await until("a stop at the breakpoint", async () => stoppedThread);
      const session = vscode.debug.activeDebugSession;
      assert.ok(session !== undefined && session.type === "nvs", "no nvs debug session is active");

      const trace = await session.customRequest("stackTrace", { threadId: thread });
      const frame = trace.stackFrames[0];
      assert.equal(frame.line, line + 1);
      assert.equal(vscode.Uri.file(frame.source.path).fsPath.toLowerCase(), document.uri.fsPath.toLowerCase());
      const scopes = await session.customRequest("scopes", { frameId: frame.id });
      const variables = await session.customRequest("variables", {
        variablesReference: scopes.scopes[0].variablesReference,
      });
      const shown = new Map<string, string>(
        variables.variables.map((variable: { name: string; value: string }) => [variable.name, variable.value]));
      assert.equal(shown.get("$total"), "10");
      assert.ok(shown.has("$password"), `the frame lists no $password: ${[...shown.keys()].join(", ")}`);
      assert.ok(!shown.get("$password")?.includes(SECOND), "the secret's text reached the variables pane");

      await session.customRequest("continue", { threadId: thread });
      await until("the debug session ending", async () => ended ? true : undefined);
    } finally {
      vscode.debug.removeBreakpoints([breakpoint]);
      tracking.dispose();
      ending.dispose();
    }
  });
});
