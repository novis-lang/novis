import { describe, expect, test } from "bun:test";
import { blank, compare, onlyNumbers, sites, type Row, type Site } from "../cmd/shared-state.ts";

const scan = (files: Record<string, string>) => sites(new Map(Object.entries(files)), new Set(["Wrapped"]), new Set(["Plain"]));
const names = (files: Record<string, string>) => scan(files).sites.map((s) => `${s.file}:${s.line} ${s.name}`);

describe("nv shared-state sites", () => {
  test("every value of a thread_local! is a site, and a static is one when its type can change", () => {
    const text = [
      "thread_local! {",
      "    /// A counter.",
      "    static CALLS: Cell<u64> = const { Cell::new(0) };",
      "    pub(crate) static OTHER: Plain = const { Plain };",
      "}",
      "static NEXT: std::sync::atomic::AtomicU64 = AtomicU64::new(1);",
      "pub static TABLE: LazyLock<Mutex<Vec<u8>>> = LazyLock::new(Default::default);",
      "static PAIR: [(Mutex<()>, Condvar); 2] = [const { (Mutex::new(()), Condvar::new()) }; 2];",
      "static KEPT: Wrapped = Wrapped::new();",
      "static mut RAW: u8 = 0;",
      "static FIXED: &[Plain] = &[];",
      "static TEXT: &'static str = \"\";",
      "static BYTES: [u8; LEN] = [0; LEN];",
    ].join("\n");
    const { sites: found, problems } = scan({ "a.rs": text });
    expect(found.map((s) => `${s.line} ${s.kind} ${s.name}`)).toEqual([
      "3 thread_local CALLS",
      "4 thread_local OTHER",
      "6 static NEXT",
      "7 static TABLE",
      "8 static PAIR",
      "9 static KEPT",
      "10 static RAW",
    ]);
    expect(problems).toEqual([]);
  });

  test("a static whose type no list names is a problem, not a pass", () => {
    const { sites: found, problems } = scan({ "a.rs": "static POOL: crate::pool::Unheard = Unheard::new();\n" });
    expect(found).toEqual([]);
    expect(problems).toHaveLength(1);
    expect(problems[0]).toStartWith("a.rs:1: `static POOL` has the type `Unheard`");
  });

  test("a comment, a literal and a 'static lifetime are no site", () => {
    const text = [
      "// static A: Cell<u8> = x;",
      "/* outer /* static B: Cell<u8> = x; */ static C: Cell<u8> = x; */",
      'const S: &str = "static D: Cell<u8> = \\" x;";',
      'const R: &str = r#"static E: Cell<u8> = " x;"#;',
      "const Q: char = '\"';",
      "fn f<'a>(x: &'static Cell<u8>, y: &'a str) {}",
      "static REAL: Cell<u8> = Cell::new(0);",
    ].join("\n");
    expect(names({ "a.rs": text })).toEqual(["a.rs:7 REAL"]);
    expect(blank(text)).toHaveLength(text.length);
  });

  test("what only a test build has owes no row, and what another build may have does", () => {
    const files = {
      "s/lib.rs": [
        "#[cfg(test)]",
        "#[allow(dead_code)]",
        "mod tests {",
        "    static IN_TESTS: AtomicU8 = AtomicU8::new(0);",
        "    mod vectors;",
        "}",
        "#[cfg(test)]",
        "mod fixtures;",
        "#[cfg(test)]",
        '#[path = "elsewhere/odd.rs"]',
        "mod named;",
        "#[cfg(test)]",
        "thread_local! {",
        "    static SEEN: Cell<u8> = const { Cell::new(0) };",
        "}",
        '#[cfg(any(test, feature = "counts"))]',
        "static COUNTED: AtomicU8 = AtomicU8::new(0);",
        "#[cfg(not(test))]",
        "static SHIPPED: AtomicU8 = AtomicU8::new(0);",
        "mod kept;",
      ].join("\n"),
      "s/tests/vectors.rs": "static A: AtomicU8 = AtomicU8::new(0);",
      "s/fixtures.rs": "static B: AtomicU8 = AtomicU8::new(0);",
      "s/fixtures/deep.rs": "static C: AtomicU8 = AtomicU8::new(0);",
      "s/elsewhere/odd.rs": "static D: AtomicU8 = AtomicU8::new(0);",
      "s/whole.rs": "#![cfg(test)]\nstatic E: AtomicU8 = AtomicU8::new(0);",
      "s/kept.rs": "static F: AtomicU8 = AtomicU8::new(0);",
    };
    expect(names(files)).toEqual(["s/lib.rs:17 COUNTED", "s/lib.rs:19 SHIPPED", "s/kept.rs:1 F"]);
  });

  test("two sites of one name are told apart by the function or the module that has them", () => {
    const text = [
      "fn one() { static NEXT: AtomicU8 = AtomicU8::new(0); }",
      "fn two() { static NEXT: AtomicU8 = AtomicU8::new(0); }",
      "mod inner { static NEXT: AtomicU8 = AtomicU8::new(0); }",
      "fn three() { static ALONE: AtomicU8 = AtomicU8::new(0); }",
    ].join("\n");
    expect(names({ "a.rs": text })).toEqual(["a.rs:1 one::NEXT", "a.rs:2 two::NEXT", "a.rs:3 inner::NEXT", "a.rs:4 ALONE"]);
  });
});

describe("nv shared-state onlyNumbers", () => {
  test("a number, a flag and an empty lock are numbers alone", () => {
    for (const type of ["AtomicU64", "std::sync::Once", "std::cell::Cell<u64>", "(Mutex<()>, Condvar)", "Cell<[i64; COUNT]>", "OnceLock<bool>", "Mutex<(u64, usize)>"]) {
      expect([type, onlyNumbers(type)]).toEqual([type, true]);
    }
  });

  test("a type that can have a text, a list, a pointer or an unknown value is not", () => {
    for (const type of ["Mutex<String>", "Mutex<Vec<u8>>", "OnceLock<PathBuf>", "Cell<&'static u8>", "Cell<*const u8>", "AtomicPtr<u8>", "Cell<Option<Step>>", "Chunk", "LazyLock<u8>", ""]) {
      expect([type, onlyNumbers(type)]).toEqual([type, false]);
    }
  });
});

describe("nv shared-state register", () => {
  const site = (name: string): Site => ({ file: "a.rs", name, line: 3, kind: "static", type: "AtomicU8" });
  const row = (name: string, more: Partial<Row> = {}): Row => ({ file: "a.rs", name, has: "a count", life: "process", ...more });

  test("one row for each site passes", () => {
    expect(compare([site("B"), site("A")], [row("A"), row("B", { life: "request", reset: "`Drop` of the guard" })])).toEqual([]);
  });

  test("a site with no row and a row with no site are each named", () => {
    const problems = compare([site("NEW")], [row("GONE")]);
    expect(problems).toHaveLength(2);
    expect(problems[0]).toContain("`GONE` of a.rs names no site");
    expect(problems[1]).toStartWith("a.rs:3: `NEW` can outlive a request and has no row");
  });

  test("a request row with no reset, an unknown life, an empty text, a double and a wrong order are problems", () => {
    const all = ["A", "B", "C"].map(site);
    expect(compare(all, [row("A", { life: "request", reset: " " }), row("B"), row("C")])[0]).toContain("names no reset");
    expect(compare(all, [row("A", { life: "thread" as Row["life"] }), row("B"), row("C")])[0]).toContain("has the life `thread`");
    expect(compare(all, [row("A", { has: "" }), row("B"), row("C")])[0]).toContain("does not say what the value has");
    expect(compare(all, [row("A"), row("A"), row("B"), row("C")])[0]).toContain("has two rows");
    expect(compare(all, [row("B"), row("A"), row("C")])[0]).toContain("is out of order");
  });

  test("two sites one name cannot tell apart are a problem", () => {
    expect(compare([site("A"), site("A")], [row("A")])[0]).toContain("a second `A`");
  });
});
