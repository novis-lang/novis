// `bun nv lsp-start`: how long the language server takes to start on a tree, what work its index did, and
// how much memory it holds.
//
//     bun nv lsp-start <root>                  start `target/release/nvs lsp` on <root> and report
//     bun nv lsp-start <root> --open <file>    also open <file> and time its first `documentSymbol` answer
//     bun nv lsp-start <root> --cold           delete the index file first, so the index is built whole
//     bun nv lsp-start --copies <n>            write a tree of <n> copies of `apps/registry/src` and measure it
//     bun nv lsp-start --copies <n> --edits <m>  then make <m> edits to one library file and measure again
//     ... --edits <m> --kind <kind>             make each edit of <kind>: member, private, public or comment
//     bun nv lsp-start --copies <n> --closes <c>  then open and close <c> library files, each unchanged
//     ... --burst                              send the edits, then the closes, without waiting for each run
//     bun nv lsp-start --copies <n> --walk <w>  then walk <w> files as an editor does, and print each
//                                              method's latency percentiles and work counts
//     ... --walk <w> --bursts <b> --rest       walk <w> files <b> times, and sample the server at rest
//                                              after each burst
//     ... --rest --bursts <b> --warn-trend <MB>  print a warning when the median late rest is that far
//                                              above the median early one
//     ... --rest --bursts <b> --max-trend <MB> exit 1 when it is
//     ... --rest --bursts <b> --max-live-trend <bytes>  exit 1 when the median late live heap is that
//                                              far above the median from burst 2
//     ... --rest --blocks <sizes>              dump every live block at each rest and print what each
//                                              rest added
//     ... --open <file> --tokens <t>           then ask `semanticTokens/full` of <file> <t> times, and print
//                                              the answer's bytes and its median time
//     ... --analysis                           run `nvs lsp --analysis`, the analysis process with no front
//     ... --exe <path>                         run the server at <path>, such as a build of an earlier commit
//     ... --linux                              run the same command on a Linux build inside WSL
//                                              (`lib/wsl-run.ts`); paths are the tree's copy's there
//
// It speaks the protocol over stdio as an editor does: `initialize` with `window.workDoneProgress`,
// `initialized`, then `didOpen` and `textDocument/documentSymbol` for `--open`. It answers the server's
// `window/workDoneProgress/create`, `client/registerCapability` and `workspace/configuration`. It prints
// three times, each from the start of the process: to the `initialize` answer, to the first
// `documentSymbol` answer, and to the indexing progress's `end`. Then it prints the line the server logs
// at that `end`: the index's `Work` since the start (files parsed and checked, and the seven file-system
// and index counts of `nvs_diagnostics::work`) and the file-system work of the server's whole thread, the tree's
// survey included. The counts are the figures to compare, since they are the same on every machine; the
// times are a note (`rule:testing/bench-counters`).
//
// After the indexing `end` it prints the server's memory now and at its peak: on Windows `Get-Process`'s
// `PrivateMemorySize64` and `PeakPagedMemorySize64`, on Linux `/proc/<pid>/status`'s `VmRSS` and `VmHWM`.
// Another system prints no figure. Beside it, it prints the CPU time the server's threads spent since the
// start: `Get-Process`'s `TotalProcessorTime` on Windows, `/proc/<pid>/stat`'s `utime` and `stime` on Linux.
// Each figure is printed twice: for `nvs lsp`'s front, the process this starts, and for the analysis
// process the front runs. The analysis process's id is the one the front's last replacement line names
// (`It is generation <n>. Its process id is <pid>.`), and before any replacement the front's one child.
// The private bytes of a sample are the analysis process's. When the front logged its own live heap at
// rest after a replacement, the front's figure has it too.
//
// `--copies <n>` writes `.agent-tmp/lsp-start/tree/`, the one-program tree `bun nv serve-mem --copies`
// serves (`writeCopies` in `serve-mem.ts`): the registry's files, `src/C<k>/` for k from 1 to n, each a
// copy of `apps/registry/src` in the namespace `App\C<k>`, and one entry `public/index.nvs` that autoloads
// `App` from `../src`, so the one program reads every file. Without a
// root, it measures that tree. `--edits <m>` needs that tree. It opens `src/C1/Publish.nvs`, and for each
// edit changes it once more and waits for two `documentSymbol` answers. An edit that queues entries begins
// an indexing run before the second answer, and then it also waits for the `index work:` line that run
// ends with. An edit that queues nothing begins no run. Then it prints the last work line, the files the
// edits' runs checked, and the two memory figures again. The open document's own check is not in it. `--kind` says what each edit changes, `member` by default:
//
//     member    adds one public method to the class, which no other file names
//     private   changes the value of the private constant `HEX`, which no other file can see
//     public    changes the value of the public constant `PENDING_DAYS`, which `App.nvs` reads
//     comment   adds one comment line between two members
//     body      changes one string inside the body of the method `waitOf`, which no other file can see
//
// `body` is the edit `bun nv work-matrix` makes. Each other kind is one row of the reach table in `rule:ide/the-index-is-incremental-and-persistent`, and the
// `checked` count of its work line is the figure that rule records.
//
// `--closes <c>` needs that tree too. After the edits, if any, it opens and closes the first <c> files of
// `src/C<k>/` in path order, `Publish.nvs` left out, each with the text it has on disk, and waits for the
// same two answers and any run after each close. A close of an unchanged file needs nothing, so the
// figure to read is `checked by the closes' runs`, which should be 0. `--burst` sends every edit, and then
// every open and close, with no wait between them, and waits once after each of the two. A change during
// a run joins it, so a burst's `checked` should be no higher than the spaced run's.
//
// The server runs with a data folder of its own, `.agent-tmp/lsp-start/data/`, so a measurement never
// reads or writes the data folder an editor uses, and its index file lasts from one run to the next:
// a run without `--cold` is a warm start. `--data <dir>` runs it on another data folder. `--cold`
// deletes the data folder's `cache/lsp-index/`. The
// binary is the release build an editor runs, so `bun nv relink --build` first when the tree changed.
// `--exe` runs another binary, so one tree measures a build of an earlier commit and the current one.
//
// `--tokens <t>` measures what the front adds to the largest answer the server sends. After the indexing
// `end` and the `documentSymbol` answer of `--open`, it asks `textDocument/semanticTokens/full` of that
// file <t> times, one after the other. It prints the answer's bytes and the median, fastest and slowest
// time to it. The first answer is left out, since it may compute what the next ones reuse. Run it once
// as it is, and once with `--analysis`, which starts `nvs lsp --analysis --generation 1` with no front.
// The difference between the two medians is one more pipe hop each way and the front's scan of each
// message. With `--analysis` the memory and CPU lines name the one process.
//
// With `--edits`, it prints a memory sample before the first edit, every fifty edits or every `--every <n>`,
// at edit `--warm` and at the last edit: the server's private bytes, the change since the sample before, the change since the
// start, and the size of the data folder on disk, so a long run shows disk growth beside memory. Private
// bytes are `PrivateMemorySize64` on Windows and `RssAnon` on Linux, as `bun nv serve-mem` reads them.
// Then it prints the growth per edit after edit `--warm` (0 by default), the rise from the start to the
// last edit, and the rise from edit `--warm` to the last. With `--max-growth <MB>` it exits 1 when the
// growth is above the bound, and with `--max-rise <MB>` when the rise from edit `--warm` is. A rise is
// bounded after `--warm` because a session fills to the project's size first, and that fill is not growth.
// `--burst` sends every edit in one round, so it takes neither.
//
// `--walk <w>` needs that tree too, and takes no `--edits` and no `--closes`. It starts the server with
// `initializationOptions.count.work`, so the server logs each message's work (`nvs_lsp::counting`). Walk
// k opens the k-th of the first 200 library files under `src/`, in path order, and starts again at the
// first after the 200th. On each file it asks `documentSymbol`, `semanticTokens/full`, `codeLens` and
// `inlayHint`. Then it asks `hover`, `documentHighlight`, `codeAction` and `definition` at 20 names spread
// over the file. Then it types 30 characters into the first method body, one `didChange` each, with a
// `completion` after each. It changes the text back to the file's and closes it. Each request waits for
// the answer before the next is sent. Then it prints one line per method: how many were asked, the
// median, 95th and 99th percentile of the time to the answer, how many answered an error, and the counts
// per message: files checked by the index and the thread together, and the thread's files loaded, index
// entries visited, files read and paths resolved. The counts are the figures to compare
// (`rule:testing/bench-counters`). A message's counts include the work the server did after it until it
// took the next message, so the analysis a keystroke waits for is the next request's. The memory is
// sampled before the first walk, every fifty walks or `--every`, at walk `--warm` and at the last, and `--warm`,
// `--max-growth` and `--max-rise` take walks where `--edits` takes edits.
//
// A walk's sample waits for the answer to one `workspace/symbol`, sent after the close. The server reads its
// messages in order, so the answer comes once it has handled the close and the edit the close flushes.
// Without the wait, a sample could fall inside that edit's analysis, which holds about 175 MB on
// `--copies 16` while it runs, and a walk read as that much higher than the walks around it. The request
// searches the name index and loads no file, and its time is not in the report. A due sample then also
// waits for the line the server logs once it was quiet for half a second and gave its freed memory back
// (`RESTED` in `nvs_lsp::counting`), so the sample reads the server at rest.
//
// That line also gives the bytes the server's heap holds live, and what mimalloc holds from the system for
// it. A sample taken with no message sent since the line prints both, as `live MB` and `heap MB`. Where the
// samples at `--warm` and at the last step both have the live figure, `--max-growth` bounds its growth, and
// the private bytes' otherwise. `--max-rise` always bounds the private bytes. The live heap is what the
// server keeps. The private bytes also count the pages the allocator keeps after a free, which rose about
// 0.07 MB a walk on Linux while the live heap stayed flat.
//
// `--bursts <b>` runs `--walk <w>` walks <b> times in a row, so the walks number <w> times <b>, and
// `--warm`, `--every` and the bounds count every walk. With `--rest`, after each burst it waits for the
// rest line, then sends `nvs/idle` with 600 seconds, which moves the server's idle clock past its short
// idle and its long idle (`LONG_IDLE` in `nvs_lsp::server`). It prints the private bytes and the live heap
// once the server logs that the long idle dropped its analysis state (`LONG_IDLE` in
// `nvs_lsp::counting`), and each one's change since the rest after the first burst. `rule:programs/memory-comes-back-to-its-baseline` says
// what a process frees at each idle. `--max-live-trend <bytes>` exits 1 when the median live heap of the
// last three rests is more than <bytes> above the median of bursts 2 to 4 (`liveTrend`). The live heap is
// exact, so this is the bound that holds the rule, and a leak's checks give it 0. A burst runs hundreds
// of requests, so a kilobyte kept per request shows as megabytes after ten bursts. The private bytes are
// not exact: their rests move by a few MB with where the allocator's pages fall, at one live heap.
// `--warn-trend <MB>` prints a warning when their median of the last three rests is more than <MB> above
// the median of three early ones, bursts 4-6 on ten (`restTrend`), and `--max-trend <MB>` exits 1. So a check gives the
// private bytes two bounds, the hard one about ten times the soft one (`rule:testing/perf-two-mechanisms`).
//
// `--blocks <sizes>` finds the blocks behind a step of the resting live heap. It needs `--rest` and
// builds the binary with `nvs-cli`'s `blocks` feature, which keeps a table of every live block
// (`crates/nvs-runtime/src/blocks.rs`). The server writes a dump at each long idle (`dump_blocks` in
// `nvs_lsp::server`), and each rest prints, per block size, the blocks it has that the rest before did
// not and the ones it lost (`lib/blocks.ts`). A block of a size in <sizes> also keeps its backtrace, and
// `0` traces none. The dumps are under `.agent-tmp/lsp-start/blocks/`. The feature build replaces
// `target/release/nvs`, so `bun nv relink --build` puts the default build back.

import { existsSync, mkdirSync, readdirSync, readFileSync, rmSync } from "node:fs";
import { join, resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { writeCopies } from "./serve-mem.ts";
import { folderBytes, liveTrend, privateBytes, restTrend } from "../lib/memory.ts";
import { ROOT, rel } from "../lib/paths.ts";
import { blockLines } from "../lib/blocks.ts";
import { linked, RELEASE_ARGV, releaseCli } from "../lib/relink.ts";
import { run as runProc } from "../lib/proc.ts";
import { cargoLines } from "../lib/progress.ts";
import { linuxArgs, runOnLinux } from "../lib/wsl-run.ts";

export const summary =
  "time the language server's start on a tree and print its index's work counts and memory: nv lsp-start [<root>] [--open <file>] [--cold] [--copies <n>] [--edits <m>] [--kind member|private|public|comment|body] [--data <dir>] [--closes <c>] [--burst] [--walk <w>] [--bursts <b>] [--rest] [--warm <n>] [--every <n>] [--max-growth <MB>] [--max-rise <MB>] [--warn-trend <MB>] [--max-trend <MB>] [--max-live-trend <bytes>] [--blocks <sizes>] [--tokens <t>] [--analysis] [--exe <path>] [--linux]";

/** What one edit of `--edits` changes in `src/C1/Publish.nvs`. */
const KINDS = ["member", "private", "public", "comment", "body"] as const;
export type Kind = (typeof KINDS)[number];

const DATA = join(ROOT, ".agent-tmp", "lsp-start", "data");
const TREE = join(ROOT, ".agent-tmp", "lsp-start", "tree");
/** Where the server writes its block dumps under `--blocks`. */
const BLOCKS = join(ROOT, ".agent-tmp", "lsp-start", "blocks");
/** Longer than a cold index of this repository takes on a slow runner. */
const TIMEOUT_MS = 20 * 60 * 1000;
/** Added to the cap per walk, edit or close. A walk takes about 6 s on `--copies 16`, and the WSL run's cap is 2 h. */
const STEP_MS = 10 * 1000;

interface Args {
  root: string;
  /** The server's data folder, `DATA` without `--data`. */
  data: string;
  open: string | null;
  cold: boolean;
  copies: number | null;
  edits: number;
  kind: Kind;
  closes: number;
  burst: boolean;
  walk: number;
  /** How many times the `walk` walks run, each run a burst. */
  bursts: number;
  /** Whether the server is sampled at rest after each burst. */
  rest: boolean;
  warm: number;
  every: number;
  maxGrowth: number;
  maxRise: number;
  /** The private bytes' trend over the rests (`restTrend`) that prints a warning, in MB. */
  warnTrend: number;
  /** The private bytes' trend over the rests (`restTrend`) that fails the run, in MB. */
  maxTrend: number;
  /** The live heap's trend over the rests (`liveTrend`) that fails the run, in bytes. */
  maxLiveTrend: number;
  exe: string | null;
  /** How many `semanticTokens/full` requests `--tokens` sends, and 0 without it. */
  tokens: number;
  /** Whether the analysis process runs with no front. */
  analysis: boolean;
  /** With `--blocks`, the sizes whose blocks keep a backtrace, comma-separated; "" without it. */
  blocks: string;
}

function count(flag: string, value: string | undefined): number | string {
  const n = Number(value);
  if (value === undefined || !Number.isInteger(n) || n < 1) return `${flag} needs a whole number above zero`;
  return n;
}

function parse(args: string[]): Args | string {
  let root: string | null = null;
  let data = DATA;
  let open: string | null = null;
  let cold = false;
  let copies: number | null = null;
  let edits = 0;
  let kind: Kind | null = null;
  let closes = 0;
  let burst = false;
  let walk = 0;
  let bursts = 1;
  let rest = false;
  let warm = 0;
  let every = 50;
  let maxGrowth = NaN;
  let maxRise = NaN;
  let warnTrend = NaN;
  let maxTrend = NaN;
  let maxLiveTrend = NaN;
  let exe: string | null = null;
  let tokens = 0;
  let analysis = false;
  let blocks = "";
  for (let i = 0; i < args.length; i++) {
    const arg = args[i]!;
    if (arg === "--cold") cold = true;
    else if (arg === "--burst") burst = true;
    else if (arg === "--rest") rest = true;
    else if (arg === "--analysis") analysis = true;
    else if (arg === "--kind") {
      const next = args[++i];
      if (!KINDS.includes(next as Kind)) return `--kind needs one of ${KINDS.join(", ")}`;
      kind = next as Kind;
    } else if (arg === "--exe") {
      const next = args[++i];
      if (next === undefined) return "--exe needs a file";
      exe = resolve(next);
    } else if (arg === "--blocks") {
      const next = args[++i];
      if (next === undefined || !/^\d+(,\d+)*$/.test(next)) return "--blocks needs sizes in bytes, such as 96,544 or 0";
      blocks = next;
    } else if (arg === "--data") {
      const next = args[++i];
      if (next === undefined) return "--data needs a folder";
      data = resolve(next);
    } else if (arg === "--open") {
      const next = args[++i];
      if (next === undefined) return "--open needs a file";
      open = resolve(next);
    } else if (arg === "--max-growth" || arg === "--max-rise" || arg === "--warn-trend" || arg === "--max-trend") {
      const next = Number(args[++i]);
      if (!Number.isFinite(next) || next < 0) return `${arg} needs a number of megabytes`;
      if (arg === "--max-growth") maxGrowth = next;
      else if (arg === "--max-rise") maxRise = next;
      else if (arg === "--warn-trend") warnTrend = next;
      else maxTrend = next;
    } else if (arg === "--max-live-trend") {
      const next = Number(args[++i]);
      if (!Number.isFinite(next) || next < 0) return `${arg} needs a number of bytes`;
      maxLiveTrend = next;
    } else if (arg === "--warm") {
      const n = count(arg, args[++i]);
      if (typeof n === "string") return n;
      warm = n;
    } else if (arg === "--every") {
      const n = count(arg, args[++i]);
      if (typeof n === "string") return n;
      every = n;
    } else if (arg === "--tokens") {
      const n = count(arg, args[++i]);
      if (typeof n === "string") return n;
      tokens = n;
    } else if (arg === "--copies" || arg === "--edits" || arg === "--closes" || arg === "--walk" || arg === "--bursts") {
      const n = count(arg, args[++i]);
      if (typeof n === "string") return n;
      if (arg === "--copies") copies = n;
      else if (arg === "--edits") edits = n;
      else if (arg === "--walk") walk = n;
      else if (arg === "--bursts") bursts = n;
      else closes = n;
    } else if (arg.startsWith("-")) return `unknown argument ${arg}`;
    else if (root === null) root = resolve(arg);
    else return `a second root ${arg}`;
  }
  if (root === null && copies === null) return "a root directory or --copies is needed";
  if (edits > 0 && (copies === null || root !== null)) return "--edits needs the tree --copies writes, and no root";
  if (closes > 0 && (copies === null || root !== null)) return "--closes needs the tree --copies writes, and no root";
  if (kind !== null && edits === 0) return "--kind needs --edits";
  if (burst && edits === 0 && closes === 0) return "--burst needs --edits or --closes";
  if (walk > 0 && (copies === null || root !== null)) return "--walk needs the tree --copies writes, and no root";
  if (walk > 0 && (edits > 0 || closes > 0)) return "--walk takes no --edits and no --closes";
  const bounded = warm > 0 || !Number.isNaN(maxGrowth) || !Number.isNaN(maxRise);
  if (bounded && walk === 0 && (edits === 0 || burst)) {
    return "--warm, --max-growth and --max-rise need --walk, or --edits without --burst";
  }
  if ((bursts > 1 || rest) && walk === 0) return "--bursts and --rest need --walk";
  if (blocks !== "" && !rest) return "--blocks needs --rest";
  if (tokens > 0 && open === null) return "--tokens needs --open";
  if (tokens > 0 && (walk > 0 || edits > 0 || closes > 0)) return "--tokens takes no --walk, --edits or --closes";
  if (blocks !== "" && exe !== null) return "--blocks builds its own binary, so it takes no --exe";
  const trendBounded = !Number.isNaN(warnTrend) || !Number.isNaN(maxTrend) || !Number.isNaN(maxLiveTrend);
  if (trendBounded && (!rest || bursts < 2)) return "--warn-trend, --max-trend and --max-live-trend need --rest and --bursts 2 or more";
  const steps = walk > 0 ? walk * bursts : edits;
  if (warm >= steps && warm > 0) return `--warm must be below ${walk > 0 ? "every walk" : "--edits"}`;
  return {
    root: root ?? TREE,
    data,
    open,
    cold,
    copies,
    edits,
    kind: kind ?? "member",
    closes,
    burst,
    walk,
    bursts,
    rest,
    warm,
    every,
    maxGrowth,
    maxRise,
    warnTrend,
    maxTrend,
    maxLiveTrend,
    exe,
    tokens,
    analysis,
    blocks,
  };
}

/** Writes the one-program tree of `copies` copies under `TREE`, the tree `bun nv serve-mem --copies` serves. */
function writeTree(copies: number): void {
  rmSync(TREE, { recursive: true, force: true });
  mkdirSync(TREE, { recursive: true });
  writeCopies(TREE, copies);
}

const mb = (bytes: number) => `${(bytes / 1024 / 1024).toFixed(1)} MB`;

/** The process's memory now and at its peak, as one line, or why there is no figure. */
function memory(pid: number): string {
  if (process.platform === "win32") {
    const script = `$p = Get-Process -Id ${pid}; "$($p.PrivateMemorySize64) $($p.PeakPagedMemorySize64)"`;
    const out = Bun.spawnSync(["powershell", "-NoProfile", "-Command", script]).stdout.toString().trim();
    const [now, peak] = out.split(/\s+/).map(Number);
    if (!Number.isFinite(now) || !Number.isFinite(peak)) return `no figure: Get-Process printed ${JSON.stringify(out)}`;
    return `private ${mb(now!)}, peak paged ${mb(peak!)}`;
  }
  if (process.platform === "linux") {
    const status = readFileSync(`/proc/${pid}/status`, "utf8");
    const kb = (key: string) => Number(new RegExp(`^${key}:\\s+(\\d+) kB`, "m").exec(status)?.[1]) * 1024;
    return `resident ${mb(kb("VmRSS"))}, peak resident ${mb(kb("VmHWM"))}`;
  }
  return `no figure on ${process.platform}`;
}

/**
 * The process id of the first child of `parent`: the analysis process `nvs lsp`'s front started, until a
 * replacement's log line names another. `NaN` where the system has none or this system is not covered.
 */
function childOf(parent: number): number {
  if (process.platform === "win32") {
    const script = `(Get-CimInstance Win32_Process -Filter "ParentProcessId=${parent}" | Select-Object -First 1).ProcessId`;
    const out = Bun.spawnSync(["powershell", "-NoProfile", "-Command", script]).stdout.toString().trim();
    return out === "" ? NaN : Number(out);
  }
  if (process.platform === "linux") {
    for (const entry of readdirSync("/proc")) {
      if (!/^\d+$/.test(entry)) continue;
      try {
        const stat = readFileSync(`/proc/${entry}/stat`, "utf8");
        // The parent's id is the second field after the command's closing parenthesis.
        if (Number(stat.slice(stat.lastIndexOf(")") + 2).split(" ")[1]) === parent) return Number(entry);
      } catch {
        // The process ended while it was read.
      }
    }
  }
  return NaN;
}

/** The CPU time every thread of the process spent so far, as one line, or why there is no figure. */
function cpu(pid: number): string {
  if (process.platform === "win32") {
    // Whole milliseconds, so the figure has no decimal separator for the system's locale to choose.
    const script = `[int64](Get-Process -Id ${pid}).TotalProcessorTime.TotalMilliseconds`;
    const out = Bun.spawnSync(["powershell", "-NoProfile", "-Command", script]).stdout.toString().trim();
    const ms = Number(out);
    if (!Number.isFinite(ms) || out === "") return `no figure: Get-Process printed ${JSON.stringify(out)}`;
    return `${(ms / 1000).toFixed(2)} s`;
  }
  if (process.platform === "linux") {
    // The fields after the command's closing parenthesis; `utime` and `stime` are the 14th and 15th, in
    // clock ticks of 1/100 s on every Linux this runs on.
    const stat = readFileSync(`/proc/${pid}/stat`, "utf8");
    const fields = stat.slice(stat.lastIndexOf(")") + 2).split(" ");
    return `${((Number(fields[11]) + Number(fields[12])) / 100).toFixed(2)} s`;
  }
  return `no figure on ${process.platform}`;
}

export async function run(args: string[]): Promise<number> {
  if (args.some((a) => a === "-h" || a === "--help")) {
    console.log(summary);
    return 0;
  }
  const onLinux = linuxArgs(args);
  const parsed = parse(onLinux ?? args);
  if (typeof parsed === "string") {
    console.error(`nv lsp-start: ${parsed}`);
    return 2;
  }
  // The tree and the index file stay in the copy, so a warm start follows a `--cold` run there too.
  if (onLinux !== null) return await runOnLinux("lsp-start", onLinux, ["/.agent-tmp/lsp-start/"]);
  const exe = parsed.exe ?? releaseCli();
  if (parsed.blocks !== "") {
    // The live-block table is in no default build.
    const build = [...RELEASE_ARGV, "--features", "blocks"];
    const r = await linked(exe, () => runProc(build, { timeoutMs: 60 * 60 * 1000, onLine: cargoLines("nv lsp-start") }), (r) => r.stderr);
    if (r.code !== 0) {
      const tail = r.stderr.trimEnd().split("\n").slice(-15).join("\n");
      console.error(`nv lsp-start: \`${build.join(" ")}\` failed (exit ${r.code}):\n${tail}`);
      return 1;
    }
    // The server reads both when it starts, and its first dump starts the backtraces.
    rmSync(BLOCKS, { recursive: true, force: true });
    mkdirSync(BLOCKS, { recursive: true });
    process.env.NVS_BLOCKS_DIR = BLOCKS;
    process.env.NVS_BLOCKS_TRACE = parsed.blocks;
  }
  if (!existsSync(exe)) {
    const fix = parsed.exe === null ? "; run `bun nv relink --build` first" : "";
    console.error(`nv lsp-start: ${rel(exe)} does not exist${fix}`);
    return 1;
  }
  if (parsed.copies !== null && parsed.root === TREE) writeTree(parsed.copies);
  if (!existsSync(parsed.root)) {
    console.error(`nv lsp-start: ${parsed.root} does not exist`);
    return 2;
  }
  if (parsed.open !== null && !existsSync(parsed.open)) {
    console.error(`nv lsp-start: ${parsed.open} does not exist`);
    return 2;
  }
  if (parsed.cold) rmSync(join(parsed.data, "cache", "lsp-index"), { recursive: true, force: true });
  return await measure(exe, parsed);
}

type Json = Record<string, unknown>;

const HEX = "private const string HEX = '0123456789abcdef';";
const PENDING = "public const int PENDING_DAYS = 7;";
/** A string inside the body of the private method `waitOf`, which the `body` kind changes, as first written or after an earlier body edit. */
const BODY = /' It is pending (?:\(edit \d+\) )?until '/;

/** Replaces `line` in `text`, and throws when `text` has no such line, so a moved anchor stops the run. */
function replaced(text: string, line: string, by: string): string {
  if (!text.includes(line)) throw new Error(`src/C1/Publish.nvs has no line \`${line}\` for --kind to edit`);
  return text.replace(line, by);
}

/** `text` after `n` edits of `kind`. Each `n` gives a different text, so every edit changes the file. */
export function editedText(text: string, kind: Kind, n: number): string {
  if (kind === "private") return replaced(text, HEX, HEX.replace("cdef'", `cdef${"f".repeat(n)}'`));
  if (kind === "public") return replaced(text, PENDING, PENDING.replace("= 7", `= ${7 + n}`));
  if (kind === "body") {
    if (!BODY.test(text)) throw new Error("src/C1/Publish.nvs has no string `' It is pending until '` for --kind body to edit");
    return text.replace(BODY, `' It is pending (edit ${n}) until '`);
  }
  // A member or a comment goes before the last `}`, which closes the class.
  const end = text.lastIndexOf("}");
  let added = "";
  for (let j = 1; j <= n; j++) {
    added += kind === "member" ? `    public function lspStartEdit${j}(): int { return ${j}; }\n` : `    // lsp-start edit ${j}\n`;
  }
  return `${text.slice(0, end)}${added}${text.slice(end)}`;
}

/** The id of the `documentSymbol` request after edit `n`. */
const EDIT_ID = 1000;
/**
 * The id of the second `documentSymbol` request after edit `n`. The server begins an edit's indexing run
 * in the turn after it answers the first, so a run that has not begun by the second answer never will.
 */
const PROBE_ID = 1_000_000;

/** The first `n` library files of `root` in path order, `src/C1/Publish.nvs` left out, or fewer if it has fewer. */
function closedFiles(root: string, n: number): string[] {
  const files: string[] = [];
  for (let k = 1; files.length < n; k++) {
    const dir = join(root, "src", `C${k}`);
    if (!existsSync(dir)) break;
    const names = readdirSync(dir).filter((f) => f.endsWith(".nvs") && !(k === 1 && f === "Publish.nvs")).sort();
    for (const name of names) if (files.length < n) files.push(join(dir, name));
  }
  return files;
}

/** The `checked=` count of an `index work:` line. */
const checkedOf = (line: string) => Number(/ checked=(\d+)/.exec(line)?.[1]);

/** The server's long idle, in seconds (`LONG_IDLE` in `nvs_lsp::server`), which a rest sample skips. */
const LONG_IDLE_SECONDS = 600;

/** How many files a walk opens, in turn. */
const WALK_FILES = 200;
/** The positions of a file a walk asks hover, documentHighlight, codeAction and definition at. */
const WALK_POSITIONS = 20;
/** What a walk types into a method body, one character at a time: 30 characters. */
const WALK_TYPED = "int $walk = 123456789 + 98765;";
/** The first request id of a walk. The ids of the edits' rounds stay below it. */
const WALK_ID = 10_000_000;

/** The first `n` library files of `root` in path order, or fewer if it has fewer. */
function walkFiles(root: string, n: number): string[] {
  const files: string[] = [];
  for (let k = 1; files.length < n; k++) {
    const dir = join(root, "src", `C${k}`);
    if (!existsSync(dir)) break;
    for (const name of readdirSync(dir).filter((f) => f.endsWith(".nvs")).sort()) {
      if (files.length < n) files.push(join(dir, name));
    }
  }
  return files;
}

/** The LSP position of UTF-16 `offset` in `text`, which is what a JavaScript string index is. */
export function positionAt(text: string, offset: number): { line: number; character: number } {
  const before = text.slice(0, offset);
  const line = before.split("\n").length - 1;
  return { line, character: offset - (before.lastIndexOf("\n") + 1) };
}

/** `count` offsets of names in `text`, spread evenly over it, each one character into the name. */
export function namePositions(text: string, count: number): number[] {
  const starts = [...text.matchAll(/\$?[A-Za-z_][A-Za-z0-9_]*/g)].map((m) => m.index! + 1);
  if (starts.length <= count) return starts;
  return Array.from({ length: count }, (_, i) => starts[Math.floor((i * starts.length) / count)]!);
}

/** Where a walk types: just after the `{` that opens the first method body, or -1 when there is none. */
export function typingOffset(text: string): number {
  const fn = text.search(/\bfunction\s/);
  if (fn < 0) return -1;
  const open = text.indexOf("{", fn);
  return open < 0 ? -1 : open + 1;
}

/** The counts of one `message work:` line, keyed `index.checked`, `thread.loaded` and so on. */
export function workCounts(line: string): { method: string; counts: Map<string, number> } {
  const rest = line.slice("message work: ".length);
  const [method, ...parts] = rest.split("; ");
  const counts = new Map<string, number>();
  for (const part of parts) {
    const [side, ...pairs] = part.split(" ");
    for (const pair of pairs) {
      const [name, value] = pair.split("=");
      counts.set(`${side}.${name}`, Number(value));
    }
  }
  return { method: method!, counts };
}

/** The `q` quantile of sorted `values`, by the nearest rank. */
const quantile = (values: number[], q: number) => values[Math.min(values.length - 1, Math.ceil(q * values.length) - 1)]!;

/** The counts a walk prints per request, in order: the sum of both sides' `checked`, then the thread's. */
const WALK_COUNTS = ["checked", "loaded", "visited", "read", "resolved"] as const;

/** The report of a walk: per method, the latency percentiles and the counts per message. */
export function walkReport(
  latency: Map<string, number[]>,
  errors: Map<string, number>,
  work: Map<string, { n: number; sums: Map<string, number> }>,
): string[] {
  const lines = ["method                                     n     median        p95        p99   errors  per message: " +
    WALK_COUNTS.join(" ")];
  const methods = [...new Set([...latency.keys(), ...work.keys()])].sort();
  for (const method of methods) {
    const times = [...(latency.get(method) ?? [])].sort((a, b) => a - b);
    const ms = (q: number) => (times.length === 0 ? "-" : `${quantile(times, q).toFixed(2)} ms`);
    const counted = work.get(method);
    const per = (key: string) => {
      if (counted === undefined) return "-";
      const sum =
        key === "checked"
          ? (counted.sums.get("index.checked") ?? 0) + (counted.sums.get("thread.checked") ?? 0)
          : (counted.sums.get(`thread.${key}`) ?? 0);
      return (sum / counted.n).toFixed(2);
    };
    const n = times.length || counted?.n || 0;
    lines.push(
      `${method.padEnd(38)}${String(n).padStart(7)}${ms(0.5).padStart(11)}${ms(0.95).padStart(11)}${ms(0.99).padStart(11)}` +
        `${String(errors.get(method) ?? 0).padStart(9)}  ${WALK_COUNTS.map(per).join(" ")}`,
    );
  }
  return lines;
}

async function measure(exe: string, args: Args): Promise<number> {
  const started = performance.now();
  const at = () => `${((performance.now() - started) / 1000).toFixed(2)} s`;
  const rootUri = pathToFileURL(args.root).href;
  const openUri = args.open === null ? null : pathToFileURL(args.open).href;
  const editPath = join(args.root, "src", "C1", "Publish.nvs");
  const editUri = pathToFileURL(editPath).href;
  const editText = args.edits > 0 ? readFileSync(editPath, "utf8") : "";
  if (args.edits > 0) {
    try {
      editedText(editText, args.kind, 1);
    } catch (e) {
      console.error(`nv lsp-start: ${(e as Error).message}`);
      return 2;
    }
  }
  const closeFiles = closedFiles(args.root, args.closes);
  if (closeFiles.length < args.closes) {
    console.error(`nv lsp-start: the tree has ${closeFiles.length} library files to close, not ${args.closes}`);
    return 2;
  }
  let pending = Buffer.alloc(0);
  // The bytes of the last message's body the server sent.
  let lastBytes = 0;
  let stdin: { write(text: string): void; end(): void; pid: number } | null = null;
  // The analysis process: the front's child, from the last replacement's log line or else the system.
  let analysisPid = NaN;
  const analysis = () => {
    if (Number.isNaN(analysisPid)) analysisPid = childOf(stdin!.pid);
    return analysisPid;
  };
  // The front's own live heap, from its line at rest after the last replacement.
  let frontLive = NaN;
  /** `figure` of the front and of the analysis process, as one line. */
  const both = (figure: (pid: number) => string) => {
    if (args.analysis) return `analysis ${figure(stdin!.pid)}`;
    const live = Number.isNaN(frontLive) ? "" : `, live heap ${frontLive} bytes`;
    return `front ${figure(stdin!.pid)}${live}; analysis ${figure(analysis())}`;
  };
  const report: string[] = [];
  let work: string | null = null;
  let symbolsDone = openUri === null;
  let indexed = false;
  let closing = false;
  // The round being waited on, from 1, and 0 before the first. A round is one change, or a burst of them,
  // and then two `documentSymbol` requests. It is done once its probe is answered and, when it began an
  // indexing run, once that run's work line has come. A change that reaches no other file queues no entry,
  // so it begins no run and logs no line.
  let round = 0;
  let roundUri = "";
  let probed = false;
  let begun = false;
  let roundWork: string | null = null;
  // How many edits and closes were sent.
  let edit = 0;
  let closed = 0;
  let editsReported = false;
  // The last `index work:` line. Its counts run from the start, so it stays current through a change that
  // began no run.
  let lastWork: string | null = null;
  // The last work line before the first close, which the closes' count is taken from.
  let beforeCloses: string | null = null;
  // The private bytes at each sampled edit or walk, from 0, and whether the bounds held.
  const sampling = (args.edits > 0 && !args.burst) || args.walk > 0;
  const walksInAll = args.walk * args.bursts;
  const steps = args.walk > 0 ? walksInAll : args.edits;
  const stepName = args.walk > 0 ? "walk" : "edit";
  const samples = new Map<number, number>();
  let boundsOk = true;
  // What the walks measured: each request's time by method, its error answers, and each message's counts.
  const waiters = new Map<number, (message: Json) => void>();
  let nextId = WALK_ID;
  const latency = new Map<string, number[]>();
  const errors = new Map<string, number>();
  const walkWork = new Map<string, { n: number; sums: Map<string, number> }>();
  // Resolves when the server next logs that it gave its freed memory back at rest.
  let atRest: (() => void) | null = null;
  // Resolves when the server next logs that its long idle dropped its analysis state.
  let atLongIdle: (() => void) | null = null;
  // The live and committed heap bytes of the server's last rest line, until a sample takes them.
  let restHeap: { live: number; committed: number } | null = null;
  // The live heap bytes at each sample that followed a rest line, which `--max-growth` bounds.
  const liveSamples = new Map<number, number>();
  // The private bytes and the live heap at the rest after each burst, from 1, which `--max-trend` bounds.
  const rests = new Map<number, { priv: number; live: number }>();

  const send = (message: Json) => {
    // A rest line is about the server before this message, so a sample after it no longer reads it.
    restHeap = null;
    const body = JSON.stringify({ jsonrpc: "2.0", ...message });
    stdin?.write(`Content-Length: ${Buffer.byteLength(body)}\r\n\r\n${body}`);
  };
  const close = () => {
    closing = true;
    send({ id: 99, method: "shutdown" });
  };
  /** The edited file's text after `n` edits of `args.kind`. */
  const edited = (n: number) => editedText(editText, args.kind, n);
  /** Starts the round that waits for what the changes just sent did. */
  const startRound = (uri: string) => {
    round += 1;
    roundUri = uri;
    probed = false;
    begun = false;
    roundWork = null;
    send({ id: EDIT_ID + round, method: "textDocument/documentSymbol", params: { textDocument: { uri } } });
  };
  const sendEdit = () => {
    edit += 1;
    send({
      method: "textDocument/didChange",
      params: { textDocument: { uri: editUri, version: edit + 1 }, contentChanges: [{ text: edited(edit) }] },
    });
  };
  /** Opens and closes the next file of `closeFiles` with its text on disk, and gives its URI. */
  const sendClose = () => {
    const path = closeFiles[closed]!;
    closed += 1;
    const uri = pathToFileURL(path).href;
    send({
      method: "textDocument/didOpen",
      params: { textDocument: { uri, languageId: "nvs", version: 1, text: readFileSync(path, "utf8") } },
    });
    send({ method: "textDocument/didClose", params: { textDocument: { uri } } });
    return uri;
  };
  const figures = (what: string, from: string) => {
    report.push(`after ${what}: ${at()}`);
    report.push(lastWork!);
    report.push(`checked by the ${what.replace(/^\d+ /, "")}' runs: ${checkedOf(lastWork!) - checkedOf(from)}`);
    report.push(`memory after ${what}: ${both(memory)}`);
    report.push(`cpu time after ${what}: ${both(cpu)}`);
  };
  /** Whether the memory is sampled after `done` edits or walks: before the first, every `--every`, at `--warm` and at the last. */
  const due = (done: number) =>
    sampling && (done === 0 || done % args.every === 0 || done === args.warm || done === steps);
  /** Samples the memory after `done` edits or walks, when it is due. */
  const sample = (done: number) => {
    if (!due(done) || samples.has(done)) return;
    const priv = privateBytes(analysis());
    const last = [...samples.values()].at(-1) ?? priv;
    const first = samples.get(0) ?? priv;
    if (samples.size === 0) {
      report.push(` ${stepName}  private MB   change  since start   data MB   live MB   heap MB`);
    }
    samples.set(done, priv);
    const heap = restHeap;
    restHeap = null;
    if (heap) liveSamples.set(done, heap.live);
    const fixed = (bytes: number) => (Number.isNaN(bytes) ? "?" : (bytes / 1048576).toFixed(1));
    const signed = (bytes: number) => (bytes >= 0 ? "+" : "") + fixed(bytes);
    report.push(
      `${String(done).padStart(5)}${fixed(priv).padStart(12)}${signed(priv - last).padStart(9)}` +
        `${signed(priv - first).padStart(13)}${fixed(folderBytes(args.data)).padStart(10)}` +
        `${fixed(heap?.live ?? NaN).padStart(10)}${fixed(heap?.committed ?? NaN).padStart(10)}`,
    );
  };
  /** The growth per edit or walk after `--warm`, the rise from the start, and the rise after `--warm`, which `--max-rise` bounds. */
  const bounds = () => {
    // The growth reads the live heap where both samples followed a rest line, and the private bytes otherwise.
    const onLive = liveSamples.has(steps) && liveSamples.has(args.warm);
    const grown = onLive ? liveSamples : samples;
    const growth = (grown.get(steps)! - grown.get(args.warm)!) / (steps - args.warm) / 1048576;
    const total = (samples.get(steps)! - samples.get(0)!) / 1048576;
    const rise = (samples.get(steps)! - samples.get(args.warm)!) / 1048576;
    const bound = (max: number) => (Number.isNaN(max) ? "" : `, bound ${max} MB`);
    const of = onLive ? "live heap" : "private bytes";
    report.push(
      `growth of the ${of} per ${stepName} after ${stepName} ${args.warm}: ${growth.toFixed(3)} MB${bound(args.maxGrowth)}`,
    );
    report.push(`rise from the start to ${stepName} ${steps}: ${total.toFixed(1)} MB`);
    report.push(`rise from ${stepName} ${args.warm} to ${stepName} ${steps}: ${rise.toFixed(1)} MB${bound(args.maxRise)}`);
    const growthOk = Number.isNaN(args.maxGrowth) || growth <= args.maxGrowth;
    const riseOk = Number.isNaN(args.maxRise) || rise <= args.maxRise;
    if (!growthOk) report.push(`the growth per ${stepName} is above --max-growth ${args.maxGrowth}`);
    if (!riseOk) report.push(`the rise is above --max-rise ${args.maxRise}`);
    boundsOk &&= growthOk && riseOk;
  };
  /** Prints the server's memory at the rest after burst `burst`, from the rest line that just came. */
  const restSample = (burst: number) => {
    const priv = privateBytes(analysis());
    const live = restHeap?.live ?? NaN;
    const first = rests.get(1) ?? { priv, live };
    rests.set(burst, { priv, live });
    const fixed = (bytes: number) => (Number.isNaN(bytes) ? "?" : (bytes / 1048576).toFixed(1));
    const signed = (bytes: number) => (Number.isNaN(bytes) ? "?" : (bytes >= 0 ? "+" : "") + fixed(bytes));
    if (burst === 1) console.log(`burst  rest private MB  since burst 1   live MB  live bytes since burst 1`);
    console.log(
      `${String(burst).padStart(5)}${fixed(priv).padStart(16)}${signed(priv - first.priv).padStart(15)}` +
        `${fixed(live).padStart(10)}${(Number.isNaN(live) ? "?" : String(live - first.live)).padStart(26)}`,
    );
    // The server wrote dump `burst - 1` at this long idle, before its rest line.
    if (args.blocks !== "" && burst > 1) {
      const dump = (n: number) => join(BLOCKS, `blocks-${n}.txt`);
      if (existsSync(dump(burst - 1))) for (const line of blockLines(dump(burst - 2), dump(burst - 1))) console.log(line);
      else console.log(`       blocks: no dump at ${rel(dump(burst - 1))}`);
    }
  };
  /** The trend of the resting memory from the first burst to the last, which `--max-trend` bounds. */
  const trend = () => {
    const first = rests.get(1)!;
    const last = rests.get(args.bursts)!;
    const { mb: priv, label } = restTrend(rests, args.bursts);
    const lt = liveTrend(rests, args.bursts);
    const live = last.live - first.live;
    const bounds = [Number.isNaN(args.warnTrend) ? "" : `warning at ${args.warnTrend} MB`, Number.isNaN(args.maxTrend) ? "" : `bound ${args.maxTrend} MB`].filter((x) => x !== "");
    report.push(`trend of the resting private bytes, ${label}: ${priv.toFixed(2)} MB${bounds.length > 0 ? `, ${bounds.join(", ")}` : ""}`);
    report.push(`trend of the resting live heap, ${lt.label}: ${Number.isNaN(lt.bytes) ? "?" : lt.bytes} bytes${Number.isNaN(args.maxLiveTrend) ? "" : `, bound ${args.maxLiveTrend} bytes`}`);
    report.push(`the resting live heap from burst 1 to burst ${args.bursts}: ${Number.isNaN(live) ? "?" : live} bytes`);
    if (!Number.isNaN(args.warnTrend) && priv > args.warnTrend) {
      report.push(`warning: the private bytes' trend is above --warn-trend ${args.warnTrend}; the live heap's trend says whether it is a leak`);
    }
    if (!Number.isNaN(args.maxTrend) && priv > args.maxTrend) {
      report.push(`the trend is above --max-trend ${args.maxTrend}`);
      boundsOk = false;
    }
    // A rest with no live heap read cannot show the rule holds, so a live bound fails it.
    if (!Number.isNaN(args.maxLiveTrend) && !(lt.bytes <= args.maxLiveTrend)) {
      report.push(`the live heap's trend is above --max-live-trend ${args.maxLiveTrend}, or a rest had no live heap`);
      boundsOk = false;
    }
  };
  /** Sends the next change, or the next burst of them, or reports and shuts down once all were sent. */
  const next = () => {
    sample(edit);
    if (edit < args.edits) {
      do sendEdit();
      while (args.burst && edit < args.edits);
      return startRound(editUri);
    }
    if (args.edits > 0 && !editsReported) {
      editsReported = true;
      figures(`${edit} ${args.kind} edits`, work!);
      if (sampling) bounds();
    }
    if (closed < args.closes) {
      if (closed === 0) beforeCloses = lastWork;
      let uri: string;
      do uri = sendClose();
      while (args.burst && closed < args.closes);
      return startRound(uri);
    }
    if (args.closes > 0) figures(`${closed} closes`, beforeCloses!);
    close();
  };
  /** Sends a request and resolves with the server's answer, timing it under its method. */
  const ask = (method: string, params: Json): Promise<Json> => {
    const id = nextId++;
    const sent = performance.now();
    return new Promise((done) => {
      waiters.set(id, (answer) => {
        const times = latency.get(method) ?? [];
        times.push(performance.now() - sent);
        latency.set(method, times);
        if (answer.error !== undefined) errors.set(method, (errors.get(method) ?? 0) + 1);
        done(answer);
      });
      send({ id, method, params });
    });
  };
  /** Waits until the server has handled every message sent so far, by one answer whose time is not recorded. */
  const handled = (): Promise<void> => {
    const id = nextId++;
    return new Promise((done) => {
      waiters.set(id, () => done());
      send({ id, method: "workspace/symbol", params: { query: "Publish" } });
    });
  };
  /** Waits until the server, quiet since the last answer, has given its freed memory back. */
  const rested = (): Promise<void> => new Promise((done) => {
    atRest = done;
  });
  /** Moves the server's idle clock past its long idle, and waits until that idle dropped its analysis state. */
  const longIdled = (): Promise<void> => new Promise((done) => {
    atLongIdle = done;
    send({ method: "nvs/idle", params: { seconds: LONG_IDLE_SECONDS } });
  });
  /** One walk: open `path`, ask what an editor asks of a file it shows, type into a method, and close it. */
  const walkOnce = async (path: string) => {
    const text = readFileSync(path, "utf8");
    const uri = pathToFileURL(path).href;
    const textDocument = { uri };
    const end = positionAt(text, text.length);
    const whole = { start: { line: 0, character: 0 }, end };
    send({ method: "textDocument/didOpen", params: { textDocument: { uri, languageId: "nvs", version: 1, text } } });
    await ask("textDocument/documentSymbol", { textDocument });
    await ask("textDocument/semanticTokens/full", { textDocument });
    await ask("textDocument/codeLens", { textDocument });
    await ask("textDocument/inlayHint", { textDocument, range: whole });
    for (const offset of namePositions(text, WALK_POSITIONS)) {
      const position = positionAt(text, offset);
      await ask("textDocument/hover", { textDocument, position });
      await ask("textDocument/documentHighlight", { textDocument, position });
      await ask("textDocument/codeAction", {
        textDocument,
        range: { start: position, end: position },
        context: { diagnostics: [] },
      });
      await ask("textDocument/definition", { textDocument, position });
    }
    let version = 1;
    const at = typingOffset(text);
    if (at >= 0) {
      for (let typed = 1; typed <= WALK_TYPED.length; typed++) {
        version += 1;
        const now = `${text.slice(0, at)}${WALK_TYPED.slice(0, typed)}${text.slice(at)}`;
        send({ method: "textDocument/didChange", params: { textDocument: { uri, version }, contentChanges: [{ text: now }] } });
        await ask("textDocument/completion", { textDocument, position: positionAt(now, at + typed) });
      }
      // The text goes back to what is on disk before the close, so the walk leaves the tree as it was.
      version += 1;
      send({ method: "textDocument/didChange", params: { textDocument: { uri, version }, contentChanges: [{ text }] } });
    }
    send({ method: "textDocument/didClose", params: { textDocument } });
  };
  /** Runs every walk, samples the memory between them, reports, and shuts down. */
  const walks = async () => {
    const files = walkFiles(args.root, WALK_FILES);
    for (let done = 0; done < walksInAll; done++) {
      sample(done);
      await walkOnce(files[done % files.length]!);
      await handled();
      const end = done + 1;
      const burstEnd = args.rest && end % args.walk === 0;
      if (end < walksInAll && (due(end) || burstEnd)) await rested();
      if (end < walksInAll && burstEnd) {
        await longIdled();
        restSample(end / args.walk);
      }
    }
    // One more answer, so the last walk's close is taken and its work line sent.
    await ask("textDocument/documentSymbol", { textDocument: { uri: pathToFileURL(files[0]!).href } });
    if (due(walksInAll) || args.rest) await rested();
    if (args.rest) {
      await longIdled();
      restSample(args.bursts);
    }
    sample(walksInAll);
    report.push(`after ${walksInAll} walks: ${at()}`);
    report.push(...walkReport(latency, errors, walkWork));
    report.push(`memory after ${walksInAll} walks: ${both(memory)}`);
    report.push(`cpu time after ${walksInAll} walks: ${both(cpu)}`);
    if (sampling) bounds();
    if (args.rest && args.bursts > 1) trend();
    close();
  };
  /** Asks `semanticTokens/full` of `--open` `--tokens` times, reports the answer's bytes and times, and shuts down. */
  const tokens = async () => {
    const textDocument = { uri: openUri! };
    const times: number[] = [];
    for (let n = 0; n <= args.tokens; n++) {
      const sent = performance.now();
      await ask("textDocument/semanticTokens/full", { textDocument });
      if (n > 0) times.push(performance.now() - sent);
    }
    times.sort((a, b) => a - b);
    const ms = (t: number) => `${t.toFixed(3)} ms`;
    const median = times[Math.floor(times.length / 2)]!;
    report.push(`semanticTokens/full answer: ${lastBytes} bytes`);
    report.push(`semanticTokens/full over ${times.length} answers: median ${ms(median)}, fastest ${ms(times[0]!)}, slowest ${ms(times.at(-1)!)}`);
    report.push(`memory after the tokens: ${both(memory)}`);
    close();
  };
  const step = () => {
    if (closing) return;
    if (round === 0) {
      if (!indexed || !symbolsDone || work === null) return;
      report.push(`memory after indexing: ${both(memory)}`);
      report.push(`cpu time after indexing: ${both(cpu)}`);
      if (args.walk > 0) {
        round = 1;
        void walks();
        return;
      }
      if (args.tokens > 0) {
        round = 1;
        void tokens();
        return;
      }
      if (args.edits > 0) {
        send({
          method: "textDocument/didOpen",
          params: { textDocument: { uri: editUri, languageId: "nvs", version: 1, text: editText } },
        });
      }
      return next();
    }
    if (!probed || (begun && roundWork === null)) return;
    next();
  };

  const handle = (message: Json) => {
    const method = message.method as string | undefined;
    if (method !== undefined && message.id !== undefined) {
      // A request from the server: `workspace/configuration` takes one answer per item, and the rest
      // take `null`.
      const items = (message.params as Json | undefined)?.items as unknown[] | undefined;
      send({ id: message.id, result: method === "workspace/configuration" ? (items ?? []).map(() => null) : null });
      return;
    }
    if (method === "$/progress") {
      const value = (message.params as Json).value as Json;
      if (value.kind === "end" && !indexed) {
        report.push(`indexing ended:        ${at()}`);
        indexed = true;
        step();
      } else if (value.kind === "begin" && round > 0) {
        begun = true;
        roundWork = null;
      }
      return;
    }
    if (method === "window/logMessage") {
      const text = (message.params as Json).message as string;
      const replaced = /It is generation \d+\. Its process id is (\d+)\./.exec(text);
      if (replaced) {
        analysisPid = Number(replaced[1]);
        return;
      }
      if (text.startsWith("nvs lsp front at rest; live ")) {
        frontLive = Number(/; live (-?\d+)/.exec(text)?.[1] ?? NaN);
        return;
      }
      if (text.startsWith("long idle: analysis state dropped")) {
        const live = Number(/; live (-?\d+)/.exec(text)?.[1] ?? NaN);
        restHeap = { live, committed: NaN };
        const done = atLongIdle;
        atLongIdle = null;
        done?.();
        return;
      }
      if (text.startsWith("at rest: freed memory returned")) {
        const figure = (name: string) => Number(new RegExp(`; ${name} (-?\\d+)`).exec(text)?.[1] ?? NaN);
        restHeap = { live: figure("live"), committed: figure("committed") };
        const done = atRest;
        atRest = null;
        done?.();
        return;
      }
      if (text.startsWith("message work: ")) {
        const { method: counted, counts } = workCounts(text);
        const entry = walkWork.get(counted) ?? { n: 0, sums: new Map<string, number>() };
        entry.n += 1;
        for (const [key, value] of counts) entry.sums.set(key, (entry.sums.get(key) ?? 0) + value);
        walkWork.set(counted, entry);
        return;
      }
      if (!text.startsWith("index work:")) return;
      lastWork = text;
      if (round === 0) {
        if (work === null) {
          work = text;
          report.push(text);
        }
      } else roundWork = text;
      step();
      return;
    }
    if (method !== undefined) return;
    const waiter = waiters.get(message.id as number);
    if (waiter !== undefined) {
      waiters.delete(message.id as number);
      waiter(message);
      return;
    }
    if (message.id === 1) {
      report.push(`initialize answered:   ${at()}`);
      send({ method: "initialized", params: {} });
      if (openUri !== null) {
        send({
          method: "textDocument/didOpen",
          params: { textDocument: { uri: openUri, languageId: "nvs", version: 1, text: readFileSync(args.open!, "utf8") } },
        });
        send({ id: 2, method: "textDocument/documentSymbol", params: { textDocument: { uri: openUri } } });
      }
    } else if (message.id === 2) {
      report.push(`documentSymbol answer: ${at()}`);
      symbolsDone = true;
      step();
    } else if (message.id === EDIT_ID + round) {
      send({ id: PROBE_ID + round, method: "textDocument/documentSymbol", params: { textDocument: { uri: roundUri } } });
    } else if (message.id === PROBE_ID + round) {
      probed = true;
      step();
    } else if (message.id === 99) {
      send({ method: "exit" });
      stdin?.end();
    }
  };

  const read = (text: string) => {
    pending = Buffer.concat([pending, Buffer.from(text, "utf8")]);
    for (;;) {
      const head = pending.indexOf("\r\n\r\n");
      if (head < 0) return;
      const length = Number(/Content-Length: (\d+)/i.exec(pending.subarray(0, head).toString("latin1"))?.[1]);
      if (pending.length < head + 4 + length) return;
      const body = pending.subarray(head + 4, head + 4 + length).toString("utf8");
      pending = pending.subarray(head + 4 + length);
      lastBytes = length;
      handle(JSON.parse(body) as Json);
    }
  };

  const command = [exe, "--data", args.data, "lsp", ...(args.analysis ? ["--analysis", "--generation", "1"] : [])];
  const result = await runProc(command, {
    cwd: args.root,
    timeoutMs: TIMEOUT_MS + STEP_MS * (args.walk * args.bursts + args.edits + args.closes) + 1000 * args.tokens,
    // The protocol is read as it arrives, and a long walk's answers would not fit in one string.
    keepStdout: false,
    onText: (text, stream) => {
      if (stream === "stdout") read(text);
    },
    talk: (writer) => {
      stdin = writer;
      send({
        id: 1,
        method: "initialize",
        params: {
          processId: process.pid,
          rootUri,
          workspaceFolders: [{ uri: rootUri, name: "root" }],
          capabilities: { window: { workDoneProgress: true } },
          // Each message's work, which a walk prints per method.
          ...(args.walk > 0 ? { initializationOptions: { count: { work: true } } } : {}),
        },
      });
    },
  });
  for (const line of report) console.log(line);
  if (!closing) {
    const why = result.hung ? "it hung" : result.timedOut ? "it timed out" : `it exited ${result.code}`;
    const waited =
      round === 0
        ? "an indexing end and work line"
        : args.walk > 0
          ? `the answers of every walk (${latency.size} methods answered)`
          : `the answer and work line of round ${round} (${edit} edits and ${closed} closes sent)`;
    console.error(`nv lsp-start: the server sent no ${waited} before ${why}`);
    const tail = result.stderr.trimEnd().split("\n").slice(-10).join("\n");
    if (tail) console.error(tail);
    return 1;
  }
  return boundsOk ? 0 : 1;
}

/** What [`editorWork`] counted: the work line of the first indexing run, and each edit's message lines. */
export interface EditorWork {
  /** The `index work:` line the first indexing run ended with. */
  start: string;
  /** For each edit in order, the `message work:` lines from its `didChange` to the next edit's. */
  edits: string[][];
}

/**
 * The work of one editor session: `exe lsp` started on `root` with the data folder `data`, which counts
 * each message's work (`initializationOptions.count.work`). It waits for the first indexing end and its
 * work line, opens `file` with its text on disk, and sends each of `texts` in turn as the file's new text.
 * After each change it waits as `--edits` does: for two `documentSymbol` answers, and for the work line
 * of an indexing run the change began. An edit's lines start at its own `didChange` line, so the answers
 * this function asks for are counted with the edit before them. `bun nv work-matrix` runs it.
 *
 * `measure` keeps its own rounds, because they sample memory and close files between the edits.
 * Returns why the session stopped when the server did not answer everything.
 */
export async function editorWork(exe: string, root: string, data: string, file: string, texts: string[]): Promise<EditorWork | string> {
  const rootUri = pathToFileURL(root).href;
  const uri = pathToFileURL(file).href;
  let pending = Buffer.alloc(0);
  let stdin: { write(text: string): void; end(): void; pid: number } | null = null;
  let start = "";
  let indexed = false;
  const edits: string[][] = [];
  // The edit being waited on, from 1, and 0 before the first.
  let edit = 0;
  let probed = false;
  let begun = false;
  let ranWork = false;
  let shut = false;
  const send = (message: Json) => {
    const body = JSON.stringify({ jsonrpc: "2.0", ...message });
    stdin?.write(`Content-Length: ${Buffer.byteLength(body)}\r\n\r\n${body}`);
  };
  const next = () => {
    if (edit < texts.length) {
      edit += 1;
      probed = false;
      begun = false;
      ranWork = false;
      send({ method: "textDocument/didChange", params: { textDocument: { uri, version: edit + 1 }, contentChanges: [{ text: texts[edit - 1] }] } });
      send({ id: EDIT_ID + edit, method: "textDocument/documentSymbol", params: { textDocument: { uri } } });
      return;
    }
    send({ id: 99, method: "shutdown" });
  };
  const started = () => {
    if (edit > 0 || !indexed || start === "") return;
    send({ method: "textDocument/didOpen", params: { textDocument: { uri, languageId: "nvs", version: 1, text: readFileSync(file, "utf8") } } });
    next();
  };
  const handle = (message: Json) => {
    const method = message.method as string | undefined;
    if (method !== undefined && message.id !== undefined) {
      const items = (message.params as Json | undefined)?.items as unknown[] | undefined;
      send({ id: message.id, result: method === "workspace/configuration" ? (items ?? []).map(() => null) : null });
      return;
    }
    if (method === "$/progress") {
      const value = (message.params as Json).value as Json;
      if (value.kind === "end" && !indexed) {
        indexed = true;
        started();
      } else if (value.kind === "begin" && edit > 0) {
        begun = true;
        ranWork = false;
      }
      return;
    }
    if (method === "window/logMessage") {
      const text = (message.params as Json).message as string;
      if (text.startsWith("message work: ")) {
        if (text.startsWith("message work: textDocument/didChange;")) edits.push([]);
        const counted = workCounts(text).method;
        if (edits.length > 0 && counted !== "shutdown" && counted !== "exit") edits.at(-1)!.push(text);
        return;
      }
      if (!text.startsWith("index work:")) return;
      if (start === "") {
        start = text;
        started();
      } else if (edit > 0) {
        ranWork = true;
        if (probed) next();
      }
      return;
    }
    if (method !== undefined) return;
    if (message.id === 1) send({ method: "initialized", params: {} });
    else if (message.id === EDIT_ID + edit) send({ id: PROBE_ID + edit, method: "textDocument/documentSymbol", params: { textDocument: { uri } } });
    else if (message.id === PROBE_ID + edit) {
      probed = true;
      if (!begun || ranWork) next();
    } else if (message.id === 99) {
      shut = true;
      send({ method: "exit" });
      stdin?.end();
    }
  };
  const result = await runProc([exe, "--data", data, "lsp"], {
    cwd: root,
    timeoutMs: TIMEOUT_MS + STEP_MS * texts.length,
    keepStdout: false,
    onText: (text, stream) => {
      if (stream !== "stdout") return;
      pending = Buffer.concat([pending, Buffer.from(text, "utf8")]);
      for (;;) {
        const head = pending.indexOf("\r\n\r\n");
        if (head < 0) return;
        const length = Number(/Content-Length: (\d+)/i.exec(pending.subarray(0, head).toString("latin1"))?.[1]);
        if (pending.length < head + 4 + length) return;
        const body = pending.subarray(head + 4, head + 4 + length).toString("utf8");
        pending = pending.subarray(head + 4 + length);
        handle(JSON.parse(body) as Json);
      }
    },
    talk: (writer) => {
      stdin = writer;
      send({
        id: 1,
        method: "initialize",
        params: {
          processId: process.pid,
          rootUri,
          workspaceFolders: [{ uri: rootUri, name: "root" }],
          capabilities: { window: { workDoneProgress: true } },
          initializationOptions: { count: { work: true } },
        },
      });
    },
  });
  if (shut) return { start, edits };
  const why = result.hung ? "it hung" : result.timedOut ? "it timed out" : `it exited ${result.code}`;
  return `the language server answered ${edit} of ${texts.length} edits before ${why}`;
}
