---
looper: 1
title: "a stored lowered part is used only with the callees it was lowered against"
summary: "Reached when a development server started on an unchanged tree runs the same code a full compile gives after any earlier body edit, a compile replaces the parts it lowered again, and the store cleans what it no longer reads."
context: [crates/nvs-cli/src/cache/per_file/record.rs, crates/nvs-cli/src/cache.rs, crates/nvs-ir/src/lower/reuse.rs, crates/nvs-cli/tests/incremental_reload.rs, docs/rules/config/an-edit-reaches-the-next-request-without-a-restart.md]
stages:
  - id: 1
    title: "a stored part is replaced by the compile that lowered it again, and a cold start checks what each part assumed"
    status: done
    context: [crates/nvs-cli/src/script.rs, crates/nvs-cli/src/cache/per_file.rs, crates/nvs-config/src/cache.rs, crates/nvs-cli/src/in_place.rs]
  - id: 2
    title: "the store deletes its old temporary files, keeps what is read, and reads no file past its cap"
    status: open
    context: [crates/nvs-cli/src/cache_cmd.rs, docs/rules/packaging.md]
  - id: 3
    title: "the goal is verified once, and every failure is fixed"
    status: open
    gate: true
checks:
  - id: stale-parts
    stage: 1
    name: "a server restarted after a callee's body changed runs what a full compile gives, a part lowered again replaces the stored one, and a run with --no-in-place shares no part with a run without it"
    run: [cargo, test, --test, incremental_reload]
    tests: [a_restart_after_a_callee_edit_runs_what_a_full_compile_gives, a_part_lowered_again_replaces_the_stored_one, a_stored_part_that_assumed_other_callees_is_lowered_again, a_run_with_no_in_place_shares_no_part_with_a_run_that_has_it, every_reused_function_equals_a_fresh_compile_after_every_kind_of_edit, the_oracle_holds_after_an_enum_case_is_added, the_oracle_holds_after_a_class_constant_changes, the_oracle_holds_after_a_parent_class_changes, the_oracle_holds_after_an_attribute_argument_changes, the_oracle_holds_after_the_end_of_a_call_chain_changes, the_oracle_holds_after_an_anonymous_functions_body_changes]
    timeout: 1800
  - id: store-hygiene
    stage: 2
    name: "a temporary file older than an hour is deleted by gc and by clear, a loaded entry is not the first evicted, and an entry past the cap is a miss before it is read"
    run: [cargo, test, --test, cache_store]
    tests: [a_temporary_file_older_than_an_hour_is_deleted, a_loaded_entry_is_not_the_first_evicted, an_entry_past_the_cap_is_a_miss_before_it_is_read, one_compile_rolls_for_gc_once]
    timeout: 1800
  - id: close
    stage: 3
    name: "the goal-end check is green: ci --check's checks of the tree's files, the owners and the goal's proofs"
    run: [bun, nv, close, --goal, stored-parts-match-callees]
    timeout: 900
---

# a stored lowered part is used only with the callees it was lowered against

## Why

In development mode a compile stores each source file's lowered functions as one part, and the next
start links those parts with no lowering (`rule:config/an-edit-reaches-the-next-request-without-a-restart`).
Two readers of the 0.0.7 review traced a way for a start to link a part against callees it was not
lowered against. Nobody ran it, and no test covers it.

- A compile queues each file's part under `part_key` and the program part under `program_key`
  (`crates/nvs-cli/src/cache/per_file/record.rs:222`, `:229`). `program_key` (`record.rs:142`) covers
  the paths and the environment, and no file content.
- `Records::write` (`record.rs:101`) calls `Cache::store` (`crates/nvs-cli/src/cache.rs:756`), which
  calls `publish` (`cache.rs:766`). `publish` returns `AlreadyPresent` when the path exists
  (`cache.rs:786`). So a part that is already on disk is never written again.
- `Cache::replace` (`cache.rs:813`) has one caller, the hint (`crates/nvs-cli/src/cache/per_file.rs:183`).
  The module doc at `record.rs:32` says the program part is replaced by each lowering compile. It is
  not.
- The lowering keys (`lowering_keys`, `crates/nvs-cli/src/script.rs:2882`) do not cover the bodies of
  other files.

The scenario: file A calls a function of file C. C's body is edited in a way that changes what its
callers assume about it. The running server lowers the whole program again (`script.rs:2726`), and
A's new part is not stored, because A's old part is on disk under the same key. After a restart,
`reusable` (`record.rs:159`) loads the old part of A and the new part of C, and `Reusable::reuse`
(`crates/nvs-ir/src/lower/reuse.rs:248`) links them. `still_holds` (`reuse.rs:347`) compares the
stored assumptions with the functions lowered now, and on a cold start nothing was lowered now, so it
compares nothing. The server then runs code a full compile would not give.

Two more facts were read in the same store. The switches `--no-in-place` and `--no-cheaper-forms`
(`NOVIS_NO_IN_PLACE`, `NOVIS_NO_CHEAPER_FORMS`, `crates/nvs-cli/src/in_place.rs:55`, `:57`) change what
lowering produces and are not part of `env_hash` (`crates/nvs-config/src/cache.rs:187`). And the store
never deletes a `.tmp-` file a stopped process left behind (`temp_name`, `cache.rs:1017`).

## Standing decisions

**The first item is the red test.** `a_restart_after_a_callee_edit_runs_what_a_full_compile_gives`
writes the scenario on the fixture `Served::start_over` already gives
(`crates/nvs-cli/tests/incremental_reload.rs:60`): serve, edit C's body so its summary changes, wait
for the reload, stop, start, and compare every function with a fresh compile. If the session cannot
make it red in one attempt, it says so in `### Backlog` with what it tried, and the fix still lands:
the two readers agree on the code path, and the fix costs nothing on a request.

**A compile replaces what it lowered again.** A compile that lowered a file again writes that file's
part with `Cache::replace`, and writes the program part with `Cache::replace` whenever any part
changed. A part that was reused unchanged is not written. `Records::write` takes which of the two a
record needs, so the choice is made where the lowering result is known.

**Each part records what it assumed, and a cold start checks it.** A part's record carries one
digest of what its functions were lowered against: each callee's summary and the IR digest of each
function a form read, by name (`reuse.rs`, `assumed`). One digest per part, not one per callee file:
the check is the same, a mismatch lowers the whole program either way, and one is simpler and
smaller. The form reads joined it because a body edit moves a read function's IR as it moves a
summary. A cold start computes it again from the parts it loaded (`Reusable::parts_agree`); a
reload skips it, because its parts are one link's. A mismatch lowers the whole program, as a failed
reuse does today. It is the second line: with the replace alone, a compile that stops between two
writes still leaves a mixed set on disk.

**Cost.** Nothing on a request and nothing in production, where the per-file store is off. A
development compile writes the parts it lowered again, which it lowered anyway, and each part grows by
one digest per callee file. A cold start compares those digests, one pass over the stubs it already
walks.

**The two switches join the environment.** `env_hash` folds in whether in-place writes and cheaper
forms are on, read the way `in_place.rs` reads them. A run with a switch then shares no part and no
artifact with a run without it.

**The oracle grows.** `every_reused_function_equals_a_fresh_compile_after_every_kind_of_edit`
(`incremental_reload.rs:641`) gets six more kinds of edit: an enum case added while another file has a
`match` over the enum, a class constant's value, a changed parent class, an attribute's argument, a
chain where A calls B and B calls C and only C changes, and a closure's body. Each is also checked
after a restart.

**A check record is replaced too.** The oracle's restart compare found a check record that keeps
an old read (a constant's value, a parent, an enum case, an attribute argument) under a key that
did not move: the key covers the file's text, not what the check read. Its reads make it a miss, so
the code is right, but `Cache::store` never wrote over it and every later start checked the file
again. A record is written only for a file checked again, so `Records::write` and the `nvs lsp`
store's write both replace (`record.rs`). **Cost:** none; the write happened already, and a replace
writes where a store found the path taken.

**Store hygiene, four small rules.**

- `gc` (`cache.rs:872`) and `Cache::clear` (`cache.rs:955`, behind `nvs cache clear`,
  `crates/nvs-cli/src/cache_cmd.rs:67`) delete every `.tmp-` file older than one hour. A younger one
  may belong to a compile that is still writing.
- Eviction sorts by modification time (`cache.rs:881`), and `load` (`cache.rs:710`) never moves it, so
  an entry read every day is evicted before one written yesterday and never read. `load` sets the
  modification time to now when it is older than one day. That is at most one metadata write per entry
  per day.
- `maybe_gc` (`cache.rs:834`) is called from every `store` (`cache.rs:761`). A compile that stores a
  hundred parts rolls a hundred times. It rolls once per compile.
- `load` reads the whole file (`cache.rs:712`) and checks the length afterwards (`cache.rs:739`). It
  reads the file's size first, and an entry larger than the cap the writer holds is a miss with no
  read. `rule:packaging/a-bad-cache-entry-is-a-miss-never-an-error`.

**Website.** One `website/src/data/changes.json` entry of kind `fixed` for `tools:server/nvs-serve`,
only if the red test was red: a development server started after an edit could run code from before
the edit. If the test never went red, the goal moves no feature a user sees and writes no entry.

**What stops it.** One attempt per item and two sessions per stage. An item that cannot land in one
attempt is written to `### Backlog` with what blocked it.

**Lanes.** Stage 1 owns `record.rs`, `reuse.rs` and `script.rs`' lowering path. Stage 2 owns
`cache.rs`. They share `Cache::replace`'s callers, so they run in order. `serve-endpoint-hardening`
also edits `script.rs`, in its compile-stop and unload code, so the two goals run in chain order and
never side by side.

## Stages

### 1. a stored part is replaced by the compile that lowered it again, and a cold start checks what each part assumed

- [x] `crates/nvs-cli/tests/incremental_reload.rs:641`: the red test of § *The first item is the red
  test*, beside the oracle. `cargo test --test incremental_reload a_restart_after_a_callee_edit` once.
- [x] `crates/nvs-cli/src/cache/per_file/record.rs:101` and `:222`: the replace of § *A compile
  replaces what it lowered again*, with `a_part_lowered_again_replaces_the_stored_one`. The module doc
  at `record.rs:32` then says what the code does.
- [x] `crates/nvs-ir/src/lower/reuse.rs:248` and `:347`: the digest and the cold-start comparison, with
  `a_stored_part_that_assumed_other_callees_is_lowered_again`. The test writes a mixed set of parts to
  the store by hand and starts on it.
- [x] `crates/nvs-config/src/cache.rs:187`: `env_hash` folds in the two switches, with
  `a_run_with_no_in_place_shares_no_part_with_a_run_that_has_it`.
- [x] `crates/nvs-cli/tests/incremental_reload.rs:641`: the six kinds of edit of § *The oracle grows*,
  each compared before and after a restart.
- [x] `docs/rules/config/an-edit-reaches-the-next-request-without-a-restart.md:99`: the rule says that
  a part is replaced when it is lowered again, and that a start compares what each part assumed.

### 2. the store deletes its old temporary files, keeps what is read, and reads no file past its cap

- [ ] `crates/nvs-cli/tests/cache_store.rs:1`: the four tests of the check `store-hygiene`, on a store
  in a temporary folder. They set file times with the standard library and wait on nothing.
- [ ] `crates/nvs-cli/src/cache.rs:872` and `:955`: `gc` and `clear` delete the old temporary files.
  `rule:packaging/nvs-cache-gc-and-clear-are-the-deterministic-escape`.
- [ ] `crates/nvs-cli/src/cache.rs:710`: `load` reads the size first and moves an old modification
  time forward, as § *Store hygiene* says.
- [ ] `crates/nvs-cli/src/cache.rs:761`: one roll per compile. The caller that ends a compile's writes
  rolls, and `store` no longer does. The hint's own roll (`per_file.rs:184`) is folded into it.
- [ ] `docs/rules/packaging.md:480`: the gc rule names the temporary files, the one-day move and the
  one roll. `website/src/data/changes.json:1`: the entry of § *Website*, if it is owed.

### 3. the goal is verified once, and every failure is fixed

- [ ] Run the check the pack names for this stage. At a full gate it is `looper verify`, and at a close a build and this goal's tests, by name.
- [ ] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test. Then run it once more, and it is green.

## Handoff

### State

Stage 1 is done. Every item's test was run once by name, and the check `stale-parts`' tests, the
six new ones with them, are green.

- `a_restart_after_a_callee_edit_runs_what_a_full_compile_gives` was red before the replace: three
  `NVSR` files held other bytes than a fresh compile's. `Records::write` (`record.rs`) replaces
  every record it writes, lowered parts, the program part and check records alike.
- `reuse.rs` keeps one `assumed` digest per part (`PART_FORMAT` 2), and `Reusable::parts_agree`
  checks it on a start only.
- `nvs_config::cache::set_lowering` folds the two lowering switches into `env_hash`.
- The oracle has six more tests, `the_oracle_holds_after_*` (`incremental_reload.rs`, after
  `a_restart_after_a_callee_edit_runs_what_a_full_compile_gives`), on the helper
  `equals_a_fresh_compile_after`: reload, restart, and a fresh compile, compared by entry and by
  record bytes. Four of them (enum case, constant, parent, attribute) were red on the restart
  compare: a check record kept an old read under a key that did not move. The fix is § *A check
  record is replaced too*: the `nvs_lsp::Store` write of `Cache` replaces too, and the trait's doc
  says so (`crates/nvs-lsp/src/records.rs:52`).
- A `fixed` entry for `tools:server/nvs-serve` is in `changes.json`; it already covers this.

A finding: a start whose unit list is in the store takes the warm hit (`per_file::warm_list`) and
writes no file part. The stale parts stay until the next reload lowers again. Correct, and not
worth more work.

### Next

Stage 2, `cache.rs`' hygiene, in item order: the four tests in a new
`crates/nvs-cli/tests/cache_store.rs` on a store in a temporary folder; `gc` (`cache.rs`, `fn gc`)
and `Cache::clear` delete `.tmp-` files older than one hour; `Cache::load` reads the size first and
moves a modification time older than a day to now; `maybe_gc` rolls once per compile, from the
caller that ends a compile's writes (`Records::write` and `per_file.rs`' `Pending`), and the
hint's roll folds into it; then `docs/rules/packaging.md`'s gc rule. Grep for the `fn` names, the
line numbers in § *Store hygiene* have moved. No existing test is expected to go red.

### Backlog

- `build_stamp` (`crates/nvs-config/src/cache.rs:289`) is not a hash of the binary's content. Two
  local builds of different sources can carry the same stamp and share the store. It matters to a
  contributor who builds Novis, never to a user of a release.
