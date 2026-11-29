import { afterAll, beforeAll, describe, expect, test } from "bun:test";
import { join } from "node:path";
import { Browser, EXE } from "../../tools/nv/test/chromium.ts";
import type { DebugCount, DebugPage, DebugRecord, DebugSite, DebugSites } from "../src/api.ts";
import { DIST } from "../build.ts";
import pageFixture from "./fixtures/debug.json";
import sitesFixture from "./fixtures/debug-sites.json";

// The Debug page in a real Chromium, over the committed bundle. The server below stands in for
// `nvs debug`: it serves the page for every path, answers `/api/debug` from the records fixture with
// the `kind`, `file`, `line`, `route` and `q` filters, `/api/debug/sites` from the sites fixture, and
// `/api/debug/count` with a fixed count. The Rust test `debug_api` writes both fixtures from a real
// index. A trace record and a profile and a trace site are added here, in the shapes the service
// sends, so every kind is on the page.

const PAGE = `<!doctype html><html lang="en"><head><meta charset="utf-8"><link rel="stylesheet" href="/viewer.css"></head>
<body><div id="app"></div><script type="module" src="/viewer.js"></script></body></html>`;

// A JSON import types a record's `kind` as `string`.
const FIXTURE = pageFixture as unknown as DebugPage;
const SITES_FIXTURE = sitesFixture as unknown as DebugSites;
const [NEWEST_DUMP] = FIXTURE.records as [DebugRecord];
const PROFILE = FIXTURE.records.find((record) => record.kind === "profile")!;

/** A trace the PUT request started, newer than every fixture record. */
const TRACE: DebugRecord = {
  ...NEWEST_DUMP,
  key: 40,
  kind: "trace",
  id: 1,
  at_us: NEWEST_DUMP.at_us + 1_000_000,
  file: "src/Shop/Orders.nvs",
  line: 60,
  value: null,
  path: "/srv/shop/orders.trace.jsonl",
};
const RECORDS: DebugRecord[] = [TRACE, ...FIXTURE.records];

/** A profile site and a trace site, used after every dump site. */
const SITES: DebugSite[] = [
  ...SITES_FIXTURE.sites,
  { id: 10, kind: "profile", file: "src/Shop/Orders.nvs", line: 52, count: 2, first_us: PROFILE.at_us, last_us: PROFILE.at_us, value: null, elided: false },
  { id: 11, kind: "trace", file: "src/Shop/Orders.nvs", line: 60, count: 1, first_us: TRACE.at_us, last_us: TRACE.at_us, value: null, elided: false },
];

/** The number `/api/debug/count` returns. */
const COUNT = 7;

/** Every `/api/debug` and `/api/debug/count` query, in order, so a test can read what the page sent. */
const asked: string[] = [];

function json(body: unknown, status = 200): Response {
  return Response.json(body, { status });
}

/** `GET /api/debug` over the records, newest first, the way the service filters it. */
function records(url: URL): Response {
  for (const key of url.searchParams.keys()) {
    if (!["kind", "file", "line", "route", "q", "since", "before", "limit"].includes(key)) return json({ error: `unknown key ${key}` }, 400);
  }
  asked.push(`/api/debug${url.search}`);
  const get = (key: string) => url.searchParams.get(key);
  const since = url.searchParams.has("since") ? Number(get("since")) : undefined;
  const kinds = get("kind")?.split(",") ?? null;
  const rows = RECORDS.filter(
    (record) =>
      (since === undefined || record.batch > since) &&
      (kinds === null || kinds.includes(record.kind)) &&
      (get("file") === null || (record.file === get("file") && record.line === Number(get("line")))) &&
      (get("route") === null || record.request?.path === get("route")) &&
      (get("q") === null || JSON.stringify(record.value).includes(get("q")!)),
  );
  return json({ watermark: FIXTURE.watermark, records: rows, older: null } satisfies DebugPage);
}

/** `GET /api/debug/count`: the fixed count, and a `400` without `since`, as the service answers. */
function count(url: URL): Response {
  asked.push(`/api/debug/count${url.search}`);
  if (!url.searchParams.has("since")) return json({ error: "`since` is required" }, 400);
  return json({ watermark: FIXTURE.watermark, count: COUNT } satisfies DebugCount);
}

/** The event stream: a comment at once, and nothing more. */
function events(): Response {
  const body = new ReadableStream<Uint8Array>({
    start(controller) {
      controller.enqueue(new TextEncoder().encode(": open\n\n"));
    },
  });
  return new Response(body, { headers: { "content-type": "text/event-stream", "cache-control": "no-store" } });
}

let server: ReturnType<typeof Bun.serve> | undefined;
let browser: Browser;

beforeAll(async () => {
  if (!EXE) return;
  server = Bun.serve({
    port: 0,
    hostname: "127.0.0.1",
    idleTimeout: 0,
    fetch(req) {
      const url = new URL(req.url);
      if (url.pathname === "/viewer.js") return new Response(Bun.file(join(DIST, "viewer.js")), { headers: { "content-type": "text/javascript" } });
      if (url.pathname === "/viewer.css") return new Response(Bun.file(join(DIST, "viewer.css")), { headers: { "content-type": "text/css" } });
      if (url.pathname === "/api/debug") return records(url);
      if (url.pathname === "/api/debug/sites") return json({ watermark: SITES_FIXTURE.watermark, sites: SITES, older: null } satisfies DebugSites);
      if (url.pathname === "/api/debug/count") return count(url);
      if (url.pathname === "/api/events") return events();
      if (url.pathname.startsWith("/api/")) return json({ error: "not found" }, 404);
      return new Response(PAGE, { headers: { "content-type": "text/html; charset=utf-8" } });
    },
  });
  browser = await Browser.launch("viewer-debug");
}, 60_000);

afterAll(async () => {
  await browser?.close();
  server?.stop(true);
}, 30_000);

/** A new tab at `path`, once `ready` is true in it. */
async function open(path: string, ready: string) {
  const tab = await browser.tab();
  await browser.send("Page.navigate", { url: `${server!.url}${path.slice(1)}` }, tab.sessionId);
  await browser.until(`document.readyState == "complete" && (${ready})`, tab.sessionId);
  return {
    ...tab,
    until: (expression: string) => browser.until(expression, tab.sessionId),
    eval: (expression: string) => browser.eval(expression, tab.sessionId),
    close: () => browser.send("Target.closeTarget", { targetId: tab.targetId }),
  };
}

/** The ids of the list's rows in the DOM, in list order. */
const OPTION_IDS = `[...document.querySelectorAll("[role=option]")].sort((a, b) => a.ariaPosInSet - b.ariaPosInSet).map((o) => o.id)`;
/** The text of one cell of the row `id`. */
const CELL = (id: string, cell: string) => `document.querySelector("#${id} .${cell}").textContent`;

describe.skipIf(!EXE)("the Debug page in Chromium", () => {
  test("Newest lists every dump, profile and trace, newest first, each with its site and file", async () => {
    const tab = await open("/debug", `document.querySelectorAll("[role=option]").length == ${RECORDS.length}`);
    expect(await tab.eval(OPTION_IDS)).toEqual(RECORDS.map((record) => `debug-${record.key}`));
    expect(await tab.eval(`[...document.querySelectorAll("[role=option] .kind")].map((s) => s.textContent)`)).toEqual(["Trace", "Dump", "Dump", "Dump", "Profile"]);
    // A trace shows its call site and its file.
    expect(await tab.eval(CELL(`debug-${TRACE.key}`, "site"))).toContain("Orders.nvs:60");
    expect(await tab.eval(CELL(`debug-${TRACE.key}`, "value-preview"))).toBe(TRACE.path);
    // A profile an older build wrote has no call site.
    expect(await tab.eval(CELL(`debug-${PROFILE.key}`, "site"))).toBe("No call site");
    await tab.close();
  }, 30_000);

  test("the selected trace shows its file, and a selected profile its download", async () => {
    const tab = await open("/debug", `document.querySelectorAll("[role=option]").length == ${RECORDS.length}`);
    await tab.eval(`document.querySelector("#debug-${TRACE.key}").click()`);
    await tab.until(`document.querySelector(".record-detail .trace-file") !== null`);
    expect(await tab.eval(`document.querySelector(".record-detail .detail-kind").textContent`)).toBe("Trace");
    expect(await tab.eval(`document.querySelector(".record-detail .trace-file .site-text").textContent`)).toBe(TRACE.path);
    expect(await tab.eval(`document.querySelector(".record-detail .profile-download")`)).toBe(null);
    await tab.eval(`document.querySelector("#debug-${PROFILE.key}").click()`);
    await tab.until(`document.querySelector(".record-detail .profile-download") !== null`);
    await tab.close();
  }, 30_000);

  test("the kind filter has all three kinds, and a filter is part of the link", async () => {
    asked.length = 0;
    const tab = await open("/debug", `document.querySelectorAll("[role=option]").length == ${RECORDS.length}`);
    expect(await tab.eval(`[...document.querySelectorAll("select[name=kind] option")].map((o) => o.value)`)).toEqual(["", "dump", "profile", "trace"]);
    await tab.eval(`document.querySelector("select[name=kind]").value = "trace"; document.querySelector("form.filters").requestSubmit()`);
    await tab.until(`location.search == "?kind=trace" && document.querySelectorAll("[role=option]").length == 1`);
    expect(await tab.eval(OPTION_IDS)).toEqual([`debug-${TRACE.key}`]);
    expect(asked.some((search) => search.startsWith("/api/debug?") && new URLSearchParams(search.split("?")[1]).get("kind") === "trace")).toBe(true);
    await tab.close();

    const site = await open("/debug?file=src%2FShop%2FOrders.nvs&line=17", `document.querySelectorAll("[role=option]").length == 1`);
    expect(await site.eval(OPTION_IDS)).toEqual([`debug-${NEWEST_DUMP.key}`]);
    expect(await site.eval(`document.querySelector("input[name=site]").value`)).toBe("src/Shop/Orders.nvs:17");
    await site.close();
  }, 30_000);

  test("By site has a row for each kind, and a click opens Newest at that site and kind", async () => {
    const tab = await open("/debug?tab=sites", `document.querySelectorAll("[role=option]").length == ${SITES.length}`);
    expect(await tab.eval(OPTION_IDS)).toEqual(SITES.map((site) => `debug-site-${site.id}`));
    expect(await tab.eval(`[...document.querySelectorAll("[role=option] .kind")].map((s) => s.textContent)`)).toEqual(SITES.map((site) => site.kind[0]!.toUpperCase() + site.kind.slice(1)));
    // A dump site shows its newest value, and a profile or trace site shows none.
    expect(await tab.eval(CELL(`debug-site-${SITES[0]!.id}`, "value-preview"))).toBe("7");
    expect(await tab.eval(CELL("debug-site-11", "value-preview"))).toBe("");
    expect(await tab.eval(CELL("debug-site-10", "num"))).toBe("2");
    await tab.eval(`document.querySelector("#debug-site-11").click()`);
    await tab.until(`location.pathname == "/debug" && document.querySelectorAll("[role=option]").length == 1`);
    expect(new URLSearchParams(await tab.eval(`location.search`)).get("kind")).toBe("trace");
    expect(await tab.eval(OPTION_IDS)).toEqual([`debug-${TRACE.key}`]);
    await tab.close();
  }, 30_000);

  test("the rail's Debug count is the counting endpoint's number, with no cap", async () => {
    asked.length = 0;
    const tab = await open("/debug", `document.querySelector("a[href='/debug'] .rail-count") !== null`);
    expect(await tab.eval(`document.querySelector("a[href='/debug'] .rail-count").textContent`)).toBe(String(COUNT));
    const since = asked.find((search) => search.startsWith("/api/debug/count?"));
    expect(since).toBeDefined();
    expect(Number(new URLSearchParams(since!.split("?")[1]).get("since"))).toBeGreaterThan(0);
    // The rail reads no page of records to count them.
    expect(asked.some((search) => new URLSearchParams(search.split("?")[1] ?? "").get("limit") === "100")).toBe(false);
    await tab.close();
  }, 30_000);
});
