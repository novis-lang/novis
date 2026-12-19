// `bun nv scaling`: runs a program at growing sizes and reports how fast its cost grows. The rule it
// enforces is the user's: linear is correct and a little steeper is fine, and quadratic or steeper is a
// defect. `benches/scaling/README.md` is what a ladder is; this doc is the one home of the ramp, the
// agreement test, the ceiling and the bounds.
//
//     bun nv scaling                             every ladder under benches/scaling/
//     bun nv scaling --iterations                every bench under benches/members/
//     bun nv scaling --iterations core/Str       only the benches whose path contains `core/Str`
//     bun nv scaling --areas                     whether every area in `AREAS` has a ladder
//     bun nv scaling --budget [--write] [path]   whether every bench's counted work is within its budget
//
// The budget. `--budget` counts the statements each bench runs at its own N and compares each with its
// share in `data/perf/bench-budget.json`, stored with that N. A share may not rise because its N did,
// unless the `// bench: iterations N` line gives a reason after ` -- `. At the same N it may rise: that is
// the operation's own cost, which the perf ledger records. A new bench brings its own share. A share is
// stored by `--write`, so the budget's growth is always an exact number in a diff. A path filter counts
// and stores only the benches it matches, which is how a goal stores its own benches' shares.
//
// `--check` adds one closing line when nothing grows past its bound, which is what an acceptance check
// reads. A run exits 1 when a program grows, and a ladder run also when a ladder is invalid. Every run
// ends by naming its five slowest programs, so a run that nears a time limit says where its time went.
//
// `--jobs` ramps that many programs at once, and makes the clock noisier. A bench is judged *grows* only
// on its counts or callgrind's instructions, which do not depend on the machine's load, so more jobs
// can turn a flat bench *unclear* but never fail it. A ladder kind with no counts is judged on the clock
// and has no such guarantee. The `--iterations` roster is long enough to need it: with one job it runs
// near half an hour, which an acceptance check's time limit does not hold, so a check passes `--jobs 4`.
//
// `--iterations` runs every bench, `.twin.nvs` siblings included, at a series of
// small batches, from a copy under `.agent-tmp/` whose closing `echo Bench::run(N)` line names the
// batch instead of the bench's own `iterations N`. The bench's whole folder is copied, and beside the
// copy goes the folder's `nvs.toml`, or the repository's, with its paths rebased so the copy keeps the
// capabilities and the app the original has. A bench whose closing line does not pass its
// `iterations N` as one integer literal, or whose N is too small to ramp, is skipped and named.
// `--sized` also fails a flat bench whose N is more than `OVERSIZED` times the batch its ramp settled at,
// the last batch or callgrind's threshold (`oversized`), since N is the ramp's cap and nothing past it is
// needed. The batch a ramp settles at moves between runs by a doubling, so a bench at twice one run's
// batch is often at four times the next run's: `OVERSIZED` is four, one doubling above what `--lower`
// writes, and a bench found oversized is ramped a second time and fails only when that ramp finds it
// oversized too. A bench whose ramp does not settle keeps its N. `--lower` rewrites an oversized bench's
// N to twice that batch with `withIterations`, noting `callgrind` only when callgrind settled it, and
// does not fail it.
//
// The ramp. The first batch is `START` operations and each next batch doubles the one before. A batch
// is the fastest of `--reps` plain runs and then one `nvs run --count` (the counting run of
// `tools/nv/proofs/perf.ts`), in that order, so a component compiled into the module cache on a fresh
// binary's first run is never counted as the batch's work. A batch's *increment* is what it cost beyond the batch before, per added operation, so
// the program's fixed start-up and set-up cancel out exactly. The ramp stops when the last three
// increments agree, or when the next batch would pass `CEILING` or the bench's own N, whichever is
// lower. No session raises `CEILING`.
//
// The agreement test, judged on the four counts alone and never on the clock, so noise can never push
// a batch up. For each count, three increments d1, d2, d3 give two local slopes, `1 + log2(d2 / d1)`
// and `1 + log2(d3 / d2)`, since cost `n^k` doubles its increment `2^(k-1)` times per doubling. They
// agree when every count's two local slopes differ by at most `AGREE`, or when its three increments
// lie within `FLAT` of each other per operation, which is how a count that does nothing per operation,
// or a rare set-up allocation, settles. A count's slope is `1 + log2(d3 / d1) / 2`.
//
// The bounds. A count whose slope is above `COUNT_BOUND` fails: each operation leaves something behind
// that the next one pays for. It fails only when a second counting run of the same batches puts it over
// too, because a program whose set-up draws random numbers moves its totals by a few units between runs. The clock's slope is read the same way, from the clock's increments, and
// is reported. Above `CLOCK_BOUND` it counts only when a second run of the same batches agrees, because
// the clock is the second signal and never the first. Even then it does not fail a bench whose counts
// settled within their bound: the second run shares the first one's machine load, so callgrind
// settles it, as below. A clock increment at or under zero leaves the clock's slope unread. A kind with
// no counts whose slope is unread is flat when the clock at the largest size is within `CLOCK_FLAT` of
// the clock at the smallest: over three doublings, linear work that is more than a few percent of the
// load at the smallest size could not stay inside it.
//
// A bench that reaches the ceiling and has not agreed, or whose clock grew twice, runs the same batches again under
// `valgrind --tool=callgrind`, in WSL on Windows, with the Linux binary `--wsl-nvs` names. Each size
// runs once plain before callgrind measures it, so its compile is cached. Callgrind's warm
// instruction count is nearly the same on every run, so it is judged as one more count. A bench still
// unclear after that is reported under *unclear* and is not judged. In the perf proof, a bench whose
// instructions agree has its `iterations` lowered to twice the batch where they first did, and the
// line says `callgrind` beside it, so a later ramp stops at that batch.
//
// A ladder, under `benches/scaling/<area>/`, ramps its input size the same way: its `// scaling:` lines
// give `start`, `max`, `expect` and optionally `kind` and `proposal`, and its closing line passes
// `start` as the literal the ramp rewrites. The sizes double from `start` up to `max`, and the ramp,
// the agreement test and callgrind are the bench's. `expect` sets the count bound from `EXPECT`, and
// the clock bound sits as far above it as `CLOCK_BOUND` sits above `COUNT_BOUND`. `constant` passes
// only increments that shrink; `quadratic` is never accepted. A ladder that would fail and is marked
// `proposal` is reported as waiting for the user's decision and does not fail.
//
// A `run` ladder whose input costs more to build than its work may declare `// scaling: rounds N`, and
// its closing line passes N beside `start`. At each size it runs half of N rounds and all of them, and
// the difference per round is judged (`roundsPlan`, `judgePerOp`), as a constant bench's sibling is, so
// the set-up cancels. The clock of one round is recorded and not judged.
//
// A ladder's kind says what is measured at each size. `run` is a bench's: `nvs run --count` and the
// clock of `nvs run`. `compile` runs the ladder once to print a program, writes it beside the copy, and
// takes the `compile:` line of `nvs check --count` and the `ir` of `nvs run --count` on it; their sum
// is judged as `total` beside them, and the clock is `nvs check`'s. Callgrind runs `nvs check` on the
// printed program. `fmt` prints a file the same way and has no counts: every size runs, the clock of
// `nvs fmt --check` decides under the second-run bound, and a clock slope left unread goes to callgrind.
// `lsp` prints a document that marks one `<|>` cursor and is judged as `fmt` is, on the clock of one
// `nvs lsp` session over stdio (`lspScript`): open, an edit, then completion, hover and references at
// the cursor and the document's code lenses, timed from the open to the last answer so the server's
// start-up is outside it. Callgrind
// runs the same session with its messages piped in from a file. `mutate` prints a program with its
// `#[Test]` methods and runs `nvs test --mutate --format json` on it: `mutants` is the length of the
// document's `mutants` array and `runs` the sum of each record's `tests`, and the clock is the whole
// run's. Beside the counts' bounds, runs per mutant must stay flat as the program grows
// (`runsPerMutantGrow`), which is the covering-test filter of `rule:testing/mutation-testing`. A
// mutation run is not run under callgrind.
//
// `reload` prints a program of many files, its `nvs.toml` among them, and marks one integer literal in
// one of them after a `/*edit*/` comment. At each size the tool boots `nvs serve` on the printed program
// with a data folder of its own, then `--reps` times raises the literal by one, so no edit reverts to a
// unit already compiled, and runs `nvs reload`. The counts are the `program reloaded` record's
// `checked`, `compiled` and `written` (`RELOAD_COUNTS`), and they must be equal at every size
// (`reloadWorkGrows`): the work an edit causes is the edit's, never the program's. The clock is the
// fastest `nvs reload`, judged against the ladder's `expect`, because a reload still re-reads every
// file and places the whole program's code. A reload is not run under callgrind.
//
// `serve` is the one kind whose copy is not rewritten but for one size: the ladder is the program every request runs,
// and `// scaling: size` names what the size counts (`SERVE_SIZES`, `serveShape`). At each size the
// tool boots `nvs serve` on the copy, on a free port, sends the load with `bun nv bench`'s client, and
// stops the server. `requests`, the default, is that many GETs over one keep-alive connection. `headers`,
// `header-bytes` and `query` send `SHAPED_REQUESTS` GETs that each carry that many extra headers, one
// header of that many bytes, or that many query parameters, the last of them `q`; `body-bytes` sends as
// many POSTs whose body is that many bytes, and `form` as many whose body is that many urlencoded
// fields, named as `query` names its parameters. `connections` opens that many keep-alive connections before
// the clock starts and sends `PER_CONNECTION` requests over each, all at once. `routes` is the one
// `serve` size that rewrites the copy: the ladder prints a program declaring that many routes, as a
// `compile` ladder does, the tool serves the printed program, and sends `SHAPED_REQUESTS` GETs to
// `ROUTES_PATH`, the last route it declares. The clock is the load's,
// from the first request to the last answer, and the fastest of `--reps` boots. The server prints no
// counts, so the clock decides as it does for `fmt`, and a clock slope left unread is reported invalid,
// because a server is not run under callgrind. Its peak memory, the most the OS saw the server process
// hold, is the lowest of the boots. Under `size requests` it must not grow: a peak at the largest size
// more than `PEAK_SLACK` above the lowest peak of the ramp fails the ladder, because memory is
// O(in-flight) and never O(requests served). Every other size grows what is in flight, so its peak may
// grow with it and is not judged.
//
// `fetch` is `run` with a server to download from. At each size the tool boots `nvs serve` of
// `<name>/server.nvs`, kept beside the ladder, on a free port, names it to the ladder as
// `http://127.0.0.1:<port>` in `FETCH_URL_ENV`, takes `run`'s counts and clock, and stops the server.
// The size is the ladder's closing literal, so the program asks the server for the response it needs:
// `http-client/response.nvs` downloads one body of that many bytes. The server is another process,
// so its work is inside the clock and outside the counts. A `fetch` ladder is not run under callgrind.
//
// The perf proof (`tools/nv/proofs/perf.ts`) runs the same ramp through `growthOf`: the bench's batches,
// and for a `// bench: complexity` other than `constant` the size ramp of its `.scale.nvs` sibling,
// whose `// bench: start` and `// bench: max` lines and closing literal are a ladder's, judged against
// that complexity's bound in `EXPECT`. A `.scale.nvs` sibling has no `iterations`, so `--iterations`
// skips it. The proof turns callgrind on only for `--record-perf`, and `nv verify` runs neither.
//
// A sibling that declares `// bench: prints` sizes an input fixed outside the program: a request, standard
// input, the environment or the classes the program declares. It is not measured. At each size the
// copy's closing literal is rewritten, the sibling runs once under `nvs run`, and what it prints is split
// at its `// scaling: file <name>` lines (`printedFiles`). Each named file is written in the copy of the
// bench's folder, so `<bench>.nvsr`, `<bench>.in` or `<bench>.env` replaces the bench's own input. The
// text before the first file line, when it is not blank, replaces the bench's program. The program
// measured is the bench's copy at its own `iterations` (`printBeside`).
//
// The counts are the same on every machine, so a bench gets the same verdict everywhere. The clock is
// taken on the release binary unless `--nvs` names another, as `--record-perf` takes it.

import { cpSync, existsSync, mkdirSync, readdirSync, readFileSync, renameSync, rmSync, statSync, writeFileSync } from "node:fs";
import { basename, dirname, isAbsolute, join, relative, resolve } from "node:path";
import { waitOnPurpose } from "../../looper/src/jobs/hang.ts";
import { mirrorPath, syncMirror, wslBuildLine, wslPath } from "../accept/mirror.ts";
import { lspFrame } from "../lib/lsp.ts";
import { abs, DISCARD_PROFILE, rel, ROOT } from "../lib/paths.ts";
import { progress } from "../lib/progress.ts";
import { fixed } from "../lib/py.ts";
import { gapTitle, knownGap } from "../proofs/collect.ts";
import { countProgram, COUNTS, firstLine, PerfError, ProgramFailed } from "../proofs/perf.ts";
import { read } from "../proofs/roster.ts";
import { releaseBinary, servicesFor, skipReason, spawnProof } from "../proofs/run.ts";
import { freePort, hammer, HttpConn, type HttpShape, Server } from "./bench.ts";
import { messageOf } from "../lib/proc.ts";
import { wslArgv, wslExec } from "../lib/wsl.ts";

export const summary = "how fast a program's cost grows with its size: nv scaling [--iterations] [--check] [path-filter...] | --areas";

const BENCHES = "benches/members";
const LADDERS = "benches/scaling";
/** The line `--check` prints when nothing grows past its bound. */
const PASSED_ITERATIONS = "every bench costs the same per operation in every batch";
const PASSED_LADDERS = "every ladder is within its declared growth";
/** The line `--sized` prints when no bench runs more iterations than its ramp needs. */
const PASSED_SIZED = "every bench's iteration count is no larger than its growth check needs";
/** The line `--budget` prints when no bench's share of the budget rose without a reason. */
const PASSED_BUDGET = "the bench tree's counted work is within its budget";
/** The statements each bench runs at its N, which `--budget` holds the tree to. */
const BUDGET = "data/perf/bench-budget.json";
const CALIBRATION = "_calibration";
/** How many of the slowest programs a run names at its end. */
const SLOWEST = 5;

/** The first batch, in operations. */
export const START = 16;
/** The largest batch any bench reaches. */
export const CEILING = 4096;
/** How far two local slopes of one count may differ and still agree. */
export const AGREE = 0.05;
/** How far apart, per operation, three increments of one count may lie and still agree as flat. */
export const FLAT = 0.01;
/** The steepest a count may grow. */
export const COUNT_BOUND = 1.15;
/** The steepest the clock may grow, when a second run agrees. */
export const CLOCK_BOUND = 1.5;
/** The fewest batches a bench needs: three increments over the batch before each. */
const MIN_BATCHES = 4;
const TIMEOUT_MS = 600_000;
const ITER_RE = /(?:\/\/|#)\s*bench:\s*iterations\s+([0-9_]+)/;
/** `// bench: complexity linear` in a bench: how its cost may grow with its input, one of `EXPECT`. */
const COMPLEXITY_RE = /(?:\/\/|#)\s*bench:\s*complexity\s+(\S+)/;
/** `// bench: start 256` and `// bench: max 4096` in a `.scale.nvs` sibling: the input sizes its size ramp runs. */
const SIZE_RE = /(?:\/\/|#)\s*bench:\s*(start|max)\s+([0-9_]+)/g;
/** `// bench: prints` in a `.scale.nvs` sibling: it prints its bench's input at each size, and the bench is measured. */
const PRINTS_RE = /^(?:\/\/|#)\s*bench:\s*prints\s*$/m;
/** `// bench: rounds 64` in a `constant` bench's `.scale.nvs` sibling that runs the member itself: how many
 * operations its closing call passes beside `start`. `rampPerOp` runs half of them and all of them. */
const ROUNDS_RE = /(?:\/\/|#)\s*bench:\s*rounds\s+([0-9_]+)/;
/** `==12345== Collected : 987654321`, the instruction total callgrind prints at exit. */
const COLLECTED_RE = /Collected\s*:\s*(\d+)/;
/** The WSL target directory the WSL leg and `nv garden` build in, which `DEFAULT_WSL_NVS` is in. */
const WSL_TARGET = "/var/tmp/nvs-target-wsl";
export const DEFAULT_WSL_NVS = `${WSL_TARGET}/debug/nvs`;

/** The one build of `DEFAULT_WSL_NVS` this process runs, once a ramp first needs callgrind. */
let wslBuild: Promise<void> | null = null;

/**
 * On Windows, brings `DEFAULT_WSL_NVS` up to this working tree before callgrind first runs it: the
 * distro's mirror is synced and `cargo build` runs there, which is seconds when nothing changed. A
 * binary nothing rebuilt would measure an older tree and record its counts as this one's. A path
 * `--wsl-nvs` names is the caller's, and runs as given.
 *
 * After a Rust change the build takes minutes, inside the VM where the hang watch cannot read its CPU.
 * One large crate compiles for longer than the watch's stall bound with no line printed, so the build
 * is declared to the watch as a wait on purpose for as long as it runs, and cargo's progress lines
 * still go to standard error as they come.
 */
function currentWslNvs(path: string): Promise<void> {
  if (process.platform !== "win32" || path !== DEFAULT_WSL_NVS) return Promise.resolve();
  wslBuild ??= (async () => {
    console.error("nv scaling: bringing the WSL nvs up to this tree for callgrind");
    const mirror = mirrorPath(WSL_TARGET, wslPath(ROOT));
    const synced = await syncMirror(mirror);
    if (synced !== "") throw new PerfError(`the WSL copy of the tree could not be synced: ${synced}`);
    const done = waitOnPurpose("cargo builds nvs inside WSL, where this call's CPU cannot be read");
    let code: number;
    let err = "";
    try {
      const build = Bun.spawn(wslArgv(wslBuildLine(mirror, WSL_TARGET, true)), { stdout: "pipe", stderr: "pipe" });
      const decoder = new TextDecoder();
      const echo = (async () => {
        for await (const chunk of build.stderr) {
          const text = decoder.decode(chunk, { stream: true });
          err += text;
          process.stderr.write(text);
        }
      })();
      [code] = await Promise.all([build.exited, echo, new Response(build.stdout).text()]);
    } finally {
      done();
    }
    if (code !== 0) throw new PerfError(`the WSL build of nvs exited ${code}: ${err.trim().split(/\r?\n/).at(-1) ?? ""}`);
  })();
  return wslBuild;
}

/** One batch: its size, its totals, and the fastest plain run in nanoseconds. */
export interface Batch {
  size: number;
  counts: Record<string, number>;
  ns: number;
}

const number = (digits: string) => Number(digits.replace(/_/g, ""));

/**
 * The bench's source with its closing `echo Bench::run(...)` line passing `batch` where it passed
 * `iterations`, or null when that line does not pass `iterations` as exactly one integer literal. The
 * line may be indented: a bench that also answers requests calls it inside an `else` block.
 */
export function withBatch(source: string, iterations: number, batch: number): string | null {
  const lines = source.split("\n");
  const at = lines.findIndex((l) => /^\s*echo Bench::run\(/.test(l));
  if (at < 0) return null;
  const line = lines[at]!;
  const open = line.indexOf("(");
  let depth = 0;
  let close = -1;
  for (let i = open; i < line.length; i++) {
    if (line[i] === "(") depth++;
    else if (line[i] === ")" && --depth === 0) {
      close = i;
      break;
    }
  }
  if (close < 0) return null;
  const args = line.slice(open + 1, close);
  const hits = [...args.matchAll(/(?<![\w.$\\])[0-9][0-9_]*(?![\w.])/g)].filter((m) => number(m[0]) === iterations);
  if (hits.length !== 1) return null;
  const from = open + 1 + hits[0]!.index!;
  lines[at] = line.slice(0, from) + String(batch) + line.slice(from + hits[0]![0].length);
  return lines.join("\n");
}

/**
 * The bench's source with `iterations` lowered from `was` to `n`: its `// bench: iterations` line reads
 * `n`, followed by `callgrind` when `callgrind` says callgrind measured it, and its closing line passes
 * `n`. Null when that closing line does not pass `was` as one literal.
 */
export function withIterations(source: string, was: number, n: number, callgrind = true): string | null {
  const note = callgrind ? " callgrind" : "";
  return withBatch(source, was, n)?.replace(/^(\s*(?:\/\/|#)\s*bench:\s*iterations\s+)[0-9_]+[^\r\n]*/m, `$1${n}${note}`) ?? null;
}

/** The batch sizes a bench of `iterations` operations may run: doubling from `START`, below its own N
 * and at most `CEILING`, started lower when that leaves fewer than `MIN_BATCHES`. Empty when even that
 * does not fit. */
export function batchSizes(iterations: number): number[] {
  let cap = 1;
  while (cap * 2 < iterations && cap * 2 <= CEILING) cap *= 2;
  let start = Math.min(START, cap >> (MIN_BATCHES - 1));
  if (start < 1) return [];
  const sizes: number[] = [];
  for (let s = start; s <= cap; s *= 2) sizes.push(s);
  return sizes;
}

/** Each batch's cost beyond the batch before it, per added operation, for `value`. */
export function increments(batches: Batch[], value: (b: Batch) => number): number[] {
  const out: number[] = [];
  for (let i = 1; i < batches.length; i++) {
    out.push((value(batches[i]!) - value(batches[i - 1]!)) / (batches[i]!.size - batches[i - 1]!.size));
  }
  return out;
}

/** Whether the last three increments agree, by the agreement test above. */
export function agrees(d: number[]): boolean {
  if (d.length < 3) return false;
  const [a, b, c] = d.slice(-3) as [number, number, number];
  if (Math.max(a, b, c) - Math.min(a, b, c) <= FLAT) return true;
  if (a <= 0 || b <= 0 || c <= 0) return false;
  return Math.abs(Math.log2(b / a) - Math.log2(c / b)) <= AGREE;
}

/** The slope the last three increments give, or null when the count does nothing per operation or an
 * increment is not above zero. */
export function slopeOf(d: number[]): number | null {
  if (d.length < 3) return null;
  const [a, b, c] = d.slice(-3) as [number, number, number];
  if (Math.max(Math.abs(a), Math.abs(b), Math.abs(c)) <= FLAT) return null;
  if (a <= 0 || b <= 0 || c <= 0) return null;
  return 1 + Math.log2(c / a) / 2;
}

/** Whether every count's last three increments agree. */
export function countsAgree(batches: Batch[], keys: readonly string[] = COUNTS): boolean {
  return keys.every((k) => agrees(increments(batches, (b) => b.counts[k]!)));
}

/** The counts of the `compile:` line `nvs check --count` prints, in its order; `nvs run --count` adds `ir`. */
export const COMPILE_COUNTS = ["tokens", "nodes", "names", "exprs", "ir"] as const;

/** The counts on the `compile:` line in `stderr`, or null when there is none. */
export function compileCounts(stderr: string): Record<string, number> | null {
  const line = stderr.split(/\r?\n/).find((l) => l.startsWith("compile: "));
  if (!line) return null;
  const pairs = line.slice("compile: ".length).trim().split(/\s+/).map((p) => p.split("="));
  return Object.fromEntries(pairs.filter(([k, v]) => (COMPILE_COUNTS as readonly string[]).includes(k!) && /^\d+$/.test(v ?? "")).map(([k, v]) => [k!, Number(v)]));
}

export type Verdict = "flat" | "grows" | "unclear" | "skipped" | "proposal" | "invalid";

export interface Judged {
  bench: string;
  verdict: Verdict;
  sizes: number[];
  /** Each count's slope, null where it does nothing per operation. */
  slopes: Record<string, number | null>;
  clock: number | null;
  /** Why it failed, was not judged, or was skipped. */
  notes: string[];
  /** The batch at which callgrind's instructions first agreed, when callgrind ran and they did. */
  threshold?: number;
  /** Each count's last increment: what one operation costs, with the program's set-up cancelled out. */
  perOp?: Record<string, number>;
}

/** The verdict on a finished ramp's counts: which count grows past the bound, and by how much. */
export function judgeCounts(batches: Batch[], keys: readonly string[] = COUNTS, bound = COUNT_BOUND): { slopes: Record<string, number | null>; over: string[] } {
  const slopes: Record<string, number | null> = {};
  const over: string[] = [];
  for (const k of keys) {
    const d = increments(batches, (b) => b.counts[k]!);
    const s = slopeOf(d);
    slopes[k] = s;
    if (s !== null && s > bound) {
      over.push(`${k} grows with slope ${fixed(s, 2)}, ${fixed(d.at(-3)!, 3)} per op at ${batches.at(-3)!.size} and ${fixed(d.at(-1)!, 3)} at ${batches.at(-1)!.size}`);
    }
  }
  return { slopes, over };
}

const clockSlope = (batches: Batch[]) => slopeOf(increments(batches, (b) => b.ns));

/** How far a kind with no counts may see its clock rise from the smallest size to the largest and
 * still be flat, when its increments are too small to give a slope. */
export const CLOCK_FLAT = 0.25;

/** Whether the clock at the largest size is within `CLOCK_FLAT` of the clock at the smallest. */
export function clockFlat(batches: Batch[]): boolean {
  if (batches.length < 2) return false;
  return batches.at(-1)!.ns <= batches[0]!.ns * (1 + CLOCK_FLAT);
}

/** The steepest a ramp's counts and its clock may grow. */
export interface Bounds {
  count: number;
  clock: number;
}

const BENCH_BOUNDS: Bounds = { count: COUNT_BOUND, clock: CLOCK_BOUND };

/** What each `// scaling: expect` allows a count to grow by; the clock gets the same margin above it
 * that `CLOCK_BOUND` has above `COUNT_BOUND`. */
export const EXPECT: Record<string, number> = { constant: 0.15, linear: COUNT_BOUND, nlogn: 1.35, karatsuba: 1.7 };

/** The kinds a ladder may declare. */
export const KINDS = ["run", "compile", "lsp", "fmt", "serve", "fetch", "mutate", "reload"] as const;

/** The variable a `fetch` ladder reads its server's address from. */
export const FETCH_URL_ENV = "NVS_SCALING_URL";

/** How far a `serve` ramp's peak memory may rise above the lowest peak it reached, as a fraction of that peak. */
export const PEAK_SLACK = 0.25;

/** The areas `--areas` expects a ladder in, each a folder under `benches/scaling/`. */
export const AREAS = [
  "compiler", "values", "arrays", "strings", "regex", "json", "markup", "formats", "templates", "numbers", "time",
  "database", "queue", "cache", "scheduler", "request", "connections", "traffic", "http-client", "lsp", "fmt", "app",
  "testing",
] as const;

/** What a `serve` ladder's size counts; the first is the default. */
export const SERVE_SIZES = ["requests", "headers", "header-bytes", "body-bytes", "query", "form", "connections", "routes"] as const;

/** The path every request of a `size routes` load asks for: the last route the printed program declares. */
export const ROUTES_PATH = "/last";

/** How many requests one load sends when the size shapes each request rather than counting them. */
export const SHAPED_REQUESTS = 1024;

/** The value of every header a `size headers` request adds. */
export const HEADER_VALUE = "a".repeat(32);

/** How many requests each open connection sends in a `size connections` load. */
export const PER_CONNECTION = 32;

/** A ladder's `// scaling:` lines. `size` is a `serve` ladder's alone, and empty for every other kind. */
export interface Ladder {
  kind: string;
  start: number;
  max: number;
  expect: string;
  proposal: boolean;
  size: string;
  /** A `run` ladder's `// scaling: rounds N`: each size runs half and all of N rounds, and the
   * difference per round is judged (`rampRounds`). Null when the ladder has no such line. */
  rounds: number | null;
}

/** The ladder `source` declares, or what is wrong with its `// scaling:` lines. */
export function ladderOf(source: string): Ladder | string {
  const seen: Record<string, string> = {};
  for (const m of source.matchAll(/^\/\/\s*scaling:\s*([a-z]+)(?:[ \t]+([^\s]+))?[ \t]*\r?$/gm)) seen[m[1]!] = m[2] ?? "";
  const unknown = Object.keys(seen).find((k) => !["kind", "start", "max", "expect", "proposal", "size", "rounds"].includes(k));
  if (unknown) return `\`// scaling: ${unknown}\` is not a ladder line`;
  const kind = seen.kind || "run";
  if (!(KINDS as readonly string[]).includes(kind)) return `\`// scaling: kind ${kind}\` is not one of ${KINDS.join(", ")}`;
  if ("size" in seen && kind !== "serve") return "`// scaling: size` belongs to a `serve` ladder alone";
  const size = kind === "serve" ? seen.size || SERVE_SIZES[0] : "";
  if (kind === "serve" && !(SERVE_SIZES as readonly string[]).includes(size)) return `\`// scaling: size ${size}\` is not one of ${SERVE_SIZES.join(", ")}`;
  if (!/^[0-9][0-9_]*$/.test(seen.start ?? "") || !/^[0-9][0-9_]*$/.test(seen.max ?? "")) return "it needs `// scaling: start N` and `// scaling: max N`";
  const expect = seen.expect ?? "";
  if (expect === "quadratic") return "`// scaling: expect quadratic` is never accepted";
  if (!(expect in EXPECT)) return `\`// scaling: expect\` must be one of ${Object.keys(EXPECT).join(", ")}`;
  let rounds: number | null = null;
  if ("rounds" in seen) {
    if (kind !== "run") return "`// scaling: rounds` belongs to a `run` ladder alone";
    if (!/^[0-9][0-9_]*$/.test(seen.rounds!) || number(seen.rounds!) < 2) return "`// scaling: rounds N` needs a whole number of at least 2";
    rounds = number(seen.rounds!);
  }
  return { kind, start: number(seen.start!), max: number(seen.max!), expect, proposal: "proposal" in seen, size, rounds };
}

/** The sizes a ladder runs: `start`, doubling, up to `max`. */
export function ladderSizes(start: number, max: number): number[] {
  const sizes: number[] = [];
  for (let s = start; s >= 1 && s <= max; s *= 2) sizes.push(s);
  return sizes;
}

/** The bounds a ladder that declares `expect` is judged against. */
export const boundsOf = (expect: string): Bounds => ({ count: EXPECT[expect]!, clock: EXPECT[expect]! + CLOCK_BOUND - COUNT_BOUND });

export interface Options {
  nvs: string;
  reps: number;
  wslNvs: string;
  callgrind: boolean;
  scratch: string;
}

/**
 * `nvs.toml` as it reads from `copyDir`: every quoted path that resolves, from `fromDir`, into `copied`
 * names the same file in the copy under `root`, and every other path that exists names the original.
 * A path in a configuration resolves from the folder the file is in, so a copy moved elsewhere needs
 * this to keep its capabilities, its app and its includes.
 */
export function rebased(text: string, fromDir: string, copyDir: string, copied: string, root: string): string {
  return text.replace(/"([^"\\\r\n]+)"/g, (whole, path: string) => {
    const moved = movedPath(path, fromDir, copyDir, copied, root);
    return moved === null ? whole : `"${moved}"`;
  });
}

/**
 * A program as it reads from `copyDir`: each path of an `autoload('<path>', {...})` line, or of its
 * list of paths, is moved as `rebased` moves a configuration's path. A bench of a package under
 * `packages/` loads it this way, and the copy is too deep in `.agent-tmp/` for the original relative
 * path to reach it.
 */
function rebasedAutoloads(text: string, fromDir: string, copyDir: string, copied: string, root: string): string {
  return text.replace(/(\bautoload\(\s*)(\[[^\]\r\n]*\]|'[^'\r\n]*')/g, (_whole, head: string, paths: string) => {
    const each = paths.replace(/'([^'\\\r\n]+)'/g, (literal, path: string) => {
      const moved = movedPath(path, fromDir, copyDir, copied, root);
      return moved === null ? literal : `'${moved}'`;
    });
    return `${head}${each}`;
  });
}

/** `path`, relative to `fromDir`, as a path relative to `copyDir`; `null` when it stays as written. */
function movedPath(path: string, fromDir: string, copyDir: string, copied: string, root: string): string | null {
  if (isAbsolute(path) || /^[a-z][a-z0-9+.-]*:/i.test(path)) return null;
  const target = resolve(fromDir, path);
  const inside = relative(copied, target);
  const moved = !inside.startsWith("..") && !isAbsolute(inside);
  if (!moved && !existsSync(target)) return null;
  const there = moved ? join(root, relative(ROOT, target)) : target;
  return relative(copyDir, there).replace(/\\/g, "/") || ".";
}

/**
 * A copy of the bench's whole folder under `root`, so its `.in`, `.nvsr` and the files it loads come
 * with it, and an `nvs.toml` beside the copy: the folder's own, or the repository's, rebased. The
 * bench's own `autoload` folders are rebased too. Returns the copy's repo-relative path.
 */
export function copyBench(bench: string, root: string): string {
  const dir = abs(dirname(bench));
  const copyDir = join(root, dirname(bench));
  cpSync(dir, copyDir, { recursive: true });
  const own = existsSync(join(dir, "nvs.toml"));
  const from = own ? dir : ROOT;
  writeFileSync(join(copyDir, "nvs.toml"), rebased(readFileSync(join(from, "nvs.toml"), "utf8"), from, copyDir, dir, root));
  writeCopy(bench, root, readFileSync(abs(bench), "utf8"));
  return rel(join(root, bench));
}

/** Writes `text`, a version of the program `bench`, as its copy under `root`, its `autoload` folders
 * rebased. Every write of a bench's copy goes through here, since a write of the raw source breaks them. */
export function writeCopy(bench: string, root: string, text: string): void {
  const dir = abs(dirname(bench));
  writeFileSync(join(root, bench), rebasedAutoloads(text, dir, join(root, dirname(bench)), dir, root));
}

/** The fastest of `reps` plain runs of `copy`, in nanoseconds. */
async function timeRun(nvs: string, copy: string, bench: string, reps: number): Promise<number> {
  let best = Infinity;
  for (let i = 0; i < reps; i++) {
    const out = await spawnProof([nvs, "run", copy], copy, TIMEOUT_MS, { unlogged: true });
    if (out.code !== 0) throw new ProgramFailed(`${bench} exited ${out.code} at a batch: ${firstLine(out.stderr)}`);
    best = Math.min(best, out.ms * 1e6);
  }
  return best;
}

/** Callgrind's instruction total for one `nvs <command> <file>`. Every ramp size is a new program, so
 * one plain run of it goes first and fills the compile cache. A cold compile's instructions spread as
 * much between four runs of one program as a whole step of the ramp, and a warm run repeats closely. */
async function instructions(opts: Options, command: string, file: string, bench: string): Promise<number> {
  await currentWslNvs(opts.wslNvs);
  const nvs = [process.platform === "win32" ? opts.wslNvs : opts.nvs, command, file];
  const wsl = (argv: string[]) => (process.platform === "win32" ? wslExec(argv) : argv);
  await spawnProof(wsl(nvs), file, TIMEOUT_MS, { unlogged: true });
  const argv = ["valgrind", "--tool=callgrind", "--callgrind-out-file=/dev/null", ...nvs];
  const out = await insideWsl(bench, () => spawnProof(wsl(argv), file, TIMEOUT_MS * 4, { unlogged: true }));
  return collected(out.stderr, bench);
}

/**
 * Runs `work`, which on Windows waits on callgrind inside WSL. One run at a large ramp size takes
 * minutes, and the Bash call's hang watch cannot read the CPU of work in the VM, so it would judge the
 * call stalled. The wait is declared to it for as long as the run lasts, and `spawnProof`'s own time
 * limit still ends a run that never finishes.
 */
async function insideWsl<T>(bench: string, work: () => Promise<T>): Promise<T> {
  if (process.platform !== "win32") return work();
  const done = waitOnPurpose(`callgrind runs ${bench} inside WSL, where this call's CPU cannot be read`);
  try {
    return await work();
  } finally {
    done();
  }
}

/**
 * The instruction total callgrind printed for `bench`, also written to standard error. A ramp runs
 * callgrind once per size, each run seconds long, and on Windows inside WSL, where the hang watch
 * cannot read the CPU, so this line is what shows it the ramp is working.
 */
function collected(stderr: string, bench: string): number {
  const m = COLLECTED_RE.exec(stderr);
  if (!m) throw new PerfError(`callgrind printed no instruction total for ${bench}: ${stderr.trim().split(/\r?\n/).at(-1) ?? ""}`);
  console.error(`nv scaling: callgrind ${bench}: ${m[1]} instructions`);
  return Number(m[1]);
}

/** How one kind of program is measured at one size, once its copy holds that size. */
export interface Measure {
  /** The counts the agreement test and the bounds judge. */
  keys: readonly string[];
  /** Whether the copy's closing literal is rewritten to the size. A kind that is not rewritten is
   * handed the size instead. */
  rewrites: boolean;
  take(copy: string, bench: string, opts: Options, size: number): Promise<{ counts: Record<string, number>; ns: number }>;
  /** The fastest of `--reps` timings alone, for the clock's second run. */
  clock(copy: string, bench: string, opts: Options, size: number): Promise<number>;
  /** Callgrind's instructions for the same work. */
  callgrind(copy: string, bench: string, opts: Options, size: number): Promise<number>;
  /** A failure the kind judges on its own over the whole ramp, beside the counts and the clock. */
  judge?(batches: Batch[]): string | null;
}

/** A program that runs: `nvs run --count` and the clock of `nvs run`. */
const RUN: Measure = {
  keys: COUNTS,
  rewrites: true,
  take: async (copy, bench, opts) => {
    // The timed runs go first. The first run of a binary compiles each component it calls into the
    // module cache, and a counting run that paid for that would count a one-time cost as the batch's.
    const ns = await timeRun(opts.nvs, copy, bench, Math.max(1, opts.reps));
    return { counts: await countProgram(opts.nvs, copy), ns };
  },
  clock: (copy, bench, opts) => timeRun(opts.nvs, copy, bench, opts.reps),
  callgrind: (copy, bench, opts) => instructions(opts, "run", copy, bench),
};

/** A `// scaling: file <name>` line in a printed program: what follows it, up to the next one, is the
 * file `<name>` beside the program, which the program can `require` or read as its input. A name may
 * start with folders, as `m1/src/K.nvs`, so a program can `autoload` many folders. A folder's name has
 * no dot, so no name reaches outside the copy. */
const PRINTED_FILE = /^\/\/ scaling: file ((?:\w[\w-]*\/)*[\w.-]+\.(?:nvs|nvsr|in|env)|nvs\.toml)\r?$/m;

/** Writes one printed file under `dir`, making the folders its name starts with. */
function writePrinted(dir: string, name: string, text: string): void {
  const path = join(dir, name);
  mkdirSync(dirname(path), { recursive: true });
  writeFileSync(path, text);
}

/** A printed program split at its `// scaling: file` lines: the program first, then each named file. */
export function printedFiles(stdout: string): { program: string; files: [string, string][] } {
  const parts = stdout.split(PRINTED_FILE);
  const files: [string, string][] = [];
  for (let i = 1; i + 1 < parts.length; i += 2) files.push([parts[i]!, parts[i + 1]!.replace(/^\r?\n/, "")]);
  return { program: parts[0]!, files };
}

/** The program a `compile` ladder prints, written beside its copy with any file it names. Returns its
 * repo-relative path. */
async function generate(copy: string, bench: string, opts: Options): Promise<string> {
  const out = await spawnProof([opts.nvs, "run", copy], copy, TIMEOUT_MS, { unlogged: true });
  if (out.code !== 0) throw new PerfError(`${bench} exited ${out.code} while printing its program: ${out.stderr.trim().split(/\r?\n/)[0] ?? ""}`);
  const program = copy.replace(/\.nvs$/, ".printed.nvs");
  const printed = printedFiles(out.stdout);
  writeFileSync(abs(program), printed.program);
  for (const [name, text] of printed.files) writePrinted(dirname(abs(program)), name, text);
  return program;
}

/** What a `// bench: prints` sibling printed, as the files written beside its bench: the bench's own
 * program first when the text before the first file line is not blank, then each named file. */
export function printedInputs(stdout: string, bench: string): [string, string][] {
  const printed = printedFiles(stdout);
  const own: [string, string][] = printed.program.trim() ? [[basename(bench), printed.program]] : [];
  return [...own, ...printed.files];
}

/** Runs the copy of a `// bench: prints` sibling, already at its size, and writes what it printed beside
 * `target`, the copy of its bench. */
async function printBeside(copy: string, target: string, sibling: string, opts: Options): Promise<void> {
  const out = await spawnProof([opts.nvs, "run", copy], copy, TIMEOUT_MS, { unlogged: true });
  if (out.code !== 0) throw new ProgramFailed(`${sibling} exited ${out.code} while printing its input: ${firstLine(out.stderr)}`);
  const files = printedInputs(out.stdout, target);
  if (!files.length) throw new PerfError(`${sibling} printed no \`// scaling: file\` line and no program`);
  for (const [name, text] of files) writePrinted(dirname(abs(target)), name, text);
}

/** The fastest of `reps` runs of `nvs check` on `program`, in nanoseconds. */
async function timeCheck(nvs: string, program: string, bench: string, reps: number): Promise<number> {
  let best = Infinity;
  for (let i = 0; i < reps; i++) {
    const out = await spawnProof([nvs, "check", program], program, TIMEOUT_MS, { unlogged: true });
    if (out.code !== 0) throw new PerfError(`the program ${bench} printed does not check: ${out.stderr.trim().split(/\r?\n/)[0] ?? ""}`);
    best = Math.min(best, out.ms * 1e6);
  }
  return best;
}

/** A program the ladder prints: the `compile:` line of `nvs check --count`, with `ir` from `nvs run
 * --count`, and the clock of `nvs check`. */
const COMPILE: Measure = {
  keys: [...COMPILE_COUNTS, "total"],
  rewrites: true,
  take: async (copy, bench, opts) => {
    const program = await generate(copy, bench, opts);
    const counts: Record<string, number> = {};
    for (const command of ["check", "run"]) {
      const out = await spawnProof([opts.nvs, command, "--count", program], program, TIMEOUT_MS, { unlogged: true });
      const line = compileCounts(out.stderr);
      if (out.code !== 0 || line === null) throw new PerfError(`\`nvs ${command} --count\` on the program ${bench} printed exited ${out.code}: ${out.stderr.trim().split(/\r?\n/)[0] ?? ""}`);
      Object.assign(counts, line);
    }
    const missing = COMPILE_COUNTS.find((k) => !(k in counts));
    if (missing) throw new PerfError(`the \`compile:\` line has no \`${missing}\` -- is ${opts.nvs} built from this tree?`);
    counts.total = COMPILE_COUNTS.reduce((sum, k) => sum + counts[k]!, 0);
    return { counts, ns: await timeCheck(opts.nvs, program, bench, opts.reps) };
  },
  clock: async (copy, bench, opts) => timeCheck(opts.nvs, await generate(copy, bench, opts), bench, opts.reps),
  callgrind: async (copy, bench, opts) => instructions(opts, "check", await generate(copy, bench, opts), bench),
};

/** The fastest of `reps` runs of `nvs fmt --check` on `program`, in nanoseconds. It exits 1 for a file
 * that would change and 2 for a file it refused, so only a 2 fails. */
async function timeFmt(nvs: string, program: string, bench: string, reps: number): Promise<number> {
  let best = Infinity;
  for (let i = 0; i < reps; i++) {
    const out = await spawnProof([nvs, "fmt", "--check", program], program, TIMEOUT_MS, { unlogged: true });
    if (out.code > 1) throw new PerfError(`\`nvs fmt\` refused the program ${bench} printed: ${out.stderr.trim().split(/\r?\n/)[0] ?? ""}`);
    best = Math.min(best, out.ms * 1e6);
  }
  return best;
}

/** A file the ladder prints, formatted: the clock of `nvs fmt --check`, and no counts. */
const FMT: Measure = {
  keys: [],
  rewrites: true,
  take: async (copy, bench, opts) => ({ counts: {}, ns: await timeFmt(opts.nvs, await generate(copy, bench, opts), bench, opts.reps) }),
  clock: async (copy, bench, opts) => timeFmt(opts.nvs, await generate(copy, bench, opts), bench, opts.reps),
  callgrind: async (copy, bench, opts) => instructions(opts, "fmt", await generate(copy, bench, opts), bench),
};

/** How far a `mutate` ramp's test runs per mutant may rise above its smallest size's. */
export const RUNS_PER_MUTANT_SLACK = 0.15;

/** One `nvs test --mutate --format json` of `program`: its clock in nanoseconds, how many mutants it
 * made, and how many test runs they took together. */
async function mutateRun(nvs: string, program: string, bench: string): Promise<{ ns: number; mutants: number; runs: number }> {
  const out = await spawnProof([nvs, "test", program, "--mutate", "--format", "json"], program, TIMEOUT_MS * 4, { unlogged: true });
  if (out.code !== 0) throw new PerfError(`\`nvs test --mutate\` exited ${out.code} on the program ${bench} printed: ${out.stderr.trim().split(/\r?\n/)[0] ?? ""}`);
  let mutants: { tests?: unknown }[];
  try {
    mutants = (JSON.parse(out.stdout) as { mutants?: { tests?: unknown }[] }).mutants ?? [];
  } catch {
    throw new PerfError(`\`nvs test --mutate --format json\` printed no JSON document for ${bench}`);
  }
  const runs = mutants.reduce((sum, m) => sum + (typeof m.tests === "number" ? m.tests : 0), 0);
  return { ns: out.ms * 1e6, mutants: mutants.length, runs };
}

/** Why a `mutate` ramp's test runs per mutant grew past `RUNS_PER_MUTANT_SLACK`, or null when they
 * stayed flat: a mutant runs the tests that reach its line, not the suite. */
export function runsPerMutantGrow(batches: Batch[]): string | null {
  const per = batches.map((b) => b.counts.runs! / Math.max(1, b.counts.mutants!));
  const first = per[0]!;
  const last = per.at(-1)!;
  if (last <= first * (1 + RUNS_PER_MUTANT_SLACK)) return null;
  return `test runs per mutant grow with the suite: ${fixed(first, 2)} at ${batches[0]!.size} and ${fixed(last, 2)} at ${batches.at(-1)!.size}`;
}

/** A program the ladder prints, mutation-tested: how many mutants `nvs test --mutate` made and how many
 * test runs they took, the clock of the whole run, and `runsPerMutantGrow` holding runs per mutant flat. */
const MUTATE: Measure = {
  keys: ["mutants", "runs"],
  rewrites: true,
  take: async (copy, bench, opts) => {
    const program = await generate(copy, bench, opts);
    let best = await mutateRun(opts.nvs, program, bench);
    for (let i = 1; i < opts.reps; i++) {
      const next = await mutateRun(opts.nvs, program, bench);
      if (next.ns < best.ns) best = next;
    }
    return { counts: { mutants: best.mutants, runs: best.runs }, ns: best.ns };
  },
  clock: async (copy, bench, opts) => {
    const program = await generate(copy, bench, opts);
    let best = Infinity;
    for (let i = 0; i < opts.reps; i++) best = Math.min(best, (await mutateRun(opts.nvs, program, bench)).ns);
    return best;
  },
  callgrind: (_copy, bench) => Promise.reject(new PerfError(`${bench} could not be judged, and a \`mutate\` ladder is not run under callgrind`)),
  judge: runsPerMutantGrow,
};

/** The URI the `lsp` ladder's document is opened at. No file is behind it and no root is named, so the
 * server indexes the open document alone and the session is the same under WSL as on Windows. */
export const LSP_URI = "file:///scaling/ladder.nvs";
/** The cursor a printed document marks, as an `.lspt` case marks it. */
const CURSOR = "<|>";

/**
 * The session an `lsp` ladder runs on the document it printed, in the order it is sent: the
 * handshake, open, one edit that appends a comment line, then completion, hover and references at the
 * `<|>` the document marks, the document's code lenses, then shutdown and exit. Requests carry ids 1
 * to 6 in that order. Returns
 * null when the document marks no cursor.
 */
export function lspScript(printed: string): object[] | null {
  const at = printed.indexOf(CURSOR);
  if (at < 0) return null;
  const text = printed.slice(0, at) + printed.slice(at + CURSOR.length);
  const before = text.slice(0, at).split("\n");
  const position = { line: before.length - 1, character: before.at(-1)!.length };
  const doc = { textDocument: { uri: LSP_URI }, position };
  return [
    { id: 1, method: "initialize", params: { processId: null, rootUri: null, capabilities: {} } },
    { method: "initialized", params: {} },
    { method: "textDocument/didOpen", params: { textDocument: { uri: LSP_URI, languageId: "nvs", version: 1, text } } },
    { method: "textDocument/didChange", params: { textDocument: { uri: LSP_URI, version: 2 }, contentChanges: [{ text: `${text}// edited\n` }] } },
    { id: 2, method: "textDocument/completion", params: doc },
    { id: 3, method: "textDocument/hover", params: doc },
    { id: 4, method: "textDocument/references", params: { ...doc, context: { includeDeclaration: true } } },
    { id: 5, method: "textDocument/codeLens", params: { textDocument: { uri: LSP_URI } } },
    { id: 6, method: "shutdown", params: null },
    { method: "exit", params: null },
  ];
}

/** The messages `nvs lsp` has written so far, as they arrive on its stdout. */
class LspReader {
  private buffer = Buffer.alloc(0);
  private readonly got: Record<string, unknown>[] = [];
  private wake: (() => void) | null = null;
  private ended = false;

  constructor(stdout: ReadableStream<Uint8Array>) {
    void (async () => {
      for await (const chunk of stdout) {
        this.buffer = Buffer.concat([this.buffer, chunk]);
        for (;;) {
          const end = this.buffer.indexOf("\r\n\r\n");
          if (end < 0) break;
          const length = Number(/Content-Length:\s*(\d+)/i.exec(this.buffer.subarray(0, end).toString())?.[1]);
          if (this.buffer.length < end + 4 + length) break;
          this.got.push(JSON.parse(this.buffer.subarray(end + 4, end + 4 + length).toString("utf8")));
          this.buffer = this.buffer.subarray(end + 4 + length);
        }
        this.wake?.();
      }
      this.ended = true;
      this.wake?.();
    })();
  }

  /** The first message `match` accepts, removed from what has arrived. */
  async next(match: (m: Record<string, unknown>) => boolean, what: string): Promise<Record<string, unknown>> {
    for (;;) {
      const at = this.got.findIndex(match);
      if (at >= 0) return this.got.splice(at, 1)[0]!;
      if (this.ended) throw new PerfError(`\`nvs lsp\` exited before it sent ${what}`);
      await new Promise<void>((wake) => (this.wake = wake));
    }
  }
}

/** One `nvs lsp` session over the script, timed from the open to the answer to references, in
 * nanoseconds. Each step waits for what it causes: the open for its diagnostics, a request for its
 * response. The edit's analysis runs when the completion request arrives, so it is inside the clock. */
async function lspSession(nvs: string, script: object[], bench: string): Promise<number> {
  const child = Bun.spawn([nvs, "lsp"], { cwd: ROOT, stdin: "pipe", stdout: "pipe", stderr: "ignore", env: { LLVM_PROFILE_FILE: DISCARD_PROFILE, ...process.env } });
  const reader = new LspReader(child.stdout);
  const timer = setTimeout(() => child.kill(), TIMEOUT_MS);
  const send = (m: object) => {
    child.stdin.write(lspFrame(m));
    child.stdin.flush();
  };
  const answer = async (m: object) => {
    const id = (m as { id: number }).id;
    send(m);
    const got = await reader.next((r) => r.id === id && !("method" in r), `an answer to ${(m as { method: string }).method}`);
    if (got.error) throw new PerfError(`\`nvs lsp\` answered ${(m as { method: string }).method} on the document ${bench} printed with an error: ${JSON.stringify(got.error)}`);
  };
  try {
    const [init, initialized, open, edit, ...rest] = script;
    const [completion, hover, references, lenses, shutdown, exit] = rest;
    await answer(init!);
    send(initialized!);
    const started = performance.now();
    send(open!);
    await reader.next((m) => m.method === "textDocument/publishDiagnostics" && (m.params as { uri: string }).uri === LSP_URI, "diagnostics for the opened document");
    send(edit!);
    for (const request of [completion!, hover!, references!, lenses!]) await answer(request);
    const ns = (performance.now() - started) * 1e6;
    await answer(shutdown!);
    send(exit!);
    child.stdin.end();
    await child.exited;
    return ns;
  } finally {
    clearTimeout(timer);
    child.kill();
  }
}

/** The fastest of `reps` sessions on the document the ladder prints. */
async function timeLsp(nvs: string, printed: string, bench: string, reps: number): Promise<number> {
  const script = lspScript(readFileSync(abs(printed), "utf8"));
  if (script === null) throw new PerfError(`the document ${bench} printed marks no \`${CURSOR}\` cursor`);
  let best = Infinity;
  for (let i = 0; i < reps; i++) best = Math.min(best, await lspSession(nvs, script, bench));
  return best;
}

/** Callgrind's instruction total for the whole session, its messages piped in from a file beside the copy. */
async function lspInstructions(opts: Options, printed: string, bench: string): Promise<number> {
  const script = lspScript(readFileSync(abs(printed), "utf8"));
  if (script === null) throw new PerfError(`the document ${bench} printed marks no \`${CURSOR}\` cursor`);
  const feed = printed.replace(/\.nvs$/, ".lspin");
  writeFileSync(abs(feed), script.map(lspFrame).join(""));
  await currentWslNvs(opts.wslNvs);
  const nvs = process.platform === "win32" ? opts.wslNvs : opts.nvs;
  const shell = ["sh", "-c", `valgrind --tool=callgrind --callgrind-out-file=/dev/null '${nvs}' lsp < '${feed}'`];
  const out = await insideWsl(bench, () => spawnProof(process.platform === "win32" ? wslExec(shell) : shell, printed, TIMEOUT_MS * 4, { unlogged: true }));
  return collected(out.stderr, bench);
}

/** A document the ladder prints, opened, edited and asked about in `nvs lsp`: the clock alone, as `fmt`. */
const LSP: Measure = {
  keys: [],
  rewrites: true,
  take: async (copy, bench, opts) => ({ counts: {}, ns: await timeLsp(opts.nvs, await generate(copy, bench, opts), bench, opts.reps) }),
  clock: async (copy, bench, opts) => timeLsp(opts.nvs, await generate(copy, bench, opts), bench, opts.reps),
  callgrind: async (copy, bench, opts) => lspInstructions(opts, await generate(copy, bench, opts), bench),
};

/** The load a `serve` ladder whose size counts `what` sends at size `n`: the path and shape of every
 * request, how many requests, and over how many keep-alive connections. */
export function serveShape(what: string, n: number): { path: string; shape: HttpShape; requests: number; concurrency: number } {
  const one = { path: "/", shape: {}, requests: SHAPED_REQUESTS, concurrency: 1 };
  switch (what) {
    case "requests":
      return { ...one, requests: n };
    case "headers":
      return { ...one, shape: { headers: Array.from({ length: n }, (_, i): [string, string] => [`x-field-${i}`, HEADER_VALUE]) } };
    case "header-bytes":
      return { ...one, shape: { headers: [["x-field", "a".repeat(n)]] } };
    case "body-bytes":
      return { ...one, shape: { body: Buffer.alloc(n, "a") } };
    case "query":
      return { ...one, path: `/?${fields(n)}` };
    case "form":
      return { ...one, shape: { body: Buffer.from(fields(n), "latin1") } };
    case "connections":
      return { ...one, requests: n * PER_CONNECTION, concurrency: n };
    case "routes":
      return { ...one, path: ROUTES_PATH };
    default:
      throw new PerfError(`\`size ${what}\` has no load`);
  }
}

/** `n` urlencoded fields, `p0` upwards and the last of them `q`: a `query` load's query string and a
 * `form` load's body. */
function fields(n: number): string {
  return `${Array.from({ length: n - 1 }, (_, i) => `p${i}=value&`).join("")}q=1`;
}

/** The load `serveShape` gives for this size, sent to an `nvs serve` of the copy booted for this size
 * alone and stopped after it: the fastest of `reps` loads in nanoseconds, and the lowest peak memory the
 * server process reached across them, in the unit the OS reports. */
async function serveLoad(copy: string, bench: string, opts: Options, what: string, size: number): Promise<{ ns: number; peak: number }> {
  const load = serveShape(what, size);
  let ns = Infinity;
  let peak = Infinity;
  const why = (e: unknown) => messageOf(e).trim().split(/\r?\n/)[0] ?? "";
  for (let i = 0; i < opts.reps; i++) {
    const port = await freePort();
    const argv = [opts.nvs, "serve", abs(copy), "--listen", `127.0.0.1:${port}`];
    const server = await Server.start(argv, port, dirname(abs(copy)), { LLVM_PROFILE_FILE: DISCARD_PROFILE }).catch((e: unknown) => {
      throw new PerfError(`\`nvs serve\` did not start on ${bench}: ${why(e)}`);
    });
    try {
      ns = Math.min(ns, (await hammer(() => HttpConn.open(port, load.path, load.shape), load.requests, load.concurrency)).elapsed * 1e9);
    } catch (e) {
      throw new PerfError(`\`nvs serve\` failed a request at size ${size} (${what}) of ${bench}: ${why(e)}`);
    } finally {
      await server.stop();
    }
    const p = server.peakMemory();
    if (p === null) throw new PerfError(`the OS reported no peak memory for the server ${bench} ran`);
    peak = Math.min(peak, p);
  }
  return { ns, peak };
}

/** Why a `serve` ramp's peak memory grew past `PEAK_SLACK`, or null when it stayed flat. */
export function peakGrows(batches: Batch[]): string | null {
  const peaks = batches.map((b) => b.counts.peak!);
  const low = Math.min(...peaks);
  const last = peaks.at(-1)!;
  if (last <= low * (1 + PEAK_SLACK)) return null;
  return `peak memory grows with requests served: ${fixed((last / low - 1) * 100, 0)}% above its lowest at ${batches.at(-1)!.size} requests`;
}

/** The program every request runs, under the load its size `what` shapes: the clock of the whole load,
 * and the server's peak memory, which `peakGrows` holds flat when the size counts requests served. */
const serve = (what: string): Measure => {
  // `routes` serves the program the ladder prints at this size; every other size serves the ladder.
  const program = async (copy: string, bench: string, opts: Options) => (what === "routes" ? generate(copy, bench, opts) : copy);
  return {
    keys: [],
    rewrites: what === "routes",
    take: async (copy, bench, opts, size) => {
      const { ns, peak } = await serveLoad(await program(copy, bench, opts), bench, opts, what, size);
      return { counts: { peak }, ns };
    },
    clock: async (copy, bench, opts, size) => (await serveLoad(await program(copy, bench, opts), bench, opts, what, size)).ns,
    callgrind: (_copy, bench) => Promise.reject(new PerfError(`the clock's slope of ${bench} could not be read, and a \`serve\` ladder is not run under callgrind`)),
    ...(what === "requests" ? { judge: peakGrows } : {}),
  };
};

// What a `reload` ladder's printed program marks as its one edit: the integer literal after a
// `/*edit*/` comment.
export const EDIT_MARK = /\/\*edit\*\/\s*(\d+)/;

/** The counts of a `program reloaded` record that a `reload` ladder judges. */
export const RELOAD_COUNTS = ["checked", "compiled", "written"] as const;

/** `text` with its `EDIT_MARK` literal raised by `by`, or null when it has no mark. Every edit of a
 * ramp writes a value no earlier edit wrote, so no reload is a revert to a unit already compiled. */
export function edited(text: string, by: number): string | null {
  const m = EDIT_MARK.exec(text);
  if (!m) return null;
  return text.slice(0, m.index) + `/*edit*/ ${Number(m[1]) + by}` + text.slice(m.index + m[0].length);
}

/** `text` with a comment line put above the line of its `EDIT_MARK`, at that line's indent, or null
 * when it has no mark. The comment names `n`, so no edit of a ramp writes a text an earlier one wrote,
 * and every line below it moves down by one. */
export function commented(text: string, n: number): string | null {
  const m = EDIT_MARK.exec(text);
  if (!m) return null;
  const start = text.lastIndexOf("\n", m.index) + 1;
  const indent = /^[ \t]*/.exec(text.slice(start))![0];
  return `${text.slice(0, start)}${indent}// comment edit ${n}\n${text.slice(start)}`;
}

/** The counts of the JSON `program reloaded` record `line` is, or null when it is not one. */
export function reloadRecord(line: string): Record<string, number> | null {
  if (!line.includes("program reloaded")) return null;
  const counts: Record<string, number> = {};
  for (const k of [...RELOAD_COUNTS, "reused"]) {
    const m = new RegExp(`"${k}":(\\d+)`).exec(line);
    if (!m) return null;
    counts[k] = Number(m[1]);
  }
  return counts;
}

/** Why a `reload` ramp's work after one edit moved with the program's size, or null when every count
 * in `RELOAD_COUNTS` is the same at every size. */
export function reloadWorkGrows(batches: Batch[]): string | null {
  const moved = RELOAD_COUNTS.filter((k) => batches.some((b) => b.counts[k] !== batches[0]!.counts[k]));
  if (!moved.length) return null;
  return moved.map((k) => `${k} moves with the program's size: ${batches.map((b) => `${b.counts[k]} at ${b.size}`).join(", ")}`).join("; ");
}

/** How long a `reload` ladder waits for the record of one reload after `nvs reload` returns. */
const RECORD_WAIT_MS = 30_000;

/**
 * The program the ladder prints at this size, served by `nvs serve` in its own data folder, then
 * `reps` times two edits, each followed by `nvs reload`: the marked literal raised by one, then a
 * comment line put above it. The clock is the fastest `nvs reload`, and the counts are each
 * record's, the largest across both edits and the reps.
 */
async function reloadLoad(copy: string, bench: string, opts: Options): Promise<{ counts: Record<string, number>; ns: number }> {
  const program = await generate(copy, bench, opts);
  const dir = dirname(abs(program));
  const marked = readdirSync(dir)
    .filter((f) => f.endsWith(".nvs"))
    .map((f) => join(dir, f))
    .filter((f) => resolve(f) !== resolve(abs(copy)) && EDIT_MARK.test(readFileSync(f, "utf8")));
  if (marked.length !== 1) throw new PerfError(`the program ${bench} printed marks ${marked.length} \`/*edit*/\` literals, not one`);
  const data = join(dir, ".nvsdata");
  rmSync(data, { recursive: true, force: true });
  const port = await freePort();
  const why = (e: unknown) => messageOf(e).trim().split(/\r?\n/)[0] ?? "";
  // The server runs in the program's folder, where its printed `nvs.toml` is, so the binary's path is made absolute.
  const argv = [abs(opts.nvs), "--data", data, "serve", abs(program), "--listen", `127.0.0.1:${port}`];
  const server = await Server.start(argv, port, dir, { LLVM_PROFILE_FILE: DISCARD_PROFILE }).catch((e: unknown) => {
    throw new PerfError(`\`nvs serve\` did not start on the program ${bench} printed: ${why(e)}`);
  });
  const counts: Record<string, number> = Object.fromEntries(RELOAD_COUNTS.map((k) => [k, 0]));
  let ns = Infinity;
  try {
    const edits = Array.from({ length: opts.reps }, (_, i) => [
      (text: string) => edited(text, 1)!,
      (text: string) => commented(text, i)!,
    ]).flat();
    for (const edit of edits) {
      // The server keeps a window of its last lines, so a new record is told apart by its text: each
      // names the new program's digest.
      const lastRecord = () => server.lines().findLast((l) => reloadRecord(l) !== null);
      const seen = lastRecord();
      const file = marked[0]!;
      const temp = `${file}.tmp`;
      writeFileSync(temp, edit(readFileSync(file, "utf8")));
      renameSync(temp, file);
      const out = await spawnProof([opts.nvs, "--data", data, "reload"], program, TIMEOUT_MS, { unlogged: true });
      if (out.code !== 0) throw new PerfError(`\`nvs reload\` exited ${out.code} on the program ${bench} printed: ${firstLine(out.stderr || out.stdout)}`);
      ns = Math.min(ns, out.ms * 1e6);
      // The record is written as the swap lands, and the server's pipe may deliver it just after
      // `nvs reload` returns.
      let record: Record<string, number> | null = null;
      for (const deadline = Date.now() + RECORD_WAIT_MS; record === null && Date.now() < deadline; ) {
        const line = lastRecord();
        if (line !== undefined && line !== seen) record = reloadRecord(line);
        else await Bun.sleep(20);
      }
      if (!record) throw new PerfError(`no \`program reloaded\` record with its counts within ${RECORD_WAIT_MS / 1000}s of \`nvs reload\` on ${bench}:\n${server.said()}`);
      for (const k of RELOAD_COUNTS) counts[k] = Math.max(counts[k]!, record[k]!);
      counts.reused = record.reused!;
    }
  } finally {
    await server.stop();
  }
  return { counts, ns };
}

/** A program a development server reloads after one body edit and one comment edit: the record's
 * counts, which must not move with the size, and the clock of `nvs reload`. */
const RELOAD: Measure = {
  keys: RELOAD_COUNTS,
  rewrites: true,
  take: (copy, bench, opts) => reloadLoad(copy, bench, opts),
  clock: async (copy, bench, opts) => (await reloadLoad(copy, bench, opts)).ns,
  callgrind: (_copy, bench) => Promise.reject(new PerfError(`the clock's slope of ${bench} could not be read, and a \`reload\` ladder is not run under callgrind`)),
  judge: reloadWorkGrows,
};

/** `body`, run while an `nvs serve` of the `fetch` ladder's `<name>/server.nvs` listens on a free port
 * and `FETCH_URL_ENV` names it to every program `body` starts. */
async function withServer<T>(bench: string, opts: Options, body: () => Promise<T>): Promise<T> {
  const fixture = abs(bench.replace(/\.nvs$/, "/server.nvs"));
  const port = await freePort();
  const argv = [opts.nvs, "serve", fixture, "--listen", `127.0.0.1:${port}`];
  const server = await Server.start(argv, port, dirname(fixture), { LLVM_PROFILE_FILE: DISCARD_PROFILE }).catch((e: unknown) => {
    throw new PerfError(`\`nvs serve\` did not start on the server ${bench} fetches from: ${messageOf(e).trim().split(/\r?\n/)[0] ?? ""}`);
  });
  const before = process.env[FETCH_URL_ENV];
  process.env[FETCH_URL_ENV] = `http://127.0.0.1:${port}`;
  try {
    return await body();
  } finally {
    if (before === undefined) delete process.env[FETCH_URL_ENV];
    else process.env[FETCH_URL_ENV] = before;
    await server.stop();
  }
}

/** A program that downloads from the server beside it: `run`'s counts and clock, taken while that server listens. */
const FETCH: Measure = {
  keys: COUNTS,
  rewrites: true,
  take: (copy, bench, opts, size) => withServer(bench, opts, () => RUN.take(copy, bench, opts, size)),
  clock: (copy, bench, opts, size) => withServer(bench, opts, () => RUN.clock(copy, bench, opts, size)),
  callgrind: (_copy, bench) => Promise.reject(new PerfError(`${bench} could not be judged, and a \`fetch\` ladder is not run under callgrind`)),
};

const MEASURES: Record<string, Measure> = { run: RUN, compile: COMPILE, lsp: LSP, fmt: FMT, fetch: FETCH, mutate: MUTATE, reload: RELOAD };

/** One bench, ramped over batches of its operation and judged. */
export async function rampOne(bench: string, opts: Options, measure: Measure = RUN): Promise<Judged> {
  const judged: Judged = { bench, verdict: "skipped", sizes: [], slopes: {}, clock: null, notes: [] };
  const source = read(bench);
  const skip = skipReason(source);
  if (skip) return { ...judged, notes: [skip] };
  const m = ITER_RE.exec(source);
  if (!m) return { ...judged, notes: ["declares no `// bench: iterations N`"] };
  const iterations = number(m[1]!);
  const sizes = batchSizes(iterations);
  if (sizes.length < MIN_BATCHES) return { ...judged, notes: [`\`iterations ${iterations}\` is too few to ramp`] };
  if (withBatch(source, iterations, sizes[0]!) === null) return { ...judged, notes: ["its closing `echo Bench::run(...)` does not pass `iterations` as one literal"] };
  return rampAt(judged, source, iterations, sizes, BENCH_BOUNDS, measure, opts);
}

/** A bench's `.scale.nvs` sibling, ramped over the input sizes its `start` and `max` lines give, as a
 * ladder's are, and judged against the bound `expect` names in `EXPECT`. A sibling that declares
 * `// bench: prints` prints the bench's input at each size, and the bench is what is measured. */
export async function rampSize(sibling: string, expect: string, opts: Options, measure: Measure = RUN): Promise<Judged> {
  const judged: Judged = { bench: sibling, verdict: "invalid", sizes: [], slopes: {}, clock: null, notes: [] };
  const source = read(sibling);
  const seen: Record<string, number> = Object.fromEntries([...source.matchAll(SIZE_RE)].map((m) => [m[1]!, number(m[2]!)]));
  if (seen.start === undefined || seen.max === undefined) return { ...judged, notes: ["it needs `// bench: start N` and `// bench: max N`"] };
  const sizes = ladderSizes(seen.start, seen.max);
  if (sizes.length < MIN_BATCHES) return { ...judged, notes: [`\`start ${seen.start}\` to \`max ${seen.max}\` is fewer than ${MIN_BATCHES} doublings`] };
  if (withBatch(source, seen.start, seen.start) === null) return { ...judged, notes: ["its closing `echo Bench::run(...)` does not pass `start` as one literal"] };
  return rampAt(judged, source, seen.start, sizes, boundsOf(expect), measure, opts, PRINTS_RE.test(source));
}

/** What one operation costs at one input size: the difference between a batch of `hi.size` operations and
 * one of `lo.size`, per added operation, so everything the program does once cancels. The result's `size`
 * is the input size. */
export function perOpOf(input: number, lo: Batch, hi: Batch, keys: readonly string[]): Batch {
  const per = (a: number, b: number) => (b - a) / (hi.size - lo.size);
  return { size: input, counts: Object.fromEntries(keys.map((k) => [k, per(lo.counts[k]!, hi.counts[k]!)])), ns: per(lo.ns, hi.ns) };
}

/**
 * A `constant` bench's `.scale.nvs` sibling, judged by what one operation costs at each input size.
 * Whole-run totals cannot judge it: the set-up that builds the input grows with it, and a `--request`
 * run loads the whole body, so every total grows. At each size the program runs at two batches, half its
 * rounds and all of them, and their difference per operation (`perOpOf`) is judged against `expect`'s
 * bound as a size ramp's totals are. A `// bench: prints` sibling prints its bench's input, and the bench's
 * `iterations` are its rounds. Any other sibling declares `// bench: rounds N` and its closing call passes
 * N beside `start`. The clock of one operation is the difference of two runs, which is noise next to a
 * count, so it is recorded and not judged; the bench's own batch ramp judges its clock.
 */
export async function rampPerOp(sibling: string, bench: string, expect: string, opts: Options, measure: Measure = RUN): Promise<Judged> {
  const judged: Judged = { bench: sibling, verdict: "invalid", sizes: [], slopes: {}, clock: null, notes: [] };
  const source = read(sibling);
  const seen: Record<string, number> = Object.fromEntries([...source.matchAll(SIZE_RE)].map((m) => [m[1]!, number(m[2]!)]));
  if (seen.start === undefined || seen.max === undefined) return { ...judged, notes: ["it needs `// bench: start N` and `// bench: max N`"] };
  const start = seen.start;
  const sizes = ladderSizes(start, seen.max);
  if (sizes.length < MIN_BATCHES) return { ...judged, notes: [`\`start ${start}\` to \`max ${seen.max}\` is fewer than ${MIN_BATCHES} doublings`] };
  const prints = PRINTS_RE.test(source);
  const own = prints ? read(bench) : source;
  const m = (prints ? ITER_RE : ROUNDS_RE).exec(own);
  if (!m) return { ...judged, notes: [prints ? `${bench} declares no \`// bench: iterations N\`` : "a sibling that does not print its bench's input needs `// bench: rounds N`"] };
  const rounds = number(m[1]!);
  if (rounds < 2) return { ...judged, notes: [`${rounds} rounds cannot be halved`] };
  const lo = rounds >> 1;
  // The text of the sibling at `size`, and of the measured program at `size` and `batch`.
  const siblingAt = (size: number) => withBatch(source, start, size);
  const programAt = (size: number, batch: number) => (prints ? withBatch(own, rounds, batch) : withRounds(source, start, size, rounds, batch));
  for (const size of sizes) {
    if (siblingAt(size) === null || programAt(size, lo) === null || programAt(size, rounds) === null) {
      return { ...judged, notes: [`its closing \`echo Bench::run(...)\` does not pass \`start\` and the rounds as one literal each at size ${size}`] };
    }
  }
  return judgePerOp(judged, { own, prints, bench, sizes, lo, rounds, siblingAt, programAt }, boundsOf(expect).count, measure, opts);
}

/** What `judgePerOp` ramps: the program text at each size and batch, and, for a sibling that prints its
 * bench's input (`prints`), the sibling's own text at each size and the `bench` it prints for. */
export interface PerOpPlan {
  own: string;
  prints: boolean;
  bench: string;
  sizes: number[];
  lo: number;
  rounds: number;
  siblingAt: (size: number) => string | null;
  programAt: (size: number, batch: number) => string | null;
}

/** Runs `plan` at `lo` and at all of its rounds at each size, and judges the difference per round
 * (`perOpOf`) against `bound`. A count fails only when a second ramp puts it over its bound too, and
 * the clock is recorded and not judged. `judged.bench` is the program the copy is made from. */
async function judgePerOp(judged: Judged, plan: PerOpPlan, bound: number, measure: Measure, opts: Options): Promise<Judged> {
  const { own, prints, bench, sizes, lo, rounds, siblingAt, programAt } = plan;
  const sibling = judged.bench;
  const missing = await servicesFor(own);
  if (missing) throw new PerfError(`${sibling} ${missing}`);
  const root = join(opts.scratch, sibling.replace(/[\\/]/g, "~"));
  const copy = copyBench(sibling, root);
  const target = prints ? copy.replace(/\.scale\.nvs$/, ".nvs") : copy;
  const measured = prints ? bench : sibling;
  const ramp = async (): Promise<Batch[]> => {
    const out: Batch[] = [];
    for (const size of sizes) {
      progress(`scaling: ${sibling} at ${size}, one operation`);
      if (prints) {
        writeCopy(sibling, root, siblingAt(size)!);
        await printBeside(copy, target, sibling, opts);
      }
      const at = async (batch: number): Promise<Batch> => {
        writeCopy(measured, root, programAt(size, batch)!);
        return { size: batch, ...(await measure.take(target, sibling, opts, size)) };
      };
      out.push(perOpOf(size, await at(lo), await at(rounds), measure.keys));
    }
    return out;
  };
  const batches = await ramp();
  judged.sizes = sizes;
  judged.perOp = batches.at(-1)!.counts;
  const { slopes, over } = judgeCounts(batches, measure.keys, bound);
  if (over.length) {
    // As in `rampAt`, a count fails only when a second run puts it over its bound too.
    const second = judgeCounts(await ramp(), measure.keys, bound);
    for (const o of [...over]) {
      const k = o.slice(0, o.indexOf(" "));
      if (second.over.some((s) => s.startsWith(`${k} `))) continue;
      over.splice(over.indexOf(o), 1);
      judged.notes.push(`${o}, which did not repeat on a second run`);
    }
  }
  judged.slopes = slopes;
  judged.clock = clockSlope(batches);
  if (over.length) return { ...judged, verdict: "grows", notes: [...judged.notes, ...over] };
  return { ...judged, verdict: "flat" };
}

/** A sibling's source with its closing call passing `size` where it passed `start`, and `batch` where it
 * passed `rounds`. Null when either is not one literal there, which includes a `size` equal to `rounds`. */
export function withRounds(source: string, start: number, size: number, rounds: number, batch: number): string | null {
  const sized = withBatch(source, start, size);
  return sized === null ? null : withBatch(sized, rounds, batch);
}

/** What the perf proof's growth found for one bench: what it declares, every ramp it ran, and each way
 * those ramps miss the declaration. */
export interface Growth {
  complexity: string | null;
  ramps: Judged[];
  findings: string[];
}

/**
 * The growth half of the perf proof (`rule:testing/feature-proofs`): the bench's ramp over batches, whose
 * cost per operation may not rise, and for a complexity other than `constant` the size ramp of its
 * `.scale.nvs` sibling under that complexity's bound. A ramp that grows is a finding, and so is a
 * program that cannot be ramped because it is malformed or exits with an error. A ramp that stays
 * unclear keeps its notes and is judged neither way. `required` makes a bench with no
 * `// bench: complexity` line a finding. Callgrind runs only where `opts.callgrind` allows it and the
 * counts did not settle. When its instructions settle the bench's ramp, the bench's `iterations` is
 * lowered to twice that batch (`withIterations`), so a later ramp tops out there and needs no callgrind
 * while its counts settle. N is never raised.
 */
export async function growthOf(bench: string, opts: Options, required: boolean, measure: Measure = RUN): Promise<Growth> {
  const complexity = COMPLEXITY_RE.exec(read(bench))?.[1] ?? null;
  const growth: Growth = { complexity, ramps: [], findings: [] };
  if (complexity === null && required) growth.findings.push("declares no `// bench: complexity`");
  const known = complexity !== null && complexity in EXPECT;
  if (complexity !== null && !known) growth.findings.push(`\`// bench: complexity ${complexity}\` is not one of ${Object.keys(EXPECT).join(", ")}`);
  const judge = async (program: string, ramp: () => Promise<Judged>, grows: string) => {
    let j: Judged;
    try {
      j = await ramp();
    } catch (e) {
      if (!(e instanceof PerfError)) throw e;
      j = { bench: program, verdict: e instanceof ProgramFailed ? "invalid" : "unclear", sizes: [], slopes: {}, clock: null, notes: [e.message] };
    }
    growth.ramps.push(j);
    if (j.verdict === "grows") growth.findings.push(`${grows}: ${j.notes.join("; ")}`);
    if (j.verdict === "invalid") growth.findings.push(`${program} cannot be ramped: ${j.notes.join("; ")}`);
    return j;
  };
  const batched = await judge(bench, () => rampOne(bench, opts, measure), "its cost per operation rises as its batches double");
  if (batched.threshold !== undefined) {
    const source = read(bench);
    const was = number(ITER_RE.exec(source)![1]!);
    const lowered = 2 * batched.threshold < was ? withIterations(source, was, 2 * batched.threshold) : null;
    if (lowered !== null) {
      writeFileSync(abs(bench), lowered);
      batched.notes.push(`callgrind settled the ramp at ${batched.threshold}, so \`iterations\` is now ${2 * batched.threshold}`);
    }
  }
  if (!known) return growth;
  const sibling = bench.replace(/\.nvs$/, ".scale.nvs");
  if (complexity === "constant") {
    // A `constant` bench needs no sibling, and one it has is judged by what one operation costs.
    if (existsSync(abs(sibling))) await judge(sibling, () => rampPerOp(sibling, bench, complexity, opts, measure), "one operation costs more as its input doubles");
    return growth;
  }
  if (!existsSync(abs(sibling))) {
    growth.findings.push(`declares \`complexity ${complexity}\` and has no ${sibling} to ramp its input`);
    return growth;
  }
  await judge(sibling, () => rampSize(sibling, complexity!, opts, measure), `it grows faster than \`complexity ${complexity}\` as its input doubles`);
  return growth;
}

/** One ladder, ramped over its sizes and judged against what it declares. */
async function ladderOne(bench: string, opts: Options): Promise<Judged> {
  const judged: Judged = { bench, verdict: "invalid", sizes: [], slopes: {}, clock: null, notes: [] };
  const source = read(bench);
  const ladder = ladderOf(source);
  if (typeof ladder === "string") return { ...judged, notes: [ladder] };
  const skip = skipReason(source);
  if (skip) return { ...judged, verdict: "skipped", notes: [skip] };
  const measure = ladder.kind === "serve" ? serve(ladder.size) : MEASURES[ladder.kind]!;
  const sizes = ladderSizes(ladder.start, ladder.max);
  if (sizes.length < MIN_BATCHES) return { ...judged, notes: [`\`start ${ladder.start}\` to \`max ${ladder.max}\` is fewer than ${MIN_BATCHES} doublings`] };
  if (measure.rewrites && withBatch(source, ladder.start, ladder.start) === null) return { ...judged, notes: ["its closing `echo Bench::run(...)` does not pass `start` as one literal"] };
  if (ladder.rounds !== null) {
    const plan = roundsPlan(source, ladder);
    if (typeof plan === "string") return { ...judged, notes: [plan] };
    return proposed(await judgePerOp(judged, plan, boundsOf(ladder.expect).count, measure, opts), ladder);
  }
  return proposed(await rampAt(judged, source, ladder.start, sizes, boundsOf(ladder.expect), measure, opts), ladder);
}

/**
 * What a `run` ladder with `// scaling: rounds N` ramps: at each size its closing call passes the size
 * where it passed `start`, and half of N or all of N where it passed N (`withRounds`), so the input it
 * builds once cancels out of the difference. A string says why the closing call cannot be rewritten.
 */
export function roundsPlan(source: string, ladder: Ladder): PerOpPlan | string {
  const rounds = ladder.rounds!;
  const lo = rounds >> 1;
  const sizes = ladderSizes(ladder.start, ladder.max);
  const programAt = (size: number, batch: number) => withRounds(source, ladder.start, size, rounds, batch);
  const bad = sizes.find((size) => programAt(size, lo) === null || programAt(size, rounds) === null);
  if (bad !== undefined) return `its closing \`echo Bench::run(...)\` does not pass \`start\` and the rounds as one literal each at size ${bad}`;
  return { own: source, prints: false, bench: "", sizes, lo, rounds, siblingAt: () => null, programAt };
}

/** A ladder marked `proposal` that grows waits for the user's decision, and does not fail. */
export function proposed(j: Judged, ladder: Ladder): Judged {
  if (j.verdict !== "grows" || !ladder.proposal) return j;
  return { ...j, verdict: "proposal", notes: [...j.notes, "marked `proposal`: it waits for the user's decision"] };
}

/** Runs `source` at each of `sizes`, its closing literal `literal` rewritten, until the counts agree,
 * and judges the ramp against `bounds`. With `prints`, `source` is a `.scale.nvs` sibling that prints
 * its bench's input at each size, and the bench's copy is what runs. */
async function rampAt(judged: Judged, source: string, literal: number, sizes: number[], bounds: Bounds, measure: Measure, opts: Options, prints = false): Promise<Judged> {
  const bench = judged.bench;
  // A `serve` ladder boots `nvs serve` itself, so the services its `requires:` lines name are brought
  // up here, for every kind, before the first size runs.
  const missing = await servicesFor(source);
  if (missing) throw new PerfError(`${bench} ${missing}`);
  const root = join(opts.scratch, bench.replace(/[\\/]/g, "~"));
  const copy = copyBench(bench, root);
  const target = prints ? copy.replace(/\.scale\.nvs$/, ".nvs") : copy;
  const batches: Batch[] = [];
  const write = async (size: number) => {
    writeCopy(bench, root, measure.rewrites || prints ? withBatch(source, literal, size)! : source);
    if (prints) await printBeside(copy, target, bench, opts);
  };
  for (const size of sizes) {
    progress(`scaling: ${bench} at ${size}`);
    await write(size);
    batches.push({ size, ...(await measure.take(target, bench, opts, size)) });
    if (measure.keys.length && countsAgree(batches, measure.keys)) break;
  }
  judged.sizes = batches.map((b) => b.size);
  if (measure.keys.length && batches.length >= 2) judged.perOp = Object.fromEntries(measure.keys.map((k) => [k, increments(batches, (b) => b.counts[k]!).at(-1)!]));
  const { slopes, over } = judgeCounts(batches, measure.keys, bounds.count);
  if (over.length) {
    // A count never fails on one run either: a program that draws random numbers in its set-up, such as
    // a fresh key whose signature's length varies, moves its totals between two runs of one batch. The
    // same batches are counted again, and a count fails only when both runs put it over its bound.
    const again: Batch[] = [];
    for (const b of batches) {
      await write(b.size);
      again.push({ size: b.size, ...(await measure.take(target, bench, opts, b.size)) });
    }
    const second = judgeCounts(again, measure.keys, bounds.count);
    const kept = measure.keys.filter((k) => over.some((o) => o.startsWith(`${k} `)) && second.over.some((o) => o.startsWith(`${k} `)));
    for (const o of [...over]) {
      const k = o.slice(0, o.indexOf(" "));
      if (kept.includes(k)) continue;
      over.splice(over.indexOf(o), 1);
      judged.notes.push(`${o}, which did not repeat on a second run`);
    }
  }
  const own = measure.judge?.(batches);
  if (own) over.push(own);
  judged.slopes = slopes;
  judged.clock = clockSlope(batches);
  let clockGrows: string | null = null;
  if (judged.clock !== null && judged.clock > bounds.clock) {
    // The clock never fails on one run: the same batches are timed again, and only agreement counts.
    const again: Batch[] = [];
    for (const b of batches) {
      await write(b.size);
      again.push({ ...b, ns: await measure.clock(target, bench, opts, b.size) });
    }
    const second = clockSlope(again);
    if (second !== null && second > bounds.clock) clockGrows = `the clock grows with slope ${fixed(judged.clock, 2)}, and ${fixed(second, 2)} on a second run`;
    else judged.notes.push(`the clock's slope ${fixed(judged.clock, 2)} did not repeat on a second run`);
  }
  if (over.length) return { ...judged, verdict: "grows", notes: [...judged.notes, ...over, ...(clockGrows ? [clockGrows] : [])] };
  // A kind with no counts has only the clock, so the clock decides.
  if (!measure.keys.length && clockGrows) return { ...judged, verdict: "grows", notes: [...judged.notes, clockGrows] };
  if (!measure.keys.length && judged.clock !== null) return { ...judged, verdict: "flat" };
  if (!measure.keys.length && clockFlat(batches)) return { ...judged, verdict: "flat", notes: [...judged.notes, `the clock's slope is unread, and the largest size took at most ${fixed(CLOCK_FLAT * 100, 0)}% longer than the smallest`] };
  // Counts that settled within their bound are not failed by the clock alone, since the second run
  // shares the first one's machine load: callgrind settles it.
  if (measure.keys.length && countsAgree(batches, measure.keys) && !clockGrows) return { ...judged, verdict: "flat" };
  if (clockGrows) judged.notes.push(`${clockGrows}, and the counts do not`);
  if (!opts.callgrind) return { ...judged, verdict: "unclear", notes: [...judged.notes, clockGrows ? "--no-callgrind is set" : "the counts did not agree by the ceiling, and --no-callgrind is set"] };
  const ir: Batch[] = [];
  for (const b of batches) {
    progress(`scaling: ${bench} at ${b.size} under callgrind`);
    await write(b.size);
    ir.push({ ...b, counts: { instructions: await measure.callgrind(target, bench, opts, b.size) } });
  }
  const cg = judgeCounts(ir, ["instructions"], bounds.count);
  judged.slopes.instructions = cg.slopes.instructions ?? null;
  const settled = ir.findIndex((_, i) => i + 1 >= MIN_BATCHES && countsAgree(ir.slice(0, i + 1), ["instructions"]));
  if (settled >= 0) judged.threshold = ir[settled]!.size;
  if (cg.over.length) return { ...judged, verdict: "grows", notes: [...judged.notes, ...cg.over] };
  if (agrees(increments(ir, (b) => b.counts.instructions!))) return { ...judged, verdict: "flat" };
  return { ...judged, verdict: "unclear", notes: [...judged.notes, "neither the counts nor callgrind's instructions agreed by the ceiling"] };
}

/** Every program under `tree`, repo-relative and sorted. The calibration is not one, and neither is a
 * file in the folder a program `<name>.nvs` keeps beside it as `<name>/`. */
function programs(tree: string): string[] {
  const out: string[] = [];
  const walk = (dir: string) => {
    if (!existsSync(abs(dir))) return;
    for (const name of readdirSync(abs(dir)).sort()) {
      const path = `${dir}/${name}`;
      if (statSync(abs(path)).isDirectory()) {
        if (name !== CALIBRATION && !existsSync(abs(`${path}.nvs`))) walk(path);
      } else if (name.endsWith(".nvs")) out.push(path);
    }
  };
  walk(tree);
  return out;
}

/** The areas no ladder under `LADDERS` belongs to. */
export function missingAreas(ladders: string[]): string[] {
  return AREAS.filter((a) => !ladders.some((l) => l.startsWith(`${LADDERS}/${a}/`)));
}

function areas(): number {
  const noLadder = missingAreas(programs(LADDERS));
  if (noLadder.length) {
    console.log(`nv scaling: ${noLadder.length} of ${AREAS.length} areas have no ladder under ${LADDERS}/: ${noLadder.join(", ")}`);
    return 1;
  }
  console.log("every area has a ladder");
  return 0;
}

/** How many times the batch a ramp settled at a bench's N may be before `--sized` fails it. */
export const OVERSIZED = 4;

/** Why a bench of `iterations` operations runs more of them than its ramp needed, or null. The ramp
 * settled at its last batch, or at callgrind's `threshold` when callgrind settled it, and N may be at
 * most `OVERSIZED` times that batch. A ramp that did not settle keeps its N. */
export function oversized(j: Judged, iterations: number): string | null {
  if (j.verdict !== "flat" || !j.sizes.length) return null;
  const settled = j.threshold ?? j.sizes.at(-1)!;
  if (iterations <= OVERSIZED * settled) return null;
  return `\`iterations ${iterations}\` is more than its ramp needs: it settled at ${settled}, so N is at most ${OVERSIZED * settled}, and \`--lower\` writes ${2 * settled}`;
}

/** A reason written beside a bench's `// bench: iterations N` line, after ` -- `, which lets its share
 * of the budget rise. */
const RAISED_RE = /(?:\/\/|#)\s*bench:\s*iterations\s+[0-9_]+(?:\s+callgrind)?\s+--\s+(\S[^\r\n]*)/;

/** The stored budget: the statements each bench runs at its N, their total, and each bench's N when its
 * share was stored. */
interface Budget {
  total: number;
  benches: Record<string, number>;
  iterations: Record<string, number>;
}

/** The benches whose counted work in `now` breaks the budget `was`: each whose share rose because its N
 * did, with no reason beside that N. A bench with no stored N is over when its share rose. A bench `was`
 * does not have is new and brings its own share. `sizes` is each bench's N now, and `reasons` its
 * raised-N reason. */
function overBenches(was: Budget, now: Record<string, number>, sizes: Record<string, number>, reasons: Record<string, string>): string[] {
  return Object.entries(now)
    .filter(([bench, n]) => was.benches[bench] !== undefined && n > was.benches[bench]! && sizes[bench]! > (was.iterations[bench] ?? 0) && !reasons[bench])
    .map(([bench]) => bench);
}

/** Why the counted work of `now` breaks the budget `was`, one line per bench `overBenches` names. */
export function overBudget(was: Budget, now: Record<string, number>, sizes: Record<string, number>, reasons: Record<string, string>): string[] {
  return overBenches(was, now, sizes, reasons).map(
    (bench) =>
      `${bench} runs ${now[bench]} statements at N ${sizes[bench]} and its budget is ${was.benches[bench]} at N ${was.iterations[bench] ?? "unknown"}: lower its N, or write the reason it was raised beside its \`// bench: iterations\` line`,
  );
}

/** The budget `--write` stores: each counted bench's share from `now`, except that a bench over its
 * share keeps the one `was` gave it. So a bench that is over never blocks a new bench's share, and the
 * write never raises it. A bench not counted keeps its stored share while `present` finds its file. Each
 * bench's N is stored with its share, by the same rule. */
export function budgetAfter(
  was: Budget,
  now: Record<string, number>,
  sizes: Record<string, number>,
  reasons: Record<string, string>,
  present: (bench: string) => boolean,
): Budget {
  const over = new Set(overBenches(was, now, sizes, reasons));
  const merged = (old: Record<string, number>, fresh: Record<string, number>) => {
    const counted = Object.entries(fresh).filter(([b]) => b in now && !over.has(b));
    const kept = Object.entries(old).filter(([b]) => over.has(b) || (!(b in now) && present(b)));
    return Object.fromEntries([...kept, ...counted].sort(([a], [b]) => a.localeCompare(b)));
  };
  const benches = merged(was.benches, now);
  return { total: Object.values(benches).reduce((a, b) => a + b, 0), benches, iterations: merged(was.iterations, sizes) };
}

/**
 * `--budget`: counts the statements every bench runs at its own N, one `nvs run --count` each, and
 * compares each with its share of `BUDGET`. A share may rise for a new bench, for a bench whose N
 * carries a reason, and for a bench whose N did not rise. `write` stores what `budgetAfter` gives, and the run still fails
 * while a bench is over. A bench this host does not run, or one that fails under the count, keeps its
 * stored share. With `filters`, only the benches whose path contains one of them are counted, and every
 * other bench keeps its stored share.
 */
async function budgetRun(write: boolean, jobs: number, named: string | null, filters: string[]): Promise<number> {
  let nvs = named;
  if (!nvs) {
    const built = await releaseBinary();
    if (typeof built === "string") {
      console.error(`nv scaling: ${built}`);
      return 1;
    }
    nvs = built.path;
  }
  const was: Budget = existsSync(abs(BUDGET)) ? JSON.parse(readFileSync(abs(BUDGET), "utf8")) : { total: 0, benches: {}, iterations: {} };
  const todo = programs(BENCHES).filter((b) => !b.endsWith(".scale.nvs") && (filters.length === 0 || filters.some((f) => b.includes(f))));
  if (todo.length === 0) {
    console.error("nv scaling: no bench matches");
    return 1;
  }
  const now: Record<string, number> = {};
  const sizes: Record<string, number> = {};
  const reasons: Record<string, string> = {};
  const uncounted: string[] = [];
  let next = 0;
  const worker = async () => {
    while (next < todo.length) {
      const bench = todo[next++]!;
      const source = read(bench);
      const reason = RAISED_RE.exec(source);
      if (reason) reasons[bench] = reason[1]!;
      if (skipReason(source) || !ITER_RE.test(source)) continue;
      const missing = await servicesFor(source);
      if (missing) {
        uncounted.push(`${bench}: ${missing}`);
        continue;
      }
      progress(`scaling: counting${bench} (${next}/${todo.length})`);
      try {
        now[bench] = (await countProgram(nvs!, bench)).statements!;
        sizes[bench] = number(ITER_RE.exec(source)![1]!);
      } catch (e) {
        if (!(e instanceof PerfError)) throw e;
        uncounted.push(`${bench}: ${e.message}`);
      }
    }
  };
  await Promise.all(Array.from({ length: Math.min(jobs, todo.length) }, worker));
  for (const u of uncounted.sort()) console.log(`  uncounted ${u}`);
  const over = overBudget(was, now, sizes, reasons).sort();
  for (const o of over) console.log(`  over     ${o}`);
  const after = budgetAfter(was, now, sizes, reasons, (b) => existsSync(abs(b)));
  console.log(`nv scaling: ${Object.keys(now).length} benches run ${after.total} statements in all; ${BUDGET} holds ${was.total}`);
  if (write) {
    writeFileSync(abs(BUDGET), `${JSON.stringify(after, null, 2)}\n`);
    console.log(`nv scaling: wrote ${BUDGET}`);
  }
  if (over.length) return 1;
  const passed = filters.length ? "the matching benches' counted work is within its budget" : PASSED_BUDGET;
  if (write) {
    console.log(passed);
    return 0;
  }
  if (!existsSync(abs(BUDGET))) {
    console.log(`nv scaling: ${BUDGET} does not exist yet -- run --budget --write`);
    return 1;
  } else if (Object.keys(after.benches).some((b) => !(b in was.benches))) {
    console.log(`nv scaling: a new bench has no share in ${BUDGET} yet -- run --budget --write`);
    return 1;
  }
  console.log(passed);
  return 0;
}

const showSlope = (s: number | null | undefined) => (s === null || s === undefined ? "-" : fixed(s, 2));

function line(j: Judged): string {
  const at = j.sizes.length ? `${j.sizes[0]}..${j.sizes.at(-1)}` : "";
  const counts = !j.sizes.length ? "" : Object.keys(j.slopes).map((k) => `${k} ${showSlope(j.slopes[k])}`).join("  ") + `  clock ${showSlope(j.clock)}`;
  const head = `  ${j.verdict.padEnd(8)} ${j.bench.replace(/^benches\/[^/]+\//, "")}  ${at}  ${counts}`.trimEnd();
  return [head, ...j.notes.map((n) => `            ${n}`)].join("\n");
}

function arg(args: string[], name: string): string | undefined {
  const at = args.indexOf(name);
  if (at < 0) return undefined;
  const value = args[at + 1];
  args.splice(at, 2);
  return value;
}

/** `--growth`: each bench judged by `growthOf`, as `--record-perf` judges it, with a missing declaration
 * a finding and callgrind off. It prints every ramp of a bench with a finding, and fails on any finding
 * but those of a bench whose `// proof: gap` marker records them. */
async function growthRun(args: string[]): Promise<number> {
  const named = arg(args, "--nvs");
  const reps = Number(arg(args, "--reps") ?? 2);
  const all = args.includes("--all");
  const filters = args.filter((a) => a !== "--all" && a !== "--no-callgrind");
  const unknown = filters.find((a) => a.startsWith("-"));
  if (unknown) {
    console.error(`nv scaling: unknown argument ${unknown}`);
    return 2;
  }
  const todo = programs(BENCHES).filter((b) => !/\.(scale|twin)\.nvs$/.test(b) && (filters.length === 0 || filters.some((f) => b.includes(f))));
  if (todo.length === 0) {
    console.log("nv scaling: no bench matches");
    return 0;
  }
  let nvs = named;
  if (!nvs) {
    const built = await releaseBinary();
    if (typeof built === "string") {
      console.error(`nv scaling: ${built}`);
      return 1;
    }
    nvs = built.path;
  }
  const scratch = join(ROOT, ".agent-tmp", `scaling-${process.pid}`);
  const opts: Options = { nvs, reps, wslNvs: DEFAULT_WSL_NVS, callgrind: false, scratch };
  console.log(`nv scaling: the growth of ${todo.length} benches, ${rel(nvs)}`);
  let failed = 0;
  let gaps = 0;
  try {
    for (const bench of todo) {
      const g = await growthOf(bench, opts, true);
      const gap = g.findings.length > 0 && knownGap(read(bench)) !== null;
      if (gap) gaps++;
      else if (g.findings.length) failed++;
      if (!all && g.findings.length === 0) continue;
      console.log(`${gap ? "gap " : g.findings.length ? "FAIL" : "ok  "} ${bench.replace(/^benches\/[^/]+\//, "")}  complexity ${g.complexity ?? "(none)"}`);
      for (const j of g.ramps) console.log(line(j));
      for (const f of g.findings) console.log(`            ${f}`);
    }
  } finally {
    if (existsSync(scratch)) rmSync(scratch, { recursive: true, force: true });
  }
  console.log(`nv scaling: ${todo.length - failed - gaps} benches meet their growth, ${gaps} miss it under a recorded gap, ${failed} do not`);
  return failed ? 1 : 0;
}

export async function run(argv: string[]): Promise<number> {
  const args = [...argv];
  if (args.some((a) => a === "-h" || a === "--help")) {
    console.log(`${summary}

    (no mode)             ramp every ladder under ${LADDERS}/ over its sizes
    --iterations          ramp every bench under ${BENCHES}/ over small batches instead
    --growth              judge every bench under ${BENCHES}/ as its perf proof does: its batches, its
                          \`.scale.nvs\` sibling, and a missing \`// bench: complexity\`; writes no record
    --sized               with --iterations, also fail a bench whose N is more than ${OVERSIZED} times the batch
                          its ramp settled at
    --lower               with --sized, rewrite such a bench's N to twice that batch instead of failing it
    --budget              count the statements every bench runs at its N, and fail a bench whose count
                          rose above its share of ${BUDGET} because its N rose with no reason
    --write               with --budget, store the counts when they are within the budget; with a filter,
                          only the matching benches' shares change
    --check             print one line when nothing grows past its bound, for an acceptance check
    --areas               fail while an area has no ladder
    <filter>...           only the programs whose path contains one of these
    --nvs <path>          the binary to run, instead of the release build
    --reps <n>            plain runs per batch, the fastest is the clock (default 2)
    --jobs <n>            benches ramped at once (default 1); more is faster and makes the clock noisier
    --no-callgrind        report a bench that does not settle as unclear, without callgrind
    --all                 print the flat benches too, not only the ones that grow or are unclear
    --wsl-nvs <path>      the Linux binary callgrind runs in WSL (default ${DEFAULT_WSL_NVS})

The ramp, the agreement test, the ceiling and the bounds are in tools/nv/cmd/scaling.ts.`);
    return 0;
  }
  const flag = (name: string) => {
    const at = args.indexOf(name);
    if (at >= 0) args.splice(at, 1);
    return at >= 0;
  };
  if (flag("--areas")) {
    if (args.length) {
      console.error(`nv scaling: --areas takes no other argument, not ${args[0]}`);
      return 2;
    }
    return areas();
  }
  const growth = flag("--growth");
  if (growth) return growthRun(args);
  if (flag("--budget")) {
    const write = flag("--write");
    const jobs = Math.max(1, Number(arg(args, "--jobs") ?? 4));
    const named = arg(args, "--nvs");
    const unknown = args.find((a) => a.startsWith("-"));
    if (unknown) {
      console.error(`nv scaling: --budget takes only --write, --jobs, --nvs and path filters, not ${unknown}`);
      return 2;
    }
    return budgetRun(write, jobs, named ?? null, args);
  }
  const iterations = flag("--iterations");
  const sized = flag("--sized");
  if (sized && !iterations) {
    console.error("nv scaling: --sized judges benches, so it needs --iterations");
    return 2;
  }
  const lower = flag("--lower");
  if (lower && !sized) {
    console.error("nv scaling: --lower rewrites what --sized finds, so it needs --sized");
    return 2;
  }
  const check = flag("--check");
  const named = arg(args, "--nvs");
  const reps = Number(arg(args, "--reps") ?? 2);
  const jobs = Math.max(1, Number(arg(args, "--jobs") ?? 1));
  const wslNvs = arg(args, "--wsl-nvs") ?? DEFAULT_WSL_NVS;
  const callgrind = !args.includes("--no-callgrind");
  const all = args.includes("--all");
  const filters = args.filter((a) => a !== "--no-callgrind" && a !== "--all");
  const unknown = filters.find((a) => a.startsWith("-"));
  if (unknown) {
    console.error(`nv scaling: unknown argument ${unknown}`);
    return 2;
  }
  const todo = programs(iterations ? BENCHES : LADDERS).filter((b) => filters.length === 0 || filters.some((f) => b.includes(f)));
  if (todo.length === 0) {
    console.log(`nv scaling: no ${iterations ? "bench" : "ladder"} matches`);
    if (check && filters.length === 0) console.log(iterations ? PASSED_ITERATIONS : PASSED_LADDERS);
    return 0;
  }
  let nvs = named;
  if (!nvs) {
    const built = await releaseBinary();
    if (typeof built === "string") {
      console.error(`nv scaling: ${built}`);
      return 1;
    }
    nvs = built.path;
  }
  const scratch = join(ROOT, ".agent-tmp", `scaling-${process.pid}`);
  const opts: Options = { nvs, reps, wslNvs, callgrind, scratch };
  console.log(iterations ? `nv scaling: ${todo.length} benches, batches from ${START} doubling to at most ${CEILING}, ${rel(nvs)}` : `nv scaling: ${todo.length} ladders, ${rel(nvs)}`);
  const results: Judged[] = [];
  const took: [string, number][] = [];
  let next = 0;
  let tooLarge = 0;
  let lowered = 0;
  let gapped = 0;
  const worker = async () => {
    while (next < todo.length) {
      const bench = todo[next++]!;
      const began = performance.now();
      let j: Judged;
      try {
        j = await (iterations ? rampOne : ladderOne)(bench, opts);
      } catch (e) {
        if (!(e instanceof PerfError)) throw e;
        // A bench that fails at a small batch is one to look at; a ladder that fails is broken.
        j = { bench, verdict: iterations ? "unclear" : "invalid", sizes: [], slopes: {}, clock: null, notes: [e.message] };
      }
      const source = sized ? read(bench) : "";
      const n = sized ? ITER_RE.exec(source) : null;
      let over = n ? oversized(j, number(n[1]!)) : null;
      let settled = j.threshold ?? j.sizes.at(-1)!;
      let byCallgrind = j.threshold !== undefined;
      // Where a ramp settles moves from run to run, so an oversized N must be found on a second ramp too,
      // and it is lowered to twice the later of the two batches.
      if (over) {
        let again: Judged | null = null;
        try {
          again = await rampOne(bench, opts);
        } catch (e) {
          if (!(e instanceof PerfError)) throw e;
        }
        if (again === null || oversized(again, number(n![1]!)) === null) {
          j.notes.push(`${over}, and a second ramp did not repeat that`);
          over = null;
        } else if ((again.threshold ?? again.sizes.at(-1)!) > settled) {
          settled = again.threshold ?? again.sizes.at(-1)!;
          byCallgrind = again.threshold !== undefined;
          over = oversized(again, number(n![1]!));
        }
      }
      const rewritten = over && lower ? withIterations(source, number(n![1]!), 2 * settled, byCallgrind) : null;
      if (rewritten !== null) {
        writeFileSync(abs(bench), rewritten);
        j.notes.push(`\`iterations ${n![1]}\` is now ${2 * settled}, twice the batch its ramp settled at`);
        lowered++;
      } else if (over) {
        j.notes.push(over);
        tooLarge++;
      }
      // A bench that grows and whose `// proof: gap` marker names a gap record is a known gap.
      const gap = iterations && j.verdict === "grows" ? knownGap(source || read(bench)) : null;
      if (gap !== null && gapTitle(gap) !== null) {
        j.notes.push("a known gap: its `// proof: gap` marker names the record");
        gapped++;
      }
      results.push(j);
      took.push([bench, (performance.now() - began) / 1000]);
      if (all || over || j.verdict !== "flat") console.log(line(j));
    }
  };
  try {
    await Promise.all(Array.from({ length: Math.min(jobs, todo.length) }, worker));
  } finally {
    if (existsSync(scratch)) rmSync(scratch, { recursive: true, force: true });
  }
  const tally = (v: Verdict) => results.filter((r) => r.verdict === v).length;
  const extra = iterations ? "" : `, ${tally("proposal")} proposal, ${tally("invalid")} invalid`;
  console.log(`nv scaling: ${tally("flat")} flat, ${tally("grows")} grow, ${tally("unclear")} unclear, ${tally("skipped")} skipped${extra}`);
  // The slowest programs, so a run that nears an acceptance check's time limit says where its time went.
  const slowest = took.sort((a, b) => b[1] - a[1]).slice(0, SLOWEST);
  console.log(`nv scaling: slowest ${slowest.map(([b, s]) => `${b.replace(/^benches\/[^/]+\//, "")} ${fixed(s, 0)}s`).join(", ")}`);
  if (lower) console.log(`nv scaling: ${lowered} benches had their iterations lowered to what their ramp needs`);
  if (sized) console.log(`nv scaling: ${tooLarge} benches run more iterations than their ramp needs`);
  if (gapped) console.log(`nv scaling: ${gapped} of the benches that grow carry a \`// proof: gap\` marker`);
  if (tally("grows") - gapped + tally("invalid") + tooLarge > 0) return 1;
  if (check) console.log(iterations ? PASSED_ITERATIONS : PASSED_LADDERS);
  if (sized) console.log(PASSED_SIZED);
  return 0;
}
