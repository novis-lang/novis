- **A test that panics before its spawned `nvs` is owned by a guard leaves that process running,
  and a piped `cargo test | grep` then waits for it without end.** In `viewer-finds-services`
  stage 2, an `expect` in `Service::started` panicked after `spawn` and before `Self` existed, so no
  `Drop` killed the `nvs debug`. The orphan kept the pipe's write end open, and the run sat for
  30 minutes. Write a run's output to a file under `.agent-tmp/` and grep the file. In a helper that
  spawns, kill the child before every panic, or wrap it in its guard first. See
  `crates/nvs-cli/tests/debug_viewer.rs`, `Service::started`.
