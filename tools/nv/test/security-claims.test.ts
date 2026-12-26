import { describe, expect, test } from "bun:test";
import { ROOT } from "../lib/paths.ts";
import { claimsOf, compare, defaultsOf, guardProblem, importsOf, REGISTRY_TABLES, sharedPaths, unsafeFiles, updated, type Row, type World } from "../cmd/security-claims.ts";

describe("nv security-claims tables", () => {
  test("the claims are the bold titles of the one section's bullets", () => {
    const text = [
      "## Reporting", "- **Not a claim**", "", "## What counts as a vulnerability", "", "- **First claim** — a value", "  with **more** text", "- **Second claim** — another",
      "- no title", "", "## What does not count", "- **Neither is this**",
    ].join("\n");
    expect(claimsOf(text)).toEqual(["First claim", "Second claim"]);
    expect(claimsOf("## Reporting\n- **Not a claim**\n")).toEqual([]);
  });

  test("a default that bounds something is a limit, and every other one is a protocol default", () => {
    const text = [
      "pub const DEFAULTS: &[Builtin] = &[",
      '    row!("limits.memory", Value::Size(A)),',
      '    row!("limits.hard.memory", Value::InheritServing("limits.memory")),',
      '    row!("debug.remote.max_window", Scope::Written("debug.remote"), Value::Time(B)),',
      '    row!("http.headers.hsts", Value::Time(C)),',
      '    row!("server.static", Value::Startup {',
      "        production: &Value::Flag(D),",
      "    }),",
      "];",
      '    row!("after.the.table", Value::Size(E)),',
    ].join("\n");
    expect(defaultsOf(text)).toEqual({
      limits: ["limits.memory", "limits.hard.memory", "debug.remote.max_window"],
      defaults: ["http.headers.hsts", "server.static"],
    });
  });

  test("an import is a linked function under its interface or a listed WASI interface, and never one of a test", () => {
    const text = [
      'let mut types = linker.instance("a:b/types")?;',
      'types.resource("value", x)?;',
      "types.func_wrap(",
      '    "[method]value.size", y)?;',
      '// types.func_wrap("in-a-comment", y)?;',
      'pub const LINKED: &[&str] = &[\n    "wasi:io/poll",\n];',
      "#[cfg(test)]",
      'mod tests { fn f() { linker.func_new("in-a-test", z); } }',
    ].join("\n");
    expect(importsOf(new Map([["src/a.rs", text]]))).toEqual(["a:b/types value", "a:b/types [method]value.size", "wasi:io/poll"]);
  });

  test("a shared value is a path from the change on that lets it have more than a number", () => {
    const row = (name: string, life: "process" | "core" | "request") => ({ file: "a.rs", name, has: "x", life });
    const site = (name: string, type: string) => ({ file: "a.rs", name, line: 1, kind: "static" as const, type });
    const sources = new Map([["a.rs", ""]]);
    const rows = [row("COUNT", "process"), row("LIST", "core"), row("MINE", "request")];
    expect(sharedPaths(rows, [site("COUNT", "AtomicU64"), site("LIST", "Mutex<Vec<String>>"), site("MINE", "RefCell<String>")], sources)).toEqual(["a.rs LIST"]);
    expect(sharedPaths(rows, [site("COUNT", "Mutex<String>")], sources)).toEqual(["a.rs COUNT", "a.rs LIST"]);
  });

  test("a file is on the table of unsafe code for its shipped code alone", () => {
    const files = new Map([
      ["src/has.rs", "fn f() { unsafe { g() } }"],
      ["src/says.rs", '// unsafe\nfn f() { "unsafe" }\n#[allow(unsafe_code)] fn g() {}'],
      ["src/tests.rs", "fn f() {}\n#[cfg(test)]\nmod tests { fn t() { unsafe { g() } } }"],
    ]);
    expect(unsafeFiles(files)).toEqual(["src/has.rs"]);
  });
});

describe("nv security-claims register", () => {
  const registry = Object.keys(REGISTRY_TABLES).map((table): Row => ({ claim: REGISTRY_TABLES[table]!, table, path: "p", state: "unexamined" }));
  const world: World = {
    claims: ["Qualifier bypass", "Extension sandbox or capability escape", "Third"],
    tables: { limits: { claim: "Third", paths: ["a", "b"] } },
    exists: (path) => path === "src/here.rs",
    guard: (guard) => (guard === "fuzz:good" ? undefined : "names no fuzz target"),
  };
  const limit = (path: string, more: Partial<Row> = {}): Row => ({ claim: "Third", table: "limits", path, state: "unexamined", ...more });
  const rows = (...third: Row[]) => updated([...registry, ...third], { ...world, tables: {} }).rows;

  test("a row for each path passes, and --complete names each unexamined one", () => {
    const good = rows(limit("a", { state: "guarded", guards: ["fuzz:good"] }), limit("b"));
    expect(compare(good, world)).toEqual([]);
    const problems = compare(good, world, true);
    expect(problems).toHaveLength(registry.length + 1);
    expect(problems.at(-1)).toContain("`b` of the table `limits` is unexamined");
  });

  test("a path with no row, a row with no path, and a claim or a table with no row are each named", () => {
    const problems = compare(rows(limit("a"), limit("gone")), world);
    expect(problems).toHaveLength(2);
    expect(problems[0]).toContain("`gone` of the table `limits` is not in that table");
    expect(problems[1]).toContain("`b` of the table `limits` has no row");
    expect(compare(registry, { ...world, tables: {} }).join("\n")).toContain("the claim `Third` has no row");
    expect(compare([limit("a"), limit("b")], world).join("\n")).toContain("the table `parameters` has no row");
  });

  test("a table that gives no path and a policy with no claim are problems, not a pass", () => {
    expect(compare(rows({ claim: "Third", at: "src/here.rs", path: "x", state: "unexamined" }), { ...world, tables: { limits: { claim: "Third", paths: [] } } })).toEqual([
      "the table `limits` gave no path. Its source moved, so tools/nv/cmd/security-claims.ts reads nothing.",
    ]);
    expect(compare([], { ...world, claims: [], tables: {} })[0]).toContain("has no bullet");
  });

  test("a guard that does not exist, a guarded row with none, and a wrong place, claim, table or order are problems", () => {
    const first = (...third: Row[]) => compare([...registry, ...third], { ...world, tables: {} }).join("\n");
    const at = (more: Partial<Row>): Row => ({ claim: "Third", at: "src/here.rs", path: "x", state: "unexamined", ...more });
    expect(first(at({ guards: ["fuzz:bad"] }))).toContain("the guard `fuzz:bad` names no fuzz target");
    expect(first(at({ state: "guarded" }))).toContain("is guarded and names no guard");
    expect(first(at({ at: "src/gone.rs" }))).toContain("names no file or folder");
    expect(first({ claim: "Third", path: "x", state: "unexamined" })).toContain("needs `table` or `at`");
    expect(first(at({ claim: "Fourth" }))).toContain("names the claim `Fourth`");
    expect(first(limit("x", { table: "unheard" }))).toContain("in neither TABLES nor REGISTRY_TABLES");
    expect(first(at({}), at({}))).toContain("has two rows");
    expect(first(at({ path: "y" }), at({ path: "x" }))).toContain("is out of order");
    expect(compare(rows(limit("a", { claim: "Qualifier bypass" }), limit("b")), world).join("\n")).toContain("The table's claim is `Third`");
  });

  test("a write adds what the tables owe, drops what left them, and keeps every other row as it is", () => {
    const kept = limit("b", { state: "guarded", guards: ["fuzz:good"] });
    const next = updated([limit("gone"), kept, ...registry], world);
    expect(next.added.map((r) => r.path)).toEqual(["a"]);
    expect(next.dropped.map((r) => r.path)).toEqual(["gone"]);
    expect(next.rows).toContain(kept);
    expect(compare(next.rows, world)).toEqual([]);
  });

  test("each form of guard is looked up in the tree", () => {
    const good = [
      "test:tools/nv/test/security-claims.test.ts::each form of guard is looked up in the tree",
      "test:crates/nvs-stdlib/tests/security_claims.rs::every_path_of_the_registry_has_a_row_in_the_register_of_security_claims",
      "case:tests/conformance/reject/eval-is-refused.nvst",
      "fuzz:jwt",
      "check:lints --check",
    ];
    for (const guard of good) expect([guard, guardProblem(guard, ROOT)]).toEqual([guard, undefined]);
    const bad = ["jwt", "fuzz:unheard", "check:unheard", "case:tests/conformance", "test:crates/nvs-stdlib/tests/security_claims.rs", "test:crates/nvs-stdlib/tests/security_claims.rs::unheard"];
    for (const guard of bad) expect(guardProblem(guard, ROOT)).toBeString();
  });
});
