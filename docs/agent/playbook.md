# Playbook — the traps this repository has actually sprung

Hard-won specifics: things that cost a real session real time, written down so the next one does not
pay again. A bullet is a *trap* — "this looks like it should work and does not, and here is what to do
instead" — in three sentences, ending with the `until: <kind> <arg>` trailer that says what retires it
([conventions.md](conventions.md) § *A playbook bullet*; the kinds are looper's `docs/goal-format.md`
§ *The playbook*, in looper's repository, and the kit's `tools/looper/src/goal/playbook.ts` parses
them). **It is not a changelog.** The session that hit the trap, the stage it was on and what it tried first
are `git log`'s to keep, and a bullet that carries them is charged to every session after it.

**One file per bullet.** The bullets are under [playbook/](playbook/), one directory per section and
one file per bullet, named for the words of its bold lead-in. Grep the directory for a bullet's
words to find it. A new trap is a new file and a retired one is a deleted file, so two sessions that
each add a bullet never edit the same file.

**Append, expire, never reword.** Add a bullet when a trap costs you time — `looper wrap`'s
`## playbook: <section>` is the one way in, and it refuses a bullet past 700 bytes or with no path in
backticks. Edit one when it stops being true. `looper playbook retire` deletes every bullet whose
condition holds, so a trap that dies with a flag, a file or a test declares that and leaves on its own. Never reword a
bullet to say the same thing differently: the churn is the cost this playbook exists to avoid.

**Scope.** A rule that binds every agent goes in [AGENTS.md](../../AGENTS.md). A settled rule lives in
the rulebook under [docs/rules/](../rules/), with its reasons and its Declined list. How a subsystem
works goes in that crate's own module doc comment. The *shape* of something you are about to write is
[conventions.md](conventions.md). What is left — the trap — is the playbook, and `looper orient` hands a
session the bullets it ranks highest for the live goal, and names how many more there are.

## Tooling
- **A `looper verify` that prints `joined verify job` may have joined a dead one.** In
  `security-claims-audited`'s stage 10, the job of a session that a full drive had killed was still the current
  one, so the call failed after three takeovers and tested nothing. Read `supervisor.log` under
  `.looper/verify/<job>/`, then start `looper verify` again: the dead job is recorded as ended by then. See
  `tools/looper/src/verify/shared.ts`.
- **A gate that ends with no `verify-test.log` may have met a full drive.** In `security-claims-audited`'s
  stage 10, `looper verify` failed with `ENOSPC` alone, because other projects build on `E:` too. Read the
  free space first. `bun nv disk --clean` keeps the newest two caches and the last two hours, so
  `--keep-incremental 1 --grace-hours 0` frees far more. See `docs/agent/commands.md` § *Disk*.
- **Miri does not run `nvs-runtime` or `nvs-stdlib` on Windows.** In `security-claims-audited`'s stage 10,
  three runs ended before the first test: an argument file `cargo-miri` does not take, a write of the test
  harness that the borrow model refuses, and the missing call `RtlDllShutdownInProgress`. Run it on Linux, or
  read the nightly's jobs `miri units`. See `.github/workflows/ci.yml`.
- **`bun nv suite <tree> --case <path>` runs the whole tree and does not narrow it.** It started all 4,619
  conformance cases for four of them. To run one case, use `target/debug/nvs.exe test <case.nvst>`, which takes under
  a second. See `tools/nv/cmd/suite.ts`.
- **A test that fails only on a CI runner is run under load before its cause is guessed.** In
  `outside-bytes-are-fuzzed` stage 5, a reload test passed 120 times on an idle WSL, and a fix made from
  reading the code changed nothing. Six copies at once on four cores (`taskset -c 0-3 xargs -P 6`) failed one run in
  ten. A temporary print in the check loop then named the cause in one run. See `crates/nvs-cli/src/watcher.rs`,
  `repeats`.
- **A seed of the program generator draws another program after any change to the generator.** In `generated-programs-agree` stage 2, each change to
  `crates/nvs-fuzz-checks/src/programs/` changed what every seed draws. Save the failing program's text
  before the generator changes, and reduce that text. See `crates/nvs-fuzz-checks/src/programs/mod.rs`.
- **A `--record-perf` figure of 0 ns is a floor taken under load, so check the machine before you read
  the code.** In `zip-writer` stage 6, `Writer::finish` recorded 0 ns. Timed by hand, it ran 47 ms
  above its 22 ms floor. The next sweep's floor read 239 ms while other sessions' cargo builds ran.
  The floor and the figure were timed in two blocks, so they saw different loads. `timeInTurns` now
  runs them in turns, and `--record-perf` measured with four cargo builds running. A bench that is
  still not above its floor is refused. See `tools/nv/proofs/perf.ts`, `timeInTurns`.
- **A new example or attack is tried with `target/debug/nvs.exe run`, not with `bun nv proofs
  --run`.** In `zip-writer` stage 6, the `heavy-run` guard refused `proofs --run` on paths and on
  `--goal`. `nvs run --request <case>.nvsr <case>.nvs` ran an attack in seconds, and `proofs --bless`
  writes each `.out` with the proof binary. See `tools/nv/cmd/proofs.ts`.
- **A new conformance case is run alone with the covws `nvs test <case>`, not with `bun nv suite
  --case`.** In `zip-writer` stage 4, `suite --case` ran all 4,494 cases of the tree for seven
  minutes, and its RED line named the two new cases without their output.
  `target/covws/<triple>/debug/nvs.exe test <case>...` printed each failure's stderr in seconds.
  Run the check once the case is green. See `tools/nv/cmd/suite.ts`.
- **A server's `stat` count above its bound is found by printing the round's three parts, not by
  reading code.** In `edit-served-in-200ms` stage 8, reading the passes guessed at the settle wait
  and the rewatch. A temporary print of the look's, the compile's and the compare's `stat` counts
  into `.agent-tmp/` (`observed.files`, the compile's `files`, `again` in `compile_claimed`)
  named the cause in one run at 1 copy: a settle-timed look checking every kept trace whole. The
  server's stderr is deleted with work-matrix's copy, so print to a file. See
  `crates/nvs-cli/src/script.rs`, `compile_claimed`.
- **A byte probe in a server's compile reads `process_live_bytes`, not `thread_live_bytes`.** In
  `edit-served-in-200ms` stage 5, a `thread_live_bytes` delta around `KeptLayouts::build` read 0
  in a `serve-mem` run, and the 16-copy run was taken twice. The compile runs detached, so its
  bytes are counted apart from the thread's. `process_live_bytes` read 10.8 MB. See
  `crates/nvs-runtime/src/budget.rs`, `detached_bytes`.
- **Find which commit moved a counted cost with `git bisect run` in a detached worktree, not by
  reading commit messages.** In `edit-served-in-200ms` stage 5, start_cost's cold code call was
  red on HEAD, and a handoff had called the nightly covered. Stage sessions run no start_cost, so
  63 commits had passed since its bound was set. A script under `.agent-tmp/` that builds, runs
  the one test and logs its count named two steps in about an hour. See
  `crates/nvs-cli/tests/start_cost.rs`, `CODE_ONE_WORKER`.
- **Find which recorded table costs allocations by switching one table off per run.** In
  `edit-served-in-200ms` stage 5, a temporary `option_env!("NVS_PROBE_OFF")` test in
  `nvs_hir::uses::record_read` gave each `Table`'s share in eight short runs. It found 2,750 of
  the 5,400 new allocations in the deprecation table's `Member` copies. `env::var` in that
  function allocates on every read and spoils the count. See `crates/nvs-hir/src/uses.rs`.
- **Bisect untimed step time with markers around whole regions in one run, not one guessed
  helper per run.** In `edit-served-in-200ms` stage 2, each `serve-mem --steps --linux` run costs
  a ten-minute release build in WSL, and three runs timed helpers that held under 1 ms each. One
  run with a marker before the front end, one between, and one around the back-end closure found
  the region at once. See `crates/nvs-cli/src/steps.rs`.
- **An environment variable set on Windows does not reach a `--linux` run, so the tool takes a
  flag for it.** In `edit-served-in-200ms` stage 1, `NOVIS_STEP_TIMES=1` had to reach the server
  inside WSL, and `lib/wsl-run.ts` forwards the arguments alone. `serve-mem --steps` sets it inside
  the run and prints each step's median from the server's log. See `tools/nv/cmd/serve-mem.ts`,
  `printStepShares`.
- **A raw HTTP client against the registry copy sends the host it connects to.** In
  `edit-served-in-200ms` stage 1, `serve-mem --served` waited 60 s for an edit that had swapped,
  because every answer was a `421` to `host: x`. Print the last answer's head when a wait runs out.
  See `tools/nv/cmd/serve-mem.ts`, `rawClient`.
- **When one command checks a file another already checked, print each file's key part in both
  processes before you read the graph.** In `one-key-set`'s stage 9, `nvs test .` after
  `nvs check` checked 86 of 87 files. One temporary `eprintln!` of `Front::new`'s features showed
  bits 63 in the folder test and bits 3 in the program, in two runs. A matrix ledger's figure can
  also predate the code, so take it again on a debug build. See `crates/nvs-lsp/src/records.rs`,
  `Front::new`.
- **A check that builds the release binary spends its timeout on the build after a Rust change.**
  In `work-matrix`'s DONE, `complete` timed out at 600 s, about 7.5 min of it a release build,
  and its matrix alone takes 129 s. Give such a check 1800 s. See `docs/goals/work-matrix.md`,
  check `complete`.
- **A growth step that comes once, at a later reading, is often a buffer a long-lived thread keeps
  from the first time it wins a race.** In `nightly-is-green` stage 2, a `cold_memory` test was green
  once in WSL and red 4 times in 60 runs, one process per run and four at once. The same 60 runs of a
  `--features nvs-cli/blocks` build with `NVS_BLOCKS_TRACE=all` named the buffer: the spare of
  `record::encode_with` on `nvs-revalidate`. Under the trace every run fails, so read the sites and
  not the totals. See `crates/nvs-cli/src/script.rs`, `CompileQuiet::pass`.
- **A boot that says it is ready before every core is seated gives a first scrape that misses a
  core.** In `work-matrix`'s gate, `serve_isolation`'s flood was red 6 of 6 under load, because
  `listening on` printed before any core existed. The boot now waits on `Share::wait_seated`. See
  `crates/nvs-cli/src/serve.rs`, `serve_on_worker`.
- **A tool that talks to `nvs lsp` writes `exit` only after `shutdown` is answered.** In
  `reach-follows-dispatch`'s close, `site --check snippets` wrote its whole session at once. The
  front kills its analysis process 2 s after `exit`, so three snippets got no semantic tokens on a
  busy machine, and were green alone. Send a session with `lspTalk(lspParts(...))`. See
  `tools/nv/lib/lsp.ts`.
- **A refactor across the stdlib owes the website and the perf ledger at its close, even when it
  moves no feature.** In `values-own-their-references`' close, `close` named 344 moved behaviour
  hashes, 690 stale stamps and 568 stale perf figures, and the handoff expected no red. Plan the
  close as a session of its own: `site --changes --unseen --why`, `site --stamp`, then one
  `--record-perf --only` run of about 45 minutes on the release binary. See `tools/nv/cmd/close.ts`.
- **A Windows `cargo test` while a WSL loop runs needs `-j 4`.** In `macos-heap-at-rest`'s stage 2,
  `cargo test --lib <name>` failed twice with "the paging file is too small" (os error 1455) while
  WSL held memory, and `bun nv linux-test --lib` over every crate was killed. With `-j 4` it built.
  See `docs/agent/commands.md` § *Verifying*.
- **A growth case that is red only on CI reproduces in WSL under CPU load.** In
  `macos-heap-at-rest`'s stage 2, `a_disk_change_grows_nothing` was green 25 of 25 in WSL, and red
  15 of 20 with 16 busy shell loops beside the test binary. A `blocks` build traced at a few sizes
  keeps that timing and names the sites. See `.agent-tmp/loop-disk.sh` and the goal's handoff.
- **A loop that counts a test's reds keeps each red's panic message.** In `macos-heap-at-rest`'s
  stage 2, a load loop grepped only `test result` lines and read 4 reds of 30 as growth. Each red
  took 65 s against 9 s, and the panic was a 60 s `wait_for` timeout: a lost disk change in the
  server. See `.agent-tmp/loop-watch.sh` and `crates/nvs-lsp/src/server.rs`, `moved_sources`.
- **A print in the language server changes what a zero-growth case reads at rest.** In
  `macos-heap-at-rest`'s stage 2, an `eprintln!` of the index at each rest moved the Windows
  disk-change figure from `+24` (1 in 12) to ±80..176 in most runs. Count with a test-only atomic
  read beside `at_rest`, never a print. See `crates/nvs-lsp/tests/lsp_zero_growth.rs`, `at_rest`.
- **Edit nothing while `bun nv ci --push` runs: its pre-push checks read the working tree.** In
  `macos-heap-at-rest`'s stage 2, a push ran 20 minutes and then refused, because a test edited
  meanwhile made a page stale and a new goal was missing from the roadmap. Commit first, then push.
  See `tools/nv/cmd/ci.ts`.
- **A Linux path passed to `bun nv linux-test` through `WSLENV` needs `MSYS_NO_PATHCONV=1
  MSYS2_ENV_CONV_EXCL='*'`.** In `macos-heap-at-rest`'s stage 2, Git Bash rewrote
  `NVS_BLOCKS_DIR=/var/tmp/x` to `C:/Program Files/Git/var/tmp/x`, and two traced runs failed with
  "the dump folder is writable". A traced run on Linux names the frames that Windows gives as
  `<unknown>`. See `tools/nv/cmd/linux-test.ts`.
- **A CI-only Miri error in Linux code reproduces on Windows with `cargo +nightly miri test
  --target x86_64-unknown-linux-gnu`** in a scratch crate under `.agent-tmp/` with its own
  `[workspace]` and a `[patch]` row to the vendored crate. In `macos-heap-at-rest`'s stage 2, 14
  Miri jobs failed on `parking_lot_core`'s futex arguments, and a 20-line test proved the fix in a
  minute. See `vendor/parking_lot_core/src/thread_parker/linux.rs`.
- **A CI step that runs several test binaries for their output passes `--no-fail-fast`, and
  builds each package it names on its own first.** In `macos-heap-at-rest`'s stage 1, a push run's
  diagnostic step printed nothing: `cold_memory` failed first, so `cargo test` never ran
  `zero_growth`, and `-p nvs-lsp` did not compile without `nvs-ext`'s `engine`. See
  `crates/nvs-lsp/Cargo.toml`, which names `engine` since commit `62de98f883`.
- **A `blocks` build under `RUST_BACKTRACE=1` hung at a failing test's own panic.** In
  `macos-heap-at-rest`'s stage 2, two push runs' language server diagnostics printed `running 2
  tests` and nothing for 38 minutes. The panic hook held `std`'s backtrace lock, and the tracer
  captured inside it. Reproduce a CI-only hang under CI's environment (`RUST_BACKTRACE=1`) with
  `bun nv linux-test` and `WSLENV`. See `crates/nvs-runtime/src/blocks.rs`, `allocated`.
- **Read a CI job's failure from its raw log, never from `gh run view --log` alone.** In
  `macos-heap-at-rest`'s stage 1, `gh run view --job <id> --log` ended mid-listing in three jobs,
  and a reader called it a silent process death. The raw log named the one failing test. Fetch it
  with `gh api --allow-escape-sequences repos/<owner>/<repo>/actions/jobs/<id>/logs`. See
  `.github/workflows/ci.yml`.
- **A blocks site on macOS has no module paths.** In `macos-heap-at-rest`'s stage 1, every site a
  push run printed was the allocator's own frames, because the filter skipped frames by path. See
  `crates/nvs-runtime/src/blocks.rs`, `own_frames`.
- **An integration test on Windows has no PDB, so its backtraces are `<unknown>`.** In
  `macos-heap-at-rest`'s stage 2, a traced `blocks` run named no frame on Windows until the test
  was rebuilt with `NVS_TEST_PDB=1`. See `tools/build/tests_without_pdb.rs`.
- **Run `bun nv close --goal <slug>` yourself before you write `DONE`.** In `process-answers`'
  stage 3, the session closed with a build, clippy and its tests, and `DONE` was refused. The
  close check had four reds: rustfmt, two stale renders, and the website's questions and roadmap.
  See `tools/nv/cmd/close.ts`.
- **Read the newest CI run's failed jobs before you read a sweep's nightly reds.** In
  `process-answers`' stage 1, the sweep named fourteen red jobs of a nightly run 125 commits behind
  HEAD. A newer push run had one red job, and the other thirteen were fixed already. See
  `.github/workflows/ci.yml`, and run `gh run list --limit 8` and `gh run view <id> --json jobs`.
- **A new `Core` symbol goes into its module's `address` match too, and one case run by
  `nvs test <file>` shows it before a suite does.** In `this-method`'s stage 2, a member whose
  symbol was only in its row built green, and then every program panicked at load: a seven-minute
  `bun nv suite` named 3618 red cases. See `crates/nvs-stdlib/src/lib.rs`, `entry_of`.
- **Give a gap record that no feature goal fits to `open-gaps`, never to the live goal.** In
  `db-time-and-schema`'s stage 7, fourteen parked records turned its close red on work outside it,
  and a goal for them had to be written then. See `docs/goals/open-gaps.md`.
- **When one more block of a shared name rests, count that name's blocks by trace in every dump,
  not only the one that grew.** In `db-time-and-schema`'s stage 7, the plan's copies of names
  varied 8 or 9 from rest to rest while the total stayed 51. Only at 52 did two records hold two
  copies of one name. See `crates/nvs-lsp/src/index.rs`, `share_posted`.
- **Set `NVS_TEST_PDB=1` before you read a backtrace from an integration test on Windows.** In
  `db-time-and-schema`'s stage 7, two sessions read `<unknown>` or nonsense frames from
  `NVS_BLOCKS_TRACE` dumps. Integration tests link with `/DEBUG:NONE`, and a stale `.pdb` beside
  the exe gave wrong frames. See `tools/build/tests_without_pdb.rs`.
- **Force the rare event order in a test before you load the machine to find it.** In
  `db-time-and-schema`'s stage 7, a red seen in 13 of 64 coverage copies reproduced every time in
  the plain debug build once the test wrote the empty file a split write passes through. See
  `crates/nvs-lsp/tests/lsp_zero_growth.rs`, `through_empty`.
- **Reproduce a red that only load shows with six copies of its test binary at once.** In
  `db-time-and-schema`'s stage 7, `a_disk_change_grows_nothing` was green 14 times beside other
  `cargo test` runs. Six copies at once turned it red about once in nine, and the block dumps of
  every copy showed the step in green runs too. See `crates/nvs-lsp/tests/lsp_zero_growth.rs`,
  `dump_blocks`.
- **Reproduce a verify-only red with verify's own binary, every test of it in the process.** In
  `db-time-and-schema`'s stage 7, the debug build of `lsp_zero_growth` was green 66 times in eight
  copies at once. The disk test alone was green 36 times. The `target/covws` build with all four
  tests failed 13 of 64. See `tools/nv/lib/covws.ts`, `covwsCargo`.
- **Find where a `stat` count comes from with `#[track_caller]` and one print, not by reading
  code.** In `edit-served-in-200ms`'s stage 2, a checkpoint said a watched round stats only the
  event's paths, and the record still counted 59 `stat`s for 21 files. A temporary
  `#[track_caller]` on `nvs_diagnostics::work::stat` and on `stamp_of`, with an `eprintln!` of
  `Location::caller()`, named the three passes in one run. Prove a narrowing with the count at
  two program sizes before you tick it. See `crates/nvs-diagnostics/src/work.rs`, `stat`.
- **Read a live-heap reading only between two passes of a background thread.** In
  `db-time-and-schema`'s stage 7, `nvs test --watch` read its heap while the revalidate thread
  hashed the watched files, and the watched-run test read -176 under load. See
  `crates/nvs-cli/src/script.rs`, `Watch::between_passes`.
- **When a test is red under verify and green in a shell, rerun it with `NVS_FOOTPRINT_LOG` set
  before you blame load.** In `db-time-and-schema`'s stage 7, `start_cost` was red at two gates and
  green four times in a shell, under load too. Verify's recorder sets the footprint log for every
  test binary (`tools/nv/select/record.ts`, `env`), and the log's writes reached `nvs`'s counts. See
  `crates/nvs-runtime/src/budget.rs`, `keep_footprint_outside`.
- **A server a test runs in its own process installs the footprint bracket itself, because no `nvs`
  `main` did.** In `db-time-and-schema`'s stage 7, `cold_memory`'s long idle read 68 bytes above its
  baseline under the log. Its `Editor` serves the language server in the test, so each log line
  was counted as heap. See `crates/nvs-lsp/src/server.rs`, `serve_generation`.
- **A test that counts allocations on a core holds every lock its binary's clock-moving tests
  take.** In `db-time-and-schema`'s stage 7, an `nvs-host` lib test counted 1013 allocations in one
  batch instead of 1000, beside the other lib tests only. A quiet test's `skip_idle_time` made its
  parked core rest. See `crates/nvs-host/src/quiet.rs`, `IDLE_CLOCK`.
- **Give `--record-perf` one `--group` per class, and run it on an idle machine.** In
  `db-time-and-schema`'s stage 6, `--group 'Core\Db'` recorded only the `Core\Db` class's own
  members, and 180 figures of its classes stayed stale. A run beside four subagents' builds measured
  nothing, because its calibration failed. `--owed --goal <slug>` gives the class list, and
  `--record-perf --id <feature>` records one bench in minutes. See `tools/nv/cmd/proofs.ts`.
- **Read a red acceptance check's log for its first `FAILED` line, not for the test it names.**
  In `lean-front-end`'s close, three checks that name single tests run the whole `cargo test
  --lib`. One stale size pin in `nvs-types` stopped cargo before their crates ran, so all three
  were red. `grep -n FAILED` on the log names it at once. See
  `crates/nvs-types/src/expr_table.rs`, `an_empty_table_keeps_its_rare_fields_in_no_box`.
- **Read `hyper`'s dispatcher before you blame the socket for a cut response's lost tail.**
  In `lean-front-end`'s stage 9, a soak answer lost its last event about once in 76,000
  rounds. `poll_write` in `hyper`'s `proto/h1/dispatch.rs` returns a body's error before
  `poll_flush`, so a chunk framed in the same loop never reaches the wire. See
  `crates/nvs-server/src/serve.rs`, `Answer::Streaming::stopped`.
- **Check a CI run's commit against HEAD before you fix a red item it names, because a later
  commit may have fixed it.** In `lean-front-end`'s stage 9, the handoff listed the yanked
  crate and the request-gate test as red. `git log <run's sha>..HEAD -- <file>` showed both
  fixed after the nightly's commit. `gh run view <id> --json headSha` gives the sha. See
  `docs/goals/lean-front-end.md`, `## Handoff`.
- **Find a resting heap's step by diffing two block dumps' size counts, not their
  addresses.** In `lean-front-end`'s stage 9, an address diff of two rests listed hundreds of
  blocks that only moved. Counting blocks per size in each dump named the four new ones in
  one command, and tracing those sizes named their owner. See
  `crates/nvs-lsp/tests/lsp_zero_growth.rs`, `dump_blocks`.
- **Bisect a red count test with `git bisect run` limited to the crates it reads, before
  you guess at a cause.** In `lean-front-end`'s stage 9, four `nvs-lsp` `incremental`
  failures had three suspects in the handoff. `git bisect start HEAD <last green> --
  crates/nvs-lsp crates/nvs-types crates/nvs-hir crates/nvs-syntax` with a script that
  runs one test by name found each first bad commit in 8 steps, about 30 minutes, in the
  background. Match `^test <name> \.\.\. (ok|FAILED)` without `-q`. See
  `.agent-tmp/bisect.sh`.

- **Take a traced block dump under WSL, because a Windows test binary's frames do not
  resolve.** In `lean-front-end`'s stage 9, a `cold_memory` dump at each rest named the
  32-byte blocks that swing, and every frame of their traces read `<unknown>`. Run the test
  with `bun nv linux-test`, passing `NVS_BLOCKS_TRACE` through `WSLENV`. See
  `crates/nvs-runtime/src/blocks.rs`, `dump`.
- **Read a profile run's own warnings before you trust its ranking, because a data folder it
  cannot use changes the path the run takes.** In `lean-front-end`'s stage 9, every
  `start-cost --profile` ran `nvs` with its data folder under `/mnt`, which it refuses, so the
  check kept and cloned each output, which the tests never do. The new profile ranked the
  record writes the old ones never showed. See `.agent-tmp/start-cost/large-profile/valgrind.log`
  and `tools/nv/cmd/start-cost.ts`, `PROFILE_DATA_DIR`.
- **Judge a change of under 200 allocations to the large check by three runs of each build,
  because the count moves between runs.** In `lean-front-end`'s stage 9, one build of the
  check counted 320,470 to 320,640 allocations on `large_program`, so a first run looked
  like a rise of 68. Run `cargo test --test start_cost
  a_whole_program_check_on_a_large_program_stays_within_its_counted_work -- --nocapture`
  three times, with `git stash` for the build before. See
  `crates/nvs-cli/tests/start_cost.rs`, `CHECK`.
- **Expect a peak site from the registry tree's profile to move `large_program`'s peak
  little, and probe `large_program` before a slice is planned around it.** In
  `lean-front-end`'s stage 9, the registry's `code refs` profile ranked the index file's save
  first at 15.5% of the peak. Writing the body once moved `large_program`'s one-worker peak
  from 72.62 to 71.03 bytes per source byte, not the quarter the profile suggested. See
  `crates/nvs-lsp/src/disk_index.rs`, `encode`.
- **Find what one index worker holds with probes of its own thread's heap, not a profile.**
  In `lean-front-end`'s stage 9, `eprintln!` of `nvs_runtime::budget::thread_live_bytes()`
  around `analyse_part`'s steps showed in one build that `Surfaces::new` was 2.25 MB of
  each part's 7 MB. A DHAT run of the 100-copy tree takes far longer. Python that edits a
  tree file must write bytes or pass `newline=''`, because text mode on Windows writes CRLF.
  See `crates/nvs-runtime/src/budget.rs`, `thread_live_bytes`.
- **Judge a change to the every-core peak by three runs of the workers test on each build,
  not by one.** In `lean-front-end`'s stage 9, one run measured 1.20 times and the next 1.31
  on the same build. Three runs before and after a change each gave the same figure to 0.01,
  1.52 and 1.36. Run `cargo test --test start_cost
  a_cold_index_peak_does_not_grow_with_its_workers -- --ignored --nocapture` with
  `git stash` for the build before. See `crates/nvs-cli/tests/start_cost.rs`,
  `CODE_EVERY_CORE`.
- **Count a part's fixed cost once per worker, because the index splits a graph by the pool's
  size.** In `lean-front-end`'s stage 9, a cold `code refs` on `large_program` ran 4 parts at
  one worker and 15 parts of 29 files at every core. Each part rebuilt about 0.13 MB of
  program-sized tables, so 14 extra copies were most of the every-core excess. A timeline of
  the process's live heap at each job's start and end showed it in one run. See
  `crates/nvs-lsp/src/index.rs`, `PART_FILES`.
- **Run the workers test before a slice that changes the index, and trust its printed ratio,
  not one a handoff gives.** In `lean-front-end`'s stage 9, a handoff said 1.14 to 1.17
  times, its own figures gave 1.33, and the test failed at 1.35 on the build the session
  started from. Run `cargo test --test start_cost
  a_cold_index_peak_does_not_grow_with_its_workers -- --nocapture` three times. See
  `crates/nvs-cli/tests/start_cost.rs`, `CODE_EVERY_CORE`.
- **Set the every-core bound from a run of the whole `start_cost` file, not from a case run
  alone.** In `lean-front-end`'s stage 9, `code refs` at every core measured 81.82 bytes per
  source byte alone and 91.4 to 93.4 beside the file's other cases, so a bound of 90 failed.
  Run `cargo test --test start_cost -- --nocapture` twice and take the higher figure. See
  `crates/nvs-cli/tests/start_cost.rs`, `CODE_EVERY_CORE`.
- **Print `size_of` of each value a per-file map keeps, because an empty bucket costs as
  much as a full one.** In `lean-front-end`'s stage 9, the check cache's map kept a 2,784-byte
  `FileOutput` inline, so 128 files grew it to 0.71 MB per worker. Boxing the value cut the
  check's peak by 10%. See `crates/nvs-types/src/partial.rs`, `CheckCache::outputs`.
- **Probe which fields a real tree writes before you box a struct's "rare" fields.** In
  `lean-front-end`'s stage 9, the first split of `ExprTypeTable` boxed `ctor_accesses`,
  which every class writes, so the box was made in every file and the check rose by 530
  allocations. An `eprintln!` of each non-empty field at the merge, over one `nvs check` of
  the 100-copy tree, named the three to keep inline. See
  `crates/nvs-types/src/expr_table.rs`, `Rare`.
- **After a change to the type check, run both large-program count cases, because the index's
  workers run the check too.** In `lean-front-end`'s stage 9, two map reservations measured
  on the check alone raised a cold `code refs` at every core from 160 to 284 bytes per source
  byte, over its bound, and the next session found `main` red. One went through
  `SignatureTable::entry`, which copies a shared class signature into each worker. Run
  `cargo test --test start_cost on_a_large_program_stays_within_its_counted_work`. See
  `crates/nvs-cli/tests/start_cost.rs`, `CODE_EVERY_CORE`.
- **Run `cargo build` before counting with `target/debug/nvs`, because `cargo clippy` checks
  the tree and leaves the binary as it was.** In `lean-front-end`'s stage 9, a count taken
  after clippy alone came from an older binary, and a commit message carried its figure. For a
  site `large_program` does not reach, count a cold debug `check public/index.nvs` in
  `apps/registry` with a fresh `--data` folder: that count is exact from run to run. See
  `tools/nv/cmd/start-cost.ts`, `CODE_COMMANDS`.
- **A profile site named `Box<…>` or `…::to_vec` is often a derived `Clone`, so walk
  `start-cost --callers` up until the first frame outside the cloned type.** In
  `lean-front-end`'s stage 9, `Box<Expr>` (3.7% of blocks) looked like the parser's boxes. Five
  `--callers` steps up through `ExprKind`, `Block`, `FnBody` and `FnExpr` clones named
  `lower_anon_fn_expr`, which copied every anonymous function's tree. See
  `tools/nv/cmd/start-cost.ts`, `--callers`.
- **Run the AST size test before counting a slice that unboxes a field of `ExprKind`, because
  an inline field can widen every `Expr`.** In `lean-front-end`'s stage 9, a 16-byte
  `ClassTarget` in place of an 8-byte box grew `Expr` from 96 to 104 bytes. Making
  `StaticCall`'s `type_args` a `Box<[Type]>` won the 8 bytes back. See
  `crates/nvs-syntax/src/ast.rs`, `an_expression_and_a_statement_cost_a_bounded_number_of_bytes`.
- **When a WSL command says the distro `novis-test` did not start, start it once with
  `wsl.exe -d novis-test -- echo up` before `bun nv wsl --reset`.** In `lean-front-end`'s
  stage 9, `start-cost --profile` failed this way on a distro that was only stopped. The same
  call then started it, and the profile ran. A reset rebuilds the distro, which costs far more.
  See `tools/nv/cmd/start-cost.ts`, `wslRegistry`.
- **Run `bun nv owners --closes <slug>` when a goal's first stage starts, because a gap can be
  handed to a goal with no word in its handoff.** In `request-query-and-mount-name`'s close,
  `owners` named a reactor gap in `nvs-host/src/net.rs` that a bare `docs(gaps)` commit had given
  the goal. Building it took a test and a fix in the close stage. Seen at the start, it is a slice
  of its own. See `tools/nv/cmd/owners.ts`, `--closes`.
- **Run `cargo fmt --all` before stamping a goal's website texts, because a whitespace-only rewrap
  moves the behaviour hash of every feature whose source it touches.** In `reflect-payload-values`'
  close, `close` named rustfmt red, and the fix staled six stamps and three `unseen` records that
  were green before it. Refresh them with `site --stamp KEY...` and `site --changes --unseen --why
  TEXT ID...`, and rerun `close`. See `tools/nv/cmd/site.ts`.
- **After a toolchain bump, run `bun nv disk --clean -n` and check it frees something.** The bump
  to 1.100.1 moved every cargo unit to `build/<pkg>/<hash>/`, and the sweep read only `deps/`, so it
  reported `0B` for three days while `target/` grew to 288G and the drive filled. A `0B` report
  beside a growing `target/` means the sweep no longer reads cargo's layout
  (`tools/nv/cmd/disk.ts`'s module doc).
- **Fix every reviewed card text before recording a class's perf, because one edit to its source
  stales every figure of the group.** In `case-options-and-retry-hints`' stage 4, a review fix to
  one shared option text in `str.rs` made all 15 search cards owe a new review. It would also have
  staled all 43 `Core\Str` figures. Record perf for the edited files last, and record the other
  groups while the readers run. A review can also push an `about.md` past 200 words, so run
  `proofs --gate` after each round. See `tools/nv/proofs/perf.ts`, the stale check.
- **A yanked crate is updated in every lockfile, not only the root's.** In `accept-fair-share`'s
  stage 4, `ci --check` named serde 1.0.229 in six more lockfiles after the root's fix:
  `extensions/{image,intl,pdf,spreadsheet}`, `fuzz` and `website/guides/highlight-extension`. Run
  `cargo update --manifest-path <dir>/Cargo.toml -p <crate>` in each, then `bun nv
  gen-attribution`. See `tools/nv/cmd/ci.ts`, the advisories step.
- **Build once after a yanked crate's patch update, because a patch release can break the crate
  that depends on it.** In `lean-front-end`'s stage 9, owned_ttf_parser 0.25.3 made a field
  private, and ab_glyph 0.2.32 failed inside `nvs-ext`'s build script, which builds the image
  extension for `wasm32-wasip2`. Update the dependent too (`cargo update -p ab_glyph`), in every
  lockfile that has it. See `crates/nvs-ext/build.rs`.
- **A change to what `nvs meta --json` prints moves the text hash of every `Novis\` package member,
  so their question lists go stale with no text changed.** In `editor-server-hardening`'s stage 4,
  `close` named 119 stale pages after `nvs meta --json` gained `params` and `returns`, and
  `--check` shows only some of them. Group them with `site --check questions`, confirm only package
  members moved, and restamp them in one `site --questions --stamp` call. A reworded `about.md` also
  moves its feature's help card, pages and questions, so rerun `close` after each such edit. See
  `tools/nv/cmd/site.ts`, `questionSources`.
- **A `changes.json` entry has one to three sentences, and one that names
  `tools:editor/the-vs-code-extension` for a change under `editors/vscode/src/` needs `security`,
  `highlight` or kind `faster`, because the feature's behaviour hash does not read those files.** In
  `editor-server-hardening`'s stage 3, `site --check changes` failed four entries for length, then
  named the extension "not moved since v0.0.7". Split an entry rather than join its sentences. See
  `tools/nv/lib/changes.ts`, `mayNameUnmoved`.
- **`proofs --record-perf --group 'Core\Queue'` measures the class's own members, not its nested
  classes, so name each nested class's group too.** In `mail-queue-hardening`'s stage 4, 32
  figures were stale and the run recorded 12. `Core\Queue\AttemptError`, `Id`, `JobStatus` and
  `Stats` each needed its own `--group`. The run also stops at calibration while another build
  uses the CPU, so check for `rustc` first. See `tools/nv/cmd/proofs.ts`, `--record-perf`.
- **A `--record-perf` run that shares the CPU with a build can finish and still record noise.** In
  `review-0-0-7-fixes`' close, a run beside another session's `cargo` calibrated at 230.8 ns per
  unit, not about 3 ns. It wrote `Core\Regex::match` at 1.78 ms and many members at `0.0`. Read the
  `unit =` line before committing. Discard a run with a large unit, and record again once
  `tasklist | grep rustc` is empty. See `tools/nv/proofs/perf.ts`, `calibrate`.
- **A normal `unit =` line does not prove a quiet run.** In `reflect-payload-values`' stage 3, a
  run beside another session's build calibrated at 3.8 ns and still wrote `Core\Reflect::forClass`
  7x slower, and others from 0.25x to 4.7x. Compare each new `ns_per_op` with the old one in `git
  diff data/perf/members.ndjson`, and rerun a scattered group with `--force` once the CPU is
  quiet. See `tools/nv/proofs/perf.ts`.
- **A `changes.json` `fixed` entry may name only a feature whose tests moved, so a fix proved by
  new Rust tests needs a `// covers:` marker on them first.** In `session-store-one-job`'s stage
  2, `site --check changes` named `Core\Session::setShortLived` and
  `Core\Db\Connection::runTransaction` "not moved since v0.0.7" although new tests proved both
  fixes. Mark the tests, never set `highlight` to pass. Also run `docker info` before
  `--record-perf` on `Core\Session`: its benches need Redis, and they are skipped without it.
  See `tools/nv/lib/changes.ts`, `mayNameUnmoved`.
- **Docker Desktop started from a Bash call dies when that call ends, so start it in the same
  background call as the run that needs it.** In `session-store-one-job`'s stage 2, a `Start-Process`
  launch hung in `starting` for 15 minutes, and `docker desktop restart` brought the engine up and
  lost it again when its call ended. One `run_in_background` call of `docker desktop start`, a
  `docker info` wait loop and `bun nv proofs --record-perf` recorded all 12 figures. See
  `tools/nv/proofs/run.ts`, `servicesFor`.
- **A `db-matrix` leg whose server image moved a major version fails `up --wait` until `bun nv
  db-matrix --down` drops the old container's data.** In `keyed-push-races`' stage 1, `postgres:19.0`
  refused the `18/docker` data an older container left, and the log said only "a service never
  became healthy". Run `--down` and then the legs in the same background call as `docker desktop
  start`. See `tests/db/compose.yaml`, the `postgres` service.
- **An LSan suppression matches by function name, so a leak CI reports with offsets only is not
  suppressed, and a local `nv deep --only asan` that symbolizes is green.** In
  `lsp-analysis-child`'s stage 1, CI's `asan` was red on 56 bytes at three runs while `deep` was
  green, because `tools/asan/lsan.supp` named the leaking test. Running the test binary under
  `/var/tmp/nvs-target-wsl-asan/x86_64-unknown-linux-gnu/debug/build/nvs-runtime/*/out/` in WSL
  with no `LSAN_OPTIONS` reproduced it at once. Fix the leak and drop the entry. See
  `tools/asan/lsan.supp`.
- **`nv close` does not run `nv names --check`, so a new method's name is first judged by
  `nv ci --check`.** In `mail-try-later`'s stage 10, close was green and `ci --check` named
  `JobStatus::maxAttempts`: `max` is allowed only as a whole method name. The rename then moved
  every text, perf record and question of the class. Run `NVS_BIN=target/debug/nvs.exe bun nv
  names --check` in the stage that adds a method. It judges methods, not options. See
  `tools/nv/cmd/names.ts`, `judge`.
- **`bun nv suite` names a red case but prints no diff, so run the suite's own binary on it to
  see one.** In `mail-try-later`'s stage 9, a red `answerMail` case passed every test under
  `nvs test`, and a session guessed at padding. Write the case's path to a list file under
  `.agent-tmp/` and run `target/covws/x86_64-pc-windows-msvc/debug/nvs.exe test --cases <list>
  tests/conformance`: the diff showed its `--EXPECTF--` summary still said `3 passed`. See
  `tools/nv/cmd/suite.ts`.
- **Git Bash rewrites an argument with two colons as a path list, and one that starts with `/` as
  a path under its install folder, so pass a `help:tools:` key or a page URL with
  `MSYS2_ARG_CONV_EXCL='*'`.** In `ignore-case`'s stage 6, `nv site --stamp
  help:tools:cli/nvs-check` said no roster feature has that card, and the batch stamped nothing.
  In its stage 7, `nv site --questions --stamp /tools/cli/` became `C:/Program Files/Git/tools/cli/`,
  and `test-folder-check`'s stage 3 hit it again, so that error now names the fix.
  Keys collected through a Python script also carried a `\r` until it wrote with `newline=''`.
  See `tools/nv/cmd/site.ts`, `stamp`.
- **`bun nv suite` takes only a tree directly under `tests/`, so a goal check never names a
  subfolder.** In `ignore-case`'s stage 5, the `forms` check ran `nv suite tests/conformance/forms/`
  and failed before any case ran, and `--case` with a folder ran the whole tree. Name the tree, and
  narrow it with `--case <file>` per case. See `tools/nv/cmd/suite.ts`, `TREE`.
- **A card edit in a file that holds Rust tests moves the behaviour hash of every feature those
  tests credit.** In `after-response-output`'s stage 3, a reworded `Core\Test::logs` card in
  `crates/nvs-stdlib/src/test/records.rs` made `site --check changes` name eight `Core\Test\SentMail`
  readers. Record them with `bun nv site --changes --unseen --why <text> <id>...`, rerun it after
  each later edit of that file, and restamp their texts. See `tools/nv/lib/texts.ts`, `behaviour`.
- **A shared helper put in a class's file stales the perf figure of every member of that class.**
  In `mail-queue-hardening`'s stage 3, a predicate moved into `crates/nvs-stdlib/src/str.rs` made
  `proofs --owed` name 76 `Core\Str` members for perf. Put a helper that several classes share in a
  module of its own, such as `crates/nvs-stdlib/src/printable.rs`. See
  `rule:testing/member-perf-ledger`, `impl_hash`.
- **A `serve-mem` step that lands in a different round each run is a timed event, so read
  which thread's CPU time moved before you bisect.** In `option-marks`'s refused DONE, a session
  began a bisect of `flat-reloads`' 60 MB step. The step was the registry's every-minute jobs'
  first compile on `nvs-worker-0`, at the first full minute, so its round depended on the start
  time. A bisect over a timed step proves nothing. Also, a worktree's longer path overflows the
  108-byte socket path, so `nvs reload` finds no server there. See `tools/nv/cmd/serve-mem.ts`,
  `firstScheduledRun`.
- **A memory test red only at the gate runs under the verify runner's environment, so run it
  with that environment first.** In `option-marks`'s stage 4, `cold_memory` read a fixed +5,034
  at three gates and never alone. The runner sets `NVS_FOOTPRINT_LOG` (`tools/nv/select/record.ts`,
  `env`), and the server's footprint recorder keeps every distinct line. One run with the variable
  set reproduced it. See `crates/nvs-cli/tests/cold_memory.rs`, `start_with_files`.
- **Before you trace an occasional rest-to-rest step, check that every core rested.** In
  `option-marks`'s stage 4, three sessions chased +336 and +365 that block dumps put on a core's
  `nvs-blocking` thread. The skip reply's `resting` count was `0/1`: the core's last turn of
  work landed as the clock moved, so its pool stayed. Tracing hid the race, and one `eprintln`
  of `resting` named it. See `crates/nvs-cli/tests/cold_memory.rs`, `unload`.
- **A probe run after a new `--copies` count or a new binary starts cold, whatever its flags
  say.** In `cold-memory-returns`'s session 27, a 4-copy run after a 16-copy one read
  `parsed=321` and was taken for warm. Read the `index work:` line of every run before you
  compare two. A warm start's resting private bytes rise toward the steady layout, and a cold
  start's fall toward it. See `tools/nv/cmd/lsp-start.ts`.
- **Read whether a language server run started warm or cold before you compare it.** In
  `cold-memory-returns`'s session 26, `rest-lsp` was green cold and red warm: a record decoded
  from the index file is exact, and an analysed one keeps its slack. The `index work:` line
  says `parsed=0` on a warm start. A `--blocks` build changes the binary's stamp, so its first
  run is cold, and the warm one is the second. See `tools/nv/cmd/lsp-start.ts`.
- **Check a sweep's red log's date before you fix what it names.** In `cold-memory-returns`'s
  session 22, the sweep named `lsp-heap-flat-over-runs` and `rest-lsp` red, from logs under
  `.looper/loops/main/checks/` written before the fixes landed. Both were green on the head. A
  `looper check --name` run writes its log to `.looper/checks/`. See `looper.toml`.
- **Split a resting private-memory drift by owner with one environment variable per run.** In
  `cold-memory-returns`'s session 22, `MALLOC_ARENA_MAX=1` left the drift, and
  `MIMALLOC_PURGE_DELAY=0` removed it. That named the owner in two runs. Run the measuring
  command in the WSL copy directly, because `--linux` passes no environment. See
  `tools/nv/lib/wsl-run.ts`.
- **A drift that `MIMALLOC_PURGE_DELAY=0` removes is a thread that never collects, so look at
  the threads a library starts.** In `cold-memory-returns`'s sessions 23 to 25, the owner was
  `notify`'s thread, not one of ours: a forced collect purges only its own heap's segments and
  abandoned ones. Ending that thread at the long idle fixed it in one run. See
  `crates/nvs-cli/src/watcher.rs`, `Events::renew`.
- **Before you trace a step of a live-heap figure, check that the figure is exact.** In
  `cold-memory-returns`, sessions chased a 1.8 MB swing of `rest-lsp`'s resting live heap. One
  `lsp-start --blocks 0` run showed the dumps flat to 23 bytes, while the rest line read the
  published gauges (`held_outside_cores`), stale by up to a step per running thread. The probe's
  odd and even bursts also walk different files, so the swing looked like history. Compare the
  rest line with a dump's total first. See `crates/nvs-lsp/src/counting.rs`.
- **Trace only the rare sizes of a step, and judge a traced run by its dumps.** In
  `cold-memory-returns`'s twelfth retry, tracing 4-, 24- and 96-byte blocks slowed every small
  allocation, and the step stopped showing (0 in 80). Tracing two or four sizes kept it. A
  traced block's backtrace counts in the live heap, so the test fails on every traced run, and
  only the diff of the two dumps is the figure. Loop the test binary in WSL until two dumps
  differ, net the blocks by size and thread, and group the traced ones by stack, not trace id.
  See `crates/nvs-runtime/src/blocks.rs`.
- **A rest that differs by timing can be a stale index, so print the digest of what each turn
  files.** In `cold-memory-returns`'s ninth retry, the 285 bytes were the rows of a text that
  was gone: one print of each filed record's rows digest in `SymbolIndex::merge` showed a turn
  that read the new text and filed the old rows. `#[track_caller]` prints on the queue
  functions also showed that nothing queued a whole entry, which the work counters had
  suggested. See `crates/nvs-lsp/src/parse_cache.rs`, `entry`.
- **An integration test on Windows has no PDB unless `NVS_TEST_PDB=1` is set.** In
  `cold-memory-returns`'s sixth and tenth retries, every frame of a traced block in an `nvs-lsp`
  test dump was `<unknown>`, and `CARGO_PROFILE_DEV_DEBUG` did not help: each `tests/*.rs`
  program links with `/DEBUG:NONE`. Set `NVS_TEST_PDB=1` for the traced build, and the frames
  resolve on Windows. See `tools/build/tests_without_pdb.rs`.
- **A step that a `blocks` build never shows is read with prints, and `wsl.exe` drops a `#`
  argument.** In `cold-memory-returns`'s seventh retry, the Linux disk case failed one run in
  three, and 0 in 58 under `--features blocks`, whose lock moves the timing. A scratch copy of
  the test printing each message and the reading at every rest showed the step at once. Pass
  trace ids to a script under `wsl.exe` without the `#`, which the joined command line reads as
  a comment. See `crates/nvs-lsp/tests/lsp_zero_growth.rs`.
- **A flaky rest is read by comparing the work counters of a failing and a passing process.**
  In `cold-memory-returns`'s eighth retry, the prints of every message were the same in both,
  but the index's `window/logMessage` counts after run 2 differed (`checked=18` against 16),
  which named a whole re-index at once. Prints on a hot path, such as each check, hid the
  failure (12 passes in 12). See `crates/nvs-lsp/src/index.rs`, `revalidate`.
- **Resting private memory that jumps between two states at one live heap is mimalloc's waiting
  purges.** In `cold-memory-returns`'s fourth retry, `rest-serve` rests jumped by 15 to 25 MB with
  the live heap flat to the byte. One run with `MIMALLOC_PURGE_DELAY=0` in the environment removed
  the jumps, which named the cause in 11 minutes. Hours of per-thread tracing had not. Try that
  run before you trace pages. See `crates/nvs-runtime/src/alloc.rs`, `return_freed_memory`.
- **A live-heap reading that changes once, by a different amount each time, is often a test that
  went on too early.** In `cold-memory-returns`'s third retry, `a_disk_change_grows_nothing` read
  -1336, -923 or +413 bytes. Printing each publish showed the wait took a late publish of the
  text before, because Windows reports one write as two events. Print what each wait took before
  you trace bytes, and wait for the state the step wrote. See `crates/nvs-lsp/tests/lsp_zero_growth.rs`.
- **`listening on` comes before `nvs serve`'s cores have started.** A test that reads every core
  right after it can find cores still starting, and the core count in the reply shows it (13 of
  16). See `crates/nvs-host/src/worker.rs`, `expect_serving_cores`.
- **A `blocks 1` dump moves the timing it measures.** In `cold-memory-returns`'s retry, a 266-byte
  step that failed on every plain run never showed with one dump at each of two rests. A dump at
  every rest, and one right after the first rest to arm `NVS_BLOCKS_TRACE`, showed it at once.
  The step was a periodic pass's first entry, so it was time that decided it, not the runs. See
  `crates/nvs-runtime/src/blocks.rs`.
- **A live-heap rest shorter than a periodic pass reads what that pass still holds.** In
  `cold-memory-returns`'s retry, `a_scheduled_job_grows_nothing` read 24619 bytes on every second
  reload. The mount rescan held the replaced tree until the watch thread's 2 s pass. Print the
  rest after each run: a reading that alternates is a hold, not a leak. Then shorten one periodic
  interval at a time to name the holder. See `crates/nvs-cli/src/reload.rs`.
- **A probe longer than the 2 h background limit dies with the call that started it.** In
  `cold-memory-returns` stage 8, `rest-lsp` started with `powershell Start-Process` ended with no
  output as soon as the starting call returned, because the harness ends the call's whole process
  tree. `Invoke-CimMethod -ClassName Win32_Process -MethodName Create` with a `cmd /c ... > file`
  command line starts it outside that tree, and a background `Wait-Process -Id <pid>` waits on it.
  See `tools/nv/cmd/lsp-start.ts`.
- **A live-heap step that matches one block's size can be many small blocks.** In
  `cold-memory-returns` stage 8, a 1312-byte step matched notify's table, and an hour's
  `--blocks 1312` run found no block of 1312 bytes. Its size list showed eleven blocks made by a
  first job's first use. Run `--blocks 0` first, then trace the sizes it lists. See
  `tools/nv/cmd/serve-mem.ts`.
- **A live-heap step a ten-burst probe finds once an hour is often found in seconds by a small
  test.** In `cold-memory-returns` stage 8, a test that ran 2 job programs, rested, ran 12 and
  rested read 2881 bytes in 2 s. A `cargo test --features blocks` run with `NVS_BLOCKS_DIR`
  set and two `blocks 1` lines named the owners, where hour-long `--blocks` probes had not.
  See `crates/nvs-cli/tests/cold_memory.rs`.
- **A live-heap step at rest on a large probe is often a core's first request, not a leak.** In
  `cold-memory-returns` stage 8, `rest-serve` stepped by about 10133 bytes at five bursts, each a
  core that served its first request late, and the step stopped once every core had served. Print
  the rest's live change in bytes and look for equal steps before you hunt per operation. Also,
  `rest-lsp` runs about 15 min per burst on the 16-copy tree, so ten bursts pass the 2 h
  background limit. See `tools/nv/cmd/serve-mem.ts`.
- **A request that takes many seconds after an unload is often a whole lowering, not a wait.**
  In `cold-memory-returns` stage 8, every `serve-mem` burst after the long idle took 18-30 s.
  The `program loaded` record named `checked 1, lowered 1281`: the front end read the store, and
  the lowering missed it because one file's edit moves the program part's key. Read that record's
  counts before timing anything. See `crates/nvs-cli/src/cache/per_file/record.rs`.
- **A lowering that reuses stored stubs can still end in a whole lowering, with no message.** In
  `cold-memory-returns` stage 8, the stored parts were found and linked, and the count still
  said every file was lowered. The code generator had no record for the stubs, so the compile
  failed and the caller lowered again in silence. A temporary print of `reused` beside the
  `Err(_) if stubs` branch found it in one run. See `crates/nvs-cli/src/script.rs`.
- **A thread a library starts keeps a block cache nobody releases.** In `cold-memory-returns`
  stage 8, notify's watcher thread cached 25 more blocks per burst, and the resting memory crept
  with it. A temporary hook that wrote each linked thread's name and cache count on `heap 1`
  found it in one run, where block dumps by address had not. Such a thread calls
  `budget::shut_pooled_blocks` from its callback. See `crates/nvs-cli/src/watcher.rs`.
- **A thread's frees after it released its block cache are stranded when it ends, unless the
  cache is shut.** In `cold-memory-returns` stage 8, each reload endpoint connection left about
  seven blocks for the process: the closure's captures and std's thread handle were freed after
  the release, into the cache again. A dump of every live block at two rests, diffed by address,
  found it in one run, where the live heap showed nothing. See `crates/nvs-runtime/src/alloc.rs`.
- **A zero-growth case that fails by turn order is found by a `blocks` diff of two rests, by size
  and then by trace.** In `lean-front-end`'s stage 9, `a_disk_change_grows_nothing` was thought
  to hide under a `blocks` build. In WSL it failed there too, and a diff of the second and third
  rests by size named four blocks. Traced, they were a marked file's text and the server's
  backlog. Count traced blocks by size and first project frames, never by address, because a
  re-analysis moves every address. See `crates/nvs-runtime/src/blocks.rs`.
- **A `blocks` backtrace in a Windows test binary names no frame.** In `cold-memory-returns`
  stage 8, `NVS_BLOCKS_TRACE` under `cargo test --features nvs-cli/blocks` printed `<unknown>`
  for every Novis frame, because a test binary under `target/debug/deps/` has no PDB. Diff the
  dumps by size first, which needs no symbols, and trace in a built `nvs` or in WSL. See
  `crates/nvs-runtime/src/blocks.rs`.
- **A traced `blocks` diff at a language server's rest needs a rest before the first round.**
  In `cold-memory-returns` stage 8, tracing starts at the first dump, and the long idle's
  `compact` makes the index's blocks again at new addresses. A diff by address found nothing,
  and the first round's blocks had no frames. One extra long idle before round 0, then a diff
  by size and frame, named the index's `reads` in one run. `bun nv linux-test` passes
  `NVS_BLOCKS_TRACE` only through `WSLENV`. See `crates/nvs-cli/tests/cold_memory.rs`.
- **Resident `other anonymous` memory on Linux at a 64 MB-aligned address is a glibc arena.**
  In `cold-memory-returns` stage 8, a 0.7 MB step looked like thread stacks and was two glibc
  arenas that SQLite's `malloc` used. `serve-mem --rest` prints each mapping that moved, and its
  address and size name the owner. See `tools/nv/cmd/serve-mem.ts`.
- **Memory held above a small live heap is often cached blocks pinning pages, not a thread that
  never collects.** In `cold-memory-returns` stage 8, mimalloc held 127 MB above a 3 MB live heap
  at rest. A temporary endpoint field that summed `mi_heap_visit_blocks(NULL, false, ..)`'s areas
  by block size showed 1757 small pages with 5.4 MB in use in one run. Novis's per-thread cache
  kept freed blocks that mimalloc counts as used. See `crates/nvs-runtime/src/budget.rs`.
- **A `500` with no body and no log record can be the request's memory limit, crossed by work the
  server did for it.** In `cold-memory-returns` stage 8, the first request after the long idle
  compiled the unloaded program on its core and was charged for it, so a large tree crossed the
  128 MB default. A small app never crosses it, so a test with a small limit passed either way. A
  `[limits] memory = "1G"` run named the cause in one try, and a unit test that arms a small limit
  and reads `Ctx::memory_used` around the call proves the fix. See `crates/nvs-cli/src/script.rs`.
- **A live-heap growth that comes in equal steps is often a new core's first request, not a
  leak.** In `cold-memory-returns` stage 8, every server kind grew by multiples of 9792 bytes: each
  run landed on a core no run had used, which made its read scratch, stacks and timers. A
  temporary allocation tracer found it in one run, once it captured a backtrace only for the size
  it chased; a backtrace on every allocation made one case run past ten minutes. See
  `crates/nvs-cli/tests/zero_growth.rs`.
- **A test of a core's first request compares against the rest after the start, not after one
  request.** In `cold-memory-returns` stage 8, a test that read the heap after a few requests one
  after another passed before the fix, because those requests had already reached both cores.
  The fix was found by printing each core thread's allocation sizes per request and diffing a
  core's first request against its second. See `crates/nvs-cli/tests/zero_growth.rs`.
- **A rest signal keyed on a clock value is answered by a stale reading when the clock does not
  move.** In `derive-gaps` stage 1, the zero-growth cases failed only on aarch64 and macOS:
  `idle 1 0` compared each core's published skip total against the new total, which a zero skip
  leaves equal, so a core that rested and then took a request read as resting. Key such a wait on
  a counter every call raises. A test that sends the line while a request runs proves it. See
  `crates/nvs-host/src/worker.rs`, `skip_idle`.
- **A test that reads a debug-only module breaks the cost guards' release build, and a debug
  clippy never shows it.** In `derive-gaps` stage 1, a test read `nvs_host::counts`, which is
  `#[cfg(debug_assertions)]`, and every cost guard failed to compile. Put the read and its
  assertion under the same `cfg`. See `crates/nvs-cli/src/script.rs`.
- **An in-process live-heap reading counts the messages nobody read yet.** In
  `cold-memory-returns` stage 8, the language server's disk-change case grew by 14 KB, because the
  test's client stopped reading at the diagnostics it waited for and the progress notices behind
  them stayed in the in-memory channel. Drain the channel before each reading. Keep the tracer's
  backtraces unresolved until the dump, too: resolving each one at capture is what makes a run
  slow. See `crates/nvs-lsp/tests/lsp_zero_growth.rs`.
- **A probe that reads a program's output as it arrives must not also keep all of it.** In
  `cold-memory-returns` stage 3, `lsp-start --walk 100 --bursts 10` died after eight bursts and an
  hour: `runProc` kept every protocol byte in one string, Bun ran out of string room, and the server
  then blocked on its full pipe, which the hang watch reported. A caller with `onText` passes
  `keepStdout: false`. See `tools/nv/lib/proc.ts`.
- **A compile ladder finds quadratic work a unit test never shows.** In `autoload-features`, every
  test of `AutoloadMap` passed, and the first run of a ladder with 1024 folders grew with slope 1.8,
  because `add_up` compared every folder with every other one. A pass over "the few folders a
  program writes" is a ladder's first target. See `benches/scaling/compiler/autoload-lines.nvs`.
- **A handoff written by matching `### Backlog` can match prose that quotes it.** In
  `autoload-features`, *What stops it* says "goes to `### Backlog` with what blocked it", and one
  session's handoff edit landed there. The goal file then held its stages and handoff twice, and the
  pack showed the stale second handoff. `looper lint` passed it. Anchor a handoff edit on the
  `## Handoff` heading and the end of the file, and grep `^## Handoff` for one match after it. See
  `docs/agent/conventions.md`.
- **Git Bash rewrites a Linux path given to `wsl -e`.** `wsl -e rm -f /var/tmp/x` removed
  `C:/Program Files/Git/var/tmp/x` and said nothing, so a trace file kept its old lines and a run was
  read wrongly. Prefix the call with `MSYS_NO_PATHCONV=1`, as in
  `MSYS_NO_PATHCONV=1 wsl -e rm -f /var/tmp/nvs-mem-trace.txt`. See `tools/nv/lib/wsl-run.ts`.
- **A temporary trace edit that misses its anchor costs a whole measuring run.** In `editor-at-speed`
  stage 9, a scripted `str.replace` matched nothing in `server.rs`, the build still passed, and a
  45-minute walk logged none of the new figures. Make a trace edit with Edit, which fails on a miss,
  and check the first trace line before the run goes on. See `tools/nv/cmd/lsp-start.ts`.
- **A relinked `nvs` discards the language server's index file, so a warm start needs the same
  binary as the run before.** The build stamp is the executable's path, size and modification time
  (`nvs_config::cache::build_stamp`). In `one-change-graph` stage 11, every `lsp-start --linux` run
  relinked, because each sync wrote `.git/index`, and every "warm" start parsed all 486 files. Check
  that the run's cargo line built nothing before you read a warm figure. See `tools/nv/lib/wsl-run.ts`.
- **A commit made after a green `close` runs `close` again before `DONE`.** In
  `viewer-reaches-servers`, two VS Code fixes landed after `close` was green. One was not
  rustfmt's shape, and `cargo fmt` then made the extension's texts stale, so `close` was red at
  acceptance. See `tools/nv/cmd/close.ts`.
- **A `floor-debt` red names its atoms and keeps none of their output.** Run each one alone by
  name, and compare the run's window in `.looper/jobs/<id>/job.json` (`started`, ms) with `git log
  --format="%h %cI"`. In `viewer-reaches-servers`'s refused `DONE`, two commits landed during the
  79-minute run, and all three red atoms passed alone after it. See `tools/nv/cmd/debt.ts`.
- **Before you design a stage around a component, find it in the tree and check that a rule
  allows it.** `viewer-reaches-servers` designed `listen = "app"` around "the application's TLS
  accept". Stage 8 found that the application server ends no TLS, and
  `rule:http-server/two-deployments-and-nothing-a-proxy-owns` keeps it that way. The stage had to
  be redesigned at the proxy instead. `bun nv brief --where <keyword>` and one `Grep` for the type
  catch this before a rule cites it.
- **A goal that adds a `Core` class runs the workspace registry tests before `close`, because
  `close` does not.** `added_slot`, `capability`, `ext_world`, `taint_signatures`,
  `conformance_coverage`, `core_lib`'s tainted roster and `start_cost` hold every class. Only the
  chain's full gate runs them. In `outlook-messages` stage 9, three earlier goals' classes broke
  15 of them at once, and the OS scan reported its hits one per run. Run `cargo test --test
  capability --test ext_world --test taint_signatures --test conformance_coverage --test
  start_cost` once the class is registered. See `tools/nv/cmd/close.ts`.
- **A `changed` entry in `changes.json` needs a test with a `covers:` marker that changed.**
  `site --check changes` reads a feature's behaviour from its tests alone, and a test with no
  marker counts for no feature. In `html-attributes` stage 6, the `tel:` tests of `sanitize` and
  `Markdown::toHtml` existed but had no marker, so both entries were refused as "not moved". Add the
  marker to the test that pins the change. See `tools/nv/lib/texts.ts`.
- **On Windows, a `cargo build` that fails with `failed to remove file ... nvs.exe` (os error 5)
  means a running program holds that file.** Find it with PowerShell's `Get-CimInstance
  Win32_Process | Where-Object Name -eq "nvs.exe"`. It may be the user's own `bun nv viewer
  --demo`, so do not kill it. Windows allows renaming a running program's file, so move it under
  `.agent-tmp/` and build again. In `file-transfer` stage 12 this made `close` red. A tool that runs
  a built binary for a long time runs a copy instead. See `tools/nv/cmd/viewer.ts`.
- **In the loop, a session that reaches its goal writes `DONE` and leaves the goal file in place.**
  The driver runs the acceptance checks from that file, then deletes it and drops the slug from the
  chain in its own `chore(goals): <slug> is reached and retired` commit. In `test-only` stage 6, a
  handoff said "delete this goal file", and `looper lint` went red on the chain at once. Only a goal
  ended outside the loop deletes its own file. See `tools/looper/`.
- **A Python edit script under `.agent-tmp/` opens files with `newline=''`, or bytes.** On Windows,
  `open(p, 'w')` writes every line ending as CRLF, so the whole file changes. In
  `refactor-commands` stage 6, four Rust files came out CRLF, and git warned at the commit. A
  raw-string fixture in such a script also loses its `\\`. Prefer Edit, or `bun nv splice --patch`.
- **Before you chase a CI failure, check whether `main` fixed it after the run.** A sweep's
  failures name the run, and the run names its commit. In `mail-receive` stage 6, two of the
  nightly's three causes were fixed already. `git log <run-sha>..HEAD -- <the failing files>`
  finds that in one call, and `gh run view <id> --json headSha` gives the commit. See
  `tools/nv/cmd/affected.ts`.
- **A test that failed beside the others and passed alone is reproduced under a load you have
  checked is running.** Start the busy processes in the same shell call as the test, and count
  them with `tasklist` before it starts. In `viewer-reaches-servers` stage 11, a load started as a
  separate background call had not started in two of four runs, and those runs passed and
  looked like a fix. A load that runs reproduced both of the gate's two failures. See
  `tools/nv/cmd/verify.ts`, which names such a binary.
- **A stall of 3 to 4 seconds under CPU load on Windows is a thread below normal priority waiting
  for the starvation boost.** Windows always runs a ready thread of higher priority first, and
  boosts a starved one only after about four seconds. In `viewer-reaches-servers` stage 11, the
  code generator's `BELOW_NORMAL` threads made a compile take 3 to 4 s under load and 25 ms idle.
  Grep for `SetThreadPriority` before you profile locks. See `crates/nvs-codegen/src/pool.rs`.
- **`bun nv names --check` runs in `ci --check` and not in `close`, so a goal's new members meet
  it at the full gate.** In `mail-receive` stage 6, nine names from two goals broke the verb
  rule. Run `NVS_BIN=target/debug/nvs.exe bun nv names --check` when a stage adds a `Core` member. See
  `tools/nv/cmd/ci.ts`. A goal that designs a member checks its name against
  `tools/data/api-names.json`'s `effectVerbs` and `predicates` before the rules cite it. In
  `viewer-reaches-servers` stage 4, `captureIfArmed` was in a rule, a goal and the README as
  "passes the check", and a `bool` member must start with one of those words.
- **A helper added to a shared module makes every feature it serves owe its proofs again.** In
  `mail-receive` stage 6, one small `pub(crate) fn` in `crates/nvs-stdlib/src/time.rs` made
  `proofs --owed` name about 100 `Core\Time` features for `perf`. Put a helper in the module
  of the feature that needs it, and run `bun nv proofs --owed --goal <slug>` after the first
  edit. See `tools/nv/proofs/since.ts`.

- **Writing subagents that run `bun nv proofs --bless` or `--run` side by side pass `--nvs
  target/debug/nvs.exe`.** Without it, each call builds `--profile proof` first. In `mail-receive`
  stage 5, two of four proof agents waited on the build lock and were killed as a HANG. Name the
  flag in each brief. See `tools/nv/cmd/proofs.ts`.
- **While proof writers run on `target/debug/nvs.exe`, check a fix with `cargo clippy
  --all-targets`, and build only once they all end.** Clippy links no binary, and a `cargo build`
  replaces the `nvs.exe` they run, or fails on Windows while it runs. In `file-transfer` stage 10,
  the writers found five runtime faults mid-run. The session fixed them under clippy, built after
  the last writer ended, and re-ran every proof once. See `tools/nv/cmd/proofs.ts`.
- **`site --check apps` fails `apps/registry`'s backup tests locally once its `registry.sqlite`
  is large.** Its tests write accounts into the app's own database, which git ignores, so it grows
  with every local run. In `long-run-records` stage 3, at 113 MB, `aCopyOpensOnlyWithItsKey` and
  `aRestoreBringsBackEveryRelease` hit the `[limits] memory` ceiling after 40 s. CI starts without
  the file. Move it aside and rerun. See `apps/registry/src/BackupTest.nvs`.
- **`site --check stale` and `review` green do not make the website's checks green: a help-card
  edit also makes each page's search questions stale.** In `tls-client-block` stage 4, the close
  was red on 11 pages' questions and on a renamed block's page that had none. After a help or
  `about.md` edit, run `bun nv site --check questions` beside `stale`, and stamp each page with
  `MSYS_NO_PATHCONV=1 bun nv site --questions --stamp <url>` once its questions still fit. See
  `tools/nv/cmd/site.ts`.
- **A `help:` key's stale stamp also reads its feature's `about.md`, and an `about.md` over 200
  words fails `close`'s goal proofs, so finish every `about.md` edit before any stamp.** In
  `session-store-one-job`'s stage 3, a paragraph added to two session pages pushed them past 200
  words. The cut then made the `help:` stamps stale again, and `close` ran four times. Run `bun nv
  proofs --gate --goal <slug>` after the edit, then stamp the review, the stale keys, `nv render
  --website` and the questions, in that order. See `tools/nv/cmd/site.ts`.
- **Stamp the keys `site --review` printed before the build, not the list it prints after.** In
  `mail-complete` stage 9, the list read again after a `cargo build` had ten debug texts from
  another goal that the first list did not. Passed to `--review --stamp`, they were stamped
  unreviewed, and their `review-baseline.json` entries were removed. Save the key list once, at the review, and
  stamp only that list. See `tools/nv/cmd/site.ts`.
- **A newcomer review that adds definitions can push an `about.md` past its 200 words.** In
  `mail-receive` stage 5, seven files grew to 204 to 235 words. `proofs --owed` then named
  `about`, and each cut needed another read, more stamps and new questions. After a review's
  fixes, run `bun nv proofs --owed --goal <slug>` before you stamp. See `tools/nv/cmd/proofs.ts`.
- **A website page has no inline Novis code: every ` ```nvs ` block is a `<Snippet>`.** In
  `mail-complete` stage 9, a writing subagent briefed with the page's path alone wrote ten inline
  fences, and `site --check snippets` refused them all. It could not write the snippet files
  outside its list. A page's brief names its folder under `website/snippets/` too, and says that
  `bun nv site --bless` writes each `.out`. See `tools/nv/cmd/site.ts`.
- **`bun nv scaling --budget --write` with no path stores the share of every bench, not only
  yours.** In `assertion-helpers` stage 4, it changed the shares of about 200 benches of other goals.
  Name your benches after it, as `--budget --write core/Test/assertFalse core/Xml-Node/find`, and
  every other share stays. See `budgetRun` in `tools/nv/cmd/scaling.ts`.
- **Git Bash turns an argument starting with `/` into a Windows path.** In `mail-complete` stage 9,
  `site --questions --stamp /guides/…/` reached `nv` as `C:/Program Files/Git/guides/…/`. Prefix
  the call with `MSYS_NO_PATHCONV=1`.
- **The viewer's CSS is one global sheet, so a new class name must not reuse one in `ui.css`.**
  In `deeper-debug-records` stage 3, the stack's `.frame` rule took the name of the window's grid,
  and every viewer page put the rail in a row of its own. Only a re-shot picture showed it, five
  stages later. Grep `viewer/src/styles/` for a class before you add it, and rebuild with
  `bun nv viewer` before any shot, since the binary embeds `viewer/dist/`. A rename of a class
  also greps `viewer/test/`: the Runs test still selected `.frame` and failed at the close.
- **A `changes.json` entry for a changed feature needs a test with a `// covers:` line for it.**
  A feature's behaviour hash reads only the tests that cover it. In `static-in-callables`, three new
  conformance cases had no `// covers:` line, so `site --check changes` said the feature "has not
  moved", and a DONE was refused. Give each new case the `// covers:` line of the feature it pins.
  See `tools/nv/lib/texts.ts` `behaviour()`.
- **A change to a test makes every member its `// covers:` line names stale on the website.** In
  `extend-blocks` stage 8, a Miri ignore on nine `Core\Time` tests made seven members' `about.md`
  and help stale, and `close` listed only some of them, so it took two close runs. After a test-only
  change, run `bun nv site --check stale` alone. Then stamp every key it names with
  `bun nv site --stamp`, once the texts are still right. See `tools/nv/cmd/site.ts`.
- **`cargo test --lib <name>` never runs a unit test of `nvs-cli`, because it is a binary crate.**
  In `extend-blocks` stage 6, the check `agent` reported "did not run" for a test that passed. Every
  test filtered out, and the result still said `ok`. A goal check over a test in `crates/nvs-cli/src/`
  runs `cargo test --bin nvs <name>`. See `crates/nvs-cli/Cargo.toml`'s `[[bin]]`.
- **A reread that adds a goal's facts to an `about.md` can push it past 200 words.** In
  `route-values` stage 10, nine files went over after a stale-stamp pass, and only
  `bun nv proofs --gate` caught it, after they were stamped. Tell a writing subagent the bound
  (at most 190 by `wc -w`), and run the gate before you stamp. Cut a key from `site --check stale`
  at its first `: `, because a feature id holds `::`. See `tools/nv/cmd/proofs.ts`.
- **A `bun nv splice` patch written through a shell heredoc can lose a backslash.** In
  `route-values` stage 5, `"#[Core\\Query]"` in a Rust string reached the patch file as `Core\Query`,
  though the heredoc was quoted, and the build then failed on an unknown escape. Write a patch
  that holds a `\\` with the Write tool, or edit that line with Edit. See `tools/nv/cmd/splice.ts`.
- **`site --review --stamp help:<id>` hashes the help text of the built binary, not the source.**
  In `time-values` stage 7, three subagents rewrote help texts in `time.rs` and the intl
  `manifest.json` and stamped them with a stale `target/debug/nvs.exe`. Each stamp recorded the old
  text, and the review went red again. Edit every help text first, run `cargo build` once, which
  also rebuilds a built-in component's manifest, and then stamp. A writing subagent that may not
  build lists its help keys for the session to stamp. See `tools/nv/lib/texts.ts` `card()`.
- **A goal check over a crate under `extensions/` needs `cwd: extensions/<name>`.** The workspace
  excludes `extensions`, so `cargo test --lib <filter>` at the root runs green with none of the
  check's tests, and `looper check` finds none of the names it needs. ICU4X's baked `Baked` providers do
  not list their locales either: a test that walks every locale invokes the data crate's
  `impl_*!(Probe, ITER)` macro on a probe type of its own. See `extensions/intl/src/dates.rs`
  `every_dates_locale` and `tools/looper/src/verify/accept.ts` `cwdOf`.
- **`site --check questions` owes a new member's page only once `render --website` has written
  `core.json`.** In `reflect-once`'s close, the render and the questions were red together, and the
  questions named only the stale class page. After the render, two owed member pages appeared and
  cost a second round. Run `NVS_BIN=target/debug/nvs.exe bun nv render --website` before reading
  the questions list. See `tools/nv/cmd/site.ts` `questionSources`.
- **A rename of a common member name finds its calls with `nvs check`, not with a grep, and the
  unknown-method error's span covers the receiver, not the name.** `api-rename` listed 4,234
  `->add(`/`->format(` calls for stage 6, most on other classes. Renaming the declaration and then
  fixing each `E0405 \`<Class>\` has no method named \`<old>\`` found every real call, including those
  hidden behind an earlier error. A script that compared the span's text with the old name fixed
  nothing, because the span is `$book`. Match `->old` right after the span's end instead. See
  `nvs check --json`'s `labels[].span` and `tools/nv/cmd/api-rename.ts`.
- **`bun nv close` prints only the first lines of a red check's list, and a rename makes every
  page's search questions stale.** `close` showed 17 stale questions, and `site --check questions`
  alone showed 538: the renames moved the text hash of every card, `about.md` and example they
  touched. Run the red part alone for the whole list. Then rewrite only the questions that name an
  old member, and stamp the rest with `MSYS_NO_PATHCONV=1`, because Git Bash turns a `/reference/…`
  URL into a Windows path. See `tools/nv/cmd/site.ts` `questionSources`.
- **An example app's ignored files grow across local runs, and `site --check apps` once read them.**
  `apps/registry/registry.sqlite` reached 113 MB, so the backup tests' dump passed the memory
  ceiling and `close` went red where CI was green. `inApp` now moves every untracked file under the
  app to `.agent-tmp/` for the run and puts it back. See `tools/nv/cmd/site.ts` `inApp`.
- **`cargo test --lib -- <filter>` never runs `nvs-cli`'s unit tests, because they live in the
  `nvs` binary.** A run filtered on `reload_cmd` printed only other crates' results. Run
  `cargo test --bin nvs -- <filter>` for a test under `crates/nvs-cli/src/`. See
  `crates/nvs-cli/Cargo.toml`'s `[[bin]]`.
- **`bun nv splice` edits a file another live session claims, and only `git add` refuses it.** The
  edit guard checks Edit and Write, not a shell tool. A loop session spliced its goal file while an
  interactive session still claimed it, and then could not commit its handoff. Run `looper claims`
  before a splice that touches a goal file. See `tools/looper/src/claims/claims.ts`.
- **A Python edit script under `.agent-tmp/` that writes with `open(p, 'w')` turns every line
  ending into CRLF on Windows.** Git then warns "CRLF will be replaced by LF" for each file, and the
  working copy no longer matches rustfmt's output. Open the file with `newline=''`, or write bytes.
  Pass `encoding='utf-8'` too: the default is cp1252, so an `in` test on a string with a `—` fails
  on a file that holds it. See `.gitattributes`.
- **A check's `tests:` name for a bun test inside a `describe` is written `describe > test`.** Bun
  prints `(pass) the plan > counts ...`, and looper looks for the name as a whole substring of that
  line. `the plan counts ...` never matched, so a green run was refused as "did not run and pass".
  Try a new check with `looper check --name <id>`. See `tools/looper/src/verify/accept.ts` `testPassed`.
- **`site --check changes` counts a feature as moved only through tests that carry `// covers:
  <feature>`.** A new `.nvst` case for `Core\Html::later` had no marker, so its `changes.json`
  entry was refused as "has not moved". Add the marker under `<?nvs` in the case, not a
  `highlight`. See `tools/nv/lib/texts.ts` `behaviour`. The trees that are read are `MARKER_ROOTS`
  (`tools/nv/proofs/markers.ts`). An `.lspt` case is not among them.
- **A new `#` heading in a reference chapter adds a feature to the roster, and that feature owes
  every proof.** `# nvs test --since` in `docs/reference/tools/10-cli.md` made
  `tools:cli/nvs-test-since`, and `site --check changes` and `--check stale` went red. Write a
  section of an existing feature as `##`. See `bun nv proofs --id <feature>`'s *implemented at*.
- **A `cd` into a folder under `target/` that ends a successful call moves the session's shell, and
  then the guard hook cannot find `tools/looper/main.ts`, so every Bash call fails, `cd` included.**
  Inspecting a test's scratch checkout did this. Never `cd` there: pass `-C <dir>` to git, or give
  the folder as a path argument. See `.claude/settings.json`'s guard hook.
- **Git Bash rewrites a leading `/` argument into a Windows path.** `bun nv site --questions --stamp
  /syntax/values/enums/` reached the tool as `C:/Program Files/Git/syntax/...` and stamped nothing.
  Prefix the call with `MSYS_NO_PATHCONV=1`. An app's tests run as `nvs test .` from the app's own
  folder with `NOVIS_NO_INIT=1`, as `site apps` runs them. See `tools/nv/cmd/site.ts`.
- **`bun nv suite --case <file>` also reruns every case that is still red, and its line names only
  three.** A check over three new cases reported 21 red, none of them the three. Run the named
  files with `target/debug/nvs.exe test <files>` to read their own verdict and diff. See
  `tools/nv/cmd/suite.ts`.
- **A database error's `to_string()` never contains the server's own sentence.** `ServerError`'s
  `Display` prints only the backend, severity and kind, so a check for "no such table" in it is
  always false. A probe in the session store's open failed every fresh SQLite file that way. Read
  `nvs_db::conn::ServerError::of(&err)` and its `message`. See `crates/nvs-stdlib/src/session/sqlite.rs`
  `opened`.
- **A new `Core` member's symbol needs a row in its module's address `match`, or every program
  panics at startup.** The build, clippy and the member's Rust test are green without it, and
  `bun nv suite` then reports thousands of red cases. The panic reads `registers ... with no
  implementation address`. Add the `"nvs_core_..." => (fn as *const ()).cast()` row beside the
  member's neighbour. See `crates/nvs-stdlib/src/lib.rs` `entry_of`.
- **A new syntax node kind needs its `Core\Ast` class, at the same index.** `AttributeDecl` went
  into `nvs_syntax::walk::KINDS` alone, and every `Core\Ast` class after it named the next
  production: `File` came back as `Float`. The build and the parser tests were green, and two
  conformance cases went red a stage later. Add the name to `productions!` in
  `crates/nvs-stdlib/src/ast.rs`, in `KINDS`'s order.
- **A bigger string header can push a hostile proof's early step past the memory ceiling, and only
  `floor-debt` runs every proof.** The start word made each one-letter string 49 bytes, and the
  `chunk` and `graphemes` attacks hit the FATAL at step 1, not their last step. The gate and `ci
  --check` were green, and the retire was refused. After a layout change, run `nvs run` on each
  attack that makes millions of small values. Shrinking its input is refused as loosening a test.
  See `tests/hostile/core/Str/chunk/`.
- **A cut in what a loop or a value allocates can stop a hostile proof's `ends-early` step from
  reaching its FATAL, and only `floor-debt` runs it.** Once a collection loop allocated nothing at its
  start, 256 nested loops over a set held no copies, and the attack printed its depth. The retire was
  refused. After an allocation cut, run `nvs run` on the attacks that cover the feature. Make the step
  force the cost it names, never drop the step. See
  `tests/hostile/lang/iteration/core-collections-are-iterable/`.
- **A suite that is red only through `bun nv` and green from the shell has `LLVM Profile Error`
  lines in each case's stderr.** The covws `nvs` writes its counters into a shared discard pool, and
  a profile an older build left there fails to merge. Every case that expects an error then fails,
  811 of them once. Print one failing case's whole report before searching the compiler. The sweep
  now empties the pool after its build. See `tools/nv/lib/covws.ts` `emptyDiscardPool`.
- **`looper check --name <text>` matches by substring, and does not count a `should panic ... ok`
  line as a pass.** `--name table` ran `table`, `differential` and `members`. A test that must panic
  catches it with `catch_unwind` and asserts the message. See
  `crates/nvs-runtime/src/callable.rs`.
- **A goal that changes a `Core` member's source file makes that member's perf record stale, and
  `bun nv ci --check` shows only the first 29.** Recording those 29 brought the next batch to
  light. List every one with `bun nv proofs --gate --limit 0 --nvs target/debug/nvs.exe`, grepped
  for `perf: stale`. Then build the release binary with `bun nv relink --build`, and record them in
  one run with `xargs -d '\n' -a <list> bun nv proofs --record-perf --nvs target/release/nvs.exe
  --only`. Any edit of a source, even `bun nv render` of a chapter, makes it stale again, so edit
  and render first and measure last. See `tools/nv/proofs/collect.ts` `perfAny`.
- **A `.scale.nvs` ramp whose last three sizes start below where buffers settle reads a linear
  cost as faster than linear.** Three `Session` scale benches failed at `max 4096` with increments
  2.0, 7.9 and 5.0 bytes per unit. The increments were 5.0 at every size from 2048 up. A hand run
  of `nvs run --count` shows the tool's figures only with `--request <bench>.nvsr --config
  nvs.toml` and `NOVIS_NO_FILE_CACHE=1`, as `spawnProof` passes them. Raise `max` until the last
  three increments agree, which makes the ramp longer and never looser. See
  `benches/members/core/Session/setShortLived.scale.nvs`.
- **A chapter example's expected output is its `.out` under `docs/examples/`, not the chapter.**
  A member that allocates less changes a bench example's `count:` line, and `bun nv reference`
  fails on the chapter. Editing `docs/reference/lang/*.md` makes `bun nv render --check` fail
  next. Edit the `.out`, bless the matching `.term` snippet with `bun nv site --bless`, and run
  `bun nv render` and `bun nv render --website`. The chapter's feature perf records then go stale,
  and the pages that cover the feature need `bun nv site --stamp`. See `tools/nv/cmd/reference.ts`.
- **Three readers parse `.github/workflows/build.yml`'s matrix: `bun nv ci`, the supply-chain test
  and `extension_release`.** A workflow edit that changed the matrix's shape made 33 tests of
  `tools/nv/test/ci.test.ts` throw, and a later one broke the other two, and no session saw it until
  the gate. After a change to `build.yml`'s matrix, run `bun test tools/nv/test/ci.test.ts
  tools/nv/test/supply-chain.test.ts` and `cargo test --test extension_release` by name. See
  `tools/nv/cmd/ci.ts` `parseLegs`.
- **`cargo test --lib` runs none of `nvs-cli`'s tests.** The crate has only the `nvs` binary, so a
  test in `crates/nvs-cli/src/` runs under `cargo test --bin nvs`. A goal check that names such a
  test with `--lib` finds zero tests and fails. See `crates/nvs-cli/Cargo.toml`.
- **The Edit tool refuses a whole file for one byte that is not UTF-8.** A goal file carried one
  Latin-1 `§` (byte `a7`), and no edit of its handoff was possible until it was fixed. Find the line
  with a Python `decode('utf-8')` per line, and replace the bytes with a script under `.agent-tmp/`
  that reads and writes bytes. See `docs/goals/`.
- **The Edit tool drops a trailing space at the end of `new_string`.** A `replace_all` of
  `natural(&mut ` to `open_natural(&mut ` wrote `open_natural(&mutpermutation`, and the build failed
  at five sites. End both strings on a character that is not a space, such as the argument after
  it. See `crates/nvs-stdlib/src/sort.rs`.
- **The Write and Edit tools turn a backslash, `u` and four hex digits into that character.** A JSON
  test text with an escape, written in a Rust raw string, came out holding the character itself, and
  a lone surrogate's escape became a different code point. Write the escape in a plain string with a
  doubled backslash, which arrives as written, and grep the file for the escape after the write.
  See `crates/nvs-stdlib/src/json/reader/tests.rs`.
- **A Python script under `.agent-tmp/` writes CRLF on Windows when it opens a file in text mode.**
  A replace script turned two whole Rust files to CRLF, and its `\n` patterns stopped matching, so
  half its edits were silently skipped. Open both ways with `newline=''`, or read and write bytes,
  and check `git diff --stat` for a whole-file change after the script. See `.gitattributes`.
- **`bun nv splice --patch` writes a `\\` in a patch's NEW block as one `\`.** A Rust string such as
  `"Core\\Env::get"` lands as `"Core\Env::get"`, and the build fails with `unknown character escape`.
  Write a `Core` name in a patch as a raw string, `r"Core\Env::get"`, or make that edit with Edit.
  See `tools/nv/cmd/splice.ts`. `until: gone tools/nv/cmd/splice.ts`
- **A scratch script's `String.replace` or `replaceAll` with a string replacement reads `` $` ``,
  `$'` and `$&` in it as patterns.** An anchor such as "without the `` `$` ``," copied into the
  replacement inserts the whole text before the match, and one edit of
  `crates/nvs-stdlib/src/reflect.rs` grew it by 1700 lines. Write `src.split(anchor).join(text)`,
  which is literal, and check `git diff --stat` after the script.
- **`looper lint` reads a `### Next` item's anchor on its first line alone.** An item whose
  `path:line` sits on a continuation line, or behind a bare directory path, fails as "an open
  `### Next` item has no repo-rooted path:line anchor". Start the item with its anchor, as in
  `docs/goals/calls-by-name-are-checked.md`'s `### Next`.
- **A shell heredoc in this harness writes `\\` as one backslash, even under `<<'EOF'`.** A patch
  for `bun nv splice` or a scratch script that holds `"\\\n"` arrives as `"\n"`, so a JS string
  loses its escaped backslash and a test fails for a reason the code does not have. Write any text
  with a doubled backslash with the Edit or Write tool. See `tools/nv/test/site.test.ts`.
- **The Edit tool turns a single backslash, `u` and four hex digits into the character they name.**
  A Rust raw string `r#"..."#` that should hold the six-byte escape for `<` gets a literal `<`, so
  the test compares the output against itself and fails. Write such an expected value as an ordinary
  string with a doubled backslash, such as `"\\u003c"`, which the tool leaves alone, and grep the
  line after the edit. See `crates/nvs-stdlib/src/json/pieces.rs`.
- **On Windows a pipe is a file to `Metadata::is_file`, and a seek on it succeeds and moves
  nothing.** A "can this seek" check written as `meta.is_file()` passes on Linux and reads a pipe's
  later bytes as its start on Windows. Ask `nvs_runtime::os::can_seek`, which reads `GetFileType`.
  `until: gone crates/nvs-runtime/src/os.rs:pub fn can_seek`
- **A new `CoreTy` variant breaks exhaustive matches that only test builds compile.** `cargo build` is
  green, and then `cargo test --lib` fails in `mentions` (`crates/nvs-stdlib/src/ast.rs`,
  `crates/nvs-stdlib/src/xml.rs`) and `every_text_position_is_tainted` (`xml.rs`). Check a new
  variant with `cargo clippy --all-targets` before the first test run. See `crates/nvs-stdlib/src/registry.rs`.
  `until: gone crates/nvs-stdlib/src/xml.rs:fn every_text_position_is_tainted`
- **`git mv` of a whole folder fails with "Permission denied" on Windows while an editor watches it.**
  The user's VS Code language server can hold the directory. Move each tracked file with
  `git mv <file> <new path>` into folders you create, then delete the old folder once it is empty.
  See `tools/nv/cmd/ext-templates.ts`.
- **Git Bash on Windows rewrites a leading-slash argument into a path under its own install.**
  `bun nv site --questions --stamp /reference/core/json/` arrives as `C:/Program Files/Git/reference/...`
  and answers "no built page has this URL". Prefix the call with `MSYS_NO_PATHCONV=1`. See `tools/nv/cmd/site.ts`.
- **A union in a diagnostic prints its members in intern order**, so a new `Core` registry type can
  reorder a message such as `tainted bytes|bytes` and turn a conformance case that pins it red. Update
  the case to the new text. See `crates/nvs-types/src/ty.rs`. `until: gone crates/nvs-types/src/ty.rs:ids.sort_by_key(|id| id.0)`
- **A changed parameter list on a built-in component's export needs three edits outside the
  component, and the build passes without any of them.** `wit/<name>.wit`, the component's
  `manifest.json` and `crates/nvs-ext/src/typed/<name>.rs`'s signature list must agree. A stale
  typed list fails only at call time, as "the method takes 2 arguments, and the call passed 2",
  where the first number is the typed list's. Edit all three in one slice, then run
  `cargo test --test builtin`. See `crates/nvs-ext/src/typed/pdf.rs`.
- **A package's proofs group is `package:<namespace>`, such as `--group 'package:Novis\Rest'`.**
  `--group 'Novis\Rest'` and `--group 'Novis\Rest\Client'` both answer `no group`, while
  `--id 'Novis\Rest\Client'` takes the class. A bench declares `// bench: complexity constant` when
  each round does the same work; `linear` needs a `.scale.nvs` beside it. See
  `tools/nv/proofs/roster.ts`. `until: gone tools/nv/proofs/roster.ts:package:${name}`
- **`bun nv site --questions --stamp` stamps an entry whatever its shape, and only `bun nv site
  --check questions` judges it.** An entry needs four to six questions of at most 15 words, so a
  page stamped with three passes `--status` and turns `bun nv ci --check`'s website stale guard red.
  Write four or more, and run `bun nv site --check questions` once after stamping. See
  `tools/nv/cmd/site.ts`. `until: gone tools/nv/cmd/site.ts:four to six`
- **Any edit to a hand-written page makes its questions stale, even one that only adds fence meta
  such as `skip="..."`.** The entry's hash is the whole file, so a sweep over many pages turns
  `bun nv ci --check`'s website stale guard red at the goal's end. Run `bun nv site --check questions`
  after such a sweep. Where the reader sees no change, stamp every page it names. See
  `tools/nv/cmd/site.ts`. `until: gone tools/nv/cmd/site.ts:a handwritten page its key and its file`
- **An edit to a `docs/examples/` file makes its reference page's questions stale too.** A fix to
  `Core\Storage::delete`'s third example turned the website stale guard red, and the goal's DONE
  was refused. After any example edit, run `bun nv site --check questions`, and stamp the page it
  names with `MSYS_NO_PATHCONV=1`. See `tools/nv/cmd/site.ts`.
- **`bun nv proofs --gate --group 'Core\X'` does not reach a value class inside it, `Core\X\Y`.**
  Each class is its own group, so a goal that gated only the outer class learns at `bun nv ci
  --check` that every member of the inner one owes all its proofs. A goal's check is `bun nv proofs
  --gate --goal <slug>`, which reaches both. See `tools/nv/proofs/since.ts`. `until: gone tools/nv/cmd/proofs.ts:--group`
- **`gix`'s `blocking-network-client` feature does not bring `gix_transport`'s `Http` trait.** The
  `blocking_io::http` module sits behind gix-transport's own `http-client` feature, which gix turns
  on only with curl or reqwest. Name `gix-transport` with `http-client` alone, as the workspace row
  does, and implement the trait over `nvs_stdlib::tool_stream`. See `crates/nvs-cli/src/package/git.rs`. `until: gone crates/nvs-cli/src/package/git.rs:impl http::Http for Checked`
- **A `bun nv linux-test` piped into `grep` is killed as a hang before it builds.** The mirror and the
  WSL build run inside the VM, where the watcher sees no CPU, and a filter that drops the `Compiling`
  lines leaves it no output either, so it kills the run at 90 s. Run it with `run_in_background`,
  unfiltered, and grep its output file once it ends. See `tools/nv/cmd/linux-test.ts`. `until: gone tools/nv/cmd/linux-test.ts:linux-test`
- **An acceptance check's `must run` finds a passed test only by a `✓`, `(pass)` or `... ok` line.**
  Mocha's spec reporter prints `√` on Windows, so a green headless run read as "did not run and
  pass". `editors/vscode/scripts/headless.mjs` sets the mark to `✓`; a new mocha runner does the
  same. See `tools/looper/src/verify/accept.ts`. `until: gone editors/vscode/scripts/headless.mjs:symbols.ok`

- **A `docs/reference/lang/` chapter is generated, so a wording change goes in the feature's
  `about.md` or `details.md`, then `bun nv render`.** An edit to the chapter itself is overwritten by
  the next render. Each render that changes the chapter makes its `lang:` features' perf stale again,
  so settle the words (`bun nv proofs --id` checks `about.md`'s 200-word bound) before
  `bun nv proofs --record-perf`. `until: gone tools/nv/proofs/chapters.ts:generated form`

- **`bun nv splice` writes past the edit-claim guard, so check `looper status` for a side loop before
  splicing a file it may have touched.** A side session's claim on `serve.rs` outlived its commit,
  because the claim is released only when a listing sees the file clean, and the splice dirtied it
  first. The Edit tool was then refused, and when the side session ended its driver committed the
  splice's hunks as that session's `wip(loop)` commit, which did not build alone. Splice a file
  only once Edit would take it. `until: gone tools/looper/src/claims/claims.ts:releaseAsked`
- **The installed `looper` binary may lack a subcommand the prompt names, such as `decision`.** It
  answers `unrecognized subcommand` with exit 2. The project's copy, `tools/looper/main.ts`, has every command, so run
  `bun tools/looper/main.ts decision close <id>` instead (AGENTS.md § *Novis works without looper*).
  `until: gone tools/looper/main.ts:decision`
- **A helper script written through a Bash heredoc into `.agent-tmp/` can lose its backslashes,
  even under a quoted `'EOF'`.** `Core\\Xml` in the script arrived as `Core\Xml`, and as `CoreXml`
  inside a template literal, so a replacement either missed its anchor or wrote a broken `.nvs`.
  Write the script with the Write tool, or make a backslash-heavy edit with Edit.
  `until: gone tools/looper/main.ts:guard`
- **A goal check with a `tests:` list cannot pass when its `run` is `bun nv verify`.** looper's
  check needs a `test <path> ... ok` line per name (`tools/looper/src/verify/accept.ts:568`), and
  verify prints only its summary, so the check says "did not run and pass" while the test is green.
  Its log is `.looper/checks/<id>.log`, not the sweep's `.looper/loops/main/checks/`. Write such a
  check's `run` as `cargo test -- <names>` when you write the goal. The permission classifier refused
  a session's later edit of a check as a CI bypass.
  `until: gone tools/looper/src/verify/accept.ts:did not run and pass`
- **The installed `looper` binary can be older than the kit's copy, and then `looper verify` and
  `looper check` fail with "unrecognized subcommand".** In the background, `looper verify 2>&1 | tail`
  still exits 0, so the error looks like a finished run. Run the copy instead:
  `bun tools/looper/main.ts verify` and `bun tools/looper/main.ts check --name <text>`
  (AGENTS.md § *Novis works without looper*). See `tools/looper/main.ts`. `until: gone tools/looper/main.ts:verify`
- **A formatter rule that starts a new line has to register it with `Indent`, or the lines below it
  indent from the author's old line.** `Indent::opening_of` measures a body from the line its opener
  was written on, so `{ public function f()` split onto two lines still left the method's `{` and
  body at column 0. `crates/nvs-fmt/src/statement.rs` computes its breaks before any indentation, and
  `Indent::new` keeps them. A later rule that inserts a line break adds its offsets there.
  `until: gone crates/nvs-fmt/src/indent.rs:breaks`
- **A member made cheaper can fail its old `.scale.nvs`, because the sibling counts its setup per
  op.** `Core\Session::get` became constant, and `get.scale.nvs` still built a growing value inside
  `run`, so the ramp read slope 1.39 and refused the record. Declare `complexity constant` and give the
  sibling `// bench: rounds N` with `Bench::run(start, N)`, so half and full rounds cancel the setup.
  See `benches/members/README.md` and `benches/members/core/Session/get.scale.nvs`.

## Running things
- **Miri on `nvs-runtime` needs `--features nvs-runtime/sanitizer`, and WSL.** Without the feature it
  reports undefined behavior in writes to fresh blocks, also in the test harness before a test starts,
  and that looks like a bug of the change under test. On Windows it stops at a missing system call.
  The command is the `miri-units` job of `tools/nv/cmd/deep.ts`.
  `until: gone tools/nv/cmd/deep.ts:nvs-runtime/sanitizer`
- **`bun nv linux-test --lib <name>` never runs a test of `nvs-cli`, and it exits 0.** That crate is
  a binary, so `--lib` skips it and its `cfg(unix)` code is not even compiled. Use `--bin nvs <name>`
  and look for `1 passed`. See `crates/nvs-cli/src/serve.rs`.
- **A `cargo test` filter that names a file can match no test and still exit 0.** The tests of
  `endpoint/windows.rs` are in the module `endpoint::sys`, so the filter `endpoint::windows` ran nothing on Windows, and
  `endpoint::unix` nothing in WSL. Grep the output for the `test <name> ... ok` line of the test you wrote. See
  `crates/nvs-host/src/endpoint.rs`.
- **A red `verify` step hides every step after it, and the escape check names one finding per
  binary, so sweep a class of red before the next run.** In `route-path-rules`' full gate, four
  runs each found a new red: rules-render, then tsc, then the tests, then one more
  `CARGO_MANIFEST_DIR`. Calling `escapes()` from `tools/nv/keys/escape.ts` over each crate's files
  in one `bun -e` lists the rest of a finding's kind in seconds. See `escapes`.
- **A server compile that takes a kept text needs the compare after it to check that text's own
  stamp.** In `edit-served-in-200ms`'s stage 4, `Compiler::moved` under `mtime` trusts any stamp
  older than the compile's start and reads nothing (`vouching`). That holds only for a text the
  compile read itself. A text kept from an earlier read, before a write that landed before the
  start, would be served and never found. See `moved` in `crates/nvs-cli/src/script.rs`.
- **`Program::front_end` takes `looked.store`, so read whether there is a store before it runs.** In
  `one-back-end`'s stage 6, `nvs test --watch` tested `looked.store.is_some()` after the front end,
  and no pass ever wrote a manifest. Build and clippy were green, and only a test of the next start
  showed `whole=miss why=none`. See `watch_program_tests` in `crates/nvs-cli/src/main.rs`.
- **A wake that seems lost on a core may be a wake at the back of a long run queue.** In
  `wire-memory-bounded`'s stage 2, shed connections were woken and `drain_wakes` moved each to
  ready, but a dozen freshly accepted connections ran first and each read a whole head. Trace
  `Scheduler::run`'s resumes with the ready length before you suspect the wake path. See
  `nvs_host::Wake::wake_next` in `crates/nvs-host/src/scheduler.rs`.
- **Print a trace in a zero-growth test only while its variable is set, and read it with
  `-- --nocapture`, because the test harness keeps captured output in the process's heap.** In
  `lean-front-end`'s stage 9, an `eprintln!` at each rest in `lsp_zero_growth.rs` moved
  `a_disk_change_grows_nothing` by 22 bytes and hid the failure under study. Guard the server's
  trace the same way, so a plain run measures the plain heap. See
  `crates/nvs-lsp/tests/lsp_zero_growth.rs`, `at_rest`.
- **Read a command's `allocations=` and `peak_heap=` from a run without `--count`, because the
  `work:` line is printed at exit and `--count` does work of its own first.** In
  `lean-front-end`'s stage 9, the check's counted-work test read them from its `--count` run.
  `--count` lexes every file again and builds `Core\Ast`'s node tree for its `compile:` line,
  which was 0.33 allocations per token of the 14.77 measured. Take the tokens from one run and
  the heap from another. See `crates/nvs-cli/tests/start_cost.rs`, `sized`.
- **A Windows process left with one waiting thread at 0 CPU is stuck in `ExitProcess`, so look for
  a lock that a thread-local destructor takes.** In `request-query-and-mount-name`'s stage 1, a
  nightly Windows shard hung for two hours on a DAP test. `Get-Process -Id N` showed one thread in
  `Wait`. Windows ends every other thread first, then runs the main thread's thread-local
  destructors, and a lock a killed thread held stays locked. Repeat the suite in a loop to reproduce
  it, and skip the lock when `RtlDllShutdownInProgress` is set. See
  `crates/nvs-runtime/src/budget/registry.rs`, `process_is_ending`.
- **In a stage, run one conformance case with `target/debug/nvs.exe test <case>` after `cargo
  build`, not `bun nv suite --case`.** In `derive-gaps`' stage 1, `suite --case` after a compiler
  change rebuilt the coverage tree and swept all 4451 cases. It ran over ten minutes beside another
  session's verify, and one chunk was killed as a `HANG` with 129 cases counted red. The debug binary
  ran the one case in seconds. See `tools/nv/cmd/suite.ts`, the case selection.
- **A goal that adds a fallback to an editor test file runs that whole test file once by name, not
  only the case it wrote.** In `test-folder-check`'s stage 2, only `a_plain_test_file_resolves_a_sibling_class`
  ran. Its new disk read under a missing workspace broke two older cases in `crates/nvs-lsp/tests/autoload.rs`,
  and acceptance refused `DONE`. See `crates/nvs-lsp/src/document.rs`, `analyse_through`.
- **The front end takes `Looked::store` out of the `Looked` it is given, so a check of
  `looked.store` after it reads `None`.** In `fast-commands`' stage 2, `nvs test`'s manifest
  printed no `whole=` field and wrote nothing, though the store was configured and the records
  were read. Clone the store before the front end, as `run_run` and `run_program_pass` do. See
  `crates/nvs-cli/src/main.rs`, `l.store.take()`.
- **A task's readiness wake that "arrives and wakes nothing" was taken by a park inside its own
  poll, so trace each park with a backtrace, not only the reactor's events.** In
  `heap-corruption-guards`' stage 3, a keep-alive request after a streamed answer waited 75 s. The
  reactor woke a parked task 4 in the middle of the drive's poll. A backtrace in `yield_on`, while
  a drive polled, named a component's end call. Print the thread id too: each core numbers its
  tasks from zero. See `crates/nvs-host/src/block_on.rs`.
- **A resting server's private bytes far above its live heap are often frees waiting on another
  thread's heap.** In `cold-memory-returns` stage 8, the 16-copy rests held 650 to 960 MB above a
  3 MB live heap. Under mimalloc a block goes back to the heap that allocated it, and its page
  returns only when that thread collects. The main thread compiled at boot and then only joined,
  so it never collected. Ask which thread allocated what the long idle frees, and make that thread
  collect. See `crates/nvs-host/src/quiet.rs`.
- **A memory step's baseline is the pinned binary of an earlier build, not a worktree build.** In
  `back-end-costs-what-changed` stage 7, the old release binary was still in `target/release/` as
  `nvs-run-<stamp>.exe`. Copied under `.agent-tmp/`, `serve-mem --exe` measured the tree before
  the goal in five minutes, with no release build. See `tools/nv/cmd/serve-mem.ts`.
- **Before a memory step is fixed, find out with mimalloc's own variables whether it is freed
  memory.** In `edits-at-speed` stage 6, three collects added on guesses each cost a 2.5-minute
  WSL rebuild and moved nothing. Then `MIMALLOC_ARENA_PURGE_MULT=0` and `MIMALLOC_PURGE_DELAY=0`
  each took the step from 1,300 to 240 MB without a rebuild. Run the built Linux copy directly with
  `wsl.exe -e bash -lc "cd /var/tmp/nvs-target-wsl-src/mnt-e-mwl && MIMALLOC_... bun
  tools/nv/main.ts serve-mem ..."`. See `tools/nv/cmd/serve-mem.ts`.
- **Sample memory again after a quiet wait before you hunt freed memory that stays.** In
  `edits-at-speed` stage 6, two sessions looked for whatever kept Linux's 1,300 MB step. A second
  sample three seconds later showed 240 MB, with no change to the server: the step was memory that
  was freed and not yet given back. `serve-mem`'s burst phase now prints both samples. See
  `tools/nv/cmd/serve-mem.ts`.
- **`looper check` prints a measuring check's verdict and none of its figures.** In
  `edits-at-speed` stage 6, `looper check --name flat-bursts` ran for 25 minutes and printed only
  `exited 1`, so the run was repeated to see why. Run a `bun nv serve-mem` check's command
  directly with `run_in_background`, and filter its per-round lines with `grep -v`. See
  `tools/nv/cmd/serve-mem.ts`.
- **`rustls` resumes a session only under the same verifier and client-certificate resolver
  `Arc` that stored it.** In `tls-failure-messages`, `upgraded` copied the configuration with a
  new resolver per connection. Every outbound handshake became a full one, and the FTPS tests
  that require session reuse failed on every run for two goals, read as a Windows reset. Keep
  per-connection state out of the `ClientConfig`. A test that counts a `Resumed` handshake pins
  it. See `crates/nvs-host/src/tls/diagnosis.rs` (`Watching`).
- **A field added to a pool key can add allocations to every `Core\Db::open`.** The open's pool
  lookup builds the settings key of every `[db.<name>]` block, so an owned value in that key
  allocates once per block per call. The perf recording found it as a declared `allocations`
  bound that failed, two stages after the stage that added it. Hash a borrowed form, as
  `nvs_host::tls::PolicyView` does. See `crates/nvs-stdlib/src/db/pool.rs`.
  `until: gone crates/nvs-stdlib/src/db/pool.rs:block_settings_key`
- **`bun nv linux-test` can build a stale crate from its WSL copy.** In `refactor-commands`
  stage 1, the copy had the current `nvs-config/src/viewer.rs`, but cargo there kept an older
  build of it, and `nvs-runtime` failed with `cannot find function linkable`. Touch that crate's
  sources in the copy (`wsl -e sh -c "touch /var/tmp/nvs-target-wsl-src/<tree>/crates/<crate>/src/*.rs"`)
  and run again. See `tools/nv/cmd/linux-test.ts`.
- **A new `Core` class fails a dozen roster tests that a chain goal's own checks never run.** In
  `mail-receive` stage 2, CI run 45829711007 was red on the mail classes from `mail-complete`:
  `capability`, `in_place`, `taint_signatures`, `ext_world`, `conformance_coverage`,
  `added_slot`, `nvs-types` `core_lib`, the `nvs-config` secret tests and `nvs-fmt` `identity`.
  Fixing them took three subagents. After a slice adds a class, a member, a config key or an
  example, run `cargo test --test capability --test in_place --test taint_signatures --test
  ext_world --test conformance_coverage` and `cargo test --lib added_slot core_lib` once. See
  `crates/nvs-stdlib/tests/`.
- **A worktree of another commit never builds into the tree's `target/`.** In `long-run-records`
  stage 1, a measurement at an older commit ran with `CARGO_TARGET_DIR` set to the tree's
  `target/`. Cargo gives a workspace crate the same artifact name in both checkouts. The next
  `cargo test` in the tree then compiled `nvs-hir` against the old `nvs-syntax` and failed with
  fifteen errors in files nobody had changed. `touch` on every `crates/*/src/lib.rs` and `main.rs`
  repaired it. Give the worktree a target folder of its own under `.agent-tmp/`, or measure there
  with a release build. See `Cargo.toml`'s `[workspace]`.
- **A process the VS Code extension starts runs from a copy, so its data folder is beside the
  copy.** In `debug-viewer-flagship` stage 9, `nvs/debugViewer` was written and tested before the
  session saw that `nvs lsp` with no `--data` reads the `.nvsdata` beside its copy in extension
  storage, not the one beside the binary the user named. So its token, lock and debug index were
  the wrong ones. Before a server feature reads the data folder, check which binary runs it. See
  `crates/nvs-config/src/data.rs` `located()` and `editors/vscode/src/binary.ts` `runnable()`.
- **An `nvs-suite` check runs every case the change reaches, not only its `--case` list.** In
  `enum-tables`' DONE, `cases` went red on three `image-*` cases, which passed when run alone.
  Run with `nvs test tests/conformance/novis/`, one printed os error 1455: each process's
  WebAssembly engine committed a 1.25 GiB table pool, and the page file ran out. Run the red
  cases' directory with `nvs test` to read the error. See `crates/nvs-cli/src/extensions.rs`
  `Requests`.
- **`looper check --name <check>` can wait for a heavy-job slot that another project holds, and
  print nothing.** In `enum-tables` stage 4, the check `cases` started no child for ten minutes
  while another project ran a release build. The check's own `run:` line, run directly as
  `bun nv suite ...`, went green in a few minutes. When a check prints nothing for minutes, look
  for its child process before you wait longer. See `tools/looper/src/verify/accept.ts`.
- **`--ignored` and `--nocapture` go after `--` in `bun nv linux-test`, or cargo stops at
  "unexpected argument".** A goal wrote `linux-test --release -p <crate> --lib <name> --ignored --
  --nocapture`, and the first probe run failed before it built. Write `--lib <name> -- --ignored
  --nocapture`: both are the test binary's flags. See `tools/nv/cmd/linux-test.ts` `testLine`.
- **`nvs check <directory>` of loose example scripts reports none of a new warning that `nvs check
  <file>` reports in each one.** A sweep for a new `W1xxx` over `docs/examples/` or `tests/hostile/`
  checks each file on its own; only an app with an entry (`apps/registry/public/index.nvs`) is checked
  whole. From Git Bash the binary is `target/debug/nvs.exe`, because `nvs` without `.exe` is refused
  as an exec format error. See `crates/nvs-cli/src/main.rs`.
- **A goal that makes a type stricter can be closed without a gate, and `ci --check` is green while
  CI is red.** taint-fail-closed made an error's message and several `Core` answers tainted and was
  retired in a chain. `ci --check` does not run the Rust tests, the conformance tree or the hostile
  proofs, so 17 jobs went red on the next push. `bun nv ci --watch --next` stops at the first red
  job: wait for the whole run with `gh run watch <id>`, then fix every red in one pass. See
  `tools/nv/cmd/ci.ts`.
- **`bun nv verify` stops at its first red step, so a full gate that only reruns it finds one
  failure per run.** A gate spent three runs on `render --check`, `rules --render --check` and
  `layout --check` in turn. After a red doc step, run the rest of `DOC_CHECKS` by hand before the
  next run: `bun nv render --check`, `rules --render --check`, `links`, `layout --check`,
  `release --check`. See `tools/nv/cmd/verify.ts` `DOC_CHECKS`.
- **A second copy of the tree that shares a `CARGO_TARGET_DIR` runs the first copy's tests.** In
  `runtime-operations-agree`'s stage 4, a copy in WSL with one field changed passed a test that had to
  fail. Cargo printed `Finished` with no `Compiling` line, and a `touch` did not help. Give each copy
  a target directory of its own, and look for `Compiling nvs-runtime` before you believe the result. See
  `crates/nvs-runtime/src/ctx/current.rs`.
- **A local Miri run judges only the test it runs first.** With the installed nightlies, Miri on
  Windows and in WSL reports Stacked Borrows UB inside libtest's own name formatting. It appears after
  the first two tests of an nvs-runtime run, or while nextest lists the tests, so its stack names no Novis
  frame. Run one test by its full name with `cargo +nightly miri test` and read only that result. In
  `class-values`' first session, a json helper's fix was checked this way in WSL, at
  `/var/tmp/nvs-target-wsl-src/mnt-e-mwl` after `bun nv linux-test` synced it. A Miri timeout cannot
  be timed here: cut the `cfg!(miri)` input by a wide margin and let the next nightly judge it.
- **`git add <file> && git commit` commits everything already staged, and a writing subagent's
  `git mv` stages its moves.** A one-file Miri fix took 46 renames and deletions two subagents had
  staged in the same tree. While writing subagents run, commit a slice with `git commit -F <msg>
  <paths>`, which commits only those paths. See `9478fd2f66` and `crates/nvs-stdlib/src/granularity.rs`.
- **A whole-suite run grepped five ways is five whole-suite runs.** A close's gate stage spent
  about 20 minutes rerunning the conformance suite through a different `grep` each time, only to
  see other lines of one red. Write a run of minutes once to `.agent-tmp/<name>.txt` and grep the
  file. A red `bun nv suite --no-*-too` run already saves its output under `.agent-tmp/suite/` and
  names the failing cases, so read that log and run one named case alone.
- **An owning member's `apply` cannot throw, so a `let _ =` there drops the allocator's refusal.**
  `Core\Arr::padStart`/`padEnd` returned a short array for a run the process could not hold, and
  only two `count-shaped-producers-*` conformance cases saw it, at the gate. Build or reserve what
  can fail in `check`, and let `apply` only move it. See `crates/nvs-stdlib/src/arr.rs` `Padding`.
- **A test binary that `bun nv verify` reports as `exit 116` with no panic hit heap corruption.**
  116 is the low byte of Windows' `0xC0000374`, `STATUS_HEAP_CORRUPTION`, and it shows only when
  the tests run in parallel. Bisect the test list with `cargo test -q --lib -- --exact <names>`, a
  few runs per half. Miri cannot run on the Windows host, and the test binary run directly exits 127
  without cargo's `PATH`. The cause was a member that walked a borrowed value with no reference of
  its own. See `crates/nvs-runtime/src/owned.rs` `run_borrowed`.
- **A thread's `thread_live_bytes` does not show what a compile keeps.** The JIT compile added
  5.9 MB on the compile thread, but the artifact's object payload, built on the scoped `nvs
  artifact` thread, is freed there too, so the thread read +143 KB per compile. The units' bytes
  then showed as negative balances on whichever core freed them. Measure the step itself, around
  `nvs_codegen::compile` or a `Drop`, and not a thread's running balance. See
  `crates/nvs-cli/src/cache.rs`'s `compile_beside_object`.
- **A buffer filled by `resize` then `read` zeroes a whole block per fill, and a scale bench sees
  it as growth.** `readLine`'s read-ahead resized to 8 KiB before every read, so a short line paid
  for 8 KiB of zeroing and the slope read 1.26. Keep the buffer's length and track where the read
  bytes end. See `crates/nvs-runtime/src/ctx/held.rs`'s `ReadAhead`.
- **A test verify calls "failed alone as well" can pass under `cargo test`.** Verify reruns it
  with its own recording environment, `NVS_FOOTPRINT_LOG` and `LLVM_PROFILE_FILE` among them, and
  `cargo test` sets neither. Reproduce with the `covws` test executable and those variables set
  before reading the code for a cause. See `tools/nv/select/record.ts`'s `env`.
- **`nvs check --count` run from the repository root counts the repository's own `nvs.toml`.**
  Its configuration phase showed about 34,000 allocations, where a start with no `nvs.toml` of its
  own makes about 400. Run a start count from `.agent-tmp/`, with `target/debug/nvs.exe` on
  Windows (`target/debug/nvs` there is a Linux build). `run --count` prints its `phases:` line
  before the TLS client and the run, so a mark placed after the compile shows only through its own
  `eprintln!` of `phases::line()`. See `crates/nvs-cli/src/phases.rs`.
- **`cargo test --lib` runs none of `nvs-cli`'s tests, and says `0 passed` for every crate.**
  `nvs-cli` is a binary crate with no library target, so a test in `crates/nvs-cli/src/` runs under
  `cargo test --bin nvs -- <name>`. A goal check whose test lives there runs
  `cargo test --lib --bin nvs -- <name>`, or its `must run` fails with the test green.
  `until: gone crates/nvs-cli/Cargo.toml:[[bin]]`
- **A value `nvs run` reads off the context before `ctx.set_config` is the empty configuration.**
  The `--events` publisher took its configuration there, so its topics had no application and the
  `Core\Sse\Message` examples printed nothing, which only `floor-debt` caught. Read anything
  configured after `set_config`. See `crates/nvs-cli/src/main.rs`.
- **`bun nv try` runs the coverage build's `nvs`, not `target/debug/nvs`, so a runtime change is not
  in what it prints.** A refusal added to the decoder still showed the old property-count message.
  Run `cargo build --bin nvs` and then `NVS_BIN=target/debug/nvs.exe bun nv try <file>`, or
  `target/debug/nvs.exe test <case.nvst>`. See `tools/nv/cmd/try.ts`.
  `until: gone tools/nv/cmd/try.ts:covwsNvs`
- **A Docker Desktop restart in the middle of a test run makes the server examples fail with
  "deadline passed" or "failed to fill whole buffer".** Its port proxy still accepts on 15432 and
  16379 while the compose containers are down, so `examples.rs` thinks the servers are up. If
  `docker ps -a` shows `novis-db-*` with `Exited (255)`, run `docker compose -f
  tests/db/compose.yaml up -d --wait redis postgres` and run the test again. See
  `crates/nvs-cli/tests/examples.rs`.
- **Format with `cargo fmt --all`, never `rustfmt <file>`.** Plain `rustfmt` does not read the
  workspace's settings, so it rewrites lines CI's `cargo fmt --all --check` accepts. `cargo fmt
  --all --check` is the check CI runs, and it found `fuzz.rs` and `segments.rs` unformatted after
  sessions that ran only clippy. `until: gone tools/nv/cmd/ci.ts:cargo", "fmt`
  Run it in the stage that writes the Rust, not at the close. In `file-scan` stage 6, a late
  `cargo fmt` of `path.rs` made all 13 `Core\Path` members owe perf again, and six website stamps
  went stale.
- **A source edited while `bun nv bench-compare` builds its image can be skipped by the next image
  build.** The image's `target` is a cache mount, and cargo judges a crate fresh by mtime. A build that
  started before the edit compiles the old source into an artifact newer than the edited file, so the
  next build keeps it, and a changed signature fails to compile in a crate that did rebuild. `touch`
  each file you edited since the last image build before building again. See
  `benches/proxied/Dockerfile`. `until: gone benches/proxied/Dockerfile:target=/src/target`
- **An access violation in a Windows optimized build is located without a debugger by a temporary
  vectored exception handler, not by a backtrace.** The proof profile writes no PDB, so
  `std::backtrace` names only system frames. Install one with `AddVectoredExceptionHandler` in the
  test file. Print the record's address, its read or write target, `rsp`, and the TEB's stack bounds
  (`gs:[0x8]`, `gs:[0x10]`), then return `0` to keep searching. Bracket the fault with `eprintln!`
  probes in each `Drop`. Remove all of it before the commit. See `crates/nvs-host/src/stack.rs`.
  `until: gone crates/nvs-host/src/stack.rs:fn native_frame`
- **When most proof programs judge red with `exit 5` and correct output, a native teardown crashed
  at exit on Windows.** `5` is the low byte of `0xC0000005`. Git Bash shows it as `Segmentation
  fault`, exit 139, once you run the proof binary on one example with its output in a file. The
  debug binary may not crash, so a green `cargo test` proves nothing here. Run
  `bun nv proofs --id '<feature>' --run --show` on one red feature, then compare a run with the
  root `nvs.toml`'s `[queue] workers` at `0`. See `crates/nvs-cli/src/worker.rs`. `until: gone crates/nvs-cli/src/worker.rs:CONNECT_DEADLINE`
- **A PDF layout step that measures a box's content widths, then lays it out, is exponential in
  nesting unless each measurement is kept, and a by-name run of the stage's own test never shows
  it.** Auto-width tables measured each cell twice per level, so 20 nested tables spun the
  `render` suite for 600 s while every other test passed. Keep a measured width per atom for the
  pass, as `Cx::ranges` does, and run `layout_nested_past_the_depth_bound_throws` after any
  change to measuring. See `extensions/pdf/src/layout/table.rs`. `until: gone extensions/pdf/src/layout/table.rs:self.ranges.get`
- **An attack's memory `FATAL` is red past 1.5x its ceiling plus 8 MiB, and `bun nv proofs --overshoot`
  lists every reading, worst first.** See `tools/nv/proofs/run.ts`. `until: gone tools/nv/proofs/run.ts:OVERSHOOT_FACTOR`
- **A green `bun nv affected --run` leaves the proofs a change reaches owed, and `bun nv debt` pays them
  only once DONE is claimed.** A `Core` member change that turned an attack red passed the gate and
  then refused DONE. Before DONE, run `bun nv proofs --run --only '<member>'` for each member the goal
  changed. See `tools/nv/cmd/affected.ts`. `until: gone tools/nv/cmd/affected.ts:stay owed`
- **Never end a shell call inside a scratch git repository under `.agent-tmp/`.** The guard hook
  finds `tools/looper/main.ts` from the working directory's git root, so once the shell's directory
  stays in a nested `git init` folder, every later Bash call fails with *Module not found*, and
  removing that folder is refused while it holds the working directory. Run git in it with
  `git -C <dir>` or `cd <dir> && ... && cd <repo>` in one call. `until: gone tools/looper/main.ts:run(process.argv`
- **`hyper` reads the socket while a request's service is pending, once the body is done.** That
  read is its EOF probe (`mid_message_detect_eof`), and any socket wait armed on it closes a slow
  program with no reply. A served test that goes red only under load with an empty answer, or a
  client error like `no header section ended it`, is that shape. `Phase::Run` in
  `crates/nvs-server/src/io.rs` is the phase with no wait; a new phase change keeps the probe out of
  every idle wait. `until: gone crates/nvs-server/src/io.rs:Run,`
- **Git Bash rewrites a leading `/` argument into a Windows path.** `bun nv site --questions --stamp
  /install/server/` arrived as `C:/Program Files/Git/install/server/` and stamped nothing. Prefix the
  call with `MSYS_NO_PATHCONV=1`. `until: gone tools/nv/cmd/site.ts:--stamp`
- **A frame's size on Windows is measured, never guessed from the source.** No frame-size tool
  works on an MSVC build, and a guess cost a 5-minute release run: an 8 KiB buffer in a function
  with one caller was not in its caller's frame. A temporary probe that prints the distance from
  the task stack's base to a local, and the resident pages, at each step gives every frame's size
  in one run, as the reading in `crates/nvs-host/src/stack.rs` does. A by-value `Ctx` was the big
  frame each time. `until: gone crates/nvs-host/src/stack.rs:What a waiting request holds`
- **A recursive walk over the repository root overflows the stack in `target/`, and takes half a
  minute there.** A proof run leaves a folder thousands of levels deep under `target/proof/.nvsdata`,
  and `target/` has links back up the tree. `nvs test --list .` died with "has overflowed its
  stack" until both walks used a stack of their own and skipped linked and `CACHEDIR.TAG` folders
  (`nvs_test::is_cache_dir`). A new walk of a user's folder does the same.
  `until: gone crates/nvs-test/src/lib.rs:is_cache_dir`
- **`bun nv site --check` and `bun nv proofs --run` pick `target/release/nvs` before the debug
  build, and the release binary is rebuilt only at a goal's end.** Mid-goal they judge the code of
  the last goal, so a red names a bug already fixed and a green proves nothing about the change.
  Pass `--nvs target/debug/nvs.exe` to `site`, and run a single hostile case with
  `target/debug/nvs run <file>`. `until: gone tools/nv/cmd/site.ts:target/release/${exe}`
- **`bun nv proofs --run --only` with several ids crashes in `suiteLines` (`r.verdict` of
  undefined), because the pass has no result for one of the files.** Run one `--id` per call
  until it is fixed. `until: gone tools/nv/proofs/run.ts:pass.results.get(\`${what}:${f}\`)!`
- **A `--group` for `--record-perf` is one class, not a namespace.** `--group 'Core\Http'` measures
  only `Core\Http`'s own members, and `Core\Http\Client`'s stay stale. Take the classes from
  `bun nv proofs --gate --limit 0`'s list and give each its own `--group`
  (`tools/nv/cmd/proofs.ts`).
  `until: gone tools/nv/cmd/proofs.ts:--group`
- **`--record-perf` writes the ledger only when its run ends, so a run that is killed keeps
  nothing.** One run over 1062 features takes about four hours, and a background command stops at
  two. Record with `xargs -n 100`, so each run of 100 writes its figures. See
  `tools/nv/proofs/perf.ts` `writeLedger`.
- **A stale perf figure refuses every goal's DONE, whoever made it stale.** The floor check
  `ci-check` runs `bun nv proofs --gate`, so a handoff that leaves another session's stale `arr.rs` figures to them gets its
  DONE refused. Before `DONE`, run `bun nv proofs --gate --limit 0` and record each class it names.
  A `calibration did not measure anything` line means the machine was busy: rerun that class alone.
  See `tools/nv/proofs/collect.ts`. `until: gone tools/nv/proofs/collect.ts:changed since it was last measured`
- **Run `bun nv render` before `--record-perf`, never after.** A `lang:` figure hashes its whole
  reference chapter, and the chapter takes in each example's `about.md`. An `about.md` edited
  before the render makes a figure measured before it stale again, so the class is measured twice.
  See `tools/nv/proofs/collect.ts`. `until: gone tools/nv/proofs/collect.ts:changed since it was last measured`
- **A "comments only" change still makes a feature's perf figure stale when it touches a string.**
  The figure's hash drops comments but keeps every string literal of the implementing file, and a
  reference chapter is hashed whole. A sweep that rewrites a message or a panic text there turns
  the proofs gate and the page stamp red at the full gate's push. In the same commit, run
  `bun nv proofs --record-perf --group <class>` for each class the gate names, and
  `bun nv site --stamp <page>` once the page still agrees (`tools/nv/proofs/collect.ts`).
  `until: gone tools/nv/proofs/collect.ts:without comments, layout, test code`
- **A bench's closing `Bench::run` passes the same literal as its `// bench: iterations` line.**
  An edit to one alone makes the ramp skip the bench, and `--record-perf` counts against the
  wrong N, so a bench with no allocation fails `allocations 0` (`tools/nv/cmd/scaling.ts`).
  `until: gone tools/nv/cmd/scaling.ts:does not pass \`iterations\` as one literal`
- **`bun nv proofs --record-perf --group lang:concurrency` run in the background is killed as a
  `HANG:` at `no-colouring-i-o-just-waits`, and it appends nothing for the features it had already
  measured.** That bench's callgrind leg runs in WSL and prints nothing for over 90 s, and the hang
  watch counts only output for a tree with `wsl.exe` in it. Alone, in the foreground, it ends in about
  265 s. Record that feature alone with `--only`, then the others.
  `until: gone benches/members/lang/concurrency/no-colouring-i-o-just-waits.nvs`
- **`bun nv bench-compare` run with `run_in_background` is killed as a `HANG:` while Docker builds
  the `nvs` image.** looper's watcher (`tools/looper/src/jobs/hang.ts`) has no `OUTSIDE` rule, so a
  compile in Docker's VM looks idle. Run a row in the foreground with a 600 s timeout. A full
  record survives in the background, unpiped, once the image is built. `--profile wait` piped into a
  file dies the same way: `docker logs -f <id>` recovers it.
  `until: gone tools/looper/src/jobs/hang.ts:WAIT_LINES`
- **A new `benches/compare.json` changes nothing on the built comparison page until `bun nv render`
  copies it to `website/src/data/compare.json`.** `bun nv site --build` reads only the copy, so a
  chart new to the record shows its empty text. Run `bun nv render`, then build, and commit the copy
  beside the record. `until: gone website/src/lib/compare.ts:../data/compare.json`
- **The `looper` on `PATH` may be an older build with no `verify` subcommand, and run in the
  background it exits 0 with only a usage error.** Run `bun tools/looper/main.ts verify`, the
  project's own copy, and read the log for `✓ 1:` before you trust the exit status. See
  `tools/looper/main.ts`. `until: gone tools/looper/main.ts:verify`
- **`bun nv soundness --probe` runs the `covws` build, not the debug build you just changed.** After a
  lowering change, the probe reports the old binary's panic for every new cell. Run it as
  `NVS_BIN=<repo>/target/debug/nvs.exe bun nv soundness --probe`, with an absolute path, because a
  relative one is not found. See `tools/nv/cmd/soundness.ts`.
  `until: gone tools/nv/cmd/soundness.ts:covws`
- **`bun nv try` runs the `covws` build too, so a case can pass or crash for an old binary.** A new
  attack panicked on a hole the change on disk had already closed, and a subagent reported passes
  from the same stale build. Run it as `NVS_BIN=target/debug/nvs.exe bun nv try <files>` after
  `cargo build`. See `tools/nv/cmd/try.ts`. `until: gone tools/nv/cmd/try.ts:covwsNvs`
- **`bun nv proofs --id` reads the roster from `target/release/nvs`, which no build of yours refreshes.**
  A `Core` member added since the last release build prints `no feature '…'`, which reads as a quoting
  mistake. Pass `--nvs target/debug/nvs.exe`, or run `bun nv proofs --record-perf --group '<class>'`,
  which rebuilds the release binary first. See `tools/nv/cmd/proofs.ts`.
  `until: gone tools/nv/cmd/proofs.ts:const nvs = bin?.path ?? binary(named);`
- **A balance that grows by a fixed amount per spawn is a buffer freed on the scheduler's stack.**
  A task's turn charges its tree and the scheduler's stack charges none, so a `Vec` a task fills and
  the scheduler `mem::take`s is never credited back (`drain_pending`, 1.8 KB per connection). A debug
  test that spawns many children and reads `budget::live_bytes()` finds it in seconds, as the one
  below in `crates/nvs-host/src/scheduler.rs` does.
  `until: gone crates/nvs-host/src/scheduler.rs:a_parent_that_spawns_and_outlives_many_children_stays_flat`

## Writing a test case

- **Before you trust a green comparison of generated programs, count how often the change you test shows in the
  output.** In `generated-programs-agree` stage 4, 80 projects agreed after an edit, and no edit of a function had
  changed any output, so a stale cache would have passed. The test now asserts that each edit changes the output.
  See `crates/nvs-cli/tests/generated_projects.rs`.
- **A host test that opens a webview with a frame greps the editor's log for
  `ERR_BLOCKED_BY_RESPONSE`, because the extension host cannot see inside the frame.** In
  `viewer-finds-services` stage 6, the debug viewer panel had opened empty in the desktop editor
  since it was added, while its host test passed. `frame-ancestors vscode-webview:` failed against
  the workbench's own `vscode-file://vscode-app` window, and only the log line named it. On Windows,
  an `after` that kills a child also waits for its `exit` before it deletes the child's files. See
  `editors/vscode/test/host/debugviewer.test.ts`.
- **A commit that starts counting work some code already did runs every test that bounds that
  count.** In `edit-served-in-200ms`, a stage 7 commit made a reload's look count its reads, and
  `a_body_edit_hashes_only_the_file_it_changed` stayed red for three stages until the close ran
  it. It had counted 1 only because the look's hash of the moved file was uncounted. Grep the
  tests for the count's name (`"hashed"`) and run each by name. `git bisect run` over a script
  under `.agent-tmp/` found the commit in about 20 minutes. See `crates/nvs-cli/src/script.rs`,
  `unmoved`.
- **A lend test needs `$this->p = $this->m($this->p);`, and it must fail on the old code first.**
  In `edit-served-in-200ms`'s stage 3, a closure that passed its captured value and a call
  `$this->m($this->p)` both made no lend site, and the new test passed with the fix reverted. A
  slot lend is a slot read, the call, and the store back to the same slot. Revert the fix once and
  see the test fail. To find why a reuse lowers every file, log each `None` of `Reusable::reuse`,
  `link` and `lend_to_callees` to a file and run work-matrix with `--exe`. See
  `crates/nvs-ir/src/ownership.rs`, `Lend::of_subject`.
- **When a zero-growth case moves by a few bytes, print the index's records at each rest before
  you trace blocks.** In `lean-front-end`'s stage 9, a blocks trace of
  `a_disk_change_grows_nothing` named one `surface::Row` clone, 24 bytes against 23, and a
  session took it for a kept copy. A rest trace of `Helper`'s record showed the record itself
  was stale: `ParseCache::hashes` gave an older text's rows at the same file id. Print each
  record's symbols at rest, behind a variable, first. See `crates/nvs-lsp/src/parse_cache.rs`.

- **A `Thrown` a test takes with `Ctx::take_thrown` is read and dropped before its `Ctx` is.** In
  `case-options-and-retry-hints`' stage 2, a helper returned the `Thrown` and let its `Ctx` drop.
  The context owns the class table the exception's descriptor points into, so one run in three
  aborted with `ptr::copy_nonoverlapping`'s precondition and no backtrace. Read what the test needs
  inside the helper, as `db_error_retry` does. See `crates/nvs-stdlib/tests/queue_sqlite.rs`.

- **A new `Core` member or class joins two roster tests, and only `cargo test --lib` as a whole
  finds them.** In `keyed-push-races`' stage 2, `Core\Test::pushedJobs` and `Core\Test\PushedJob`
  landed with their own tests green, and the `kept` check then failed on three others. A new
  `Core\Test` member that asserts nothing joins `asserting_members` and moves its count in
  `crates/nvs-stdlib/src/test.rs`. A new class with instances gets a decision in
  `crates/nvs-stdlib/src/added_slot.rs`. Add both in the slice that adds the member.

- **`nvs_repo::scratch` returns a guard that deletes its folder on drop, so a helper that makes a
  file in it returns the guard too.** In `compile-off-the-core`'s stage 1, a helper returned only
  the entry's path. The compile found no file, so a test held at a `stop_point` waited forever and
  ran past ten minutes. Return `(Scratch, path)`, and wait on a hold with
  `Held::reached_within` where a failure must not hang. See `crates/nvs-cli/src/script.rs`,
  `marked_entry`.
- **A debug spool line's `writer` ends in the order its thread first wrote, not in the core's
  index, so a test that needs a core compares writers.** In `accept-fair-share`'s stage 2, the
  `jobs` tests expected writers ending in `0..4` for four cores and got `1..5`, because
  `writer_id` counts threads as they open a writer. Two lines with one writer ran on one core, and
  that is all a writer tells a test. See `crates/nvs-runtime/src/spool.rs`, `writer_id`.
- **A keep-alive test client that retries after a close hides a server that never answered, so
  time every request and print the slowest one per round.** In `heap-corruption-guards`' stage 3,
  the release soak was green while one request in four rounds waited 75 s, the keep-alive timeout,
  and then passed on the retry. Only a per-round slowest-request line showed it. See
  `crates/nvs-cli/tests/release_soak.rs`, `Client::send`.
- **A comment added above a reject case's code moves every line its expected errors name, so a
  text-only review reruns each case it edits.** In `class-values-stay-home`'s stage 3, a newcomer
  review added one comment line to a reject case and ran nothing. The close found it red, with each
  `--> case.nvs:N:1` and `N |` one line short. Rerun every `.nvst` a comment pass touched, by name.
  See `tests/conformance/reject/a-class-reference-inside-an-array-or-a-shape-is-no-type-test-target.nvst`.
- **A goal's `## Handoff` is replaced by an anchor that is unique in the file, never by `### Backlog`
  alone.** In `class-values-stay-home`'s stage 3, a standing decision that named `` `### Backlog` ``
  took the new handoff, and the file held its stages and handoff twice. Anchor on `## Handoff` up to
  the end. See `docs/goals/class-values-stay-home.md`.
- **`openssl s_server` writes its connection report to standard error, and only in a mode such as
  `-rev` that reads data.** In `post-quantum-hybrids`' stage 1, a case read stdout for `Peer Temp
  Key:` and hung, then found only the session-cache totals there. `ACCEPT <address>` is on stdout
  with `-accept 127.0.0.1:0`. The report is on stderr once a line is sent. See
  `crates/nvs-host/tests/tls_interop.rs`.
- **The language server rests only after work, so a test that waits for its first rest line before
  any edit hangs to the client's bound.** In `lsp-analysis-child`'s stage 3, three ceiling tests
  waited 120 s for `at rest: freed memory returned` right after `initialize`. `lsp_server`'s
  handshake consumes `initialized`, so no message set the loop busy. Open a document first. See
  `crates/nvs-lsp/src/server.rs`, `Rest`.
- **Two tests in one binary that pass the same case name to a scratch helper keyed by the process
  id share one folder.** In `option-marks` stage 4, `capture_window`'s heap test and window test
  both started a server named `window`. Each deleted the other's folder and configuration, and the
  red looked like a load problem for two sessions. Before you call a red "under load", check the
  case names its binary passes to its folder helper. See `crates/nvs-cli/tests/capture_window.rs`.
- **A `heap 1` reading at rest must not count the endpoint's own earlier connection.** In
  `option-marks` stage 4, the answer and deadline threads of the connection before were still
  alive under load, so two readings differed by about 170 bytes. A reading now joins them first.
  See `crates/nvs-cli/src/reload_endpoint.rs`, `others_ended`.
- **A test that asserts several bounds in a loop stops at the first, so the gate names one red
  where there are more.** In `option-marks` stage 4, `start_cost` failed on `configuration`. Once
  that was fixed, it failed on `collection`, which had been over since the same commit. Before you
  fix one bound, print the whole `phases:` line and compare every figure with its bound. See
  `crates/nvs-cli/tests/start_cost.rs`.
- **A `.lspt` case's own `case.nvs` can never be an autoloaded class file.** A scan and a probe
  name a file by its stem, and `case` is no class name. In `autoload-features` stage 7, a lens on a
  route in an autoloaded folder showed no program at all until the case asked another file with
  `codeLens in=<path>`. A program that should serve the route also needs a router call or a name
  that loads the class, or it never scans the folder. See `crates/nvs-lsp/src/case.rs`.
- **A fake Windows pipe server whose client closes at once never ends its `accept` thread.** In
  `file-scan` stage 1, the nightly's Windows shard hung two hours on a `nvs reload` case: the
  client checked the pid and closed before the thread reached `ConnectNamedPipe`, which then saw
  `ERROR_NO_DATA` and waited for a next client. A case the client never talks to binds the
  endpoint and starts no thread. See `crates/nvs-cli/tests/reload_outcomes.rs`.
- **A development server's log prints a record's message and none of its fields.** In
  `incremental-reload` stage 5, a test read `checked=` off a `program reloaded` line and found
  only `[info] program reloaded`. Write `[log] format = "json"` beside `mode = "development"`
  when a test reads a record's counts. See `crates/nvs-cli/tests/incremental_reload.rs`.
- **A test that reads the store after `nvs reload` waits for `program stored` first.** The store
  writes follow the reply. In `edit-served-in-200ms` stage 3, the oracle read the store at once,
  missed the last edit's entry in about one run of six, and a session hunted a wrong write. Count
  `program stored` before the edit and call `stored_after(count)`. See
  `crates/nvs-cli/tests/incremental_reload.rs`.
- **A path a compile read is not the parse cache's key.** In `incremental-reload` stage 5, the
  entry's `Read` path, canonicalized, missed the cache's key, so every reload checked the entry
  again. Settle an `nvs_lsp::Session` from the source map's own paths. See
  `crates/nvs-cli/src/main.rs`.
- **A viewer browser test waits on the final state, not on an element the loading state shares.**
  In `mail-complete`'s acceptance, `mail.browser.test.ts` waited for `.mail-one .note`, which the
  page's `Loading.` note also matches, and a DONE was refused on the race. Wait on the note's text
  being other than `Loading.`. See `viewer/test/mail.browser.test.ts`.
- **A `--RUN-- test` case's result line pads the test name to a column, and `%f` does not take
  the spaces.** In `mail-complete` stage 8, a new case copied `name     %f ms` from another case
  with a longer name and failed on the spacing alone. `bun nv suite` names only the failing case:
  run `target/debug/nvs.exe test <case>` to see the diff, and copy its spacing. See `tools/nv/cmd/suite.ts`.
- **A `.nvst` case with `--GET--` never sees what the server adds to a body.** It runs through
  `nvs run`'s request emulation, which writes to standard output and never runs the isolate's
  finish path. In `deeper-debug-records` stage 7, three cases for the `[debug] inline` block got
  only the page and had to become served tests. Pin a body the server finishes, such as the inline
  block or a style nonce, with `Served::serving` in `crates/nvs-cli/tests/request.rs`. See
  `crates/nvs-host/src/isolate.rs` `flush_inline_debug`.
- **`nvs_repo::scratch()` returns a guard that deletes its folder when it is dropped.** In
  `debug-viewer-flagship` stage 5, a helper returned only the path of the index it wrote, and the
  test then failed with `CannotOpen`. Return the `Scratch` with the path and keep it bound as
  `_dir`, never `_`. See `crates/nvs-cli/src/debug/api.rs` `index_of`.
- **`allocation_policy.rs`'s `member(symbol)` allocates, because it builds the list of every
  registered symbol on each call.** A roster test that called it inside the counting window counted
  10 allocations per call, and the member under test spent none. Resolve every member before the
  window opens, or once in a `OnceLock`. See `crates/nvs-stdlib/tests/allocation_policy.rs`
  `properties_of`.
- **A directory of programs run by `nvs test <dir>` has the folder above `<dir>` as its program
  folder, because the snapshot's entry is the directory and `app::folder` takes its parent.** A
  `--since` case expected a file beside the directory to count as outside the program's folder,
  and it counted as inside. Put the directory one level down, as `lib/app/`. See
  `crates/nvs-cli/tests/since_selection.rs` `app`.
- **A new `.nvs` example, attack or bench is a formatter corpus file, and `nvs-fmt::identity`
  fails on every CI leg when it is not written as the formatter writes it.** Six `Core\Test\RunResult`
  proof files used `else if` and `{stdin: ...}`, and one push run went red on all four test legs.
  Run `bun nv nvs-fmt <paths>` on each new file before its commit. See `crates/nvs-fmt/tests/identity.rs`.
- **A test that starts `nvs serve` and reaches its reload endpoint fails only on macOS when its data
  folder's path is long.** The endpoint `run/serve-<pid>-<ms>.new` must fit 103 bytes there, and
  107 on Linux, so `nvsdata-<pid>-<n>/case/` passed on Linux and failed every macOS case. Use
  `nvs_repo::scratch_private_for_socket`, which checks the length. See
  `crates/nvs-cli/tests/reload_command.rs` `data_folder`.
- **Two helpers that build a scratch folder from a caller's short name collide when two tests pass
  the same name, and the tests run in parallel threads of one process.** `moded("plain")` and
  `linked("plain")` both made `completion-values-<pid>-plain`, and one deleted the other's folder
  partway: `create_dir_all` failed one run in a few. Put a process-wide counter in the folder name.
  See `crates/nvs-lsp/tests/completion_file_values.rs` `Workspace::new`.
- **An `.lspt` cursor in an unfinished statement inside a `{ }` body resolves to `Block`, and the
  coverage gate then owes a case for every other request at `Block`.** A completion case wrote
  `echo $tag-><|>` inside a `foreach` body, and `cargo test --test coverage` named nine empty cells.
  End the statement with `;`, so the cursor resolves to the member access. See
  `tests/lsp/completion/a-key-from-a-map-completes-its-class-methods.lspt`.
- **The cycle collector runs only near the request's memory ceiling, so a test of cycles under no
  ceiling grows with every cycle.** A test compared the peak of 200 and 2,000 map-and-node cycles and
  failed with code that was fine; a plain class grows the same way. Hold the run to a ceiling far
  below its cycles' total with `ctx.set_memory_limit` and assert it finishes. See
  `crates/nvs-codegen/tests/revocable.rs` `a_cycle_of_a_map_and_its_member_is_reclaimed_cleanly`.
- **A `--GET--` case fills `Core\Html::later` slots with no host, on the request's own context.** A
  slot there sees everything the main script sees, and under a real host it sees none of the request.
  `session-a-read-inside-later-or-after-response-compiles.nvst` passed while every session read in a
  served slot threw. Test what a slot reads with a routed case through `Core\Test::request`. See
  `crates/nvs-runtime/src/later.rs` `assemble`.
- **A `.lspt` case whose code does not compile can pass for the wrong reason.** A case wrote
  `$shop = new Shop();` with no declaration, so its calls resolved to nothing. Its `none` expectation
  passed, and the index listed no call. Run `nvs check` on a case's code before trusting a `none`.
  See `tests/lsp/actions/a-parameter-whose-callers-differ-is-offered-no-type.lspt`.
- **Examples in one folder share its `disk` and run at the same time.** An example that printed
  `Storage::list` of the whole disk also saw a file its sibling had just written, and `floor-debt`
  went red on a refused DONE. An example that writes to a shared disk reads back only its own keys.
  See `docs/examples/core/Storage/delete/03-remove-old-exports.nvs`.
- **`Unit::call_static` gives the callee the caller's reference to each argument.** A test that
  passes a string, object or array and then reads `Value::refcount` sees one fewer holder than it
  expected, and once the callee's copies are released it reads freed memory. Keep a second holder
  in compiled code, such as a static property the method that made the value also writes, as
  `compiled_code_and_the_runtime_agree_on_the_count_word` does. See
  `crates/nvs-codegen/tests/refcount_calls.rs`.
  `until: gone crates/nvs-codegen/tests/refcount_calls.rs:compiled_code_and_the_runtime_agree_on_the_count_word`
- **A test a goal's acceptance names must not be `#[cfg(unix)]`.** The loop's acceptance runs on
  the Windows host, where a Unix-gated test does not exist, and the check fails as "did not run and
  pass". A DONE was refused for that. Gate only the assertion that differs by platform, as
  `a_short_read_parks_the_next_read_on_edge_triggered_platforms` does (`crates/nvs-host/src/net.rs`).
- **An `assert!` in a serve case's client thread hangs the case.** The panic ends the thread before
  it calls `end_the_loop`, so `run_until_idle` waits on the accept loop until the run is killed, and
  the failure is never printed. Record each wrong answer, end the loop, and assert after
  `client.join()`, as `a_static_request_makes_no_file_call_on_its_core` does
  (`crates/nvs-server/src/serve.rs`).
- **A test task that waits in a loop of `suspend_current(Waiting::Yielded)` hangs `run_until_idle`.**
  A yielded task goes back on the run queue, so the queue never empties and the reactor never
  polls to wake the task it waits for. One such stream test ran for two hours with no output. Park
  the waiting task with a `RemoteWake` the other task drops, as
  `a_read_that_parks_pays_no_streak_check` does (`crates/nvs-host/src/net.rs`), and run a new test
  alone from its binary under `timeout 60` first.
  `until: gone crates/nvs-host/src/net.rs:fn a_read_that_parks_pays_no_streak_check`
- **A `#[cfg(test)]` helper above a module's `mod tests` cuts every source scan of that file
  short.** Many scans, the capability guard among them, read a file up to its first
  `#[cfg(test)]` line, so they never see the shipped code below such a helper. Put a test helper
  inside the test module, as `cache::tests::memory_held` is (`crates/nvs-stdlib/src/cache.rs`).
  `until: gone crates/nvs-stdlib/tests/capability.rs:line.trim_start() != "#[cfg(test)]"`
- **A use-after-free test on Windows needs about a thousand same-size allocations after the free.**
  The Windows heap does not hand a freed block back at once, so a fill of 16 strings left the freed
  property's bytes intact and the test passed with the fix switched off. Fill with 1024, never
  build the expected answer by concatenation (it can land in the freed block and match), and switch
  the fix off once to watch every row fail. See `crates/nvs-codegen/tests/borrowed_reads.rs`.
  `until: gone crates/nvs-codegen/tests/borrowed_reads.rs:fn statement`
- **The fill goes after the free, and the free is often when a callee returns.** A value a
  `PropertyGuard` or `toString` frees is still held by that call's own argument, so it is freed
  when the call returns. A fill inside the call runs first and the test passes with the fix off;
  fill in a later statement. A memory stop cannot reach a `new` with no constructor:
  `nvs_object_new` returns no status. See `crates/nvs-codegen/tests/borrowed_reads.rs`.
  `until: gone crates/nvs-codegen/tests/borrowed_reads.rs:fn a_property_guard_cannot_free_the_value_being_stored`
- **A `PropertyGuard` that stores to its own guarded property runs again, and the test dies of a
  stack overflow.** Give the guard a flag the program sets just before the store under test, and
  clear it first thing inside. See `crates/nvs-codegen/tests/borrowed_reads.rs`.
  `until: gone crates/nvs-codegen/tests/borrowed_reads.rs:fn a_guarded_element_store_keeps_its_key_and_array_alive`

- **A heavy `nvs serve` test answers `503` under a full nextest run, and passes alone.** Every
  server pins its workers to the first CPUs, so a test run's servers all share CPU 0. A starved
  worker misses the watchdog's five-second margin, is reported wedged (`the core is not turning`
  in its stderr), and admission sheds it. Set `[server] watchdog_margin` to the case's answer
  bound, and reproduce with copies of the test beside `yes > /dev/null` hogs in WSL. See
  `crates/nvs-cli/tests/serve_isolation.rs`. `until: gone crates/nvs-cli/tests/serve_isolation.rs:const WATCHDOG_MARGIN`

- **An lsp test that edits an open library file cannot see a stale result for that file's lender.**
  The open file's own analysis borrows the first lender's map and indexes that program's files again,
  so a stale result for that program files nothing, and the test passes with the check it guards
  turned off. Edit a method that a later program calls, and turn the check off once to see the test
  go red. See `crates/nvs-lsp/tests/incremental.rs`. `until: gone crates/nvs-lsp/tests/incremental.rs:an_edit_during_a_parallel_index`

- **A `tests/walk.rs` count of a request after an edit races the idle workers if the test waits for
  the edit's publish first.** Once the publish is out, the server is idle and its workers settle the
  queue, so the request finds a different part of it settled on each run. Send the edit and the
  request back to back, as the `stops` and `no-settle` tests do: the request then runs the edit's
  check first, the same at every size. Several measured requests go back to back too
  (`Client::measure_all`). See `crates/nvs-lsp/tests/walk.rs`. `until: gone crates/nvs-lsp/tests/walk.rs:fn no_request_waits_for_the_whole_queue`

- **`a_burst_of_edits_and_reloads_ends_serving_the_last_edit` can go red under load with
  `compiled 0`.** In `editor-at-speed` stage 11 its record read `checked 0 compiled 0 reused 46`:
  the compile after a stopped one reused the function the stopped one compiled, which is less work,
  not a bug. Raising its bound to `compiled <= 1` was refused as loosening a test and waits on the
  user. Rerun it alone before chasing it. See `crates/nvs-cli/tests/incremental_reload.rs`.

- **A `.scale.nvs` ramp cannot guard the growth of native code.** It judges interpreted statement
  counts, so a bench that makes one native call per size reads `size flat` whatever the call costs,
  and no CI job runs callgrind. A growth property of a native path is guarded by a step count read
  in a test (`find_counted` in `crates/nvs-stdlib/src/str.rs`), or by a cost per item at two sizes
  measured in the same run. See `tools/nv/proofs/perf.ts`. `until: gone tools/nv/proofs/perf.ts:size_growth_clock`

- **A stopped `nvs serve` never force-unwinds a parked task, so a server test cannot reach a
  teardown crash in `Task::force_unwind`.** A core's serving loop turns until nothing is parked, and
  a task parked inside a script stands on a helper frame and is forgotten at the scheduler's drop.
  Such a test stays green with the fix undone. Reach the unwind through `nvs-host`'s
  `tests/forced_unwind.rs`, or a cancel of a task with no script on its stack, and see it red first
  with `native_frame` set to `inline(always)`. See `crates/nvs-cli/src/serve.rs`.
  `until: gone crates/nvs-cli/src/serve.rs:Ok(report) if report.parked > 0 => {}`
- **`bun nv proofs --bless` rewrites an example's `.out` and not a `.nvst`'s `--EXPECT--`.** Handed a
  case, it runs the case as a program and fails with `'--events <FILE>' cannot be used with '--peer
  <FILE>'`, which reads like a CLI bug. When a message changes, bless the examples with it, edit each
  case's `--EXPECT--` with Edit, and run the cases once with `target/debug/nvs.exe test <paths>`.
  `until: gone tools/nv/cmd/proofs.ts:--bless`
- **`--bless` on a `// proof: exit 1` example accepts a compile error.** A program that does not
  compile also exits `1`, so `--bless` writes an empty `.out` and the proof passes. Run such an
  example once with `target/debug/nvs.exe run <file>` before trusting what `--bless` wrote.
  `until: gone tools/nv/cmd/proofs.ts:--bless`
- **A rewrite of `Class::method(...)` by pattern also hits a call written with elided arguments.**
  A diagnostic or a `--TEST--` line that says `parent::constructor(...)`, `Core\Html::escape(...)` or
  `Bench::run(...)` means the call, and dropping the `(...)` there changes what it says. Rewrite from
  `git show HEAD:<file>` with a list of the calls to keep, then run the touched cases once. See
  `crates/nvs-syntax/src/parser/expr.rs`. `until: gone crates/nvs-syntax/src/parser/expr.rs:names_a_method`
- **A test that passes alone and fails in the suite is shared state, and the first suspect is a
  pool.** A `UNIQUE` failure on a row a test wrote into its own `:memory:` database was another
  test's database, handed back by the per-core connection pool. Run the failures alone with
  `--rerun-failed` first; a pass there means two tests meet in a pool, a file or a shared table.
  See `crates/nvs-stdlib/src/db/pool.rs`. `until: gone crates/nvs-stdlib/src/db/pool.rs:is_private`
- **`ExprTypeTable::local_ty` finds no parameter of an arrow function.** Only a block body records
  its locals, so a lookup by the parameter's name falls back to the enclosing body and returns
  `None`. A lowering match that worked on `=> { return …; }` missed `=> expr`. Read a parameter's
  written type with `declared_ty(param.ty.span)`. See `crates/nvs-types/src/expr/calls.rs`
  `record_locals`.

## Splitting a file

## Writing Novis
- **A test case reads a caught error's text as `$e->message`, and loops over a declared
  `array<uint>`, never a literal.** `getMessage()` is `E0405`, and `foreach ([0, 9] as uint $l)`
  gives `mixed` items (`E0401`). A variable declared in one `foreach` body is declared again in the
  next one (`E0406`). In `zip-writer` stage 2,
  `tests/conformance/core/compress-a-level-is-the-codec-s-own-number.nvst` took three runs for these. Run the case
  with `target/debug/nvs.exe test <file>` to see the diagnostics; `bun nv suite` prints only RED.
- **A slot added to a `Core` class's `slots` list also goes into its `SLOT_TYPES` row in
  `crates/nvs-stdlib/src/instance.rs`, or every program panics at startup.** The build and clippy
  stay green. In `request-query-and-mount-name`'s stage 2, `Core\Request\Mount` gained `name`, and
  3608 conformance cases failed with "has 3 declared field slots but 2 stated slot types". Grep
  `SLOT_TYPES` for the class when you add a slot.
- **A `Core` getter returns `crate::instance::read_slot`, never `crate::instance::slot`.** `slot`
  borrows, so a getter that returns it hands Novis a value with no reference of its own. A `uint`
  slot hides this. In `mail-try-later` stage 4, the second `lastError()` call on one
  `Core\Queue\JobStatus` ended the process with heap corruption (`-1073740940`). See
  `crates/nvs-stdlib/src/instance.rs` `read_slot`.
- **A `CoreTy::Shape` lowers to `Ty::CoreShape`, the options-bag type a call writes, and `->` cannot
  read it (`E0495`).** In `class-query`'s stage 3, `$m->attribute` on an entry of
  `FoundClass::matches` failed this way. A type a program reads back is turned into a `Ty::Shape`
  by `readable` in `crates/nvs-types/src/core_lib.rs`, in both the base and the class build.
- **A `foreach` row needs its type or `var`: `foreach ($rows as var $row)`.** A test fixture that
  writes `as $row` fails to parse (`E0101`). See `crates/nvs-types/src/program.rs`'s test module.
- **A `Core` reader that returns `CoreTy::Blob(Qual::…)` compiles to plain `bytes`, even with
  `TextOrigin::Source`.** `Blob` and `Text` are parameter types, and `has_plain_text` reads only
  `Str` and `Bytes`. In `mail-receive` stage 1, `Core\Mail\Attachment::bytes()` was untainted this
  way. A return type is `CoreTy::Str` or `CoreTy::Bytes`, and a conformance case that binds it to a
  plain variable pins the taint. See `crates/nvs-stdlib/src/registry.rs` `has_plain_text`.
- **The reverse: a `CoreTy::Str` return with `TextOrigin::Unmarked` is `tainted string`.** A
  reader whose text is not tainted, such as a listed name, returns `CoreTy::Text(Qual::Neutral)`,
  as `Core\IO::list`'s row does. In `file-scan` stage 3, `Core\IO\Entry::path()` was `Str`, and
  `Core\IO::size($entry->path())` did not compile in the first example that used it. Run one
  example that passes a new member's string to a path sink before you commit the class. See
  `crates/nvs-stdlib/src/registry.rs` `TextOrigin`.
- **A new `Core\Str` member needs its symbol in `str.rs`'s `address` match as well as its
  `CoreMethod` row.** The unit test calls the helper directly and passes, but every program then
  panics at registry build ("registers `…` with no implementation address"), so a suite run shows
  thousands of cases red at once. Add the `"nvs_core_str_…" => return Some(….entry())` arm beside
  its neighbour's. `until: gone crates/nvs-stdlib/src/lib.rs:with no implementation address`
- **The published corpus calls `Core\Test::answerHttp`, `answerSocket`, `tlsSession` and
  `answerCli` at the top of `nvs run` programs.** Hundreds of examples, attacks and benches answer
  their own outbound calls that way, so a goal item to make them throw "outside a test" broke them
  all. They throw only in work a server runs. Grep `docs/examples`, `tests/hostile` and `benches`
  before narrowing a `Core\Test` member. See `not_in_a_server` in `crates/nvs-stdlib/src/test.rs`.
- **A proof with a `.nvsr` beside it is a request, so `Core\Test::answerHttp` throws there.** Two
  `Novis-Rest-Session` examples went red only in `floor-debt`, after the goal's DONE. Build the value
  the call would return, or make the program `// proof: test` and fake the reply inside the request a
  `Core\Test::request` sends. See `docs/examples/package/Novis-Rest-Session/03-*.nvs`.
- **In a namespaced file, `Iterator<int>` names `<Namespace>\Iterator`, and `\Iterator<int>` is
  E0240.** A generator written into `apps/registry/src/App.nvs` failed E0441 and E0303 twice before
  it reached the compiler. Add `use Iterator;` under the `namespace` line, as
  `extensions/spreadsheet/nvs/Reader.nvs` does. See that file's head.
- **`Core\Script::arguments()`'s strings are `tainted`, and `as` cannot target a tainted type.**
  `as array<string>` fails `E0401` and `as array<tainted string>` fails `E0711`. Convert to
  `array<mixed>`, then each value `as string`, which gives a `tainted string` to declare as one.
  `docs/examples/config/schedule/02-work-that-runs-on-a-server-event.nvs` is the shape.
- **In a `jsonAs<{...}>` shape, `key: ?T` means the key must be there and may be `null`; a key a
  server may leave out is `key?: T`, read with `??`.** `expires_in: ?int` type-checks and then
  throws "2 value(s) of `$shape{...}` did not match" on a token reply without `refresh_token`.
  Comparing a `key?: T` field with `null` is E0466, so read it as `$reply->key ?? ''`. Namespaced
  code imports `RuntimeError` with `use RuntimeError;`, since `\RuntimeError` is E0240.
  See `packages/rest/src/Token.nvs`. `until: gone packages/rest/src/Token.nvs:refresh_token?: string`
- **A script under an app's `jobs/` runs on every `Core\Test::request` of `nvs test <app folder>`,
  so each request answers `500` with no body.** The folder's generated entry requires every file no
  other file requires, and the request runs that entry. It shows as "`Response::sendJson()`: the program
  wrote no body" in every test that signs up; `apps/registry` was red from its first `jobs/` file
  until the runner ran `public/index.nvs` alone. Prove it by moving `jobs/` aside for one run.
  `until: gone docs/goals/registry-service.md:A test request runs the request entry`
- **A scheduled script's `[[schedule]]` must be `scope = "host"` in an app with no shared store,
  and `nvs check <app folder>` reads every entry file at once.** `fleet` is E0611 at boot. A
  `jobs/` script with the same `autoload` line as `public/index.nvs` was E0315 until the checker
  took same-root lines as one home, and the per-file `nvs check` a session ran never showed it.
  Check an app with a new entry file by its folder: `nvs check apps/<app> --config apps/<app>/nvs.toml`.
  `until: gone crates/nvs-hir/src/autoload.rs:the same roots are one place`
- **Every byte added to a `Core\Test` ledger entry is paid once per assertion for the whole of an
  `nvs run`, because nothing empties the ledger outside a test.** Stage 2 of `diagnostic-records`
  added two record nodes per failed comparison, and a hostile proof that catches a million failures
  hit the memory ceiling; only the goal-end `floor-debt` ran it. Keep anything a runner alone reads
  behind `Ctx::owned_by_test`. See `crates/nvs-runtime/src/ctx/error.rs`.
  `until: gone data/gaps/nvs-runtime/an-assertion-outside-a-test-grows-the-ledger.json:goal`
- **`nvs test apps/<app>` from the repository root reads the root's `nvs.toml`, not the app's**, so
  every `Core\Db::connect` fails with "`db.connect` ... is not granted" and the app's tests look
  broken (`apps/notes` fails the same way). Pass `--config apps/<app>/nvs.toml`. And `Core\Regex`
  takes no `tainted` subject, so validate request text with
  `Core\Str::trim($text, {characters: ...}) == ""` and `Str::split`.
  `until: gone crates/nvs-config/src/resolve.rs:never a walk upward`
- **An app's tests pass while every request under `nvs serve` is refused a read.** With no
  `[capabilities.fs] read`, `nvs test` reads any file and a request reads only the entry's folder,
  so a request's `IO::read("../known.toml")` gave `500` every time, and a
  `catch (RuntimeError)` around a read hides the refusal completely. Name each file a request reads
  outside `public/` in `read`, and run the app once under `nvs serve`. A relative `read` entry is
  read from the folder of the `nvs.toml` that has it, so a copy elsewhere needs full paths.
  `until: gone crates/nvs-config/src/capability.rs:fn default_of`
- **A route's `catch (RuntimeError)` turns a session error into an ordinary 400.** `apps/registry`'s
  sign-up failed as "the passkey could not be checked" when the session threw underneath. Two more
  there: rows a `Core\Test::request` writes outlive `#[Test(db:)]`'s rollback, because the request is
  its own run, and an arrow closure appending to an outer array appends to a copy. See
  `apps/registry/src/App.nvs`. `until: gone apps/registry/src/App.nvs:catch (RuntimeError`

## Divergences

- **For a CommonMark construct, check current cmark's source before you patch the engine to
  match comrak.** comrak copies cmark-gfm, which forked cmark before several fixes. A link title's
  `\"` (cmark issue 607) and `---` under a paragraph of definitions alone are two of them. One
  patch followed comrak there, and the next session reverted it. Read
  `gh api repos/commonmark/cmark/contents/src/<file> --jq .content | base64 -d`, and use
  cmark-gfm only for a GFM construct (decisions 17 and 19 in `docs/goals/markdown.md`).
  `until: gone fuzz/fuzz_targets/markdown_comrak.rs`
