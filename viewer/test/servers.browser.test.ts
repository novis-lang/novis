import { afterAll, beforeAll, describe, expect, test } from "bun:test";
import { join } from "node:path";
import { Browser, EXE } from "../../tools/nv/test/chromium.ts";
import type { CaptureArm, Captures, RequestPage, ServerList, Settings } from "../src/api.ts";
import { DIST } from "../build.ts";
import capturesFixture from "./fixtures/captures.json";
import requestsFixture from "./fixtures/requests.json";
import serversFixture from "./fixtures/servers.json";
import settingsFixture from "./fixtures/settings.json";

// The servers on the rail, the captures page and a group's page in a real Chromium, over the committed
// bundle. The server below stands in for the developer's `nvs debug`: it serves `/api/servers` and
// `/api/captures` from the fixtures `remote_debug_client.rs` writes, and the request list from
// `requests.json`. It notes the `remote` of every request, so a case can see where the viewer sent it.
// The server `two` gives the error of a key it does not list, and `gone` the error of a fingerprint
// that changed, as `crates/nvs-cli/src/debug/remote.rs` words them.

const PAGE = `<!doctype html><html lang="en"><head><meta charset="utf-8"><link rel="stylesheet" href="/viewer.css"></head>
<body><div id="app"></div><script type="module" src="/viewer.js"></script></body></html>`;

const list = serversFixture as ServerList;
const page = requestsFixture as RequestPage;

/** The `remote` of every API request, in order. `-` for this machine. */
let remotes: string[] = [];
/** The body of every `POST /api/captures`, with where it was sent. */
let arms: Array<{ at: string; body: CaptureArm }> = [];
let settings: Settings = settingsFixture as Settings;

function reset() {
  remotes = [];
  arms = [];
  settings = structuredClone(settingsFixture as Settings);
}

function json(body: unknown, status = 200): Response {
  return Response.json(body, { status });
}

/** The error the local service gives for each server that cannot be reached. */
const FAILS: Record<string, string> = {
  two: `the server \`two\` did not accept your key. Its \`[debug.remote] keys\` must list \`${list.key}\`.`,
  gone:
    "the server `gone` presented the certificate fingerprint `sha256:NEWNEWNEWNEWNEWNEWNEWNEWNEWNEWNEWNEWNEWNEWN=`, and line 20 of `nvs.toml` pins `sha256:47DEQpj8HBSa+/TImW+5JCeuQeRkm5NMpJWZG3hSuFU=`. Nothing was sent to it.",
};

let server: ReturnType<typeof Bun.serve> | undefined;
let browser: Browser;

beforeAll(async () => {
  if (!EXE) return;
  server = Bun.serve({
    port: 0,
    hostname: "127.0.0.1",
    idleTimeout: 0,
    async fetch(req) {
      const url = new URL(req.url);
      if (url.pathname === "/viewer.js") return new Response(Bun.file(join(DIST, "viewer.js")), { headers: { "content-type": "text/javascript" } });
      if (url.pathname === "/viewer.css") return new Response(Bun.file(join(DIST, "viewer.css")), { headers: { "content-type": "text/css" } });
      if (!url.pathname.startsWith("/api/")) return new Response(PAGE, { headers: { "content-type": "text/html; charset=utf-8" } });
      const remote = url.searchParams.get("remote");
      const group = url.searchParams.get("group");
      remotes.push(remote ?? (group ? `group ${group}` : "-"));
      if (url.pathname === "/api/servers") return json(list);
      if (url.pathname === "/api/settings" && req.method === "GET") return json(settings);
      if (url.pathname === "/api/settings" && req.method === "PUT") {
        settings = (await req.json()) as Settings;
        return json(settings);
      }
      if (remote && FAILS[remote]) return json({ error: FAILS[remote], server: remote }, 502);
      if (group === "shop" && url.pathname === "/api/requests") {
        return json({
          requests: page.requests.slice(0, 2).map((row, n) => ({ ...row, server: n === 0 ? "one" : "two" })),
          servers: { one: { watermark: 3, older: null }, two: { watermark: 4, older: null }, gone: { missing: "the connection was refused" } },
        });
      }
      if (group === "shop" && url.pathname === "/api/captures" && req.method === "GET") {
        const ceiling = (capturesFixture as Captures).ceiling;
        return json({ armed: [], ended: [], servers: { one: { ceiling }, two: { ceiling: { allow: ["requests"], max_window_seconds: 300 } } } });
      }
      if (url.pathname === "/api/captures" && req.method === "GET") {
        return json(remote ? capturesFixture : { armed: [], ended: [], ceiling: null });
      }
      if (url.pathname === "/api/captures" && req.method === "POST") {
        arms.push({ at: remote ?? `group ${group}`, body: (await req.json()) as CaptureArm });
        return json(group ? { servers: { one: { servers: [{ pid: 1, id: "1-2" }] } } } : { servers: [{ pid: 1, id: "1-2" }] });
      }
      if (url.pathname === "/api/requests") return json(page);
      return json({ error: "not found" }, 404);
    },
  });
  browser = await Browser.launch("viewer-servers");
}, 60_000);

afterAll(async () => {
  await browser?.close();
  server?.stop(true);
}, 30_000);

async function waitFor(ok: () => boolean) {
  while (!ok()) await Bun.sleep(25);
}

/** A new tab at `path`, once the rail lists the servers. */
async function open(path: string) {
  const tab = await browser.tab();
  await browser.send("Page.navigate", { url: `${server!.url}${path.slice(1)}` }, tab.sessionId);
  await browser.until(`document.readyState == "complete" && document.querySelectorAll(".rail-servers .server-item").length >= 5`, tab.sessionId);
  return {
    until: (expression: string) => browser.until(expression, tab.sessionId),
    eval: (expression: string) => browser.eval(expression, tab.sessionId),
    /** Clicks the rail's server or group whose text is `name`. */
    pick: (name: string) =>
      browser.eval(`[...document.querySelectorAll(".rail-servers .server-item")].find((one) => one.textContent.trim() == ${JSON.stringify(name)}).click()`, tab.sessionId),
    close: async () => {
      await browser.eval(`sessionStorage.clear()`, tab.sessionId);
      await browser.send("Target.closeTarget", { targetId: tab.targetId });
    },
  };
}

describe.skipIf(!EXE)("the servers in Chromium", () => {
  test("the rail lists this machine, the project's servers and the group, and a pick sends every call there", async () => {
    reset();
    const tab = await open("/");
    expect(await tab.eval(`[...document.querySelectorAll(".rail-servers .server-item")].map((one) => one.textContent.trim())`)).toEqual([
      "This machine",
      "one",
      "two",
      "gone",
      "Group shop",
    ]);
    expect(await tab.eval(`document.querySelector(".server-item[aria-pressed=true]").textContent.trim()`)).toBe("This machine");
    expect(await tab.eval(`document.querySelectorAll(".rail-servers .server-item")[1].title`)).toBe(
      "debug-one.example.com:9443. The project lists this server in nvs.toml:8.",
    );

    remotes = [];
    await tab.pick("one");
    await tab.until(`document.querySelector(".live.remote")?.textContent.trim() == "one"`);
    await waitFor(() => remotes.includes("one"));
    // Every call goes to `one`. The two routes only this machine answers stay here.
    expect(remotes.filter((one) => one !== "one" && one !== "-")).toEqual([]);
    // The banner names who records on the server, and when it ends.
    await tab.until(`!!document.querySelector(".capture-banner")`);
    expect(await tab.eval(`document.querySelector(".capture-banner").textContent.trim()`)).toBe("ana records everything. It ends in 59 s.");
    await tab.close();
  }, 30_000);

  test("a key the server does not list and a changed fingerprint each show the line to copy", async () => {
    reset();
    const tab = await open("/");
    await tab.pick("two");
    await tab.until(`!!document.querySelector(".server-problem .copy-line")`);
    expect(await tab.eval(`document.querySelector(".server-problem .copy-line").textContent`)).toBe(`{ name = "your-name", key = "${list.key}" },`);

    await tab.pick("gone");
    await tab.until(`document.querySelector(".server-problem")?.textContent.includes("gone")`);
    await tab.until(`!!document.querySelector(".server-problem .copy-line")`);
    expect(await tab.eval(`document.querySelector(".server-problem .copy-line").textContent`)).toBe(
      `fingerprint = "sha256:NEWNEWNEWNEWNEWNEWNEWNEWNEWNEWNEWNEWNEWNEWN="`,
    );
    expect(await tab.eval(`document.querySelector(".server-problem").textContent`)).toContain("in nvs.toml:20");

    await tab.eval(`[...document.querySelectorAll(".server-problem button")].find((one) => one.textContent == "Show this machine").click()`);
    await tab.until(`!document.querySelector(".server-problem") && !document.querySelector(".live.remote")`);
    await tab.close();
  }, 30_000);

  test("the capture dialog offers only what the server allows, and Record everything arms all of it for the longest window", async () => {
    reset();
    const tab = await open("/");
    await tab.pick("one");
    await tab.eval(`document.querySelector('.rail a[href="/captures"]').click()`);
    await tab.until(`document.querySelectorAll(".captures tbody tr").length == 1`);
    expect(await tab.eval(`document.querySelector(".captures tbody td").textContent`)).toBe("ana");

    await tab.eval(`[...document.querySelectorAll(".captures-view button")].find((one) => one.textContent == "Record requests").click()`);
    await tab.until(`!!document.querySelector("dialog.arm-capture[open]")`);
    expect(await tab.eval(`[...document.querySelectorAll("dialog.arm-capture fieldset input")].map((one) => one.name)`)).toEqual([
      "record-requests",
      "record-queries",
    ]);
    expect(await tab.eval(`document.querySelector("dialog.arm-capture input[name=minutes]").max`)).toBe("15");
    await tab.eval(`document.querySelector("dialog.arm-capture .record-everything").click()`);
    await waitFor(() => arms.length === 1);
    expect(arms[0]).toEqual({ at: "one", body: { scope: { kind: "everything" }, records: ["requests", "queries"], seconds: 900 } });
    await tab.until(`!document.querySelector("dialog.arm-capture[open]")`);
    await tab.close();
  }, 30_000);

  test("a group's page merges its servers' requests, names a missing one, and arms within every server's ceiling", async () => {
    reset();
    const tab = await open("/");
    await tab.pick("Group shop");
    await tab.until(`document.querySelectorAll(".group-requests tbody tr").length == 2`);
    expect(await tab.eval(`[...document.querySelectorAll(".group-requests tbody tr")].map((row) => row.cells[0].textContent)`)).toEqual(["one", "two"]);
    expect(await tab.eval(`document.querySelector(".group-view .server-problem").textContent`)).toContain("gone");

    await tab.eval(`[...document.querySelectorAll(".group-view button")].find((one) => one.textContent == "Record requests on every server").click()`);
    await tab.until(`!!document.querySelector("dialog.arm-capture[open]")`);
    await tab.eval(`document.querySelector("dialog.arm-capture .record-everything").click()`);
    await waitFor(() => arms.length === 1);
    expect(arms[0]).toEqual({ at: "group shop", body: { scope: { kind: "everything" }, records: ["requests"], seconds: 300 } });

    // A click on a request shows its server.
    await tab.eval(`document.querySelector(".group-requests tbody a").click()`);
    await tab.until(`document.querySelector(".live.remote")?.textContent.trim() == "one"`);
    await tab.close();
  }, 30_000);
});
