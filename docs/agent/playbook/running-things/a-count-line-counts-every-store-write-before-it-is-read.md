- **A `--count` line counts every file-system read and write made before it reads the counters.**
  Moving `nvs run`'s manifest write into the back end, ahead of the line, added 8 `stat` and one
  store write to the work-matrix `run` rows for the same work; reading the counters before the
  part writes dropped 33. The back end reads them once the code and parts are written and before
  the manifest (`back_end::Output::files`, printed by `with_codegen_at`). When a step moves across
  the line, rerun `bun nv work-matrix --only <command>` and compare columns. See
  `crates/nvs-cli/src/back_end.rs`.
  `until: gone crates/nvs-cli/src/back_end.rs:pub(crate) files: nvs_diagnostics::work::FileWork`
