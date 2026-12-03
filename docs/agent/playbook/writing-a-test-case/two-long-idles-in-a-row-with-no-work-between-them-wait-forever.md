- **Two `Editor::long_idle` calls in `crates/nvs-cli/tests/cold_memory.rs` with no work between
  them wait forever.** The `nvs/idle` notification is no work, so a server already at its long
  idle logs no second long-idle line, and the helper waits for it. Send a request or an edit
  before each reading; a `textDocument/documentSymbol` call is enough. A test that read the heap
  after each step hung for ten minutes this way.
  `until: gone crates/nvs-cli/tests/cold_memory.rs:fn long_idle`
