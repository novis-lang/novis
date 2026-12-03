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
- its diagnostics, each as its text, its code and its positions as byte offsets in the file it
  names;
- the key of each function whose first statement is in the file, and each function's stub: what the
  link of the program reads from a function it does not lower again
  (`rule:config/an-edit-reaches-the-next-request-without-a-restart`).

**A record names no process's ids.** No `SourceId`, `TypeId` or interner index is written, and a
position is a byte offset into a file named by its path. So a record does not depend on the order in
which a process loaded its files, and a change to the checker's types is not a format change. A
check output with its ids stays in the memory of the process that made it.

**The store is trusted where the editor's index file is not.** The store lives in the private data
folder, and a server already runs machine code from it. The language server's index file lives in
the project and is untrusted input (`rule:ide/the-index-is-incremental-and-persistent`), so no check
output is taken from it, and `nvs check` and `nvs serve` never read it. A record that fails its
checksum, names another environment or does not decode is a miss
(`rule:packaging/a-bad-cache-entry-is-a-miss-never-an-error`): that file is checked as if no record
existed.

**A file whose reads moved is checked as now**, and a new record is written for it beside its
entry. A record is read, used and dropped, so a warm start keeps nothing in memory a cold one does
not. On disk a record is a few hundred bytes per file, inside `opcache.file_cache_max_size`, and the
store's eviction removes it like any entry.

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
  one load order, so such a record is valid in one process only, and every change to the checker's
  types is a format bump.
- **A daemon that keeps the change graph between two `nvs check` calls.** It is a resident process
  the user did not start, and a local socket that answers questions about the source.
- **Skipping the parse of an unchanged file.** Its rows are what the other files' reads compare
  against, and a parse costs a fraction of the check it lets a process skip.
- **A second walk through the JIT on a cold compile.** With function reuse the placer runs on every
  compile anyway, and one walk halves a cold compile's code generation.
