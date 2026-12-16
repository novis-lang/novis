The conformance suite runs **at least once with coverage and tracing probes enabled**, and **once
per Cranelift optimisation level**, so neither is a shape only production ever takes.

This is not box-ticking; it is the one bug class the probe design is specifically exposed to —
instrumentation crossed with compiled code, which is where other JIT-compiled engines have
dereferenced stale caches and produced wrong results under optimisation. There is no interpreter
here to fall back to.

A suite run under one configuration cannot find these. Each case checks that Novis prints what the
rules say under that one codegen, and this bug class lives only where a probe-attached or optimised
build of the same program prints something else. The cost is CI wall-clock proportional to the added
axes, and nothing at all at run time.

CI runs the conformance suite on every leg four times: at `opt_level` `speed`, again with `nvs test
--opt-level none`, again with `nvs test --probes`, and again with `NOVIS_CHECK_TYPES` set. `--opt-level` sets the level in the test
process and, as `NOVIS_OPT_LEVEL`, in every process a case starts (`nvs_codegen::set_opt_level`). It
is a flag so that `nvs test --help` lists it. The artifact cache stays on, because a unit's key
covers the level (`crates/nvs-cli/src/cache.rs`'s `unit_key`): a unit compiled at one level is never
loaded at the other.

`--probes` turns `nvs_runtime::DebugFlags::SITES` on in every context of the test process and, as
`NOVIS_PROBES`, of every process a case starts (`nvs_runtime::probe_every_site`). Compiled code
tests the whole flags word, so every statement, branch and call site calls its probe helper, and no
helper acts on that bit: the run records nothing and writes nothing. The data is the probe helpers'
half, which their unit tests cover; the compiled half, a call at every site, is the bug class above.
A program's own `Core\Debug` probes behave as in any run, because `Core\Debug` never starts or
stops `SITES` and a host call that sets the flags keeps it. Probes change no compiled code, so the
cache needs no key for them. Request path: one relaxed load per context made, and the bit is off
outside this run. Memory: nothing.

**The probes run also places every unit per source file.** CI sets `NOVIS_PLACE_PER_FILE` for it,
and every `nvs run` and `nvs test` compile then places each unit (`nvs_cli`'s
`cache::places_per_file`) the way a development server places
its units under `[opcache] incremental`: one mapping per source file, and every call between the
program's functions loaded from the call table at `CALLS_OFFSET` in the running context. `nvs test`
and `nvs run` otherwise place one mapping with direct calls, the production shape, so without this a
context that runs program code without its request's call table fails only on a development server.
A `Core\Task` task, a `Core\Html::later` slot and `Core\Task::runAfterResponse` work each run on a
context of their own (`Ctx::child`), and a case that reaches one runs there under this layout.
`crates/nvs-cli/tests/incremental_reload.rs` proves the switch reaches the placement. The layout is
joined to the probes run rather than run as a fifth pass because the two axes do not interact:
probes change no compiled code and the placement changes no result. A failure in that run is one
or the other, and setting one variable at a time locates it. **CI cost:** the per-file placement of
each case's unit and an indirect call per call, inside a pass that already runs. **Request path:**
nothing, because the switch is read once per compile and is off outside this run.

The fourth run is the checked build (`nvs_codegen::compile_checked_types`): each typed read also
tests its value against its declared type, and a value of another type stops the process naming the
line. A case whose output is right can still read a value as another type, and only this run sees
that.

Declined for the placement: *a fifth pass of the suite*, which costs a whole conformance run per
leg for an axis that does not interact with the probes; *a debug assertion where compiled code is
entered*, because the runtime cannot tell at a call whether its target was placed through the table;
and *running only the cases that start a task*, because any other context a host makes is the same
bug class and a list of cases would miss the next one.

Why one bit that records nothing, and not every recording bit on with its data discarded: a
recording bit is observable. `TRACE` files query spans and warns of a missing grant, and
`COVERAGE` counts into a table a program reads, so a case that tests `Core\Debug` would print
something else. Declined: turning on `COVERAGE`, `BRANCH`, `TRACE`, `PROFILE` and `COUNT` for the
run.
