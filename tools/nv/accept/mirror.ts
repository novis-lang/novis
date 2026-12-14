// The WSL copy of the working tree, on the distro's own disk, that `bun nv linux-test`, `garden` and
// `scaling` build a Linux `nvs` in.
//
// A WSL run does not go over `/mnt/<drive>/…`. Every file operation on that 9p mount is a round trip to
// Windows, and `nvs run` from the repository root resolves each `[[app]]` root in `nvs.toml` before the
// program starts, so one fixture that finishes in 0.02s from ext4 takes 1.5s from the mount. A copy that
// is out of date is the risk a copy carries, so `syncMirror` runs before every WSL build and brings the
// copy to the working tree exactly as it is on disk: every file git tracks or would add, committed or not,
// and nothing git ignores.
//
// The sync is git's own, and no per-file question crosses the mount. On Windows, `git add -A` into a
// scratch index (`INDEX`, never the real one) turns the working tree into a tree object, which costs one
// stat per file on NTFS. The copy keeps the tree it last took under `refs/nv/tree`. `git pack-objects`
// packs only the objects the new tree has and that one does not, and the pack goes into the distro as one
// stream on `wsl.exe`'s standard input. There `git index-pack` stores it, `git read-tree -u --reset`
// rewrites only the files that differ, and `git clean -ffdx` removes whatever a fixture left behind. An
// unchanged tree sends no pack at all. The tree is excluded by name rather than through a commit, because
// two snapshots share no history and `rev-list` marks an unrelated commit's tree as already sent only when
// it is handed the tree itself.
//
// File modes come from the real index, which seeds the scratch one the first time, so a script is
// executable in the copy when git says it is. Line endings are the same on both sides: `.gitattributes`
// checks everything out as LF.
//
// Two exceptions to "nothing git ignores" are written after the clean. `CARRIED` is an ignored file the
// repository's own configuration names, which every program run from the root reads before it starts;
// each is copied over the mount when the working tree has it, so the copy fails exactly when the checkout
// would. And `target` is a link to the copy's own target directory, so the grant `nvs.toml` writes under
// `target` covers the Linux build a fixture finds in `NVS_BIN`.
//
// **The copy's `HEAD` is the checkout's `HEAD` commit, as a shallow commit with no history** (`headLine`).
// `nvs --version` prints the commit and its date from `git`, and a test checks both, so a copy with no
// commit would fail a test that CI's checkout passes. The commit's own object and its tree go across,
// so `git status` in the copy says "dirty" exactly when the checkout has changes not committed. It costs
// one `git cat-file` per sync and, after a commit, the objects of its tree that the copy lacks.

import { copyFileSync, existsSync, mkdirSync } from "node:fs";
import { dirname, isAbsolute, join } from "node:path";
import { ROOT } from "../lib/paths.ts";
import { run } from "../lib/proc.ts";
import { Tree } from "../lib/proctree.ts";
import { health, wslArgv } from "../lib/wsl.ts";

/** The scratch index the snapshot is taken through, under the repository root. */
export const INDEX = ".agent-tmp/wsl-mirror/index";

/** The ref in the copy that names the tree it holds. */
const REF = "refs/nv/tree";

/** The first sync packs the whole tree; every later one is a few objects. */
const TIMEOUT_MS = 600 * 1000;

/**
 * Ignored files the copy carries anyway. `nvs.toml`'s `[db]` blocks name `tests/db/ca.crt` as their
 * `tls_ca_file`, and it is exported from the database containers rather than committed, so without it
 * every WSL fixture stops at `E0605` before its program is read.
 */
export const CARRIED = ["tests/db/ca.crt"];

/** A Windows path as the distro sees it: `D:\src\app` is `/mnt/d/src/app`. */
export function wslPath(windowsPath: string): string {
  const flat = windowsPath.replaceAll("\\", "/");
  const m = /^([A-Za-z]):(\/.*)?$/.exec(flat);
  if (m === null) return flat;
  return `/mnt/${m[1]!.toLowerCase()}${(m[2] ?? "").replace(/\/+$/, "")}`;
}

/** The `bash` line that copies each `CARRIED` file `root` has into the copy's working directory. */
export function carryLine(root: string): string {
  const lines = CARRIED.filter((f) => existsSync(join(root, f))).map(
    (f) => `mkdir -p ${q(dirname(f))} && cp ${q(`${wslPath(root)}/${f}`)} ${q(f)}`,
  );
  return lines.map((l) => ` && ${l}`).join("");
}

/**
 * The `bash` line that links the copy's `target` to its target directory, which `mirrorPath` put the
 * copy beside. A fixture that runs this repository's own binary finds the Linux build in `NVS_BIN`, and
 * `nvs.toml` grants it under `target`, so without the link the grant names nothing that exists and the
 * fixture stops at a capability error.
 */
export function targetLine(mirror: string): string {
  const targetDir = mirror.slice(0, mirror.lastIndexOf("/")).replace(/-src$/, "");
  return ` && ln -sfn ${q(targetDir)} target`;
}

/** The copy of the checkout the distro reaches at `repo`, beside its target directory. */
export function mirrorPath(targetDir: string, repo: string): string {
  return `${targetDir}-src/${repo.replace(/^\/+/, "").replaceAll("/", "-")}`;
}

/** The build line in the copy at `repo`. With `progress`, cargo prints a line per crate it compiles,
 * which is what the hang watch sees of a build it cannot read the CPU of. */
export function wslBuildLine(repo: string, targetDir: string, progress = false): string {
  return `cd ${q(repo)} && CARGO_TARGET_DIR=${q(targetDir)} cargo build${progress ? "" : " --quiet"}`;
}

/** `word` as one `bash` word: as it is when it needs no quoting, else single-quoted. */
export function q(word: string): string {
  if (word !== "" && /^[A-Za-z0-9_./=:,@%+-]+$/.test(word)) return word;
  return `'${word.replaceAll("'", `'\\''`)}'`;
}

/** The checkout's `HEAD` commit: its id, its tree and its raw object in base64. */
export interface Head {
  sha: string;
  tree: string;
  object: string;
}

/** A commit object larger than this is not carried, so the `bash` line stays far below Windows's
 * 32K-character command line. The copy then keeps the commit it had. */
const HEAD_MAX_BASE64 = 16_000;

/** The checkout's `HEAD` commit, or null in a repository with no commit yet or one too large to carry. */
export function headOf(root: string): Head | null {
  const sha = Bun.spawnSync(["git", "rev-parse", "-q", "--verify", "HEAD^{commit}"], { cwd: root });
  if (sha.exitCode !== 0) return null;
  const raw = Bun.spawnSync(["git", "cat-file", "commit", "HEAD"], { cwd: root });
  if (raw.exitCode !== 0) return null;
  const tree = /^tree ([0-9a-f]+)\n/.exec(raw.stdout.toString("latin1"));
  const object = raw.stdout.toString("base64");
  if (tree === null || object.length > HEAD_MAX_BASE64) return null;
  return { sha: sha.stdout.toString().trim(), tree: tree[1]!, object };
}

/**
 * The `bash` line that makes `head` the copy's `HEAD`, run in the copy after its tree's objects are
 * stored. It writes the commit's object exactly as the checkout has it, checks its id, and marks it
 * shallow so that git never looks for its parents. It writes nothing when `HEAD` is that commit already.
 */
export function headLine(head: Head): string {
  const write =
    `h=$(printf %s ${head.object} | base64 -d | git hash-object -t commit -w --stdin --literally) && ` +
    `[ "$h" = ${head.sha} ] && printf '%s\\n' ${head.sha} > .git/shallow && git update-ref HEAD ${head.sha}`;
  return ` && { [ "$(git rev-parse -q --verify HEAD)" = ${head.sha} ] || { ${write}; }; }`;
}

function lastLine(text: string): string {
  return text.trim().split("\n").pop() ?? "";
}

async function git(args: string[], root: string, env: Record<string, string> = {}): Promise<{ ok: boolean; out: string; err: string }> {
  const r = await run(["git", ...args], { cwd: root, env, timeoutMs: TIMEOUT_MS });
  return { ok: r.code === 0, out: r.stdout.trim(), err: lastLine(r.stderr) || `exit ${r.code}` };
}

/** The working tree as a git tree id, or the reason there is none. */
async function snapshot(root: string): Promise<{ tree: string } | { fail: string }> {
  const index = join(root, INDEX);
  if (!existsSync(index)) {
    const real = await git(["rev-parse", "--git-path", "index"], root);
    const from = isAbsolute(real.out) ? real.out : join(root, real.out);
    mkdirSync(dirname(index), { recursive: true });
    if (real.ok && existsSync(from)) copyFileSync(from, index);
  }
  const env = { GIT_INDEX_FILE: index };
  const added = await git(["add", "-A"], root, env);
  if (!added.ok) return { fail: `git add -A: ${added.err}` };
  const tree = await git(["write-tree"], root, env);
  return tree.ok ? { tree: tree.out } : { fail: `git write-tree: ${tree.err}` };
}

/** One `bash -c` line inside the distro, with `input` on its standard input. */
async function inWsl(line: string, input?: ReadableStream<Uint8Array>): Promise<{ code: number; out: string; err: string }> {
  const child = Bun.spawn(wslArgv(line, { login: false }), { stdin: input ?? "ignore", stdout: "pipe", stderr: "pipe" });
  const tree = new Tree(child);
  const timer = setTimeout(() => tree.kill(), TIMEOUT_MS);
  try {
    const [out, err, code] = await Promise.all([new Response(child.stdout).text(), new Response(child.stderr).text(), child.exited]);
    return { code, out: out.trim(), err: lastLine(err) || `exit ${code}` };
  } finally {
    clearTimeout(timer);
    tree.close();
  }
}

/**
 * Brings the copy at `mirror` inside the distro to this checkout's working tree. Returns "" when the copy
 * matches it, else why it could not be brought there. A distro that is missing or whose disk is broken
 * (`lib/wsl.ts` `health`) is the reason, and nothing is written to it. Each path of `keep` is a
 * `git clean` pattern, such as `/.agent-tmp/lsp-start/`, whose files a command left in the copy and needs
 * again, and the sync leaves them in place. Every other file the tree does not have is deleted.
 *
 * A sync sends only the objects the copy's last tree lacks. A copy that lost one of its own objects, as a
 * `git gc` cut short leaves it, cannot apply that pack, and the sync then sends the whole tree once.
 */
export async function syncMirror(mirror: string, root: string = ROOT, keep: string[] = []): Promise<string> {
  try {
    const sick = await health();
    if (sick !== "") return sick;
    return await sync(mirror, root, keep);
  } catch (e) {
    return `cannot start -- ${(e as Error).message ?? e}`;
  }
}

async function sync(mirror: string, root: string, keep: string[]): Promise<string> {
  const snap = await snapshot(root);
  if ("fail" in snap) return snap.fail;
  const head = headOf(root);
  const m = q(mirror);
  // `tree=` is the tree the copy holds, or nothing, and `head=yes` says it has `HEAD`'s tree.
  const hasHead = head === null ? "" : ` && { git cat-file -e ${head.tree} 2>/dev/null && echo head=yes || true; }`;
  const held = await inWsl(`mkdir -p ${m} && cd ${m} && { [ -d .git ] || git init -q; } && echo "tree=$(git rev-parse -q --verify ${REF})"${hasHead}`);
  if (held.code !== 0) return `the copy at ${mirror}: ${held.err}`;
  const said = held.out.split("\n").map((l) => l.trim());
  const old = said.find((l) => l.startsWith("tree="))?.slice("tree=".length) ?? "";
  const headTree = said.includes("head=yes") ? "head" : "";
  // `-x` drops the ignore files' rules and still honours each `-e`.
  const kept = keep.map((k) => ` -e ${q(k)}`).join("");
  const tidy = `git read-tree -u --reset ${snap.tree} && git clean -qffdx${kept}${carryLine(root)}${targetLine(mirror)}${head ? headLine(head) : ""}`;
  if (old === snap.tree && (head === null || headTree === "head")) {
    const r = await inWsl(`cd ${m} && ${tidy}`);
    return r.code === 0 ? "" : `the copy at ${mirror}: ${r.err}`;
  }
  // The old tree is excluded only while this repository still has it; after a prune, the whole tree goes.
  const known = old !== "" && (await git(["cat-file", "-e", old], root)).ok;
  const sent = await send(mirror, root, snap.tree, head, known ? old : "", tidy);
  if (sent === "" || !known) return sent;
  return await send(mirror, root, snap.tree, head, "", tidy);
}

/** Packs `tree` and `head`'s tree, less what `old` has where it is not "", and applies the pack in the copy. */
async function send(mirror: string, root: string, tree: string, head: Head | null, old: string, tidy: string): Promise<string> {
  const m = q(mirror);
  const headRev = head !== null && head.tree !== tree ? `${head.tree}\n` : "";
  const revs = `${tree}\n${headRev}${old !== "" ? `^${old}\n` : ""}`;
  const pack = Bun.spawn(["git", "pack-objects", "--stdout", "--revs", "--thin", "-q"], {
    cwd: root,
    stdin: new TextEncoder().encode(revs),
    stdout: "pipe",
    stderr: "pipe",
  });
  const apply = `cd ${m} && git index-pack --stdin --fix-thin >/dev/null && git update-ref ${REF} ${tree} && ${tidy} && git gc --auto --quiet`;
  const [r, packed, packErr] = await Promise.all([inWsl(apply, pack.stdout), pack.exited, new Response(pack.stderr).text()]);
  if (packed !== 0) return `git pack-objects: ${lastLine(packErr) || `exit ${packed}`}`;
  return r.code === 0 ? "" : `the copy at ${mirror}: ${r.err}`;
}
