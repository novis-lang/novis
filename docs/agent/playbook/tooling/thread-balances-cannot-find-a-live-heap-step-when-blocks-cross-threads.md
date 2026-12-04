- **Thread balances cannot find a live-heap step when blocks cross threads.** A compile on
  one thread and frees on another moved each balance by megabytes, around a 48-byte step.
  A temporary table of every live block in `Accounting`'s alloc, free and realloc, dumped at
  each rest and diffed by address, showed the step. Keeping a backtrace only for the size that
  stepped named its owner in one run. See `crates/nvs-runtime/src/budget.rs`.
