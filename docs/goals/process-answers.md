---
looper: 1
title: "a test answers the commands a program runs, and reads which ones it ran"
summary: "Reached when Core\\Process reads a scripted-process table under a test, Core\\Test::answerProcess and Core\\Test::sentCli ship with their feature proofs, and the gap record they close is deleted."
context: [crates/nvs-runtime/src/ctx/answers.rs, crates/nvs-stdlib/src/process.rs, crates/nvs-stdlib/src/test.rs, docs/rules/testing/an-outbound-call-is-answered-from-a-table.md]
stages:
  - id: 1
    title: "a test answers a command, and reads the commands the program ran"
    status: done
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

**The process rows have a switch of their own** (`AnswerTable::is_process_armed`). An HTTP row
does not stop a real command, and a process row does not take the test off the network. One switch
would fail every real command a test that answers one HTTP call runs, such as a `git` its fixture
needs. The rule's Declined list holds this.

**A bare name is judged without a `PATH` lookup** (`nvs_runtime::capability::exec_judged`). An
answered command need not be installed on the runner, so a bare name is judged by whether the
grant allows any program, the question `exec_with` asks of it before its lookup. Answered calls run
only in a test or a CLI program, which allow every program by default.

**The rows and `sentCli` live in `crates/nvs-stdlib/src/test/commands.rs`**, beside `records.rs`,
because `test.rs` is over 9,000 lines. The two rows are in `test.rs`'s `CLASS`, and the module's
`address` is chained in `lib.rs` and in `every_row_names_a_symbol_this_module_claims`.

**An answered `spawn` is a `HeldChild` with no process** (`HeldChild::from_answer`,
`nvs_runtime::AnsweredChild`). It keeps the row's two outputs as cursors and the exit code as a
number, because an `ExitStatus` cannot be built portably. Each `Handle` member checks it before a
pipe: reads take `CHUNK`-sized pieces, `writeStdin` discards, `wait` returns the code and what no
read took. It has no deadline and opens no trace event, as an answered `run` files none.

**The DAP hang record moved to `macos-heap-at-rest`**, now the chain's last goal, whose full gate is
the push that record waits for.

**Lanes:** the stages share `test.rs` and run in order.

## Stages

### 1. a test answers a command, and reads the commands the program ran

**Does:** the table, the two members and `Core\Process` reading the table.

- [x] `AnswerTable` gains process rows and a sent-command list (`crates/nvs-runtime/src/ctx/answers.rs:105`).
- [x] `Core\Test::answerProcess` and `Core\Test::sentCli` rows and symbols, beside `answerHttp` and
  `sentHttp` (`crates/nvs-stdlib/src/test.rs:925`, `:957`). Each symbol goes into the module's
  `address` match too (playbook).
- [x] `Core\Process::run` and `spawn` answer from the table under a test
  (`crates/nvs-stdlib/src/process.rs:925`, `:1431`), and `process.rs`'s module doc says so.
  - [x] `run` answers from the table after `exec_judged`, and the module doc says so.
  - [x] `HeldChild` (`crates/nvs-runtime/src/ctx/held.rs:222`) holds an answered child: its two
    outputs, its exit code, and a stdin that keeps nothing.
  - [x] `spawn` builds one from the row and records the command; every `Handle` member reads it.
  - [x] The `spawn` throw and its line in the conformance case and the rule are replaced.
- [x] Rust tests in `answers.rs` for the row match, and one `.nvst` case for each member.
- [x] The gap record is deleted (it names only `spawn` now).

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

## Handoff

### State

The sweep's nightly reds (run 49004866603) are stale. The newest push run, 49065972455, has one red
job, `test / macos-aarch64 (tests)`, which `macos-heap-at-rest` owns.

Stage 1 is done. `Core\Process::run` and `spawn` both answer from the table. An answered `spawn`
files `HeldChild::from_answer` (`crates/nvs-runtime/src/ctx/held.rs`), and every `Handle` member in
`crates/nvs-stdlib/src/process.rs` reads its `answered` field before a pipe. The rule, the module doc
and the conformance case say so, and the gap record is deleted. Build and clippy are green, and
`tests/conformance/core/test-answer-process-answers-run-and-an-unanswered-path-throws.nvst` passed,
run once by name with `target/debug/nvs test`.

Expected red at the gate: none known. A test that lists `Core\Test`'s members or the class roster by
count may need the two new members and `Core\Test\SentCommand`.

### Next

Stage 2: `bun nv proofs --owed --goal process-answers` lists what is owed. The reference cards are
written in `crates/nvs-stdlib/src/test/commands.rs`. The examples and `about.md` files go to one
writing subagent, modelled on `docs/examples/core/Test-SentMail/`. Then the `changes.json` entries.

### Backlog

Stage 3's close: `bun nv close --goal process-answers`.
