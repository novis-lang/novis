import { describe, expect, test } from "bun:test";
import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { gunzipSync, inflateRawSync } from "node:zlib";
import { ROOT } from "../lib/paths.ts";
import { constantValue } from "../cmd/reference.ts";
import {
  bumpManifest,
  bumpPackageJson,
  classify,
  dockerTags,
  greenFullRun,
  newerTag,
  nextVersion,
  notesFor,
  releaseBody,
  parseLog,
  pathPackages,
  pinProblems,
  planVersion,
  prependChangelog,
  releasedCrates,
  releaseTags,
  quoteMentions,
  renderNotes,
  SEPARATE_LOCKS,
  staleLockPins,
  tarGz,
  workspaceVersion,
  zip,
  type ArchiveFile,
  type WorkflowRun,
} from "../cmd/release.ts";

const MANIFEST = [
  "[workspace]",
  'members = ["crates/*"]',
  "",
  "[workspace.package]",
  'version = "0.0.1"',
  'edition = "2024"',
  "",
  "[workspace.dependencies]",
  'nvs-a = { path = "crates/nvs-a", version = "0.0.1" }',
  "# a comment with version = \"9.9.9\" in it",
  'nvs-b = { path = "crates/nvs-b", default-features = false, version = "0.0.1" }',
  'serde = { version = "1.0.200", features = ["derive"] }',
  "",
  "[profile.release]",
  'version = "not a pin"',
  "",
].join("\n");

describe("nv release versions", () => {
  test("below 1.0 the breaking slot is MINOR, and minor and patch give the same number", () => {
    expect(nextVersion("0.0.1", "major")).toBe("0.1.0");
    expect(nextVersion("0.3.4", "minor")).toBe("0.3.5");
    expect(nextVersion("0.3.4", "patch")).toBe("0.3.5");
    expect(nextVersion("1.2.3", "major")).toBe("2.0.0");
    expect(nextVersion("1.2.3", "minor")).toBe("1.3.0");
  });

  test("release tags sort by version, not by name, and other tags are ignored", () => {
    expect(releaseTags("v0.9.0\nv0.10.0\npre-overhaul\nv1.0.0-rc1\n").map((t) => t.name)).toEqual(["v0.10.0", "v0.9.0"]);
  });

  test("a clone with no tag stops the plan and names the fetch", () => {
    expect(() => planVersion("0.0.2", "patch", "", [], false)).toThrow(/git fetch --tags/);
  });

  test("a release advances past the newest tag, and major alone needs the contract", () => {
    const known = releaseTags("v0.0.1");
    expect(planVersion("0.0.1", "patch", "", known, false)).toBe("0.0.2");
    expect(planVersion("0.0.1", "minor", "", known, false)).toBe("0.0.2");
    expect(() => planVersion("0.0.1", "major", "", known, false)).toThrow(/version contract/);
    expect(planVersion("0.0.1", "major", "", known, true)).toBe("0.1.0");
    expect(() => planVersion("0.0.1", "patch", "0.0.1", known, false)).toThrow(/does not advance/);
    expect(() => planVersion("0.0.1", "patch", "", releaseTags("v0.0.2"), false)).toThrow(/ahead of/);
  });
});

describe("nv release manifest", () => {
  test("a bump reaches every pin the check reads, whatever key comes before its version", () => {
    expect(pinProblems(MANIFEST)).toEqual([]);
    const { text, changed } = bumpManifest(MANIFEST, "0.1.0");
    expect(changed).toBe(3);
    expect(pinProblems(text)).toEqual([]);
    expect(text).toContain('nvs-b = { path = "crates/nvs-b", default-features = false, version = "0.1.0" }');
    expect(text).toContain('serde = { version = "1.0.200"');
    expect(text).toContain('version = "9.9.9"');
    expect(text).toContain('version = "not a pin"');
  });

  test("the check names a pin that disagrees with the workspace", () => {
    expect(pinProblems(MANIFEST.replace('nvs-a", version = "0.0.1"', 'nvs-a", version = "0.0.0"'))).toEqual([
      "nvs-a is pinned at 0.0.0, workspace is 0.0.1",
    ]);
  });

  test("a path under the workspace's `exclude` keeps its own version and is not a pin", () => {
    const excluded = MANIFEST.replace('members = ["crates/*"]', 'members = ["crates/*"]\nexclude = ["extensions"]').replace(
      "[profile.release]",
      'nvs-ext-x = { path = "extensions/x", version = "0.4.0" }\n\n[profile.release]',
    );
    expect(pinProblems(excluded)).toEqual([]);
    expect(bumpManifest(excluded, "0.1.0").text).toContain('nvs-ext-x = { path = "extensions/x", version = "0.4.0" }');
  });

  test("a pin written as a table of its own is an error, not a release with a stale pin", () => {
    const dotted = MANIFEST + '\n[workspace.dependencies.nvs-c]\npath = "crates/nvs-c"\nversion = "0.0.1"\n';
    expect(() => bumpManifest(dotted, "0.1.0")).toThrow(/nvs-c/);
  });

  test("the extension's package.json and both lockfile versions follow the workspace, and nothing else moves", () => {
    const pkg = '{\n  "name": "nvs",\n  "version": "0.0.1",\n  "dependencies": {\n    "x": "^1.0.0"\n  }\n}\n';
    expect(bumpPackageJson(pkg, "0.0.2", "package.json")).toBe(pkg.replace('"0.0.1"', '"0.0.2"'));
    const lock = [
      "{",
      '  "name": "nvs",',
      '  "version": "0.0.1",',
      '  "lockfileVersion": 3,',
      '  "packages": {',
      '    "": {',
      '      "name": "nvs",',
      '      "version": "0.0.1",',
      '      "license": "MIT"',
      "    },",
      '    "node_modules/x": {',
      '      "version": "1.0.0"',
      "    }",
      "  }",
      "}",
      "",
    ].join("\n");
    const bumped = JSON.parse(bumpPackageJson(lock, "0.0.2", "package-lock.json"));
    expect([bumped.version, bumped.packages[""].version, bumped.packages["node_modules/x"].version]).toEqual(["0.0.2", "0.0.2", "1.0.0"]);
    expect(bumpPackageJson(lock, "0.0.1", "package-lock.json")).toBe(lock);
  });

  const lock = (packages: [string, string, string?][]) =>
    "version = 4\n\n" +
    packages.map(([name, version, source]) => `[[package]]\nname = "${name}"\nversion = "${version}"\n${source ? `source = "${source}"\n` : ""}`).join("\n");
  const REGISTRY = "registry+https://github.com/rust-lang/crates.io-index";

  test("the crates a release moves are the root lock's path packages at the workspace version", () => {
    const root = lock([["nvs-a", "0.0.2"], ["nvs-b", "0.0.2"], ["html5ever", "0.40.1"], ["serde", "0.0.2", REGISTRY]]);
    expect([...pathPackages(root).keys()]).toEqual(["nvs-a", "nvs-b", "html5ever"]);
    expect([...releasedCrates(root, "0.0.2")]).toEqual(["nvs-a", "nvs-b"]);
  });

  test("a separate lock still pinning a moved crate is named, and its own crates and registry ones are not", () => {
    const moved = new Set(["nvs-a", "nvs-b"]);
    const fuzz = lock([["nvs-a", "0.0.1"], ["nvs-b", "0.0.2"], ["nvs-fuzz", "0.0.0"], ["html5ever", "0.40.1"], ["nvs-c", "0.0.1", REGISTRY]]);
    expect(staleLockPins(fuzz, moved, "0.0.2")).toEqual(["nvs-a is locked at 0.0.1"]);
    expect(staleLockPins(fuzz.replace('"nvs-a"\nversion = "0.0.1"', '"nvs-a"\nversion = "0.0.2"'), moved, "0.0.2")).toEqual([]);
  });

  test("every committed lockfile that lists a workspace crate by path is one --apply updates", () => {
    const committed = Bun.spawnSync(["git", "ls-files", "--", "*Cargo.lock"], { cwd: ROOT }).stdout.toString().split("\n").filter(Boolean);
    const moved = releasedCrates(readFileSync(join(ROOT, "Cargo.lock"), "utf8"), workspaceVersion(readFileSync(join(ROOT, "Cargo.toml"), "utf8")));
    expect(moved.size).toBeGreaterThan(0);
    const pinning = committed
      .filter((file) => file !== "Cargo.lock")
      .filter((file) => [...pathPackages(readFileSync(join(ROOT, file), "utf8")).keys()].some((name) => moved.has(name)));
    expect(pinning.sort()).toEqual([...SEPARATE_LOCKS].sort());
  });

  test("an extension manifest with a version the edit cannot reach is an error", () => {
    expect(() => bumpPackageJson('{\n  "name": "nvs"\n}\n', "0.0.2", "package.json")).toThrow(/package.json/);
    const rootless = '{\n  "version": "0.0.1",\n  "lockfileVersion": 3,\n  "packages": {}\n}\n';
    expect(() => bumpPackageJson(rootless, "0.0.2", "package-lock.json")).toThrow(/package-lock.json/);
  });
});

describe("nv release notes", () => {
  const log = [
    ["a1", "feat(stdlib): a feature", ""],
    ["b2", "fix: a fix", "BREAKING CHANGE: it breaks"],
    ["c3", "docs(agent): a handoff", ""],
    ["d4", "docs(loop): a chain edit", ""],
    ["e5", "test(stdlib): a case", ""],
    ["f6", "added logos", ""],
  ]
    .map((c) => c.join("\x1f") + "\x1e\n")
    .join("");
  const entries = parseLog(log).map(classify);

  test("breaking is lifted to the top of the details, headline types are listed, and the rest is counted", () => {
    const notes = renderNotes("0.1.0", "v0.0.1", entries, "https://example.com/r", "2026-01-02");
    expect(notes.startsWith("## [0.1.0] - 2026-01-02\n\n### Internal changes\n\n3 further commits")).toBe(true);
    expect(notes).toContain("### Details\n\n#### Breaking changes\n");
    expect(notes).toContain("#### Features\n\n- **stdlib**: a feature ([`a1`](https://example.com/r/commit/a1))\n");
    expect(notes).not.toContain("### Fixes");
    expect(notes).toContain("#### Other\n\n- added logos");
    expect(notes).toContain("3 further commits: docs (2), test (1).");
    expect(notes).toContain("[Full changes](https://example.com/r/compare/v0.0.1...v0.1.0) — 6 commits.");
  });

  test("a bare @word is put in a code span, so GitHub does not read it as a mention", () => {
    const tagged = parseLog(["a1", "feat(lsp): a stub documents @param and @return", ""].join("\x1f") + "\x1e\n").map(classify);
    const notes = renderNotes("0.1.0", "v0.0.1", tagged, "", "2026-01-02");
    expect(notes).toContain("a stub documents `@param` and `@return`");
    expect(quoteMentions("`a.@value` and dev@example.com\n```\n@key\n```\n@key")).toBe(
      "`a.@value` and dev@example.com\n```\n@key\n```\n`@key`",
    );
  });

  test("every commit scoped fmt is listed under Formatter after Performance, and a breaking one is lifted", () => {
    const fmt = parseLog(
      [
        ["p1", "perf: faster", ""],
        ["q2", "fix(fmt): a blank line after a use block", ""],
        ["r3", "refactor(fmt): a match arm is one line", ""],
        ["s4", "feat(fmt)!: braces on their own line", ""],
        ["t5", "refactor(types): a helper", ""],
      ]
        .map((c) => c.join("\x1f") + "\x1e\n")
        .join(""),
    ).map(classify);
    const notes = renderNotes("0.1.0", "v0.0.1", fmt, "", "2026-01-02");
    expect(notes).toContain("### Breaking changes");
    expect(notes).toContain("- **fmt**: braces on their own line (`s4`)\n");
    expect(notes).toContain(
      "#### Performance\n\n- faster (`p1`)\n\n#### Formatter\n\n- **fmt**: a blank line after a use block (`q2`)\n- **fmt**: a match arm is one line (`r3`)\n",
    );
    expect(notes.split("braces on their own line")).toHaveLength(2);
    expect(notes).not.toContain("### Fixes");
    expect(notes).toContain("1 further commits: refactor (1).");
  });

  test("a section past the cap lists the first entries and counts the rest", () => {
    const feats = parseLog("b\x1ffeat: second\x1f\x1ea\x1ffeat: first\x1f\x1e").map(classify);
    const notes = renderNotes("0.1.0", "v0.0.1", feats, "", "2026-01-02", 1);
    expect(notes).toContain("#### Features\n\n- first (`a`)\n- …and 1 more, in the full changes below.\n");
    expect(notes).not.toContain("Full changes](");
  });


  test("a release renders the commit log since the previous tag", async () => {
    // `HEAD..HEAD` is empty, so this needs no history and runs on a shallow clone.
    const later = await notesFor("0.0.2", "HEAD", 10);
    expect(later).toMatch(/^## \[0\.0\.2\] - \d{4}-\d{2}-\d{2}\n\n/);
    expect(later).toContain("No commits since the previous release.");
  });

  test("a release body past GitHub's limit is shortened from its end, and links to the whole text", () => {
    const vector = "CVSS:4.0/AV:N/AC:L/AT:N/PR:N/UI:N/VC:H/VI:H/VA:H/SC:N/SI:N/SA:N";
    const entry = (n: number) => `- security ${n}. CVSS 4.0: **9.2 Critical** ([\`${vector}\`](https://www.first.org/#${vector}))`;
    const fixes = Array.from({ length: 20 }, (_, i) => `- fix ${i} ${"x".repeat(40)}`);
    const notes = [
      "## [0.2.0] - 2026-01-02", "", "### Security fixes", "", entry(1), entry(2), "", "### Fixes", "", ...fixes, "",
      "### Details", "", "#### Features", "", "- a commit", "", "[Full changes](u/compare/v0.1.0...v0.2.0) — 9 commits.", "",
    ].join("\n");
    expect(releaseBody(notes, "0.2.0", "u", notes.length)).toBe(notes);

    const noLog = releaseBody(notes, "0.2.0", "u", notes.length - 1);
    expect(noLog).toContain("The whole text is in [`CHANGELOG.md`](u/blob/v0.2.0/CHANGELOG.md).");
    expect(noLog).toContain("[Full changes](u/compare/v0.1.0...v0.2.0)");
    expect(noLog).not.toContain("- a commit");

    const short = releaseBody(notes, "0.2.0", "u", 900);
    expect(short.length).toBeLessThanOrEqual(900);
    expect(short).toContain("- security 2. CVSS 4.0: **9.2 Critical**\n");
    expect(short).toContain("- fix 0 ");
    const kept = short.split("\n").filter((l) => l.startsWith("- fix ")).length;
    expect(short).toContain(`- …and ${20 - kept} more, in [`);

    const tiny = releaseBody(notes, "0.2.0", "u", 420);
    expect(tiny.length).toBeLessThanOrEqual(420);
    expect(tiny).toContain("- security 1.");
  });

  test("a section is prepended above the newest release, below the header", () => {
    expect(prependChangelog("# Changelog\n\n## [0.1.0] - x\n", "## [0.2.0] - y\n")).toBe("# Changelog\n\n## [0.2.0] - y\n\n## [0.1.0] - x\n");
    expect(prependChangelog("# Changelog\n", "## [0.1.0] - x\n")).toBe("# Changelog\n\n## [0.1.0] - x\n");
  });
});

describe("nv release docker tags", () => {
  const known = releaseTags("v0.4.0\nv0.3.0");

  test("floating tags follow MAJOR.MINOR, and MAJOR alone only from 1.0", () => {
    expect(dockerTags("0.4.0", "img", "debian", true, "abc1234", known)).toEqual({
      tags: ["img:0.4.0-debian", "img:sha-abc1234-debian", "img:0.4-debian", "img:latest-debian"],
      behind: null,
    });
    expect(dockerTags("1.2.0", "img", "distroless", true, "abc1234", []).tags).toEqual([
      "img:1.2.0",
      "img:sha-abc1234",
      "img:1.2",
      "img:1",
      "img:latest",
    ]);
  });

  test("a push's dev image claims `dev` alone, floating or not", () => {
    expect(dockerTags("dev", "img", "distroless", true, "abc1234", known)).toEqual({ tags: ["img:dev"], behind: null });
    expect(dockerTags("dev", "img", "debian", false, "abc1234", known).tags).toEqual(["img:dev-debian"]);
  });

  test("--newest's comparison: only a tag ahead of the version counts, and no tag at all is newest", () => {
    expect(newerTag("0.4.0", known)).toBeNull();
    expect(newerTag("0.5.0", known)).toBeNull();
    expect(newerTag("0.3.9", known)).toBe("v0.4.0");
    expect(newerTag("0.0.1", [])).toBeNull();
  });

  test("an older release gets no moving tags", () => {
    expect(dockerTags("0.3.0", "img", "distroless", true, "abc1234", known)).toEqual({
      tags: ["img:0.3.0", "img:sha-abc1234"],
      behind: "v0.4.0",
    });
  });
});

describe("nv release archives", () => {
  const files: ArchiveFile[] = [
    { name: "README.md", data: new TextEncoder().encode("read me\n"), mode: 0o644, mtime: 1_700_000_000 },
    { name: "nvs", data: new Uint8Array(1000).fill(7), mode: 0o755, mtime: 1_700_000_000 },
  ];

  test("a tar.gz holds the directory and each file under the stem, with a valid checksum and mode", () => {
    const tar = gunzipSync(tarGz("nvs-0.1.0-linux", files, 1_700_000_000));
    expect(tar.length % 10240).toBe(0);
    const text = (at: number, len: number) => new TextDecoder().decode(tar.subarray(at, at + len)).replace(/\0.*$/s, "");
    const headers: { name: string; mode: string }[] = [];
    for (let at = 0; text(at, 100) !== ""; ) {
      const size = parseInt(text(at + 124, 12), 8);
      const stored = parseInt(text(at + 148, 8), 8);
      let sum = 0;
      for (let i = 0; i < 512; i++) sum += i >= 148 && i < 156 ? 32 : tar[at + i]!;
      expect(sum).toBe(stored);
      headers.push({ name: text(at, 100), mode: text(at + 100, 8) });
      at += 512 + Math.ceil(size / 512) * 512;
    }
    expect(headers).toEqual([
      { name: "nvs-0.1.0-linux/", mode: "0000755" },
      { name: "nvs-0.1.0-linux/README.md", mode: "0000644" },
      { name: "nvs-0.1.0-linux/nvs", mode: "0000755" },
    ]);
  });

  test("a zip lists each file once, and its data inflates back with a matching CRC", () => {
    const bytes = Buffer.from(zip("nvs-0.1.0-windows", files));
    const end = bytes.length - 22;
    expect(bytes.readUInt32LE(end)).toBe(0x06054b50);
    expect(bytes.readUInt16LE(end + 10)).toBe(2);
    let at = bytes.readUInt32LE(end + 16);
    const names: string[] = [];
    for (let i = 0; i < 2; i++) {
      const nameLen = bytes.readUInt16LE(at + 28);
      names.push(bytes.subarray(at + 46, at + 46 + nameLen).toString("utf8"));
      const local = bytes.readUInt32LE(at + 42);
      const packed = bytes.readUInt32LE(at + 20);
      const dataAt = local + 30 + bytes.readUInt16LE(local + 26);
      const data = inflateRawSync(bytes.subarray(dataAt, dataAt + packed));
      expect(Buffer.compare(data, Buffer.from(files[i]!.data))).toBe(0);
      expect(Bun.hash.crc32(data) >>> 0).toBe(bytes.readUInt32LE(at + 16));
      expect(bytes.readUInt32LE(at + 38) >>> 16).toBe(0o100000 | files[i]!.mode);
      at += 46 + nameLen;
    }
    expect(names).toEqual(["nvs-0.1.0-windows/README.md", "nvs-0.1.0-windows/nvs"]);
  });
});

describe("greenFullRun", () => {
  const SHA = "a".repeat(40);
  let next = 1;
  const ciRun = (over: Partial<WorkflowRun>): WorkflowRun => {
    const id = next++;
    return {
      id,
      head_sha: SHA,
      head_branch: "main",
      event: "schedule",
      status: "completed",
      conclusion: "success",
      html_url: `https://example.com/runs/${id}`,
      ...over,
    };
  };

  test("a green run on another branch does not count, because it ran that branch's ci.yml", () => {
    for (const event of ["push", "schedule", "workflow_dispatch"]) {
      expect(greenFullRun([ciRun({ event, head_branch: "topic" })], SHA)).toBeNull();
    }
    expect(greenFullRun([ciRun({ head_branch: null })], SHA)).toBeNull();
  });

  test("a green push run, schedule run and dispatch run count, since every run runs every job", () => {
    for (const event of ["push", "schedule", "workflow_dispatch"]) {
      const run = ciRun({ event });
      expect(greenFullRun([run], SHA)).toBe(run);
    }
  });

  test("a green pull_request run does not count, because it tested a merge and not the commit", () => {
    expect(greenFullRun([ciRun({ event: "pull_request" })], SHA)).toBeNull();
  });

  test("a failed, cancelled or unfinished full run does not count", () => {
    const runs = [
      ciRun({ conclusion: "failure" }),
      ciRun({ conclusion: "cancelled" }),
      ciRun({ conclusion: "timed_out" }),
      ciRun({ status: "in_progress", conclusion: null }),
      ciRun({ status: "queued", conclusion: null }),
    ];
    expect(greenFullRun(runs, SHA)).toBeNull();
  });

  test("a green full run of another commit does not count, nor does a prefix of the sha", () => {
    expect(greenFullRun([ciRun({ head_sha: "b".repeat(40) })], SHA)).toBeNull();
    expect(greenFullRun([ciRun({})], SHA.slice(0, 9))).toBeNull();
  });

  test("among several runs it returns a green full one", () => {
    const green = ciRun({ event: "workflow_dispatch" });
    const runs = [ciRun({ event: "pull_request" }), ciRun({ conclusion: "failure" }), ciRun({ head_sha: "c".repeat(40) }), green, ciRun({ status: "in_progress", conclusion: null })];
    expect(greenFullRun(runs, SHA)).toBe(green);
    expect(greenFullRun(runs, SHA.toUpperCase())).toBe(green);
  });

  test("no runs at all is untested", () => {
    expect(greenFullRun([], SHA)).toBeNull();
  });

  test("a green release run counts, because its verify job is the full suite", () => {
    const release = ciRun({ event: "workflow_dispatch", path: ".github/workflows/release.yml" });
    expect(greenFullRun([release], SHA)).toBe(release);
    expect(greenFullRun([ciRun({ event: "workflow_dispatch", path: ".github/workflows/release.yml", conclusion: "failure" })], SHA)).toBeNull();
    expect(greenFullRun([ciRun({ event: "workflow_dispatch", path: ".github/workflows/release.yml", head_branch: "topic" })], SHA)).toBeNull();
  });
});

type Job = { steps?: { run?: string }[] };

/** Each job of each workflow that runs `nv release --apply`, with its steps' `run` lines. */
function applyJobs(workflows: Record<string, string>): { at: string; runs: string[]; apply: number }[] {
  const found: { at: string; runs: string[]; apply: number }[] = [];
  for (const [file, text] of Object.entries(workflows)) {
    const jobs = (Bun.YAML.parse(text) as { jobs?: Record<string, Job> }).jobs ?? {};
    for (const [name, job] of Object.entries(jobs)) {
      const runs = (job.steps ?? []).map((s) => s.run ?? "");
      const apply = runs.findIndex((r) => r.includes("nv release --apply"));
      if (apply >= 0) found.push({ at: `${file} / ${name}`, runs, apply });
    }
  }
  return found;
}

/**
 * Each `workflow / job` whose step runs `nv release --apply` with no earlier `rustup toolchain install`,
 * `cargo fetch --locked` of the root lock, and `cargo fetch --locked --manifest-path` of each separate
 * lock in the same job. `--apply` runs cargo `--offline` on each lock once the version moves, which
 * resolves only from what is fetched, and a dry run skips `publish`, so only a real release with a new
 * version would otherwise find the gap.
 */
function applyWithoutFetch(workflows: Record<string, string>, separate: string[] = SEPARATE_LOCKS): string[] {
  return applyJobs(workflows)
    .filter(({ runs, apply }) => {
      const lines = runs.slice(0, apply).flatMap((r) => r.split("\n").map((l) => l.trim()));
      const fetched = (manifest: string | null) =>
        lines.some((l) => (manifest === null ? /^cargo fetch --locked$/.test(l) : l === `cargo fetch --locked --manifest-path ${manifest}`));
      return (
        !lines.some((l) => l.startsWith("rustup toolchain install")) ||
        !fetched(null) ||
        !separate.every((lock) => fetched(lock.replace(/Cargo\.lock$/, "Cargo.toml")))
      );
    })
    .map(({ at }) => at);
}

/**
 * Each `workflow / job` that runs `nv release --apply` and then `git commit`, whose `git add` does not
 * name `Cargo.lock` and each separate lock. The release commit would otherwise leave a lock behind the
 * version, and `main` would be red until someone committed it by hand.
 */
function commitWithoutLocks(workflows: Record<string, string>, separate: string[] = SEPARATE_LOCKS): string[] {
  return applyJobs(workflows)
    .filter(({ runs, apply }) => {
      const after = runs.slice(apply + 1);
      if (!after.some((r) => r.includes("git commit"))) return false;
      const staged = after.flatMap((r) => r.split("\n").map((l) => l.trim()).filter((l) => l.startsWith("git add ")).flatMap((l) => l.split(/\s+/)));
      return !["Cargo.lock", ...separate].every((lock) => staged.includes(lock));
    })
    .map(({ at }) => at);
}

describe("nv release --apply in a workflow", () => {
  const dir = join(ROOT, ".github", "workflows");
  const workflows: Record<string, string> = {};
  for (const f of readdirSync(dir).filter((f) => f.endsWith(".yml"))) workflows[f] = readFileSync(join(dir, f), "utf8");
  const yml = (steps: string[]) => `jobs:\n  publish:\n    steps:\n${steps.map((s) => `      - run: ${s}\n`).join("")}`;

  test("every job that bumps the version fetches every committed lock it updates first", () => {
    expect(Object.values(workflows).some((t) => t.includes("nv release --apply"))).toBe(true);
    expect(applyWithoutFetch(workflows)).toEqual([]);
  });

  test("a job that bumps with no fetch before it is named", () => {
    expect(applyWithoutFetch({ "a.yml": yml(["bun nv release --apply 0.0.2"]) }, [])).toEqual(["a.yml / publish"]);
    expect(applyWithoutFetch({ "b.yml": yml(["bun nv release --apply 0.0.2", "cargo fetch --locked"]) }, [])).toEqual(["b.yml / publish"]);
    const rootOnly = yml(["rustup toolchain install --no-self-update", "cargo fetch --locked", "bun nv release --apply 0.0.2"]);
    expect(applyWithoutFetch({ "c.yml": rootOnly }, [])).toEqual([]);
    expect(applyWithoutFetch({ "c.yml": rootOnly }, ["fuzz/Cargo.lock"])).toEqual(["c.yml / publish"]);
    const both = yml(["rustup toolchain install --no-self-update", "cargo fetch --locked", "cargo fetch --locked --manifest-path fuzz/Cargo.toml", "bun nv release --apply 0.0.2"]);
    expect(applyWithoutFetch({ "d.yml": both }, ["fuzz/Cargo.lock"])).toEqual([]);
  });

  test("the job that commits the bump stages every lock --apply updates", () => {
    expect(commitWithoutLocks(workflows)).toEqual([]);
  });

  test("a job that commits the bump without a separate lock is named", () => {
    const commit = (add: string) => yml(["bun nv release --apply 0.0.2", `|\n          ${add}\n          git commit -F msg`]);
    expect(commitWithoutLocks({ "a.yml": commit("git add Cargo.toml Cargo.lock") }, ["fuzz/Cargo.lock"])).toEqual(["a.yml / publish"]);
    expect(commitWithoutLocks({ "b.yml": commit("git add Cargo.toml Cargo.lock fuzz/Cargo.lock") }, ["fuzz/Cargo.lock"])).toEqual([]);
    expect(commitWithoutLocks({ "c.yml": yml(["bun nv release --apply 0.0.2"]) }, ["fuzz/Cargo.lock"])).toEqual([]);
  });
});

describe("a release leaves no rendered file behind", () => {
  test("the reference prints Core\\Env::VERSION the same whatever version the binary is", () => {
    const value = constantValue("Core\\Env", "VERSION", '"0.0.1"');
    expect(value).toBe(constantValue("Core\\Env", "VERSION", '"0.4.2"'));
    expect(value).not.toContain("0.0.1");
    expect(constantValue("Core\\Math", "PI", "3.14")).toBe("3.14");
  });

  test("the committed llms-full.txt has no version of its own", () => {
    const text = readFileSync(join(ROOT, "website", "public", "llms-full.txt"), "utf8");
    const row = text.split("\n").find((l) => l.startsWith("| `Core\\Env::VERSION` |"));
    expect(row).toContain(constantValue("Core\\Env", "VERSION", ""));
  });
});
