---
looper: 1
title: "a test answers the commands a program runs, and reads which ones it ran"
summary: "Reached when Core\\Process reads a scripted-process table under a test, Core\\Test::answerProcess and Core\\Test::sentCli ship with their feature proofs, and the gap record they close is deleted."
context: [crates/nvs-runtime/src/ctx/answers.rs, crates/nvs-stdlib/src/process.rs, crates/nvs-stdlib/src/test.rs, docs/rules/testing/an-outbound-call-is-answered-from-a-table.md]
stages:
  - id: 1
    title: "a test answers a command, and reads the commands the program ran"
    status: open
    context: [crates/nvs-runtime/src/ctx/answers.rs, crates/nvs-stdlib/src/process.rs, crates/nvs-stdlib/src/test.rs]
  - id: 2
    title: "the two members have their feature proofs and reach the website"
    status: open
    context: [docs/examples/core/Test-SentMail, docs/examples/core/Test-SentRequest]
  - id: 3
    title: "the goal is verified once, and every failure is fixed"
    status: open
    gate: true
checks:
  - id: owners
    stage: 3
    name: "no gap record names this goal"
    run: [bun, nv, owners, --closes, process-answers]
    timeout: 600
  - id: proofs
    stage: 2
    name: "every feature the goal's work reached has its proofs"
    run: [bun, nv, proofs, --gate, --goal, process-answers]
    timeout: 1800
  - id: close
    stage: 3
    name: "the goal-end check is green: ci --check's checks of the tree's files, the owners and the goal's proofs"
    run: [bun, nv, close, --goal, process-answers]
    timeout: 900
---

# a test answers the commands a program runs, and reads which ones it ran

## Why

`Core\Process` starts a real child under `nvs test`. `AnswerTable`
(`crates/nvs-runtime/src/ctx/answers.rs:105`) answers HTTP and sockets only, so a test of a program
that runs a command needs the command installed and cannot read what was run.
`data/gaps/nvs-stdlib/a-test-cannot-read-the-commands-a-program-ran.json` records it. `open-gaps`
moved it here because it is a new `Core` API with its feature proofs, which is a goal's work.

## Standing decisions

**The table follows `answerHttp` exactly** (`rule:testing/an-outbound-call-is-answered-from-a-table`).
`Core\Test::answerProcess(string $path, {stdout?, stderr?, exitCode?})` adds a row, matched on the
path exactly. Once any row exists, `Core\Process::run` and `spawn` read the table before they reach
the `exec` door. A call with no row throws, as an unanswered HTTP call does, so a test never starts
a real child by accident. The `exec` capability is still checked first, so a test cannot reach a
path its program could not.

**`sentCli` returns `list<Core\Test\SentCommand>`**, oldest first, in the shape `sentHttp` gives:
`path()` and `argv()`. It is filled only while the table is armed, as `sentHttp` is.

**Cost:** one row per `answerProcess` call and one entry per command run, both freed when the test
ends, so O(the test), never O(requests served). A request and `nvs run` never arm the table, so
`Core\Process` pays one check of an empty table.

**The DAP hang record is this goal's to read at its gate** (moved from `open-gaps`).
`data/gaps/nvs-cli/a-dap-launch-of-a-broken-program-can-hang-on-windows.json` waits for a Windows CI
run of `crates/nvs-cli/tests/dap.rs`, whose waits are now bounded, so a hang prints a `HANG:` report.
Only a full gate pushes, and this goal is the chain's last, so its push is the first CI run with the
bounded waits. Once that run ends: a `HANG:` report is read and the adapter fixed in
`crates/nvs-cli/src/dap/`. If every Windows leg is green, the waits stay bounded, and the record is
struck as a stated bound in `dap/mod.rs`'s prose: no hang reproduces, and a hang now fails in 120 s
with the frames.

**Lanes:** the stages share `test.rs` and run in order.

## Stages

### 1. a test answers a command, and reads the commands the program ran

**Does:** the table, the two members and `Core\Process` reading the table.

- [ ] `AnswerTable` gains process rows and a sent-command list (`crates/nvs-runtime/src/ctx/answers.rs:105`).
- [ ] `Core\Test::answerProcess` and `Core\Test::sentCli` rows and symbols, beside `answerHttp` and
  `sentHttp` (`crates/nvs-stdlib/src/test.rs:925`, `:957`). Each symbol goes into the module's
  `address` match too (playbook).
- [ ] `Core\Process::run` and `spawn` answer from the table under a test
  (`crates/nvs-stdlib/src/process.rs:925`, `:1431`), and `process.rs`'s module doc says so.
- [ ] Rust tests in `answers.rs` for the row match, and one `.nvst` case for each member.
- [ ] The gap record is deleted.

### 2. the two members have their feature proofs and reach the website

**Does:** the proofs `bun nv proofs --owed --goal process-answers` names.

**Split:** the examples and `about.md` files go to one writing subagent once stage 1 has landed,
modelled on `docs/examples/core/Test-SentMail/`.

- [ ] The reference cards for both members (`crates/nvs-stdlib/src/test.rs:1721`).
- [ ] `about.md`, three examples, one bench and one attack for each feature the tool names.
- [ ] A `website/src/data/changes.json` entry: `new` `Core\Test::answerProcess` and `new`
  `Core\Test::sentCli`.
- [ ] `bun nv proofs --owed --goal process-answers` names nothing.

### 3. the goal is verified once, and every failure is fixed

- [ ] Run the check the pack names for this stage. At a full gate it is `looper verify`, and at a close a build and this goal's tests, by name.
- [ ] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test. Then run it once more, and it is green.
- [ ] Once the push's CI run ends, the DAP hang record leaves as the standing decision says: fixed
  from its `HANG:` report, or struck in `crates/nvs-cli/src/dap/mod.rs:1`'s prose, and deleted.

## Handoff

### State

Written by `open-gaps`' stage 3, which moved the gap record here. Nothing is built yet.

### Next

Stage 1, from `crates/nvs-runtime/src/ctx/answers.rs:105` and `crates/nvs-stdlib/src/test.rs:925`.

### Backlog
