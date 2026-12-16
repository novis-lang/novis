The on-disk artifact cache is a fan-out directory of content-addressed files:

```
<cache_dir>/<key[0:2]>/<key[2:]>.nvsc
```

**The unit of code is a source file, under a small program list.** Every kind of file below shares
the path scheme, the header, the verify and the eviction, and each payload opens with a magic of its
own (`NVSE`, `NVSL`, `NVSH`, `NVSR`, `NVSK` and the manifest's), so no one of them decodes as
another:

- **A source file's entry** holds the machine code of every function whose first statement is in
  that file, each under its own key, and the literals they reach. Its key is
  `BLAKE3(BLAKE3("nvs file entry" ‖ each function key) ‖ env_hash)`, so two programs that share a
  file whose functions compile alike share its entry.
- **The program list** is each entry's key in program order, under the unit's key, `key =
  BLAKE3(content_hash ‖ env_hash)`. The content hash covers every file of the program and the
  grants digest below.
- **The hint** names the last list written for one program, under a key from its entry file's
  path, its unit kind and its optimisation level. It is the one file the store replaces, by the
  same rename, and it is how a process with nothing in memory reuses functions after an edit.
- **A source file's record** is what its last check proved: its recorded reads, its rows' hashes,
  its check output and its function keys, with no process's ids in it
  (`rule:packaging/a-warm-hit-skips-codegen-not-the-front-end` says what each is for). Its key
  is `BLAKE3(BLAKE3("nvs file record" ‖ canonical path ‖ text digest ‖ front-end key) ‖ env_hash)`.
  The front-end key is the one `nvs_lsp::records::front` builds for every command and the
  editor: the digest of the extension set and every `[[restrict]]` entry the check read, folded
  with the file's package and its `autoload` features where it has them. It holds no grant line:
  the grant pass below decides each grant after the check, on every start. A process that has
  parsed the file knows every part of the key, so it finds the record without a hint.
- **A record's key holds a list, `NVSK`, of the records kept for it** (`nvs_lsp::records::put`).
  The key does not cover the rows the check read in other files, the classes below a class it
  read through, the classes of a restricted namespace, or the package and features of another
  file whose class it lists or extends, so a library two programs read with other rows, other
  subclasses or other `autoload` lines has a valid record for each. A record is stored under
  `BLAKE3("nvs file record entry" ‖ key ‖ BLAKE3(its reads))`, and the list names the digest of
  each record's reads, newest first, at most 8. A start reads every listed record and keeps the
  first whose reads all hold, so neither program replaces the other's record. The list is
  replaced by the same rename as the hint; a record under its reads digest is the same bytes
  whoever writes it. An edit to the file moves its key, and an old record leaves the store by
  eviction. **Cost:** on disk, one record per distinct read set of a file, which grows with
  programs and never with runs; per start, one store read per listed record.
- **A file's lowered part and a program's** are records of the same shape with no reads, under
  `BLAKE3(BLAKE3("nvs lowered part" ‖ lowering key) ‖ env_hash)` and, for the program, a key over
  the lowering's marker and every file's canonical path in order. A lowering key covers the
  file's text, its canonical path, every row of the program and the grants digest below, and
  both keys start with the lowering's marker: test code or none, `nvs check`'s, and code placed
  per file or in one mapping. A development server under `[opcache] incremental` places code per
  file and takes each function's IR digest from its own code records, so its parts are keyed
  apart from `nvs run`'s, and neither command replaces the other's. `nvs run`, `nvs build` and
  a production server lower alike and share their parts. A part names no `SourceId`: a required
  file's script frame is `file#<digest>$script`, the first 16 bytes of a BLAKE3 of the file's
  canonical path, or of its name and text where it has no path. So a part lowered under one
  load order calls the same file under another, and a test compares the bytes of a part
  lowered under two. **Cost on disk:** a program run, tested,
  checked and served in development keeps four parts per file. The program part's key is not its
  content, so a lowering of the same files replaces it by the same rename.
- **A program's manifest** of every read its start made, and **a program's copy and form
  warnings**, are the other two payloads
  (`rule:packaging/a-warm-hit-skips-codegen-not-the-front-end` gives their keys and contents). A
  manifest's key is not its content, so a miss replaces it by the same rename, as the hint is.

**The grants digest is in every key past the check.** It covers the `[grants]` lines
and every `[[restrict]]` entry of the application's `package.toml`, and each loaded package's
`[[restrict]]` entries, `optional` list and file set (`nvs_config::grants::Grants::digest`). A
`Core\Cap::has` compiles to the capabilities its namespace holds, an ungranted `Core` call and a
restricted use do not compile, so the same files under another table are another program: every
lowering key and the program's content hash fold the digest in. The check reads no grant. A file's
record keeps each place a grant decides, and the grant pass decides them after the fold on every
start (`nvs_types::capability::judge`), so a grant edit checks no file again. The front-end key
folds the `[[restrict]]` entries alone, because a restricted use is reported inside the check. A comment or
any other table of `package.toml` keeps every key. A program's manifest lists each `package.toml`
the start read as a read, so an edit to one misses there first.

**A function's key is BLAKE3 over the code it would compile to:** the target and its flags, its
lowered Cranelift IR with each target renumbered by first use, and each target's name free of its
position. A unit function is named by its Novis name and a literal by the digest of its contents.
Every slot offset, static slot, literal and callee the emit read is an operand or a relocation
in that IR, so the key moves exactly when the code would. A function's statement, edge, query and
index numbers are relocations the placer writes, so its bytes do not depend on where it sits in
the program. An edit writes the entry of the file it changed, a new list and the hint, and a warm
hit compiles nothing: the list names every entry, and their code is placed as stored.

A stale or missing hint costs reuse and never correctness: every function reused is found under
its own key in an entry that passed its checksum.

**Code is placed per source file under `[opcache] incremental`, and shared between versions.** The
placer maps code into private memory, writes every relocation and makes it executable. With
`incremental` off, as in production, a program's code is one mapping and every call between its
functions is direct. Under `incremental`, as in development, each source file's functions go into a
mapping of their own. A call to a function in the same file stays direct. A call to a function in
another file loads its address from the program version's call table, which it reaches through the
runtime context the call already carries. An unchanged file's bytes are then the same in every
version, so one mapping of it is shared by every version that uses it. A mapping is counted by the
versions that use it and freed when the last one ends. A reload places only the files whose code
moved, and builds a new table. A call between files compiles to different code in each mode, so a
function's key differs between the two modes, and neither mode reuses the other's code.

A version is always one consistent tree. Shared mappings are keyed by content, as the stored
entries are, so two versions never exchange code by accident. A request takes one version's table
when it starts and keeps it to its end, so it never runs code from two versions.

**What it spends,** per process under `incremental`: one call table per program version, one
pointer per function, and one mapping per source file, rounded to a page. On Windows a mapping
reserves 64 KiB of address space, so 1,400 files reserve about 90 MB of it, and only the pages
written are committed. In development a call between files costs one load more. Production does not
pay it: `incremental` is `false` there (`rule:config/a-startup-default-is-never-flipped`), because
the load would sit on the request path, and a production reload, a few a day, places the whole
program as one copy. If a mapping per file costs more committed memory than one copy of the
program, files are packed into mappings of about 1 MB, and a mapping is replaced whole when one of
its files moves.

`content_hash` is BLAKE3 over every file the program
reached, each as its name, its text and its folder. The name is there because a diagnostic and a
throw's frame print it. The folder is there because a relative path given as a string literal compiles to an absolute
path joined to it (`rule:programs/relative-paths-resolve-from-their-file`), so the same file in another
folder is another program. The content hash is computed once per unit and shared with the in-memory
`UnitKey`, so a unit's bytes cross BLAKE3 one time however many caches it lands in. `env_hash` is the single environment digest of
`rule:config/the-extension-set-is-in-every-unit-key` — target triple, CPU feature bitset, compiler
build and the loaded extension set — and the same value keys the in-memory cache, so one process
cannot disagree with its own disk cache about what a unit was compiled against.

**The environment is in the address, not only in the header.** An artifact built for another machine,
another CPU-feature set, another compiler build or another extension set is a path this process never
looks up; the cost is one failed `open`, the same as any miss, never an open-then-reject. The extension
set belongs in the key because codegen emits a direct call to an extension trampoline, so the loaded
set is a codegen input like any other.

Both digests are cryptographic on purpose. One `nvs serve` shares one `env_hash` across every tenant's
source, so a key a tenant could collide on purpose would hand their artifact to another tenant's
request, and `rule:packaging/a-writer-publishes-by-one-atomic-rename-and-never-a-lock` is true only of a
collision-resistant key. What a non-cryptographic hash would save is small, and it is spent off the
request path. No shared index, no lock file and no manifest exist anywhere, and the hint is a
pointer nothing trusts: every entry is
independently creatable, verifiable and discardable, so a bug or an attack against one entry has a
blast radius of exactly one entry. The store is read and written by independent processes that share
no memory and no lock and may never overlap in time, so a design that needs a live coordinator does
not fit it. The `[opcache]` directives that govern the store are
`rule:config/opcache-file-cache-directives-are-system`'s.

The cost of an environment in the address is disk: a cache directory shared across a mixed fleet
(several CPU generations, a compiler upgrade half rolled out) holds one copy of a unit per environment
rather than one in total. Checking the environment after opening the file would change only when that
storage is paid, not whether.

**Declined:**
- **One packed store — sqlite, or a hand-rolled B-tree — instead of a file per entry.** sqlite is the
  kind of C dependency the pure-Rust policy keeps out, and a shared mutable index needs write
  coordination across processes that never talk; a corrupt index takes out every entry at once.
- **A shared manifest or LRU index beside per-entry files.** It is a second shared-mutable structure
  every reader trusts and every writer keeps consistent, the shape the in-memory cache already rejects
  for a per-path pointer (`rule:config/an-edit-reaches-the-next-request-without-a-restart`).
- **One file per program.** An edit to one function then compiles and writes the whole program
  again, so a reload grows with the program and never with the edit.
- **One file per function.** An object file's headers cost about 1 KB per function on disk, and a
  hit opens one file per function.
- **A relocatable object file per source file.** Each needs a Cranelift module of its own, which
  declares the whole program once per file. A piece is the function's bytes, alignment and
  relocations, and the store's own placer reads five relocation kinds; a function with any other
  kind is never stored.
- **A key from a list of the tables a function reads, kept beside the emit.** A table the list
  forgot would reuse stale code, which is a security bug. The emitted IR is the record of what
  the emit read, and it cannot forget one.
- **A function key computed from the lowered IR in place of the emitted code.** It would key stored
  code by a hash that might miss a read, and a wrong key serves wrong code. The change graph decides
  what is emitted, and the emitted code stays the key.
- **The call table in production.** It costs a load per call between files on the request path,
  for a reload that happens a few times a day.
- **Patching call sites in shared code.** An older version may still be running that code.
