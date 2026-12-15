`nvs lsp` is a front process that owns the editor's stdio and runs the analysis in a child of the same
binary, and the front replaces that child at its long idle after editor work, over its memory ceiling
at rest and after a crash, without the editor seeing a restart. The front keeps what the editor sent
that is not on disk, replays it into each new child, and grows nothing with work. Only the language
server is split this way: `nvs serve` and `nvs test --watch` stay one process.

**Why.** The in-process drop at the long idle (`programs/memory-comes-back-to-its-baseline`) frees
what the counters see. A new process also returns what the allocator kept and what no counter sees,
and it is the one recovery from a crash that the editor does not have to notice. The editor tracks the
front, so a child that ends is never a server that ends.

**The shape.**

- **The front is `nvs lsp`, and the child is `nvs lsp --analysis --generation <n>`.** Both flags are
  hidden from the help, and `<n>` counts the children from 1. The child is the whole server. The front
  spawns `std::env::current_exe()`, which is the extension's verified copy
  (`ide/the-extension-runs-a-copy-of-the-binary`), so the child is always the same build as the front.
- **No setting and no flag turns the front off.** `nvs lsp --analysis` run by hand is a whole server on
  stdio, which is enough for debugging.
- **The front lives in `crates/nvs-lsp/src/front.rs`**, with `front/wire.rs` (the framing) and
  `front/mirror.rs` (the state it replays).
- **The front forwards each message's bytes unchanged.** It has its own `Content-Length` framing and
  does not use `lsp_server::Message`, which would parse every message into a tree and write it again.
  For each message it reads only the top-level `id`, `method` and, for `$/progress`, the token, through
  a borrowed struct that skips every other field (`serde::de::IgnoredAny`). It never builds a
  `serde_json::Value` of a forwarded message. A message from the editor that the mirror needs
  (`initialize`, `didOpen`, `didChange`, `didClose`, `didChangeConfiguration`,
  `didChangeWorkspaceFolders`) is parsed in full.
- **The child's stdout is the pipe to the front, and its stderr is the front's stderr**, so a panic
  message still reaches the editor's output channel (`ide/stdout-belongs-to-the-protocol`).
- **The child ends when its stdin closes, whatever it is doing.** `lsp-server`'s reader thread sees the
  end, and every stop point in the loop that peeks the channel treats a closed channel as a stop. When
  the front ends in any way, the system closes its pipe ends, so this one rule holds on every platform.
  As a second net, the front kills a child that has not ended 2 s after the front closed its stdin. The
  deadline starts when the front closes the pipe, not when the child's stdout ends, so a child that
  runs on with its stdout open is ended too. This is not hang detection: the front never judges a
  working child, it ends one it already told to end.
- **A message has a cap.** The front's framing refuses a `Content-Length` over 256 MiB: the front
  writes one line to its stderr and ends with a failure status. Below the cap it reads in steps of at
  most 1 MiB and grows the buffer as bytes arrive, so a peer that names a large length and sends
  nothing costs one step. A real message arrives whole and costs nothing more.
- **The child's first message is its build stamp** (`nvs/child/build`, `nvs_config::cache::build_stamp`),
  and the front compares it with the stamp it read when it started. A binary replaced while the editor
  runs is another build. The front then closes that child's stdin, drops all it sends, tells the editor
  with one `window/showMessage` warning that `nvs` was updated and the language server needs a restart,
  and starts no further child. It never speaks to another build. A first message that is not the stamp
  counts as another build, so an older binary that sends none is treated the same way.
- **A child that cannot start stops the front, and the front stays up.** A failed start is logged and
  shown with `window/showMessage`, once the editor has sent `initialize`, and leaves the front stopped
  as three crashes do. Before `initialize`, its answer carries the reason. A failed start fills the
  crash window, so an edit tries again three minutes later.

**What the front keeps and replays** (the mirror). It is what the editor sent that is not on disk:

- the raw `initialize` request, and the `initialized` notification;
- the last `workspace/didChangeConfiguration`, and the workspace folders added and removed since
  `initialize`, as two sets: a folder added and removed again keeps nothing;
- every open document's URI, language id, version and text. The front applies each `didChange` with
  the server's own `change_range`, in the position encoding the child's first `initialize` answer named
  (`ide/positions-have-one-home`);
- the dynamic registrations the editor accepted, by registration id;
- the progress tokens a child began and has not ended.

A replacement gets the saved `initialize`, whose answer is not forwarded because the editor already has
one from the same build, then `initialized`, the configuration, one `didChangeWorkspaceFolders` from
the folders of `initialize` to the current ones, and one `didOpen` per open
document with its current version. Then the front sends `workspace/semanticTokens/refresh`,
`workspace/inlayHint/refresh` and `workspace/codeLens/refresh` to the editor, each only when the
editor's capabilities allow it, so the editor asks again.

**Messages across a replacement.**

- **One child at a time.** The old child's stdin is closed first, and the new child starts once it has
  ended. The peak is one analysis, never two.
- **Ids and tokens never repeat across children.** The child puts its generation in every id and token
  it makes: `nvs/indexing/<g>.<n>` and `nvs/apply-edit/<g>.<n>`. The front rewrites nothing.
- **A registration the editor already accepted is answered by the front.** A replacement's
  `client/registerCapability` for `nvs/watch-files` gets a success answer from the front and does not
  reach the editor, because VS Code fails a second registration with the same id.
- **A progress the ended child began is ended by the front** with a `$/progress` `end`, so the editor's
  status bar keeps no spinner.
- **The editor's reply to an ended child's request is dropped.**
- **A message from the editor during a replacement waits**, in order, until the replay is done. A
  request in flight when a child crashed gets `ContentModified` (-32801), and the editor asks again
  where it matters. A planned replacement waits until no request is open in either direction: none
  from the editor in flight, and none the running child sent that the editor has not answered. So it
  has none, and no answer of the editor is dropped.

**When the front replaces the child.** Three triggers, and nothing else:

1. **At the long idle, after editor work.** The child's long idle saves the records and the index and
   does its own drop, as `programs/memory-comes-back-to-its-baseline` says, and then sends the front
   `nvs/child/longIdle`. The front replaces the child only if the editor sent work since this child's
   replay ended; otherwise each replacement would start the next one ten minutes later, forever. Work is
   any request or notification but `initialize`, `initialized` and `nvs/idle`; an answer to a request
   is not work. A child kept at its long idle is logged too. The in-process drop stays: it is tested,
   it is on the floor, it is the whole mechanism when `nvs lsp --analysis` runs alone,
   and it costs milliseconds before the child ends. It replaces at every long idle and not only when
   the heap grew, because the open documents change between two long idles, so no exact baseline exists to compare against, and a replacement while the user is away
   costs nothing they wait for.
2. **Over the ceiling, at rest.** When the child comes to rest after work, it reads
   `budget::process_live_bytes()`. The ceiling is the larger of 4 × the live heap at its first rest and
   that heap + 1 GiB. Over it, the child sends `nvs/child/overCeiling` with both figures, once, and the
   front replaces it once no request from the editor is in flight. At every other rest it sends
   `nvs/child/rested` with the live heap, which the front keeps for its log line. The heap is read at
   rest only, never during work, so a large check's real peak never triggers it. Before its first rest,
   a child has no ceiling. A child rests only after work: `initialized` is part of the handshake, so the
   first rest follows the first document the editor opens, or the replayed ones.
   After two ceiling replacements in one hour the front does not do a third: it logs an error with the
   figures, because a project whose resting memory really is that large would otherwise be replaced in
   a loop. Both numbers are constants with no setting, for the reason
   `programs/memory-comes-back-to-its-baseline` declines a setting for its idle times.
3. **After a crash.** The child's pipe closes, or it exits, with no `exit` from the editor. The front
   starts a new child at once. After three crashes within three minutes it starts none until the editor
   next sends `didChange`, `didSave` or `didChangeWatchedFiles`, because the input that crashes the
   checker is usually still open. An edit starts one child only while the three-minute window has room
   for another crash. Inside a full window an edit changes the mirror alone, and the next start replays
   it, so a child that crashes at every start is started at most three times in three minutes, however
   fast the user types. While no child runs, every request gets `RequestFailed` (-32803) with a message
   that says when an edit starts the analysis again, and the editor gets one `window/showMessage` error.

Every replacement is logged through one `window/logMessage` at the `Log` level: its reason, the ended
child's live heap at its last rest, and the new generation. The front forwards none of the child's
`nvs/child/*` notifications to the editor. `crates/nvs-lsp/src/front/child.rs` is the child's
side, and `crates/nvs-lsp/src/front.rs` the front's.

**Tests.** The front's tests start the real binary, wait on messages and never on time, and move the
idle clock with the `nvs/idle` notification. Three test-only hooks are honoured only in a debug build
(`cfg(debug_assertions)`), so the release binary has none: `nvs/test/replace` to the front replaces the
child now, `nvs/test/windowPassed` to the front empties its crash window, the `nvs/test/crash` request
ends the child at once with exit code 70, and `initializationOptions.test.ceiling` sets a ceiling in
bytes in place of the computed one. The environment variable `NVS_LSP_TEST_CHILD` gives a child a
misbehaviour: `runs-on` keeps the first child running after its stdin closes, `exits` ends every later
child at its start, `cannot-start` makes every later start fail, and `other-build` makes every later
child report another stamp. The front's live heap is read as the child's is, through
the counting line of `window/logMessage` when `initializationOptions.count.work` is on, under a prefix
of its own (`front::AT_REST`). The front logs it once per replacement, at its first rest: the new child
rested, no message waits, and nothing is outstanding either way. So two readings compare to the byte,
and `the_front_grows_nothing_over_ten_replacements` holds the second and the tenth equal. The front
parks its thread once at start (`front.rs`, `park_once`), so the state `parking_lot` makes at a
thread's first wait on a contended lock is made before the first reading, not in some later round. Each
replacement's line also names the new child's process id, which `bun nv lsp-start` reads to print the
memory of both processes.

**The feature's attack and bench.** The crash attack is `lsp_replace`'s two crash tests,
`a_crashed_child_is_replaced_and_its_requests_get_content_modified` and
`three_crashes_in_three_minutes_wait_for_the_next_edit`, not a file under `tests/hostile/`. A hostile
case is a program `nvs run` runs, and none reaches the front. A `.cmd` case could run `nvs lsp` with an
`.in` feed, but git writes the feed with LF line ends (`.gitattributes`) where LSP framing needs CRLF,
and the run would write records to the user's data folder. No document crashes the release analysis,
since one that did would be a checker bug, and the crash hook is debug-only. `overshootScan`'s doc
allows a test as the attack where no `.nvs` program reaches the code. No bench file is owed: a `tool`
feature owes none (`tools/nv/proofs/collect.ts`, the `tool:` row), and a `benches/members` program
cannot reach the front. The front's growth is the *Latency* figure below: one scan, linear in a
message's bytes.

**What it costs.**

- **Memory:** one more process. Its code pages are the same file's and are shared. Its private heap is
  the mirror: the text of the open documents a second time (kilobytes to a few MB), the saved start
  messages and the registrations. All of it is O(open documents), and none of it grows with work.
- **Latency:** one more pipe hop each way, and one scan of each message's bytes to read its `id` and
  `method`. The largest answer the server sends is the semantic tokens of the largest file of the
  16-copy tree, `src/C16/App.nvs` (57 KB): 25,966 bytes. Over 1000 requests on the release binary on
  Windows, its median time to the answer is 0.916 ms through the front and 0.836 ms from
  `nvs lsp --analysis` alone (`bun nv lsp-start --copies 16 --open <file> --tokens 1000`, with and
  without `--analysis`). So the front adds 0.08 ms to that answer, both hops and both scans included,
  about 3 ms per MB. The scan is one borrowed pass with no allocation (`Header::of`).
- **A replacement:** one warm start. The child reads every record and the index back from the store, as
  the long idle's read-back does. It parses each open document once for its tree and checks no file
  the store has a record of (`rule:packaging/a-warm-hit-skips-codegen-not-the-front-end`), the same
  counts as a warm start with the same documents open (`the_replacement_checks_no_file_the_store_has`).
  At the long idle the user is away. Over the ceiling and after a crash, the next answer waits for that
  warm start.

**Declined:**

- **A replacement on a timer or after a number of requests.** A count of requests says nothing about
  memory, and a timer replaces a healthy child while the user works.
- **Detecting a hung child.** Any time bound would also end a long, real analysis. A hang is a bug in
  the compiler, and **Novis: Restart Language Server** still works.
- **The OS memory figure as a trigger.** It moves by pages and by the allocator's choices. The live heap
  is exact, and the long-idle replacement covers what the OS figure would add.
- **Starting the new child beside the old one.** It has no gap, but it doubles the peak, and the user is
  away at the long idle.
- **A child per workspace folder or per program.** The server reads only the first folder, and more
  processes would duplicate the shared index.
- **A Job Object or a parent-death signal to end the child.** Each differs per platform. When the front
  ends, the closed pipe ends a child that reads its stdin, and while the front runs, its deadline ends
  one that does not. The case left is a front killed while its child ignores its stdin, which is a bug
  in the child, as a hang is.
- **Speaking to a child of another build.** The front and the child share private notifications and
  test hooks that change between builds. A restart of the language server costs the user one command,
  and a mismatch nobody notices costs wrong answers.
- **Parsing every forwarded message with `lsp_server::Message`.** It builds a tree of each message and
  writes it again, on every answer the editor waits for.
- **A change to the VS Code extension.** The front is invisible to it, and its default restart stays as
  the net for the front itself.
