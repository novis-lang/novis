// `--linux` for a measuring command: the same `bun nv` command, run on a Linux build of the working tree
// inside WSL.
//
// `bun nv serve-mem` and `bun nv lsp-start` measure memory, and memory is the figure that differs most
// between the platform heaps: glibc's arenas on Linux, the Windows heap on Windows. A command given
// `--linux` calls `runOnLinux` with its own name and its arguments without `--linux`. That brings the
// WSL copy of the tree up to date (`accept/mirror.ts` `syncMirror`), builds `nvs` in release there with
// `CARGO_TARGET_DIR` at `WSL_TARGET`, and runs `bun tools/nv/main.ts <command> <args>` inside the copy,
// where `target` links to `WSL_TARGET` and `target/release/nvs` is the Linux build. Its output is the
// command's, as it prints it, and its exit status is the command's.
//
// Windows only: on Linux the command runs without `--linux`. It returns 2 when the copy cannot be
// synced, and the build's status when the build fails. What it spends: the first build of the release
// profile into `WSL_TARGET` takes tens of minutes cold; each build after it relinks the crates the change
// reached.

import { mirrorPath, q, syncMirror, wslPath } from "../accept/mirror.ts";
import { RELEASE_ARGV } from "./relink.ts";
import { ROOT } from "./paths.ts";
import { passthrough } from "./proc.ts";
import { wslArgv } from "./wsl.ts";

/** The WSL leg's target directory, which `linux-test`, `garden` and `scaling` build into too. */
export const WSL_TARGET = "/var/tmp/nvs-target-wsl";

/** A cold release build, and a measuring run after it that may take an hour. */
const TIMEOUT_MS = 2 * 60 * 60 * 1000;

/**
 * The `bash` line that builds the release `nvs` in the copy at `mirror`: `relink`'s own cargo line.
 *
 * It supplies the commit and its date, read from the copy's `git`, as `NVS_BUILD_COMMIT` and
 * `NVS_BUILD_COMMIT_DATE`. Without them `nvs-cli`'s build script watches `.git/index`, which every sync
 * writes, so every run relinked `nvs`. A relinked binary has a new build stamp, and the language server
 * discards an index file of another build stamp, so `lsp-start --linux` could never measure a warm start.
 * With them, an unchanged tree builds nothing. `-dirty` is added when the synced tree is not `HEAD`'s.
 */
export function releaseBuildLine(mirror: string): string {
  const commit =
    `NVS_BUILD_COMMIT="$(git rev-parse --short=9 HEAD 2>/dev/null || echo unknown)` +
    `$(git diff --quiet --cached HEAD 2>/dev/null || echo -dirty)"`;
  const date = `NVS_BUILD_COMMIT_DATE="$(git log -1 --format=%cs HEAD 2>/dev/null || echo unknown)"`;
  return `cd ${q(mirror)} && ${commit} ${date} CARGO_TARGET_DIR=${q(WSL_TARGET)} ${RELEASE_ARGV.map(q).join(" ")}`;
}

/** The `bash` line that runs `bun nv <command> <args>` in the copy at `mirror`. */
export function commandLine(mirror: string, command: string, args: string[]): string {
  return `cd ${q(mirror)} && bun tools/nv/main.ts ${[command, ...args].map(q).join(" ")}`;
}

/**
 * Runs `bun nv <command> <args>` on a Linux release build of the tree, and returns its exit status.
 * `keep` names the folders the command writes in the copy and reads on its next run, which the sync
 * leaves in place (`syncMirror`).
 */
export async function runOnLinux(command: string, args: string[], keep: string[] = []): Promise<number> {
  if (process.platform !== "win32") {
    console.error(`nv ${command}: --linux runs from Windows; on this host run the command without it`);
    return 2;
  }
  const mirror = mirrorPath(WSL_TARGET, wslPath(ROOT));
  console.log(`${command}: syncing the WSL copy of the tree at ${mirror}`);
  const synced = await syncMirror(mirror, ROOT, keep);
  if (synced !== "") {
    console.error(`nv ${command}: the WSL copy of the tree could not be synced: ${synced}`);
    return 2;
  }
  console.log(`${command}: building nvs in release inside WSL`);
  // `wsl.exe` hides the distro's CPU from the hang watch, and cargo and a measuring run both print
  // nothing for minutes at a time, so the watch is off and the timeout bounds each run.
  const built = await passthrough(wslArgv(releaseBuildLine(mirror)), { timeoutMs: TIMEOUT_MS, hang: false });
  if (built !== 0) return built;
  return passthrough(wslArgv(commandLine(mirror, command, args)), { timeoutMs: TIMEOUT_MS, hang: false });
}

/** `args` without `--linux`, or null when `--linux` is not among them. */
export function linuxArgs(args: string[]): string[] | null {
  return args.includes("--linux") ? args.filter((a) => a !== "--linux") : null;
}
