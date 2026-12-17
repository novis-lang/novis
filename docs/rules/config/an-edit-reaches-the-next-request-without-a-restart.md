A source change — an edited, added or removed file anywhere in a program — reaches the next request
without a restart or a reload, in every mode. The compiled-unit cache is keyed by **content**, not by
path: `UnitKey { path, program_digest, probe_hash, env_hash } → CompileState`, and a `Ready` entry is
write-once — nothing already in the map is ever mutated or torn. In front of it sits one small
indirection, `path → current key`, which is the pointer a change swaps.

**A unit is keyed on its whole program.** A compile records every file it read, with the stamp
(`mtime` and size) and the digest it read, and the key's digest is the whole-program digest the
on-disk artifact cache computes. A check of a unit looks at every one of those files, every
`autoload` path the compile probed, misses included, and every directory a discovery query listed
(`rule:packaging/autoload-probes-fold-into-the-cache-key`). Under `mtime` a file whose stamp did not
move is not read; under `hash` every file is re-hashed. `mtime` is only a pre-filter: the content
digest is the key, so a coarse clock cannot serve stale code. A pass a watcher event started looks
at the event's paths alone before its compile, and the compare after it looks at every one
(*A round takes one `stat` per file, after the compile*, below).

**No request makes a file-system call to revalidate.** A request resolves a path to the unit its
pointer names, which is a map lookup; a path nothing has resolved yet is an ordinary cold compile.

**A cold compile runs off the core, and the other requests of that core keep running.** On a core,
the request that names a program with no unit hands the work to its core's blocking pool as two
jobs: the `stat` and read of the entry file, then the compile itself. The claim of the compile's
flight and of a gate place runs on the core between the two. Both jobs open the `Detached` bracket
and run through `run_for_process`, so the unit's memory and the compile's CPU time are the
process's, not the request's. A caller behind the same flight, or behind the gate below, registers a
`RemoteWake` and parks on its core, holding no pool thread; the landing wakes every flight waiter,
and a freed place wakes the gate's next ticket. Off a core (`nvs run`, `nvs test`, the timed pass)
the same work runs on the calling thread. **Cost:** one pool thread stack per compile in flight,
which the gate holds at two, one `RemoteWake` per parked caller, freed when it wakes, and two
hand-offs per cold compile against a core stopped for the whole compile.

Off the request path, a task on the compile pool checks every loaded program once per
`revalidate_freq`. A server started in `development` mode also watches, through the system's file
watcher, each directory that holds a file a loaded program read and each directory a discovery query
listed. An event that names a file a loaded program read, a new `.nvs` or `package.toml` in a listed
directory, or a configuration file the server loaded starts a check at once, and the timed pass is
its fallback. A server started in `production` starts no watcher, and the timed pass is its only one.

**An event is a hint, never a fact.** It says only "check these paths now". Its kind is never read,
because backends merge kinds and editors save through temporary files and renames. What changed is
decided by the stamps and digests the check compares, so a late, merged or lost event costs a delay,
never stale code, and an overflow checks every loaded program. The server's own cache writes, editor
temporary files and `.git` never start a check.

On a change the check waits until no file of the program has moved for `[opcache] settle`, measured
from the newest stamp, and in development from the later of that stamp and the last event, so an
event never makes the window shorter. It then compiles the program through the same single-flight
machinery a cold compile uses, and compares every file the program read with the disk again, by
stamp and digest and never by the events, including the files whose checked result or code it
reused. Only then does it swap the pointer, publishing only if nobody moved it since. An idle
production server takes a change within `revalidate_freq` plus `settle`, and a watched development
server within `settle` plus the compile.

**A newer change stops the compile it outdates, and no other.** A change a timed pass or an
`nvs reload` finds in one program stops only that program's compiles of another disk: it sets the
stop flag of each compile of that path in flight whose key differs from the one its own look spells
(`Compiler::want_for`). A compile of the disk the look sees goes on, and the pass or the reload waits
for it and its compare, so that compile is never paid twice. A program that reads the changed file
finds its own change in the same pass. A watcher event stops the compiles of the programs that read
or listed its paths, and the pass it wakes looks at those programs alone. A pass no event started,
and the first pass after a `revalidate_freq` with no pass of every program, looks at every program,
so an event the watcher lost costs a delay. The compiler also keeps one `wanted` generation, which
a rescan or an error of the watch raises. A compile records the generation it started under and its
own flight, and `Compiler::outdated` is the one test of whether it must stop. Each stop point calls it: before each file's check, before and after the
lowering, at each job the code generator's pool hands out, before the placement and before the swap.
One function's machine-code compile is not interrupted, so a stop costs at most one function per pool
thread, and the next compile starts at once. Cost: two relaxed atomic loads per stop point, off the
request path.

**At most two compiles that requests start run at once.** A request for a program with no unit
compiles it, and that compile is counted against the process, because the unit outlives the request.
So no request's memory limit bounds it, and a gate two wide does (`Compiler::requested`). A third
waits for a place inside its own request's time. It is not a setting. Cost: latency for a third
unloaded program asked for at the same moment, which happens after a start or a long idle. It buys a
bound of two compiles' working memory beyond the loaded units, about 22 MB each on a large app. A
background check does not pass the gate.

**A stopped compile keeps exactly what it finished, and nothing else.** A file's checked result
enters the per-file cache only once its check ended, and a compiled function enters the kept code
under its key. Both are keyed by what they read, so the next compile reuses whatever the newer change
did not reach. Every half-built unit, mapping and descriptor is freed before the next compile starts.
A stopped compile is not a failure: it publishes nothing, writes no `program reloaded` or
`program reload failed` record, fails no request
(`rule:config/a-broken-edit-fails-the-requests-that-resolve-it` reaches only a compile that ended),
and the server keeps serving what it served. A program whose files never hold still keeps its last
good version live and never swaps, because no server can match a disk that keeps moving. Each
restart costs only what moved since the last one, so the swap comes with the first gap as long as
one incremental compile.

**A recompile does the work the edit reached, not the program's.** Machine code is reused function
by function from the store (`rule:packaging/an-artifact-is-one-immutable-content-addressed-file`):
a function whose key did not move is placed as stored, in every mode. Under `[opcache]
incremental`, `true` in `development` and `false` in `production`
(`rule:config/a-startup-default-is-never-flipped`), the compile pool also keeps three things per
written entry path: each function's code, so a reuse reads no disk; each source file's checked
result, keyed on its text and the declarations its last check read; and each source file's function
keys, with the reads that decided them. A recompile then checks a file whose text moved and each
file that reads a declaration whose signature moved, and no other. The back end follows the same
change graph (`rule:ide/one-change-graph-answers-every-caller`), in three steps:

- **Lowering.** A source file's lowered part is a query of the change graph. Its recorded reads are
  the file's checked result and the rows its lowering read: the layouts, the enums and the
  signatures of what it calls. A recompile lowers a file only when one of those reads moved.
  Lowering a changed file reads the other files' declarations and layouts, never their IR, so a
  lowered part is freed once its functions are emitted and no unchanged file's IR is kept. The
  ownership pass runs per function on its lowered part, and another function's summary it reads is
  a recorded read with early cutoff, like a row.
- **Emit.** A function is emitted only when its lowered part or a declaration its emit reads moved.
  Every other function keeps its key and its code from the last compile. The key in the store is
  still the hash of the emitted code, so no stored code is read under a weaker key. Class
  descriptors and the program's declarations are folds of per-file parts, so a body edit rebuilds
  neither, and a property edit rebuilds only its own class's descriptor.
- **Placement.** Under `incremental`, each source file's code is placed in a mapping of its own,
  and an unchanged file's mapping is shared by every program version that uses it
  (`rule:packaging/an-artifact-is-one-immutable-content-addressed-file`). A recompile places only
  the files whose code moved. With `incremental` off, the whole program's code is placed again as
  one mapping with direct calls.

A body edit checks one file, lowers one file, emits one function, places one file and writes one
source-file entry at every program size. A comment edit does the same and emits only the function
whose own lines it moved: a function below it keeps its code and its key, because its lines are an
offset from its base line, which the placer writes
(`rule:errors/a-record-names-where-it-was-produced`). The `program reloaded` record carries those counts, with
`lowered` in files, `emitted` in functions and `placed` in bytes
(`rule:config/a-reload-command-checks-now-and-waits`). A swap is logged once: where a watcher's pass
and an `nvs reload` that joined its compile both find it, the first one logs it, and the reload's
reply still names it. And `benches/scaling/compiler/reload.nvs`
holds them flat from 55 to 440 files. Every reused function is proven equal to a fresh compile's:
after each kind of edit, a test compares every reused function's bytes and relocations with a
whole-program compile's. A difference is a read the graph missed, and it is fixed there, never by
emitting more by hand.

**Note, measured and never a bound** (`rule:testing/perf-two-mechanisms`): on a 16-copy program of
the registry's library in `development` (1,281 files), a comment edit is served 194.5 ms after the
save on Linux with the watcher alone, and 164.1 ms with an `nvs reload` on save. On Windows the two
are 199.0 and 183.0 ms. The first request after the idle unload is served in 375 ms on Linux. The
largest steps left are the lowering of the edited file and the code generation of its one function,
about 30 and 23 ms. `bun nv serve-mem --served` and `--after-idle` measure each figure, and the
counts behind them are what `bun nv work-matrix --max-flat serve` holds flat.

**The store is written after the swap.** The compile keeps in memory the key of every entry it
knows, 32 bytes per source file, so it asks the disk about no entry before the swap. It writes
each new entry, the list and the hint once the swap is done. An `nvs reload` replies at the swap,
and those writes and the new watch set follow on a thread of their own
(`rule:config/a-reload-command-checks-now-and-waits`). That thread counts as a compile in flight
until it ends, and two reloads' writes run one after the other. A write that fails costs reuse at
the next process start, never correctness, so a reply that leaves first loses nothing. **Cost:**
one short-lived thread per reload, and a file saved in a directory the swap newly reached waits
for the next pass until the new watch set is in place.

The program's manifest is encoded after the swap too, with those writes. The compile takes the
manifest's reads, the hash of each file and the `stat` of each missed path and probe, before the
compare that keeps a deploy atomic, so a manifest never records a disk its unit was not built
from. The tables and the load view are encoded from the checked and lowered program, which the
unit keeps until that write. **Cost:** the compile's checked and lowered program, about what the
front end holds, kept from the swap until the write, where the compile freed them at its end. One
per compile in flight, freed with the unit where it never serves.

**A part lowered again replaces the stored one, and a start checks what each part assumed.** A
file's lowered part is stored under the file's lowering key, which covers its text and the
program's declarations, not the summaries of the functions it calls. A body edit that moves a
callee's summary lowers its callers again under the keys they had, so each part a compile lowers,
and the program's part, replaces the file the store has under its key. A part reused unchanged is
not written. A file's check record is replaced the same way: its key covers the file's text and
not what the check read, and a file is checked again only when its stored record's reads moved, so
the record that check writes replaces the stale one. Each part also carries one digest of what its functions assumed: each callee's summary
and the IR of each function a form read. A process that starts from the store computes the digest
again from the parts it loaded, and a part whose digest differs lowers the whole program. A
compile that stops between two writes, or a replace the system refuses, then costs one lowering,
never stale code. The process's lowering switches, in-place changes and the cheaper forms, are part
of the environment digest, so a run with one off shares no stored file with a run without it.
**Cost:** nothing on a request, and nothing where `incremental` is off, as it is in production by
default; 32 bytes per stored part, and one pass over the stubs at a start.

**A round takes one `stat` per file, after the compile.** Every file the program read and every
directory it listed is stamped once, in the compare before the swap, including the files whose
lowered part or code was reused. That compare keeps a deploy atomic, so it grows with the program
and stays. A background compile takes no stamps of its own before that compare. A pass a watcher
event started looks before its compile only at the paths the event named, and at each program's
probes. Every other file keeps the stamp the last check confirmed, and the settle wait reads those
stamps with the event's time. A pass that holds a program back for that wait gives its paths back,
so the pass timed for the wait is narrowed to them too. So a watched edit stamps each file once. The
first edit after a start is narrowed as well: the start's own compile took every stamp. The
narrowing covers the trace the last check confirmed, or else the last compile's trace. Another trace
kept for the same entry content is compared with that trace by digest at every path the event did
not name, so an undone edit is still found without a compile. A path only that other trace names,
and a retake after a missed write, are checked whole. A pass no event started takes one finding pass
over every file before its compile, since nothing else names what moved. A write no event named is found by the
compare. That compile
publishes nothing, and the same pass takes the program again, up to three times, so the write never
waits for the next pass. `nvs reload` adds its own look
(`rule:config/a-reload-command-checks-now-and-waits`). With `incremental` off, the kept results and
code are freed when the compile ends, so a production server's memory between deploys is its units
alone.

**An atomic deploy is atomic.** At the start of each compile the entry file's path is resolved
through every symlink and junction once, and the program is read through the real directory that
gives. After the compile the path is resolved again, and a different answer discards the compile, so
switching a `current` link between two releases never builds a program from both. A write during a
compile stops it once an event or a reload sees the write. Where nothing does, as on a production
server whose timed pass runs the compile itself, the compare before the swap finds the write. Either
way the compile swaps nothing and the quiet window starts again. The watcher keeps the same quiet window: an event only moves the
window's start later, and a production server, which has no watcher, measures it from the newest
stamp alone. A slow copy into the directory being served can still be seen half done if it pauses
for longer than `settle`, because no compiler can tell a pause from the end; switching a link to a
finished directory is the deploy that is always safe.

Where a design choice makes this rule harder to keep, the rule wins over latency, simplicity and
memory, and never over security.

A compile that fails leaves the pointer where it was
(`rule:config/a-broken-edit-fails-the-requests-that-resolve-it`), and a deleted file a program still
reaches is that case. The table keeps, per path, the unit in force and the one it replaced, so a
reverted edit is a pointer swap and not a compile.

There is no stop-the-world phase and no second process, and a client cannot trigger a recompile —
only the program's own files changing do. The one local exception is
`nvs reload` (`rule:config/a-reload-command-checks-now-and-waits`): the serving account or an
administrator runs the same check at once, through a private endpoint no request can reach, and it
compiles only what that check finds moved. It still `stat`s every loaded file, because a watcher can
drop events and the caller says its writes are done. It is also the only thing that skips `settle`.
The cost is one `stat` per loaded
file, and one per listed directory, per `revalidate_freq`, off the request path. Only a program some
request has loaded is checked, so a deploy that touches many files recompiles only the programs in
use. The table is the one structure every core shares, so a swap made by the check is what every
core's next lookup reads, with no broadcast and no second cache to keep in step. A warm start in
production reads source too: every file a program reached is `stat`ed at the first check, which is
the price of seeing a change at all.

**The watch set follows the loaded programs.** It is replaced after each swap and freed with the
program, and it never covers the whole project tree. A file system that sends no events is named
once: on Linux, `statfs` reports NFS, CIFS, SMB, 9p (WSL's `/mnt/<drive>`), FUSE, Ceph or AFS; on Windows,
`GetDriveTypeW` reports a network drive; on macOS, `statfs` reports `nfs`, `smbfs` or `webdav`. On
those, and where a watch cannot be set, the watch limit is reached or the watcher reports an error,
the server logs one line that names the cause and says changes are found every `revalidate_freq`.
The watcher is the `notify` crate: ReadDirectoryChangesW on Windows, one handle per tree; inotify on
Linux, one watch per directory; FSEvents on macOS, with no latency. Never kqueue, which holds one
descriptor per file.

- **Memory:** each unit keeps the list of files its compile read, with a stamp and a digest per
  file. The path pointer is a second map beside the content-keyed table, one entry per entry
  file. Beyond the two units each path keeps, an older unit is freed when the last request holding
  it ends, so units stay in proportion to entry files, never to edits. Under `incremental`, each
  entry path also keeps its files' checked results, their function keys with the reads that
  decided them, and its functions' code, for the unit in force only: about what `nvs check` peaks
  at for the program plus its machine code, about 200 MiB at 440 files. No lowered IR is kept.
  Each file's text is kept too, with the stamp it was read at and a 32-byte hash, so a compile
  takes the text of every file the round's look found as it was and reads only the files that
  moved. The compare after it treats a stamp other than that text's own as a move. The texts are
  the program's source: about 9.5 MB at 1,280 files (the 16-copy tree of `bun nv serve-mem`), and
  the same per file under `nvs test --watch`.
  Each entry path also keeps its last clean walk (`nvs_lsp::graph::KeptResolution`): the walk's
  result, each file's walk shape, the grant table and packages, and one path and 32 bytes per file
  its map read. It is about 5.0 MB on the same tree, beyond the parsed statements the parse cache
  keeps and the walk shares, measured as the bytes its drop frees. A compile whose round found every probe, missed path and listed directory as it
  was, and every file but the walk's own as it was, splices each moved file into it and runs no
  walk, grant read or package check; anything else walks again. It is freed with the session.
  Each entry path also keeps its class layouts (`nvs_types::KeptLayouts`): each file's own
  properties, methods, hooks, constants and attributes under its id and text hash, the same rows
  merged for the program, one copy of its class graph, and the table of layouts, each layout
  shared by a refcount. A compile lays out only a class whose own rows, or a supertype's, moved,
  and every class when the class graph moved, so a body edit lays out none. It is about 10.8 MB at
  1,279 classes on the same tree, about 8.4 KB per class, measured as the live bytes its first
  build leaves. A body edit's build leaves none. It is freed with the session.
  A reused function's lowered record (`nvs_ir::ir::Stub`) is shared by its kept part, the linked
  program and the next kept part, and copied only where a link changes it, so a body edit copies
  none.
  Placed code costs one mapping per source file, rounded to a page, shared by the versions that use
  it and freed when the last one ends, and one call table per program version, one pointer per
  function. On Windows a mapping reserves 64 KiB of address space, so 1,400 files reserve about
  90 MB of it, of which only the written pages are committed. Each entry path also keeps its
  placement: the slot of each name the code reaches, the call table's rows, each file's mapping
  by its content, and per file its function starts, slots, base lines and pieces. A body edit
  writes only its own file's rows and keeps every other file's. It is about 6 MB at 31,486 slots
  and 1,090 placed files on the same tree, counted from the capacity of each map and list, and
  the same after every edit. It is per program, never per request or per edit. A stopped compile leaves only the checked results and function code it
  finished, which the next compile reuses, so memory grows neither with edits nor with reloads nor
  with stops. In development the watcher costs one OS watch per watched directory, about a hundred
  bytes each, and the one thread the `notify` crate starts. A production server pays neither.

**What is on disk.** All of it for the program. The quiet time is measured from the newest
modification time among the files the program's last compile read. `nvs serve <file>` keeps its
entry unresolved, but resolves its mount root once at boot, so its static files still come from the
release it started with. A `[[server.mount]]` table resolves every entry and root at boot, so a link
switch does not reach a server that mounts one.

**Declined:**
- **Trusting the watcher alone.** Its watches are a finite OS resource, it sends nothing on many
  network file systems, and a backend can drop or merge events. So the timed pass and `nvs reload`'s
  `stat`s stay, and decide what changed.
- **A watcher in production.** The timed pass picks a deploy up within about 2 s already, and
  production gets no new moving part.
- **A watcher of the whole project tree.** It costs watches for files no program reads, and inotify's
  per-user watch count is limited.
- **A shorter `revalidate_freq` in development in place of a watcher.** It moves the cost to every
  idle second, and the delay never reaches zero.
- **An `[opcache] watch` switch.** The timed pass already covers a file system whose events are lost,
  and a watch that fails falls back by itself, so nobody needs to turn watching off.
- **Reading an event's kind.** Backends merge and reorder kinds, and the digests already decide.
- **Letting the running compile finish and throwing it away.** A burst of saves then pays a whole
  compile per save that nobody is served. A compile of the disk the caller sees is never stopped or
  thrown away: the caller joins it.
- **A bound on how many times a compile may be stopped.** It would report a healthy program as
  failed while somebody types.
- **A deploy signal in production**: an `[opcache] apply` key, `nvs reload` as the only trigger, a
  git index check or a release manifest. The quiet window already handles nearly every deploy, a
  slow FTP upload included, and production keeps its automatic pickup.
- **The development `settle` in production.** The quiet window is production's safety net.
- **A restart, or a supervisor that respawns the process, on a change.** It drops every in-flight
  request, not only the ones that touch the changed file.
- **One global generation counter compared on every lookup.** It serialises unrelated files'
  updates against one another's readers. Swapping each path's pointer only if it still names the key
  the check started from needs no counter, and a slower compile of an older edit loses that compare.
  The `wanted` generation is read by a compile at its stop points only, never by a lookup.
- **One `wanted` generation raised by every change.** A change to one program stopped the compile of
  every other program, so a busy tree could keep a large program from ever finishing. A counter per
  program would need a table that grows and shrinks with the loaded programs. The stop flag lives on
  each compile's flight, which already exists for as long as the compile runs.
- **Mutating a `Ready` entry in place instead of the path pointer.** A `Ready` entry is read
  without synchronisation because its content never changes. Collapsing the two maps into one
  `path → state` map gives that up, and every guarantee above rests on it.
- **Trusting `mtime` alone.** It fails on containers, some network mounts and coarse clocks, which
  are the file systems least likely to be noticed failing.
- **Checking every file on the request path.** It is correct, and it puts the whole-program `stat`
  and every recompile in front of whichever request arrives first. A request that arrives during a
  `git pull` could also compile a program from half of the old tree and half of the new one.
- **Compiling a function on its first call.** A recompile would then be one function's work, and
  the cost moves onto whichever request calls it first. Every file a server serves is compiled
  before its socket is bound, and nothing on the request path is made on first use.
- **A file's checked result keyed on its own digest alone.** It cannot see a signature edit in
  another file that this one reads. The key holds the declarations the last check read, which the
  language server already records.
- **A function key computed from the lowered IR in place of the emitted code.** It would key stored
  code by a hash that might miss a read, and a wrong key serves wrong code. The change graph decides
  what is emitted, and the emitted code stays the key.
- **Sharing code between versions in production.** It needs the call table, one more load per call
  between files on the request path, for a reload that happens a few times a day
  (`rule:packaging/an-artifact-is-one-immutable-content-addressed-file`).
- **Lowering the whole program when any file moved.** At 1,400 files it is most of a reload's time,
  for an edit that reached one file. A lowering step that cannot be split per file runs over the
  program only when the program's combined row hash moved.
- **Compiling every entry and job program at the start and on `nvs reload`, so no request compiles.**
  It covers only those two moments: the idle unload and a program first named later still stop a
  core, and it holds units for programs that may never run.
- **One process-wide compile thread in place of the core's blocking pool.** The pool already exists,
  is bounded, ends its threads at rest and carries a panic back to the task. A second pool would
  duplicate all four.
- **Pushing an edit to every process of a fleet.** Sub-second propagation across processes or hosts
  is a distribution problem, not a concurrency one. A signal for it would feed the same pointer swap.
