- **A socket wait that never fires may have had its timer replaced by a later one.** A task has one
  entry in `nvs_host::Timers`, and anything that calls `arm` after the socket's park overwrites it.
  Put a print with a backtrace in `Timers::arm` in `crates/nvs-host/src/timer.rs` and look for a
  later instant filed after the socket's: that is the caller to fix. until: never
