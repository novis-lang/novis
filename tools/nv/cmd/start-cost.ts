// `bun nv start-cost`: what one start of `nvs` costs, timed by command and counted by phase.
//
//     bun nv start-cost             25 runs of each command on each data folder
//     bun nv start-cost --runs 5    fewer runs, for a quick look
//
// The timings run `target/release/nvs` on a one-line program: `--version`, `ast`, `check` and `run`, each
// on a shared data folder that earlier runs have warmed and on a fresh one made for that run alone. The
// runs interleave, one of each shape in turn, so a burst of load lands on every shape alike. It prints
// the median and the spread of each. Then it builds the pipeline's debug `nvs` (`lib/covws.ts`), runs its
// `check --count` and `run --count` once each, and prints their `phases:` lines as a table: each start phase's allocations, bytes and file work
// (`crates/nvs-cli/src/phases.rs`). The counts are the figures that decide, since they are the same on
// every machine; the times are a note (`rule:testing/perf-two-mechanisms`).
//
// Everything it writes is under `.agent-tmp/start-cost/`, and each fresh data folder is deleted after
// its run. Build the release binary first with `bun nv relink --build`.
//
//     bun nv start-cost --floor     what a start costs before `main` runs, on Linux in WSL
//
// `--floor` measures the part of a start the binary's size costs. It syncs the WSL copy of the tree
// (`accept/mirror.ts`), builds a release `nvs` and `nvs-serve-probe` there into `linux-test`'s target
// directory, and runs `nvs --version` and `nvs-serve-probe --help` under `/usr/bin/time`, interleaved.
// The probe is the smallest release binary of the workspace that links `std`, and it has no `--version`,
// so its clap help is the comparison: each parses its arguments, prints a few lines and exits. It
// prints each binary's size and the median clock, minor and major page faults of each. The faults are
// counted by the kernel, so they are the figures that decide; the clock is a note. Windows only, like
// `linux-test`.
//
//     bun nv start-cost --large     every command on the large program, warm and after an edit
//
// `--large` copies the large template (`crates/nvs-cli/tests/fixtures/large/Shop`) K = 100 times as
// `Shop1` to `Shop100`, beside the entry script `crates/nvs-cli/tests/large/mod.rs` writes, under
// `.agent-tmp/start-cost/large/`. It times a release `nvs run` of it on a fresh data folder, which
// checks the whole program and writes its manifest, and on a shared warmed one, which reads the
// manifest and checks no file. The runs interleave, and it prints the median and spread of each.
// Then it times each command of the sweep (`sweepCommands`, the ones `tests/start_cost.rs` bounds),
// warm and after a body edit to one file, interleaved. Beside each median it prints the `work:` line
// one debug run of that command printed under `NOVIS_COUNT_WORK`: the files every thread read,
// listed, parsed and type-checked.
//
// What it spends: about a minute at 25 runs, on one core at a time. `--floor`'s first build in a cold
// target directory takes tens of minutes; each one after it relinks the crates that changed.
// `--large` writes about 2,100 files once, and each cold run fills a data folder it then deletes.

import { existsSync, mkdirSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { mirrorPath, q, syncMirror, wslPath } from "../accept/mirror.ts";
import { buildCovws } from "../lib/covws.ts";
import { ROOT, rel } from "../lib/paths.ts";
import { passthrough, run as runProc } from "../lib/proc.ts";
import { releaseCli } from "../lib/relink.ts";
import { wslArgv } from "../lib/wsl.ts";

export const summary =
  "time one start of nvs per command and count its work per start phase: nv start-cost [--runs N] [--floor | --large]";

/** `linux-test`'s target directory in the distro, so `--floor` reuses what its builds compiled. */
const WSL_TARGET = "/var/tmp/nvs-target-wsl";
/** The two binaries `--floor` compares, each with the arguments it runs. */
export const FLOOR: [string, string[]][] = [
  ["nvs", ["--version"]],
  ["nvs-serve-probe", ["--help"]],
];

const WORK = join(ROOT, ".agent-tmp", "start-cost");
const PROGRAM = '<?nvs\necho "hi\\n";\n';
const COMMANDS: [string, string[]][] = [
  ["--version", ["--version"]],
  ["ast", ["ast", "small.nvs"]],
  ["check", ["check", "small.nvs"]],
  ["run", ["run", "small.nvs"]],
];

/** The large template's folder, which `crates/nvs-cli/tests/large/mod.rs` copies too. */
const LARGE_TEMPLATE = join(ROOT, "crates", "nvs-cli", "tests", "fixtures", "large", "Shop");
/** The copies `--large` takes: five times the tests' 20, for a timing a person notices. */
export const LARGE_COPIES = 100;

export interface Args {
  runs: number;
  floor: boolean;
  large?: boolean;
}

/** The command's arguments, or the message that says what is wrong with them. */
export function parse(args: string[]): Args | string {
  let runs = 25;
  let floor = false;
  let large = false;
  for (let i = 0; i < args.length; i++) {
    const arg = args[i]!;
    if (arg === "--runs") {
      const next = args[++i];
      if (next === undefined) return "--runs needs a number";
      const n = Number(next);
      if (!Number.isInteger(n) || n < 1) return `--runs needs a whole number of 1 or more, not ${next}`;
      runs = n;
    } else if (arg === "--floor") floor = true;
    else if (arg === "--large") large = true;
    else return `unknown argument ${arg}`;
  }
  if (floor && large) return "--floor and --large are two measurements; name one";
  return large ? { runs, floor, large } : { runs, floor };
}

/**
 * The large program's entry script, as `crates/nvs-cli/tests/large/mod.rs`'s `entry` writes it: an
 * autoload root per copy, and one method nothing calls that names each copy's `Hub`.
 */
export function largeEntry(copies: number): string {
  let text = "<?nvs\n";
  for (let k = 1; k <= copies; k++) {
    text += `autoload('./Shop${k}', { prefix: 'Shop${k}', code: true, routes: true, commands: true });\n`;
  }
  text += "\nclass Reach\n{\n    public static function all(): int\n    {\n        int $sum = 0;\n";
  for (let k = 1; k <= copies; k++) text += `        $sum = $sum + Shop${k}\\Hub::reach();\n`;
  return `${text}        return $sum;\n    }\n}\n\necho "ready\\n";\n`;
}

/** Writes the large program of `copies` copies into `dir`, with its entry as `app.nvs`. */
function writeLarge(dir: string, copies: number): number {
  rmSync(dir, { recursive: true, force: true });
  const files = readdirSync(LARGE_TEMPLATE)
    .sort()
    .map((name) => [name, readFileSync(join(LARGE_TEMPLATE, name), "utf8")] as const);
  for (let k = 1; k <= copies; k++) {
    const folder = join(dir, `Shop${k}`);
    mkdirSync(folder, { recursive: true });
    for (const [name, text] of files) writeFileSync(join(folder, name), text.replaceAll("Shop", `Shop${k}`));
  }
  writeFileSync(join(dir, "app.nvs"), largeEntry(copies));
  writeFileSync(join(dir, "nvs.toml"), "");
  mkdirSync(join(dir, "out"), { recursive: true });
  return files.length * copies + 1;
}

/**
 * The sweep's commands on the large program, as `crates/nvs-cli/tests/start_cost.rs`'s `sweep`
 * bounds them. What one writes goes under `out/`, where none of them reads.
 */
export function sweepCommands(dir: string): [string, string[]][] {
  return [
    ["run", ["run", "app.nvs"]],
    ["check <file>", ["check", "app.nvs"]],
    ["check <folder>", ["check", "Shop3"]],
    ["test", ["test", "app.nvs"]],
    ["build --openapi", ["build", "--openapi", "app.nvs"]],
    ["build --compile", ["build", "--compile", "-o", join(dir, "out", "exe"), "app.nvs"]],
    ["fmt --check <file>", ["fmt", "--check", "Shop3/Book.nvs"]],
    ["fmt --check <folder>", ["fmt", "--check", "."]],
    ["code outline", ["code", "outline", "Shop3/Book.nvs"]],
    ["code show", ["code", "show", "Shop3\\Book"]],
    ["code refs", ["code", "refs", "Shop3\\Book"]],
    ["doc", ["doc", "--out", join(dir, "out", "doc"), "app.nvs"]],
    ["meta <entry>", ["meta", "--json", "app.nvs"]],
    ["ast", ["ast", "Shop3/Book.nvs"]],
    ["config check", ["config", "check"]],
  ];
}

/** The `work:` line a debug `nvs` prints under `NOVIS_COUNT_WORK`, without its prefix. */
export function workLine(stderr: string): string {
  return stderr.split(/\r?\n/).find((line) => line.startsWith("work: "))?.slice(6) ?? "(no work: line)";
}

/** Each command of the sweep on the large program, timed by a release `nvs` and counted by a debug one. */
async function sweep(release: string, debug: string, dir: string, runs: number): Promise<number> {
  const commands = sweepCommands(dir);
  const shared = join(WORK, "large-sweep");
  rmSync(shared, { recursive: true, force: true });
  const book = join(dir, "Shop3", "Book.nvs");
  const original = readFileSync(book, "utf8");
  let edits = 0;
  const edit = () => writeFileSync(book, original.replace("'book'", `'novel${++edits}'`));
  const once = async (exe: string, argv: string[]) => {
    const started = performance.now();
    const result = await runProc([exe, "--data", shared, ...argv], {
      cwd: dir,
      timeoutMs: 300_000,
      env: { NOVIS_COUNT_WORK: "1" },
    });
    // `nvs fmt --check` ends 1 where a file would change, which the generated entry does.
    if (result.code !== 0 && !(result.code === 1 && argv[0] === "fmt")) {
      console.error(`nv start-cost: \`nvs ${argv.join(" ")}\` on the large program exited ${result.code}`);
      console.error(result.stderr.trimEnd().split("\n").slice(-10).join("\n"));
      return undefined;
    }
    return { ms: performance.now() - started, stderr: result.stderr };
  };
  // One run of each, so the store, the index and the manifests hold what it writes.
  for (const [, argv] of commands) if (!(await once(release, argv))) return 1;
  const times = new Map<string, number[]>();
  for (let i = 0; i < runs; i++) {
    for (const [name, argv] of commands) {
      const warm = await once(release, argv);
      edit();
      const edited = await once(release, argv);
      if (!warm || !edited) return 1;
      times.set(`${name} warm`, [...(times.get(`${name} warm`) ?? []), warm.ms]);
      times.set(`${name} edited`, [...(times.get(`${name} edited`) ?? []), edited.ms]);
    }
  }
  console.log(`\nrelease sweep, ${runs} runs each, then the debug \`work:\` counts of one run:`);
  for (const [name, argv] of commands) {
    const warm = await once(debug, argv);
    edit();
    const edited = await once(debug, argv);
    if (!warm || !edited) return 1;
    for (const [shape, counted] of [["warm", warm], ["edited", edited]] as const) {
      const ms = times.get(`${name} ${shape}`)!;
      console.log(`  ${`${name} ${shape}`.padEnd(28)} ${median(ms).toFixed(1).padStart(8)} ms  ${workLine(counted.stderr)}`);
    }
  }
  writeFileSync(book, original);
  rmSync(shared, { recursive: true, force: true });
  return 0;
}

/**
 * `--large`: time a release `nvs run` of the large program on a fresh and on a warmed data folder,
 * then every command of the sweep, warm and after a one-file body edit.
 */
async function large(release: string, runs: number): Promise<number> {
  const dir = join(WORK, "large");
  const count = writeLarge(dir, LARGE_COPIES);
  const shared = join(WORK, "large-shared");
  rmSync(shared, { recursive: true, force: true });
  const once = async (data: string) => {
    const started = performance.now();
    const result = await runProc([release, "--data", data, "run", "app.nvs"], { cwd: dir, timeoutMs: 300_000 });
    return { ms: performance.now() - started, result };
  };
  // The warm-up writes the shared folder's manifest, so each timed run on it is a hit.
  const warm = await once(shared);
  if (warm.result.code !== 0) {
    console.error(`nv start-cost: \`nvs run app.nvs\` on the large program exited ${warm.result.code}`);
    console.error(warm.result.stderr.trimEnd().split("\n").slice(-10).join("\n"));
    return 1;
  }
  const times = new Map<string, number[]>([["cold (miss)", []], ["warm (hit)", []]]);
  for (let i = 0; i < runs; i++) {
    const fresh = join(WORK, `large-fresh-${i}`);
    const cold = await once(fresh);
    rmSync(fresh, { recursive: true, force: true });
    const hit = await once(shared);
    for (const { result } of [cold, hit]) {
      if (result.code !== 0) {
        console.error(`nv start-cost: \`nvs run app.nvs\` on the large program exited ${result.code}`);
        return 1;
      }
    }
    times.get("cold (miss)")!.push(cold.ms);
    times.get("warm (hit)")!.push(hit.ms);
  }
  rmSync(shared, { recursive: true, force: true });
  console.log(`release \`nvs run\` of the large program, ${LARGE_COPIES} copies and ${count} files, ${runs} runs each:`);
  for (const [key, ms] of times) {
    const sorted = [...ms].sort((a, b) => a - b);
    console.log(`  ${key.padEnd(12)} ${median(ms).toFixed(1).padStart(8)} ms  (${sorted[0]!.toFixed(1)} to ${sorted.at(-1)!.toFixed(1)})`);
  }
  return sweep(release, (await buildCovws()).nvs, dir, runs);
}

/**
 * The `bash` line that measures the floor in the distro. It prints `size <name> <bytes>` once per
 * binary, then `run <name> <ns> <minor> <major>` per run, `runs` rounds with one run of each binary in
 * turn. It runs from `/var/tmp`, a directory with no `nvs.toml`.
 */
export function floorLine(release: string, runs: number): string {
  const exe = (name: string) => q(`${release}/${name}`);
  const sizes = FLOOR.map(([name]) => `echo size ${name} $(stat -c %s ${exe(name)})`).join(" && ");
  const once = FLOOR.map(
    ([name, argv]) =>
      `s=$(date +%s%N); /usr/bin/time -f '%R %F' -o "$t" ${exe(name)} ${argv.map(q).join(" ")} >/dev/null || exit 1; ` +
      `e=$(date +%s%N); echo run ${name} $((e - s)) $(cat "$t")`,
  ).join("; ");
  return `set -e; cd /var/tmp && t=$(mktemp) && ${sizes} && for i in $(seq ${runs}); do ${once}; done; rm -f "$t"`;
}

/** One binary's figures from `floorLine`'s output: its size, and per run the clock and page faults. */
export interface Floor {
  bytes: number;
  ms: number[];
  minor: number[];
  major: number[];
}

/** `floorLine`'s output read by binary. A line it does not print is skipped. */
export function readFloor(stdout: string): Map<string, Floor> {
  const out = new Map<string, Floor>();
  const of = (name: string) => {
    const row = out.get(name) ?? { bytes: NaN, ms: [], minor: [], major: [] };
    out.set(name, row);
    return row;
  };
  for (const line of stdout.split(/\r?\n/)) {
    const size = /^size (\S+) (\d+)$/.exec(line);
    if (size !== null) of(size[1]!).bytes = Number(size[2]);
    const r = /^run (\S+) (\d+) (\d+) (\d+)$/.exec(line);
    if (r === null) continue;
    const row = of(r[1]!);
    row.ms.push(Number(r[2]) / 1e6);
    row.minor.push(Number(r[3]));
    row.major.push(Number(r[4]));
  }
  return out;
}

/** `--floor`: build both binaries in WSL, run each `runs` times, and print the medians. */
async function floor(runs: number): Promise<number> {
  if (process.platform !== "win32") {
    console.error("nv start-cost: --floor runs in WSL and this host is not Windows");
    return 2;
  }
  const mirror = mirrorPath(WSL_TARGET, wslPath(ROOT));
  console.log(`start-cost: syncing the WSL copy of the tree at ${mirror}`);
  const synced = await syncMirror(mirror);
  if (synced !== "") {
    console.error(`nv start-cost: the WSL copy of the tree could not be synced: ${synced}`);
    return 2;
  }
  const bins = FLOOR.map(([name]) => `--bin ${name}`).join(" ");
  const build = `cd ${q(mirror)} && CARGO_TARGET_DIR=${q(WSL_TARGET)} cargo build --release ${bins}`;
  // cargo prints nothing while thin LTO links one unit, so the watch is off and the timeout bounds it.
  const built = await passthrough(wslArgv(build), { timeoutMs: 2 * 60 * 60 * 1000, hang: false });
  if (built !== 0) return built;
  const result = await runProc(wslArgv(floorLine(`${WSL_TARGET}/release`, runs)), { timeoutMs: 10 * 60 * 1000 });
  const table = readFloor(result.stdout);
  if (result.code !== 0 || table.size !== FLOOR.length) {
    console.error(`nv start-cost: the floor run exited ${result.code}`);
    console.error(result.stderr.trimEnd().split("\n").slice(-10).join("\n"));
    return 1;
  }
  console.log(`\nLinux release start floor, ${runs} interleaved runs each (median):`);
  for (const [name, argv] of FLOOR) {
    const row = table.get(name)!;
    console.log(
      `  ${`${name} ${argv.join(" ")}`.padEnd(28)} ${(row.bytes / 1e6).toFixed(1).padStart(6)} MB` +
        `  ${median(row.ms).toFixed(2).padStart(6)} ms  minor ${median(row.minor)}  major ${median(row.major)}`,
    );
  }
  return 0;
}

/** The middle value of `values`, or the mean of the two middle values. */
export function median(values: number[]): number {
  if (values.length === 0) return NaN;
  const sorted = [...values].sort((a, b) => a - b);
  const mid = sorted.length >> 1;
  return sorted.length % 2 === 1 ? sorted[mid]! : (sorted[mid - 1]! + sorted[mid]!) / 2;
}

/** The figures of a `phases:` line, by phase and then by figure: `{ core: { allocations: 16624, ... } }`. */
export function phases(stderr: string): Map<string, Map<string, number>> {
  const table = new Map<string, Map<string, number>>();
  const line = stderr.split(/\r?\n/).find((l) => l.startsWith("phases: "));
  if (line === undefined) return table;
  for (const pair of line.slice("phases: ".length).split(" ")) {
    const m = /^([a-z_]+)\.([a-z_]+)=(\d+)$/.exec(pair);
    if (m === null) continue;
    const row = table.get(m[1]!) ?? new Map<string, number>();
    row.set(m[2]!, Number(m[3]));
    table.set(m[1]!, row);
  }
  return table;
}

/** `phases` as aligned text rows, with each phase's share of the allocations. */
export function render(table: Map<string, Map<string, number>>): string[] {
  const figures = ["allocations", "bytes", "read", "settings", "listed", "resolved"];
  const total = [...table.values()].reduce((sum, row) => sum + (row.get("allocations") ?? 0), 0);
  const rows = [["phase", ...figures, "share"]];
  for (const [phase, row] of table) {
    const share = total === 0 ? 0 : ((row.get("allocations") ?? 0) / total) * 100;
    rows.push([phase, ...figures.map((f) => String(row.get(f) ?? 0)), `${share.toFixed(1)}%`]);
  }
  const widths = rows[0]!.map((_, i) => Math.max(...rows.map((r) => r[i]!.length)));
  return rows.map((r) => r.map((cell, i) => (i === 0 ? cell.padEnd(widths[i]!) : cell.padStart(widths[i]!))).join("  "));
}

export async function run(args: string[]): Promise<number> {
  if (args.some((a) => a === "-h" || a === "--help")) {
    console.log(summary);
    return 0;
  }
  const parsed = parse(args);
  if (typeof parsed === "string") {
    console.error(`nv start-cost: ${parsed}`);
    return 2;
  }
  if (parsed.floor) return floor(parsed.runs);
  const release = releaseCli();
  if (!existsSync(release)) {
    console.error(`nv start-cost: ${rel(release)} does not exist; run \`bun nv relink --build\` first`);
    return 1;
  }
  mkdirSync(WORK, { recursive: true });
  if (parsed.large) return large(release, parsed.runs);
  const debug = (await buildCovws()).nvs;
  writeFileSync(join(WORK, "small.nvs"), PROGRAM);
  const shared = join(WORK, "shared");
  mkdirSync(shared, { recursive: true });

  const once = async (exe: string, data: string, argv: string[]) => {
    const started = performance.now();
    const result = await runProc([exe, "--data", data, ...argv], { cwd: WORK, timeoutMs: 60_000 });
    return { ms: performance.now() - started, result };
  };

  // One warm-up of each command on the shared folder, so its first timed run is warm.
  for (const [, argv] of COMMANDS) await once(release, shared, argv);
  const times = new Map<string, number[]>();
  for (let i = 0; i < parsed.runs; i++) {
    for (const [name, argv] of COMMANDS) {
      for (const folder of ["shared", "fresh"] as const) {
        const data = folder === "shared" ? shared : join(WORK, `fresh-${i}`);
        const { ms, result } = await once(release, data, argv);
        if (folder === "fresh") rmSync(data, { recursive: true, force: true });
        if (result.code !== 0) {
          console.error(`nv start-cost: \`nvs ${argv.join(" ")}\` exited ${result.code}`);
          console.error(result.stderr.trimEnd().split("\n").slice(-10).join("\n"));
          return 1;
        }
        const key = `${name} ${folder}`;
        times.set(key, [...(times.get(key) ?? []), ms]);
      }
    }
  }
  console.log(`release timings, ${parsed.runs} runs each (median, fastest to slowest):`);
  for (const [key, ms] of times) {
    const sorted = [...ms].sort((a, b) => a - b);
    console.log(`  ${key.padEnd(18)} ${median(ms).toFixed(1).padStart(7)} ms  (${sorted[0]!.toFixed(1)} to ${sorted.at(-1)!.toFixed(1)})`);
  }

  for (const command of ["check", "run"]) {
    const data = join(WORK, "fresh-count");
    const { result } = await once(debug, data, [command, "--count", "small.nvs"]);
    rmSync(data, { recursive: true, force: true });
    const table = phases(result.stderr);
    if (table.size === 0) {
      console.error(`nv start-cost: the debug \`nvs ${command} --count\` printed no \`phases:\` line`);
      console.error(result.stderr.trimEnd());
      return 1;
    }
    console.log(`\ndebug \`nvs ${command} --count\`, counted by start phase:`);
    for (const line of render(table)) console.log(`  ${line}`);
  }
  return 0;
}
