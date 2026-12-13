// `bun nv copies`: one Rust test binary run in many copies at once, round after round, to reproduce a
// red that shows only under load.
//
//     bun nv copies --test lsp_zero_growth                          # 8 copies, 8 rounds, the coverage build
//     bun nv copies --test lsp_zero_growth -n 16 -r 4 -- a_disk_change   # filters go to the test binary
//     bun nv copies --test env_context --debug                      # the plain debug build instead
//
// It builds the binary the way `bun nv verify` does: the `covws` build (`lib/covws.ts` `covwsCargo`)
// with `cargo test --target <host> --test <name> --no-run`, or with `--debug` the plain
// `cargo test --test <name> --no-run`. Then each round starts every copy at once and waits for all of
// them. Each copy runs in its package's directory, as verify runs it, with its own folder under
// `.agent-tmp/copies/<run>/`: its temporary directory (`TMP`, `TEMP`, `TMPDIR`), its compile cache,
// its `LLVM_PROFILE_FILE` and its `NVS_FOOTPRINT_LOG`, the variables verify's recorder sets
// (`select/record.ts` `env`). The run's folder is made private once and every copy's folder inherits
// that, as `nvs` writes only into a private directory.
//
// A copy is killed after `--timeout` seconds, 300 by default, and the hang watch kills a hung copy
// sooner. A green copy's folder is deleted at once; a red or killed one keeps its folder and its
// output in `output.txt`, and the run's folder is deleted when every copy was green. It prints one line
// per round and a last `N of M red` line, and exits 1 when any copy was red, 2 on a usage error or a
// failed build. What it spends: the copies run at once, so a round holds `-n` times the binary's memory
// and threads, which is the load it is for.

import { mkdirSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { covwsCargo } from "../lib/covws.ts";
import { ROOT } from "../lib/paths.ts";
import { messageOf, run as proc } from "../lib/proc.ts";
import { privateDir } from "../select/record.ts";

export const summary = "runs one test binary in N copies at once for R rounds, as verify's coverage build runs it: nv copies --test <name>";

const USAGE =
  "usage: bun nv copies --test <name> [-n|--copies <N>] [-r|--rounds <R>] [--timeout <seconds>] [--debug] [-- <test binary args>...]\n\n" +
  "  --test <name>      the integration test binary to run (required)\n" +
  "  -n, --copies <N>   how many copies run at once in each round (default 8)\n" +
  "  -r, --rounds <R>   how many rounds run, one after another (default 8)\n" +
  "  --timeout <s>      a copy still running after this many seconds is killed (default 300)\n" +
  "  --debug            build with plain `cargo test`, not verify's coverage build\n" +
  "  -- <args>          everything after `--` goes to the test binary, such as test name filters\n\n" +
  "A red or killed copy keeps its folder and output under .agent-tmp/copies/<run>/.";

export interface CopiesOptions {
  test: string;
  copies: number;
  rounds: number;
  timeoutS: number;
  debug: boolean;
  /** What each copy of the test binary is started with. */
  binArgs: string[];
}

/** The options `args` names, or why it names none. */
export function parseArgs(args: string[]): CopiesOptions | string {
  const dash = args.indexOf("--");
  const own = dash < 0 ? args : args.slice(0, dash);
  const o: CopiesOptions = { test: "", copies: 8, rounds: 8, timeoutS: 300, debug: false, binArgs: dash < 0 ? [] : args.slice(dash + 1) };
  const count = (flag: string, v: string | undefined): number | string => {
    if (v === undefined) return `${flag} needs a value`;
    if (!/^[1-9]\d*$/.test(v)) return `${flag} takes a whole number above 0, found ${v}`;
    return Number(v);
  };
  for (let i = 0; i < own.length; i++) {
    const a = own[i]!;
    const eq = a.indexOf("=");
    const [flag, inline] = a.startsWith("--") && eq > 0 ? [a.slice(0, eq), a.slice(eq + 1)] : [a, undefined];
    const value = () => inline ?? own[++i];
    if (flag === "--debug") o.debug = true;
    else if (flag === "--test") {
      const v = value();
      if (v === undefined || v.startsWith("-")) return "--test needs a test binary's name";
      o.test = v;
    } else if (flag === "-n" || flag === "--copies" || flag === "-r" || flag === "--rounds" || flag === "--timeout") {
      const n = count(flag, value());
      if (typeof n === "string") return n;
      if (flag === "--timeout") o.timeoutS = n;
      else if (flag === "-n" || flag === "--copies") o.copies = n;
      else o.rounds = n;
    } else return `unknown argument ${a}; arguments for the test binary go after --`;
  }
  if (o.test === "") return "name the test binary with --test <name>";
  return o;
}

/** The cargo command that builds the test binary `o.test` without running it, and its environment. */
export function buildCommand(o: Pick<CopiesOptions, "test" | "debug">, covws: () => { env: Record<string, string>; args: string[] } = covwsCargo): { argv: string[]; env: Record<string, string> } {
  const base = ["cargo", "test", "--test", o.test, "--no-run", "--message-format=json-render-diagnostics"];
  if (o.debug) return { argv: base, env: {} };
  const { env, args } = covws();
  return { argv: [...base, ...args], env };
}

/** The test executable and its package's directory, from cargo's JSON messages. */
export function testExecutable(stdout: string, test: string): { exe: string; dir: string } | null {
  for (const line of stdout.split("\n")) {
    let m: { reason?: string; executable?: string | null; profile?: { test?: boolean }; target?: { name?: string }; manifest_path?: string };
    try {
      m = JSON.parse(line);
    } catch {
      continue;
    }
    if (m.reason === "compiler-artifact" && m.executable && m.profile?.test && m.target?.name === test && m.manifest_path) {
      return { exe: m.executable, dir: dirname(m.manifest_path) };
    }
  }
  return null;
}

/** The names of the tests libtest reports as failed in `out`. */
export function failedTests(out: string): string[] {
  const names = new Set<string>();
  for (const m of out.matchAll(/^test (\S+) \.\.\. FAILED\s*$/gm)) names.add(m[1]!);
  return [...names];
}

export async function run(args: string[]): Promise<number> {
  if (args[0] === "--help" || args[0] === "-h") {
    console.log(`${USAGE}\n\n${summary}`);
    return 0;
  }
  const o = parseArgs(args);
  if (typeof o === "string") {
    console.error(`${USAGE}\n\nnv copies: error: ${o}`);
    return 2;
  }

  const build = buildCommand(o);
  console.log(`copies: building ${o.test} (${o.debug ? "debug" : "covws"})`);
  let found: { exe: string; dir: string } | null;
  try {
    const b = await proc(build.argv, { env: build.env, timeoutMs: 60 * 60 * 1000 });
    if (b.code !== 0) {
      console.error(`nv copies: \`${build.argv.join(" ")}\` failed:\n${b.stderr}`);
      return 2;
    }
    found = testExecutable(b.stdout, o.test);
  } catch (e) {
    console.error(`nv copies: could not run cargo: ${messageOf(e)}`);
    return 2;
  }
  if (found === null) {
    console.error(`nv copies: cargo built no test binary named ${o.test}`);
    return 2;
  }

  const label = `${o.test}-${new Date().toISOString().replace(/[:.]/g, "-")}`;
  const runDir = join(ROOT, ".agent-tmp", "copies", label);
  await privateDir(runDir);
  console.log(`copies: ${o.copies} copies x ${o.rounds} rounds of ${found.exe}${o.binArgs.length ? ` ${o.binArgs.join(" ")}` : ""}`);

  let red = 0;
  const kept: string[] = [];
  for (let round = 1; round <= o.rounds; round++) {
    const results = await Promise.all(
      Array.from({ length: o.copies }, async (_, c) => {
        const name = `r${round}-c${c + 1}`;
        const dir = join(runDir, name);
        const tmp = join(dir, "tmp");
        const cache = join(dir, "cache");
        mkdirSync(tmp, { recursive: true });
        mkdirSync(cache, { recursive: true });
        const env = {
          TMP: tmp,
          TEMP: tmp,
          TMPDIR: tmp,
          LOCALAPPDATA: cache,
          XDG_CACHE_HOME: cache,
          LLVM_PROFILE_FILE: join(dir, "p-%4m.profraw"),
          NVS_FOOTPRINT_LOG: join(dir, "footprint.log"),
          CARGO_MANIFEST_DIR: found.dir,
          NO_COLOR: "1",
        };
        let out: string;
        let why: string;
        try {
          const p = await proc([found.exe, ...o.binArgs], { cwd: found.dir, env, timeoutMs: o.timeoutS * 1000, reap: true });
          out = p.stdout + p.stderr;
          why = p.code === 0 ? "" : p.hung !== undefined ? "hung" : p.timedOut ? `killed after ${o.timeoutS} s` : failedTests(out).join(", ") || `exit ${p.code}`;
        } catch (e) {
          out = messageOf(e);
          why = `did not start: ${out}`;
        }
        if (why === "") rmSync(dir, { recursive: true, force: true });
        else writeFileSync(join(dir, "output.txt"), out);
        return { name, why };
      }),
    );
    const reds = results.filter((r) => r.why !== "");
    red += reds.length;
    for (const r of reds) kept.push(join(runDir, r.name));
    const detail = reds.length ? ` (${reds.map((r) => `${r.name}: ${r.why}`).join("; ")})` : "";
    console.log(`round ${round}/${o.rounds}: ${o.copies - reds.length} green, ${reds.length} red${detail}`);
  }

  const total = o.copies * o.rounds;
  console.log(`${red} of ${total} red`);
  if (red === 0) rmSync(runDir, { recursive: true, force: true });
  else for (const k of kept) console.log(`kept: ${k}`);
  return red === 0 ? 0 : 1;
}
