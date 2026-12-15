- **A one-time heap step of 24 bytes on Windows is often `parking_lot`'s parker backend.** In
  `wire-followups`' close, `the_front_grows_nothing_over_ten_replacements` was red in about 1 run
  in 20. The front's heap stepped by 24 bytes once, in a different round each time. The first
  thread that waits on a contended `parking_lot` lock makes the backend, and it is never freed.
  A `--features nvs-cli/blocks` run with `NVS_BLOCKS_TRACE=24` named it. A process whose rests
  compare to the byte parks once at start. See `crates/nvs-lsp/src/front.rs`, `park_once`.
  `until: gone crates/nvs-lsp/src/front.rs:fn park_once`
