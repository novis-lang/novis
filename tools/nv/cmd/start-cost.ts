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
//
//     bun nv start-cost --code              a cold and a warm `nvs code refs` and `nvs check`, on Linux in WSL
//     bun nv start-cost --profile check     where a debug `nvs check` allocates, under DHAT in WSL
//     bun nv start-cost --callers <site>    who calls one site of the kept profile, by blocks and peak
//
// `--code` syncs the WSL copy of the tree, builds a release `nvs` there as `--floor` does, and writes 18
// copies of `apps/registry/src` under `/var/tmp/nvs-start-cost/registry`, each with `Registry` renamed
// to `Registry<k>`, beside an entry `public/index.nvs` that autoloads them all. It times
// `nvs code refs Registry1\App` and the whole-program `nvs check public/index.nvs`, each cold on a
// fresh data folder and warm on one an earlier run filled, at one core and at every core, interleaved,
// under `/usr/bin/time`. It prints the median wall clock, CPU and peak memory of each. One core is
// `taskset -c 0`, which sizes the index's pool to one worker. A release `nvs` reads no worker count of
// its own, and Windows's affinity does not reach it, which is why this runs on Linux. `--runs` defaults
// to 3 here, and `--copies N` changes the 18.
//
// `--profile <command>` is the goal `lean-front-end`'s profile recipe. It builds a debug `nvs` in WSL,
// writes 2 copies of the registry the same way, and runs `code refs` or `check` cold under
// `valgrind --tool=dhat --num-callers=60`. A debug build allocates through the platform heap, so DHAT
// sees every block. It prints three tables of allocation sites: by blocks, by bytes, and by bytes live
// at the process's peak. A site is the first frame whose name has `nvs_`, past the counting allocator
// `nvs_runtime::budget` that every allocation passes through. DHAT's file is kept at
// `.agent-tmp/start-cost/dhat.json` for a closer look.
//
// `--profile <command> --large` profiles the large program the start-cost tests bound in place of the
// registry: 20 copies written under `.agent-tmp/start-cost/large-profile/`, and the tests' own
// `code refs Shop3\Book` at one index worker or `check app.nvs`. `--copies N` changes the 20.
//
// `--callers <frame>` ranks the callers of every frame whose name has `<frame>`, at any depth of a
// stack: each stack is counted under the next `nvs_` frame below the match, so a name such as
// `Summary as core::clone::Clone` or `to_string` says who clones or prints. With `--profile` it ranks the new profile; alone it
// reads the kept one and runs nothing. It prints the callers by blocks and by bytes live at the peak,
// which says who holds the peak behind a shared site such as a parse or a check.
//
// What they spend: `--code` takes a few minutes past its build, and `--profile` some minutes under
// valgrind. Both delete their data folders, and leave the registry copy under `/var/tmp` for the next run.

import { existsSync, mkdirSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { mirrorPath, q, syncMirror, wslPath } from "../accept/mirror.ts";
import { buildCovws } from "../lib/covws.ts";
import { ROOT, rel } from "../lib/paths.ts";
import { passthrough, run as runProc } from "../lib/proc.ts";
import { releaseCli } from "../lib/relink.ts";
import { wslArgv } from "../lib/wsl.ts";

export const summary =
  "time one start of nvs per command and count its work per start phase: nv start-cost [--runs N] [--floor | --large | --code [--copies N] | --profile <check|code> [--large] [--callers <site>] | --callers <site>]";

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
  code?: boolean;
  /** `--profile`'s command, one of `CODE_COMMANDS`' names. */
  profile?: string;
  /** `--callers`' text, which names the sites whose callers are ranked. */
  callers?: string;
  copies?: number;
}

/** The command's arguments, or the message that says what is wrong with them. */
export function parse(args: string[]): Args | string {
  let runs: number | undefined;
  let copies: number | undefined;
  let floor = false;
  let large = false;
  let code = false;
  let profile: string | undefined;
  let callers: string | undefined;
  const count = (flag: string, next: string | undefined): number | string => {
    if (next === undefined) return `${flag} needs a number`;
    const n = Number(next);
    if (!Number.isInteger(n) || n < 1) return `${flag} needs a whole number of 1 or more, not ${next}`;
    return n;
  };
  for (let i = 0; i < args.length; i++) {
    const arg = args[i]!;
    if (arg === "--runs" || arg === "--copies") {
      const n = count(arg, args[++i]);
      if (typeof n === "string") return n;
      if (arg === "--runs") runs = n;
      else copies = n;
    } else if (arg === "--floor") floor = true;
    else if (arg === "--large") large = true;
    else if (arg === "--code") code = true;
    else if (arg === "--profile") {
      const next = args[++i];
      const named = CODE_COMMANDS.find(([name]) => next !== undefined && name.startsWith(next));
      if (named === undefined) return `--profile needs a command: ${CODE_COMMANDS.map(([n]) => n.split(" ")[0]).join(" or ")}`;
      profile = named[0];
    } else if (arg === "--callers") {
      callers = args[++i];
      if (callers === undefined || callers === "") return "--callers needs the text of a site's name";
    } else return `unknown argument ${arg}`;
  }
  // `--profile` beside `--large` profiles the large program in place of the registry.
  if ([floor, large && profile === undefined, code, profile !== undefined].filter(Boolean).length > 1) {
    return "--floor, --large, --code and --profile are separate measurements; name one";
  }
  if (callers !== undefined && (floor || large || code)) return "--callers goes alone or with --profile";
  if (copies !== undefined && !code && profile === undefined) return "--copies goes with --code or --profile";
  const out: Args = { runs: runs ?? (code ? 3 : 25), floor };
  if (large) out.large = true;
  if (code) out.code = true;
  if (profile !== undefined) out.profile = profile;
  if (callers !== undefined) out.callers = callers;
  if (copies !== undefined) out.copies = copies;
  return out;
}

/** Where `--code` and `--profile` write the registry copy in the distro. */
const REGISTRY_DIR = "/var/tmp/nvs-start-cost/registry";
/** The data folder a `--profile` run gives `nvs`, on the Linux side so its store opens. */
const PROFILE_DATA_DIR = "/var/tmp/nvs-start-cost/profile-data";
/** The copies `--code` times and `--profile` profiles. */
export const CODE_COPIES = 18;
export const PROFILE_COPIES = 2;
/** The copies `--profile --large` takes: the tests' 20, so its peak is the one they bound. */
export const PROFILE_LARGE_COPIES = 20;
/**
 * The commands `--profile --large` takes, as `tests/start_cost.rs` runs them on the large program,
 * with the worker count its one-worker case sets.
 */
export const LARGE_PROFILE_COMMANDS: [string, string[], string][] = [
  ["code refs", ["code", "refs", "Shop3\\Book"], "NOVIS_INDEX_WORKERS=1 "],
  ["check", ["check", "app.nvs"], ""],
];
/**
 * The two commands `--code` times and `--profile` takes, as they run in the registry copy. `code
 * refs` builds the whole index, and `code outline` reads one parse of one file, so `refs` is the
 * cold index's measure.
 */
export const CODE_COMMANDS: [string, string[]][] = [
  ["code refs", ["code", "refs", "Registry1\\App"]],
  ["check", ["check", "public/index.nvs"]],
];

/**
 * The `bash` line that writes `copies` copies of the mirror's `apps/registry` into `dir`: each
 * `src<k>` with `Registry` renamed to `Registry<k>`, and an entry `public/index.nvs` that autoloads
 * every copy. Only the first copy's routes are read, so the copies declare no route twice.
 */
export function registryLine(mirror: string, dir: string, copies: number): string {
  const app = `${mirror}/apps/registry`;
  const d = q(dir);
  const rename = `"s/\\bRegistry\\b/Registry$k/g"`;
  // A feature key is only ever `true`, so a copy past the first leaves `routes` out.
  const autoload = `"autoload('../src$k', { prefix: 'Registry$k', code: true,$r tests: true });"`;
  return [
    "set -e",
    `rm -rf ${d}`,
    `mkdir -p ${d}/public`,
    `cp ${q(`${app}/nvs.toml`)} ${q(`${app}/hosting.json`)} ${d}/`,
    `for k in $(seq ${copies}); do mkdir -p ${d}/src$k; for f in ${q(`${app}/src`)}/*.nvs; do sed -E ${rename} "$f" > ${d}/src$k/$(basename "$f"); done; done`,
    `{ echo '<?nvs'; for k in $(seq ${copies}); do r=''; if [ $k = 1 ]; then r=' routes: true,'; fi; echo ${autoload}; done; ` +
      `sed -E '1d; /^autoload\\(/d; s/\\bRegistry\\b/Registry1/g' ${q(`${app}/public/index.nvs`)}; } > ${d}/public/index.nvs`,
  ].join(" && ");
}

/** Syncs the WSL copy of the tree and returns its path, or the reason it could not. */
async function syncedMirror(): Promise<{ mirror: string } | { error: string }> {
  if (process.platform !== "win32") return { error: "this runs in WSL and this host is not Windows" };
  const mirror = mirrorPath(WSL_TARGET, wslPath(ROOT));
  console.log(`start-cost: syncing the WSL copy of the tree at ${mirror}`);
  const synced = await syncMirror(mirror);
  return synced === "" ? { mirror } : { error: `the WSL copy of the tree could not be synced: ${synced}` };
}

/** Syncs the WSL copy, builds its `nvs` in `profile`, and writes the registry copy of `copies` copies. */
async function wslRegistry(profile: "release" | "debug", copies: number, registry = true): Promise<{ exe: string } | number> {
  const synced = await syncedMirror();
  if ("error" in synced) {
    console.error(`nv start-cost: ${synced.error}`);
    return 2;
  }
  const flag = profile === "release" ? " --release" : "";
  const build = `cd ${q(synced.mirror)} && CARGO_TARGET_DIR=${q(WSL_TARGET)} cargo build${flag} --bin nvs`;
  // cargo prints nothing while thin LTO links one unit, so the watch is off and the timeout bounds it.
  const built = await passthrough(wslArgv(build), { timeoutMs: 2 * 60 * 60 * 1000, hang: false });
  if (built !== 0) return built;
  if (!registry) return { exe: `${WSL_TARGET}/${profile}/nvs` };
  const written = await runProc(wslArgv(registryLine(synced.mirror, REGISTRY_DIR, copies)), { timeoutMs: 10 * 60 * 1000 });
  if (written.code !== 0) {
    console.error(`nv start-cost: the registry copy could not be written: ${written.stderr.trimEnd()}`);
    return 1;
  }
  return { exe: `${WSL_TARGET}/${profile}/nvs` };
}

/**
 * The `bash` line that times each of `CODE_COMMANDS` in the registry copy `runs` times: cold on a
 * fresh data folder and warm on a filled one, at one core and at every core, interleaved. It prints
 * `run <command> <cores> <cold|warm> <wall s> <user s> <system s> <peak KB> <exit>` per run.
 */
export function codeLine(exe: string, dir: string, runs: number): string {
  const timed = (i: number, cores: string, temp: string, data: string) => {
    const pin = cores === "one" ? "taskset -c 0 " : "";
    const argv = CODE_COMMANDS[i]![1].map(q).join(" ");
    return (
      `${pin}/usr/bin/time -f '%e %U %S %M %x' -o "$t" ${q(exe)} --data ${q(data)} ${argv} >/dev/null 2>&1 || true; ` +
      `echo run ${i} ${cores} ${temp} $(tail -n 1 "$t")`
    );
  };
  const prime = CODE_COMMANDS.map((_, i) => `${q(exe)} --data warm-${i} ${CODE_COMMANDS[i]![1].map(q).join(" ")} >/dev/null 2>&1 || true`);
  const round = CODE_COMMANDS.flatMap((_, i) =>
    ["one", "all"].flatMap((cores) => [
      `rm -rf cold && ${timed(i, cores, "cold", "cold")}; rm -rf cold`,
      timed(i, cores, "warm", `warm-${i}`),
    ]),
  );
  return (
    `cd ${q(dir)} && t=$(mktemp) && rm -rf cold warm-* && ${prime.join("; ")}; ` +
    `for r in $(seq ${runs}); do ${round.join("; ")}; done; rm -rf cold warm-* "$t"`
  );
}

/** One timed shape's runs from `codeLine`'s output. */
export interface Timed {
  wall: number[];
  cpu: number[];
  peakKb: number[];
  exits: Set<number>;
}

/** `codeLine`'s output by `<command> <cores> <cold|warm>`. A line it does not print is skipped. */
export function readCode(stdout: string): Map<string, Timed> {
  const out = new Map<string, Timed>();
  for (const line of stdout.split(/\r?\n/)) {
    const m = /^run (\d+) (one|all) (cold|warm) ([\d.]+) ([\d.]+) ([\d.]+) (\d+) (\d+)$/.exec(line);
    if (m === null) continue;
    const key = `${CODE_COMMANDS[Number(m[1])]![0]} ${m[2]} ${m[3]}`;
    const row = out.get(key) ?? { wall: [], cpu: [], peakKb: [], exits: new Set<number>() };
    row.wall.push(Number(m[4]));
    row.cpu.push(Number(m[5]) + Number(m[6]));
    row.peakKb.push(Number(m[7]));
    row.exits.add(Number(m[8]));
    out.set(key, row);
  }
  return out;
}

/** `--code`: time a release `nvs code refs` and `nvs check` on the registry copy in WSL. */
async function code(runs: number, copies: number): Promise<number> {
  const built = await wslRegistry("release", copies);
  if (typeof built === "number") return built;
  const result = await runProc(wslArgv(codeLine(built.exe, REGISTRY_DIR, runs)), { timeoutMs: 60 * 60 * 1000 });
  const table = readCode(result.stdout);
  if (result.code !== 0 || table.size === 0) {
    console.error(`nv start-cost: the timed runs exited ${result.code}`);
    console.error(result.stderr.trimEnd().split("\n").slice(-10).join("\n"));
    return 1;
  }
  console.log(`\nLinux release \`nvs\` on ${copies} copies of the registry, ${runs} interleaved runs each (median):`);
  for (const [key, row] of table) {
    const exits = [...row.exits].join(",");
    console.log(
      `  ${key.replace(" one ", " 1 core ").replace(" all ", " every core ").padEnd(32)}` +
        ` wall ${median(row.wall).toFixed(2).padStart(6)} s  cpu ${median(row.cpu).toFixed(2).padStart(6)} s` +
        `  peak ${(median(row.peakKb) / 1024).toFixed(0).padStart(5)} MB  exit ${exits}`,
    );
  }
  return 0;
}

/** One allocation site of a DHAT profile, summed over every stack that reaches it first. */
export interface Site {
  name: string;
  blocks: number;
  bytes: number;
  atPeak: number;
}

/** The part of a DHAT profile `rankDhat` reads. */
export interface Dhat {
  pps: { tb: number; tbk: number; gb?: number; fs: number[] }[];
  ftbl: string[];
}

/**
 * A DHAT profile's allocations summed by site: the first frame whose name has `nvs_`, past
 * `nvs_runtime::budget`, the counting allocator every allocation of a debug build passes through.
 * A frame `0x1A2B: nvs_hir::qname::QName::parse (qname.rs:120)` names the site
 * `nvs_hir::qname::QName::parse (qname.rs:120)`.
 */
export function rankDhat(dhat: Dhat): Site[] {
  return sumBy(dhat, (names) => names[0] ?? "(no nvs_ frame)");
}

/**
 * `--callers`: the allocations of every stack with a frame whose name has `site`, summed by the
 * next frame below it that is a function of an `nvs_` crate, its caller. The match is the
 * topmost such frame, carried down over the frames right below it that match too. A frame of
 * `alloc` or `core` generic over an `nvs_` type, such as `<Vec<nvs_types::X>>::push_mut`, is
 * skipped, and so is an `alloc` or `std` trait's glue for an `nvs_` type, such as
 * `<nvs_hir::QName as alloc::string::ToString>::to_string`. A stack with no such frame below
 * the match counts as `(no nvs_ caller)`. Every other stack is left out.
 */
export function rankCallers(dhat: Dhat, site: string): Site[] {
  return sumBy(dhat, (names) => {
    let at = names.findIndex((name) => name.includes(site));
    if (at < 0) return undefined;
    while (names[at + 1]?.includes(site)) at++;
    return names.slice(at + 1).find(ownFrame) ?? "(no nvs_ caller)";
  });
}

/**
 * Whether a frame is a function of an `nvs_` crate: not a library function generic over one,
 * and not the glue of an `alloc` or `std` trait implemented for one.
 */
function ownFrame(name: string): boolean {
  return /^<?nvs_/.test(name) && !/^<nvs_\S* as (alloc|std)::/.test(name);
}

/** Every stack's allocations summed under the name `key` gives its `nvs_` frames, top first. */
function sumBy(dhat: Dhat, key: (names: string[]) => string | undefined): Site[] {
  const sites = new Map<string, Site>();
  for (const pp of dhat.pps) {
    const names = pp.fs
      .map((i) => dhat.ftbl[i] ?? "")
      .filter((f) => f.includes("nvs_") && !f.includes("nvs_runtime::budget"))
      .map((f) => f.replace(/^0x[0-9A-Fa-f]+: /, ""));
    const name = key(names);
    if (name === undefined) continue;
    const site = sites.get(name) ?? { name, blocks: 0, bytes: 0, atPeak: 0 };
    site.blocks += pp.tbk;
    site.bytes += pp.tb;
    site.atPeak += pp.gb ?? 0;
    sites.set(name, site);
  }
  return [...sites.values()];
}

/** The top `limit` sites by `key` as aligned rows, each with its share of the total. */
export function siteTable(sites: Site[], key: "blocks" | "bytes" | "atPeak", limit = 25): string[] {
  const total = sites.reduce((sum, s) => sum + s[key], 0);
  return [...sites]
    .sort((a, b) => b[key] - a[key])
    .slice(0, limit)
    .map((s) => `${String(s[key]).padStart(12)}  ${(total === 0 ? 0 : (s[key] / total) * 100).toFixed(1).padStart(5)}%  ${s.name}`);
}

/** `--callers` alone: rank the callers of `site` in the profile the last `--profile` kept. */
function callersRun(site: string): number {
  const local = join(WORK, "dhat.json");
  if (!existsSync(local)) {
    console.error(`nv start-cost: ${rel(local)} does not exist; run \`bun nv start-cost --profile code\` first`);
    return 1;
  }
  return printCallers(JSON.parse(readFileSync(local, "utf8")) as Dhat, site);
}

/** Prints the callers of the sites whose name has `site`, by blocks and by bytes live at the peak. */
function printCallers(dhat: Dhat, site: string): number {
  const callers = rankCallers(dhat, site);
  if (callers.length === 0) {
    console.error(`nv start-cost: no site's name has ${site}`);
    return 1;
  }
  for (const [key, title] of [
    ["blocks", "by blocks allocated"],
    ["atPeak", "by bytes live at the process's peak"],
  ] as const) {
    console.log(`\ncallers of the sites named ${site}, ${title}:`);
    for (const row of siteTable(callers, key)) console.log(`  ${row}`);
  }
  return 0;
}

/** `--profile`: run a debug `command` cold under DHAT in WSL and print its three tables. */
async function profileRun(command: string, copies: number, large: boolean, callers?: string): Promise<number> {
  const built = await wslRegistry("debug", copies, !large);
  if (typeof built === "number") return built;
  mkdirSync(WORK, { recursive: true });
  // The large program is written on this side, where `writeLarge` writes, and read through `/mnt`.
  const largeDir = join(WORK, "large-profile");
  if (large) writeLarge(largeDir, copies);
  const [, argv, env] = large
    ? LARGE_PROFILE_COMMANDS.find(([name]) => name === command)!
    : [command, CODE_COMMANDS.find(([name]) => name === command)![1], ""];
  const local = join(WORK, "dhat.json");
  rmSync(local, { force: true });
  // The data folder sits on the Linux side. Under `/mnt` its private folder cannot be made,
  // so `nvs` runs with no store, and a check then keeps each walked output whole, as the
  // start-cost tests' runs never do.
  const data = PROFILE_DATA_DIR;
  const line =
    `cd ${q(large ? wslPath(largeDir) : REGISTRY_DIR)} && rm -rf ${q(data)} && ` +
    `${env}valgrind --tool=dhat --num-callers=60 --dhat-out-file=${q(wslPath(local))} ${q(built.exe)} --data ${q(data)} ${argv.map(q).join(" ")} ` +
    `>/dev/null 2>valgrind.log; echo "exit $?"; rm -rf ${q(data)}; tail -n 4 valgrind.log`;
  // valgrind runs the debug build some fifty times slower and prints nothing while it does.
  const result = await runProc(wslArgv(line), { timeoutMs: 2 * 60 * 60 * 1000, hang: false });
  console.log(result.stdout.trimEnd());
  if (!existsSync(local)) {
    console.error(`nv start-cost: valgrind wrote no profile: ${result.stderr.trimEnd()}`);
    return 1;
  }
  const dhat = JSON.parse(readFileSync(local, "utf8")) as Dhat;
  const sites = rankDhat(dhat);
  const titles = [
    ["blocks", "by blocks allocated"],
    ["bytes", "by bytes allocated"],
    ["atPeak", "by bytes live at the process's peak"],
  ] as const;
  for (const [key, title] of titles) {
    console.log(`\ndebug \`nvs ${argv.join(" ")}\` on ${copies} copies, sites ${title}:`);
    for (const row of siteTable(sites, key)) console.log(`  ${row}`);
  }
  console.log(`\nthe whole profile: ${rel(local)}`);
  return callers === undefined ? 0 : printCallers(dhat, callers);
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
    // Each class names its counterpart in the next copy as `Onward`, and the last copy names the first.
    const onward = `Shop${(k % copies) + 1}`;
    for (const [name, text] of files) {
      writeFileSync(join(folder, name), text.replaceAll("Shop", `Shop${k}`).replaceAll("Onward", onward));
    }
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
    ["check <folder>", ["check", "."]],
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
  const synced = await syncedMirror();
  if ("error" in synced) {
    console.error(`nv start-cost: ${synced.error}`);
    return 2;
  }
  const mirror = synced.mirror;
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
  if (parsed.code) return code(parsed.runs, parsed.copies ?? CODE_COPIES);
  if (parsed.profile !== undefined) {
    const large = parsed.large === true;
    const copies = parsed.copies ?? (large ? PROFILE_LARGE_COPIES : PROFILE_COPIES);
    return profileRun(parsed.profile, copies, large, parsed.callers);
  }
  if (parsed.callers !== undefined) return callersRun(parsed.callers);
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
