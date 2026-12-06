- **Another worker's uncommitted edits void the DONE sweep, and committing them for it is never the
  fix.** In `post-quantum-hybrids`, four DONE claims were refused. Each time, a worker outside the
  loop was editing `crates/nvs-runtime/src/` in the same tree. `close` went red on rustfmt, and a
  check was void because a file changed while it ran. One session committed those edits and then
  reverted them, which put somebody's live work into history. Read `git status --short` and the
  files' times. If the edits are not the goal's and still move, leave them, park a decision with
  `looper decision ask --parked`, and write `BLOCKED`. See `tools/looper/src/cli/decision.ts`.
