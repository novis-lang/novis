- **A registry test's reply over its 30 s `BOUND` has no found cause, and the slow part measured is a
  child's start.** It came once, in a whole-tree verify. One `nvs registry log append` took 1.4 s to
  reach its `main` and ran 5 ms. The write lock, the webhooks, the scheduled scripts and an inherited
  pipe are ruled out. If it comes back, time a child's creation, its `main`, its exit and the task's
  resume in that run. See `crates/nvs-cli/tests/registry_build.rs`, `BOUND`.
  `until: gone crates/nvs-cli/tests/registry_build.rs:BOUND`
