// The debug viewer button, in a real editor: `nvs.openDebugViewer` runs `nvs debug list`, finds the
// running `nvs debug` of the workspace, and opens the panel that frames the viewer
// (`rule:ide/the-debug-viewer-opens-from-one-button`).
//
// What the headless suite cannot see is the whole path at once: the extension's copy listing every
// service of the user, the entry a service writes, the link `nvs debug list` checks, and the editor
// opening a webview of the panel's type. The service runs with another data folder than the one the
// extension's copy is told with `--data`, so the panel opens only when the list finds a service of
// any data folder.
//
// The extension host cannot see inside the frame, so this suite does not show that the viewer
// loads in it. `an_editor_frames_the_page_under_the_token_path_and_nothing_else` in
// `crates/nvs-cli/tests/debug_viewer.rs` pins the `frame-ancestors` that lets it load. When the
// frame is blocked, the editor's log names the embed link with `ERR_BLOCKED_BY_RESPONSE`.
//
// The service is started by this file in the workspace copy, with a data folder of its own, and
// stopped in `after`, which waits for it to exit before it deletes its data folder. The suite waits on the line the service prints when it is ready, never on a
// time. The entry is written before that line is printed.

import * as assert from "node:assert/strict";
import { ChildProcess, spawn } from "node:child_process";
import { rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:net";
import { join } from "node:path";
import * as vscode from "vscode";

import { until } from "./editor";

/** The webview type of the panel, as `src/debugviewer.ts` names it. */
const PANEL = "nvs.debugViewer";

/** The line `nvs debug` prints on standard error once it listens (`crates/nvs-cli/src/debug.rs`). */
const READY = "the debug viewer is at ";

/** A loopback port nothing listens on at this moment. */
function freePort(): Promise<number> {
  return new Promise((resolve, reject) => {
    const probe = createServer();
    probe.once("error", reject);
    probe.listen(0, "127.0.0.1", () => {
      const address = probe.address();
      const port = typeof address === "object" && address !== null ? address.port : 0;
      probe.close(() => resolve(port));
    });
  });
}

/** Start `nvs --data <data> debug` in `cwd`, and wait for the line that says it listens. */
function start(nvs: string, data: string, cwd: string): Promise<ChildProcess> {
  const child = spawn(nvs, ["--data", data, "debug"], { cwd, env: { ...process.env, NO_COLOR: "1" } });
  return new Promise((resolve, reject) => {
    let printed = "";
    child.stderr?.setEncoding("utf8");
    child.stderr?.on("data", (chunk: string) => {
      printed += chunk;
      if (printed.includes(READY)) {
        resolve(child);
      }
    });
    child.once("error", reject);
    child.once("exit", (code) => reject(new Error(`nvs debug exited with ${code} before it listened: ${printed}`)));
  });
}

/** The tab of an open debug viewer panel, or nothing when none is open. */
function panelTab(): vscode.Tab | undefined {
  for (const group of vscode.window.tabGroups.all) {
    for (const tab of group.tabs) {
      // The editor puts its own prefix in front of an extension's view type.
      if (tab.input instanceof vscode.TabInputWebview && tab.input.viewType.endsWith(PANEL)) {
        return tab;
      }
    }
  }
  return undefined;
}

/** Every tab's label, for a failure that has to say what was open instead. */
function tabs(): string {
  return vscode.window.tabGroups.all.flatMap((group) => group.tabs.map((tab) => tab.label)).join(", ") || "no tab";
}

describe("the debug viewer button", () => {
  let service: ChildProcess | undefined;
  let config: string | undefined;
  let data: string | undefined;

  before(async function () {
    const nvs = process.env.NVS_HOST_NVS ?? "";
    if (nvs === "") {
      // `scripts/host.mjs` found no built binary, and a service cannot be started without one.
      this.skip();
    }
    const folder = vscode.workspace.workspaceFolders?.[0]?.uri.fsPath;
    assert.ok(folder !== undefined, "the fixture copy is the whole workspace");
    config = join(folder, "nvs.toml");
    writeFileSync(config, `[debug]\nlisten = "127.0.0.1:${await freePort()}"\n`);
    // A data folder that is not the extension's, so only the list can find this service.
    data = join(folder, ".debug-data");
    service = await start(nvs, data, folder);
  });

  after(async () => {
    // Windows deletes no file a running process has open, so the data folder is removed only once
    // the service has exited.
    if (service !== undefined && service.exitCode === null && service.signalCode === null) {
      const exited = new Promise<void>((resolve) => service?.once("exit", () => resolve()));
      service.kill();
      await exited;
    }
    if (config !== undefined) {
      rmSync(config, { force: true });
    }
    if (data !== undefined) {
      rmSync(data, { recursive: true, force: true });
    }
    await vscode.commands.executeCommand("workbench.action.closeAllEditors");
  });

  it("opens one panel that frames the viewer, and a second click shows the same one", async () => {
    // The command needs no language server. It is run again until a panel opens, because the
    // extension may still be activating.
    const tab = await until("a debug viewer panel", async () => {
      await vscode.commands.executeCommand("nvs.openDebugViewer");
      return panelTab();
    }, tabs);
    assert.ok(tab.input instanceof vscode.TabInputWebview);

    await vscode.commands.executeCommand("nvs.openDebugViewer");
    const open = vscode.window.tabGroups.all.flatMap((group) => group.tabs).filter((t) =>
      t.input instanceof vscode.TabInputWebview && t.input.viewType.endsWith(PANEL)
    );
    assert.equal(open.length, 1, `a second click opened another panel: ${tabs()}`);
  });
});
