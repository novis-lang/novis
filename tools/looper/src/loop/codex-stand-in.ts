// A scripted `codex app-server`, so the bridge is tested end to end without Codex. A test gives this
// file as the adapter's `program`, and the bridge runs it as `bun codex-stand-in.ts app-server …`.
//
// It answers the handshake, `hooks/list`, `config/read`, `thread/start`, `thread/resume` and
// `account/read` as `codex` 0.179.0 does. What a turn does is named by a word in its text:
//
// | Word | The turn |
// |---|---|
// | `SAY` | answers with the whole text it was given |
// | `RUN` | the guard judges a command, which then runs and completes |
// | `BARE` | a command starts that no guard judged |
// | `BROKEN` | the guard's hook fails |
// | `HOLD` | answers nothing until it is steered, and then answers with the steering text, or is interrupted |
// | `SPENT` | fails on the usage limit, whose reset only `account/rateLimits/read` names |
// | `LOST` | fails on a lost connection |
// | `DIE` | the server exits |
//
// `CODEX_STAND_IN_LOG` names a file that gets each request as a JSON line, and
// `CODEX_STAND_IN_SANDBOX=readOnly` gives every thread a read-only sandbox.

import { appendFileSync } from "node:fs";

/** The session's thread, which a resume names. */
let thread = "thread-1";
const RESETS = 4_000_000_000;

type Json = Record<string, unknown>;

const send = (m: Json) => void process.stdout.write(`${JSON.stringify(m)}\n`);
const note = (method: string, params: Json) => send({ method, params: { threadId: thread, ...params } });

let turns = 0;
/** The held turn, until it is steered or interrupted. */
let held: string | null = null;

const windowOf = (usedPercent: number) => ({ usedPercent, windowDurationMins: 10_080, resetsAt: RESETS });

function end(id: string, status: string, error: Json | null = null): void {
  held = null;
  note("turn/completed", { turn: { id, status, error, durationMs: 5 } });
}

function say(text: string): void {
  note("item/completed", { item: { type: "agentMessage", id: `m${turns}`, text } });
  const tokens = { inputTokens: 100, cachedInputTokens: 60, cacheWriteInputTokens: 0, outputTokens: 7 };
  note("thread/tokenUsage/updated", { tokenUsage: { last: tokens, total: tokens } });
}

function command(judged: "yes" | "no" | "failed"): void {
  const item = { type: "commandExecution", id: "exec-1", source: "agent", command: `"powershell.exe" -Command 'echo hi'`, status: "inProgress" };
  const run = { id: "pre-tool-use:0:C:\\<session-flags>\\config.toml:exec-1", source: "sessionFlags", entries: [{ text: "exit 1" }] };
  if (judged !== "no") note("hook/completed", { run: { ...run, status: judged === "yes" ? "completed" : "failed" } });
  note("item/started", { item });
  note("item/completed", { item: { ...item, status: "completed", aggregatedOutput: "hi\n", exitCode: 0 } });
}

function turn(id: string, text: string): void {
  if (text.includes("HOLD")) held = id;
  else if (text.includes("DIE")) process.exit(3);
  else if (text.includes("SPENT")) end(id, "failed", { message: "You've hit your usage limit.", codexErrorInfo: "usageLimitExceeded" });
  else if (text.includes("LOST")) end(id, "failed", { message: "stream lost", codexErrorInfo: { responseStreamDisconnected: { httpStatusCode: null } } });
  else {
    if (text.includes("RUN")) command("yes");
    if (text.includes("BARE")) command("no");
    if (text.includes("BROKEN")) command("failed");
    say(text);
    end(id, "completed");
  }
}

function textOf(params: Json): string {
  return (params.input as { text: string }[]).map((i) => i.text).join("\n");
}

/** The guard's hook as the `-c` flag of the command line gave it. */
function hooks(): Json[] {
  const flag = process.argv.find((a) => a.startsWith("hooks.PreToolUse="));
  if (flag === undefined) return [];
  const { v } = Bun.TOML.parse(`v = ${flag.slice("hooks.PreToolUse=".length)}`) as { v: { hooks: { command: string }[] }[] };
  return [{ key: "flags:0:0", source: "sessionFlags", command: v[0]?.hooks[0]?.command, currentHash: "sha256:guard" }];
}

function answer(method: string, params: Json): Json {
  switch (method) {
    case "hooks/list":
      return { data: [{ cwd: process.cwd(), hooks: hooks() }] };
    case "config/read":
      return { config: { mcp_servers: { search: { command: "x" } }, hooks: { state: { theirs: { trusted_hash: "sha256:theirs" } } } } };
    case "account/read":
      return { account: { type: "chatgpt", email: "alice@example.com", planType: "plus" } };
    case "account/rateLimits/read":
      return { rateLimits: { limitId: "codex", primary: windowOf(100), secondary: null } };
    case "thread/start":
    case "thread/resume": {
      const readOnly = params.sandbox === "read-only" || process.env.CODEX_STAND_IN_SANDBOX === "readOnly";
      if (typeof params.threadId === "string") thread = params.threadId;
      return { thread: { id: thread }, model: params.model, sandbox: { type: readOnly ? "readOnly" : "workspaceWrite" } };
    }
    default:
      return {};
  }
}

function take(line: string): void {
  if (process.env.CODEX_STAND_IN_LOG) appendFileSync(process.env.CODEX_STAND_IN_LOG, `${line}\n`);
  const { id, method, params } = JSON.parse(line) as { id?: number; method: string; params: Json };
  if (id === undefined) return;
  if (method === "turn/start") {
    const turnId = `turn-${++turns}`;
    send({ id, result: { turn: { id: turnId } } });
    turn(turnId, textOf(params));
  } else if (method === "turn/steer") {
    const steered = held;
    if (steered === null || params.expectedTurnId !== steered) {
      send({ id, error: { code: -32600, message: "no active turn to steer" } });
      return;
    }
    send({ id, result: {} });
    say(textOf(params));
    end(steered, "completed");
  } else if (method === "turn/interrupt") {
    send({ id, result: {} });
    if (held !== null) end(held, "interrupted");
  } else send({ id, result: answer(method, params ?? {}) });
}

if (import.meta.main) {
  let buf = "";
  const decoder = new TextDecoder();
  for await (const chunk of Bun.stdin.stream()) {
    buf += decoder.decode(chunk, { stream: true });
    for (let n = buf.indexOf("\n"); n >= 0; n = buf.indexOf("\n")) {
      take(buf.slice(0, n));
      buf = buf.slice(n + 1);
    }
  }
  process.exit(0);
}
