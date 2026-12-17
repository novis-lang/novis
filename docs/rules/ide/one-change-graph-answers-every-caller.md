One change graph per process keeps every parse, surface row, per-file check output and whole-program
table, records what each result read by hash, and recomputes on request only the results whose reads moved.

The graph lives in `crates/nvs-lsp/src/graph.rs`, and `Session` is its handle. The editor's open, edit,
close, disk change, start and bursts during a run, `nvs code`, `nvs check`, `nvs serve`'s reload and
`nvs test --watch` all ask it the same queries, and none of them keeps an invalidation path of its own.
`ParseCache`, `CheckCache` and `Surfaces` are its tables, and the caches of
`rule:ide/the-index-is-incremental-and-persistent` are the same tables seen from the editor's index.

The index keeps one reverse edge of the same reads: `reached_entries` and its use postings, the names
each file's check used and missed. A change looks up only the files a moved row's name is posted under,
and queues each one's owner for those files alone (`queue_part`). It queues an entry whole
(`queue_whole`) only for a moved graph row or attribute, a reader with no recorded uses, or a graph that
read other files. The server's thread holds no surfaces of the programs it does not analyse, so
comparing every reader's reads on its thread would cost one pass over each reader program's rows per
change. Cost: one name and one path handle per name a file's check used or missed. Two definitions of
what a file read then exist, and the oracle test below pins that they agree.

**Six points make the design.**

1. **A file is parsed and its surface rows are cut on their own,** independent of every other file.
2. **Every cached result records what it read, by hash.**
3. **A change marks its file, and nothing is computed eagerly.** A file that is gone takes its mark back, since
   no request loads it again to clear it.
4. **A request revalidates the recorded reads.** An unchanged read keeps the result. A changed read
   recomputes that result and nothing else.
5. **Early cutoff.** A marked file's rows are computed first, and a reader is touched only when a row
   it read moved. A body edit never reaches a reader.
6. **Every caller asks the same queries,** so a change costs the same whichever path it arrives by.

**The unit is one file.** Its queries are its text digest, its parse, its rows, its check output and its
part of each whole-program table. An entry point groups and publishes diagnostics, and is never a unit
of invalidation. A row is one member's signature, never a whole class, so a new method moves no row
that a reader of another member read.

**A result's recorded reads** are what `crates/nvs-lsp/src/file_key.rs`'s key folds in: the file's own
text, the hash of every row it used with the graph row of that row's file, whose `namespace` and `use`
lines decide which class each name in the row is, whether each name it failed to find resolves now, the rows of the
classes above the classes it declares, the classes below each class it read the classes below of, and
the part of the record's key every file shares, which `nvs_lsp::records::front` builds for the CLI and
the editor alike: the extension set and the restrictions. A result whose reads are all green is
current, whatever else moved.

**A check that reads the classes below a class records that read.** No row of a class names the classes
that extend or implement it, yet a check reads them: a direct call of the one body every class below
the receiver runs, `static::NAME` read as its value where no class below declares it again,
`Core\Program::classes`, the constructors `new` over `class<T>` may call, and the properties a secret
or tainted value may reach. Each records `Owner::<`, whose hash is the header rows of `Owner`, of every
class below it and of every class above those. An answer about one method or constant `m`, such as a
direct call or an inlined `static::m`, also records `Owner::<m`: which of those classes declare `m`, and
with a body or without. A write to a property `$p` that some class declares `covariant` records
`Owner::<$p`, which brings each of those classes' rows for `$p` whole, because a type narrowed below
decides whether the write is tested where it runs. A class query with no type records `::<`, every
class's header rows, and its
attribute filter records `Owner::*`, the list of each listed class's members. So a class added below
`Owner` by another file, or by another program sharing the file, moves the read, while a method added
under another name, or an edit of one subclass's signature, moves only the reads that name that
member. `nvs_types::below` is the one way a check walks down the class graph, and the marks the whole
program writes are read only through `SignatureTable::marks_read`; a test fails on any other walk.

**A check that walks the classes above a class records each header it visits.** A class's header
names only its direct parents, yet a check asks about every class above one: whether a caught class
or the class an `assertThrows` names is a `Throwable`, protected visibility, the target of an
`extend` block, and the interface tests of conformance. Each walk goes through `nvs_types::above`,
which records the header rows of every class it visits, and a class a `#[Core\Deprecated]`
`replace` names is recorded where it is looked up. So a class two files up that stops extending
`RuntimeError` moves the read. A test fails on any other ancestor walk outside its commented list:
member lookups that record through `SignatureTable::get`, the whole-table mark passes, the runtime's
visibility test, and the guard table built once every class is checked.

**The tables a check reads record their own reads.** While a file's walk records, every public read
of the class graph, the symbol table, the alias table, the signature table, the enum table, the
constant table, the test code table, the deprecation table and the attribute table that answers about
a declaration records it (`nvs_hir::uses::record_read`): a lookup of one name records that
declaration's header, or its absence, a case or constant its row, and a view of a whole table records
`::<`. So a walk up `extends` written by hand records every header it reads, and a constant found two
classes up records the constant and every read its value was folded from. A lookup of an alias also
records each alias its expansion passed through, at any depth, and each name the expansion found no
alias under, so a check that used `Money = array<Price>` reads `Price` again when another file edits
it. The table of test code, of deprecations and of attributes records the row whose attributes it
answers from: a method's row, which holds its parameters' attributes, a property's row, or the
header. A test made before the member is built, such as whether a class declares any deprecation,
records the member it stands for. A read of which members of a class carry an attribute records
`Owner::#`, the attribute hash of each of `Owner`'s rows and the graph row of its file, because a
member that has none yet is a name no read named. The restriction table reads only the restriction
entries, which every file's key hashes, and reads declarations through the graph and the signature
table. A read of another instance of a table records nothing. `nvs_hir`'s own walks read the graph's
map and record nothing, so their callers in `nvs_types::below` and `nvs_types::above` record the
coarser read. A name whose text is the same whether or not it is declared (`SymbolTable::name_of`)
records nothing. A cache one file's walk builds and every file reads is built with recording paused
(`nvs_hir::uses::unrecorded`) and records what it read at each read. The test
`every_public_read_of_a_table_records` in `nvs_hir::uses` fails on a public read of the graph, the
symbol table or the alias table that records nothing and is not listed with its reason, and
`every_read_of_a_table_records` in `nvs_types::check` does the same over the signature, enum and
constant tables' public reads and every read of the other four. Cost: one thread-local read and one
compare per read of a table, recording or not, and one string per name an alias's expansion asked
for, per alias, for the life of the alias table.

**A check that answers from what another file's text never says records that read too.** The list of
refused acts a reflective call or a call through `mixed` carries, which the runtime enforces, names
every class of a restricted namespace and every class below a restricted class: its site records
`Ns::\<`, the header rows of every class declared in `Ns` or a namespace below it, `Owner::<` for each
restricted class, and `Owner::*` with each member of every class a listed class inherits from. An
allowed name that is the use's namespace allows it only while no class has that name, so it records a
use of that class name, as a class-name string converted to `class<T>` does. `Match::attribute<T>()`
folds every routed method's attributes and records `::#`: the attribute hash of every method that has
one and the graph row of its file. The class query's `discoverable` filter and the `extend` block's
own-type check record `Owner::@`: the front-end key of the file that declares `Owner`, which folds its
package and its features, set by another file's `autoload` line and the package layout. A property's
row has one byte where its hooks read its own value, which decides the constructors that must give it
one in each subclass.

**A position in another file that a check output keeps is a read of that file's text.** No row holds
a position, so an edit that moves only whitespace in one file moves no row another file read. A file
whose diagnostic points into another file, by a label or a fix, such as `E1011`'s label at the member
an added member meets, records `Owner::~` for a class that file declares: the canonical path and the
whole text of the file. Each file's walk records it once it ends, from the diagnostics it kept
(`nvs_types::check`), so no check has to remember it. The index posts the read as it posts any other,
and an edit of a file's text queues each of its readers for that reader alone. Cost: a file whose
diagnostic points into another file is checked again after every edit of that file, and the walk
makes one pass over the symbol table for each other file its diagnostics name. Where a comment edit
lowers other files, the fix keeps positions out of what the lowering reads, never a wider cutoff by
hand.

**A whole-program table is a fold of per-file parts.** Each file's part of the signatures, the class
graph, the routes, the commands, the links, `unused_uses` and `copy_warnings` is a query with its own
reads. A fold runs again only when a part's hash moved, and the fold has a hash of its own, so a reader
of the table is touched only when the table moved. A body edit collects its own file's signature part
again, because a part's spans are absolute, and a part collected with the same shape takes its old
place, so the fold does not run. Two tables are not folds yet, because their passes read other
files' bodies or sites. The codec passes run once when any declaration or site moved
(`nvs_types::partial`), and an entry's unused-`use` warnings once after any surface edit
(`graph.rs`). An entry's copy warnings are a fold of per-file lowered parts: after a body edit in an
error-free program, the program is lowered through `nvs check`'s one lowering entry with the parts the
entry's last lowering kept, so the edited file is lowered and the others are linked. Each part carries
a digest of what its functions assumed of the functions they reach, so a part whose callee moved is
lowered again, and a link that cannot tell lowers the whole program. The parts stay in memory, one per
file per entry, and are never written (`graph.rs`, `rule:packaging/a-warm-hit-skips-codegen-not-the-front-end`).

**The surfaces are kept, and a body edit updates one file's text in them.** The graph keeps the
`Surfaces` its last check built, with a copy of the class graph they were built over. The next check
takes them when its files, their order, the front-end keys and the class graph are the same and each
file's rows have the same digest. Then it updates the text hash of each file that moved, and builds
nothing (`Surfaces::refit`). Any other change builds them whole, as `nvs check` builds them once.
Cost: one parse cache lookup and one compare per file, one compare per class of the graph, and kept per
graph one row index, three `u32` pairs per row at most and about 140 bytes per file, plus one copy of
the class graph, until the next check builds its own. Both together are about 0.8 MB at 1,280 files
(the 16-copy tree of `bun nv serve-mem`), measured as the bytes their drop frees.

**Revalidation is pulled, never pushed.** A request names the results it needs. The graph computes the
marked files' rows first, then compares each needed result's reads with the current hashes. A green
read keeps the result. A moved read computes it again, and its new hash decides whether its own readers
are touched. The editor's idle turns are one more request, the diagnostics of every file in the scope,
so a workspace scope still settles every file and each settle checks only what moved.

**The threads stay as `rule:ide/the-server-is-synchronous` keeps them.** The graph lives on its
caller's one thread and takes no lock. Workers compute the results it sends them and return them, and
the graph files them on its thread. A parse or a check is computed once per settle, whatever the number
of workers. A rebuild of the type table never blocks a request: the workers check into a new table while
requests read the old one, and the graph moves to the new one in one step once it settles. That costs
two tables during a rebuild, never more. The interner's baseline moves only when the table is rebuilt or
the tree first settles.

**What is on disk, and who reads it.** The editor's index file keeps digests, stamps, rows and each
file's recorded reads, and each read names a file by its canonical path, never by its id. Check
outputs never go into it: their `SourceId`s and `TypeId`s belong to one process, and the file is
untrusted input. A warm start revalidates every recorded read against the
loaded rows and checks only the files whose reads moved. `nvs code` reads the same file: it compares
each file's stamp with the index, hashes only the files whose stamp moved or whose modification time is
not older than the index file's own write, and parses only the files whose digest moved. A call on an
unchanged tree parses nothing. `nvs check` and `nvs serve` never read the file, because they are the
authoritative paths. Each builds the graph in its own process, parses each file once on every core and
checks each body once, however many entries read it. What they take from disk is each file's record in
the data folder's store, which names no process's ids and is trusted as the store's code is
(`rule:packaging/a-warm-hit-skips-codegen-not-the-front-end`).

**The editor writes a file's record once a settle's diagnostics are sent, where the text it checked is
the file on disk** (`Documents::save_settled`). So `nvs check` after a save, a disk change or the
workspace index's settle checks no file the editor settled, and the editor reads every record the CLI
wrote. An unsaved buffer's record is never written: no CLI command reads that text, and one record per
edit would grow the store with the edits. The write runs on the server's thread after the send, so a
request waits on no disk write. The short and the long idle write what is on disk by then and drop the
rest. Cost: one encode and one store write per saved file checked, and one read and hash of the file
under each open buffer a settle checked. Only check records are written: the lowered parts the editor
keeps for its copy warnings stay in its graph.

**A rename asks the graph twice and pays once per reached file.** "Before" is the error counts each
indexed file keeps, per code (`Indexed::error_counts`, in the index file too), so it costs nothing on an
unchanged tree. "After" overlays the rewrites on the caller's thread and checks the rewritten, moved and
created files, then the files `SymbolIndex::reached_files` names as readers of a moved row, once each
(`refactor.rs`, `checked_creating`). A moved graph row or attribute, a created file and a reader with no
recorded uses check every file of every reader. A list of renames applies every rewrite before one
"after" request. The refusal is unchanged (`rule:ide/a-refactoring-checks-its-edit-before-it-writes`).
The counts come from an untrusted file, and a raised count can only let through an edit that adds an
error, which `nvs check` reports. The workers are declined here: each keeps its own session, so two
readers of one file would check it twice.

**`nvs serve` keeps one graph per process,** so a library many programs read is checked once per
reload. A result's reads hold the configuration and the extension set, so two programs with different
settings never share a result. A compile takes the graph while its front end runs, so the front ends of
two programs run one after the other and their backends run at once: two front ends at once would check a
shared file twice. A compile's settle frees only the files no loaded program read, and the interner's
baseline is taken again when a settle keeps more files than it did. With `opcache.incremental` false the graph is freed when a compile ends
(`rule:config/opcache-revalidation-is-system-class`). The code a program keeps between compiles
(`kept`, `crates/nvs-cli/src/script.rs`) stays keyed by each function's key, never by the graph's file
digests: a function's key covers the layouts and callees in other files its code reads, and a file's
digest does not, so keying by it could place stale code. `kept` stays per program, and the disk cache
already shares code between programs. `nvs test --watch` reruns only the tests whose
program read a file whose digest moved, and a change during a run stops it at the next test.

**Every way a change arrives is held to one bound, and a test counts it.** Each changed file is parsed
once. Checked are the changed files and the files whose read rows moved, nothing else. The ways are an
open, an edit to a body, a member, a surface or a comment, a close, a disk change by the watcher, a
created and a deleted file, a start with the index file, a burst during a run, a rename, a list of
renames, a query, `nvs check` and a reload. The tests count, never time
(`rule:testing/perf-two-mechanisms`, `rule:programs/less-work-is-taken`), on trees they generate. The
oracle `a_cached_analysis_reports_what_a_fresh_one_does_after_every_kind_of_edit` stays the safety
net: a disagreement is a missing read in the graph, never a reason to widen a cutoff by hand.

**A watch that cannot be set is said once and replaced by a check.** When the language server's own
watcher cannot watch the root, it logs one `window/logMessage` warning with the folder and the reason.
At the long idle and before a refactoring (a rename, a moved file or a command) it then compares what
the index read with the disk, the check a start with the index file makes (`SymbolIndex::moved_on_disk`),
and takes each path that moved as the watcher's change. The cost is that pass, at those two moments
only, and only where the watch failed: one `metadata` call per indexed file, a hash of each whose stamp
moved and of each configuration input, and one walk of the root.

**Memory is O(project), and the graph keeps only what a later request reads.** Every file keeps its
compact result: its digest, rows, recorded reads, table parts and diagnostics. Its parse tree and full
check output are kept only where a later request reads them. In the editor that is a document open in
it. Every other file's tree and output are freed once its compact result exists, and a later need
parses and checks that one file again. Under `nvs serve` and `nvs test --watch` a later request may
read any file: each reload lowers every file whose lowering key moved, from its statements and kept
output, and a surface edit moves every file's key. Freeing them would parse and check those files on
such a reload, which spends latency to buy memory. So
those two keep every file's tree and output, and their parses are lean (`Graph::lean`): without the
trivia and syntax index that only an open document reads. Freeing the tree and output of a file whose
code did not move waits for the back end to stop lowering unchanged files. The bytes per file, compact
and full, are in
`crates/nvs-lsp/src/session.rs`'s module doc: on 486 files, about 133 KB a file compact and 824 KB
full on Windows, with the process's fixed part counted in. A warm start peaks no higher than a cold
one: 136 MB against 1185 MB paged on Windows, and 136 MB against about 960 MB resident on Linux. Two
hundred public edits after the fiftieth stay within `bun nv lsp-start --max-growth 0.05` (MB an edit),
and from a cold start the whole run rises no more than 10 MB.

**Declined:**
- **A coarse invalidation, dropping every result a changed file is related to.** It costs the whole
  tree for a close. `queue_whole` keeps it only for the three cases above.
- **Parse trees in the index file.** A tree holds `SourceId`s of one process, as a check output does. So
  a warm start parses the whole graph of an owner whose file changed, once, to check that file.
- **One cache shared by every worker behind a lock.** A lock on the analysis path costs every analysis
  latency to save memory (`rule:ide/the-server-is-synchronous`).
- **Check outputs with their ids on disk.** Their ids belong to one process, and the index file would
  then decide which errors `nvs code` sees. The store's id-free record is the one stored check result.
- **`nvs code` asking a running language server.** It adds a local socket that answers about the source,
  and the index file already carries what a query needs.
- **`nvs check` reading the index file.** It is the authoritative report.
- **Eager recomputation on a change.** Work done for a request that never comes is the work this rule
  removes, and a burst multiplies it.
- **A key per body.** One file's check is a few milliseconds
  (`rule:ide/the-index-is-incremental-and-persistent`).
- **The whole class graph in every file's key.** A class added anywhere would check every file
  again, where `Owner::<` checks only the files that read the classes below a class it is under.
- **Every member of every class below `Owner` in `Owner::<`.** A method added to any class would
  check every file that calls any method through a class above it.
- **No direct call across files.** A call whose body is in another file would always dispatch on
  the receiver's class, which costs every such call on the request path.
- **A run-time class check on each direct call.** It costs every call, and it treats the stale
  answer and leaves the stale record in place.
