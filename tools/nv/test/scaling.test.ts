import { expect, test } from "bun:test";
import { join } from "node:path";
import {
  agrees, AREAS, type Batch, batchSizes, boundsOf, CEILING, clockFlat, compileCounts, COUNT_BOUND, countsAgree, increments, judgeCounts, type Judged, ladderOf, ladderSizes, LSP_URI, lspScript, missingAreas,
  HEADER_VALUE, PEAK_SLACK, PER_CONNECTION, peakGrows, perOpOf, printedFiles, printedInputs, proposed, rebased, roundsPlan, runsPerMutantGrow, serveShape, SHAPED_REQUESTS, slopeOf, START, withBatch, withRounds,
  commented, edited, reloadRecord, reloadWorkGrows,
} from "../cmd/scaling.ts";
import { lspFrame } from "../lib/lsp.ts";
import { ROOT } from "../lib/paths.ts";
import { envLines } from "../proofs/run.ts";

/** A ramp whose every count costs `cost(n)` at batch `n`, over `fixed` set-up. */
function ramp(cost: (n: number) => number, fixed = 1000): Batch[] {
  return batchSizes(100_000).slice(0, 4).map((size) => {
    const c = fixed + cost(size);
    return { size, counts: { statements: c, calls: c, allocations: c, bytes: c }, ns: 0 };
  });
}

test("the closing line passes the batch where it passed the bench's iterations, and nothing else moves", () => {
  const src = "<?nvs\n// bench: iterations 400_000\necho Bench::run($labels, 400_000) > 400000 ? 'done' : 'no', \"\\n\";\n";
  expect(withBatch(src, 400000, 32)).toBe("<?nvs\n// bench: iterations 400_000\necho Bench::run($labels, 32) > 400000 ? 'done' : 'no', \"\\n\";\n");
  expect(withBatch("echo Bench::run() > 400 ? 'done' : 'no';\n", 400, 32)).toBeNull();
  expect(withBatch("echo Bench::run(400, 400), \"\\n\";\n", 400, 32)).toBeNull();
  expect(withBatch("echo Bench::run(f(400)), \"\\n\";\n", 400, 32)).toBe("echo Bench::run(f(32)), \"\\n\";\n");
  // A bench that also answers requests calls it inside an `else` block, indented as `nvs fmt` writes it.
  expect(withBatch("} else {\n    echo Bench::run(256), \"\\n\";\n}\n", 256, 16)).toBe("} else {\n    echo Bench::run(16), \"\\n\";\n}\n");
});

test("batches double from the start, stay under the bench's own count and the ceiling, and start lower for a small bench", () => {
  const big = batchSizes(400_000);
  expect(big[0]).toBe(START);
  expect(big.at(-1)).toBe(CEILING);
  expect(big.every((s, i) => i === 0 || s === big[i - 1]! * 2)).toBe(true);
  expect(batchSizes(100)).toEqual([8, 16, 32, 64]);
  expect(batchSizes(64)).toEqual([4, 8, 16, 32]);
  expect(batchSizes(4)).toEqual([]);
});

test("a linear count agrees at four batches with slope 1, and a quadratic one agrees with slope 2 and fails", () => {
  const linear = ramp((n) => 7 * n);
  expect(countsAgree(linear)).toBe(true);
  const flat = judgeCounts(linear);
  expect(flat.over).toEqual([]);
  expect(flat.slopes.statements).toBeCloseTo(1, 6);
  const square = ramp((n) => n * n);
  expect(countsAgree(square)).toBe(true);
  const grows = judgeCounts(square);
  expect(grows.slopes.bytes).toBeCloseTo(2, 6);
  expect(grows.over).toHaveLength(4);
});

test("a count that does nothing per operation has no slope and agrees, and a stray jump does not agree", () => {
  expect(slopeOf([0, 0, 0])).toBeNull();
  expect(agrees([0, 0, 0])).toBe(true);
  expect(agrees([0, 0, 0.5])).toBe(false);
  expect(agrees([1, 1.4, 1])).toBe(false);
  expect(agrees([3, 3, 3])).toBe(true);
  expect(slopeOf([3, 3, 3])).toBe(1);
});

test("a copied config names the copy for a path in the copied folder, the original for any other, and leaves the rest", () => {
  const root = join(ROOT, ".agent-tmp", "scaling-test");
  const copied = join(ROOT, "benches", "members", "core", "Db");
  const copyDir = join(root, "benches", "members", "core", "Db");
  const text = 'entry = "benches/members/core/Db/connect.nvs"\nca = "tests"\nallow = ["fs.read"]\nurl = "redis://127.0.0.1:16379"\n';
  expect(rebased(text, ROOT, copyDir, copied, root)).toBe(
    'entry = "connect.nvs"\nca = "../../../../../../tests"\nallow = ["fs.read"]\nurl = "redis://127.0.0.1:16379"\n',
  );
});

test("a printing sibling's input replaces its bench's files, and its program replaces the bench only when one is printed", () => {
  const request = "--METHOD--\nPOST\n--BODY--\naaaa\n";
  const inputOnly = `// scaling: file body.nvsr\n${request}`;
  expect(printedInputs(inputOnly, ".agent-tmp/x/body.nvs")).toEqual([["body.nvsr", request]]);
  const both = "<?nvs\necho 1;\n// scaling: file help.in\nline\n// scaling: file help.env\nA=1\n";
  expect(printedInputs(both, ".agent-tmp/x/help.nvs")).toEqual([["help.nvs", "<?nvs\necho 1;\n"], ["help.in", "line\n"], ["help.env", "A=1\n"]]);
  // A name with a folder in it, or with an extension no proof reads, starts no file.
  expect(printedInputs("// scaling: file ../body.nvsr\nx\n", "b.nvs")).toEqual([["b.nvs", "// scaling: file ../body.nvsr\nx\n"]]);
  expect(printedInputs("// scaling: file body.txt\n", "b.nvs")).toEqual([["b.nvs", "// scaling: file body.txt\n"]]);
  expect(printedInputs("  \n", "b.nvs")).toEqual([]);
  // An `.env` line sets the text after its first `=`, and a line with no name sets nothing.
  expect(envLines("SHOP_A=1\r\nSHOP_B=x=y\n\n=lost\nnoequals\n")).toEqual({ SHOP_A: "1", SHOP_B: "x=y" });
});

test("a ladder declares its start, max and expect, defaults to kind run, and never expects quadratic", () => {
  const src = "<?nvs\n// scaling: start 100\n// scaling: max 100_000\n// scaling: expect nlogn\necho Bench::run(100), \"\\n\";\n";
  expect(ladderOf(src)).toEqual({ kind: "run", start: 100, max: 100000, expect: "nlogn", proposal: false, size: "", rounds: null });
  expect(ladderOf(src.replace("nlogn", "linear\n// scaling: proposal"))).toMatchObject({ expect: "linear", proposal: true });
  expect(ladderOf(src.replace("nlogn", "quadratic"))).toContain("never accepted");
  expect(ladderOf(src.replace("// scaling: max 100_000\n", ""))).toContain("needs");
  expect(ladderOf(src.replace("expect nlogn", "kind gpu"))).toContain("not one of");
  expect(ladderSizes(100, 1000)).toEqual([100, 200, 400, 800]);
});

test("a made-up linear ladder passes its bound, a quadratic one fails, and an n log n one passes `nlogn` alone", () => {
  expect(judgeCounts(ramp((n) => 9 * n), undefined, boundsOf("linear").count).over).toEqual([]);
  expect(judgeCounts(ramp((n) => n * n), undefined, boundsOf("nlogn").count).over).toHaveLength(4);
  const nlogn = ramp((n) => 50 * n * Math.log2(n));
  expect(judgeCounts(nlogn, undefined, boundsOf("nlogn").count).over).toEqual([]);
  expect(judgeCounts(nlogn, undefined, boundsOf("constant").count).over).toHaveLength(4);
  expect(boundsOf("linear")).toEqual({ count: COUNT_BOUND, clock: 1.5 });
});

test("a ladder marked proposal that grows waits for the user, and one that does not grow keeps its verdict", () => {
  const grows: Judged = { bench: "benches/scaling/arrays/sort.nvs", verdict: "grows", sizes: [16, 32, 64, 128], slopes: {}, clock: null, notes: ["bytes grows"] };
  const ladder = { kind: "run", start: 16, max: 128, expect: "linear", proposal: true, size: "", rounds: null };
  expect(proposed(grows, ladder).verdict).toBe("proposal");
  expect(proposed(grows, { ...ladder, proposal: false }).verdict).toBe("grows");
  expect(proposed({ ...grows, verdict: "flat" }, ladder).verdict).toBe("flat");
});

test("a server's peak memory may wander under the slack, and one that rises with the requests served fails", () => {
  const served = (peaks: number[]): Batch[] => peaks.map((peak, i) => ({ size: 64 << i, counts: { peak }, ns: 0 }));
  expect(peakGrows(served([20_900, 19_100, 19_700, 19_800]))).toBeNull();
  expect(peakGrows(served([20_000, 20_000, 20_000, 20_000 * (1 + PEAK_SLACK)]))).toBeNull();
  expect(peakGrows(served([20_000, 22_000, 26_000, 34_000]))).toBe("peak memory grows with requests served: 70% above its lowest at 512 requests");
});

test("a reload ladder raises its marked literal, reads the record's counts, and fails work that moves with the size", () => {
  expect(edited("return /*edit*/ 7;", 1)).toBe("return /*edit*/ 8;");
  expect(commented("f() {\n    return /*edit*/ 7;\n}", 2)).toBe("f() {\n    // comment edit 2\n    return /*edit*/ 7;\n}");
  expect(commented("return 7;", 2)).toBeNull();
  expect(edited("return 7;", 1)).toBeNull();
  const line = '{"level":"info","message":"program reloaded","entry":"app.nvs","checked":1,"compiled":1,"reused":440,"written":1}';
  expect(reloadRecord(line)).toEqual({ checked: 1, compiled: 1, written: 1, reused: 440 });
  expect(reloadRecord('{"message":"program reloaded","checked":1}')).toBeNull();
  expect(reloadRecord('{"message":"listening","checked":1,"compiled":1,"reused":2,"written":1}')).toBeNull();
  const ramp = (checked: number[]): Batch[] => checked.map((c, i) => ({ size: 55 << i, counts: { checked: c, compiled: 1, written: 1 }, ns: 0 }));
  expect(reloadWorkGrows(ramp([1, 1, 1, 1]))).toBeNull();
  expect(reloadWorkGrows(ramp([1, 1, 2, 4]))).toBe("checked moves with the program's size: 1 at 55, 1 at 110, 2 at 220, 4 at 440");
  expect(ladderOf("// scaling: kind reload\n// scaling: start 55\n// scaling: max 440\n// scaling: expect linear\n")).toMatchObject({ kind: "reload" });
  expect(printedFiles("<?nvs\n// scaling: file nvs.toml\n[mode]\n").files).toEqual([["nvs.toml", "[mode]\n"]]);
});

test("a mutation run's test runs per mutant stay flat as the suite grows, and runs that follow the suite fail", () => {
  const ramp = (runs: number[]): Batch[] => runs.map((r, i) => ({ size: 16 << i, counts: { mutants: 12, runs: r }, ns: 0 }));
  expect(runsPerMutantGrow(ramp([12, 12, 12, 12]))).toBeNull();
  expect(runsPerMutantGrow(ramp([12, 12, 13, 13]))).toBeNull();
  expect(runsPerMutantGrow(ramp([24, 48, 96, 192]))).toBe("test runs per mutant grow with the suite: 2.00 at 16 and 16.00 at 128");
});

test("a serve ladder's size defaults to requests, belongs to serve alone, and shapes each load", () => {
  const src = "// scaling: kind serve\n// scaling: start 16\n// scaling: max 128\n// scaling: expect linear\n";
  expect(ladderOf(src)).toMatchObject({ kind: "serve", size: "requests" });
  expect(ladderOf(`${src}// scaling: size headers\n`)).toMatchObject({ size: "headers" });
  expect(ladderOf(`${src}// scaling: size cookies\n`)).toContain("not one of");
  expect(ladderOf(src.replace("kind serve", "kind run") + "// scaling: size headers\n")).toContain("`serve` ladder alone");
  expect(ladderOf(src.replace("kind serve", "kind fetch"))).toMatchObject({ kind: "fetch", size: "" });
  expect(serveShape("requests", 64)).toEqual({ path: "/", shape: {}, requests: 64, concurrency: 1 });
  expect(serveShape("headers", 3).shape.headers).toEqual([["x-field-0", HEADER_VALUE], ["x-field-1", HEADER_VALUE], ["x-field-2", HEADER_VALUE]]);
  expect(serveShape("header-bytes", 5).shape.headers).toEqual([["x-field", "aaaaa"]]);
  expect(serveShape("body-bytes", 7).shape.body!.length).toBe(7);
  expect(serveShape("query", 3).path).toBe("/?p0=value&p1=value&q=1");
  expect(serveShape("form", 3).shape.body!.toString()).toBe("p0=value&p1=value&q=1");
  expect(serveShape("connections", 8)).toMatchObject({ requests: 8 * PER_CONNECTION, concurrency: 8 });
  expect(serveShape("routes", 512)).toEqual({ path: "/last", shape: {}, requests: SHAPED_REQUESTS, concurrency: 1 });
});

test("a clock whose slope is unread is flat only when the largest size stays near the smallest", () => {
  const at = (ns: number[]): Batch[] => ns.map((n, i) => ({ size: 256 << i, counts: {}, ns: n }));
  expect(clockFlat(at([100, 90, 110, 105, 120]))).toBe(true);
  expect(clockFlat(at([100, 90, 110, 105, 130]))).toBe(false);
  expect(clockFlat(at([100]))).toBe(false);
});

test("an area needs a ladder in its folder", () => {
  const ladders = AREAS.filter((a) => a !== "json").map((a) => `benches/scaling/${a}/one.nvs`);
  expect(missingAreas(ladders)).toEqual(["json"]);
});

test("the compile line's counts are read by name, and stderr without one gives null", () => {
  expect(compileCounts("no errors\ncompile: tokens=7 nodes=2 names=0 exprs=0\n")).toEqual({ tokens: 7, nodes: 2, names: 0, exprs: 0 });
  expect(compileCounts("compile: tokens=7 nodes=2 names=0 exprs=0 ir=80\r\ncount: statements=1 calls=0 allocations=13 bytes=7081\r\n")!.ir).toBe(80);
  expect(compileCounts("count: statements=1 calls=0 allocations=13 bytes=7081\n")).toBeNull();
  expect(ladderOf("// scaling: kind compile\n// scaling: start 50\n// scaling: max 1600\n// scaling: expect linear\n")).toMatchObject({ kind: "compile" });
});

test("a printed program splits at its file lines, and one without them is the program alone", () => {
  expect(printedFiles("<?nvs\necho 1;\n")).toEqual({ program: "<?nvs\necho 1;\n", files: [] });
  const split = printedFiles("<?nvs\nrequire 'a.nvs';\n// scaling: file a.nvs\n<?nvs\nclass A {}\n// scaling: file b-1.nvs\r\n<?nvs\n");
  expect(split.program).toBe("<?nvs\nrequire 'a.nvs';\n");
  expect(split.files).toEqual([["a.nvs", "<?nvs\nclass A {}\n"], ["b-1.nvs", "<?nvs\n"]]);
});

test("a printed file may name its folders, and a folder name with a dot is no file line", () => {
  expect(printedFiles("<?nvs\n// scaling: file m1/src/K1.nvs\n<?nvs\n").files).toEqual([["m1/src/K1.nvs", "<?nvs\n"]]);
  expect(printedFiles("<?nvs\n// scaling: file ../out.nvs\n<?nvs\n").files).toEqual([]);
  expect(printedFiles("<?nvs\n// scaling: file a/../b.nvs\n<?nvs\n").files).toEqual([]);
});

test("an lsp session opens the document without its cursor, edits it, and asks at the cursor", () => {
  expect(lspScript("<?nvs\necho 1;\n")).toBeNull();
  const script = lspScript("<?nvs\nécho Base::pr<|>ice(1);\n") as { id?: number; method: string; params: any }[];
  expect(script.map((m) => m.method)).toEqual([
    "initialize", "initialized", "textDocument/didOpen", "textDocument/didChange", "textDocument/completion", "textDocument/hover", "textDocument/references", "textDocument/codeLens", "shutdown", "exit",
  ]);
  expect(script.filter((m) => m.id !== undefined).map((m) => m.id)).toEqual([1, 2, 3, 4, 5, 6]);
  expect(script[2]!.params.textDocument).toMatchObject({ uri: LSP_URI, version: 1, text: "<?nvs\nécho Base::price(1);\n" });
  expect(script[3]!.params.contentChanges[0].text).toBe("<?nvs\nécho Base::price(1);\n// edited\n");
  expect(script[4]!.params.position).toEqual({ line: 1, character: 13 });
  expect(lspFrame({ id: 1, method: "é" })).toBe('Content-Length: 38\r\n\r\n{"jsonrpc":"2.0","id":1,"method":"é"}');
});

test("an increment is the cost beyond the batch before, per added operation, so set-up cancels", () => {
  const b = ramp((n) => 5 * n, 123_456);
  expect(increments(b, (x) => x.counts.statements!)).toEqual([5, 5, 5]);
});

test("a constant bench's sibling is judged per operation, so an input that grows its set-up passes and a cost that follows the input fails", () => {
  const keys = ["statements", "calls", "allocations", "bytes"] as const;
  // At input `size`, a batch of `n` operations costs `setup(size) + op(size) * n` in every count.
  const perOpRamp = (setup: (s: number) => number, op: (s: number) => number) =>
    ladderSizes(1024, 16384).map((size) => {
      const at = (n: number): Batch => {
        const c = setup(size) + op(size) * n;
        return { size: n, counts: { statements: c, calls: c, allocations: c, bytes: c }, ns: c };
      };
      return perOpOf(size, at(128), at(256), keys);
    });
  const flat = perOpRamp((s) => 3 * s, () => 12);
  expect(flat.map((b) => b.counts.bytes)).toEqual([12, 12, 12, 12, 12]);
  expect(judgeCounts(flat, keys, boundsOf("constant").count).over).toEqual([]);
  const totals = flat.map((b) => ({ ...b, counts: Object.fromEntries(keys.map((k) => [k, 3 * b.size + 12 * 256])) }));
  expect(judgeCounts(totals, keys, boundsOf("constant").count).over).toHaveLength(4);
  const follows = perOpRamp((s) => 3 * s, (s) => s);
  expect(judgeCounts(follows, keys, boundsOf("constant").count).over).toHaveLength(4);
});

test("a run ladder with rounds runs half and all of them at each size, and is judged by the difference", () => {
  const src = "<?nvs\n// scaling: start 1000\n// scaling: max 8000\n// scaling: expect constant\n// scaling: rounds 20\necho Bench::run(1000, 20), \"\\n\";\n";
  const ladder = ladderOf(src);
  expect(ladder).toMatchObject({ kind: "run", rounds: 20 });
  if (typeof ladder === "string") throw new Error(ladder);
  const plan = roundsPlan(src, ladder);
  if (typeof plan === "string") throw new Error(plan);
  expect(plan).toMatchObject({ sizes: [1000, 2000, 4000, 8000], lo: 10, rounds: 20, prints: false });
  expect(plan.programAt(4000, 10)).toContain("echo Bench::run(4000, 10)");
  expect(plan.programAt(4000, 20)).toContain("echo Bench::run(4000, 20)");
  // A closing line that does not pass the rounds cannot be ramped.
  expect(roundsPlan(src.replace("run(1000, 20)", "run(1000)"), ladder)).toContain("does not pass");
  expect(ladderOf(src.replace("rounds 20", "rounds 1"))).toContain("at least 2");
  expect(ladderOf(`${src}// scaling: kind compile\n`)).toContain("`run` ladder alone");
  // An input that costs 50 per size once and 3 per round passes `constant`; the totals alone do not.
  const keys = ["statements", "calls", "allocations", "bytes"] as const;
  const batch = (size: number, n: number): Batch => {
    const c = 50 * size + 3 * n;
    return { size: n, counts: { statements: c, calls: c, allocations: c, bytes: c }, ns: c };
  };
  const perRound = plan.sizes.map((size) => perOpOf(size, batch(size, plan.lo), batch(size, plan.rounds), keys));
  expect(perRound.map((b) => b.counts.calls)).toEqual([3, 3, 3, 3]);
  expect(judgeCounts(perRound, keys, boundsOf("constant").count).over).toEqual([]);
  const totals = plan.sizes.map((size) => ({ ...batch(size, plan.rounds), size }));
  expect(judgeCounts(totals, keys, boundsOf("constant").count).over).toHaveLength(4);
});

test("a sibling that runs its member itself passes the size where it passed start and the batch where it passed its rounds", () => {
  const src = "<?nvs\n// bench: start 16384\n// bench: rounds 64\necho Bench::run(16384, 64), \"\\n\";\n";
  expect(withRounds(src, 16384, 32768, 64, 32)).toBe("<?nvs\n// bench: start 16384\n// bench: rounds 64\necho Bench::run(32768, 32), \"\\n\";\n");
  expect(withRounds(src, 16384, 64, 64, 32)).toBeNull();
  expect(withRounds("echo Bench::run(16384), \"\\n\";\n", 16384, 32768, 64, 32)).toBeNull();
});
