- **`cargo test --lib` never runs a unit test under `crates/nvs-cli/src/`, because `nvs-cli` has no
  lib target.** Its tests are in the `nvs` binary, and `--lib` reports them as filtered out with no
  error. In `one-back-end`'s stage 4, a goal check written as `cargo test --lib` named a test in
  `crates/nvs-cli/src/cache/per_file/record.rs` and could never find it. Write `cargo test --lib
  --bin nvs <filter>`, in a check's `run` too. See `crates/nvs-cli/Cargo.toml`.
  `until: gone crates/nvs-cli/Cargo.toml:[[bin]]`
