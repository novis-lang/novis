import { describe, expect, test } from "bun:test";
import { CLEAN_LINE } from "../cmd/rules.ts";
import { nextTimes, stepNames, summaries, testLimitMs } from "../cmd/verify.ts";
import { targetFilters } from "../keys/graph.ts";
import { escapes, wayOut, wideWhy } from "../keys/escape.ts";

describe("wayOut", () => {
  test("a source that opens nothing outside its package has no way out", () => {
    expect(wayOut('fn t() { let s = std::fs::read_to_string("fixtures/a.txt"); }')).toBe("");
  });

  test("a scratch directory from `nvs_repo` is not a way out", () => {
    expect(wayOut('#[test]\nfn t() { let dir = nvs_repo::scratch("swap"); std::fs::write(dir.join("a.txt"), ""); }')).toBe("");
  });

  test("starting another program is a way out, and the package's own binary is not", () => {
    expect(wayOut('fn t() { Command::new("git"); }')).toBe("starts a process with `Command::new`");
    expect(wayOut('fn t() { Command::new(env!("CARGO_BIN_EXE_nvs")); }')).toBe("");
  });

  test("a literal that climbs out of its directory is a way out, and one rustc opens is not", () => {
    expect(wayOut('fn t() { read("../../docs/x.md"); }')).toContain("climbs out of its directory");
    expect(wayOut('const X: &str = include_str!("../../docs/x.md");')).toBe("");
  });

  test("a comment is never matched", () => {
    expect(wayOut('// Command::new("git") and "../../x"\nfn t() {}')).toBe("");
  });

  test("an escape sequence in a literal is not a path separator, and a raw literal's backslash is", () => {
    expect(wayOut('fn t() { let s = "..\\u{1f1e6}\\u{1f1f9}"; }')).toBe("");
    expect(wayOut('fn t() { read(r"..\\x.txt"); }')).toContain("climbs out of its directory");
  });

  test("a climbing literal listed as data is not a way out, and nothing else can be listed", () => {
    const data = new Set(['"../escape"']);
    expect(wayOut('fn t() { refuse("../escape"); }', data)).toBe("");
    expect(wayOut('fn t() { refuse("../escape"); read("../other"); }', data)).toContain('"../other"');
    expect(wayOut('fn t() { Path::new(env!("CARGO_MANIFEST_DIR")).join("../escape"); }', data)).toContain("CARGO_MANIFEST_DIR");
  });

  test("the manifest directory beside a climb is a way out", () => {
    expect(wayOut('fn t() { Path::new(env!("CARGO_MANIFEST_DIR")).parent(); }')).toContain("CARGO_MANIFEST_DIR");
  });

  test("a function whose name ends in `current_dir` is not a read of the working directory", () => {
    expect(wayOut("#[test]\nfn drops_a_current_dir() { normalize(); }")).toBe("");
    expect(wayOut("fn t() { std::env::current_dir(); }")).toBe("reads the working directory");
  });

  test("product code may start a process, and test code in the same file may not", () => {
    const product = 'pub fn exec(p: &Path) { Command::new(p).spawn(); }\n';
    expect(wayOut(product, new Set(), "items")).toBe("");
    expect(wayOut(product, new Set(), "whole")).toBe("starts a process with `Command::new`");
    const tests = '#[cfg(test)]\nmod tests {\n  #[test]\n  fn t() { Command::new("git"); }\n}\n';
    expect(wayOut(product + tests, new Set(), "items")).toBe("starts a process with `Command::new`");
    expect(wayOut('#[cfg(all(test, unix))]\nfn helper() { Command::new("git"); }\n', new Set(), "items")).toBe("starts a process with `Command::new`");
    expect(wayOut('#![cfg(test)]\nfn helper() { Command::new("git"); }\n', new Set(), "items")).toBe("starts a process with `Command::new`");
  });

  test("product code may read the working directory, unless the same function climbs a path", () => {
    expect(wayOut("pub fn root() -> PathBuf { std::env::current_dir().unwrap() }", new Set(), "items")).toBe("");
    expect(wayOut("pub fn up() -> PathBuf { let d = std::env::current_dir().unwrap(); d.parent().unwrap().into() }", new Set(), "items")).toContain("climbs a path");
  });

  test("product code may set the working directory, unless the same function climbs a path", () => {
    expect(wayOut("pub fn enter(dir: &Path) { std::env::set_current_dir(dir); }", new Set(), "items")).toBe("");
    expect(wayOut("pub fn up(dir: &Path) { std::env::set_current_dir(dir.parent().unwrap()); }", new Set(), "items")).toContain("climbs a path");
    expect(wayOut("#[test]\nfn t() { std::env::set_current_dir(\"x\"); }", new Set(), "items")).toBe("sets the working directory");
  });

  test("product code that climbs out of its directory is still a way out", () => {
    expect(wayOut('pub fn t() { read("../../docs/x.md"); }', new Set(), "items")).toContain("climbs out of its directory");
  });
});

describe("escapes", () => {
  test("a test-only module's `#[path]` names its file, in another package too", () => {
    const lib = "crates/nvs-types/src/lib.rs";
    expect(escapes([lib, "crates/nvs-hir/src/read_guard.rs"])).toBe("");
    expect(escapes([lib])).toContain("the test-only module `read_guard` has no file");
  });
});

describe("summaries", () => {
  test("test sums every suite and counts the binaries not re-run", () => {
    const out = "     Unchanged a lib a\ntest result: ok. 3 passed; 0 failed\n     Running b\ntest result: ok. 2 passed; 1 failed";
    expect(summaries.test!(out)).toBe("5 passed, 1 failed  (2 suites, 1 binaries not re-run)");
  });

  test("the rules steps read the line a clean `nv rules` run prints", () => {
    expect(summaries.rules!(`$ bun tools/nv/main.ts rules --check\n${CLEAN_LINE}\n`)).toBe("every rule loads and every `rule:` citation resolves");
    expect(summaries["rules-render"]!(`${CLEAN_LINE}\n`)).toBe("the rulebook pages match their fragments");
  });

  test("fmt names the files it rewrote", () => {
    expect(summaries.fmt!("")).toBe("clean");
    expect(summaries.fmt!("D:\\mwl\\crates\\a\\src\\lib.rs\n")).toBe("formatted 1 file(s): lib.rs");
  });

  test("the case trees print their counts, and skipped only when there are some", () => {
    expect(summaries.cases!("10 passed, 0 failed, 0 skipped")).toBe("10 passed, 0 failed");
    expect(summaries.cases!("10 passed, 1 failed, 2 skipped")).toBe("10 passed, 1 failed, 2 skipped");
  });

  test("a case tree run over batches is summed by its last line, and says how many of the tree were selected", () => {
    const out = "12 of 400 case(s) of tests/conformance selected\n8 passed, 0 failed, 0 skipped\n4 passed, 0 failed, 0 skipped\n\n12 passed, 0 failed, 0 skipped\n";
    expect(summaries.cases!(out)).toBe("12 passed, 0 failed  (12 of 400 selected)");
  });

  test("passed cases that left no recording are counted and the first two named, since they are red with nothing failed", () => {
    const out = "12 of 400 case(s) of tests/conformance selected\ncoverage lost: batch 1/1 of tests/conformance (12 cases): 3 passed case(s) left no recording\n\n3 passed case(s) left no recording: tests/conformance/a.nvst, tests/conformance/b.nvst, tests/conformance/c.nvst\n12 passed, 0 failed, 0 skipped\n";
    expect(summaries.cases!(out)).toBe(
      "12 passed, 0 failed  (12 of 400 selected) -- 3 passed case(s) left no recording and are red: tests/conformance/a.nvst, tests/conformance/b.nvst, ... (`coverage lost:` in the log)",
    );
  });
});

describe("the test build", () => {
  test("the chosen binaries become target filters, one `--lib` for every library and never a `-p`", () => {
    const names = ["nvs-ir lib nvs_ir", "nvs-cli bin nvs", "nvs-cli test agent", "nvs-lsp lib nvs_lsp", "nvs-fmt test agent"];
    expect(targetFilters(names)).toEqual(["--bin", "nvs", "--lib", "--test", "agent"]);
    expect(targetFilters([])).toEqual([]);
  });

  test("a binary the run did not build is not judged", () => {
    expect(wideWhy({ name: "nvs-ir test refusals", owner: "nvs-ir", exe: "", reads: undefined, known: true })).toBeNull();
  });

  test("a binary's time limit is ten times its last run, between five minutes and the step's hour", () => {
    expect(testLimitMs(1.3)).toBe(5 * 60 * 1000);
    expect(testLimitMs(120)).toBe(20 * 60 * 1000);
    expect(testLimitMs(900)).toBe(60 * 60 * 1000);
    expect(testLimitMs(Infinity)).toBe(20 * 60 * 1000);
  });

  test("a binary killed for its time runs next under the unknown limit, and a finished one records its time", () => {
    const last = { slow: 19.33, quick: 2, other: 5 };
    const next = nextTimes(last, new Map([["slow", 300], ["quick", 2.346]]), new Set(["slow"]));
    expect(next).toEqual({ quick: 2.35, other: 5 });
    expect(testLimitMs(next.slow ?? Infinity)).toBe(20 * 60 * 1000);
  });
});

describe("the steps", () => {
  const DOCS = ["records", "render", "rules", "rules-render", "links", "layout", "release"];

  test("an unnarrowed run walks every step in its order, and each is still one atom", () => {
    expect(stepNames()).toEqual(["fmt", "lints", "shared-state", "security-claims", "directives", "template", "owners", ...DOCS, "nv", "viewer", "fuzz-lock", "build", "nvs-fmt", "test", "conformance", "reference", "soundness", "clippy", "extension"]);
  });

  test("in a tree with no `nvs` built yet, the bun tests wait for the build", () => {
    expect(stepNames(false)).toEqual(["fmt", "lints", "shared-state", "security-claims", "directives", "template", "owners", ...DOCS, "viewer", "fuzz-lock", "build", "nv", "nvs-fmt", "test", "conformance", "reference", "soundness", "clippy", "extension"]);
  });
});
