// The Codex adapter. The loop runs `codex-bridge.ts`, which drives `codex app-server` and speaks Claude's
// stream-json on its stdin and stdout. So the stdin lines, the parser and the classification are
// `claude.ts`'s own, and this file holds only what differs: the command lines and the login.
//
// # The command line
//
//     bun codex-bridge.ts --program codex --model M --permission-mode P [--effort E] [--resume ID] [--root DIR]
//
// It runs in the session's tree with the variables Claude gets. `[agent] tools` names Claude's tools, so
// it is not passed on. `[agent] model` must be a Codex model, and `modelProblem` refuses a Claude one.
//
// # The advisor
//
//     codex exec --sandbox read-only --ephemeral --model M -c approval_policy="never" … -
//
// It runs in the loop's tree with `LOOPER_AGENT=1`, and its prompt goes in on stdin. The sandbox refuses
// every write, and nobody is asked to allow one. Its stdout is the reply alone.
//
// # The account
//
// `account` is `codex:<email>` as `account/read` of the app server gives it, and `codex` for a login
// with no address, such as an API key. It is null when there is no login or the server fails. One read
// starts a server of its own, which `ACCOUNT_TIMEOUT` bounds.

import { join } from "node:path";
import type { AgentAdapter, AgentCommand, AgentEvent, ExitClass, LaunchOptions, SessionEnd } from "./adapter.ts";
import { record, str } from "./adapter.ts";
import { classify, interruptLines, parse, sessionEnv, userLine } from "./claude.ts";
import { AppServer, codexWords } from "./codex-rpc.ts";

/** How long one read of the login may take, in ms. */
const ACCOUNT_TIMEOUT = 20_000;

const BRIDGE = join(import.meta.dir, "codex-bridge.ts");

/** The Codex CLI, run as `program`. */
export class Codex implements AgentAdapter {
  constructor(readonly program = "codex") {}

  command(opts: LaunchOptions): AgentCommand {
    const argv = [process.execPath, BRIDGE, "--program", this.program, "--model", opts.model, "--permission-mode", opts.permissionMode];
    if (opts.effort !== undefined) argv.push("--effort", opts.effort);
    if (opts.resume !== undefined) argv.push("--resume", opts.resume);
    if (opts.root !== undefined) argv.push("--root", opts.root);
    return { argv, cwd: opts.cwd, env: sessionEnv(opts) };
  }

  opening(prompt: string, pack: string): string {
    return userLine(`${prompt}\n${pack}`);
  }

  inject(text: string): string {
    return userLine(text);
  }

  interrupt(n: number, text: string): string {
    return interruptLines(n, text);
  }

  parse(line: string | Uint8Array): AgentEvent[] {
    return parse(line);
  }

  classify(end: SessionEnd): ExitClass {
    return classify(end);
  }

  account(): Promise<string | null> {
    return account(this.program);
  }

  advise(model: string, cwd: string): AgentCommand {
    const argv = [...codexWords(this.program), "exec", "--sandbox", "read-only", "--ephemeral", "--color", "never", "--model", model];
    argv.push("--disable", "apps", "--disable", "plugins", "-c", 'approval_policy="never"');
    if (process.platform === "win32") argv.push("-c", 'windows.sandbox="unelevated"');
    return { argv: [...argv, "-"], cwd, env: { LOOPER_AGENT: "1" } };
  }

  advice(out: string): string {
    return out;
  }
}

/** The login the app server of `program` reports, as the head comment's § *The account* names it. */
export async function account(program = "codex"): Promise<string | null> {
  let server: AppServer | null = null;
  try {
    server = new AppServer([...codexWords(program), "app-server"], { quiet: true });
    const asked = server.initialize().then(() => (server as AppServer).call("account/read", {}));
    return accountOf(await Promise.race([asked, Bun.sleep(ACCOUNT_TIMEOUT).then(() => null)]));
  } catch {
    return null;
  } finally {
    server?.close();
    server?.kill();
  }
}

/** The account the answer `read` of `account/read` names. */
export function accountOf(read: unknown): string | null {
  const a = record(read).account;
  if (a === null || a === undefined) return null;
  const email = str(record(a).email);
  return email === "" ? "codex" : `codex:${email}`;
}

/** Why Codex cannot run `model`, or null. */
export function modelProblem(model: string): string | null {
  if (!/^(opus|sonnet|haiku|fable|default)\b|^claude/i.test(model)) return null;
  return `[agent] model is "${model}", which is a Claude model. Name a Codex model, which \`/model\` in \`codex\` lists`;
}
