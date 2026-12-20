// Codex's events as Claude's stream lines. `Translator` takes each notification of `codex app-server`
// and gives the stream-json lines that say the same, so the loop and the UI read one dialect whichever
// agent runs (`claude.ts` § *The stream lines*). It starts nothing and holds no process.
//
// | Notification | Line |
// |---|---|
// | `thread/tokenUsage/updated` | `assistant` with the newest message's `usage` and no content |
// | `account/rateLimits/updated` | `rate_limit_event`, when it differs from the last one |
// | `item/started`, a command | `assistant` with a `Bash` call |
// | `item/started`, a patch | `assistant` with one `Write` or `Edit` call per file it changes |
// | `item/started`, any other tool | `assistant` with a call of that tool |
// | `item/completed`, a message | `assistant` with its text |
// | `item/completed`, a tool | `user` with each call's `tool_result` |
// | `turn/completed` | `result` |
// | `error`, `warning`, `thread/compacted`, a review that did not approve | `system/codex_…` |
//
// - **A subagent is a thread of its own.** Its lines carry its thread id as `parent_tool_use_id`, its
//   usage gives no line, and its `turn/completed` is no result.
// - **A poll of a running command gives no line.** It repeats the command, so twenty polls would look
//   like a session that spins.
// - **A command shows as the agent wrote it.** Codex names the PowerShell call the guard rewrote it to
//   (`rewrite.ts`), and `original` takes the agent's command back out.
//
// # How an error reads
//
// | Codex's error | What the result says | What the loop makes of it |
// |---|---|---|
// | a usage or spend limit | `usage limit reached`, after a `rejected` rate limit when its reset is known | a wall |
// | `serverOverloaded`, `rateLimitExceeded`, or an HTTP 429, 503 or 529 | API status 529 | an overload |
// | a lost connection with no HTTP status | terminal reason `api_error` with no status | a dropped stream |
// | anything else | its message | a failure |
//
// # The bounds it keeps
//
// - A tool result keeps the first and the last half of `OUTPUT_CHARS` characters.
// - The calls that were started and not completed are held by id, at most `OPEN_MAX`, the oldest dropped.

import { original } from "../guard/rewrite.ts";
import { record, str } from "./adapter.ts";

/** The most characters of a tool's output a result line carries. */
export const OUTPUT_CHARS = 30_000;
/** The most open calls held at once. */
export const OPEN_MAX = 256;

/** The notifications that repeat, piece by piece, what a completed item says whole. */
export const SKIPPED = [
  "item/agentMessage/delta",
  "item/plan/delta",
  "item/commandExecution/outputDelta",
  "item/fileChange/outputDelta",
  "item/fileChange/patchUpdated",
  "item/reasoning/summaryTextDelta",
  "item/reasoning/summaryPartAdded",
  "item/reasoning/textDelta",
  "turn/diff/updated",
];

/** One line of the stream, before it is written as JSON. */
export type Line = Record<string, unknown>;

interface Call {
  id: string;
  name: string;
  input: Record<string, unknown>;
}

/** The errors that mean the account has no usage left. */
const SPENT = ["usageLimitExceeded", "apiKeySpendLimitExceeded", "projectSpendLimitExceeded", "organizationSpendLimitExceeded", "gatewaySpendLimitExceeded"];
/** The errors that mean the API is too busy for now. */
const BUSY = ["serverOverloaded", "rateLimitExceeded", "flexUnavailable", "policyCapacityUnavailable"];
/** The errors that mean the connection was lost, when they carry no HTTP status. */
const LOST = ["httpConnectionFailed", "responseStreamConnectionFailed", "responseStreamDisconnected", "responseTooManyFailedAttempts"];

/** Codex's error as a name and the HTTP status it carries. */
function errorOf(info: unknown): { name: string; status: number | null } {
  if (typeof info === "string") return { name: info, status: null };
  const [name, detail] = Object.entries(record(info))[0] ?? ["", null];
  const status = record(detail).httpStatusCode;
  return { name, status: typeof status === "number" ? status : null };
}

/** Whether a turn's error says the account has no usage left. */
export function spent(turn: Record<string, unknown>): boolean {
  return SPENT.includes(errorOf(record(turn.error).codexErrorInfo).name);
}

/** The name of a limit window of `minutes`, in Claude's words for the two it has. */
function windowName(minutes: unknown): string {
  if (minutes === 300) return "five_hour";
  if (minutes === 10_080) return "seven_day";
  if (typeof minutes !== "number") return "usage";
  return minutes % 1440 === 0 ? `${minutes / 1440}_day` : `${Math.round(minutes / 60)}_hour`;
}

/**
 * The rate-limit line of Codex's `snapshot`. It is `rejected` when `reached`, or when the snapshot itself
 * says a limit was reached. It names the window that is used up and resets last, else the fullest one.
 */
export function rateLimitLine(snapshot: Record<string, unknown>, reached = false): Line {
  const windows = [snapshot.primary, snapshot.secondary]
    .map(record)
    .filter((w) => typeof w.usedPercent === "number")
    .map((w) => ({ name: windowName(w.windowDurationMins), used: w.usedPercent as number, resets: typeof w.resetsAt === "number" ? w.resetsAt : 0 }));
  const full = windows.filter((w) => w.used >= 100).sort((a, b) => b.resets - a.resets);
  const picked = full[0] ?? [...windows].sort((a, b) => b.used - a.used)[0];
  const rejected = reached || (snapshot.rateLimitReachedType ?? null) !== null;
  return {
    type: "rate_limit_event",
    rate_limit_info: {
      status: rejected ? "rejected" : "allowed",
      rateLimitType: picked?.name ?? "usage",
      // A limit reached with no window used up is a spend limit, which no window's reset lifts.
      resetsAt: rejected && full.length === 0 ? 0 : (picked?.resets ?? 0),
      unifiedWindows: Object.fromEntries(windows.map((w) => [w.name, { utilization: w.used / 100 }])),
    },
  };
}

/** Codex's token counts in Claude's fields, where cached input is not counted as input. */
function usageOf(u: Record<string, unknown>): Record<string, number> {
  const n = (k: string) => (typeof u[k] === "number" ? (u[k] as number) : 0);
  const read = n("cachedInputTokens");
  const write = n("cacheWriteInputTokens");
  return {
    input_tokens: Math.max(0, n("inputTokens") - read - write),
    output_tokens: n("outputTokens"),
    cache_read_input_tokens: read,
    cache_creation_input_tokens: write,
  };
}

/** `text`, with its middle cut out past `OUTPUT_CHARS` characters. */
function bounded(text: string): string {
  if (text.length <= OUTPUT_CHARS) return text;
  const half = OUTPUT_CHARS / 2;
  return `${text.slice(0, half)}\n… ${text.length - OUTPUT_CHARS} characters left out …\n${text.slice(-half)}`;
}

/** The tool calls `item` stands for, none for an item that is no call. */
function callsOf(item: Record<string, unknown>): Call[] {
  const id = str(item.id);
  const one = (name: string, input: Record<string, unknown>): Call[] => [{ id, name, input }];
  switch (item.type) {
    case "commandExecution":
      return item.source === "unifiedExecInteraction" ? [] : one("Bash", { command: original(str(item.command)) });
    case "fileChange":
      return (Array.isArray(item.changes) ? item.changes : []).map(record).flatMap((c, i) => {
        const kind = record(c.kind);
        const name = kind.type === "add" ? "Write" : "Edit";
        const paths = [str(c.path), str(kind.move_path)].filter((p) => p !== "");
        return paths.map((file_path, n) => ({ id: `${id}:${i}${n === 0 ? "" : "m"}`, name, input: { file_path, change: str(kind.type), diff: bounded(str(c.diff)) } }));
      });
    case "mcpToolCall":
      return one(`mcp__${str(item.server)}__${str(item.tool)}`, record(item.arguments));
    case "dynamicToolCall":
      return one(str(item.tool), record(item.arguments));
    case "webSearch":
      return one("WebSearch", { query: str(item.query) });
    case "imageView":
      return one("Read", { file_path: str(item.path) });
    case "collabAgentToolCall":
      return one("Agent", { description: `${str(item.tool)} ${str(item.prompt)}`.trim() });
    case "subAgentActivity":
      return one("Agent", { description: `${str(item.kind)} ${str(item.agentPath)}`.trim() });
    default:
      return [];
  }
}

/** What a completed `item` says: its output, and whether it failed. */
function outcomeOf(item: Record<string, unknown>): { text: string; failed: boolean } {
  const failed = item.status === "failed" || item.status === "declined" || item.success === false;
  if (item.type === "commandExecution") {
    const out = str(item.aggregatedOutput);
    const code = typeof item.exitCode === "number" && item.exitCode !== 0 ? `Exit code ${item.exitCode}\n` : "";
    return { text: item.status === "declined" ? `The command was declined. ${out}` : `${code}${out}`, failed };
  }
  if (item.type === "mcpToolCall") {
    const content = record(item.result).content;
    const said = (Array.isArray(content) ? content : []).map((c) => str(record(c).text)).join("\n");
    return { text: str(record(item.error).message) || said, failed: failed || item.error !== null };
  }
  return { text: str(item.status), failed };
}

/** Turns the notifications of one session into stream lines. */
export class Translator {
  private readonly open = new Map<string, true>();
  private turns = 0;
  private usage: Record<string, number> = usageOf({});
  private said = "";
  private limit = "";

  /** `thread` is the session's own thread, and `model` the one it runs. */
  constructor(
    readonly thread: string,
    private readonly model: string,
  ) {}

  /** The line that opens a turn. */
  init(): Line {
    return { type: "system", subtype: "init", session_id: this.thread, model: this.model };
  }

  /** The lines the notification `method` with `params` stands for. */
  lines(method: string, params: Record<string, unknown>): Line[] {
    const thread = str(params.threadId);
    const parent = thread === "" || thread === this.thread ? null : thread;
    const item = record(params.item);
    switch (method) {
      case "item/started":
        return this.started(item, parent);
      case "item/completed":
        return this.completed(item, parent);
      case "thread/tokenUsage/updated": {
        if (parent !== null) return [];
        const all = record(params.tokenUsage);
        this.usage = usageOf(record(all.total));
        this.turns++;
        return [this.assistant([], null, usageOf(record(all.last)))];
      }
      case "account/rateLimits/updated": {
        const snapshot = record(params.rateLimits);
        // A model with a limit of its own reports beside the account's.
        if (![undefined, null, "codex"].includes(snapshot.limitId as string | null | undefined)) return [];
        const line = rateLimitLine(snapshot);
        const { resetsAt: _, ...rest } = line.rate_limit_info as Record<string, unknown>;
        const key = JSON.stringify(rest);
        if (key === this.limit) return [];
        this.limit = key;
        return [line];
      }
      case "turn/completed":
        return parent === null ? [this.result(record(params.turn))] : [];
      case "error":
        return [this.system("codex_error", { ...record(params.error), willRetry: params.willRetry === true })];
      case "warning":
      case "guardianWarning":
        return [this.system("codex_warning", { message: str(params.message) })];
      case "thread/compacted":
        return [this.system("codex_compacted", {})];
      case "item/autoApprovalReview/completed": {
        const review = record(params.review);
        return review.status === "approved" ? [] : [this.system("codex_review", { ...review, action: params.action ?? null })];
      }
      default:
        return [];
    }
  }

  private started(item: Record<string, unknown>, parent: string | null): Line[] {
    const calls = callsOf(item);
    if (calls.length === 0) return [];
    if (this.open.size >= OPEN_MAX) this.open.delete(this.open.keys().next().value as string);
    this.open.set(str(item.id), true);
    return [
      this.assistant(
        calls.map((c) => ({ type: "tool_use", ...c })),
        parent,
      ),
    ];
  }

  private completed(item: Record<string, unknown>, parent: string | null): Line[] {
    if (item.type === "agentMessage") {
      const text = str(item.text);
      if (text.trim() === "") return [];
      if (parent === null) this.said = text;
      return [this.assistant([{ type: "text", text }], parent)];
    }
    const calls = callsOf(item);
    if (calls.length === 0) return [];
    const opened = this.open.has(str(item.id)) ? [] : this.started(item, parent);
    this.open.delete(str(item.id));
    const { text, failed } = outcomeOf(item);
    const content = calls.map((c) => ({ type: "tool_result", tool_use_id: c.id, is_error: failed, content: bounded(text) }));
    return [...opened, { type: "user", message: { role: "user", content }, parent_tool_use_id: parent, session_id: this.thread }];
  }

  private result(turn: Record<string, unknown>): Line {
    const ok = turn.status === "completed";
    const error = record(turn.error);
    const { name, status } = errorOf(error.codexErrorInfo);
    const busy = BUSY.includes(name) || (status !== null && [429, 503, 529].includes(status));
    const lost = LOST.includes(name) && status === null;
    let reason = "completed";
    if (turn.status === "interrupted") reason = "aborted_streaming";
    else if (!ok) reason = busy || lost || status !== null ? "api_error" : "error";
    const message = [str(error.message), str(error.additionalDetails)].filter((s) => s !== "").join("\n");
    const said = this.said;
    this.said = "";
    return {
      type: "result",
      subtype: ok ? "success" : "error_during_execution",
      is_error: !ok,
      terminal_reason: reason,
      api_error_status: busy ? 529 : status,
      num_turns: this.turns,
      duration_ms: typeof turn.durationMs === "number" ? turn.durationMs : 0,
      // Codex reports tokens and no price.
      total_cost_usd: 0,
      usage: this.usage,
      result: ok ? said : `${spent(turn) ? "usage limit reached: " : ""}${message}`,
      session_id: this.thread,
    };
  }

  private assistant(content: unknown[], parent: string | null, usage?: Record<string, number>): Line {
    const message = { role: "assistant", model: this.model, content, ...(usage === undefined ? {} : { usage }) };
    return { type: "assistant", message, parent_tool_use_id: parent, session_id: this.thread };
  }

  private system(subtype: string, fields: Record<string, unknown>): Line {
    return { type: "system", subtype, ...fields, session_id: this.thread };
  }
}
