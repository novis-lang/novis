// `bun nv serve-mem`: what `nvs serve` keeps in memory per recompile, and how it answers while its
// source is edited.
//
//     bun nv serve-mem [--app html|registry]      the app to serve, `html` by default
//                      [--fails <n>] [--oks <n>]  write n broken edits, restore, then n good edits, restore
//                      [--wait <s>]             the pause after each edit before a sample, 6 s by default
//                      [--load <conns>]           keep-alive load from <conns> connections while it edits
//                      [--edits <n>]              how many edits the load phase writes, 20 by default
//                      [--every <ms>]             the pause between two edits of the load phase, 1500 ms
//                      [--memory <size>]          `[limits] memory` for the copy, such as `1G`; `html` only
//                      [--mode development|production] start the copy in that mode
//                      [--reloads <n>]            n rounds of one edit, `nvs reload` and three requests
//                      [--edit method|body|comment] what each round changes, `method` by default
//                      [--copies <n>]             serve one program of n copies of the registry's library
//                      [--served <n>]             n rounds of one save, timed to the first request that shows it
//                      [--reload-on-save]         run `nvs reload` right after each save of --served
//                      [--max-served <ms>]        exit 1 when the median of --served is above it
//                      [--after-idle <n>]         n rounds of the idle unload, then one timed request
//                      [--max-first <ms>]         exit 1 when the median of --after-idle is above it
//                      [--steps]                  set `NOVIS_STEP_TIMES` on the server and print each step's median
//                      [--bursts <n>]             n rounds of --burst-edits edits, each with an `nvs reload`
//                      [--burst-edits <k>]        the edits of one burst, 5 by default
//                      [--rest]                   sample the server at rest after every burst, live heap included
//                      [--warn-trend <MB>]        print a warning when the median late rest is that far above the median early one
//                      [--max-trend <MB>]         exit 1 when it is
//                      [--max-live-trend <bytes>] exit 1 when the median late live heap is that far above the median from burst 2
//                      [--blocks <sizes>]         dump every live block at each rest and print what each rest added;
//                                                 the sizes (comma-separated, 0 for none) also keep a backtrace
//                      [--deploys <n>]            n deploys of a new version into eight files, under load
//                      [--warm <n>]               the round the growth is measured from, 0 by default
//                      [--max-growth <MB>]        exit 1 when the growth per round after --warm is above it
//                      [--max-rise <MB>]          exit 1 when the growth from the start to the last round is above it
//                      [--incremental true|false] set `[opcache] incremental` in the copy, to see what its caches keep
//                      [--workers <n>]            set `[server] workers` in the copy, to see what each worker keeps
//                      [--exe <path>]            run the server at <path>, such as a build of an earlier commit
//                      [--linux]                  run the same command on a Linux build inside WSL
//
// It copies the app under `.agent-tmp/serve-mem/<app>/` (`html` is
// `benches/compare/cases/html-page`, `registry` is `apps/registry` without its database and its
// ignored folders), starts `target/release/nvs serve` on the copy, and edits one source file the entry
// uses. The copy is deleted when the command ends, and the tree is never edited.
//
// The memory phase runs with `--fails` or `--oks`. After each step it prints the server's
// private bytes (`PrivateMemorySize64` on Windows, `RssAnon` on Linux), the change since the step
// before, its thread count, and `MAPPED_JIT_UNITS` when the server's log prints a `jit_units=<n>` line.
// A broken edit adds a method that does not compile, and a good edit adds a method that returns a
// number. No source text is known to make the compiler panic, so there is no panic edit;
// `crates/nvs-fuzz-checks` searches for one.
//
// The reload phase runs with `--reloads`, usually beside `--mode development`, which adds a `[mode]
// default = "development"` block to the copy's `nvs.toml`. Each round makes one edit, runs `nvs reload`
// on the copy's data folder, which waits until the reload is done, and sends three requests to the app's
// ready path. `--edit method` adds a method to the edited class, a new one each round, and `--edit body`
// changes the body of one method the copy starts with. It prints a sample before the first round, every
// five rounds, at round `--warm` and at the last round: the private bytes, the change since the sample
// before, the change since the start, the thread count, and the count and total size of the large
// mappings, and the size on disk of the copy's data folder, which the store's eviction
// (`opcache.file_cache_max_size`) must hold. The burst phase also prints the last `program reloaded`
// record's `mapped`, `units` and `traces`: the compiled units mapped, and the entries of the server's
// unit table and of its trace index, which must not grow with the bursts. Under `incremental` it
// prints the record's `interner`, `settled` and `rebuilds` as one column: the kept type interner's
// size, its size at the last settle, and how many times it was dropped at twice that. A large mapping is an anonymous mapping of 16 MB or more: a line of `/proc/<pid>/maps` with
// no file on Linux, a private reservation on Windows. On Linux, at round 0, round `--warm`, the last round and
// every round whose thread count changed, it also prints the threads by name with each thread's CPU
// seconds, and the resident anonymous memory split into mimalloc's regions, glibc's `[heap]` and the
// rest, so a step in the figures can be matched to a thread or a heap. At the end it prints the average growth per reload
// after round `--warm`, the rise from the start to the last round, and the wall time of the first
// `nvs reload` and the median and maximum of the rest. With `--max-growth` or
// `--max-rise` it exits 1 when that figure is above the bound. A heap that grows fast and then stops
// passes a bound on growth alone, so a regression check takes both. Before the sample at round `--warm`,
// it waits until the app's every-minute scheduled jobs have run once (`firstScheduledRun`), because
// their first run's compile is a one-time step that would otherwise read as growth.
//
// The reload and burst phases sample each round twice: once right after the round, and once more after
// the server was quiet for `QUIET_MS`, which its two figures and its bounds read. mimalloc gives a
// freed region back about 100 ms after the free, so the first sample also counts memory that is
// already freed. On Linux, two bursts with `--incremental false` rise 1,317 MB at the first sample
// and 242 MB at the second.
//
// `--copies <n>` serves a third app, one program of about 85 files and 12,500 lines per copy, so
// `--copies 16` is about 1,360 files and 200,000 lines. It writes `src/C<k>/` for k from 1 to n, each a
// copy of `apps/registry/src` in the namespace `App\C<k>` whose route paths start with `/c<k>/`, as
// `bun nv lsp-start --copies` does. One entry, `public/index.nvs`, autoloads `App` from `../src` and
// dispatches through `App\C1\Gate`, so the one program reads every file. Each edit rewrites
// `src/C1/App.nvs`, and the server is ready once `/c1/policy` answers.
//
// The burst phase runs with `--bursts`. Each round writes `--burst-edits` edits one after another, and
// starts an `nvs reload` after each write without waiting for it. Then it waits for every reload of the
// round and requests `/c1/burst`, a route the edits add, whose answer names the edit it ran. A round
// whose answer names an older edit than the round's last, or whose reload exits non-zero, fails the run.
// No round waits a fixed time: the order of the writes and the reloads makes the burst. Each round prints
// how long its last reload took, as a note. Samples, `--warm`, `--max-growth` and `--max-rise` work as in
// the reload phase, with a burst as one round.
//
// `--rest` samples the burst phase after every burst, not every fifth. After the quiet sample it moves
// the server's idle clock past the long idle (its reload endpoint's `idle 1 600` line), so every core
// rests and the compile check drops its analysis state and unloads every program nobody used. It waits
// until the reply's `rests` count moves, which the check does once its pass ended its last collect, so a
// rest is never read between the collects. Then it reads the live heap on the endpoint (its `heap 1` line)
// until two readings 700 ms apart are equal. A rest line that says "no long-idle pass seen" was read
// without that wait. On Windows it also prints where the committed private bytes are: mimalloc's
// arenas, the thread stacks, or elsewhere. A scheduled job that fires during the rest compiles its program, so the rest first waits
// until the reply's `compiling` is 0, and is taken again, up to five times, while a unit is mapped, a
// compile runs, or a core did not rest at a second skip after the reading (a job ran during it). It prints the live heap and the private bytes then, each with its change since the rest after the
// first burst, and how many cores rest. `rule:programs/memory-comes-back-to-its-baseline`
// says what a process frees at rest. `--max-live-trend <bytes>` exits 1 when the median live heap of the
// last three rests is more than <bytes> above the median of bursts 2 to 4 (`liveTrend`). The live heap is
// exact, so this is the bound that holds the rule, and a leak's checks give it 0. A burst runs many
// reloads and requests, so a kilobyte kept per operation shows as megabytes after ten bursts. The private
// bytes are not exact: their rests move by a few MB with where the allocator's pages fall, at one live
// heap. `--warn-trend <MB>` prints a warning when their median of the last three rests is more than <MB>
// above the median of three early ones, bursts 4-6 on ten (`restTrend`), and `--max-trend <MB>` exits 1. So a check gives the
// private bytes two bounds, the hard one about ten times the soft one (`rule:testing/perf-two-mechanisms`).
//
// `--blocks <sizes>` finds the blocks behind a live-heap step. It builds the binary with `nvs-cli`'s
// `blocks` feature, which keeps a table of every live block (`crates/nvs-runtime/src/blocks.rs`), and
// sends the endpoint's `blocks 1` line at each rest. Each rest then prints, per block size, the blocks
// it has that the rest before did not and the ones it lost (`lib/blocks.ts`). A block of a size in
// `<sizes>` allocated after the first rest keeps its backtrace, and each new one's is printed. The
// dumps are under `.agent-tmp/serve-mem/<app>/blocks/`. The feature build replaces
// `target/release/nvs`, so `bun nv relink --build` rebuilds the default one afterwards. Its table
// takes a lock on every allocation, so a burst runs slower, and the private bytes are not comparable
// with a run without it.
//
// The deploy phase runs with `--deploys`, `--copies 8` or more and `--mode production`. It checks
// `rule:config/an-edit-reaches-the-next-request-without-a-restart`'s quiet window under load. Eight
// copies spread over the tree each get a file `src/C<k>/Release<k>.nvs` with a `VERSION` constant, and
// `/c1/deploy` answers all eight. The tree is served through a link, `current`, to `releases/r0`. An
// odd deploy writes the new version into the eight files in place, one by one, and pauses half of
// production's `settle` of 1 s between two files. An even deploy copies the served tree to
// `releases/r<n>`, writes the new version there, and switches the link. No deploy runs `nvs reload`.
// Four connections request `/c1/deploy` the whole time. An answer that is not a `200`, or that names
// two versions, fails the run, and so does a deploy that no answer shows within a minute. The next
// deploy starts once an answer shows the last one. The old releases stay until the run ends, because
// a compile that started before a switch still reads them.
//
// The served phase runs with `--served`, `--copies` and `--edit body` or `--edit comment`. It times a
// save to the first request that runs the saved code. Each edit rewrites `App::policyPage` in
// `src/C1/App.nvs`, the method the ready path runs. Every edit sets the header `x-serve-mem` to the
// edit's number above the line that sends the page. `--edit comment` also adds one comment line above
// that header on every odd edit, so every function below it moves by one line at each edit, and
// `--edit body` adds none. A round writes the file, takes the time when the write's close returns,
// and sends requests back to back on one keep-alive connection until an answer carries the edit's
// number. `--reload-on-save` also starts `nvs reload` right after the write, as an editor's on-save
// hook does, and prints when its reply came. An attempt is one warm round, which is not counted, and
// then `--served` rounds. It prints each round, the median and the maximum.
//
// The after-idle phase runs with `--after-idle` and `--copies`. Each round moves the idle clock past
// the long idle with the endpoint's `idle 1 600` line, waits for the server's `program unloaded`
// record, and times one request on a new connection.
//
// Both phases strip the copy's scheduled jobs, so a job's compile never lands in a round, and they run
// without the other phases. Each attempt sits between two readings of a yardstick, a fixed scalar
// loop, and is labelled `noisy` when they differ by more than 25% of the faster one and `steady`
// otherwise (`rule:testing/perf-two-mechanisms`). `--max-served` and `--max-first` judge the median,
// since one slow round on a loaded machine is noise. A median past its bound is measured again, up to
// three attempts, and only the last attempt is judged.
//
// `--steps` sets `NOVIS_STEP_TIMES` on the server, so its log has a `steps:` line per compile and a
// `round:` line per round (`crates/nvs-cli/src/steps.rs`). When the server stops, the run prints the
// median of each step over those lines, without the boot's cold compile. Each step's share of a round
// is read there, and nothing judges it.
//
// `--linux` runs the same command, without `--linux`, on a Linux release build of the tree inside WSL
// (`lib/wsl-run.ts`). That is how a Windows machine measures glibc's heap.
//
// The load phase runs with `--load`. One raw keep-alive connection sends a request without a pause and
// reads the version each answer prints, and <conns> more connections send requests beside it. Each
// round is one edit, and the command prints the `200`s, the `500`s, the other answers and the errors of
// that round, and what the raw connection saw last: the version of a `200`, or the status of any other
// answer. It exits 1 when any answer was not a `200`.
//
// The binary is the release build of the tree, which it builds first with `relink`'s cargo line, so a
// run never measures a binary older than the tree. Inside WSL the `--linux` runner has built it
// already. `--exe` runs another binary and builds nothing, so one boot measures a build of an earlier
// commit and the current one; with
// `--linux` the path is a Linux path, read inside WSL. The
// server's own output is in `.agent-tmp/serve-mem/<app>/server.log` while it runs, and is kept as
// `.agent-tmp/serve-mem/<app>.log` once it ends; whoever reads it deletes it.

import { spawn, spawnSync, type ChildProcess } from "node:child_process";
import { cpSync, existsSync, mkdirSync, readFileSync, readdirSync, renameSync, rmSync, symlinkSync, unlinkSync, writeFileSync, appendFileSync } from "node:fs";
import { connect, createServer } from "node:net";
import { join, resolve } from "node:path";
import { ROOT, rel } from "../lib/paths.ts";
import { linked, RELEASE_ARGV, releaseCli } from "../lib/relink.ts";
import { blockLines } from "../lib/blocks.ts";
import { run as runProc } from "../lib/proc.ts";
import { cargoLines } from "../lib/progress.ts";
import { folderBytes, liveTrend, privateBytes, restTrend } from "../lib/memory.ts";
import { linuxArgs, runOnLinux } from "../lib/wsl-run.ts";

export const summary =
  "measure nvs serve's memory per recompile and its answers under edits: nv serve-mem [--app html|registry] [--copies n] [--fails n] [--oks n] [--load conns] [--edits n] [--memory size] [--mode development|production] [--reloads n] [--edit method|body|comment] [--served n] [--reload-on-save] [--max-served ms] [--after-idle n] [--max-first ms] [--steps] [--bursts n] [--burst-edits k] [--rest] [--warn-trend MB] [--max-trend MB] [--max-live-trend bytes] [--blocks sizes] [--deploys n] [--warm n] [--max-growth MB] [--max-rise MB] [--incremental true|false] [--workers n] [--exe path] [--linux]";

const WORK = join(ROOT, ".agent-tmp", "serve-mem");

export interface App {
  /** The folder copied. */
  src: string;
  /** Entries of `src` left out of the copy: the database and the folders git ignores. */
  skip: Set<string>;
  entry: string;
  /** The file every edit rewrites, relative to the app. */
  edited: string;
  /** A path that answers `200` once the server is up. */
  ready: string;
  config: string | null;
  /** The class an edit adds a method to. */
  cls: RegExp;
  /** Writes `n` into the page the load phase reads, so an answer shows which edit it ran. */
  version: ((src: string, n: number) => string) | null;
  /** Writes the app into `dir` in place of copying `src`, given `--copies`. */
  write?: (dir: string, copies: number) => void;
}

const REGISTRY = join(ROOT, "apps", "registry");
const REGISTRY_SKIP = new Set(["registry.sqlite", "registry.sqlite-wal", "registry.sqlite-shm", "builds", "work", "files", "backup"]);

/**
 * Writes the one-program tree of `--copies`: the registry's files beside its library, `src/C<k>/` for each
 * copy with its namespace and its route paths moved under `App\C<k>` and `/c<k>/`, and one entry.
 * `bun nv lsp-start --copies` writes the same tree.
 */
export function writeCopies(dir: string, copies: number): void {
  for (const name of readdirSync(REGISTRY)) {
    if (!REGISTRY_SKIP.has(name) && name !== "src") cpSync(join(REGISTRY, name), join(dir, name), { recursive: true });
  }
  const library = join(REGISTRY, "src");
  const files = readdirSync(library).filter((f) => f.endsWith(".nvs"));
  for (let k = 1; k <= copies; k++) {
    const space = `App\\C${k}`;
    const into = (text: string) =>
      text
        .replaceAll("namespace Registry;", `namespace ${space};`)
        .replaceAll("Registry\\", `${space}\\`)
        .replaceAll("#[Route(path: '/", `#[Route(path: '/c${k}/`)
        // A copy sits one folder deeper than the library, so a path from its own folder climbs one more.
        .replaceAll("thisDirectory('..", "thisDirectory('../..")
        // A relative file path is read from the file's own folder, so it climbs one more too. Left as
        // written, a scheduled job reads `src/hosting.json`, which no capability grants, and throws.
        .replace(/IO::(\w+)\('\.\.\//g, "IO::$1('../../");
    const to = join(dir, "src", `C${k}`);
    mkdirSync(to, { recursive: true });
    for (const file of files) writeFileSync(join(to, file), into(readFileSync(join(library, file), "utf8")));
  }
  // The scheduled jobs read the library under its own namespace, so they read copy 1, as the entry does.
  // Left as copied, every job fails to compile at each fire, and that work is in every figure.
  const jobs = join(dir, "jobs");
  for (const file of existsSync(jobs) ? readdirSync(jobs).filter((f) => f.endsWith(".nvs")) : []) {
    const text = readFileSync(join(jobs, file), "utf8");
    writeFileSync(join(jobs, file), text.replace("prefix: 'Registry'", "prefix: 'App'").replaceAll("Registry\\", "App\\C1\\"));
  }
  writeFileSync(
    join(dir, "public", "index.nvs"),
    "<?nvs\nautoload('../src', {prefix: 'App', code: true, routes: true});\n\nCore\\Router::dispatch(new App\\C1\\Gate());\n",
  );
}

const APPS: Record<string, App> = {
  html: {
    src: join(ROOT, "benches", "compare", "cases", "html-page"),
    skip: new Set(["index.php", "main.go", "server.ts"]),
    entry: "main.nvs",
    edited: "main.nvs",
    ready: "/products?q=a",
    config: null,
    cls: /(class Product\s*\{)/,
    version: (src, n) => src.replace("<h1>Results for", `<h1>Results v${n} for`),
  },
  registry: {
    src: REGISTRY,
    skip: REGISTRY_SKIP,
    entry: "public/index.nvs",
    edited: "src/App.nvs",
    ready: "/policy",
    config: "nvs.toml",
    cls: /(final class App\s*\{)/,
    version: null,
  },
  copies: {
    src: REGISTRY,
    skip: REGISTRY_SKIP,
    entry: "public/index.nvs",
    edited: "src/C1/App.nvs",
    ready: "/c1/policy",
    config: "nvs.toml",
    cls: /(final class App\s*\{)/,
    version: null,
    write: writeCopies,
  },
};

/**
 * How long the burst phase leaves the server quiet before the sample its bounds read: more than one
 * timed pass at `revalidate_freq`'s 2 s, which gives freed pages back to the system.
 */
const QUIET_MS = 3000;

/** How long the live heap must stay the same for `--rest` to read the server as at rest. */
const HEAP_STEADY_MS = 700;
/** How long `--rest` waits for the live heap to stay the same before it reads it anyway. */
const HEAP_BOUND_MS = 60_000;

/**
 * The reply to `line` on the server's reload endpoint in `<data>/run/`, or "" when no endpoint
 * answers. On Windows the endpoint's file holds the name of a named pipe, and elsewhere it is the socket.
 */
export async function endpointLine(data: string, line: string): Promise<string> {
  const run = join(data, "run");
  const name = existsSync(run) ? readdirSync(run).find((f) => f.startsWith("serve-") && !f.endsWith(".new")) : undefined;
  if (name === undefined) return "";
  const path = join(run, name);
  const target = process.platform === "win32" ? readFileSync(path, "utf8").trim() : path;
  return await new Promise((done) => {
    const sock = connect(target);
    let reply = "";
    sock.setEncoding("utf8");
    sock.setTimeout(10_000, () => sock.destroy());
    sock.on("connect", () => sock.write(`${line}\n`));
    sock.on("data", (text: string) => (reply += text));
    sock.on("error", () => done(""));
    sock.on("close", () => done(reply));
  });
}

/**
 * The server's live heap in bytes, from its endpoint's `heap 1` line. `NaN` when no endpoint answers. A
 * reading beside a pass of the compile check counts bytes the pass frees, so it is taken again, for at
 * most `HEAP_BOUND_MS`.
 */
async function liveHeap(data: string): Promise<number> {
  const until = performance.now() + HEAP_BOUND_MS;
  let reply = await endpointLine(data, "heap 1");
  while (reply.includes('"passing":true') && performance.now() < until) reply = await endpointLine(data, "heap 1");
  return Number(/"live":(-?\d+)/.exec(reply)?.[1] ?? NaN);
}

/** The bytes of code the server's mapped units have, and how many units, from its endpoint's `heap 1` line. */
async function liveCode(data: string): Promise<{ code: number; units: string; compiling: string }> {
  const reply = await endpointLine(data, "heap 1");
  return {
    code: Number(/"code":(\d+)/.exec(reply)?.[1] ?? NaN),
    units: /"units":(\d+)/.exec(reply)?.[1] ?? "?",
    compiling: /"compiling":(\d+)/.exec(reply)?.[1] ?? "0",
  };
}

/** Waits until the server runs no compile, from its endpoint's `heap 1` line, for at most `HEAP_BOUND_MS`. */
async function noCompile(data: string): Promise<void> {
  const until = performance.now() + HEAP_BOUND_MS;
  while (performance.now() < until) {
    const compiling = /"compiling":(\d+)/.exec(await endpointLine(data, "heap 1"))?.[1];
    if (compiling === undefined || compiling === "0") return;
    await Bun.sleep(HEAP_STEADY_MS);
  }
}

/**
 * Waits until the app's every-minute scheduled jobs have run once, when its configuration has one, so
 * the sample at `--warm` counts what their first run keeps. A job's first run compiles its script on a
 * core, and the core keeps that heap until it rests: about 60 MB on a core of `--app registry`. The
 * first run comes at the first full minute after the server answered, so with no wait it fell before
 * round `--warm` in some runs and after it in others, and the growth per reload read the one step as
 * growth. The wait is at most a minute, once per run.
 */
async function firstScheduledRun(dir: string, config: string | null, server: Server): Promise<void> {
  const path = config === null ? "" : join(dir, config);
  const text = path !== "" && existsSync(path) ? readFileSync(path, "utf8") : "";
  if (!/^cron\s*=\s*"\* \* \* \* \*"/m.test(text) || Number.isNaN(server.ready)) return;
  const fire = Math.ceil((server.ready + 1) / 60_000) * 60_000;
  const left = fire + 1_000 - Date.now();
  if (left > 0) {
    console.log(`       waiting ${(left / 1000).toFixed(0)} s for the scheduled jobs' first run`);
    await Bun.sleep(left);
  }
  await noCompile(join(dir, ".data"));
}

/** How many passes of the server's compile check freed state and ended their last collect, from `heap 1`. `NaN` when the reply has no count. */
async function idlePasses(data: string): Promise<number> {
  return Number(/"rests":(\d+)/.exec(await endpointLine(data, "heap 1"))?.[1] ?? NaN);
}

/**
 * Waits until the compile check ended a pass after `before`, for at most `HEAP_BOUND_MS`, so the rest is read
 * after the long idle freed its state and every thread collected, and not between the collects. Returns
 * whether it ended one.
 */
async function idlePassEnded(data: string, before: number): Promise<boolean> {
  if (Number.isNaN(before)) return false;
  const until = performance.now() + HEAP_BOUND_MS;
  while (performance.now() < until) {
    if ((await idlePasses(data)) > before) return true;
    await Bun.sleep(HEAP_STEADY_MS);
  }
  return false;
}

/** How many times a rest moves the idle clock before it reads the server with a unit still mapped. */
const REST_TRIES = 5;

/** The server's long idle, in seconds (`LONG_IDLE` in `nvs_host::quiet`), which a rest skips. */
const LONG_IDLE_SECONDS = 600;

/**
 * Moves the server's idle clock past the long idle with its endpoint's `idle 1 600` line, so every core
 * rests and the compile check frees what the long idle frees. A core that ended a turn of work as the
 * clock moved starts its quiet clock at the moved time, so the line is sent once more when a core did
 * not rest. Returns the last reply's `resting/cores`.
 */
async function longIdle(data: string): Promise<string> {
  let figures = "no reply";
  for (let tries = 0; tries < 2; tries++) {
    const reply = await endpointLine(data, `idle 1 ${LONG_IDLE_SECONDS}`);
    const cores = /"cores":(\d+)/.exec(reply)?.[1];
    const resting = /"resting":(\d+)/.exec(reply)?.[1];
    if (cores === undefined || resting === undefined) return figures;
    figures = `${resting}/${cores}`;
    if (resting === cores) break;
  }
  return figures;
}

/** The server's live heap once two readings `HEAP_STEADY_MS` apart are equal, or the last reading after `HEAP_BOUND_MS`. */
async function restingHeap(data: string): Promise<number> {
  const until = performance.now() + HEAP_BOUND_MS;
  let last = await liveHeap(data);
  while (performance.now() < until) {
    await Bun.sleep(HEAP_STEADY_MS);
    const now = await liveHeap(data);
    if (now === last) return now;
    last = now;
  }
  return last;
}

/** The route the burst phase's edits add to the edited class, and the answer that names edit `n`. */
const BURST_PATH = "/c1/burst";
const burstAnswer = (n: number) => `{"edit":${n}}`;

/** The edited file with a route at `BURST_PATH` whose answer names edit `n`. */
function withBurstRoute(app: App, src: string, n: number): string {
  const route =
    `\n    #[Route(path: '${BURST_PATH}', method: Method::Get)]\n    #[Access(allow: Visitor::Anyone)]\n` +
    `    public static function burst(): void\n    {\n        Response::sendJson({ edit: ${n} });\n    }\n`;
  return src.replace(app.cls, `$1${route}`);
}

/** The route the deploy phase adds to `C1`'s class, which answers the eight versions. */
const DEPLOY_PATH = "/c1/deploy";

/** The eight copies a deploy writes a version into, spread over `copies` copies. */
function releaseCopies(copies: number): number[] {
  return Array.from({ length: 8 }, (_, i) => 1 + Math.round((i * (copies - 1)) / 7));
}

/** The file of copy `k` that holds the version, under the app's folder `root`. */
const releaseFile = (root: string, k: number) => join(root, "src", `C${k}`, `Release${k}.nvs`);

/** The text of copy `k`'s version file at version `v`. */
const releaseText = (k: number, v: number) =>
  `<?nvs\nnamespace App\\C${k};\n\n// The version of this release.\nfinal class Release${k}\n{\n    public const int VERSION = ${v};\n}\n`;

/** Writes version 0 into the eight files, and the route that answers them into `C1`'s class. */
function prepareDeploys(app: App, root: string, copies: number): void {
  const ks = releaseCopies(copies);
  for (const k of ks) writeFileSync(releaseFile(root, k), releaseText(k, 0));
  const file = join(root, app.edited);
  const uses = ks.filter((k) => k !== 1).map((k) => `use App\\C${k}\\Release${k};`).join("\n");
  const versions = ks.map((k) => `Release${k}::VERSION`).join(", ");
  const route =
    `\n    #[Route(path: '${DEPLOY_PATH}', method: Method::Get)]\n    #[Access(allow: Visitor::Anyone)]\n` +
    `    public static function deploy(): void\n    {\n        Response::sendJson({ versions: [${versions}] });\n    }\n`;
  const text = readFileSync(file, "utf8")
    .replace("namespace App\\C1;\n", `namespace App\\C1;\n\n${uses}\n`)
    .replace(app.cls, `$1${route}`);
  writeFileSync(file, text);
}

/** Points the link `link` at `target`: by a rename on Unix, and by removing and making a junction on Windows. */
function relink(target: string, link: string): void {
  if (process.platform === "win32") {
    unlinkSync(link);
    symlinkSync(target, link, "junction");
  } else {
    symlinkSync(target, `${link}.next`, "dir");
    renameSync(`${link}.next`, link);
  }
}

/** Production's `settle`, which an in-place deploy pauses half of between two files. */
const SETTLE_MS = 1000;

/** How long a deploy may take to reach an answer before the run fails. */
const LIVE_MS = 60_000;

/** The deploy phase: `--deploys` deploys under load, each live before the next starts. */
async function deployPhase(server: Server, dir: string, first: string, a: Args): Promise<boolean> {
  const ks = releaseCopies(a.copies);
  const link = join(dir, "current");
  let root = first;
  const seen = { answers: 0, mixed: 0, bad: 0, firstBad: "", newest: -1, perVersion: new Map<number, number>() };
  let running = true;
  const worker = async () => {
    while (running) {
      try {
        const res = await fetch(server.base + DEPLOY_PATH, { signal: AbortSignal.timeout(30_000) });
        const body = await res.text();
        seen.answers++;
        const versions: unknown = res.status === 200 ? JSON.parse(body)?.versions : null;
        if (!Array.isArray(versions) || versions.length !== ks.length) {
          seen.bad++;
          seen.firstBad ||= `${res.status} ${body.slice(0, 200)}`;
          continue;
        }
        if (new Set(versions).size !== 1) {
          seen.mixed++;
          seen.firstBad ||= `mixed ${body}`;
          continue;
        }
        const v = Number(versions[0]);
        seen.perVersion.set(v, (seen.perVersion.get(v) ?? 0) + 1);
        seen.newest = Math.max(seen.newest, v);
      } catch (e) {
        seen.bad++;
        seen.firstBad ||= `error ${String(e).slice(0, 80)}`;
        await Bun.sleep(5);
      }
    }
  };
  const tasks = Array.from({ length: 4 }, worker);
  let live = true;
  for (let d = 1; d <= a.deploys && live; d++) {
    const linked = d % 2 === 0;
    if (linked) {
      const next = join(dir, "releases", `r${d}`);
      cpSync(root, next, { recursive: true });
      for (const k of ks) writeFileSync(releaseFile(next, k), releaseText(k, d));
      relink(next, link);
      root = next;
    } else {
      for (const [i, k] of ks.entries()) {
        if (i > 0) await Bun.sleep(SETTLE_MS / 2);
        writeFileSync(releaseFile(root, k), releaseText(k, d));
      }
    }
    const started = performance.now();
    while (seen.newest < d && performance.now() - started < LIVE_MS) await Bun.sleep(50);
    live = seen.newest >= d;
    const took = live ? `live after ${(performance.now() - started).toFixed(0)} ms` : `not live within ${LIVE_MS} ms`;
    console.log(`  deploy ${String(d).padStart(3)} (${linked ? "link switch" : "in place"}): ${took}; ${seen.answers} answers, ${seen.mixed} mixed, ${seen.bad} not 200`);
  }
  running = false;
  await Promise.all(tasks);
  const counts = [...seen.perVersion.entries()].map(([v, n]) => `v${v} ${n}`).join(", ");
  console.log(`total: ${seen.answers} answers (${counts}), ${seen.mixed} named two versions, ${seen.bad} were not a 200`);
  if (seen.firstBad) console.error(`nv serve-mem: the first wrong answer: ${seen.firstBad}`);
  return live && seen.mixed === 0 && seen.bad === 0;
}

/** Ten ways to break the file: type errors, unknown names and syntax errors. */
const BROKEN = [
  (n: number) => `return 'text${n}';`,
  (n: number) => `return $missing${n};`,
  (n: number) => `return 1 +;`,
  (n: number) => `return Nope${n}::x();`,
  (n: number) => `int $a = ${n} return $a;`,
  (n: number) => `return Core\\Str::length(${n});`,
  (n: number) => `return $this->x${n};`,
  (n: number) => `string $s = ${n}; return $s;`,
  (n: number) => `return Core\\Arr::nope${n}([]);`,
  (n: number) => `return [${n}];`,
];

interface Args {
  app: string;
  fails: number;
  oks: number;
  wait: number;
  load: number;
  edits: number;
  every: number;
  memory: string;
  mode: string;
  reloads: number;
  edit: "method" | "body" | "comment";
  copies: number;
  /** The timed rounds of the served phase, after its warm round. */
  served: number;
  /** Whether each served round also runs `nvs reload` right after its save. */
  reloadOnSave: boolean;
  /** The median of the served rounds that fails the run, in ms. */
  maxServed: number;
  /** The rounds of the after-idle phase. */
  afterIdle: number;
  /** The median of the after-idle rounds that fails the run, in ms. */
  maxFirst: number;
  /** Whether the server prints its step times, and the run prints each step's median. */
  steps: boolean;
  bursts: number;
  burstEdits: number;
  /** Whether the burst phase samples the server at rest after every burst. */
  rest: boolean;
  /** The private bytes' trend over the rests (`restTrend`) that prints a warning, in MB. */
  warnTrend: number;
  /** The private bytes' trend over the rests (`restTrend`) that fails the run, in MB. */
  maxTrend: number;
  /** The live heap's trend over the rests (`liveTrend`) that fails the run, in bytes. */
  maxLiveTrend: number;
  /** With `--blocks`, the sizes whose blocks keep a backtrace, comma-separated; "" without it. */
  blocks: string;
  deploys: number;
  warm: number;
  maxGrowth: number;
  maxRise: number;
  exe: string;
  incremental: string;
  workers: number;
}

export function parse(args: string[]): Args | string {
  const out: Args = {
    app: "html",
    fails: 0,
    oks: 0,
    wait: 6,
    load: 0,
    edits: 20,
    every: 1500,
    memory: "",
    mode: "",
    reloads: 0,
    edit: "method",
    copies: 0,
    served: 0,
    reloadOnSave: false,
    maxServed: NaN,
    afterIdle: 0,
    maxFirst: NaN,
    steps: false,
    bursts: 0,
    burstEdits: 5,
    rest: false,
    warnTrend: NaN,
    maxTrend: NaN,
    maxLiveTrend: NaN,
    blocks: "",
    deploys: 0,
    warm: 0,
    maxGrowth: NaN,
    maxRise: NaN,
    exe: "",
    incremental: "",
    workers: 0,
  };
  for (let i = 0; i < args.length; i++) {
    const arg = args[i]!;
    const key = arg.replace(/^--/, "").replace(/-(\w)/g, (_, c: string) => c.toUpperCase());
    if (!arg.startsWith("--") || !(key in out)) return `unknown argument ${arg}`;
    if (key === "rest" || key === "reloadOnSave" || key === "steps") {
      if (key === "rest") out.rest = true;
      else if (key === "steps") out.steps = true;
      else out.reloadOnSave = true;
      continue;
    }
    const value = args[++i];
    if (value === undefined) return `${arg} needs a value`;
    if (key === "app") {
      if (!(value in APPS) || value === "copies") return "--app is html or registry";
      out.app = value;
    } else if (key === "memory") {
      if (!/^\d+[KMG]?$/.test(value)) return "--memory needs a size such as 1G";
      out.memory = value;
    } else if (key === "mode") {
      if (value !== "development" && value !== "production") return "--mode is development or production";
      out.mode = value;
    } else if (key === "exe") {
      out.exe = value;
    } else if (key === "blocks") {
      if (!/^\d+(,\d+)*$/.test(value)) return "--blocks needs sizes in bytes, such as 2984,544 or 0";
      out.blocks = value;
    } else if (key === "incremental") {
      if (value !== "true" && value !== "false") return "--incremental is true or false";
      out.incremental = value;
    } else if (key === "edit") {
      if (value !== "method" && value !== "body" && value !== "comment") return "--edit is method, body or comment";
      out.edit = value;
    } else {
      const n = Number(value);
      if (!Number.isFinite(n) || n < 0) return `${arg} needs a number`;
      (out as unknown as Record<string, number>)[key] = n;
    }
  }
  const timed = out.served + out.afterIdle;
  if (out.fails === 0 && out.oks === 0 && out.load === 0 && out.reloads === 0 && out.bursts === 0 && out.deploys === 0 && timed === 0) {
    return "nothing to do: give --fails, --oks, --reloads, --bursts, --deploys, --load, --served or --after-idle";
  }
  if (timed > 0) {
    if (out.copies === 0) return "--served and --after-idle need --copies, whose edited class has the ready path's method";
    if (out.fails + out.oks + out.load + out.reloads + out.bursts + out.deploys > 0) return "--served and --after-idle run without the other phases";
  }
  if (out.served > 0 && out.edit === "method") return "--served needs --edit body or --edit comment, which change the ready path's answer";
  if (out.edit === "comment" && out.served === 0) return "--edit comment needs --served";
  if (out.reloadOnSave && out.served === 0) return "--reload-on-save needs --served";
  if (!Number.isNaN(out.maxServed) && out.served === 0) return "--max-served needs --served";
  if (!Number.isNaN(out.maxFirst) && out.afterIdle === 0) return "--max-first needs --after-idle";
  if (out.steps && timed === 0) return "--steps needs --served or --after-idle";
  if (out.deploys > 0) {
    if (out.copies < 8) return "--deploys needs --copies 8 or more, for its eight version files";
    if (out.mode !== "production") return "--deploys measures a production server; give --mode production";
    if (out.fails + out.oks + out.load + out.reloads + out.bursts > 0) return "--deploys runs alone";
  }
  if (out.copies > 0) {
    if (args.includes("--app")) return "--copies writes its own app, so it takes no --app";
    out.app = "copies";
  }
  if (out.bursts > 0 && out.copies === 0) return "--bursts needs --copies, whose edited class has a route to add";
  if (out.bursts > 0 && out.reloads > 0) return "--bursts and --reloads are two measurements; give one";
  if (out.burstEdits < 1) return "--burst-edits needs at least 1";
  if (out.rest && out.bursts === 0) return "--rest needs --bursts";
  if (out.blocks !== "" && !out.rest) return "--blocks needs --rest";
  const trendBounded = !Number.isNaN(out.warnTrend) || !Number.isNaN(out.maxTrend) || !Number.isNaN(out.maxLiveTrend);
  if (trendBounded && (!out.rest || out.bursts < 2)) return "--warn-trend, --max-trend and --max-live-trend need --rest and --bursts 2 or more";
  if (out.memory && APPS[out.app]!.config) return "--memory needs an app with no configuration file of its own";
  const rounds = out.reloads + out.bursts;
  if (rounds > 0 && out.warm >= rounds) return "--warm must be below --reloads or --bursts";
  if ((!Number.isNaN(out.maxGrowth) || !Number.isNaN(out.maxRise)) && rounds === 0) {
    return "--max-growth and --max-rise need --reloads or --bursts";
  }
  return out;
}

/** A port nothing listens on now. */
export async function freePort(): Promise<number> {
  return await new Promise((done, fail) => {
    const s = createServer();
    s.once("error", fail);
    s.listen(0, "127.0.0.1", () => {
      const addr = s.address();
      const port = typeof addr === "object" && addr ? addr.port : 0;
      s.close(() => done(port));
    });
  });
}

/** The server's thread count, which falls when a thread ends. */
function threads(pid: number): number {
  if (process.platform === "win32") {
    const r = spawnSync("powershell.exe", ["-NoProfile", "-Command", `(Get-Process -Id ${pid}).Threads.Count`], { encoding: "utf8" });
    return Number(r.stdout.trim());
  }
  if (process.platform === "linux") {
    const status = readFileSync(`/proc/${pid}/status`, "utf8");
    return Number(status.match(/Threads:\s+(\d+)/)?.[1] ?? NaN);
  }
  return NaN;
}

/** The server's threads by name on Linux, as `name×count`, so a step in memory can be matched to the threads that came with it. */
function threadNames(pid: number): string {
  if (process.platform !== "linux") return "";
  // Each name's thread count and the CPU seconds of each of its threads, largest first, so a thread
  // that did a compile's work stands out from its idle siblings.
  const seen = new Map<string, number[]>();
  for (const tid of readdirSync(`/proc/${pid}/task`)) {
    try {
      const name = readFileSync(`/proc/${pid}/task/${tid}/comm`, "utf8").trim();
      // `stat`'s fields after the parenthesised name: utime and stime are the 12th and 13th, in ticks of 1/100 s.
      const rest = readFileSync(`/proc/${pid}/task/${tid}/stat`, "utf8").split(") ")[1]!.split(" ");
      const cpu = (Number(rest[11]) + Number(rest[12])) / 100;
      seen.set(name, [...(seen.get(name) ?? []), cpu]);
    } catch {
      // The thread ended between the listing and the read.
    }
  }
  return [...seen]
    .sort(([a], [b]) => a.localeCompare(b))
    .map(([n, cpus]) => `${n}×${cpus.length} (${cpus.sort((x, y) => y - x).map((c) => c.toFixed(1)).join(",")}s)`)
    .join(" ");
}

/**
 * The server's resident anonymous memory on Linux by who mapped it: mimalloc's own regions, glibc's
 * `[heap]`, and every other anonymous mapping (glibc's thread arenas, which C libraries such as SQLite
 * use, and thread stacks).
 */
function residentByKind(pid: number): string {
  if (process.platform !== "linux") return "";
  const kb = { mimalloc: 0, heap: 0, other: 0 };
  let kind: keyof typeof kb | null = null;
  for (const line of readFileSync(`/proc/${pid}/smaps`, "utf8").split("\n")) {
    const head = /^[0-9a-f]+-[0-9a-f]+ \S+ \S+ \S+ (\d+)\s*(.*)$/.exec(line);
    if (head) {
      const [, inode, name] = head;
      kind = name === "[anon:mimalloc]" ? "mimalloc" : name === "[heap]" ? "heap" : inode === "0" && !name!.startsWith("[") ? "other" : null;
    } else if (kind && line.startsWith("Rss:")) {
      kb[kind] += Number(/(\d+)/.exec(line)![1]);
    }
  }
  return `mimalloc ${mb(kb.mimalloc * 1024)} MB, glibc heap ${mb(kb.heap * 1024)} MB, other anonymous ${mb(kb.other * 1024)} MB`;
}

/** One unnamed anonymous mapping of the server: its size, its permissions and its resident KiB. */
type Mapping = { size: number; perms: string; rss: number };

/** The server's unnamed anonymous mappings on Linux by start address, the `other anonymous` of `residentByKind`. */
function otherMappings(pid: number): Map<string, Mapping> {
  const out = new Map<string, Mapping>();
  if (process.platform !== "linux") return out;
  let current: Mapping | null = null;
  for (const line of readFileSync(`/proc/${pid}/smaps`, "utf8").split("\n")) {
    const head = /^([0-9a-f]+)-([0-9a-f]+) (\S+) \S+ \S+ (\d+)\s*(.*)$/.exec(line);
    if (head) {
      const [, start, end, perms, inode, name] = head;
      current = inode === "0" && name === "" ? { size: (parseInt(end!, 16) - parseInt(start!, 16)) / 1024, perms: perms!, rss: 0 } : null;
      if (current) out.set(start!, current);
    } else if (current && line.startsWith("Rss:")) {
      current.rss = Number(/(\d+)/.exec(line)![1]);
    }
  }
  return out;
}

/**
 * The unnamed anonymous mappings whose resident size moved by 64 KiB or more between two readings, one
 * line each. A thread stack is a mapping of the thread's stack size beside a guard page, and a glibc arena
 * is a mapping of up to 64 MB, so the size names the owner.
 */
function mappingSteps(before: Map<string, Mapping>, after: Map<string, Mapping>): string[] {
  const lines: string[] = [];
  for (const start of new Set([...before.keys(), ...after.keys()])) {
    const b = before.get(start);
    const a = after.get(start);
    const step = (a?.rss ?? 0) - (b?.rss ?? 0);
    if (Math.abs(step) < 64) continue;
    const m = (a ?? b)!;
    const state = b === undefined ? "new" : a === undefined ? "gone" : "moved";
    lines.push(`       mapping ${start} ${m.perms} ${m.size} KiB, ${state}: ${b?.rss ?? 0} -> ${a?.rss ?? 0} KiB resident`);
  }
  return lines;
}

/** The smallest mapping `largeMappings` counts. glibc reserves each of its arenas as a 64 MB mapping. */
const LARGE = 16 * 1048576;

/** Counts the private reservations of a Windows process, of `LARGE` bytes or more, by `VirtualQueryEx`. */
const WINDOWS_LARGE = `
Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
public static class NvLarge {
  [StructLayout(LayoutKind.Sequential)]
  public struct Mbi { public IntPtr Base; public IntPtr AllocBase; public uint AllocProtect; public ushort Partition; public IntPtr Size; public uint State; public uint Protect; public uint Type; }
  [DllImport("kernel32.dll")] static extern IntPtr OpenProcess(uint access, bool inherit, int pid);
  [DllImport("kernel32.dll")] static extern IntPtr VirtualQueryEx(IntPtr h, IntPtr addr, out Mbi m, IntPtr len);
  [DllImport("kernel32.dll")] static extern bool CloseHandle(IntPtr h);
  public static string Count(int pid, long min) {
    IntPtr h = OpenProcess(0x0400, false, pid);
    if (h == IntPtr.Zero) return "? ?";
    var sizes = new Dictionary<long, long>();
    long addr = 0;
    Mbi m;
    while (VirtualQueryEx(h, new IntPtr(addr), out m, new IntPtr(Marshal.SizeOf(typeof(Mbi)))) != IntPtr.Zero) {
      long size = m.Size.ToInt64();
      if (size <= 0) break;
      if (m.State != 0x10000 && m.Type == 0x20000) {
        long b = m.AllocBase.ToInt64();
        long s; sizes.TryGetValue(b, out s); sizes[b] = s + size;
      }
      addr = m.Base.ToInt64() + size;
    }
    CloseHandle(h);
    long n = 0, total = 0;
    foreach (var s in sizes.Values) if (s >= min) { n++; total += s; }
    return n + " " + total;
  }
}
'@
[NvLarge]::Count(PID, ${LARGE})`;

/** How many anonymous mappings of `LARGE` bytes or more the server has, and their total size. */
function largeMappings(pid: number): { count: number; bytes: number } {
  if (process.platform === "linux") {
    let count = 0;
    let bytes = 0;
    for (const line of readFileSync(`/proc/${pid}/maps`, "utf8").split("\n")) {
      // `start-end perms offset dev inode [path]`: an anonymous mapping has inode 0 and no path.
      const f = line.trim().split(/\s+/);
      if (f.length !== 5 || f[4] !== "0") continue;
      const [start, end] = f[0]!.split("-").map((h) => parseInt(h, 16));
      const size = end! - start!;
      if (size >= LARGE) {
        count++;
        bytes += size;
      }
    }
    return { count, bytes };
  }
  if (process.platform === "win32") {
    const script = WINDOWS_LARGE.replace("PID", String(pid));
    const r = spawnSync("powershell.exe", ["-NoProfile", "-Command", script], { encoding: "utf8" });
    const [count, bytes] = r.stdout.trim().split(/\s+/).map(Number);
    return { count: count ?? NaN, bytes: bytes ?? NaN };
  }
  return { count: NaN, bytes: NaN };
}

/**
 * Splits the committed private memory of a Windows process by `VirtualQueryEx`: what lies in reservations
 * of `LARGE` bytes or more (mimalloc's arenas), in reservations with a guard page (thread stacks), and in
 * every other reservation. Prints `large stacks other`, each in bytes, and how many stacks.
 */
const WINDOWS_COMMITTED = `
Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
public static class NvCommitted {
  [StructLayout(LayoutKind.Sequential)]
  public struct Mbi { public IntPtr Base; public IntPtr AllocBase; public uint AllocProtect; public ushort Partition; public IntPtr Size; public uint State; public uint Protect; public uint Type; }
  [DllImport("kernel32.dll")] static extern IntPtr OpenProcess(uint access, bool inherit, int pid);
  [DllImport("kernel32.dll")] static extern IntPtr VirtualQueryEx(IntPtr h, IntPtr addr, out Mbi m, IntPtr len);
  [DllImport("kernel32.dll")] static extern bool CloseHandle(IntPtr h);
  public static string Split(int pid, long min) {
    IntPtr h = OpenProcess(0x0400, false, pid);
    if (h == IntPtr.Zero) return "? ? ? ?";
    var reserved = new Dictionary<long, long>();
    var committed = new Dictionary<long, long>();
    var guarded = new HashSet<long>();
    long addr = 0;
    Mbi m;
    while (VirtualQueryEx(h, new IntPtr(addr), out m, new IntPtr(Marshal.SizeOf(typeof(Mbi)))) != IntPtr.Zero) {
      long size = m.Size.ToInt64();
      if (size <= 0) break;
      if (m.State != 0x10000 && m.Type == 0x20000) {
        long b = m.AllocBase.ToInt64();
        long r; reserved.TryGetValue(b, out r); reserved[b] = r + size;
        if (m.State == 0x1000) {
          long c; committed.TryGetValue(b, out c); committed[b] = c + size;
          if ((m.Protect & 0x100) != 0) guarded.Add(b);
        }
      }
      addr = m.Base.ToInt64() + size;
    }
    CloseHandle(h);
    long large = 0, stacks = 0, other = 0, n = 0;
    foreach (var e in committed) {
      if (reserved[e.Key] >= min) large += e.Value;
      else if (guarded.Contains(e.Key)) { stacks += e.Value; n++; }
      else other += e.Value;
    }
    return large + " " + stacks + " " + other + " " + n;
  }
}
'@
[NvCommitted]::Split(PID, ${LARGE})`;

/** On Windows, the committed private memory in mimalloc's arenas, in thread stacks and elsewhere, as one line. "" elsewhere. */
function committedSplit(pid: number): string {
  if (process.platform !== "win32") return "";
  const script = WINDOWS_COMMITTED.replace("PID", String(pid));
  const r = spawnSync("powershell.exe", ["-NoProfile", "-Command", script], { encoding: "utf8" });
  const [large, stacks, other, n] = r.stdout.trim().split(/\s+/).map(Number);
  return `committed: ${mb(large ?? NaN)} MB in large reservations, ${mb(stacks ?? NaN)} MB in ${n} stacks, ${mb(other ?? NaN)} MB elsewhere`;
}

const mb = (b: number) => (Number.isNaN(b) ? "?" : (b / 1048576).toFixed(1));

/** One `nvs serve` of the copy in `dir`, its data folder `dir/.data` and its output in `dir/server.log`. `bun nv work-matrix` runs it too. */
export class Server {
  readonly child: ChildProcess;
  readonly base: string;
  /** The last `jit_units=<n>` the server printed, if it prints one. */
  jitUnits: string = "-";
  /** The `mapped` count of the last `program reloaded` record, the compiled units the server maps. */
  mapped: string = "-";
  /** The `units` and `traces` counts of the last `program reloaded` record: the unit table's entries. */
  units: string = "-";
  traces: string = "-";
  /** The last record's `interner`, `settled` and `rebuilds`, as `size/settled/rebuilds`. */
  interner: string = "-";
  /** The wall clock in ms when the server first answered, which `firstScheduledRun` counts from. */
  ready = NaN;
  /** How many `program unloaded` records the server wrote, which the after-idle phase waits on. */
  unloaded = 0;
  constructor(exe: string, dir: string, app: Pick<App, "entry">, port: number, config: string | null) {
    const log = join(dir, "server.log");
    const data = join(dir, ".data");
    mkdirSync(data, { recursive: true });
    // `--probe` makes the endpoint answer the `idle 1` line a rest sends. A build from before the
    // flag existed does not start with it.
    const argv = ["serve", app.entry, "--listen", `127.0.0.1:${port}`, "--data", data, "--no-init", "--probe"];
    if (config) argv.push("--config", config);
    this.child = spawn(exe, argv, { cwd: dir, stdio: ["ignore", "pipe", "pipe"] });
    const read = (d: Buffer) => {
      appendFileSync(log, d);
      const m = [...d.toString().matchAll(/jit_units=(\d+)/g)].pop();
      if (m) this.jitUnits = m[1]!;
      const mapped = [...d.toString().matchAll(/"mapped":(\d+)/g)].pop();
      if (mapped) this.mapped = mapped[1]!;
      const units = [...d.toString().matchAll(/"units":(\d+)/g)].pop();
      if (units) this.units = units[1]!;
      const traces = [...d.toString().matchAll(/"traces":(\d+)/g)].pop();
      if (traces) this.traces = traces[1]!;
      const interner = [...d.toString().matchAll(/"interner":(\d+),"settled":(\d+),"rebuilds":(\d+)/g)].pop();
      if (interner) this.interner = `${interner[1]}/${interner[2]}/${interner[3]}`;
      this.unloaded += d.toString().split("program unloaded").length - 1;
    };
    this.child.stdout!.on("data", read);
    this.child.stderr!.on("data", read);
    this.base = `http://127.0.0.1:${port}`;
  }
  /** Waits until the server answers `path`, for at most two minutes. */
  async up(path: string): Promise<boolean> {
    const end = performance.now() + 120_000;
    while (performance.now() < end) {
      if (this.child.exitCode !== null) return false;
      try {
        await (await fetch(this.base + path, { signal: AbortSignal.timeout(30_000) })).arrayBuffer();
        this.ready = Date.now();
        return true;
      } catch {
        await Bun.sleep(200);
      }
    }
    return false;
  }
  async probe(path: string): Promise<string> {
    try {
      const res = await fetch(this.base + path, { headers: { connection: "close" }, keepalive: false, signal: AbortSignal.timeout(30_000) });
      return `${res.status} ${(await res.text()).length}B`;
    } catch (e) {
      return `error ${String(e).slice(0, 40)}`;
    }
  }
}

/** Adds a static method named after `n` to the app's class. */
function withMethod(app: App, src: string, n: number, body: string): string {
  return src.replace(app.cls, `$1\n    public static function edit${n}(): int\n    {\n        ${body}\n    }\n`);
}

async function memoryPhase(server: Server, app: App, file: string, original: string, a: Args): Promise<void> {
  let first = NaN;
  let prev = NaN;
  let n = 0;
  const pid = server.child.pid!;
  console.log(`step        answer        private MB   change   since start  threads  jit units`);
  const step = async (label: string) => {
    await Bun.sleep(a.wait * 1000);
    const priv = privateBytes(pid);
    if (Number.isNaN(first)) first = priv;
    const served = await server.probe(app.ready);
    const change = Number.isNaN(prev) ? 0 : priv - prev;
    console.log(
      `${label.padEnd(12)}${served.padEnd(14)}${mb(priv).padStart(10)}${(change >= 0 ? "+" : "") + mb(change)}`.padEnd(45) +
        `${mb(priv - first).padStart(10)}  ${String(threads(pid)).padStart(7)}  ${server.jitUnits}`,
    );
    prev = priv;
  };
  await step("baseline");
  for (let i = 0; i < a.fails; i++) {
    n++;
    writeFileSync(file, withMethod(app, original, n, BROKEN[i % BROKEN.length]!(n)));
    await step(`fail ${i + 1}`);
  }
  if (a.fails > 0) {
    writeFileSync(file, original);
    await step("fixed");
  }
  for (let i = 0; i < a.oks; i++) {
    n++;
    writeFileSync(file, withMethod(app, original, n, `return ${n};`));
    await step(`ok ${i + 1}`);
  }
  if (a.oks > 0) {
    writeFileSync(file, original);
    await step("restored");
  }
}

/** The copy's source after reload round `n`: a new method each round, or a new body of method `edit0`. */
function reloadEdit(app: App, original: string, kind: Args["edit"], n: number): string {
  return kind === "method" ? withMethod(app, original, n, `return ${n};`) : withMethod(app, original, 0, `return ${n};`);
}

/** The wall time of each reload round's `nvs reload`, in ms, in round order. */
const reloadMs: number[] = [];

/** One reload round: one edit, `nvs reload`, and three requests. False when the reload failed. */
async function reloadRound(exe: string, dir: string, reloadArgv: string[], server: Server, app: App, file: string, original: string, a: Args, n: number): Promise<boolean> {
  writeFileSync(file, reloadEdit(app, original, a.edit, n));
  const started = performance.now();
  const r = spawnSync(exe, reloadArgv, { cwd: dir, encoding: "utf8", timeout: 300_000 });
  reloadMs.push(performance.now() - started);
  if (r.status !== 0) {
    console.error(`nv serve-mem: \`nvs reload\` in round ${n} exited ${r.status ?? r.signal}:\n${r.stdout}${r.stderr}`);
    return false;
  }
  for (let i = 0; i < 3; i++) await server.probe(app.ready);
  return true;
}

/**
 * One burst: `--burst-edits` writes, each followed by an `nvs reload` that is started and not waited for,
 * then every reload awaited and the burst route requested. False when a reload failed or the answer
 * names an older edit than the burst's last.
 */
async function burstRound(exe: string, dir: string, reloadArgv: string[], server: Server, app: App, file: string, original: string, a: Args, round: number): Promise<boolean> {
  const reloads: { edit: number; started: number; done: Promise<{ code: number | null; out: string; ms: number }> }[] = [];
  let last = 0;
  for (let j = 1; j <= a.burstEdits; j++) {
    last = (round - 1) * a.burstEdits + j;
    writeFileSync(file, withBurstRoute(app, original, last));
    const started = performance.now();
    const child = Bun.spawn([exe, ...reloadArgv], { cwd: dir, stdout: "pipe", stderr: "pipe" });
    const done = (async () => {
      const [out, err, code] = await Promise.all([new Response(child.stdout).text(), new Response(child.stderr).text(), child.exited]);
      return { code, out: out + err, ms: performance.now() - started };
    })();
    reloads.push({ edit: last, started, done });
  }
  let ok = true;
  let lastMs = 0;
  for (const r of reloads) {
    const res = await r.done;
    if (res.code !== 0) {
      console.error(`nv serve-mem: \`nvs reload\` after edit ${r.edit} in burst ${round} exited ${res.code}:\n${res.out}`);
      ok = false;
    }
    lastMs = res.ms;
  }
  let answer: string;
  try {
    const res = await fetch(server.base + BURST_PATH, { headers: { connection: "close" }, signal: AbortSignal.timeout(30_000) });
    answer = `${res.status} ${(await res.text()).trim()}`;
  } catch (e) {
    answer = `error ${String(e).slice(0, 60)}`;
  }
  const want = `200 ${burstAnswer(last)}`;
  if (answer !== want) {
    console.error(`nv serve-mem: burst ${round} ended at edit ${last}, and ${BURST_PATH} answered \`${answer.slice(0, 120)}\``);
    ok = false;
  }
  console.log(`  burst ${String(round).padStart(3)}: edits ${last - a.burstEdits + 1}-${last}, the last reload took ${lastMs.toFixed(0)} ms`);
  return ok;
}

/** The reload or burst phase: `rounds` rounds, sampled before the first, every five rounds, at `--warm` and at the last. */
async function roundsPhase(exe: string, dir: string, config: string | null, server: Server, app: App, file: string, original: string, a: Args): Promise<boolean> {
  const pid = server.child.pid!;
  const reloadArgv = ["reload", "--data", join(dir, ".data")];
  if (config) reloadArgv.push("--config", config);
  const rounds = a.bursts > 0 ? a.bursts : a.reloads;
  const roundOf = a.bursts > 0 ? burstRound : reloadRound;
  const samples = new Map<number, number>();
  // The bounds read a second sample, taken once the server was quiet for `QUIET_MS`.
  const quiet = new Map<number, number>();
  // With `--rest`, the private bytes and the live heap at rest after each burst, which `--max-trend` bounds.
  const rests = new Map<number, { priv: number; live: number }>();
  // With `--blocks`, the dump of the last rest, which the next rest's dump is diffed against.
  let lastDump = "";
  // On Linux, the unnamed anonymous mappings at the last rest, which the next rest's are diffed against.
  let lastMappings: Map<string, Mapping> | null = null;
  let prev = NaN;
  console.log(`round  answer        private MB   change  since start  threads  large maps  large MB   data MB  mapped  units  traces  interner/settled/rebuilds`);
  const sample = async (round: number) => {
    const priv = privateBytes(pid);
    const served = await server.probe(app.ready);
    const first = samples.get(0) ?? priv;
    const change = Number.isNaN(prev) ? 0 : priv - prev;
    const large = largeMappings(pid);
    samples.set(round, priv);
    prev = priv;
    console.log(
      `${String(round).padStart(5)}  ${served.padEnd(12)}${mb(priv).padStart(11)}${((change >= 0 ? "+" : "") + mb(change)).padStart(9)}` +
        `${mb(priv - first).padStart(13)}${String(threads(pid)).padStart(9)}${String(large.count).padStart(12)}${mb(large.bytes).padStart(10)}` +
        `${mb(folderBytes(join(dir, ".data"))).padStart(10)}${server.mapped.padStart(8)}${server.units.padStart(7)}${server.traces.padStart(8)}  ${server.interner}`,
    );
    await Bun.sleep(QUIET_MS);
    const rest = privateBytes(pid);
    quiet.set(round, rest);
    console.log(`       after ${QUIET_MS / 1000} s quiet: ${mb(rest)} MB, ${mb(rest - (quiet.get(0) ?? rest))} since start`);
    if (a.rest) {
      // A scheduled job that fires during the rest compiles its program and runs, so the rest waits for
      // every compile to end and is taken again until no unit is mapped and no core ran work during the
      // reading, and the reading is not of a fire.
      let resting = "";
      let live = NaN;
      let passed = false;
      for (let tries = 0; tries < REST_TRIES; tries++) {
        await noCompile(join(dir, ".data"));
        const before = await idlePasses(join(dir, ".data"));
        resting = await longIdle(join(dir, ".data"));
        passed = await idlePassEnded(join(dir, ".data"), before);
        live = await restingHeap(join(dir, ".data"));
        const after = await liveCode(join(dir, ".data"));
        if (after.units !== "0" || after.compiling !== "0") continue;
        // A job that fired during the reading runs on a core and the blocking pool, and holds its state with
        // no compile and no unit counted. A core that ran it does not rest at a second skip.
        const still = await longIdle(join(dir, ".data"));
        const [rested, cores] = still.split("/");
        if (rested === cores && (await liveHeap(join(dir, ".data"))) === live) break;
      }
      const priv = privateBytes(pid);
      const first = rests.get(1) ?? { priv, live };
      rests.set(round, { priv, live });
      const since = round >= 1 ? `, ${mb(priv - first.priv)} MB and ${live - first.live} live bytes since burst 1` : "";
      const code = await liveCode(join(dir, ".data"));
      console.log(`       at rest: ${mb(priv)} MB private, ${mb(live)} MB live, ${mb(code.code)} MB code in ${code.units} units${since}; ${resting} cores rest${passed ? "" : ", no long-idle pass seen"}`);
      // Where the resting private bytes are, so a trend can be traced to the heap, the stacks or neither.
      const split = process.platform === "linux" ? `resident: ${residentByKind(pid)}` : committedSplit(pid);
      if (split !== "") console.log(`       ${split}`);
      if (process.platform === "linux") {
        const mappings = otherMappings(pid);
        if (lastMappings !== null) for (const line of mappingSteps(lastMappings, mappings)) console.log(line);
        lastMappings = mappings;
      }
      if (a.blocks !== "") {
        const reply = await endpointLine(join(dir, ".data"), "blocks 1");
        const path = /"path":"((?:[^"\\]|\\.)*)"/.exec(reply)?.[1];
        if (path === undefined) console.log(`       blocks: no dump (${reply.trim() || "no reply"})`);
        else {
          const dump = JSON.parse(`"${path}"`) as string;
          if (lastDump !== "") for (const line of blockLines(lastDump, dump)) console.log(line);
          lastDump = dump;
        }
      }
    }
  };
  await sample(0);
  // On Linux, which threads exist and who mapped the resident memory, so a step can be traced.
  const describe = (round: number) => {
    const names = threadNames(pid);
    if (names) console.log(`  round ${round} threads: ${names}\n  round ${round} resident: ${residentByKind(pid)}`);
  };
  describe(0);
  let lastThreads = threads(pid);
  let roundsOk = true;
  for (let n = 1; n <= rounds; n++) {
    if (!(await roundOf(exe, dir, reloadArgv, server, app, file, original, a, n))) {
      // A failed reload ends the phase; a burst that served an older edit is counted and the bursts go on.
      if (a.bursts === 0) return false;
      roundsOk = false;
    }
    if (n === a.warm) await firstScheduledRun(dir, config, server);
    if (n % 5 === 0 || n === a.warm || n === rounds || a.rest) await sample(n);
    // A new thread is described in the round it appears, because a step in memory has followed one.
    const now = threads(pid);
    if (n === a.warm || n === rounds || now !== lastThreads) describe(n);
    lastThreads = now;
  }
  const bounded = quiet;
  const from = bounded.get(a.warm)!;
  const to = bounded.get(rounds)!;
  const growth = (to - from) / (rounds - a.warm);
  const rise = to - bounded.get(0)!;
  const bound = Number.isNaN(a.maxGrowth) ? "" : `, bound ${a.maxGrowth} MB`;
  const riseBound = Number.isNaN(a.maxRise) ? "" : `, bound ${a.maxRise} MB`;
  const unit = a.bursts > 0 ? "burst" : "reload";
  console.log(`growth per ${unit} after round ${a.warm}: ${(growth / 1048576).toFixed(2)} MB${bound}`);
  console.log(`rise from the start to round ${rounds}: ${mb(rise)} MB${riseBound}`);
  if (reloadMs.length > 1) {
    const later = reloadMs.slice(1).sort((x, y) => x - y);
    const median = later[Math.floor(later.length / 2)]!;
    console.log(`reload wall time: round 1 ${reloadMs[0]!.toFixed(0)} ms, then median ${median.toFixed(0)} ms and max ${later.at(-1)!.toFixed(0)} ms`);
  }
  if (!roundsOk) console.log("a burst failed: see the lines above");
  const growthOk = Number.isNaN(a.maxGrowth) || growth / 1048576 <= a.maxGrowth;
  const riseOk = Number.isNaN(a.maxRise) || rise / 1048576 <= a.maxRise;
  let trendOk = true;
  if (a.rest && rounds > 1) {
    const { mb: trend, label } = restTrend(rests, rounds);
    const live = liveTrend(rests, rounds);
    const first = rests.get(1)!;
    const last = rests.get(rounds)!;
    const bounds = [Number.isNaN(a.warnTrend) ? "" : `warning at ${a.warnTrend} MB`, Number.isNaN(a.maxTrend) ? "" : `bound ${a.maxTrend} MB`].filter((x) => x !== "");
    console.log(`trend of the resting private bytes, ${label}: ${trend.toFixed(2)} MB${bounds.length > 0 ? `, ${bounds.join(", ")}` : ""}`);
    console.log(`trend of the resting live heap, ${live.label}: ${live.bytes} bytes${Number.isNaN(a.maxLiveTrend) ? "" : `, bound ${a.maxLiveTrend} bytes`}`);
    console.log(`the resting live heap from burst 1 to burst ${rounds}: ${last.live - first.live} bytes`);
    if (!Number.isNaN(a.warnTrend) && trend > a.warnTrend) {
      console.log(`warning: the private bytes' trend is above --warn-trend ${a.warnTrend}; the live heap's trend says whether it is a leak`);
    }
    const liveOk = Number.isNaN(a.maxLiveTrend) || live.bytes <= a.maxLiveTrend;
    if (!liveOk) console.log(`the live heap's trend is above --max-live-trend ${a.maxLiveTrend}`);
    trendOk = (Number.isNaN(a.maxTrend) || trend <= a.maxTrend) && liveOk;
  }
  return roundsOk && growthOk && riseOk && trendOk;
}

/** One connection that is certainly kept alive: a raw socket, one request at a time. */
function rawClient(port: number) {
  const sock = connect(port, "127.0.0.1");
  let buf = "";
  let waiting: ((s: string) => void) | null = null;
  sock.on("data", (d) => {
    buf += d.toString("latin1");
    const head = buf.indexOf("\r\n\r\n");
    if (head < 0) return;
    // A chunked answer ends at its last, empty chunk.
    if (/transfer-encoding: chunked/i.test(buf.slice(0, head))) {
      const end = buf.indexOf("\r\n0\r\n\r\n", head);
      if (end < 0) return;
      const resp = buf.slice(0, end + 7);
      buf = buf.slice(end + 7);
      waiting?.(resp);
      return;
    }
    const len = Number(buf.slice(0, head).match(/content-length: (\d+)/i)?.[1] ?? 0);
    if (buf.length >= head + 4 + len) {
      const resp = buf.slice(0, head + 4 + len);
      buf = buf.slice(head + 4 + len);
      waiting?.(resp);
    }
  });
  sock.on("error", () => waiting?.("ERROR"));
  sock.on("close", () => waiting?.("CLOSED"));
  return {
    ready: new Promise((r) => sock.on("connect", r)),
    get: (path: string) =>
      new Promise<string>((r) => {
        waiting = r;
        // The registry's configuration answers a host it does not serve with `421`.
        sock.write(`GET ${path} HTTP/1.1\r\nhost: 127.0.0.1:${port}\r\n\r\n`);
      }),
    close: () => sock.destroy(),
  };
}

/** The line of `App::policyPage` that sends the page, which a served edit writes its header above. */
const POLICY_LINE = "        App::html(PolicyPage::page());";

/**
 * The copy's source after served edit `n`: the header `x-serve-mem: n` above the line that sends the
 * policy page, and with `--edit comment` one comment line above it on every odd edit.
 */
export function servedEdit(original: string, kind: Args["edit"], n: number): string {
  const at = original.indexOf(POLICY_LINE);
  if (at < 0) throw new Error("the edited file has no `App::html(PolicyPage::page());` line");
  const comment = kind === "comment" && n % 2 === 1 ? `        // serve-mem edit ${n}\n` : "";
  return `${original.slice(0, at)}${comment}        Response::setHeader('x-serve-mem', '${n}');\n${original.slice(at)}`;
}

/** The milliseconds of a fixed scalar loop, the yardstick each timed attempt sits between. */
function yardstick(): number {
  const started = performance.now();
  let x = 0;
  for (let i = 0; i < 50_000_000; i++) x = (x * 31 + i) | 0;
  const ms = performance.now() - started;
  // The result is read, so the loop is not removed.
  return x === 0.5 ? NaN : ms;
}

/** `noisy` when the two yardstick readings differ by more than 25% of the faster one, `steady` otherwise. */
export function noiseLabel(before: number, after: number): string {
  return Math.abs(before - after) > 0.25 * Math.min(before, after) ? "noisy" : "steady";
}

function median(xs: number[]): number {
  const s = [...xs].sort((p, q) => p - q);
  const mid = Math.floor(s.length / 2);
  return s.length % 2 === 1 ? s[mid]! : (s[mid - 1]! + s[mid]!) / 2;
}

/** How long a round waits for its answer before the run fails. */
const ROUND_BOUND_MS = 60_000;

/**
 * Runs `attempt` up to three times, each between two yardstick readings, and judges the median of the
 * last against `bound` (`NaN` for none). False when the last median is past it.
 */
async function judged(what: string, bound: number, attempt: () => Promise<number[] | null>): Promise<boolean> {
  // The first reading also compiles the loop, so it is not compared.
  yardstick();
  for (let tries = 1; tries <= 3; tries++) {
    const before = yardstick();
    const times = await attempt();
    const after = yardstick();
    if (times === null) return false;
    const mid = median(times);
    const most = Math.max(...times);
    const ratio = (ms: number) => (ms / Math.min(before, after)).toFixed(2);
    console.log(
      `${what}: median ${mid.toFixed(1)} ms (${ratio(mid)} yardsticks), maximum ${most.toFixed(1)} ms; ` +
        `attempt ${tries} ${noiseLabel(before, after)}, yardstick ${before.toFixed(0)} and ${after.toFixed(0)} ms`,
    );
    if (Number.isNaN(bound) || mid <= bound) return true;
    if (tries < 3) console.log(`${what}: the median is past ${bound} ms, so it is measured again`);
    else console.error(`nv serve-mem: the median ${what} time ${mid.toFixed(1)} ms is past ${bound} ms on the last attempt`);
  }
  return false;
}

/** The served phase: `--served` saves, each timed to the first answer that carries it. */
async function servedPhase(exe: string, dir: string, config: string | null, port: number, file: string, original: string, a: Args): Promise<boolean> {
  const reloadArgv = ["reload", "--data", join(dir, ".data")];
  if (config) reloadArgv.push("--config", config);
  const client = rawClient(port);
  await client.ready;
  let edit = 0;
  const path = APPS.copies!.ready;
  const round = async (label: string): Promise<number | null> => {
    edit++;
    writeFileSync(file, servedEdit(original, a.edit, edit));
    const saved = performance.now();
    let replied = NaN;
    const reload = a.reloadOnSave
      ? new Promise<number | null>((done) => {
          const child = spawn(exe, reloadArgv, { cwd: dir, stdio: "ignore" });
          child.once("exit", (code) => {
            replied = performance.now() - saved;
            done(code);
          });
        })
      : Promise.resolve(0);
    const shows = new RegExp(`\\r\\nx-serve-mem: ${edit}\\r\\n`, "i");
    let answers = 0;
    let ms = NaN;
    let last = "";
    while (performance.now() - saved < ROUND_BOUND_MS) {
      const answer = await client.get(path);
      last = answer;
      answers++;
      if (answer === "ERROR" || answer === "CLOSED") {
        console.error(`nv serve-mem: the served connection ended in round ${label}: ${answer}`);
        return null;
      }
      if (shows.test(answer)) {
        ms = performance.now() - saved;
        break;
      }
    }
    const code = await reload;
    if (Number.isNaN(ms)) {
      console.error(`nv serve-mem: no answer showed edit ${edit} within ${ROUND_BOUND_MS} ms; the last answer's head:\n${last.split("\r\n\r\n")[0]}`);
      return null;
    }
    if (code !== 0) {
      console.error(`nv serve-mem: \`nvs reload\` in round ${label} exited ${code}`);
      return null;
    }
    const reply = a.reloadOnSave ? `  reload replied at ${replied.toFixed(1)} ms` : "";
    console.log(`round ${label.padStart(5)}: served at ${ms.toFixed(1).padStart(8)} ms after ${String(answers).padStart(4)} answers${reply}`);
    // The store writes and the watch set's update run after the swap, so the next save waits for them.
    await Bun.sleep(1000);
    return ms;
  };
  const how = a.reloadOnSave ? "with `nvs reload` on save" : "with the watcher alone";
  try {
    return await judged(`served (${a.edit} edit, ${how})`, a.maxServed, async () => {
      if ((await round("warm")) === null) return null;
      const times: number[] = [];
      for (let i = 1; i <= a.served; i++) {
        const ms = await round(String(i));
        if (ms === null) return null;
        times.push(ms);
      }
      return times;
    });
  } finally {
    client.close();
  }
}

/**
 * With `--steps`, the median of each step of the server's `steps:` and `round:` lines
 * (`crates/nvs-cli/src/steps.rs`), in milliseconds. The first `steps:` line is the boot's cold
 * compile, so it is left out.
 */
function printStepShares(log: string): void {
  const lines = existsSync(log) ? readFileSync(log, "utf8").split(/\r?\n/) : [];
  for (const kind of ["steps", "round"]) {
    let found = lines.filter((line) => line.startsWith(`${kind}: `));
    if (kind === "steps") found = found.slice(1);
    const times = new Map<string, number[]>();
    for (const line of found) {
      for (const [, step, ms] of line.matchAll(/ (\w+)=(\d+(?:\.\d+)?)(?= |$)/g)) {
        if (!times.has(step!)) times.set(step!, []);
        times.get(step!)!.push(Number(ms));
      }
    }
    const shares = [...times].map(([step, ms]) => `${step}=${median(ms).toFixed(1)}`).join(" ");
    console.log(`${kind} medians over ${found.length} line(s), ms: ${shares || "none"}`);
  }
}

/** The after-idle phase: `--after-idle` rounds of the idle unload, each followed by one timed request. */
async function afterIdlePhase(server: Server, dir: string, a: Args): Promise<boolean> {
  const data = join(dir, ".data");
  const path = APPS.copies!.ready;
  return await judged("first request after the idle unload", a.maxFirst, async () => {
    const times: number[] = [];
    for (let i = 1; i <= a.afterIdle; i++) {
      const before = server.unloaded;
      if ((await longIdle(data)) === "no reply") {
        console.error("nv serve-mem: the endpoint did not answer the `idle 1` line");
        return null;
      }
      const until = performance.now() + ROUND_BOUND_MS;
      while (server.unloaded === before && performance.now() < until) await Bun.sleep(50);
      if (server.unloaded === before) {
        console.error(`nv serve-mem: no \`program unloaded\` record within ${ROUND_BOUND_MS} ms of the idle line`);
        return null;
      }
      const started = performance.now();
      const answer = await server.probe(path);
      const ms = performance.now() - started;
      if (!answer.startsWith("200 ")) {
        console.error(`nv serve-mem: the first request after the unload answered ${answer}`);
        return null;
      }
      console.log(`round ${String(i).padStart(5)}: served at ${ms.toFixed(1).padStart(8)} ms`);
      times.push(ms);
    }
    return times;
  });
}

/** `toml` without its `[[schedule]]` tables, so no scheduled job compiles during a timed round. */
export function withoutSchedules(toml: string): string {
  const kept: string[] = [];
  let skipping = false;
  for (const line of toml.split("\n")) {
    if (line.startsWith("[")) skipping = line.startsWith("[[schedule]]");
    if (!skipping) kept.push(line);
  }
  return kept.join("\n");
}

interface Round {
  ok: number;
  e500: number;
  other: number;
  errors: number;
  version: string;
  firstBad: string;
}

async function loadPhase(server: Server, app: App, file: string, original: string, port: number, a: Args): Promise<boolean> {
  const rounds: Round[] = [];
  const fresh = (): Round => ({ ok: 0, e500: 0, other: 0, errors: 0, version: "-", firstBad: "" });
  let round = fresh();
  let running = true;
  const count = (status: number, body: string) => {
    if (status === 200) round.ok++;
    else {
      if (status === 500) round.e500++;
      else round.other++;
      if (!round.firstBad) round.firstBad = `${status} ${body.slice(0, 300).replace(/\s+/g, " ")}`;
    }
  };
  const worker = async () => {
    while (running) {
      try {
        const res = await fetch(server.base + app.ready, { signal: AbortSignal.timeout(10_000) });
        count(res.status, await res.text());
      } catch {
        round.errors++;
        await Bun.sleep(5);
      }
    }
  };
  const raw = rawClient(port);
  await raw.ready;
  const kept = async () => {
    while (running) {
      const resp = await Promise.race([raw.get(app.ready), Bun.sleep(10_000).then(() => "TIMEOUT")]);
      const status = Number(resp.slice(9, 12));
      if (!Number.isFinite(status) || status === 0) {
        round.errors++;
        if (!round.firstBad) round.firstBad = `keep-alive: ${resp.slice(0, 60)}`;
        return;
      }
      const head = resp.indexOf("\r\n\r\n");
      count(status, resp.slice(head + 4));
      round.version = status === 200 ? `v${resp.match(/Results v(\d+) for/)?.[1] ?? "0"}` : String(status);
    }
  };
  const tasks = [kept(), ...Array.from({ length: a.load }, worker)];
  console.log(`round  200s    500s  other  errors  keep-alive saw`);
  for (let e = 1; e <= a.edits; e++) {
    let src = withMethod(app, original, e, `return ${e};`);
    if (app.version) src = app.version(src, e);
    writeFileSync(file, src);
    await Bun.sleep(a.every);
    rounds.push(round);
    const r = round;
    round = fresh();
    console.log(`${String(e).padStart(5)}${String(r.ok).padStart(6)}${String(r.e500).padStart(8)}${String(r.other).padStart(7)}${String(r.errors).padStart(8)}  ${app.version ? r.version : "-"}`);
    if (r.firstBad) console.log(`       first: ${r.firstBad}`);
  }
  running = false;
  raw.close();
  await Promise.all(tasks);
  const bad = rounds.reduce((s, r) => s + r.e500 + r.other + r.errors, 0);
  const ok = rounds.reduce((s, r) => s + r.ok, 0);
  console.log(`total: ${ok} answered 200, ${bad} did not`);
  return bad === 0;
}

export async function run(args: string[]): Promise<number> {
  if (args.some((x) => x === "-h" || x === "--help")) {
    console.log(summary);
    return 0;
  }
  const onLinux = linuxArgs(args);
  const a = parse(onLinux ?? args);
  if (typeof a === "string") {
    console.error(`nv serve-mem: ${a}`);
    return 2;
  }
  if (onLinux !== null) return await runOnLinux("serve-mem", onLinux);
  // The path is resolved here, not in `parse`: with `--linux` it is a Linux path, read inside WSL.
  const exe = a.exe === "" ? releaseCli() : resolve(a.exe);
  // `--blocks` builds with the live-block table, which is in no default build.
  const build = a.blocks === "" ? RELEASE_ARGV : [...RELEASE_ARGV, "--features", "blocks"];
  if (a.exe === "" && process.platform !== "linux") {
    const r = await linked(exe, () => runProc(build, { timeoutMs: 60 * 60 * 1000, onLine: cargoLines("nv serve-mem") }), (r) => r.stderr);
    if (r.code !== 0) {
      const tail = r.stderr.trimEnd().split("\n").slice(-15).join("\n");
      console.error(`nv serve-mem: \`${build.join(" ")}\` failed (exit ${r.code}):\n${tail}`);
      return 1;
    }
  }
  if (!existsSync(exe)) {
    const fix = a.exe === "" ? "; run `bun nv relink --build` first" : "";
    console.error(`nv serve-mem: ${rel(exe)} does not exist${fix}`);
    return 1;
  }
  const app = APPS[a.app]!;
  const dir = join(WORK, a.app);
  const link = join(dir, "current");
  if (existsSync(link)) unlinkSync(link);
  rmSync(dir, { recursive: true, force: true });
  mkdirSync(dir, { recursive: true });
  if (a.blocks !== "") {
    // The server reads both when it starts, and the first dump starts the backtraces.
    process.env.NVS_BLOCKS_DIR = join(dir, "blocks");
    process.env.NVS_BLOCKS_TRACE = a.blocks;
    mkdirSync(join(dir, "blocks"), { recursive: true });
  }
  // The deploy phase serves the tree through the link `current`, so the app is written under `releases/r0`.
  const root = a.deploys > 0 ? join(dir, "releases", "r0") : dir;
  mkdirSync(root, { recursive: true });
  if (app.write) app.write(root, a.copies);
  else {
    for (const name of readdirSync(app.src)) {
      if (!app.skip.has(name)) cpSync(join(app.src, name), join(root, name), { recursive: true });
    }
  }
  if (a.deploys > 0) prepareDeploys(app, root, a.copies);
  const file = join(root, app.edited);
  const original = readFileSync(file, "utf8");
  // `--edit body` changes a method the copy starts with.
  if (a.reloads > 0 && a.edit === "body") writeFileSync(file, reloadEdit(app, original, "body", 0));
  // The served phase starts from edit 0, so its first save changes one line.
  if (a.served > 0) writeFileSync(file, servedEdit(original, a.edit, 0));
  const port = await freePort();
  let config = app.config;
  if (config && a.served + a.afterIdle > 0) {
    const path = join(root, config);
    writeFileSync(path, withoutSchedules(readFileSync(path, "utf8")));
  }
  if (a.memory) {
    config = "nvs.toml";
    writeFileSync(join(root, config), `[limits]\nmemory = "${a.memory}"\n`);
  }
  if (a.mode) {
    config = "nvs.toml";
    appendFileSync(join(root, config), `\n[mode]\ndefault = "${a.mode}"\n`);
  }
  if (a.incremental) {
    config ??= "nvs.toml";
    appendFileSync(join(root, config), `\n[opcache]\nincremental = ${a.incremental}\n`);
  }
  if (a.workers > 0) {
    config ??= "nvs.toml";
    // A key goes under the file's own `[server]` table where it has one: TOML has one table per name.
    const path = join(root, config);
    const text = existsSync(path) ? readFileSync(path, "utf8") : "";
    if (/^\[server\]\s*$/m.test(text)) writeFileSync(path, text.replace(/^\[server\]\s*$/m, `[server]\nworkers = ${a.workers}`));
    else appendFileSync(path, `\n[server]\nworkers = ${a.workers}\n`);
  }
  // The burst phase reads each `program reloaded` record's `mapped` count, which only the JSON log carries.
  if (a.bursts > 0) {
    config ??= "nvs.toml";
    appendFileSync(join(root, config), `\n[log]\nformat = "json"\n`);
  }
  let served = app;
  if (a.deploys > 0) {
    symlinkSync(root, link, process.platform === "win32" ? "junction" : "dir");
    served = { ...app, entry: `current/${app.entry}` };
    if (config) config = `current/${config}`;
  }
  if (a.steps) process.env.NOVIS_STEP_TIMES = "1";
  const server = new Server(exe, dir, served, port, config);
  let code = 0;
  try {
    if (!(await server.up(app.ready))) {
      console.error(`nv serve-mem: the server did not answer ${app.ready}; its output is in ${rel(join(dir, "server.log"))}`);
      return 1;
    }
    for (let i = 0; i < 20; i++) await server.probe(app.ready);
    if (a.fails > 0 || a.oks > 0) await memoryPhase(server, app, file, original, a);
    if (a.reloads > 0 || a.bursts > 0) {
      if (!(await roundsPhase(exe, dir, config, server, app, file, original, a))) code = 1;
      writeFileSync(file, original);
    }
    if (a.load > 0) {
      writeFileSync(file, original);
      if (!(await loadPhase(server, app, file, original, port, a))) code = 1;
    }
    if (a.deploys > 0 && !(await deployPhase(server, dir, root, a))) code = 1;
    if (a.served > 0 && !(await servedPhase(exe, dir, config, port, file, original, a))) code = 1;
    if (a.afterIdle > 0 && !(await afterIdlePhase(server, dir, a))) code = 1;
  } finally {
    server.child.kill();
    await new Promise((r) => (server.child.exitCode !== null ? r(null) : server.child.once("exit", r)));
    const log = join(dir, "server.log");
    if (existsSync(log)) cpSync(log, `${dir}.log`);
    if (a.steps) printStepShares(log);
    // The link goes first, so removing the folder never follows it.
    if (existsSync(link)) unlinkSync(link);
    rmSync(dir, { recursive: true, force: true });
  }
  return code;
}
