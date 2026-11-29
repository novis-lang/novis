// The viewer's routing: the view is the page's path and its filter is the query, so every view has a
// link that survives a reload. `nvs debug` serves the page for every path outside `/api/`, so the
// browser can open any of them directly. A move inside the viewer is `history.pushState` and the
// location signal below.
//
// Under an editor's frame the page has a base path (`base.ts`). The paths here never carry it: it is
// added to what goes into the address bar and taken off what is read from it.

import { createSignal } from "solid-js";
import type { RecordOwner, RequestRow, SavedView } from "./api.ts";
import { under, within } from "./base.ts";

const here = () => (within(location.pathname) ?? "/") + location.search;
const [at, setAt] = createSignal(here());
/** Rises each time the view on screen is asked to load again. */
const [version, setVersion] = createSignal(0);

/** The path of the view on screen, with its query. */
export function path(): string {
  return at().split("?")[0]!;
}

/** The query of the view on screen, without the `?`. */
export function query(): string {
  const i = at().indexOf("?");
  return i < 0 ? "" : at().slice(i + 1);
}

export { version };

/** Shows the view at `to`, a path with or without a query. `replace` swaps the history entry
 *  instead of adding one. */
export function navigate(to: string, replace = false): void {
  if (to === here()) return;
  if (replace) history.replaceState(null, "", under(to));
  else history.pushState(null, "", under(to));
  setAt(here());
}

/** Loads the view on screen again, as a reload of the tab would. */
export function reloadView(): void {
  setVersion(version() + 1);
}

addEventListener("popstate", () => setAt(here()));

/** The link to one request: its trace id and its span id, or the trace id alone when it has no span. */
export function requestLink(row: Pick<RequestRow | RecordOwner, "trace" | "span">): string {
  return row.span ? `/requests/${row.trace}/${row.span}` : `/requests/${row.trace}`;
}

/** The link to one run. A run has its own trace id, so the trace id names it. */
export function runLink(row: { trace: string }): string {
  return `/runs/${row.trace}`;
}

/** The link to one kept message, by its id. */
export function mailLink(row: { id: number }): string {
  return `/mail/${row.id}`;
}

/** A request that has a span id, so a compare link can name it. */
export interface SpanKey {
  trace: string;
  span: string;
}

/** The link that sets `left`, the original, against `right`. */
export function compareLink(left: SpanKey, right: SpanKey): string {
  return `/compare/${left.trace}/${left.span}/${right.trace}/${right.span}`;
}

/** The link to `view` with `query`, the part after `?`. */
export function viewLink(view: SavedView, query: string): string {
  const base = view === "requests" ? "/" : `/${view}`;
  return query ? `${base}?${query}` : base;
}

/** A view the path names. */
export type Route =
  | { view: "list" }
  | { view: "request"; trace: string; span?: string }
  | { view: "compare"; left: SpanKey; right: SpanKey }
  | { view: "runs" }
  | { view: "run"; trace: string }
  | { view: "mail" }
  | { view: "message"; id: number }
  | { view: "stream" }
  | { view: "log" }
  | { view: "debug" }
  | { view: "search" }
  | { view: "exceptions" }
  | { view: "routes" }
  | { view: "queries" }
  | { view: "outbound" }
  | { view: "code" }
  | { view: "schedule" }
  | { view: "settings" }
  | { view: "captures" }
  | { view: "group"; name: string }
  | { view: "saved"; name: string };

/** The views whose path is their name alone. */
const NAMED = [
  "runs",
  "mail",
  "stream",
  "log",
  "debug",
  "search",
  "exceptions",
  "routes",
  "queries",
  "outbound",
  "code",
  "schedule",
  "settings",
  "captures",
] as const;

/** Reads a path into the view it names. A path the viewer does not have is the request list. */
export function route(to: string): Route {
  const at = to.split("?")[0]!;
  const m = /^\/requests\/([0-9a-f]{32})(?:\/([0-9a-f]{16}))?\/?$/.exec(at);
  if (m) return m[2] ? { view: "request", trace: m[1]!, span: m[2] } : { view: "request", trace: m[1]! };
  const c = /^\/compare\/([0-9a-f]{32})\/([0-9a-f]{16})\/([0-9a-f]{32})\/([0-9a-f]{16})\/?$/.exec(at);
  if (c) return { view: "compare", left: { trace: c[1]!, span: c[2]! }, right: { trace: c[3]!, span: c[4]! } };
  const r = /^\/runs\/([0-9a-f]{32})\/?$/.exec(at);
  if (r) return { view: "run", trace: r[1]! };
  const mail = /^\/mail\/(\d{1,15})\/?$/.exec(at);
  if (mail) return { view: "message", id: Number(mail[1]) };
  const view = NAMED.find((name) => at === `/${name}` || at === `/${name}/`);
  if (view) return { view };
  const named = /^\/(saved|groups)\/([^/]+)\/?$/.exec(at);
  if (named) {
    try {
      const name = decodeURIComponent(named[2]!);
      return named[1] === "saved" ? { view: "saved", name } : { view: "group", name };
    } catch {
      return { view: "list" };
    }
  }
  return { view: "list" };
}
