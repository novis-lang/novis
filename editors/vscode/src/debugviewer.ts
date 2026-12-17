// *Open Debug Viewer* and *Open Debug Viewer in Browser*: the debug viewer a running `nvs debug`
// serves, in a panel of the editor or in the developer's browser, from one button or the status bar
// (`rule:ide/the-debug-viewer-opens-from-one-button`).
//
// **What runs is what `nvs debug list --json` lists**, run through `runnable()` in the first
// workspace folder. It lists every running service of the user, with a link it has checked, so no
// document and no language server is involved. `src/debugpick.ts` chooses the row: the one service
// of this workspace, else the one service listed, else a quick pick with the row last opened in this
// window first. `nvs.debugViewer.openIn` decides where it opens. A row with no embed link opens in
// the browser, where the developer sees the certificate warning or signs in.
//
// **A pasted link** is the link `nvs debug` printed, kept in `SecretStorage` per workspace because it
// has the token. A kept link is offered in the quick pick, and is deleted when its viewer answers
// `401`.
//
// **The status bar item** is `$(pulse) Debug`, shown while the extension is active, and runs the
// same command. It shows no state, so nothing polls.
//
// **A second click reveals the open panel**, and a command with a path, such as a recorded lens,
// sends that panel `go`, so one panel is open per window. **A file:line clicked in the panel** opens
// in the editor only when the file exists inside a workspace folder, after its links are resolved.
// Nothing here runs a command the page names.
//
// When nothing is listed, the command offers *Start nvs debug*, which runs `nvs debug` as a task of
// the `nvs` task type and then lists again until a service of this workspace is listed, and
// *Paste the viewer's link*.
//
// Spends: one webview while the panel is open, which holds a frame of the viewer, and one
// `nvs debug list` process per click.

import { execFile } from "node:child_process";
import { randomBytes } from "node:crypto";
import { realpath } from "node:fs/promises";
import { basename } from "node:path";

import {
  ColorThemeKind,
  ExtensionContext,
  QuickPickItem,
  Range,
  StatusBarAlignment,
  Uri,
  ViewColumn,
  WebviewPanel,
  commands,
  env,
  window,
  workspace,
} from "vscode";

import { runnable } from "./binary";
import { goable, opened, page, themeOf, within } from "./debugpage";
import { Listed, choose, fromLink, keyOf, parseList, serves } from "./debugpick";
import { withData } from "./shadow";
import { startDebug } from "./tasks";

/** The panel's view type. */
export const PANEL = "nvs.debugViewer";

/** The command the button runs, which a lens also runs with a path. */
export const OPEN = "nvs.openDebugViewer";

/** How long *Start nvs debug* waits for the service to be listed, and how often it lists. */
const START_WAIT_MS = 15_000;
const START_ASK_MS = 500;

/** The most output of `nvs debug list --json` that is read. */
const LIST_CEILING = 1024 * 1024;

/** The `workspaceState` key of the row last opened in this window. */
const LAST = "nvs.debugViewer.last";

/** The `SecretStorage` key prefix of the links pasted for a workspace. */
const PASTED = "nvs.debugViewer.pasted:";

let panel: WebviewPanel | undefined;
let context: ExtensionContext | undefined;

/** The panel, while it is open, for the suite that runs inside the extension host. */
export function openPanel(): WebviewPanel | undefined {
  return panel;
}

/** Registers both commands and the status bar item. */
export function install(installed: ExtensionContext): void {
  context = installed;
  const item = window.createStatusBarItem("nvs.debugViewer", StatusBarAlignment.Left, 0);
  item.name = "Novis Debug Viewer";
  item.text = "$(pulse) Debug";
  item.tooltip = "Open the debug viewer of a running nvs debug";
  item.command = OPEN;
  item.show();
  installed.subscriptions.push(
    item,
    commands.registerCommand("nvs.openDebugViewer", (path?: unknown) =>
      open(setting(), goable(path) ? path : undefined)),
    commands.registerCommand("nvs.openDebugViewerInBrowser", (path?: unknown) =>
      open("browser", goable(path) ? path : undefined)),
    window.onDidChangeActiveColorTheme((theme) => {
      void panel?.webview.postMessage({ type: "theme", value: themeOf(theme.kind) });
    }),
  );
}

/** `nvs.debugViewer.openIn`: `editor` or `browser`. */
function setting(): "editor" | "browser" {
  return workspace.getConfiguration("nvs").get<string>("debugViewer.openIn") === "browser" ? "browser" : "editor";
}

async function open(where: "editor" | "browser", path: string | undefined): Promise<void> {
  if (where === "editor" && panel !== undefined) {
    panel.reveal();
    if (path !== undefined) {
      void panel.webview.postMessage({ type: "go", path });
    }
    return;
  }
  const service = await find();
  if (service === undefined) {
    return;
  }
  await context?.workspaceState.update(LAST, keyOf(service));
  if (where === "browser" || service.embed === null) {
    const url = new URL(service.url);
    if (path !== undefined) {
      const [at = "/", query] = path.split("?", 2);
      url.pathname = at.split("#")[0] ?? "/";
      if (query !== undefined) {
        new URLSearchParams(query).forEach((value, key) => url.searchParams.set(key, value));
      }
    }
    const external = await env.asExternalUri(Uri.parse(url.toString()));
    await env.openExternal(external);
    return;
  }
  const embed = (await env.asExternalUri(Uri.parse(service.embed))).toString(true);
  show(embed, path ?? "/");
}

/** The service to open, or `undefined` after the developer closed the choice or a message said why. */
async function find(): Promise<Listed | undefined> {
  const listed = await list();
  if (listed === undefined) {
    return undefined;
  }
  const pasted = await keptLinks();
  const choice = choose(listed, pasted, folders(), context?.workspaceState.get<string>(LAST));
  if (choice.kind === "open") {
    return choice.service;
  }
  if (choice.kind === "none") {
    return offerStart();
  }
  return pick(choice.rows);
}

/** The rows `nvs debug list --json` prints, or `undefined` after a message says why there are none. */
async function list(): Promise<Listed[] | undefined> {
  const { command, data } = await runnable();
  const cwd = folders()[0];
  return new Promise((resolve) => {
    execFile(
      command,
      withData(data, ["debug", "list", "--json"]),
      { cwd, maxBuffer: LIST_CEILING, windowsHide: true },
      (failure, stdout, stderr) => {
        if (failure !== null) {
          const said = String(stderr).trim() || failure.message;
          void window.showErrorMessage(`Novis: \`nvs debug list\` failed: ${said}`);
          resolve(undefined);
          return;
        }
        resolve(parseList(String(stdout)));
      },
    );
  });
}

/** The quick pick over `rows`, with *Start nvs debug in this workspace* as its last row. */
async function pick(rows: Listed[]): Promise<Listed | undefined> {
  interface Row extends QuickPickItem {
    row?: Listed;
  }
  const start: Row = { label: "$(play) Start nvs debug in this workspace" };
  const items: Row[] = rows.map((row) => ({
    label: row.project !== null ? basename(row.project) : row.source === "pasted" ? "Pasted link" : "Configured URL",
    description: address(row),
    detail: row.project ?? undefined,
    row,
  }));
  const chosen = await window.showQuickPick([...items, start], {
    title: "Open Debug Viewer",
    placeHolder: "Choose the nvs debug to open",
  });
  if (chosen === undefined) {
    return undefined;
  }
  if (chosen === start) {
    return startAndWait();
  }
  const row = chosen.row;
  if (row?.source === "pasted" && (await refused(row))) {
    await forget(row);
    void window.showWarningMessage("Novis: the viewer did not accept the pasted link, so it was deleted. Paste a new link.");
    return undefined;
  }
  return row;
}

/** The address of `row`, without its token. */
function address(row: Listed): string {
  try {
    return new URL(row.url).origin;
  } catch {
    return "";
  }
}

/** Offers to start `nvs debug` or to paste a link, and gives the service either one finds. */
async function offerStart(): Promise<Listed | undefined> {
  const start = "Start nvs debug";
  const paste = "Paste the viewer's link";
  const chosen = await window.showInformationMessage(
    "Novis: no nvs debug is running for this workspace.",
    start,
    paste,
  );
  if (chosen === start) {
    return startAndWait();
  }
  if (chosen === paste) {
    return pasteLink();
  }
  return undefined;
}

/** Starts `nvs debug` in this workspace, and gives its service once `nvs debug list` lists it. */
async function startAndWait(): Promise<Listed | undefined> {
  const folder = folderOfActive();
  if (folder === undefined) {
    void window.showErrorMessage("Novis: `nvs debug` needs a workspace folder. Open one first.");
    return undefined;
  }
  await startDebug(folder);
  const until = Date.now() + START_WAIT_MS;
  while (Date.now() < until) {
    await new Promise((done) => setTimeout(done, START_ASK_MS));
    const listed = await list();
    if (listed === undefined) {
      return undefined;
    }
    const ours = listed.find((row) => row.checked && serves(row, [folder]));
    if (ours !== undefined) {
      return ours;
    }
  }
  void window.showErrorMessage("Novis: `nvs debug` did not start. Its terminal says why.");
  return undefined;
}

/** Asks for the link `nvs debug` printed, keeps it for this workspace, and gives its row. */
async function pasteLink(): Promise<Listed | undefined> {
  const text = await window.showInputBox({
    title: "Paste the viewer's link",
    prompt: "The link nvs debug printed, with ?token= in it. It is kept in the editor's secret storage.",
    password: true,
    ignoreFocusOut: true,
    validateInput: (value) => (fromLink(value) === undefined ? "This is not a link with ?token= in it." : undefined),
  });
  const row = text === undefined ? undefined : fromLink(text);
  if (row === undefined) {
    return undefined;
  }
  const kept = await keptLinks();
  if (!kept.some((link) => link.url === row.url)) {
    await storeLinks([...kept, row]);
  }
  return row;
}

/** Whether the viewer of a pasted `row` answers `401` to its token. Any other answer, or none, is not. */
async function refused(row: Listed): Promise<boolean> {
  if (row.embed === null) {
    return false;
  }
  try {
    const answer = await fetch(new URL("api/service", row.embed), { signal: AbortSignal.timeout(2_000) });
    return answer.status === 401;
  } catch {
    return false;
  }
}

/** The links pasted for this workspace. */
async function keptLinks(): Promise<Listed[]> {
  const kept = await context?.secrets.get(PASTED + workspaceKey());
  if (kept === undefined) {
    return [];
  }
  try {
    const links: unknown = JSON.parse(kept);
    return Array.isArray(links)
      ? links.flatMap((link) => (typeof link === "string" ? [fromLink(link)].filter((row) => row !== undefined) : []))
      : [];
  } catch {
    return [];
  }
}

async function storeLinks(rows: readonly Listed[]): Promise<void> {
  await context?.secrets.store(PASTED + workspaceKey(), JSON.stringify(rows.map((row) => row.url)));
}

async function forget(row: Listed): Promise<void> {
  await storeLinks((await keptLinks()).filter((link) => link.url !== row.url));
}

/** The key the pasted links of this workspace are kept under: its first folder. */
function workspaceKey(): string {
  return workspace.workspaceFolders?.[0]?.uri.toString() ?? "";
}

/** The workspace folders on disk. */
function folders(): string[] {
  return (workspace.workspaceFolders ?? [])
    .filter((folder) => folder.uri.scheme === "file")
    .map((folder) => folder.uri.fsPath);
}

/** The folder of the active document, or the first workspace folder. */
function folderOfActive(): string | undefined {
  const uri = window.activeTextEditor?.document.uri;
  const folder = (uri && workspace.getWorkspaceFolder(uri)) ?? workspace.workspaceFolders?.[0];
  return folder?.uri.scheme === "file" ? folder.uri.fsPath : undefined;
}

/** Opens the panel on `embed` at `path`. */
function show(embed: string, path: string): void {
  const created = window.createWebviewPanel(PANEL, "Novis Debug", ViewColumn.Active, {
    enableScripts: true,
    enableCommandUris: false,
    // The page is inline and its frame is a remote origin, so no local file is served.
    localResourceRoots: [],
    retainContextWhenHidden: true,
  });
  created.webview.html = page({
    embed,
    path,
    theme: themeOf(window.activeColorTheme.kind as ColorThemeKind),
    nonce: randomBytes(16).toString("base64"),
  });
  created.webview.onDidReceiveMessage((message: unknown) => openSite(message, created));
  created.onDidDispose(() => {
    if (panel === created) {
      panel = undefined;
    }
  });
  panel = created;
}

/** Opens the file and line of an `open` message, when the file is inside a workspace folder. */
async function openSite(message: unknown, from: WebviewPanel): Promise<void> {
  const site = opened(message);
  if (site === undefined) {
    return;
  }
  let file: string;
  let roots: string[];
  try {
    file = await realpath(site.file);
    roots = await Promise.all(folders().map((folder) => realpath(folder).catch(() => folder)));
  } catch {
    void window.showWarningMessage(`Novis: \`${site.file}\` does not exist.`);
    return;
  }
  if (!within(file, roots)) {
    void window.showWarningMessage(`Novis: \`${site.file}\` is not inside a workspace folder, so it was not opened.`);
    return;
  }
  const at = new Range(site.line - 1, (site.column ?? 1) - 1, site.line - 1, (site.column ?? 1) - 1);
  await window.showTextDocument(Uri.file(file), {
    selection: at,
    preview: false,
    viewColumn: from.viewColumn === ViewColumn.One ? ViewColumn.Two : ViewColumn.One,
  });
}
