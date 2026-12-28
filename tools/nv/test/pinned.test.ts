import { describe, expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { bunLockProblems, cargoLockProblems, check, dockerfileProblems, extensionProblems, npmLockProblems, workflowProblems } from "../cmd/pinned.ts";
import { tracked } from "../lib/git.ts";
import { abs } from "../lib/paths.ts";

const SHA = "a".repeat(40);
const SUM = "b".repeat(64);

/** A workflow with one job of the given steps, each a block of YAML at column 0. */
const job = (...steps: string[]) =>
  ["on: push", "permissions: {}", "jobs:", "  one:", "    steps:", ...steps.map((s) => s.split("\n").map((l, i) => `      ${i === 0 ? "- " : "  "}${l}`).join("\n"))].join("\n");
const problems = (text: string, file = "x.yml") => workflowProblems(file, text).problems;

describe("nv pinned", () => {
  test("the tree is pinned", async () => {
    expect(check(await tracked(), (path) => readFileSync(abs(path), "utf8")).problems).toEqual([]);
  });

  test("an action needs a full commit id", () => {
    expect(problems(job(`uses: a/b@${SHA}`, "uses: ./local"))).toEqual([]);
    expect(problems(job("uses: a/b@v4"))).toHaveLength(1);
    expect(problems(job("uses: docker://alpine:3"))).toHaveLength(1);
  });

  test("an image that an action starts needs a digest", () => {
    expect(problems(job(`uses: docker/setup-qemu-action@${SHA}`))).toHaveLength(1);
    expect(problems(job(`uses: docker/setup-buildx-action@${SHA}`))).toHaveLength(1);
    expect(problems(job(`uses: docker/build-push-action@${SHA}\nwith:\n  sbom: true`))).toHaveLength(1);
    expect(problems(job(`uses: docker/setup-buildx-action@${SHA}\nwith:\n  driver: docker`))).toEqual([]);
    expect(problems(job(`uses: docker/setup-buildx-action@${SHA}\nwith:\n  driver-opts: image=x:1@sha256:${SUM}`))).toEqual([]);
  });

  test("a trigger that gives a fork's code a token is a problem", () => {
    for (const t of ["pull_request_target", "workflow_run", "issue_comment"]) expect(problems(`on:\n  ${t}:\npermissions: {}\njobs: {}`)).toHaveLength(1);
  });

  test("a script has no text from outside in it", () => {
    for (const e of ["github.event.issue.title", "github.head_ref", "inputs.tag", "github['head_ref']", "format('{0}', github.ref_name)", "toJSON(github)", "steps.x.outputs.y"])
      expect(problems(job(`run: echo "\${{ ${e} }}"`))).toHaveLength(1);
    expect(problems(job("run: echo ${{ matrix.part == 'github.ref' && '-p a' || '' }} ${{ github.workspace }}"))).toEqual([]);
  });

  test("an installer reads its lockfile, and a download has a checksum", () => {
    for (const c of ["cargo fetch", "cargo install x --locked", "cargo install x --version 1", "bun install", "npm install", "npx x", "bunx x", "curl -O https://example.com/x"])
      expect(problems(job(`run: ${c}`))).toHaveLength(1);
    for (const c of ["cargo fetch --locked", "cargo install x --version 1 --locked", "cargo install x@1.2.3 --locked", "bun install --frozen-lockfile", "npm ci --ignore-scripts", "npm run build", "curl -O https://example.com/x && sha256sum -c x.sum"])
      expect(problems(job(`run: ${c}`))).toEqual([]);
  });

  test("a workflow names its permissions, and a write is on the list", () => {
    expect(problems("on: push\njobs: {}")).toHaveLength(1);
    expect(problems("on: push\npermissions: write-all\njobs: {}")).toHaveLength(1);
    expect(problems("on: push\npermissions:\n  contents: write\njobs: {}")).toHaveLength(1);
    expect(problems("on: push\npermissions: {}\njobs:\n  one:\n    permissions:\n      contents: write\n    steps: []")).toHaveLength(1);
    const deploy = "on: push\npermissions: {}\njobs:\n  deploy:\n    permissions:\n      pages: write\n    steps: []";
    expect(problems(deploy, "pages.yml")).toEqual([]);
    expect(problems("on: workflow_call\njobs:\n  one:\n    steps: []")).toHaveLength(1);
  });

  test("a release restores no compiled cache", () => {
    const cache = (cond: string) => `on: workflow_call\njobs:\n  build:\n    permissions: {}\n    steps:\n      - uses: Swatinem/rust-cache@${SHA}\n${cond}`;
    expect(problems(cache(""), "build.yml")).toHaveLength(1);
    expect(problems(cache("        if: inputs.version == ''"), "build.yml")).toEqual([]);
    expect(problems(cache("        if: inputs.version == ''"), "release.yml")).toHaveLength(1);
  });

  test("a locked package is the registry's and has its hash", () => {
    const crate = (rest: string) => `[[package]]\nname = "x"\nversion = "1.0.0"\n${rest}`;
    const registry = 'source = "registry+https://github.com/rust-lang/crates.io-index"\n';
    expect(cargoLockProblems("Cargo.lock", crate(""))).toEqual([]);
    expect(cargoLockProblems("Cargo.lock", crate(`${registry}checksum = "${SUM}"`))).toEqual([]);
    expect(cargoLockProblems("Cargo.lock", crate(registry))).toHaveLength(1);
    expect(cargoLockProblems("Cargo.lock", crate(`source = "git+https://example.com/x#${SHA}"`))).toHaveLength(1);

    const npm = (p: object) => npmLockProblems("package-lock.json", JSON.stringify({ packages: { "": {}, "node_modules/x": p } }));
    expect(npm({ resolved: "https://registry.npmjs.org/x.tgz", integrity: "sha512-x" })).toEqual([]);
    expect(npm({ resolved: "https://registry.npmjs.org/x.tgz" })).toHaveLength(1);
    expect(npm({ resolved: "https://example.com/x.tgz", integrity: "sha512-x" })).toHaveLength(1);

    const bun = (row: unknown[]) => bunLockProblems("bun.lock", JSON.stringify({ packages: { x: row } }));
    expect(bun(["x@1.0.0", "", {}, "sha512-x"])).toEqual([]);
    expect(bun(["x@workspace:x"])).toEqual([]);
    expect(bun(["x@1.0.0", "", {}, ""])).toHaveLength(1);
    expect(bun(["x@1.0.0", "https://example.com/x.tgz", {}, "sha512-x"])).toHaveLength(1);
    expect(bun(["x@git+https://example.com/x", {}, "abc"])).toHaveLength(1);
  });

  test("the extension packs a written list", () => {
    const files = (files?: string[]) => extensionProblems("package.json", JSON.stringify({ files }));
    expect(files(["LICENSE", "README.md", "out/extension.js", "out/speedscope/**", "media/*.svg"])).toEqual([]);
    expect(files()).toHaveLength(1);
    for (const f of ["**", "*", "out/**", "out/*.js", "src", "scripts/*.ts"]) expect(files([f])).toHaveLength(1);
  });

  test("the container file has a digest for each base and downloads nothing", () => {
    const at = `debian:1@sha256:${SUM}`;
    expect(dockerfileProblems("Dockerfile", `FROM scratch AS a\nFROM ${at} AS b\nCOPY --from=a /x /x\nRUN useradd x`)).toEqual([]);
    for (const text of ["FROM debian:1", "ARG BASE=debian:1\nFROM ${BASE}", "# syntax=docker/dockerfile:1\nFROM scratch", "FROM scratch\nCOPY --from=debian:1 /x /x", "FROM scratch\nADD https://example.com/x /x", `FROM ${at}\nRUN true \\\n && apt-get install x`])
      expect(dockerfileProblems("Dockerfile", text)).toHaveLength(1);
  });
});
