// Each fuzz target is a wrapper around its check in `crates/nvs-fuzz-checks`, which `cargo test` replays
// over `fuzz/seeds/<target>/`. So a target whose file runs a check of its own would be fuzzed and never
// replayed. A target in `BY_HAND` is the one exception: it is a differential that runs only under
// `bun nv fuzz <target>`, and the list says why.
//
// The workspace's one build turns on the sanitizer features of the runtime and the host. Without them a
// search still runs, and a use after free that AddressSanitizer cannot see passes as a clean one.

import { expect, test } from "bun:test";
import { existsSync, readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";
import { BY_HAND, RUNS_TASKS, allTargets } from "../cmd/fuzz.ts";
import { ROOT } from "../lib/paths.ts";

const DIR = join(ROOT, "fuzz/fuzz_targets");

test("every fuzz target but the hand-run ones calls its check in nvs_fuzz_checks and nothing else", () => {
  const files = readdirSync(DIR);
  const targets = allTargets(files);
  expect(targets.length).toBeGreaterThan(0);
  expect(Object.keys(BY_HAND).every((name) => files.includes(`${name}.rs`))).toBe(true);
  for (const target of targets) {
    const code = readFileSync(join(DIR, `${target}.rs`), "utf8")
      .split("\n")
      .filter((line) => !line.trimStart().startsWith("//") && line.trim() !== "")
      .join("\n");
    expect(code).toContain(`nvs_fuzz_checks::${target}(data)`);
    expect(code.split("\n").length).toBeLessThanOrEqual(4);
  }
});

test("the targets that run without fake stacks are the ones whose check runs tasks", () => {
  const checks = join(ROOT, "crates/nvs-fuzz-checks/src");
  const running = readdirSync(DIR)
    .map((name) => name.slice(0, -".rs".length))
    // A check is one file, or a folder with a `mod.rs`.
    .filter((name) =>
      [`${name}.rs`, `${name}/mod.rs`]
        .map((file) => join(checks, file))
        .some((file) => existsSync(file) && readFileSync(file, "utf8").includes("nvs_host::Scheduler")),
    );
  expect(running.sort()).toEqual(RUNS_TASKS);
});

test("the fuzz workspace builds the runtime and the host with their sanitizer features", () => {
  const manifest = Bun.TOML.parse(readFileSync(join(ROOT, "fuzz/Cargo.toml"), "utf8")) as {
    dependencies: Record<string, { features?: string[] }>;
  };
  expect(manifest.dependencies["nvs-runtime"]?.features).toContain("sanitizer");
  expect(manifest.dependencies["nvs-host"]?.features).toContain("asan");
});

test("each parser in the rule's table is in a file that exists and names a target that exists", () => {
  const rule = readFileSync(join(ROOT, "docs/rules/testing/a-fuzz-search-gates-nothing.md"), "utf8");
  const rows = [...rule.matchAll(/^\| (.+) \| `([^`]+)` \| (.+) \|\r?$/gm)];
  expect(rows.length).toBeGreaterThan(0);
  const targets = allTargets(readdirSync(DIR));
  const wrong = rows
    .filter(([, , file, target]) => {
      const named = /^`([a-z_]+)`$/.exec(target!)?.[1];
      return !existsSync(join(ROOT, file!)) || (target !== "none" && !targets.includes(named ?? ""));
    })
    .map(([row]) => row);
  expect(wrong).toEqual([]);
});
