import { expect, test } from "bun:test";
import { join } from "node:path";
import {
  codeLine,
  floorLine,
  largeEntry,
  median,
  parse,
  phases,
  rankCallers,
  rankDhat,
  readCode,
  readFloor,
  registryLine,
  render,
  siteTable,
  sweepCommands,
  workLine,
} from "../cmd/start-cost.ts";

test("start-cost takes 25 runs by default, and --runs a whole number of 1 or more", () => {
  expect(parse([])).toEqual({ runs: 25, floor: false });
  expect(parse(["--runs", "5"])).toEqual({ runs: 5, floor: false });
  expect(parse(["--runs"])).toBe("--runs needs a number");
  expect(parse(["--runs", "0"])).toBe("--runs needs a whole number of 1 or more, not 0");
  expect(parse(["--runs", "2.5"])).toBe("--runs needs a whole number of 1 or more, not 2.5");
  expect(parse(["--cold"])).toBe("unknown argument --cold");
});

test("--floor takes --runs beside it, in either order", () => {
  expect(parse(["--floor"])).toEqual({ runs: 25, floor: true });
  expect(parse(["--floor", "--runs", "3"])).toEqual({ runs: 3, floor: true });
  expect(parse(["--runs", "3", "--floor"])).toEqual({ runs: 3, floor: true });
  expect(parse(["--floor", "--runs"])).toBe("--runs needs a number");
});

test("--large takes --runs beside it, and never --floor", () => {
  expect(parse(["--large"])).toEqual({ runs: 25, floor: false, large: true });
  expect(parse(["--runs", "3", "--large"])).toEqual({ runs: 3, floor: false, large: true });
  expect(parse(["--large", "--floor"])).toBe("--floor, --large, --code and --profile are separate measurements; name one");
});

test("--code takes 3 runs by default and --copies, and --profile takes check or code", () => {
  expect(parse(["--code"])).toEqual({ runs: 3, floor: false, code: true });
  expect(parse(["--code", "--copies", "4", "--runs", "2"])).toEqual({ runs: 2, floor: false, code: true, copies: 4 });
  expect(parse(["--profile", "check"])).toEqual({ runs: 25, floor: false, profile: "check" });
  expect(parse(["--profile", "code"])).toEqual({ runs: 25, floor: false, profile: "code refs" });
  expect(parse(["--profile", "code", "--large"])).toEqual({ runs: 25, floor: false, large: true, profile: "code refs" });
  expect(parse(["--profile", "run"])).toBe("--profile needs a command: code or check");
  expect(parse(["--copies", "2"])).toBe("--copies goes with --code or --profile");
  expect(parse(["--code", "--profile", "check"])).toBe(
    "--floor, --large, --code and --profile are separate measurements; name one",
  );
});

test("the registry copy renames each copy and autoloads every one, with the first copy's routes alone", () => {
  const line = registryLine("/m", "/var/tmp/r", 18);
  expect(line).toContain("$(seq 18)");
  expect(line).toContain('"s/\\bRegistry\\b/Registry$k/g"');
  expect(line).toContain("prefix: 'Registry$k', code: true,$r tests: true");
  expect(line).toContain("then r=' routes: true,'");
  expect(line).toContain("/m/apps/registry/public/index.nvs");
});

test("the code line times each command at one core and at every core, and its output reads back by shape", () => {
  const line = codeLine("/t/nvs", "/var/tmp/r", 3);
  expect(line).toContain("$(seq 3)");
  expect(line).toContain("taskset -c 0 /usr/bin/time");
  expect(line).toContain("refs 'Registry1\\App'");
  expect(line).toContain("check public/index.nvs");
  const table = readCode(
    "run 0 one cold 3.60 10.00 3.50 2400000 0\nrun 0 one cold 3.40 9.00 0.50 2000000 0\nrun 1 all warm 1.10 0.70 0.10 140000 1\nnoise\n",
  );
  expect(table.get("code refs one cold")).toEqual({
    wall: [3.6, 3.4],
    cpu: [13.5, 9.5],
    peakKb: [2400000, 2000000],
    exits: new Set([0]),
  });
  expect(table.get("check all warm")?.exits).toEqual(new Set([1]));
});

test("a DHAT profile sums by the first nvs_ frame past the counting allocator", () => {
  const sites = rankDhat({
    ftbl: [
      "[root]",
      "0x1: malloc",
      "0x2: <nvs_runtime::budget::Accounting as core::alloc::global::GlobalAlloc>::alloc (budget.rs:1)",
      "0x3: alloc::string::String::clone",
      "0x4: nvs_hir::qname::QName::parse (qname.rs:120)",
      "0x5: nvs_lsp::index::settle (index.rs:9)",
    ],
    pps: [
      { tb: 100, tbk: 4, gb: 50, fs: [1, 2, 3, 4, 5] },
      { tb: 20, tbk: 1, gb: 0, fs: [1, 2, 4] },
      { tb: 7, tbk: 9, fs: [1, 5] },
      { tb: 1, tbk: 1, fs: [1] },
    ],
  });
  const parse = sites.find((s) => s.name === "nvs_hir::qname::QName::parse (qname.rs:120)");
  expect(parse).toEqual({ name: "nvs_hir::qname::QName::parse (qname.rs:120)", blocks: 5, bytes: 120, atPeak: 50 });
  expect(sites.find((s) => s.name === "nvs_lsp::index::settle (index.rs:9)")?.blocks).toBe(9);
  expect(sites.find((s) => s.name === "(no nvs_ frame)")?.bytes).toBe(1);
  const byBlocks = siteTable(sites, "blocks");
  expect(byBlocks[0]).toContain("nvs_lsp::index::settle");
  expect(byBlocks[0]).toContain("60.0%");
});

test("--callers ranks one site's stacks by the nvs_ frame below it", () => {
  const dhat = {
    ftbl: [
      "[root]",
      "0x1: malloc",
      "0x2: <nvs_runtime::budget::Accounting as core::alloc::global::GlobalAlloc>::alloc (budget.rs:1)",
      "0x3: nvs_syntax::parse (parse.rs:4)",
      "0x4: nvs_lsp::workers::run_jobs (workers.rs:9)",
      "0x5: nvs_lsp::index::settle (index.rs:9)",
      "0x6: nvs_hir::walk (walk.rs:2)",
    ],
    pps: [
      { tb: 100, tbk: 4, gb: 50, fs: [1, 2, 3, 4] },
      { tb: 20, tbk: 1, gb: 0, fs: [1, 2, 3, 5] },
      { tb: 7, tbk: 9, fs: [1, 2, 3, 4] },
      { tb: 5, tbk: 2, fs: [1, 3] },
      { tb: 1, tbk: 1, fs: [1, 6, 5] },
    ],
  };
  const callers = rankCallers(dhat, "nvs_syntax::parse");
  expect(callers).toEqual([
    { name: "nvs_lsp::workers::run_jobs (workers.rs:9)", blocks: 13, bytes: 107, atPeak: 50 },
    { name: "nvs_lsp::index::settle (index.rs:9)", blocks: 1, bytes: 20, atPeak: 0 },
    { name: "(no nvs_ caller)", blocks: 2, bytes: 5, atPeak: 0 },
  ]);
  expect(parse(["--callers", "parse"])).toEqual({ runs: 25, floor: false, callers: "parse" });
  expect(parse(["--profile", "code", "--callers", "parse"])).toEqual({ runs: 25, floor: false, profile: "code refs", callers: "parse" });
  expect(parse(["--callers"])).toBe("--callers needs the text of a site's name");
  expect(parse(["--code", "--callers", "parse"])).toBe("--callers goes alone or with --profile");
});

test("--callers matches a frame at any depth, and skips a library trait's glue below it", () => {
  const dhat = {
    ftbl: [
      "[root]",
      "0x1: <alloc::string::String as core::fmt::Write>::write_str (string.rs:1)",
      "0x2: <nvs_hir::qname::QName as core::fmt::Display>::fmt (qname.rs:272)",
      "0x3: <nvs_hir::qname::QName as alloc::string::SpecToString>::spec_to_string (string.rs:2)",
      "0x4: <nvs_hir::qname::QName as alloc::string::ToString>::to_string (string.rs:3)",
      "0x5: nvs_hir::symbol::declare (symbol.rs:166)",
      "0x6: nvs_ir::lower::emit (mod.rs:9)",
    ],
    pps: [
      { tb: 10, tbk: 3, gb: 4, fs: [1, 2, 3, 4, 5] },
      { tb: 6, tbk: 2, fs: [1, 2, 6] },
      { tb: 1, tbk: 1, fs: [6] },
    ],
  };
  expect(rankCallers(dhat, "to_string")).toEqual([{ name: "nvs_hir::symbol::declare (symbol.rs:166)", blocks: 3, bytes: 10, atPeak: 4 }]);
  expect(rankCallers(dhat, "QName as core::fmt::Display")).toEqual([
    { name: "nvs_hir::symbol::declare (symbol.rs:166)", blocks: 3, bytes: 10, atPeak: 4 },
    { name: "nvs_ir::lower::emit (mod.rs:9)", blocks: 2, bytes: 6, atPeak: 0 },
  ]);
});

test("the large entry autoloads each copy and names each copy's Hub", () => {
  const text = largeEntry(3);
  expect(text.startsWith("<?nvs\n")).toBe(true);
  expect(text).toContain("autoload('./Shop3', { prefix: 'Shop3', code: true, routes: true, commands: true });");
  expect(text).toContain("$sum = $sum + Shop2\\Hub::reach();");
  expect(text).not.toContain("Shop4");
  expect(text.endsWith('echo "ready\\n";\n')).toBe(true);
});

test("the floor line runs both binaries in each round, and its output reads back by binary", () => {
  const line = floorLine("/var/tmp/t/release", 4);
  expect(line).toContain("$(seq 4)");
  expect(line).toContain("/var/tmp/t/release/nvs --version");
  expect(line).toContain("/var/tmp/t/release/nvs-serve-probe --help");
  const table = readFloor(
    "size nvs 1000\nsize nvs-serve-probe 10\nrun nvs 2000000 300 1\nrun nvs-serve-probe 1000000 90 0\nnoise\nrun nvs 4000000 310 0\n",
  );
  expect(table.get("nvs")).toEqual({ bytes: 1000, ms: [2, 4], minor: [300, 310], major: [1, 0] });
  expect(table.get("nvs-serve-probe")?.minor).toEqual([90]);
  expect(readFloor("").size).toBe(0);
});

test("the median of an even count is the mean of its two middle values", () => {
  expect(median([3, 1, 2])).toBe(2);
  expect(median([4, 1, 3, 2])).toBe(2.5);
  expect(median([])).toBeNaN();
});

test("a phases line reads into a table by phase, and each row gives its share of the allocations", () => {
  const stderr = "compile: tokens=2\r\nphases: configuration.allocations=25 configuration.read=0 core.allocations=75 core.read=1\n";
  const table = phases(stderr);
  expect([...table.keys()]).toEqual(["configuration", "core"]);
  expect(table.get("core")?.get("read")).toBe(1);
  const rows = render(table);
  expect(rows[0]).toContain("share");
  expect(rows[1]).toMatch(/^configuration\s+25\b.*25\.0%$/);
  expect(rows[2]).toMatch(/^core\s+75\b.*75\.0%$/);
  expect(phases("compile: tokens=2\n").size).toBe(0);
});

test("the sweep writes under out/ alone, and its counts are the work: line", () => {
  const dir = join("p", "prog");
  const commands = sweepCommands(dir);
  expect(commands.map(([name]) => name)).toContain("code outline");
  const written = commands.flatMap(([, argv]) => argv.filter((arg) => arg.startsWith(dir)));
  expect(written).toEqual([join(dir, "out", "exe"), join(dir, "out", "doc")]);
  expect(workLine("compile: x=1\r\nwork: read=2 parsed=3\n")).toBe("read=2 parsed=3");
  expect(workLine("nothing\n")).toBe("(no work: line)");
});
