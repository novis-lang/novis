- **A step in `zero_growth`'s HTTP client kind on macOS needs a `blocks` build's report, not a wider
  bound.** It stepped 3,283 bytes once, and the long idle between two readings is the likely cause,
  not shown on macOS. Each kind now starts just after a long idle. If the step comes back, take
  `Served::report` of a `blocks` build on macOS, which names the thread and site that grew. See
  `crates/nvs-cli/tests/zero_growth.rs`, `every_request_kind_grows_nothing`.
  `until: gone crates/nvs-cli/tests/zero_growth.rs:every_request_kind_grows_nothing`
