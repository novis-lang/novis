// `sh <invocation>`: Claude Code's shell prefix. It runs `bash -c <invocation>`, and records a Bash call
// in a project as a job (`../jobs/sh.ts`). Its output is bash's and its exit code is bash's. It takes no
// `--json`.
//
// `sh --session <id> <command>` runs a Bash call of the session `<id>`, whose command is encoded as
// `../guard/rewrite.ts` encodes it. The guard rewrites a Codex call to it.

import { decoded } from "../guard/rewrite.ts";
import { runSh } from "../jobs/sh.ts";
import { type Command, usage } from "./cli.ts";

export const shCommand: Command = {
  name: "sh",
  about: "The agent's shell wrapper: runs `bash -c <invocation>`, and records a Bash call in a project as a job.",
  json: false,
  run: async (args) => {
    if (args[0] !== "--session") return { code: await runSh(args), own: true };
    const [, session, command] = args;
    if (session === undefined || command === undefined) throw usage("`sh --session` takes the session's id and the command");
    const env = { ...process.env, CLAUDE_CODE_SESSION_ID: decoded(session) };
    return { code: await runSh([decoded(command)], env, process.cwd(), true), own: true };
  },
};
