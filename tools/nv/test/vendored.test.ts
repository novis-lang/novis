import { describe, expect, test } from "bun:test";
import { compare, digest, patchedFiles, untar, versionOf, type Crate } from "../cmd/vendored.ts";

const files = (of: Record<string, string>) => new Map(Object.entries(of).map(([path, text]) => [path, new Uint8Array(Buffer.from(text))] as const));

/** One tar entry: a header with a name, a size and a type, then the text in whole blocks. */
function entry(name: string, text: string, type = "0"): Buffer {
  const header = Buffer.alloc(512);
  header.write(name, 0);
  header.write(text.length.toString(8).padStart(11, "0"), 124);
  header.write(type, 156);
  const body = Buffer.alloc(Math.ceil(text.length / 512) * 512);
  body.write(text);
  return Buffer.concat([header, body]);
}

describe("nv vendored", () => {
  const release = files({ "src/lib.rs": "a\nb\n", "src/old.rs": "old\n", "tests/t.rs": "t\n" });
  const ours = files({ "src/lib.rs": "a\nb\n", "src/old.rs": "patched\n", "src/new.rs": "new\n" });
  const row: Crate = { name: "demo", version: "1.0.0", release: "", patched: patchedFiles(ours, release) };

  test("a changed and an added file are the patch, and an omitted one is not", () => {
    expect(row.patched.map((p) => p.path)).toEqual(["src/new.rs", "src/old.rs"]);
    expect(compare(row, ours, release)).toEqual([]);
  });

  test("a file that differs from the release and is not recorded is a problem", () => {
    expect(compare(row, new Map([...ours, ...files({ "src/lib.rs": "a\nevil\n" })]), release)).toEqual([
      "vendor/demo/src/lib.rs differs from the release, and data/vendored.json does not name it.",
    ]);
    expect(compare(row, new Map([...ours, ...files({ "build.rs": "evil\n" })]), release)).toEqual([
      "vendor/demo/build.rs is not in the release, and data/vendored.json does not name it.",
    ]);
  });

  test("a recorded patch that changed or went away is a problem", () => {
    expect(compare(row, new Map([...ours, ...files({ "src/old.rs": "patched twice\n" })]), release)).toEqual(["vendor/demo/src/old.rs is not the recorded patch any more."]);
    expect(compare(row, new Map([...ours, ...files({ "src/old.rs": "old\n" })]), release)).toEqual(["vendor/demo/src/old.rs is recorded as patched, and it is the release's."]);
    expect(compare(row, new Map([...ours].filter(([p]) => p !== "src/new.rs")), release)).toEqual(["vendor/demo/src/new.rs is recorded as patched, and it is not there."]);
  });

  test("the line ends of a checkout change no digest", () => {
    expect(digest(Buffer.from("a\r\nb\r\n"))).toBe(digest(Buffer.from("a\nb\n")));
    expect(digest(Buffer.from("a\nc\n"))).not.toBe(digest(Buffer.from("a\nb\n")));
  });

  test("an archive gives its regular files without the top folder", () => {
    const tar = Buffer.concat([entry("demo-1.0.0/src", "", "5"), entry("demo-1.0.0/src/lib.rs", "x".repeat(600)), entry("demo-1.0.0/a", "b"), Buffer.alloc(1024)]);
    const got = untar(tar);
    expect([...got.keys()]).toEqual(["src/lib.rs", "a"]);
    expect(Buffer.from(got.get("src/lib.rs")!).toString()).toBe("x".repeat(600));
    expect(Buffer.from(got.get("a")!).toString()).toBe("b");
  });

  test("the version is the package's and not a dependency's", () => {
    expect(versionOf('[package]\nname = "demo"\nversion = "1.2.3"\n\n[dependencies.x]\nversion = "9"\n')).toBe("1.2.3");
  });
});
