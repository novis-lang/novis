- **A single-quoted pathspec in Bun's `execSync` matches nothing on Windows, and the script reports
  nothing wrong.** In `case-options-and-retry-hints`' stage 3, a scratch script ran
  `execSync("git diff -- '*.md'")` and printed no lines, because `cmd.exe` passes the quotes through
  and git reads `'*.md'` as a literal name. Pass the arguments as an array with
  `spawnSync("git", ["diff", "--", "*.md"])`, and test a filter on an input it must match before
  trusting an empty result. See `tools/nv/lib/` for the scripts that already call git this way.
