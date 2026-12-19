- **A long idle does not unload the program of a production server, so a wait for the `rests` count can
  hang.** Only a development server unloads at the long idle. Any other waits an hour
  (`UNLOAD_IN_PRODUCTION`), and a long idle with no compile since the last one frees nothing. In a
  server case, move the clock with `idle 1 3630`, as `Served::past_the_long_idle` in
  `crates/nvs-cli/tests/zero_growth.rs` does. `until: gone crates/nvs-cli/src/script.rs:UNLOAD_IN_PRODUCTION`
