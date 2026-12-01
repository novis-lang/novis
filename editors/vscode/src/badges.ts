// The badge beside each Novis file that declares one type or has routes: the editor's own file
// decorations, fed from the server's `nvs/fileKinds` (`rule:ide/a-file-shows-what-it-declares`).
//
// The server knows a file once it is in its index: while it reads the workspace at start, after
// `nvs.checkWorkspace`, and when the file is opened or edited. So this asks again at the same
// moments. It asks when a server starts answering, when the server says it has read every waiting
// file, when a Novis document is opened or saved, and after a workspace pass. Several asks close
// together are one ask, because opening a folder of files opens many documents at once. One request
// is in flight at a time, and an ask during it runs when it ends. Each ask sends the revision of the
// last answer applied, and the answer names only the files that changed since.
//
// With no server answering there is nothing to ask, and every badge is removed.

import {
  Disposable,
  EventEmitter,
  ExtensionContext,
  FileDecoration,
  FileDecorationProvider,
  TextDocument,
  Uri,
  window,
  workspace,
} from "vscode";
import { LanguageClient } from "vscode-languageclient/node";

import { Held, CHANGED, METHOD, apply, asDelta, key } from "./kinds";
import { OneInFlight } from "./inflight";

/** How long a burst of opened or saved documents is waited out before the server is asked. */
const SETTLE_MS = 300;

let serving: LanguageClient | undefined;
let listening: Disposable | undefined;
// Each file with a badge, by `key`, and the revision of the last answer applied to it. `0` is none,
// and the server then answers the whole list.
const held = new Map<string, Held>();
let revision = 0;
let timer: ReturnType<typeof setTimeout> | undefined;
// At most one `nvs/fileKinds` request runs. An ask during it runs once it ends.
const asking = new OneInFlight<"kinds">();
const changes = new EventEmitter<Uri[] | undefined>();

/** Register the provider and the moments it asks again. Called once from `activate`. */
export function install(context: ExtensionContext): void {
  const touched = (document: TextDocument): void => {
    if (document.languageId === "nvs") {
      soon();
    }
  };
  context.subscriptions.push(
    changes,
    window.registerFileDecorationProvider(new Provider()),
    workspace.onDidOpenTextDocument(touched),
    workspace.onDidSaveTextDocument(touched),
    { dispose: () => clearTimeout(timer) },
    { dispose: () => listening?.dispose() },
  );
}

/** The client every ask goes to, or `undefined` while none is running. */
export function serve(client: LanguageClient | undefined): void {
  listening?.dispose();
  listening = client?.onNotification(CHANGED, () => soon());
  serving = client;
  // A new server has sent nothing yet, so it answers the whole list.
  revision = 0;
  void refresh();
}

/** Ask the server once a burst of opened or saved documents is over. */
export function soon(): void {
  clearTimeout(timer);
  timer = setTimeout(() => void refresh(), SETTLE_MS);
}

/**
 * Ask the server now, or once the request already running ends, and redraw every file whose badge
 * changed. The promise settles when this ask has been sent or marked, not when it is answered.
 */
export function refresh(): Promise<void> {
  asking.run("kinds", ask);
  return Promise.resolve();
}

/** Send the revision last applied, and apply what the server says changed since. */
async function ask(): Promise<void> {
  const client = serving;
  let answer: unknown = [];
  if (client !== undefined) {
    try {
      answer = await client.sendRequest<unknown>(METHOD, { since: revision });
    } catch {
      // A server that cannot answer leaves no badge, which is what the Explorer showed before.
      answer = [];
    }
  }
  if (client !== serving) {
    // Another server took over while this one answered, and the next ask is to that one.
    return;
  }
  const delta = asDelta(answer) ?? asDelta([]);
  if (delta === undefined) {
    return;
  }
  revision = delta.revision;
  const uris = apply(held, delta, (uri) => key(Uri.parse(uri).fsPath, process.platform));
  if (uris === "all") {
    changes.fire(undefined);
  } else if (uris.length > 0) {
    changes.fire(uris.map((uri) => Uri.parse(uri)));
  }
}

class Provider implements FileDecorationProvider {
  readonly onDidChangeFileDecorations = changes.event;

  provideFileDecoration(uri: Uri): FileDecoration | undefined {
    if (uri.scheme !== "file") {
      return undefined;
    }
    const found = held.get(key(uri.fsPath, process.platform));
    if (found === undefined) {
      return undefined;
    }
    return new FileDecoration(found.badge.letter, found.badge.tooltip);
  }
}
