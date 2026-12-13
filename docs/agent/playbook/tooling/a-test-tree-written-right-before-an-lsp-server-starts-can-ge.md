- **A test tree written right before an LSP server starts can get a watch event for every file on
  macOS.** FSEvents reports writes made just before the watch started, so the loop takes a
  `workspace/didChangeWatchedFiles` the test never sent, and only a loaded runner shows its work.
  Send that event yourself right before the step under test, as
  `a_watch_event_for_files_nobody_wrote_queues_no_index_work` does in `crates/nvs-lsp/tests/walk.rs`.
  `until: gone crates/nvs-lsp/tests/walk.rs:a_watch_event_for_files_nobody_wrote_queues_no_index_work`
