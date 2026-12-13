// `bun nv disk`: what this tree costs on disk, and the one command that reclaims it.
//
//     bun nv disk               what is on disk, what is reclaimable, what is free
//     bun nv disk --clean       sweep it
//     bun nv disk --clean -n    say what --clean would delete; delete nothing
//     bun nv disk --deep        also size the places outside this repository
//
// Nothing here runs on the session path. `bun nv sweep` runs the whole of `clean` after each session, a
// moment nothing is building. A person runs `--clean` by hand only when no session is building, since
// sweeping `target/` under a live build can break it.
//
// Cargo never garbage-collects `target/`. A crate's artifacts are named `<name>-<metadata-hash>`, and
// the hash covers the dependency graph, so every `Cargo.toml` or `Cargo.lock` edit mints a fresh
// generation for every crate downstream of it and orphans the previous one. The same holds for each
// extension's own `extensions/<name>/target`, and for the coverage maps under `.cache/select/covmap`,
// one per test program, whose names carry that hash. `.loop/logs` and `.agent-tmp` only grow unless
// something deletes from them. An unattended run that fills the disk dies with the tree half-edited, so
// a run checks free space before it starts (`MIN_FREE_GB`).
//
// Cargo has written two layouts, and a profile directory can hold both. The old one keeps a unit's
// fingerprint in `.fingerprint/<pkg>-<hash>`, its files in `deps/` and a build script's in
// `build/<pkg>-<hash>`. The one the pinned toolchain writes keeps the whole unit in
// `build/<pkg>/<hash>/`: its `fingerprint/`, and every file it built under `out/`. A unit is everything
// under its metadata hash in either layout, and it is kept or deleted whole.
//
// What is live is read from cargo's own fingerprints, and no cargo command runs
// (`staleCargo`). Each cargo target directory is judged as one graph: `target/` with every profile and
// triple under it, `target/covws`, which the pipeline builds, `target/ext`, which every built-in
// extension's component builds into, and each `extensions/<name>/target`. One graph per directory,
// because a build for another triple keeps its build scripts and proc-macros in the host profile beside
// it. The roots are the newest build of each shape of the workspace's own units, a shape being what the
// unit was built as: its kind, features, profile and flags. A shape no build has written for
// `SHAPE_DAYS` keeps nothing, which retires an old profile setting or a feature set a one-off command
// built. From the roots the sweep follows the fingerprint each dependent recorded for each dependency,
// which names the very copy it was built against, so superseded generations are reached by nothing.
// Cargo never rewrites an artifact it has decided is fresh, so a superseded generation and a live one
// can carry the same date: age alone never condemns a unit. Age is only ever a reason to
// keep: nothing written in the last `GRACE_HOURS` is swept, which covers a build still under way.
// `incremental/` has no fingerprints to follow, so there age and the newest `KEEP_INCREMENTAL` per crate
// are the whole rule.
//
// `--clean` also deletes what nothing reads any more: a `default_*.profraw` an instrumented binary left
// at the root or in a package directory (`strayProfiles`), the memo files the selection store replaced
// (`RETIRED_MEMOS`), the covws build's `proof` profile (`retiredCovwsProof`), and each coverage map whose
// program is gone (`staleMaps`).
//
// Nothing here can produce a wrong build. Cargo re-checks every fingerprint against the files on disk,
// so the worst a mistake costs is rebuilding something that was still wanted. Everything outside this
// repository is reported and never touched: it is other tools' state.

import { existsSync, readdirSync, readFileSync, rmSync, statfsSync, statSync, unlinkSync } from "node:fs";
import type { Dirent } from "node:fs";
import { readdir, stat as statAsync } from "node:fs/promises";
import { homedir } from "node:os";
import { dirname, join, sep } from "node:path";
import { OLD, ROOT } from "../lib/paths.ts";
import { pyInt } from "../lib/py.ts";
import { DISTRO } from "../lib/wsl.ts";
import { COVMAP_DIR, staleMaps } from "../select/extract.ts";
import { VENDORED_LOCKFILE_DIRS } from "./ci.ts";

export const summary = "what the tree costs on disk, and the sweep: nv disk [--clean [-n]] [--deep]";

const TARGET = join(ROOT, "target");
/** `target/proof/`: the cargo profile the feature proofs run on (`tools/nv/proofs/run.ts`). */
const PROOF_PROFILE = "proof";
const LOGDIR = join(ROOT, ".loop", "logs");
const SCRATCH = join(ROOT, ".agent-tmp");
const EXTENSIONS = join(ROOT, "extensions");

/**
 * The cargo target directories under `target/` that are judged as graphs of their own, and `doc`, which
 * holds no build. `covws` is the pipeline's (`lib/covws.ts`), and `ext` is where `crates/nvs-ext/build.rs`
 * builds every built-in extension's component. `vendored` is where the unit tests of a patched crate under
 * `vendor/` build, from that crate's own lockfile (`VENDORED_LOCKFILE_DIRS`).
 */
const NESTED_TARGETS = ["covws", "ext", "vendored"];
const NOT_BUILDS = [...NESTED_TARGETS, "doc"];

// The retention policy has exactly one home, and this is it.
/** `.loop/logs`: how many loop runs keep their session logs. */
export const KEEP_RUNS = 5;
/** `.agent-tmp`: older than this belongs to no session that is still running. */
export const SCRATCH_DAYS = 2;
/** `.agent-tmp/worktrees`: git worktrees, never swept (`pruneScratch`). */
export const WORKTREES = "worktrees";
/**
 * `.agent-tmp` directories every run writes into, each with the entries under it that are never swept.
 * Their entries are judged one by one, because the directory as a whole is always new. `select-rec` has
 * one directory per recorder (`select/record.ts`), which `close` deletes unless the run was killed
 * first. `discard` is `DISCARD_PROFILE`'s pool, which `lib/covws.ts` empties.
 */
const SHARED_SCRATCH: Record<string, string[]> = { "select-rec": ["discard"] };
/** `target/*\/incremental`: cache generations kept per crate. */
export const KEEP_INCREMENTAL = 2;
/** Below this, a run does not start: `looper.toml`'s `min_free_gb` and `bun nv side --prepare`. */
export const MIN_FREE_GB = 10;
/** `target/`: nothing written more recently than this is swept, whatever the fingerprints say. */
export const GRACE_HOURS = 2;
/**
 * `deps/`: a build shape no build has written for this long is no longer a root. A leaf unit that is
 * still built but has not changed in that time is rebuilt once after it goes, which is the whole cost.
 */
export const SHAPE_DAYS = 7;

// `libnvs_stdlib-2a3f7eaa9f84477e.rlib` -> `libnvs_stdlib`. Cargo's metadata hash is 16 hex digits and
// always the last dash-separated component of the stem.
const HASHED = /^(.+)-[0-9a-f]{16}$/;
// One file of an artifact: its name, its metadata hash and everything after the hash, which can be two
// extensions (`nvs_macros-<hash>.dll.lib`) or none (an executable outside Windows).
const UNIT_FILE = /^(.+)-([0-9a-f]{16})(\..+)?$/;
// `.fingerprint/nvs-lsp-ab575c0de6e244d4`, and a build script's `build/nvs-lsp-ab575c0de6e244d4` in the
// old layout: the package and the metadata hash.
const HASHED_UNIT = /^(.+)-([0-9a-f]{16})$/;
// `build/nvs-lsp/ab575c0de6e244d4` in the new layout.
const HASH = /^[0-9a-f]{16}$/;

// Reported, never deleted. `{home}` is the user's home directory and `{tmp}` the Linux temp directory.
const ELSEWHERE: [string, string, string, string][] = [
  [
    "WSL Linux target",
    "{tmp}/nvs-linux",
    "tools/leak-check.sh's own target dir, inside the ext4 vhdx",
    `wsl.exe -d ${DISTRO} -- rm -rf /var/tmp/nvs-linux    # frees ext4 space; see commands.md for the vhdx`,
  ],
  [
    "WSL loop target",
    "{tmp}/nvs-target-wsl",
    "the loop's WSL leg target dir, beside it and just as large",
    `wsl.exe -d ${DISTRO} -- rm -rf /var/tmp/nvs-target-wsl    # the next leg pays a 32s cold build`,
  ],
  [
    "WSL leg tree copies",
    "{tmp}/nvs-target-wsl-src",
    "the WSL leg's copy of each checkout, which it builds and runs from",
    `wsl.exe -d ${DISTRO} -- rm -rf /var/tmp/nvs-target-wsl-src    # the next leg copies the tree again and rebuilds the workspace crates`,
  ],
  [
    "harness transcripts",
    "{home}/.claude/projects",
    "one JSONL per session, kept forever by the harness",
    "delete the oldest project directories by hand",
  ],
  [
    "cargo registry",
    "{home}/.cargo/registry",
    "downloaded crate sources and their extracted copies",
    "rm -rf ~/.cargo/registry/src    # cargo re-extracts on the next build",
  ],
];

const WINDOWS = process.platform === "win32";

// ------------------------------------------------------------------------------------------ measuring

/** Python's `format(x, ".Nf")`: a tie in the exact binary value goes to the even digit. */
function fixed(x: number, digits: number): string {
  const scaled = x * 10 ** digits;
  if (Number.isFinite(scaled) && scaled % 1 === 0.5) {
    const down = Math.floor(scaled);
    return ((down % 2 === 0 ? down : down + 1) / 10 ** digits).toFixed(digits);
  }
  return x.toFixed(digits);
}

export function human(n: number): string {
  for (const unit of ["B", "K", "M", "G", "T"]) {
    if (n < 1024 || unit === "T") return unit === "B" ? `${fixed(n, 0)}${unit}` : `${fixed(n, 1)}${unit}`;
    n /= 1024;
  }
  return `${fixed(n, 1)}T`;
}

/** `stat` that follows a link, or null when it cannot be asked. */
function stat(path: string): ReturnType<typeof statSync> | null {
  try {
    return statSync(path);
  } catch {
    return null;
  }
}

function isDir(path: string): boolean {
  return stat(path)?.isDirectory() ?? false;
}

function listDir(path: string): string[] {
  try {
    return readdirSync(path);
  } catch {
    return [];
  }
}

interface FileAge {
  path: string;
  size: number;
  mtime: number;
}

/** How many directories `walk` lists at the same time. */
const WALK_DIRS_AT_ONCE = 32;

/**
 * The total bytes under `root`, and every file's size and age, in no fixed order. A missing directory
 * is zeroes. A link to a directory is not followed, and a link to a file counts as the file, the way
 * `os.walk` reads a tree. A directory listing carries no sizes, so a walk costs one `stat` per file;
 * all of a directory's files are stat'ed together and `WALK_DIRS_AT_ONCE` directories are listed at a
 * time, because waiting for each `stat` in turn is nearly all of a walk's time.
 */
async function walk(root: string): Promise<{ total: number; files: FileAge[] }> {
  const files: FileAge[] = [];
  let total = 0;
  if (!isDir(root)) return { total, files };
  const pending = [root];
  const visit = async (dir: string): Promise<void> => {
    let entries: Dirent[];
    try {
      entries = await readdir(dir, { withFileTypes: true });
    } catch {
      return;
    }
    await Promise.all(
      entries.map(async (entry) => {
        const path = join(dir, entry.name);
        if (entry.isDirectory()) {
          pending.push(path);
          return;
        }
        let st;
        try {
          st = await statAsync(path);
        } catch {
          return;
        }
        if (st.isDirectory()) return;
        total += st.size;
        files.push({ path, size: st.size, mtime: st.mtimeMs / 1000 });
      }),
    );
  };
  await new Promise<void>((done) => {
    let busy = 0;
    const pump = (): void => {
      while (busy < WALK_DIRS_AT_ONCE && pending.length > 0) {
        busy += 1;
        void visit(pending.pop()!).then(() => {
          busy -= 1;
          pump();
        });
      }
      if (busy === 0) done();
    };
    pump();
  });
  return { total, files };
}

/** Free space, in GiB, on the volume holding `path`. 0 if it cannot be asked. */
export function freeGb(path: string = ROOT): number {
  try {
    const fs = statfsSync(path);
    return (Number(fs.bavail) * Number(fs.bsize)) / 1024 ** 3;
  } catch {
    return 0;
  }
}

/** Whether the disk has room for a run. Returns "" when it has, or the refusal. */
export function enoughDisk(minFreeGb: number, root: string = ROOT): string {
  const free = freeGb(root);
  if (minFreeGb <= 0 || free >= minFreeGb) return "";
  return `${free.toFixed(1)}G free, and a run needs ${minFreeGb}G. \`bun nv disk\` says what holds it, and \`--clean\` drops the superseded build generations; --min-free-gb 0 starts anyway.`;
}

function now(): number {
  return Date.now() / 1000;
}

function mtime(path: string): number {
  const st = stat(path);
  return st ? Number(st.mtimeMs) / 1000 : 0;
}

/**
 * The latest mtime of `path` and of every file under it; 0 if it cannot be read. A directory's own
 * mtime moves only when an entry directly inside it is added or removed, so a directory whose files
 * are still being rewritten reads as old as the day it was made.
 */
async function newest(path: string): Promise<number> {
  let latest = mtime(path);
  if (latest && isDir(path)) for (const f of (await walk(path)).files) latest = Math.max(latest, f.mtime);
  return latest;
}

/** Python's `Path.stem` and `Path.suffix` of a file name. */
function splitSuffix(name: string): [string, string] {
  const i = name.lastIndexOf(".");
  return i > 0 && i < name.length - 1 ? [name.slice(0, i), name.slice(i)] : [name, ""];
}

// ------------------------------------------------------------------------------------------- deleting

/**
 * Delete a file or a directory tree, and return the bytes freed, 0 on any failure. It never throws: a
 * sweep that aborts halfway because one file was locked has deleted some of what it meant to and
 * reported nothing.
 */
async function rm(path: string, dryRun: boolean): Promise<number> {
  try {
    if (isDir(path)) {
      const size = (await walk(path)).total;
      if (!dryRun) {
        try {
          rmSync(path, { recursive: true, force: true });
        } catch {
          // A locked file stays; what was freed around it still counts.
        }
      }
      return size;
    }
    const size = Number(statSync(path).size);
    if (!dryRun) unlinkSync(path);
    return size;
  } catch {
    return 0;
  }
}

/**
 * `20260825-114204-0001.log` -> `20260825-114204`, and anything else -> ''. The run stamp rather than
 * the session index, because the index restarts at 1 every run.
 */
function runIdOf(name: string): string {
  const parts = name.split("-");
  if (parts.length >= 3 && /^\d+$/.test(parts[0]!) && /^\d+$/.test(parts[1]!)) return `${parts[0]}-${parts[1]}`;
  return "";
}

/**
 * Keep the newest `keep` runs' logs under `.loop/logs` and delete the rest; returns the bytes freed.
 * Whole runs rather than the newest files, because a run is read as a unit and half a run measures
 * nothing.
 */
async function pruneLogs(keep: number = KEEP_RUNS, dryRun = false): Promise<number> {
  if (!isDir(LOGDIR)) return 0;
  const entries = listDir(LOGDIR).sort();
  const runs = [...new Set(entries.map(runIdOf))].filter((r) => r !== "").sort();
  const doomed = new Set(keep > 0 ? runs.slice(0, Math.max(0, runs.length - keep)) : runs);
  let freed = 0;
  for (const name of entries) if (doomed.has(runIdOf(name))) freed += await rm(join(LOGDIR, name), dryRun);
  return freed;
}

/**
 * The `.agent-tmp` entries nothing has written for `days`, and of each `SHARED_SCRATCH` directory the
 * entries under it. By age rather than wholesale, because a person may still be reading the log a
 * session that just exited wrote. `worktrees/` is never swept and never walked: a git worktree is
 * somebody's branch, removed with `git worktree remove` by whoever made it.
 */
export async function staleScratch(dir: string = SCRATCH, days: number = SCRATCH_DAYS): Promise<string[]> {
  if (!isDir(dir)) return [];
  const cutoff = now() - days * 86400;
  const doomed: string[] = [];
  for (const name of listDir(dir)) {
    if (name === WORKTREES) continue;
    const kept = SHARED_SCRATCH[name];
    const paths = kept ? listDir(join(dir, name)).filter((n) => !kept.includes(n)).map((n) => join(dir, name, n)) : [join(dir, name)];
    for (const path of paths) {
      const seen = await newest(path);
      if (seen && seen < cutoff) doomed.push(path);
    }
  }
  return doomed.sort();
}

/** Delete `staleScratch`; returns the bytes freed. */
async function pruneScratch(days: number = SCRATCH_DAYS, dryRun = false): Promise<number> {
  let freed = 0;
  for (const path of await staleScratch(SCRATCH, days)) freed += await rm(path, dryRun);
  return freed;
}

/** The directories an instrumented binary may have been started in: the root and each package's. */
const PROFRAW_DIRS = ["", "crates", "benches", "tools", "editors"];
const STRAY_PROFRAW = /^default_[0-9a-z_]*\.profraw$/;

/**
 * Every `default_*.profraw` at the root or directly in a package directory: the counters an
 * instrumented binary writes when nothing named `LLVM_PROFILE_FILE`. No run reads them, and every
 * process the tools start is told where to write (`lib/proc.ts` `childEnv`), so each one is left over.
 */
export function strayProfiles(root: string = ROOT): string[] {
  const dirs = new Set<string>([root]);
  for (const top of PROFRAW_DIRS.slice(1)) for (const name of listDir(join(root, top))) if (isDir(join(root, top, name))) dirs.add(join(root, top, name));
  return [...dirs].flatMap((d) => listDir(d).filter((n) => STRAY_PROFRAW.test(n)).map((n) => join(d, n))).sort();
}

/**
 * The memo files the selection store replaced, and the Python driver's before them. Nothing reads them
 * now; `clean` deletes the ones still on disk.
 */
export const RETIRED_MEMOS = [
  ".loop/accept-green.json",
  ".loop/accept-floor.json",
  ".loop/nv-reads.json",
  ".loop/reads",
  ".loop/proofs-green.json",
  ".loop/proof-reads.json",
  ".agent-tmp/impact-reads.json",
  ".agent-tmp/verify-green.json",
  ".agent-tmp/verify-test-green.json",
  ".agent-tmp/nv-key-tiers.json",
  ".loop/goal-green.json",
  `.loop/${OLD}-green.json`,
  ".loop/check-reads.json",
  ".loop/check-times.ndjson",
  ".loop/floor-gate.json",
  ".loop/last-fail.json",
  ".loop/verify-norms.json",
  ".cache/nv-disk-live.json",
];

/**
 * The covws build's `proof` profile directories: `target/covws/<triple>/proof`, and `target/covws/proof`
 * for what that profile built for the host. The feature proofs are judged on the uninstrumented
 * `target/proof` build, so nothing builds or reads these any more, and `clean` deletes them whole.
 */
export function retiredCovwsProof(target: string = TARGET): string[] {
  const cov = join(target, "covws");
  const out = [join(cov, PROOF_PROFILE)];
  for (const name of listDir(cov)) if (name !== PROOF_PROFILE && name !== "debug") out.push(join(cov, name, PROOF_PROFILE));
  return out.filter(isDir);
}

/** Every `target/<profile>/<sub>` directory, and each of the covws build's: `target/covws/<profile>/<sub>`
 * for what it builds for the host, `target/covws/<triple>/<profile>/<sub>` for the rest. */
function profileDirs(sub: string): string[] {
  const roots = listDir(TARGET).map((profile) => join(TARGET, profile));
  const cov = join(TARGET, "covws");
  for (const name of listDir(cov)) {
    roots.push(join(cov, name));
    for (const profile of listDir(join(cov, name))) roots.push(join(cov, name, profile));
  }
  return roots.map((r) => join(r, sub)).filter(isDir);
}

/** The files and the distinct artifacts across `target/*\/deps`, an estimate that runs no build, and
 * the units under every `target/*\/build/<pkg>/<hash>`. */
function generations(): { files: number; names: number; units: number } {
  let files = 0;
  let names = 0;
  let units = 0;
  for (const dir of profileDirs("build")) units += layoutUnits(dirname(dir)).length;
  for (const dir of profileDirs("deps")) {
    const stems = new Set<string>();
    for (const name of listDir(dir)) {
      const [stem, suffix] = splitSuffix(name);
      const m = HASHED.exec(stem);
      if (!m) continue;
      files += 1;
      stems.add(m[1] + suffix);
    }
    names += stems.size;
  }
  return { files, names, units };
}

/**
 * The cache directories in `target/*\/incremental` past the newest `keep` for their crate that no build
 * has written for `graceHours`. Decided by name and age, because the hash here is an incremental
 * session id no artifact list mentions. Age carries it because a crate is built several ways at once,
 * each with its own entry, so the newest `keep` alone would condemn caches still in use. Deleting one
 * costs its crate one non-incremental compile, since nothing under this directory is an output.
 */
function staleIncremental(keep: number = KEEP_INCREMENTAL, graceHours: number = GRACE_HOURS, dirs: string[] = profileDirs("incremental")): string[] {
  const cutoff = now() - graceHours * 3600;
  const doomed: string[] = [];
  for (const dir of dirs) {
    const groups = new Map<string, string[]>();
    for (const name of listDir(dir)) {
      const cut = name.lastIndexOf("-");
      const crate = cut >= 0 ? name.slice(0, cut) : name;
      if (!groups.has(crate)) groups.set(crate, []);
      groups.get(crate)!.push(join(dir, name));
    }
    for (const entries of groups.values()) {
      const byAge = entries.map((path) => ({ path, mtime: mtime(path) })).sort((a, b) => b.mtime - a.mtime);
      for (const e of byAge.slice(keep)) if (e.mtime < cutoff) doomed.push(e.path);
    }
  }
  return doomed;
}

/**
 * The paths in the cargo target directory `target` that belong to a unit no build reuses (`reachable`),
 * once nothing has written them for `graceHours`. A unit is every path under one metadata hash in either
 * layout, as new as the newest of them: its files in `deps/` and `examples/`, its `.fingerprint/` and
 * `build/` directories in the old layout, and its `build/<pkg>/<hash>` directory in the new one. Every
 * profile and triple under `target` is one graph, because a build for another triple keeps its build
 * scripts and proc-macros in the host profile. `local` is the packages the workspaces that build there
 * take from a path; without them nothing is judged. `skip` names the directories directly under
 * `target` that are not part of this graph.
 */
export function staleCargo(
  target: string,
  local: Set<string> | null,
  graceHours: number = GRACE_HOURS,
  shapeDays: number = SHAPE_DAYS,
  skip: string[] = [],
): string[] {
  if (local === null) return [];
  const profiles = buildDirs(target, skip);
  const units = new Map<string, Print>();
  const byPrint = new Map<string, string>();
  // Every path a unit has, by its metadata hash. A file is dated by itself and a directory by what is
  // directly in it and one level below (`unitNewest`).
  const paths = new Map<string, { path: string; dir: boolean }[]>();
  const add = (hash: string, path: string, dir: boolean) => {
    if (!paths.has(hash)) paths.set(hash, []);
    paths.get(hash)!.push({ path, dir });
  };
  for (const p of profiles) {
    for (const unitDir of listDir(join(p, ".fingerprint"))) {
      const m = HASHED_UNIT.exec(unitDir);
      if (!m) continue;
      const at = join(p, ".fingerprint", unitDir);
      readPrints(at, m[1]!, m[2]!, units, byPrint);
      add(m[2]!, at, true);
    }
    for (const unit of layoutUnits(p)) {
      readPrints(join(unit.path, "fingerprint"), unit.pkg, unit.hash, units, byPrint);
      add(unit.hash, unit.path, true);
    }
    // A build script's directory in the old layout.
    for (const name of listDir(join(p, "build"))) {
      const m = HASHED_UNIT.exec(name);
      if (m) add(m[2]!, join(p, "build", name), true);
    }
    for (const sub of ["deps", "examples"]) {
      for (const file of listDir(join(p, sub))) {
        const m = UNIT_FILE.exec(file);
        if (m) add(m[2]!, join(p, sub, file), false);
      }
    }
  }
  const live = reachable(units, byPrint, local, now() - shapeDays * 86400);
  const cutoff = now() - graceHours * 3600;
  const doomed: string[] = [];
  for (const [hash, all] of paths) {
    if (live.has(hash)) continue;
    if (all.some((e) => (e.dir ? unitNewest(e.path) : mtime(e.path)) >= cutoff)) continue;
    doomed.push(...all.map((e) => e.path));
  }
  return doomed.sort();
}

/** The units of one profile directory in the layout the pinned toolchain writes: `build/<pkg>/<hash>`. A
 * directory named `<pkg>-<hash>` is the old layout's build script, and nothing in it is a unit. */
function layoutUnits(profile: string): { pkg: string; hash: string; path: string }[] {
  const out: { pkg: string; hash: string; path: string }[] = [];
  const build = join(profile, "build");
  for (const pkg of listDir(build)) {
    if (HASHED_UNIT.test(pkg)) continue;
    for (const hash of listDir(join(build, pkg))) if (HASH.test(hash)) out.push({ pkg, hash, path: join(build, pkg, hash) });
  }
  return out;
}

/**
 * The latest mtime of a unit's directory, of what is directly in it, and of what is directly in each of
 * its subdirectories. Cargo rewrites the fingerprint and the outputs a build touches, which are at most
 * that deep. A build script's own output tree below that can be large, so it is not walked.
 */
function unitNewest(dir: string): number {
  let latest = mtime(dir);
  for (const name of listDir(dir)) {
    const at = join(dir, name);
    latest = Math.max(latest, mtime(at));
    if (isDir(at)) for (const inner of listDir(at)) latest = Math.max(latest, mtime(join(at, inner)));
  }
  return latest;
}

/** The profile directories of one cargo target directory, each the one with a `.fingerprint` or a
 * `build`: `<profile>`, `<triple>/<profile>`, and one level deeper for a target directory nested in a
 * triple's. */
function buildDirs(target: string, skip: string[] = [], depth = 3): string[] {
  const out: string[] = [];
  for (const name of listDir(target)) {
    if (skip.includes(name)) continue;
    const at = join(target, name);
    if (!isDir(at)) continue;
    if (isDir(join(at, ".fingerprint")) || isDir(join(at, "build"))) out.push(at);
    else if (depth > 1) out.push(...buildDirs(at, [], depth - 1));
  }
  return out;
}

/**
 * Every cargo target directory under `root`'s `target/`, with the packages that build there from a path:
 * `target/` itself and `target/covws` by the workspace's `Cargo.lock`, `target/ext` by every
 * built-in extension's, and `target/vendored` by every `VENDORED_LOCKFILE_DIRS` crate's.
 */
function ownTargets(root: string): { target: string; local: Set<string> | null; skip: string[] }[] {
  const target = join(root, "target");
  const workspace = localPackages(join(root, "Cargo.lock"));
  let ext: Set<string> | null = null;
  for (const at of extensionTargets(root)) {
    const own = localPackages(join(dirname(at), "Cargo.lock"));
    if (own !== null) ext = new Set([...(ext ?? []), ...own]);
  }
  let vendored: Set<string> | null = null;
  for (const dir of VENDORED_LOCKFILE_DIRS) {
    const own = localPackages(join(root, dir, "Cargo.lock"));
    if (own !== null) vendored = new Set([...(vendored ?? []), ...own]);
  }
  return [
    { target, local: workspace, skip: NOT_BUILDS },
    { target: join(target, "covws"), local: workspace, skip: [] },
    { target: join(target, "ext"), local: ext, skip: [] },
    { target: join(target, "vendored"), local: vendored, skip: [] },
  ];
}

/** `staleCargo` over every target directory `ownTargets` names. */
export function staleTargets(root: string = ROOT, graceHours: number = GRACE_HOURS, shapeDays: number = SHAPE_DAYS): string[] {
  return ownTargets(root).flatMap((t) => staleCargo(t.target, t.local, graceHours, shapeDays, t.skip));
}

/** The packages a `Cargo.lock` builds from a path, the workspace's own among them, or null when there is
 * no lock to read. Every other package has a `source` line. */
export function localPackages(lock: string): Set<string> | null {
  let text: string;
  try {
    text = readFileSync(lock, "utf8");
  } catch {
    return null;
  }
  const out = new Set<string>();
  for (const block of text.split(/^\[\[package\]\]$/m).slice(1)) {
    const name = /^name = "([^"]+)"$/m.exec(block)?.[1];
    if (name && !/^source = /m.test(block)) out.add(name);
  }
  return out;
}

/** One unit's fingerprint: its package, what it was built as, and the fingerprint of each dependency it
 * was built against, with the crate name the dependency is used under. */
interface Print {
  pkg: string;
  shape: string;
  mtime: number;
  deps: { print: string; name: string }[];
}

/** A u64 as cargo writes it into a fingerprint's hash file: its little-endian bytes in hex. */
function printHex(decimal: string): string {
  const b = Buffer.alloc(8);
  b.writeBigUInt64LE(BigInt(decimal));
  return b.toString("hex");
}

/**
 * One unit's fingerprint directory `at`, added to `units` by its metadata hash, and the metadata hash of
 * each of its fingerprint values, added to `byPrint`. The directory has one JSON file per thing cargo
 * did for the unit and, beside each, a file holding that fingerprint's value, which a dependent's JSON
 * names among its `deps`. Both layouts write it the same way.
 */
function readPrints(at: string, pkg: string, hash: string, units: Map<string, Print>, byPrint: Map<string, string>): void {
  const shape: unknown[] = [];
  const deps: Print["deps"] = [];
  let newest = 0;
  for (const name of listDir(at).filter((n) => n.endsWith(".json")).sort()) {
    let raw: string;
    try {
      raw = readFileSync(join(at, name), "utf8");
      byPrint.set(readFileSync(join(at, name.slice(0, -5)), "utf8").trim(), hash);
    } catch {
      continue;
    }
    newest = Math.max(newest, mtime(join(at, name)));
    // The u64s are past what a JS number holds, so they are read from the text.
    for (const d of raw.matchAll(/\[\d+,"([^"]+)",(?:true|false),(\d+)\]/g)) deps.push({ print: printHex(d[2]!), name: d[1]! });
    const field = (key: string) => new RegExp(`"${key}":("(?:[^"\\\\]|\\\\.)*"|\\d+|\\[[^\\]]*\\])`).exec(raw)?.[1] ?? "";
    shape.push([name, field("features"), field("profile"), field("rustflags"), field("compile_kind")]);
  }
  if (shape.length) units.set(hash, { pkg, shape: JSON.stringify([pkg, shape]), mtime: newest, deps });
}

/**
 * The metadata hashes a build reuses. The roots are the newest build of each of the local packages'
 * units, told apart by what each was built as: two builds of a unit with the same features, profile and
 * flags are one superseded by the other. A shape whose newest build is older than `since` (epoch
 * seconds) is no root: no build has used it lately. From the roots it follows the fingerprint every
 * dependent recorded for each dependency, which names the very copy it was built against, so two builds
 * that turn on different features of one dependency keep a copy each, and superseded versions and
 * generations are reached by nothing. A local dependency rebuilt since a dependent recorded it is reached
 * as a root of its own. A registry dependency whose recorded fingerprint matches no unit keeps every
 * copy of its crate. A recorded fingerprint that matches no unit and no crate name is followed no
 * further. That is a build script's run or a renamed dependency, rebuilt in place since the dependent
 * recorded it, so the dependent is rebuilt on its next build in any case.
 */
function reachable(units: Map<string, Print>, byPrint: Map<string, string>, local: Set<string>, since: number): Set<string> {
  const newest = new Map<string, { hash: string; mtime: number }>();
  for (const [hash, u] of units) {
    if (!local.has(u.pkg)) continue;
    const seen = newest.get(u.shape);
    if (!seen || u.mtime > seen.mtime) newest.set(u.shape, { hash, mtime: u.mtime });
  }
  const crate = (pkg: string) => pkg.replace(/-/g, "_");
  const localCrates = new Set([...local].map(crate));
  const byCrate = new Map<string, string[]>();
  for (const [hash, u] of units) {
    const name = crate(u.pkg);
    if (!byCrate.has(name)) byCrate.set(name, []);
    byCrate.get(name)!.push(hash);
  }
  const live = new Set<string>();
  const stack = [...newest.values()].filter((n) => n.mtime >= since).map((n) => n.hash);
  while (stack.length) {
    const hash = stack.pop()!;
    if (live.has(hash)) continue;
    live.add(hash);
    for (const dep of units.get(hash)?.deps ?? []) {
      const found = byPrint.get(dep.print);
      if (found !== undefined) {
        stack.push(found);
        continue;
      }
      if (localCrates.has(dep.name)) continue;
      stack.push(...(byCrate.get(dep.name) ?? []));
    }
  }
  return live;
}

/**
 * `extensions/<name>/target`: each extension is a cargo workspace of its own, and a cargo run given its
 * `--manifest-path`, or an editor opened on it, builds there. The component the binary ships is built
 * into `target/ext` instead (`crates/nvs-ext/build.rs`).
 */
export function extensionTargets(root: string = ROOT): string[] {
  const dir = join(root, "extensions");
  return listDir(dir).map((name) => join(dir, name, "target")).filter(isDir);
}

/** `<target>/<profile>/<sub>` and `<target>/<triple>/<profile>/<sub>` of one cargo target directory. A
 * directory with a `deps/` of its own is a profile, so only the others are looked into for one. */
function cargoDirs(target: string, sub: string): string[] {
  const out: string[] = [];
  for (const name of listDir(target)) {
    const at = join(target, name);
    if (isDir(join(at, sub))) out.push(join(at, sub));
    else if (!isDir(join(at, "deps"))) for (const profile of listDir(at)) if (isDir(join(at, profile, sub))) out.push(join(at, profile, sub));
  }
  return out;
}

/**
 * What `--clean` deletes under `extensionTargets`: every artifact `staleCargo` judges dead there by the
 * extension's own `Cargo.lock`, and the incremental caches past the newest `keepIncremental` per crate.
 */
export function staleExtensions(
  root: string = ROOT,
  keepIncremental: number = KEEP_INCREMENTAL,
  graceHours: number = GRACE_HOURS,
  shapeDays: number = SHAPE_DAYS,
): string[] {
  const doomed: string[] = [];
  for (const target of extensionTargets(root)) {
    doomed.push(...staleCargo(target, localPackages(join(dirname(target), "Cargo.lock")), graceHours, shapeDays));
    doomed.push(...staleIncremental(keepIncremental, graceHours, cargoDirs(target, "incremental")));
  }
  return doomed.sort();
}

export interface CleanOptions {
  keepRuns?: number;
  scratchDays?: number;
  keepIncremental?: number;
  graceHours?: number;
  dryRun?: boolean;
}

/**
 * The whole of `--clean`, as the bytes freed per part. The command a person types and `bun nv sweep`
 * run this one function under the same policy.
 */
export async function clean(opts: CleanOptions = {}): Promise<Record<string, number>> {
  const dryRun = opts.dryRun ?? false;
  const grace = opts.graceHours ?? GRACE_HOURS;
  const logs = await pruneLogs(opts.keepRuns ?? KEEP_RUNS, dryRun);
  const scratch = await pruneScratch(opts.scratchDays ?? SCRATCH_DAYS, dryRun);
  let leftovers = 0;
  for (const p of retiredCovwsProof()) leftovers += await rm(p, dryRun);
  let incremental = 0;
  for (const p of staleIncremental(opts.keepIncremental ?? KEEP_INCREMENTAL, grace)) incremental += await rm(p, dryRun);
  let builds = 0;
  for (const p of staleTargets(ROOT, grace)) builds += await rm(p, dryRun);
  let extensions = 0;
  for (const p of staleExtensions(ROOT, opts.keepIncremental ?? KEEP_INCREMENTAL, grace)) extensions += await rm(p, dryRun);
  let maps = 0;
  for (const p of staleMaps(COVMAP_DIR, grace)) maps += await rm(p, dryRun);
  for (const p of strayProfiles()) leftovers += await rm(p, dryRun);
  for (const p of RETIRED_MEMOS) if (existsSync(join(ROOT, p))) leftovers += await rm(join(ROOT, p), dryRun);
  return {
    ".loop/logs": logs,
    ".agent-tmp": scratch,
    "target builds": builds,
    "target/incremental": incremental,
    "extensions/*/target": extensions,
    "coverage maps": maps,
    "leftovers": leftovers,
  };
}

/** The bytes a `clean` result freed. */
export function total(freed: Record<string, number>): number {
  return Object.values(freed).reduce<number>((sum, n) => sum + n, 0);
}

/** One line per part of a `clean` result, printed alike by `--clean` and by `bun nv sweep`. */
export function freedLines(freed: Record<string, number>, verb = "freed"): string[] {
  return Object.entries(freed).map(([name, n]) => `${name.padEnd(19)} ${verb} ${human(n)}`);
}

// ------------------------------------------------------------------------------------------- report

async function report(deep: boolean): Promise<void> {
  const drive = WINDOWS ? (/^[A-Za-z]:/.exec(ROOT)?.[0] ?? "/") : "/";
  console.log(`free on ${drive}  ${fixed(freeGb(), 1)}G   (a loop run does not start below ${MIN_FREE_GB}G)`);
  console.log();

  const [target, logs, scratchDir, extensions, covmap] = await Promise.all([
    walk(TARGET),
    walk(LOGDIR),
    walk(SCRATCH),
    walk(EXTENSIONS),
    walk(COVMAP_DIR),
  ]);
  const { files, names, units } = generations();

  // Both incremental figures come from the one walk of `target/`: under it, a cache file's path is
  // `<profile>/incremental/<cache directory>/...`. Every path `walk` returns starts with its root and a
  // separator, so cutting that off is the relative path; `path.relative` costs far more per file.
  // The proof profile's total comes from the same walk: its first path part is `proof`.
  const stale = new Set(staleIncremental());
  let inc = 0;
  let staleInc = 0;
  let proof = 0;
  for (const f of target.files) {
    const parts = f.path.slice(TARGET.length + 1).split(sep);
    if (parts[0] === PROOF_PROFILE) proof += f.size;
    const at = parts.indexOf("incremental");
    if (at < 1 || at > 3 || parts.length < at + 2) continue;
    inc += f.size;
    if (parts.length > at + 2 && stale.has(join(TARGET, ...parts.slice(0, at + 2)))) staleInc += f.size;
  }

  const blank = `  ${"".padEnd(12)} ${"".padStart(8)}   `;
  console.log("in this repository");
  console.log(
    `  target/       ${human(target.total).padStart(8)}   deps/: ${files} files for ${names} artifacts` +
      (names ? ` -- about ${fixed(files / names, 1)} generations` : "") +
      `; build/: ${units} units`,
  );
  console.log(
    `${blank}incremental/: ${human(inc)}, of which ${human(staleInc)} ` +
      `is past the newest ${KEEP_INCREMENTAL} per crate and idle ${GRACE_HOURS}h`,
  );
  let staleBuilds = 0;
  for (const p of staleTargets()) staleBuilds += isDir(p) ? (await walk(p)).total : Number(stat(p)?.size ?? 0);
  console.log(
    `${blank}builds: ${human(staleBuilds)} is replaced by a newer build of the same shape, ` +
      `or no build in ${SHAPE_DAYS}d can reuse it`,
  );
  console.log(`${blank}\`--clean\` keeps anything written in the last ${GRACE_HOURS}h`);
  console.log(
    `  target/${PROOF_PROFILE}/ ${human(proof).padStart(8)}   ` +
      `the proof binary's build, which nv proofs runs -- counted in target/ above`,
  );
  const bytes = (paths: string[]) => paths.reduce((sum, p) => sum + Number(stat(p)?.size ?? 0), 0);
  let staleExt = 0;
  for (const p of staleExtensions()) staleExt += isDir(p) ? (await walk(p)).total : Number(stat(p)?.size ?? 0);
  console.log(
    `  extensions/   ${human(extensions.total).padStart(8)}   */target: ${human(staleExt)} is replaced builds ` +
      `or past the newest ${KEEP_INCREMENTAL} incremental caches per crate`,
  );
  console.log(
    `  coverage maps ${human(covmap.total).padStart(8)}   .cache/select/covmap: ${human(bytes(staleMaps(COVMAP_DIR)))} ` +
      `is maps of programs that are gone`,
  );
  console.log(`  .loop/logs    ${human(logs.total).padStart(8)}   kept: newest ${KEEP_RUNS} runs -- swept after every loop session`);
  console.log(
    `  .agent-tmp    ${human(scratchDir.total).padStart(8)}   kept: written within ${SCRATCH_DAYS}d, ` +
      `each recorder's directory judged on its own -- swept after every loop session`,
  );
  console.log();

  console.log("outside this repository -- reported, never touched by this script");
  const home = homedir().replaceAll("\\", "/");
  const tmp = WINDOWS ? "(WSL) /var/tmp" : "/var/tmp";
  const indent = `  ${"".padEnd(20)} ${"".padStart(8)}  `;
  for (const [name, path, what, how] of ELSEWHERE) {
    const shown = path.replace("{home}", home).replace("{tmp}", tmp);
    const size = deep && isDir(shown) ? human((await walk(shown)).total).padStart(8) : "       ?";
    console.log(`  ${name.padEnd(20)} ${size}  ${shown}`);
    console.log(`${indent}${what}`);
    console.log(`${indent}$ ${how}`);
  }
  if (!deep) console.log(`  (sizes: --deep, which walks all ${ELSEWHERE.length} and is slow)`);
}

// --------------------------------------------------------------------------------------------- args

const USAGE = [
  "usage: nv disk [-h] [--clean] [-n] [--deep] [--keep-runs KEEP_RUNS]",
  "               [--scratch-days SCRATCH_DAYS]",
  "               [--keep-incremental KEEP_INCREMENTAL]",
  "               [--grace-hours GRACE_HOURS]",
].join("\n");

const FLAGS = ["--help", "--clean", "--dry-run", "--deep"];
const VALUED = ["--keep-runs", "--scratch-days", "--keep-incremental", "--grace-hours"];

class ArgError extends Error {}

/** `'x'`, the way Python's `repr` prints a string with no quote in it. */
function repr(s: string): string {
  return s.includes("'") && !s.includes('"') ? `"${s}"` : `'${s}'`;
}

/** Python's `float` over a command-line word, or null where it would raise. */
function pyFloat(word: string): number | null {
  const w = word.trim();
  if (/^[+-]?(inf|infinity)$/i.test(w)) return w.startsWith("-") ? -Infinity : Infinity;
  if (/^[+-]?nan$/i.test(w)) return NaN;
  if (!/^[+-]?(\d+(_\d+)*(\.(\d+(_\d+)*)?)?|\.\d+(_\d+)*)([eE][+-]?\d+(_\d+)*)?$/.test(w)) return null;
  return Number(w.replaceAll("_", ""));
}

/** An option word, resolved the way argparse resolves one: exactly, or by a unique prefix. */
function resolveOption(word: string): string | null {
  const all = [...FLAGS, ...VALUED];
  if (all.includes(word)) return word;
  const hits = all.filter((o) => o.startsWith(word));
  if (hits.length > 1) throw new ArgError(`ambiguous option: ${word} could match ${hits.join(", ")}`);
  return hits[0] ?? null;
}

interface Opts {
  help: boolean;
  clean: boolean;
  dryRun: boolean;
  deep: boolean;
  keepRuns: number;
  scratchDays: number;
  keepIncremental: number;
  graceHours: number;
}

/** A word argparse would take as a value rather than as an option. */
function looksLikeValue(word: string): boolean {
  return !word.startsWith("-") || /^-\d+$|^-\d*\.\d+$/.test(word);
}

function parse(args: string[]): Opts {
  const opts: Opts = {
    help: false,
    clean: false,
    dryRun: false,
    deep: false,
    keepRuns: KEEP_RUNS,
    scratchDays: SCRATCH_DAYS,
    keepIncremental: KEEP_INCREMENTAL,
    graceHours: GRACE_HOURS,
  };
  // Every option word is classified before any value is read, so an ambiguous prefix is reported
  // ahead of a bad value, and an unrecognized word only after both.
  const classified = args.map((word) => {
    if (word === "-h") return "--help";
    if (word === "-n") return "--dry-run";
    if (!word.startsWith("--") || word === "--") return null;
    const eq = word.indexOf("=");
    return resolveOption(eq >= 0 ? word.slice(0, eq) : word);
  });
  const unknown: string[] = [];
  for (let i = 0; i < args.length; i++) {
    const option = classified[i] ?? null;
    if (option === null) {
      unknown.push(args[i]!);
      continue;
    }
    if (FLAGS.includes(option)) {
      if (option === "--help") opts.help = true;
      else if (option === "--clean") opts.clean = true;
      else if (option === "--dry-run") opts.dryRun = true;
      else opts.deep = true;
      continue;
    }
    const word = args[i]!;
    const eq = word.indexOf("=");
    let value: string;
    if (eq >= 0) value = word.slice(eq + 1);
    else if (i + 1 < args.length && looksLikeValue(args[i + 1]!)) value = args[++i]!;
    else throw new ArgError(`argument ${option}: expected one argument`);
    if (option === "--grace-hours") {
      const n = pyFloat(value);
      if (n === null) throw new ArgError(`argument ${option}: invalid float value: ${repr(value)}`);
      opts.graceHours = n;
    } else {
      const n = pyInt(value);
      if (n === null) throw new ArgError(`argument ${option}: invalid int value: ${repr(value)}`);
      if (option === "--keep-runs") opts.keepRuns = n;
      else if (option === "--scratch-days") opts.scratchDays = n;
      else opts.keepIncremental = n;
    }
  }
  if (unknown.length > 0) throw new ArgError(`unrecognized arguments: ${unknown.join(" ")}`);
  return opts;
}

// --------------------------------------------------------------------------------------------- main

export async function run(args: string[]): Promise<number> {
  let opts: Opts;
  try {
    opts = parse(args);
  } catch (e) {
    if (!(e instanceof ArgError)) throw e;
    console.error(`${USAGE}\nnv disk: error: ${e.message}`);
    return 2;
  }
  if (opts.help) {
    console.log(`${USAGE}\n\n${summary}`);
    return 0;
  }

  if (!opts.clean) {
    await report(opts.deep);
    return 0;
  }


  const before = freeGb();
  const freed = await clean(opts);
  const verb = opts.dryRun ? "would free" : "freed";
  for (const line of freedLines(freed, verb)) console.log(`  ${line}`);
  console.log(
    `  ${"total".padEnd(19)} ${verb} ${human(total(freed))}` +
      (opts.dryRun ? "" : `; ${fixed(before, 1)}G -> ${fixed(freeGb(), 1)}G free`),
  );
  if (!opts.dryRun && (freed["target builds"] ||freed["target/incremental"])) {
    console.log("\nThe next build is slower by whatever it has to make again. That is the whole cost.");
  }
  return 0;
}
