A warm hit parses every file, and checks, lowers and emits only the files whose recorded reads
moved since the last process that compiled them. Every other file's diagnostics come from its
record in the store, and its code from its entry there. `nvs check`, `nvs test`, `nvs run` and a
server start read the same records, so a new process starts from what the last one proved.

**A process still parses every file.** A file's parse and its rows depend on its text alone, and
the rows are what the other files' records read. Parsing runs on every core and costs a fraction of
the check, so a warm start on an unchanged tree reads and parses each file and checks none.

**Each source file has a record** (`rule:packaging/an-artifact-is-one-immutable-content-addressed-file`
gives its payload). It is keyed by the file's text digest and the configuration and extension
digest the check read (`rule:config/the-extension-set-is-in-every-unit-key`), and it holds:

- the file's recorded reads (`rule:ide/one-change-graph-answers-every-caller`): each input its check
  and its lowering read, as a canonical path or a row name and the digest it had;
- the hash of each of its own rows;
- its whole check output (`nvs_types::FileOutput`): its part of the expression table, its
  diagnostics, its rows of the route and command tables, its link and codec sites and what its
  names looked up. Every pass after the check reads the expression table: `nvs check`'s copy and
  form warnings lower the whole program from it, and a run, a test and a server lower every file
  and build the route table from it. So diagnostics alone cannot stand in for a check;
- the key of each function whose first statement is in the file.

**Each source file also has a lowered part**, under its lowering key: the file's text, its canonical
path and the hash of every row of the program. It holds each function's stub, which is what the
link of the program reads from a function it does not lower again
(`rule:config/an-edit-reaches-the-next-request-without-a-restart`), and the classes the file's
lowering made. The program's own part holds each file's lowering key in order and the lent bodies,
under a key over every file's lowering key. A compile under `[opcache] incremental` with nothing
kept in memory, which is a server's first compile, links every file whose part it finds from its
stubs. A stub holds no instructions, so its code must come from the store whole: after an edit, the
emit needs a stub's instructions, and the whole program is lowered once. So a start on an unchanged
tree lowers no file, and a start after an edit lowers every file, as before.

**Three callers read no record yet, and each checks every file.** `nvs check <folder>` keeps no
session, because its map carries the folder's generated entry as an overlay that a session's
pinned map would replace; `Program::front_end` shows the way, the session's map with the overlay
on top. `nvs test --watch` keeps its session between passes but opens no store, so only its first
pass checks every file. A production compile (`[opcache] incremental` off) computes no lowering
keys and keeps no code-generator records, so it writes no stubs and lowers every file, though its
code still comes from the store; closing it needs `compile_and_store` to return the records
without keeping the code.

**A record names no process's ids.** No `SourceId`, `TypeId` or interner index is written. A type
is written as its structure and interned into the reading process's interner, and a position is a
byte offset into a file named by its path. So a record does not depend on the order in which a
process loaded its files or interned its types. The codec (`nvs_types::record`) writes every field
of the check output by an exhaustive destructuring, so a field added to the output does not compile
until the codec writes it. Its format number moves with every change to a type it writes, and the
store's header carries the build's hash, so no build reads another's records.

**The store is trusted where the editor's index file is not.** The store lives in the private data
folder, and a server already runs machine code from it. The language server's index file lives in
the project and is untrusted input (`rule:ide/the-index-is-incremental-and-persistent`), so no check
output is taken from it, and `nvs check` and `nvs serve` never read it. A record that fails its
checksum, names another environment or does not decode is a miss
(`rule:packaging/a-bad-cache-entry-is-a-miss-never-an-error`): that file is checked as if no record
existed.

**A file whose reads moved is checked as now**, and a new record is written for it beside its
entry. A record is read, used and dropped, so a warm start keeps nothing in memory a cold one does
not. On disk a record is about the size of the file's check output in memory, about 10 KB for a
file of 220 bytes, inside `opcache.file_cache_max_size`, and the store's eviction removes it like any
entry.

**A cached result equals a fresh one.** `a_warm_start_reports_what_a_cold_one_does_after_every_kind_of_edit`
compares the diagnostics and the emitted code of a warm and a cold process after each kind of edit.
A difference is a read the record is missing, and the fix records that read. It never skips less by
hand.

**A server that keeps its edit state skips the same work in memory.** Under `[opcache] incremental`
a recompile reuses each source file's checked result whose reads did not move
(`rule:config/an-edit-reaches-the-next-request-without-a-restart`), without reading a record. A
cold compile generates each function once: it compiles the functions the store misses, and places
every function from the same pieces it stores.

The cost of the code half is judged by one number: the margin by which placing stored code beats
the code generation it replaces. **A cache that does not beat compiling is a cache to delete.** The
guard states the margin it holds the loader to, and a change that brought placing and relocating
within that factor of codegen is the one thing that reopens the file format — with an IR class list
versioned alongside the file, never a serialised runtime type.

A cold run pays its compile once per distinct function and environment, ever; every later run, in
any process, is a parse, a read of each record, a verify, a placement, the relocations and an
`mprotect`.

**Declined:**
- **Check outputs written with their ids.** A `TypeId` belongs to one interner and a `SourceId` to
  one load order, so such a record is valid in one process only.
- **A record of diagnostics alone, with a whole-program fallback.** Every pass after the check reads
  each file's part of the expression table, so it skips a walk only where every file hits, and never
  after a body edit or on a run, a test or a server start.
- **A daemon that keeps the change graph between two `nvs check` calls.** It is a resident process
  the user did not start, and a local socket that answers questions about the source.
- **Skipping the parse of an unchanged file.** Its rows are what the other files' reads compare
  against, and a parse costs a fraction of the check it lets a process skip.
- **A second walk through the JIT on a cold compile.** With function reuse the placer runs on every
  compile anyway, and one walk halves a cold compile's code generation.
