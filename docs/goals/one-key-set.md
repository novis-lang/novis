---
looper: 1
title: Every command shares the check results it can share
summary: "Reached when a check record's key holds only what changes the check's result, nvs check, nvs run, nvs serve, nvs test and the editor reuse each other's records, grants are a pass of their own, and no two commands replace each other's stored files under one key."
context: [crates/nvs-lsp/src/records.rs, crates/nvs-cli/src/cache/per_file/record.rs, docs/rules/packaging/a-warm-hit-skips-codegen-not-the-front-end.md]
stages:
  - id: 1
    title: "a file's anonymous functions are numbered within the file, so its record does not depend on load order"
    status: done
    context: [crates/nvs-types/src/check.rs, crates/nvs-types/src/partial.rs, crates/nvs-types/src/expr/calls.rs, crates/nvs-types/src/record.rs, crates/nvs-cli/tests/warm_start.rs]
  - id: 2
    title: "the namespace grants are a pass over the checked result, and the per-file record is grant-free"
    status: done
    context: [crates/nvs-types/src/capability.rs, crates/nvs-types/src/check.rs, crates/nvs-config/src/grants.rs, docs/rules/security/grants-are-keyed-on-a-namespace.md, docs/rules/packaging/package-toml-is-a-tool-input.md, crates/nvs-cli/tests/warm_start.rs]
  - id: 3
    title: "the operator's capabilities and the backtracking policy are passes too, and nvs run's deferral to the door is pinned"
    status: done
    context: [crates/nvs-types/src/intrinsics.rs, crates/nvs-types/src/check.rs, crates/nvs-cli/src/main.rs, crates/nvs-cli/tests/warm_start.rs]
  - id: 4
    title: "one key function serves the CLI and the editor"
    status: done
    context: [crates/nvs-cli/src/main.rs, crates/nvs-lsp/src/document.rs, crates/nvs-lsp/src/file_key.rs, docs/rules/ide/one-change-graph-answers-every-caller.md, docs/rules/packaging/an-artifact-is-one-immutable-content-addressed-file.md, docs/rules/packaging/a-restriction-limits-where-a-declaration-is-used.md, crates/nvs-cli/tests/warm_start.rs]
  - id: 5
    title: "the editor writes a saved file's record as its analysis settles"
    status: done
    context: [crates/nvs-lsp/src/document.rs, crates/nvs-lsp/src/server.rs, docs/rules/programs/memory-comes-back-to-its-baseline.md, docs/rules/ide/one-change-graph-answers-every-caller.md]
  - id: 6
    title: "no two commands or programs replace each other's stored files"
    status: done
    context: [crates/nvs-cli/src/cache/per_file.rs, crates/nvs-cli/src/cache.rs, docs/rules/packaging/an-artifact-is-one-immutable-content-addressed-file.md, crates/nvs-cli/tests/warm_start.rs]
  - id: 7
    title: "a command after any other does the work it does after itself, and the floor holds it"
    status: done
    context: [crates/nvs-cli/tests/warm_start.rs, docs/rules/packaging.md, docs/rules/ide.md]
  - id: 8
    title: "the website says what moved, and the proofs are paid"
    status: done
    context: [docs/examples/tools/cli/the-compile-cache/about.md, website/src/data/changes.json, docs/agent/prose.md]
  - id: 9
    title: "the goal is verified once, and every failure is fixed"
    status: done
    gate: true
checks:
  - id: closures
    stage: 1
    name: "a file's anonymous functions are numbered from zero whatever loads before it, and two files' anonymous functions outside a class are two classes"
    run: [cargo, test, --lib]
    tests: [a_files_anonymous_functions_are_numbered_from_zero_whatever_loads_before_it, anonymous_functions_outside_a_class_in_two_files_are_two_classes]
    timeout: 1800
  - id: any-order
    stage: 1
    name: "a test after a run and a folder check after a program check check no unchanged file"
    run: [cargo, test, --test, warm_start]
    tests: [a_test_after_a_run_checks_no_unchanged_file, a_folder_check_after_a_program_check_checks_no_unchanged_file]
    timeout: 1800
  - id: grant-pass
    stage: 2
    name: "the grant pass reports every capability site the check recorded, and after a grant edit a warm start gives what a cold one gives"
    run: [cargo, test, --test, warm_start]
    tests: [after_a_grant_edit_a_warm_start_reports_what_a_cold_one_does, after_a_grant_edit_a_warm_run_answers_cap_has_as_a_cold_one_does, after_a_grant_edit_an_optional_capability_throws_as_after_a_cold_start, a_grant_edit_checks_no_file_again]
    timeout: 1800
  - id: grant-sites
    stage: 2
    name: "every call the namespace check reads is a site the record keeps, and the pass gives the check's verdict on each"
    run: [cargo, test, --lib]
    tests: [the_grant_pass_gives_the_verdict_the_body_check_gave_on_every_site, a_checked_files_record_names_no_grant]
    timeout: 1800
  - id: operator
    stage: 3
    name: "nvs run leaves the operator's capabilities to the door and nvs check reports them, both from the same records, and a backtracking edit gives a warm check the cold result"
    run: [cargo, test, --test, warm_start]
    tests: [nvs_run_leaves_the_operators_capabilities_to_the_door_and_nvs_check_reports_them, a_check_and_a_run_share_records_under_any_capabilities_block, after_a_backtracking_edit_a_warm_check_reports_what_a_cold_one_does]
    timeout: 1800
  - id: one-key
    stage: 4
    name: "check, run, test, serve and a folder check read each other's records, and every input of the inventory moves a warm start to the cold result"
    run: [cargo, test, --test, warm_start]
    tests: [a_run_after_a_check_checks_no_file, a_test_after_a_check_checks_no_unchanged_file, a_server_start_after_a_run_checks_no_file, a_warm_start_reports_what_a_cold_one_does_after_every_input_moves]
    timeout: 1800
  - id: one-key-fn
    stage: 4
    name: "the CLI and the editor key a file's record with one function"
    run: [cargo, test, --lib]
    tests: [the_cli_and_the_editor_key_a_record_alike]
    timeout: 1800
  - id: editor-writes
    stage: 5
    name: "a check after the editor saved a file checks no file, and an unsaved buffer writes no record"
    run: [cargo, test, --test, shared_records]
    tests: [a_check_after_the_editor_settled_a_saved_file_checks_no_file, the_editor_writes_no_record_of_an_unsaved_buffer, the_editor_reads_a_record_nvs_check_wrote]
    timeout: 1800
  - id: no-replace
    stage: 6
    name: "two programs that share a library each keep its record, and run, test and serve in turn write each stored file once"
    run: [cargo, test, --test, warm_start]
    tests: [two_programs_that_share_a_library_each_keep_its_record, run_test_and_serve_in_turn_write_each_part_once, no_command_replaces_another_commands_program_part_or_hint]
    timeout: 1800
  - id: after-another
    stage: 7
    name: "every command after any other reads and checks what it does after itself, and another command between two runs of it changes nothing it lowers"
    run: [cargo, test, --test, warm_start]
    tests: [every_command_after_any_other_does_the_work_it_does_after_itself]
    timeout: 1800
    floor: true
  - id: order
    stage: 7
    name: "for every ordered pair of check, run, test, serve and the editor, B run after B and then A checks, lowers, emits and writes what B run after B alone does"
    run: [bun, nv, work-matrix, --copies, "1", --order]
    timeout: 3600
    floor: true
    from: work-matrix
  - id: rules
    stage: 7
    name: "every rule citation resolves, and every rewritten fragment is mirrored in its chapter"
    run: [bun, nv, rules, --check]
    timeout: 600
  - id: proofs
    stage: 8
    name: "every feature the goal's work reached has its feature proofs"
    run: [bun, nv, proofs, --gate, --goal, one-key-set]
    timeout: 1800
  - id: close
    stage: 9
    name: "the goal-end check is green: ci --check's checks of the tree's files, the owners and the goal's proofs"
    run: [bun, nv, close, --goal, one-key-set]
    timeout: 900
---

# Every command shares the check results it can share

## Why

`nvs check`, `nvs run`, `nvs serve`, `nvs test` and `nvs lsp` share the type check: each file's
check output is a record in the store, found by a key. But each command builds that key its own way.
The CLI's `front_key` (`crates/nvs-cli/src/main.rs:1999`, called at `:1601`) folds the extension
set, the namespace grants, the operator's `[capabilities]`, the backtracking policy, the test scan
and a folder's generated entry. The editor's `shared_key` (`crates/nvs-lsp/src/document.rs:2367`)
folds the extension set and the restrictions alone. So a check, a run, a test and the editor never
reuse each other's records, and a command run after another checks every file again.

Two of those inputs are there only because a file's anonymous functions are numbered across the
whole program (`crates/nvs-types/src/check.rs:340`, `crates/nvs-types/src/expr/calls.rs:3418`). A
record is reused only where its file starts at the same count, so a program that loads files in
another order keeps records of its own
(`rule:packaging/a-warm-hit-skips-codegen-not-the-front-end`, its Declined "A reuse that ignores
the anonymous-function count, for now").

Stored files whose key is not their content are replaced by whichever command or program wrote
last: a library file's record when two programs read it differently
(`crates/nvs-cli/src/cache/per_file/record.rs:66`), the program's lowered part
(`program_key`, `record.rs:166`) and the hint (`hint_key`, `crates/nvs-cli/src/cache/per_file.rs:340`).
The editor writes its records only at the idle (`save_records`, `document.rs:403`).

The user asked on 2026-12-15 for one pipeline that every command shares, so no command is slow, or
slow after another command. This goal is the key half of it. It comes after `one-back-end`, which
makes one back end, and before `edit-served-in-200ms`. The review that found the above was a code
read; stage 1 counts each finding before any code changes.

## Standing decisions

Every decision below is the user's or the author's under the priority ordering. None is reopened.

**Security first.** A check result computed without a grant, a restriction or a capability is never
used where that input would have changed the result. Every input that changes a verdict is either
in the record's key or decided by a pass that runs on every start over every file. When a stage
cannot prove that for an input, the input stays in the key, and sharing is lost for it. Losing
sharing costs time; a wrong verdict costs the security of a program.

**The inventory: every input that changes a check result.** Each is in the key, a pass over the
checked result, or a read the record already compares. Stage 4 writes this table into
`rule:packaging/a-warm-hit-skips-codegen-not-the-front-end` as its home.

| Input | Where | Why |
|---|---|---|
| The file's canonical path and text | key | The record is the file's. |
| The extension set and each extension's pin | key, as one digest of the loaded manifests in load order | It changes the classes every file is typed against. The CLI's hash of each manifest's debug text (`main.rs:2011`) goes; both callers use one digest. |
| `[[restrict]]` of the application and of each loaded package | key, the digest `Restrictions::digest` gives | The restriction pass runs inside each body's check (`crates/nvs-types/src/restrict.rs`), and an error there is a check result. Restrictions change rarely, so a key part costs little sharing. |
| The package a file belongs to by layout, and its file's autoload features (`Env::packages`, `Env::features`, `crates/nvs-types/src/lib.rs:524`, `:528`) | per-file key part | A restriction's `allow` and a package's own-file reads match by layout, and the features come from the autoload line of another file. Neither is in the file's text. |
| The namespace grants: `[grants]`, the optional split and each package's file list (`Grants::digest`, `crates/nvs-config/src/grants.rs:319`) | a pass over the checked result | § *The grant pass*. |
| The operator's `[capabilities]` (`Env::grants`) | a pass, run by `nvs check` alone | § *The operator's capabilities*. |
| `[regex] backtracking` (`Env::backtracking`) | a pass, run by every caller that reads a configuration | The editor reads no `nvs.toml` (`document.rs:2224`), so a key part would split the editor from every CLI command. |
| `nvs test`'s scan (`asked.scan`) and a folder's generated entry | neither, after stage 1 | They only change the load order. |
| The rows of every other file a check read, and each name it missed | the record's reads, unchanged | `rule:ide/one-change-graph-answers-every-caller`. A read that moved checks the file again. |
| `code-writes-fast`'s test-folder gather (`crates/nvs-hir/src/lenders.rs`) | the record's reads | A gathered sibling is a file of the program, so the names it gives are used or missed rows. If stage 4's test shows a gathered table changes an output without moving a read, the lender's entry path joins the per-file key part. |
| `left-out-routes`' declaration-only route rows of a left-out file | neither | A left-out file has no check output, so it reads and writes no record. Its rows are the editor's table part. |
| The test-code set (`Env::test_code`) | the record's reads | A used row carries its attributes, `#[TestOnly]` included. Whether the using file is test code comes from its autoload features, which are in the per-file key part. |

| This build's own tables: `nvs_config::settable`'s keys (`crates/nvs-types/src/capability.rs:281`) and each extension manifest's implied capabilities (`ext_lib.rs:483`) | the store's environment, and the extension digest | Both are carried by the binary or the manifest, so `env_hash` and the extension digest already cover them. |

A configuration key the checker reads that is not in this table is in the key, by default. Stage 4's
inventory of every field of `nvs_types::Env` and every configuration read under
`crates/nvs-types/src` found no input outside this table but the row above. The package-file read
`own_file_word` (`capability.rs:872`) is the grant pass's, inside `judge`.

Stage 4 found the CLI and the editor keyed records apart before it: the CLI hashed the manifests'
text and the restrictions in one hasher, the editor hashed the digest of that text and then the
restrictions. `nvs_lsp::records::extensions` and `front` are now the one digest for both, and
`Front` adds the per-file part. A file in no package with every feature keeps the shared part
alone, so it costs nothing where unused.

**The grant pass.** The namespace check today runs inside each body's check: `reject_ungranted_call`
(`crates/nvs-types/src/capability.rs:388`) reports `E0658`, records a guard for an optional
capability, and `prepare_cap_has` (`:354`) writes the namespace's grant mask into the expression
facts. Stage 2 moves the verdict out of the body check:

- The body check records each **capability site**, with no grant in it: its span, its enclosing
  namespace, the capabilities the call needs (`nvs_stdlib::cap::needs`), the package of the call,
  and for a read the literal path `own_file_word` (`capability.rs:584`) reads. A `Core\Cap::has`
  call is a site too. The sites go into the check output (`nvs_types::FileOutput`), the record's
  second part, so a reused record carries them without decoding the expression facts. Cost: one
  site per capability call, its span, two ids and a capability mask, in the file's record on disk and
  in the kept output of a server under `incremental`, `nvs test --watch` and the editor. That is per
  program and per call site, never per run, and the long idle drops it with the rest of the outputs.
- One pass, `nvs_types::capability::judge`, runs after the fold on every file of every start, with
  the grant table. It reports `E0658`, records each guard and each `Core\Cap::has` mask, exactly as
  the body check does today. Cost: one table lookup per site per start, as the namespace check
  costs now, and none when `[grants]` is empty. Nothing on the request path.
- The lowered part's key folds the digest of the pass's output for its file, so a grant edit lowers
  only the files whose verdict moved. The code's function key already covers what the lowering
  emits. The program id and the unit key keep folding the grants
  (`crates/nvs-config/src/cache.rs:229`, `rule:programs/program-id`).
- The editor runs the same pass with the `[grants]` it already reads (`crates/nvs-lsp/src/grants.rs`),
  so it shows `E0658` where `nvs check` does. That rewrites "checks with them and with no grant key,
  so it shows `E0664` and never `E0658`"
  (`docs/rules/packaging/a-restriction-limits-where-a-declaration-is-used.md:139`).
- Fallback, if a site cannot be recorded without a grant: the namespace grants stay in the key, and
  the editor checks with them, so the editor and the CLI still share records.

**The lowered part's grant digest is over the lines the file's namespaces match.** The
`wanted` callback finds the lowered parts before the walk (`crates/nvs-lsp/src/graph.rs:640`), so
a digest of `judge`'s output is not known when the keys are made. `judge` reads a line only
through a site's enclosing namespace, which is lexical, so the digest is over the line each
`namespace` declaration of the file matches, with the restrictions, the optional lists and the
packages' file sets (`Grants::file_digest`, `nvs_types::grant_digests`). It is computed from the
parse, before the check, and both the pre-walk `Found::load` and the back end get the same keys.
It is coarser than the verdict: a file under an edited line lowers again even where no site
moved. Cost: one lookup per declared namespace per lowering. A grant edit that returns to an
earlier table can lower every file once, because a dependent file's part was rewritten against
the other lowering of its callee (`parts_agree`, `crates/nvs-ir/src/lower/reuse.rs:360`); that is
the store's existing rule, not a key miss.

**The operator's capabilities.** `nvs run` passes no `[capabilities]` to the front end on purpose
(`front_end_extended`, `main.rs:1090`; the reason is the doc of `front_end_granted`, `main.rs:1176`):
at run time the refusal is the door's, `nvs_runtime::capability::require`, and a program may catch
that denial (`rule:security/denial-is-a-runtime-error`,
`tests/conformance/core/db-open-asks-the-grant-about-the-host-and-then-the-address.nvst`). `nvs check`
is the offline audit that reports it early. So it is no hole, and stage 3 pins it with a test. The
host and queue-name checks (`crates/nvs-types/src/intrinsics.rs:773`, `:783`) record their literal
as a site, and a pass that only `nvs check` runs reports them. Then `nvs check` and `nvs run` share
records. Fallback: the `[capabilities]` digest joins the key for `nvs check` alone.
Stage 3 put the sites in `nvs_types::intrinsics` beside the report functions (`OperatorSite`,
`judge_operator`), not in `capability.rs`, and the backtracking literal is a site of the same
list. The pass runs on every check, and a caller with no configuration hands it `None` and
`Allow`, so it says nothing there.

**The backtracking policy leaves the store's environment.** `env_hash` folds `[regex]
backtracking`, and a check record is stored under that environment, so a policy edit still
checks every file once the policy left `front_key`. Lowering and the code read only a pattern's
tier, never the policy, so the only stored files that depend on it are those whose hit skips the
check: the manifest, and a server's unit on reload. The policy leaves `env_hash` and folds into
those keys. Security holds, because every start that skips the check is keyed on the policy, and
every start that checks runs the pass. Cost: one byte in the manifest's key.

**Anonymous functions are numbered within their file.** The counter starts at `0` in every file. A
function inside a class keeps the label `{Class}$fn{n}`, since a class is declared in one file. A
function outside a class is labelled by its file: `{file label}$fn{n}`, where the file label is the
name the lowering gives that file's script frame. Fallback, if no such name is stable across
processes: `Script$` and the first 16 hex characters of the BLAKE3 of the file's canonical path (its
source-map name for a carried file). An `extend` block's functions use the block's name, and the
session checks that the checker's `current_class` gives it. `start_seq` and `end_seq` leave
`FileOutput` and the record (`crates/nvs-types/src/partial.rs:192`, `crates/nvs-types/src/record.rs:433`),
and the record format number moves. A label is shown to a user only in a `Core\Reflect` or
`Core\Serialize` error, and Novis is pre-alpha, so no old label is kept.
Stage 1 took the fallback: the lowering gives a script frame no name of its own, so a label outside
a class is `Script$` and the first 16 hex digits of the BLAKE3 of the file's canonical path, or of
its source-map name where it has no path (`anon_fn_owner`, `crates/nvs-types/src/expr/calls.rs`).
An `extend` block's functions use the block's name, read from `Env::extend_block`, because the
checker's `current_class` there is the extended class, whose own functions are numbered in another
file.

**One key function.** `nvs_lsp::records::front` (`crates/nvs-lsp/src/records.rs`) is the one
function that builds the shared part of every record key, for the CLI and the editor. Its inputs are
the key rows of the inventory. `front_key` and `shared_key` are deleted, and
`nvs_lsp::records::key` (`records.rs:69`) adds the per-file part. `Surfaces::new`'s `base`
(`crates/nvs-lsp/src/file_key.rs:220`) is the same digest, so a record's `Shared` read and its key
agree.

**The editor writes a record when its file's text is the disk's.** At the end of a settle, the
server writes the record of each file the settle checked whose buffer text equals the file on disk:
after a save, after a disk change, and for a file it never opened. An unsaved buffer's record is
never written, since no CLI command reads that text, and writing one per keystroke would grow the
store with edits. The short and the long idle keep writing what is left (`document.rs:345`,
`:382`). The write happens on the server thread after the settle's diagnostics are published, so a
request waits on no disk write. Cost: one encode and one atomic write per saved file checked. Memory
goes down: `unsaved` holds fewer entries between two idles, and nothing new survives the long idle
(`rule:programs/memory-comes-back-to-its-baseline`). The floor's `lsp-heap-flat-over-runs` stays green.
This writes check records only. The per-file lowered parts one-back-end gave the editor for its copy
warnings stay in its graph and are written by no settle.
Stage 5 built it as `Documents::save_settled` (`crates/nvs-lsp/src/document.rs`), called at the end
of `publish` and of the index's `settled` in `server.rs`. A file in no open buffer was read from
disk and is written. An open buffer's file is written only where the BLAKE3 of the disk's bytes is
the digest it was checked with. A settle keeps a file it turns down, so a later settle after a save
writes it; the idles write what is the disk's by then and drop the rest, so an unsaved buffer's
record is never written, not even at an idle. Cost of that: the file of an unsaved buffer is
checked again after the long idle.

**A record is kept per read set.** A library that two programs read with different rows has two
valid records under one key today, and each start replaces the other's. Stage 6 keeps several: a
record is stored under its key and the digest of its recorded read hashes, and the key itself holds
a short list of those digests, newest first, replaced by the same atomic rename as the hint. A
reader tries each listed record until one's reads are all current. The list keeps 8 entries. Cost:
on disk, one record per distinct read set, so it grows with programs, never with runs. Per start,
up to 8 small reads for a file whose reads moved in every kept record. Fallback: none needed; a
listed record that is missing or does not decode is a miss
(`rule:packaging/a-bad-cache-entry-is-a-miss-never-an-error`).
Stage 6 built it as `nvs_lsp::records::put` and `seed`, with the list's own magic `NVSK`
(`crates/nvs-lsp/src/records.rs`). Every writer goes through `put`: the CLI's `Records::write` and
`record::write`, and the editor's `save_settled`. `seed` reads every listed record at once and
keeps the others beside the newest (`Stored::others`, `crates/nvs-lsp/src/graph.rs`); the graph
takes the first whose reads hold where the newest's moved. So the cost per start is one store read
per listed record, not only for a file whose reads moved: a lazy read would need the session to
keep the store, and most files list one record. No format number moved: an old record under its
key is not a list, so it is a miss. `put` costs one more read and one more write per record
written, so `check_command`'s `count_reports_file_system_work` pins 5 reads and 7 writes.

**The other stored files whose key is not their content.** one-back-end already keys every test part
apart from a run part, a file's and the program's, with the marker `nvs test\0` (its § *Tests in
parts*, `lowering_keys` and `program_key` in `crates/nvs-cli/src/cache/per_file/record.rs`). This goal
builds on that marker and adds no second one. What is left is the other modes: the program's lowered
part (`program_key`) folds the command kind and `[opcache] incremental`, as the hint's name already
folds the kind, the level and the placement (`crates/nvs-cli/src/cache.rs:1386`, `:1411`). Where two
commands write the same bytes, they keep one key and share it. Stage 6's first item counts which
pairs still differ after one-back-end, and only those are keyed apart. class-query's per-query read
digest stays in the function key and the manifest, unchanged by any key this goal rewrites. The
manifest stays one per way of starting a program
(`rule:packaging/a-warm-hit-skips-codegen-not-the-front-end`).
Stage 6's count named one pair: `nvs run` and a development server under `[opcache] incremental`.
The server places code per file and takes each part's IR digests from its own code records, so
each start failed the other's stubs, lowered every file and replaced every file part and the
program part (22 of 22 on the 20-part tree). No hint and no check record of the three commands
was written twice. So the fold is the placement, not the command kind: `Lowers` gained `Placed`
and `TestPlaced` (`nvs test --watch`), whose marker `nvs placed\0` follows the test marker, and
both `lowering_keys` and `program_key` take it. `nvs run`, `nvs build` and a production server
lower alike and keep sharing. The hint is unchanged. The front end's pre-walk takes the same
lowering from `Looked::lowers`, set from `back_end::Settings::lowers`.

**The rules this goal rewrites,** each in the stage that lands it, with its chapter mirror
(`docs/rules/packaging.md`, `docs/rules/ide.md`) in the same commit:
- `a-warm-hit-skips-codegen-not-the-front-end.md:131`, the paragraph "A program whose files load in
  another order keeps records of its own", and its Declined "A reuse that ignores the
  anonymous-function count, for now" (`:199`): stage 1 deletes both. Stage 4 rewrites `:93`, the key
  of a record, with the inventory.
- `an-artifact-is-one-immutable-content-addressed-file.md:23`: "The front-end key is the digest of the
  configuration, the grants and the extension set the check read", in stage 2 and stage 4. Stage 6
  rewrites the record's and the program part's key there.
- `docs/rules/ide/one-change-graph-answers-every-caller.md:36`, a result's recorded reads and the
  editor's key, in stage 4; its Declined "A key per body" (`:150`) loses the anonymous-function
  reason in stage 1.
- `a-restriction-limits-where-a-declaration-is-used.md:139`, the editor and `E0658`, in stage 2.
- `package-toml-is-a-tool-input.md:30`, "Only the grants and the restrictions fold into the cache
  key", in stage 2: the grants fold into the unit key and the lowered part's key, and into no record.

The last two are this goal's own decisions, not in the shared brief's list. Both follow from the
grant pass: once the grants leave the record key, the editor can run the same pass, and the sentence
on what folds into the cache key must say where the grants went. Each has the grant pass's fallback:
if a site cannot be recorded without a grant, the grants stay in the key and neither rule changes.

**Respected, never reversed:** `rule:ide/one-change-graph-answers-every-caller`'s "`nvs check` and
`nvs serve` never read the index file" and its Declined "Check outputs with their ids on disk"; the
store is the one place a check result is kept between processes. The kept code stays keyed by each
function's key. `rule:packaging/a-warm-hit-skips-codegen-not-the-front-end`'s Declined "A lowering
key over only the rows a file's lowering reads, for now" stays.

**The proof is a count, never a clock** (`rule:programs/less-work-is-taken`). Every test reads the
`--count` line's `records=`, `checked=` and `lowered=` (`Checked::count_line`, `main.rs:986`) and the
counters `work-matrix` added. This goal builds no second counter.

**The floor checks.** work-matrix assigns this goal its target bound `order`,
`bun nv work-matrix --copies 1 --order`, and it joins the floor with `floor: true` and
`from: work-matrix` in stage 7, the stage whose code makes it green. It runs B, A, B on one data
folder and B, B on another, for every ordered pair of `check`, `run`, `test`, `serve` and `lsp`, and
compares `checked`, `lowered`, `emitted` and `store_writes`. `after-another` is a test this goal
writes in `warm_start.rs`, kept beside it in the floor because it covers what the matrix does not: a
folder check (`nvs check <folder>`), and the run of CI, where the matrix never runs. It asserts two
things for every ordered pair. B right after A reads and checks what B after B does (`records=`,
`checked=`), since every command shares records. And B, A, B lowers what B, B lowers (`lowered=`).
It does not assert that B right after A lowers what B after B does: a test part is keyed apart from
a run part (one-back-end's § *Tests in parts*), so `nvs test` after `nvs run` lowers its own parts
once by design. If work-matrix landed `--order` under another spelling, stage 7 rewrites `order`'s
`run` to it and keeps the bound. Stage 7 also owns `store_reads` in `--max-flat`'s rows for `run`
and `test`: each file's record and lowered part are two store reads, above the tool's one per loaded
file. one-back-end moved that column here, and edit-served-in-200ms's check `flat-test` needs it.

**Gates.** This goal starts once `class-query`, `code-writes-fast`, `work-matrix` and `one-back-end`
are reached, which their deleted files prove: `docs/goals/class-query.md`,
`docs/goals/code-writes-fast.md`, `docs/goals/work-matrix.md` and `docs/goals/one-back-end.md` do not
exist. What they land must exist too: the tool `bun nv work-matrix` with `--order`
(`tools/nv/cmd/work-matrix.ts`), the one driver `crates/nvs-cli/src/back_end.rs`, and the test marker
in `lowering_keys`. `class-query` stage 5 put a per-query read digest in the
function key and the manifest; `code-writes-fast` stage 3 changed the test-folder gather. Both are
inputs above.

**Lanes.** Every stage edits `crates/nvs-cli/src/main.rs`, `crates/nvs-lsp/src/document.rs` or the
store's key files, and so do `work-matrix`, `one-back-end` and `edit-served-in-200ms`. The four goals
and all of this goal's stages run in order, never as side lanes.

**A folder load and a program load keep records apart where a file's features differ.** Stage 9
traced the `--order` table's note column. `nvs test .` and `nvs check <folder>` check a folder
through a generated entry that `require`s every file, so each file has every autoload feature. A
program gives a file the features of its `autoload` line, `code, routes` in work-matrix's tree.
The features change a file's check, so they stay in the per-file key part (`Front`), as *Security
first* says, and `nvs test` after a program command checks the files whose features differ. Giving
a folder's files their `autoload` line's features would change what a test checks, which is
`rule:testing`'s call and not this goal's. The editor's first index reads no record: its analyses
run on the index's workers, whose `Snapshot` has no store, and only the server thread's analyses
seed (`Reads::seed`, `crates/nvs-lsp/src/document.rs`). The figures are in
`data/perf/work-matrix.md` § *Order, Windows*.

**Neutral names.** This goal came from a user report. Tests, comments and commits use `Blog`, `Shop`,
`Framework` and `example.com`, and never a name or a figure from the report.

## Stages

### 1. a file's anonymous functions are numbered within the file, so its record does not depend on load order

**Does:** § *Anonymous functions are numbered within their file*, then the test scan and the folder
entry leave `front_key`.

- [x] Count first, before any code (`rule:programs/less-work-is-taken`): on the tree
  `crates/nvs-cli/tests/warm_start.rs:54` builds, `--count`'s `records=` and `checked=` for each pair
  of a run, a test, a check and a folder check, each after the other. The figures go in the handoff.
- [x] `crates/nvs-types/src/expr/calls.rs:3418`, `crates/nvs-types/src/lib.rs:616`,
  `crates/nvs-types/src/check.rs:340`, `:451`, `:520`, `:668` and `:712`: the counter starts at `0`
  in each file, and the label follows the standing decision. `crates/nvs-types/src/signatures.rs:1640`
  and `crates/nvs-types/src/lower.rs:1420` keep `0`.
  `rule:packaging/a-warm-hit-skips-codegen-not-the-front-end`.
- [x] `crates/nvs-types/src/partial.rs:192`, `:231`, `:477` and `crates/nvs-types/src/check.rs:423`,
  `:444`: `start_seq`, `end_seq` and the count compare in `current` go, and a left-out file adds
  nothing to a count. `crates/nvs-types/src/record.rs:433` and `:466`: the codec drops both fields,
  and the format number moves.
- [x] `crates/nvs-types/src/check.rs:1`: the two tests of the check `closures`, in the file's test
  module. Then `cargo test --lib a_files_anonymous_functions anonymous_functions_outside` once.
- [x] `crates/nvs-cli/src/main.rs:1999` and `:1601`: `scan` and `directory` leave `front_key`, and its
  doc (`:1985`) loses both paragraphs. `crates/nvs-lsp/src/records.rs:25` names the key's parts as now.
- [x] `crates/nvs-cli/tests/warm_start.rs:161`: the two tests of the check `any-order` beside
  `a_second_test_run_of_an_unchanged_tree_checks_no_file`. A snapshot or conformance case whose
  expected label moved is corrected in its source, never in its expected output, unless the label
  itself is what moved; the commit says which. Then `cargo test --test warm_start a_test_after
  a_folder_check_after` once.
- [x] `docs/rules/packaging/a-warm-hit-skips-codegen-not-the-front-end.md:131` and `:199`, and
  `docs/rules/ide/one-change-graph-answers-every-caller.md:150`, per § *The rules this goal
  rewrites*, mirrored in `docs/rules/packaging.md` and `docs/rules/ide.md`. Then `cargo build` and
  `cargo clippy --all-targets -- -D warnings`.

### 2. the namespace grants are a pass over the checked result, and the per-file record is grant-free

**Does:** § *The grant pass*.

- [x] `crates/nvs-types/src/capability.rs:388`, `:479` and `:354`: the body check records each
  capability site and decides nothing. `crates/nvs-types/src/partial.rs:192`: `FileOutput` holds the
  sites, and `crates/nvs-types/src/record.rs:433` writes them. `rule:security/grants-are-keyed-on-a-namespace`.
- [x] `crates/nvs-types/src/capability.rs:1`: `judge` gives `E0658`, each guard and each
  `Core\Cap::has` mask from the sites and the grant table. `crates/nvs-types/src/check.rs:400`: every
  check entry runs it after the fold, on every file, a reused one included.
- [x] `crates/nvs-types/src/capability.rs:1`: the two tests of the check `grant-sites`. The first
  runs every case of the module's existing tests through the body check of today's commit and through
  the pass, and compares. Then `cargo test --lib the_grant_pass a_checked_files_record` once.
- [x] `crates/nvs-cli/src/cache/per_file/record.rs:201`: the lowering key folds the digest of the
  pass's output for the file. `crates/nvs-cli/src/main.rs:2012`: the namespace grants leave
  `front_key`.
  - [x] the namespace grants leave `front_key`; it folds `Restrictions::digest` alone
  - [x] `lowering_keys` folds a per-file grant digest in place of `Grants::digest`, the
    restrictions inside it (`nvs_types::grant_digests`; § *Standing decisions*, *The lowered
    part's grant digest*)
- [x] `crates/nvs-lsp/src/document.rs:2220`: the editor runs `judge` with the `[grants]` it reads
  (`crates/nvs-lsp/src/grants.rs:1`), so it shows `E0658`. A case under `tests/lsp/diagnostics/`,
  `a-call-the-namespace-has-no-grant-for.lspt:1` (`rule:ide/an-lsp-answer-is-frozen-as-an-lspt-case`).
- [x] `crates/nvs-cli/tests/warm_start.rs:892`: the four tests of the check `grant-pass`, beside
  `a_warm_start_reports_what_a_cold_one_does_after_every_kind_of_edit`. Each edits `package.toml`
  between two starts, with one data folder, and compares the warm start with a cold one in a second
  data folder. Then `cargo test --test warm_start after_a_grant_edit a_grant_edit_checks` once.
- [x] `docs/rules/packaging/an-artifact-is-one-immutable-content-addressed-file.md:23`,
  `docs/rules/packaging/a-restriction-limits-where-a-declaration-is-used.md:139` and
  `docs/rules/packaging/package-toml-is-a-tool-input.md:30`, per § *The rules this goal rewrites*,
  and the module doc of `crates/nvs-types/src/capability.rs:1`. Then `cargo build` and
  `cargo clippy --all-targets -- -D warnings`.
  - [x] `an-artifact-…:23` and its "grants digest" paragraph, `package-toml-is-a-tool-input.md:30`,
    each with its `docs/rules/packaging.md` mirror, and the module doc
  - [x] `a-restriction-limits-where-a-declaration-is-used.md:139`, with the editor item

### 3. the operator's capabilities and the backtracking policy are passes too, and nvs run's deferral to the door is pinned

**Does:** § *The operator's capabilities*, and the backtracking row of the inventory.

- [x] `crates/nvs-types/src/intrinsics.rs:773` and `:783`: a host or queue-name literal is a site in
  the check output. `crates/nvs-types/src/capability.rs:1`: a pass `judge_operator` reports them
  against `Env::grants`. `crates/nvs-cli/src/main.rs:1396`: `nvs check` runs it after the fold.
  `rule:core-classes/db-compile-time-query-checking`.
- [x] `crates/nvs-types/src/check.rs:400` and the pattern-literal check that reads
  `Env::backtracking` (`rule:core-classes/regex-compile-time-tiering`): a literal that needs the
  backtracking engine is a site, and a pass gives silence, a warning or an error by the policy.
  Every caller that reads a configuration runs it, and the editor runs it with `Allow`.
- [x] `crates/nvs-cli/src/main.rs:1999`: `grants` and `backtracking` leave `front_key`. The doc of
  `front_end_granted` (`main.rs:1176`) says the run's deferral is pinned by the test below.
- [x] `crates/nvs-cli/tests/warm_start.rs:892`: the three tests of the check `operator`. The first
  writes an `nvs.toml` whose `[capabilities.db]` does not grant a host the program names in a
  literal: `nvs check` reports it, and `nvs run` starts and the program catches the denial. Then
  `cargo test --test warm_start nvs_run_leaves a_check_and_a_run after_a_backtracking` once.
- [x] The module doc of `crates/nvs-types/src/intrinsics.rs:1` and the check-time paragraph of
  `rule:core-classes/db-compile-time-query-checking` say the check is a pass. Then `cargo build` and
  `cargo clippy --all-targets -- -D warnings`.
- [x] `crates/nvs-config/src/cache.rs:233`: `[regex] backtracking` leaves `env_hash`, so a check
  record is stored under one environment whatever the policy. The policy folds instead into
  every key whose hit skips the check: the manifest's (`crates/nvs-cli/src/cache/per_file/manifest.rs:74`,
  called at `crates/nvs-cli/src/whole.rs:451` and `:511`) and the server's reload decision
  (`crates/nvs-cli/src/script.rs:2075`). The doc of `env_hash` and
  `rule:config/the-extension-set-is-in-every-unit-key` say so. Then
  `after_a_backtracking_edit_a_warm_check_reports_what_a_cold_one_does` asserts `checked=0`
  after each edit, and runs once by name.

### 4. one key function serves the CLI and the editor

**Does:** § *One key function*, and the inventory written into its rule.

**Split:** an `Explore` subagent lists every field of `nvs_types::Env` (`crates/nvs-types/src/lib.rs:455`)
and every configuration read under `crates/nvs-types/src`, as `file.rs:NN` and one line each. The
session adds each one the inventory lacks.

- [x] `crates/nvs-lsp/src/records.rs:69`: `front` builds the shared part from the extension digest
  and the restrictions digest, and `key` adds the per-file part: the file's package and its autoload
  features. `rule:packaging/an-artifact-is-one-immutable-content-addressed-file`.
- [x] `crates/nvs-cli/src/main.rs:1999` and `:1601`: `front_key` is deleted, and the call uses
  `front`. `crates/nvs-lsp/src/document.rs:2367` and `:2201`: `shared_key` is deleted, and the call
  uses `front`. `crates/nvs-lsp/src/file_key.rs:220`: `base` is the same digest.
- [x] `crates/nvs-lsp/src/records.rs:356`: `the_cli_and_the_editor_key_a_record_alike`, beside
  `a_record_payload_reads_back_and_a_cut_one_is_a_miss`. Then `cargo test --lib the_cli_and_the_editor`
  once.
- [x] `crates/nvs-cli/tests/warm_start.rs:892`: the four tests of the check `one-key`. The last
  edits each input of the inventory in turn between two starts: an extension pin, a `[[restrict]]`
  entry, a `[grants]` line, an optional split, a backtracking policy, a `[capabilities]` block, a
  file's autoload features, a package's file list. Each warm start reports what a cold one does.
  Then `cargo test --test warm_start a_run_after a_test_after_a_check a_server_start_after
  after_every_input` once.
- [x] `docs/rules/packaging/a-warm-hit-skips-codegen-not-the-front-end.md:93`: the record's key is the
  inventory's key rows, and the table's other rows say where each input is decided.
  `docs/rules/packaging/an-artifact-is-one-immutable-content-addressed-file.md:23` and
  `docs/rules/ide/one-change-graph-answers-every-caller.md:36` name the one key. The module docs of
  `crates/nvs-lsp/src/records.rs:1` and `crates/nvs-lsp/src/file_key.rs:1` agree. Then `cargo build`
  and `cargo clippy --all-targets -- -D warnings`.

### 5. the editor writes a saved file's record as its analysis settles

**Does:** § *The editor writes a record when its file's text is the disk's*.

- [x] `crates/nvs-lsp/src/document.rs:403`: `save_records` takes a filter, and a settle's end calls it
  for the files the settle checked whose buffer equals the disk. The call site is where the server
  publishes a settle's diagnostics (`crates/nvs-lsp/src/server.rs`; the session finds it with
  `bun nv peek --locate publish_diagnostics`). `rule:ide/one-change-graph-answers-every-caller`.
- [x] `crates/nvs-lsp/src/document.rs:345` and `:382`: the idles write what the settles left, and
  their docs say so. `crates/nvs-lsp/src/records.rs:35`: the module doc names the new moment.
- [x] `crates/nvs-cli/tests/shared_records.rs:1` (new), on the client in `crates/nvs-cli/tests/lsp_client/`:
  the three tests of the check `editor-writes`. The first opens a file, saves it, waits for its
  diagnostics, and runs `nvs check --count` with the same data folder: `checked=0`. Then
  `cargo test --test shared_records` once, and `cargo test --test lsp_zero_growth` once, which the
  floor holds.
- [x] `docs/rules/ide/one-change-graph-answers-every-caller.md:65` and
  `docs/rules/programs/memory-comes-back-to-its-baseline.md:112`: when the editor writes a record, and
  that nothing new survives the long idle. Then `cargo build` and
  `cargo clippy --all-targets -- -D warnings`.

### 6. no two commands or programs replace each other's stored files

**Does:** § *A record is kept per read set* and § *The other stored files whose key is not their
content*.

- [x] Count first: on the tree `warm_start.rs:54` builds, alternate `nvs run`, `nvs test` and a
  server start three times, and two programs that share a library, and count each store write by key.
  Name in the handoff which keys are written more than once.
- [x] `crates/nvs-cli/src/cache/per_file/record.rs:66` and `crates/nvs-lsp/src/records.rs:199`: a
  record is stored under its key and its reads digest, and the key holds the list of 8.
  `crates/nvs-lsp/src/records.rs:219`: `seed` tries each listed record. The format number moves.
- [x] `crates/nvs-cli/src/cache/per_file/record.rs:166`: the program part's key folds the command kind
  and `[opcache] incremental`, for the pairs the count named; one-back-end's test marker stays as it
  is. `crates/nvs-cli/src/cache/per_file.rs:325` and `:340`: the hint, for the same pairs only.
- [x] `crates/nvs-cli/tests/warm_start.rs:940`: the three tests of the check `no-replace`, beside
  `a_damaged_or_foreign_record_is_a_miss`. Then `cargo test --test warm_start two_programs
  run_test_and_serve no_command_replaces` once.
- [x] `docs/rules/packaging/an-artifact-is-one-immutable-content-addressed-file.md:20` and `:29`: the
  record's key and list, and the program part's key, with what each spends on disk. Then
  `cargo build` and `cargo clippy --all-targets -- -D warnings`.

### 7. a command after any other does the work it does after itself, and the floor holds it

**Does:** § *The floor checks*.

- [x] `crates/nvs-cli/tests/warm_start.rs:1`: `every_command_after_any_other_does_the_work_it_does_after_itself`.
  For every ordered pair of `nvs check`, `nvs check <folder>`, `nvs run`, `nvs test` and a server
  start, on one tree: B after A counts the same `records=` and `checked=` as B after B, and B, A, B
  counts the same `lowered=` as B, B, as § *The floor checks* says. A manifest miss is a column of its
  own, never a failure by itself. Then `cargo test --test warm_start every_command_after` once.
- [x] `tools/nv/cmd/work-matrix.ts:1`: the check `order` is green
  (`bun nv work-matrix --copies 1 --order`), and it joins the floor with this stage. A pair that stays
  red is fixed here, never dropped from the bound.
- [x] `tools/nv/cmd/work-matrix.ts:426` (`NEW_PER_FILE`): `nvs run` and `nvs test` read each loaded
  file's check record and its lowered part as two store entries, so `--max-flat run,test` finds
  `store_reads` above one per loaded file (run 97 for 32 files, test 259 for 178). one-back-end
  named this cause here (its § *The floor bound*). Make it one read per file if the record and the
  part can share an entry. Their keys differ (the text against every row of the program), so
  otherwise the bound counts a record and a part per loaded file for a command that lowers, with
  that reason in its comment. edit-served-in-200ms's `flat-test` then needs only its lending fix.
- [x] `docs/rules/packaging.md` and `docs/rules/ide.md`: every fragment this goal rewrote is mirrored.
  Then `bun nv rules --check`.

### 8. the website says what moved, and the proofs are paid

- [x] `docs/examples/tools/cli/the-compile-cache/about.md:8`: after one command, every other command
  and the editor reuse its check of each unchanged file. Reread and stamped.
- [x] `docs/examples/tools/editor/nvs-lsp/about.md:1`: the editor shows a call a namespace has no
  grant for, as `nvs check` does. Reread and stamped.
- [x] `website/src/data/changes.json:1`: a `faster` entry for the compile cache (`nvs run` and
  `nvs test` after `nvs check`, and `nvs check` after the editor, check no unchanged file), and a
  `changed` entry for `nvs lsp` (`E0658` in the editor). Then `bun nv site --check stale`,
  `changes` and `review` are green.
- [x] `bun nv proofs --owed --goal one-key-set` names nothing.

### 9. the goal is verified once, and every failure is fixed

- [x] The newcomer review of `docs/agent/prose.md` § *A newcomer reads it*, over every page and
  about.md the goal changed, so `bun nv site --check review` is green.
- [x] Run the check the pack names for this stage. At a full gate it is `looper verify`, and at a close a build and this goal's tests, by name.
- [x] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test. Then run it once more, and it is green.

## Handoff

### State

Every stage is done, and the goal claims `DONE`; its checks run there. Stage 9 closed with a build,
clippy and `bun nv close --goal one-key-set` green. The close was red on three: rustfmt in
`bundle.rs`, `manifest.rs` and `runner.rs`; three doc links to `Compiler::rekey`, which stage 3
renamed `rekey_to` (`script.rs`, `reload.rs`); and the search questions of the four pages stage 8
changed, rewritten and stamped in `website/src/data/questions.json`.

The `--order` note column is traced and decided: § *A folder load and a program load keep records
apart where a file's features differ* in the standing decisions, with the figures in
`data/perf/work-matrix.md` § *Order, Windows*. A debug build shows `check` and `run` share every
file both load. The ledger's older figures predate stage 6.

The nightly 49663645767's two reds ran on 733fe0abd7, before their fixes, which the job logs
confirm: Miri's `multipart` header-limit timeout by 3fac7f070b, and aarch64's
`unfinished_heads_past_the_servers_memory_…` by fa6b7d083c.

### Next

A retry session, only if a check comes back red: rerun that check alone with
`looper check --name <its id>` and fix its cause.

Expected red: `check_command`'s `a_run_resolves_each_settings_path_once` (`resolved` 19 against 5),
red on the code before stage 6 as well, cause not traced. `--max-flat check,test` is red on
`lowered` and `store_writes` growing with the tree (check body: 81/1281 lowered, 84/1284 writes):
an edit moves every file's lowering key, and since one-back-end's 2dc728da52 `nvs check` writes
its lowered parts too. That bound is edit-served-in-200ms's `flat-test`, not this goal's. Neither is one of this goal's
checks.

### Backlog

- A folder test's files take every autoload feature, so `nvs test .` shares no record with a program
  whose `autoload` line limits them. Giving each file its line's features is `rule:testing`'s call.
- The editor's first index reads no record, since the index workers' `Snapshot` has no store.
  Seeding there would speed an editor's first start, which is edit-served-in-200ms's ground.

