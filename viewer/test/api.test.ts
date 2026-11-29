import { describe, expect, test } from "bun:test";
import {
  debugFilter,
  debugQuery,
  exceptionKey,
  exceptionQuery,
  requestQuery,
  snippetParts,
  streamFilter,
  streamQuery,
  traceKey,
  narrowest,
  refusals,
  type Captures,
  type ServerList,
  type CopiesSummary,
  type CoverageMap,
  type CoverageSummary,
  type DebugPage,
  type DebugSites,
  type ExceptionPage,
  type ExceptionRequests,
  type Health,
  type RequestDetail,
  type RequestPage,
  type Routes,
  type MailDetail,
  type MailPage,
  type Outbound,
  type RunDetail,
  type RunPage,
  type SearchResults,
  type Settings,
  type SourceFile,
  type Statements,
  type StreamPage,
  type Summary,
} from "../src/api.ts";
import { heat } from "../src/heat.ts";
import capturesFixture from "./fixtures/captures.json";
import serversFixture from "./fixtures/servers.json";
import copiesFixture from "./fixtures/copies.json";
import coverageSummaryFixture from "./fixtures/coverage-summary.json";
import coverageFixture from "./fixtures/coverage.json";
import debugFixture from "./fixtures/debug.json";
import debugSitesFixture from "./fixtures/debug-sites.json";
import exceptionFixture from "./fixtures/exception.json";
import exceptionsFixture from "./fixtures/exceptions.json";
import healthFixture from "./fixtures/health.json";
import routesFixture from "./fixtures/routes.json";
import mailFixture from "./fixtures/mail.json";
import mailsFixture from "./fixtures/mails.json";
import outboundFixture from "./fixtures/outbound.json";
import runFixture from "./fixtures/run.json";
import runsFixture from "./fixtures/runs.json";
import statementsFixture from "./fixtures/statements.json";
import summaryFixture from "./fixtures/summary.json";
import detailFixture from "./fixtures/request.json";
import fixture from "./fixtures/requests.json";
import searchFixture from "./fixtures/search.json";
import settingsFixture from "./fixtures/settings.json";
import sourceFixture from "./fixtures/source.json";
import streamFixture from "./fixtures/stream.json";

// `crates/nvs-cli/tests/debug_api.rs` writes the fixtures from a real index. These assignments are
// the check that the types in `src/api.ts` describe what the service sends: `tsc` fails when they
// do not. A JSON import types `kind`, `view`, `editor` and `theme` as `string`, so the one cast for each
// narrows it and checks the rest.
const page: RequestPage = fixture;
/** A JSON import types a header pair as `string[]`. */
const pair = (header: string[]): [string, string] => [header[0]!, header[1]!];
const detail: RequestDetail = {
  ...detailFixture,
  events: detailFixture.events.map((event) => ({ ...event, kind: event.kind as RequestDetail["events"][number]["kind"] })),
  input: {
    ...detailFixture.input,
    headers: detailFixture.input.headers.map(pair),
    response_headers: detailFixture.input.response_headers.map(pair),
  },
};
const streamPage: StreamPage = {
  ...streamFixture,
  records: streamFixture.records.map((record) => ({ ...record, kind: record.kind as StreamPage["records"][number]["kind"] })),
};
const results: SearchResults = {
  ...searchFixture,
  groups: searchFixture.groups.map((group) => ({
    ...group,
    hits: group.hits.map((hit) => ({ ...hit, kind: hit.kind as SearchResults["groups"][number]["hits"][number]["kind"] })),
  })),
};
const saved: Settings = {
  ...settingsFixture,
  editor: settingsFixture.editor as Settings["editor"],
  theme: settingsFixture.theme as Settings["theme"],
  filters: settingsFixture.filters.map((filter) => ({ ...filter, view: filter.view as Settings["filters"][number]["view"] })),
};
const groups: ExceptionPage = exceptionsFixture;
const debugPage: DebugPage = {
  ...debugFixture,
  records: debugFixture.records.map((record) => ({ ...record, kind: record.kind as DebugPage["records"][number]["kind"] })),
};
const debugSites: DebugSites = {
  ...debugSitesFixture,
  sites: debugSitesFixture.sites.map((site) => ({ ...site, kind: site.kind as DebugSites["sites"][number]["kind"] })),
};
const group: ExceptionRequests = exceptionFixture;
/** A JSON import types a run's `of` and `outcome` as `string`. */
const runRow = (row: (typeof runsFixture.runs)[number]): RunPage["runs"][number] => ({
  ...row,
  of: row.of as RunPage["runs"][number]["of"],
  outcome: row.outcome as RunPage["runs"][number]["outcome"],
});
const runPage: RunPage = { ...runsFixture, runs: runsFixture.runs.map(runRow) };
const runDetail: RunDetail = {
  ...runFixture,
  run: runRow(runFixture.run),
  events: runFixture.events.map((event) => ({ ...event, kind: event.kind as RunDetail["events"][number]["kind"] })),
};
const mailPage: MailPage = mailsFixture;
const mailDetail: MailDetail = mailFixture;
const counted: CoverageMap = coverageFixture;
const text: SourceFile = sourceFixture;
const summed: Summary = summaryFixture;
const routed: Routes = routesFixture;
const sites: Statements = statementsFixture;
const calls: Outbound = outboundFixture;
const copied: CopiesSummary = copiesFixture;
const covered: CoverageSummary = coverageSummaryFixture;
const health: Health = healthFixture;
/** A JSON import types `from` and each record name as `string`. */
const serverList: ServerList = serversFixture as ServerList;
const captured: Captures = capturesFixture as Captures;

describe("the remote servers' API", () => {
  test("the server list names where each entry is written", () => {
    expect(serverList.servers.map((one) => [one.name, one.from, one.group])).toEqual([
      ["one", "project", "shop"],
      ["two", "project", "shop"],
      ["gone", "project", "shop"],
    ]);
    expect(serverList.key?.startsWith("ed25519:")).toBe(true);
  });

  test("a capture list names who armed each capture and the server's ceiling", () => {
    expect(captured.armed[0]?.key).toBe("ana");
    expect(captured.ceiling).toEqual({ allow: ["requests", "queries"], max_window_seconds: 900 });
  });

  test("a group's ceiling is what every server allows, for the shortest window", () => {
    expect(
      narrowest([
        { allow: ["requests", "queries", "dumps"], max_window_seconds: 900 },
        null,
        { allow: ["queries", "requests"], max_window_seconds: 300 },
      ]),
    ).toEqual({ allow: ["requests", "queries"], max_window_seconds: 300 });
    expect(narrowest([null, undefined])).toBeNull();
  });

  test("an arm that every server refused gives each reason, and one that armed gives none", () => {
    expect(refusals({ servers: [{ pid: 1, refused: "The window is too long.", limit: "max_window" }] })).toBe(
      "The window is too long. The setting `max_window` limits this.",
    );
    expect(refusals({ servers: [{ pid: 1, id: "1-1" }, { pid: 2, refused: "No." }] })).toBeNull();
    expect(refusals({ error: "x" })).toBeNull();
  });
});

describe("the request list's API", () => {
  test("the fixture is one page, newest first", () => {
    expect(page.requests.length).toBeGreaterThan(0);
    const ids = page.requests.map((row) => row.id);
    expect(ids).toEqual([...ids].sort((a, b) => b - a));
    expect(page.requests.some((row) => row.exception !== null)).toBe(true);
  });

  test("the request fixture has every list, in time order", () => {
    const starts = detail.events.map((event) => event.start_us);
    expect(starts).toEqual([...starts].sort((a, b) => a - b));
    expect(detail.dumps.length).toBeGreaterThan(0);
    expect(detail.logs.length).toBeGreaterThan(0);
    expect(detail.exception?.message).toBeTruthy();
  });

  test("a filter becomes the query string, and an unset key is left out", () => {
    expect(requestQuery({ before: 40, limit: 20 })).toBe("before=40&limit=20");
    expect(requestQuery({})).toBe("");
    expect(requestQuery({ method: "GET", status: "5xx", route: "/items/{id}", min_us: 3000, threw: true })).toBe(
      "method=GET&status=5xx&route=%2Fitems%2F%7Bid%7D&min_us=3000&threw=true",
    );
  });

  test("each row has its time by kind and its repeat count", () => {
    const looped = page.requests.find((row) => row.repeats > 1);
    expect(looped?.time_us.query).toBeGreaterThan(0);
    expect(looped?.time_us.http).toBeGreaterThan(0);
    expect(page.requests.some((row) => row.time_us.spawn > 0)).toBe(true);
  });

  test("the summary, routes, statements and health fixtures", () => {
    expect(summed.buckets.length).toBe(12);
    expect(summed.buckets.reduce((sum, bucket) => sum + bucket.count, 0)).toBe(summed.count);
    expect(summed.p50_us).toBeLessThanOrEqual(summed.p95_us!);
    expect(routed.routes.reduce((sum, route) => sum + route.count, 0)).toBe(page.requests.length);
    expect(routed.routes.some((route) => route.route === null)).toBe(true);
    const totals = sites.statements.map((site) => site.total_us);
    expect(totals).toEqual([...totals].sort((a, b) => b - a));
    expect(sites.statements.some((site) => site.repeated > 0)).toBe(true);
    expect(health.replay).toBe(false);
  });

  test("the outbound fixture lists each kind and peer, the most total time first", () => {
    const totals = calls.peers.map((peer) => peer.total_us);
    expect(totals).toEqual([...totals].sort((a, b) => b - a));
    const failing = calls.peers.filter((peer) => peer.failed > 0);
    expect(failing.length).toBeGreaterThan(0);
    expect(failing.every((peer) => peer.error !== null)).toBe(true);
    expect(calls.peers.filter((peer) => peer.failed === 0).every((peer) => peer.error === null)).toBe(true);
  });

  test("the copies fixture lists each site, the most copies first", () => {
    const counts = copied.sites.map((site) => site.copies);
    expect(counts).toEqual([...counts].sort((a, b) => b - a));
    expect(copied.sites.every((site) => site.help !== null)).toBe(true);
  });

  test("the summed coverage fixture names a record for each file it sums", () => {
    expect(Object.keys(covered.sources).sort()).toEqual(Object.keys(covered.files).sort());
    expect(covered.elided).toBeLessThan(covered.records);
  });

  test("the stream fixture is one page, newest first, and names each record's request", () => {
    const times = streamPage.records.map((record) => record.at_us);
    expect(times).toEqual([...times].sort((a, b) => b - a));
    expect(new Set(streamPage.records.map((record) => record.kind))).toContain("log");
    expect(streamPage.records.every((record) => record.request !== null)).toBe(true);
  });

  test("the stream fixture carries a dump's value", () => {
    const dump = streamPage.records.find((record) => record.kind === "dump");
    expect(dump?.value).not.toBeNull();
    expect(dump?.elided).toBe(false);
  });

  test("the debug fixtures list dumps and a profile newest first, and count each dump site", () => {
    const times = debugPage.records.map((record) => record.at_us);
    expect(times).toEqual([...times].sort((a, b) => b - a));
    expect(debugPage.records.map((record) => record.kind)).toEqual(["dump", "dump", "dump", "profile"]);
    expect(debugPage.records.at(-1)?.path).toEndWith(".speedscope.json");
    expect(debugPage.records.every((record) => record.request !== null)).toBe(true);
    expect(debugSites.sites.map((site) => site.count)).toEqual([1, 1, 1]);
    expect(debugSites.sites[0]?.value).toBe(debugPage.records[0]!.value);
  });

  test("a debug filter round-trips through its link, and a site needs its file and its line", () => {
    const filter = { kinds: ["dump" as const], file: "src/Shop/Orders.nvs", line: 40, route: "/orders", q: "Lamp" };
    const query = debugQuery(filter);
    expect(query).toBe("kind=dump&file=src%2FShop%2FOrders.nvs&line=40&route=%2Forders&q=Lamp");
    expect(debugFilter(query)).toEqual(filter);
    expect(debugFilter("kind=dump,log&file=a.nvs")).toEqual({ kinds: ["dump"] });
    expect(debugQuery({ kinds: [] }, { since: 3 })).toBe("since=3");
  });

  test("a stream filter round-trips through its link, and `kind` keeps its commas", () => {
    const query = streamQuery({ kinds: ["log", "dump"], level: "error", route: "/items/{id}" });
    expect(query).toBe("kind=log,dump&level=error&route=%2Fitems%2F%7Bid%7D");
    expect(streamFilter(query)).toEqual({ kinds: ["log", "dump"], level: "error", route: "/items/{id}" });
    expect(streamQuery({ kinds: [] }, { before: "17.4", limit: 5 })).toBe("before=17.4&limit=5");
    expect(streamFilter("kind=log,page")).toEqual({ kinds: ["log"] });
  });

  test("the search fixture groups its matches by request, and each snippet marks a word", () => {
    expect(results.groups.length).toBeGreaterThan(0);
    for (const group of results.groups) {
      for (const hit of group.hits) expect(snippetParts(hit.snippet).some((part) => part.match)).toBe(true);
    }
    expect(snippetParts("\u0002stock\u0003 is empty")).toEqual([
      { text: "stock", match: true },
      { text: " is empty", match: false },
    ]);
    expect(snippetParts("no match")).toEqual([{ text: "no match", match: false }]);
  });

  test("the settings fixture has a saved filter", () => {
    expect(saved.filters[0]?.view).toBe("search");
    expect(new URLSearchParams(saved.filters[0]!.query).get("q")).toBe("route:/orders duration:>10ms");
  });

  test("the exceptions fixtures group throws by class and site, and a group lists its requests", () => {
    expect(groups.groups.length).toBeGreaterThan(0);
    for (const one of groups.groups) {
      expect(one.chart.length).toBe(24);
      expect(one.chart.reduce((a, b) => a + b, 0)).toBe(one.count);
      expect(one.routes.length).toBeLessThanOrEqual(5);
    }
    expect(group.requests.length).toBe(group.group.count);
    for (const row of group.requests) expect(row.exception).toEqual({ class: group.group.class, file: group.group.file, line: group.group.line });
  });

  test("the runs fixtures are one page, newest first, and a failed run has its exception", () => {
    const ids = runPage.runs.map((row) => row.id);
    expect(ids).toEqual([...ids].sort((a, b) => b - a));
    expect(new Set(runPage.runs.map((row) => row.of))).toEqual(new Set(["schedule", "queue", "command"]));
    const failed = runPage.runs.find((row) => row.outcome === "failed");
    expect(failed?.exception).not.toBeNull();
    expect(runDetail.run.trace).toBe(failed!.trace);
    expect(runDetail.exception?.frames?.length).toBeGreaterThan(0);
    expect(runDetail.events.length).toBeGreaterThan(0);
    expect(group.runs).toEqual([]);
  });

  test("the mail fixtures are one page, newest first, and the message is the list's oldest", () => {
    const ids = mailPage.mails.map((row) => row.id);
    expect(ids).toEqual([...ids].sort((a, b) => b - a));
    expect(mailDetail.id).toBe(ids.at(-1)!);
    expect(mailDetail.message.attachments?.some((file) => file.content_id)).toBe(true);
  });

  test("a group's link names its class and site, and reads back", () => {
    const key = { class: "Shop\\OutOfStock", file: "src/Shop/Orders.nvs", line: 42 };
    expect(exceptionQuery(key)).toBe("class=Shop%5COutOfStock&file=src%2FShop%2FOrders.nvs&line=42");
    expect(exceptionKey(exceptionQuery(key))).toEqual(key);
    expect(exceptionKey("class=A&file=b.nvs")).toBeNull();
    expect(exceptionKey("")).toBeNull();
  });

  test("the settings fixture has an editor and a path mapping", () => {
    expect(saved.editor).toBe("custom");
    expect(saved.editor_template).toContain("{file}");
    expect(saved.path_mappings.length).toBeGreaterThan(0);
  });

  test("the coverage fixture counts lines of a file the source fixture has", () => {
    const lines = counted.files[text.file];
    expect(lines).toBeDefined();
    const total = text.text.split("\n").length;
    for (const line of Object.keys(lines!)) expect(Number(line)).toBeLessThanOrEqual(total);
  });

  test("a line's heat is 0 when it did not run, and rises on a log scale to 4", () => {
    expect(heat(0, 100)).toBe(0);
    expect(heat(1, 1)).toBe(4);
    expect(heat(1, 100)).toBe(1);
    expect(heat(100, 100)).toBe(4);
    expect(heat(10, 100)).toBeGreaterThan(heat(2, 100));
  });

  test("a pasted traceresponse value or trace id gives its key", () => {
    expect(traceKey("00-4BF92F3577B34DA6A3CE929D0E0E4736-00f067aa0ba902b7-01")).toEqual({
      trace: "4bf92f3577b34da6a3ce929d0e0e4736",
      span: "00f067aa0ba902b7",
    });
    expect(traceKey(" 4bf92f3577b34da6a3ce929d0e0e4736 ")).toEqual({ trace: "4bf92f3577b34da6a3ce929d0e0e4736" });
    expect(traceKey("/orders/7")).toBeNull();
  });
});
