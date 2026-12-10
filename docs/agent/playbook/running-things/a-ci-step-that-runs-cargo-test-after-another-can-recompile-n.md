- **A CI step that runs `cargo test` after another can recompile `nvs-cli` for minutes although an
  earlier step built the same target.** `nvs-cli`'s build script watches `.git/index` for its dirty
  marker, and a step that writes the index makes the next cargo call rerun it. Read the step's
  `Compiling nvs-cli` line before raising a timeout, and set `NVS_BUILD_COMMIT` on the job, as
  `.github/workflows/ci.yml`'s `cost-guards` does. See `crates/nvs-cli/build.rs`, `commit`.
