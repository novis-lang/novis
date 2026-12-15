// `bun nv work-matrix`: the compile work of every command, counted after a cold start, a warm store and
// a one-file edit, at one or more program sizes.
//
//     bun nv work-matrix                    every command and scenario at 1 and 16 copies
//     bun nv work-matrix --copies <n>[,<m>] at n copies, or at n and m side by side
//     bun nv work-matrix --only <commands>  only those commands, comma-separated: check, run, test, watch, serve, lsp
//     bun nv work-matrix --exe <path>       run the binary at <path> and build nothing
//     bun nv work-matrix --record <file>    also write the table to <file>, as Markdown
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
// **The columns** are `whole` (`hit`, or `miss:<why>`), `parsed`, `read`, `checked`, `lowered`,
// `emitted`, `reused`, `placed` (source files whose code was placed), `stat`, `store_reads`,
// `store_writes` and `records`. A counter the command does not print is `-`, never `0`. With two sizes,
// each cell is `<a> / <b>`. Every cell is a count, the same on every machine
// (`rule:testing/bench-counters`), so a change that lowers one is taken without a timing
// (`rule:programs/less-work-is-taken`). The tool prints the wall time of each size as a note and never
// judges a time.
//
// The binary is the release build of the tree, built first with `relink`'s cargo line as
// `bun nv serve-mem` does. `--exe` runs another binary and builds nothing. `--linux` runs every size in
// one WSL call (`lib/wsl-run.ts`), because each call relinks the Linux `nvs` and gives it a new build
// stamp, which discards its store. What it spends: at 16 copies about 1,360 files on disk, and a few
// minutes, most of them in the editor's first index and the server's cold start.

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
  "count the compile work of every command after a cold start, a warm store and an edit: nv work-matrix [--copies n[,m]] [--only check,run,test,watch,serve,lsp] [--exe path] [--record file] [--linux]";

const WORK = join(ROOT, ".agent-tmp", "work-matrix");

export const COLUMNS = ["whole", "parsed", "read", "checked", "lowered", "emitted", "reused", "placed", "stat", "store_reads", "store_writes", "records"] as const;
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
}

export function parseArgs(args: string[]): Args | string {
  const a: Args = { copies: [1, 16], only: [...COMMANDS], exe: "", record: "" };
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
    } else if (arg === "--only") {
      const names = (value ?? "").split(",");
      const unknown = names.find((n) => !COMMANDS.includes(n as Command));
      if (value === undefined || unknown !== undefined) return `--only needs commands among ${COMMANDS.join(", ")}`;
      a.only = COMMANDS.filter((c) => names.includes(c));
      i++;
    } else if (arg === "--exe" || arg === "--record") {
      if (value === undefined || value.startsWith("--")) return `${arg} needs a file`;
      if (arg === "--exe") a.exe = value;
      else a.record = value;
      i++;
    } else return `unknown argument ${arg}`;
  }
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

/** The records whose counts a `serve` row sums. */
const COUNTED_RECORDS = /"(program loaded|program reloaded|program compile stopped)"/;

/** The counts of one JSON log line, when it is a record a `serve` row sums, and null otherwise. */
export function recordCounts(line: string): Counts | null {
  if (!COUNTED_RECORDS.test(line)) return null;
  const counts: Counts = new Map();
  for (const m of line.matchAll(/"(\w+)":(\d+)/g)) counts.set(m[1]!, m[2]!);
  const whole = /"whole":"(\w+)"/.exec(line)?.[1];
  const why = /"why":"([^"]*)"/.exec(line)?.[1];
  if (whole !== undefined) counts.set("whole", why === undefined ? whole : `${whole}:${why}`);
  return counts;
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
  return `${kept.join("\n")}\n[mode]\ndefault = "development"\n\n[log]\nformat = "json"\n\n[opcache]\nrevalidate_freq = "1h"\n`;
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
  const recordsFrom = (from: number) => linesFrom(from).map(recordCounts).filter((c): c is Counts => c !== null);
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
  const counted = (lines: string[]) => lines.some((l) => recordCounts(l) !== null);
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
    rows.set(scenario, summed(recordsFrom(from)));
  };
  try {
    let from = at();
    if (!(await start())) return `the server did not answer ${READY}; its output is in ${rel(log)}`;
    if (!(await until(from, counted, WAIT_MS))) return "the server's start wrote no `program loaded` record";
    rows.set("cold", summed(recordsFrom(from)));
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
    rows.set("reload", summed(recordsFrom(from)));
    await stop();
    from = at();
    if (!(await start())) return `the restarted server did not answer ${READY}`;
    if (!(await until(from, counted, WAIT_MS))) return "the restart wrote no `program loaded` record";
    rows.set("restart", summed(recordsFrom(from)));
    await watched("restart+body", "body");
    from = at();
    const idle = await endpointLine(s.data, "idle 1 600");
    if (idle === "") return "the server's endpoint did not answer `idle 1 600`";
    const unloaded = await until(from, (lines) => lines.some((l) => l.includes('"program unloaded"')), RECORD_MS);
    from = at();
    await live.server!.probe(READY);
    await until(from, counted, RECORD_MS);
    // A program the idle did not unload compiles nothing at the request, and its row says so.
    rows.set("unload", unloaded ? summed(recordsFrom(from)) : new Map([["whole", "no-unload"]]));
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
  const rows = new Map<string, Map<number, Counts>>();
  for (const command of a.only) for (const scenario of SCENARIOS[command]) rows.set(`${command} ${scenario}`, new Map());
  const notes: string[] = [];
  let code = 0;
  const began = performance.now();
  for (const n of a.copies) {
    const dir = join(WORK, String(n));
    const sizeBegan = performance.now();
    writeTree(dir, n);
    const file = join(dir, EDITED);
    const s: Size = { exe, dir, data: join(dir, ".data"), file, original: readFileSync(file, "utf8") };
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
  if (a.record !== "") {
    const path = resolve(a.record);
    mkdirSync(dirname(path), { recursive: true });
    writeFileSync(path, `Copies: ${a.copies.join(" / ")}, on ${process.platform}.\n\n${table.join("\n")}\n\n${wall}\n`);
  }
  return code;
}
