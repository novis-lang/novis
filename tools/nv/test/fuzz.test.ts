// `bun nv fuzz`: which argument lists it takes, and the `bash` line it runs in the WSL copy.

import { describe, expect, test } from "bun:test";
import { ALL_SECONDS, allTargets, DRAWS, fuzzLine, parsed, partOf, savedLine } from "../cmd/fuzz.ts";
import { bash } from "./bash.ts";

describe("bun nv fuzz", () => {
  test("a target and a number of runs or seconds is taken", () => {
    expect(parsed(["markdown", "--runs", "1000000"])).toEqual({ target: "markdown", limit: "-runs=1000000", keepGoing: false });
    expect(parsed(["xml", "--seconds", "300"])).toEqual({ target: "xml", limit: "-max_total_time=300", keepGoing: false });
    expect(parsed(["programs", "--runs", "5", "--keep-going"])).toEqual({ target: "programs", limit: "-runs=5", keepGoing: true });
  });

  test("several targets take one limit, and none is named twice", () => {
    const both = { targets: ["csv", "texts"], limit: "-max_total_time=60" };
    expect(parsed(["csv", "texts", "--seconds", "60"])).toEqual(both);
    expect(parsed(["csv", "texts", "--seconds", "60", "--keep-going"])).toEqual(both);
    for (const args of [["csv", "texts"], ["csv", "csv", "--runs", "5"], ["csv", "../x", "--runs", "5"], ["csv", "--runs", "5", "texts"]]) {
      expect(typeof parsed(args)).toBe("string");
    }
  });

  test("a run with no limit, a bad number or a stray word is refused", () => {
    for (const args of [["markdown"], ["markdown", "--runs"], ["markdown", "--runs", "0"], ["markdown", "--runs", "x"],
      ["markdown", "--runs", "5", "more"], ["markdown", "--for", "5"], ["markdown", "--keep-going"], ["markdown", "--keep-going", "--runs", "5"],
      ["../x", "--runs", "5"]]) {
      expect(typeof parsed(args)).toBe("string");
    }
  });

  test("the corpus, the seeds, the artifacts and the dictionary are passed to the run", () => {
    const line = fuzzLine("/var/tmp/copy", "request_head", "-runs=9", "", "fuzz/dicts/request_head.dict");
    expect(line).toContain("cd /var/tmp/copy && cargo +nightly fuzz run --target-dir /var/tmp/nvs-target-wsl-fuzz request_head");
    expect(line).toContain('request_head /var/tmp/nvs-fuzz-corpus/request_head -- -fork="$j" -runs=9');
    expect(line).toContain("-artifact_prefix=/var/tmp/nvs-fuzz-artifacts/request_head/ -dict=fuzz/dicts/request_head.dict");
    const seeded = fuzzLine("/c", "ast", "-runs=1", "fuzz/seeds/parse", "");
    expect(seeded).toContain('ast /var/tmp/nvs-fuzz-corpus/ast fuzz/seeds/parse -- -fork="$j" -runs=1 ');
    expect(seeded).toContain("mkdir -p /var/tmp/nvs-fuzz-corpus/ast /var/tmp/nvs-fuzz-artifacts/ast/ && ");
  });

  test("the run forks jobs and still stops on a timeout or an out-of-memory input", () => {
    const line = fuzzLine("/c", "markdown", "-runs=1", "", "");
    expect(line.startsWith("j=$(( $(nproc) / 2 )); ")).toBe(true);
    expect(line).toContain("-ignore_timeouts=0 -ignore_ooms=0");
  });

  test("a target that runs tasks runs without fake stacks, and no other target does", () => {
    const off = "ASAN_OPTIONS=detect_stack_use_after_return=0 cargo +nightly fuzz run";
    expect(fuzzLine("/c", "hyper_head", "-runs=1", "", "")).toContain(off);
    expect(fuzzLine("/c", "markdown", "-runs=1", "", "")).not.toContain("ASAN_OPTIONS");
  });

  test("a target that draws a program starts from random inputs of a whole program's length", () => {
    expect(Object.keys(DRAWS)).toEqual(["in_place", "programs"]);
    const line = fuzzLine("/c", "programs", "-runs=1", "", "");
    expect(line).toContain('head -c 1024 /dev/urandom > "$s/$i"');
    expect(line).toContain('programs /var/tmp/nvs-fuzz-corpus/programs "$s" -- -fork="$j" -runs=1');
    expect(line).toContain("-len_control=0 -max_len=1024");
    expect(fuzzLine("/c", "markdown", "-runs=1", "", "")).not.toMatch(/len_control|urandom/);
  });

  test("--all takes a time per target and a part of the targets, and nothing else", () => {
    expect(parsed(["--all"])).toEqual({ all: true, seconds: ALL_SECONDS, part: 1, parts: 1 });
    expect(parsed(["--all", "--seconds", "600"])).toEqual({ all: true, seconds: 600, part: 1, parts: 1 });
    expect(parsed(["--all", "--part", "2/3", "--seconds", "5"])).toEqual({ all: true, seconds: 5, part: 2, parts: 3 });
    for (const args of [["markdown", "--all"], ["--all", "markdown"], ["--all", "--runs", "5"], ["--all", "--seconds"],
      ["--all", "--seconds", "0"], ["--all", "--seconds", "5", "--seconds", "6"], ["--all", "--part", "3"],
      ["--all", "--part", "0/3"], ["--all", "--part", "4/3"]]) {
      expect(typeof parsed(args)).toBe("string");
    }
  });

  test("the parts of --all cover every target once", () => {
    const targets = ["a", "b", "c", "d", "e"];
    expect(partOf(targets, 1, 1)).toEqual(targets);
    expect([1, 2, 3].map((part) => partOf(targets, part, 3))).toEqual([["a", "d"], ["b", "e"], ["c"]]);
    expect(partOf(targets, 6, 6)).toEqual([]);
  });

  test("--all keeps going after a crash, a timeout or an out-of-memory input", () => {
    const line = fuzzLine("/c", "json", "-max_total_time=120", "", "", true);
    expect(line).toContain("-max_total_time=120 -ignore_crashes=1 -ignore_timeouts=1 -ignore_ooms=1 -artifact_prefix=");
    expect(line).not.toContain("-ignore_ooms=0");
  });

  test("--all fuzzes every target file, sorted, but the hand-run ones, for 120 seconds unless told", () => {
    expect(allTargets(["xml.rs", "ast.rs", "markdown_comrak.rs", "README.md", "json.rs"])).toEqual(["ast", "json", "xml"]);
    expect(allTargets([])).toEqual([]);
    expect(ALL_SECONDS).toBe(120);
  });

  test("the saved inputs are listed with their base64", () => {
    const line = savedLine();
    expect(line).toContain("find /var/tmp/nvs-fuzz-artifacts -type f -newer /var/tmp/nvs-fuzz-all.stamp");
    expect(line).toContain('echo "saved: $f"; base64 -w0 "$f"');
  });

  test("the job count is half the cores, capped by the free GiB, and at least one", () => {
    const jobs = (cores: number, freeKib: number): string => {
      const shell = fuzzLine("/c", "x", "-runs=1", "", "").split("mkdir -p")[0]!
        .replace("$(nproc)", String(cores)).replace(/\$\(awk [^)]*\)/, String(freeKib));
      const out = Bun.spawnSync([bash(), "-c", shell]);
      return out.stdout.toString().trim();
    };
    expect(jobs(16, 64 * 1048576)).toBe("fuzz: 8 job(s)");
    expect(jobs(16, 3 * 1048576 + 5)).toBe("fuzz: 3 job(s)");
    expect(jobs(1, 64 * 1048576)).toBe("fuzz: 1 job(s)");
    expect(jobs(16, 1000)).toBe("fuzz: 1 job(s)");
  });
});
