- **`looper check --name steady-walks` prints only `exited 1`, and one 200-walk run takes 15 to 19
  minutes.** Run the check's own command with `run_in_background`, its output in a file under
  `.agent-tmp/`, and read it with `grep`. Run the Windows and `--linux` walks side by side. A trace
  appended to `../walk-trace.txt` lands under `.agent-tmp/lsp-start/`, because the server's cwd is
  the tree; a test run writes it under `crates/`, so delete it there. See
  `tools/nv/cmd/lsp-start.ts` `sample`.
