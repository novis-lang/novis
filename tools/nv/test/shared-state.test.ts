import { describe, expect, test } from "bun:test";
import { blank, compare, fillers, onlyNumbers, shipped, sites, usersOf, type Row, type Site } from "../cmd/shared-state.ts";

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
    for (const type of ["Mutex<String>", "Mutex<Vec<u8>>", "OnceLock<PathBuf>", "Cell<&'static u8>", "Cell<*const u8>", "AtomicPtr<u8>", "Cell<Option<Step>>", "Cell<[u8; 32]>", "Chunk", "LazyLock<u8>", ""]) {
      expect([type, onlyNumbers(type)]).toEqual([type, false]);
    }
  });
});

describe("nv shared-state fillers", () => {
  const fills = (files: Record<string, string>) => {
    const sources = new Map(Object.entries(files));
    const { nobody, callers } = fillers(sites(sources).sites, shipped(sources));
    return { nobody: [...nobody], callers: Object.fromEntries(callers) };
  };
  const lock = "static KEPT: OnceLock<String> = OnceLock::new();\n";

  test("a set-once value made of nothing its function was given is filled by nobody", () => {
    for (const use of [
      "fn kept() -> &'static str { KEPT.get_or_init(|| read()) }",
      "fn kept() { let text = read(); KEPT.get_or_init(|| text); }",
      "fn kept(at: usize) { KEPT.get_or_init(|| { let text = read(); text.trim() }).get(at) }",
      "fn kept(at: usize) { KEPT.get_or_init(read) }",
    ]) {
      expect([use, fills({ "a.rs": lock + use })]).toEqual([use, { nobody: ["a.rs KEPT"], callers: {} }]);
    }
    expect(fills({ "a.rs": "static KEPT: LazyLock<String> = LazyLock::new(read);" }).nobody).toEqual(["a.rs KEPT"]);
  });

  test("a set-once value that takes something of its caller names each caller", () => {
    for (const use of [
      "pub fn put(text: String) { KEPT.set(text); }",
      "pub fn put(text: &str) { let own = text.to_owned(); KEPT.get_or_init(|| own); }",
      "pub fn put(text: &str) { KEPT.get_or_init(|| text.to_owned()); }",
    ]) {
      const files = { "x/a.rs": `${lock}${use}\nfn here() { put(one) }`, "x/b.rs": "fn boot() { a::put(two) }\n#[cfg(test)]\nmod tests { fn t() { a::put(three) } }" };
      expect([use, fills(files)]).toEqual([use, { nobody: [], callers: { "x/a.rs KEPT": ["x/a.rs::here", "x/b.rs::boot"] } }]);
    }
  });

  test("a value that can change, that another file can fill or whose use is not understood is neither", () => {
    const none = { nobody: [], callers: {} };
    expect(fills({ "a.rs": "static KEPT: OnceLock<Mutex<String>> = OnceLock::new();\nfn f() { KEPT.get_or_init(make) }" })).toEqual(none);
    expect(fills({ "a.rs": "static KEPT: OnceLock<Unheard> = OnceLock::new();\nfn f() { KEPT.get_or_init(make) }" })).toEqual(none);
    expect(fills({ "a.rs": `pub(crate) ${lock}fn f() { KEPT.get_or_init(make) }` })).toEqual(none);
    expect(fills({ "a.rs": `${lock}fn f() { fill(&KEPT) }` })).toEqual(none);
  });

  test("a struct of numbers in its own file is filled by nobody, also behind a lock, a list or a static reference", () => {
    const step = "struct Step {\n    #[expect(dead_code)]\n    pub(crate) at: Option<Instant>,\n    count: AtomicU64,\n}\n";
    const chain = "struct Chain {\n    steps: [Step; 4],\n    next: OnceLock<&'static Chain>,\n}\n";
    for (const type of ["Step", "RefCell<Vec<Step>>", "Mutex<Vec<Step>>", "Cell<Option<&'static Step>>", "RefCell<Option<Arc<Step>>>", "Chain", "RefCell<Option<Arc<AtomicBool>>>"]) {
      const site: Site = { file: "a.rs", name: "KEPT", line: 1, kind: "static", type };
      expect([type, [...fillers([site], shipped(new Map([["a.rs", step + chain]]))).nobody]]).toEqual([type, ["a.rs KEPT"]]);
    }
  });

  test("a struct with a text, one of another file, one with two definitions and a list of numbers are not", () => {
    const text = [
      "struct Named { count: u64, name: String }",
      "struct Keyed { by: HashMap<u8, u64> }",
      "struct Outer { count: u64, inner: Named }",
      "struct Loop { next: Option<Arc<Loop>>, name: Arc<str> }",
      "mod one { struct Twice { count: u64 } }",
      "mod two { struct Twice { name: String } }",
      "struct Any<T> { count: T }",
      "struct Bare(String);",
      "struct Count { count: u64 }",
    ].join("\n");
    const types = ["Named", "Keyed", "Outer", "Loop", "Twice", "Any<u8>", "Bare", "Elsewhere", "other::Count", "Vec<u8>", "Mutex<Vec<u32>>", "HashMap<Count, String>", "Vec<(Count, String)>", "&'static u8", "*const Count"];
    for (const type of types) {
      const site: Site = { file: "a.rs", name: "KEPT", line: 1, kind: "static", type };
      expect([type, [...fillers([site], shipped(new Map([["a.rs", text]]))).nobody]]).toEqual([type, []]);
    }
  });

  test("a bare function is filled by nobody, and a closure is not", () => {
    expect(fills({ "a.rs": "type Hook = fn(usize) -> u64;\nstatic HOOK: OnceLock<Hook> = OnceLock::new();" }).nobody).toEqual(["a.rs HOOK"]);
    expect(fills({ "a.rs": "static HOOK: Mutex<Option<Box<dyn Fn()>>> = Mutex::new(None);" }).nobody).toEqual([]);
  });
});

describe("nv shared-state usersOf", () => {
  const kept = "static KEPT: Mutex<String> = Mutex::new(String::new());\n";
  const users = (files: Record<string, string>) => {
    const sources = new Map(Object.entries(files));
    return usersOf(sites(sources).sites[0]!, shipped(sources));
  };

  test("each function that names a private value is a user, and two of one name are two", () => {
    const text = `${kept}fn put() { KEPT.lock(); KEPT.lock(); }\nimpl A { fn drop() { KEPT.lock() } }\nimpl B { fn drop() { KEPT.lock() } }\nfn other() { KEPT_TOO.lock() }\n#[cfg(test)]\nmod tests { fn t() { KEPT.lock() } }`;
    expect(users({ "x/a.rs": text })).toEqual(["x/a.rs::drop", "x/a.rs::drop", "x/a.rs::put"]);
  });

  test("a module below the file is read, and a file beside it is not", () => {
    const files = { "x/a.rs": kept, "x/a/b.rs": "fn low() { super::KEPT.lock() }", "x/a/c.rs": `${kept}fn own() { KEPT.lock() }`, "x/d.rs": "fn far() { KEPT.lock() }" };
    expect(users(files)).toEqual(["x/a/b.rs::low"]);
    expect(users({ "x/mod.rs": kept, "x/d.rs": "use super::KEPT;" })).toEqual(["x/d.rs::-"]);
  });

  test("a value another file can name has no list", () => {
    expect(users({ "a.rs": `pub(crate) ${kept}` })).toBeUndefined();
    expect(users({ "a.rs": `thread_local! {\n    pub(crate) ${kept}}` })).toBeUndefined();
    expect(users({ "a.rs": `mod inner {\n    pub(super) ${kept}}\nfn f() { inner::KEPT.lock() }` })).toEqual(["a.rs::f"]);
  });
});

describe("nv shared-state register", () => {
  const site = (name: string): Site => ({ file: "a.rs", name, line: 3, kind: "static", type: "AtomicU8" });
  const row = (name: string, more: Partial<Row> = {}): Row => ({ file: "a.rs", name, has: "a count", life: "process", ...more });

  test("one row for each site passes", () => {
    expect(compare([site("B"), site("A")], [row("A"), row("B", { life: "request", reset: "`Drop` of the guard" })])).toEqual([]);
  });

  test("a new caller of a set-once value's setter fails until its row names it", () => {
    const callers = new Map([["a.rs A", ["b.rs::boot", "b.rs::serve"]]]);
    expect(compare([site("A")], [row("A", { set_by: ["b.rs::boot", "b.rs::serve"] })], callers)).toEqual([]);
    expect(compare([site("A")], [row("A", { set_by: ["b.rs::boot"] })], callers)).toHaveLength(1);
    expect(compare([site("A")], [row("A", { set_by: ["b.rs::boot"] })])).toHaveLength(1);
  });

  test("a new user of a value fails until its row names it, and a value that is not private fails", () => {
    const users = () => ["a.rs::put", "a.rs::take"];
    const listed = row("A", { used_by: ["a.rs::put", "a.rs::take"] });
    expect(compare([site("A")], [listed], undefined, users)).toEqual([]);
    expect(compare([site("A")], [row("A")], undefined, users)).toEqual([]);
    const missing = compare([site("A")], [row("A", { used_by: ["a.rs::put"] })], undefined, users);
    expect(missing).toHaveLength(1);
    expect(missing[0]).toContain("is named by a.rs::put, a.rs::take");
    expect(compare([site("A")], [listed], undefined, () => undefined)[0]).toContain("the value is not private");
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
