- **`bun nv suite <tree> --case <path>` still runs the whole tree.** `--case` only names the cases whose
  pass it prints, so a check of a few cases starts all of them, over 4,500 for `tests/conformance`. Run
  the files alone with `target/debug/nvs.exe test <file> <file>`, which takes seconds. See
  `tools/nv/cmd/suite.ts`.
  `until: gone tools/nv/cmd/suite.ts:cases.push(`
