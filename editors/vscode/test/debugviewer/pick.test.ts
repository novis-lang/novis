// *Open Debug Viewer*'s choice of the service to open, over the rows `nvs debug list --json` prints
// and the links the developer pasted (`rule:ide/the-debug-viewer-opens-from-one-button`).
//
// Each case is a list of services: one of the workspace, one elsewhere, several, none, and a
// `config` source. `src/debugpick.ts` imports nothing from the editor, so it runs in plain Node.

import * as assert from "node:assert/strict";
import { join, resolve } from "node:path";

import { Listed, choose, fromLink, keyOf, parseList, serves } from "../../src/debugpick";

const WORKSPACE = resolve("/work/shop");
const ELSEWHERE = resolve("/work/blog");
const TOKEN = "0123456789abcdef0123456789abcdef";

function entry(project: string, port: number): Listed {
  return {
    url: `http://127.0.0.1:${port}/?token=${TOKEN}`,
    embed: `http://127.0.0.1:${port}/embed/${TOKEN}/`,
    project,
    data: join(project, ".nvsdata"),
    source: "entry",
    checked: true,
  };
}

const CONFIGURED: Listed = {
  url: "https://debug.example.com/",
  embed: null,
  project: null,
  data: null,
  source: "config",
  checked: false,
};

describe("the debug viewer's choice", () => {
  it("opens the one service of the workspace", () => {
    const ours = entry(WORKSPACE, 8137);
    const choice = choose([entry(ELSEWHERE, 8138), ours], [], [WORKSPACE], undefined);
    assert.deepEqual(choice, { kind: "open", service: ours });
  });

  it("counts a service of a folder inside the workspace as the workspace's", () => {
    assert.ok(serves(entry(join(WORKSPACE, "api"), 8137), [WORKSPACE]));
    assert.ok(!serves(entry(ELSEWHERE, 8137), [WORKSPACE]));
    assert.ok(!serves(entry(resolve("/work/shop-old"), 8137), [WORKSPACE]));
  });

  it("opens the one service listed when none is of the workspace", () => {
    const other = entry(ELSEWHERE, 8138);
    assert.deepEqual(choose([other], [], [WORKSPACE], undefined), { kind: "open", service: other });
  });

  it("offers every service when several are listed, the workspace's first", () => {
    const ours = [entry(WORKSPACE, 8137), entry(join(WORKSPACE, "admin"), 8139)];
    const other = entry(ELSEWHERE, 8138);
    const choice = choose([other, ...ours], [], [WORKSPACE], undefined);
    assert.equal(choice.kind, "pick");
    assert.deepEqual(choice.kind === "pick" ? choice.rows : [], [...ours, other]);
  });

  it("offers the service last opened in this window first", () => {
    const ours = [entry(WORKSPACE, 8137), entry(join(WORKSPACE, "admin"), 8139)];
    const choice = choose(ours, [], [WORKSPACE], keyOf(ours[1]));
    assert.deepEqual(choice.kind === "pick" ? choice.rows : [], [ours[1], ours[0]]);
  });

  it("finds nothing when no service is listed and no link was pasted", () => {
    assert.deepEqual(choose([], [], [WORKSPACE], undefined), { kind: "none" });
  });

  it("opens the service the configuration's url names as the workspace's", () => {
    const choice = choose([entry(ELSEWHERE, 8138), CONFIGURED], [], [WORKSPACE], undefined);
    assert.deepEqual(choice, { kind: "open", service: CONFIGURED });
  });

  it("offers a pasted link beside the listed services", () => {
    const pasted = fromLink(`http://localhost:9000/?token=${TOKEN}`);
    assert.ok(pasted !== undefined);
    const choice = choose([entry(WORKSPACE, 8137)], [pasted], [WORKSPACE], undefined);
    assert.equal(choice.kind, "pick");
    assert.equal(choice.kind === "pick" ? choice.rows.length : 0, 2);
  });
});

describe("the list and a pasted link", () => {
  it("reads the rows of nvs debug list --json and skips what it cannot read", () => {
    const rows = parseList(JSON.stringify([
      { url: "http://127.0.0.1:8137/?token=x", embed: "http://127.0.0.1:8137/embed/x/", project: WORKSPACE,
        data: "/d", source: "entry", checked: true },
      { url: "https://debug.example.com/", embed: null, project: null, data: null, source: "config", checked: false },
      { url: 3, source: "entry" },
      "text",
    ]));
    assert.equal(rows.length, 2);
    assert.equal(rows[1]?.source, "config");
    assert.deepEqual(parseList("not json"), []);
  });

  it("makes the embed link of a pasted link from its token", () => {
    const row = fromLink(` http://127.0.0.1:8137/?token=${TOKEN} `);
    assert.equal(row?.embed, `http://127.0.0.1:8137/embed/${TOKEN}/`);
    assert.equal(fromLink("http://127.0.0.1:8137/"), undefined);
    assert.equal(fromLink(`file:///etc/passwd?token=${TOKEN}`), undefined);
  });

  it("remembers a row with no data folder by its link without the token", () => {
    const row = fromLink(`http://127.0.0.1:8137/?token=${TOKEN}`);
    assert.ok(row !== undefined);
    assert.equal(keyOf(row), "http://127.0.0.1:8137/");
  });
});
