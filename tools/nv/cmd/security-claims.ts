// `bun nv security-claims`: the register of every path that could break a claim of `SECURITY.md`.
//
//     bun nv security-claims                      print each claim's rows by table, and how many are guarded
//     bun nv security-claims --check              exit 1 when the register, the claims and the tables disagree
//     bun nv security-claims --check --complete   exit 1 also when a path is unexamined
//     bun nv security-claims --write              add the rows the text tables owe, drop the ones that name
//                                                 nothing, and put every row in order
//
// `data/security-claims.json` has one row per path: the claim, the path, where it is, its state and its
// guards. The claims are the bold titles of the bullets in `SECURITY.md` § *What counts as a
// vulnerability*. `rule:security/a-claim-lists-its-paths` is the rule the register serves.
//
// Four properties are worth knowing before changing anything here:
//
// * **A path is a row of a table the code reads, where there is one.** `TABLES` reads each table from the
//   sources, and the register must have the same rows. A path in no table names its file or folder in
//   `at`, and somebody writes that row by hand.
// * **The registry's tables are held by a Rust test.** Functions and macros build many members of the
//   registry, so its text does not say what it has. `crates/nvs-stdlib/tests/security_claims.rs` reads
//   the registry itself and compares the tables of `REGISTRY_TABLES`. It prints each missing row as JSON.
// * **It fails closed on a table it cannot read.** A table that gives no path is a problem, because a
//   renamed constant would otherwise pass with no rows.
// * **A guard is checked for existence alone.** Whether it goes red when the claim breaks is what the
//   session that writes `guarded` has read. The four forms are in `guardProblem`.

import { existsSync, readdirSync, readFileSync, statSync } from "node:fs";
import { join } from "node:path";
import { ROOT } from "../lib/paths.ts";
import { ArgError, parseArgs } from "../lib/py.ts";
import type { Infer } from "../lib/schema.ts";
import { load, write } from "../lib/store.ts";
import { securityClaims } from "../schema/security-claims.ts";
import { fillers, readSources, REGISTER as SHARED_STATE, shipped, sites, type Row as SharedRow, type Site } from "./shared-state.ts";

export const summary = "hold the register of every path that could break a security claim to the sources (--check)";

const USAGE = "usage: nv security-claims [-h] [--check [--complete] | --write]";

/** The register, relative to the repository root. */
export const REGISTER = "data/security-claims.json";

const POLICY = "SECURITY.md";

export type Row = Infer<typeof securityClaims.schema>["rows"][number];

/** One table the code reads: the claim its paths could break, and the paths. */
export interface Table {
  claim: string;
  paths: string[];
}

/** The tables `crates/nvs-stdlib/tests/security_claims.rs` compares, each with its claim. */
export const REGISTRY_TABLES: Readonly<Record<string, string>> = {
  // Each parameter of a `Core` member that has a mark, by its mark.
  parameters: "Qualifier bypass",
  // `CAPABILITIES`, `CONSTRUCT_CAPABILITIES` and `NEEDS_NONE` of `crates/nvs-stdlib/src/registry.rs`.
  capabilities: "Extension sandbox or capability escape",
  constructs: "Extension sandbox or capability escape",
  "needs-none": "Extension sandbox or capability escape",
};

/** The titles of the claims in `text`, which is `SECURITY.md`. */
export function claimsOf(text: string): string[] {
  const from = text.search(/^## What counts as a vulnerability$/m);
  if (from < 0) return [];
  const rest = text.slice(from + 3);
  const end = rest.search(/^## /m);
  return [...rest.slice(0, end < 0 ? undefined : end).matchAll(/^- \*\*(.+?)\*\*/gm)].map((m) => m[1]!);
}

/** The keys of `DEFAULTS` in `text`, which is `crates/nvs-config/src/defaults.rs`: the ones that bound
 * something, and the rest. A duration of a cookie, a header or a session is a protocol default. */
export function defaultsOf(text: string): { limits: string[]; defaults: string[] } {
  const from = text.search(/^pub const DEFAULTS\b/m);
  const table = from < 0 ? "" : text.slice(from, text.indexOf("\n];", from));
  const limits: string[] = [];
  const defaults: string[] = [];
  for (const m of table.matchAll(/^\s*row!\(\s*"([^"]+)",(?:\s*Scope::\w+(?:\([^)]*\))?,)?\s*Value::(\w+)/gm)) {
    const bounds = /^(?:Size|Count|Time|Cores|Serving|Inherit|InheritServing)$/.test(m[2]!);
    const protocol = /^(?:http\.headers|http\.cors|session)\./.test(m[1]!);
    (bounds && !protocol ? limits : defaults).push(m[1]!);
  }
  return { limits, defaults };
}

/** Each host function and WASI interface that `sources` (the `src/` of `nvs-ext`) links for a guest. */
export function importsOf(sources: ReadonlyMap<string, string>): string[] {
  const out: string[] = [];
  for (const [file, { code, spans }] of shipped(sources)) {
    const text = sources.get(file)!;
    let from = "";
    for (const m of text.matchAll(/\.(instance|resource|func_\w+)\(\s*"([^"]+)"/g)) {
      // A call in a comment or in a test links nothing.
      if (code[m.index] !== "." || spans.some(([a, b]) => a <= m.index && m.index < b)) continue;
      if (m[1] === "instance") from = m[2]!;
      else out.push(`${from} ${m[2]}`);
    }
    for (const m of text.matchAll(/^pub const (?:LINKED|STUBBED): &\[&str\] = &\[([^\]]*)\]/gm)) {
      out.push(...[...m[1]!.matchAll(/"([^"]+)"/g)].map((s) => s[1]!));
    }
  }
  return out;
}

/** Each file of `sources` whose shipped code has the word `unsafe`. */
export function unsafeFiles(sources: ReadonlyMap<string, string>): string[] {
  return [...shipped(sources)]
    .filter(([, { code, spans }]) => [...code.matchAll(/\bunsafe\b/g)].some((m) => !spans.some(([a, b]) => a <= m.index && m.index < b)))
    .map(([file]) => file);
}

/** Each `core` and `process` value of `rows` that something of a request can reach. `fillers` reads it from
 * the sources of `found`, so a counter that becomes a list is a path from then on, and so is a set-once
 * value that starts to use what its function was given. A value with no site is a path too. */
export function sharedPaths(rows: readonly SharedRow[], found: readonly Site[], sources: ReadonlyMap<string, string>): string[] {
  const { nobody } = fillers(found, shipped(sources));
  return rows
    .filter((r) => r.life === "core" || r.life === "process")
    .map((r) => `${r.file} ${r.name}`)
    .filter((path) => !nobody.has(path));
}

/** Every table read from the text of the tree at `root`. */
export function textTables(root: string): Record<string, Table> {
  const read = (path: string) => readFileSync(join(root, path), "utf8");
  const crates = readdirSync(join(root, "crates")).filter((c) => existsSync(join(root, "crates", c, "src")));
  const shared = (JSON.parse(read(SHARED_STATE)) as { rows: SharedRow[] }).rows;
  const sources = readSources(root);
  const { limits, defaults } = defaultsOf(read("crates/nvs-config/src/defaults.rs"));
  const folder = (path: string, keep: (name: string) => boolean) => readdirSync(join(root, path)).filter(keep).map((n) => `${path}/${n}`);
  return {
    "shared-state": {
      claim: "Request or isolate boundary escape",
      paths: sharedPaths(shared, sites(sources).sites, sources),
    },
    "extension-imports": { claim: "Extension sandbox or capability escape", paths: importsOf(readSources(root, ["nvs-ext"])) },
    // `nvs-fuzz-checks` is in no shipped binary.
    unsafe: { claim: "Memory unsafety", paths: unsafeFiles(readSources(root, crates.filter((c) => c !== "nvs-fuzz-checks"))) },
    limits: { claim: "Process-wide impact from one request", paths: limits },
    defaults: { claim: "Unsafe protocol or platform defaults", paths: defaults },
    workflows: { claim: "Supply chain", paths: folder(".github/workflows", (n) => /\.ya?ml$/.test(n)) },
    vendor: { claim: "Supply chain", paths: folder("vendor", (n) => statSync(join(root, "vendor", n)).isDirectory()) },
  };
}

/** What is wrong with `guard`, or nothing. The four forms are `test:<file>::<name>` for a Rust or a bun
 * test, `case:<file>` for a conformance case or an attack, `fuzz:<target>`, and `check:<nv command>`. */
export function guardProblem(guard: string, root: string): string | undefined {
  const m = /^(test|case|fuzz|check):(.+)$/.exec(guard);
  if (!m) return "is not `test:<file>::<name>`, `case:<file>`, `fuzz:<target>` or `check:<nv command>`";
  const [, kind, what] = m as unknown as [string, string, string];
  const isFile = (path: string) => existsSync(join(root, path)) && statSync(join(root, path)).isFile();
  if (kind === "case") return isFile(what) ? undefined : "names no file";
  if (kind === "fuzz") return isFile(`fuzz/fuzz_targets/${what}.rs`) ? undefined : "names no fuzz target";
  if (kind === "check") return isFile(`tools/nv/cmd/${what.split(" ")[0]}.ts`) ? undefined : "names no `bun nv` command";
  const at = what.indexOf("::");
  const file = at < 0 ? what : what.slice(0, at);
  const name = at < 0 ? "" : what.slice(at + 2);
  if (!name) return "names no test after `::`";
  if (!isFile(file)) return "names no file";
  const text = readFileSync(join(root, file), "utf8");
  // A Rust test may be named with its module, `tests::<name>`.
  const has = file.endsWith(".rs") ? new RegExp(`\\bfn ${name.split("::").pop()!.replace(/\W/g, "\\$&")}\\b`).test(text) : text.includes(`"${name}"`);
  return has ? undefined : `names no test of ${file}`;
}

const key = (r: Row) => JSON.stringify([r.claim, r.table ?? "", r.table ? "" : (r.at ?? ""), r.path]);

/** The register's order: the claims as `SECURITY.md` has them, then each claim's rows with no table, then
 * its tables by name, and the paths of each. */
function order(claims: readonly string[]): (a: Row, b: Row) => number {
  const less = (a: string, b: string) => (a < b ? -1 : a > b ? 1 : 0);
  return (a, b) =>
    claims.indexOf(a.claim) - claims.indexOf(b.claim) || less(a.table ?? "", b.table ?? "") || less(a.at ?? "", b.at ?? "") || less(a.path, b.path);
}

/** What the comparison reads outside the register. */
export interface World {
  claims: readonly string[];
  tables: Readonly<Record<string, Table>>;
  exists: (path: string) => boolean;
  guard: (guard: string) => string | undefined;
}

/** What is wrong with `rows` as the register of `world`. `complete` also refuses an unexamined path. */
export function compare(rows: readonly Row[], world: World, complete = false): string[] {
  const problems: string[] = [];
  const { claims, tables } = world;
  if (claims.length === 0) problems.push(`${POLICY}: § *What counts as a vulnerability* has no bullet that starts with a bold title.`);
  const claimOf = (table: string) => tables[table]?.claim ?? REGISTRY_TABLES[table];
  const paths = new Map(Object.entries(tables).map(([name, t]) => [name, new Set(t.paths)] as const));
  const has = new Map(Object.keys(tables).map((name) => [name, new Set<string>()] as const));
  const seen = new Set<string>();
  const inOrder = order(claims);

  for (const [i, r] of rows.entries()) {
    const at = `${REGISTER}: \`${r.path}\` of ${r.table ? `the table \`${r.table}\`` : (r.at ?? "no place")}`;
    if (seen.has(key(r))) problems.push(`${at} has two rows.`);
    else if (i > 0 && inOrder(rows[i - 1]!, r) > 0) problems.push(`${at} is out of order. Run \`bun nv security-claims --write\`.`);
    seen.add(key(r));
    if (!claims.includes(r.claim)) problems.push(`${at} names the claim \`${r.claim}\`, which ${POLICY} does not make.`);
    if (!r.path.trim()) problems.push(`${at} does not say what the path is.`);
    if ((r.table === undefined) === (r.at === undefined)) problems.push(`${at} needs \`table\` or \`at\`, and not both.`);
    if (r.at !== undefined && !world.exists(r.at)) problems.push(`${at} names no file or folder.`);
    if (r.table !== undefined) {
      const claim = claimOf(r.table);
      if (!claim) problems.push(`${at} names a table that is in neither TABLES nor REGISTRY_TABLES.`);
      else if (claim !== r.claim) problems.push(`${at} is under \`${r.claim}\`. The table's claim is \`${claim}\`.`);
      has.get(r.table)?.add(r.path);
      if (paths.has(r.table) && !paths.get(r.table)!.has(r.path)) problems.push(`${at} is not in that table. Delete the row, or name the path as the table does.`);
    }
    for (const g of r.guards ?? []) {
      const wrong = world.guard(g);
      if (wrong) problems.push(`${at}: the guard \`${g}\` ${wrong}.`);
    }
    if (r.state === "guarded" && !r.guards?.length) problems.push(`${at} is guarded and names no guard.`);
    if (complete && r.state === "unexamined") problems.push(`${at} is unexamined.`);
  }

  for (const claim of claims) if (!rows.some((r) => r.claim === claim)) problems.push(`${POLICY}: the claim \`${claim}\` has no row in ${REGISTER}.`);
  for (const name of Object.keys(REGISTRY_TABLES)) if (!rows.some((r) => r.table === name)) problems.push(`${REGISTER}: the table \`${name}\` has no row.`);
  for (const [name, t] of Object.entries(tables)) {
    if (t.paths.length === 0) problems.push(`the table \`${name}\` gave no path. Its source moved, so tools/nv/cmd/security-claims.ts reads nothing.`);
    for (const p of paths.get(name)!) {
      if (!has.get(name)!.has(p)) problems.push(`\`${p}\` of the table \`${name}\` has no row. Run \`bun nv security-claims --write\`, then examine it.`);
    }
  }
  return problems;
}

/** `rows` in order, with a row for each path of `world.tables` and none for a path that left its table. */
export function updated(rows: readonly Row[], world: World): { rows: Row[]; added: Row[]; dropped: Row[] } {
  const dropped = rows.filter((r) => r.table !== undefined && world.tables[r.table] && !world.tables[r.table]!.paths.includes(r.path));
  const has = new Set(rows.map((r) => `${r.table} ${r.path}`));
  const added = Object.entries(world.tables).flatMap(([table, t]) =>
    [...new Set(t.paths)].filter((path) => !has.has(`${table} ${path}`)).map((path): Row => ({ claim: t.claim, table, path, state: "unexamined" })),
  );
  return { rows: [...rows.filter((r) => !dropped.includes(r)), ...added].sort(order(world.claims)), added, dropped };
}

function help(): string {
  return [
    USAGE,
    "",
    `Hold ${REGISTER} to the claims of ${POLICY} and to the tables the code reads.`,
    "",
    "options:",
    "  -h, --help  show this help message and exit",
    "  --check     exit 1 when a claim or a table's path has no row, a row names nothing, or a guard does not exist",
    "  --complete  with --check, exit 1 also when a path is unexamined",
    "  --write     add and drop the rows of the tables read from text, and put every row in order",
  ].join("\n");
}

export async function run(args: string[]): Promise<number> {
  let flags: Set<string>;
  try {
    ({ flags } = parseArgs(args, { flags: ["--check", "--complete", "--write"], valued: [] }));
    if (flags.has("--write") && flags.has("--check")) throw new ArgError("argument --write: not allowed with argument --check");
    if (flags.has("--complete") && !flags.has("--check")) throw new ArgError("argument --complete: needs --check");
  } catch (e) {
    if (!(e instanceof ArgError)) throw e;
    console.error(`${USAGE}\nnv security-claims: error: ${e.message}`);
    return 2;
  }
  if (flags.has("--help")) {
    console.log(help());
    return 0;
  }
  const world: World = {
    claims: claimsOf(readFileSync(join(ROOT, POLICY), "utf8")),
    tables: textTables(ROOT),
    exists: (path) => existsSync(join(ROOT, path)),
    guard: (guard) => guardProblem(guard, ROOT),
  };
  const [record] = load(securityClaims);
  const wrong = record ? record.issues.map((i) => `${REGISTER}: ${i.at} ${i.message}`) : [`${REGISTER} does not exist.`];
  // `--write` repairs the layout, and nothing else that is wrong with the file.
  if (!record || (wrong.length > 0 && !(flags.has("--write") && securityClaims.schema.is(record.value)))) {
    console.error(`${wrong.join("\n")}\n\nsecurity-claims: ${wrong.length} problem(s)`);
    return 1;
  }
  const { rows } = record.value;

  if (flags.has("--write")) {
    const next = updated(rows, world);
    for (const r of next.dropped) console.log(`dropped (${r.state}): ${r.table} ${r.path}`);
    for (const r of next.added) console.log(`added: ${r.table} ${r.path}`);
    write(securityClaims, securityClaims.name, { rows: next.rows });
    console.log(`security-claims: ${next.rows.length} rows, ${next.added.length} added and ${next.dropped.length} dropped`);
    return 0;
  }
  if (!flags.has("--check")) {
    for (const claim of world.claims) {
      const groups = Map.groupBy(rows.filter((r) => r.claim === claim), (r) => r.table ?? "by hand");
      console.log(claim);
      for (const [name, of] of groups) console.log(`  ${name.padEnd(18)} ${of.filter((r) => r.state === "guarded").length} of ${of.length} guarded`);
    }
    return 0;
  }
  const problems = compare(rows, world, flags.has("--complete"));
  if (problems.length > 0) {
    console.error(problems.join("\n"));
    console.error(`\nsecurity-claims: ${problems.length} problem(s)`);
    return 1;
  }
  console.log(`security-claims: ${rows.length} rows current, ${rows.filter((r) => r.state === "unexamined").length} unexamined`);
  return 0;
}
