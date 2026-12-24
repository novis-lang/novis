---
looper: 1
title: "every parser of outside bytes has a check that random bytes cannot break"
summary: "Reached when each parser of this repository that reads bytes from a client, an upload, a remote server or another party's file has a check over random input, each check states what an attacker could use, its seeds run in every cargo test, and every failure the searches found is fixed."
context: [docs/rules/testing/a-fuzz-search-gates-nothing.md, crates/nvs-stdlib/src/fuzz.rs, crates/nvs-fuzz-checks/src/tests.rs, docs/rules/security/a-security-fix-carries-a-cvss-4-0-vector.md]
stages:
  - id: 1
    title: "what a client sends with a request is fuzzed"
    status: done
    context: [crates/nvs-runtime/src/conditional.rs, crates/nvs-server/src/forwarded.rs]
  - id: 2
    title: "tokens and keys a client sends are fuzzed"
    status: done
    context: [crates/nvs-stdlib/src/jwt.rs, crates/nvs-stdlib/src/jwe.rs]
  - id: 3
    title: "uploaded files and texts are fuzzed"
    status: done
    context: [crates/nvs-stdlib/src/zip.rs]
  - id: 4
    title: "replies of remote servers are fuzzed"
    status: done
    context: [crates/nvs-stdlib/src/http/stream.rs, crates/nvs-stdlib/src/cache/redis.rs]
  - id: 5
    title: "replies of directory and database servers are fuzzed"
    status: open
    context: [crates/nvs-ldap/src/proto.rs, crates/nvs-db/src/tds/framing.rs]
  - id: 6
    title: "packages, the registry's files and stored records take changed bytes without harm"
    status: done
    context: [crates/nvs-cli/src/package/fetch.rs, crates/nvs-cli/src/package/note.rs]
  - id: 7
    title: "the built-in extensions' file readers are fuzzed"
    status: open
    context: [extensions/spreadsheet/src/read/xls.rs]
  - id: 8
    title: "the goal is verified once, and every failure is fixed"
    status: open
    gate: true
checks:
  - id: replay
    stage: 5
    name: "every target's seeds pass their check"
    run: [cargo, test, --lib, every_saved_fuzz_input_passes_its_targets_check]
    tests: [every_saved_fuzz_input_passes_its_targets_check]
    timeout: 1800
  - id: table
    stage: 5
    name: "each parser in the rule's table names a target that exists"
    run: [bun, test, tools/nv/test/fuzz-targets.test.ts]
    timeout: 600
  - id: changed-bytes
    stage: 6
    name: "changed package, note, index, lock and record bytes never panic, never write outside the folder and never verify"
    run: [cargo, test, --bin, nvs, changed_bytes]
    tests: [changed_bytes_of_an_archive_stay_inside_the_folder, changed_bytes_of_a_signed_note_never_verify, changed_bytes_of_an_index_or_lock_never_panic, changed_bytes_of_a_stored_record_are_never_loaded]
    timeout: 1800
  - id: close
    stage: 8
    name: "the goal-end check is green: ci --check's checks of the tree's files, the owners and the goal's proofs"
    run: [bun, nv, close, --goal, outside-bytes-are-fuzzed]
    timeout: 900
---

# every parser of outside bytes has a check that random bytes cannot break

## Why

The 27 fuzz targets cover the request head, multipart, cookies, JSON, XML, mail, Markdown, compression, FTP,
SFTP and SSH. A survey of the tree on 2026-12-19 found about 35 more parsers that read bytes somebody else
chose, and no target calls them. Many of them are this repository's own code and not a crate's.

The ones a client reaches with no login are the worst gap: the query string and form body, `Range` and
`ETag`, `traceparent`, the forwarded headers, the token of `Core\Jwt`, and the directory of an uploaded
zip.

## Standing decisions

**A security hole is fixed in the open.** [SECURITY.md](../../SECURITY.md) § *What counts as a
vulnerability* says which failures are one. A panic that ends one request is a normal bug. Memory damage, a
bypass, or work with no bound is a hole. Novis is Pre-Alpha, and the user decided that a public fix is no
problem, also where a client can reach the hole. So every hole this goal finds is fixed like a bug, and the
private handling in [user-report.md](../agent/user-report.md) § *A security item* does not apply to it.

- The session that confirms a hole fixes its cause before it takes another item. The fix and its test are
  one commit.
- The fix has a `website/src/data/changes.json` entry with `security: true` and its CVSS 4.0 vector
  (`rule:security/a-security-fix-carries-a-cvss-4-0-vector`). The user publishes the advisory from it.
- A hole whose fix does not fit the session is the first item of `### Next`. The goal is not reached while
  one is open.
- No hole waits for the user, and nobody asks a decision about its disclosure.

**The input is the proof.** A finding is the smallest input that breaks the check, its cause, and the fix.

**A check states what an attacker could use** (`rule:testing/a-fuzz-search-gates-nothing`). Every check has
the first three properties, and each item names the ones it adds:

1. No panic.
2. The output and the work have a bound that follows from the input's length or from a limit.
3. Where bytes arrive in pieces, any cut gives the same result as the whole.

**Private parsers get a door in the fuzz module.** `crates/nvs-stdlib/src/fuzz.rs:1` already is one. `nvs-db`
gets its own, `crates/nvs-db/src/fuzz.rs`, hidden from the documentation. No parser gets wider
visibility.

**The `nvs` binary's parsers take changed bytes in `cargo test`.** `nvs-cli` has no library, so a fuzz target
cannot import it. Moving the package code into a crate would be a large change for the check alone. So a
test changes valid files with a fixed random source, some thousand times per file. It reaches less than a
search led by coverage, and the rule says so.

**A crate's parser is checked through our wrapper.** Where tungstenite, imap-codec, postgres-protocol or
`csv-core` reads the bytes, the check is about our limits and our use of the result.

**The parser table has a row for a parser with no target yet.** Its target is `none`, so the table shows what is
owed, and the test accepts it until stage 5. The stage that writes a target puts its name in the row.

**Two searches per target.** Each new target runs for 30 minutes once its seeds exist. Every failure is
fixed. It runs for 30 minutes once more, every failure of that run is fixed too, and the work on it ends.

**Seeds are real.** A target starts from valid inputs of each shape its parser knows. A target that only
meets refused input checks nothing.

**It needs the sanitizer build** that `generated-programs-agree` adds, and
`bun test tools/nv/test/fuzz-targets.test.ts` proves it.

**Lanes.** Stages 1 to 5 share `fuzz/Cargo.toml`, `crates/nvs-fuzz-checks/src/lib.rs`, `tests.rs` and
`fuzz.rs`, and run in order. Stages 6 and 7 share no file with them.

**The split in every stage.** The session writes the doors and the shared lists first. Writing subagents then
take one parser each: its check, its wrapper under `fuzz/fuzz_targets/` and its seeds. The session builds
once they all end.

## Stages

### 1. what a client sends with a request is fuzzed

- [x] `crates/nvs-stdlib/src/request.rs:2073` and `:2207`, and `crates/nvs-server/src/route.rs:473`: the target
  `form_fields`. The two query readers agree on every field both read.
- [x] `crates/nvs-runtime/src/conditional.rs:136` and `:174`: the target `conditional`. A range is never outside the
  body, and the ranges together never send more than the rule allows.
- [x] `crates/nvs-runtime/src/trace_context.rs:144` and `crates/nvs-server/src/forwarded.rs:350`: the target
  `proxy_headers`. With no trusted proxy, no header changes the client's address.
- [x] `crates/nvs-server/src/serve.rs:3746`: the target `socket_handshake`, for the upgrade check, the frame limits
  and the size of a message.
- [x] `docs/rules/testing/a-fuzz-search-gates-nothing.md:1`: a table of every parser of outside bytes and its target.
  `tools/nv/test/fuzz-targets.test.ts:1` fails on a row whose target does not exist.

### 2. tokens and keys a client sends are fuzzed

- [x] `crates/nvs-stdlib/src/jwt.rs:1647` and `:1994`: the target `jwt`. A token that differs from the signed one is
  never accepted, and the algorithm is always the key's.
- [x] `crates/nvs-stdlib/src/jwt.rs:2370`: key sets of a remote server, in the same target.
- [x] `crates/nvs-stdlib/src/jwe.rs:620` and `:638`: the target `jwe`. A changed token never decrypts.
- [x] `crates/nvs-stdlib/src/passkey.rs:885`, `:915` and `:988`, and `crates/nvs-stdlib/src/webpush.rs:419`: the target
  `browser_keys`.

### 3. uploaded files and texts are fuzzed

- [x] `crates/nvs-stdlib/src/zip.rs:1031` and `:1477`: the target `zip_read`. No name leaves the folder, two entries
  never overlap, and the output stays inside the ratio and the limit.
- [x] `crates/nvs-stdlib/src/csv.rs:811`: the target `csv`.
- [x] `crates/nvs-stdlib/src/html.rs:1813` and `:2609`: the target `html`. Sanitized HTML has no script, event handler
  or unsafe address, and a second run changes nothing.
- [x] `crates/nvs-stdlib/src/time.rs:6291` and `:6786`, and `crates/nvs-stdlib/src/mime.rs:595`: the target
  `texts`.
- [x] `fuzz/seeds/mail_parse/:1`: seeds with a real body for `winmail.dat`, `.msg`, S/MIME and uuencode. A count of
  the parts read proves that each seed reaches its reader (`crates/nvs-stdlib/src/mail/receive/tnef.rs:88`).

### 4. replies of remote servers are fuzzed

- [x] `crates/nvs-stdlib/src/http/transport.rs:1048`: the target `reply_body`, for chunked bodies. No byte after the
  body counts as a part of it.
- [x] `crates/nvs-stdlib/src/http/stream.rs:1012`: the target `event_stream`.
- [x] `crates/nvs-stdlib/src/http/socket.rs:615`: the client's frames join `socket_handshake`.
- [x] `crates/nvs-stdlib/src/mail/oauth.rs:412` and `:442`, and `crates/nvs-stdlib/src/mail/smtp.rs:391`: the target
  `mail_replies`.
- [x] `crates/nvs-stdlib/src/imap/session.rs:839` and `:1015`: the target `imap`.
- [x] `crates/nvs-stdlib/src/cache/redis.rs:814`: the target `redis`, with nested replies and lengths far above the
  bytes that follow.

### 5. replies of directory and database servers are fuzzed

- [x] `crates/nvs-ldap/src/proto.rs:1356`, `crates/nvs-ldap/src/ber.rs:154` and `crates/nvs-ldap/src/dn.rs:200`: the
  target `ldap`. `nvs-ldap` becomes a dependency of `nvs-fuzz-checks`.
- [x] `crates/nvs-db/src/pg.rs:684`: the target `postgres`.
- [x] `crates/nvs-db/src/mysql.rs:959` and `:3668`: the target `mysql`.
- [x] `crates/nvs-db/src/tds/framing.rs:293` and `crates/nvs-db/src/tds/rows.rs:941`: the target `tds`.
- [ ] The search of every target of stages 1 to 5 has ended, and each failure is fixed.
- [x] `tools/nv/test/fuzz-targets.test.ts:61`: the test takes `none` as a target no longer, and the rule's table has
  no such row.

### 6. packages, the registry's files and stored records take changed bytes without harm

- [x] `crates/nvs-cli/src/package/fetch.rs:507`: a changed archive writes nothing outside its folder, and no link
  leads out of it.
- [x] `crates/nvs-cli/src/package/note.rs:521`: a note with any changed byte of its text or signatures never verifies.
- [x] `crates/nvs-cli/src/package/index.rs:359`, `crates/nvs-cli/src/package/manifest.rs:357` and
  `crates/nvs-cli/src/package/lock.rs:247`.
- [x] `crates/nvs-cli/src/cache.rs:783`: a stored record with a changed byte is never loaded as machine code
  (`rule:packaging/an-artifact-is-verified-whole-before-a-page-is-executable`).
- [x] `crates/nvs-cli/src/debug/ingest.rs:267`, `crates/nvs-cli/src/dap/protocol.rs:136` and
  `crates/nvs-lsp/src/front/wire.rs:40`.

### 7. the built-in extensions' file readers are fuzzed

- [ ] `extensions/spreadsheet/src/read/xls.rs:358` and `extensions/spreadsheet/src/read/binary.rs:233`, with the zip,
  XML and CFB readers beside them: the target `spreadsheet`. The fuzz workspace takes the crate by path.
  Where it does not build for the host, a test of changed bytes inside the extension replaces the target.
- [ ] `extensions/pdf/src/read.rs:138`: the target `pdf_read`, under the same condition.
- [x] The images' decoders are crates that are fuzzed upstream. They run in the sandbox under the request's limits, so
  they get no target, and the rule's table says so.
- [x] `docs/agent/coding.md:1`: a new parser of outside bytes owes a target and a row in the table.
- [ ] A fix that changes what a program prints has its `website/src/data/changes.json` entry. The goal moves no other
  feature.

### 8. the goal is verified once, and every failure is fixed

- [ ] The newcomer review of every changed text, so `bun nv site --check review` is green.
- [ ] Run the check the pack names for this stage. At a full gate it is `looper verify`, and at a close a build and this goal's tests, by name.
- [ ] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test. Then run it once more, and it is green.

## Handoff

### State

Stages 1 to 4 and 6 are done. Stage 5 owes the searches named below. `postgres`, `ldap` and `mysql` have had their first.
The first search of `spreadsheet`, `pdf_read` and `checked_texts` has run. The command was stopped at its two-hour limit, 4
seconds before the end of `checked_texts`, which found nothing. The search of `certificate` was stopped by hand after a few
minutes, with over 1,000 inputs saved. `tds` did not start.

- `spreadsheet` saved 1,198 inputs with three causes, and all are fixed: a column number past the grid, a read after a part
  that is cut short, and a row without a value that an ods file repeats a million times. Four seeds hold them. The replay
  passes. The other saved inputs were not run again on the fixed code.
- `pdf_read` saved 5 inputs with two causes known so far, and neither is fixed.
- `certificate` has one cause in the reader and one in the check, and neither is fixed.
- The saved inputs are in WSL under `/var/tmp/nvs-fuzz-artifacts/<target>/`.

Clippy is clean at the root and in `fuzz/`. Not run since their code changed: the spreadsheet component's own tests
(`extensions/spreadsheet/tests/`) and `crates/nvs-ext/tests/spreadsheet_hostile.rs`, the PDF component's tests besides
`read.rs`, the rest of `nvs-db`, `nvs-ldap`, `transport.rs`, `socket.rs`, `smtp.rs`, `oauth.rs`, `redis.rs`, `zip.rs`,
`outlook.rs`, `csv.rs`, `cldr.rs`, `time.rs` and Markdown. None is expected to be red.

Owed to stage 8: a `changes.json` entry for the PDF fix and one for the MySQL fix, which `site --check changes` refused
because it sees no moved behaviour in `Novis\Pdf\Reader::open` or `Core\Db\Connection::query` and `executeMany`; one for the
spreadsheet fixes, which was not tried; the newcomer review of the other entries and of the `about.md` of
`Core\Jwt::verifyIssued` and `Core\Zip::entries`; the `Core\Db` and `Core\Ldap` pages `site --check stale` names; and the perf
figures `bun nv proofs --owed` names.

The macOS nightly 51558259401 (`a stopped compile: 39844 bytes`) is red until b22e87896e, which fixes it, is pushed.

### Next

- [ ] `vendor/hayro-syntax/src/xref.rs:480`: `repair` replaces the whole table at the first entry that does not read. That is
  the likely reason a page reads differently the second time (`crash-db2f2c72…`, `crash-1aff8475…`), read in the code and not
  proved. Keep the table, build the repaired one once, and use it only for an entry that fails. `objects` then needs the
  objects of both. In `get_with` (`vendor/hayro-syntax/src/xref.rs:592`), two object streams that each say they are inside the
  other seem to recurse with no end, also only read. An object stream inside an object stream should give `None`.
- [ ] `vendor/hayro-syntax/src/object/stream.rs:159` and `extensions/pdf/src/read.rs:315`: forms that draw the next one twice
  double the work at each level. The stack of `timeout-14b5e2e6…` shows it, and the other two timeouts are not explained.
  Every draw decodes its form again, so count the decoded bytes of one page, with a fixed charge for each stream, in
  `vendor/hayro-syntax/src/bound.rs`, and stop past `max_bytes`. The error needs a message of its own, and
  `rule:core-classes/decompression-bound` a sentence. Then run all 5 inputs and make seeds of them.
- [ ] `crates/nvs-host/src/tls.rs:574`: an attribute whose type is an empty object identifier is written as `=#…`, with no
  key. `leaf` should give `None` for such a certificate. `crates/nvs-fuzz-checks/src/certificate.rs:77`: the check is wrong
  about `-`, which short names such as `signing-time` have.
- [ ] `fuzz/Cargo.toml:48`: the first searches of `certificate`, `tds`, `redis`, `reply_body`, `event_stream`, `mail_replies`,
  `imap`, `socket_handshake`, `conditional`, `form_fields`, `hyper_head`, `proxy_headers`, `jwt`, `jwe`, `browser_keys`,
  `zip_read`, `csv`, `html` and `texts`: `bun nv fuzz <a> <b> --seconds 1800` in the background. Give two targets to one
  call, because three do not fit its two hours. Searches never run side by side. The command searches a copy in WSL, so once
  it prints `Compiling`, the tree can be edited.
- [ ] `fuzz/Cargo.toml:34`: each target once more for 30 minutes, `postgres`, `ldap`, `mysql`, `spreadsheet`, `pdf_read` and
  `checked_texts` included. They end stages 5 and 7.

### Backlog

- The image component draws a PDF page through `hayro` 0.9, which is not patched. Its page tree walk follows each reference
  once, so it does not double. Whether its forms double like those of `pdf_read` was not run. The sandbox's limits end it.
- No seed of `spreadsheet` is an xls file with macros. The VBA reader behind it is the one the xlsm seed reaches
  (`extensions/spreadsheet/src/read/mod.rs:860`).
- `attempt_errors` (`crates/nvs-stdlib/src/queue.rs:1352`) reads and writes a job's whole list of errors at each failure, so
  the work grows with the square of the attempts. Reported by a survey, not run.
- An ods cell with a repeat count is copied once per column (`extensions/spreadsheet/src/read/ods.rs:718`), so a small
  file can fill the request's memory limit. Read in the code, not run.
- `drain_result` (`crates/nvs-db/src/mysql.rs`) and `read_message` (`crates/nvs-db/src/tds/wire.rs`) end an endless
  result or endless empty packets only at the statement's deadline. Read in the code, not run.
- `next_message` (`crates/nvs-ldap/src/conn.rs`) keeps the inbox's capacity after a large message, perhaps also while
  the connection is pooled. `Rdn::same` (`crates/nvs-ldap/src/dn.rs`) is quadratic in the pairs of one level. Read in
  the code, not run.
- No test holds the cost of the LDAP schema reader or of the merge of ranged attributes, which both were quadratic.
- A server that ends its connection without a close frame, also inside a frame, gives `null` from `receive()`, like a
  normal end (`heard`, `crates/nvs-stdlib/src/http/socket.rs`). Read in the code, not run.
- A reply with a `Content-Length` whose connection closes early ends as a normal body in `Framed`
  (`crates/nvs-stdlib/src/http/transport.rs`). Whether a caller above it checks the length was not read.
- The event stream does not remove a byte order mark at its front, which the WHATWG format asks for, and
  `BLOCK_CEILING` counts comments from the last read (`EventScan::settle`, `crates/nvs-stdlib/src/http/stream.rs`). Read
  in the code, not run.
- `reply` (`crates/nvs-stdlib/src/mail/smtp.rs`) accepts lines of one reply with different codes, and `250X` as a last
  line. `parse_reply` (`crates/nvs-stdlib/src/mail/oauth.rs`) takes the last of two different `Content-Length` lines.
- `directory` (`crates/nvs-stdlib/src/zip.rs:1031`) accepts `notes/one.txt` beside `notes\one.txt`, which `extract` writes
  to one path. The extraction then throws. A name such as `a.txt:b`, a stream of a file on Windows, is not judged.
- `zip_read` reads only an archive in `bytes`. The windows of a file or an upload are not searched.
- `.5` read with the pattern `SSS` gives 5 ms (`crates/nvs-stdlib/src/cldr.rs:1532`), and `B` writes 23:00 as `at night`
  but reads it as morning (`crates/nvs-stdlib/src/cldr.rs:588`). Read in the code, not run.
- `crates/nvs-stdlib/src/mail/receive/outlook/rtf.rs:1` has no seed in `mail_parse`.
- `{"$serde_json::private::RawValue":"<JSON text>"}` reads as the JSON inside that text, because the workspace turns on
  serde_json's `raw_value`. `header_of` (`crates/nvs-stdlib/src/jwe.rs:642`) therefore takes such a header where the
  inner members are allowed. It still needs a right tag. Every reader that parses to `serde_json::Value` has the same
  behaviour. Read in the code, not run.
- `read_subscription` (`crates/nvs-stdlib/src/webpush.rs:437`) seems to accept an endpoint with no host, such as
  `https:///x`. `send` then throws, because the HTTP client needs a host. Read in the code, not run.
- `jwe_password_opens` (`crates/nvs-stdlib/src/fuzz/jwe.rs:121`) skips a token with an iteration count in the accepted
  range, also where a short `p2s` is refused first. No door seals a token for an `epk` the input chose.
- `websocket_opening` (`crates/nvs-server/src/serve.rs:3756`) accepts any `Sec-WebSocket-Key`, also an empty one.
  RFC 6455 § 4.2.1 wants base64 of 16 bytes. No security effect is known. A stricter reader changes `opening` in
  `crates/nvs-fuzz-checks/src/socket_handshake.rs` too.
- `socket_handshake` runs `Framed` outside a scheduler, so its parked wait on a core is not searched.
- No safe method makes an object, takes a second reference to one or clones one. `NvsObj::new`
  (`crates/nvs-runtime/src/object.rs:5133`), `OwnedValue::retained`, `OwnedValue::from_raw` and `nvs_object_clone`
  are unsafe or raw. The fuzz target `runtime_objects` makes objects with `InputValues::object`, keeps each in a
  one-entry array, and copies with `copy_graph_to`. It never calls `NvsObj`'s own methods.
- The memberships of a revocable object in a collection (`crates/nvs-runtime/src/revoke.rs:200`) are not in
  `runtime_objects`. They need a class with collection hooks.
- The joins that read a `StrPart` have no safe method. `nvs_str_concat_parts` and `nvs_str_append_parts`
  (`crates/nvs-runtime/src/string.rs:2674`) are raw entries, and so are `nvs_str_concat` and `nvs_str_concat_n`.
  The fuzz target `runtime_strings` checks only the packing of a part and `IntPlaceholder::write`.
- `StrWriter::push` (`crates/nvs-runtime/src/string.rs:1923`) says a refused writer writes no more. A later piece that
  fits is still written, so the string is no prefix. The request is already over then. Read in the code, not run.
- A spread has no safe method. `nvs_array_spread` and `nvs_array_spread_owned`
  (`crates/nvs-runtime/src/array.rs:4220`) are raw entries, so the fuzz target `runtime_arrays` makes the writes a
  spread is defined as and never calls them.
- `in_place` never passed 3 bytes in its old searches. It has the same fix as `programs`, and no search has run
  since. `bun nv fuzz in_place` runs one.
