//! What a `[limits]` directive is by the time a request reads it — `rule:errors/on-limit`'s ceilings, resolved once by `Ctx::set_config` and read as bare integers
//! everywhere after it.
//!
//! The cases here ask the *reader*: a directive written as a string with a
//! suffix becomes the number the enforcement path compares against, and — for
//! the one ceiling that describes a tree rather than a request — what a child
//! context inherits of it. They ask a breach only where the question is one a
//! `Ctx` answers on its own, which is `max_script_depth` and `max_tasks`:
//! nothing is over either ceiling until an isolate is asked for, so the refusal
//! needs no task.
//! What each of the others does to a request in flight is `nvs-host`'s
//! `tests/limits.rs`, which needs a task to stop and a safepoint to stop it at.

use std::sync::Arc;

use nvs_config::Snapshot;
use nvs_runtime::{Ctx, Fault, Limit, OutputSink};

/// The snapshot `written` resolves to — both halves of it, because the typed tree and the table a
/// directive is read out of are two readers over one file and a case built on half of it would be
/// pinning a shape the boot path cannot produce.
fn snapshot(written: &str) -> Arc<Snapshot> {
    let table: toml::Table = written.parse().expect("the case writes valid TOML");
    Arc::new(Snapshot {
        config: table
            .clone()
            .try_into()
            .expect("the case writes a block this tree has"),
        table,
        ..Snapshot::default()
    })
}

/// The context reading that configuration, output discarded.
fn ctx_reading(written: &str) -> Ctx {
    let mut ctx = Ctx::new(OutputSink::Buffer(Vec::new()));
    ctx.set_config(snapshot(written));
    ctx
}

/// `rule:errors/on-limit` lists CPU time beside memory: `[limits] cpu_time` is a duration, and what the
/// request holds is nanoseconds — `Ctx::cpu_limit`'s field doc owns why it is cached rather than
/// re-derived, and what measures the time against it.
/// The reading is asserted as the two parts it is split into rather than as `cpu_limit` alone,
/// because the directive is not the ceiling ordinary execution gets: the limit handler's time reserve is carved out of it
/// exactly as the memory half is carved out of `[limits] memory`, and the case below is the one that
/// pins the split.
#[test]
fn cpu_time_is_read_as_nanoseconds() {
    let plain = ctx_reading("[limits]\ncpu_time = \"2s\"\n");
    assert_eq!(
        plain.cpu_limit() + plain.fatal_reserve_time(),
        2_000_000_000
    );
    let suffixed = ctx_reading("[limits]\ncpu_time = \"250ms\"\n");
    assert_eq!(
        suffixed.cpu_limit() + suffixed.fatal_reserve_time(),
        250_000_000,
        "a suffixed value is the same measurement, not a different one",
    );
}

/// `rule:errors/on-limit` names `fatal_reserve_time` beside `fatal_reserve_memory`, and `Ctx`'s
/// `reserve_time_within` owns the two numbers this asserts: a 50 ms default, and a quarter of the
/// ceiling wherever a quarter is less.
///
/// Every reading is taken as the pair, because "carved out of" is the whole claim and a reserve
/// that was *added to* the ceiling would answer the same `fatal_reserve_time()` on its own.
#[test]
fn the_fatal_reserve_time_is_carved_out_of_the_cpu_ceiling() {
    let defaulted = ctx_reading("[limits]\ncpu_time = \"2s\"\n");
    assert_eq!(defaulted.fatal_reserve_time(), 50_000_000);
    assert_eq!(
        defaulted.cpu_limit(),
        1_950_000_000,
        "the slice comes out of the request's own ceiling, not out of the machine",
    );

    let asked = ctx_reading("[limits]\ncpu_time = \"2s\"\nfatal_reserve_time = \"300ms\"\n");
    assert_eq!(asked.fatal_reserve_time(), 300_000_000);
    assert_eq!(asked.cpu_limit(), 1_700_000_000);

    // The clamp on both sides of where it starts to bite: a quarter of 200ms is exactly the
    // default, and a quarter of anything shorter is less than it. A reserve that stopped one step
    // early would read plausibly against either half alone.
    assert_eq!(
        ctx_reading("[limits]\ncpu_time = \"200ms\"\n").fatal_reserve_time(),
        50_000_000,
        "the shortest ceiling the default still fits inside a quarter of",
    );
    assert_eq!(
        ctx_reading("[limits]\ncpu_time = \"100ms\"\n").fatal_reserve_time(),
        25_000_000,
        "shorter, so the quarter wins over the default",
    );

    // An asked-for reserve is clamped rather than refused, and a request under no cap has nothing
    // to carve however loudly its configuration asks.
    let greedy = ctx_reading("[limits]\ncpu_time = \"1s\"\nfatal_reserve_time = \"10s\"\n");
    assert_eq!(greedy.fatal_reserve_time(), 250_000_000);
    assert_eq!(greedy.cpu_limit(), 750_000_000);
    assert_eq!(
        ctx_reading("[limits]\nfatal_reserve_time = \"1s\"\n").fatal_reserve_time(),
        0,
        "no ceiling is no slice: there is no room for a handler to be given past",
    );
}

/// The memory half of the same slice: a written `fatal_reserve_memory` is taken out of
/// `[limits] memory`, the default is 1 MiB, and neither is more than a quarter of the ceiling.
// covers: directive:limits.fatal_reserve_memory
#[test]
fn the_fatal_reserve_memory_is_carved_out_of_the_memory_ceiling() {
    let asked = ctx_reading("[limits]\nmemory = \"64M\"\nfatal_reserve_memory = \"2M\"\n");
    assert_eq!(asked.fatal_reserve(), 2 << 20);
    assert_eq!(asked.memory_limit(), 62 << 20);

    let defaulted = ctx_reading("[limits]\nmemory = \"64M\"\n");
    assert_eq!(defaulted.fatal_reserve(), 1 << 20);
    assert_eq!(defaulted.memory_limit(), 63 << 20);

    let greedy = ctx_reading("[limits]\nmemory = \"64M\"\nfatal_reserve_memory = \"1G\"\n");
    assert_eq!(greedy.fatal_reserve(), 16 << 20);
    assert_eq!(greedy.memory_limit(), 48 << 20);

    let uncapped = ctx_reading("[limits]\nmemory = false\nfatal_reserve_memory = \"2M\"\n");
    assert_eq!(uncapped.fatal_reserve(), 0);
}

/// The three spellings of "no ceiling" answer the same `0` for a CLI program, which has no CPU
/// default: one that may burn any amount of CPU and one whose limit nothing states are the same
/// program downstream. The malformed
/// case is `rule:config/a-duplicate-key-is-an-error-and-so-is-an-unknown-one`'s rule seen from here: the file was refused once already, at the boundary
/// that could name the line, so this is not a second place to refuse it.
#[test]
fn an_unstated_uncapped_or_malformed_cpu_time_is_no_ceiling() {
    assert_eq!(
        Ctx::new(OutputSink::Buffer(Vec::new())).cpu_limit(),
        0,
        "a request with no configuration at all",
    );
    assert_eq!(ctx_reading("[limits]\nmemory = \"128M\"\n").cpu_limit(), 0);
    assert_eq!(ctx_reading("[limits]\ncpu_time = false\n").cpu_limit(), 0);
    assert_eq!(
        ctx_reading("[limits]\ncpu_time = \"every other tuesday\"\n").cpu_limit(),
        0,
    );
}

/// `[limits] memory = false` is no ceiling, as it is for `cpu_time`. The armed threshold is asked
/// as well as the reading, because the allocator compares against that and not against
/// [`Ctx::memory_limit`]. A malformed value, which the resolve refuses at boot, reads as the
/// unstated default that the case after this one pins, and never as no ceiling.
#[test]
fn an_uncapped_memory_is_no_ceiling_and_a_malformed_one_is_the_default() {
    let ctx = ctx_reading("[limits]\nmemory = false\n");
    assert_eq!(ctx.memory_limit(), 0);
    assert_eq!(
        nvs_runtime::budget::armed_ceiling(),
        0,
        "`false` armed a ceiling"
    );
    let unstated = ctx_reading("").memory_limit();
    let malformed = ctx_reading("[limits]\nmemory = \"a lot\"\n");
    assert_ne!(unstated, 0, "the unstated default is a ceiling");
    assert_eq!(malformed.memory_limit(), unstated);
    // A debug build starts every context under the shipped default, so a Rust
    // test runs the overshoot backstop; a release build starts it uncapped.
    let unconfigured = if cfg!(debug_assertions) {
        usize::try_from(nvs_config::defaults::LIMITS_MEMORY).expect("128 MiB fits a usize")
    } else {
        0
    };
    assert_eq!(
        Ctx::new(OutputSink::Buffer(Vec::new())).memory_limit(),
        unconfigured,
        "a request with no configuration at all",
    );
}

/// `rule:config/no-configuration-file-is-a-complete-configuration`'s defaults, read off a
/// configuration that writes no `[limits]`: a request holds 128 MiB and burns 30 seconds of CPU,
/// whichever of its configuration and its request arrived first. Each reading is the pair the
/// reserve is carved out of, because the default is the directive and not what is left after it.
#[test]
fn a_request_with_no_limits_written_takes_128m_and_30s() {
    let configured_first = {
        let mut ctx = ctx_reading("");
        ctx.set_inbound(nvs_runtime::Inbound::new("GET", "/", ""));
        ctx
    };
    let answered_first = {
        let mut ctx = Ctx::new(OutputSink::Buffer(Vec::new()));
        ctx.set_inbound(nvs_runtime::Inbound::new("GET", "/", ""));
        ctx.set_config(snapshot(""));
        ctx
    };
    for (order, ctx) in [
        ("configuration first", &configured_first),
        ("request first", &answered_first),
    ] {
        assert_eq!(
            ctx.memory_limit() + ctx.fatal_reserve(),
            128 * 1024 * 1024,
            "{order}"
        );
        assert_eq!(
            ctx.cpu_limit() + ctx.fatal_reserve_time(),
            30_000_000_000,
            "{order}"
        );
    }
}

/// A CLI program and a test take the 128 MiB memory default and no CPU ceiling. A scheduled run and
/// a queued job are server work and take 30 seconds, like a request.
#[test]
fn a_command_and_a_test_take_128m_and_no_cpu_ceiling() {
    let command = ctx_reading("");
    assert_eq!(
        command.memory_limit() + command.fatal_reserve(),
        128 * 1024 * 1024
    );
    assert_eq!(command.cpu_limit(), 0, "a CLI program took a CPU ceiling");

    for (kind, nanos) in [
        (nvs_runtime::RunKind::Test, 0),
        (nvs_runtime::RunKind::Job, 30_000_000_000),
        (nvs_runtime::RunKind::Schedule, 30_000_000_000),
    ] {
        let mut ctx = ctx_reading("");
        ctx.set_run_kind(kind);
        assert_eq!(
            ctx.cpu_limit() + ctx.fatal_reserve_time(),
            nanos,
            "{kind:?}"
        );
    }

    let removed = {
        let mut ctx = ctx_reading("[limits]\ncpu_time = false\n");
        ctx.set_inbound(nvs_runtime::Inbound::new("GET", "/", ""));
        ctx
    };
    assert_eq!(removed.cpu_limit(), 0, "a written `false` took the default");
}

/// `[limits] max_script_depth` is the one ceiling in this block whose *unstated* reading is a
/// number rather than "no cap", and `Ctx::max_script_depth`'s field doc owns why. Asserted here as
/// the whole shape it differs in — unstated, malformed and a written zero all default, and only
/// `false` is off — because a reader that answered `0` for any of those three would still look
/// right on the one line that reads a written value back.
///
/// The zero is the one that has to be asserted from outside: this reader answers a depth and holds
/// `0` as its own sentinel for "no ceiling", so a written zero arriving as a count reaches the same
/// number by the other road, and every net in a deployment that wrote it is off.
#[test]
fn an_unstated_or_malformed_max_script_depth_defaults_while_false_removes_the_ceiling() {
    assert_eq!(
        Ctx::new(OutputSink::Buffer(Vec::new())).max_script_depth(),
        Ctx::DEFAULT_MAX_SCRIPT_DEPTH,
        "a request with no configuration at all is still under the ceiling",
    );
    assert_eq!(
        ctx_reading("[limits]\nmemory = \"128M\"\n").max_script_depth(),
        Ctx::DEFAULT_MAX_SCRIPT_DEPTH,
        "a block that states other ceilings and not this one",
    );
    assert_eq!(
        ctx_reading("[limits]\nmax_script_depth = \"as deep as it goes\"\n").max_script_depth(),
        Ctx::DEFAULT_MAX_SCRIPT_DEPTH,
        "on is the safe direction for a net, so a malformed value is not read as off",
    );
    assert_eq!(
        ctx_reading("[limits]\nmax_script_depth = 0\n").max_script_depth(),
        Ctx::DEFAULT_MAX_SCRIPT_DEPTH,
        "a written zero is read as this reader's own sentinel, so the number an operator is most \
         likely to reach for meaning `no nesting` means `no ceiling` instead",
    );
    assert_eq!(
        ctx_reading("[limits]\nmax_script_depth = \"0\"\n").max_script_depth(),
        Ctx::DEFAULT_MAX_SCRIPT_DEPTH,
        "and the quoted spelling, which is the one every `Core\\Config` value arrives in, takes the \
         same answer by the other parse arm",
    );
    assert_eq!(
        ctx_reading("[limits]\nmax_script_depth = false\n").max_script_depth(),
        0,
        "the one spelling that turns it off, and an operator had to write it",
    );
}

/// A depth written as a bare integer and one written as `rule:config/ini-set-is-core-config-set`'s text spelling are the same
/// reading, and both cross `Core\Config` as text either way. The pair is asserted rather than one
/// of them because `Quantity::parse` reaches them by two different arms.
#[test]
fn max_script_depth_is_read_as_a_count() {
    assert_eq!(
        ctx_reading("[limits]\nmax_script_depth = 8\n").max_script_depth(),
        8
    );
    assert_eq!(
        ctx_reading("[limits]\nmax_script_depth = \"8\"\n").max_script_depth(),
        8,
        "the quoted spelling is the same measurement, not a different one",
    );
}

/// The directive is `System`, so a request may not raise its own recursion ceiling — which is the
/// entire reason `rule:config/set-changes-only-listed-keys`'s class was chosen for it, and the one property a reader test can pin
/// without a host to spawn in.
#[test]
fn a_request_cannot_set_its_own_max_script_depth() {
    let mut ctx = ctx_reading("[limits]\nmax_script_depth = 8\n");
    assert!(
        !ctx.config_mut()
            .expect("the case set one")
            .set("max_script_depth", "4096")
    );
    ctx.refresh_limits();
    assert_eq!(
        ctx.max_script_depth(),
        8,
        "the refusal left the file's value in force"
    );
}

/// The ceiling a request tree is charged against is its root's, as it stands now: a `cpu_time` the
/// root narrows after it started under no cap reaches the handle a sampler holds, and a child that
/// narrows its own leaves the tree's where the root put it — `rule:security/isolate-budget-is-the-trees`.
#[test]
fn a_narrowed_cpu_time_reaches_the_trees_handle_from_the_root_and_never_from_a_child() {
    let mut root = ctx_reading("[limits]\nmemory = \"128M\"\n");
    let charged = root.safepoint_view();
    assert_eq!(
        charged.cpu_limit(),
        0,
        "a tree under no cap carried a ceiling"
    );

    // What `Core\Config::set` does: the overlay moves, then the cached ceilings are re-read.
    assert!(
        root.config_mut()
            .expect("the case set one")
            .set("limits.cpu_time", "200ms")
    );
    root.refresh_limits();
    assert!(root.cpu_limit() > 0, "the narrowing was not read");
    assert_eq!(charged.cpu_limit(), root.cpu_limit());

    let mut child = root.isolate(OutputSink::Buffer(Vec::new()));
    assert!(
        child
            .config_mut()
            .expect("the child inherits one")
            .set("limits.cpu_time", "100ms")
    );
    child.refresh_limits();
    assert!(child.cpu_limit() < root.cpu_limit());
    assert_eq!(
        charged.cpu_limit(),
        root.cpu_limit(),
        "a child moved the ceiling its whole tree is charged against"
    );
}

/// A `spawn script` chain is counted on the contexts it crosses: the request is depth `0` and each
/// isolate is one deeper than whatever built it, carrying the ceiling down unchanged.
///
/// The ceiling is asserted at every level beside the depth, because `Ctx::isolate` clones the
/// configuration too — a child that re-read the file rather than inheriting the number would answer
/// the same `8` here while silently widening a ceiling its parent had narrowed, which is the one
/// failure this propagation exists to prevent.
#[test]
fn a_child_context_is_one_deeper_than_its_parent_and_inherits_the_ceiling() {
    let request = ctx_reading("[limits]\nmax_script_depth = 8\n");
    assert_eq!(
        request.script_depth(),
        0,
        "the request that started the tree"
    );

    let child = request.isolate(OutputSink::Buffer(Vec::new()));
    assert_eq!(child.script_depth(), 1);
    assert_eq!(child.max_script_depth(), 8);

    let grandchild = child.isolate(OutputSink::Buffer(Vec::new()));
    assert_eq!(grandchild.script_depth(), 2);
    assert_eq!(grandchild.max_script_depth(), 8);

    // A parent that narrowed the ceiling for itself narrowed it for everything beneath it. The
    // direction `Ctx::isolate`'s comment owns, and the reason the number is copied rather than
    // re-read out of the configuration crossing beside it.
    let mut narrowed = ctx_reading("[limits]\nmax_script_depth = 8\n");
    narrowed.set_max_script_depth(2);
    let under = narrowed
        .isolate(OutputSink::Buffer(Vec::new()))
        .isolate(OutputSink::Buffer(Vec::new()));
    assert_eq!(under.max_script_depth(), 2, "not the 8 the file still says");
    assert_eq!(under.script_depth(), 2);
}

/// The refusal that ceiling owes, asked of the child that does not exist yet — `Ctx::script_depth_breach`'s
/// own doc owns why the question is asked at the parent rather than polled at a safepoint.
///
/// **Both sides of the bound, named together**: the deepest context that may still spawn and the
/// first that may not. A check written one off answers plausibly against either half alone, and the
/// half it would get wrong is the one an operator only meets in production. The message is asserted
/// for both numbers rather than for its wording, because `max_script_depth = 2` and "a chain three
/// deep" are the two facts a reader needs and the sentence around them is not a promise.
#[test]
fn a_spawn_past_max_script_depth_is_a_breach_naming_the_depth_and_the_ceiling() {
    let request = ctx_reading("[limits]\nmax_script_depth = 2\n");
    assert!(
        request.script_depth_breach().is_none(),
        "the request itself is depth 0, and the child it would build is 1"
    );

    let child = request.isolate(OutputSink::Buffer(Vec::new()));
    assert!(
        child.script_depth_breach().is_none(),
        "at depth 1 the child would be 2 — the ceiling itself, which is allowed"
    );

    let grandchild = child.isolate(OutputSink::Buffer(Vec::new()));
    let Some(Fault::Fatal(message)) = grandchild.script_depth_breach() else {
        panic!("a spawn from depth 2 under a ceiling of 2 is the first one refused");
    };
    assert!(
        message.contains("depth 3"),
        "the depth the refused child would have reached: {message}"
    );
    assert!(
        message.contains("ceiling of 2"),
        "the number the operator wrote: {message}"
    );

    // What makes the report branchable rather than only readable: the handler `rule:errors/on-limit` hands a
    // report to sees the directive's own spelling, not a sentence it would have to match against.
    assert_eq!(Limit::ScriptDepth.name(), "max_script_depth");

    // `false` is no ceiling at all, and a tree under one is never over it however deep the chain
    // already runs — the asymmetry the case above this one pins on the reader, asserted here on the
    // enforcement side so the two cannot drift apart.
    let mut uncapped = ctx_reading("[limits]\nmax_script_depth = false\n");
    for _ in 0..4 {
        uncapped = uncapped.isolate(OutputSink::Buffer(Vec::new()));
    }
    assert_eq!(uncapped.script_depth(), 4);
    assert!(uncapped.script_depth_breach().is_none());
}

/// `rule:security/isolate-budget-is-the-trees`: child tasks count against the root's `max_tasks`.
///
/// The count is the tree's, so a slot a child claims is one the root sees, and a slot given back
/// makes room again — a ceiling that only ever filled would refuse a loop that spawns and awaits
/// one child at a time. Both sides of the bound are asserted at the ceiling and one past it.
#[test]
fn a_tree_runs_at_most_max_tasks_children_and_a_finished_one_makes_room() {
    let root = ctx_reading("[limits]\nmax_tasks = 2\n");
    let first = root.claim_task().expect("one child under a ceiling of 2");
    let child = root.isolate(OutputSink::Buffer(Vec::new()));
    let second = child
        .claim_task()
        .expect("a grandchild is the tree's second task, still under the ceiling");
    let message = root
        .claim_task()
        .expect_err("a third task is past the ceiling, whichever context asks");
    assert!(
        message.contains("with 2 running") && message.contains("ceiling of 2"),
        "the refusal names both numbers: {message}"
    );
    assert_eq!(Limit::Tasks.name(), "max_tasks");

    drop(first);
    let third = root
        .claim_task()
        .expect("a task that ended gave its place back");
    drop((second, third));

    // `0` is a ceiling of no children at all, a malformed value fails closed to the same, and
    // `false` or no value at all is no ceiling.
    for written in ["max_tasks = 0", "max_tasks = \"many\""] {
        let closed = ctx_reading(&format!("[limits]\n{written}\n"));
        assert!(closed.claim_task().is_err(), "`{written}` allows no child");
    }
    for written in ["[limits]\nmax_tasks = false\n", ""] {
        let open = ctx_reading(written);
        let slots: Vec<_> = (0..64)
            .map(|_| open.claim_task().expect("no ceiling refuses no spawn"))
            .collect();
        assert_eq!(slots.len(), 64);
    }
}
