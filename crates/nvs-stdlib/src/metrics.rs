//! `Core\Metrics` — `rule:observability/metrics-three-members`'s three verbs
//! for three kinds, over the per-core registry `nvs_runtime::metrics` owns.
//!
//! `increment` for a counter, `observe` for a histogram, `setGauge` for a
//! point-in-time value. Three members rather than one `record` with a kind
//! argument, because the kind is a property of the **series** and not of the
//! call: a name is fixed to one kind on first use, and a call that disagrees is
//! a mistake rather than a mode.
//!
//! # Where the series live, and why not here
//!
//! Nothing in this module holds a counter. The registry is
//! [`nvs_runtime::metrics`]'s, one per core, and this module is three calls
//! onto [`nvs_runtime::metrics::record`] — which is where the bound, the
//! per-core locking and the merge a scrape performs are all owned.
//!
//! That crate rather than `nvs-server`, where the exporter is, because
//! `rule:observability/the-exporter-is-a-feature-and-core-metrics-is-not` makes
//! these three members Tier 0 in **every** build while the scrape is a Cargo
//! feature. `nvs-stdlib` cannot depend on `nvs-server` and `nvs-server` cannot
//! depend on this crate, so the one registry both write to sits under both. A
//! build with no exporter still accumulates, and a `nvs run` that calls these
//! members builds a registry on its own thread that nothing will ever read —
//! bounded, tiny, and identical in behaviour to the build that does export,
//! which is the whole of what that rule buys.
//!
//! **No member answers a value back.**
//! `rule:observability/a-registry-is-per-core-and-nothing-reads-it` is why: the
//! values are per-core aggregates merged at a scrape, so a program that read
//! one would be reading an approximation of its own core, and a program that
//! would be incorrect if the read answered nothing is using the wrong tier.
//! All three return `void`.
//!
//! # A name is fixed to one kind, and a mismatch names both sites
//!
//! `rule:observability/metrics-three-members` makes the kind a property of the
//! series, so the second call to disagree with the first throws a `LogicError`
//! — and it names **where the name was fixed** as well as where the disagreement
//! is, because the line that decided the kind is the one a reader has to go and
//! look at. That is what puts these three members on
//! [`crate::registry::SOURCE_MEMBERS`]: the call site arrives as a constant of
//! the call, so each of them has `args: [4]` for three declared arguments.
//!
//! A **cardinality** refusal is not a throw. It is the no-op
//! `rule:observability/past-max-series-a-new-series-is-refused` defines, counted
//! against the metric's name where an operator reads it, because losing a label
//! combination is the deployment's problem and not the program's — the program
//! did nothing wrong and has nothing to handle.
//!
//! # What it spends
//!
//! Per call to a series that exists: one borrow of the `labels` array and one
//! `(String, String)` per label written, freed before the member returns. A
//! call with no labels allocates nothing. The registry finds the series
//! through borrowed text, and the call site is rendered only by a write that
//! creates a series or throws. Per *name* a program writes: the series itself,
//! and one `String` holding the `file:line` that fixed it. Nothing is charged
//! to a request, and nothing grows with requests served —
//! `rule:programs/memory-priority`'s O(in-flight) reading of the same cost
//! `nvs_runtime::metrics` states in full.

use nvs_runtime::metrics::{Refused, Written};
use nvs_runtime::{Fault, ThrownClass, Value};

use crate::registry::{
    ClassDoc, Const, CoreClass, CoreMethod, CoreOption, CoreTy, ErrorDoc, MethodDoc, ParamDoc,
    Qual, TextOrigin,
};

/// The class's fully-qualified name.
pub(crate) const NAME: &str = r"Core\Metrics";

/// `rule:observability/metrics-three-members`'s `[a-z][a-z0-9_]*`, and the one
/// home of it.
///
/// It answers about a **written** name alone. `nvs_types::intrinsics` reads a
/// literal argument through here and refuses one outside the grammar where it
/// was written; `nvs_runtime::metrics::Registry` fixes whatever it is handed,
/// because a metric write may not fail the request that made it — the same
/// reading `rule:observability/past-max-series-a-new-series-is-refused` gives a
/// series past the bound, where the write is dropped and the response is
/// untouched. So this is reached while checking and never on the request path.
///
/// # Errors
///
/// The sentence a diagnostic quotes under the literal, naming what the name
/// holds: empty, a first character that is not `a`-`z`, or a later one outside
/// `[a-z0-9_]`.
pub fn validate_name(name: &str) -> Result<(), String> {
    let mut rest = name.chars();
    let Some(first) = rest.next() else {
        return Err("a series name is `[a-z][a-z0-9_]*`, and this one is empty".to_owned());
    };
    if !first.is_ascii_lowercase() {
        return Err(format!(
            "a series name starts with `a`-`z`, and `{name}` starts with `{first}`"
        ));
    }
    if let Some(stray) = rest.find(|c| !c.is_ascii_lowercase() && !c.is_ascii_digit() && *c != '_')
    {
        return Err(format!(
            "a series name is `[a-z][a-z0-9_]*`, and `{name}` carries `{stray}`"
        ));
    }
    Ok(())
}

/// The `{labels?}` every one of the three members carries.
///
/// The **value** position is a sink with no launderer
/// (`rule:security/metric-label-refuses-tainted`): a user id, a tenant name or
/// an error message in a label is unbounded cardinality, which is the one way a
/// program can make a registry cost what
/// `rule:observability/past-max-series-a-new-series-is-refused`'s bound exists
/// to stop. What is
/// admitted instead is an enum case, an `as`-converted scalar or a route name.
///
/// `$name` is a sink for the same reason and a stronger one: a label value
/// multiplies a series, while a name *is* one, and the grammar a literal name is
/// checked against at the call site has no run-time equivalent for text a
/// request wrote.
const LABELS: CoreOption = CoreOption {
    name: "labels",
    ty: CoreTy::Array(&CoreTy::Text(Qual::Sink)),
    default: Const::EmptyArray,
};

/// `increment`'s bag: how much to add, and the labels.
const INCREMENT_OPTIONS: &[CoreOption] = &[
    CoreOption {
        name: "by",
        // One, because a counter's overwhelmingly common call is "one more of
        // these happened" and a required argument for it would be noise at
        // every call site. A `uint`, so a counter cannot be made to go
        // backwards — which every backend reads as a process restart.
        ty: CoreTy::Uint,
        default: Const::Uint(1),
    },
    LABELS,
];

/// `observe`'s and `setGauge`'s bag: the labels alone, the value being positional.
const VALUE_OPTIONS: &[CoreOption] = &[LABELS];

/// `Core\Metrics`'s class card — `rule:core-api/reference-card`.
const CARD: ClassDoc = ClassDoc {
    short: "Counts and measures what your program does, for a monitoring system to collect. \
            `increment` adds to a counter, `observe` records a measurement and `setGauge` sets a \
            level. A program cannot read the values back.",
};

/// `rule:observability/metrics-three-members`'s three members, and nothing else
/// — there is no reader.
///
/// `rule:observability/metrics-three-members`'s three verbs, beside the
/// limiter because they are the two halves of one question a deployment
/// asks: how much a caller may have, and how much everything is doing. Its
/// registry is `nvs_runtime::metrics`' and not this crate's, for the reason
/// that module's own doc gives.
// rank: 1380
pub(crate) const CLASS: CoreClass = CoreClass {
    properties: &[],
    name: NAME,
    doc: Some(&CARD),
    methods: &[
        CoreMethod {
            name: "increment",
            names: &["name"],
            params: &[CoreTy::Text(Qual::Sink), CoreTy::Options(INCREMENT_OPTIONS)],
            defaults: &[],
            return_ty: CoreTy::Void,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_metrics_increment",
            doc: Some(&INCREMENT_DOC),
        },
        CoreMethod {
            name: "observe",
            names: &["name", "value"],
            params: &[
                CoreTy::Text(Qual::Sink),
                CoreTy::Float,
                CoreTy::Options(VALUE_OPTIONS),
            ],
            defaults: &[],
            return_ty: CoreTy::Void,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_metrics_observe",
            doc: Some(&OBSERVE_DOC),
        },
        CoreMethod {
            name: "setGauge",
            names: &["name", "value"],
            params: &[
                CoreTy::Text(Qual::Sink),
                CoreTy::Float,
                CoreTy::Options(VALUE_OPTIONS),
            ],
            defaults: &[],
            return_ty: CoreTy::Void,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_metrics_set_gauge",
            doc: Some(&GAUGE_DOC),
        },
    ],
    instance: &[],
    slots: &[],
    constants: &[],
};

/// What every one of the three cards says about `$name`.
const NAME_DESC: &str = "The name of the metric, `[a-z][a-z0-9_]*`. A name written directly in the \
                         code that does not match this pattern does not compile. A `tainted` name \
                         (text from outside the program, such as from a request) does not compile \
                         either.";

/// What every one of the three cards says about `labels`.
const LABELS_DESC: &str = "The labels, with the label name as the key, such as `['status' => \
                           'paid']`. A label splits one metric into several numbers. Each metric \
                           name with one set of label values is one series. A `tainted` \
                           value is not allowed, and neither is a `secret` value, such as a \
                           password. Use an enum case, a value converted with \
                           `as`, or a route name. One call can have at most 64 labels.";

/// What every one of the three cards says about a kind mismatch.
const MISMATCH_DESC: &str = "The name is already a different kind of metric, or it already has \
                             other label names. The message shows the first call and this one. \
                             More than 64 labels, or a name or a label longer than 1024 bytes, \
                             also throws this error. The setting `[metrics] max_series` in \
                             `nvs.toml` limits how many series the server keeps. A new series \
                             above that limit is **not** an error. The call returns normally, but the new series is \
                             not saved. Novis counts the series that it did not save.";

/// `Core\Metrics::increment`'s reference card — `rule:core-api/reference-card`.
const INCREMENT_DOC: MethodDoc = MethodDoc {
    short: "Adds to a counter. The first call with `$name` makes that name a counter, and it stays \
            a counter.",
    params: &[
        ParamDoc {
            name: "name",
            desc: NAME_DESC,
            shape: &[],
        },
        ParamDoc {
            name: "by",
            desc: "How much to add. The default is `1`. It cannot be negative, because a counter \
                   only goes up. If the total goes down, the monitoring system assumes that the \
                   server restarted.",
            shape: &[],
        },
        ParamDoc {
            name: "labels",
            desc: LABELS_DESC,
            shape: &[],
        },
    ],
    ret: "Nothing. A program cannot read a metric back. Only the monitoring system that collects \
          the metrics can read them.",
    errors: &[ErrorDoc {
        error: "LogicError",
        desc: MISMATCH_DESC,
    }],
};

/// `Core\Metrics::observe`'s reference card — `rule:core-api/reference-card`.
const OBSERVE_DOC: MethodDoc = MethodDoc {
    short: "Records one measurement in a histogram, such as a duration or a size. The first call \
            with `$name` makes that name a histogram, and it stays a histogram.",
    params: &[
        ParamDoc {
            name: "name",
            desc: NAME_DESC,
            shape: &[],
        },
        ParamDoc {
            name: "value",
            desc: "The measurement, in the unit of the metric. Use seconds for a name that ends in \
                   `_seconds`, and bytes for a name that ends in `_bytes`.",
            shape: &[],
        },
        ParamDoc {
            name: "labels",
            desc: LABELS_DESC,
            shape: &[],
        },
    ],
    ret: "Nothing. A program cannot read a metric back, the same as with `increment`.",
    errors: &[ErrorDoc {
        error: "LogicError",
        desc: MISMATCH_DESC,
    }],
};

/// `Core\Metrics::setGauge`'s reference card — `rule:core-api/reference-card`.
const GAUGE_DOC: MethodDoc = MethodDoc {
    short: "Sets a gauge to `$value`. A gauge is a level that goes up and down, such as the number \
            of items waiting. The first call with `$name` makes that name a gauge.",
    params: &[
        ParamDoc {
            name: "name",
            desc: NAME_DESC,
            shape: &[],
        },
        ParamDoc {
            name: "value",
            desc: "The new value of the gauge. It replaces the old value. When the monitoring \
                   system collects the metrics, it gets the newest value.",
            shape: &[],
        },
        ParamDoc {
            name: "labels",
            desc: LABELS_DESC,
            shape: &[],
        },
    ],
    ret: "Nothing. A program cannot read a metric back, the same as with `increment`.",
    errors: &[ErrorDoc {
        error: "LogicError",
        desc: MISMATCH_DESC,
    }],
};

/// The address of one of *this* module's symbols, or `None` for a symbol that
/// belongs to another domain. See [`crate::symbols`].
pub(crate) fn address(symbol: &str) -> Option<nvs_runtime::Entry> {
    Some(nvs_runtime::Entry::borrowed(match symbol {
        "nvs_core_metrics_increment" => nvs_core_metrics_increment::ENTRY,
        "nvs_core_metrics_observe" => nvs_core_metrics_observe::ENTRY,
        "nvs_core_metrics_set_gauge" => nvs_core_metrics_set_gauge::ENTRY,
        _ => return None,
    }))
}

nvs_runtime::nvs_helper! {
    /// `Core\Metrics::increment(string $name, { by?: uint, labels?: array<string, string> }): void`
    /// — `rule:observability/metrics-three-members`.
    ///
    /// `args: [4]` for three declared arguments: this member is on
    /// [`crate::registry::SOURCE_MEMBERS`], so argument 0 is the call site.
    fn nvs_core_metrics_increment(_ctx, args: [4]) {
        let by = args[2].as_uint().unwrap_or(1);
        write(args, "increment", Written::Increment(by))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Metrics::observe(string $name, float $value, { labels?: array<string, string> }): void`
    /// — `rule:observability/metrics-three-members`.
    fn nvs_core_metrics_observe(_ctx, args: [4]) {
        let value = args[2].as_float().unwrap_or_default();
        write(args, "observe", Written::Observe(value))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Metrics::setGauge(string $name, float $value, { labels?: array<string, string> }): void`
    /// — `rule:observability/metrics-three-members`.
    fn nvs_core_metrics_set_gauge(_ctx, args: [4]) {
        let value = args[2].as_float().unwrap_or_default();
        write(args, "setGauge", Written::Gauge(value))
    }
}

/// The three members' shared body: read the call site and the labels, write, and
/// turn the one refusal that is the caller's mistake into a throw.
///
/// One body because the three differ in [`Written`] alone — which is
/// `rule:observability/metrics-three-members`'s own claim about them, kept true
/// here rather than restated in three places that could drift.
fn write(args: &[Value], member: &str, written: Written) -> Result<Value, Fault> {
    #[expect(
        unsafe_code,
        reason = "the carrier came out of a `SourceConst` the compiled unit baked into its own data section, which outlives every request served from it"
    )]
    let site = || {
        unsafe { nvs_runtime::source::of_operand(args[0]) }
            .map(|source| nvs_runtime::source::location(&source))
    };
    let name = crate::string_arg(&args[1], format_args!("Core\\Metrics::{member}'s $name"))?;
    within_key_bound(name, "name", member)?;
    let labels = labels_of(args[3], member)?;
    let written_labels: Vec<(&str, &str)> = labels
        .iter()
        .map(|(label, value)| (label.as_str(), value.as_str()))
        .collect();
    match nvs_runtime::metrics::record(site, name, written, &written_labels) {
        // `rule:observability/past-max-series-a-new-series-is-refused`: a series
        // lost to the bound is the deployment's problem, counted where an
        // operator reads it, and the call answers as though it had been
        // recorded. A program has nothing to handle here and no way to act on
        // it.
        Ok(()) | Err(Refused::Cardinality { .. }) => Ok(Value::null()),
        Err(refusal) => Err(mismatch(member, name, &refusal, site().as_deref())),
    }
}

/// A kind or label mismatch as the `LogicError`
/// `rule:observability/a-name-is-fixed-to-one-kind` asks for, naming the call
/// that fixed the name as well as the one that disagreed with it.
///
/// `LogicError` rather than a `RuntimeError`: which kind a name is is decided
/// by the program and knowable from reading it, so a mismatch is a bug in the
/// program rather than a condition the deployment produced.
fn mismatch(member: &str, name: &str, refusal: &Refused, here: Option<&str>) -> Fault {
    let fixed = nvs_runtime::metrics::fixed_at(name).map_or_else(
        || "by a series the runtime itself declares".to_owned(),
        |site| format!("at {site}"),
    );
    let here = here.map_or_else(
        || "in a callable reference, which carries no call site".to_owned(),
        |site| format!("at {site}"),
    );
    Fault::thrown_as(
        ThrownClass::Logic,
        format!(
            "a metric name is fixed to one kind on first use, and this call disagrees with it: \
             {refusal} — fixed {fixed}, written {here} by `Core\\Metrics::{member}`"
        ),
    )
}

/// The `labels` bag as the pairs the registry keys a series by.
///
/// Owned pairs rather than borrows into the array, because the registry takes
/// `&str` and the values behind an `NvsStr` are not `&str` without the handle
/// staying alive — one allocation per label written, freed before the member
/// returns.
///
/// A value that is not text is skipped rather than refused: the row's element
/// type is a `CoreTy::Text`, so `E0401` has already refused anything else at the
/// call, and a bag arriving any other way is the engine's bug and not a
/// program's to catch.
///
/// # Errors
///
/// A `LogicError` for more than [`MAX_LABELS`] labels, before one is copied, and
/// [`within_key_bound`]'s for a label name or value past [`KEY_BYTES`], before
/// that label is copied.
fn labels_of(value: Value, member: &str) -> Result<Vec<(String, String)>, Fault> {
    let Some(pointer) = value.array_ptr() else {
        return Ok(Vec::new());
    };
    let array = crate::arr::borrowed(pointer);
    if array.count() > MAX_LABELS {
        return Err(Fault::thrown_as(
            ThrownClass::Logic,
            format!(
                "Core\\Metrics::{member}(): a metric has at most {MAX_LABELS} labels, \
                 and this call has {}",
                array.count()
            ),
        ));
    }
    let mut written = Vec::with_capacity(array.count());
    let mut from = 0;
    while let Some(slot) = array.next_slot(from) {
        from = slot + 1;
        let (Some(key), Some(held)) = (array.key_at(slot), array.value_at(slot)) else {
            continue;
        };
        let Some(text) = held.as_text() else {
            continue;
        };
        let key = key.as_bytes();
        if key.len() > KEY_BYTES {
            return Err(too_long("label name", key.len(), member));
        }
        within_key_bound(text, "label value", member)?;
        written.push((String::from_utf8_lossy(key).into_owned(), text.to_owned()));
    }
    Ok(written)
}

/// The longest series name, label name or label value a write takes, in bytes.
///
/// A series is kept by its core for the life of the process, so its key is
/// memory no request frees. `[metrics] max_series` bounds how many keys a core
/// keeps, and this bounds each one. 1 KiB is far past a name or a route.
///
/// **What it spends:** one length comparison per name and per label.
pub(crate) const KEY_BYTES: usize = 1 << 10;

/// The most labels one write takes.
///
/// With [`KEY_BYTES`] it bounds what one call copies and what one series keeps
/// for the life of the process, each to about 128 KiB. A series that a
/// dashboard can use has a handful of labels, so 64 is far past one.
///
/// **What it spends:** one comparison per write.
pub(crate) const MAX_LABELS: usize = 64;

/// `text`, refused when it is longer than [`KEY_BYTES`].
///
/// # Errors
///
/// A `LogicError` naming what was too long and by how much, and quoting none
/// of it.
fn within_key_bound(text: &str, what: &str, member: &str) -> Result<(), Fault> {
    if text.len() > KEY_BYTES {
        return Err(too_long(what, text.len(), member));
    }
    Ok(())
}

/// The `LogicError` [`within_key_bound`] throws.
fn too_long(what: &str, len: usize, member: &str) -> Fault {
    Fault::thrown_as(
        ThrownClass::Logic,
        format!(
            "Core\\Metrics::{member}(): a metric {what} is at most {KEY_BYTES} bytes, \
             and this one is {len} bytes"
        ),
    )
}

#[cfg(test)]
mod tests {
    use nvs_runtime::metrics::{self, Refused, Written};
    use nvs_runtime::{Ctx, Fault, NvsArray, NvsStr, OwnedValue, ThrownClass, Value};

    use super::{
        CLASS, NAME, mismatch, nvs_core_metrics_increment, nvs_core_metrics_observe,
        nvs_core_metrics_set_gauge,
    };
    use crate::registry::{CoreTy, Qual};

    /// One member called the way a compiled call site calls it: no call site,
    /// the name, the one value-or-option argument, and no labels.
    fn called(
        member: nvs_runtime::Helper,
        ctx: &mut Ctx,
        name: &str,
        value: Value,
    ) -> Result<Value, i32> {
        let name = Value::text(name);
        let answer = nvs_runtime::call(member, ctx, &[Value::null(), name, value, Value::null()]);
        #[expect(
            unsafe_code,
            reason = "this frame built the name and still owns the only reference to it; the \
                      member borrowed it"
        )]
        drop(unsafe { nvs_runtime::OwnedValue::from_raw(name) });
        answer
    }

    /// A name past [`super::KEY_BYTES`] throws without quoting it, and one at
    /// the bound is written.
    #[test]
    fn a_metric_name_past_the_key_bound_throws_without_quoting_it() {
        let mut ctx = Ctx::buffered();
        let long = "a".repeat(super::KEY_BYTES + 1);
        assert!(
            called(
                nvs_core_metrics_increment::HELPER,
                &mut ctx,
                &long,
                Value::null()
            )
            .is_err()
        );
        let message = ctx.take_pending().expect("a throw is pending");
        assert!(message.contains("at most 1024 bytes"), "{message}");
        assert!(
            !message.contains(&long[..100]),
            "the message quotes the name"
        );

        let at_bound = "b".repeat(super::KEY_BYTES);
        assert!(
            called(
                nvs_core_metrics_increment::HELPER,
                &mut ctx,
                &at_bound,
                Value::null()
            )
            .is_ok()
        );
    }

    /// A call with more than [`super::MAX_LABELS`] labels throws before it
    /// copies one and records nothing, and a call at the bound is recorded.
    // covers: Core\Metrics::increment, Core\Metrics::observe, Core\Metrics::setGauge
    #[test]
    fn a_call_with_more_labels_than_the_bound_throws_and_records_nothing() {
        let mut ctx = Ctx::buffered();
        let labels = |count: usize| {
            let mut bag = NvsArray::new();
            for n in 0..count {
                bag.set(
                    NvsStr::new(format!("k{n}").as_bytes()),
                    Value::text("shared"),
                );
            }
            OwnedValue::from(bag)
        };
        let past = labels(super::MAX_LABELS + 1);
        let at_bound = labels(super::MAX_LABELS);
        for (member, name, value) in [
            (
                nvs_core_metrics_increment::HELPER,
                "wide_total",
                Value::uint(1),
            ),
            (
                nvs_core_metrics_observe::HELPER,
                "wide_seconds",
                Value::float(1.0),
            ),
            (
                nvs_core_metrics_set_gauge::HELPER,
                "wide_level",
                Value::float(1.0),
            ),
        ] {
            let written = OwnedValue::text(name);
            let mut call = |bag: &OwnedValue| {
                nvs_runtime::call(
                    member,
                    &mut ctx,
                    &[Value::null(), written.get(), value, bag.get()],
                )
                .map_err(|_| ctx.take_pending().expect("a throw is pending"))
            };
            let message = call(&past).expect_err("one label past the bound throws");
            assert!(
                message.contains("at most 64 labels, and this call has 65"),
                "{message}"
            );
            // A refused call that had fixed the label names would make this
            // one throw for its other names.
            call(&at_bound).expect("a call at the bound is recorded");
        }
        let registry = metrics::on_this_core().expect("the first write built this thread's one");
        assert_eq!(registry.labels("wide_total").map(<[_]>::len), Some(64));
    }

    /// `rule:observability/metrics-three-members`: `setGauge` *sets* the level, so
    /// a lower write replaces a higher one, and a counter write under the same
    /// name throws and leaves the level as it was.
    // covers: Core\Metrics::setGauge
    #[test]
    fn gauge_sets_the_level_and_a_lower_write_replaces_a_higher_one() {
        let mut ctx = Ctx::buffered();
        for level in [5.0, 2.0] {
            called(
                nvs_core_metrics_set_gauge::HELPER,
                &mut ctx,
                "pool_connections_open",
                Value::float(level),
            )
            .expect("a gauge write is recorded");
        }
        called(
            nvs_core_metrics_increment::HELPER,
            &mut ctx,
            "pool_connections_open",
            Value::uint(1),
        )
        .expect_err("a counter write disagrees with the gauge that fixed the name");
        let message = ctx.take_pending().expect("the refusal left a message");
        assert!(message.contains("in a callable reference"), "{message}");
        assert!(message.contains(r"`Core\Metrics::increment`"), "{message}");

        let registry = metrics::on_this_core().expect("the first write built this thread's one");
        assert_eq!(
            registry.read("pool_connections_open", &[]),
            Some(&metrics::Value::Gauge(2.0))
        );
    }

    /// `rule:observability/metrics-three-members`: `increment` adds one when
    /// `by` is left out, and adds `by` when it is given.
    // covers: Core\Metrics::increment
    #[test]
    fn increment_adds_one_by_default_and_by_when_given() {
        let mut ctx = Ctx::buffered();
        called(
            nvs_core_metrics_increment::HELPER,
            &mut ctx,
            "emails_sent_total",
            Value::null(),
        )
        .expect("a counter write is recorded");
        called(
            nvs_core_metrics_increment::HELPER,
            &mut ctx,
            "emails_sent_total",
            Value::uint(4),
        )
        .expect("a second write accumulates");

        let registry = metrics::on_this_core().expect("the first write built this thread's one");
        assert_eq!(
            registry.read("emails_sent_total", &[]),
            Some(&metrics::Value::Counter(5))
        );
    }

    /// `rule:observability/metrics-three-members`: `observe` keeps every
    /// observation, so two calls give a histogram of count two and their sum.
    // covers: Core\Metrics::observe
    #[test]
    fn observe_counts_every_observation_and_sums_them() {
        let mut ctx = Ctx::buffered();
        for seconds in [0.5, 1.5] {
            called(
                nvs_core_metrics_observe::HELPER,
                &mut ctx,
                "upload_seconds",
                Value::float(seconds),
            )
            .expect("a histogram write is recorded");
        }

        let registry = metrics::on_this_core().expect("the first write built this thread's one");
        match registry.read("upload_seconds", &[]) {
            Some(metrics::Value::Histogram(histogram)) => {
                assert_eq!(histogram.count, 2);
                assert!((histogram.sum - 2.0).abs() < 1e-9, "{}", histogram.sum);
            }
            other => panic!("`observe` fixes the name to a histogram, and this read {other:?}"),
        }
    }

    /// `rule:observability/metrics-three-members`: three verbs, three kinds,
    /// and no fourth member that reads one back
    /// (`rule:observability/a-registry-is-per-core-and-nothing-reads-it`).
    #[test]
    fn core_metrics_is_a_registered_class() {
        assert_eq!(NAME, r"Core\Metrics");
        assert!(
            crate::registry::CLASSES
                .iter()
                .any(|class| class.name == NAME),
            "`Core\\Metrics` is registered"
        );
        let members: Vec<&str> = CLASS.methods.iter().map(|method| method.name).collect();
        assert_eq!(members, ["increment", "observe", "setGauge"]);
        assert!(CLASS.instance.is_empty());
        for method in CLASS.methods {
            assert!(
                matches!(method.return_ty, CoreTy::Void),
                "{} answers nothing back",
                method.name
            );
            assert!(
                matches!(method.params[0], CoreTy::Text(Qual::Sink)),
                "{}'s name is a sink",
                method.name
            );
        }
    }

    /// `rule:observability/metrics-three-members`: the kind belongs to the
    /// series, so a second verb disagreeing with the first is a `LogicError`
    /// naming **both** the call that fixed the name and the call that
    /// disagreed, and the disagreeing call records nothing.
    #[test]
    fn a_metrics_name_used_as_a_gauge_then_incremented_throws_naming_both_sites() {
        metrics::record(
            || Some("queue.nvs:12".to_owned()),
            "queue_depth",
            Written::Gauge(7.0),
            &[],
        )
        .expect("a gauge write fixes the name to a gauge");
        let refusal = metrics::record(
            || Some("queue.nvs:31".to_owned()),
            "queue_depth",
            Written::Increment(1),
            &[],
        )
        .expect_err("a counter write disagrees with the gauge that fixed the name");
        assert!(
            matches!(refusal, Refused::Kind { .. }),
            "a verb disagreeing about the kind is a kind refusal, not {refusal:?}"
        );

        match mismatch("increment", "queue_depth", &refusal, Some("queue.nvs:31")) {
            Fault::Thrown(class, message) => {
                assert_eq!(class, ThrownClass::Logic);
                assert!(message.contains(&refusal.to_string()), "{message}");
                assert!(message.contains("fixed at queue.nvs:12"), "{message}");
                assert!(message.contains("written at queue.nvs:31"), "{message}");
                assert!(message.contains(r"`Core\Metrics::increment`"), "{message}");
            }
            other => panic!("a kind mismatch is a thrown `LogicError`, and this is {other:?}"),
        }

        let registry = metrics::on_this_core().expect("the first write built this thread's one");
        assert_eq!(
            registry.read("queue_depth", &[]),
            Some(&metrics::Value::Gauge(7.0)),
            "the refused call left the gauge as the call that fixed it wrote it"
        );
    }

    /// `rule:observability/the-exporter-is-a-feature-and-core-metrics-is-not`:
    /// this crate cannot depend on `nvs-server`, so this test binary *is* a
    /// build with no exporter — and all three verbs still accumulate into the
    /// per-core registry, which is the whole behavioural difference that rule
    /// allows between builds.
    #[test]
    fn core_metrics_accumulates_with_the_exporter_feature_off() {
        let mail = [("queue", "mail")];
        metrics::record(
            || Some("jobs.nvs:8".to_owned()),
            "jobs_run_total",
            Written::Increment(2),
            &mail,
        )
        .expect("a counter write is recorded");
        metrics::record(
            || Some("jobs.nvs:8".to_owned()),
            "jobs_run_total",
            Written::Increment(1),
            &mail,
        )
        .expect("a second write accumulates onto the first");
        metrics::record(
            || Some("jobs.nvs:9".to_owned()),
            "job_seconds",
            Written::Observe(0.25),
            &[],
        )
        .expect("a histogram write is recorded");
        metrics::record(
            || Some("jobs.nvs:10".to_owned()),
            "workers_idle",
            Written::Gauge(4.0),
            &[],
        )
        .expect("a gauge write is recorded");

        let registry = metrics::on_this_core().expect("a write builds this thread's registry");
        assert!(
            registry.exporter().is_none(),
            "nothing here exports, and the series accumulate regardless"
        );
        assert_eq!(
            registry.read("jobs_run_total", &mail),
            Some(&metrics::Value::Counter(3))
        );
        assert_eq!(
            registry.read("workers_idle", &[]),
            Some(&metrics::Value::Gauge(4.0))
        );
        match registry.read("job_seconds", &[]) {
            Some(metrics::Value::Histogram(histogram)) => {
                assert_eq!(histogram.count, 1);
                assert!((histogram.sum - 0.25).abs() < 1e-9, "{}", histogram.sum);
            }
            other => panic!("`observe` fixes the name to a histogram, and this read {other:?}"),
        }
    }
}
