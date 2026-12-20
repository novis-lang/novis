// How a Codex shell call reaches the kit's shell wrapper. Claude Code runs each Bash call through a
// shell prefix. Codex has none, and on Windows it runs a command in Windows PowerShell unless the model
// names another shell. So the guard rewrites a call it lets through (`rewrite`), and the call runs
// `sh --session` (`../jobs/sh.ts`):
//
//     bun '<main.ts>' sh --session '<id>' '<command>'; exit $LASTEXITCODE
//
// - **The command then runs in Git's bash,** as a recorded job that takes a heavy slot. So one set of
//   shell rules holds for every agent.
// - **The call means the same in PowerShell and in bash,** because the hook is not told which of them
//   runs it. Both take a word in single quotes as it stands. bash has no `LASTEXITCODE`, so its `exit`
//   gives the last status too.
// - **The command stays readable.** Codex's reviewer judges the rewritten call, so it must read what
//   runs. Only `ESCAPED` is percent-encoded: the quotes and the backslash, which Windows PowerShell
//   mangles in an argument, `%` itself and the control characters.
//
// `original` takes the agent's command back out of what Codex says it runs.

import { words } from "../jobs/words.ts";

/** What is percent-encoded: control characters, `%`, `\`, the double quotes and every character PowerShell reads as a single quote. */
const ESCAPED = /[\u0000-\u001f%\\"'\u2018-\u201f]/g;

/** The call that runs the agent's `command` of session `session` through the wrapper of the kit at `main`. `bun` is the one on `PATH`. */
export function rewrite(command: string, session: string, main: string): string {
  // `encodeURIComponent` leaves the plain single quote as it is.
  const quoted = (text: string) => `'${text.replace(ESCAPED, (c) => (c === "'" ? "%27" : encodeURIComponent(c)))}'`;
  return `bun '${main.replaceAll("\\", "/")}' sh --session ${quoted(session)} ${quoted(command)}; exit $LASTEXITCODE`;
}

/** The text `rewrite` encoded as `word`. */
export function decoded(word: string): string {
  return decodeURIComponent(word);
}

const REWRITTEN = /^bun '[^']*' sh --session '[^']*' '([^']*)'; exit \$LASTEXITCODE$/;

/** The command in `shown`, the shell call as Codex names it: the last word of `"…powershell.exe" -Command '…'`, and the agent's own command when the guard rewrote it. */
export function original(shown: string): string {
  const parts = words(shown);
  const script = parts !== null && parts.length >= 3 && /^-(?:command|l?c)$/i.test(parts.at(-2) ?? "") ? (parts.at(-1) as string) : shown;
  const found = REWRITTEN.exec(script)?.[1];
  return found === undefined ? script : decoded(found);
}
