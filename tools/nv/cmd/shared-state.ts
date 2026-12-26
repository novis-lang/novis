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
// Six properties are worth knowing before changing anything here:
//
// * **It fails closed on a type.** A `static` can change when its type names a type of `CHANGEABLE` or
//   `WRAPPERS`. Every other type name must be in `PLAIN`, so a new type that wraps a cell cannot pass
//   without somebody deciding which list it belongs to.
// * **Test code owes no row.** An item under a `#[cfg(test)]`, and a file only such a `mod` names, is
//   in no shipped binary. `#[cfg(any(test, ...))]` can be in one, so it owes a row.
// * **A name is qualified only where it has to be.** Two sites of one file with one name, such as two
//   functions that each have a `static NEXT`, are `<function>::NEXT` in the register, and
//   `<module>::NEXT` where an inline module has it and no function.
// * **A set-once value names who fills it.** Where an initializer uses something its function was given,
//   the row's `set_by` has each caller of that function, so a new one is read before it passes. A caller
//   that imports the function by its bare name is not found.
// * **A private value can name its users.** A row's `used_by` has every function that names the value, so a new
//   one is read before it passes. It is for a value that gets nothing of a request from any of them.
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

/** The words a type may have and still contain nothing but numbers, flags and empty locks. An `Arc` or a
 * `RefCell` is as plain as what it has. `AtomicPtr` is not one, because what it points at can be anything. A
 * `RandomState` is two random numbers. */
const NUMBER = /^(?:Arc|Atomic(?:Bool|[IU](?:8|16|32|64|size))|Mutex|RefCell|Once|OnceLock|OnceCell|Cell|Condvar|Option|RandomState|Instant|bool|[iu](?:8|16|32|64|128|size)|[A-Z][A-Z0-9_]*)$/;

/** Whether a value of `type` is only numbers, flags and empty locks, so it can contain no text and no value
 * of a request. A list that grows, a reference, an array of bytes and a name nobody listed are each a no. */
export function onlyNumbers(type: string): boolean {
  const words = type.match(/\b[A-Za-z_]\w*\b(?!\s*::)/g) ?? [];
  return words.length > 0 && !/[&*]|\[\s*u8\b/.test(type) && words.every((w) => NUMBER.test(w));
}

/** Structs and enums of this tree, and one of `std`, that have only numbers and flags, or nothing at all. */
const COUNTS: ReadonlySet<string> = new Set(["Ends", "ExitCode", "Leave", "Round", "Step", "Work"]);

/** The types of the fields of `struct name { .. }` in `code`, or nothing where `code` does not define exactly
 * one such struct. One with type parameters or with no field names is not read. */
function fieldTypes(name: string, code: string): string[] | undefined {
  const found = [...code.matchAll(new RegExp(`\\bstruct\\s+${name}\\b\\s*(.)`, "g"))];
  if (found.length !== 1 || found[0]![1] !== "{") return undefined;
  const open = found[0]!.index + found[0]![0].length - 1;
  const end = closing(code, open) - 1;
  const types: string[] = [];
  for (let at = open + 1; at < end; ) {
    // A comma inside `<..>` parts a field in two, and the second half then reads as no field.
    const stop = Math.min(outside(code, at, ","), end);
    const field = code.slice(at, stop).replace(/#\s*\[[^\]]*\]/g, "").trim();
    at = stop + 1;
    if (!field) continue;
    const type = /^(?:pub\s*(?:\([^)]*\)\s*)?)?\w+\s*:(?!:)([^]*)$/.exec(field)?.[1];
    if (type === undefined) return undefined;
    types.push(type.trim());
  }
  return types;
}

/** Whether `name` is a struct of `code` whose every field is a number, a flag or an empty lock. `open` has the
 * structs above this one, so a list whose entries point at the next one is judged by its other fields. */
function countingStruct(name: string, code: string, open: readonly string[]): boolean {
  if (open.includes(name)) return true;
  return fieldTypes(name, code)?.every((type) => onlyNumbers(reduced(type, code, [...open, name]))) ?? false;
}

/** `type` with each bare function pointer, each type of `COUNTS` and each struct of numbers as a flag. A `fn`
 * captures nothing, so it names code of the binary and can contain nothing a request gave. `code` is the site's
 * file, which has the `type` aliases and the structs. A struct of another file stays, because a name alone does
 * not say which one it is. A `&'static` or a `Vec` of a struct of numbers is a flag too, and a `Vec` of bare
 * numbers is not, because it can be a text. A closure (`Fn`, `FnOnce`) can capture, so it stays. */
export function reduced(type: string, code: string, open: readonly string[] = []): string {
  const pointer = /\bfn\s*\([^()]*\)(?:\s*->\s*[\w:]+)?/g;
  const alias = (name: string) => new RegExp(`\\btype\\s+${name}\\s*=\\s*fn\\s*\\(`).test(code);
  return type
    .replace(pointer, "bool")
    .replace(/(&\s*'static\s+|\bVec\s*<\s*)?(?<!::\s*)\b([A-Z]\w*)\b(\s*>)?/g, (all, before: string | undefined, name: string, after = "") => {
      if (NUMBER.test(name) || !countingStruct(name, code, open)) return all;
      if (before?.startsWith("Vec")) return after ? "bool" : all;
      return `bool${after}`;
    })
    .replace(/\b[A-Z]\w*\b/g, (name) => (COUNTS.has(name) || alias(name) ? "bool" : name));
}

/** The type names that never change behind a shared reference. A value that is set once and has only these
 * is what its initializer made, for as long as the process runs. */
export const FROZEN: ReadonlySet<string> = new Set([
  ...["Arc", "BTreeMap", "BTreeSet", "Box", "HashMap", "HashSet", "Option", "PathBuf", "Result", "String", "Vec"],
  ...["bool", "static", "str", "u8", "u16", "u32", "u64", "usize"],
  // Handles of the operating system: the null device, an unbound socket and the job of the child processes.
  ...["File", "OwnedHandle", "UnixDatagram"],
  // `rustls`'s certificates, which only a `&mut` adds to.
  "RootCertStore",
  // Structs of this tree with no cell, lock or atomic in them.
  ...["ClassTable", "CpuId", "Descriptors", "Digest", "Embedded", "Epoch", "Folder", "Manifest", "Options", "Profile", "SpoolUnusable"],
  // The one resolver of client certificates, which has no field.
  "Recording",
]);

/** Words of a closure that are no variable of its function. */
const KEYWORD = /^(?:as|crate|else|false|for|if|in|let|match|move|mut|ref|return|true|while)$/;

/** Whether no file above or beside this one can name the static `name` of `code`. An indented `pub(super)` is
 * of an inline module, so it is this file's. */
function isPrivate(name: string, code: string): boolean {
  return !new RegExp(`^pub\\b.*\\bstatic\\s+${name}\\b|\\bpub(?!\\s*\\(super\\)).*\\bstatic\\s+${name}\\b`, "m").test(code);
}

/** Each function that names `site`, as `<file>::<function>` in order, or nothing where the value is not private.
 * Two functions of one name are two entries. The modules below a file can name its private values, so their
 * files are read too, except one that declares a value of that name itself. */
export function usersOf(site: Site, files: ReturnType<typeof shipped>): string[] | undefined {
  const name = site.name.split("::").pop()!;
  if (!isPrivate(name, files.get(site.file)!.code)) return undefined;
  const below = /(?:^|\/)(?:mod|lib|main)\.rs$/.test(site.file) ? `${dirname(site.file)}/` : site.file.replace(/\.rs$/, "/");
  const out = new Map<string, string>();
  for (const [file, { code, spans }] of files) {
    if (file !== site.file && (!file.startsWith(below) || new RegExp(`\\bstatic\\s+${name}\\b`).test(code))) continue;
    for (const m of code.matchAll(new RegExp(`(?<!\\bstatic\\s+)\\b${name}\\b`, "g"))) {
      if (spans.some(([a, b]) => a <= m.index && m.index < b)) continue;
      const item = enclosingItem(code, m.index);
      out.set(`${file} ${item?.at ?? "-"}`, `${file}::${item?.name ?? "-"}`);
    }
  }
  return [...out.values()].sort();
}

/** A function that puts something its caller gave into a value. */
export interface Setter {
  name: string;
  method: boolean;
}

/** The functions that put something a caller gave into `site`, which is set once. There is none where each
 * initializer reads nothing its function was given, so no request's data can be in the value. The answer is
 * nothing where the value can change after it is set, or where a use of it is not understood. */
export function settersOf(site: Site, code: string, spans: readonly [number, number][]): Setter[] | undefined {
  const inner = /^(?:[\w:]*::)?(OnceLock|OnceCell|LazyLock|LazyCell)\s*<(.*)>$/.exec(site.type);
  if (!inner) return undefined;
  const words = inner[2]!.match(/\b[A-Za-z_]\w*\b(?!\s*::)/g) ?? [];
  if (inner[2]!.includes("*") || !words.every((w) => FROZEN.has(w))) return undefined;
  // The initializer of a lazy value has no parameter and nothing to capture.
  if (inner[1]!.startsWith("Lazy")) return [];
  const name = site.name.split("::").pop()!;
  // Another file can fill a value it can name.
  if (!isPrivate(name, code)) return undefined;
  const setters = new Map<string, Setter>();
  for (const m of code.matchAll(new RegExp(`(?<!\\bstatic\\s+)\\b${name}\\b`, "g"))) {
    if (spans.some(([a, b]) => a <= m.index && m.index < b)) continue;
    const use = /^\s*\.\s*(get|set|get_or_init)\s*\(/.exec(code.slice(m.index + name.length));
    if (!use) return undefined;
    if (use[1] === "get") continue;
    const inside = [...code.slice(0, m.index).matchAll(/\bfn\s+(\w+)/g)].findLast((f) => {
      const body = outside(code, f.index + f[0].length, ";{");
      return code[body] === "{" && body < m.index && closing(code, body) > m.index;
    });
    if (!inside) return undefined;
    const open = code.indexOf("(", inside.index);
    const parameters = code.slice(open + 1, closing(code, open) - 1).trim();
    if (!parameters) continue;
    const from = m.index + name.length + use[0].length;
    const given = code.slice(from, closing(code, from - 1) - 1);
    // A closure that names nothing its function knows captures nothing.
    const known = new Set(code.slice(open, m.index).match(/\b[a-z_]\w*\b/g) ?? []);
    const own = new Set([...given.matchAll(/\|([^|]*)\||\blet\s+(?:mut\s+)?(\w+)/g)].flatMap((w) => (w[1] ?? w[2] ?? "").match(/\w+/g) ?? []));
    const read = [...given.matchAll(/(?<![.\w]|::)[a-z_]\w*\b(?!\s*(?:::|\(|!))/g)].map((w) => w[0]);
    if (use[1] === "get_or_init" && !read.some((n) => known.has(n) && !own.has(n) && !KEYWORD.test(n))) continue;
    setters.set(inside[1]!, { name: inside[1]!, method: /^&?\s*(?:mut\s+)?self\b/.test(parameters) });
  }
  return [...setters.values()];
}

/** Each `<file>::<function>` of `files` that names one of `setters`, in order. A name is the setter's own
 * in its file, `<module>::<setter>` in another one, and `.<setter>(` for a method. */
export function callersOf(site: Site, setters: readonly Setter[], files: ReturnType<typeof shipped>): string[] {
  const module = site.file.replace(/(?:\/(?:mod|lib))?\.rs$/, "").split("/").pop()!;
  const out = new Set<string>();
  for (const { name, method } of setters) {
    for (const [file, { code, spans }] of files) {
      const there = file === site.file ? `(?<!\\bfn\\s+|\\.\\s*)\\b${name}\\b` : `\\b${module}::${name}\\b`;
      for (const m of code.matchAll(new RegExp(method ? `\\.\\s*${name}\\s*\\(` : there, "g"))) {
        if (!spans.some(([a, b]) => a <= m.index && m.index < b)) out.add(`${file}::${enclosing(code, m.index) ?? "-"}`);
      }
    }
  }
  return [...out].sort();
}

/** What `found` says of who fills each value, by the row's key. `nobody` has the values that no caller can
 * give anything to: numbers, bare functions, and set-once values made of nothing their function was given.
 * `callers` has every function that fills one of the other set-once values. */
export function fillers(found: readonly Site[], files: ReturnType<typeof shipped>): { nobody: Set<string>; callers: Map<string, string[]> } {
  const nobody = new Set<string>();
  const callers = new Map<string, string[]>();
  for (const s of found) {
    const { code, spans } = files.get(s.file)!;
    const setters = onlyNumbers(reduced(s.type, code)) ? [] : settersOf(s, code, spans);
    if (setters?.length === 0) nobody.add(key(s));
    else if (setters) callers.set(key(s), callersOf(s, setters, files));
  }
  return { nobody, callers };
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
  /** Each function that fills a value that is set once, where what it puts there comes from its caller. */
  set_by?: string[];
  /** Each function that names a private value, where somebody read all of them. */
  used_by?: string[];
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
  return enclosingItem(code, at)?.name;
}

/** The innermost function or inline module that has offset `at`, with its own offset, or nothing. */
function enclosingItem(code: string, at: number): { name: string; at: number } | undefined {
  let item: { name: string; at: number } | undefined;
  for (const m of code.slice(0, at).matchAll(/\b(?:fn|mod)\s+(\w+)/g)) {
    const body = outside(code, m.index + m[0].length, ";{");
    if (code[body] === "{" && body < at && closing(code, body) > at) item = { name: m[1]!, at: m.index };
  }
  return item;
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

/** What is wrong with `rows` as the register of `found`. `callers` is that of `fillers`, and `users` is `usersOf`. */
export function compare(
  found: readonly Site[],
  rows: readonly Row[],
  callers: ReadonlyMap<string, string[]> = new Map(),
  users: (site: Site) => string[] | undefined = () => undefined,
): string[] {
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
  for (const r of rows) {
    const now = callers.get(key(r)) ?? [];
    if (JSON.stringify(now) === JSON.stringify(r.set_by ?? [])) continue;
    problems.push(
      `${REGISTER}: \`${r.name}\` of ${r.file} is set by ${now.join(", ") || "no caller"}, and its \`set_by\` has ${r.set_by?.join(", ") || "none"}. ` +
        "Check that each one runs at the start and gives nothing of a request, then write the list.",
    );
  }
  for (const r of rows) {
    const s = owed.get(key(r));
    if (!r.used_by || !s) continue;
    const now = users(s);
    if (JSON.stringify(now) === JSON.stringify(r.used_by)) continue;
    const at = `${REGISTER}: \`${r.name}\` of ${r.file}`;
    problems.push(
      now
        ? `${at} is named by ${now.join(", ") || "no function"}, and its \`used_by\` has ${r.used_by.join(", ") || "none"}. ` +
            "Check that each one puts nothing of a request into it, then write the list."
        : `${at} has a \`used_by\`, and the value is not private. Make it private, or give its path a test.`,
    );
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
  const sources = readSources(ROOT);
  const { sites: found, problems } = sites(sources);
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
  const files = shipped(sources);
  problems.push(...compare(found, rows, fillers(found, files).callers, (site) => usersOf(site, files)));
  if (problems.length > 0) {
    console.error(problems.join("\n"));
    console.error(`\nshared-state: ${problems.length} problem(s)`);
    return 1;
  }
  console.log(`shared-state: ${rows.length} rows current`);
  return 0;
}
