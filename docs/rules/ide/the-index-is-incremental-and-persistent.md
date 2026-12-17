The language server keeps what it learned about every file of the tree for the whole session, and on disk
between sessions, so a keystroke costs what changed and not the project. A body-only keystroke in a library
that many programs autoload parses one file and checks one file's bodies, whatever the number of programs.
Any other keystroke checks that file and the files that can see what it changed, and no others.
A cold start with a valid index file analyses the open document's entry and the files that changed, and
nothing more. The editor still reports what `nvs check` reports for the open file: a cached analysis and a
fresh one agree after every kind of edit, which `a_cached_analysis_reports_what_a_fresh_one_does_after_every_kind_of_edit`
in `crates/nvs-lsp/tests/incremental.rs` pins.

**Work is counted, never timed.** An analysis reports `Work { parsed, checked }`, the files it parsed and the
files whose bodies it checked, and the index sums them over every analysis it ran, queued ones included,
because queued work is deferred work. Its `planned` is the most plans the workers ran at once, kept as the
larger of two counts rather than summed. The counters live in the analysis and the index, never in a global.
The counted tests run on a tree that `tests/incremental.rs` generates (`Blog`, `Shop`, then more programs
over one library `lib/Framework/`, or many one-file programs beside an extension), because a kept
fixture's only property is its shape.

**Five caches, each with one key.** They are the tables of the one change graph that
`rule:ide/one-change-graph-answers-every-caller` designs, where each key becomes a result's recorded reads.
The reach table below stays as the cutoff of a row: it names the readers a moved row touches.

- **A configuration tree** (`crates/nvs-lsp/src/tree_cache.rs`) is kept per list of root files, which every
  analysis finds again as `nvs check` does: the `nvs.toml` beside the document, else the data folder's. It
  is kept with the size and modification time of every path its reader touched: each file it read, each
  file it looked for and did not find, and each directory it listed. An extension set is
  kept per list of `.nvsx` paths and their `sha256`, with each `.nvsx` file's size and time, and with the
  BLAKE3 digest every file's key hashes in place of the set. A lookup reads the metadata of those paths and
  uses the kept answer only when all of them match, so an edit to `nvs.toml` reaches the next analysis. The
  snapshot for the document is built from the kept tree each time, because an `[[app]]` block matches one
  file. It costs one kept tree per distinct list of root files and one kept set per distinct list of entries,
  for the session, and one or two existence tests per analysis. A cold index parses each settings file once, where it parsed it once per file
  of the tree. A file written twice within the file system's time resolution with the same size is the one
  edit a lookup misses, the trade the index file's stamp makes too.

- **A parse** (`crates/nvs-lsp/src/parse_cache.rs`) is kept per canonical path with the BLAKE3 hash of its
  text, and replays the diagnostics its parse and `check_declarations` reported. The `nvs_hir` walk takes it
  through `&mut dyn Parses`; `nvs check` passes none. A file whose text changed is parsed whole, so this is
  not the incremental reparse `rule:ide/one-grammar-one-tree` gave up. Every file keeps its trivia and
  syntax index, because any file may be the next analysis's entry.
- **A file's check output** (`nvs_types::CheckCache`) is its part of the expression table, its diagnostics
  and its rows of the routes, commands, links and codec tables. `check_program_partial` walks the bodies of
  the files it is given and folds every other file's cached output, then runs every whole-graph pass over
  the folded result. Signatures and the whole-graph tables are built every time. `check_program_loaded` is
  the same call with every file walked, so there is one code path. An output is valid for its file's
  id and content hash, the surface rows of every declaration its walk used, whether each name it failed
  to find is declared now, every row of every class above the classes it declares, the extension set and
  the configuration (`crates/nvs-lsp/src/file_key.rs`). Which other files are in the graph, and the order
  they load in, are not in it, so a file read by many entries has one key. A file's anonymous functions
  are numbered within the file, so the order changes none of its output.
- **A declaration surface** (`crates/nvs-lsp/src/surface.rs`) is what another file can see, one hashed
  row per declaration, keyed by its symbol as the index writes it (`App\User::greet`). The graph row is
  the namespace, imports, `require` and `autoload` lines. Each type has a header row, an enum a cases row,
  a class a properties row of its property names in order, and each method, property, constant and case
  a member row with its doc comment, modifiers, type, default and signature. Each row hashes its
  attributes apart. A row leaves out bodies, spans, whitespace and the `//`, `#` and `/* */` comments the
  grammar skips; each skipped run between two tokens is one gap byte, so two tokens never run together. A
  `///` doc comment stays, because the checker reads its tags. Where visibility is unclear, a thing goes
  in a row: too much costs time, too little gives a wrong answer. The parse cache cuts the rows once per
  parse, and the index keeps them, with what each file's check used and failed to find, in `Indexed` and
  the index file.
- **An edit reaches the files that can see what changed.** `surface::diff` gives each row an edit added,
  removed or changed, and `SymbolIndex::reached_entries` (`crates/nvs-lsp/src/index.rs`) gives the files
  each reaches, besides its own:

  | What changed | The files it reaches |
  |---|---|
  | a private method or constant | the subclasses, whose finality and redeclaration checks read it |
  | a private property, or the properties row | the subclasses, and every file whose JSON or database codec reaches the class |
  | a protected member | the subclasses, at any depth |
  | a public member or enum case | the files that used it, and the subclasses |
  | an added member, case or type | the files that failed to find its name on the class or a class below, and the subclasses |
  | a class header or the cases row | every file that used the class or a member of it, and the subclasses |
  | a removed symbol | the files that used it, and the subclasses |
  | an attribute, or the graph row | every reader of the file: routes, commands, links and the graph are read across it |

  A use of a member is a use of every type its signature names and every constant its defaults read, so
  an edit to a constant a default reads reaches every caller. An edit queues only the entries that own a
  reached file, and each such entry's analysis checks the reached files it owns and leaves out the rest,
  whose records stay. A body-only edit, and a blank line, an indent or a comment between members, move no
  row and reach no other file. An entry that owns a file with no recorded uses, which an index file
  written before the uses existed has, is analysed whole. A closed file changed on disk is diffed against
  its kept rows at a start's load, and a refresh of a closed file that no analysis parsed yet queues every
  reader. `crates/nvs-lsp/tests/reach.rs` counts each row on a generated tree of 200 entry points.
  A private member reaches another file only where that file's check reads it: the derived codecs take
  every property in order (`rule:core-classes/derive-property-list`), constructor initialisation reads
  an ancestor's required properties, and a subclass's finality and redeclaration checks read the
  parent's members. `property<T>` and `propertyPath<C>` read public names only. A check found later that
  reads a private member from another file widens that member's row, and `crate::surface`'s module doc
  lists it. A member is missed on the class it was looked up on alone, so an added `P::m` reaches every
  miss `R::m` where R is P or a class below it. No check reads an enum's whole set of cases, so a case is
  a member like any other; an exhaustiveness check would move the cases row to the header's reach.
  `#[Core\Deprecated]` is an attribute, so it reaches every reader, a superset of the files whose
  `W1003` it changes. The oracle test is the safety net: a disagreement is a bug in the reach.
  Measured with `bun nv lsp-start --cold --edits 5 --kind <kind>` on twelve copies of the registry's
  library, each copy with its own entry (972 files), five edits'
  runs check, before this reach and after it: `member` 4861 and 0, `private` 4861 and 0, `public` 4861
  and 11, `comment` 0 and 0. The memory it spends is in `crates/nvs-lsp/src/session.rs`.
- **The index file** (`crates/nvs-lsp/src/disk_index.rs`) is every `Indexed` field and the index's reads,
  under `nvs_config::data::Folder::lsp_index()`, named for the BLAKE3 hash of the canonical workspace root.

**A request reads a revision, not one `stat` per file.** The change graph has one revision number. Every
change it learns of raises it: an edit, a watched change from the editor, or the server's own watcher.
Each path the graph knows carries the revision of its last change. A kept analysis, configuration tree or
extension set is reused when the revision of every path it read is unchanged, and that costs no `stat`.
A change on disk reaches the graph through `workspace/didChangeWatchedFiles`. The server registers it for
`**/*.nvs`, `**/*.nvsx`, `**/package.toml`, `**/nvs.toml` and the completion files
(`crates/nvs-lsp/src/server.rs`). A client that cannot register watched files gets a watcher in the server
over the same paths. It is the `notify` crate, with the event rules of
`rule:config/an-edit-reaches-the-next-request-without-a-restart`. That watcher also passes every
configuration input the index records, such as an included settings file, and a folder that was created,
renamed or deleted outside `target`, `vendor` and a dot-folder. A burst is deduplicated through a set.

**A read and the change that names it are keyed by one function.** Every path the server keeps a read
under, and every watched change it matches against those reads, is under `nvs_diagnostics::canonical_key`:
the canonical path where the file exists, and where it does not, the nearest folder that resolves with the
rest of the path joined (`folder_key`). So a deleted file keeps the key it had, and a file not yet created
already has the key it will have. On Windows a canonical path carries `\\?\` and the case of its folders
on disk, so the path as written would be a second key for one file. The graph of an open document, the
index's reads, its configuration inputs and doc-tag paths, the open buffers' keys and a change's key are
all made by it. Each file a walk looked for and did not find, such as a missing `require` target, is in
the open document's graph under that key, so the change that creates it publishes the document again.
Cost: for a path that does not resolve, one more `canonicalize` per missing folder on its way.

**Each path a doc tag looked for is watched too.** A `@see` file target, a `@see` anchor and an
`@example` path are checked against the disk (`nvs_hir::DocTargets::reads_in`), whether a file was there
or not, and they may name any file of the project. Each indexed file keeps those paths, under their
`canonical_key`, with what was there (`Indexed::docs`). The server registers one watcher per such path under a registration of its
own, and registers again whenever the set moves (`DocWatch`). Its own watcher counts the same paths.
A change to one queues again only the indexed files whose tags named it and whose record read other
bytes (`SymbolIndex::doc_moved`), and publishes the open documents whose analysis read it
(`Documents::reading`). On Windows and macOS a missing file's name matches one created in another case.
The checker reads a named file from the disk, never an open buffer, so a Markdown target counts once it is
saved. A start from the index file reads each such path and queues the files whose read moved. An event
that names no path any analysis read, such as a Markdown file no tag names, keeps every kept analysis.
Cost: one path and 33 bytes per path per file that named it, one read and hash per named path when a file
is recorded and per event that names it, and one unregister and register request per move of the set.

**A watched change reaches the index by what it names.** A `.nvs` file nobody has open is refreshed, and
under `Workspace` a file the index never held becomes an entry of its own, as a start makes it. A path
with no extension that is a folder, or is gone, names every indexed file under it and every `.nvs` file
the tree's walk finds under it (`SymbolIndex::under`), because a watcher reports a renamed folder once and
its files not at all. A path that is a configuration input of the index, such as an `nvs.toml`, an included
settings file or a `.nvsx`, queues again every entry whose configuration reads it
(`SymbolIndex::input_moved`), as a start that finds an input changed analyses every entry again. That
costs one read of the configuration tree per folder with an entry, and only for an input.
The sizes and modification times above are read at a start's load, and on a file system that sends no
events, where that rule's list names it. They are never read once per request. It costs one number per
path for the session. Where the client cannot watch, it also costs one recursive watch of the root and
two threads: the watcher's, and one that moves the client's messages and the watcher's events into the
one channel the server reads, in the order they arrive (`crates/nvs-lsp/src/watcher.rs`).

**`workspace/symbol` searches a name index.** Each file's part of the index holds its declarations, each
with its name case-folded once. The folded names are one sorted table. A query is matched against it with
no allocation, and each match's range comes from its row, so no file is loaded. The answer is the best
256 matches by rank, which is rust-analyzer's default limit: the picker shows a short list and asks again
on every keystroke. It costs one folded name per declaration for the session, freed with its file.

**Spans stay valid because ids are pinned.** The session's `Pins` table (`nvs-diagnostics`, beside
`SourceMap`) gives a path the `SourceId` it had in every earlier map, so every cached span, table key and row
is valid as it is. A pinned path an analysis does not load is an empty placeholder file.

**One type interner per session.** A cached `TypeId` stays valid because the server keeps one
`TypeInterner` (`crates/nvs-lsp/src/session.rs`). It grows with the distinct types the edits produce, so
the session drops it and every check output once it reaches twice its size at its first settle, and the idle
turns settle the tree again. An analysis shares it copy-on-write through `Rc::make_mut`. If that copy shows
in `crates/nvs-lsp/tests/latency.rs`, the fix is to drop the kept analysis's `Rc` before the check, never to
give each analysis its own interner.

**The index file is untrusted input, and only an editor answer and `nvs code` read it.** `nvs check`,
compiling and running never read it, because they are the authoritative paths. `nvs code` loads and saves
the same file at the same path, and loads it as the editor does (`rule:tooling/nvs-code-answers-about-the-project`).
The editor reads and writes it only at
the `Workspace` scope of `rule:ide/check-scope-defaults-to-the-workspace`, and either reader only in a build
with a stamp (`nvs_config::cache::build_stamp`). The layout is the magic `NVSIDX`, a `u32` format version, the
32-byte build stamp, the canonical root, the entries, and a BLAKE3 checksum of everything before it. A wrong
magic, version, stamp or checksum discards the whole file, and the decoder checks each length against the
bytes that remain before it allocates: a count times the fewest bytes one of its items takes, so a hostile
count reserves room only for the items the file could hold. At the editor's load, an entry whose file's size and modification time match is
trusted. Otherwise the file is hashed, and a match is trusted and takes the new time. Otherwise its entry
waits to index it again, which parses it once, and every entry that owns a file its moved rows reach waits
after that turn. A
file that is gone leaves the index and queues its readers, a file the index does not hold is queued, and
an entry that indexed a file with an error keeps its entry and its stamp as a clean file does. A class
such a file could not find can appear in two ways: a changed file declares it, and its moved rows reach
the file through the names its check missed, or a file the index does not hold declares it, and then
every entry of a file with errors is queued with it. So a load of an unchanged tree analyses nothing,
whatever its errors. A
stamp is recorded only for a file that is not an open buffer and whose modification time is more than two
seconds before the analysis started, so a write inside one tick of a coarse clock is hashed at the next
start rather than trusted.

The server writes the file in its loop's at-rest arm, once the queue is empty and the index's `generation`
differs from the last write: a temporary `<name>.<pid>.<n>.tmp` beside it, renamed over it, with no `fsync`
because a torn file fails its checksum. A failed rename deletes the temporary file and keeps the old
generation, so the next idle period tries again. Two servers on one root, or a server and an `nvs code`
call, each write a whole file, and the last rename wins. The compiled-code cache sweeps only `.nvsc` files, so it never deletes an index file.

**The index file keeps the autoload survey's lenders** (`crates/nvs-lsp/src/disk_index.rs`,
`index.rs`'s `lenders_hold`). Each lender is stored as its entry, the files its walk read and
declared, the read files that are not plain (`Lender::requiring`), its folder and its sites; its
autoload map is built again from the sites. A load keeps them where no file is gone, new or left out
of the walk, and every changed file is plain now, was not a lender's entry, declaring or requiring
file, and is claimed by the map of each lender that read it. Any other change surveys again. So
`nvs code outline`, `show` and `refs` after a body edit walk no program: on 2,101 files they read 6
where they read 427. Only `nvs code` writes the lenders. The editor surveys through its open buffers
and stores none, so a `code` call after the editor wrote the file surveys once and stores them.
Cost: on disk, the lenders' paths and sites per index file; in memory, nothing a survey does not
hold. Declined: keeping them under every read file's stamp, which a body edit to any autoloaded
class would move. Known bound: the survey and the stamps are taken a moment apart, so a file edited
in between keeps a stale lender until its next change.

**A start shows its progress.** The survey, the index load and the queue's settling are seconds on a large
tree in which the editor would otherwise show nothing. When the client declared `window.workDoneProgress`, a
start at the `Workspace` scope with a root sends `window/workDoneProgress/create` with a token of its own,
then `$/progress` `begin` titled "Indexing" with "Reading the workspace" before the survey. Once the index is
loaded or planned, and at every turn of the loop, a `report` gives "N of M files" and a percentage, sent
only when the whole percent rises, so a run is at most a hundred reports. `end` follows at the first turn
with no entry waiting, whether the idle turns, a whole-tree request's `settle` or a rebuild emptied it, and
at once when nothing was stale. A scope change that rebuilds the index begins a fresh run, ending one still
going first, so a client never sees two `begin`s without an `end`. An edit that queues entries after the
start's run ended begins a run of its own, and its `end` logs the index's work since the start. A client that did not declare the
capability is sent nothing, since a token it never created is a protocol error to it. `begin` follows the
`create` without waiting for its response, as rust-analyzer does, and the loop and `shut_down` drop the
response. `crates/nvs-lsp/src/progress.rs` is the mechanism and `crates/nvs-lsp/tests/progress.rs` pins
the order.

**Memory is spent to buy latency on every keystroke.** For every file of the tree the session keeps its
statements, trivia and syntax index, its parse diagnostics, its check output and its `Indexed` entry, which
is O(project) with no growth from edits beyond the interner's bound. A file's entries are freed when it
leaves the tree. `crates/nvs-lsp/src/session.rs` gives the measured bytes per file and how they were taken.

**Declined:**
- **A full rebuild at every start.** It is the cost this rule exists to remove.
- **A dependency for serialisation.** The format is written by hand over the index's own types
  (`rule:ide/dependencies-are-allowlisted`).
- **A background thread for analysis, load or write** (`rule:ide/the-server-is-synchronous`). The write is
  one idle turn's work.
- **Parsed statements on disk.** The format would mirror the whole syntax tree, and the open document's
  graph parses quickly enough to be the cold path.
- **A stat-based skip of the file read in the parse cache.** The read is not the measured cost.
- **A key per body.** A file's walk is one synthesized frame, and its anonymous functions are numbered
  across the whole file, so a key per body would need a second numbering. A reached file is one file's check,
  a few milliseconds. Reopen only if `bun nv lsp-start` shows one file's check again over 20 ms on the
  972-file tree.
- **Worker sessions kept between settles, with an entry pinned to its worker.** It spends one copy of the
  tree's outputs for the whole session, and an edit still checks a file twice when its entry moves. A
  queued entry checks the reached files it owns instead.
- **An empty worker session per job.** On `large_program` at one worker it lowered a cold `nvs code refs`
  peak from 27.7 MB to 23.9 MB, but raised its allocations from 31.4 to 36.45 per token, because each job
  collected every signature again. At every core the peak stayed near 5 times the one-worker peak, since
  the growth came from each part resolving its entry's whole graph again. A part checks against its plan's
  resolution instead (`crates/nvs-lsp/src/workers.rs`).
- **The uses as interned ids in `Indexed` and the index file.** It buys memory alone, and needs a table
  beside the postings, which keep one string per distinct name already. Reopen only if `bun nv
  lsp-start` shows the uses over a tenth of the index's bytes.
