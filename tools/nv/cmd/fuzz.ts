// `bun nv fuzz`: a search for new failing inputs of one fuzz target under `fuzz/`, or of every
// target, inside WSL. Nothing runs it on a schedule and nothing waits on it: CI runs no fuzz search
// (`rule:testing/a-fuzz-search-gates-nothing`). A person or a goal runs it after a change to the code
// a target reaches, until a run finds nothing.
//
//     bun nv fuzz markdown --runs 1000000        # a million inputs, then stop
//     bun nv fuzz markdown_from_html --seconds 300
//     bun nv fuzz programs --seconds 3600 --keep-going   # one target, and go on after a crash
//     bun nv fuzz csv texts --seconds 60         # one after another, and go on after a crash
//     bun nv fuzz --all                          # every target, and go on after a crash
//     bun nv fuzz --all --seconds 600            # the same, with ten minutes for each target
//     bun nv fuzz --all --seconds 600 --part 1/3 # the first of three runs that cover every target
//
// Each target is a wrapper around its check in `crates/nvs-fuzz-checks`, and `cargo test` replays
// every input under `fuzz/seeds/<target>/` through that check. So a failing input this command finds is
// copied into `fuzz/seeds/<target>/`, the cause is fixed, and from then on every test run checks it.
//
// libFuzzer does not run on Windows, so a target runs in WSL with the distro's nightly toolchain and
// `cargo-fuzz`. This command brings the WSL leg's copy of the tree up to date (`accept/mirror.ts`
// `syncMirror`) and runs the target there, with its seeds from `fuzz/seeds/<target>/` (`parse`'s for
// `ast`) and its dictionary from `fuzz/dicts/<target>.dict` (`markdown`'s for `markdown_comrak`)
// when it has one.
//
// The target runs in libFuzzer's fork mode, on half the distro's cores but no more jobs than it has free
// GiB (`JOBS`), so a run takes about its time on one core divided by the jobs. `-runs`
// and `-max_total_time` bound the whole run, not each job. Fork mode would skip an input that times out
// or runs out of memory, so `-ignore_timeouts=0 -ignore_ooms=0` stop on one as a single process does.
// A crash stops every job and prints the failing job's log. With `--keep-going` the search of the one
// target goes on as `--all` does, and lists every input it saved at the end.
//
// **`--all` finds every crash it can in one run, so all of them are fixed in one pass.** It fuzzes each
// file of `fuzz/fuzz_targets/` but the ones `BY_HAND` names, one after another, for `--seconds` each
// (`ALL_SECONDS` without it), with `-ignore_crashes=1 -ignore_timeouts=1 -ignore_ooms=1`: a job that crashes is replaced and the run goes
// on, and each input that crashed, hung or ran out of memory is saved. At the end it lists every input
// the run saved, each with its bytes in base64, and exits 1 when it saved one or a target's run failed.
// `--part <k>/<n>` takes every n-th target from the k-th, so a long search splits into runs that each
// fit a bound. Run the parts one after another: each target already takes half the cores.
//
// The sync runs `git clean -ffdx` in the copy, so nothing the run keeps lives there. The build goes to
// `FUZZ_TARGET`, the corpus a run grows to `CORPUS/<target>/`, and a crash's input to
// `ARTIFACTS/<target>/`, all on the distro's own disk. The corpus carries over from one run to the next.
// A crash prints the input's path there and its bytes in base64. Its output is libFuzzer's and its exit
// status is cargo-fuzz's.
//
// Windows only, since on Linux `cargo +nightly fuzz run` is the same run. It exits 2 on a usage error or
// when the copy cannot be synced. What it spends: the first run builds the fuzz workspace into
// `FUZZ_TARGET`, which takes minutes cold, the corpus grows with each run, and each job holds up to
// libFuzzer's 2 GiB `-rss_limit_mb`, which is why the free memory caps the jobs. `--all` takes
// `ALL_SECONDS` per target, about 50 minutes in all, and four hours with `--seconds 600`.

import { existsSync, readdirSync } from "node:fs";
import { join } from "node:path";
import { mirrorPath, q, syncMirror, wslPath } from "../accept/mirror.ts";
import { ROOT } from "../lib/paths.ts";
import { passthrough, run as runProc } from "../lib/proc.ts";
import { wslArgv } from "../lib/wsl.ts";

export const summary =
  "searches one fuzz target for failing inputs in WSL, or every target: nv fuzz <target> --runs <n> | --seconds <n> [--keep-going], or nv fuzz --all [--seconds <n>] [--part <k>/<n>]";

const USAGE = "usage: bun nv fuzz <target>... (--runs <n> | --seconds <n>) [--keep-going] | bun nv fuzz --all [--seconds <n>] [--part <k>/<n>]";

/** The tree copy `linux-test` syncs, named by its target directory. */
const WSL_TARGET = "/var/tmp/nvs-target-wsl";
/** The fuzz workspace's own build, outside the copy that each sync cleans. */
const FUZZ_TARGET = "/var/tmp/nvs-target-wsl-fuzz";
/** Each target's corpus, kept from one run to the next. */
const CORPUS = "/var/tmp/nvs-fuzz-corpus";
/** Each target's crash inputs. */
const ARTIFACTS = "/var/tmp/nvs-fuzz-artifacts";
/** Touched when a run that goes on after a crash starts, so the inputs it saved are the ones newer than it. */
const STAMP = "/var/tmp/nvs-fuzz-all.stamp";
/** The `cargo-fuzz` version `bun nv wsl --setup` installs in the test distro. CI installs none. */
export const CARGO_FUZZ = "0.13.2";
/** Seconds each target runs under `--all` with no `--seconds`. */
export const ALL_SECONDS = 120;
/** The targets `--all` leaves out, each with its reason. Each runs under `bun nv fuzz <target>` alone. */
export const BY_HAND: Record<string, string> = {
  // A differential against comrak. Its open differences are cmark-gfm edge cases with no security
  // value, so it would save an input on every run (`rule:core-classes/markdown-cost`).
  markdown_comrak: "known differences from cmark-gfm on unusual input",
  // The whole compiler per input, which is slow to search. Every `cargo test` runs its seeds and the
  // matrix of each construct in each kind of body (`crates/nvs-fuzz-checks/src/tests.rs`).
  compile: "a search of the whole compiler, started by hand",
  // Two compiles and two runs per input. Every `cargo test` runs its fixed seed set
  // (`crates/nvs-fuzz-checks/src/in_place.rs`).
  in_place: "a differential of in-place changes, started by hand",
  // Two compiles and two runs per input. Every `cargo test` runs its fixed seed set
  // (`crates/nvs-fuzz-checks/src/programs/mod.rs`).
  programs: "a differential of the lowering switches over whole programs, started by hand",
};
/**
 * The targets whose check runs tasks on stacks of their own, through `nvs_host`. AddressSanitizer
 * gives each such stack a fake stack, about 640 KB, and `corosensei` never tells it that a task's last
 * switch is the last. So each input keeps one, and a job is out of memory after a few seconds. These
 * targets run without fake stacks. That loses the report of a use of a local after its function
 * returned, and keeps every heap report.
 */
export const RUNS_TASKS = ["hyper_head", "programs"];
/**
 * The targets that draw a program from their input, one byte for each choice, with the bytes a whole
 * program takes: the length their `cargo test` seeds have. A used-up input gives 0 for every later
 * choice, and libFuzzer starts at 4 bytes and allows more only after many runs, which a target this slow
 * never makes. So these start from `STARTS` random inputs of that length, new ones for each run, and
 * libFuzzer may use the whole length at once.
 */
export const DRAWS: Record<string, number> = { in_place: 512, programs: 1024 };
/** How many random inputs a search of a `DRAWS` target starts from. One process runs them all first. */
export const STARTS = 32;
/** Seconds after which an input of a `DRAWS` target is saved as slow. Two sanitized compiles take many. */
const SLOW_DRAW = 120;
/**
 * The `bash` that sets `j` to the fork mode's job count: half the cores, at most one per GiB the
 * distro has free, and at least one.
 */
const JOBS =
  "j=$(( $(nproc) / 2 )); m=$(( $(awk '/^MemAvailable:/ {print $2}' /proc/meminfo) / 1048576 )); " +
  "[ \"$m\" -lt \"$j\" ] && j=$m; [ \"$j\" -lt 1 ] && j=1; echo \"fuzz: $j job(s)\"; ";
/** One target's cold build and its longest run. Under `--all` each target has this bound of its own. */
const TIMEOUT_MS = 4 * 60 * 60 * 1000;

/** What `--all` was given: the seconds of each target, and which part of the targets it fuzzes. */
export interface AllRun {
  all: true;
  seconds: number;
  part: number;
  parts: number;
}

/** The `--all` command line, or why it is not one. */
function parsedAll(args: string[]): AllRun | string {
  const asked: AllRun = { all: true, seconds: ALL_SECONDS, part: 1, parts: 1 };
  const seen = new Set<string>();
  for (let i = 1; i < args.length; i += 2) {
    const flag = args[i]!;
    const value = args[i + 1] ?? "";
    if (seen.has(flag)) return `${flag} is given twice`;
    seen.add(flag);
    if (flag === "--seconds") {
      if (!/^[1-9][0-9]*$/.test(value)) return "give --seconds <n>";
      asked.seconds = Number(value);
    } else if (flag === "--part") {
      const m = /^([1-9][0-9]*)\/([1-9][0-9]*)$/.exec(value);
      if (m === null || Number(m[1]) > Number(m[2])) return "give --part <k>/<n>, with k from 1 to n";
      asked.part = Number(m[1]);
      asked.parts = Number(m[2]);
    } else {
      return "--all takes only --seconds <n> and --part <k>/<n>";
    }
  }
  return asked;
}

/** One target, libFuzzer's bound on its run, and whether the run goes on after a crash. */
export interface OneRun {
  target: string;
  limit: string;
  keepGoing: boolean;
}

/** Several targets, one after another, and libFuzzer's bound on the run of each. */
export interface SomeRun {
  targets: string[];
  limit: string;
}

/** What a command line asks for, or why it is not one this command takes. */
export function parsed(args: string[]): OneRun | SomeRun | AllRun | string {
  if (args[0] === "--all") return parsedAll(args);
  if (args.includes("--all")) return "--all comes first and takes no target";
  const keepGoing = args.at(-1) === "--keep-going";
  const given = keepGoing ? args.slice(0, -1) : args;
  const end = given.findIndex((arg) => arg.startsWith("-"));
  const targets = end < 0 ? given : given.slice(0, end);
  const [target] = targets;
  if (target === undefined || !targets.every((name) => /^[a-z_]+$/.test(name))) return "name each target as `fuzz/Cargo.toml` names it";
  if (new Set(targets).size !== targets.length) return "a target is given twice";
  const [flag, value, ...rest] = given.slice(targets.length);
  if (rest.length > 0 || value === undefined || !/^[1-9][0-9]*$/.test(value)) return "give --runs <n> or --seconds <n>";
  if (flag !== "--runs" && flag !== "--seconds") return "give --runs <n> or --seconds <n>";
  const limit = flag === "--runs" ? `-runs=${value}` : `-max_total_time=${value}`;
  return targets.length === 1 ? { target, limit, keepGoing } : { targets, limit };
}

/** The targets `--all` fuzzes: each of the file names in `fuzz/fuzz_targets/`, sorted, but `BY_HAND`'s. */
export function allTargets(files: string[]): string[] {
  return files
    .filter((name) => name.endsWith(".rs"))
    .map((name) => name.slice(0, -".rs".length))
    .filter((name) => !(name in BY_HAND))
    .sort();
}

/** The targets of part `part` of `parts`: every `parts`-th one, from the `part`-th. */
export function partOf(targets: string[], part: number, parts: number): string[] {
  return targets.filter((_, i) => i % parts === part - 1);
}

/** The `bash` line that runs `target` in the copy at `mirror`, with `seeds` and `dict` when given. With
 * `keepGoing`, a crash, a timeout or an out-of-memory input is saved and the run goes on. */
export function fuzzLine(mirror: string, target: string, limit: string, seeds: string, dict: string, keepGoing = false): string {
  const corpus = `${CORPUS}/${target}`;
  const artifacts = `${ARTIFACTS}/${target}/`;
  const drawn = DRAWS[target];
  const dirs = [corpus, ...(seeds === "" ? [] : [seeds])].map(q).join(" ") + (drawn === undefined ? "" : ' "$s"');
  const long = drawn === undefined ? [] : ["-len_control=0", `-max_len=${drawn}`, `-report_slow_units=${SLOW_DRAW}`];
  const starts =
    drawn === undefined
      ? ""
      : `s=$(mktemp -d) && trap 'rm -r "$s"' EXIT && for i in $(seq ${STARTS}); do head -c ${drawn} /dev/urandom > "$s/$i"; done && `;
  const ignore = keepGoing
    ? ["-ignore_crashes=1", "-ignore_timeouts=1", "-ignore_ooms=1"]
    : ["-ignore_timeouts=0", "-ignore_ooms=0"];
  const fixed = [limit, ...ignore, ...long, `-artifact_prefix=${artifacts}`];
  const flags = [...fixed, ...(dict === "" ? [] : [`-dict=${dict}`])].map(q).join(" ");
  const env = RUNS_TASKS.includes(target) ? "ASAN_OPTIONS=detect_stack_use_after_return=0 " : "";
  return (
    `${JOBS}${starts}mkdir -p ${q(corpus)} ${q(artifacts)} && cd ${q(mirror)} && ` +
    `${env}cargo +nightly fuzz run --target-dir ${q(FUZZ_TARGET)} ${q(target)} ${dirs} -- -fork="$j" ${flags}`
  );
}

/** The `bash` line that prints each input saved since `STAMP` as `saved: <path>` and then its base64. */
export function savedLine(): string {
  return (
    `mkdir -p ${ARTIFACTS} && find ${ARTIFACTS} -type f -newer ${STAMP} | sort | ` +
    `while IFS= read -r f; do echo "saved: $f"; base64 -w0 "$f"; echo; done`
  );
}

/** The seeds directory and the dictionary of `target`, each "" when it has none. */
function inputsOf(target: string): { seeds: string; dict: string } {
  const seedName = target === "ast" ? "parse" : target;
  const seeds = existsSync(join(ROOT, "fuzz", "seeds", seedName)) ? `fuzz/seeds/${seedName}` : "";
  const dictName = target === "markdown_comrak" ? "markdown" : target;
  const dict = existsSync(join(ROOT, "fuzz", "dicts", `${dictName}.dict`)) ? `fuzz/dicts/${dictName}.dict` : "";
  return { seeds, dict };
}

const wsl = (line: string): string[] => wslArgv(line);

/** Fuzzes each of `targets` in the copy at `mirror` within `limit`, goes on after a crash, and then
 * lists what the run saved. */
async function runOn(mirror: string, targets: string[], limit: string): Promise<number> {
  const stamped = await runProc(wsl(`touch ${STAMP}`), { timeoutMs: 60_000, hang: false });
  if (stamped.code !== 0) {
    console.error(`nv fuzz: error: cannot touch ${STAMP} in WSL: ${stamped.stderr.trim()}`);
    return 2;
  }
  const failed: string[] = [];
  for (const target of targets) {
    const { seeds, dict } = inputsOf(target);
    console.log(`fuzz: ${target} with ${limit}, going on after a crash`);
    const line = fuzzLine(mirror, target, limit, seeds, dict, true);
    const code = await passthrough(wsl(line), { timeoutMs: TIMEOUT_MS, hang: false });
    if (code !== 0) failed.push(`${target} (exit ${code})`);
  }
  const listed = await runProc(wsl(savedLine()), { timeoutMs: 5 * 60_000, hang: false });
  const saved = listed.stdout.split("\n").filter((l) => l.startsWith("saved: ")).length;
  console.log(`\nfuzz: ${targets.length} target(s), ${saved} saved input(s), ${failed.length} failed run(s)`);
  if (listed.stdout.trim() !== "") console.log(listed.stdout.trimEnd());
  for (const f of failed) console.log(`failed: ${f}`);
  return saved === 0 && failed.length === 0 && listed.code === 0 ? 0 : 1;
}

export async function run(args: string[]): Promise<number> {
  if (args.length === 0 || args[0] === "--help" || args[0] === "-h") {
    console.log(`${USAGE}\n\n${summary}`);
    return args.length === 0 ? 2 : 0;
  }
  const asked = parsed(args);
  if (typeof asked === "string") {
    console.error(`${USAGE}\nnv fuzz: error: ${asked}`);
    return 2;
  }
  const named = "target" in asked ? [asked.target] : "targets" in asked ? asked.targets : [];
  const missing = named.find((target) => !existsSync(join(ROOT, "fuzz", "fuzz_targets", `${target}.rs`)));
  if (missing !== undefined) {
    console.error(`nv fuzz: error: fuzz/fuzz_targets/${missing}.rs does not exist`);
    return 2;
  }
  if (process.platform !== "win32") {
    console.error("nv fuzz: this host is not Windows; run `cargo +nightly fuzz run` directly");
    return 2;
  }
  const mirror = mirrorPath(WSL_TARGET, wslPath(ROOT));
  console.log(`fuzz: syncing the WSL copy of the tree at ${mirror}`);
  const synced = await syncMirror(mirror);
  if (synced !== "") {
    console.error(`nv fuzz: the WSL copy of the tree could not be synced: ${synced}`);
    return 2;
  }
  if ("all" in asked) {
    const targets = partOf(allTargets(readdirSync(join(ROOT, "fuzz", "fuzz_targets"))), asked.part, asked.parts);
    if (targets.length === 0) {
      console.error(`nv fuzz: error: part ${asked.part}/${asked.parts} of fuzz/fuzz_targets/ has no target`);
      return 2;
    }
    return runOn(mirror, targets, `-max_total_time=${asked.seconds}`);
  }
  if ("targets" in asked) return runOn(mirror, asked.targets, asked.limit);
  if (asked.keepGoing) return runOn(mirror, [asked.target], asked.limit);
  // `wsl.exe` hides the distro's CPU from the hang watch, and libFuzzer prints only at each new
  // coverage point, so the watch is off and the timeout bounds the run.
  const { seeds, dict } = inputsOf(asked.target);
  const line = fuzzLine(mirror, asked.target, asked.limit, seeds, dict);
  return passthrough(wsl(line), { timeoutMs: TIMEOUT_MS, hang: false });
}
