---
looper: 1
title: "the live heap at rest reads the same on macOS as on Linux and Windows"
summary: "Reached when the zero-growth, cold-memory and LSP zero-growth tests are green on macos-aarch64 in a push run, from a fixed cause, and the gap record is deleted."
context: [crates/nvs-cli/src/reload_endpoint.rs, crates/nvs-cli/tests/zero_growth.rs, crates/nvs-cli/tests/cold_memory.rs, crates/nvs-lsp/tests/lsp_zero_growth.rs]
stages:
  - id: 1
    title: "a macOS run says where the bytes at rest come from"
    status: open
    context: [crates/nvs-cli/src/reload_endpoint.rs, crates/nvs-cli/tests/zero_growth.rs]
  - id: 2
    title: "the cause is fixed, and the goal is verified once"
    status: open
    gate: true
checks:
  - id: owners
    stage: 2
    name: "no gap record names this goal"
    run: [bun, nv, owners, --closes, macos-heap-at-rest]
    timeout: 600
  - id: close
    stage: 2
    name: "the goal-end check is green: ci --check's checks of the tree's files, the owners and the goal's proofs"
    run: [bun, nv, close, --goal, macos-heap-at-rest]
    timeout: 900
---

# the live heap at rest reads the same on macOS as on Linux and Windows

## Why

`test / macos-aarch64` is the one red leg of push run 49065972455. The zero-growth tests
(`crates/nvs-cli/tests/zero_growth.rs:409`, `:542`), `cold_memory.rs:1170` and
`crates/nvs-lsp/tests/lsp_zero_growth.rs:388` read a live heap at rest a few hundred bytes off the
earlier rest. The figures change from run to run, and two are negative.
`data/gaps/nvs-cli/on-macos-the-live-heap-at-rest-moves-after-requests.json` records it.
`process-answers` found it in its sweep and moved it here, because a `Core\Process` goal does not fit it.

## Standing decisions

**The bound stays zero.** A test is never loosened to a tolerance on macOS. Either the reading is
wrong on macOS and is fixed, or a real leak is fixed (priority: security and request isolation, since
memory must stay attributable to a request).

**The first stage is a diagnostic, because nothing reproduces off macOS.** The loop has no macOS
machine, so the cause is read from a CI run on `macos-aarch64`, never guessed from Windows.

**The DAP hang record is this goal's to read at its gate** (moved from `process-answers`, because
this goal is now the chain's last and its full gate pushes).
`data/gaps/nvs-cli/a-dap-launch-of-a-broken-program-can-hang-on-windows.json` waits for a Windows CI
run of `crates/nvs-cli/tests/dap.rs`, whose waits are bounded, so a hang prints a `HANG:` report.
Once a push run ends: a `HANG:` report is read and the adapter fixed in `crates/nvs-cli/src/dap/`.
If every Windows leg is green, the waits stay bounded, and the record is struck as a stated bound in
`dap/mod.rs`'s prose: no hang reproduces, and a hang now fails in 120 s with the frames.

## Stages

### 1. a macOS run says where the bytes at rest come from

**Does:** a failing growth test prints, beside its figure, which threads were alive at each reading
and the live heap by allocation site, so one macOS CI run names the cause.

- [ ] The failing assertion's message names the threads alive at both readings.
- [ ] It names the allocation sites whose bytes differ between the two readings.
- [ ] A push run's `macos-aarch64` log is read, and the cause is written under `## Standing decisions`.

### 2. the cause is fixed, and the goal is verified once

- [ ] The cause stage 1 named is fixed in the code that makes it.
- [ ] Run the check the pack names for this stage. At a full gate it is `looper verify`, and at a close a build and this goal's tests, by name.
- [ ] A push run is green on `test / macos-aarch64`, and the gap record is deleted.
- [ ] The DAP hang record leaves as the standing decision says: fixed from its `HANG:` report, or
  struck in `crates/nvs-cli/src/dap/mod.rs:1`'s prose, and deleted.

## Handoff

### State

Written by `process-answers`' first session, which found the red in the nightly sweep. Nothing is built.

### Next

Stage 1, from `crates/nvs-cli/tests/zero_growth.rs:392` (`growth`) and
`crates/nvs-cli/src/reload_endpoint.rs:552` (the `heap 1` reply).

### Backlog
