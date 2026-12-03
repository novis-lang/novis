//! What a process gives back once its work stops (`rule:programs/memory-comes-back-to-its-baseline`):
//! after the short idle of 30 s, the warm state that is cheap to rebuild; after the long idle of
//! 10 minutes, the whole analysis state, the kept code and every program no request used; and
//! from every connection pool, each connection idle past its idle time.
//!
//! Every test here is named by the goal's `warm-idle`, `cold-idle` or `pools` check, and is
//! ignored until the stage that builds its mechanism. Each reads a hook that stage adds: the idle
//! clock moved through `nvs_runtime::budget::skip_idle_time` for the language server, which runs
//! in this process as `crates/nvs-lsp/tests/lsp_zero_growth.rs` runs it, a reload endpoint line
//! that moves a running server's idle clock, and a pool's idle time. So each body is written by
//! that stage, against the hook it builds, and until then it fails with the check it owes.
//! Nothing here waits on time: every idle deadline is reached by moving the idle clock.

/// Fails with the check a test owes until its stage writes it.
fn owed(check: &str) -> ! {
    panic!("not built yet: {check}")
}

/// After the short idle, the language server keeps a full result only for each open document.
#[test]
#[ignore = "fails until cold-memory-returns stage 4"]
fn an_idle_language_server_keeps_only_open_documents_full_results() {
    owed("the short idle frees every full result no open document needs");
}

/// After the short idle, the language server has stopped every worker thread.
#[test]
#[ignore = "fails until cold-memory-returns stage 4"]
fn an_idle_language_server_has_no_worker_thread() {
    owed("the short idle stops the language server's workers");
}

/// After the short idle, each server worker has called `release_pooled_blocks`.
#[test]
#[ignore = "fails until cold-memory-returns stage 4"]
fn an_idle_server_worker_returns_its_cached_blocks() {
    owed("a server worker whose queue stays empty for the short idle returns its cached blocks");
}

/// A heavy request fills its worker's cache. After the short idle the cache is empty again.
#[test]
#[ignore = "fails until cold-memory-returns stage 4"]
fn a_heavy_request_leaves_no_cached_blocks_once_its_worker_is_idle() {
    owed("the cached blocks a heavy request left are returned at the short idle");
}

/// A burst of every operation kind, then the long idle: the live heap equals the baseline taken
/// at the first long idle, to the byte.
#[test]
#[ignore = "fails until cold-memory-returns stage 5"]
fn after_the_long_idle_the_live_heap_is_the_baseline_to_the_byte() {
    owed("the long idle brings the live heap back to its baseline");
}

/// The first change after the long idle checks the same files a change in a warm process does.
#[test]
#[ignore = "fails until cold-memory-returns stage 5"]
fn the_change_after_a_long_idle_does_the_work_a_warm_one_does() {
    owed("the analysis state the long idle dropped is read back from the store");
}

/// A program no request used for the long idle leaves the unit table.
#[test]
#[ignore = "fails until cold-memory-returns stage 5"]
fn a_program_unused_for_the_long_idle_is_unloaded() {
    owed("the long idle unloads a program nobody used");
}

/// The next request to an unloaded program compiles it with the front end of every unchanged
/// file read from the store, and answers as before.
#[test]
#[ignore = "fails until cold-memory-returns stage 5"]
fn an_unloaded_program_answers_its_next_request_from_the_store() {
    owed("an unloaded program's next request reads its unchanged files from the store");
}

/// The database, HTTP client, mail and file transfer pools each close a connection that stayed
/// idle past the pool's idle time, so an idle pool holds no connection.
#[test]
#[ignore = "fails until cold-memory-returns stage 6"]
fn every_pool_closes_a_connection_idle_past_its_idle_time() {
    owed("every connection pool closes an idle connection");
}
