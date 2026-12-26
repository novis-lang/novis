A start reuses what the last process proved, at three depths. **An unchanged program** starts from
its manifest: it hashes every file it read, parses, checks and lowers none, and places its stored
code. **After an edit**, it parses every file, checks only the files whose recorded reads moved,
lowers only the files whose lowering key moved, and emits only the functions whose code moved.
Every other file's diagnostics come from its record in the store, its lowering from its lowered
part there, and its code from its entry. `nvs run`, `nvs test`, `nvs build --compile` and a
server start read the manifest. Those four, `nvs check`, `nvs check <folder>`, `nvs build
--openapi`, `nvs meta --json <entry>`, `nvs doc` and `nvs config check --program` read the
records, so a new process starts from what the last one proved.

**A program's manifest is every read its start made, in order**
(`crates/nvs-cli/src/cache/per_file/manifest.rs`, `crates/nvs-cli/src/whole.rs`). It is one store
entry beside the compiled unit, written by the same atomic rename
(`rule:packaging/a-writer-publishes-by-one-atomic-rename-and-never-a-lock`) and behind the same
header and checksum (`rule:packaging/an-artifact-is-a-relocatable-object-behind-a-self-describing-header`).
Its payload opens with the magic `NVSM`.

- **Its key** is the entry's canonical path, the command kind (`run`, `test`, `build`, `serve`) and
  the store's environment, which covers the configuration's extension set and this build of `nvs`,
  and the optimisation level, because the unit a manifest names was compiled at one.
  The key is not the content, so a miss replaces the manifest by the same rename, as the hint is
  replaced, and one manifest exists per way of starting a program.
- **Its reads** are one list: each path is `absent`, `source` (its text goes into the source map,
  in map order) or `file` (another file, such as a `package.toml` or an `nvs.toml` a configuration
  key came from), with its BLAKE3 digest, or `folder`, a folder where the start looked for one:
  the path after the `*` of an `autoload` path, such as `packages/Shop/src`. So a probed miss
  (`rule:packaging/autoload-probes-fold-into-the-cache-key`), a missing `require` target, a grants
  file and a configuration file share one check. A file a doc comment's `@see` or `@example` names
  is a `file` or `absent` read as well, and a running server's trace reads it again on each
  check, so an edited heading or a deleted example misses. A source file a component carries has no path
  on disk: the Novis source of a built-in component, such as `Novis\Intl`, and of an
  `[[extension]]` entry. It is `carried`, under its name in the source map. A hit hashes the text
  carried under that name by this binary or by the extension set the starting command loaded,
  which every caller passes in, never a set the process keeps. So an edited extension source, a
  removed extension or another pin misses, as `carried:<name>`. The pin is in the key as well,
  and the check never trusts the key for the text. It costs one hash per carried file at each
  hit. A lowered part names a carried file by the same name. A scanned folder is listed with the
  digest of its sorted names, and only where the program scans: it calls `Core\Program::classes` or
  links a route table. A new file in a folder nothing scans keeps the hit.
- **Its tables** are what a start reads after the unit, in `nvs_types::record`'s format: the route
  and command tables, the module links, the request and directory facts, the query and copy sites,
  the warnings as `Diagnostic` values, the concealed spans of every `secret` literal, the working
  directory and the entry as typed, and for `nvs test` the test classes.
- **Its load view** is the linked program with every function as a stub, written by
  `nvs_ir::stored`'s codecs. The unit's loader reads the program's functions in order, its classes,
  shape codecs, enums, statics and constant arrays, so a hit decodes this in place of a lowering.

**A hit hashes every file it names, and never trusts a size or a modification time.** A Windows
clock is coarse, and a same-size edit within one tick would otherwise run old code. The bytes read
for the hash become the run's source map, so a runtime error renders as after a cold start.
**A path that led through a symbolic link or a junction is resolved again**, for each `require`,
`autoload` root and probed file below the entry, and a link that leads elsewhere now is a miss. The
other reads name the paths the link led to, and a deploy that points a `current` link at another
release changes none of those. A running server resolves the same paths in each of its checks. It costs
one resolve per such path and nothing for a program without links. Resolving every path again would
also find a plain folder that a link replaced while each file kept its text, and is declined: it costs
one resolve per file at every start.
**A server's hit keeps each file's stamp, and the stamps decide nothing at the hit.** It takes each
file's stamp on the open handle before it reads the file, and each listed folder's before its
listing. A stamp taken before the read is never newer than the bytes, so a write in between moves
it. A stamp from the moment the hit began or later is not kept, since a write in the same clock tick
may keep it. The server keeps the texts with their stamps, as after a cold compile, so its first
check compares stamps and reads no file whose stamp held. It puts them into its front-end graph
after the first request, each under the digest the hit checked, so no text is hashed again. It costs one stamp per file. A
prints the stored warnings as a cold start renders them, hides each `secret` literal by the stored
spans, and runs. A start from another working directory or with the entry typed another way
misses, so a hit never prints file names a cold start from there would not. **Each way of
starting a program has its own manifest**, keyed by the working directory and the entry as typed
as well as the entry's path, so two callers that start one program differently both hit once each
has started once. One manifest per entry made them overwrite each other, and every start missed.
It spends one manifest on disk per way a program has been started. **Any difference is a
miss**, takes the per-file path below and writes a new manifest, and a case this rule does not
cover is a miss too. A manifest that fails its
checksum, is truncated, names another environment or does not decode is a miss
(`rule:packaging/a-bad-cache-entry-is-a-miss-never-an-error`). **No manifest is written for a
program with an error**, so a hit never skips one.

**These starts never read a manifest:** `--dump-ir`, `--dump-asm`, a run under `nvs dap`, a
fault-injection run, a run whose `[debug] mode` lets coverage start, any start under
`NOVIS_CHECK_TYPES`, whose type tests no stored unit has, and `nvs check`, which is the
authoritative report. `nvs test` skips it under coverage, `--mutate`, `--since`, a `<file>:<line>`
selection, `--update`, the debugger and a folder of programs, whose generated entry has no file a
later start could hash. `nvs test --watch` reads none, because its watch needs the reads a check
makes and a hit makes none, and it writes one after each pass. So `nvs test` after a watch starts
from that manifest, and places its code per file with a call table, as the watch placed it.
A `--count` run reads it like any other start, because the count
is the proof: a hit's `compile:` line starts `whole=hit` and counts `tokens=0`, `checked=0`,
`lowered=0` and `emitted=0`, and a miss starts `whole=miss why=<cause>`: `none`, `unread`,
`decode`, `start`, `unit`, or the read that moved as `changed:`, `config:`, `file:`, `probe:`,
`listed:`, `link:` or `long:` with its path, relative to the working directory where it is under it. A cold
start that writes no manifest prints `compile: no manifest written: <why>` after it, such as
`not-stored:no-in-place` or `not-whole:no-store`, so the first start says why the next one misses.
A server prints no `compile:` line: its `program loaded` record names `whole`, and a miss names
its cause in `why`, in the same wording.

**A compiled build's manifest names no unit**, since a build compiles none, and lists each file the
bundle carries in its order. A carried file that is not a source file is a `file` read, and a hit
reads it again as a cold build does. **A server's manifest** also keeps the cold compile's trace,
so a hit recomputes the probe hash its compile table keys a unit by. A server reads manifests only
where `nvs serve` turned them on, which a `spawn script` child inherits. A hit places its code under
the key a cold first compile under `[opcache] incremental` places it, and keeps what it placed, so a
reload reuses the code in memory. The manifest is written after the swap, so a swap waits on no
disk write.

**Cost.** In a running process nothing extra: the hashed texts are the source map a cold start
holds anyway. On disk, per entry, kind and configuration: one path and digest per read, the tables,
and about the size of the program's lowered stubs. A hit costs the bare start, one read and hash of
each file, and the unit's load. On a program of 2,101 files, a Windows release build started cold
in a median 3,644 ms and from its manifest in 207 ms (`bun nv start-cost --large`, a note and never
a bound).

**A process still parses every file.** A file's parse and its rows depend on its text alone, and
the rows are what the other files' records read. Parsing runs on every core and costs a fraction of
the check.

**Each source file has a record** (`rule:packaging/an-artifact-is-one-immutable-content-addressed-file`
gives its key). One function, `nvs_lsp::records::front`, builds the part of the key every file
shares, for every command and the editor, so `nvs check`, `nvs run`, `nvs test`, a server and the
editor read each other's records. Every input that changes a check result is in the key, decided
by a pass over the records on every start, or a read the record compares:

| Input | Where it is decided |
|---|---|
| The file's canonical path and text | the key |
| The extension set and each extension's pin (`rule:config/the-extension-set-is-in-every-unit-key`) | the key, one digest of the loaded manifests in load order |
| Every `[[restrict]]` entry of the application and of each loaded package, with its file, its line and the byte offsets of its `use` and `replace` values, which a kept diagnostic points at | the key, as `Restrictions::digest` gives it |
| The package a file is in by layout, and the features its `autoload` line gives it | the key's per-file part (`nvs_lsp::records::Front`) |
| The namespace grants: `[grants]`, each package's `optional` list and its file list | the grant pass, on every start (`nvs_types::capability::judge`) |
| The operator's `[capabilities]` | the operator pass, run with a configuration by `nvs check` alone; `nvs run` leaves it to the door |
| `[regex] backtracking` | the operator pass, on every start that checks; the manifest's key folds it |
| The load order, `nvs test`'s scan and a folder's generated entry | nothing: a file's anonymous functions are numbered within the file |
| The rows of every other file the check read, each name it missed, the classes below each class it read the classes below of, the classes of each restricted namespace, the attributes of every method a route attribute is folded from, the package and features of each file whose class it lists or extends, the test-folder gather and the test-code set | the record's reads, which the graph compares |
| A file a doc comment's `@see` or `@example` names | the check of each loaded file's members, on every start; the manifest and a server's trace read it |
| This build of `nvs` and the tables it carries | the store's environment |

A configuration key the checker reads that is in no row above goes into the key. The record has
three parts, in the order a caller reads them, so it decodes only what it needs:

1. **What the compare reads:** the file's recorded reads
   (`rule:ide/one-change-graph-answers-every-caller`), each as a canonical path or a row name and
   the digest it had, the names it looked up, and the hash of each of its own rows.
2. **The check output** (`nvs_types::FileOutput`): its diagnostics, its rows of the route, command
   and test tables, its link sites with their calls, its codec sites, the concealed spans of its
   `secret` literals, and the key of each function whose first statement is in the file.
3. **The expression facts:** each fact the lowering looks up by a span. A missing fact gives
   silently wrong code, so a file's facts are skipped only where the start does not lower it.

The graph keeps a seeded record encoded and decodes it only where no read moved. A start that
lowers from the store's parts, `nvs run`, `nvs test`, `nvs check` and a server, asks for the facts
of only the files it lowers. The editor asks for every file's, because its link of kept parts can
give up and lower the whole program, and only the analysis can decode the facts that needs. A
fact asked
for later is decoded into the session's interner before the fold, never into a `Checked` that
shares it. `--count` reports the records decoded as `records=` and the files whose facts were
decoded as `facts=`.

**Each source file also has a lowered part**, under its lowering key: the file's text, its
canonical path, the hash of every row of the program, and the program's grants and `[[restrict]]`
entries. It holds each function's stub, which is
what the link reads from a function it does not lower again
(`rule:config/an-edit-reaches-the-next-request-without-a-restart`), and the classes the file's
lowering made. The program's own part holds each file's lowering key in order and the lent bodies.
`nvs run`, `nvs test` and a server's first compile under `[opcache] incremental` link every file
whose part they find and lower the rest. So a body edit lowers its file alone, and a surface edit,
which moves a row and so every lowering key, lowers every file. The emit then needs a stub's
instructions only where its code record fails, and there the start lowers the whole program once.
`nvs test` lowers each file with its test code, so its part's key starts with the bytes
`nvs test\0` and is never a run's. Cost: on disk, a second part per file of a program that is
both run and tested.

**`nvs check`'s copy and form warnings come from its own lowered parts**
(`crates/nvs-cli/src/back_end.rs`, `lower_for_check`). A stub's record holds its function's copy
and form rows, and a file's part holds its rereads and hand-written cuts. Each part also carries
the digest of what its functions assumed of other files: each callee's summary and the IR of each
body a form read. So a part whose key and assumed digest hold gives its file's warnings as a fresh
lowering does. A check links every part it finds and lowers the rest, so a body edit lowers its
file alone. Where no part is found, or the link gives up, it lowers the whole program and stores
every file's part. A check part's key starts with the bytes `nvs check\0` and is never a run's,
because a check has no target: its stubs carry a digest of the function's IR, never the code
generator's. With no store, the check lowers one file at a time and keeps one file's IR
(`nvs_ir::lower::warnings_by_file`). `nvs check --count` reports the files lowered as `lowered=`.
**What it spends:** on disk, a third part per file of a program that is checked, run and tested.
A cold check with a store holds the whole program's IR once, about 44 bytes per source byte more
at its peak, where a lowering one file at a time lowers some files up to three times.

**A record holds in any load order.** A file's anonymous functions are numbered within the file,
and one outside a class is labelled by the file's canonical path (`nvs_types::expr::calls`). So
`nvs test`'s scan and a folder's generated entry, which load the files in their own order, read
the records a run or a check of the same files wrote. `nvs test` after `nvs run` checks only the
test file, and `nvs check <folder>` after `nvs check` of a program in it checks only the files the
program did not load (`crates/nvs-cli/tests/warm_start.rs`).

**`nvs test --watch` keeps its compile state between passes, as a development server does.** It
opens the store, seeds its session from the records, and keeps each function's code and each
file's lowering (`cache::Kept`). Each pass writes its records, parts, code and manifest under the
kind `test`. Its first pass decodes every file's facts and lowers every file; a later pass lowers
only the files whose lowering key moved, and places only the files whose code moved. Memory: the
kept code and lowering of the one watched program, per process, freed when the watch ends.

**One caller still lowers every file.** A production compile (`[opcache] incremental` off)
computes no lowering keys, so it writes no parts and lowers every file, though its code still
comes from the store.

**A record names no process's ids.** No `SourceId`, `TypeId` or interner index is written. A type
is written as its structure and interned into the reading process's interner, and a position is a
byte offset into a file named by its path. So a record does not depend on the order in which a
process interned its types. The codec (`nvs_types::record`) writes every field by an exhaustive
destructuring, so a field added to the output does not compile until the codec writes it. Its
format number moves with every change to a type it writes, and the store's header carries the
build's hash, so no build reads another's records or manifests.

**The store is trusted where the editor's index file is not.** The store lives in the private data
folder behind its owner check, and a server already runs machine code from it, so a person who can
write a manifest or a record can already write a unit. The language server's index file lives in
the project and is untrusted input (`rule:ide/the-index-is-incremental-and-persistent`), so no
check output is taken from it, and `nvs check` and `nvs serve` never read it. A record that fails
its checksum, names another environment or does not decode is a miss: that file is checked as if
no record existed.

**A file whose reads moved is checked as now**, and a new record is written for it. A record is
read, used and dropped, so a warm start keeps nothing in memory a cold one does not. On disk a
record is about the size of the file's check output in memory, about 10 KB for a file of 220
bytes, inside `opcache.file_cache_max_size`, and the store's eviction removes records, parts and
manifests like any entry. They grow with programs, never with runs.

**Every command compiles through one back end** (`crates/nvs-cli/src/back_end.rs`). It owns
every step from a checked program to a placed unit: the lowering with part reuse, the emit, the
placement, the one stub retry, the parts and records to write, and the manifest to read and to
write. The front end stays with each command, because each starts a program differently. Each
difference between two commands is a field of `back_end::Settings`, built by one constructor
per command, and `each_command_compiles_with_the_settings_it_passed` pins the table:

| Field | `nvs run` | server | `nvs test` | `nvs test --watch` | `nvs build --compile` |
|---|---|---|---|---|---|
| `kind` | `run` | `serve` | `test` | `test` | `build` |
| `tests` | no | no | yes | yes | no |
| `placement` | one mapping, or per file under `NOVIS_PLACE_PER_FILE` | per file and a call table under `incremental`, one mapping otherwise | one mapping | per file and a call table | none: it compiles no unit |
| `keep` | no | `incremental` | no | yes | no |
| `writes` | now, before the program runs | after the swap | now | now, after each pass | now |
| `whole` | dump, debugger, fault, coverage, type checks | debugger, counts, type checks, production | coverage, debugger, mutation, type checks | coverage, debugger | none |

`only_the_back_end_lowers_emits_and_places_a_program` fails on any other file of the crate that
calls the lowering entry, a unit compile, or the part or manifest writer. A manifest is read by
one reader, `whole::hit_placed`, which places the unit as the settings do: a server's per file
and kept, every other start's as one mapping, or per file where `nvs test --watch` wrote it that
way. Such a start reads the unit's entries twice, once as one mapping, which fails.

**The JIT is not a mode.** Every compile goes through pieces and placement, as production's does,
so the type checks and the differential builds run the placement a server runs. A compile with no
store, or of a program the store does not keep, places its pieces as one mapping with direct
calls, and reads and writes nothing. The JIT (`nvs_codegen::compile`) compiles only four kinds of
unit: one on a host with no loader, one whose pieces fail to compile or place, a debug unit and a
mutation run's schema. A debug unit's stop sites and a schema's mutant switch exist only in a unit
the JIT built, the pieces path refuses both, and the debugger reads the sites
(`script::debug_unit`). A fresh piece is moved into the placed unit, never copied, so the pieces
path does no more work per function than the JIT.

**A cached result equals a fresh one.** `warm_start.rs` compares the diagnostics, the output and
the emitted code of a warm and a cold process after each kind of edit, and `whole_hit.rs` makes
every kind of change miss the manifest. A difference is a read the record or the manifest is
missing, and the fix records that read. It never skips less by hand.

**A server that keeps its edit state skips the same work in memory.** Under `[opcache] incremental`
a recompile reuses each source file's checked result whose reads did not move, without reading a
record. A cold compile generates each function once: it compiles the functions the store misses,
and places every function from the same pieces it stores.

The cost of the code half is judged by one number: the margin by which placing stored code beats
the code generation it replaces. **A cache that does not beat compiling is a cache to delete.** The
guard states the margin it holds the loader to, and a change that brought placing and relocating
within that factor of codegen is the one thing that reopens the file format — with an IR class list
versioned alongside the file, never a serialised runtime type.

**Declined:**
- **Check outputs written with their ids.** A `TypeId` belongs to one interner and a `SourceId` to
  one load order, so such a record is valid in one process only.
- **A record of diagnostics alone, in place of the per-file records.** Every lowering reads each
  lowered file's expression facts, so it skips a walk only where every file hits. The manifest
  does not reverse this: it sits on top of the per-file records, and holds the tables and the load
  view a start reads after the check, not only the warnings.
- **A manifest trusted by size and modification time.** It runs stale code after a fast same-size
  edit.
- **A manifest in the project folder.** The project is untrusted input, as the editor's index file
  is.
- **A daemon or resident process that keeps the check between two runs.** It is a process the user
  did not start, and a local socket that answers questions about the source.
- **Skipping the parse of an unchanged file.** Its rows are what the other files' reads compare
  against, and a parse costs a fraction of the check it lets a process skip.
- **A lowering key over only the rows a file's lowering reads, for now.** It needs the lowering's
  own reads recorded per file; until then a surface edit lowers every file.
- **A second walk through the JIT on a cold compile.** With function reuse the placer runs on every
  compile anyway, and one walk halves a cold compile's code generation.
- **A back end per command.** Each copy of the lowering fallback, the stub retry, the part writer
  and the manifest reader drifted from the others, and a fix to one was not found in the rest.
