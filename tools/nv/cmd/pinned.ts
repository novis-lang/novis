// `bun nv pinned`: what a build, a release and an image download is pinned, and each workflow has only
// the permissions on the list below.
//
//     bun nv pinned           print each write permission of the workflows
//     bun nv pinned --check   exit 1 when a part is not pinned or a permission is not listed
//
// It reads the tracked text alone and calls no registry (`rule:packaging/a-dependency-move-proves-two-things`):
//
// * **Workflows.** Each action is a full commit id, and each image an action starts has a digest. No
//   trigger gives a pull request of a fork a token that writes. No text from outside stands inside a
//   script. Each installer reads its lockfile, and each download is compared with a checksum. A release
//   restores no compiled cache.
// * **Lockfiles.** Each crate is from crates.io and has its checksum, and each npm package is from the
//   npm registry and has its hash.
// * **`docker/Dockerfile`.** Each base has a digest, and no step downloads anything.
// * **The editor extension.** Its manifest lists what is packed, so a new file is left out by default.
//
// Triggers, contexts and permissions are lists of what is allowed, so a new one fails until somebody
// judges it and adds it here.

import { readFileSync } from "node:fs";
import { basename } from "node:path";
import { tracked } from "../lib/git.ts";
import { abs } from "../lib/paths.ts";

export const summary = "hold the workflows, the lockfiles and the container file to pinned parts and listed permissions (--check)";

const USAGE = "usage: nv pinned [-h] [--check]";

/** Each write permission a job may have, and why it needs it. */
export const WRITES: Readonly<Record<string, string>> = {
  "ci.yml dev-image packages": "pushes the `dev` image, on a push to `main` alone",
  "pages.yml deploy pages": "deploys the website",
  "pages.yml deploy id-token": "proves the deployment to GitHub Pages",
  "release-promote.yml promote packages": "moves the floating image tags",
  "release-promote.yml promote actions": "starts the website's deployment",
  "release-promote.yml marketplace id-token": "publishes the extension with no stored token",
  "release.yml test packages": "covers `dev-image` of the called `ci.yml`, which a release skips",
  "release.yml build id-token": "signs the attestations, in the `attest` job of `build.yml`",
  "release.yml build attestations": "stores the attestations, in the `attest` job of `build.yml`",
  "release.yml publish contents": "pushes the release commit and its tag, and drafts the release",
  "release.yml publish id-token": "signs the attestation of `SHA256SUMS`",
  "release.yml publish attestations": "stores the attestation of `SHA256SUMS`",
  "release.yml docker packages": "pushes the released images",
  "release.yml docker id-token": "signs the attestation of each image",
  "release.yml docker attestations": "stores the attestation of each image",
};

/** The jobs of a called workflow that take their caller's permissions and declare none. */
const INHERITS = new Set(["build.yml attest", "image.yml docker"]);

const TRIGGERS = new Set(["push", "pull_request", "schedule", "workflow_dispatch", "workflow_call", "release"]);

/** What an expression inside a script may read: values this repository or the runner writes. */
const IN_SCRIPT = /^(?:matrix\.[\w-]+|runner\.\w+|github\.workspace|format\()$/;

const NPM = "https://registry.npmjs.org/";
const CRATES = "registry+https://github.com/rust-lang/crates.io-index";
const DIGEST = /@sha256:[0-9a-f]{64}$/;

type Permissions = Record<string, string> | string | null | undefined;

interface Step {
  name?: string;
  uses?: string;
  run?: string;
  if?: string | boolean;
  with?: Record<string, unknown>;
}

interface Workflow {
  on?: Record<string, unknown> | string[] | string;
  permissions?: Permissions;
  jobs?: Record<string, { uses?: string; permissions?: Permissions; steps?: Step[] }>;
}

/** The commands of a script: no comments, and a line that ends in `\` joined with the next one. */
const commands = (script: string): string[] =>
  script
    .replace(/\\\r?\n/g, " ")
    .split(/\r?\n|&&|\|\||;/)
    .map((l) => l.trim())
    .filter((l) => l !== "" && !l.startsWith("#"));

/** What is wrong with the script of one step. */
function scriptProblems(script: string): string[] {
  const out: string[] = [];
  for (const [text, inside] of script.matchAll(/\$\{\{(.*?)\}\}/gs)) {
    const bare = inside!.replace(/'(?:[^']|'')*'/g, "");
    const foreign = [...bare.matchAll(/[A-Za-z_][\w-]*(?:\.[\w*-]+|\[[^\]]*\]|\()*/g)].map((m) => m[0]).filter((name) => !IN_SCRIPT.test(name));
    if (foreign.length > 0) out.push(`has \`${text}\` inside its script. Give the value to the script through \`env:\`.`);
  }
  const all = commands(script);
  for (const c of all) {
    if (/\bcargo\s+(?:\+\S+\s+)?fetch\b/.test(c) && !/--locked\b/.test(c)) out.push(`runs \`${c}\` without \`--locked\`.`);
    if (/\bcargo\s+(?:\+\S+\s+)?install\b/.test(c) && !(/--locked\b/.test(c) && /--version[ =]\S+|\binstall\b.*\s[\w-]+@\d/.test(c))) out.push(`runs \`${c}\` without \`--locked\` and a version.`);
    if (/\bbun\s+(?:install|i|add)\b/.test(c) && !/--frozen-lockfile\b/.test(c)) out.push(`runs \`${c}\` without \`--frozen-lockfile\`.`);
    if (/\bnpm\s+(?!ci\b|run\b)\S/.test(c) || /\b(?:npx|bunx|bun\s+x|pnpm|yarn|pipx?|uvx?|gem|go)\s+\S/.test(c)) out.push(`runs \`${c}\`, which reads no lockfile of the repository.`);
  }
  if (all.some((c) => /\b(?:curl|wget)\b/.test(c)) && !all.some((c) => /\b(?:sha256sum|shasum)\b/.test(c))) out.push("downloads a file and compares no checksum.");
  return out;
}

/** What is wrong with one step's `uses:` and what it gives the action. */
function actionProblems(step: Step): string[] {
  const uses = step.uses!;
  if (uses.startsWith("./")) return [];
  const out: string[] = [];
  if (!/@[0-9a-f]{40}$/.test(uses) && !(uses.startsWith("docker://") && DIGEST.test(uses))) out.push(`uses \`${uses}\`, which is no full commit id.`);
  const given = (key: string) => String(step.with?.[key] ?? "").trim();
  const image = (what: string, at: string) => {
    if (!DIGEST.test(at)) out.push(`starts ${what} with no digest.`);
  };
  if (uses.startsWith("docker/setup-qemu-action@")) image("the emulator image", given("image"));
  if (uses.startsWith("docker/setup-buildx-action@") && given("driver") !== "docker") image("the builder image", given("driver-opts"));
  if (uses.startsWith("docker/build-push-action@") && !["", "false"].includes(given("sbom"))) image("the image that lists the packages", given("sbom"));
  if (given("script") !== "") out.push(...scriptProblems(given("script")));
  return out;
}

/** What is wrong with one workflow, and each write permission it grants. */
export function workflowProblems(file: string, text: string): { problems: string[]; writes: string[] } {
  const wf = Bun.YAML.parse(text) as Workflow;
  const problems: string[] = [];
  const writes: string[] = [];
  const say = (at: string, what: string) => problems.push(`${file}: ${at} ${what}`);

  const triggers = typeof wf.on === "string" ? [wf.on] : Array.isArray(wf.on) ? wf.on : Object.keys(wf.on ?? {});
  if (triggers.length === 0) say("the workflow", "has no trigger that this check can read.");
  for (const t of triggers) if (!TRIGGERS.has(t)) say(`the trigger \`${t}\``, "is not on the list.");
  const onlyCalled = triggers.length > 0 && triggers.every((t) => t === "workflow_call");

  const grants = (at: string, granted: Permissions, listed: boolean) => {
    if (typeof granted === "string") return say(at, `has the permissions \`${granted}\`. Name each one.`);
    for (const [scope, level] of Object.entries(granted ?? {})) {
      if (level !== "write") continue;
      const key = `${file} ${at} ${scope}`;
      writes.push(key);
      if (!listed || !Object.hasOwn(WRITES, key)) say(at, `has the permission \`${scope}: write\`, which is not on the list.`);
    }
  };
  if (wf.permissions === undefined || wf.permissions === null) {
    if (!onlyCalled) say("the workflow", "has no top-level `permissions`, so its jobs get the repository's default.");
  } else grants("the workflow", wf.permissions, false);

  for (const [name, job] of Object.entries(wf.jobs ?? {})) {
    grants(name, job.permissions, true);
    if (onlyCalled && job.permissions === undefined && !INHERITS.has(`${file} ${name}`)) say(name, "takes every permission of its caller. Give it `permissions`.");
    if (job.uses !== undefined) {
      if (!job.uses.startsWith("./")) problems.push(...actionProblems({ uses: job.uses }).map((p) => `${file}: ${name} ${p}`));
      if (job.permissions === undefined) say(name, "calls a workflow and names no `permissions` for it.");
    }
    for (const [i, step] of (job.steps ?? []).entries()) {
      const at = `${name}, step \`${step.name ?? step.uses ?? i + 1}\`,`;
      if (step.uses !== undefined) for (const p of actionProblems(step)) say(at, p);
      if (step.run !== undefined) for (const p of scriptProblems(String(step.run))) say(at, p);
      const caches = /^(?:Swatinem\/rust-cache|actions\/cache)(?:\/|@)/.test(step.uses ?? "");
      if (caches && file === "build.yml" && step.if !== "inputs.version == ''") say(at, "restores a cache in a release. Give it `if: inputs.version == ''`.");
      if (caches && /^(?:image|release)/.test(file)) say(at, "restores a cache in a release.");
    }
  }
  return { problems, writes };
}

/** What is wrong with a `Cargo.lock`. A package with no source is a folder of this repository. */
export function cargoLockProblems(file: string, text: string): string[] {
  const { package: packages = [] } = Bun.TOML.parse(text) as { package?: { name: string; version: string; source?: string; checksum?: string }[] };
  return packages.flatMap((p) => {
    if (p.source === undefined) return [];
    if (p.source !== CRATES) return [`${file}: ${p.name} ${p.version} is from \`${p.source}\` and not from crates.io.`];
    return /^[0-9a-f]{64}$/.test(p.checksum ?? "") ? [] : [`${file}: ${p.name} ${p.version} has no checksum.`];
  });
}

/** What is wrong with a `package-lock.json`. A linked package is a folder of this repository. */
export function npmLockProblems(file: string, text: string): string[] {
  const { packages } = JSON.parse(text) as { packages?: Record<string, { link?: boolean; resolved?: string; integrity?: string; inBundle?: boolean }> };
  if (packages === undefined) return [`${file}: has no list of packages that this check can read.`];
  return Object.entries(packages).flatMap(([path, p]) => {
    if (!path.includes("node_modules/") || p.link === true || p.inBundle === true) return [];
    if (!p.resolved?.startsWith(NPM)) return [`${file}: ${path} is from \`${p.resolved}\` and not from the npm registry.`];
    return p.integrity?.startsWith("sha512-") ? [] : [`${file}: ${path} has no sha512 hash.`];
  });
}

/** What is wrong with a `bun.lock`. A registry package's row is its name, its address, its needs and its hash. */
export function bunLockProblems(file: string, text: string): string[] {
  const { packages = {} } = Bun.JSONC.parse(text) as { packages?: Record<string, unknown[]> };
  return Object.entries(packages).flatMap(([name, row]) => {
    if (/@workspace:/.test(String(row[0]))) return [];
    if (row.length !== 4 || !(row[1] === "" || String(row[1]).startsWith(NPM))) return [`${file}: ${name} is not from the npm registry.`];
    return String(row[3]).startsWith("sha512-") ? [] : [`${file}: ${name} has no sha512 hash.`];
  });
}

/** What is wrong with the file of the published images. */
export function dockerfileProblems(file: string, text: string): string[] {
  const out: string[] = [];
  const stages = new Set<string>(["scratch"]);
  if (/^#\s*syntax\s*=/im.test(text) && !/^#\s*syntax\s*=\s*\S+@sha256:[0-9a-f]{64}\s*$/im.test(text)) out.push(`${file}: the \`syntax\` line names an image with no digest.`);
  const lines = text.replace(/^\s*#.*$/gm, "").replace(/\\\r?\n/g, " ").split(/\r?\n/);
  for (const line of lines.map((l) => l.trim())) {
    const from = /^FROM\s+(?:--\S+\s+)*(\S+)(?:\s+AS\s+(\S+))?/i.exec(line);
    if (from) {
      if (!stages.has(from[1]!.toLowerCase()) && !DIGEST.test(from[1]!)) out.push(`${file}: the base \`${from[1]}\` has no digest.`);
      if (from[2]) stages.add(from[2].toLowerCase());
    }
    const copied = /^(?:COPY|ADD)\s.*?--from=(\S+)/i.exec(line)?.[1];
    if (copied && !stages.has(copied.toLowerCase()) && !DIGEST.test(copied)) out.push(`${file}: a file is copied from \`${copied}\`, which has no digest.`);
    if (/^ADD\s/i.test(line)) out.push(`${file}: \`ADD\` may download. Use \`COPY\`.`);
    if (/^RUN\s/i.test(line) && /\b(?:curl|wget|apt|apt-get|apk|pip|npm|git)\s/.test(line)) out.push(`${file}: \`${line}\` downloads parts that nothing pins.`);
  }
  return out;
}

/** What is wrong with the `files` of the extension's manifest. Only the profile viewer, which one script
 *  copies from its locked package, is a whole folder. */
export function extensionProblems(file: string, text: string): string[] {
  const { files } = JSON.parse(text) as { files?: string[] };
  if (files === undefined || files.length === 0) return [`${file}: has no \`files\`, so every file of the folder is packed.`];
  return files
    .filter((f) => f !== "out/speedscope/**" && !/^(?:[\w-]+\/)*[\w-]+\.\w+$/.test(f) && !/^(?:data|media|schemas|syntaxes|themes)\/\*\.\w+$/.test(f) && f !== "LICENSE")
    .map((f) => `${file}: \`files\` has the pattern \`${f}\`. Name the file, or one kind of file in a folder of data.`);
}

/** What is wrong with the tree's files, and each write permission of its workflows. */
export function check(paths: readonly string[], read: (path: string) => string): { problems: string[]; writes: string[] } {
  const problems: string[] = [];
  const writes: string[] = [];
  for (const path of paths) {
    const name = basename(path);
    if (/^\.github\/workflows\/[^/]+\.ya?ml$/.test(path)) {
      const found = workflowProblems(name, read(path));
      problems.push(...found.problems);
      writes.push(...found.writes);
    } else if (name === "Cargo.lock") problems.push(...cargoLockProblems(path, read(path)));
    else if (name === "package-lock.json") problems.push(...npmLockProblems(path, read(path)));
    else if (name === "bun.lock") problems.push(...bunLockProblems(path, read(path)));
    else if (path === "docker/Dockerfile") problems.push(...dockerfileProblems(path, read(path)));
    else if (path === "editors/vscode/package.json") problems.push(...extensionProblems(path, read(path)));
  }
  for (const key of Object.keys(WRITES)) if (!writes.includes(key)) problems.push(`the list has \`${key}\`, and no job has that permission.`);
  return { problems, writes };
}

export async function run(args: string[]): Promise<number> {
  if (args.includes("-h") || args.includes("--help")) {
    console.log([USAGE, "", summary].join("\n"));
    return 0;
  }
  const unknown = args.find((a) => a !== "--check");
  if (unknown !== undefined) {
    console.error(`${USAGE}\nnv pinned: error: unknown argument ${unknown}`);
    return 2;
  }
  const { problems, writes } = check(await tracked(), (path) => readFileSync(abs(path), "utf8"));
  if (!args.includes("--check")) {
    for (const key of writes) console.log(`${key}: ${WRITES[key] ?? "not on the list"}`);
    return 0;
  }
  if (problems.length > 0) {
    console.error(problems.join("\n"));
    console.error(`\npinned: ${problems.length} problem(s)`);
    return 1;
  }
  console.log("pinned: the workflows, the lockfiles and the container file name only pinned parts");
  return 0;
}
