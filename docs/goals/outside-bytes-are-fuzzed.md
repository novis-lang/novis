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
    status: done
    context: [crates/nvs-ldap/src/proto.rs, crates/nvs-db/src/tds/framing.rs]
  - id: 6
    title: "packages, the registry's files and stored records take changed bytes without harm"
    status: done
    context: [crates/nvs-cli/src/package/fetch.rs, crates/nvs-cli/src/package/note.rs]
  - id: 7
    title: "the built-in extensions' file readers are fuzzed"
    status: done
    context: [extensions/spreadsheet/src/read/xls.rs]
  - id: 8
    title: "the goal is verified once, and every failure is fixed"
    status: done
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

**A fix that only a damaged file or a broken server shows has no `changes.json` entry.** The PDF, spreadsheet, MySQL
status and certificate name fixes move no `.nvs` test, so `site --check changes` refuses a `fixed` entry for their
features. None of them is a security hole: the PDF and spreadsheet readers run in the sandbox under the request's
limits, and the other two change one connection's or one certificate's own result. Their commits and seeds are the record.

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
- [x] The search of every target of stages 1 to 5 has ended, and each failure is fixed.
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

- [x] `extensions/spreadsheet/src/read/xls.rs:358` and `extensions/spreadsheet/src/read/binary.rs:233`, with the zip,
  XML and CFB readers beside them: the target `spreadsheet`. The fuzz workspace takes the crate by path.
  Where it does not build for the host, a test of changed bytes inside the extension replaces the target.
- [x] `extensions/pdf/src/read.rs:138`: the target `pdf_read`, under the same condition.
- [x] `extensions/spreadsheet/src/eval/parse.rs:182`: the target `formulas`, over the formulas of a workbook.
- [x] The images' decoders are crates that are fuzzed upstream. They run in the sandbox under the request's limits, so
  they get no target, and the rule's table says so.
- [x] `docs/agent/coding.md:1`: a new parser of outside bytes owes a target and a row in the table.
- [x] A fix that changes what a program prints has its `website/src/data/changes.json` entry. The goal moves no other
  feature.

### 8. the goal is verified once, and every failure is fixed

- [x] The newcomer review of every changed text, so `bun nv site --check review` is green.
- [x] Run the check the pack names for this stage. At a full gate it is `looper verify`, and at a close a build and this goal's tests, by name.
- [x] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test. Then run it once more, and it is green.

## Handoff

### State

All eight stages are done, and `bun nv close --goal outside-bytes-are-fuzzed` is green.

- **Every second search has ended.** The last three, `csv`, `html` and `texts`, ran 30 minutes each and saved nothing.
- **The tests of this goal are green:** the seed replay, `fuzz-targets.test.ts`, `changed_bytes`, `incremental_reload.rs`,
  the watcher's, the spreadsheet and PDF readers', and those of each parser that changed.
- **The red jobs of the run 51765271013 are fixed here, and no push has run them:** db6e557a43 gives Miri 24 shards, and
  dc97f8bab8 ends the second look of the watched edit. The run's commit has neither.

### Next

Nothing.

### Backlog

Moved to `security-claims-audited`.
