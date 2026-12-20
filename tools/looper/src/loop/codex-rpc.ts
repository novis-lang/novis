// The client of `codex app-server`, which speaks one JSON-RPC message per line on its stdin and stdout.
// `codex-bridge.ts` drives a session through it, and `codex.ts` asks it for the login.
//
// - `call` sends a request and gives its result. It throws the server's own message for an error, and
//   says so when the server exits first or `CALL_TIMEOUT` passes.
// - A notification goes to `onNote`, one at a time and in the order it came.
// - A request of the server's own asks for a person, such as an approval. No person is there, so an
//   approval is declined and anything else is answered with an error.
// - The server's stderr is inherited, so what it logs reaches the session's own record.
//
// The methods and their fields are those `codex app-server generate-ts` writes for `codex` 0.179.0.
//
// # The bounds it keeps
//
// - One line of at most `MAX_LINE` bytes is held. A longer one is dropped, since its JSON is cut.
// - The calls that wait for an answer are the ones the caller has not awaited yet, each for
//   `CALL_TIMEOUT` at most.

import { existsSync } from "node:fs";
import { dirname, extname, join } from "node:path";
import { MAX_LINE, record, str } from "./adapter.ts";
import { Lines } from "./session.ts";

/** How long one request may wait for its answer, in ms. */
export const CALL_TIMEOUT = 60_000;

/** The approvals the server may ask for, with the answer that declines each. */
const DECLINED: Record<string, unknown> = {
  "item/commandExecution/requestApproval": { decision: "decline" },
  "item/fileChange/requestApproval": { decision: "decline" },
  execCommandApproval: { decision: "denied" },
  applyPatchApproval: { decision: "denied" },
};

/**
 * The words that run the Codex CLI `program`. npm installs it as a `.cmd` shim, and cmd rewrites the
 * quotes of its arguments, so the script behind the shim is run by Bun instead. A `program` that is a
 * script itself, as a test's stand-in is, runs by Bun too.
 */
export function codexWords(program: string): string[] {
  if (program.endsWith(".ts")) return [process.execPath, program];
  const path = Bun.which(program) ?? program;
  if (extname(path).toLowerCase() !== ".cmd") return [path];
  const script = join(dirname(path), "node_modules", "@openai", "codex", "bin", "codex.js");
  return existsSync(script) ? [process.execPath, script] : [path];
}

interface Waiting {
  resolve(v: Record<string, unknown>): void;
  reject(e: Error): void;
}

/** One running app server. */
export class AppServer {
  private readonly child: Bun.Subprocess<"pipe", "pipe", "inherit" | "ignore">;
  private readonly waiting = new Map<number, Waiting>();
  private id = 0;
  private gone = false;
  /** Resolves to the exit code once the server has ended and its last line is handled. */
  readonly ended: Promise<number>;

  constructor(
    argv: string[],
    opts: { cwd?: string; env?: Record<string, string | undefined>; quiet?: boolean },
    private readonly onNote: (method: string, params: Record<string, unknown>) => void = () => {},
  ) {
    this.child = Bun.spawn(argv, {
      cwd: opts.cwd,
      env: opts.env ?? process.env,
      stdin: "pipe",
      stdout: "pipe",
      stderr: opts.quiet ? "ignore" : "inherit",
      windowsHide: true,
    });
    this.ended = this.read();
  }

  /** The handshake, which every other call waits for. `skip` names the notifications not to send. */
  async initialize(skip: string[] = []): Promise<void> {
    const clientInfo = { name: "looper", title: "looper", version: "1" };
    await this.call("initialize", { clientInfo, capabilities: { experimentalApi: false, requestAttestation: false, optOutNotificationMethods: skip } });
    this.send({ method: "initialized" });
  }

  call(method: string, params: unknown, timeout = CALL_TIMEOUT): Promise<Record<string, unknown>> {
    const id = ++this.id;
    return new Promise((resolve, reject) => {
      if (this.gone) {
        reject(new Error(`codex ended before ${method}`));
        return;
      }
      const timer = setTimeout(() => this.settle(id)?.reject(new Error(`codex did not answer ${method} within ${timeout / 1000} s`)), timeout);
      const done = () => clearTimeout(timer);
      this.waiting.set(id, {
        resolve: (v) => (done(), resolve(v)),
        reject: (e) => (done(), reject(e)),
      });
      this.send({ id, method, params });
    });
  }

  /** Closes the server's stdin, which ends it. */
  close(): void {
    try {
      this.child.stdin.end();
    } catch {}
  }

  kill(): void {
    this.child.kill();
  }

  private send(message: unknown): void {
    try {
      this.child.stdin.write(`${JSON.stringify(message)}\n`);
      this.child.stdin.flush();
    } catch {
      // A server that has ended fails every waiting call in `read`.
    }
  }

  private settle(id: number): Waiting | undefined {
    const w = this.waiting.get(id);
    this.waiting.delete(id);
    return w;
  }

  private async read(): Promise<number> {
    const lines = new Lines(MAX_LINE);
    for await (const chunk of this.child.stdout) {
      for (const [line, cut] of lines.push(chunk)) if (!cut) this.take(line.toString("utf8"));
    }
    this.gone = true;
    const code = await this.child.exited;
    for (const id of [...this.waiting.keys()]) this.settle(id)?.reject(new Error(`codex ended with exit code ${code}`));
    return code;
  }

  private take(line: string): void {
    let m: Record<string, unknown>;
    try {
      m = record(JSON.parse(line));
    } catch {
      return;
    }
    const method = str(m.method);
    if (method === "") {
      const w = this.settle(Number(m.id));
      if (m.error !== undefined) w?.reject(new Error(str(record(m.error).message)));
      else w?.resolve(record(m.result));
    } else if (m.id !== undefined) {
      const result = DECLINED[method];
      if (result !== undefined) this.send({ id: m.id, result });
      else this.send({ id: m.id, error: { code: -32601, message: "no person is here to answer" } });
    } else this.onNote(method, record(m.params));
  }
}
