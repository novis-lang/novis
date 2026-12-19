// `bun nv viewer`: the debug viewer's two committed files, built from `viewer/` (`viewer/build.ts`).
//
//     bun nv viewer                  build viewer/dist/viewer.js and viewer/dist/viewer.css
//     bun nv viewer --check          rebuild in memory; exit 1 when a committed file differs, when the
//                                    palette differs from the website's, or the CSS has an @font-face
//     bun nv viewer --verify         the viewer's types, the --check, then its unit tests
//     bun nv viewer --dev            serve the source on 127.0.0.1:8138, rebuilt and reloaded on each
//                                    save, with every /api/ request passed to a running `nvs debug`
//     bun nv viewer --dev --port <n> --debug <url>
//     bun nv viewer --demo           serve the demo shop with weeks of recorded requests, and open
//                                    the viewer on them (`viewer/demo/README.md`)
//     bun nv viewer --demo --weeks <n> --no-open
//
// The two files are committed, the way `THIRD-PARTY-LICENSES.txt` is, and `nvs-cli` embeds them with
// `include_bytes!` (`crates/nvs-cli/src/viewer.rs`), so a Rust build never runs Bun. `--check` is what
// keeps the committed bytes the build of the committed source, and `nv verify`'s `viewer` step runs
// `--verify` when a file under `viewer/` changed. `--check` also holds the viewer to the website's look:
// the seven `--nv-*` palette colours of `viewer/src/styles/tokens.css` must equal those of
// `website/src/styles/custom.css`, so a re-tint of the website reaches the viewer, and the built
// stylesheet has no `@font-face`, because the viewer draws with the system's fonts and ships none
// (`rule:testing/the-viewer-wears-the-websites-palette`). A build is minified with no source map, so it names
// no path of the machine that built it, and two builds of one tree give the same bytes
// (`test/viewer.test.ts`).
//
// `--dev` serves the page the way `nvs debug` does: one `#app` element, `/viewer.js` and
// `/viewer.css`. The bundle there is not minified, and a change under `viewer/src/` rebuilds it and
// reloads every open tab through a server-sent event. A path under `/api/` goes to the `nvs debug`
// named by `--debug`, the service's fixed default when it is not given, with `Origin` rewritten to the
// service's own. Any other path is the page, so a link to a request opens in the dev server too.
//
// `--demo` copies `viewer/demo/app/` to `.cache/nv-demo/`, which each run deletes first, and has the
// `debug_demo` example of `nvs-cli` write weeks of history for it into the copy's data folder. It then
// serves the copy with the newest built `nvs` in development with `[debug] store` on, so the server
// starts `nvs debug`, which reads the history. A second `debug_demo --follow` writes one request
// every few seconds while it runs. Ctrl+C stops all of it. `viewer/demo/README.md` is the home.
// Both programs run from copies in `.cache/nv-demo/bin/`, never from `target/`: Windows cannot replace
// a running program's file, so a demo running `target/debug/nvs.exe` made every `cargo build` fail
// until it stopped. The copies cost about 170 MB of disk while the demo's folder exists.

import { copyFileSync, cpSync, existsSync, mkdirSync, readdirSync, readFileSync, rmSync, watch, writeFileSync } from "node:fs";
import { basename, join, relative } from "node:path";
import { build, DIST, VIEWER, type Bundle } from "../../../viewer/build.ts";
import { newestNvs } from "../lib/nvs-binary.ts";
import { passthrough, run as runProc } from "../lib/proc.ts";
import { CACHE, ROOT } from "../lib/paths.ts";
import { viewerLink } from "../lib/shoot.ts";

export const summary = "build the debug viewer into viewer/dist/, --check it is current, --dev serve it, or --demo open it on weeks of demo data";

/** Where `nvs debug` listens when `[debug] listen` and `--listen` are both unset. */
const DEBUG_DEFAULT = "http://127.0.0.1:8137";
/** The dev server's port: the one after the service's. */
const DEV_PORT = 8138;

const USAGE = `usage: bun nv viewer [--check | --verify | --dev [--port <n>] [--debug <url>] | --demo [--weeks <n>] [--no-open]]`;

export async function run(args: string[]): Promise<number> {
  if (args.includes("-h") || args.includes("--help")) {
    console.log(`${summary}\n${USAGE}`);
    return 0;
  }
  const mode = args[0];
  if (mode === undefined) return write();
  if (mode === "--check" && args.length === 1) return check();
  if (mode === "--verify" && args.length === 1) return verify();
  if (mode === "--dev") {
    const port = flag(args, "--port");
    const debug = flag(args, "--debug");
    if (port === null || debug === null) return usage();
    return dev(port === undefined ? DEV_PORT : Number(port), debug ?? DEBUG_DEFAULT);
  }
  if (mode === "--demo") {
    const weeks = flag(args, "--weeks");
    const known = new Set(["--demo", "--weeks", "--no-open", weeks]);
    if (weeks === null || args.some((a) => !known.has(a))) return usage();
    return demo(weeks ?? "3", !args.includes("--no-open"));
  }
  return usage();
}

function usage(): number {
  console.error(USAGE);
  return 2;
}

/** The value after `name`: `undefined` when absent, `null` when it has no value. */
function flag(args: string[], name: string): string | undefined | null {
  const i = args.indexOf(name);
  if (i < 0) return undefined;
  return args[i + 1] ?? null;
}

const shown = (p: string) => relative(ROOT, p).replace(/\\/g, "/");

async function write(): Promise<number> {
  const bundle = await build();
  mkdirSync(DIST, { recursive: true });
  for (const [name, bytes] of Object.entries(bundle)) writeFileSync(join(DIST, name), bytes);
  console.log(`nv viewer: wrote ${Object.entries(bundle).map(([n, b]) => `${shown(join(DIST, n))} (${b.length} bytes)`).join(" and ")}`);
  return 0;
}

/** The names under `dist/` whose committed bytes are not `bundle`'s. */
export function stale(bundle: Bundle, dist = DIST): string[] {
  return Object.entries(bundle)
    .filter(([name, bytes]) => {
      const path = join(dist, name);
      return !existsSync(path) || !Buffer.from(bytes).equals(readFileSync(path));
    })
    .map(([name]) => name);
}

/** The seven colours of the website's palette and the viewer's copy of them. */
export const WEBSITE_CSS = join(ROOT, "website", "src", "styles", "custom.css");
export const TOKENS_CSS = join(VIEWER, "src", "styles", "tokens.css");
const PALETTE = ["crimson", "orange", "gold", "blue", "ink", "fog", "ground"] as const;

/** The value of each `--nv-<colour>` palette variable, from its first declaration in `css`, which is
 *  the sRGB block. A colour the file does not declare is missing from the result. */
export function palette(css: string): Record<string, string> {
  const found: Record<string, string> = {};
  for (const name of PALETTE) {
    const m = new RegExp(`--nv-${name}:\\s*([^;]+);`).exec(css);
    if (m) found[name] = m[1]!.trim().toLowerCase();
  }
  return found;
}

/** What differs between the website's palette and the viewer's copy, one line per colour. */
export function paletteDrift(website: string, viewer: string): string[] {
  const a = palette(website);
  const b = palette(viewer);
  return PALETTE.filter((name) => a[name] === undefined || a[name] !== b[name]).map(
    (name) => `--nv-${name}: the website has ${a[name] ?? "nothing"}, the viewer has ${b[name] ?? "nothing"}`,
  );
}

/** True when a built stylesheet declares a font face, which the viewer never ships. */
export function hasFontFace(css: string): boolean {
  return /@font-face/i.test(css);
}

async function check(): Promise<number> {
  const bundle = await build();
  let code = 0;
  const drift = paletteDrift(readFileSync(WEBSITE_CSS, "utf8"), readFileSync(TOKENS_CSS, "utf8"));
  for (const line of drift) console.log(`nv viewer: ${shown(TOKENS_CSS)} ${line} -- copy the website's value`);
  if (drift.length) code = 1;
  if (hasFontFace(new TextDecoder().decode(bundle["viewer.css"]))) {
    console.log("nv viewer: the built stylesheet has an @font-face rule -- the viewer draws with the system's fonts and ships none");
    code = 1;
  }
  const bad = stale(bundle);
  if (bad.length === 0) {
    if (code === 0) console.log("nv viewer: viewer/dist/ is the build of viewer/src/, and its palette is the website's");
    return code;
  }
  console.log(`nv viewer: ${bad.map((n) => shown(join(DIST, n))).join(" and ")} differ(s) from a rebuild -- run \`bun nv viewer\` and commit the result`);
  return 1;
}

/** The unit tests under `viewer/test/`: every `*.test.ts` that is not a browser test. */
function unitTests(): string[] {
  const dir = join(VIEWER, "test");
  if (!existsSync(dir)) return [];
  return readdirSync(dir)
    .filter((f) => f.endsWith(".test.ts") && !f.endsWith(".browser.test.ts"))
    .map((f) => join(dir, f));
}

async function verify(): Promise<number> {
  const tsc = await passthrough(
    [process.execPath, join(ROOT, "node_modules", "typescript", "bin", "tsc"), "--noEmit", "-p", join(VIEWER, "tsconfig.json")],
    { timeoutMs: 5 * 60 * 1000 },
  );
  if (tsc !== 0) {
    console.log(`nv viewer: tsc failed with exit ${tsc}`);
    return 1;
  }
  console.log("nv viewer: the types check");
  if ((await check()) !== 0) return 1;
  const tests = unitTests();
  if (tests.length === 0) {
    console.log("nv viewer: no unit tests under viewer/test/");
    return 0;
  }
  const code = await passthrough([process.execPath, "test", ...tests], { timeoutMs: 5 * 60 * 1000 });
  if (code !== 0) {
    console.log(`nv viewer: bun test failed with exit ${code}`);
    return 1;
  }
  console.log(`nv viewer: ${tests.length} unit test file(s) pass`);
  return 0;
}

/** The page `--dev` serves, the page `nvs debug` serves with a reload hook added. */
const DEV_PAGE = `<!doctype html>
<html lang="en">
<head><meta charset="utf-8"><title>Novis debug (dev)</title><link rel="stylesheet" href="/viewer.css"></head>
<body><div id="app"></div><script type="module" src="/viewer.js"></script>
<script>new EventSource("/__reload").onmessage = () => location.reload();</script></body>
</html>
`;

async function dev(port: number, debug: string): Promise<number> {
  if (!Number.isInteger(port) || port <= 0 || port > 65535) return usage();
  let bundle: Promise<Bundle> | null = null;
  const current = () => (bundle ??= build(false));
  const tabs = new Set<ReadableStreamDefaultController<string>>();
  watch(join(VIEWER, "src"), { recursive: true }, () => {
    bundle = null;
    for (const tab of tabs) tab.enqueue("data: reload\n\n");
  });
  const server = Bun.serve({
    hostname: "127.0.0.1",
    port,
    idleTimeout: 0,
    async fetch(req) {
      const url = new URL(req.url);
      if (url.pathname.startsWith("/api/")) {
        const headers = new Headers(req.headers);
        headers.delete("host");
        // The service admits only its own origin, and this server is a stand-in for its page.
        if (headers.has("origin")) headers.set("origin", new URL(debug).origin);
        try {
          return await fetch(new URL(url.pathname + url.search, debug), { method: req.method, headers, body: req.body, redirect: "manual" });
        } catch (e) {
          return new Response(`nv viewer: no \`nvs debug\` answers at ${debug} (${e}) -- start it, or pass --debug <url>\n`, { status: 502 });
        }
      }
      if (url.pathname === "/__reload") {
        let mine: ReadableStreamDefaultController<string>;
        const body = new ReadableStream<string>({
          start: (c) => void tabs.add((mine = c)),
          cancel: () => void tabs.delete(mine),
        });
        return new Response(body, { headers: { "content-type": "text/event-stream", "cache-control": "no-store" } });
      }
      const files: Record<string, [keyof Bundle, string]> = {
        "/viewer.js": ["viewer.js", "text/javascript; charset=utf-8"],
        "/viewer.css": ["viewer.css", "text/css; charset=utf-8"],
      };
      const file = files[url.pathname];
      if (file) {
        try {
          return new Response((await current())[file[0]], { headers: { "content-type": file[1], "cache-control": "no-store" } });
        } catch (e) {
          bundle = null;
          return new Response(String(e), { status: 500 });
        }
      }
      return new Response(DEV_PAGE, { headers: { "content-type": "text/html; charset=utf-8" } });
    },
  });
  console.log(`nv viewer: serving viewer/src/ at http://127.0.0.1:${server.port}/, with /api/ passed to ${debug}, until stopped`);
  return new Promise<number>(() => {});
}

/** The demo app, its run's folder, and the configuration the run adds after the app's own. */
const DEMO_APP = join(VIEWER, "demo", "app");
const DEMO_DIR = join(CACHE, "nv-demo");
const demoToml = (weeks: number) =>
  `[mode]\ndefault = "development"\n\n[debug]\nstore = true\nlisten = "127.0.0.1:0"\n# The history reaches back ${weeks} weeks, so the records are kept a day longer.\nindex_age = "${weeks * 7 + 1}d"\n`;
/** How long the demo may run: 24 days, under the largest timer a JavaScript runtime keeps (2^31 ms). */
const DEMO_MAX_MS = 24 * 24 * 60 * 60 * 1000;

/** Opens `url` in the system's browser, and says so when it cannot. */
function openBrowser(url: string): void {
  const argv = process.platform === "win32" ? ["rundll32", "url.dll,FileProtocolHandler", url] : [process.platform === "darwin" ? "open" : "xdg-open", url];
  try {
    Bun.spawn(argv, { stdin: "ignore", stdout: "ignore", stderr: "ignore" });
  } catch {
    console.log(`nv viewer: cannot open a browser here; open the link above by hand`);
  }
}

async function demo(weeksText: string, open: boolean): Promise<number> {
  const weeks = Number(weeksText);
  if (!Number.isInteger(weeks) || weeks < 1 || weeks > 12) {
    console.error("nv viewer: --weeks takes a number from 1 to 12");
    return 2;
  }
  const built = newestNvs();
  if (!built) {
    console.error("nv viewer: no `nvs` is built: run `cargo build`");
    return 1;
  }
  console.log(`nv viewer: building the demo's history writer (cargo build --example debug_demo)`);
  if ((await passthrough(["cargo", "build", "--quiet", "--example", "debug_demo"], { timeoutMs: 20 * 60_000 })) !== 0) return 1;
  const builtWriter = join(ROOT, "target", "debug", "examples", process.platform === "win32" ? "debug_demo.exe" : "debug_demo");

  // Each run starts from an empty folder, so the history is always the weeks before now.
  rmSync(DEMO_DIR, { recursive: true, force: true, maxRetries: 20, retryDelay: 250 });
  const app = join(DEMO_DIR, "app");
  const data = join(DEMO_DIR, "data");
  const bin = join(DEMO_DIR, "bin");
  mkdirSync(bin, { recursive: true });
  // `nvs serve` starts `nvs debug` from its own path, so the copy is what both run.
  const nvs = join(bin, basename(built));
  const writer = join(bin, basename(builtWriter));
  copyFileSync(built, nvs);
  copyFileSync(builtWriter, writer);
  cpSync(DEMO_APP, app, { recursive: true, filter: (p) => !/\.sqlite(-\w+)?$/.test(p) });
  writeFileSync(join(DEMO_DIR, "demo.toml"), demoToml(weeks));
  if ((await passthrough([writer, "--app", app, "--data", data, "--weeks", String(weeks)], { timeoutMs: 10 * 60_000 })) !== 0) return 1;

  const stop = new AbortController();
  const onInterrupt = () => stop.abort();
  process.on("SIGINT", onInterrupt);
  const forever = { timeoutMs: DEMO_MAX_MS, hang: false as const, signal: stop.signal, env: { NOVIS_NO_INIT: "1" } };
  let shown = false;
  const configs = ["--config", "nvs.toml", "--config", join(DEMO_DIR, "demo.toml")];
  const announce = (link: string, origin: string) => {
    console.log(
      `\nnv viewer: the demo runs until Ctrl+C. It uses a copy of ${relative(ROOT, built).replace(/\\/g, "/")}.\n` +
        `  viewer:  ${link}\n` +
        `  shop:    http://127.0.0.1:8150/  (requests you make here are recorded too)\n` +
        `  viewer source, reloaded on save:  bun nv viewer --dev --debug ${origin}\n`,
    );
    if (open) openBrowser(link);
  };
  const served = runProc([nvs, "--data", data, "serve", "public/index.nvs", ...configs], {
    ...forever,
    cwd: app,
    onLine: (line) => {
      console.log(line);
      const bare = /the debug viewer is at (http:\/\/\S+)/.exec(line)?.[1];
      if (!bare || shown) return;
      shown = true;
      const { host, origin } = new URL(bare);
      // The line has no token on loopback, so the link that signs the browser in is read apart.
      viewerLink(nvs, data, configs, app, host).then(
        (link) => announce(link, origin),
        (err: Error) => console.error(`nv viewer: ${err.message}`),
      );
    },
  });
  const follower = runProc([writer, "--app", app, "--data", data, "--follow"], { ...forever });
  const result = await served;
  stop.abort();
  await follower;
  process.off("SIGINT", onInterrupt);
  if (!shown) {
    console.error(`nv viewer: \`nvs serve\` stopped before the viewer started (exit ${result.code}):\n${result.stderr.trim()}`);
    return 1;
  }
  return 0;
}
