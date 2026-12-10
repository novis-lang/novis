import { afterEach, describe, expect, test } from "bun:test";
import { utimesSync } from "node:fs";
import { join } from "node:path";
import { localPackages, retiredCovwsProof, staleCargo, staleExtensions, staleScratch, staleTargets, strayProfiles } from "../cmd/disk.ts";
import { scratch, type Scratch } from "./scratch.ts";

let tmp: Scratch;
afterEach(() => tmp?.cleanup());

describe("leftovers", () => {
  test("a default profile at the root or in a package directory is a stray, and a named one is not", () => {
    tmp = scratch();
    tmp.put("default_123_0_456.profraw", "x");
    tmp.put("crates/nvs-cli/default_9_0_1.profraw", "x");
    tmp.put("crates/nvs-cli/src/default_9_0_2.profraw", "x");
    tmp.put("crates/nvs-cli/atom-4.profraw", "x");
    tmp.put("benches/abi-probe/default_1_0_1.profraw", "x");
    const got = strayProfiles(tmp.root).map((p) => p.slice(tmp.root.length + 1).replace(/\\/g, "/"));
    expect(got).toEqual(["benches/abi-probe/default_1_0_1.profraw", "crates/nvs-cli/default_9_0_1.profraw", "default_123_0_456.profraw"]);
  });

  test("the covws build's proof profile is retired whole, and its debug build and the plain proof build are kept", () => {
    tmp = scratch();
    for (const f of ["covws/proof/deps/a", "covws/x86_64-pc-windows-msvc/proof/nvs.exe", "covws/x86_64-pc-windows-msvc/debug/nvs.exe", "covws/debug/deps/b", "proof/nvs.exe"]) tmp.put(f, "x");
    const got = retiredCovwsProof(tmp.root).map((p) => p.slice(tmp.root.length + 1).replace(/\\/g, "/"));
    expect(got.sort()).toEqual(["covws/proof", "covws/x86_64-pc-windows-msvc/proof"]);
  });
});

describe("build directories", () => {
  /** An artifact's files under `deps/`, all written `hoursAgo` hours ago. */
  function artifact(dir: string, files: string[], hoursAgo: number): void {
    const at = Date.now() / 1000 - hoursAgo * 3600;
    for (const f of files) {
      tmp.put(`${dir}/${f}`, "x");
      utimesSync(join(tmp.root, dir, f), at, at);
    }
  }
  const hash = (n: number) => n.toString(16).padStart(16, "0");
  /** A fingerprint value as cargo writes it into the file beside the unit's JSON. */
  const value = (n: number) => {
    const b = Buffer.alloc(8);
    b.writeBigUInt64LE(BigInt(n));
    return b.toString("hex");
  };
  /**
   * One unit cargo built into `profile`: its library under `deps/`, written `hoursAgo` hours ago, and its
   * fingerprint, whose value is `n` and which names each `[crate, value]` in `deps` as built against.
   */
  function unit(profile: string, pkg: string, n: number, hoursAgo: number, deps: [string, number][] = [], kind = "lib", features = "[]"): void {
    const crate = pkg.replace(/-/g, "_");
    artifact(`${profile}/deps`, [`lib${crate}-${hash(n)}.rlib`], hoursAgo);
    const dir = `${profile}/.fingerprint/${pkg}-${hash(n)}`;
    const list = deps.map(([name, v]) => `[1,"${name}",false,${v}]`).join(",");
    tmp.put(`${dir}/${kind}-${crate}.json`, `{"rustc":1,"features":${JSON.stringify(features)},"profile":7,"rustflags":[],"compile_kind":0,"deps":[${list}]}`);
    tmp.put(`${dir}/${kind}-${crate}`, value(n));
    // Cargo writes the fingerprint when it builds the unit.
    const when = Date.now() / 1000 - hoursAgo * 3600;
    for (const f of ["", `/${kind}-${crate}.json`, `/${kind}-${crate}`]) utimesSync(join(tmp.root, dir + f), when, when);
  }
  /** A `Cargo.lock` at `at` with the packages built from a path and those from the registry. */
  function lock(at: string, local: string[], registry: string[]): string {
    const block = (name: string, source: boolean) =>
      `[[package]]\nname = "${name}"\nversion = "1.0.0"\n${source ? 'source = "registry+https://github.com/rust-lang/crates.io-index"\n' : ""}`;
    tmp.put(at, ["version = 4\n", ...local.map((n) => block(n, false)), ...registry.map((n) => block(n, true))].join("\n"));
    return join(tmp.root, at);
  }
  /**
   * One unit cargo built into `profile` in the layout the pinned toolchain writes: `build/<pkg>/<hash>`,
   * with its fingerprint and its library under `out/`, all written `hoursAgo` hours ago.
   */
  function newUnit(profile: string, pkg: string, n: number, hoursAgo: number, deps: [string, number][] = [], kind = "lib"): void {
    const crate = pkg.replace(/-/g, "_");
    const dir = `${profile}/build/${pkg}/${hash(n)}`;
    const list = deps.map(([name, v]) => `[1,"${name}",false,${v}]`).join(",");
    tmp.put(`${dir}/fingerprint/${kind}-${crate}.json`, `{"rustc":1,"features":"[]","profile":7,"rustflags":[],"compile_kind":0,"deps":[${list}]}`);
    tmp.put(`${dir}/fingerprint/${kind}-${crate}`, value(n));
    tmp.put(`${dir}/out/lib${crate}-${hash(n)}.rlib`, "x");
    const when = Date.now() / 1000 - hoursAgo * 3600;
    for (const f of ["", "/fingerprint", "/out", `/fingerprint/${kind}-${crate}.json`, `/fingerprint/${kind}-${crate}`, `/out/lib${crate}-${hash(n)}.rlib`])
      utimesSync(join(tmp.root, dir + f), when, when);
  }
  const rel = (paths: string[]) => paths.map((p) => p.slice(tmp.root.length + 1).replace(/\\/g, "/"));
  /** The paths outside `.fingerprint/`. A unit's fingerprint directory goes with its files, which
   * "a unit goes whole" checks once. */
  const files = (paths: string[]) => rel(paths).filter((p) => !p.includes("/.fingerprint/"));
  const DAY = 24;
  /** `staleCargo` over the scratch root as one target directory, judged by the lock at `at`. */
  const stale = (at: string) => staleCargo(tmp.root, localPackages(at), 2);

  test("a unit goes whole: its files, its fingerprint and its build script's directory", () => {
    tmp = scratch();
    const at = lock("Cargo.lock", ["nvs-runtime"], []);
    unit("release", "nvs-runtime", 1, 3 * DAY);
    unit("release", "nvs-runtime", 2, 2 * DAY);
    artifact(`release/build/nvs-runtime-${hash(1)}/out`, ["generated.rs"], 3 * DAY);
    utimesSync(join(tmp.root, `release/build/nvs-runtime-${hash(1)}`), Date.now() / 1000 - 3 * DAY * 3600, Date.now() / 1000 - 3 * DAY * 3600);
    utimesSync(join(tmp.root, `release/build/nvs-runtime-${hash(1)}/out`), Date.now() / 1000 - 3 * DAY * 3600, Date.now() / 1000 - 3 * DAY * 3600);
    expect(rel(stale(at))).toEqual([
      `release/.fingerprint/nvs-runtime-${hash(1)}`,
      `release/build/nvs-runtime-${hash(1)}`,
      `release/deps/libnvs_runtime-${hash(1)}.rlib`,
    ]);
  });

  test("a unit in the new layout is judged like one in the old, and goes as one directory", () => {
    tmp = scratch();
    const at = lock("Cargo.lock", ["nvs-runtime"], ["serde"]);
    // A profile with no `.fingerprint` at all, as a fresh build of the pinned toolchain leaves it.
    for (let i = 1; i <= 3; i++) {
      newUnit("debug", "serde", 10 + i, (4 - i) * DAY);
      newUnit("debug", "nvs-runtime", i, (4 - i) * DAY, [["serde", 10 + i]]);
    }
    // A build nothing reaches, inside the grace.
    newUnit("debug", "serde", 20, 1);
    expect(rel(stale(at))).toEqual([
      `debug/build/nvs-runtime/${hash(1)}`,
      `debug/build/nvs-runtime/${hash(2)}`,
      `debug/build/serde/${hash(11)}`,
      `debug/build/serde/${hash(12)}`,
    ]);
  });

  test("a build in the new layout supersedes the old layout's build of the same shape", () => {
    tmp = scratch();
    const at = lock("Cargo.lock", ["nvs-runtime"], ["serde"]);
    unit("debug", "serde", 11, 3 * DAY);
    unit("debug", "nvs-runtime", 1, 3 * DAY, [["serde", 11]]);
    newUnit("debug", "serde", 12, 1 * DAY);
    newUnit("debug", "nvs-runtime", 2, 1 * DAY, [["serde", 12]]);
    expect(rel(stale(at))).toEqual([
      `debug/.fingerprint/nvs-runtime-${hash(1)}`,
      `debug/.fingerprint/serde-${hash(11)}`,
      `debug/deps/libnvs_runtime-${hash(1)}.rlib`,
      `debug/deps/libserde-${hash(11)}.rlib`,
    ]);
  });

  test("the newest build of a workspace unit and what it was built against are kept, and the rest goes once idle", () => {
    tmp = scratch();
    const at = lock("Cargo.lock", ["nvs-runtime"], ["serde"]);
    // Three builds of one library, a day apart, each against its own build of a dependency.
    for (let i = 1; i <= 3; i++) {
      unit("release", "serde", 10 + i, (4 - i) * DAY);
      unit("release", "nvs-runtime", i, (4 - i) * DAY, [["serde", 10 + i]]);
    }
    // A build nothing reaches, inside the grace.
    unit("release", "serde", 20, 1);
    // A copy cargo has no fingerprint for.
    artifact("release/deps", [`libserde-${hash(99)}.rlib`], 30 * DAY);
    expect(files(stale(at))).toEqual([
      `release/deps/libnvs_runtime-${hash(1)}.rlib`,
      `release/deps/libnvs_runtime-${hash(2)}.rlib`,
      `release/deps/libserde-${hash(11)}.rlib`,
      `release/deps/libserde-${hash(12)}.rlib`,
      `release/deps/libserde-${hash(99)}.rlib`,
    ]);
  });

  test("two builds that turn on different features of one dependency keep a copy each", () => {
    tmp = scratch();
    const at = lock("Cargo.lock", ["nvs-cli", "nvs-abi-probe"], ["serde"]);
    unit("release", "serde", 11, 5 * DAY);
    unit("release", "serde", 12, 3 * DAY);
    unit("release", "serde", 13, 9 * DAY);
    unit("release", "nvs-cli", 1, 3 * DAY, [["serde", 12]], "bin");
    unit("release", "nvs-abi-probe", 2, 5 * DAY, [["serde", 11]], "lib", '["probe"]');
    expect(files(stale(at))).toEqual([`release/deps/libserde-${hash(13)}.rlib`]);
  });

  test("a dependency no recorded fingerprint matches keeps every copy of its crate, and without a lock nothing goes", () => {
    tmp = scratch();
    const at = lock("Cargo.lock", ["nvs-runtime"], ["serde", "rand"]);
    unit("release", "serde", 11, 5 * DAY);
    unit("release", "serde", 12, 4 * DAY);
    unit("release", "rand", 30, 9 * DAY);
    unit("release", "nvs-runtime", 1, 3 * DAY, [["serde", 77]]);
    expect(files(stale(at))).toEqual([`release/deps/librand-${hash(30)}.rlib`]);
    expect(staleCargo(tmp.root, localPackages(join(tmp.root, "no.lock")), 2)).toEqual([]);
  });

  test("a recorded fingerprint that matches no unit and no crate name stops only that path", () => {
    tmp = scratch();
    const at = lock("Cargo.lock", ["nvs-runtime"], ["serde"]);
    unit("release", "serde", 11, 5 * DAY);
    unit("release", "serde", 12, 4 * DAY);
    // A build script's run, rebuilt in place since, and a dependency used under another name.
    unit("release", "nvs-runtime", 1, 3 * DAY, [["build_script_build", 55], ["common", 56], ["serde", 11]]);
    expect(files(stale(at))).toEqual([`release/deps/libserde-${hash(12)}.rlib`]);
  });

  test("a shape no build has written for a week keeps nothing", () => {
    tmp = scratch();
    const at = lock("Cargo.lock", ["nvs-runtime"], ["serde"]);
    unit("release", "serde", 11, 2 * DAY);
    unit("release", "nvs-runtime", 1, 2 * DAY, [["serde", 11]]);
    // A feature set one command built ten days ago, and the dependency only it used.
    unit("release", "serde", 12, 10 * DAY);
    unit("release", "nvs-runtime", 2, 10 * DAY, [["serde", 12]], "lib", '["old"]');
    expect(files(stale(at))).toEqual([`release/deps/libnvs_runtime-${hash(2)}.rlib`, `release/deps/libserde-${hash(12)}.rlib`]);
  });

  test("every profile and triple of a target directory is one graph", () => {
    tmp = scratch();
    const at = lock("Cargo.lock", ["nvs-types", "nvs-cli"], ["serde_derive"]);
    for (const profile of ["proof", "release"]) for (let i = 1; i <= 2; i++) unit(profile, "nvs-types", i, (5 - i) * DAY);
    // A build for a triple keeps its proc-macros in the host profile beside it.
    unit("debug", "serde_derive", 40, 3 * DAY);
    unit("debug", "serde_derive", 41, 4 * DAY);
    unit("x86_64-pc-windows-msvc/debug", "nvs-cli", 3, 3 * DAY, [["serde_derive", 40]], "bin");
    // Copies cargo has no fingerprint for.
    for (let i = 7; i <= 8; i++) artifact("debug/deps", [`libnvs_types-${hash(i)}.rlib`], 30 * DAY);
    expect(files(stale(at))).toEqual([
      `debug/deps/libnvs_types-${hash(7)}.rlib`,
      `debug/deps/libnvs_types-${hash(8)}.rlib`,
      `debug/deps/libserde_derive-${hash(41)}.rlib`,
      `proof/deps/libnvs_types-${hash(1)}.rlib`,
      `release/deps/libnvs_types-${hash(1)}.rlib`,
    ]);
  });

  test("target/covws is judged by the workspace's lock and target/ext by the extensions' locks", () => {
    tmp = scratch();
    lock("Cargo.lock", ["nvs-cli"], []);
    lock("extensions/pdf/Cargo.lock", ["nvs-pdf"], []);
    tmp.put("extensions/pdf/target/CACHEDIR.TAG", "x");
    for (let i = 1; i <= 2; i++) {
      unit("target/release", "nvs-cli", i, (5 - i) * DAY, [], "bin");
      unit("target/covws/x86_64-pc-windows-msvc/debug", "nvs-cli", 10 + i, (5 - i) * DAY, [], "bin");
      unit("target/ext/wasm32-wasip2/release", "nvs-pdf", 20 + i, (5 - i) * DAY);
    }
    // Generated documentation is not a build, and is never judged.
    artifact("target/doc/.fingerprint/x", ["y"], 30 * DAY);
    artifact("target/doc/deps", [`libnvs_cli-${hash(9)}.rlib`], 30 * DAY);
    expect(files(staleTargets(tmp.root, 2))).toEqual([
      `target/release/deps/libnvs_cli-${hash(1)}.rlib`,
      `target/covws/x86_64-pc-windows-msvc/debug/deps/libnvs_cli-${hash(11)}.rlib`,
      `target/ext/wasm32-wasip2/release/deps/libnvs_pdf-${hash(21)}.rlib`,
    ]);
  });

  test("an extension's target is judged in every profile by its own lock, and its old incremental caches go", () => {
    tmp = scratch();
    lock("extensions/pdf/Cargo.lock", ["nvs-pdf"], []);
    for (const profile of ["extensions/pdf/target/debug", "extensions/pdf/target/wasm32-wasip2/release"])
      for (let i = 1; i <= 2; i++) unit(profile, "nvs-pdf", i, (5 - i) * DAY);
    artifact("extensions/pdf/target/debug/incremental/nvs_pdf-old/s-1", ["dep-graph.bin"], 5 * DAY);
    artifact("extensions/pdf/target/debug/incremental/nvs_pdf-mid/s-1", ["dep-graph.bin"], 4 * DAY);
    artifact("extensions/pdf/target/debug/incremental/nvs_pdf-new/s-1", ["dep-graph.bin"], 0);
    // The newest write is what dates an incremental cache directory.
    for (const [name, days] of [["old", 5], ["mid", 4], ["new", 0]] as const) {
      const at = Date.now() / 1000 - days * 86400;
      utimesSync(join(tmp.root, `extensions/pdf/target/debug/incremental/nvs_pdf-${name}`), at, at);
    }
    // A source tree with no target is not looked at.
    tmp.put("extensions/fonts/a.ttf", "x");
    expect(files(staleExtensions(tmp.root, 2, 2))).toEqual([
      `extensions/pdf/target/debug/deps/libnvs_pdf-${hash(1)}.rlib`,
      "extensions/pdf/target/debug/incremental/nvs_pdf-old",
      `extensions/pdf/target/wasm32-wasip2/release/deps/libnvs_pdf-${hash(1)}.rlib`,
    ]);
  });
});

describe("scratch", () => {
  test("a recorder's directory is judged on its own, and the discard pool and worktrees are never swept", async () => {
    tmp = scratch();
    const old = Date.now() / 1000 - 5 * 86400;
    for (const f of ["select-rec/verify-1/a.profraw", "select-rec/verify-2/a.profraw", "select-rec/discard/nvs-1.profraw", "worktrees/x/a", "old-probe/a"]) {
      tmp.put(f, "x");
      utimesSync(join(tmp.root, f), old, old);
    }
    tmp.put("select-rec/verify-2/b.profraw", "x");
    for (const d of ["select-rec/verify-1", "select-rec/verify-2", "old-probe"]) utimesSync(join(tmp.root, d), old, old);
    const got = (await staleScratch(tmp.root, 2)).map((p) => p.slice(tmp.root.length + 1).replace(/\\/g, "/"));
    expect(got).toEqual(["old-probe", "select-rec/verify-1"]);
  });
});
