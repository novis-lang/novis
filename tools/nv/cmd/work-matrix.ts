// `bun nv work-matrix`: the compile work of every command, counted after a cold start, a warm store and
// a one-file edit, at one or more program sizes.
//
//     bun nv work-matrix                    every command and scenario at 1 and 16 copies
//     bun nv work-matrix --copies <n>[,<m>] at n copies, or at n and m side by side
//     bun nv work-matrix --only <commands>  only those commands, comma-separated: check, run, test, watch, serve, lsp
//     bun nv work-matrix --exe <path>       run the binary at <path> and build nothing
//     bun nv work-matrix --record <file>    also write the table to <file>, as Markdown
//     bun nv work-matrix --complete         exit 1 unless every row printed every count, and the counts agree
//     bun nv work-matrix --max-flat <commands>  only those commands, and exit 1 when an edit's row grows with the size
//     bun nv work-matrix --copies 1 --order exit 1 when a command after another does more than after itself
//     bun nv work-matrix --steps            print each compile's step times under the table, as a note
//     bun nv work-matrix --linux            run the same command on a Linux build inside WSL
//
// **The tree.** For each size n it writes `.agent-tmp/work-matrix/<n>/`, the one-program tree of
// `bun nv serve-mem --copies` (`writeCopies`): the registry's files, `src/C<k>/` for each copy, and the
// entry `public/index.nvs`. Beside it, it writes `cli.nvs`, an entry with the same `autoload` options that
// prints one constant of `src/C1/`, and `serve.toml`, the copy's `nvs.toml` without its `[[schedule]]`
// tables and with `[mode] default = "development"`, a JSON log and `[opcache] revalidate_freq = "1h"`. So
// the server compiles only for its watcher, `nvs reload` and its requests, and a scheduled job never
// compiles. Every command of one size runs with `--data <n>/.data`, and each command's first row starts
// on a fresh data folder, so no row depends on the command that ran before it. The tree is deleted when
// the run ends.
//
// **The edits** change `src/C1/Publish.nvs`, one function for every command (`edited`). `body` changes one
// string inside the body of the method `waitOf`, the edit `bun nv lsp-start --kind body` makes.
// `comment` adds one comment line above the class's first method, so every function below it moves by
// one line. Each edit is made on the text the edit before it left, so each changes one thing. The file
// is written back once each command is done.
//
// **The rows**, one per command and scenario:
//
//     check    `nvs check --count public/index.nvs`: cold, warm, body, comment
//     run      `nvs run --count cli.nvs`: cold, warm, body, comment
//     test     `nvs test --count --filter <one test of src/C1/> .`: cold, warm, body, comment
//     watch    `nvs test --watch --count` with the same filter: first (the first pass), body (the pass after one edit)
//     serve    `nvs serve` in `development` mode with `--probe`: cold (the start and the first request),
//              body and comment (the watcher's compile of the edit), reload (an edit, then `nvs reload` at once,
//              with the watcher on), restart (a new process on the same data folder), restart+body,
//              unload (the endpoint's `idle 1 600` line, then one request), unload+body
//     lsp      `nvs lsp`: start (to the end of the first indexing run), body, comment
//
// A row's counts are read from what the command prints. For `check`, `run` and `test` it is the
// `compile:` line of `--count`. For `watch` it is each pass's `compile:` line; its file-system counts run
// from the process's start, so the `body` row takes the first pass's away from them. For `serve` it is the
// `program loaded`, `program reloaded` and `program compile stopped` records the scenario wrote, summed.
// After an edit, the row waits for the watcher's record and then runs `nvs reload`, which returns once
// every compile the edit started is done. An edit the watcher writes no record for within a minute
// prints `whole` as `no-record`, and an idle line that unloads nothing prints `no-unload`; each is a
// finding, and the scenarios go on. For `lsp` the `start` row adds the two parts of the `index work:`
// line, the index's and the server thread's. An edit's row adds both parts of every `message work:` line
// from the edit's `didChange` to the next edit's (`editorWork` in `lsp-start.ts`), as
// `crates/nvs-lsp/tests/walk.rs` adds them.
//
// The server's log is at the `debug` level, so a compile a newer change stopped writes its
// `program compile stopped` record, and the row adds its work. A swap's store writes are made after
// its record, and logged on the `program stored` record that follows it, so a row adds that record's
// `store_writes` and waits for it after a `program reloaded` that emitted code (`storedAll`).
//
// **The columns** are `whole` (`hit`, or `miss:<why>`), `parsed`, `read`, `checked`, `lowered`,
// `emitted`, `reused`, `placed` (source files whose code was placed), `stat`, `store_reads`,
// `store_writes`, `records`, `compared` (kept files whose recorded reads the check hashed again
// to compare them) and `merged` (files whose expression facts the check moved or copied into the
// program's table). A counter the command does not print is `-`, never `0`. With two sizes,
// each cell is `<a> / <b>`. Every cell is a count, the same on every machine
// (`rule:testing/bench-counters`), so a change that lowers one is taken without a timing
// (`rule:programs/less-work-is-taken`). The tool prints the wall time of each size as a note and never
// judges a time.
//
// **The bounds.** Each is judged on counts alone (`rule:testing/perf-two-mechanisms`), and prints
// `holds` or `fails` with every failure under the table.
//
// - `--complete`: every row ran at every size and printed every counter its command has (`PRINTED`);
//   a `cold`, `first` or `start` row parsed at least as many files as it checked, so a thread whose
//   parses were not counted shows; and a `warm` or `restart` row that prints `whole` is `whole=hit`,
//   with `parsed`, `checked`, `lowered` and `emitted` all `0`. `check` and `test` keep no manifest and
//   print no `whole`, so their warm rows parse and lower what they read, and are not judged on it.
//   A server row whose record did
//   not come (`no-record`, `no-unload`) is printed as a finding and not judged, since the race behind
//   it belongs to the server's edit path.
// - `--max-flat <commands>`: runs only those commands, needs two sizes, and judges their `body` and
//   `comment` rows. A new process (`check`, `run`, `test`) keeps `checked`, `lowered`, `emitted` and
//   `store_writes` equal at both sizes, and counts `parsed`, `read`, `stat`, `store_reads`, `records`
//   and `placed` at most once per loaded file and listed directory. `store_reads` counts each
//   stored file a loaded file has instead: its record list and record, and its lowered part and
//   code entry where the command reads them (`STORE_READS_PER_FILE`). A long-lived process (`serve`,
//   `watch`, `lsp`) keeps every column equal but `stat`, which is at most once per loaded file and
//   listed directory: the check a watcher takes because it can drop events. A server's record
//   prints `traced`, the paths its trace names: files read or missed, probes and listed
//   directories. Its compare before the swap `stat`s each once, so a server row's `stat` is at
//   most `traced` and the look before the compile (`ROUND_LOOK`), which is the same at both sizes.
//   Another row that prints no `loaded` is bounded by the files its command's first row checked at
//   that size, which is the program the server loads.
// - `--order`: runs at the first size alone, and in place of the matrix. For each ordered pair of
//   `check`, `run`, `test`, `serve` and `lsp`, on a fresh data folder, it runs B, then A, then B, and
//   compares that last B with B run twice on another fresh folder. The columns compared are
//   `checked`, `lowered`, `emitted` and `store_writes`: the records, the parts and the code. `whole`
//   is printed and never judged, since a manifest is kept for each way of starting a program. The run
//   of B after A alone, on a fresh folder, prints as a note: whether B reused A's records. One run of
//   `serve` is a start to its first request, and one run of `lsp` is a start to its first index.
//
// **The step times.** `--steps` sets `NOVIS_STEP_TIMES` for every command it starts, and prints the
// `steps:` lines each row's compiles printed under the table, as a note: the front end, the check,
// the lowering, the code generation, the placement and the store writes, in milliseconds
// (`crates/nvs-cli/src/steps.rs`). The editor compiles none of these, so `lsp` prints none. No bound
// reads them.
//
// The binary is the release build of the tree, built first with `relink`'s cargo line as
// `bun nv serve-mem` does. `--exe` runs another binary and builds nothing. `--linux` runs every size in
// one WSL call (`lib/wsl-run.ts`), because each call relinks the Linux `nvs` and gives it a new build
// stamp, which discards its store. The full matrix of both platforms, the three target bounds and the
// order runs are recorded by hand in `data/perf/work-matrix.md`, with `--record`. What it spends: at
// 16 copies about 1,360 files on disk, and a few minutes, most of them in the editor's first index and
// the server's cold start.

import { spawnSync } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { ROOT, rel } from "../lib/paths.ts";
import { linked, RELEASE_ARGV, releaseCli } from "../lib/relink.ts";
import { run as runProc } from "../lib/proc.ts";
import { cargoLines } from "../lib/progress.ts";
import { linuxArgs, runOnLinux } from "../lib/wsl-run.ts";
import { endpointLine, freePort, Server, writeCopies } from "./serve-mem.ts";
import { editedText, editorWork, workCounts } from "./lsp-start.ts";

export const summary =
  "count the compile work of every command after a cold start, a warm store and an edit: nv work-matrix [--copies n[,m]] [--only check,run,test,watch,serve,lsp] [--exe path] [--record file] [--complete] [--max-flat commands] [--order] [--steps] [--linux]";

const WORK = join(ROOT, ".agent-tmp", "work-matrix");

export const COLUMNS = ["whole", "parsed", "read", "checked", "lowered", "emitted", "reused", "placed", "stat", "store_reads", "store_writes", "records", "compared", "merged"] as const;
export type Column = (typeof COLUMNS)[number];
/** The counts a command printed, by the name it printed them under. `whole` is `hit` or `miss:<why>`. */
export type Counts = Map<string, string>;

/** The name each column is printed under. The server's `placed` is bytes of code, so files placed is `placed_files`. */
const KEY: Record<Column, string> = {
  whole: "whole",
  parsed: "parsed",
  read: "read",
  checked: "checked",
  lowered: "lowered",
  emitted: "emitted",
  reused: "reused",
  placed: "placed_files",
  stat: "stat",
  store_reads: "store_reads",
  store_writes: "store_writes",
  records: "records",
  compared: "compared",
  merged: "merged",
};

/** The counts of a `compile:` line that run from the process's start (`nvs_diagnostics::work::so_far`). */
const SO_FAR = new Set(["parsed", "resolved", "read", "listed", "settings", "programs", "loaded", "visited", "stat", "store_reads", "store_writes"]);

export const COMMANDS = ["check", "run", "test", "watch", "serve", "lsp"] as const;
export type Command = (typeof COMMANDS)[number];

export const SCENARIOS: Record<Command, readonly string[]> = {
  check: ["cold", "warm", "body", "comment"],
  run: ["cold", "warm", "body", "comment"],
  test: ["cold", "warm", "body", "comment"],
  watch: ["first", "body"],
  serve: ["cold", "body", "comment", "reload", "restart", "restart+body", "unload", "unload+body"],
  lsp: ["start", "body", "comment"],
};

/** The one test `test` and `watch` run. `\C1\` matches copy 1 alone, since `C10` has a `0` after the `1`. */
const TEST_FILTER = "\\C1\\PublishTest::anInvalidTokenIsRefusedBeforeTheBuild";
/** The file every edit changes, relative to the tree. */
const EDITED = join("src", "C1", "Publish.nvs");
/** The path the server's probe requests. */
const READY = "/c1/policy";
/** The longest wait for one record, pass or answer. */
const WAIT_MS = 10 * 60 * 1000;
/** The longest wait for the record of a server's compile after an edit or an idle line, which takes seconds at 16 copies. */
const RECORD_MS = 60 * 1000;

export interface Args {
  copies: number[];
  only: Command[];
  /** The binary to run, "" for the tree's release build. */
  exe: string;
  /** The file the table is also written to, "" for none. */
  record: string;
  /** Judge `--complete`'s bound. */
  complete: boolean;
  /** The commands whose edit rows `--max-flat` judges, and the only ones run; empty without it. */
  maxFlat: Command[];
  /** Run `--order`'s runs in place of the matrix. */
  order: boolean;
  /** Set `NOVIS_STEP_TIMES` and print the step times under the table. */
  steps: boolean;
}

/** A comma-separated list of commands among `among`, or a message naming them. */
function commandList(value: string | undefined, flag: string, among: readonly Command[]): Command[] | string {
  const names = (value ?? "").split(",");
  const unknown = names.find((n) => !among.includes(n as Command));
  if (value === undefined || unknown !== undefined) return `${flag} needs commands among ${among.join(", ")}`;
  return among.filter((c) => names.includes(c));
}

export function parseArgs(args: string[]): Args | string {
  const a: Args = { copies: [1, 16], only: [...COMMANDS], exe: "", record: "", complete: false, maxFlat: [], order: false, steps: false };
  for (let i = 0; i < args.length; i++) {
    const arg = args[i]!;
    const value = args[i + 1];
    if (arg === "--copies") {
      const sizes = (value ?? "").split(",").map(Number);
      if (value === undefined || sizes.length > 2 || sizes.some((n) => !Number.isInteger(n) || n < 1)) {
        return "--copies needs one or two whole numbers above zero, such as 1,16";
      }
      a.copies = sizes;
      i++;
    } else if (arg === "--only" || arg === "--max-flat") {
      const list = commandList(value, arg, COMMANDS);
      if (typeof list === "string") return list;
      if (arg === "--max-flat") a.maxFlat = list;
      a.only = list;
      i++;
    } else if (arg === "--complete" || arg === "--order" || arg === "--steps") {
      a[arg.slice(2) as "complete" | "order" | "steps"] = true;
    } else if (arg === "--exe" || arg === "--record") {
      if (value === undefined || value.startsWith("--")) return `${arg} needs a file`;
      if (arg === "--exe") a.exe = value;
      else a.record = value;
      i++;
    } else return `unknown argument ${arg}`;
  }
  if (a.maxFlat.length > 0 && a.copies.length !== 2) return "--max-flat needs two sizes, such as --copies 1,16";
  if (a.order && (a.complete || a.maxFlat.length > 0)) return "--order runs its own runs, so it takes neither --complete nor --max-flat";
  return a;
}

/** The counts of a `compile:` line. `whole=miss why=<cause>` gives `whole` as `miss:<cause>`. */
export function compileCounts(line: string): Counts {
  const counts: Counts = new Map();
  for (const pair of line.replace(/^compile:\s*/, "").split(/\s+/)) {
    const eq = pair.indexOf("=");
    if (eq <= 0) continue;
    const [key, value] = [pair.slice(0, eq), pair.slice(eq + 1)];
    if (key === "why") counts.set("whole", `${counts.get("whole") ?? "miss"}:${value}`);
    else counts.set(key, value);
  }
  return counts;
}

/** The records that end a compile: a `serve` row waits for one. */
const COMPILE_RECORDS = /"msg":\s*"(program loaded|program reloaded|program compile stopped)"/;
/** The record of the store writes a compile made after its swap: a `serve` row sums its `store_writes` alone. */
const STORED_RECORD = /"msg":\s*"program stored"/;

/** Whether one JSON log line is a record that ends a compile. */
export function compileRecord(line: string): boolean {
  return COMPILE_RECORDS.test(line);
}

/** The counts of one JSON log line, when it is a record a `serve` row sums, and null otherwise. */
export function recordCounts(line: string): Counts | null {
  if (STORED_RECORD.test(line)) {
    const writes = /"store_writes":(\d+)/.exec(line)?.[1];
    return writes === undefined ? null : new Map([["store_writes", writes]]);
  }
  if (!COMPILE_RECORDS.test(line)) return null;
  const counts: Counts = new Map();
  for (const m of line.matchAll(/"(\w+)":(\d+)/g)) counts.set(m[1]!, m[2]!);
  const whole = /"whole":"(\w+)"/.exec(line)?.[1];
  // `program compile stopped` has a `why` and no `whole`: its why is not a miss.
  const why = whole === undefined ? undefined : /"why":"([^"]*)"/.exec(line)?.[1];
  if (whole !== undefined) counts.set("whole", why === undefined ? whole : `${whole}:${why}`);
  return counts;
}

/**
 * Whether a scenario's log lines are complete: the last `program reloaded` that emitted code is
 * followed by its `program stored`. The writes after a swap are logged after the swap's record, so
 * a row read between the two would miss them.
 */
export function storedAll(lines: string[]): boolean {
  let owed = false;
  for (const line of lines) {
    if (STORED_RECORD.test(line)) owed = false;
    else if (/"msg":\s*"program reloaded"/.test(line)) owed = Number(/"emitted":(\d+)/.exec(line)?.[1] ?? 0) > 0;
  }
  return !owed;
}

/** The sum of several lines' or records' counts: each count over the ones that have it, and the first `whole`. */
export function summed(all: Counts[]): Counts {
  const sum: Counts = new Map();
  for (const counts of all) {
    for (const [key, value] of counts) {
      if (key === "whole") {
        if (!sum.has(key)) sum.set(key, value);
      } else sum.set(key, String(Number(sum.get(key) ?? 0) + Number(value)));
    }
  }
  return sum;
}

/** The counts of a `message work:` line, its `index` and `thread` parts added. */
export function messageCounts(line: string): Counts {
  const sum = new Map<string, number>();
  for (const [key, value] of workCounts(line).counts) {
    const name = key.slice(key.indexOf(".") + 1);
    sum.set(name, (sum.get(name) ?? 0) + value);
  }
  return new Map([...sum].map(([k, v]) => [k, String(v)]));
}

/** The counts of an `index work:` line, its index part and its `server work` part added. The time is left out. */
export function indexCounts(line: string): Counts {
  const parts = line.replace(/^index work:\s*/, "").split("; ").filter((p) => !p.startsWith("took "));
  return summed(parts.map((p) => compileCounts(p.replace(/^server work:\s*/, ""))));
}

/** `after` with `before`'s counts that run from the process's start taken away: one `--watch` pass's own. */
export function since(after: Counts, before: Counts): Counts {
  const own: Counts = new Map(after);
  for (const key of SO_FAR) {
    if (after.has(key) && before.has(key)) own.set(key, String(Number(after.get(key)) - Number(before.get(key))));
  }
  return own;
}

/** One row's cells, in column order: `-` for a count the command did not print. */
export function cellsOf(counts: Counts): string[] {
  return COLUMNS.map((c) => counts.get(KEY[c]) ?? "-");
}

/** The last `compile:` line of a command's output that has counts. `compile: no manifest written:` has none. */
export function compileLine(output: string): string | null {
  const lines = output.split(/\r?\n/).filter((l) => l.startsWith("compile: ") && !l.startsWith("compile: no manifest"));
  return lines.at(-1) ?? null;
}

/** The table: one row per command and scenario, each cell the sizes' counts side by side. */
export function tableLines(rows: Map<string, Map<number, Counts>>, sizes: number[]): string[] {
  const head = ["command", "scenario", ...COLUMNS];
  const body: string[][] = [];
  for (const [name, bySize] of rows) {
    const [command, scenario] = name.split(" ");
    const per = sizes.map((n) => cellsOf(bySize.get(n) ?? new Map([["whole", "error"]])));
    body.push([command!, scenario!, ...COLUMNS.map((_, i) => per.map((cells) => cells[i]).join(" / "))]);
  }
  const width = head.map((h, i) => Math.max(h.length, ...body.map((r) => r[i]!.length)));
  const line = (cells: string[]) => `| ${cells.map((c, i) => c.padEnd(width[i]!)).join(" | ")} |`;
  return [line(head), `|${width.map((w) => "-".repeat(w + 2)).join("|")}|`, ...body.map(line)];
}

/** The rows of a run: each command and scenario's counts by size. */
export type Rows = Map<string, Map<number, Counts>>;

/** The `whole` of a server row whose record or unload did not come: a finding, printed, never a failure. */
const FINDINGS = new Set(["no-record", "no-unload"]);
/** The scenarios that start from a fresh data folder. */
const FIRST = new Set(["cold", "first", "start"]);
/** The scenarios that start a new process on a warm store. */
const WARM = new Set(["warm", "restart"]);
/** The counts a warm start does none of. */
const NO_WORK = ["parsed", "checked", "lowered", "emitted"] as const;

/**
 * The columns each command prints in every row, `whole` aside: a counter the binary has and a row
 * does not print fails `--complete`.
 */
export const PRINTED: Record<Command, readonly Column[]> = {
  check: ["parsed", "read", "checked", "lowered", "stat", "store_reads", "store_writes", "records"],
  run: ["parsed", "read", "checked", "lowered", "emitted", "reused", "placed", "stat", "store_reads", "store_writes", "records"],
  test: ["parsed", "read", "checked", "lowered", "emitted", "reused", "placed", "stat", "store_reads", "store_writes", "records"],
  watch: ["parsed", "read", "checked", "lowered", "emitted", "reused", "placed", "stat", "store_reads", "store_writes", "records"],
  serve: ["parsed", "checked", "lowered", "emitted", "reused", "placed", "stat", "store_reads", "store_writes", "compared", "merged"],
  lsp: ["parsed", "read", "checked", "stat", "store_reads", "store_writes"],
};

/** A count of `counts` as a number, or null where it is not printed. */
function num(counts: Counts, column: Column | "loaded" | "listed" | "traced"): number | null {
  const key = column === "loaded" || column === "listed" || column === "traced" ? column : KEY[column];
  return counts.has(key) ? Number(counts.get(key)) : null;
}

/** The command of a row's name. */
const commandOf = (row: string) => row.split(" ")[0] as Command;

/**
 * `--complete`'s bound: every row ran at every size and printed every counter its command has, a
 * cold start parsed at least every file it checked, and a warm start took its manifest and did no
 * work. A server row whose record did not come is a finding and is not judged.
 */
export function completeFailures(rows: Rows, sizes: number[]): { failures: string[]; findings: string[] } {
  const failures: string[] = [];
  const findings: string[] = [];
  for (const [row, bySize] of rows) {
    const scenario = row.split(" ")[1]!;
    for (const n of sizes) {
      const at = `${row} at ${n}`;
      const counts = bySize.get(n);
      if (counts === undefined) {
        failures.push(`${at}: the row did not run`);
        continue;
      }
      const whole = counts.get("whole");
      if (whole !== undefined && FINDINGS.has(whole)) {
        findings.push(`${at}: ${whole}`);
        continue;
      }
      const missing = PRINTED[commandOf(row)].filter((c) => !counts.has(KEY[c]));
      if (missing.length > 0) failures.push(`${at}: no ${missing.join(", ")}`);
      const [parsed, checked] = [num(counts, "parsed"), num(counts, "checked")];
      if (FIRST.has(scenario) && parsed !== null && checked !== null && parsed < checked) {
        failures.push(`${at}: parsed ${parsed} files and checked ${checked}, so some parses were not counted`);
      }
      // `check` and `test` keep no manifest, so they print no `whole`, and their warm row
      // parses and lowers what it reads. A row that prints `whole` took its manifest or not.
      if (WARM.has(scenario) && whole !== undefined) {
        if (whole !== "hit") failures.push(`${at}: whole is ${whole}, not hit`);
        for (const c of NO_WORK) {
          const v = num(counts, c);
          if (v !== null && v !== 0) failures.push(`${at}: ${c} is ${v}, not 0`);
        }
      }
    }
  }
  return { failures, findings };
}

/** The commands that start a new process for each row. The others are one long-lived process. */
const NEW_PROCESS = new Set<Command>(["check", "run", "test"]);
/** The columns a new process keeps equal at both sizes after an edit: the records, the parts and the code. */
const NEW_EQUAL: readonly Column[] = ["checked", "lowered", "emitted", "store_writes"];
/** The columns a new process may count once per loaded file and listed directory. */
const NEW_PER_FILE: readonly Column[] = ["parsed", "read", "stat", "store_reads", "records", "placed"];
/**
 * The store entries a new process reads per loaded file. A file's check record is two: the key's
 * list of records, one per read set, and the record (`nvs_lsp::records::put`). Every command that
 * lowers reads the file's lowered part as well, `check` too for its copy warnings, and `run` and
 * `test` read the file's code entry. The four keys differ (the text, the reads, every row of the
 * program, each function's code), so no two can be one entry.
 */
const STORE_READS_PER_FILE: Partial<Record<Command, number>> = { check: 3, run: 4, test: 4 };
/** The store entries a new process reads once per program: the manifest, the hint and the program part. */
const STORE_READS_ONCE = 3;

/** The most a new process's `command` may count of `column`, for `most` loaded files and listed directories. */
function perFileMost(command: Command, column: Column, most: number): number {
  if (column !== "store_reads") return most;
  return most * (STORE_READS_PER_FILE[command] ?? 1) + STORE_READS_ONCE;
}

/**
 * The most `stat` calls a server's round makes before its compile: the entry file's stamp and the
 * paths the watcher's event named. The compare after the compile `stat`s every path the trace
 * names once (`traced`), so a round counts at most `traced` and these.
 */
const ROUND_LOOK = 4;

/**
 * The files and directories a row may count once each: `loaded` and `listed` where the row prints
 * them, and otherwise the files its command's first row checked at that size, which is the
 * program a server loads.
 */
function allowance(counts: Counts, first: Counts | undefined): number | null {
  const loaded = num(counts, "loaded");
  if (loaded !== null) return loaded + (num(counts, "listed") ?? 0);
  return first === undefined ? null : num(first, "checked");
}

/**
 * A server row's `stat` past the compare, which `stat`s each path its trace names once: the
 * round's look before the compile. Null where the row prints no `traced`.
 */
function looked(counts: Counts): number | null {
  const [stat, traced] = [num(counts, "stat"), num(counts, "traced")];
  return stat === null || traced === null || traced === 0 ? null : stat - traced;
}

/**
 * `--max-flat`'s bound on `commands`' `body` and `comment` rows at the two sizes. A new process keeps
 * `NEW_EQUAL` equal, and counts each of `NEW_PER_FILE` at most once per loaded file and listed
 * directory. A long-lived process keeps every column equal but `stat`. A server's `stat` is at most
 * the paths its trace names and `ROUND_LOOK`, the same at both sizes, and another long-lived row's is
 * at most once per loaded file and listed directory.
 */
export function flatFailures(rows: Rows, sizes: number[], commands: readonly Command[]): string[] {
  const failures: string[] = [];
  for (const command of commands) {
    const first = rows.get(`${command} ${SCENARIOS[command][0]}`);
    for (const scenario of SCENARIOS[command].filter((x) => x === "body" || x === "comment")) {
      const row = `${command} ${scenario}`;
      const per = sizes.map((n) => rows.get(row)?.get(n));
      const lost = per.findIndex((c) => c === undefined || FINDINGS.has(c.get("whole") ?? ""));
      if (lost >= 0) {
        failures.push(`${row} at ${sizes[lost]}: ${per[lost]?.get("whole") ?? "the row did not run"}`);
        continue;
      }
      const [a, b] = per as [Counts, Counts];
      const equal = NEW_PROCESS.has(command) ? NEW_EQUAL : COLUMNS.filter((c) => c !== "stat");
      for (const c of equal) {
        const [x, y] = [a.get(KEY[c]) ?? "-", b.get(KEY[c]) ?? "-"];
        if (x !== y) failures.push(`${row}: ${c} is ${x} at ${sizes[0]} and ${y} at ${sizes[1]}`);
      }
      // A server prints the paths its trace names. Its compare `stat`s each once, and the look
      // before the compile is the same few calls at both sizes.
      const looks = (per as Counts[]).map((counts) => looked(counts));
      if (looks.every((v) => v !== null)) {
        const [x, y] = looks as [number, number];
        if (x !== y) failures.push(`${row}: the look before the compile is ${x} stat at ${sizes[0]} and ${y} at ${sizes[1]}`);
        looks.forEach((v, i) => {
          if (v! > ROUND_LOOK) {
            failures.push(`${row} at ${sizes[i]}: stat is ${v} above the paths the trace names, more than the look's ${ROUND_LOOK}`);
          }
        });
        continue;
      }
      const perFile = NEW_PROCESS.has(command) ? NEW_PER_FILE : (["stat"] as const);
      sizes.forEach((n, i) => {
        const counts = per[i]!;
        const most = allowance(counts, first?.get(n));
        for (const c of perFile) {
          const v = num(counts, c);
          if (v === null) continue;
          if (most === null) failures.push(`${row} at ${n}: ${c} has no file count to be bounded by`);
          else if (v > perFileMost(command, c, most)) {
            const what = c === "store_reads" ? "the stored files of each loaded file" : "one per loaded file and listed directory";
            failures.push(`${row} at ${n}: ${c} is ${v}, above ${what} (${perFileMost(command, c, most)})`);
          }
        }
      });
    }
  }
  return failures;
}

/** The commands `--order` crosses. */
export const ORDERED: readonly Command[] = ["check", "run", "test", "serve", "lsp"];
/** The columns `--order` compares: the records, the parts and the code. */
const ORDER_COLUMNS: readonly Column[] = ["checked", "lowered", "emitted", "store_writes"];

/** One ordered pair's runs: `then` after `then` and `first` (`last`), after itself (`twice`), and after `first` alone (`alone`). */
export interface OrderRun {
  first: Command;
  then: Command;
  last: Counts;
  twice: Counts;
  alone: Counts;
}

/** `--order`'s bound: each command's counts after any other command equal its counts after itself. */
export function orderFailures(runs: OrderRun[]): string[] {
  const failures: string[] = [];
  for (const r of runs) {
    for (const c of ORDER_COLUMNS) {
      const [x, y] = [r.last.get(KEY[c]) ?? "-", r.twice.get(KEY[c]) ?? "-"];
      if (x !== y) failures.push(`${r.then} after ${r.first}: ${c} is ${x}, and ${y} after itself`);
    }
  }
  return failures;
}

/** `--order`'s table: for each pair, `whole` and the compared columns of `last`, `twice` and, as a note, `alone`. */
export function orderLines(runs: OrderRun[]): string[] {
  const cells = (counts: Counts) => [counts.get("whole") ?? "-", ...ORDER_COLUMNS.map((c) => counts.get(KEY[c]) ?? "-")].join(" ");
  const head = ["command", "after", `after it and itself (whole ${ORDER_COLUMNS.join(" ")})`, "after itself", "after it alone, a note"];
  const body = runs.map((r) => [r.then, r.first, cells(r.last), cells(r.twice), cells(r.alone)]);
  const width = head.map((h, i) => Math.max(h.length, ...body.map((row) => row[i]!.length)));
  const line = (row: string[]) => `| ${row.map((c, i) => c.padEnd(width[i]!)).join(" | ")} |`;
  return [line(head), `|${width.map((w) => "-".repeat(w + 2)).join("|")}|`, ...body.map(line)];
}

/** `text` after one edit: `body` changes a string in `waitOf`'s body, `comment` adds a line above the first method. Edit `n` differs from every other. */
export function edited(text: string, edit: "body" | "comment", n: number): string {
  if (edit === "body") return editedText(text, "body", n);
  const at = text.search(/^[ \t]*(?:(?:public|private|protected|static|final|abstract)\s+)*function\s/m);
  if (at < 0) throw new Error(`${EDITED} has no method for the comment edit`);
  return `${text.slice(0, at)}    // work-matrix edit ${n}\n${text.slice(at)}`;
}

/** The server's configuration: the copy's `nvs.toml` without its scheduled jobs, in development mode with a JSON log and no timed check. */
export function serveConfig(toml: string): string {
  const kept: string[] = [];
  let skipping = false;
  for (const line of toml.split("\n")) {
    if (line.startsWith("[")) skipping = line.startsWith("[[schedule]]");
    if (!skipping) kept.push(line);
  }
  return `${kept.join("\n")}\n[mode]\ndefault = "development"\n\n[log]\nformat = "json"\nlevel = "debug"\n\n[opcache]\nrevalidate_freq = "1h"\n`;
}

/** Writes the tree of `copies` copies into `dir`, with `cli.nvs` and `serve.toml`. */
function writeTree(dir: string, copies: number): void {
  rmSync(dir, { recursive: true, force: true });
  mkdirSync(dir, { recursive: true });
  writeCopies(dir, copies);
  writeFileSync(join(dir, "cli.nvs"), "<?nvs\nautoload('src', {prefix: 'App', code: true, routes: true});\n\necho App\\C1\\Publish::PENDING_DAYS, \"\\n\";\n");
  writeFileSync(join(dir, "serve.toml"), serveConfig(readFileSync(join(dir, "nvs.toml"), "utf8")));
}

/** What one size's commands share: the binary, the tree, its data folder and the edited file's first text. */
interface Size {
  exe: string;
  dir: string;
  data: string;
  file: string;
  original: string;
  /** Keeps the `steps:` lines of `text` as a note of the row `row` at this size, under `--steps`. */
  steps: (row: string, text: string) => void;
}

/** The argument list of `check`, `run` or `test`. */
function argvOf(command: "check" | "run" | "test", data: string): string[] {
  if (command === "check") return ["check", "--data", data, "--count", "public/index.nvs"];
  if (command === "run") return ["run", "--data", data, "--count", "cli.nvs"];
  return ["test", "--data", data, "--count", "--filter", TEST_FILTER, "."];
}

/** The rows of `check`, `run` or `test`: one run per scenario, each read from its `compile:` line. */
async function oneShot(command: "check" | "run" | "test", s: Size): Promise<Map<string, Counts> | string> {
  rmSync(s.data, { recursive: true, force: true });
  const rows = new Map<string, Counts>();
  const body = edited(s.original, "body", 1);
  const texts: Record<string, string | null> = { cold: null, warm: null, body, comment: edited(body, "comment", 1) };
  for (const scenario of SCENARIOS[command]) {
    const text = texts[scenario];
    if (text) writeFileSync(s.file, text);
    const r = await runProc([s.exe, ...argvOf(command, s.data)], { cwd: s.dir, timeoutMs: WAIT_MS });
    s.steps(`${command} ${scenario}`, r.stderr);
    const line = compileLine(`${r.stderr}\n${r.stdout}`);
    if (line === null) return `\`nvs ${command}\` ${scenario} printed no compile line (exit ${r.code}):\n${(r.stderr + r.stdout).slice(-2000)}`;
    rows.set(scenario, compileCounts(line));
  }
  return rows;
}

/** The rows of `watch`: its first pass, and the pass after one body edit. */
async function watchRows(s: Size): Promise<Map<string, Counts> | string> {
  rmSync(s.data, { recursive: true, force: true });
  const argv = [s.exe, "test", "--data", s.data, "--watch", "--count", "--filter", TEST_FILTER, "."];
  const child = Bun.spawn(argv, { cwd: s.dir, stdout: "pipe", stderr: "pipe" });
  let out = "";
  const pump = async (stream: ReadableStream<Uint8Array>) => {
    const decoder = new TextDecoder();
    for await (const chunk of stream) out += decoder.decode(chunk, { stream: true });
  };
  void pump(child.stdout);
  void pump(child.stderr);
  // A pass ends with this line, and the watch is armed before it.
  const waiting = () => out.split("Waiting for a file to change").length - 1;
  const passes = async (n: number) => {
    const end = performance.now() + WAIT_MS;
    while (waiting() < n && child.exitCode === null && performance.now() < end) await Bun.sleep(100);
    return waiting() >= n;
  };
  try {
    if (!(await passes(1))) return `\`nvs test --watch\` ended no first pass:\n${out.slice(-2000)}`;
    writeFileSync(s.file, edited(s.original, "body", 1));
    if (!(await passes(2))) return `\`nvs test --watch\` ended no pass after the edit:\n${out.slice(-2000)}`;
  } finally {
    child.kill();
    await child.exited;
  }
  const [firstPass, bodyPass] = out.split("Waiting for a file to change");
  s.steps("watch first", firstPass ?? "");
  s.steps("watch body", bodyPass ?? "");
  const lines = out.split(/\r?\n/).filter((l) => l.startsWith("compile: ") && !l.startsWith("compile: no manifest"));
  if (lines.length < 2) return `\`nvs test --watch\` printed ${lines.length} compile lines in two passes`;
  const first = compileCounts(lines[0]!);
  return new Map([
    ["first", first],
    ["body", since(compileCounts(lines[1]!), first)],
  ]);
}

/** The rows of `serve`, each the sum of the counted records its scenario wrote. */
async function serveRows(s: Size): Promise<Map<string, Counts> | string> {
  rmSync(s.data, { recursive: true, force: true });
  const log = join(s.dir, "server.log");
  rmSync(log, { force: true });
  const at = () => (existsSync(log) ? statSync(log).size : 0);
  /** The complete lines the server wrote from byte `from`. */
  const linesFrom = (from: number) => {
    if (!existsSync(log)) return [];
    const text = readFileSync(log).subarray(from).toString("utf8");
    return text.slice(0, text.lastIndexOf("\n") + 1).split("\n");
  };
  const reloadArgv = ["reload", "--data", s.data, "--config", "serve.toml"];
  // A holder, so the closures below read the server the last start made.
  const live: { server: Server | null } = { server: null };
  /** Waits until a line from `from` matches `seen`, or the server exits, or `ms` passed. */
  const until = async (from: number, seen: (lines: string[]) => boolean, ms: number) => {
    const end = performance.now() + ms;
    while (performance.now() < end && live.server!.child.exitCode === null) {
      if (seen(linesFrom(from))) return true;
      await Bun.sleep(100);
    }
    return seen(linesFrom(from));
  };
  const counted = (lines: string[]) => lines.some(compileRecord);
  /** The row of the records from `from`, once the last swap's `program stored` is in, or after `RECORD_MS` without it. */
  const rowFrom = async (scenario: string, from: number) => {
    await until(from, storedAll, RECORD_MS);
    const lines = linesFrom(from);
    s.steps(`serve ${scenario}`, lines.join("\n"));
    return summed(lines.map(recordCounts).filter((c): c is Counts => c !== null));
  };
  const start = async () => {
    live.server = new Server(s.exe, s.dir, { entry: "public/index.nvs" }, await freePort(), "serve.toml");
    return await live.server.up(READY);
  };
  const stop = async () => {
    if (live.server === null) return;
    const child = live.server.child;
    child.kill();
    if (child.exitCode === null) await new Promise((r) => child.once("exit", r));
  };
  /** Every compile an edit started is done once `nvs reload` returns, since it checks now and waits. */
  const reload = () => spawnSync(s.exe, reloadArgv, { cwd: s.dir, encoding: "utf8", timeout: WAIT_MS });
  const rows = new Map<string, Counts>();
  let edit = 0;
  let text = s.original;
  /**
   * One edit the watcher compiles: written, its first record awaited, then `nvs reload`. An edit the
   * watcher writes no record for in `RECORD_MS` is a finding, so its row is `whole=no-record` and the
   * scenarios go on.
   */
  const watched = async (scenario: string, kind: "body" | "comment") => {
    const from = at();
    edit += 1;
    text = edited(text, kind, edit);
    writeFileSync(s.file, text);
    if (!(await until(from, counted, RECORD_MS))) {
      rows.set(scenario, new Map([["whole", "no-record"]]));
      return;
    }
    reload();
    rows.set(scenario, await rowFrom(scenario, from));
  };
  try {
    let from = at();
    if (!(await start())) return `the server did not answer ${READY}; its output is in ${rel(log)}`;
    if (!(await until(from, counted, WAIT_MS))) return "the server's start wrote no `program loaded` record";
    rows.set("cold", await rowFrom("cold", from));
    await watched("body", "body");
    await watched("comment", "comment");
    from = at();
    edit += 1;
    text = edited(text, "body", edit);
    writeFileSync(s.file, text);
    const r = reload();
    if (r.status !== 0) return `\`nvs reload\` exited ${r.status ?? r.signal}:\n${r.stdout}${r.stderr}`;
    // The record can reach the log after `nvs reload` has returned.
    if (!(await until(from, counted, WAIT_MS))) return "the edit and `nvs reload` wrote no record";
    rows.set("reload", await rowFrom("reload", from));
    await stop();
    from = at();
    if (!(await start())) return `the restarted server did not answer ${READY}`;
    if (!(await until(from, counted, WAIT_MS))) return "the restart wrote no `program loaded` record";
    rows.set("restart", await rowFrom("restart", from));
    await watched("restart+body", "body");
    from = at();
    const idle = await endpointLine(s.data, "idle 1 600");
    if (idle === "") return "the server's endpoint did not answer `idle 1 600`";
    const unloaded = await until(from, (lines) => lines.some((l) => l.includes('"program unloaded"')), RECORD_MS);
    from = at();
    await live.server!.probe(READY);
    await until(from, counted, RECORD_MS);
    // A program the idle did not unload compiles nothing at the request, and its row says so.
    rows.set("unload", unloaded ? await rowFrom("unload", from) : new Map([["whole", "no-unload"]]));
    await watched("unload+body", "body");
  } finally {
    await stop();
  }
  return rows;
}

/** The rows of `lsp`: the first index, and one body edit and one comment edit of the open file. */
async function lspRows(s: Size): Promise<Map<string, Counts> | string> {
  rmSync(s.data, { recursive: true, force: true });
  const body = edited(s.original, "body", 1);
  const work = await editorWork(s.exe, s.dir, s.data, s.file, [body, edited(body, "comment", 1)]);
  if (typeof work === "string") return work;
  if (work.edits.length < 2) return `the language server logged ${work.edits.length} edits' work, not 2`;
  return new Map([
    ["start", indexCounts(work.start)],
    ["body", summed(work.edits[0]!.map(messageCounts))],
    ["comment", summed(work.edits[1]!.map(messageCounts))],
  ]);
}

/** One server start on `s`'s data folder to its first request: the records it wrote, summed. */
async function serveOnce(s: Size): Promise<Counts | string> {
  const log = join(s.dir, "server.log");
  rmSync(log, { force: true });
  const lines = () => {
    if (!existsSync(log)) return [];
    const text = readFileSync(log, "utf8");
    return text.slice(0, text.lastIndexOf("\n") + 1).split("\n");
  };
  const server = new Server(s.exe, s.dir, { entry: "public/index.nvs" }, await freePort(), "serve.toml");
  try {
    if (!(await server.up(READY))) return `the server did not answer ${READY}; its output is in ${rel(log)}`;
    const end = performance.now() + WAIT_MS;
    const done = () => lines().some(compileRecord) && storedAll(lines());
    while (!done() && server.child.exitCode === null && performance.now() < end) await Bun.sleep(100);
    if (!lines().some(compileRecord)) return "the server's start wrote no `program loaded` record";
    return summed(lines().map(recordCounts).filter((c): c is Counts => c !== null));
  } finally {
    server.child.kill();
    if (server.child.exitCode === null) await new Promise((r) => server.child.once("exit", r));
  }
}

/** One run of `command` on `s`'s data folder, as `--order` runs it: a one-shot command, a server's start, or the editor's first index. */
async function once(command: Command, s: Size): Promise<Counts | string> {
  if (command === "check" || command === "run" || command === "test") {
    const r = await runProc([s.exe, ...argvOf(command, s.data)], { cwd: s.dir, timeoutMs: WAIT_MS });
    const line = compileLine(`${r.stderr}\n${r.stdout}`);
    return line === null ? `\`nvs ${command}\` printed no compile line (exit ${r.code})` : compileCounts(line);
  }
  if (command === "serve") return await serveOnce(s);
  const work = await editorWork(s.exe, s.dir, s.data, s.file, []);
  return typeof work === "string" ? work : indexCounts(work.start);
}

/** `--order`'s runs at one size: each command after itself, then each ordered pair, each on a fresh data folder. */
async function orderRuns(s: Size): Promise<OrderRun[] | string> {
  const fresh = async (commands: Command[]) => {
    rmSync(s.data, { recursive: true, force: true });
    let last: Counts | string = new Map();
    for (const c of commands) {
      last = await once(c, s);
      if (typeof last === "string") return `${commands.join(", then ")}: ${c}: ${last}`;
    }
    return last;
  };
  const twice = new Map<Command, Counts>();
  for (const c of ORDERED) {
    const got = await fresh([c, c]);
    if (typeof got === "string") return got;
    twice.set(c, got);
  }
  const runs: OrderRun[] = [];
  for (const then of ORDERED) {
    for (const first of ORDERED.filter((c) => c !== then)) {
      console.log(`work-matrix: ${then} after ${first}`);
      const last = await fresh([then, first, then]);
      if (typeof last === "string") return last;
      const alone = await fresh([first, then]);
      if (typeof alone === "string") return alone;
      runs.push({ first, then, last, twice: twice.get(then)!, alone });
    }
  }
  return runs;
}

async function rowsOf(command: Command, s: Size): Promise<Map<string, Counts> | string> {
  try {
    if (command === "check" || command === "run" || command === "test") return await oneShot(command, s);
    if (command === "watch") return await watchRows(s);
    if (command === "serve") return await serveRows(s);
    return await lspRows(s);
  } finally {
    writeFileSync(s.file, s.original);
  }
}

export async function run(args: string[]): Promise<number> {
  if (args.some((x) => x === "-h" || x === "--help")) {
    console.log(summary);
    return 0;
  }
  const onLinux = linuxArgs(args);
  const a = parseArgs(onLinux ?? args);
  if (typeof a === "string") {
    console.error(`nv work-matrix: ${a}`);
    return 2;
  }
  if (onLinux !== null) return await runOnLinux("work-matrix", onLinux);
  const exe = a.exe === "" ? releaseCli() : resolve(a.exe);
  if (a.exe === "" && process.platform !== "linux") {
    const r = await linked(exe, () => runProc(RELEASE_ARGV, { timeoutMs: 60 * 60 * 1000, onLine: cargoLines("nv work-matrix") }), (r) => r.stderr);
    if (r.code !== 0) {
      const tail = r.stderr.trimEnd().split("\n").slice(-15).join("\n");
      console.error(`nv work-matrix: \`${RELEASE_ARGV.join(" ")}\` failed (exit ${r.code}):\n${tail}`);
      return 1;
    }
  }
  if (!existsSync(exe)) {
    console.error(`nv work-matrix: ${rel(exe)} does not exist${a.exe === "" ? "; run `bun nv relink --build` first" : ""}`);
    return 1;
  }
  if (a.steps) process.env.NOVIS_STEP_TIMES = "1";
  const sizeOf = (n: number): Size => {
    const dir = join(WORK, String(n));
    writeTree(dir, n);
    const file = join(dir, EDITED);
    const steps = (row: string, text: string) => {
      for (const line of text.split(/\r?\n/)) if (line.startsWith("steps: ")) stepNotes.push(`${row} at ${n}: ${line.slice(7)}`);
    };
    return { exe, dir, data: join(dir, ".data"), file, original: readFileSync(file, "utf8"), steps };
  };
  const stepNotes: string[] = [];
  if (a.order) return await orderRun(sizeOf, a);
  const rows: Rows = new Map();
  for (const command of a.only) for (const scenario of SCENARIOS[command]) rows.set(`${command} ${scenario}`, new Map());
  const notes: string[] = [];
  let code = 0;
  const began = performance.now();
  for (const n of a.copies) {
    const sizeBegan = performance.now();
    const s = sizeOf(n);
    const dir = s.dir;
    try {
      for (const command of a.only) {
        console.log(`work-matrix: ${command} at ${n} ${n === 1 ? "copy" : "copies"}`);
        const got = await rowsOf(command, s);
        if (typeof got === "string") {
          console.error(`nv work-matrix: ${command} at ${n} copies: ${got}`);
          code = 1;
          continue;
        }
        for (const [scenario, counts] of got) rows.get(`${command} ${scenario}`)!.set(n, counts);
      }
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
    notes.push(`${n} ${n === 1 ? "copy" : "copies"}: ${((performance.now() - sizeBegan) / 1000).toFixed(0)} s`);
  }
  rmSync(WORK, { recursive: true, force: true });
  const table = tableLines(rows, a.copies);
  const wall = `Wall time, a note: ${notes.join(", ")}, ${((performance.now() - began) / 1000).toFixed(0)} s in all.`;
  console.log(`\nCopies: ${a.copies.join(" / ")}, on ${process.platform}.\n`);
  for (const line of table) console.log(line);
  console.log(`\n${wall}`);
  if (a.steps) {
    console.log("\nStep times in milliseconds, a note:");
    for (const line of stepNotes) console.log(`  ${line}`);
  }
  const verdicts: string[] = [];
  const judged = (name: string, failures: string[]) => {
    verdicts.push(failures.length === 0 ? `${name}: holds` : `${name}: fails`, ...failures.map((f) => `  ${f}`));
    if (failures.length > 0) code = 1;
  };
  if (a.complete) {
    const { failures, findings } = completeFailures(rows, a.copies);
    judged("--complete", failures);
    verdicts.push(...findings.map((f) => `  a finding, not judged: ${f}`));
  }
  if (a.maxFlat.length > 0) judged(`--max-flat ${a.maxFlat.join(",")}`, flatFailures(rows, a.copies, a.maxFlat));
  if (verdicts.length > 0) console.log(`\n${verdicts.join("\n")}`);
  record(a, `Copies: ${a.copies.join(" / ")}, on ${process.platform}.\n\n${table.join("\n")}\n\n${wall}\n`);
  return code;
}

/** Writes `text` to `--record`'s file, when there is one. */
function record(a: Args, text: string): void {
  if (a.record === "") return;
  const path = resolve(a.record);
  mkdirSync(dirname(path), { recursive: true });
  writeFileSync(path, text);
}

/** `--order`: its runs at the first size, its table, and its bound. */
async function orderRun(sizeOf: (n: number) => Size, a: Args): Promise<number> {
  const n = a.copies[0]!;
  const s = sizeOf(n);
  let runs: OrderRun[] | string;
  try {
    runs = await orderRuns(s);
  } finally {
    rmSync(WORK, { recursive: true, force: true });
  }
  if (typeof runs === "string") {
    console.error(`nv work-matrix: --order at ${n} copies: ${runs}`);
    return 1;
  }
  const table = orderLines(runs);
  const failures = orderFailures(runs);
  console.log(`\nOrder, at ${n} ${n === 1 ? "copy" : "copies"}, on ${process.platform}.\n`);
  for (const line of table) console.log(line);
  console.log(`\n--order: ${failures.length === 0 ? "holds" : "fails"}`);
  for (const f of failures) console.log(`  ${f}`);
  record(a, `Order, at ${n} ${n === 1 ? "copy" : "copies"}, on ${process.platform}.\n\n${table.join("\n")}\n`);
  return failures.length === 0 ? 0 : 1;
}
