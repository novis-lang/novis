// `bun nv vendored`: each crate under `vendor/` is its published release and the named patch, no more.
//
//     bun nv vendored                 print each crate, its version and its patched files
//     bun nv vendored --check         exit 1 when a file differs from the release and is not recorded so
//     bun nv vendored --diff <crate>  print the whole difference between the release and our copy
//     bun nv vendored --write         record the patched files of the tree, after somebody has read the diff
//
// Cargo checks no checksum of a crate it builds from a path, so nothing else notices a changed file here.
// `data/vendored.json` has the release's checksum and one digest per patched file
// (`rule:packaging/a-dependency-move-proves-two-things`).
//
// Three properties are worth knowing before changing anything here:
//
// * **The release is proved, wherever it comes from.** An archive is read from cargo's cache, or
//   downloaded from crates.io, and either one must have the recorded checksum. `--write` takes that
//   checksum from the index of crates.io and never from the archive.
// * **An omitted file is no problem.** The copies leave out tests and examples, and a missing source
//   file does not build. An added file is a patched one.
// * **It fails closed on a path the tar reader cuts.** A name over the header's fields arrives in an
//   entry of its own, which `untar` does not join, so such a file of ours counts as added.

import { createHash } from "node:crypto";
import { existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { dirname, join } from "node:path";
import { gunzipSync } from "node:zlib";
import { ROOT } from "../lib/paths.ts";
import { ArgError, parseArgs } from "../lib/py.ts";
import type { Infer } from "../lib/schema.ts";
import { load, write } from "../lib/store.ts";
import { vendored } from "../schema/vendored.ts";

export const summary = "hold each crate under vendor/ to its published release and its recorded patch (--check)";

const USAGE = "usage: nv vendored [-h] [--check | --diff CRATE | --write]";
const REGISTER = "data/vendored.json";

export type Crate = Infer<typeof vendored.schema>["crates"][number];

/** The files of one crate, by their path inside it. */
export type Files = ReadonlyMap<string, Uint8Array>;

const sha256 = (bytes: Uint8Array | string) => createHash("sha256").update(bytes).digest("hex");

/** The digest of a file's text. A checkout on Windows may have CRLF line ends, and the release LF. */
export const digest = (bytes: Uint8Array) => sha256(Buffer.from(Buffer.from(bytes).toString("latin1").replaceAll("\r\n", "\n"), "latin1"));

/** The regular files of the archive `tar`, without the folder that every path starts with. */
export function untar(tar: Uint8Array): Map<string, Uint8Array> {
  const files = new Map<string, Uint8Array>();
  for (let at = 0; at + 512 <= tar.length; ) {
    const field = (from: number, size: number) => Buffer.from(tar.subarray(at + from, at + from + size)).toString("utf8").replace(/\0.*$/s, "");
    const name = field(0, 100);
    if (name === "") break;
    const size = Number.parseInt(field(124, 12).trim(), 8);
    if (!Number.isSafeInteger(size)) throw new Error(`the entry \`${name}\` of the archive has no size`);
    const type = field(156, 1);
    if (type === "0" || type === "") {
      const prefix = field(345, 155);
      const path = prefix ? `${prefix}/${name}` : name;
      files.set(path.slice(path.indexOf("/") + 1), tar.subarray(at + 512, at + 512 + size));
    }
    at += 512 + Math.ceil(size / 512) * 512;
  }
  return files;
}

/** Each file of `ours` that `release` does not have, or has with another text. */
export function patchedFiles(ours: Files, release: Files): Crate["patched"] {
  return [...ours]
    .map(([path, bytes]) => ({ path, sha256: digest(bytes) }))
    .filter(({ path, sha256 }) => !release.has(path) || digest(release.get(path)!) !== sha256)
    .sort((a, b) => (a.path < b.path ? -1 : 1));
}

/** What is wrong with `ours` as the crate that `row` records. */
export function compare(row: Crate, ours: Files, release: Files): string[] {
  const recorded = new Map(row.patched.map((p) => [p.path, p.sha256]));
  const problems: string[] = [];
  for (const { path, sha256 } of patchedFiles(ours, release)) {
    const at = `vendor/${row.name}/${path}`;
    if (!recorded.has(path)) problems.push(`${at} ${release.has(path) ? "differs from the release" : "is not in the release"}, and ${REGISTER} does not name it.`);
    else if (recorded.get(path) !== sha256) problems.push(`${at} is not the recorded patch any more.`);
    recorded.delete(path);
  }
  for (const path of recorded.keys()) problems.push(`vendor/${row.name}/${path} is recorded as patched, and it is ${ours.has(path) ? "the release's" : "not there"}.`);
  return problems;
}

/** The version that a crate's own manifest states. */
export const versionOf = (manifest: string) => /^version = "([^"]+)"/m.exec(manifest)?.[1];

/** Each crate under `vendor/` with its files: the tracked ones, and any other that git does not ignore. */
function tree(): Map<string, Map<string, Uint8Array>> {
  const listed = Bun.spawnSync(["git", "ls-files", "-z", "--cached", "--others", "--exclude-standard", "--", "vendor"], { cwd: ROOT });
  if (listed.exitCode !== 0) throw new Error(`git ls-files failed: ${listed.stderr.toString()}`);
  const crates = new Map(
    readdirSync(join(ROOT, "vendor")).filter((n) => statSync(join(ROOT, "vendor", n)).isDirectory()).map((n) => [n, new Map<string, Uint8Array>()] as const),
  );
  for (const path of listed.stdout.toString().split("\0").filter(Boolean)) {
    const [, name, ...rest] = path.split("/");
    const at = join(ROOT, path);
    if (existsSync(at)) crates.get(name!)?.set(rest.join("/"), readFileSync(at));
  }
  return crates;
}

async function fetched(url: string): Promise<Uint8Array> {
  const reply = await fetch(url, { signal: AbortSignal.timeout(60_000) });
  if (!reply.ok) throw new Error(`${url} answered ${reply.status}`);
  return new Uint8Array(await reply.arrayBuffer());
}

/** The checksum that the index of crates.io states for a version. */
async function indexSum(name: string, version: string): Promise<string> {
  const folder = name.length < 4 ? (name.length === 3 ? `3/${name[0]}` : `${name.length}`) : `${name.slice(0, 2)}/${name.slice(2, 4)}`;
  const lines = Buffer.from(await fetched(`https://index.crates.io/${folder}/${name}`)).toString("utf8").trim().split("\n");
  const row = lines.map((l) => JSON.parse(l) as { vers: string; cksum: string }).find((r) => r.vers === version);
  if (!row) throw new Error(`crates.io has no ${name} ${version}`);
  return row.cksum;
}

/** The published files of a version, from an archive whose checksum is `sum`. */
async function release(name: string, version: string, sum: string): Promise<Files> {
  const cache = join(process.env["CARGO_HOME"] ?? join(homedir(), ".cargo"), "registry", "cache");
  for (const registry of existsSync(cache) ? readdirSync(cache) : []) {
    const at = join(cache, registry, `${name}-${version}.crate`);
    if (!existsSync(at)) continue;
    const bytes = readFileSync(at);
    if (sha256(bytes) === sum) return untar(gunzipSync(bytes));
  }
  const bytes = await fetched(`https://static.crates.io/crates/${name}/${name}-${version}.crate`);
  if (sha256(bytes) !== sum) throw new Error(`the archive of ${name} ${version} has not the checksum ${sum}`);
  return untar(gunzipSync(bytes));
}

/** Prints what `git diff` says between the release and our copy, each written to a scratch folder. */
function printDiff(ours: Files, theirs: Files): void {
  mkdirSync(join(ROOT, ".agent-tmp"), { recursive: true });
  const at = mkdtempSync(join(ROOT, ".agent-tmp", "vendored-"));
  try {
    for (const [side, files] of [["release", theirs], ["ours", ours]] as const) {
      for (const { path } of patchedFiles(ours, theirs)) {
        const bytes = files.get(path);
        if (!bytes) continue;
        mkdirSync(dirname(join(at, side, path)), { recursive: true });
        writeFileSync(join(at, side, path), Buffer.from(bytes).toString("latin1").replaceAll("\r\n", "\n"), "latin1");
      }
      mkdirSync(join(at, side), { recursive: true });
    }
    process.stdout.write(Bun.spawnSync(["git", "diff", "--no-index", "--no-color", "release", "ours"], { cwd: at }).stdout);
  } finally {
    rmSync(at, { recursive: true, force: true });
  }
}

function help(): string {
  return [
    USAGE,
    "",
    "Hold each crate under vendor/ to its published release and its recorded patch.",
    "",
    "options:",
    "  -h, --help    show this help message and exit",
    "  --check       exit 1 when a file differs from the release and the record does not say so",
    "  --diff CRATE  print the difference between the release and our copy",
    `  --write       record the patched files in ${REGISTER}`,
  ].join("\n");
}

export async function run(args: string[]): Promise<number> {
  let flags: Set<string>;
  let values: Map<string, string>;
  try {
    ({ flags, values } = parseArgs(args, { flags: ["--check", "--write"], valued: ["--diff"] }));
    if (Number(flags.has("--check")) + Number(flags.has("--write")) + Number(values.has("--diff")) > 1) throw new ArgError("give one of --check, --diff and --write");
  } catch (e) {
    if (!(e instanceof ArgError)) throw e;
    console.error(`${USAGE}\nnv vendored: error: ${e.message}`);
    return 2;
  }
  if (flags.has("--help")) {
    console.log(help());
    return 0;
  }
  const ours = tree();
  const version = (name: string) => versionOf(Buffer.from(ours.get(name)?.get("Cargo.toml") ?? []).toString("utf8")) ?? "";

  if (flags.has("--write")) {
    const crates = await Promise.all(
      [...ours].map(async ([name, files]): Promise<Crate> => {
        const sum = await indexSum(name, version(name));
        return { name, version: version(name), release: sum, patched: patchedFiles(files, await release(name, version(name), sum)) };
      }),
    );
    write(vendored, vendored.name, { crates: crates.sort((a, b) => (a.name < b.name ? -1 : 1)) });
    console.log(`vendored: ${crates.length} crates recorded`);
    return 0;
  }

  const [record] = load(vendored);
  if (!record || record.issues.length > 0) {
    console.error(record ? record.issues.map((i) => `${REGISTER}: ${i.at} ${i.message}`).join("\n") : `${REGISTER} does not exist.`);
    return 1;
  }
  const rows = new Map(record.value.crates.map((c) => [c.name, c]));
  const wanted = values.get("--diff");
  if (wanted !== undefined) {
    const row = rows.get(wanted);
    if (!row || !ours.has(wanted)) {
      console.error(`nv vendored: error: vendor/ has no recorded crate \`${wanted}\``);
      return 2;
    }
    printDiff(ours.get(wanted)!, await release(row.name, row.version, row.release));
    return 0;
  }
  if (!flags.has("--check")) {
    for (const c of rows.values()) console.log(`${c.name} ${c.version}: ${c.patched.map((p) => p.path).join(", ")}`);
    return 0;
  }

  const problems = [...rows.keys()].filter((n) => !ours.has(n)).map((n) => `${REGISTER} names ${n}, and vendor/ has no such folder.`);
  const found = await Promise.all(
    [...ours].map(async ([name, files]) => {
      const row = rows.get(name);
      if (!row) return [`vendor/${name} has no row in ${REGISTER}.`];
      if (row.version !== version(name)) return [`vendor/${name} is version ${version(name)}, and ${REGISTER} says ${row.version}.`];
      return compare(row, files, await release(name, row.version, row.release));
    }),
  );
  problems.push(...found.flat());
  if (problems.length > 0) {
    console.error(problems.join("\n"));
    console.error(`\nvendored: ${problems.length} problem(s). Read \`bun nv vendored --diff <crate>\`, and record a patch you want with \`bun nv vendored --write\`.`);
    return 1;
  }
  console.log(`vendored: ${rows.size} crates are their release and the recorded patch`);
  return 0;
}
