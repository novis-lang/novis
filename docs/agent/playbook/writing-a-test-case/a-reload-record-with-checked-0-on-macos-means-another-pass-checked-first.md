- **A reload record with `"checked":0` while `compiled` moved means another pass checked the file
  first.** Nightly 47011566395 failed three reload cases on macOS alone, and the push run passed
  them. A file is counted only where `Graph::check` finds a moved read, so a compile that checked it
  and wrote no record leaves the reload's count at `0`. The first lead is the mount pass, which
  compiles when a directory moved. Log which pass checked the file before changing the test. See
  `crates/nvs-cli/src/serve/mounts.rs`.
  `until: gone crates/nvs-cli/tests/incremental_reload.rs:fn a_body_edit_reload_checks_one_file`
