- **A thread a server's core starts runs on that core's one CPU on Linux, so spreading work over
  `available_parallelism()` threads there gains nothing.** A pinned worker's pool threads inherit
  its affinity mask, so `available_parallelism()` reads 1 and every thread they spawn shares one
  CPU. Pin each thread to its own CPU of `nvs_host::process_cpus()`, as `entries_of` in
  `crates/nvs-cli/src/cache/per_file.rs` does, and confirm the spread with a probe line before you
  time it. `until: gone crates/nvs-host/src/affinity.rs:process_cpus`
