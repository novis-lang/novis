- **A new `Core` member needs an arm in its module's `address` match, or every program panics at
  startup.** `retryAfter`, `jobs`, `retry` and `JobStatus::id` were registered and tested, and
  every `nvs` binary then panicked with "registers ... with no implementation address" before it
  ran a line, because a Rust test that calls the function directly never resolves the symbol. Add
  the arm beside the member's neighbours (`crates/nvs-stdlib/src/queue.rs`, `fn address`) and run
  one example on `target/release/nvs.exe` before the commit. until: never
