// `bun nv work-matrix`: the lines and records it reads, the sums it makes, its arguments, `-` for a
// count a command does not print, and its three bounds judged on fixed rows.

import { describe, expect, test } from "bun:test";
import {
  cellsOf,
  COLUMNS,
  compileCounts,
  compileLine,
  compileRecord,
  completeFailures,
  edited,
  flatFailures,
  indexCounts,
  messageCounts,
  orderFailures,
  parseArgs,
  recordCounts,
  serveConfig,
  since,
  storedAll,
  summed,
  tableLines,
  type Args,
  type Counts,
  type Rows,
} from "../cmd/work-matrix.ts";

const cell = (counts: Counts, column: (typeof COLUMNS)[number]) => cellsOf(counts)[COLUMNS.indexOf(column)];
/** Counts from `key=value` pairs. */
const c = (pairs: string) => compileCounts(`compile: ${pairs}`);
/** Rows of one size or two, from each row's pairs. */
const rowsOf = (rows: Record<string, string[]>): Rows => new Map(Object.entries(rows).map(([name, per]) => [name, new Map(per.map((p, i) => [i === 0 ? 1 : 16, c(p)]))]));
const DEFAULTS: Args = { copies: [1, 16], only: ["check", "run", "test", "watch", "serve", "lsp"], exe: "", record: "", complete: false, maxFlat: [], order: false, steps: false };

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

  test("a program reloaded record gives its counts, its placed bytes are not files placed, and an unsummed record gives null", () => {
    const line = '{"level":"info","msg":"program reloaded","entry":"public/index.nvs","checked":1,"lowered":81,"emitted":1,"reused":684,"placed":4096,"placed_files":1,"parsed":1}';
    const counts = recordCounts(line)!;
    expect(cell(counts, "checked")).toBe("1");
    expect(cell(counts, "placed")).toBe("1");
    expect(cell(counts, "parsed")).toBe("1");
    expect(cell(counts, "records")).toBe("-");
    expect(recordCounts('{"msg":"program unloaded","units":3}')).toBeNull();
    expect(recordCounts('{"msg":"program loaded","whole":"miss","why":"none","checked":81}')!.get("whole")).toBe("miss:none");
  });

  test("a program stored record gives its store writes alone, and a stopped compile's why is not a miss", () => {
    const stored = recordCounts('{"msg":"program stored","entry":"public/index.nvs","written":3,"store_writes":5}')!;
    expect([...stored.keys()]).toEqual(["store_writes"]);
    expect(cell(summed([recordCounts('{"msg":"program reloaded","checked":1,"store_writes":0}')!, stored]), "store_writes")).toBe("5");
    const stopped = recordCounts('{"level":"debug","msg":"program compile stopped","entry":"public/index.nvs","why":"outdated","parsed":1,"stat":81,"store_reads":2,"store_writes":0}')!;
    expect(cell(stopped, "whole")).toBe("-");
    expect(cell(stopped, "stat")).toBe("81");
    expect(compileRecord('{"msg":"program compile stopped","why":"moved"}')).toBe(true);
    expect(compileRecord('{"msg":"program stored","store_writes":5}')).toBe(false);
  });

  test("a reload that emitted code owes its program stored record, and one that emitted none owes nothing", () => {
    const reloaded = '{"msg":"program reloaded","checked":1,"emitted":1}';
    expect(storedAll([reloaded])).toBe(false);
    expect(storedAll([reloaded, '{"msg":"program stored","store_writes":4}'])).toBe(true);
    expect(storedAll(['{"msg":"program reloaded","checked":0,"emitted":0}'])).toBe(true);
    expect(storedAll(['{"msg":"program loaded","whole":"hit","emitted":0}'])).toBe(true);
  });

  test("a scenario's records are summed, each count over the records that have it, with the first whole", () => {
    const a = recordCounts('{"msg":"program loaded","whole":"hit","checked":0,"lowered":81}')!;
    const b = recordCounts('{"msg":"program reloaded","checked":2,"lowered":81,"emitted":3}')!;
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
    expect(parseArgs([])).toEqual(DEFAULTS);
    expect(parseArgs(["--copies", "4", "--only", "lsp,run", "--exe", "a/nvs", "--record", "out.md"])).toEqual({ ...DEFAULTS, copies: [4], only: ["run", "lsp"], exe: "a/nvs", record: "out.md" });
    expect(parseArgs(["--max-flat", "serve", "--complete", "--steps"])).toEqual({ ...DEFAULTS, only: ["serve"], maxFlat: ["serve"], complete: true, steps: true });
    expect(parseArgs(["--copies", "1", "--order"])).toEqual({ ...DEFAULTS, copies: [1], order: true });
    expect(parseArgs(["--copies", "1", "--max-flat", "run"])).toContain("two sizes");
    expect(parseArgs(["--order", "--complete"])).toContain("--order");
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

  test("the server's configuration has no scheduled job, and runs in development mode with a JSON log at the debug level", () => {
    const toml = '[server]\nlisten = ["x"]\n\n[[schedule]]\nname = "daily"\ncron = "0 3 * * *"\n\n[capabilities.net]\ninternal = []\n';
    const config = serveConfig(toml);
    expect(config).not.toContain("schedule");
    expect(config).not.toContain("daily");
    expect(config).toContain("[capabilities.net]");
    expect(config).toContain('default = "development"');
    expect(config).toContain('format = "json"');
    expect(config).toContain('level = "debug"');
    expect(config).toContain('revalidate_freq = "1h"');
  });

  describe("--complete", () => {
    const check = "parsed=81 read=81 checked=81 lowered=81 stat=90 store_reads=0 store_writes=81 records=0";
    // `check` keeps no manifest, so its warm row prints no `whole` and parses and lowers what it reads.
    const warm = "parsed=81 read=81 checked=0 lowered=81 stat=90 store_reads=81 store_writes=0 records=81";
    const run = "whole=hit parsed=0 read=0 checked=0 lowered=0 emitted=0 reused=304 placed_files=32 stat=40 store_reads=33 store_writes=0 records=0";

    test("holds when every row printed every counter, a cold start parsed what it checked, and a warm start did no work", () => {
      const rows = rowsOf({ "check cold": [check, check], "check warm": [warm, warm], "run warm": [run, run] });
      expect(completeFailures(rows, [1, 16]).failures).toEqual([]);
    });

    test("fails on a row that did not run, a counter not printed, a parse not counted, and work on a warm start", () => {
      const rows = rowsOf({
        "check cold": [check, check.replace("parsed=81", "parsed=80")],
        "check warm": [warm.replace("stat=90 ", ""), warm],
        "run warm": [run.replace("whole=hit", "whole=miss why=none"), run.replace("lowered=0", "lowered=32")],
      });
      rows.set("check body", new Map());
      const { failures } = completeFailures(rows, [1, 16]);
      expect(failures).toEqual([
        "check cold at 16: parsed 80 files and checked 81, so some parses were not counted",
        "check warm at 1: no stat",
        "run warm at 1: whole is miss:none, not hit",
        "run warm at 16: lowered is 32, not 0",
        "check body at 1: the row did not run",
        "check body at 16: the row did not run",
      ]);
    });

    test("a server row whose record did not come is a finding, and is not judged", () => {
      const rows = rowsOf({ "serve unload+body": ["whole=no-record", "whole=no-record"] });
      expect(completeFailures(rows, [1, 16])).toEqual({ failures: [], findings: ["serve unload+body at 1: no-record", "serve unload+body at 16: no-record"] });
    });
  });

  describe("--max-flat", () => {
    test("a new process may stat once per loaded file, and holds while the records, the parts and the code stay equal", () => {
      const one = "loaded=81 listed=9 parsed=81 read=81 checked=1 lowered=1 stat=90 store_reads=81 store_writes=2 records=80";
      const many = "loaded=1281 listed=39 parsed=1281 read=1281 checked=1 lowered=1 stat=1320 store_reads=1281 store_writes=2 records=1280";
      expect(flatFailures(rowsOf({ "check body": [one, many], "check comment": [one, many] }), [1, 16], ["check"])).toEqual([]);
    });

    test("a new process fails on a second checked file and on a stat above one per loaded file and listed directory", () => {
      const one = "loaded=81 listed=9 checked=1 lowered=1 stat=90 store_writes=2";
      const many = "loaded=1281 listed=39 checked=2 lowered=1 stat=1321 store_writes=2";
      expect(flatFailures(rowsOf({ "check body": [one, many], "check comment": [one, one] }), [1, 16], ["check"])).toEqual([
        "check body: checked is 1 at 1 and 2 at 16",
        "check body at 16: stat is 1321, above one per loaded file and listed directory (1320)",
      ]);
    });

    test("a run reads four stored files per loaded file and three per program, and no more", () => {
      const at = (reads: number) => `loaded=32 checked=1 lowered=1 emitted=1 store_reads=${reads} store_writes=36`;
      expect(flatFailures(rowsOf({ "run body": [at(129), at(129)], "run comment": [at(131), at(131)] }), [1, 16], ["run"])).toEqual([]);
      expect(flatFailures(rowsOf({ "run body": [at(129), at(132)], "run comment": [at(129), at(129)] }), [1, 16], ["run"])).toEqual([
        "run body at 16: store_reads is 132, above the stored files of each loaded file (131)",
      ]);
    });

    test("a long-lived process keeps every column equal but stat, which its first row's files bound", () => {
      const first = ["checked=81 lowered=81", "checked=1281 lowered=1281"];
      const body = ["parsed=1 checked=1 lowered=1 emitted=1 stat=81", "parsed=1 checked=1 lowered=1 emitted=1 stat=1281"];
      const rows = rowsOf({ "serve cold": first, "serve body": body, "serve comment": body });
      expect(flatFailures(rows, [1, 16], ["serve"])).toEqual([]);
      rows.set("serve comment", rowsOf({ x: [body[0]!, body[1]!.replace("checked=1 ", "checked=2 ").replace("stat=1281", "stat=1282")] }).get("x")!);
      expect(flatFailures(rows, [1, 16], ["serve"])).toEqual([
        "serve comment: checked is 1 at 1 and 2 at 16",
        "serve comment at 16: stat is 1282, above one per loaded file and listed directory (1281)",
      ]);
    });

    test("a server row that names its trace's paths may stat each once, past the same few calls of its look", () => {
      const first = ["checked=81", "checked=1281"];
      const body = ["checked=1 stat=93 traced=91", "checked=1 stat=1323 traced=1321"];
      const rows = rowsOf({ "serve cold": first, "serve body": body, "serve comment": body });
      expect(flatFailures(rows, [1, 16], ["serve"])).toEqual([]);
      rows.set("serve body", rowsOf({ x: [body[0]!, "checked=1 stat=1324 traced=1321"] }).get("x")!);
      rows.set("serve comment", rowsOf({ x: ["checked=1 stat=96 traced=91", "checked=1 stat=1326 traced=1321"] }).get("x")!);
      expect(flatFailures(rows, [1, 16], ["serve"])).toEqual([
        "serve body: the look before the compile is 2 stat at 1 and 3 at 16",
        "serve comment at 1: stat is 5 above the paths the trace names, more than the look's 4",
        "serve comment at 16: stat is 5 above the paths the trace names, more than the look's 4",
      ]);
    });

    test("a row whose record did not come fails, since its counts are unknown", () => {
      const rows = rowsOf({ "serve cold": ["checked=81", "checked=1281"], "serve body": ["checked=1", "whole=no-record"], "serve comment": ["checked=1", "checked=1"] });
      expect(flatFailures(rows, [1, 16], ["serve"])).toEqual(["serve body at 16: no-record"]);
    });
  });

  describe("--order", () => {
    const run = (last: string, twice: string) => ({ first: "check" as const, then: "run" as const, last: c(last), twice: c(twice), alone: c(last) });

    test("holds when a command after another counts what it counts after itself, whatever its whole", () => {
      expect(orderFailures([run("whole=miss why=none checked=0 lowered=0 emitted=0 store_writes=0", "whole=hit checked=0 lowered=0 emitted=0 store_writes=0")])).toEqual([]);
    });

    test("fails on records, parts or code the other command made it redo", () => {
      expect(orderFailures([run("checked=0 lowered=32 emitted=0 store_writes=32", "checked=0 lowered=0 emitted=0 store_writes=0")])).toEqual([
        "run after check: lowered is 32, and 0 after itself",
        "run after check: store_writes is 32, and 0 after itself",
      ]);
    });
  });
});
