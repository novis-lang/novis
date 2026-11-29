// Which server the viewer shows: this machine, or one server the project or the developer lists.
// The API puts `remote=<name>` on every route but `/api/servers` and `/api/settings` (`api.ts`), and
// the local `nvs debug` sends that route to the server (`crates/nvs-cli/src/debug/remote.rs`).
//
// The choice is kept for this tab in `sessionStorage`, so a reload shows the same server. The frame
// loads the view on screen again when it changes (`app.tsx`).
//
// What it spends: one short string in the tab's storage.

import { createSignal } from "solid-js";

/** The key the choice is kept under. */
const KEY = "nvs-debug-server";

function stored(): string | null {
  try {
    return typeof sessionStorage === "undefined" ? null : sessionStorage.getItem(KEY);
  } catch {
    return null;
  }
}

const [chosen, setChosen] = createSignal<string | null>(stored());

/** The name of the server the views show, or `null` for this machine. */
export const server = chosen;

/** Shows `name`, or this machine with `null`. */
export function selectServer(name: string | null): void {
  if (name === chosen()) return;
  try {
    if (name === null) sessionStorage.removeItem(KEY);
    else sessionStorage.setItem(KEY, name);
  } catch {
    // A tab without storage keeps the choice until it is closed.
  }
  setChosen(name);
}

/** `path` with `remote=<name>` for the chosen server. The two routes only this machine answers, and a
 *  path that already names a server or a group, are left as they are. */
export function aimed(path: string): string {
  const name = chosen();
  if (name === null) return path;
  const [route, query = ""] = path.split("?", 2) as [string, string?];
  if (route === "/api/servers" || route === "/api/settings") return path;
  if (/(^|&)(remote|group)=/.test(query)) return path;
  const pair = `remote=${encodeURIComponent(name)}`;
  return query ? `${route}?${query}&${pair}` : `${route}?${pair}`;
}
