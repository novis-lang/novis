A process's memory comes back to where it started. `nvs serve`, `nvs lsp` and `nvs test --watch` give
back everything unused or cold once a burst of work is over, and no request, reload, edit, command or
job leaves a byte behind. Even a few kilobytes per operation add up over a process that runs for weeks,
so no bound per operation is allowed: `programs/memory-priority`'s *O(in-flight), not O(served)* is
held for every run. A leak is growth with the run count. A fixed offset of at most 1536 bytes between
two readings at rest, from which thread made a block, is not one.

**Two figures, and only one of them is exact.**

- **The live heap is exact, to the byte.** Every allocation passes through Novis's allocator layer
  (`budget::Accounting`), so the process's live heap is a count. `budget::process_live_bytes` sums
  every thread's balance, the balance a thread left when it ended included, through a registry of the
  per-thread counters. It costs one pointer per thread, and a sum only when it is read. The request
  path does not change.
- **The system's figure shows no trend.** The resting private memory moves by 4 KiB pages, by the
  allocator's own choice to keep or return them, and by the binary's pages coming and going, so it can
  show a trend and never a byte. Ten bursts, each followed by the long idle, leave the median of the
  last three rests at most 1 MB above the median of the first three. A median of three drops one
  outlier at either end. A burst runs hundreds of operations, so a kilobyte per operation shows as
  megabytes.
- **Every collect at rest purges what it freed.** mimalloc gives freed memory back in a purge about
  10 ms after the free, and a waiting thread runs none. Purges left waiting made the rests swing
  between two states 15 to 25 MB apart at one live heap. With mimalloc's purge delay set to 0, the
  swing was gone. So `alloc::return_freed_memory` collects twice, and holds one lock (`COLLECT`)
  for its forced collect, because a forced purge that finds another thread purging is skipped. The
  doc comment there is the home of the reasons.

**Measured, ten bursts on the 16-copy tree in development mode, with the collect above:**

| Check | Trend of the private bytes | Rests after burst 1 | Live heap, burst 1 to 10 |
|---|---|---|---|
| `rest-serve`, Windows | +0.23 MB | 92.7 to 95.5 MB | 0 bytes |
| `rest-serve-linux` | +0.41 MB | 69.7 to 76.2 MB | 0 bytes |
| `rest-lsp`, Windows | not run with the collect above | — | — |

Before it, the Windows rests read 94 to 121 MB, and the Linux rests 64 to 92 MB.

**What is still open.**

- `rest-lsp` takes about 10 min per burst, so ten bursts take about 100 min. Its check allows 9000 s.
  Its trend goes in the table above, pass or fail.
- A walk of one file set after another once left a step in the language server's rest, fixed at
  the lenders (`Documents::long_idle`). If another set shows a step, it is traced under
  `--features blocks` in WSL, with a dump before the server starts.
- A request that compiles an unloaded program holds its core for the compile, about 1.9 s on the
  16-copy tree, and every other request on that core waits. Compiling on the watch thread, with the
  request waiting on the compile's single flight, would free the core.
- A scheduled run stopped by `[limits] wall_time`, and a request stopped by its memory limit before
  its program ran, write no log record with the reason. A running program's stop writes one.

**The baseline is what the process holds after its first long idle.** A process starts, does its
first work and reaches its first long idle. Every one-time table, such as the `Core` name table, is in
the baseline once. After every later long idle the live heap is back at the baseline, within the
`OFFSET` below, whatever ran in between.

**Every operation grows nothing with the run count.** The growth suites,
`crates/nvs-cli/tests/zero_growth.rs`, `crates/nvs-lsp/tests/lsp_zero_growth.rs` and the round cases
of `crates/nvs-cli/tests/cold_memory.rs`, run each operation kind twice to warm up and 200 times more.
Each reads the live heap at rest after runs 2, 52, 102, 152 and 202, and fails when the last reading
is more than `OFFSET` = 1536 bytes above the first. The message names all five readings, so a trend is
visible. `nvs_test::growth` is the home of both figures.

- **Why an offset.** A reading at rest can sit up to about 1.5 KB off another, from which thread
  built a record or which per-thread block exists at that moment. macOS read `-1526`. That offset
  does not grow with the work done, and chasing it fixes nothing a process running for weeks would
  feel.
- **Why 200 runs.** A leak of one 16-byte block per run adds 3200 bytes. With the worst offset
  pulling the other way, the last reading is still 1664 bytes above the first. Fewer runs lose that.
- **A case of one event has no run count**, such as a server's first connection and job, or the
  first request on each core. It reads the heap before and after, and the same `OFFSET` judges the
  two once. A one-time residue is not growth.

The test time is spent on purpose: about 20 times the runs of a comparison of two readings, within
the floor checks' 3600 s. Each suite uses small apps of a few files. The suites are on the floor
(`serve-heap-flat-over-runs`, `lsp-heap-flat-over-runs`), so a later change that leaks fails its own
goal's gate. The kinds:

- **`nvs serve`:** every kind of request in a test app (a plain page, a database query, an HTTP client
  call, a session, an upload, a template, a JSON body); every failing one (a thrown error, a 404, a
  refused access); a cancelled request, a request stopped by its memory limit and one stopped by its
  time limit; every kind of reload (a body edit, a method edit, an edit that fails, a compile that is
  stopped); `nvs reload`; and a scheduled job.
- **`nvs test --watch`:** one watched run.
- **`nvs lsp`:** every request kind the editor sends, every edit kind, an open and a close, and a change
  on disk.

The error, cancel and limit paths are in the list because a leak hides on a way out that tests rarely
take: every way out releases what the normal one does.

**Two idle times, both constants.** The short idle is 30 s with no request, edit, compile or job. The
long idle is 10 minutes. Each is one deadline on a wait the process already does, so neither adds a
wake. A test-only hook moves the idle clock, so no test sleeps for it.

**A server with no `[[schedule]]` entry runs no ticker pass while idle.** Its ticker waits for the next
reload or the drain with no deadline, and in 3.5 s of idle it makes no pass
(`a_server_with_no_schedule_runs_no_ticker`, read through `heap 1`'s `ticks`). A reload wakes it once,
and a reload that adds the first entry arms it then. A ticker with entries wakes once a second. The
queue's crew and the exporters' watch on the core that ticks still look for a reload once a second.

**The short idle frees what is cheap to rebuild:**

- every full analysis result no open document needs, and every result of a closed document;
- the language server's worker threads, which the next job starts again;
- the semantic tokens and code lenses kept for closed documents;
- each server core's cached allocator blocks: a core that ran no turn of a request or job task for
  the short idle calls `budget::release_pooled_blocks` before it waits again, once, and again only
  after more work. The scheduler counts those turns with one add, and reads the idle clock only
  when the core is about to wait. Before it, the core frees every constant array set
  (`rule:classes/a-constant-value-is-folded-when-the-program-compiles`) whose program version is
  unloaded and that no running request holds: one pass over the core's sets;
- the lists `nvs serve`'s compile check keeps on its thread between files, such as the buffer of the
  last record it wrote (`nvs_lsp::free_thread_spares`). A compile's store writes are made by the
  request's thread or by this one, so a kept buffer made the heap at rest depend on which came first;
- and then `budget::return_freed_memory`, once.

**The long idle drops the whole analysis state and every program nobody used.** The change graph's
compact results, the type table, the interner and the kept code go, and they are read back from the
data folder's store (`packaging/a-warm-hit-skips-codegen-not-the-front-end`) by the next change or
request, which reads only what it needs. Nothing that grew with the work survives the long idle, so the
resting heap does not depend on history. In the editor, a settle writes the record of each file whose
text is on disk as soon as it is published, so between two idles only the files of an unsaved buffer
wait for a write, and the long idle drops them with the rest
(`ide/one-change-graph-answers-every-caller`). A program unit no request used in the long idle leaves the
table once no request holds it (`config/a-request-keeps-the-unit-it-resolved`). Its next request
compiles it as a first request does, with the front end of every unchanged file skipped by the store.
That load keeps each file's text with the stamp it had before the read, as a cold compile does, so
the first edit after it reads only the files that moved. The pass the load starts sets the
program's watches before it looks at the disk. So an edit saved right after the load is found by
that look or by the watcher.
The load keeps no lowering, since its load view has no file's shape, its rereads or its hand cuts.
The first edit after it reads, once each and on the compile pool, each file's check record and
lowered part, the program's part and the edited program's code list: about three store reads per
file (`the_first_edit_after_an_unload_reads_each_stored_part_at_most_once`). Reading them in the
load would put that work on the first request's path.
The open documents' results stay: the developer is looking at them.

`nvs lsp`'s analysis also ends at the long idle after editor work. Once the drop above is done, the
analysis process tells the language server's front, which replaces it with a new one that reads its
state back from the store (`ide/the-analysis-runs-in-a-child-the-front-replaces`). The new process
returns what the allocator kept and what no counter sees. The drop stays, and is the whole mechanism
when the analysis runs alone.

A development server unloads a program at the long idle. A production server, and `nvs run`'s
`spawn script` children, unload one after an hour with no request: the next request compiles from the
store, which always costs more than a warm hit's one lookup, so production pays it at most once an
hour per program. A use is one relaxed load per request on the unit, and a write only when the
compile check cleared it since; the check's thread keeps the times, so the request path reads no
clock and takes no lock.

A program a `[[schedule]]` entry names is never unloaded for being idle, and a reload that changes
the entries changes the set. Its run then starts on time and compiles nothing on the core that ticks.
The cost is that program's code and tables for the life of the process, which is what the process
held before it first went idle, and one path per entry. Unloaded, a nightly job compiled on the core
its requests share, at the moment it was meant to run.

One fallback, taken only on a measurement. If reading the analysis state back costs the next
change more than the work it saves on the large tree, the compact results stay and are counted in the
baseline as a fixed size per file; the type table and the interner still go, because they grow with
every new name.

**Every process-lifetime cache is bounded by a constant or freed at the long idle.** A `static`, a
`OnceLock`, a `thread_local!`, a `Box::leak` or a global map that grows with input and lives for the
process is a leak, and is fixed. § *The caches* below lists each one with its bound.

**Every connection pool closes an idle connection.** The database, the HTTP client, mail and file
transfer pools each close a connection idle past its idle time, and a pool without one closes it after
60 s. An idle pool holds no connection. Every pool has one: `lifetime` for the pool the database,
LDAP, mail and file transfer share (`[db.<name>.pool]` 30 min from the connect, and mail also closes a
session unused for 30 s), and
`pool_idle_timeout` (30 s) for the HTTP client. A core does not wait for a request to close one:
before it waits with nothing ready, it calls `nvs_runtime::pool::close_idle`, which closes every
connection whose idle time ended and bounds the wait by the next deadline. Cost: one scan of a
handful of entries per wait, and one wake of a quiet core per deadline.

**A core closes every pooled connection at its long idle.** Once a core ran no work for the long idle,
`close_idle` closes every connection it pooled, whatever its idle time, and each pool's empty store
frees its room. A database connection is kept 30 minutes otherwise, so a connection the first job
opened after the baseline stayed in every later rest, and the baseline depended on which cores had
pooled one. Cost: the first request after a long idle opens its connection again, with a handshake.
A process with no work for ten minutes pays it once per pool.

**Nothing a first request or job makes is kept for the process.** A table or a string a server keeps
for its lifetime is made at its start, or freed at the long idle: the data folder's reserved folders
(`nvs_runtime::capability::resolve_reserved_folders`), each core's channel wait state
(`make_channel_wait_state`), and the app folders a publish works out (`Published::forget_folders`).
SQLite's session statements are built at each open. Made on first use, each one is in the live heap of
every rest after that use and of none before it, so the baseline would depend on what ran. The first
scheduled job of `bun nv serve-mem --copies 16` showed this as a 1312-byte step.
`the_first_connection_and_job_leave_nothing_at_the_long_idle` holds it.

**LeakSanitizer runs in CI.** The ASAN jobs run with `detect_leaks=1`. Every allocation that lives for
the process on purpose has a named entry in `tools/asan/lsan.supp` with its reason and its bound, and
`bun nv lints` fails an entry with no reason. `bun nv deep` runs the same job locally. LeakSanitizer
finds memory nothing can reach, and the zero-growth suites find memory that is reachable and should not
be, so both run.

**A test that finds growth has found a leak.** Its owner is found with the per-thread balances and the
counting layer's allocation sites, and fixed. A bound is never raised and an operation kind is never
dropped to make a suite pass.

**Memory:** it spends one pointer per thread for the registry of counters. It buys a resting process
that holds its baseline and nothing more: the short idle frees the warm state, and the long idle frees
everything that grew with the work.

**The caches.** Each process-lifetime cache, with its bound or the idle that frees it:

*Grow with names the configuration gives, and are emptied at the long idle.* Each one registers
with `nvs_runtime::long_idle` when it first stores an entry, and `nvs serve`'s and `nvs lsp`'s long
idle calls `long_idle::free_caches`. A user that holds an entry keeps its own shared copy. The next
use after a long idle reads its file or fetches its token again, once per quiet spell.

- `crates/nvs-host/src/tls.rs` `BUNDLES`: a parsed CA bundle per path.
- `crates/nvs-stdlib/src/mail/dkim.rs` `KEYS`: a parsed DKIM key per key-file path.
- `crates/nvs-stdlib/src/mail/oauth.rs` `CACHE`: an OAuth token per mail block name. A quiet process
  then also holds no bearer token.
- `crates/nvs-cli/src/worker/snapshot.rs` `WATCHES`: one entry per queue connection a worker counted.
  The next count writes the connection's snapshot again.

*Grows with names the configuration gives, and is bounded by a constant.*

- `crates/nvs-stdlib/src/ext_record.rs` `RESOURCES`: an extension resource class name and a leaked
  class table per name any loaded set declared, at most `RESOURCES_MAX` (1024) names. Past it, a guest
  that returns a resource of a new class fails that call. The table is not freed at the long idle: an
  instance points at its table with no count, a connection can keep one past the long idle, and
  `clone` makes an instance without passing the code that would count it, so a freed table would be a
  use-after-free. The constant's doc comment holds the decision.

*Grow with work, and are capped or freed.*

- `crates/nvs-runtime/src/budget/gauge.rs:374`: the gauge chunks, leaked, reused through an `owned`
  flag. Bounded by the peak number of threads at once.
- `crates/nvs-stdlib/src/cache.rs:1203` `MEMORY`: `Core\Cache::memory()`, a byte cap per shard,
  evicted by write age. `cache.rs:1495` `FILLS`: the fills in flight, released on every ending.
- `crates/nvs-stdlib/src/topic.rs:405` `SUBSCRIBERS`: weak inboxes per topic, swept at twice the last
  sweep's count. `crates/nvs-stdlib/src/channel.rs:246` `WAITERS`: removed by each waiter.
- `crates/nvs-stdlib/src/bus.rs:179` and `crates/nvs-runtime/src/metrics.rs:951` `CORES`: one entry per
  live core.
- `crates/nvs-runtime/src/logfile.rs:74` `OPEN`: weak log files, pruned on every open.
- `crates/nvs-config/src/capture.rs:307` `TABLE`: the armed captures and at most `ENDED_MAX` ended ones.
- `crates/nvs-server/src/trace.rs:562` `WARNED`: at most 64 hosts. `crates/nvs-server/src/otlp.rs:350`
  `QUEUE`: at most 8192 spans. `crates/nvs-runtime/src/spool.rs:2212` `OUTPUT`: at most `OUTPUT_MAX`
  bytes.
- `crates/nvs-stdlib/src/cldr.rs:694`: at most 64 date patterns per thread.
  `crates/nvs-stdlib/src/regex.rs:1060`: at most 256 compiled patterns per core.
- `crates/nvs-runtime/src/pool.rs:246` (`IDLE`, `LIVE`, `WAITING`) and
  `crates/nvs-stdlib/src/http/pool.rs:58` `IDLE`: the connection pools, bounded by their `idle` and
  `max` caps, and each connection closed when its idle time ends. `crates/nvs-runtime/src/pool.rs`
  `STORES`: one slot per idle store kind, at most 2.
- `crates/nvs-host/src/ladder.rs:168` `HANDLERS`: at most 4 per core.
  `crates/nvs-stdlib/src/ldap/mod.rs:191` `SCHEMAS`: one per configured block per core.
- `crates/nvs-lsp/src/document.rs:201` `KEYS`: rebuilt from the open buffers.
  `crates/nvs-hir/src/requires.rs:898` `PLANNED`: set and restored by a scoped guard.

*Bounded by a constant.* Every other `static`, `OnceLock`, `LazyLock` and `thread_local!` in `crates/`
is set once, holds one slot that a reload replaces, or holds a fixed-size buffer per thread. One
example of each: `crates/nvs-runtime/src/ctx/trace.rs:31` `EPOCH`, `crates/nvs-cli/src/extensions.rs:171`
`LIVE`, `crates/nvs-stdlib/src/instance.rs:1592` `CACHED` (1 KiB per thread). The class tables
`crates/nvs-runtime/src/callable.rs:1173` leaks are one per native body type per thread.

**Declined:**
- **A setting for each idle time.** No user needs another number, and an idle process costs nothing
  either way.
- **A bound of a few kilobytes per operation.** Any bound lets a leak pass, and the live heap can be
  read exactly.
- **The system's memory figure as the exact check.** It moves by pages and by the allocator's choices,
  so it can show a trend and never a byte.
- **Freeing only on memory pressure.** The system's signal differs per platform, and a quiet process
  should be small anyway.
- **Dropping the open documents' results at the long idle.** The developer is looking at them.
- **Restarting a process on a timer.** A timer ends a healthy process while it works. `nvs lsp`'s
  analysis is replaced at the long idle instead, when the user is away.
