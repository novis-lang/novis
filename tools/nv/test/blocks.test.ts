import { describe, expect, test } from "bun:test";
import { diffDumps, ownFrames, parseDump } from "../lib/blocks.ts";

describe("blocks", () => {
  test("a diff names each size's added and lost blocks, and the backtrace of each added one", () => {
    const before = parseDump("10 48 1\n20 544 2\n30 48 3\nmissed 0\n");
    const after = parseDump(
      "10 48 1\n40 544 2 #0\n50 544 2 #0\n30 48 4\nmissed 2\n#0\n   0: owner::make\n             at src/owner.rs:12\n",
    );
    expect(after.missed).toBe(2);
    const { sizes, traces } = diffDumps(before, after);
    // The 48-byte block moved from thread 3 to thread 4, which nets to nothing.
    expect(sizes).toEqual([{ size: 544, added: 2, gone: 1, net: 544 }]);
    expect(traces).toEqual([{ trace: "   0: owner::make\n             at src/owner.rs:12", count: 2, size: 544 }]);
  });

  test("a printed backtrace starts at the first frame past the allocator", () => {
    const trace = [
      "   0: std::backtrace::Backtrace::force_capture",
      "   1: nvs_runtime::blocks::allocated",
      "             at crates/nvs-runtime/src/blocks.rs:1",
      "   2: nvs_runtime::budget::impl$14::alloc",
      "   3: alloc::alloc::alloc",
      "   4: owner::make",
      "             at src/owner.rs:12",
    ].join("\n");
    expect(ownFrames(trace)).toEqual(["   4: owner::make"]);
  });
});
