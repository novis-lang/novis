// `bun nv work-matrix`: the lines and records it reads, the sums it makes, its arguments, and `-` for a
// count a command does not print.

import { describe, expect, test } from "bun:test";
import { cellsOf, COLUMNS, compileCounts, compileLine, edited, indexCounts, messageCounts, parseArgs, recordCounts, serveConfig, since, summed, tableLines, type Counts } from "../cmd/work-matrix.ts";

const cell = (counts: Counts, column: (typeof COLUMNS)[number]) => cellsOf(counts)[COLUMNS.indexOf(column)];

describe("bun nv work-matrix", () => {
  test("a compile line with whole=miss why= gives whole as miss:<why>, and its counts by name", () => {
    const counts = compileCounts("compile: whole=miss why=changed:src\\C1\\Publish.nvs tokens=10 read=32 records=31 checked=1 lowered=32 functions=304 reused=303 emitted=1");
    expect(cell(counts, "whole")).toBe("miss:changed:src\\C1\\Publish.nvs");
    expect(cell(counts, "read")).toBe("32");
    expect(cell(counts, "emitted")).toBe("1");
    expect(cell(counts, "reused")).toBe("303");
  });

  test("a compile line without whole gives -, and so does every count it does not print", () => {
    const counts = compileCounts("compile: tokens=84776 nodes=34627 resolved=138 read=81 listed=2 records=0 facts=0 checked=81 lowered=81");
    expect(cell(counts, "whole")).toBe("-");
    expect(cell(counts, "parsed")).toBe("-");
    expect(cell(counts, "emitted")).toBe("-");
    expect(cell(counts, "stat")).toBe("-");
    expect(cell(counts, "checked")).toBe("81");
    expect(cell(counts, "records")).toBe("0");
    expect(compileCounts("compile: whole=hit read=0").get("whole")).toBe("hit");
  });

  test("the compile line of an output is its last one with counts, and the no-manifest line is not one", () => {
    expect(compileLine("warning\ncompile: read=1 checked=1\ncompile: no manifest written: not-whole:folder\n")).toBe("compile: read=1 checked=1");
    expect(compileLine("no errors\n")).toBeNull();
  });

  test("a program reloaded record gives its counts, its placed bytes are not files placed, and other records give null", () => {
    const line = '{"level":"info","message":"program reloaded","entry":"public/index.nvs","checked":1,"lowered":81,"emitted":1,"reused":684,"placed":4096,"placed_files":1,"parsed":1}';
    const counts = recordCounts(line)!;
    expect(cell(counts, "checked")).toBe("1");
    expect(cell(counts, "placed")).toBe("1");
    expect(cell(counts, "parsed")).toBe("1");
    expect(cell(counts, "records")).toBe("-");
    expect(recordCounts('{"message":"program stored","written":3}')).toBeNull();
    expect(recordCounts('{"message":"program loaded","whole":"miss","why":"none","checked":81}')!.get("whole")).toBe("miss:none");
  });

  test("a scenario's records are summed, each count over the records that have it, with the first whole", () => {
    const a = recordCounts('{"message":"program loaded","whole":"hit","checked":0,"lowered":81}')!;
    const b = recordCounts('{"message":"program reloaded","checked":2,"lowered":81,"emitted":3}')!;
    const sum = summed([a, b]);
    expect(cell(sum, "whole")).toBe("hit");
    expect(cell(sum, "checked")).toBe("2");
    expect(cell(sum, "lowered")).toBe("162");
    expect(cell(sum, "emitted")).toBe("3");
    expect(cell(summed([]), "checked")).toBe("-");
  });

  test("a message work line adds its index and thread parts", () => {
    const counts = messageCounts("message work: textDocument/didChange; index parsed=1 checked=1 resolved=0 read=2; thread parsed=1 checked=2 resolved=0 read=0");
    expect(cell(counts, "parsed")).toBe("2");
    expect(cell(counts, "checked")).toBe("3");
    expect(cell(counts, "read")).toBe("2");
  });

  test("an index work line adds its index part and its server part, and leaves the time out", () => {
    const counts = indexCounts("index work: parsed=100 checked=86 planned=86 resolved=1 read=90; server work: resolved=2 read=102; took 812 ms");
    expect(cell(counts, "parsed")).toBe("100");
    expect(cell(counts, "read")).toBe("192");
    expect(counts.has("took")).toBe(false);
  });

  test("a watch pass's own counts take the earlier pass's process totals away, and keep its per-pass counts", () => {
    const first = compileCounts("compile: read=86 listed=8 records=0 checked=87");
    const second = since(compileCounts("compile: read=172 listed=16 records=0 checked=1"), first);
    expect(cell(second, "read")).toBe("86");
    expect(cell(second, "checked")).toBe("1");
  });

  test("the arguments: 1,16 and every command by default, one or two sizes, a subset of the commands", () => {
    expect(parseArgs([])).toEqual({ copies: [1, 16], only: ["check", "run", "test", "watch", "serve", "lsp"], exe: "", record: "" });
    expect(parseArgs(["--copies", "4", "--only", "lsp,run", "--exe", "a/nvs", "--record", "out.md"])).toEqual({ copies: [4], only: ["run", "lsp"], exe: "a/nvs", record: "out.md" });
    expect(parseArgs(["--copies", "1,2,3"])).toContain("--copies");
    expect(parseArgs(["--copies", "0"])).toContain("--copies");
    expect(parseArgs(["--only", "build"])).toContain("--only");
    expect(parseArgs(["--record"])).toContain("--record");
    expect(parseArgs(["--max"])).toContain("unknown argument");
  });

  test("a table prints two sizes side by side, and a row a size did not reach as error", () => {
    const rows = new Map([["run warm", new Map([[1, compileCounts("compile: whole=hit read=0")], [16, compileCounts("compile: whole=hit read=0")]])], ["run cold", new Map([[1, compileCounts("compile: read=32")]])]]);
    const lines = tableLines(rows, [1, 16]);
    expect(lines[2]).toContain("hit / hit");
    expect(lines[2]).toContain("0 / 0");
    expect(lines[3]).toContain("- / error");
  });

  test("each edit changes one thing of the text before it, and a body edit applies after another", () => {
    const text = "final class P\n{\n    // Starts.\n    public function constructor() {}\n\n    private function waitOf(): string\n    {\n        return ' It is pending until ' . 1;\n    }\n}\n";
    const body = edited(text, "body", 1);
    expect(body).toContain("' It is pending (edit 1) until '");
    const comment = edited(body, "comment", 2);
    expect(comment).toContain("    // work-matrix edit 2\n    public function constructor()");
    expect(edited(comment, "body", 3)).toContain("(edit 3)");
    expect(edited(comment, "body", 3)).toContain("// work-matrix edit 2");
    expect(() => edited("class A {}", "comment", 1)).toThrow();
  });

  test("the server's configuration has no scheduled job, and runs in development mode with a JSON log", () => {
    const toml = '[server]\nlisten = ["x"]\n\n[[schedule]]\nname = "daily"\ncron = "0 3 * * *"\n\n[capabilities.net]\ninternal = []\n';
    const config = serveConfig(toml);
    expect(config).not.toContain("schedule");
    expect(config).not.toContain("daily");
    expect(config).toContain("[capabilities.net]");
    expect(config).toContain('default = "development"');
    expect(config).toContain('format = "json"');
    expect(config).toContain('revalidate_freq = "1h"');
  });
});
