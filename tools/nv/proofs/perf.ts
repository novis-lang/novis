// The perf ledger: `bun nv proofs --record-perf` measures a feature's bench and appends one record to
// `data/perf/members.ndjson`, then drops the older records no reader uses (`compactLedger`), and
// `--perf-report` writes `data/perf/members.md` from every record in it.
// `rule:testing/member-perf-ledger` is what a record holds and when it is current, and
// `benches/members/README.md` is what a bench program is.
//
// A record is four counts and one clock. Each count per operation is the growth ramp's last increment,
// what one more operation cost between its two largest batches, so the bench's set-up cancels out and
// lowering its N moves no count. A bench too small to ramp has its totals from one `nvs run --count`
// divided by N. The counts are the same on every machine. The clock is the fastest of `--reps` timed runs, with the empty program's fastest run
// subtracted, and `ratio` divides it by the calibration program's cost per iteration, measured in the same
// sweep. A program and the empty program it is compared with are timed in turns, one run of each, so
// a load that comes and goes on the machine reaches both fastest runs alike (`timeInTurns`).
// A bench's `// bench:` lines say what it expects, and a record whose figures miss them is not
// written unless the bench carries a `proof: gap` marker: the record then carries the findings.
//
// The growth is judged by `scaling.ts`'s `growthOf`, the ramp's one home: a bench whose cost per
// operation rises as its batches double, or whose `.scale.nvs` sibling grows faster than its
// `// bench: complexity`, misses what it declared. The record keeps each ramp's verdict and clock slope,
// and the notes of a ramp that stayed unclear. A verdict of `flat` means the ramp stayed within what the
// bench declared, so the size ramp of a `linear` bench is `flat` when its cost doubles with its input. Callgrind runs under the ramp only when `--record-perf`
// is not given `--no-callgrind`.
//
// The measurements run on the release binary, never the proof binary, because a clock taken on a build
// with a different link is not the clock a shipped program sees.

import { createHash } from "node:crypto";
import { existsSync, mkdirSync, readFileSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { dirname } from "node:path";
import { dirty, head, lastCommit } from "../lib/git.ts";
import { abs } from "../lib/paths.ts";
import { progress } from "../lib/progress.ts";
import { fixed, general } from "../lib/py.ts";
import { record } from "../lib/written.ts";
import type { Options as RampOptions } from "../cmd/scaling.ts";
import { fingerprint, implHash, knownGap, LEDGER, ledgerRecords, owed, type Policy, type Proofs, type Skips } from "./collect.ts";
import { compactLedger } from "./ledger.ts";
import { benchFile, implFile, read, type Entry } from "./roster.ts";
import { serviceSkipReason, skipReason, spawnProof } from "./run.ts";

export const PERF_REPORT = "data/perf/members.md";
const CALIBRATION = "benches/members/_calibration";
const POLICY_FILE = "data/proofs/policy.json";

/** `// bench: iterations 200000` inside a bench program. */
const ITER_RE = /(?:\/\/|#)\s*bench:\s*iterations\s+([0-9_]+)/;
/** `// bench: allocations 0` and its siblings: what the bench expects per operation. Met to within a
 * hundredth, so a one-off set-up allocation over many iterations rounds away and a per-call one does not. */
const EXPECT_RE = /(?:\/\/|#)\s*bench:\s*(allocations|calls|statements|bytes)\s+([0-9_]+)/g;

/** Plain runs per batch of the growth ramp. Its clock is reported and never decides, so two are enough. */
const RAMP_REPS = 2;
/** The one line `nvs run --count` prints on standard error at exit. */
const COUNT_LINE_RE = /^count: statements=(\d+) calls=(\d+) allocations=(\d+) bytes=(\d+)/m;
export const COUNTS = ["statements", "calls", "allocations", "bytes"] as const;
/** The least a calibration iteration may cost. Every `units` figure divides by it, so a calibration that
 * measured nothing, on a machine busy enough that the empty program's fastest run lands above the unit
 * program's, is refused rather than recorded. A tenth of a nanosecond is under one clock cycle. */
const MIN_UNIT_NS = 0.1;
const TIMEOUT_MS = 600_000;

type Rec = Record<string, unknown>;

/** A failure that stops the sweep, with the line that says why. */
export class PerfError extends Error {}

/** The program under measurement exited with an error: a broken proof, where a plain `PerfError` is one
 * that could not be read. */
export class ProgramFailed extends PerfError {}

/** The first line of a run's standard error that says why it failed: `--count` writes its `compile:`
 * line ahead of any error. */
export const firstLine = (text: string) => text.trim().split(/\r?\n/).find((l) => !/^(compile|count): /.test(l)) ?? "";

/** What `recordPerf` is measuring now, which the progress text starts with: `calibrating`, `feature 3/12`. */
let measuring = "";

/** A program run `timeInTurns` takes: its path, and the `nvs.toml` it runs under if not the root's. */
type Timed = { path: string; config?: string };

/** (the fastest, the median) of `reps` runs of each program, in nanoseconds, taken in turns: one run of
 * each, `reps` times over. The fastest is the figure, and the median rides beside it so a later delta
 * can be read against the spread it was taken in. Timed one after the other, a figure and its floor see different loads, and on
 * a machine whose other builds come and go the empty program's fastest run landed above the unit's. */
async function timeInTurns(nvs: string, programs: Timed[], reps: number): Promise<[number, number][]> {
  const spent: number[][] = programs.map(() => []);
  for (let i = 0; i < reps; i++) {
    for (const [j, p] of programs.entries()) {
      progress(`proofs perf: ${measuring}, ${p.path}, run ${i + 1}/${reps}`);
      const out = await spawnProof(p.config ? [nvs, "run", "--config", p.config, p.path] : [nvs, "run", p.path], p.path, TIMEOUT_MS);
      if (out.timedOut) throw new PerfError(`${p.path} timed out after ${TIMEOUT_MS / 1000}s`);
      if (out.code !== 0) throw new PerfError(`${p.path} exited ${out.code}: ${firstLine(out.stderr)}`);
      spent[j]!.push(out.ms * 1e6);
    }
  }
  return spent.map((s) => {
    s.sort((a, b) => a - b);
    return [s[0]!, s[Math.floor(s.length / 2)]!];
  });
}

/** `rule:testing/bench-counters`'s four totals for one run of `path`. One run, because the answer is the
 * same every time. `proof` is the program whose `.in`, `.nvsr` and `nvs.toml` siblings the run takes,
 * which is `path` itself unless `path` is a rewritten copy of it. */
export async function countProgram(nvs: string, path: string, proof = path): Promise<Record<string, number>> {
  const out = await spawnProof([nvs, "run", "--count", path], proof, TIMEOUT_MS);
  if (out.code !== 0) throw new ProgramFailed(`${path} exited ${out.code} under --count: ${firstLine(out.stderr)}`);
  const m = COUNT_LINE_RE.exec(out.stderr.replace(/\r\n/g, "\n"));
  if (!m) throw new PerfError(`${path}: \`nvs run --count\` printed no count line -- is ${nvs} built from this tree?`);
  return Object.fromEntries(COUNTS.map((k, i) => [k, Number(m[i + 1])]));
}

const number = (digits: string) => Number(digits.replace(/_/g, ""));

function iterationsOf(path: string): number {
  const m = ITER_RE.exec(read(path));
  if (!m) throw new PerfError(`${path} declares no \`// bench: iterations N\``);
  return number(m[1]!);
}

/** What a bench declares per operation, as `{ allocations: 0, calls: 1 }`, or nothing. */
function expectationsOf(path: string): Record<string, number> {
  return Object.fromEntries([...read(path).matchAll(EXPECT_RE)].map((m) => [m[1]!, number(m[2]!)]));
}

const round = (x: number, digits: number) => Math.round(x * 10 ** digits) / 10 ** digits;

/** (the empty program's floor in ns, the calibration unit's ns per iteration), taken in this sweep. The
 * floor is subtracted so a figure is the work and not the CLI's start-up, and the unit is what a ratio is
 * expressed in so the number means something on another machine. */
async function calibrate(nvs: string, reps: number): Promise<[number, number]> {
  const baseline = `${CALIBRATION}/baseline.nvs`;
  const unit = `${CALIBRATION}/unit.nvs`;
  for (const p of [baseline, unit]) if (!existsSync(abs(p))) throw new PerfError(`the calibration program ${p} is missing`);
  const [[floor], [unitTotal]] = (await timeInTurns(nvs, [{ path: baseline }, { path: unit }], reps)) as [[number, number], [number, number]];
  const unitNs = (unitTotal - floor) / iterationsOf(unit);
  if (unitNs < MIN_UNIT_NS) {
    throw new PerfError(
      `the calibration did not measure anything -- the unit program's fastest run (${fixed(unitTotal / 1e6, 1)} ms) is not enough above ` +
        `the empty program's (${fixed(floor / 1e6, 1)} ms) to price one iteration at ${MIN_UNIT_NS} ns. ` +
        "Something else on this machine is taking the CPU; re-run --record-perf when it is idle",
    );
  }
  return [floor, unitNs];
}

/** The empty program as a bench's floor runs. `spawnProof` runs a bench beside an `nvs.toml` under that
 * file, which skips the repository's root `nvs.toml` the empty program reads at start-up, so such a
 * bench starts faster than the root's floor and a small one reads 0. Its floor runs under that file. */
function floorOf(bench: string): Timed {
  const config = `${dirname(bench)}/nvs.toml`;
  return existsSync(abs(config)) ? { path: `${CALIBRATION}/baseline.nvs`, config } : { path: `${CALIBRATION}/baseline.nvs` };
}

/** One feature's figures, and every way they fall short of what its bench declared. `ramp` is how its
 * growth is ramped. The bench's floor is timed in turns with it, so both see the same load. */
async function measureOne(nvs: string, bench: string, reps: number, base: Record<string, number>, ramp: RampOptions): Promise<[Rec, string[]]> {
  // The growth, by `scaling.ts`'s ramp, which is that tool's to define. It runs first because callgrind
  // may lower the bench's `iterations`, and the figures are then taken at the new N. It is imported
  // when it runs because it imports this module's counting run in turn.
  const { growthOf } = await import("../cmd/scaling.ts");
  measuring = `${measuring}, ramping`;
  // A bench with no `// bench: complexity` line fails its proof.
  const growth = await growthOf(bench, ramp, true);
  const iters = iterationsOf(bench);
  const [[total, median], [floor]] = (await timeInTurns(nvs, [{ path: bench }, floorOf(bench)], reps)) as [[number, number], [number, number]];
  // A bench whose fastest run is not above the empty program's measured the machine's load, not its
  // work. Its figure would read 0 ns, so it is refused, as the calibration is.
  if (total <= floor) {
    throw new PerfError(
      `${bench}'s fastest run (${fixed(total / 1e6, 1)} ms) is not above the empty program's (${fixed(floor / 1e6, 1)} ms), so it measured nothing. ` +
        "Something else on this machine is taking the CPU; re-run --record-perf when it is idle",
    );
  }
  const nsPerOp = (total - floor) / iters;
  // A count per operation is the ramp's last increment, so the bench's own set-up cancels out and N
  // does not move it. A bench too small to ramp divides its totals by N instead.
  const ramped = growth.ramps[0]?.perOp;
  const counts = ramped ? null : await countProgram(nvs, bench);
  const perOp = Object.fromEntries(COUNTS.map((k) => [k, round(Math.max(0, ramped ? ramped[k]! : (counts![k]! - base[k]!) / iters), 3)])) as Record<string, number>;
  const fig: Rec = { iterations: iters, ns_per_op: round(nsPerOp, 3), median_ns_per_op: round(Math.max(0, (median - floor) / iters), 3), ...perOp };
  const findings: string[] = [];
  const expected = expectationsOf(bench);
  if (Object.keys(expected).length) fig.expected = expected;
  // A declaration is met to within a hundredth, or to within one count across the ramp's last window,
  // which is as fine as an increment can read: a buffer that doubles once in that window is not a
  // count per operation.
  const sizes = growth.ramps[0]?.sizes ?? [];
  const window = ramped && sizes.length >= 2 ? sizes.at(-1)! - sizes.at(-2)! : 0;
  const tolerance = Math.max(0.01, window ? 1 / window : 0) + 0.0005;
  for (const [k, want] of Object.entries(expected)) {
    if (Math.abs(perOp[k]! - want) > tolerance) findings.push(`declares \`${k} ${want}\` per op and did ${fixed(perOp[k]!, 3)}`);
  }
  if (growth.complexity) fig.complexity = growth.complexity;
  const clock = (s: number | null) => (s === null ? null : round(s, 3));
  const [batches, sized] = growth.ramps;
  if (batches) Object.assign(fig, { growth: batches.verdict, growth_clock: clock(batches.clock) });
  if (sized) Object.assign(fig, { size_growth: sized.verdict, size_growth_clock: clock(sized.clock) });
  // A ramp that stayed unclear is reported, never judged.
  const unclear = growth.ramps.filter((j) => j.verdict === "unclear" || j.verdict === "skipped").flatMap((j) => j.notes.map((n) => `${j.bench}: ${n}`));
  if (unclear.length) fig.growth_notes = unclear;
  findings.push(...growth.findings);
  // The same operation written another way, timed in the same sweep so the two figures compare. A record
  // only: which form should win is the bench's own claim, and a same-run ratio is honest to a factor.
  // A twin of a few hundred nanoseconds per operation at a small N does less work than the floor's
  // spread between runs, so its fastest run can land under the floor's and read 0. That is under this
  // timing's resolution, not a figure, and the ratio is then null: JSON has no infinity to write.
  const twin = bench.replace(/\.nvs$/, ".twin.nvs");
  if (existsSync(abs(twin))) {
    const [[twinTotal]] = (await timeInTurns(nvs, [{ path: twin }], reps)) as [[number, number]];
    const twinNs = Math.max(0, (twinTotal - floor) / iterationsOf(twin));
    Object.assign(fig, { twin_ns_per_op: round(twinNs, 3), twin_ratio: twinNs > 0 ? round(nsPerOp / twinNs, 3) : null });
  }
  return [fig, findings];
}

/** The fields a record holds as Python floats, written with a `.0` when whole so every line of the ledger
 * reads alike. */
const FLOATS = new Set(["ns_per_op", "median_ns_per_op", "statements", "calls", "allocations", "bytes", "growth_clock", "size_growth_clock", "twin_ns_per_op", "twin_ratio", "unit_ns", "ratio"]);

/** One ledger line, as Python's `json.dumps` wrote the lines before it. `field` is the record's own key a
 * value sits under, and is empty inside a nested value. */
export function ledgerLine(value: unknown, field = "", top = true): string {
  if (Array.isArray(value)) return `[${value.map((v) => ledgerLine(v, "", false)).join(", ")}]`;
  if (typeof value === "object" && value !== null) {
    return `{${Object.entries(value)
      .map(([k, v]) => `${ledgerLine(k)}: ${ledgerLine(v, top ? k : "", false)}`)
      .join(", ")}}`;
  }
  if (typeof value === "number" && FLOATS.has(field) && Number.isInteger(value)) return `${value}.0`;
  // `JSON.parse` reads no `Infinity`, and the ledger's reader skips a line it cannot parse.
  if (typeof value === "number" && !Number.isFinite(value)) return "null";
  return JSON.stringify(value).replace(/[\u0080-￿]/g, (c) => `\\u${c.charCodeAt(0).toString(16).padStart(4, "0")}`);
}

export interface RecordOptions {
  reps: number;
  note: string;
  force: boolean;
  /** Whether a growth ramp whose counts do not settle may run under callgrind to find its threshold. */
  callgrind: boolean;
}

const ljust = (s: string, n: number) => s + " ".repeat(Math.max(0, n - s.length));
const rjust = (s: string, n: number) => " ".repeat(Math.max(0, n - s.length)) + s;

/**
 * `--record-perf`: measures and appends. By default only what has no current figure, so running it at the
 * end of a slice re-measures what that slice changed and nothing else. `force` re-measures everything in
 * scope, for when the question is the machine and not the code. A bench this host does not run, by its
 * `requires:` line, is left out as though it were not on disk. A bench whose service this host runs no
 * container for is skipped with the reason, as `bun nv site --check` skips a snippet. The records
 * measured so far are written even when a later bench throws. Returns the exit status.
 */
/** Writes the ledger as it is with `added` after it, through `compactLedger`, and returns how many
 * records that dropped. The file is written to a sibling and renamed over the ledger, so a reader never
 * sees half of it. */
function writeLedger(added: string[]): number {
  const path = abs(LEDGER);
  mkdirSync(dirname(path), { recursive: true });
  const before = existsSync(path) ? readFileSync(path, "utf8") : "";
  const sep = before === "" || before.endsWith("\n") ? "" : "\n";
  const { text, dropped } = compactLedger(before + sep + added.map((l) => `${l}\n`).join(""));
  const tmp = `${path}.${process.pid}.tmp`;
  writeFileSync(tmp, text);
  renameSync(tmp, path);
  record(path);
  return dropped;
}

/** `--compact-ledger`: drops the records no reader uses from the ledger, and records nothing new. */
export function compactPerfLedger(out: string[]): number {
  if (!existsSync(abs(LEDGER))) {
    out.push(`nv proofs: ${LEDGER} does not exist yet -- run --record-perf first.`);
    return 1;
  }
  const dropped = writeLedger([]);
  out.push(`nv proofs perf: ${dropped} older records no reader uses removed from ${LEDGER}`);
  return 0;
}

export async function recordPerf(out: string[], nvs: string, entries: Entry[], proofs: Map<string, Proofs>, policy: Policy, skips: Skips, opts: RecordOptions): Promise<number> {
  let todo = entries.filter((e) => existsSync(abs(benchFile(e))) && skipReason(read(benchFile(e))) === null);
  if (!opts.force) {
    todo = todo.filter((e) => "perf" in owed(e, proofs.get(e.id)!, policy, skips));
    if (todo.length === 0) {
      out.push("nv proofs perf: every bench in scope already has a current figure (--force re-measures anyway).");
      return 0;
    }
  }
  if (todo.length === 0) {
    out.push("nv proofs perf: no bench programs in scope -- nothing to measure.");
    return 0;
  }
  if (!nvs.replace(/\\/g, "/").includes("release")) {
    out.push(`nv proofs perf: refusing to measure with ${nvs} -- build a release binary (\`cargo build --release -p nvs-cli\`).`);
    return 1;
  }
  const fp = fingerprint();
  const commit = (await head()).slice(0, 12);
  const isDirty = (await dirty()).length > 0;
  const binary = createHash("sha1").update(readFileSync(nvs)).digest("hex").slice(0, 12);
  const print = (line: string) => console.log(line);
  let unitNs: number;
  let base: Record<string, number>;
  try {
    measuring = "calibrating";
    [, unitNs] = await calibrate(nvs, opts.reps);
    base = await countProgram(nvs, `${CALIBRATION}/baseline.nvs`);
  } catch (e) {
    if (!(e instanceof PerfError)) throw e;
    out.push(`nv proofs perf: ${e.message}`);
    return 1;
  }
  // A sweep takes minutes, so each line is printed as its feature finishes.
  print(`nv proofs perf: ${todo.length} features, ${opts.reps} reps, unit = ${fixed(unitNs, 1)} ns/iteration on ${fp.cpu} (${fp.id}), binary ${binary}`);
  print(`  ${ljust("feature", 44)} ${rjust("ns/op", 10)} ${rjust("units", 9)}  ${rjust("stmts", 7)} ${rjust("calls", 7)} ${rjust("allocs", 7)} ${rjust("bytes", 9)}`);
  const lines: string[] = [];
  let failed = 0;
  let skipped = 0;
  let dropped = 0;
  const { DEFAULT_WSL_NVS } = await import("../cmd/scaling.ts");
  const ramp: RampOptions = { nvs, reps: RAMP_REPS, wslNvs: DEFAULT_WSL_NVS, callgrind: opts.callgrind, scratch: abs(`.agent-tmp/proofs-growth-${process.pid}`) };
  try {
    for (const [i, e] of [...todo].sort((a, b) => (a.id < b.id ? -1 : a.id > b.id ? 1 : 0)).entries()) {
      const bench = benchFile(e);
      measuring = `feature ${i + 1}/${todo.length}`;
      const noService = await serviceSkipReason(read(bench));
      if (noService) {
        skipped++;
        print(`  skip  ${e.id}: ${noService}`);
        continue;
      }
      let fig: Rec;
      let findings: string[];
      try {
        [fig, findings] = await measureOne(nvs, bench, opts.reps, base, ramp);
      } catch (err) {
        if (!(err instanceof PerfError)) throw err;
        failed++;
        print(`  FAIL  ${e.id}: ${err.message}`);
        continue;
      } finally {
        if (existsSync(ramp.scratch)) rmSync(ramp.scratch, { recursive: true, force: true });
      }
      const gap = knownGap(read(bench));
      if (findings.length && !gap) {
        failed++;
        print(`  FAIL  ${e.id}: ${findings.join("; ")}`);
        print("        fix it, or mark the bench `// proof: gap <gap id>`; the figure is not recorded until one of those lands.");
        continue;
      }
      const impl = implFile(e);
      const rec: Rec = {
        at: new Date().toISOString().replace(/\.\d+Z$/, "Z"),
        id: e.id,
        kind: e.kind,
        group: e.group,
        commit,
        dirty: isDirty,
        binary,
        impl_commit: impl ? (await lastCommit(impl)).slice(0, 12) : "",
        impl_hash: impl ? implHash(impl) : "",
        machine: fp.id,
        cpu: fp.cpu,
        os: fp.os,
        cores: fp.cores,
        reps: opts.reps,
        ...fig,
        unit_ns: round(unitNs, 3),
        ratio: round((fig.ns_per_op as number) / unitNs, 4),
        note: opts.note,
      };
      if (findings.length) rec.known_gap = { gap, findings };
      lines.push(ledgerLine(rec));
      const n = (k: string, d: number, w: number) => rjust(fixed(fig[k] as number, d), w);
      print(
        `  ${ljust(e.id, 44)} ${n("ns_per_op", 1, 10)} ${rjust(fixed(rec.ratio as number, 3), 9)}  ${n("statements", 2, 7)} ${n("calls", 2, 7)} ${n("allocations", 2, 7)} ${n("bytes", 1, 9)}` +
          ("growth" in fig ? `   growth: ${fig.growth as string}` : "") +
          ("size_growth" in fig ? `, size ${fig.size_growth as string}` : "") +
          ("twin_ratio" in fig ? `   twin: ${fig.twin_ratio === null ? "under the floor" : `${fixed(fig.twin_ratio as number, 2)}x`}` : "") +
          (findings.length ? `   known-gap: ${findings.join("; ")}` : ""),
      );
    }
  } finally {
    if (lines.length) {
      dropped = writeLedger(lines);
    }
  }
  out.push(
    `nv proofs perf: ${lines.length} records appended to ${LEDGER}` +
      (dropped ? `, ${dropped} older records no reader uses removed` : "") +
      (skipped ? `, ${skipped} bench(es) skipped because this host runs none of their services` : "") +
      (failed ? `, ${failed} bench(es) failed or missed what they declared and were not recorded` : ""),
  );
  return failed ? 1 : 0;
}

/** `report` in the policy file, over its defaults. `outlierFactor` is how far above its group's median
 * a `units` figure sits before the report lists it. `ceiling` is a `units` figure per declared complexity,
 * past which a feature is listed whatever its neighbours cost. Both are advisory and never a gate. */
function reportPolicy(): { outlierFactor: number; ceiling: Record<string, number> } {
  const policy = { outlierFactor: 5, ceiling: {} as Record<string, number> };
  if (!existsSync(abs(POLICY_FILE))) return policy;
  const table = (JSON.parse(read(POLICY_FILE)).report ?? {}) as Record<string, unknown>;
  if ("outlierFactor" in table) policy.outlierFactor = Number(table.outlierFactor);
  for (const [k, v] of Object.entries((table.ceiling ?? {}) as Record<string, unknown>)) policy.ceiling[k] = Number(v);
  return policy;
}

/** A count's change against the record before it, signed, or blank when there is no earlier count or it
 * did not move. Any machine's record is the earlier one, because a count is the same everywhere. */
function countDelta(last: Rec, prev: Rec | null, key: string): string {
  if (prev === null || !(key in prev) || !(key in last)) return "";
  const change = (last[key] as number) - (prev[key] as number);
  return Math.abs(change) < 0.0005 ? "" : signed(change, 3);
}

const signed = (x: number, digits: number) => (x >= 0 ? "+" : "") + fixed(x, digits);
const byKey = (a: string, b: string) => (a < b ? -1 : a > b ? 1 : 0);
const num = (v: unknown) => (typeof v === "number" ? v : 0);

/**
 * `--perf-report`: writes `data/perf/members.md`, the ledger's front page, whole. It has three parts. What
 * the program did: one row per feature, the same on every machine, each count diffed against the record
 * before it. The candidates: features whose `units` figure sits far above their group's median, past the
 * ceiling for their declared complexity, or recorded as a known gap. Then the clock, one table per
 * machine, each reading against the one before it on that same machine only.
 */
export function perfReport(out: string[]): number {
  if (!existsSync(abs(LEDGER))) {
    out.push(`nv proofs: ${LEDGER} does not exist yet -- run --record-perf first.`);
    return 1;
  }
  const byFeature = ledgerRecords();
  if (byFeature.size === 0) {
    out.push(`nv proofs: ${LEDGER} holds no records -- run --record-perf first.`);
    return 1;
  }
  // (machine, feature) -> records, oldest first, in the order the ledger first names each pair.
  const history = new Map<string, { mid: string; fid: string; recs: Rec[] }>();
  for (const [fid, recs] of byFeature) {
    for (const rec of recs) {
      const mid = String(rec.machine ?? "");
      const k = `${mid}\0${fid}`;
      if (!history.has(k)) history.set(k, { mid, fid, recs: [] });
      history.get(k)!.recs.push(rec);
    }
  }
  const machines = new Map<string, Rec>();
  for (const { mid, recs } of history.values()) if (!machines.has(mid)) machines.set(mid, recs.at(-1)!);
  const report = reportPolicy();

  const doc = [
    "# Measured cost, feature by feature",
    "",
    "**Generated by `bun nv proofs --perf-report` — never edited.**",
    `[\`${LEDGER}\`](members.ndjson) is the ledger this is the front page of, and it keeps`,
    "each feature's last two records per machine. `tools/nv/proofs/perf.ts` owns how a figure is taken",
    "and `benches/members/README.md` owns what a bench program is. `rule:testing/member-perf-ledger` is",
    "what the columns mean.",
    "",
    "Every figure is Novis against **itself**: there is no PHP column here and there never will",
    "be — [`benches/compare/`](../../benches/compare/README.md) owns the website's",
    "comparison. The **counts** — statements, calls, allocations, bytes, each per operation",
    "with the empty program's share subtracted — are what the program did, and are the same on",
    "every machine for the same commit, so their `Δ` is against the previous record wherever it",
    "was taken. A `Core` member is one call however much it does inside, so a count sees what",
    "the program asked for and not what the member cost. The **clock** — `ns/op`, the fastest",
    "of the reps, with `median` beside it — is wall clock on the machine named in the heading,",
    "and its `Δ` is against the previous reading **on that machine** only; `units` divides it by",
    "the calibration program measured in the same sweep and travels to about a tenth",
    "(`rule:testing/perf-two-mechanisms`). A clock `Δ` inside the spread the median shows is",
    "marked `~`: it is the machine, not the code.",
    "",
    "## What the program did, per operation",
    "",
    "| Feature | statements | calls | allocations | bytes | Δ allocations | Δ bytes | Declares | Commit |",
    "|---|---:|---:|---:|---:|---:|---:|---|---|",
  ];
  for (const fid of [...byFeature.keys()].sort(byKey)) {
    const recs = byFeature.get(fid)!.filter((r) => "allocations" in r);
    if (recs.length === 0) continue;
    const last = recs.at(-1)!;
    const prev = recs.length > 1 ? recs.at(-2)! : null;
    let declares = Object.entries((last.expected ?? {}) as Record<string, number>)
      .map(([k, v]) => `${k} ${v}`)
      .join(", ");
    if (last.complexity) declares = [`complexity ${last.complexity}`, declares].filter((x) => x).join(", ");
    doc.push(
      `| \`${fid}\` | ${fixed(num(last.statements), 2)} | ${fixed(num(last.calls), 2)} | ${fixed(num(last.allocations), 2)} | ${fixed(num(last.bytes), 1)} | ` +
        `${countDelta(last, prev, "allocations")} | ${countDelta(last, prev, "bytes")} | ${declares} | ${last.commit ?? ""} |`,
    );
  }
  doc.push("");

  // The candidates are read off this machine's latest clock per feature, group by group.
  const me = fingerprint().id;
  const latest = new Map<string, Rec>();
  for (const { mid, fid, recs } of history.values()) if (mid === me) latest.set(fid, recs.at(-1)!);
  const groups = new Map<string, Rec[]>();
  for (const rec of latest.values()) {
    const g = String(rec.group ?? "");
    if (!groups.has(g)) groups.set(g, []);
    groups.get(g)!.push(rec);
  }
  const candidates: string[] = [];
  for (const group of [...groups.keys()].sort(byKey)) {
    const recs = groups.get(group)!;
    const ratios = recs.map((r) => num(r.ratio)).sort((a, b) => a - b);
    const median = ratios.length ? ratios[Math.floor(ratios.length / 2)]! : 0;
    for (const rec of [...recs].sort((a, b) => byKey(String(a.id ?? ""), String(b.id ?? "")))) {
      const why: string[] = [];
      const ratio = num(rec.ratio);
      if (recs.length >= 3 && median > 0 && ratio > report.outlierFactor * median) {
        why.push(`${fixed(ratio / median, 1)}x its group's median of ${fixed(median, 1)} units`);
      }
      const ceiling = report.ceiling[String(rec.complexity ?? "")];
      if (ceiling !== undefined && ratio > ceiling) why.push(`${fixed(ratio, 1)} units against a \`${rec.complexity}\` ceiling of ${general(ceiling)}`);
      const gap = rec.known_gap as { findings: string[] } | undefined;
      if (gap) why.push("recorded as known-gap: " + gap.findings.join("; "));
      if (why.length) candidates.push(`| \`${rec.id}\` | ${group} | ${why.join(" — ")} |`);
    }
  }
  doc.push(
    "## Candidates",
    "",
    `Advisory, never a gate: a \`units\` figure more than ${general(report.outlierFactor)}x its`,
    "group's median on this machine, a figure past the ceiling `data/proofs/policy.json`",
    "sets for its declared complexity, or a bench recorded as `known-gap`. A row here is where",
    "a person with a profiler looks first; it is not a verdict.",
    "",
  );
  if (candidates.length) doc.push("| Feature | Group | Why |", "|---|---|---|", ...candidates);
  else doc.push("*(none on this machine's latest readings)*");
  doc.push("");

  for (const mid of [...machines.keys()].sort(byKey)) {
    const sample = machines.get(mid)!;
    const rows = [...history.values()].filter((h) => h.mid === mid).sort((a, b) => byKey(a.fid, b.fid));
    doc.push(
      `## ${sample.cpu ?? "unknown CPU"} · ${sample.os ?? "?"} · ${sample.cores ?? "?"} cores  (\`${mid}\`)`,
      "",
      "| Feature | ns/op | median | units | Δ | Scaling | Measured at | Implementation |",
      "|---|---:|---:|---:|---:|---|---|---|",
    );
    for (const { fid, recs } of rows) {
      const last = recs.at(-1)!;
      const prev = recs.length > 1 ? recs.at(-2)! : null;
      let delta = "";
      if (prev && prev.ns_per_op) {
        const change = ((num(last.ns_per_op) - num(prev.ns_per_op)) / num(prev.ns_per_op)) * 100;
        delta = `${signed(change, 1)}%`;
        const median = last.median_ns_per_op;
        if (median && num(last.ns_per_op) > 0) {
          const spread = ((num(median) - num(last.ns_per_op)) / num(last.ns_per_op)) * 100;
          if (Math.abs(change) <= spread) delta += " ~";
        }
      }
      const medianCell = "median_ns_per_op" in last ? fixed(num(last.median_ns_per_op), 1) : "";
      // A record carries the ramps' verdicts, and a record from before the ramp its one same-run ratio.
      const scaling =
        "growth" in last
          ? [last.growth, last.size_growth].filter((v) => v !== undefined).join(", ")
          : "scale" in last
            ? `x${general(num(last.scale))} → ${fixed(num(last.scale_ratio), 2)}x`
            : "";
      doc.push(
        `| \`${fid}\` | ${fixed(num(last.ns_per_op), 1)} | ${medianCell} | ${fixed(num(last.ratio), 3)} | ${delta} | ${scaling} | ` +
          `${last.commit ?? ""} | ${last.impl_hash || last.impl_commit || ""} |`,
      );
    }
    doc.push("");
  }
  writeFileSync(abs(PERF_REPORT), doc.join("\n"));
  record(abs(PERF_REPORT));
  const total = [...history.values()].reduce((n, h) => n + h.recs.length, 0);
  out.push(`nv proofs: wrote ${PERF_REPORT} (${total} records, ${machines.size} machines)`);
  return 0;
}
