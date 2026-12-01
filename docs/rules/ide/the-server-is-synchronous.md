`crates/nvs-lsp` is a library plus a thin `nvs lsp` subcommand speaking LSP over stdio, built on
rust-analyzer's `lsp-server` and `lsp-types` — pure Rust, no build script — with `serde` and `serde_json`
from the workspace. No tokio, no tower, no `async-trait`: `rule:concurrency/one-scheduler` is why, and the
manifest-policy test is what pins it.

Concurrency is a thread and a channel, which is the shape `lsp-server` hands over and the shape the rest
of the project already uses: a reader thread, a writer thread, and one analysis thread that owns the
document store. Speed comes from doing less on that thread and from stopping early, never from a second
thread that answers.

**A newer message stops running work at the next unit.** The thread looks at the channel at each stop
point: between two results a request's settle files, from the workers or from its own turns, after that
settle and before the answer, before an edit's analysis starts, and between that analysis and its
publish. It moves what the channel holds into its backlog and keeps the order the client sent, which
costs one non-blocking read per stop point. A queued `didChange` stops a request that reads the whole
tree, answered `ContentModified` (-32801). A queued `$/cancelRequest` naming the running request stops
it, answered `RequestCancelled` (-32800). A request the thread has not reached yet gets the same two
answers with no work. The client asks again for what it still needs. A stopped settle keeps every
result it filed, and its waiting entries go on waiting, so the next settle starts where it stopped. An
edit's analysis is not started when a newer edit of the same document is queued, and one overtaken
while it ran publishes nothing, because its result is about a document version nobody is looking at any
more (`crates/nvs-lsp/src/server.rs`, `reanalyse` and `publish`). The newer edit analyses the same path
and publishes, as a keystroke inside the debounce window does. Without the stop, each request between
two held-down keystrokes runs the analysis the next keystroke replaces, and the debounce merges nothing.
A request that carries its own text is about that text and is answered.

**An interactive request costs what it reads, and no request waits for the whole queue.** On a settled
tree, every interactive request does the same work at 20 and at 160 files, which
`crates/nvs-lsp/tests/walk.rs` counts. A waiting entry keeps its files' declarations, because their
text did not change. Only what a use in them resolved to can be behind, and a use that could resolve to
a name is one the file's check recorded as used or missed under that name's last segment. So
references, implementation, rename and the type and call hierarchies settle only the waiting entries
whose files the index posts under the name's last segment, and under its class's for a member
(`SymbolIndex::settle_names`). A method whose name starts with `__`, such as a constructor, can run with
no use written, and settles the whole queue. So does any request while an entry whose own file is not
indexed yet waits, such as during a first build, because that entry may index any name.
`workspace/symbol` reads declarations alone. `nvs/checkWorkspace` and a command read the whole tree: a
developer asked for the whole tree, and a command's engine is `nvs code`'s. A request
reads a revision, not one `stat` per file it depends on (the same rule).

**The store has one revision, and every change it learns of raises it** (`Documents::raise` in
`crates/nvs-lsp/src/document.rs`): an edit, an open, a close, and every path a watcher reports,
whether the client watches or the server does. A kept analysis is used again only at the revision it
was kept at. A request names its document by the path the URI spells, and the index keys every file
under its canonical path. That path is resolved once per revision on the server's thread
(`key_of`), so a request on a settled tree makes no `canonicalize` call. The cache spends one pair of
paths per distinct path asked, at most one per file of the tree, and every raise frees it. A path
that is its own canonical form is not cached, because it may name a file that does not exist yet. The
client is asked to watch every `nvs.toml` too, because a kept analysis was typed against one, and a
revision must cover every path a kept result read. A file another program writes is seen when its
watched change arrives, not at the next request.

**A keystroke sends what changed, and an answer sends what moved.** The server declares incremental
text sync and applies each range to its copy of the text, in the negotiated position encoding, with the
offsets `nvs_diagnostics` computes (`rule:ide/positions-have-one-home`). The parse stays whole-file.
Semantic tokens are answered by range and by delta: a full answer is kept per open document under a
result id, which is the store's revision, and a delta answers the one run of tokens between the longest
common start and end of the two answers. It spends one token array per open document, freed on close.
The hash of the last lens answer sent for each open document is kept too, 32 bytes each. After an
edit's analysis and after a settle, each such document is answered again, and
`workspace/codeLens/refresh` is sent only when a hash moved. A body edit sends none
(`crates/nvs-lsp/tests/walk.rs`).

**The index's waiting entries are analysed on worker threads** (`crates/nvs-lsp/src/workers.rs`). There
are as many workers as cores but one, and at least one. They start when an entry waits and stop when none
does, so a settled server has no worker thread. A worker keeps its own check session and its own
configuration cache, and keeps them between jobs. Each job carries a copy of the open buffers' text and
the lenders, shared and read-only, and the server's pins and parses, shared, read-only and copied on
write. Before the first job the server pins every file of the tree, so a file has one id on every
thread. A worker reads a parse from the server's before it parses, and returns the parses it made,
which the server files before its next job, so each file is parsed once per settle. The workers compute the results the change graph sends them and return them, and the graph files them on
this thread (`rule:ide/one-change-graph-answers-every-caller`). The workers split one entry's graph between them: an entry whose
graph the index does not know is sent as a plan, which resolves the graph and checks no body, and the
graph's files that no entry indexed and no entry in flight claims are split into one part per worker,
in path order. A part checks the bodies of its own files and builds their records. Entries are split in
path order, so each file's bodies are checked once per settle, by the first entry to reach it, whatever
the number of entries that read it and of workers. The claims are kept on the server's thread. A worker
returns what it found, which owns everything it holds, and touches no shared mutable state, so nothing
on the analysis path takes a lock. The store, the index and every answer stay on the one thread. It
joins an entry's parts at its turn, in entry path order, and makes the serial loop's decision there, so
the index is the serial one, byte for byte. A file's `errors` flag counts only the errors of its own
parse, declarations and bodies, because a part has only some of the rows a pass over several files
reads. An entry is analysed again when something it relied on moved after its jobs were sent: a file it
read was edited, a file it took as indexed was dropped, or its graph has a file no part checked. The
open documents are still analysed on the one thread, before the answer that needs them. It costs one session and one configuration cache per
worker while entries wait, one extra resolve of a graph per plan, and one set of paths per part. That
memory buys a cold index on every core. On twelve copies of the registry's library, each copy with its
own entry (972 files), with 15 workers, a cold index parses and checks 972 files and peaks at 786 MB paged, 463 MB
private once it settles. When each worker checked every body it read, the same index peaked at 5752 MB.
A surface edit checks each of the 972 files once more, and its run peaks at about 1 GB paged. The live
bytes after each edit stay at the settled 228 MB. A worker hands its allocator's cached blocks back
before its thread ends, and returns its heap's empty pages to the system with them. The server's thread
returns its own empty pages before each indexing run's `end` (`crates/nvs-lsp/src/progress.rs`), so a
run's freed memory is not kept while the server waits. Under mimalloc, on six copies (486 files), a cold
index settles at 333 MB resident on Linux and 389 MB private on Windows, against the platform heap's
633 and 272 MB. 160 edits of a public constant end at 234 and 265 MB, against 270 and 261 MB. The peaks are higher,
about 770 MB and 1 GB against 634 and 526 MB, because each worker's heap keeps its pages while the run
lasts. Those 160 edits cost about 10% more CPU time on Linux and 5% more on Windows: secure mode's checks
cost that time, and security outranks latency (`rule:programs/memory-priority`).

The server holds one document store on one thread, so an async runtime would schedule nothing. Taking one
would put tokio, tower and `async-trait` into every later dependency review and every build, for a process
that never has two analyses running at once.

**Declined:**
- **`tower-lsp`.** It brings tokio into a workspace that has no async runtime, for a server whose state
  is one store on one thread.
- **JSON-RPC written by hand over `serde_json`.** The framing is only a `Content-Length` header, but the
  message structs `lsp-types` carries are the real content of the dependency, and writing them again is a
  maintenance surface with nothing gained.
- **One parse cache shared by every worker, behind a lock.** A lock on the analysis path costs every
  analysis latency to save memory, which is the wrong direction.
- **A setting for the worker count.** Nobody asked for one, and a fixed rule is one thing less to tune.
- **A cap on the worker count to bound the memory of a cold index.** The memory grew with the workers
  because each one checked every body it read again. A cap hid that cause and slowed the cold index on
  every machine. Each body is now checked once per settle, so more workers split the same work.
- **A second thread that answers requests while the first checks.** It needs a lock on the analysis or
  a copy of it, and this rule declines both.
- **An incremental parser.** It is a second parser that must agree with the first, for a parse that is
  already milliseconds per file.
- **Answering a request from a stale analysis while a newer edit is queued.** The answer would point at
  text that no longer exists.
- **A time debounce on `nvs/redactions`.** One request in flight per document bounds the queue without a
  delay.
- **A stop between the functions of one file's check.** One file checks in milliseconds, and the graph
  keeps one check output per file. A stop inside a file needs an output per function, a second unit of
  caching, for a gain smaller than a keystroke's time. An edit stops before its analysis and before its
  publish.
