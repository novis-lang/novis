// Which running debug viewer *Open Debug Viewer* opens, from the services `nvs debug list --json`
// lists and the links the developer pasted (`rule:ide/the-debug-viewer-opens-from-one-button`).
//
// It imports nothing from the editor, so the headless suite runs every case of the choice.
// `src/debugviewer.ts` runs the command, keeps the pasted links and shows the quick pick.
//
// **A service serves this workspace** when its project folder is a workspace folder or inside one,
// or when it is the service the working directory's `[debug] url` names (`source: "config"`). If
// exactly one does, it opens. If none does and exactly one service is listed, that one opens.
// Otherwise every row is offered, those of this workspace first, and the one last opened in this
// window first of all. A row is known by its data folder, or by its link when it has none.
//
// **A pasted link** is the line `nvs debug` printed, with `?token=` in it. Its embed link is the
// same origin with the token in the path, which is the prefix the service admits for a frame.
//
// Spends: nothing kept; one pass over the listed rows per click.

import { isAbsolute, relative, resolve } from "node:path";

/** One object of `nvs debug list --json`, or a pasted link (`source: "pasted"`). */
export interface Listed {
  url: string;
  embed: string | null;
  project: string | null;
  data: string | null;
  source: "entry" | "config" | "pasted";
  checked: boolean;
}

/** What the button does with the rows. */
export type Choice =
  | { kind: "open"; service: Listed }
  | { kind: "pick"; rows: Listed[] }
  | { kind: "none" };

/** The rows of `nvs debug list --json`. Output it cannot read gives no row. */
export function parseList(stdout: string): Listed[] {
  let parsed: unknown;
  try {
    parsed = JSON.parse(stdout);
  } catch {
    return [];
  }
  if (!Array.isArray(parsed)) {
    return [];
  }
  const rows: Listed[] = [];
  for (const item of parsed) {
    if (typeof item !== "object" || item === null) {
      continue;
    }
    const row = item as Record<string, unknown>;
    if (typeof row.url !== "string" || (row.source !== "entry" && row.source !== "config")) {
      continue;
    }
    rows.push({
      url: row.url,
      embed: typeof row.embed === "string" ? row.embed : null,
      project: typeof row.project === "string" ? row.project : null,
      data: typeof row.data === "string" ? row.data : null,
      source: row.source,
      checked: row.checked === true,
    });
  }
  return rows;
}

/** The key a row is remembered by: its data folder, or its link without the token. */
export function keyOf(row: Listed): string {
  if (row.data !== null) {
    return row.data;
  }
  try {
    const url = new URL(row.url);
    url.search = "";
    return url.toString();
  } catch {
    return row.url;
  }
}

/** Whether `row` serves a workspace of `folders`. */
export function serves(row: Listed, folders: readonly string[]): boolean {
  if (row.source === "config") {
    return true;
  }
  if (row.project === null) {
    return false;
  }
  const project = resolve(row.project);
  return folders.some((folder) => {
    const rest = relative(resolve(folder), project);
    return rest === "" || (!rest.startsWith("..") && !isAbsolute(rest));
  });
}

/**
 * What the button does with `listed`, the services `nvs debug list` found, and `pasted`, the
 * links kept for this workspace. `last` is the key of the row last opened in this window.
 */
export function choose(
  listed: readonly Listed[],
  pasted: readonly Listed[],
  folders: readonly string[],
  last: string | undefined,
): Choice {
  const ours = listed.filter((row) => serves(row, folders));
  if (ours.length === 1 && pasted.length === 0) {
    return { kind: "open", service: ours[0] };
  }
  if (ours.length === 0 && listed.length === 1 && pasted.length === 0) {
    return { kind: "open", service: listed[0] };
  }
  const rows = [...ours, ...pasted, ...listed.filter((row) => !serves(row, folders))];
  if (rows.length === 0) {
    return { kind: "none" };
  }
  const at = rows.findIndex((row) => keyOf(row) === last);
  if (at > 0) {
    rows.unshift(...rows.splice(at, 1));
  }
  return { kind: "pick", rows };
}

/**
 * The row of a link `nvs debug` printed, such as `http://127.0.0.1:8137/?token=…`, or `undefined`
 * when it is not an `http` or `https` link with a token.
 */
export function fromLink(text: string): Listed | undefined {
  let url: URL;
  try {
    url = new URL(text.trim());
  } catch {
    return undefined;
  }
  const token = url.searchParams.get("token") ?? "";
  if ((url.protocol !== "http:" && url.protocol !== "https:") || !/^[A-Za-z0-9._~-]{16,256}$/.test(token)) {
    return undefined;
  }
  return {
    url: `${url.origin}/?token=${token}`,
    embed: `${url.origin}/embed/${token}/`,
    project: null,
    data: null,
    source: "pasted",
    checked: false,
  };
}
