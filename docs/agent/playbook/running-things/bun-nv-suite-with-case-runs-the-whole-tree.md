- **`bun nv suite <tree> --case <file>` runs every case in the tree, not the one named.** It printed
  `nvs test --cases: 4106 case(s)` and ran past ten minutes, twice, for one new `.nvst`. To check a
  case you wrote, build and run `target/debug/nvs test <case.nvst> ...` from the repository root:
  three zip cases, one with a 32 MiB entry, passed in seconds. A goal's check that names `--case`
  is the driver's to run. See `tools/nv/cmd/suite.ts`.
  `until: gone tools/nv/cmd/suite.ts`
