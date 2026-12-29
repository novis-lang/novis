// What changed since the last release, as a user reads it: `website/src/data/changes.json`, the snapshot it
// is judged against, and what a release does with both (`rule:testing/every-change-reaches-the-website`).
//
// **The entries.** Each is one change a user can see: its `kind`, the roster ids it names, one to three
// sentences of `text` in the voice of AGENTS.md § *Text an end user reads*, and `instead`, what to write
// now, on a `removed` entry and on one with `breaking: true`. `highlight` leads its section, `security`
// puts it under *Security fixes*, and a `security` entry carries `cvss`, its CVSS 4.0 base vector
// (`rule:security/a-security-fix-carries-a-cvss-4-0-vector`), and `attack`, one sentence that says what
// the attacker sends or does. The check parses each vector with `lib/cvss.ts`, and the notes print its
// score and never the `attack`.
//
// **The snapshot**, `data/proofs/released.json`, is each feature's behaviour hash (`Hashes.behaviour`,
// its tests alone) at the last release. `changesProblems` compares the roster now with it: a feature not
// in it owes a `new` entry, one no longer on the roster a `removed` entry, and one whose hash moved a
// `changed` or `fixed` entry, or an `unseen` record at the hash it has now. `unseen` is for a move a user
// cannot see, such as a renamed test, and never for one they can.
//
// **A release** (`releaseChanges`) adds each entry to the changelog of every feature it names, empties
// the entries and `unseen`, and writes a new snapshot. `bun nv release --notes` renders the entries first
// (`notesSections`), so the release body and `CHANGELOG.md` say the same.
//
// `cmd/site.ts` and `cmd/release.ts` both read this, and `site.ts` holds the prose check, so it is passed
// in. What it costs: nothing at run time. The check hashes every feature's tests once per run.

import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import type { Entry } from "../proofs/roster.ts";
import { calculatorUrl, label, NON_BASE, parse, score, type Scored } from "./cvss.ts";

export const CHANGES = "website/src/data/changes.json";
export const RELEASED = "data/proofs/released.json";
export const CORE_CHANGELOG = "website/src/data/core-changelog.json";

export const KINDS = ["new", "changed", "fixed", "faster", "removed"] as const;
export type Kind = (typeof KINDS)[number];

export interface ChangeEntry {
  kind: Kind;
  features: string[];
  text: string;
  breaking?: boolean;
  instead?: string;
  highlight?: boolean;
  security?: boolean;
  /** A `security` entry's CVSS 4.0 base vector, `CVSS:4.0/AV:..`. */
  cvss?: string;
  /** What the attacker of a `security` entry sends or does. A fix with no attacker is not `security`. */
  attack?: string;
}

export interface Unseen {
  hash: string;
  why: string;
}

export interface Changes {
  entries: ChangeEntry[];
  unseen: Record<string, Unseen>;
}

export interface Released {
  since: string;
  features: Record<string, string>;
}

const ENTRY_KEYS = new Set(["kind", "features", "text", "breaking", "instead", "highlight", "security", "cvss", "attack"]);

/**
 * The problems with an entry's `attack` and `cvss`: a `security` entry has both, the vector parses and
 * names only the base metrics, and an entry that is not a security fix has neither. Threat and environmental metrics
 * are the deployer's to set, so a vector that names one would print a score no reader can compare.
 */
export function cvssProblems(entry: ChangeEntry): string[] {
  if (entry.security !== true) {
    return (["cvss", "attack"] as const).filter((k) => entry[k] !== undefined).map((k) => `has \`${k}\`, and only a \`security\` entry is scored`);
  }
  const attack =
    typeof entry.attack === "string" && entry.attack.trim() !== ""
      ? []
      : ["is a security fix with no `attack`: say in one sentence what the attacker sends or does. A fix with no attacker is not `security`"];
  return [...attack, ...vectorProblems(entry)];
}

function vectorProblems(entry: ChangeEntry): string[] {
  if (typeof entry.cvss !== "string" || entry.cvss.trim() === "") {
    return ["is a security fix with no `cvss`: give its CVSS 4.0 base vector, scored with `bun nv cvss <vector>`"];
  }
  const parsed = parse(entry.cvss);
  if ("problems" in parsed) return parsed.problems.map((p) => `cvss: ${p}`);
  const extra = NON_BASE.filter((m) => m in parsed.vector);
  return extra.length ? [`cvss: names ${extra.join(", ")}, and a fix's vector names the base metrics alone`] : [];
}

/** The score of a `security` entry's vector, or null when it has none that parses. */
export function entryScore(entry: ChangeEntry): Scored | null {
  if (entry.security !== true || typeof entry.cvss !== "string") return null;
  const s = score(entry.cvss);
  return "problems" in s ? null : s;
}

const readJson = (root: string, path: string): unknown => {
  const at = join(root, path);
  return existsSync(at) ? JSON.parse(readFileSync(at, "utf8")) : null;
};

const writeJson = (root: string, path: string, value: unknown) => {
  mkdirSync(dirname(join(root, path)), { recursive: true });
  writeFileSync(join(root, path), `${JSON.stringify(value, null, 2)}\n`);
};

/** `changes.json`, or an empty one when the file is not there. */
export function readChanges(root: string): Changes {
  const raw = readJson(root, CHANGES) as Partial<Changes> | null;
  return { entries: Array.isArray(raw?.entries) ? raw.entries : [], unseen: raw?.unseen && typeof raw.unseen === "object" ? raw.unseen : {} };
}

export function writeChanges(root: string, changes: Changes): void {
  writeJson(root, CHANGES, changes);
}

/** The snapshot, or null when none was taken. */
export function readReleased(root: string): Released | null {
  return readJson(root, RELEASED) as Released | null;
}

/** The snapshot of `entries` now, named `since`. */
export function snapshot(entries: Entry[], behaviour: (e: Entry) => string, since: string): Released {
  const features: Record<string, string> = {};
  for (const e of [...entries].sort((a, b) => (a.id < b.id ? -1 : a.id > b.id ? 1 : 0))) features[e.id] = behaviour(e);
  return { since, features };
}

export function writeReleased(root: string, released: Released): void {
  writeJson(root, RELEASED, released);
}

/** The sentences of a text, counted with its code spans taken out, so `Core\Str::length.` is one. */
export function sentences(text: string): number {
  const plain = text.replace(/`[^`]*`/g, "x").trim();
  return (plain.match(/[.!?](?=\s|$)/g) ?? []).length;
}

/** Whether an entry may name a feature whose behaviour did not move. A break is listed whether or not a
 * feature's tests moved, because the reader must change their code for it. */
const mayNameUnmoved = (e: ChangeEntry) => e.kind === "faster" || e.highlight === true || e.security === true || e.breaking === true;

/** The kinds that clear a feature of each move. */
const CLEARS: Record<"new" | "removed" | "moved", Kind[]> = { new: ["new"], removed: ["removed"], moved: ["changed", "fixed"] };

/**
 * Whether `entry` clears a feature of `move`. A rename is one change a user reads once, so a `changed`
 * entry with `breaking: true` also clears the old name it removes and the new name it adds.
 */
const clears = (entry: ChangeEntry, move: "new" | "removed" | "moved") =>
  CLEARS[move].includes(entry.kind) || (move !== "moved" && entry.kind === "changed" && entry.breaking === true);

/**
 * Every problem with `changes` against the roster now and the snapshot: a moved feature with no entry,
 * an entry that breaks its shape, and an `unseen` record that does not hold. `prose` is the countable
 * bounds of `--check prose`, which gives `line: problem` per problem.
 */
export function changesProblems(
  entries: Entry[],
  behaviour: (e: Entry) => string,
  released: Released | null,
  changes: Changes,
  prose: (text: string) => string[],
): string[] {
  if (released === null) return [`${RELEASED} is missing: take the snapshot with \`bun nv site --changes --snapshot <since>\``];
  const problems: string[] = [];
  const now = new Map(entries.map((e) => [e.id, behaviour(e)]));
  const then = new Map(Object.entries(released.features));

  // How each feature moved since the snapshot.
  const moves = new Map<string, "new" | "removed" | "moved">();
  for (const [id, hash] of now) {
    const was = then.get(id);
    if (was === undefined) moves.set(id, "new");
    else if (was !== hash) moves.set(id, "moved");
  }
  for (const id of then.keys()) if (!now.has(id)) moves.set(id, "removed");

  changes.entries.forEach((entry, i) => {
    const at = `${CHANGES} entry ${i + 1}`;
    for (const key of Object.keys(entry)) if (!ENTRY_KEYS.has(key)) problems.push(`${at}: has \`${key}\`, which an entry does not have`);
    if (!(KINDS as readonly string[]).includes(entry.kind)) problems.push(`${at}: kind \`${entry.kind}\` is not one of ${KINDS.join(", ")}`);
    if (!Array.isArray(entry.features) || entry.features.length === 0) problems.push(`${at}: names no feature`);
    if (typeof entry.text !== "string" || entry.text.trim() === "") problems.push(`${at}: has no text`);
    else {
      const n = sentences(entry.text);
      if (n < 1 || n > 3) problems.push(`${at}: text is ${n} sentence(s), and an entry is one to three`);
      for (const p of prose(entry.text)) problems.push(`${at}: text: ${p.slice(p.indexOf(":") + 1).trim()}`);
    }
    const owesInstead = entry.kind === "removed" || entry.breaking === true;
    if (owesInstead && (typeof entry.instead !== "string" || entry.instead.trim() === "")) {
      problems.push(`${at}: a ${entry.kind === "removed" ? "removed" : "breaking"} entry says what to write instead in \`instead\``);
    }
    if (typeof entry.instead === "string") for (const p of prose(entry.instead)) problems.push(`${at}: instead: ${p.slice(p.indexOf(":") + 1).trim()}`);
    for (const p of cvssProblems(entry)) problems.push(`${at}: ${p}`);
    for (const id of Array.isArray(entry.features) ? entry.features : []) {
      if (!now.has(id) && !then.has(id)) {
        problems.push(`${at}: names ${id}, which neither the roster nor the snapshot has`);
        continue;
      }
      if (!moves.has(id) && !mayNameUnmoved(entry)) problems.push(`${at}: names ${id}, whose behaviour has not moved since ${released.since}`);
    }
  });

  for (const [id, record] of Object.entries(changes.unseen)) {
    const hash = now.get(id);
    if (hash === undefined) problems.push(`${CHANGES} unseen: ${id} is not on the roster`);
    else if (record.hash !== hash) problems.push(`${CHANGES} unseen: ${id} names hash ${record.hash}, and its behaviour hash is now ${hash}`);
    if (typeof record.why !== "string" || record.why.trim() === "") problems.push(`${CHANGES} unseen: ${id} says no \`why\``);
  }

  const named = (id: string, move: "new" | "removed" | "moved") => changes.entries.some((e) => clears(e, move) && Array.isArray(e.features) && e.features.includes(id));
  for (const [id, move] of [...moves].sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0))) {
    if (named(id, move)) continue;
    if (move === "moved" && changes.unseen[id]?.hash === now.get(id)) continue;
    if (move === "new") problems.push(`new: ${id} is not in the snapshot of ${released.since}, and no \`new\` entry names it`);
    else if (move === "removed") problems.push(`removed: ${id} is no longer on the roster, and no \`removed\` entry names it`);
    else problems.push(`changed: ${id}'s tests moved since ${released.since}, and no \`changed\` or \`fixed\` entry or \`unseen\` record names it`);
  }
  return problems;
}

/** The release notes' sections the entries go to, in their order. *Internal changes* is the commit count. */
export const NOTE_SECTIONS = ["Security fixes", "Breaking changes", "New", "Faster", "Fixes"] as const;

/** The section an entry goes to: its flags first, then its kind. */
export function sectionOf(e: ChangeEntry): (typeof NOTE_SECTIONS)[number] {
  if (e.security) return "Security fixes";
  if (e.kind === "removed" || e.breaking) return "Breaking changes";
  if (e.kind === "new" || e.kind === "changed") return "New";
  if (e.kind === "faster") return "Faster";
  return "Fixes";
}

/** `website/config/site.mjs`'s `SITE_URL`, its one home, read as text so the tools need no types for it,
 * with no trailing `/`. */
export function siteUrl(): string {
  const src = readFileSync(join(import.meta.dir, "..", "..", "..", "website", "config", "site.mjs"), "utf8");
  const m = /export const SITE_URL = ['"]([^'"]+)['"]/.exec(src);
  if (!m) throw new Error("website/config/site.mjs has no SITE_URL");
  return m[1]!.replace(/\/+$/, "");
}

/** What a security entry's line ends with: its score, and its vector linked to FIRST's calculator. */
export const scoreNote = (s: Scored) => `CVSS 4.0: **${label(s)}** ([\`${s.vector}\`](${calculatorUrl(s.vector)}))`;

/** The entries as the notes' first sections: one list item each, its text and then its `instead`, a
 * highlight first in its section, and an empty section left out. *Security fixes* is ordered by score,
 * highest first, and each of its items ends with its score and vector (`scoreNote`). A link to a site
 * route, `](/…)`, is written against `SITE_URL`: the notes are read on GitHub and in `CHANGELOG.md`,
 * where a root-absolute link points into the repository and `bun nv links` names it `absolute`. */
export function notesSections(entries: ChangeEntry[]): string[] {
  const lines: string[] = [];
  const site = siteUrl();
  const full = (text: string) => text.replace(/\]\(\/(?!\/)/g, `](${site}/`);
  for (const title of NOTE_SECTIONS) {
    const rows = entries.filter((e) => sectionOf(e) === title);
    if (rows.length === 0) continue;
    const ordered = [...rows.filter((e) => e.highlight), ...rows.filter((e) => !e.highlight)];
    if (title === "Security fixes") ordered.sort((a, b) => (entryScore(b)?.score ?? -1) - (entryScore(a)?.score ?? -1));
    const item = (e: ChangeEntry) => {
      const s = entryScore(e);
      return `- ${full([e.text, e.instead, s && scoreNote(s)].filter(Boolean).join(" "))}`;
    };
    lines.push(`### ${title}`, "", ...ordered.map(item), "");
  }
  return lines;
}

/**
 * Records each of `ids` in `unseen` at its behaviour hash now: a move whose tests changed and whose
 * behaviour a user cannot see, such as a test that calls a renamed member. `why` replaces the record's
 * reason; without it a record already there keeps its own, and a new one needs it. An id the roster
 * does not have, or that an entry already names, is returned as a problem and nothing is written.
 */
export function recordUnseen(root: string, ids: string[], why: string | undefined, entries: Entry[], behaviour: (e: Entry) => string): string[] {
  const changes = readChanges(root);
  const byId = new Map(entries.map((e) => [e.id, e]));
  const problems: string[] = [];
  for (const id of ids) {
    const e = byId.get(id);
    if (e === undefined) problems.push(`${id} is not on the roster`);
    else if (changes.entries.some((x) => x.features.includes(id))) problems.push(`${id} is named by an entry, which already records its move`);
    else if (why === undefined && changes.unseen[id] === undefined) problems.push(`${id} has no record yet, so it needs --why`);
  }
  if (problems.length) return problems;
  for (const id of ids) {
    const record = { hash: behaviour(byId.get(id)!), why: why ?? changes.unseen[id]!.why };
    changes.unseen[id] = record;
  }
  changes.unseen = Object.fromEntries(Object.entries(changes.unseen).sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0)));
  writeChanges(root, changes);
  return [];
}

/** The key a feature's changelog has in `core-changelog.json`, the one its reference page reads: a
 * `Core` member's page id, `Str.length`, and every other feature's roster id. */
export function changelogKey(id: string, entry: Entry | undefined): string {
  if (entry?.kind !== "member") return id;
  const member = id.slice(id.lastIndexOf("::") + 2);
  return `${entry.group.replace(/^Core\\/, "").replace(/\\/g, ".")}.${member}`;
}

/**
 * What a release does with the entries: adds `{ version, change }` to the changelog of every feature
 * each entry names, with `cvss`, `score` and `severity` on a security fix's, empties the entries and
 * `unseen`, and writes the snapshot of the roster now, named `v<version>`. Returns how many entries it
 * moved.
 */
export function releaseChanges(root: string, version: string, entries: Entry[], behaviour: (e: Entry) => string): number {
  const bare = version.replace(/^v/, "");
  const changes = readChanges(root);
  const byId = new Map(entries.map((e) => [e.id, e]));
  const changelog = (readJson(root, CORE_CHANGELOG) ?? {}) as Record<string, unknown>;
  for (const entry of changes.entries) {
    const s = entryScore(entry);
    for (const id of entry.features) {
      const key = changelogKey(id, byId.get(id));
      const list = Array.isArray(changelog[key]) ? (changelog[key] as unknown[]) : [];
      list.push({ version: bare, change: entry.text, ...(s && { cvss: s.vector, score: s.score, severity: s.severity }) });
      changelog[key] = list;
    }
  }
  writeJson(root, CORE_CHANGELOG, changelog);
  writeChanges(root, { entries: [], unseen: {} });
  writeReleased(root, snapshot(entries, behaviour, `v${bare}`));
  return changes.entries.length;
}
