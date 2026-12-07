// The `covws` build: the workspace compiled with LLVM coverage counters in its own crates and in
// nothing else, so a run of `nvs` or of a test binary can say which of the repository's functions it
// executed.
//
// `tools/covwrap` is the `RUSTC_WORKSPACE_WRAPPER` that adds `-C instrument-coverage`, and it adds it
// only to a crate compiled for an explicit `--target`. Cargo runs a workspace wrapper for workspace
// crates alone, and it compiles build scripts and proc-macros for the host without `--target`, so
// dependencies, build scripts and proc-macros carry no counters. The build goes to `target/covws`,
// and its binaries to `target/covws/<host triple>/debug`. A run writes its counters where
// `LLVM_PROFILE_FILE` says, and into `default_*.profraw` in its working directory when that is unset,
// so every run of these binaries sets it. A child process starts with a cleared environment, so the
// wrapper also sets `--cfg nvs_coverage`, and `nvs_runtime::capability::keep_coverage_counters` then
// passes the variable on to the child.
//
// Cargo never compiles a crate again because its wrapper changed. So when the wrapper's sources
// change, the first covws cargo command of a process deletes what the old wrapper compiled for the
// target (`cargo clean --workspace`), and `target/covws/covwrap.digest` records which sources the
// crates there were compiled under. Dependencies are kept, since the wrapper never touches them.
//
// `llvm-profdata` and `llvm-cov` read the counters. They come with the toolchain's `llvm-tools`
// component, which `rust-toolchain.toml` names.

import { existsSync, mkdirSync, readdirSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import type { TestExe } from "../accept/accept.ts";
import { abs, DISCARD_PROFILE } from "./paths.ts";
import { run } from "./proc.ts";

const WRAPPER = "tools/covwrap";
const WRAPPER_SOURCES = ["Cargo.toml", "Cargo.lock", "src/main.rs"].map((f) => `${WRAPPER}/${f}`);

/** Where the `covws` build goes, relative to the repository root. */
export const COVWS_TARGET = "target/covws";

const EXE = process.platform === "win32" ? ".exe" : "";

let wrapper = "";

/** The wrapper's executable, built first when it is missing or older than its sources. */
export function covwrap(): string {
  if (wrapper) return wrapper;
  const target = abs(`${WRAPPER}/target`);
  const exe = `${target}/release/covwrap${EXE}`;
  const stale = !existsSync(exe) || WRAPPER_SOURCES.some((f) => statSync(abs(f)).mtimeMs > statSync(exe).mtimeMs);
  if (stale) {
    const r = Bun.spawnSync(["cargo", "build", "--release", "--quiet", "--manifest-path", abs(`${WRAPPER}/Cargo.toml`)], {
      env: { ...process.env, CARGO_TARGET_DIR: target },
      stdout: "pipe",
      stderr: "pipe",
    });
    if (r.exitCode !== 0) throw new Error(`covwrap did not build:\n${r.stderr.toString()}`);
  }
  return (wrapper = exe);
}

let triple = "";

/** The host's target triple, as `rustc -vV` names it. */
export function hostTriple(): string {
  if (triple) return triple;
  const r = Bun.spawnSync(["rustc", "-vV"], { cwd: abs("."), stdout: "pipe", stderr: "pipe" });
  const host = /^host: (\S+)$/m.exec(r.stdout.toString());
  if (r.exitCode !== 0 || !host) throw new Error(`rustc -vV named no host:\n${r.stderr.toString()}`);
  return (triple = host[1]!);
}

const tools = new Map<string, string>();

/** The path of one of the toolchain's LLVM tools, found once per process: the lookup starts `rustc`
 * and waits for it, and a recorded run asks for a tool twice for every atom it extracts. */
export function llvmTool(name: "llvm-profdata" | "llvm-cov"): string {
  const held = tools.get(name);
  if (held !== undefined) return held;
  const r = Bun.spawnSync(["rustc", "--print", "sysroot"], { cwd: abs("."), stdout: "pipe", stderr: "pipe" });
  const sysroot = r.stdout.toString().trim();
  if (r.exitCode !== 0 || !sysroot) throw new Error(`rustc --print sysroot failed:\n${r.stderr.toString()}`);
  const tool = `${sysroot}/lib/rustlib/${hostTriple()}/bin/${name}${EXE}`;
  if (!existsSync(tool)) throw new Error(`${tool} is missing: the toolchain needs its \`llvm-tools\` component`);
  tools.set(name, tool);
  return tool;
}

/** The digest of the wrapper's sources, which names what it adds to a compile. */
function wrapperDigest(): string {
  const h = new Bun.CryptoHasher("blake2b256");
  for (const f of WRAPPER_SOURCES) h.update(readFileSync(abs(f), "utf8").replace(/\r\n/g, "\n")).update("\0");
  return h.digest("hex");
}

let compiledUnder = "";

/**
 * Deletes the workspace's crates compiled for the target in the covws build when another wrapper's
 * sources compiled them, and records the current wrapper's digest. Cargo does not compile a crate
 * again for a new wrapper, so without this a wrapper that now instruments a crate it skipped leaves
 * that crate without counters until its own source changes. Dependencies stay: no wrapper runs for
 * them. A build that has not started yet has nothing to delete.
 */
export function cleanForWrapper(): void {
  const want = wrapperDigest();
  if (compiledUnder === want) return;
  const target = abs(COVWS_TARGET);
  const stamp = join(target, "covwrap.digest");
  const held = existsSync(stamp) ? readFileSync(stamp, "utf8").trim() : "";
  if (held !== want && existsSync(join(target, hostTriple()))) {
    const r = Bun.spawnSync(["cargo", "clean", "--workspace", "--target", hostTriple()], {
      cwd: abs("."),
      env: { ...process.env, CARGO_TARGET_DIR: target },
      stdout: "pipe",
      stderr: "pipe",
    });
    if (r.exitCode !== 0) throw new Error(`cargo clean of the covws workspace crates failed:\n${r.stderr.toString()}`);
  }
  if (held !== want) {
    mkdirSync(target, { recursive: true });
    writeFileSync(stamp, `${want}\n`);
  }
  compiledUnder = want;
}

/** The environment and arguments every cargo command of the `covws` build takes. The first call of a
 * process deletes what an older wrapper compiled (`cleanForWrapper`). */
export function covwsCargo(): { env: Record<string, string>; args: string[] } {
  cleanForWrapper();
  return {
    env: { CARGO_TARGET_DIR: abs(COVWS_TARGET), RUSTC_WORKSPACE_WRAPPER: covwrap() },
    args: ["--target", hostTriple()],
  };
}

/** The `covws` debug build's `nvs`, absolute: the one every debug run of the pipeline uses. */
export function covwsNvs(): string {
  return abs(`${COVWS_TARGET}/${hostTriple()}/debug/nvs${EXE}`);
}

export interface CovwsBuild {
  triple: string;
  /** `target/covws/<triple>/debug`, absolute. */
  dir: string;
  /** The instrumented `nvs` binary. */
  nvs: string;
  /** Each workspace test executable, by package name, when the build was asked for them. */
  tests: Map<string, TestExe[]>;
}

export interface CovwsOptions {
  /** Also build every workspace test executable, as `cargo test --no-run` does. */
  tests?: boolean;
  /** Called with each line cargo prints. */
  onLine?: (line: string, stream: "stdout" | "stderr") => void;
  timeoutMs?: number;
}

/**
 * Deletes the files of `DISCARD_PROFILE`'s merge pool. Its `%m` names a file by a signature built from
 * the sizes of a binary's counters, so a rebuilt binary can share a name with an older one and then
 * fails to merge into it, printing `LLVM Profile Error` lines to the stderr of every run, and every
 * case that compares its stderr fails. Nothing reads the pool, and a file another run still holds open
 * is left for the next build. Every build that hands out the covws `nvs` calls it: this module's
 * `buildCovws`, and `PlanSweep`'s binary in `accept/runner.ts`, which also serves a binary `nv verify`
 * built.
 */
export function emptyDiscardPool(): void {
  const pool = dirname(DISCARD_PROFILE);
  if (!existsSync(pool)) return;
  for (const f of readdirSync(pool)) {
    if (!f.endsWith(".profraw")) continue;
    try {
      rmSync(join(pool, f));
    } catch {}
  }
}

/**
 * Builds the `covws` tree, incrementally like any debug build, and returns where its binaries are.
 * Throws with cargo's output when a build fails.
 */
export async function buildCovws(opts: CovwsOptions = {}): Promise<CovwsBuild> {
  const { env, args } = covwsCargo();
  const cargo = async (sub: string[]) => {
    const r = await run(["cargo", ...sub, ...args, "--message-format=json-render-diagnostics"], {
      env,
      ...(opts.onLine ? { onLine: opts.onLine } : {}),
      timeoutMs: opts.timeoutMs ?? 60 * 60 * 1000,
    });
    if (r.code !== 0) throw new Error(`\`cargo ${sub.join(" ")}\` for covws failed:\n${r.stderr}${r.stdout}`);
    return r.stdout;
  };
  await cargo(["build"]);
  emptyDiscardPool();
  const dir = abs(`${COVWS_TARGET}/${hostTriple()}/debug`);
  const nvs = `${dir}/nvs${EXE}`;
  if (!existsSync(nvs)) throw new Error(`the covws build left no ${nvs}`);
  // The acceptance module is loaded for the test executables alone, so a command that needs this file for
  // the build's paths, or builds `nvs` alone, does not load it.
  const tests = opts.tests ? (await import("../accept/accept.ts")).testExecutables(await cargo(["test", "--no-run"])) : new Map<string, TestExe[]>();
  return { triple: hostTriple(), dir, nvs, tests };
}
