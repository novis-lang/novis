// `bun nv copies`: which argument lists it takes, the cargo command it builds with, and what it reads
// from cargo's messages and libtest's output.

import { describe, expect, test } from "bun:test";
import { buildCommand, failedTests, parseArgs, testExecutable } from "../cmd/copies.ts";

describe("bun nv copies", () => {
  test("--test alone takes 8 copies, 8 rounds, 300 seconds and the coverage build", () => {
    expect(parseArgs(["--test", "lsp_zero_growth"])).toEqual({ test: "lsp_zero_growth", copies: 8, rounds: 8, timeoutS: 300, debug: false, binArgs: [] });
  });

  test("each flag sets its option, in either form, and everything after -- goes to the binary", () => {
    expect(parseArgs(["--test=env_context", "-n", "16", "--rounds=4", "--timeout", "60", "--debug", "--", "a_disk_change", "--exact"])).toEqual({
      test: "env_context",
      copies: 16,
      rounds: 4,
      timeoutS: 60,
      debug: true,
      binArgs: ["a_disk_change", "--exact"],
    });
    expect(parseArgs(["--copies", "2", "-r", "3", "--test", "x"])).toMatchObject({ copies: 2, rounds: 3 });
  });

  test("a missing --test, a count that is not a whole number above 0 and an unknown flag are usage errors", () => {
    expect(parseArgs([])).toContain("--test");
    expect(parseArgs(["--test"])).toContain("--test needs");
    expect(parseArgs(["--test", "x", "-n", "0"])).toContain("whole number");
    expect(parseArgs(["--test", "x", "-r", "two"])).toContain("whole number");
    expect(parseArgs(["--test", "x", "-n"])).toContain("needs a value");
    expect(parseArgs(["--test", "x", "a_filter"])).toContain("unknown argument a_filter");
  });

  test("the coverage build adds covws's environment and target, and --debug adds neither", () => {
    const covws = () => ({ env: { CARGO_TARGET_DIR: "T" }, args: ["--target", "triple"] });
    expect(buildCommand({ test: "x", debug: false }, covws)).toEqual({
      argv: ["cargo", "test", "--test", "x", "--no-run", "--message-format=json-render-diagnostics", "--target", "triple"],
      env: { CARGO_TARGET_DIR: "T" },
    });
    expect(buildCommand({ test: "x", debug: true }, covws).env).toEqual({});
  });

  test("the executable is the test artifact named by --test, with its package's directory", () => {
    const lines = [
      "not json",
      JSON.stringify({ reason: "compiler-artifact", executable: "/b/other.exe", profile: { test: true }, target: { name: "other" }, manifest_path: "/c/a/Cargo.toml" }),
      JSON.stringify({ reason: "compiler-artifact", executable: "/b/x.exe", profile: { test: true }, target: { name: "x" }, manifest_path: "/c/p/Cargo.toml" }),
    ].join("\n");
    expect(testExecutable(lines, "x")).toEqual({ exe: "/b/x.exe", dir: "/c/p" });
    expect(testExecutable(lines, "y")).toBeNull();
  });

  test("the failed tests are the ones libtest reports FAILED", () => {
    expect(failedTests("test a ... ok\ntest m::b ... FAILED\r\ntest c ... FAILED\n\nfailures:\n    m::b\n")).toEqual(["m::b", "c"]);
  });
});
