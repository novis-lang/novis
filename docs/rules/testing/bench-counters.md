`#[Bench]` reports counted semantic work — statements executed, calls made, allocations, bytes
attributed, GC cycles — read off the same probe sites coverage and tracing use, in a counting mode
beside their timing one (`rule:testing/debug-probes`). Those numbers are **bit-identical across
machines, operating systems and architectures**, because they count what the program did rather than
what a CPU did. `bytes` costs no new instrument: memory is already attributable to a request under
an enforceable cap, and this reads that accounting.

CI may gate on the exact rows. It may not gate on wall-clock, which is printed beside them and
labelled advisory on every run.

**A bench is test code that runs only under `nvs test --bench`.** `#[Bench]` (`Core\Test\Bench`)
marks a method of the shape `#[Test]` gives one, in a class `nvs test` discovers, so a bench takes
fixtures, the constructor as setup, hooks and inheritance as a test does, and a build leaves it out
(`rule:testing/tests-never-reach-a-build`). It takes `skip` and `because`, at the types
`#[Test]`'s roster gives them, and no data row. A plain `nvs test` runs no bench and does not count
one as left out; `--bench` runs every bench and no test, one at a time, each once. A bench passes
with no assertion, because what it claims is its rows, and an assertion that fails still fails it.
Why once: its counts are the same on every run, so a repeat or iteration option buys nothing
(simplicity).

The rows are the bench's object and call, counted on its own isolate: the constructor is the
bench's setup and is counted with it, and setup that must not count goes in a `#[Fixture]`, which
is built before the isolate. The thread's empty array is made before the window opens, so a bench's
rows do not depend on which benches ran before it. A bench takes no `seed` or `at`, so one that
reads the clock or `Core\Random` may count differently on each run. A task
the bench spawns counts on a context of its own, which the rows do not include, as `nvs run
--count`'s do not. The text report prints them as `nvs run --count` does, under the bench's line,
and the JSON report gives each bench `counts` and `advisoryWallMs` (`rule:testing/report-formats`).

The counters are comparable across machines and **not** across releases: an optimising tier
eliminates work, so one program's statement count falls between them. "Did my algorithm improve" is
this rule's question; "did Novis get faster" is `rule:testing/perf-two-mechanisms`'s, and the two do
not overlap. There is no per-member cost table and there will not be one — a hand-written claim
about what a `Core` member costs is a number with no guard test.

`nvs run --count` prints the same rows at exit, `gc=` last on the line (`DebugFlags::COUNT` in
`crates/nvs-runtime/src/ctx/mod.rs`, the line in `crates/nvs-cli/src/main.rs`). A GC cycle is one run of
the in-flight collector, counted in `Ctx::collect_if_asked`. A counted run starts no queue worker
and no slice clock, because both run on the counted thread at moments set by the clock, so its tasks
switch only where they wait. The attribute's options are
`crates/nvs-types/src/testing.rs`'s `BENCH_OPTIONS`, and a bench's rows are
`crates/nvs-cli/src/runner.rs`'s `Rows`.

**The compiler counts its file-system work too.** `nvs check --count`, `nvs run --count` and
`nvs test --count` print a `compile:` line before any run row: what each phase produced (`tokens`,
`nodes`, `names`, `exprs`, and `ir` for a command that lowers), then `resolved` (paths made
canonical), `read` (source files read), `listed` (directories listed), `settings` (configuration
files read to be parsed), `programs` (programs walked to find which one lends its `autoload` map),
`loaded`, `visited`, `parsed` (source files parsed, counted in every build), `stat` (`metadata` and
`symlink_metadata` calls), `store_reads` and `store_writes` (entries read from and written to the
artifact store), `hashed` (source texts hashed, each at most once per loaded text), and the four
whole-program steps of the front end: `entries` (entries whose `require` and `autoload` graph was
resolved), `grants` (`package.toml` grant tables looked up), `packages` (programs whose packages
were checked) and `surfaces` (files whose rows were taken into an analysis's surfaces), then
three of the back end: `layouts` (class layouts built, in the front end and in code generation),
`declared` (functions declared to the code generator) and `cloned` (lowered parts of reused files
copied). The new kinds follow the older ones, so a reader of those keeps working. A command
that lowers adds `lowered` and what code generation did: `functions` (functions compiled),
`placed_files` (source files whose code was placed), `reused` (functions taken from the compile
cache) and `emitted`. Each pass of `nvs test --watch --count` prints the same line. A count another
thread did for a compile comes back with that thread's result and is added to the compile's own,
so two compiles never share one. The language server's index sums the file counts per entry in its
`Work`, beside the files it parsed, checked and lowered for its copy and form warnings. Each is counted in the one
function that does the work, on a thread-local counter, and the module doc of `nvs_diagnostics::work`
names each site. A test reads a delta around its own work, so tests on several threads never share a
count. A count is the same on every machine, so a test bounds it per file: a path resolved twice is a
red test, and a slow disk is not.

**Declined:**
- **Wall-clock benchmarks with statistical treatment.** It is what other languages ship, and it
  produces a number CI cannot gate on. The counters cost less and produce one it can.
- **Instruction counts under callgrind.** They are Linux-only, many times slower than a plain run
  and blind to symbols inside JIT frames, so a user benchmarking on Windows has none
  (`rule:testing/perf-two-mechanisms` keeps them for measuring Novis itself).
- **A declared per-member cost table.** It would be more faithful for code that spends its time in
  native members, at the price of hundreds of hand-written numbers, none of them guarded.
