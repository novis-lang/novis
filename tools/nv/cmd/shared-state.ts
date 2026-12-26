// `bun nv shared-state`: the register of every value of the shipped crates that can outlive a request.
//
//     bun nv shared-state            print every site, with its row's life or `no row`
//     bun nv shared-state --check    exit 1 when the register and the sources disagree (CI, nv verify)
//     bun nv shared-state --json     print each site as one JSON line, for whoever writes the rows
//
// Many requests share one thread and one process, so a value left on either can reach the next request.
// `data/shared-state.json` has one row per such value: the file, the name, what it has, how long it
// lives (`LIVES`) and what resets it. A site is a value of a `thread_local!`, or a `static` that can
// change, in the sources of a crate in `CRATES`. `rule:concurrency/cross-request-state-is-explicit` is
// the rule the register serves.
//
// Four properties are worth knowing before changing anything here:
//
// * **It fails closed on a type.** A `static` can change when its type names a type of `CHANGEABLE` or
//   `WRAPPERS`. Every other type name must be in `PLAIN`, so a new type that wraps a cell cannot pass
//   without somebody deciding which list it belongs to.
// * **Test code owes no row.** An item under a `#[cfg(test)]`, and a file only such a `mod` names, is
//   in no shipped binary. `#[cfg(any(test, ...))]` can be in one, so it owes a row.
// * **A name is qualified only where it has to be.** Two sites of one file with one name, such as two
//   functions that each have a `static NEXT`, are `<function>::NEXT` in the register, and
//   `<module>::NEXT` where an inline module has it and no function.
// * **It reads text, not a syntax tree.** `syn` leaves the inside of a macro call as tokens, and every
//   `thread_local!` is one. Comments and literals are blanked first, so neither can be a site.

import { existsSync, readdirSync, readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { ROOT } from "../lib/paths.ts";
import { ArgError, parseArgs } from "../lib/py.ts";

export const summary = "hold the register of every value that can outlive a request to the sources (--check)";

const USAGE = "usage: nv shared-state [-h] [--check | --json]";

/** The register, relative to the repository root. */
export const REGISTER = "data/shared-state.json";

/** The crates a served request runs in. */
export const CRATES = ["nvs-cli", "nvs-codegen", "nvs-config", "nvs-ext", "nvs-host", "nvs-runtime", "nvs-server", "nvs-stdlib"];

/** How long a value lives: `process` and `core` for all of either, `request` when it has something of
 * the running request, and `test` when only `nvs test` sets it. */
export const LIVES = ["process", "core", "request", "test"] as const;

/** The types of the standard library and of `parking_lot` that change behind a shared reference. */
const CHANGEABLE = /^(Atomic\w+|Mutex|RwLock|Once|OnceLock|LazyLock|Cell|RefCell|UnsafeCell|OnceCell|LazyCell|Condvar)$/;

/** The types of this tree that wrap one of `CHANGEABLE`. */
export const WRAPPERS: ReadonlySet<string> = new Set([
  // `Mutex<BTreeMap<..>>` in `nvs-stdlib/src/mail/oauth.rs`.
  "Cache",
  // A list of gauges with a `OnceLock` to the next one.
  "Chunk",
  // A string's header is all `Cell`s, also where the string is immortal.
  "SharedString",
]);

/** The type names a `static` may have and still never change. */
export const PLAIN: ReadonlySet<string> = new Set([
  "Accounting",
  "CoreRecord",
  "Grants",
  "OrdinalSet",
  "Owner",
  "RuleSet",
  "SchedulerHost",
  "Scheme",
  "Stored",
  // The one instance is `Hybrid`, which has no field.
  "SupportedKxGroup",
  // `serde_json`'s, whose one static is `null`.
  "Value",
  "ValueText",
]);

/** The words a type may have and still contain nothing but numbers, flags and empty locks. `AtomicPtr` is
 * not one, because what it points at can be anything. */
const NUMBER = /^(?:Atomic(?:Bool|[IU](?:8|16|32|64|size))|Mutex|Once|OnceLock|Cell|Condvar|bool|[iu](?:8|16|32|64|128|size)|[A-Z][A-Z0-9_]*)$/;

/** Whether a value of `type` is only numbers, flags and empty locks, so it can contain no text and no value
 * of a request. A list that grows, a reference and a name nobody listed are each a no. */
export function onlyNumbers(type: string): boolean {
  const words = type.match(/\b[A-Za-z_]\w*\b(?!\s*::)/g) ?? [];
  return words.length > 0 && !/[&*]/.test(type) && words.every((w) => NUMBER.test(w));
}

/** One value the register owes a row for. */
export interface Site {
  file: string;
  name: string;
  line: number;
  kind: "thread_local" | "static";
  type: string;
}

/** One row of the register. */
export interface Row {
  file: string;
  name: string;
  has: string;
  life: (typeof LIVES)[number];
  reset?: string;
}

/** `text` with every comment, string and character literal blanked, at the same offsets and lines. */
export function blank(text: string): string {
  const out = text.split("");
  const wipe = (from: number, to: number) => {
    for (let k = from; k < to && k < out.length; k++) if (out[k] !== "\n") out[k] = " ";
  };
  let i = 0;
  while (i < text.length) {
    const c = text[i]!;
    const start = i;
    if (c === "/" && text[i + 1] === "/") {
      while (i < text.length && text[i] !== "\n") i++;
      wipe(start, i);
    } else if (c === "/" && text[i + 1] === "*") {
      let depth = 1;
      i += 2;
      while (i < text.length && depth > 0) {
        const two = text.slice(i, i + 2);
        if (two === "/*") depth++;
        else if (two === "*/") depth--;
        i += two === "/*" || two === "*/" ? 2 : 1;
      }
      wipe(start, i);
    } else if (/[A-Za-z_]/.test(c)) {
      const raw = /^[bc]?r(#*)"/.exec(text.slice(i, i + 40));
      if (raw) {
        const close = text.indexOf(`"${raw[1]}`, i + raw[0].length);
        i = close < 0 ? text.length : close + 1 + raw[1]!.length;
        wipe(start, i);
      } else {
        while (i < text.length && /\w/.test(text[i]!)) i++;
      }
    } else if (c === '"') {
      i++;
      while (i < text.length && text[i] !== '"') i += text[i] === "\\" ? 2 : 1;
      i++;
      wipe(start, i);
    } else if (c === "'") {
      // A lifetime has no closing quote, so it is left as it is.
      const literal = /^'(?:\\(?:u\{[^}]*\}|x[0-9A-Fa-f]{2}|.)|[^\\'])'/su.exec(text.slice(i, i + 16));
      i += literal ? literal[0].length : 1;
      if (literal) wipe(start, i);
    } else {
      i++;
    }
  }
  return out.join("");
}

/** The offset just past the bracket that closes the one at `open`. */
function closing(code: string, open: number): number {
  let depth = 0;
  for (let i = open; i < code.length; i++) {
    if ("([{".includes(code[i]!)) depth++;
    else if (")]}".includes(code[i]!) && --depth === 0) return i + 1;
  }
  return code.length;
}

/** The first offset at or after `from` where one of `stops` stands outside every bracket. */
function outside(code: string, from: number, stops: string): number {
  for (let i = from; i < code.length; i++) {
    if (stops.includes(code[i]!)) return i;
    if ("([{".includes(code[i]!)) i = closing(code, i) - 1;
  }
  return code.length;
}

const CFG_TEST = /#\s*\[\s*cfg\s*\(\s*(?:test|all\s*\(\s*test\b[^\]]*)\s*\)\s*\]/g;

/** The spans of `code` that only a test build has, and the files its test-only `mod` items name. An
 * inline module names its own file too, so the files below its folder are found as test-only. */
function testParts(file: string, raw: string, code: string): { spans: [number, number][]; files: string[] } {
  const spans: [number, number][] = [];
  const files: string[] = [];
  if (/^\s*#!\s*\[\s*cfg\s*\(\s*test\s*\)\s*\]/m.test(code)) return { spans: [[0, code.length]], files };
  for (const m of code.matchAll(CFG_TEST)) {
    let at = m.index + m[0].length;
    let path: string | undefined;
    for (;;) {
      const attr = /^\s*#\s*\[/.exec(code.slice(at));
      if (!attr) break;
      const end = closing(code, at + attr[0].length - 1);
      path ??= /#\s*\[\s*path\s*=\s*"([^"]+)"/.exec(raw.slice(at, end))?.[1];
      at = end;
    }
    const stop = outside(code, at, ";{");
    spans.push([m.index, code[stop] === "{" ? closing(code, stop) : stop + 1]);
    const mod = /^\s*(?:pub\s*(?:\([^)]*\))?\s*)?mod\s+(\w+)\s*[;{]/.exec(code.slice(at));
    if (!mod) continue;
    if (path) {
      files.push(join(dirname(file), path).replaceAll("\\", "/"));
    } else {
      const own = /(?:^|\/)(?:mod|lib|main)\.rs$/.test(file) ? dirname(file) : file.replace(/\.rs$/, "");
      files.push(`${own}/${mod[1]}.rs`, `${own}/${mod[1]}/mod.rs`);
    }
  }
  return { spans, files };
}

/** The name of the innermost function or inline module that has offset `at`, or nothing. */
function enclosing(code: string, at: number): string | undefined {
  let name: string | undefined;
  for (const m of code.slice(0, at).matchAll(/\b(?:fn|mod)\s+(\w+)/g)) {
    const body = outside(code, m.index + m[0].length, ";{");
    if (code[body] === "{" && body < at && closing(code, body) > at) name = m[1];
  }
  return name;
}

/** Each file of `sources` a shipped binary can have: its text with comments and literals blanked, and the
 * spans of it that only a test build has. */
export function shipped(sources: ReadonlyMap<string, string>): Map<string, { code: string; spans: [number, number][] }> {
  const code = new Map([...sources].map(([file, text]) => [file, blank(text)] as const));
  const parts = new Map([...code].map(([file, c]) => [file, testParts(file, sources.get(file)!, c)] as const));
  const testFiles = [...new Set([...parts.values()].flatMap((p) => p.files))];
  // A module below a test-only one is test-only too.
  const inTests = (file: string) => testFiles.some((t) => file === t || file.startsWith(`${t.replace(/(\/mod)?\.rs$/, "")}/`));
  return new Map([...code].filter(([file]) => !inTests(file)).map(([file, c]) => [file, { code: c, spans: parts.get(file)!.spans }] as const));
}

/** Every site of `sources` (path to text), and a problem for each `static` whose type no list names. */
export function sites(
  sources: ReadonlyMap<string, string>,
  wrappers: ReadonlySet<string> = WRAPPERS,
  plain: ReadonlySet<string> = PLAIN,
): { sites: Site[]; problems: string[] } {
  const found: Site[] = [];
  const problems: string[] = [];
  for (const [file, { code: c, spans }] of shipped(sources)) {
    const locals = [...c.matchAll(/\bthread_local!\s*[({[]/g)].map((m) => [m.index, closing(c, m.index + m[0].length - 1)] as const);
    const here: { site: Site; at: number }[] = [];
    for (const m of c.matchAll(/(?<!')\bstatic\s+(mut\s+)?(\$?\w+)\s*:(?!:)/g)) {
      const at = m.index;
      if (spans.some(([a, b]) => a <= at && at < b)) continue;
      const from = at + m[0].length;
      const type = c.slice(from, outside(c, from, "=;")).replace(/\s+/g, " ").trim();
      const line = c.slice(0, at).split("\n").length;
      const local = locals.some(([a, b]) => a <= at && at < b);
      if (!local && !m[1]) {
        // The last segment of each path, without lifetimes.
        const names = type.replace(/'\w+/g, "").match(/\b[A-Za-z_]\w*\b(?!\s*::)/g) ?? [];
        if (!names.some((n) => CHANGEABLE.test(n) || wrappers.has(n))) {
          // A name in capitals alone is a constant, such as an array's length.
          const unknown = names.find((n) => /^[A-Z]/.test(n) && !/^[A-Z][A-Z0-9_]+$/.test(n) && !plain.has(n));
          if (unknown) {
            problems.push(
              `${file}:${line}: \`static ${m[2]}\` has the type \`${unknown}\`, which no list of tools/nv/cmd/shared-state.ts names. ` +
                "Add it to WRAPPERS when it wraps a cell, a lock or an atomic, and to PLAIN when it cannot change.",
            );
          }
          continue;
        }
      }
      here.push({ site: { file, name: m[2]!, line, kind: local ? "thread_local" : "static", type }, at });
    }
    const names = here.map((h) => h.site.name);
    for (const { site, at } of here) {
      const owner = names.filter((n) => n === site.name).length > 1 ? enclosing(c, at) : undefined;
      found.push(owner ? { ...site, name: `${owner}::${site.name}` } : site);
    }
  }
  return { sites: found, problems };
}

const key = (s: { file: string; name: string }) => `${s.file} ${s.name}`;

/** What is wrong with `rows` as the register of `found`. */
export function compare(found: readonly Site[], rows: readonly Row[]): string[] {
  const problems: string[] = [];
  const owed = new Map<string, Site>();
  for (const s of found) {
    const first = owed.get(key(s));
    if (first) problems.push(`${s.file}:${s.line}: a second \`${s.name}\`, beside line ${first.line}. Rename one, so each has a row.`);
    else owed.set(key(s), s);
  }
  const seen = new Set<string>();
  let last = "";
  for (const r of rows) {
    const k = key(r);
    const at = `${REGISTER}: \`${r.name}\` of ${r.file}`;
    if (seen.has(k)) problems.push(`${at} has two rows.`);
    else if (k < last) problems.push(`${at} is out of order. Rows are sorted by file, then by name.`);
    seen.add(k);
    last = k;
    if (!owed.has(k)) problems.push(`${at} names no site. Delete the row, or name the value as the source does.`);
    if (!LIVES.includes(r.life)) problems.push(`${at} has the life \`${r.life}\`. It is one of ${LIVES.join(", ")}.`);
    if (!r.has?.trim()) problems.push(`${at} does not say what the value has.`);
    if (r.life === "request" && !r.reset?.trim()) problems.push(`${at} has something of a request and names no reset.`);
  }
  for (const [k, s] of owed) {
    if (seen.has(k)) continue;
    problems.push(`${s.file}:${s.line}: \`${s.name}\` can outlive a request and has no row. Add one to ${REGISTER}: what it has, how long it lives and what resets it.`);
  }
  return problems;
}

/** Every `.rs` file under the `src/` of each of `crates`. */
export function readSources(root: string, crates: readonly string[] = CRATES): Map<string, string> {
  const out = new Map<string, string>();
  for (const crate of crates) {
    const src = `crates/${crate}/src`;
    const files = (readdirSync(join(root, src), { recursive: true }) as string[]).map((f) => f.replaceAll("\\", "/"));
    for (const f of files.filter((f) => f.endsWith(".rs")).sort()) out.set(`${src}/${f}`, readFileSync(join(root, src, f), "utf8"));
  }
  return out;
}

function help(): string {
  return [
    USAGE,
    "",
    `Hold ${REGISTER} to every thread-local and every changeable static of the shipped crates.`,
    "",
    "options:",
    "  -h, --help  show this help message and exit",
    "  --check     exit 1 when a site has no row, a row has no site, or a request row names no reset",
    "  --json      print each site as one JSON line",
  ].join("\n");
}

export async function run(args: string[]): Promise<number> {
  let flags: Set<string>;
  try {
    ({ flags } = parseArgs(args, { flags: ["--check", "--json"], valued: [] }));
  } catch (e) {
    if (!(e instanceof ArgError)) throw e;
    console.error(`${USAGE}\nnv shared-state: error: ${e.message}`);
    return 2;
  }
  if (flags.has("--help")) {
    console.log(help());
    return 0;
  }
  const { sites: found, problems } = sites(readSources(ROOT));
  if (flags.has("--json")) {
    for (const s of found) console.log(JSON.stringify(s));
    return 0;
  }
  const path = join(ROOT, REGISTER);
  const rows = existsSync(path) ? (JSON.parse(readFileSync(path, "utf8")) as { rows: Row[] }).rows : [];
  if (!flags.has("--check")) {
    const lives = new Map(rows.map((r) => [key(r), r.life]));
    for (const s of found) console.log(`${s.file}:${s.line}  ${s.name}  ${lives.get(key(s)) ?? "no row"}`);
    return 0;
  }
  problems.push(...compare(found, rows));
  if (problems.length > 0) {
    console.error(problems.join("\n"));
    console.error(`\nshared-state: ${problems.length} problem(s)`);
    return 1;
  }
  console.log(`shared-state: ${rows.length} rows current`);
  return 0;
}
