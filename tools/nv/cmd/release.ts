// `bun nv release`: the release cycle, as one command per step.
//
// `.github/workflows/release.yml` is the schedule, and this file is every decision it makes. The
// workflow holds no version arithmetic, no changelog rules and no packaging logic, for the reason
// `nv verify` holds the verification steps: YAML that computes things can only be tested by pushing
// it, and a release is the one pipeline you cannot afford to debug in production.
//
// Everything here runs locally against a clone. `--preview` prints the exact notes and the exact
// version a dispatch would produce, and writes nothing:
//
//     bun nv release --preview major
//
// The four steps, in the order the workflow runs them:
//
//     bun nv release --plan major --github-output    # 1. the version math, no writes
//     bun nv release --notes 0.1.0 --out notes.md    # 2. render the changelog section
//     bun nv release --package ... --out dist/       # 3. archive a built binary
//     bun nv release --apply 0.1.0 --notes-file notes.md  # 4. rewrite the manifests, prepend
//
// `--check` is the gate: the workspace version, every `[workspace.dependencies]` path dependency's
// version pin and the newest tag agree, and `CHANGELOG.md` has a section for a released version.
// `--docker-tags` prints the registry tags one image variant claims. `--newest VERSION` prints
// `newest=true` when no release tag is ahead of `VERSION`, which is what lets the promote workflow
// publish the VS Code extension to the Marketplace: an old draft published late moves no listing back.
//
// **`--fixes-built SHA` is the gate between the tag and the binaries.** The binaries and the extension
// are built from `SHA`, the commit the release was dispatched at. `publish` then resets to the tip of
// `main`, which an unattended loop may have moved since, and tags the release commit it makes on that
// tip. So the tag holds every commit that landed in between, and the archives hold none of them. A
// user who builds from the tag, or reads an advisory that says "fixed in this version", is told about
// code the archive they downloaded does not have. So `--fixes-built` reads every commit in
// `SHA..HEAD`, whatever its type, and fails when one changes a path in `SHIPPED`: the source the
// binaries and the extension are built from. A `perf`, a `refactor` or a commit with no conventional
// subject changes shipped code as much as a `fix` does. A commit that touches only docs, tests outside
// the crates, the website or the tools changes nothing a user downloads, so it passes, which keeps the
// release possible while the loop runs. A merge is read as its diff against its first parent. The
// operator dispatches the release again.
//
// **`--tested SHA` decides whether the release runs the full suite.** It is the release's longest
// step, and the commit's own push run has already run it. So `--tested` looks for a run of `ci.yml`
// on `SHA` on `main` that finished green, from a push, the nightly or a dispatch (`TESTED_CI_EVENTS`):
// every run runs every job. A green `release.yml` run of `SHA` counts too, because its `verify` job
// is that run. A `pull_request` run does not count: it tested a merge, not `SHA`. Skipping is safe
// because the run proved the same commit against the same definition the release would call. When
// `gh` cannot answer, the commit counts as untested, because running the suite is the safe side.
//
// **The version scheme is not plain SemVer, and this is not the place that decides it.**
// `rule:packaging/below-1-0-the-breaking-slot-moves-left` owns it: one number for the whole workspace,
// and before 1.0 the breaking slot moves left by one, so `--plan major` on 0.0.1 gives 0.1.0 and below
// 1.0 `minor` and `patch` are the same increment. `--plan` will not reach 0.1.0 without
// `--allow-contract`, because `rule:packaging/the-version-contract-starts-at-0-1-0` makes that release
// the one that throws the switch to the version contract, and that is a person's decision.
//
// **What a version number lives in.** `[workspace.package]` carries the version every crate inherits,
// and `[workspace.dependencies]` restates it on each path dependency, because a path dependency needs a
// version to be publishable. `--apply` finds the pins by reading the manifest as TOML, so it bumps
// exactly the set `--check` checks, and edits only the lines that hold them. It then reads the result
// back and refuses a manifest where any pin still differs, and `cargo metadata` must read the workspace
// or the manifest is put back. `cargo update --workspace --offline` rewrites `Cargo.lock` for workspace
// members only, so a release cannot carry a dependency bump — that pass is a person's, per
// `docs/agent/dependency-update.md`. A separate cargo workspace that depends on workspace crates by
// path, such as `fuzz/` and `extensions/spreadsheet/`, locks their version too, so the same offline update runs on each lockfile in
// `SEPARATE_LOCKS`, and each is read back: a workspace crate still locked at another version puts every
// file back. Offline cargo resolves only from fetched crates, so a job that runs `--apply` first runs
// `cargo fetch --locked` for the root and for each of those manifests. The editor extension ships the
// same version, so `--apply` also rewrites `editors/vscode/package.json` and the two versions in its
// `package-lock.json`.
//
// **No rendered file carries the version.** `website/public/llms-full.txt` prints each `Core` constant's
// value from a built binary's registry, and a release would leave that file a version behind until it
// was rendered again. So `bun nv reference` spells `Core\Env::VERSION` the same for every build, as it
// spells the per-platform constants, and a release has no rendered file to regenerate.
//
// **Every release starts from the previous tag.** The notes are the commit log since it, and the
// version advances past it. A clone with no `v*` tag is one fetched without its tags, so every step
// that needs the tag stops there and says to fetch them. It never renders the whole history as notes,
// and it never names a version that is already released.
//
// **The notes start with what a user reads.** The entries of `website/src/data/changes.json` come first,
// in the six sections of `docs/agent/changelog-summary.md`, Security fixes first, and the commit log
// follows under *Details* (`rule:testing/every-change-reaches-the-website`). A release step moves the
// entries out of that file once the notes are rendered (`bun nv site --changes --release`).
//
// **The commit log is compacted.** `git log` here is written by an unattended loop and is largely
// bookkeeping. So `feat`, `fix` and `perf` are listed in full and grouped by scope, anything breaking
// is lifted to the top of *Details*, a commit of any type scoped `fmt` is listed under *Formatter* after
// them, a subject that is not a conventional commit is listed under *Other*, and every other type
// collapses into one *Internal changes* line with per-type counts. The counts add up to the commit
// total, and the compare link at the foot reaches the rest.
//
// **This never publishes.** `--apply` writes the tree and stops. Tagging, pushing and the GitHub draft
// are the workflow's, because they need credentials, and this command must run for anyone with a clone
// and no secrets. No code path here reads a token.

import { createHash } from "node:crypto";
import { existsSync, mkdirSync, readFileSync, rmSync, statSync, writeFileSync, appendFileSync } from "node:fs";
import { join, resolve as resolvePath } from "node:path";
import { deflateRawSync, gzipSync } from "node:zlib";
import { parse as parseToml } from "smol-toml";
import { ROOT } from "../lib/paths.ts";
import { type ChangeEntry, notesSections, readChanges } from "../lib/changes.ts";
import { composeText, entriesOf, type NoteEntry } from "../lib/release-text.ts";
import { run as runProc } from "../lib/proc.ts";
import { ArgError, parseArgs, pyInt } from "../lib/py.ts";

export const summary = "the release cycle: nv release --plan|--preview|--notes|--apply|--package|--check|--docker-tags|--newest|--fixes-built|--tested|--entries|--compose";

const USAGE =
  "usage: nv release [-h] (--plan {patch,minor,major} | --preview {patch,minor,major} | --notes VERSION | " +
  "--apply VERSION | --package | --check | --docker-tags VERSION | --newest VERSION | --fixes-built SHA | --tested SHA | --entries VERSION | --compose FILE) [options]";

class Fatal extends Error {}

const die = (message: string): never => {
  throw new Fatal(`nv release: ${message}`);
};

// Shipped beside the binary in every archive. THIRD-PARTY-LICENSES.txt is not optional:
// `rule:packaging/the-third-party-notice-is-generated-never-written-by-hand` makes it the notice this
// project owes at distribution, and an archive is distribution. A missing one fails the packaging step.
export const ARCHIVE_EXTRAS = ["README.md", "LICENSE", "THIRD-PARTY-LICENSES.txt", "CHANGELOG.md"];

// `feat(scope)!: subject` / `fix: subject`. The `!` and the scope are both optional. A subject that
// does not match is listed under *Other*.
const CONVENTIONAL = /^(?<type>[a-z]+)(?:\((?<scope>[^)]*)\))?(?<bang>!)?: (?<subject>.+)$/;

// Listed in full, in this order. Every other type collapses into the *Internal changes* count.
export const HEADLINE_SECTIONS: [string, string][] = [
  ["feat", "Features"],
  ["fix", "Fixes"],
  ["perf", "Performance"],
];

// A commit scoped `fmt` changes what `nvs fmt` writes, whatever its type, so it is listed in full under
// its own section after Performance. A project reads that list and reformats in one commit.
const FORMATTER_SCOPE = "fmt";

// The most entries one section lists before the rest turn into a count. A GitHub release body is
// capped at 125,000 characters, and this repository's whole history rendered unbounded is past it,
// so the first release would be the one that failed. `--max-per-section` raises it.
export const SECTION_CAP = 100;

/** GitHub's own limit on the characters of a release body. */
const GITHUB_CAP = 125_000;

/** The most characters `--notes --body-out` writes, below `GITHUB_CAP`. */
export const BODY_CAP = 120_000;

// Suffix per runtime base. The default image has none, so `novis:0.4.1` is the one most people type.
// The variant appends rather than prefixes, so `latest-debian` sorts beside `latest` in a registry.
export const DOCKER_VARIANTS: Record<string, string> = { distroless: "", debian: "-debian" };

const BUMPS = ["patch", "minor", "major"];

// ---------------------------------------------------------------------------------------------------
// Versions
// ---------------------------------------------------------------------------------------------------

export type Version = [number, number, number];

export function parseVersion(version: string): Version {
  const m = /^(\d+)\.(\d+)\.(\d+)$/.exec(version.trim());
  if (!m) die(`'${version}' is not MAJOR.MINOR.PATCH`);
  return [Number(m![1]), Number(m![2]), Number(m![3])];
}

export function compareVersions(a: Version, b: Version): number {
  for (let i = 0; i < 3; i++) if (a[i] !== b[i]) return a[i]! - b[i]!;
  return 0;
}

/** `rule:packaging/below-1-0-the-breaking-slot-moves-left`'s scheme, which is SemVer only from 1.0. */
export function nextVersion(current: string, bump: string): string {
  const [major, minor, patch] = parseVersion(current);
  // Below 1.0 the breaking slot is MINOR, so no slot is left for a compatible feature to differ from
  // a fix in, and `minor` and `patch` give the same number.
  if (major === 0) return bump === "major" ? `0.${minor + 1}.0` : `0.${minor}.${patch + 1}`;
  if (bump === "major") return `${major + 1}.0.0`;
  if (bump === "minor") return `${major}.${minor + 1}.0`;
  return `${major}.${minor}.${patch + 1}`;
}

export interface Tag {
  version: Version;
  name: string;
}

/** Every `vX.Y.Z` in `git tag --list` output, newest version first. Any other tag is not a release. */
export function releaseTags(listing: string): Tag[] {
  const found: Tag[] = [];
  for (const raw of listing.split("\n")) {
    const name = raw.trim();
    if (/^v\d+\.\d+\.\d+$/.test(name)) found.push({ version: parseVersion(name.slice(1)), name });
  }
  return found.sort((a, b) => compareVersions(b.version, a.version));
}

// ---------------------------------------------------------------------------------------------------
// The manifest
// ---------------------------------------------------------------------------------------------------

type Table = Record<string, unknown>;

function table(value: unknown): Table {
  return value !== null && typeof value === "object" && !Array.isArray(value) ? (value as Table) : {};
}

/** The version under `[workspace.package]`, the one every crate inherits. */
export function workspaceVersion(manifest: string): string {
  const version = table(table(table(parseToml(manifest)).workspace).package).version;
  if (typeof version !== "string") die("Cargo.toml has no version under [workspace.package]");
  return version as string;
}

/**
 * Every `[workspace.dependencies]` entry that has both a `path` and a `version`, with that version.
 * A path under the workspace's `exclude` is a package with its own version, so it is not a pin.
 */
export function versionPins(manifest: string): [string, string][] {
  const workspace = table(table(parseToml(manifest)).workspace);
  const deps = table(workspace.dependencies);
  const excluded = Array.isArray(workspace.exclude) ? workspace.exclude.filter((e) => typeof e === "string") : [];
  const outside = (path: string) => excluded.some((e) => path === e || path.startsWith(`${e}/`));
  const pins: [string, string][] = [];
  for (const [name, spec] of Object.entries(deps)) {
    const t = table(spec);
    if (typeof t.path === "string" && typeof t.version === "string" && !outside(t.path)) pins.push([name, t.version]);
  }
  return pins;
}

/** What disagrees with the workspace version: each pin that differs, one line each. */
export function pinProblems(manifest: string): string[] {
  const version = workspaceVersion(manifest);
  return versionPins(manifest)
    .filter(([, pinned]) => pinned !== version)
    .map(([name, pinned]) => `${name} is pinned at ${pinned}, workspace is ${version}`);
}

const escapeRe = (s: string) => s.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");

/**
 * The manifest with the workspace version and every pin `versionPins` finds set to `version`, and the
 * number of fields that changed hands. Each edit is scoped to one line: the `version` line under
 * `[workspace.package]`, and the line that opens each pinned dependency. The result is read back, and
 * a pin this edit could not reach, such as one written as a table of its own, is an error rather than
 * a release with a stale pin in it.
 */
export function bumpManifest(manifest: string, version: string): { text: string; changed: number } {
  parseVersion(version);
  const pinned = new Set(versionPins(manifest).map(([name]) => name));
  const lines = manifest.split("\n");
  let section = "";
  let changed = 0;
  let packageDone = false;
  const setVersion = (line: string) => line.replace(/(\bversion\s*=\s*)"[^"]*"/, `$1"${version}"`);
  for (let i = 0; i < lines.length; i++) {
    const line = lines[i]!;
    const header = /^\s*\[([^\]]+)\]\s*(#.*)?\r?$/.exec(line);
    if (header) {
      section = header[1]!.trim();
      continue;
    }
    if (section === "workspace.package" && !packageDone && /^\s*version\s*=/.test(line)) {
      lines[i] = setVersion(line);
      packageDone = true;
      changed++;
      continue;
    }
    if (section !== "workspace.dependencies") continue;
    const key = /^\s*"?([A-Za-z0-9_-]+)"?\s*=/.exec(line)?.[1];
    if (key && pinned.has(key) && new RegExp(`^\\s*"?${escapeRe(key)}"?\\s*=\\s*\\{.*\\bversion\\s*=`).test(line)) {
      lines[i] = setVersion(line);
      pinned.delete(key);
      changed++;
    }
  }
  if (!packageDone) die("could not find the version under [workspace.package] to rewrite");
  const text = lines.join("\n");
  const stale = pinProblems(text);
  if (workspaceVersion(text) !== version || stale.length > 0 || pinned.size > 0) {
    die(`the rewritten manifest still disagrees with ${version}; its shape changed:\n  ${[...stale, ...[...pinned].map((n) => `${n} is not an inline table on one line`)].join("\n  ")}`);
  }
  return { text, changed };
}

/** The editor extension's manifests, which carry the workspace version as their own. */
export const EXTENSION_MANIFESTS = ["editors/vscode/package.json", "editors/vscode/package-lock.json"];

/**
 * An extension manifest with its version set to `version`. `package.json` has one version, and
 * `package-lock.json` has two: the top-level one and the root package's under `packages[""]`. Each is
 * edited on its own line, so the file keeps npm's formatting. The result is read back, and a version
 * this edit could not reach is an error rather than a release whose extension says another version.
 */
export function bumpPackageJson(text: string, version: string, file: string): string {
  parseVersion(version);
  let out = text.replace(/^(  "version": )"[^"]*"/m, `$1"${version}"`);
  const lock = /"lockfileVersion"/.test(text);
  if (lock) out = out.replace(/^(    "": \{\r?\n(?:      .*\r?\n)*?      "version": )"[^"]*"/m, `$1"${version}"`);
  let parsed: { version?: unknown; packages?: Record<string, { version?: unknown }> };
  try {
    parsed = JSON.parse(out);
  } catch (e) {
    return die(`${file} is not JSON after the version was rewritten: ${(e as Error).message}`);
  }
  const found = [parsed.version, ...(lock ? [parsed.packages?.[""]?.version] : [])];
  if (found.some((v) => v !== version)) die(`${file} still disagrees with ${version}; its shape changed (found ${found.map(String).join(", ")})`);
  return out;
}

/**
 * The lockfiles of the separate cargo workspaces that depend on workspace crates by path, so each
 * pins the workspace version too. `fuzz/` is one because `libfuzzer-sys` needs nightly, which the root
 * workspace must never resolve. `extensions/spreadsheet/` is one because it builds `nvs-zip-frame` by
 * path for `wasm32-wasip2`, outside the root workspace. `--apply` updates each the way it updates the root `Cargo.lock`, and
 * `release.yml`'s `publish` commits each. The release tests fail when a committed lockfile lists a
 * workspace crate and is missing here, and when a job that runs `--apply` does not fetch each one first.
 */
export const SEPARATE_LOCKS = ["fuzz/Cargo.lock", "extensions/spreadsheet/Cargo.lock"];

/** Each `[[package]]` with no `source` in a `Cargo.lock`: a path package, with its version. */
export function pathPackages(lock: string): Map<string, string> {
  const out = new Map<string, string>();
  const packages = table(parseToml(lock)).package;
  for (const p of Array.isArray(packages) ? packages : []) {
    const t = table(p);
    if (t.source === undefined && typeof t.name === "string" && typeof t.version === "string") out.set(t.name, t.version);
  }
  return out;
}

/**
 * The crates a release moves: the path packages of the root `Cargo.lock` at the workspace version.
 * A path package with its own version, such as a patched crate under `vendor/`, keeps it.
 */
export function releasedCrates(rootLock: string, version: string): Set<string> {
  return new Set([...pathPackages(rootLock)].filter(([, v]) => v === version).map(([name]) => name));
}

/** Each of `crates` that `lock` lists by path at a version other than `version`, one line each. */
export function staleLockPins(lock: string, crates: Set<string>, version: string): string[] {
  return [...pathPackages(lock)].filter(([name, v]) => crates.has(name) && v !== version).map(([name, v]) => `${name} is locked at ${v}`);
}

/** Insert `section` above the newest release, below the file's header. */
export function prependChangelog(existing: string, section: string): string {
  const marker = /^## \[/m.exec(existing);
  if (marker) return existing.slice(0, marker.index) + section + "\n" + existing.slice(marker.index);
  return existing.replace(/\n+$/, "") + "\n\n" + section;
}

// ---------------------------------------------------------------------------------------------------
// Container image tags
// ---------------------------------------------------------------------------------------------------

/**
 * The registry tags one variant of one release claims, the variant's own version tag first.
 *
 * Here rather than in `docker/metadata-action`, because that action's `type=semver` is SemVer, and
 * below 1.0 `0.MINOR` carries a breaking change. A bare `0` tag would follow 0.0 to 0.1 across that
 * break, which a floating tag must never do. So the compatible line is always MAJOR.MINOR, and MAJOR
 * alone is a tag only from 1.0.
 *
 * `floating` adds the tags that move. The release run pushes only the fixed ones, and the promote
 * workflow adds these when a person publishes the draft, so `latest` never names a version whose notes
 * nobody can read yet. A version older than the newest tag gets no moving tags, so publishing an old
 * draft late cannot move `latest` backwards; `behind` names that tag so the caller can say so.
 *
 * `dev` is the image every push to `main` publishes once its CI run is green. It claims `dev` alone:
 * no `sha-` tag, because one per push would keep a tagged image for every push ever made.
 */
export function dockerTags(
  version: string,
  image: string,
  variant: string,
  floating: boolean,
  short: string,
  known: Tag[],
): { tags: string[]; behind: string | null } {
  if (!(variant in DOCKER_VARIANTS)) die(`'${variant}' is not a known image variant (${Object.keys(DOCKER_VARIANTS).sort().join(", ")})`);
  const suffix = DOCKER_VARIANTS[variant]!;
  if (version === "dev") return { tags: [`${image}:dev${suffix}`], behind: null };
  const [major, minor] = parseVersion(version);
  const chosen = [`${version}${suffix}`, `sha-${short}${suffix}`];
  let behind: string | null = null;
  if (floating) {
    behind = newerTag(version, known);
    if (behind === null) {
      chosen.push(`${major}.${minor}${suffix}`);
      if (major >= 1) chosen.push(`${major}${suffix}`);
      chosen.push(`latest${suffix}`);
    }
  }
  return { tags: chosen.map((tag) => `${image}:${tag}`), behind };
}

/**
 * The newest release tag when it is ahead of `version`, and `null` when `version` is the newest.
 * `known` is `releaseTags`' list, newest first. Both things that move with a published release read
 * this: the floating image tags, and the VS Code extension's Marketplace listing (`--newest`).
 */
export function newerTag(version: string, known: Tag[]): string | null {
  const newest = known[0];
  return newest !== undefined && compareVersions(parseVersion(version), newest.version) < 0 ? newest.name : null;
}

// ---------------------------------------------------------------------------------------------------
// Notes
// ---------------------------------------------------------------------------------------------------

export interface Commit {
  sha: string;
  subject: string;
  body: string;
}

export interface Entry extends Commit {
  type: string | null;
  scope: string | null;
  clean: string;
  breaking: boolean;
}

/** The records of `git log --format=%H%x1f%s%x1f%b%x1e`, oldest first as git gave them. The unit and
 *  record separators are used because a body contains newlines and pipes, and the body is what
 *  carries `BREAKING CHANGE:`. */
export function parseLog(raw: string): Commit[] {
  const out: Commit[] = [];
  for (let record of raw.split("\x1e")) {
    record = record.replace(/^\n+|\n+$/g, "");
    if (record.trim() === "") continue;
    const [sha = "", subject = "", body = ""] = record.split("\x1f");
    out.push({ sha: sha.trim(), subject: subject.trim(), body });
  }
  return out;
}

export function classify(commit: Commit): Entry {
  const m = CONVENTIONAL.exec(commit.subject);
  const breaking = commit.body.includes("BREAKING CHANGE:") || commit.body.includes("BREAKING-CHANGE:");
  if (!m) return { ...commit, type: null, scope: null, clean: commit.subject, breaking };
  const g = m.groups!;
  return { ...commit, type: g.type!, scope: (g.scope ?? "").trim() || null, clean: g.subject!, breaking: breaking || g.bang !== undefined };
}

function bullet(entry: Entry, url: string): string {
  const short = entry.sha.slice(0, 8);
  const link = url ? ` ([\`${short}\`](${url}/commit/${entry.sha}))` : ` (\`${short}\`)`;
  const scope = entry.scope ? `**${entry.scope}**: ` : "";
  return `- ${scope}${entry.clean}${link}`;
}

/**
 * `notes` as the body of the GitHub release, at most `cap` characters. Notes that fit are returned as
 * they are. Longer ones lose, in this order and only as far as needed, the commit log under *Details*,
 * the CVSS vector behind each score, and entries from the end: the last section's last entry first, so
 * the security fixes, which are first and sorted by score, are cut last. A line under the heading then
 * links to the whole text in the tag's `CHANGELOG.md`. The publish job creates the draft after the tag is
 * pushed, so a body GitHub does not take would leave a tag with no release.
 */
export function releaseBody(notes: string, version: string, url: string, cap: number = BODY_CAP): string {
  if (notes.length <= cap) return notes;
  const whole = url ? `[\`CHANGELOG.md\`](${url}/blob/v${version}/CHANGELOG.md)` : "`CHANGELOG.md`";
  const [heading = "", ...rest] = notes.split("\n");
  let lines = [heading, "", `These notes are shortened. The whole text is in ${whole}.`, ...rest];
  const length = () => lines.reduce((n, line) => n + line.length + 1, 0);

  const details = lines.indexOf("### Details");
  if (details !== -1) lines = [...lines.slice(0, details), ...lines.slice(details).filter((l) => l.startsWith("[Full changes]")), ""];
  if (length() > cap) lines = lines.map((l) => l.replace(/ \(\[`CVSS:[^`]*`\]\([^)]*\)\)/, ""));

  for (let at = lines.length - 1; at > 0 && length() > cap; at--) {
    if (!lines[at]!.startsWith("- ")) continue;
    // The last entries of this list are cut at once, and one line says how many.
    let first = at;
    let size = length() - lines[at]!.length + 80;
    while (size > cap && lines[first - 1]!.startsWith("- ")) size -= lines[--first]!.length + 1;
    lines.splice(first, at - first + 1, `- …and ${at - first + 1} more, in ${whole}.`);
    at = first;
  }
  return lines.join("\n");
}

/** The entries of `version` in `CHANGELOG.md`, or an error when it has no section. */
function changelogEntries(version: string): NoteEntry[] {
  return entriesOf(readFileSync(join(ROOT, "CHANGELOG.md"), "utf8"), version) ?? die(`CHANGELOG.md has no section for ${version}`);
}

const byCodePoint = (a: string, b: string) => (a < b ? -1 : a > b ? 1 : 0);

/**
 * One version's changelog section, dated `today`. It starts with the user's entries of `changes.json` in
 * their sections (`lib/changes.ts` `notesSections`), then *Internal changes*, the count of the commits no
 * headline type lists, and then the commit log under *Details*.
 */
export function renderNotes(
  version: string,
  previousTag: string,
  entries: Entry[],
  url: string,
  today: string,
  cap: number = SECTION_CAP,
  changes: ChangeEntry[] = [],
): string {
  const lines = [`## [${version}] - ${today}`, "", ...notesSections(changes)];
  if (entries.length === 0) return [...lines, "No commits since the previous release.", ""].join("\n");
  const details: string[] = ["### Details", ""];

  const listing = (rows: Entry[]): string[] => {
    const ordered = [...rows].sort((a, b) => byCodePoint(a.scope ?? "", b.scope ?? "") || byCodePoint(a.clean, b.clean));
    const out = ordered.slice(0, cap).map((row) => bullet(row, url));
    if (ordered.length > cap) out.push(`- …and ${ordered.length - cap} more, in the full changes below.`);
    return out;
  };
  const section = (title: string, rows: Entry[]) => {
    if (rows.length === 0) return;
    details.push(`#### ${title}`, "", ...listing(rows), "");
  };

  const listed = new Set<Entry>();
  const take = (pick: (e: Entry) => boolean): Entry[] => {
    const rows = entries.filter((e) => !listed.has(e) && pick(e));
    for (const row of rows) listed.add(row);
    return rows;
  };

  const breaking = take((e) => e.breaking);
  if (breaking.length > 0) {
    details.push(
      "#### Breaking changes",
      "",
      "What a break may and may not be is `rule:packaging/the-versioned-surface-is-enumerated`, `rule:packaging/below-1-0-the-breaking-slot-moves-left` and `rule:packaging/who-can-see-it-decides-the-release-slot`.",
      "",
      ...listing(breaking),
      "",
    );
  }
  // Taken before the headline types, so a `feat(fmt)` is not listed under Features, and listed after them.
  const formatter = take((e) => e.scope === FORMATTER_SCOPE);
  for (const [kind, title] of HEADLINE_SECTIONS) section(title, take((e) => e.type === kind));
  section("Formatter", formatter);
  section("Other", take((e) => e.type === null));

  // Everything left is bookkeeping: counted, never listed.
  const rest = take(() => true);
  if (rest.length > 0) {
    const counts = new Map<string, number>();
    for (const e of rest) counts.set(e.type!, (counts.get(e.type!) ?? 0) + 1);
    const tally = [...counts].sort((a, b) => b[1] - a[1]).map(([kind, n]) => `${kind} (${n})`).join(", ");
    lines.push("### Internal changes", "", `${rest.length} further commits: ${tally}.`, "");
  }
  lines.push(...details);

  if (url) lines.push(`[Full changes](${url}/compare/${previousTag}...v${version}) — ${entries.length} commits.`, "");
  return quoteMentions(lines.join("\n"));
}

/**
 * Puts every bare `@word` of `markdown` in a code span. GitHub reads a bare `@param` in a release body as
 * a mention: it lists that account under the release's *Contributors* and notifies it. A word already in
 * a code span or a fenced block is left alone, and so is an address, whose `@` follows a word character.
 */
export function quoteMentions(markdown: string): string {
  let fenced = false;
  return markdown
    .split("\n")
    .map((line) => {
      if (/^\s*(```|~~~)/.test(line)) fenced = !fenced;
      if (fenced) return line;
      // Odd parts of a split on backticks are inside a code span.
      return line
        .split("`")
        .map((part, i) => (i % 2 === 1 ? part : part.replace(/(^|[^\w`/])@([A-Za-z0-9][\w-]*)/g, "$1`@$2`")))
        .join("`");
    })
    .join("\n");
}

// ---------------------------------------------------------------------------------------------------
// Archives
// ---------------------------------------------------------------------------------------------------

export interface ArchiveFile {
  /** The path inside the archive. */
  name: string;
  data: Uint8Array;
  mode: number;
  /** Seconds since the epoch. */
  mtime: number;
}

function octal(value: number, width: number): string {
  return value.toString(8).padStart(width - 1, "0") + "\0";
}

function tarHeader(name: string, mode: number, size: number, mtime: number, dir: boolean): Uint8Array {
  if (name.length > 100) die(`${name} is longer than a tar header's 100-byte name field`);
  const h = new Uint8Array(512);
  const put = (text: string, at: number) => h.set(new TextEncoder().encode(text), at);
  put(name, 0);
  put(octal(mode, 8), 100);
  put(octal(0, 8), 108);
  put(octal(0, 8), 116);
  put(octal(size, 12), 124);
  put(octal(mtime, 12), 136);
  put("        ", 148);
  put(dir ? "5" : "0", 156);
  put("ustar\0" + "00", 257);
  let sum = 0;
  for (const byte of h) sum += byte;
  put(sum.toString(8).padStart(6, "0") + "\0 ", 148);
  return h;
}

/**
 * A gzipped ustar archive of `files` under the directory `stem`. Ownership is zeroed and each mode is
 * the one given, so an archive built on Windows, which has no mode bit to copy, still carries an
 * executable binary.
 */
export function tarGz(stem: string, files: ArchiveFile[], dirMtime: number): Uint8Array {
  const parts: Uint8Array[] = [tarHeader(`${stem}/`, 0o755, 0, dirMtime, true)];
  for (const file of files) {
    parts.push(tarHeader(`${stem}/${file.name}`, file.mode, file.data.length, file.mtime, false), file.data);
    const pad = (512 - (file.data.length % 512)) % 512;
    if (pad > 0) parts.push(new Uint8Array(pad));
  }
  parts.push(new Uint8Array(1024));
  // A tar stream is a whole number of 10240-byte records.
  const length = parts.reduce((n, p) => n + p.length, 0);
  const tail = (10240 - (length % 10240)) % 10240;
  if (tail > 0) parts.push(new Uint8Array(tail));
  return gzipSync(Buffer.concat(parts), { level: 9 });
}

function dosDateTime(seconds: number): [number, number] {
  const d = new Date(seconds * 1000);
  const time = (d.getHours() << 11) | (d.getMinutes() << 5) | Math.floor(d.getSeconds() / 2);
  const date = ((Math.max(d.getFullYear(), 1980) - 1980) << 9) | ((d.getMonth() + 1) << 5) | d.getDate();
  return [time, date];
}

/**
 * A deflated zip of `files` under the directory `stem`. Each entry says it was made on Unix and carries
 * its mode, so an extractor that honours modes marks the binary executable.
 */
export function zip(stem: string, files: ArchiveFile[]): Uint8Array {
  const local: Buffer[] = [];
  const central: Buffer[] = [];
  let offset = 0;
  for (const file of files) {
    const name = Buffer.from(`${stem}/${file.name}`, "utf8");
    const packed = deflateRawSync(file.data, { level: 9 });
    const crc = Bun.hash.crc32(file.data) >>> 0;
    const [time, date] = dosDateTime(file.mtime);
    const head = Buffer.alloc(30);
    head.writeUInt32LE(0x04034b50, 0);
    head.writeUInt16LE(20, 4);
    head.writeUInt16LE(0, 6);
    head.writeUInt16LE(8, 8);
    head.writeUInt16LE(time, 10);
    head.writeUInt16LE(date, 12);
    head.writeUInt32LE(crc, 14);
    head.writeUInt32LE(packed.length, 18);
    head.writeUInt32LE(file.data.length, 22);
    head.writeUInt16LE(name.length, 26);
    head.writeUInt16LE(0, 28);
    const entry = Buffer.alloc(46);
    entry.writeUInt32LE(0x02014b50, 0);
    entry.writeUInt16LE((3 << 8) | 20, 4);
    entry.writeUInt16LE(20, 6);
    entry.writeUInt16LE(0, 8);
    entry.writeUInt16LE(8, 10);
    entry.writeUInt16LE(time, 12);
    entry.writeUInt16LE(date, 14);
    entry.writeUInt32LE(crc, 16);
    entry.writeUInt32LE(packed.length, 20);
    entry.writeUInt32LE(file.data.length, 24);
    entry.writeUInt16LE(name.length, 28);
    entry.writeUInt32LE(((0o100000 | file.mode) << 16) >>> 0, 38);
    entry.writeUInt32LE(offset, 42);
    local.push(head, name, packed);
    central.push(entry, name);
    offset += head.length + name.length + packed.length;
  }
  const directory = Buffer.concat(central);
  const end = Buffer.alloc(22);
  end.writeUInt32LE(0x06054b50, 0);
  end.writeUInt16LE(files.length, 8);
  end.writeUInt16LE(files.length, 10);
  end.writeUInt32LE(directory.length, 12);
  end.writeUInt32LE(offset, 16);
  return Buffer.concat([...local, directory, end]);
}

/**
 * Archive one built binary with the notices it must ship beside, and write its `.sha256` beside it.
 * The binary is not stripped: `[profile.release]` keeps `debug = "line-tables-only"` so a production
 * backtrace names file and line. A Linux binary's debug sections are zlib-compressed instead, which
 * keeps every byte of that and shrinks the binary by more than half: inlining under `lto` and
 * `codegen-units = 1` makes the inlined-call records most of its size. The standard library's
 * symbolizer reads compressed sections, and pays for it when a backtrace is first symbolized: the
 * sections are decompressed into memory once per process, never per request. Windows keeps its
 * debug info in a PDB that is not shipped, so its binary has no sections to compress.
 */
async function packageBinary(root: string, version: string, target: string, name: string, kind: string, outDir: string): Promise<string> {
  const exe = target.includes("windows") ? "nvs.exe" : "nvs";
  const built = join(root, "target", target, "release", exe);
  if (!existsSync(built) || !statSync(built).isFile()) die(`${built} does not exist; build before packaging`);
  const read = (path: string, mode: number, as: string): ArchiveFile => ({
    name: as,
    data: readFileSync(path),
    mode,
    mtime: Math.floor(statSync(path).mtimeMs / 1000),
  });
  mkdirSync(outDir, { recursive: true });
  let binary = read(built, 0o755, exe);
  if (target.includes("linux")) {
    const compressed = join(outDir, `.${exe}-compressed`);
    const r = await runProc(["objcopy", "--compress-debug-sections=zlib", built, compressed], { timeoutMs: 600_000 });
    if (r.code !== 0) die(`objcopy --compress-debug-sections=zlib ${built} failed: ${r.stderr.trim()}`);
    binary = { ...read(compressed, 0o755, exe), mtime: binary.mtime };
    rmSync(compressed);
  }
  const files = [binary];
  for (const extra of ARCHIVE_EXTRAS) {
    const source = join(root, extra);
    if (!existsSync(source)) die(`${extra} is missing; every archive ships it (\`rule:packaging/the-third-party-notice-is-generated-never-written-by-hand\`)`);
    files.push(read(source, 0o644, extra));
  }
  files.sort((a, b) => byCodePoint(a.name, b.name));

  const stem = `nvs-${version}-${name}`;
  const archiveName = kind === "zip" ? `${stem}.zip` : `${stem}.tar.gz`;
  const bytes = kind === "zip" ? zip(stem, files) : tarGz(stem, files, Math.floor(Date.now() / 1000));
  writeFileSync(join(outDir, archiveName), bytes);
  const digest = createHash("sha256").update(bytes).digest("hex");
  writeFileSync(join(outDir, `${archiveName}.sha256`), `${digest}  ${archiveName}\n`);
  return `${archiveName}  ${(bytes.length / 1_048_576).toFixed(1)} MiB  ${digest}`;
}

// ---------------------------------------------------------------------------------------------------
// The repository
// ---------------------------------------------------------------------------------------------------

async function git(args: string[]): Promise<string> {
  const r = await runProc(["git", ...args], { timeoutMs: 120_000 });
  if (r.code !== 0) die(`git ${args.join(" ")} failed: ${r.stderr.trim()}`);
  return r.stdout;
}

async function tags(): Promise<Tag[]> {
  return releaseTags(await git(["tag", "--list", "v*"]));
}

const cargoToml = () => join(ROOT, "Cargo.toml");
const changelogPath = () => join(ROOT, "CHANGELOG.md");
const manifest = () => readFileSync(cargoToml(), "utf8");

/**
 * Where a commit link points. In CI the runner knows, and locally `[workspace.package]`'s `repository`
 * is the committed answer. Neither is guessed from `origin`, which on a contributor's clone is a fork.
 */
function repoUrl(): string {
  const server = process.env.GITHUB_SERVER_URL;
  const slug = process.env.GITHUB_REPOSITORY;
  if (server && slug) return `${server.replace(/\/+$/, "")}/${slug}`;
  const repo = table(table(table(parseToml(manifest())).workspace).package).repository;
  return typeof repo === "string" ? repo.replace(/\/+$/, "") : "";
}

/** `owner/name` for the GitHub API: the runner's, else the path of the manifest's `repository`. */
function repoSlug(): string {
  const slug = process.env.GITHUB_REPOSITORY;
  if (slug) return slug;
  const repo = table(table(table(parseToml(manifest())).workspace).package).repository;
  if (typeof repo !== "string") return "";
  return repo.replace(/^https?:\/\/[^/]+\//, "").replace(/\.git$/, "").replace(/\/+$/, "");
}

// ---------------------------------------------------------------------------------------------------
// Whether the commit already passed the full suite
// ---------------------------------------------------------------------------------------------------

/** One entry of `actions/workflows/{id}/runs`, with only the fields `--tested` reads. `path` is the
 * workflow file the run is of; a run without one is a run of `ci.yml`. */
export interface WorkflowRun {
  id: number;
  head_sha: string;
  head_branch: string | null;
  event: string;
  status: string;
  conclusion: string | null;
  html_url: string;
  path?: string;
}

/** The events whose `ci.yml` run tested the commit itself. Every run runs every job
 * (`rule:testing/every-run-runs-every-job`), but a `pull_request` run tests the merge of its branch
 * into its base, which is another tree than its `head_sha`, so it is not a proof of that commit. */
export const TESTED_CI_EVENTS = ["push", "schedule", "workflow_dispatch"];

/** The release workflow's file, as a run's `path` names it. */
export const RELEASE_WORKFLOW = ".github/workflows/release.yml";

/**
 * Whether `r` ran every job of `ci.yml` on its own commit. A `ci.yml` run did when its event is one of
 * `TESTED_CI_EVENTS`. A `release.yml` run, dry or real, did too: its `verify` job calls `ci.yml`, and a
 * green run either passed that job or skipped it beside an earlier proof of the same commit.
 */
function ranEveryJob(r: WorkflowRun): boolean {
  if (r.path === RELEASE_WORKFLOW) return r.event === "workflow_dispatch";
  return TESTED_CI_EVENTS.includes(r.event);
}

/**
 * The first run in `runs` that ran every job of `ci.yml` on `sha` and finished green, or null: a
 * `ci.yml` run of the commit itself, or a `release.yml` run (`ranEveryJob`). The sha is compared whole: a prefix could name
 * another commit. A real release after its dry run finds the dry run here, and skips the suite the dry
 * run already passed.
 *
 * Only a run on `main` counts. A `workflow_dispatch` on another branch tested that branch's
 * workflow file, which is not the definition the release calls.
 */
export function greenFullRun(runs: WorkflowRun[], sha: string): WorkflowRun | null {
  const want = sha.trim().toLowerCase();
  return (
    runs.find(
      (r) =>
        r.head_sha.toLowerCase() === want &&
        r.head_branch === "main" &&
        ranEveryJob(r) &&
        r.status === "completed" &&
        r.conclusion === "success",
    ) ?? null
  );
}

/** `greenFullRun` over the `ci.yml` and `release.yml` runs GitHub lists for `sha`. A `gh` failure is a
 * warning and null. */
async function lookUpFullRun(sha: string): Promise<WorkflowRun | null> {
  // The API matches `head_sha` whole, so a short sha typed locally is resolved first.
  const full = /^[0-9a-f]{40}$/i.test(sha) ? sha : (await git(["rev-parse", "--verify", `${sha}^{commit}`])).trim();
  const slug = repoSlug();
  const warn = (why: string): null => {
    console.error(`::warning::nv release: cannot tell whether ${full.slice(0, 8)} passed a full CI run (${why}). The full suite runs.`);
    return null;
  };
  if (!slug) return warn("no repository: set GITHUB_REPOSITORY or `repository` in Cargo.toml");
  const all: WorkflowRun[] = [];
  for (const file of ["ci.yml", "release.yml"]) {
    let r: Awaited<ReturnType<typeof runProc>>;
    try {
      r = await runProc(["gh", "api", `repos/${slug}/actions/workflows/${file}/runs?head_sha=${full}&per_page=100`], { timeoutMs: 60_000 });
    } catch (e) {
      return warn(`gh did not start: ${(e as Error).message}`);
    }
    if (r.code !== 0) return warn(`gh api exited ${r.code}: ${r.stderr.trim()}`);
    let runs: unknown;
    try {
      runs = (JSON.parse(r.stdout) as { workflow_runs?: unknown }).workflow_runs;
    } catch {
      return warn("gh api printed no JSON");
    }
    if (!Array.isArray(runs)) return warn("the reply has no workflow_runs list");
    all.push(...(runs as WorkflowRun[]));
  }
  return greenFullRun(all, full);
}

const NO_TAG = "this clone has no `v*` tag, so it was fetched without its tags. Run `git fetch --tags` and try again";

/** `--since`, or else the newest release tag on this clone. */
async function previousTag(since: string | undefined): Promise<string> {
  return since || ((await tags())[0]?.name ?? die(NO_TAG));
}

/** The changelog section for `version`: the commit log since `previousTag`, dated today. */
export async function notesFor(version: string, previousTag: string, cap: number): Promise<string> {
  const today = new Date().toISOString().slice(0, 10);
  // Never through a shell: a subject in this history may contain backticks, `$(...)` or a quote.
  const raw = await git(["log", "--reverse", "--no-merges", "--format=%H%x1f%s%x1f%b%x1e", `${previousTag}..HEAD`]);
  return renderNotes(version, previousTag, parseLog(raw).map(classify), repoUrl(), today, cap, readChanges(ROOT).entries);
}

/**
 * The paths a release's archives and extension are built from. A directory ends in `/`; any other
 * entry is one file at the root. `--fixes-built` fails on a commit after the build that changes one.
 * `editors/vscode/` is in it because the release ships the extension built at the built commit, and
 * `rust-toolchain.toml` because its pin decides the compiler the binaries are built with.
 */
export const SHIPPED = ["crates/", "extensions/", "vendor/", "editors/vscode/", "Cargo.toml", "Cargo.lock", "rust-toolchain.toml"];

/** Whether `path`, relative to the root and written with `/`, is one `SHIPPED` covers. */
export function isShipped(path: string): boolean {
  return SHIPPED.some((s) => (s.endsWith("/") ? path.startsWith(s) : path === s));
}

/** A commit and the paths it changed. */
export interface Touched {
  sha: string;
  subject: string;
  paths: string[];
}

/** The format `--fixes-built` reads `git log --name-only` in: a record separator, the sha and the subject. */
export const TOUCHED_FORMAT = "%x1e%H%x1f%s";

/** The records of `git log --name-only --format=TOUCHED_FORMAT`, in git's order. */
export function parseTouched(raw: string): Touched[] {
  const out: Touched[] = [];
  for (const record of raw.split("\x1e")) {
    if (record.trim() === "") continue;
    const [head = "", ...rest] = record.split("\n");
    const [sha = "", subject = ""] = head.split("\x1f");
    const paths = rest.map((p) => p.trim()).filter((p) => p !== "");
    out.push({ sha: sha.trim(), subject: subject.trim(), paths });
  }
  return out;
}

/** The commits among `commits` that change shipped code, each with only its shipped paths. */
export function shippedChanges(commits: Touched[]): Touched[] {
  return commits.map((c) => ({ ...c, paths: c.paths.filter(isShipped) })).filter((c) => c.paths.length > 0);
}

/**
 * The `git log` arguments that list every commit `HEAD` has and `built` does not, oldest first, with
 * the paths each changed. `--first-parent -m`: a merge is read as its diff against the branch it
 * landed on, so a merge that brings shipped code in is named, once.
 */
export function shippedLogArgs(built: string): string[] {
  return ["log", "--reverse", "--first-parent", "-m", "--name-only", `--format=${TOUCHED_FORMAT}`, `${built}..HEAD`];
}

/** Every commit `HEAD` has and `built` does not that changes shipped code, oldest first. */
async function shippedSince(built: string): Promise<Touched[]> {
  return shippedChanges(parseTouched(await git(shippedLogArgs(built))));
}

/**
 * The version a release names, after every guard it clears before it writes: the workspace version
 * advanced by `bump`, or `exact`, past the newest tag in `known`.
 */
export function planVersion(current: string, bump: string, exact: string, known: Tag[], allowContract: boolean): string {
  const newest = known[0] ?? die(NO_TAG);
  if (compareVersions(newest.version, parseVersion(current)) > 0) {
    die(`tag ${newest.name} is ahead of Cargo.toml's ${current}. The tree is behind a release that already happened -- reconcile before releasing again.`);
  }
  const target = exact.trim() ? exact.trim() : nextVersion(current, bump);
  const want = parseVersion(target);
  if (compareVersions(want, parseVersion(current)) <= 0) die(`${target} does not advance ${current}`);
  if (known.some((t) => compareVersions(t.version, want) === 0)) die(`v${target} is already tagged`);
  if (compareVersions(want, [0, 1, 0]) >= 0 && compareVersions(parseVersion(current), [0, 1, 0]) < 0 && !allowContract) {
    die(
      `${current} -> ${target} crosses into the version contract.\n` +
        "  `rule:packaging/the-version-contract-starts-at-0-1-0`: 0.1.0 is the release that declares the language complete enough to\n" +
        "  write against, and the switch is thrown once, in the commit that tags it. That is a\n" +
        "  decision a person takes, not a dropdown.\n" +
        "  Re-run the workflow with 'I understand this declares the version contract' ticked,\n" +
        "  or pass --allow-contract locally.",
    );
  }
  return target;
}

/** (current, next, previous tag), from the manifest and the tags on this clone. */
async function resolveNext(bump: string, exact: string, allowContract: boolean): Promise<[string, string, string]> {
  const current = workspaceVersion(manifest());
  const known = await tags();
  return [current, planVersion(current, bump, exact, known, allowContract), known[0]!.name];
}

async function check(): Promise<number> {
  const text = manifest();
  const version = workspaceVersion(text);
  const problems = pinProblems(text);
  const known = await tags();
  if (known.length > 0) {
    const newest = known[0]!;
    const order = compareVersions(newest.version, parseVersion(version));
    if (order > 0) problems.push(`${newest.name} is ahead of Cargo.toml's ${version}`);
    if (order === 0 && existsSync(changelogPath()) && !readFileSync(changelogPath(), "utf8").includes(`## [${version}]`)) {
      problems.push(`${newest.name} is released but CHANGELOG.md has no [${version}] section`);
    }
  }
  for (const problem of problems) console.error(`nv release: ${problem}`);
  if (problems.length > 0) return 1;
  console.log(`nv release: version ${version} is consistent across the manifest, the tags and the changelog.`);
  return 0;
}

async function apply(version: string, notesFile: string | undefined, manifestsOnly: boolean): Promise<number> {
  parseVersion(version);
  let section: string | null = null;
  if (!manifestsOnly) {
    if (!notesFile || !existsSync(notesFile)) die("--apply needs --notes-file (render it with --notes first)");
    if (!existsSync(changelogPath())) die("CHANGELOG.md is missing, and --apply adds the new section to it");
    section = readFileSync(notesFile!, "utf8").replace(/\n+$/, "") + "\n";
  }
  const before = manifest();
  const { text, changed } = bumpManifest(before, version);
  if (text === before) die(`the manifests already say ${version}, and a release advances them`);
  // Every rewrite is computed before any is written, so a manifest of an unexpected shape stops the
  // release with the tree untouched.
  const extensions = EXTENSION_MANIFESTS.map((file) => {
    const path = join(ROOT, file);
    if (!existsSync(path)) die(`${file} is missing, and the extension's version lives in it`);
    const old = readFileSync(path, "utf8");
    return { path, old, next: bumpPackageJson(old, version, file) };
  });
  // The root lock and each separate one, read before cargo rewrites them, so a failure puts every
  // file back and the tree is as it was.
  const locks = ["Cargo.lock", ...SEPARATE_LOCKS].map((file) => {
    const path = join(ROOT, file);
    if (!existsSync(path)) die(`${file} is missing, and --apply updates the workspace crates it lists`);
    return { file, path, old: readFileSync(path, "utf8") };
  });
  const putBack = () => {
    writeFileSync(cargoToml(), before);
    for (const { path, old } of locks) writeFileSync(path, old);
  };
  writeFileSync(cargoToml(), text);
  // Each separate workspace is updated the way the root is: `--workspace` moves no registry
  // dependency, and cargo re-resolves a path dependency on every update, so the workspace crates it
  // lists move to the new version. Offline, it resolves from what the job fetched before the bump.
  const separate = SEPARATE_LOCKS.map((file) => ["--manifest-path", join(ROOT, file.replace(/Cargo\.lock$/, "Cargo.toml"))]);
  for (const argv of [
    ["cargo", "metadata", "--no-deps", "--format-version", "1", "--offline"],
    ["cargo", "update", "--workspace", "--offline"],
    ...separate.map((path) => ["cargo", "update", "--workspace", "--offline", ...path]),
  ]) {
    const r = await runProc(argv);
    if (r.code !== 0) {
      putBack();
      die(`${argv.join(" ")} failed, so Cargo.toml and the lockfiles were put back:\n${r.stdout}\n${r.stderr}`);
    }
  }
  const moved = releasedCrates(readFileSync(locks[0]!.path, "utf8"), version);
  const stale = locks.flatMap(({ file, path }) => staleLockPins(readFileSync(path, "utf8"), moved, version).map((s) => `${file}: ${s}`));
  if (moved.size === 0 || stale.length > 0) {
    putBack();
    die(`the lockfiles still disagree with ${version}, so Cargo.toml and the lockfiles were put back:\n  ${stale.join("\n  ") || "Cargo.lock lists no path package at it"}`);
  }
  for (const { path, old, next } of extensions) if (next !== old) writeFileSync(path, next);
  if (section !== null) writeFileSync(changelogPath(), prependChangelog(readFileSync(changelogPath(), "utf8"), section));
  console.log(`nv release: ${changed} version fields at ${version}; ${locks.map((l) => l.file).join(", ")} and the extension updated.`);
  return 0;
}

// ---------------------------------------------------------------------------------------------------
// Output
// ---------------------------------------------------------------------------------------------------

function emitOutput(toGithub: boolean, values: [string, string][]): void {
  for (const [key, value] of values) console.log(`${key}=${value}`);
  const path = process.env.GITHUB_OUTPUT;
  if (toGithub && path) appendFileSync(path, values.map(([k, v]) => `${k}=${v}\n`).join(""));
}

/**
 * A multi-line step output, in the heredoc form `$GITHUB_OUTPUT` needs: `key=a\nb` would be read as
 * `key=a` and a malformed line. The delimiter is fixed, because the only value written through here is
 * a tag list built from a version and a short hash, and neither can contain it.
 */
function emitLines(toGithub: boolean, key: string, lines: string[]): void {
  for (const line of lines) console.log(line);
  const path = process.env.GITHUB_OUTPUT;
  if (toGithub && path) appendFileSync(path, `${key}<<NVS_RELEASE_EOF\n${lines.map((l) => `${l}\n`).join("")}NVS_RELEASE_EOF\n`);
}

function help(): string {
  return [
    USAGE,
    "",
    "The release cycle, as one command per step. The workflow is the schedule; this is every decision it makes.",
    "",
    "modes (exactly one):",
    "  --plan {patch,minor,major}     compute the next version; write nothing",
    "  --preview {patch,minor,major}  --plan and the notes, to stdout",
    "  --notes VERSION                render that version's changelog section",
    "  --apply VERSION                rewrite the manifests and the lockfiles, and prepend the changelog",
    "  --package                      archive a built binary",
    "  --check                        the manifests, the tags and the changelog agree",
    "  --docker-tags VERSION          the registry tags one image variant claims (`dev`: a push's image)",
    "  --newest VERSION               newest=true if no release tag is ahead of VERSION",
    "  --fixes-built SHA              fail if a commit after SHA, the commit that was built, changes shipped code",
    "  --tested SHA                   tested=true if SHA has a green full run of ci.yml, or a green release.yml run",
    "  --entries VERSION              each entry of CHANGELOG.md's section with its id, such as S12",
    "  --compose FILE                 the release text from FILE, whose bullets name the entries they cover",
    "",
    "options:",
    "  -h, --help             show this help message and exit",
    "  --version VERSION      exact version, overriding --plan/--preview's arithmetic",
    "  --allow-contract       permit crossing into 0.1.0 (rule:packaging/the-version-contract-starts-at-0-1-0)",
    "  --out PATH             output file (--notes, --compose) or directory (--package)",
    "  --body-out PATH        --notes: also the release body, shortened where GitHub's limit needs it",
    "  --notes-file PATH      the rendered section --apply prepends",
    "  --since TAG            previous tag, when it is not the newest one",
    "  --manifests-only       --apply without touching CHANGELOG.md",
    "  --github-output        also append to $GITHUB_OUTPUT",
    "  --target TRIPLE        --package: the Rust target triple that was built",
    "  --name NAME            --package: the platform name used in the archive filename",
    "  --archive {tar.gz,zip} --package: format (default tar.gz)",
    "  --image REPO           --docker-tags: the registry repository, e.g. ghcr.io/novis-lang/novis",
    "  --variant {debian,distroless}  --docker-tags: the runtime base (default distroless)",
    "  --floating             --docker-tags: also the tags that move (latest, the MAJOR.MINOR line)",
    `  --max-per-section N    entries a section lists before it counts (default ${SECTION_CAP})`,
  ].join("\n");
}

const MODES = ["--plan", "--preview", "--notes", "--apply", "--package", "--check", "--docker-tags", "--newest", "--fixes-built", "--tested", "--entries", "--compose"];

function usageError(message: string): number {
  console.error(`${USAGE}\nnv release: error: ${message}`);
  return 2;
}

export async function run(args: string[]): Promise<number> {
  let flags: Set<string>;
  let values: Map<string, string>;
  try {
    ({ flags, values } = parseArgs(args, {
      flags: ["--package", "--check", "--allow-contract", "--manifests-only", "--github-output", "--floating"],
      valued: [
        "--plan", "--preview", "--notes", "--apply", "--docker-tags", "--newest", "--fixes-built", "--tested", "--entries", "--compose", "--version", "--out", "--body-out", "--notes-file", "--since",
        "--target", "--name", "--archive", "--image", "--variant", "--max-per-section",
      ],
    }));
  } catch (e) {
    if (!(e instanceof ArgError)) throw e;
    return usageError(e.message);
  }
  if (flags.has("--help")) {
    console.log(help());
    return 0;
  }
  const modes = MODES.filter((m) => flags.has(m) || values.has(m));
  if (modes.length !== 1) return usageError(modes.length === 0 ? `one of the arguments ${MODES.join(" ")} is required` : `${modes.join(" and ")} cannot be used together`);
  const choice = (option: string, allowed: string[], fallback?: string): string | null => {
    const value = values.get(option) ?? fallback;
    if (value === undefined || allowed.includes(value)) return value ?? null;
    usageError(`argument ${option}: invalid choice: '${value}' (choose from ${allowed.join(", ")})`);
    return null;
  };
  const archive = choice("--archive", ["tar.gz", "zip"], "tar.gz");
  const variant = choice("--variant", Object.keys(DOCKER_VARIANTS).sort(), "distroless");
  const planning = modes[0] === "--plan" || modes[0] === "--preview";
  const bump = planning ? choice(modes[0]!, BUMPS) : null;
  if (!archive || !variant || (planning && !bump)) return 2;
  const cap = pyInt(values.get("--max-per-section") ?? String(SECTION_CAP));
  if (cap === null) return usageError(`argument --max-per-section: invalid int value: '${values.get("--max-per-section")}'`);
  const toGithub = flags.has("--github-output");

  try {
    switch (modes[0]) {
      case "--check":
        return await check();

      case "--docker-tags": {
        const version = values.get("--docker-tags")!;
        if (version !== "dev") parseVersion(version);
        const image = values.get("--image");
        if (!image) die("--docker-tags needs --image (e.g. ghcr.io/novis-lang/novis)");
        const short = (await git(["rev-parse", "--short=7", "HEAD"])).trim();
        // Lower-cased, because a registry reference must be and `GITHUB_REPOSITORY` keeps the case
        // it was typed in: `Novis-Lang/Novis` would be refused by the registry after the whole build.
        const out = dockerTags(version, image!.trim().toLowerCase(), variant, flags.has("--floating"), short, await tags());
        if (out.behind) console.error(`nv release: ${version} is behind ${out.behind}; not moving the floating tags.`);
        emitLines(toGithub, "tags", out.tags);
        return 0;
      }

      case "--newest": {
        const version = values.get("--newest")!;
        // Before the comparison, so a malformed version fails with no tags as well.
        parseVersion(version);
        const ahead = newerTag(version, await tags());
        if (ahead) console.error(`nv release: ${version} is behind ${ahead}.`);
        emitOutput(toGithub, [["newest", String(ahead === null)]]);
        return 0;
      }

      case "--package": {
        const [version, target, name, out] = ["--version", "--target", "--name", "--out"].map((o) => values.get(o) ?? "");
        if (!(version && target && name && out)) die("--package needs --version, --target, --name and --out");
        console.log(await packageBinary(ROOT, version!, target!, name!, archive, resolvePath(out!)));
        return 0;
      }

      case "--plan":
      case "--preview": {
        const [current, target, previous] = await resolveNext(bump!, values.get("--version") ?? "", flags.has("--allow-contract"));
        if (modes[0] === "--plan") {
          emitOutput(toGithub, [["current", current], ["version", target], ["tag", `v${target}`], ["previous_tag", previous]]);
        } else {
          console.log(`# ${current} --${bump}--> ${target}   (previous tag: ${previous})\n`);
          console.log(await notesFor(target, previous, cap));
        }
        return 0;
      }

      case "--notes": {
        const version = values.get("--notes")!;
        parseVersion(version);
        const rendered = await notesFor(version, await previousTag(values.get("--since")), cap);
        const out = values.get("--out");
        if (out) {
          writeFileSync(out, rendered);
          console.log(`nv release: wrote ${out}`);
        } else console.log(rendered);
        const body = values.get("--body-out");
        if (body) {
          writeFileSync(body, releaseBody(rendered, version, repoUrl()));
          console.log(`nv release: wrote ${body}`);
        }
        return 0;
      }

      case "--fixes-built": {
        const built = values.get("--fixes-built")!.trim();
        const missing = await shippedSince(built);
        for (const c of missing) {
          console.error(`nv release: in the tag, not in the binaries: ${c.sha.slice(0, 8)} ${c.subject}`);
          for (const p of c.paths) console.error(`    ${p}`);
        }
        if (missing.length > 0) {
          console.error(`nv release: ${missing.length} commit(s) changed shipped code on main after ${built.slice(0, 8)} was built. Dispatch the release again.`);
          return 1;
        }
        console.log(`nv release: no commit after ${built.slice(0, 8)}, the commit that was built, changes shipped code.`);
        return 0;
      }

      case "--tested": {
        const sha = values.get("--tested")!.trim();
        const proof = await lookUpFullRun(sha);
        if (proof) console.error(`nv release: ${sha.slice(0, 8)} passed the full suite in ${proof.event} run ${proof.id}.`);
        else console.error(`nv release: ${sha.slice(0, 8)} has no green full CI run; the release runs the full suite.`);
        emitOutput(toGithub, [["tested", proof ? "true" : "false"], ["tested_run", proof?.html_url ?? ""]]);
        return 0;
      }

      case "--entries":
        for (const e of changelogEntries(values.get("--entries")!)) console.log(`${e.id}${e.score ? ` [${e.score}]` : ""} ${e.text}`);
        return 0;

      case "--compose": {
        const [version, out] = [values.get("--version"), values.get("--out")];
        if (!version || !out) die("--compose needs --version and --out");
        const { text, problems } = composeText(readFileSync(values.get("--compose")!, "utf8"), changelogEntries(version!), GITHUB_CAP);
        for (const p of problems) console.error(`nv release: ${p}`);
        if (problems.length > 0) return 1;
        writeFileSync(out!, quoteMentions(text));
        console.log(`nv release: wrote ${out}, ${text.length} characters, with every entry of ${version} once`);
        return 0;
      }

      case "--apply":
        return await apply(values.get("--apply")!, values.get("--notes-file"), flags.has("--manifests-only"));
    }
    return 0;
  } catch (e) {
    if (!(e instanceof Fatal)) throw e;
    console.error(e.message);
    return 1;
  }
}
