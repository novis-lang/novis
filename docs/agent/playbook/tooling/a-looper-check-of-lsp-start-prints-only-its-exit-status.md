- **`looper check --name steady-walks` prints only `exited 1`, and one 200-walk run takes 15 to 19
  minutes.** In `editor-at-speed` stage 9, the first check run gave no figures, and a second run
  was needed to see them. Run the check's own command with `run_in_background`, and send its whole
  output to a file under `.agent-tmp/`. Read it with `grep`, because the server's messages fill
  most of it. Run the Windows walk and the `--linux` walk side by side. A sample every 50 walks
  read a 20-walk transient as growth, so pass `--every 10`. To learn why, append the session's
  table sizes at each `didOpen` to `../walk-trace.txt`, which is under `.agent-tmp/lsp-start/` because
  the server's cwd is the tree. A test run writes that file under `crates/`, so delete it there.
  See `tools/nv/cmd/lsp-start.ts` `sample`.
