# The per-feature bench tree — one measured record each

Every feature Novis ships owes a measured performance record
([`rule:testing/feature-proofs`](../../docs/rules/testing.md#testing-feature-proofs)), and this is where the programs
that produce it live. **Every number here is Novis against itself.** There is no PHP column and
there never will be — [`benches/compare/`](../compare/README.md) owns the website's comparison,
and [`benches/abi-probe/`](../abi-probe/) owns the guards that fail a build. This tree exists to
answer two questions: *we changed something — what did it cost?*, and *is this member doing more
than it should?* — the second on the very first run, before there is anything to compare against.

`bun nv proofs --record-perf` measures them and appends to
[`data/perf/members.ndjson`](../../data/perf/members.ndjson), which keeps each feature's last two
records per machine; `--perf-report` renders
[`data/perf/members.md`](../../data/perf/members.md) from it. This file owns what a bench **is**.

## Where a bench goes

`benches/members/<the feature's path>.nvs` — one file, not a directory, because a feature has one
figure: `benches/members/core/Str/length.nvs`. `bun nv proofs --id '<feature>'` prints the path.

A feature that adds several forms measures the one that costs something while the program runs. A
form compiled away is not a figure. `lang:types/values-written-in-the-code` adds number literals,
interpolation and html templates, and its bench fills an html template with a string hole and an
`int` hole: two allocations, the join and its `Markup`.

## What a bench is

```nvs
<?nvs
// Counts the characters of a short label, as a program does before it shortens or pads one.
// bench: iterations 2048
// bench: allocations 0
// bench: complexity constant

class Bench {
    public static function run(uint $rounds): uint {
        array<string> $labels = ["order", "customer", "shipping address", "ünïcödé"];
        uint $total = 0;
        uint $i = 0;
        while ($i < $rounds) {
            $total = $total + Core\Str::length($labels[($total % 4) as int]);
            $i = $i + 1;
        }
        return $total;
    }
}

echo Bench::run(2048), "\n";
```

The rules, of which the chained input and the `int` subscript are the ones that are not obvious:

- **The top comment is one plain sentence**: what is measured, and where somebody meets it in real
  code. It is read by people looking the feature up, so it follows
  [`AGENTS.md`](../../AGENTS.md) § *Text an end user reads* — no
  optimiser, no lowering, no allocator in it. Why the loop is shaped the way it is belongs here in
  this file, not in the bench.
- **`// bench: iterations N` is required**, and N is the number of times the measured operation
  happens. It is what turns a wall-clock reading into a per-operation figure, and a bench without it
  is refused rather than guessed at.
- **Measure the feature and as little else.** The loop, the counter and the array read are charged
  to every bench equally and the calibration below subtracts the constant part; anything *else* in
  the loop is being measured too.
- **Chain the inputs.** Iteration N's input must depend on iteration N−1's result — above, the
  subscript is `$total % 4`. A loop whose input never changes is a loop an optimiser may delete, and
  a bench that measures a deleted loop reads as a triumph, and the symptom is a figure
  indistinguishable from the empty program's. **The chain must also reach every input.** Under `($total + $i) % 3`, an input whose
  result adds a multiple of 3, less one, to `$total` is picked again on every later round, so the
  bench measures that one input alone and nothing reports it. Inputs whose results all add a
  multiple of 3 are visited in turn.
- **Index with an `int`.** A `uint` subscript renders a decimal string key, on purpose — a `uint`
  past `i64::MAX` has no `i64` spelling naming the same element (`nvs_ir::lower::expr`'s
  `lower_array_key`) — and that render is two allocations per read, which a bench declaring
  `allocations 0` then fails on. Above, `($total % 4) as int` is what keeps the read free, and the
  count columns are what made this visible.
- **A bench reads nothing on standard input** unless a sibling `<name>.in` is there, which every
  timed and counted run is then sent from its first byte
  ([docs/examples/README.md](../../docs/examples/README.md) § *A file for standard input*). Input
  can be read once per run, so a bench of `Core\IO::stdin` declares `iterations 1`.
- **A bench answers no request** unless a sibling `<name>.nvsr` describes one, which every timed
  and counted run then answers ([docs/examples/README.md](../../docs/examples/README.md) § *A request
  for the program*). A `Core\Request` member throws without one.
- **The smallest count that shows the growth.** N is twice the batch at which the ramp below found a
  clear pattern, and `--sized --lower` writes that N. The batch moves by a doubling from one run to
  the next, so `bun nv scaling --iterations --sized` fails a bench only when its N is more than four
  times the batch. The sweep runs one program per feature and there are hundreds, so
  every operation past that batch is time spent across the whole tree for no new fact.
- **The tree has a budget.** `bun nv scaling --budget` counts the statements every bench runs at its
  N and holds each to its share in `data/perf/bench-budget.json`, which stores the N beside it. A share
  may not rise because its N did. At the same N it may, because that is the operation's own cost, which
  the perf ledger records. A new bench brings its own share, stored by `--budget --write`. A bench that is over keeps its stored share, so
  it never stops another bench's share from being stored, and the run fails until it is fixed. An existing bench may raise its N only with
  the reason written after ` -- ` on its line: `// bench: iterations 8192 -- <why>`.

## What a bench declares, so its first run can be judged

A bench with no history still has a yardstick: what its author knew before measuring. Each of
these is optional, checked by `--record-perf` on every run including the first, and a bench that
misses one is a failing proof — no record is written, and
[`rule:testing/a-failing-proof-is-fixed-or-recorded`](../../docs/rules/testing.md#testing-a-failing-proof-is-fixed-or-recorded)
names the two answers, the second being a `// proof: gap` marker on the bench.

- **`// bench: allocations 0`**, and likewise `calls`, `statements`, `bytes` — what one operation
  should count, in the four counts below. A count per operation is what one more operation cost
  between the ramp's two largest batches, so the one set-up allocation of the `$labels` array
  cancels out and an allocation per call does not. It is met to within a hundredth, or to within
  one count across the last batch's added operations, so a buffer that doubles once there passes. A
  member that returns a scalar declares `allocations 0`. A bench declares every call one operation
  makes: a `Core` member's call is a call site with its own probes (`rule:testing/debug-probes`), so
  a bench that calls its member once declares `calls 1`, and a callback the member calls counts too.
- **`// bench: complexity constant`** — how the operation's cost may grow with its input: `constant`,
  `linear`, `nlogn`, or another class `EXPECT` in `tools/nv/cmd/scaling.ts` names, and never
  `quadratic`. Every bench carries one. Its growth is checked by that tool's ramp, which is the
  ramp's one home: the bench runs at doubling batches of its operation, and a cost per operation
  that rises as the batches double fails. `constant` needs nothing more. A `constant` bench may
  still have a `.scale.nvs` sibling, as below, to show its cost does not grow with its input. Its
  totals grow with the input it builds or loads, so the ramp judges one operation instead: at each
  size it runs half the bench's rounds and all of them, and their difference per operation must not
  grow. A sibling that runs the member itself, and does not print its bench's input, declares
  `// bench: rounds N` and passes `N` beside `start` in its closing call. Any other class also needs
  a sibling **`<name>.scale.nvs`** that runs the operation over an input of a given size, with
  `// bench: start N` and `// bench: max N` in place of `iterations`, and whose closing
  `echo Bench::run(N)` passes `start` as one literal, as a ladder's does. The ramp doubles that size
  from `start` to `max`, and a count that grows faster than the class allows fails. The counts
  decide and the clock is reported. Where the counts do not settle by the ramp's ceiling,
  `--record-perf` runs the same batches under callgrind, unless it is given `--no-callgrind`, and
  `nv verify` never does. When callgrind settles the ramp, the proof sets the bench's N to twice the
  batch where its instructions agreed and writes the line as `// bench: iterations N callgrind`, so
  later runs ramp up to that batch. A ramp still unclear after that is reported in the record's
  `growth_notes`, not failed.
- **`// bench: prints`** in a `.scale.nvs` sibling — the input grows outside the program: the
  request in `<name>.nvsr`, standard input in `<name>.in`, the environment in `<name>.env` (one
  `NAME=value` per line), or the classes the program declares. The sibling is not measured. At each
  size its `Bench::run(N)` returns the text the closing `echo` prints: a line `// scaling: file
  <name>.nvsr` (or `.in`, `.env`, `.nvs`) starts a file that replaces the bench's own, and any text
  before the first such line replaces the bench's program. The bench runs at its own `iterations`
  against what was printed, and its counts are judged against its `complexity` as the size doubles.
- **A sibling `<name>.twin.nvs`** — the same operation written another way, such as a pipeline
  written as nested calls, with its own `iterations`. It is timed in the same sweep, and the record
  gets `twin_ns_per_op` and `twin_ratio`, the bench's figure over the twin's. It is a figure to
  compare, never a finding: what the ratio should be is the bench's own claim.
- **`// requires: unix`** — the bench opens a Unix-domain socket, which this build has only on
  Unix, so `--record-perf` leaves it out on Windows. The ledger is measured on Windows, so such a
  member's perf proof is a `perf` skip in its file under `data/proofs/skip/` naming that reason, and the
  bench on disk is what a Unix sweep measures.
- **`// requires: <service>`** — the bench talks to that service of `tests/db/compose.yaml`, such
  as `samba-ad` or `redis`, and the runner brings it up before the bench runs, as it does for an
  example ([docs/examples/README.md](../../docs/examples/README.md) has the rule).

## What the numbers mean

A record is **four counts and one clock**, all per operation.

The counts — `statements`, `calls`, `allocations`, `bytes` — come from `nvs run --count`, which
reads the probe sites every compiled unit carries
([`rule:testing/debug-probes`](../../docs/rules/testing.md#testing-debug-probes)) in the counting
mode of [`rule:testing/bench-counters`](../../docs/rules/testing.md#testing-bench-counters), plus
the allocator's own per-thread totals. They are **the same on every machine and every day** for the
same program and binary, so the report diffs them against the previous record wherever it was
taken. They count what the program asked for, not what it cost: a `Core` member is one helper call
however much it does inside, and only the allocator sees into it. A member that got slower without
allocating is invisible to every count and visible only to the clock on one machine. That gap is
accepted, since an extra allocation or copy is the common regression.

The clock is measured against two programs under `_calibration/`, in the same sweep as everything
else:

- **`baseline.nvs`** — the empty program. Its time and its counts are `nvs run` starting, compiling
  and exiting, and both are **subtracted** from every reading, so a figure is the work rather than
  the CLI.
- **`unit.nvs`** — a fixed arithmetic loop that will not change. Every clock figure is also divided
  by it, and *that* ratio is the `units` column.

`ns/op` is the fastest of the reps and honest on the machine that took it and meaningless on
another one, which is why `rule:testing/perf-two-mechanisms` counts instructions — so every record
carries a machine fingerprint and the report refuses to print a clock delta across two of them. The
`median` rides beside it so a delta can be read against the spread it was taken in: a delta inside
that spread is the machine, not the code. `units` divides out the clock speed and travels, to about
a tenth. None of it is a gate: nothing here fails a build except a bench missing what it declared,
and a regression is a row in the report with a `Δ` on it.

**Do not edit `_calibration/unit.nvs`.** Every `units` figure in the ledger's history is relative to
it, and changing it silently re-bases all of them. If it ever must change, that is a new unit and a
new ledger.

## When a figure is re-measured

Only when the implementation's code moves. Every record carries `bun nv proofs --impl-hash` of the
implementing file, and `bun nv proofs --gate` accepts a figure while that hash still matches. Change
a member's body in `crates/nvs-stdlib/src/str.rs` and every `Core\Str` figure goes stale at once;
add a test or a comment to the same file and nothing is re-measured. What the hash reads, and why
the code rather than the commit, is `rule:testing/member-perf-ledger`.
