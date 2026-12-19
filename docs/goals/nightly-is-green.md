---
looper: 1
title: "every red the nightly run had has a found cause and a fix"
summary: "Reached when the Miri, cold_memory, zero_growth, nvs-lsp and proofs reds of nightly run 50278506105 each have a found cause and a fix with no bound raised, and each named test is green on the setup where it was red or on the closest one this machine has."
context: [docs/agent/testing.md]
stages:
  - id: 1
    title: "Miri reports no Undefined Behavior in nvs-stdlib"
    status: done
    context: [crates/nvs-runtime/src/object.rs, .github/workflows/ci.yml]
  - id: 2
    title: "the memory, language server and proofs reds have a found cause and a fix"
    status: open
    context: [crates/nvs-cli/tests/cold_memory.rs, crates/nvs-cli/tests/zero_growth.rs]
  - id: 3
    title: "the goal is verified once, and every failure is fixed"
    status: open
    gate: true
checks:
  - id: close
    stage: 3
    name: "the goal-end check is green: ci --check's checks of the tree's files, the owners and the goal's proofs"
    run: [bun, nv, close, --goal, nightly-is-green]
    timeout: 900
---

# every red the nightly run had has a found cause and a fix

## Why

Nightly run `50278506105`, at `f4c80d06e7`, is red, and nobody has looked for a cause:

- **Miri, `nvs-stdlib` parts 3, 5, 8, 10, 16, 17 and 18 of 18.** The two logs read, 10 and 18, are
  Undefined Behavior: a class descriptor is retagged `SharedReadOnly` through a tag that is gone from
  the borrow stack. The places are `crates/nvs-runtime/src/object.rs:2731`
  (`a_class_reaches_its_private_member_on_an_instance_of_a_subclass`) and
  `crates/nvs-stdlib/src/json.rs:4231` (`secret_spans_names_each_value_a_secret_property_takes`). The
  other five logs are unread.
- **Linux, `cold_memory`.** `a_long_idle_after_many_programs_leaves_the_rest_of_a_few` grows about
  38,960 bytes on x86_64 and aarch64. `the_first_connection_and_job_leave_nothing_at_the_long_idle`
  grows 40,500 bytes on x86_64.
- **macOS.** `a_cancelled_or_limited_request_grows_nothing` grows 2,276 bytes on the cancelled request,
  rising over the readings. `nvs-lsp`'s
  `a_settle_republishes_only_the_open_documents_whose_diagnostics_changed` gets one publish too many.
- **The job `proofs / linux-x86_64`**, whose log is unread.

The push run after it, `50432111862` at `641b2dbf26`, is red in more jobs, and no log of it is read:
Miri parts 2, 3, 5, 7, 8, 10, 12, 16, 17 and 18, both cost guards (Linux and macOS), the tests on both
Linux runners, and `proofs / linux-x86_64`.

`release-backlog` also left two reds that came once and have no cause. They are in `### Backlog`.

## Standing decisions

**Miri first.** Undefined Behavior in the runtime is a security question, and one cause may explain
all seven parts.

**A red is fixed at its cause, and a bound is never the fix.** An investigation that does not find its
cause in one session writes what it measured and ruled out into `### Backlog`.

**Lanes.** Stages 1 and 2 touch disjoint files. The unread logs go to `reader` subagents, one per job.

**What this machine cannot show.** There is no macOS here, so a macOS fix is proved by a count that
holds on Linux in WSL, and the next nightly confirms it.

## Stages

### 1. Miri reports no Undefined Behavior in nvs-stdlib

**Split:** one `reader` subagent per unread Miri log.

- [x] Read the logs of parts 3, 5, 8, 16 and 17, and group the seven reds by cause.
- [x] `crates/nvs-runtime/src/object.rs:2731`: the descriptor's pointer keeps its provenance, and the
  fix holds for every place in the group.
- [x] Each test that was red is green under Miri by name, with the flags of
  `.github/workflows/ci.yml:1640`.

### 2. the memory, language server and proofs reds have a found cause and a fix

- [ ] `crates/nvs-cli/tests/cold_memory.rs`: the two tests are green in WSL with `bun nv linux-test`.
- [ ] `crates/nvs-cli/tests/zero_growth.rs`: the cancelled request's growth has a found cause and a fix.
- [x] `nvs-lsp`'s settle test: the publish too many has a found cause and a fix.
- [ ] The log of `proofs / linux-x86_64` is read, and what it names is fixed.

### 3. the goal is verified once, and every failure is fixed

- [ ] The newcomer review of every changed text, so `bun nv site --check review` is green.
- [ ] Run the check the pack names for this stage. At a full gate it is `looper verify`, and at a close a build and this goal's tests, by name.
- [ ] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test. Then run it once more, and it is green.

## Handoff

### State

Stage 1 is done. All seven Miri reds had one cause: `ClassTable::desc` and `define_layout` made the
descriptor's pointer through a `&ClassDesc`, and the next setter ended it. Both use `Arc::as_ptr`. The
eight red tests are green by name under Miri in WSL, beside a new `nvs-runtime` test.

In stage 2, `nvs-lsp`'s settle test has its fix: `references` settled only the files that use its name,
so the settle of the opens came after it. It is green here, and only the next nightly shows macOS.

The tests past Miri's five-minute stop on CI have smaller inputs under Miri, and they and every `zip`
test are green there. The slowest of them, `xml`'s deep lookup, took 68 s here beside five others.
`the_encoder_peaks_...` in `compress.rs` is ignored under Miri, because its 4 MiB has no smaller size.

Two fixes build and are not proved by a run:

- **`release_soak`, the cost guards' red on Linux and macOS.** A zip download has its write time in it,
  and both sends of the pair fell in one tick. The second pass now starts `CLOCK_STEP` after the first.
  The release build was stopped before the test ran.
- **`proofs / linux-x86_64` in run `50278506105`.** `site --check shots` got a 401 on 14 viewer shots,
  because `nvs serve` prints the loopback link without its token since `3fc07dd450`.
  `tools/nv/lib/shoot.ts`'s `viewerLink` reads the link from `nvs debug link`, and `nv viewer --demo`
  uses it too. Only `tsc` ran.

The two reds of run `50262283050`: macOS is the HTTP client step in `### Backlog`. Windows is
`start_cost`'s cold code call, 4.00 over 4. That run predates `4e44743ab8`, which set the bound the
test has now, and the test is green on Windows in both later runs. It needs nothing.

### Next

1. Run the two unproved fixes. `cargo test --release -p nvs-cli --test release_soak -- --ignored`;
   `bun nv site --check shots --nvs target/debug/nvs.exe`, alone, since its waits are sensitive to load.
2. `crates/nvs-cli/tests/cold_memory.rs:1300` and `:1336`, with `bun nv linux-test --test cold_memory`.
   No run here reproduced them yet. On Linux each grows once by about 40 KB: 38,956 and 40,500 bytes.
   `zero_growth`'s `every_reload_kind_grows_nothing` (`crates/nvs-cli/tests/zero_growth.rs:710`) steps
   39,844 bytes once on aarch64, in run `50432111862`. One late first-use allocation may explain all
   three, which is a guess. A build with `nvs-cli`'s `blocks` feature and `Served::report` names the site.
3. `crates/nvs-cli/tests/zero_growth.rs:661`, the cancelled request. It has no found cause: 2,276 bytes
   on macOS, rising over the readings, 2,276 on Linux aarch64, and 200,490 in one step on x86_64.

`proofs / linux-x86_64` in run `50432111862` ended on a connection to GitHub that timed out.

### Backlog

- **The registry test's 30 s reply has no found cause, and did not come back.**
  `an_advisory_confirmed_with_a_passkey_is_in_the_feed_at_once` passed `BOUND` once, during a
  whole-tree verify, at `crates/nvs-cli/tests/registry_build.rs:1346`, which any browser request of
  the test reaches. `BOUND` is still 30 s. 80 runs with `bun nv copies` and 30 beside the test step of
  `bun nv verify --fast` were green. The slowest request beside verify was `POST /api/tokens`, 2,101 ms.
  - Of one child process, the creation took at most 58 ms, the wait for a pool thread 40 ms and the
    task's resume 308 ms. The time is in the child: one `nvs registry log append` took 1,382 ms from
    its start to its `main`, and then ran 5 ms. Why a start takes that long was not measured.
  - Ruled out: the write lock (72 ms at most), the webhooks (no row), the scheduled scripts (compiled
    on the blocking pool), and a child that keeps another child's pipe open on Windows. `std` makes the
    pipe ends, starts the child and closes them under one lock.
  - If it comes back, time the same parts in that run: a child's creation, its `main`, its exit and
    the resume.
- **macOS: `zero_growth`'s `every_request_kind_grows_nothing` stepped 3,283 bytes once** on the HTTP
  client kind, readings `[2024326, 2024326, 2024326, 2024326, 2027609]`
  (`crates/nvs-cli/tests/zero_growth.rs:522`, run `50262283050`). Four equal readings and then one step
  is a single event, not a trend. The peer answers `Connection: close`, so the pool keeps nothing, and
  `crates/nvs-stdlib/src/http/` makes nothing on first use. It did not recur in run `50278506105`. If it
  does, take a `blocks` build's report on macOS (`Served::report`), which names the thread and site
  that grew.
