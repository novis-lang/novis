---
looper: 1
title: "Core\\Zip streams an entry of any size to its reader and to disk, under a bound of its own"
summary: "Reached when Core\\Zip::stream gives one entry as chunks and extract writes each entry a block at a time, both bounded by max_decompression_ratio per entry and by the new [limits] max_decompressed_streamed (1 GiB) per call, extract never leaves a cut-off file under an entry's name, the spreadsheet reader's streamed parts count against the same key, read and Core\\Compress keep max_decompressed, and every new or changed member has its proofs, help and pages."
context: [crates/nvs-stdlib/src/zip.rs, docs/rules/core-classes/decompression-bound.md, crates/nvs-stdlib/src/compress.rs]
stages:
  - id: 1
    title: "the rule and the configuration key: a streamed decode has a ceiling of its own"
    status: done
    context: [docs/agent/doc-style.md, crates/nvs-config/src/defaults.rs, crates/nvs-config/src/value.rs, crates/nvs-config/src/tree.rs, crates/nvs-config/src/default.toml, docs/rules/core-classes/spreadsheet-reads-as-a-stream.md]
  - id: 2
    title: "extract writes each entry a block at a time, into a part file it renames only when the entry is whole"
    status: done
    context: [crates/nvs-runtime/src/beneath.rs, crates/nvs-runtime/src/capability.rs, docs/agent/coding.md]
  - id: 3
    title: "Core\\Zip::stream gives one entry as chunks"
    status: done
    context: [crates/nvs-stdlib/src/byte_source.rs, crates/nvs-stdlib/src/http.rs, docs/rules/core-api/a-member-takes-the-source-the-program-holds.md]
  - id: 4
    title: "the spreadsheet reader's streamed parts count against the same key"
    status: done
    context: [crates/nvs-ext/src/builtin.rs, extensions/spreadsheet/src/read/zip.rs, docs/rules/core-classes/spreadsheet-reads-as-a-stream.md]
  - id: 5
    title: the feature proofs of every new or changed member
    status: open
    context: [docs/agent/testing.md, docs/agent/prose.md]
  - id: 6
    title: "the help, the configuration reference and the website say what streams and what bounds it"
    status: done
    context: [docs/agent/prose.md, website/src/data/changes.json]
  - id: 7
    title: "the goal is verified once, and every failure is fixed"
    status: open
    gate: true
checks:
  - id: extract-past-held-ceiling
    stage: 2
    name: "extract writes an entry larger than max_decompressed and larger than the request's memory limit, and stops at max_decompressed_streamed"
    run: [bun, nv, suite, tests/conformance/, --case, tests/conformance/core/zip-extract-writes-an-entry-larger-than-the-held-ceiling.nvst]
    timeout: 1800
  - id: extract-no-cut-off-file
    stage: 2
    name: "an entry extract stops part way leaves no file under its name and no part file"
    run: [bun, nv, suite, tests/conformance/, --case, tests/conformance/core/zip-extract-leaves-no-cut-off-file.nvst]
    timeout: 1800
  - id: stream-chunks
    stage: 3
    name: "Core\\Zip::stream gives an entry larger than max_decompressed as chunks, and a wrong CRC-32 throws from the last read"
    run: [bun, nv, suite, tests/conformance/, --case, tests/conformance/core/zip-stream-gives-one-entry-as-chunks.nvst]
    timeout: 1800
  - id: proofs
    stage: 5
    name: "every feature the goal's work reaches has its feature proofs"
    run: [bun, nv, proofs, --gate, --goal, zip-streams-large-entries]
    timeout: 600
  - id: close
    stage: 7
    name: "the goal-end check is green: ci --check's checks of the tree's files, the owners and the goal's proofs"
    run: [bun, nv, close, --goal, zip-streams-large-entries]
    timeout: 900
---

# Core\Zip streams an entry of any size to its reader and to disk, under a bound of its own

## Why

A user reported that `Core\Zip` cannot unzip a file larger than 64 MB, and cannot unzip as a stream.
The archive itself may be any size: it is read by ranges from every `Core\Bytes::Source`, and zip64 is
read (`crates/nvs-stdlib/src/zip.rs:80`, `:99`). The output is the limit, in two ways:

- **Every entry is held whole.** `read` returns the entry as `bytes`, and `extract` decompresses each
  entry into a `Vec` and then writes it with one `write_all` (`zip.rs:1525-1529`).
  `Budget::stream_from` exists and is dead code outside its tests (`zip.rs:1022-1031`).
- **The one ceiling is a memory ceiling.** `[limits] max_decompressed` defaults to 64 MiB
  (`crates/nvs-config/src/defaults.rs:76`), chosen to sit below `[limits] memory` so a breach is an error
  the request survives (`rule:core-classes/decompression-bound`). `extract` charges it across the whole
  archive (`zip.rs:327`). An archive holding a 100 MB video throws `ParseError` until the operator
  raises a key whose job is to protect memory.

The side goal `zip-writer` planned `Core\Zip::stream` and a streaming `extract` in its stage 6 with
`maxBytes = <ceiling>` and `stream_from`'s ratio-only bound. That leaves the size question open and
opens a disk-fill hole. This goal takes that stage over and answers both.

## Standing decisions

**A streamed decode has a ceiling of its own: `[limits] max_decompressed_streamed`, default 1 GiB (the
user's call, 2026-12-17).** A streamed decode is one whose output is handed on a block at a time and
never held: `Core\Zip::stream`, `Core\Zip::extract`, and the spreadsheet reader's streamed parts.

- **What bounds it.** Each entry or part keeps `[limits] max_decompression_ratio`, as a running ratio
  while it decodes and in full at its end. The call's total output keeps `max_decompressed_streamed`.
  For `extract` the total is the whole archive, as today. For `stream` it is the one entry.
- **Why a ceiling and not the ratio alone.** Output that is not held still lands somewhere, usually the
  disk. A ratio alone lets a 100 MB upload write 100 GB. The ceiling makes what one call writes a fixed
  number the operator chose. Concurrent requests multiply it, as they multiply `[limits] upload_total`
  for `saveTo` today.
- **Why not `max_decompressed`.** That key protects memory, and its default is set against `[limits]
  memory`. Raising it for a large extraction also raises what `read` and `Core\Compress::decompress`
  may hold, and a breach then ends on the memory limit and not on a catchable `ParseError`. Two keys
  keep one job each. This adds a limit key, which the user accepted over the reuse.
- **The streamed ceiling is never below the held one.** The value used is
  `max(max_decompressed_streamed, max_decompressed)`. An operator who raised the held ceiling to 2 GiB
  has already accepted 2 GiB of output from one call, and a streamed call that throws where a held one
  would not is a surprise with no safety in it.
- **It is the operator's, like its sibling.** `System`-class, not on `SETTABLE`, not under
  `[limits.hard]`, applied at `Reload`. `false` and a malformed value read as the shipped default, so
  no configuration spells an unbounded decode (`decompression-bound.md:15`). A call's `$maxBytes`
  lowers it and never raises it.
- **What it spends.** Nothing resident: a streamed call holds one input window (`READ_CHUNK`, 64 KiB)
  and one output block (`BLOCK`, 64 KiB, `zip.rs:1171`) and the inflater's state, whatever the entry's
  size. Stage 3 measures `stream`'s live object and writes the figure into its doc comment.

**`read` and `Core\Compress` do not change.** They hold their output, so they keep
`max_decompressed`. `read` stays for the small entry, such as a `config.json`. Two calls for two sizes
are simpler than one call every small read has to join (`zip-writer`'s decision, kept).

**`extract` never leaves a cut-off file under an entry's name (my call: security first).** Held
extraction wrote nothing for an entry that failed. A streamed one would leave a truncated file that
looks complete, which is the failure `decompression-bound.md:22` exists to prevent. So each entry is
written to `<name>.<16 hex>.part` beside its target, created exclusively beneath the folder's handle.
Once its CRC-32 matches, it is renamed to the entry's name **without replacing** anything there: an
existing name throws `IOError`, as the exclusive create does today. On any failure the call removes
its own part file. That is not the unwind the module doc declines (`zip.rs:65`): the name is one this
call made exclusively a moment ago, never the archive's. Files of entries already finished stay, as
today. The rename without replacement is one rule on every platform, in `crates/nvs-runtime/src/beneath.rs`:

| Platform | Call |
|---|---|
| Linux | `renameat2` with `RENAME_NOREPLACE`. Where the filesystem returns `EINVAL`, `linkat` and then `unlinkat`, which also fails on an existing name |
| macOS | `renameatx_np` with `RENAME_EXCL` |
| Windows | `NtSetInformationFile` with `FileRenameInformationEx` and no `FILE_RENAME_REPLACE_IF_EXISTS` (`beneath.rs:864` already uses the class) |

**`Core\Zip::stream` is `zip-writer`'s design, with this goal's bound.**
`Core\Zip::stream(Core\Bytes::Source $archive, string $name, uint $maxBytes = <streamed ceiling>, uint $maxRatio = <ratio>): Core\Zip\Chunks`
gives the entry as chunks of at most 64 KiB. The whole
archive is judged by `directory` before the call returns, as for every member. The CRC-32 is checked
when the decoder reaches the entry's end, before the last chunk is given, and a mismatch throws
`ParseError` from that read. A consumer has seen every earlier chunk by then. Its `about.md` says so
and points to `extract` for a file that must be whole.

**`stream` returns a named walk, `Core\Zip\Chunks`, not the `Core\Bytes::Chunks` alias (my call:
simplicity).** An `Iterable<T>` return is a named class (`CoreTy::Iterated` is parameter-only), as
`Core\Csv\Rows` and `Core\Http\Chunks` are. `Core\Zip\Chunks` is an `Iterable<tainted bytes>`, so
every member that takes `Core\Bytes::Chunks` takes it. It is its own iterator, modelled on
`Core\Csv\Rows` and `Core\FileTransfer\Chunks`: its state (`Streaming` in `zip.rs`) is filed on the
request, freed at the end, by the class's `free` hook when dropped early, or with the request.

**One decoder for every member (my call: one route).** The decode is `Inflater` in `zip.rs`, over
`flate2::Decompress`, one block per call. `extract` and `read` run it in a loop through
`Budget::stream_from`, and the walk keeps it between steps. A file's compressed octets are read
through the archive's one window (`Archive::piece`), so each byte is read once. The deadline is
polled once per input piece and once per block, which replaces the old count of output. Reading stays random access through the central directory: forward-only reading stays declined
for `zip-writer`'s reason (a local header can disagree with the directory).

**The spreadsheet reader follows the same rule (my call: one rule for every streamed decode).** Its
streamed sheets are bounded today by the ratio alone (`spreadsheet-reads-as-a-stream`). They gain the
streamed ceiling through `nvs-ext`'s `Decompression` (`crates/nvs-ext/src/builtin.rs:181`), clamped
by the host as `max_decompressed` is. A sheet whose XML passes 1 GiB is far past any workbook a
spreadsheet program writes, so no real file changes behaviour.

**Lanes.** The stages run in order. Stages 2 and 3 share `zip.rs`. Stage 4 touches `nvs-ext` and the
spreadsheet component only, and could run beside stage 3 as a side goal. It is small, so one session
runs it in turn.

**`zip-writer` no longer owns streaming reads.** Its stage 6 and its `Core\Zip::stream` and `extract`
proof and website items moved here. If `zip-writer` runs first, its writer and its stage 7 benches
use `read` and `extract` as they are. If this goal runs first, `zip-writer` changes nothing here.

## Stages

### 1. the rule and the configuration key: a streamed decode has a ceiling of its own

**Does:** the rule says what bounds a streamed decode, and the key exists in every place a `[limits]`
key lives. Nothing reads it yet.

- [x] `docs/rules/core-classes/decompression-bound.md:45`: the paragraph *The ceiling bounds what is
  held, and the ratio bounds what is spent* is rewritten as a whole from the standing decisions: held
  output, streamed output, the two keys, `max(streamed, held)`, and what a streamed call spends. Its
  line 51 (*Every `Core\Compress` and `Core\Zip` member holds its output*) and line 62 (the 200 MB
  member) say what is true once `stream` and `extract` stream. Declined gains: the ratio alone for
  streamed output (disk fill), and `max_decompressed` for both (one key, two jobs).
- [x] `docs/rules/core-classes/zip-reads-an-entry-as-a-stream.md:1`: the rule, added the way
  `docs/agent/doc-style.md` says: `stream`'s shape and its CRC at the last chunk, `extract`'s part file
  and rename without replacement, and random-access reading. Declined: forward-only reading, removing
  finished entries on a failure, and a streaming `read`.
- [x] `docs/rules/core-classes/spreadsheet-reads-as-a-stream.md`: its bound sentence names the
  streamed ceiling beside the ratio.
- [x] `crates/nvs-config/src/defaults.rs:76`: `LIMITS_MAX_DECOMPRESSED_STREAMED: u64 = 1024 * MIB`
  with its doc line, and its row beside `defaults.rs:534`. `value.rs:133`: a `limit!` row in
  `Unit::Bytes`. `tree.rs:258`: the field, with the `System` doc of its sibling. `app.rs:506`: the
  resolved row. `directive.rs:77`: `Apply::Reload`. `default.toml:123` and `:1484`: the commented
  default, in the voice of § *Text an end user reads*.
- [x] `crates/nvs-stdlib/src/compress.rs:649` `Bound`: `Bound::streamed_ceiling(ctx)` reads the key
  and its sibling and returns the larger, with `false` and a malformed value read as the default, as
  `Bound::ceiling` does (`compress.rs:668`). `crates/nvs-config/tests/directives.rs:3021` and
  `crates/nvs-cli/tests/live_config.rs:1678` gain the key's rows.
- [x] `bun nv rules --render`, then `bun nv rules --check` is green. `cargo build` and
  `cargo clippy --all-targets -- -D warnings` are green.

### 2. extract writes each entry a block at a time, into a part file it renames only when the entry is whole

**Split:** none, one session. The rename runs its tests in WSL too (`bun nv linux-test`), since it
touches paths.

- [x] `crates/nvs-runtime/src/beneath.rs:226`: `rename_new(from, to)` beside `rename`, the three
  platform calls of the standing decisions, and a test per platform: an existing target throws and is
  unchanged, a missing one is renamed.
- [x] `crates/nvs-runtime/src/capability.rs:1082`: the door `rename_new`, with `rename`'s two
  `resolve_name` checks.
- [x] `crates/nvs-stdlib/src/zip.rs:1505`: `extract` builds its budget from `Bound::streamed_ceiling`,
  and its `$maxBytes` default and card (`zip.rs:327`) name the streamed ceiling. Each entry goes
  through `Budget::stream_from` into the part file, then `rename_new`. `stream_from` charges `left`
  across the archive, and the `read_from` call and the `expect(dead_code)` at `zip.rs:1022` are gone.
  The module doc's *An extraction that refuses part way* and *What this spends* paragraphs are
  rewritten as a whole.
- [x] Rust tests: a bomb entry stops at the ratio with no file and no part file left, an archive whose
  total passes the ceiling stops at the entry that passes it, and a wrong CRC-32 leaves no file.
- [x] `tests/conformance/core/zip-extract-writes-an-entry-larger-than-the-held-ceiling.nvst:1`: under
  `[limits] max_decompressed = "1M"` and `memory = "16M"`, an entry of 32 MiB is written and its
  hash matches, and with `max_decompressed_streamed` lowered below it the call throws `ParseError`
  naming the key. The check `extract-past-held-ceiling` runs it.
- [x] `tests/conformance/core/zip-extract-leaves-no-cut-off-file.nvst:1`: an archive whose second
  entry has a wrong CRC-32 leaves the first file, nothing under the second name, and no `.part` file.
  The check `extract-no-cut-off-file` runs it.

### 3. Core\Zip::stream gives one entry as chunks

**Split:** none, one session.

- [x] `crates/nvs-stdlib/src/zip.rs:186`: the `stream` row, and its card in the voice of § *Text an end
  user reads*. It returns `Core\Bytes::Chunks`, and the `tainted` text rule holds for its bytes as for
  `read`'s. (It returns `Core\Zip\Chunks`, which is one; see the standing decision.)
- [x] `crates/nvs-stdlib/src/zip.rs`: the live object that keeps the archive source, the inflater and
  the window between chunks, modelled on `Core\Http\Chunks` (`http.rs`). It is built from
  `stream_from`'s pieces, so `stream` and `extract` share one decode loop. Its read of a
  `Core\Request\Part` and a `Core\Request\BodyStream` follows
  `rule:core-api/a-member-takes-the-source-the-program-holds`. The object's size is measured and
  written into its doc comment. (179,351 bytes, in `CHUNKS`' doc comment.)
- [x] `crates/nvs-stdlib/src/registry.rs`: `stream`'s door row, the same as `read`'s.
- [x] Rust tests: a bomb entry stops at the ratio inside `stream`, the streamed ceiling stops a large
  entry, a wrong CRC-32 throws from the last read, and an object dropped before its last chunk frees
  everything (the zero-growth suites must stay flat).
- [x] `tests/conformance/core/zip-stream-gives-one-entry-as-chunks.nvst:1`: under `[limits]
  max_decompressed = "1M"`, an entry of 8 MiB piped into `Core\IO::writeStream` and into
  `Core\Hash::of`, and a wrong CRC-32 throwing `ParseError`. The check `stream-chunks` runs it.
  (It streams the 32 MiB fixture's entries under `memory = "16M"`.)

### 4. the spreadsheet reader's streamed parts count against the same key

**Split:** none, one session.

- [x] `crates/nvs-ext/src/builtin.rs:181`: `Decompression` gains the streamed ceiling, clamped by the
  host the way `bytes` is, and `cap_decompression` passes it.
- [x] `extensions/spreadsheet/src/read/zip.rs`: a streamed sheet stops at the streamed ceiling, and its
  message names the part and `[limits] max_decompressed_streamed`, in the shape its ratio message has.
- [x] `crates/nvs-ext/tests/spreadsheet_hostile.rs:489`: the shipped bound gains the key, and one
  test lowers it below a sheet's size and checks the message names it. The spreadsheet's own tests
  run by name: `cargo test --manifest-path extensions/spreadsheet/Cargo.toml`.

### 5. the feature proofs of every new or changed member

**Split:** one writing subagent for `stream` and one for `extract`, side by side, none of them builds.
Each gets the member's card, § *Text an end user reads* in AGENTS.md, and `bun nv proofs --id
'Core\Zip::read'` as the model. The session builds and runs `bun nv proofs --comments` over every new
or changed `.nvs` once they end.

- [x] `Core\Zip::stream`: `docs/examples/core/Zip/stream/` (about.md, three examples: save one big
  entry to a file, upload it to storage, hash it), `benches/members/core/Zip/stream.nvs` and its
  `.scale.nvs` with growth by entry size, and
  `tests/hostile/core/Zip/stream/01-an-entry-that-grows-past-its-bound.nvs`.
- [x] `Core\Zip::extract`: `docs/examples/core/Zip/extract/about.md` says each entry is written a
  block at a time and what the streamed ceiling is. One new attack,
  `tests/hostile/core/Zip/extract/` with the next free number, `an-archive-that-fills-the-disk.nvs`:
  many entries at a high ratio that together pass the ceiling. The extract bench's figures are
  measured again.
- [x] `[limits] max_decompressed_streamed`: the proofs `bun nv proofs --id` names for a configuration
  key.
- [ ] `bun nv proofs --owed --goal zip-streams-large-entries` names nothing, and the check `proofs` is
  green. Each feature it names is paid here, new or changed, listed above or not.
  - [x] every example, attack and bench is written, runs green under `bun nv proofs --run`, and passes
    `--comments`
  - [x] `stream`'s and `extract`'s benches are measured (`data/perf/members.ndjson`)
  - [ ] the `reviewed` column: the four texts `bun nv site --review` lists are reviewed and stamped.
    Stage 6 rewrites the cards, so this runs once, in stage 7's newcomer review

### 6. the help, the configuration reference and the website say what streams and what bounds it

- [x] `crates/nvs-stdlib/src/zip.rs:170`: the class card names `stream` beside `read` and says which to
  use for a large entry. `read`'s card (`zip.rs:264`) says that an entry larger than its limit is read
  with `stream`, and its limit error names `stream`.
- [x] `docs/examples/core/Zip/read/about.md` and `entries/about.md` are reread, and `read/about.md`
  points to `stream` for a large entry.
- [x] `website/src/data/changes.json`: `new` `Core\Zip::stream`, `changed` `Core\Zip::extract` (one
  block in memory, the streamed ceiling, no cut-off file), and the new configuration key in the kind
  the file uses for one.
- [x] Every handwritten website page that mentions `Core\Zip`, `max_decompressed` or the spreadsheet
  reader's limits is reread and stamped (`bun nv site --stamp`). An `Explore` subagent lists them first.
  It found none: only generated data files (`core.json`, `reference.json`, `questions.json`) name them.
- [x] `bun nv site --check stale` and `changes` are green.

### 7. the goal is verified once, and every failure is fixed

- [ ] The newcomer review, [prose.md](../agent/prose.md) § *A newcomer reads it*, over every page,
  `about.md` and card this goal wrote, and `bun nv site --check review` is green.
- [ ] Run the check the pack names for this stage. At a full gate it is `looper verify`, and at a close a build and this goal's tests, by name.
- [ ] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test. Then run it once more, and it is green.

## Handoff

### State

Stages 1 to 4 and 6 are done. Stage 5 waits only on its `reviewed` column, which stage 7's review
pays. `34a79dae09` closes stage 6. The `Core\Zip` card says `read` is for a small file and `stream`
for a large one. `read`'s card and about.md point to `stream`. A `read` stopped by the held ceiling
names `Core\Zip::stream` in its `ParseError`. A read stopped by the ratio does not
(`over_bound`, unit test `a_streamed_entry_stays_under_both_bounds_and_names_its_key`, conformance
case `zip-reads-an-entry-under-a-bound-it-cannot-raise.nvst`). `changes.json` has the three entries.
No handwritten website page names `Core\Zip` or the limits. Only generated data does.
`site --check stale` and `changes` are green.

Stage 7's review ran over all 19 texts `bun nv site --review` listed, in two reader batches.
`eef14187e5` fixes every finding of the `Core\Zip::stream` batch (8 texts) and stamps them.
The other 11 texts are reviewed but not fixed or stamped. Their findings are below.

`Core\Zip\Chunks` gets no page under `docs/reference/core/`: that page is optional
(`rule:core-api/reference-card`), and `Core\Zip` itself has none. Its card is in the registry.

The nightly reds of run `50262283050` are answered. The run tested `b0e86ef59c`. That commit is
older than `4e44743ab8`, which bounds the Windows `start_cost` cold code call and is in HEAD. The
macOS step is the backlog's `zero_growth` line.

### Next

Stage 7, item 1: fix these findings, then `bun nv site --review --stamp` each key. Stamp the stale
keys of any `about.md` or `help:` key that you edit again (`bun nv site --stamp`). Do not run the
review again. A finding is a pointer to check:

- `docs/examples/core/Zip/extract/about.md`: name `$maxBytes` and `$maxRatio`, not "the third and
  fourth arguments". Explain the ratio where it first appears. "the files before it stay" should say
  that files already written stay on disk. "It gets its name only when…" has no clear subject.
- `help:Core\Zip::extract` (`EXTRACT_DOC` in `zip.rs`): "The whole archive is checked before any
  byte is written" should say *names* are checked, because limits throw later. Rewrite "because Novis
  reads the directories above a name…", the "safety checks of this class throw…" sentence and "It can
  be lower than" (the subject is unclear). Use `Core\Zip::entries` in place of a bare `entries`.
- `tests/hostile/core/Zip/extract/02-…`: say where the 4 MiB limit comes from. Step 2 should say
  that the call passes a larger value and the server limit applies. Make the "five more times" line
  a full sentence. Replace "low byte first", as the stream attack now does.
- `docs/examples/core/Zip/read/about.md`: rewrite the ratio sentence ("the most bytes for each
  byte…") in the same way as `stream/about.md`. Make clear that the upload is the archive. Explain
  "tainted bytes" with a reason.
- `help:Core\Zip::read`: "like the names" refers to text the reader cannot see.
- `docs/examples/config/limits-max_decompressed_streamed/01-…nvs`: say "the `foreach` loop". Replace
  "low byte first".
- `…/limits-max_decompressed_streamed/about.md`: say what `limits.max_decompressed` and
  `limits.max_decompression_ratio` are. Say how the spreadsheet reader streams a large sheet. Drop
  "**Good to know:**".
- `help:directive:limits.max_decompressed_streamed`: name `nvs.toml` as the server's configuration
  file. "a spreadsheet that is read as a stream" is unclear.
- `tests/hostile/config/limits-max_decompressed_streamed/01-…`: "keys that are almost the same" is
  odd. Say what "every write" is. The file name's "by another name" is an idiom. Leave it, because
  renaming the file moves its proofs.
- `help:tools:config/limits-and-limits-hard`: this is the largest text. Its sentences pass 25 words
  (the `cpu_time` row and the "A request that needs more — a large report —…" sentence). Dashes join
  sentences. It also uses "rather than", "asks", "answer different questions", "fires", "parked",
  "burns", "tier", "isolate", "octet", "the other half of the same bound" and "In this build". Find
  its source with `bun nv brief --where limits-and-limits-hard`.
- `changes.json`'s `extract` entry: "A file that stops part way" should name the cause, such as a
  limit or a wrong checksum.

Then `bun nv site --check review` is green. Tick stage 5's last item and stage 7's first, and set
stage 5 `done`. Then stage 7's close: a build, clippy, this goal's tests by name, and
`bun nv close --goal zip-streams-large-entries`. Red until then: `proofs` (the `reviewed` column)
and `site --check review`. The zero-growth suites were not run.

### Backlog

- `benches/members/core/Zip/stream.scale.nvs` ramps from 64 KiB to 1 MiB (one chunk to sixteen),
  and `--record-perf` still reports `growth: flat`, as it did at 1 to 16 KiB. Linear in chunks is
  what `stream` should show. Check whether the ramp's counts see the `foreach` steps inside
  `Bench::run`, or only the call (`tools/nv/` `--record-perf`'s growth reading).

- macOS nightly: `zero_growth`'s `every_request_kind_grows_nothing` stepped 3,283 bytes once on the
  HTTP client kind, readings `[2024326, 2024326, 2024326, 2024326, 2027609]`
  (`crates/nvs-cli/tests/zero_growth.rs:522`, run `50262283050`). Four equal readings and then one
  step is a single event, not a trend. The peer answers `Connection: close`, so the pool keeps
  nothing, and `crates/nvs-stdlib/src/http/` makes nothing on first use. If it recurs, take a
  `blocks` build's report on macOS (`Served::report`), which names the thread and site that grew.
  This line moved here from `left-out-routes`, whose file is deleted.
