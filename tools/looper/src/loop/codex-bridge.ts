// The process the loop runs for a Codex session: `codex app-server` behind Claude's stream-json. The
// loop writes Claude's stdin lines to it and reads Claude's stream lines from it, so the session, the
// budgets, the controls and the UI are the same for both agents. `codex.ts` is its command line, and
// `codex-stream.ts` is how each event reads.
//
// # A session
//
// 1. It starts the app server with the guard as a session hook, and reads the hook's hash back.
// 2. It starts a thread, or resumes the one `--resume` names, and prints the `init` line.
// 3. A user line starts a turn. A user line that comes while a turn runs is steered into that turn, and
//    starts the next one when the turn ended first.
// 4. An interrupt stops the turn. The user lines behind it start the next turn once Codex says the
//    stopped one has ended.
// 5. When stdin closes and no turn runs or waits, the server's stdin is closed and the bridge exits: 0
//    when the last turn completed, and 1 otherwise.
//
// # What the thread is started with
//
// - **The guard is trusted for this process alone.** Codex runs a hook only when its hash is trusted.
//   The bridge wrote the hook itself, so it passes the hash with the thread. The user's own Codex
//   settings never change. A session whose guard Codex does not list never starts, and one whose guard
//   fails or is passed over ends at once (`GuardWatch`).
// - **`permission_mode` picks the sandbox** (`POLICY`). `auto` writes in the tree without asking, and
//   Codex's own reviewer judges what reaches past it. No mode ever waits for a person.
// - **Windows needs a sandbox of some kind.** Without one Codex turns `workspace-write` into read-only
//   and has every command reviewed. So a user who chose none gets `unelevated`, which needs no
//   administrator. A thread that comes back read-only all the same is refused.
// - **The repository's git folder and the project's `.looper/` are writable,** because a session commits
//   its work, records its jobs and writes its status line. Codex would keep the first read-only, and a
//   side loop's tree holds neither.
// - **The sandbox keeps the network open,** as a Claude session has it. Closed, it also cuts a command off
//   from looper's service, so a build would run without a heavy slot, and each download would need a
//   review. What it costs is that no one judges what a command sends.
// - **The user's MCP servers, apps and plugins are off,** as `--strict-mcp-config` has it for Claude.
//
// `CLAUDE_PID` names this process and the guard's rewrite sets `CLAUDE_CODE_SESSION_ID`, which are the
// kit's names for a session whichever agent runs it. So claims, jobs and verify runs name a Codex
// session as they name any other.
//
// # The bounds it keeps
//
// - One stdin line of at most `MAX_LINE` bytes. At most `QUEUE_MAX` user lines wait for a turn, and one
//   past that is dropped and said so on stderr.
// - The last `JUDGED_MAX` calls the guard judged that have not started. A refused call never starts.
// - The stream's bounds are `codex-stream.ts`'s, and the server's are `codex-rpc.ts`'s.

import { delimiter, dirname, resolve } from "node:path";
import { MAX_LINE, record, str } from "./adapter.ts";
import { AppServer, codexWords } from "./codex-rpc.ts";
import { type Line, rateLimitLine, SKIPPED, spent, Translator } from "./codex-stream.ts";
import { Lines } from "./session.ts";

/** The most user lines that wait for a turn. */
export const QUEUE_MAX = 64;
/** The most calls judged and not yet started that the guard's watch remembers. */
export const JUDGED_MAX = 256;
/** How long the server may take to end once its stdin is closed, in ms. */
const CLOSE_WAIT = 5_000;
/** How much of `AGENTS.md` Codex reads, in bytes. Its own default cuts a long one. */
const DOC_BYTES = 256 * 1024;

const MAIN = resolve(import.meta.dir, "..", "..", "main.ts");

/** What a thread may do without asking, by `[agent] permission_mode`. Any other mode is `auto`. */
const POLICY: Record<string, { sandbox: string; approvalPolicy: string }> = {
  auto: { sandbox: "workspace-write", approvalPolicy: "on-request" },
  acceptEdits: { sandbox: "workspace-write", approvalPolicy: "never" },
  dontAsk: { sandbox: "workspace-write", approvalPolicy: "never" },
  plan: { sandbox: "read-only", approvalPolicy: "never" },
  bypassPermissions: { sandbox: "danger-full-access", approvalPolicy: "never" },
};

/** What a Codex session is told besides the project's docs, which name Claude Code's tools. */
export const INSTRUCTIONS = `You run in an unattended loop, and no person reads along or answers.

The project's docs name the tools of another agent. Read them as yours:
- \`Bash\` is your shell tool. A hook runs every command in Git Bash, whatever shell your environment names, so leave the tool's \`shell\` option unset. Write bash: \`&&\`, \`$VAR\`, forward slashes. Never write PowerShell.
- \`Write\` and \`Edit\` are \`apply_patch\`. Read, Grep and Glob are shell commands, such as \`sed -n\`, \`git grep\` and \`git ls-files\`.
- \`run_in_background\`, \`Monitor\` and "end your turn to wait" do not exist for you. Start a long command and keep waiting on its session with a long wait until it exits. Never end your turn while a command still runs: the session ends with the turn, and the command is killed.
- \`Explore\` and \`reader\` are subagents you spawn yourself, when you have a tool for that. Otherwise do the reading yourself.

A command refused with \`looper guard:\` broke a rule of the project. Do what the reason says, and never work around it.`;

/** The bridge's options, as `codex.ts` writes them. */
export interface Options {
  program: string;
  model: string;
  mode: string;
  effort?: string;
  resume?: string;
  /** The project root that holds the loop's folder. */
  root?: string;
}

export function options(argv: readonly string[]): Options {
  const o: Options = { program: "codex", model: "", mode: "auto" };
  for (let i = 0; i + 1 < argv.length; i += 2) {
    const value = argv[i + 1] as string;
    if (argv[i] === "--program") o.program = value;
    else if (argv[i] === "--model") o.model = value;
    else if (argv[i] === "--permission-mode") o.mode = value;
    else if (argv[i] === "--effort") o.effort = value;
    else if (argv[i] === "--resume") o.resume = value;
    else if (argv[i] === "--root") o.root = value;
    else throw new Error(`the bridge takes no ${argv[i]}`);
  }
  return o;
}

/** The variables the guard's hook command names its program by, so no path is quoted on the way to the shell. */
const GUARD_ENV = { LOOPER_GUARD_BUN: process.execPath, LOOPER_GUARD_MAIN: MAIN };

/** The guard's hook command. Codex runs a hook in Windows PowerShell on Windows, which gives a program's exit code only when asked. */
function guardCommand(): string {
  if (process.platform === "win32") return "& $env:LOOPER_GUARD_BUN $env:LOOPER_GUARD_MAIN guard --codex; exit $LASTEXITCODE";
  return '"$LOOPER_GUARD_BUN" "$LOOPER_GUARD_MAIN" guard --codex';
}

/**
 * Follows whether the guard judges each command. `note` gives why the session must end, or null: the
 * guard's hook failed, or a command started with no run of it before. Codex goes on in both cases.
 */
export class GuardWatch {
  private judged = new Set<string>();

  note(method: string, params: Record<string, unknown>): string | null {
    const run = record(params.run);
    if (method === "hook/completed" && run.source === "sessionFlags") {
      if (run.status !== "completed" && run.status !== "blocked") {
        const said = (Array.isArray(run.entries) ? run.entries : []).map((e) => str(record(e).text)).join(" ");
        return `the guard's hook ${str(run.status)}, so the session ends: ${said}`;
      }
      // The run's id ends with the id of the call it judged.
      this.judged.add(str(run.id).split(":").at(-1) ?? "");
      if (this.judged.size > JUDGED_MAX) this.judged.delete(this.judged.values().next().value as string);
    }
    const item = record(params.item);
    if (method === "item/started" && item.type === "commandExecution" && item.source !== "unifiedExecInteraction" && !this.judged.delete(str(item.id))) {
      return "a command started that the guard did not judge, so the session ends";
    }
    if (method === "turn/completed") this.judged.clear();
    return null;
  }
}

/** The folders besides the tree a session writes to: its git folders, and the `.looper/` of the project at `root`. */
function writable(cwd: string, root: string | undefined): string[] {
  const git = Bun.spawnSync(["git", "rev-parse", "--path-format=absolute", "--git-dir", "--git-common-dir"], { cwd, stdin: "ignore", stdout: "pipe", stderr: "ignore" });
  const dirs = git.exitCode === 0 ? git.stdout.toString().split(/\r?\n/).filter((l) => l !== "") : [];
  if (root !== undefined) dirs.push(resolve(root, ".looper"));
  return [...new Set(dirs.map((d) => resolve(d)))];
}

/** The hash Codex gives the guard's hook in `cwd`, by the hook's key. Throws when Codex does not list it. */
async function guardTrust(server: AppServer, cwd: string, command: string): Promise<Record<string, unknown>> {
  const { data } = await server.call("hooks/list", { cwds: [cwd] });
  const hooks = (Array.isArray(data) ? data : []).flatMap((e) => (record(e).hooks as unknown[]) ?? []).map(record);
  const ours = hooks.find((h) => h.source === "sessionFlags" && h.command === command);
  if (ours === undefined) throw new Error("Codex does not list the guard among its hooks, so the session would run unguarded");
  return { [str(ours.key)]: { trusted_hash: str(ours.currentHash) } };
}

/** The `thread/start` fields of a session in `cwd`. */
async function threadParams(server: AppServer, o: Options, cwd: string, command: string): Promise<Record<string, unknown>> {
  const policy = POLICY[o.mode] ?? (POLICY.auto as { sandbox: string; approvalPolicy: string });
  const [trust, read] = await Promise.all([guardTrust(server, cwd, command), server.call("config/read", { cwd })]);
  const set = record(read.config);
  const config: Record<string, unknown> = {
    "hooks.state": { ...record(record(set.hooks).state), ...trust },
    "sandbox_workspace_write.writable_roots": writable(cwd, o.root),
    "sandbox_workspace_write.network_access": true,
    project_doc_max_bytes: DOC_BYTES,
  };
  if (process.platform === "win32" && str(record(set.windows).sandbox) === "") config["windows.sandbox"] = "unelevated";
  for (const name of Object.keys(record(set.mcp_servers))) config[`mcp_servers.${name}.enabled`] = false;
  if (o.effort !== undefined) config.model_reasoning_effort = o.effort;
  return { cwd, model: o.model, ...policy, approvalsReviewer: "auto_review", developerInstructions: INSTRUCTIONS, config };
}

/** Runs one session over this process's stdin and stdout, and gives the exit code. */
export async function bridge(o: Options): Promise<number> {
  const cwd = process.cwd();
  const command = guardCommand();
  const hook = `hooks.PreToolUse=[{hooks=[{type="command",command=${JSON.stringify(command)}}]}]`;
  const env: Record<string, string | undefined> = { ...process.env, ...GUARD_ENV, CLAUDE_PID: String(process.pid), NO_COLOR: "1" };
  // A loop started from a Claude session would hand that session's id on.
  delete env.CLAUDE_CODE_SESSION_ID;
  // The guard's rewrite runs `bun`, which must be this one.
  const path = Object.keys(env).find((k) => k.toUpperCase() === "PATH") ?? "PATH";
  env[path] = `${dirname(process.execPath)}${delimiter}${env[path] ?? ""}`;
  const argv = [...codexWords(o.program), "app-server", "--disable", "apps", "--disable", "plugins", "-c", hook];

  let translator: Translator | null = null;
  let turn: string | null = null;
  let stopping = false;
  let ended = false;
  let failed = true;
  const queue: string[] = [];
  const watch = new GuardWatch();
  const finished = Promise.withResolvers<void>();
  // The session may be refused before anything waits on it.
  finished.promise.catch(() => {});
  const print = (line: Line) => void process.stdout.write(`${JSON.stringify(line)}\n`);

  // Every stdin line and every turn's end runs in this chain, one at a time.
  let chain = Promise.resolve();
  const then = (step: () => Promise<void>) => {
    chain = chain.then(step).catch((e) => finished.reject(e));
  };

  const server = new AppServer(argv, { cwd, env }, (method, params) => {
    if (translator === null) return;
    const unguarded = watch.note(method, params);
    if (unguarded !== null) finished.reject(new Error(unguarded));
    if (method === "turn/completed" && params.threadId === translator.thread) then(() => turnEnded(params));
    else for (const line of translator.lines(method, params)) print(line);
  });

  const start = async () => {
    const text = queue.splice(0).join("\n\n");
    print((translator as Translator).init());
    const r = await server.call("turn/start", { threadId: translator?.thread, input: [{ type: "text", text, text_elements: [] }] });
    turn = str(record(r.turn).id);
  };
  const settle = async () => {
    if (turn !== null) return;
    if (queue.length > 0) await start();
    else if (ended) finished.resolve();
  };
  const turnEnded = async (params: Record<string, unknown>) => {
    const t = record(params.turn);
    failed = t.status !== "completed";
    // The turn's error names no reset, so the limits are read for it.
    if (spent(t)) {
      const limits = await server.call("account/rateLimits/read", null, 10_000).catch(() => null);
      if (limits !== null) print(rateLimitLine(record(limits.rateLimits), true));
    }
    for (const line of (translator as Translator).lines("turn/completed", params)) print(line);
    turn = null;
    stopping = false;
    await settle();
  };
  const said = async (text: string) => {
    const input = [{ type: "text", text, text_elements: [] }];
    if (turn !== null && !stopping) {
      try {
        await server.call("turn/steer", { threadId: translator?.thread, input, expectedTurnId: turn });
        return;
      } catch {
        // The turn ended first, or takes no input now, so the text waits for the next one.
      }
    }
    if (queue.length < QUEUE_MAX) queue.push(text);
    else process.stderr.write("looper: too many messages wait for a turn, so one was dropped\n");
    await settle();
  };
  const interrupt = async (id: string) => {
    if (turn !== null && !stopping) {
      stopping = true;
      await server.call("turn/interrupt", { threadId: translator?.thread, turnId: turn }).catch(() => (stopping = false));
    }
    print({ type: "control_response", response: { subtype: "success", request_id: id } });
  };

  const opened = async () => {
    await server.initialize(SKIPPED);
    const params = await threadParams(server, o, cwd, command);
    const r = await (o.resume === undefined ? server.call("thread/start", params) : server.call("thread/resume", { ...params, threadId: o.resume }));
    if (params.sandbox === "workspace-write" && record(r.sandbox).type === "readOnly") {
      throw new Error("Codex has no working sandbox here, so it would have every command reviewed. Start `codex` once and set up its sandbox");
    }
    translator = new Translator(str(record(r.thread).id), str(r.model) || o.model);
  };

  const read = async () => {
    const lines = new Lines(MAX_LINE);
    const take = (line: Buffer, cut: boolean) => {
      if (cut) return;
      let v: Record<string, unknown>;
      try {
        v = record(JSON.parse(line.toString("utf8")));
      } catch {
        return;
      }
      if (v.type === "control_request" && record(v.request).subtype === "interrupt") then(() => interrupt(str(v.request_id)));
      else if (v.type === "user") {
        const content = record(v.message).content;
        const text = (Array.isArray(content) ? content : []).map((b) => str(record(b).text)).join("\n");
        then(() => said(text));
      }
    };
    for await (const chunk of Bun.stdin.stream()) for (const [line, cut] of lines.push(chunk)) take(line, cut);
    const last = lines.end();
    if (last) take(...last);
    then(async () => {
      ended = true;
      await settle();
    });
  };

  const died = server.ended.then((code) => {
    throw new Error(`codex ended with exit code ${code}`);
  });
  died.catch(() => {});
  let code: number;
  try {
    await Promise.race([opened(), died]);
    void read().catch((e) => finished.reject(e));
    await Promise.race([finished.promise, died]);
    code = failed ? 1 : 0;
  } catch (e) {
    process.stderr.write(`looper: ${(e as Error).message}\n`);
    // A session that must end is stopped here, before Codex runs another command.
    server.kill();
    code = 1;
  }
  server.close();
  await Promise.race([server.ended, Bun.sleep(CLOSE_WAIT)]);
  server.kill();
  return code;
}

if (import.meta.main) process.exit(await bridge(options(process.argv.slice(2))));
