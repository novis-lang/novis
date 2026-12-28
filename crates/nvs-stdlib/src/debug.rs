//! `Core\Debug` — `rule:errors/debug-dump`'s `dump` and `render`, and the walk that turns a runtime value into
//! `rule:errors/diagnostic-record`'s record.
//!
//! The probes' start and stop pairs and the coverage read-back are here too.
//! `rule:testing/debug-surface` is their whole contract, and [`start`] and
//! [`start_sink`] are the two doors every start goes through.
//!
//! ```text
//! Core\Debug::dump(mixed ...$values): void
//! Core\Debug::render(mixed $value): Core\Cli\Text
//! ```
//!
//! **There is no format argument on either, and there is no `dumpRaw`.** The
//! sink in force is the only input to which rendering runs
//! (`rule:errors/renderings`), which is
//! what keeps the five producers from each growing a `$format` parameter and
//! the renderings from becoming twenty. [`rendered_for`] is the whole of that
//! choice, asked of the channel the bytes leave through: a dump reaching a
//! terminal leaves through `nvs_runtime::Ctx::write_diagnostic` and a block
//! appended to a response leaves through the body, so each takes that
//! channel's own carrier and neither is a table this module states twice.
//!
//! # Where a dump lands
//!
//! `rule:errors/debug-dump`'s table, and [`nvs_core_debug_dump`] is the whole
//! of the routing.
//! Outside a request — a CLI program, a scheduled script, a job worker, a test
//! — a dump goes to **stderr**, never stdout, so `prog | jq` and
//! `prog > out.txt` keep working while a program is being debugged.
//! `nvs_runtime::Ctx::write_diagnostic` is that channel and owns why it is a
//! second sink rather than a fourth `OutputSink` variant. A dump is
//! deliberately *not* captured by `Core\Out::capture`: capturing one would
//! swallow the very output it was written to make visible.
//!
//! **Inside a request a dump is a log record**, at `Log::Level::Debug`, written
//! through `nvs_runtime::Ctx::write_log_record` like `rule:errors/record-producers`'
//! other writers — so `[log] target`, `[log] level` and `[log] format` answer
//! for it too, and a forgotten call in production is a line in whatever the
//! deployment already collects rather than an engine-side channel nobody reads.
//! With no target configured the record goes to the diagnostic channel, as
//! every record does (`rule:errors/engine-floor`).
//!
//! **With `[debug] store` on, a dump is also one debug spool `dump` line**, in
//! both rows, written through `nvs_runtime::Ctx::spool_dump`. Its log record
//! then goes through `nvs_runtime::Ctx::write_unspooled_record`, which writes no
//! spool `log` line, so the viewer shows a dump once.
//!
//! **`[debug] inline` adds the block, and changes nothing else.** With the
//! directive in force the same record is rendered a second time, for the body's
//! own carrier, and handed to `nvs_runtime::Ctx::append_inline_debug` — which
//! holds it until the request finishes and appends it there, and owns why the
//! two questions that placement turns on are answerable only at the end. The
//! record is written in both modes; the block is the whole of what the
//! directive buys. It is `OffOnly` on `nvs_config::settable::SETTABLE`, so a
//! request may turn its own inline output off and can never turn it on, which
//! leaves the run mode's default as the only thing that enables it — and a host
//! that wrote no configuration starts in `production`, where it is off.
//!
//! The HTTP rows of that table are the security half of the rule: PHP's
//! most-exploited information disclosure is not a bug in `var_dump`, it is
//! that `var_dump` writes to *output*. Here a forgotten call writes a log line
//! wherever it was made, and the one spelling that would put it in a response
//! body is a directive whose ceiling is closed by default and which no request
//! can open. A JSON body is never modified in either mode.
//!
//! # `render`, and why it is one member rather than a second mechanism
//!
//! `render` answers a carrier rather than a `string`, so a dump can be
//! *embedded* rather than written, by
//! `rule:security/capture-answers-the-carrier`
//! 's rule verbatim. Because it answers a carrier, `echo Core\Debug::render($x)`
//! is singly escaped: those bytes have already been through the record's own
//! transformations, and the carrier is what stops the next `echo` escaping
//! them again.
//!
//! **The carrier is `Core\Cli\Text` under every sink, and that is a bound
//! rather than a hole.** A member answering the sink's own carrier would have
//! to *declare* both of `rule:errors/renderings`' two, and which arm a call
//! answers is the channel's question rather than the program's:
//! [`rendered_for`] asks the sink in force, so a caller narrowing that union
//! with `is` (`rule:types/type-test`) would be branching on the deployment's
//! configuration and never on anything its own source says. Declaring one
//! class while answering the other is the worse trade, since it hands a
//! `Core\Html\Markup` to the `as string` conversion written for the terminal
//! carrier and bypasses `rule:core-classes/html-to-source`'s demand for a
//! reason. So the plaintext rendering is what `render` answers — one carrier a
//! caller can embed under either sink — and a program that wants the block in
//! a body turns on the directive above instead.
//!
//! **`render` is never coloured, and `dump` to a terminal is.** A dump knows
//! its stream, so [`diagnostic_colour`] reads standard error's depth from the
//! one terminal profile. A rendered value has no stream yet, and the same
//! bytes are also `rule:testing/inline-snapshots`' snapshot text, which must
//! not change with the terminal a test runs in.
//!
//! # The walk is not here
//!
//! What turns a runtime value into `rule:errors/diagnostic-record`'s nodes is
//! `nvs_runtime::record`, and `dump` is one of its callers. It sits there
//! because `nvs_runtime::floor::uncaught` is a producer too and runs where no
//! `Core` class may be depended on; that module's header owns which
//! transformations the walk applies, what it still cannot see, and why one walk
//! rather than two.

use nvs_config::capability::Cap;
use nvs_render::plain::Colour;
use nvs_render::{Level, Node, Record, Source};
use nvs_runtime::{Ctx, DebugFlags, Fault, NvsArray, NvsStr, Tag, ThrownClass, Value};

use crate::registry::{
    ClassDoc, Const, CoreClass, CoreMethod, CoreTy, ErrorDoc, MethodDoc, ParamDoc, Qual, TextOrigin,
};

/// The class's fully-qualified name.
pub(crate) const NAME: &str = r"Core\Debug";

/// `Core\Debug`'s class card — `rule:core-api/reference-card`.
const CARD: ClassDoc = ClassDoc {
    short: "Shows any value in a readable form while you debug a program. It can print the \
            value to stderr or return it as a string.",
};

/// `Core\Debug`: `rule:errors/debug-dump`'s `dump` and `render`, then
/// `rule:testing/debug-surface`'s start and stop pair per probe and the coverage read-back.
// rank: 450
pub(crate) const CLASS: CoreClass = CoreClass {
    properties: &[],
    name: NAME,
    doc: Some(&CARD),
    methods: &[
        CoreMethod {
            name: "dump",
            names: &["values"],
            params: &[CoreTy::Variadic(&CoreTy::Mixed)],
            defaults: &[],
            return_ty: CoreTy::Void,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_debug_dump",
            doc: Some(&DUMP_DOC),
        },
        CoreMethod {
            name: "render",
            names: &["value"],
            params: &[CoreTy::Mixed],
            defaults: &[],
            return_ty: CoreTy::Instance(crate::cli::NAME),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_debug_render",
            doc: Some(&RENDER_DOC),
        },
        CoreMethod {
            name: "startCoverage",
            names: &["branches"],
            params: &[CoreTy::Bool],
            defaults: &[Const::Bool(false)],
            return_ty: CoreTy::Void,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_debug_start_coverage",
            doc: Some(&START_COVERAGE_DOC),
        },
        CoreMethod {
            name: "stopCoverage",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Void,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_debug_stop_coverage",
            doc: Some(&STOP_COVERAGE_DOC),
        },
        CoreMethod {
            name: "coverage",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Array(&CoreTy::Array(&CoreTy::Int)),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_debug_coverage",
            doc: Some(&COVERAGE_DOC),
        },
        CoreMethod {
            name: "startTrace",
            names: &["path"],
            params: &[CoreTy::Path(Qual::Sink)],
            defaults: &[],
            return_ty: CoreTy::Void,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_debug_start_trace",
            doc: Some(&START_TRACE_DOC),
        },
        CoreMethod {
            name: "recordIfArmed",
            names: &["point"],
            params: &[CoreTy::Text(Qual::Sink)],
            defaults: &[],
            return_ty: CoreTy::Bool,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_debug_record_if_armed",
            doc: Some(&RECORD_IF_ARMED_DOC),
        },
        CoreMethod {
            name: "stopTrace",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Void,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_debug_stop_trace",
            doc: Some(&STOP_TRACE_DOC),
        },
        CoreMethod {
            name: "startProfile",
            names: &["path"],
            params: &[CoreTy::Path(Qual::Sink)],
            defaults: &[],
            return_ty: CoreTy::Void,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_debug_start_profile",
            doc: Some(&START_PROFILE_DOC),
        },
        CoreMethod {
            name: "stopProfile",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Void,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_debug_stop_profile",
            doc: Some(&STOP_PROFILE_DOC),
        },
    ],
    instance: &[],
    slots: &[],
    constants: &[],
};

/// `Core\Debug::dump`'s reference card — `rule:core-api/reference-card`.
const DUMP_DOC: MethodDoc = MethodDoc {
    short: "Writes each value in a readable form, for debugging. It never writes to standard \
            output. Outside a web request, it writes to standard error, in colour when standard \
            error is a terminal that shows colour. \
            Inside a web request, it writes a log record at the `Debug` level. In production, \
            that record is not kept unless `[log] level` is `\"Debug\"`. With `[debug] inline`, \
            the dump is also added to an HTML response.",
    params: &[ParamDoc {
        name: "values",
        desc: "Any number of values. Control bytes and bidirectional text characters are shown \
               as visible text. A deep or long structure is shortened, and a cycle is shown as \
               a cycle. A `secret` property is hidden.",
        shape: &[],
    }],
    ret: "Nothing. A call with no arguments writes nothing. `Core\\Out::capture` never \
          captures a dump.",
    errors: &[],
};

/// `Core\Debug::render`'s reference card — `rule:core-api/reference-card`.
const RENDER_DOC: MethodDoc = MethodDoc {
    short: "Formats `$value` exactly as `dump` does, and returns it as a `Core\\Cli\\Text`. It \
            writes nothing. You can put the result into your own output, and it is escaped \
            only once.",
    params: &[ParamDoc {
        name: "value",
        desc: "The value to format. It is formatted the same way as a value given to `dump`.",
        shape: &[],
    }],
    ret: "The plain text as a `Core\\Cli\\Text`, wherever the output goes. It has no colour \
          and no newline at the end.",
    errors: &[],
};

/// The error a start throws when `[debug] mode` does not include its probe.
const NOT_IN_MODE: ErrorDoc = ErrorDoc {
    error: "RuntimeError",
    desc: "`[debug] mode` in `nvs.toml` does not include the name this method needs.",
};

/// `Core\Debug::startCoverage`'s reference card — `rule:core-api/reference-card`.
const START_COVERAGE_DOC: MethodDoc = MethodDoc {
    short: "Starts counting how many times each line runs. Read the counts with `coverage`. \
            `[debug] mode` must include `\"coverage\"`.",
    params: &[ParamDoc {
        name: "branches",
        desc: "When `true`, each side of every `if` and loop condition is counted too. \
               `coverage` does not return these counts. The coverage report of `nvs test` \
               shows them. `[debug] mode` must then also include `\"branch\"`.",
        shape: &[],
    }],
    ret: "Nothing. Counting goes on until `stopCoverage`.",
    errors: &[NOT_IN_MODE],
};

/// `Core\Debug::stopCoverage`'s reference card — `rule:core-api/reference-card`.
const STOP_COVERAGE_DOC: MethodDoc = MethodDoc {
    short: "Stops counting lines and branches. The counts so far are kept.",
    params: &[],
    ret: "Nothing. It does nothing when coverage is not running.",
    errors: &[],
};

/// `Core\Debug::coverage`'s reference card — `rule:core-api/reference-card`.
const COVERAGE_DOC: MethodDoc = MethodDoc {
    short: "Returns how many times each line ran. The keys are file paths. Each value is an \
            array from a line number to its count.",
    params: &[],
    ret: "Only lines that ran are listed. Lines are counted from the first line when \
          `[debug] mode` includes `\"coverage\"`, and when `nvs test` runs with a coverage \
          option. Otherwise the array is empty.",
    errors: &[],
};

/// `Core\Debug::recordIfArmed`'s reference card — `rule:core-api/reference-card`.
const RECORD_IF_ARMED_DOC: MethodDoc = MethodDoc {
    short: "Checks whether a developer started a capture for `$point`. A capture records \
            requests for a time the developer chooses. A developer starts one in the debug \
            viewer, the web page that `nvs debug` serves. While a capture for `$point` runs, the \
            server records the rest of this request.",
    params: &[ParamDoc {
        name: "point",
        desc: "A name for this place in your code, such as `'checkout'`. A developer types this \
               name in the viewer to start a capture for it.",
        shape: &[],
    }],
    ret: "`true` when the server records this request after this call. Otherwise `false`, and \
          the call changes nothing.",
    errors: &[],
};

/// `Core\Debug::startTrace`'s reference card — `rule:core-api/reference-card`.
const START_TRACE_DOC: MethodDoc = MethodDoc {
    short: "Starts writing a trace of every call to the file at `$path`. Each line of the file is \
            one JSON object. `[debug] mode` must include `\"trace\"`.",
    params: &[ParamDoc {
        name: "path",
        desc: "The file to write. The capability `debug.trace` must grant this path. Permission \
               to write files is not enough.",
        shape: &[],
    }],
    ret: "Nothing. The trace goes on until `stopTrace`.",
    errors: &[
        NOT_IN_MODE,
        ErrorDoc {
            error: "RuntimeError",
            desc: "The configuration does not grant `debug.trace` for this path.",
        },
        ErrorDoc {
            error: "LogicError",
            desc: "A trace started by `startTrace` is already running.",
        },
    ],
};

/// `Core\Debug::stopTrace`'s reference card — `rule:core-api/reference-card`.
const STOP_TRACE_DOC: MethodDoc = MethodDoc {
    short: "Stops the trace and closes its file.",
    params: &[],
    ret: "Nothing. It does nothing when no trace is running.",
    errors: &[ErrorDoc {
        error: "RuntimeError",
        desc: "Not every call could be written to the file. The trace is stopped anyway.",
    }],
};

/// `Core\Debug::startProfile`'s reference card — `rule:core-api/reference-card`.
const START_PROFILE_DOC: MethodDoc = MethodDoc {
    short: "Starts timing every call, and writes the result to the file at `$path` in the \
            speedscope format. `[debug] mode` must include `\"profile\"`. Timing every call \
            adds a small cost to each one. So code with many small calls looks slower in the \
            profile than it is.",
    params: &[ParamDoc {
        name: "path",
        desc: "The file to write. The capability `debug.profile` must grant this path. \
               Permission to write files is not enough.",
        shape: &[],
    }],
    ret: "Nothing. The profile goes on until `stopProfile`.",
    errors: &[
        NOT_IN_MODE,
        ErrorDoc {
            error: "RuntimeError",
            desc: "The configuration does not grant `debug.profile` for this path.",
        },
        ErrorDoc {
            error: "LogicError",
            desc: "A profile started by `startProfile` is already running.",
        },
    ],
};

/// `Core\Debug::stopProfile`'s reference card — `rule:core-api/reference-card`.
const STOP_PROFILE_DOC: MethodDoc = MethodDoc {
    short: "Stops timing calls and closes the profile's file.",
    params: &[],
    ret: "Nothing. It does nothing when no profile is running.",
    errors: &[],
};

/// The address of one of *this* module's symbols, or `None` for a symbol that
/// belongs to another domain. See [`crate::symbols`].
pub(crate) fn address(symbol: &str) -> Option<nvs_runtime::Entry> {
    Some(nvs_runtime::Entry::borrowed(match symbol {
        "nvs_core_debug_dump" => nvs_core_debug_dump::ENTRY,
        "nvs_core_debug_render" => nvs_core_debug_render::ENTRY,
        "nvs_core_debug_start_coverage" => nvs_core_debug_start_coverage::ENTRY,
        "nvs_core_debug_stop_coverage" => nvs_core_debug_stop_coverage::ENTRY,
        "nvs_core_debug_coverage" => nvs_core_debug_coverage::ENTRY,
        "nvs_core_debug_start_trace" => nvs_core_debug_start_trace::ENTRY,
        "nvs_core_debug_stop_trace" => nvs_core_debug_stop_trace::ENTRY,
        "nvs_core_debug_record_if_armed" => nvs_core_debug_record_if_armed::ENTRY,
        "nvs_core_debug_start_profile" => nvs_core_debug_start_profile::ENTRY,
        "nvs_core_debug_stop_profile" => nvs_core_debug_stop_profile::ENTRY,
        _ => return None,
    }))
}

nvs_runtime::nvs_helper! {
    /// `Core\Debug::dump(mixed ...$values): void` — one node per argument,
    /// written to the diagnostic channel.
    ///
    /// The tail arrives as one `array` argument holding the arguments under
    /// `"0"`, `"1"`, … — [`crate::registry::CoreTy::Variadic`] owns why — and
    /// ahead of it is where this call was written, which
    /// [`crate::registry::SOURCE_MEMBERS`] puts in argument 0 and owns the
    /// position of.
    ///
    /// A dump with no arguments at all writes nothing rather than an empty
    /// line: `Core\Debug::dump()` says nothing, and a blank line in a build
    /// log is worse than silence.
    ///
    /// The two destinations below are `rule:errors/debug-dump`'s table and the
    /// module doc is where
    /// each row's reasoning is. What decides between them is whether this
    /// context is answering a request, asked the same way
    /// `Ctx::stamp_envelope` asks it — the request and not the sink, so that a
    /// `spawn script` child inside one, which takes its parent's carrier and
    /// answers no response of its own, is still a program whose dumps belong
    /// in that request's log.
    fn nvs_core_debug_dump(ctx, args: [2]) {
        #[expect(
            unsafe_code,
            reason = "the carrier came out of a `SourceConst` the compiled unit baked into its own data section, which outlives every request served from it"
        )]
        let source = unsafe { nvs_runtime::source::of_operand(args[0]) };
        let mut record = record_of(source, &args[1])?;
        if record.nodes.is_empty() {
            return Ok(Value::null());
        }
        // The debug spool's `dump` line, in both rows of the table, when
        // `[debug] store` is in force. It is written here once, so the log
        // record below writes no `log` line beside it.
        ctx.spool_dump(&record);
        if ctx.inbound().is_none() {
            let rendered = rendered_for(
                ctx.diagnostic_carrier(),
                &record.nodes,
                diagnostic_colour(ctx),
            );
            // Unreachable from source: the only diagnostic sink that can fail
            // is `OutputSink::Stderr` — `Buffer` and `Sink` never do, which
            // `Ctx::write_diagnostic`'s `# Errors` states — and nothing in the
            // language moves the channel or closes the descriptor. Only the
            // host can, by breaking the stderr it handed the process.
            ctx.write_diagnostic(rendered.as_bytes())
                .map_err(|e| Fault::fatal(format!("Core\\Debug::dump could not write: {e}")))?;
            return Ok(Value::null());
        }
        // Rendered for `Ctx::carrier` and not for the diagnostic channel's:
        // these bytes leave through the response body, so that is the sink in
        // force for them. The nodes and never the envelope, which is what makes
        // this the same rendering the terminal row gets rather than a third one
        // — `rule:errors/renderings` gives the envelope's keys to the log
        // target, and the record below is where they go.
        if inline(ctx) {
            let block = rendered_for(ctx.carrier(), &record.nodes, Colour::None);
            ctx.append_inline_debug(&block);
        }
        ctx.stamp_envelope(&mut record.envelope);
        // Swallowed rather than raised, which is `rule:errors/engine-floor`'s
        // answer for every record write: a log target that could not be written
        // is not a reason to fail the program that was being debugged, and
        // `Core\Log::write` beside it makes the same call.
        drop(ctx.write_unspooled_record(&record));
        Ok(Value::null())
    }
}

/// Whether `[debug] inline` is in force — `rule:errors/debug-dump`'s two HTML
/// rows, and the only input to this module that is not a value being dumped.
///
/// Read **in force** rather than off the snapshot, unlike `[debug]
/// keep_temporary` beside it in `nvs_runtime::sweep`: that key is not on
/// `nvs_config::settable::SETTABLE`, while this one is listed `OffOnly`, so a request
/// that turned its own inline output off has written an overlay entry that only
/// `nvs_config::Request::get` sees. A context carrying no configuration at all
/// — every `.nvst` case, every unit test — answers `false`, which is the
/// fail-closed direction and the same one an unconfigured host gets.
fn inline(ctx: &Ctx) -> bool {
    ctx.config()
        .and_then(|config| config.get("debug.inline"))
        .is_some_and(|value| value == "true")
}

nvs_runtime::nvs_helper! {
    /// `Core\Debug::render(mixed $value): Core\Cli\Text` — the same record,
    /// answered as the sink's carrier instead of written.
    ///
    /// `rule:security/capture-answers-the-carrier`'s rule verbatim: bytes that have been through a sink
    /// cannot be handed back as a `string` without the next `echo` escaping
    /// them a second time, so this answers what `Core\Out::capture` answers.
    ///
    /// The terminal carrier under every sink, which the module doc states as a
    /// bound: the answer's class is a *declared* type, and the two carriers
    /// have no spelling a program could tell apart.
    fn nvs_core_debug_render(_ctx, args: [1]) {
        Ok(crate::cli::built(nvs_runtime::OwnedValue::text(&rendered(args[0]))))
    }
}

/// Turns `bits` on under the ceiling `[debug] mode` set, or throws the `RuntimeError` naming the
/// first probe it lacks — `rule:testing/debug-mode-directive`'s *narrow and never widen*.
///
/// A `RuntimeError` and not a `LogicError`, for the reason a capability denial is one
/// (`rule:security/denial-is-a-runtime-error`): the deployment said no, and a program that runs on
/// without the probe is a reasonable program.
fn start(ctx: &mut Ctx, bits: DebugFlags, member: &str) -> Result<(), Fault> {
    ctx.start_probes(bits).map_err(|missing| {
        let name = PROBES
            .iter()
            .find(|(bit, _)| missing.contains(*bit))
            .map_or("coverage", |(_, name)| name);
        Fault::thrown(format!(
            "Core\\Debug::{member} cannot start, because `[debug] mode` does not include \
             `\"{name}\"`.\nhelp: add `\"{name}\"` to `mode` under `[debug]` in nvs.toml."
        ))
    })
}

/// Each probe bit a program starts, under the name `[debug] mode` writes it with
/// (`nvs_config::debug::NAMES`).
const PROBES: [(DebugFlags, &str); 4] = [
    (DebugFlags::COVERAGE, "coverage"),
    (DebugFlags::BRANCH, "branch"),
    (DebugFlags::TRACE, "trace"),
    (DebugFlags::PROFILE, "profile"),
];

/// The longest path `startTrace` and `startProfile` take, in bytes: the
/// longest path Windows opens is 32767 UTF-16 units, and no other system
/// opens a longer one.
///
/// **What it spends:** one length comparison per start.
const PATH_BYTES: usize = 32 << 10;

/// The file and line a start's argument 0 names, or an empty file and `0` for a call with no site,
/// such as one through a callable reference. `operand` is always that argument, which a program
/// cannot write: the compiler puts it in front of the written ones.
fn call_site(operand: Value) -> (String, u32) {
    #[expect(
        unsafe_code,
        reason = "the carrier came out of a `SourceConst` the compiled unit baked into its own data section, which outlives every request served from it"
    )]
    let source = unsafe { nvs_runtime::source::of_operand(operand) };
    source.map_or((String::new(), 0), |source| (source.file, source.line))
}

/// `startTrace` and `startProfile`'s shared door: the probe under the ceiling, the path under its
/// own grant, and no second start while a sink is named. A path past [`PATH_BYTES`] throws
/// first. The grant is asked next, so a path outside it throws whatever the mode says. A path
/// that passes is short enough that a message quotes it whole. The result is the resolved path the
/// grant was checked on, which is the one the sink opens.
///
/// **What it spends:** one path per running sink, until its stop.
fn start_sink(
    ctx: &mut Ctx,
    path: &Value,
    probe: (DebugFlags, Cap),
    member: &str,
) -> Result<std::path::PathBuf, Fault> {
    let (bit, cap) = probe;
    // Unreachable from source: the parameter is `CoreTy::Path`, a `string`.
    let text = path.as_text().ok_or_else(|| {
        Fault::fatal(format!(
            "Core\\Debug::{member} expected {:?} for its path, got tag {}",
            Tag::Str,
            path.tag_byte()
        ))
    })?;
    // A path is copied several times on its way to the file system, and once
    // more into the operating system's own form, so a longer one is refused
    // before the first copy.
    if text.len() > PATH_BYTES {
        return Err(Fault::thrown(format!(
            "Core\\Debug::{member}: a path is at most {PATH_BYTES} bytes, and this one is {} bytes",
            text.len()
        )));
    }
    let path = std::path::Path::new(text);
    let at =
        nvs_runtime::capability::resolve_for(ctx, cap, path, &format!("Core\\Debug::{member}"))?;
    let running = if bit == DebugFlags::TRACE {
        ctx.trace_sink().is_some()
    } else {
        ctx.profile_sink().is_some()
    };
    if running {
        let (what, stop) = if bit == DebugFlags::TRACE {
            ("trace", "stopTrace")
        } else {
            ("profile", "stopProfile")
        };
        return Err(Fault::thrown_as(
            ThrownClass::Logic,
            format!(
                "Core\\Debug::{member} cannot start a {what}, because one is already running. \
                 Call `Core\\Debug::{stop}` first."
            ),
        ));
    }
    start(ctx, bit, member)?;
    Ok(at)
}

nvs_runtime::nvs_helper! {
    /// `Core\Debug::startCoverage(bool $branches = false): void` — the line probe, and the edge
    /// probe beside it when `$branches` is `true`, under the ceiling.
    fn nvs_core_debug_start_coverage(ctx, args: [1]) {
        let bits = if args[0].as_bool() == Some(true) {
            DebugFlags::COVERAGE | DebugFlags::BRANCH
        } else {
            DebugFlags::COVERAGE
        };
        start(ctx, bits, "startCoverage")?;
        Ok(Value::null())
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Debug::stopCoverage(): void` — both coverage bits off, the table untouched.
    fn nvs_core_debug_stop_coverage(ctx, args: [0]) {
        ctx.stop_probes(DebugFlags::COVERAGE | DebugFlags::BRANCH);
        Ok(Value::null())
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Debug::coverage(): array<array<int>>` — `nvs_runtime::StmtHits::line_counts` as a
    /// value, path to line to count.
    ///
    /// The table is the host's, so this reads it whether or not a probe is on now. Lines a
    /// statement ran on and none other, so the answer grows with the code a request touched and
    /// never with the program's size.
    fn nvs_core_debug_coverage(ctx, args: [0]) {
        let mut files = NvsArray::new();
        if let Some(hits) = ctx.stmt_hits() {
            for (path, lines) in hits.line_counts() {
                let mut counts = NvsArray::new();
                for (line, count) in lines {
                    counts.set_index(i64::from(line), Value::int(i64::try_from(count).unwrap_or(i64::MAX)));
                }
                files.set(NvsStr::new(path.as_bytes()), Value::array(counts));
            }
        }
        Ok(Value::array(files))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Debug::startTrace(string $path): void` — the call probe on, and the file its calls
    /// stream to created. A file that cannot be created turns the probe back off and throws.
    ///
    /// Argument 0 is the call site (`crate::registry::SOURCE_MEMBERS`), which the spool's
    /// `trace` line names.
    fn nvs_core_debug_start_trace(ctx, args: [2]) {
        let (file, line) = call_site(args[0]);
        let path = start_sink(ctx, &args[1], (DebugFlags::TRACE, Cap::DebugTrace), "startTrace")?;
        match nvs_runtime::TraceSink::create(&path) {
            Ok(sink) => {
                ctx.set_trace_sink(Some(sink));
                // One spool line per created trace file, and nothing where `[debug] store` is off.
                nvs_runtime::spool::record(
                    ctx,
                    nvs_runtime::spool::Record::Trace(nvs_runtime::spool::Trace {
                        path: path.display().to_string(),
                        file,
                        line,
                    }),
                );
                Ok(Value::null())
            }
            Err(err) => {
                ctx.stop_probes(DebugFlags::TRACE);
                Err(Fault::thrown(format!(
                    "Core\\Debug::startTrace cannot create `{}`: {err}.",
                    path.display()
                )))
            }
        }
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Debug::recordIfArmed(string $point): bool` — whether an armed capture records this
    /// request, taking the grant of one armed for `$point` where the request has none yet
    /// (`rule:testing/a-capture-is-armed-for-a-window`). It arms nothing, so code names where a
    /// request may be recorded and only a developer decides when. With nothing armed it reads one
    /// atomic number. A request that already has a grant takes no count of another capture.
    fn nvs_core_debug_record_if_armed(ctx, args: [1]) {
        // unreachable from source: the parameter is a `string`, so `E0401` refuses an argument
        // of another type before the call.
        let Some(point) = args[0].as_text() else {
            return Err(Fault::fatal(format!(
                "Core\\Debug::recordIfArmed expected {:?} for its point, got tag {}",
                Tag::Str,
                args[0].tag_byte()
            )));
        };
        if ctx.config().and_then(nvs_config::Request::capture).is_some() {
            return Ok(Value::bool(true));
        }
        if ctx.config().is_none() || !nvs_config::capture::any_armed() {
            return Ok(Value::bool(false));
        }
        let Some(grant) = nvs_config::capture::at_point(std::time::Instant::now(), point) else {
            return Ok(Value::bool(false));
        };
        ctx.set_capture(grant);
        Ok(Value::bool(true))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Debug::stopTrace(): void` — the call probe off and its file closed. The probe is off
    /// even when the close fails, and the failure throws, because the file is missing calls.
    fn nvs_core_debug_stop_trace(ctx, args: [0]) {
        ctx.stop_probes(DebugFlags::TRACE);
        let Some(sink) = ctx.set_trace_sink(None) else {
            return Ok(Value::null());
        };
        let path = sink.path().to_path_buf();
        // no case can reach this: a write fails only when the disk does, and no
        // conformance case can fill one. `a_failed_write_throws_at_the_stop`
        // asserts it instead, against `/dev/full`.
        sink.finish().map_err(|err| {
            Fault::thrown(format!(
                "Core\\Debug::stopTrace could not write every call to `{}`: {err}.",
                path.display()
            ))
        })?;
        Ok(Value::null())
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Debug::startProfile(string $path): void` — the timing probe on, its sink named.
    ///
    /// Argument 0 is the call site (`crate::registry::SOURCE_MEMBERS`), which the spool's
    /// `profile` line names.
    fn nvs_core_debug_start_profile(ctx, args: [2]) {
        let (file, line) = call_site(args[0]);
        let path = start_sink(ctx, &args[1], (DebugFlags::PROFILE, Cap::DebugProfile), "startProfile")?;
        let label = path.display().to_string();
        match nvs_runtime::Profiler::create(&path, nvs_runtime::ProfileFormat::Speedscope, &label) {
            Ok(profiler) => {
                ctx.set_profile_sink(Some(profiler.track("main")));
                // The viewer names the file under the request (`rule:testing/a-site-in-the-viewer-opens-in-the-editor`).
                // One spool line per started profile, and nothing where `[debug] store` is off.
                nvs_runtime::spool::record(
                    ctx,
                    nvs_runtime::spool::Record::Profile(nvs_runtime::spool::Profile {
                        path: path.display().to_string(),
                        file,
                        line,
                    }),
                );
                Ok(Value::null())
            }
            Err(err) => {
                ctx.stop_probes(DebugFlags::PROFILE);
                Err(Fault::thrown(format!(
                    "Core\\Debug::startProfile cannot create `{label}`: {err}."
                )))
            }
        }
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Debug::stopProfile(): void` — the timing probe off and its file closed. The probe is
    /// off even when the close fails, and the failure throws, because the file is missing calls.
    /// A profile the host started, such as `nvs run --profile`, stays open until the run ends.
    fn nvs_core_debug_stop_profile(ctx, args: [0]) {
        ctx.stop_probes(DebugFlags::PROFILE);
        let hosts = ctx.run_profile().cloned();
        let Some(track) = ctx.set_profile_sink(None) else {
            return Ok(Value::null());
        };
        let profiler = std::sync::Arc::clone(track.profiler());
        if hosts.is_some_and(|hosts| std::sync::Arc::ptr_eq(&hosts, &profiler)) {
            ctx.set_profile_sink(Some(track));
            return Ok(Value::null());
        }
        drop(track);
        // no case can reach this: a write fails only when the disk does, and no
        // conformance case can fill one. `a_failed_write_throws_at_the_stop`
        // asserts it instead, against `/dev/full`.
        profiler.finish().map_err(|err| {
            Fault::thrown(format!(
                "Core\\Debug::stopProfile could not write every call to `{}`: {err}.",
                profiler.path().display()
            ))
        })?;
        Ok(Value::null())
    }
}

/// One value as a node at a record's root, under the default caps.
///
/// The entry point for a producer outside this module — [`crate::log`]'s
/// `fields` bag is walked through here — so that a value written as a log field
/// and the same value dumped are the same node, with
/// `rule:errors/record-transformations`' transformations
/// applied once and in one place. Everything else about the walk, including
/// what it cannot see, is `nvs_runtime::record`'s.
pub(crate) fn node(value: Value) -> Node {
    nvs_runtime::record::node(value)
}

/// `rule:errors/record-producers`'s *"a record at `Debug`, one node per argument"* — the whole
/// of what `dump` produces.
///
/// `source` is where the call was written, in the argument order the ABI hands
/// it over in: on the envelope rather than among the nodes, because
/// `rule:errors/a-record-names-where-it-was-produced` makes it a property of the
/// record and not one of the values dumped. `None` is the producer with no call
/// site, whose field every rendering omits.
fn record_of(source: Option<Source>, tail: &Value) -> Result<Record, Fault> {
    let mut record = Record::at(Level::Debug);
    record.envelope.source = source;
    // Unreachable from source: `dump`'s one parameter is `CoreTy::Variadic`,
    // so `nvs_ir::lower::lower_call_args` builds this `array<mixed>` rather
    // than any source expression supplying it — the same judgement as
    // `crate::path`'s `join`, which states it in full.
    record.nodes = nvs_runtime::record::nodes(*tail).ok_or_else(|| {
        Fault::fatal(format!(
            "Core\\Debug::dump expected {:?} for its arguments, got tag {}",
            Tag::Array,
            tail.tag_byte()
        ))
    })?;
    Ok(record)
}

/// `nodes` in the rendering `carrier`'s sink takes — `rule:errors/renderings`'
/// table as a function of the carrier alone.
///
/// The carrier rather than the sink, because that is the one form in which
/// every channel already answers the question — `nvs_runtime::Ctx::carrier`
/// for what `echo` writes to, `Ctx::diagnostic_carrier` for what a dump writes
/// to — so a second caller needs no second table. Every carrier that is not the
/// HTML one is a terminal or a stand-in for one, so the plaintext arm is the
/// fail-closed direction and a sink added later keeps it by saying nothing.
///
/// `colour` reaches the plaintext arm alone: the HTML rendering is styled by
/// classes, never by escape sequences.
///
/// Both ask the request's memory limit as they grow. A refused one is empty,
/// and the request stops at its next poll.
fn rendered_for(carrier: &str, nodes: &[Node], colour: Colour) -> String {
    let afford = nvs_runtime::budget::affords;
    if carrier == nvs_runtime::CARRIER_HTML_MARKUP {
        nvs_render::html::render_nodes_within(nodes, afford)
    } else {
        nvs_render::plain::render_nodes_within(nodes, colour, afford)
    }
    .unwrap_or_default()
}

/// Whether a dump written to the diagnostic channel is coloured —
/// `rule:errors/renderings`' *"coloured iff the terminal has colour"*.
///
/// The answer is standard error's depth in the one profile
/// `rule:tooling/the-terminal-profile-resolves-once` resolves, read through
/// [`crate::cli::depth_of`] so `Core\Cli` and a dump cannot disagree about it.
/// A channel that is not standard error shows no colour.
fn diagnostic_colour(ctx: &Ctx) -> Colour {
    let depth = crate::cli::depth_of(nvs_runtime::terminal::Stream::Err);
    if ctx.diagnostic_is_stderr() && depth != nvs_runtime::terminal::ColorDepth::None {
        Colour::Ansi
    } else {
        Colour::None
    }
}

/// One value as `Core\Debug::render` answers it at a terminal: the canonical,
/// ordered, `secret`-redacting text of the whole value, with no trailing
/// newline.
///
/// Public to the crate because
/// `rule:testing/inline-snapshots`'s inline snapshot is *this* rendering held in a string literal in the source —
/// `Core\Test::assertMatchesInline` calls it rather than growing one of its
/// own, so a snapshot and a dump of the same value cannot disagree about what
/// that value looks like, and `rule:errors/record-transformations`' redaction
/// reaches a snapshot for free.
///
/// Without the trailing newline `dump` writes: this answers a *value*, and a
/// caller composing one into a larger output decides where the line ends.
/// `dump` is the one that writes a line.
///
/// The text is empty where the request's memory limit refuses it, and the
/// request then stops at its next poll.
pub(crate) fn rendered(value: Value) -> String {
    let node = node(value);
    let mut text = nvs_render::plain::render_nodes_within(
        std::slice::from_ref(&node),
        Colour::None,
        nvs_runtime::budget::affords,
    )
    .unwrap_or_default();
    text.truncate(text.trim_end_matches('\n').len());
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use nvs_runtime::OwnedValue;

    /// The two rows `rule:errors/debug-dump` declares, as the registry states them — what
    /// `nvs-types` seeds and what `nvs_ir::lower_call_args` flattens against.
    // covers: Core\Debug::render
    #[test]
    fn dump_is_variadic_and_render_answers_the_carrier() {
        let dump = CLASS.methods[0];
        assert_eq!(dump.name, "dump");
        assert!(matches!(dump.params[0], CoreTy::Variadic(&CoreTy::Mixed)));
        assert!(matches!(dump.return_ty, CoreTy::Void));
        let render = CLASS.methods[1];
        assert_eq!(render.name, "render");
        assert!(
            matches!(
                render.return_ty,
                CoreTy::Instance(name) if name == crate::cli::NAME
            ),
            "`render` answers one class under every sink, which the module doc \
             states as a bound: the arm of the union the other reading needs is \
             the channel's question rather than the program's"
        );
    }

    /// **There is no format argument on either member** —
    /// `rule:errors/renderings`. The sink in
    /// force is the only input to which rendering runs, which is what keeps
    /// the renderings from becoming twenty.
    // covers: Core\Debug::dump
    // covers: Core\Debug::render
    #[test]
    fn neither_member_takes_a_format_argument() {
        for method in CLASS.methods {
            assert!(
                !method
                    .params
                    .iter()
                    .any(|param| matches!(param, CoreTy::Options(_))),
                "`{}` grew an options bag, and `rule:errors/renderings` has no room for one",
                method.name
            );
        }
    }

    /// `rule:errors/diagnostic-record`: `Core\Debug::dump` writes to
    /// **stderr** in a CLI program, and standard output stays byte-empty.
    ///
    /// The assertion is made here rather than in a `.nvst` case because
    /// `--EXPECT-ERROR--` is also what tells the runner a case is expected to
    /// *fail*, so the suite has no way to read standard error off a successful
    /// run. What the conformance case asserts instead is the other half — that
    /// a dump puts nothing on standard output — and the two together are the
    /// bullet.
    // covers: Core\Debug::dump
    #[test]
    fn a_dump_writes_to_the_diagnostic_channel_and_not_to_the_output() {
        let mut ctx = nvs_runtime::Ctx::buffered();
        ctx.set_diagnostic_sink(nvs_runtime::OutputSink::Buffer(Vec::new()));
        let mut tail = nvs_runtime::NvsArray::new();
        tail.append(Value::int(7));
        let tail = Value::array(tail);
        nvs_runtime::call(
            nvs_core_debug_dump::HELPER,
            &mut ctx,
            &[Value::null(), tail],
        )
        .expect("a dump cannot fail");
        assert_eq!(
            ctx.take_buffered_diagnostic().as_deref(),
            Some(b"int(7)\n".as_slice())
        );
        assert_eq!(ctx.take_buffered_output().as_deref(), Some(b"".as_slice()));
        #[expect(
            unsafe_code,
            reason = "this frame built the array and still owns the only \
                      reference to it; the helper borrowed it"
        )]
        drop(unsafe { OwnedValue::from_raw(tail) });
    }

    /// `rule:errors/renderings`: a dump renders for the channel its own bytes
    /// leave through, so the same call writes the collapsible block once the
    /// diagnostic channel is the HTML sink and the plaintext line everywhere
    /// else.
    ///
    /// Asserted on the block's frame rather than on the whole document,
    /// because what the nodes inside it look like is `nvs_render::html`'s own
    /// test and repeating it here would make one rendering change two files.
    // covers: Core\Debug::dump
    #[test]
    fn a_dump_renders_for_the_channel_it_writes_to() {
        let mut ctx = nvs_runtime::Ctx::buffered();
        ctx.set_diagnostic_sink(nvs_runtime::OutputSink::Body(Vec::new()));
        let mut tail = nvs_runtime::NvsArray::new();
        tail.append(Value::int(7));
        let tail = Value::array(tail);
        nvs_runtime::call(
            nvs_core_debug_dump::HELPER,
            &mut ctx,
            &[Value::null(), tail],
        )
        .expect("a dump cannot fail");
        let written = ctx
            .take_buffered_diagnostic()
            .expect("the HTML sink buffers what is written to it");
        let written = String::from_utf8(written).expect("the HTML rendering is text");
        assert!(
            written.starts_with("<div class=\"nvs-nodes\">") && written.ends_with("</div>"),
            "the HTML sink takes the collapsible block, not the plaintext line: {written}"
        );
        assert!(
            written.contains('7'),
            "and it is still the dumped value inside it: {written}"
        );
        #[expect(
            unsafe_code,
            reason = "this frame built the array and still owns the only \
                      reference to it; the helper borrowed it"
        )]
        drop(unsafe { OwnedValue::from_raw(tail) });
    }

    /// A context answering an HTTP request and writing a response body, under
    /// the configuration `written` states.
    ///
    /// The three HTTP rows of `rule:errors/debug-dump`'s table are read against
    /// this and the row above them against [`nvs_runtime::Ctx::buffered`], which
    /// is the whole difference the routing turns on. The diagnostic channel
    /// buffers so that the record a request writes with no `[log] target`
    /// configured is readable at all.
    fn requesting(written: &str) -> nvs_runtime::Ctx {
        let mut ctx = nvs_runtime::Ctx::new(nvs_runtime::OutputSink::Body(Vec::new()));
        ctx.set_inbound(nvs_runtime::Inbound::new("GET", "/", ""));
        ctx.set_config(crate::tests::granting(written));
        ctx.set_diagnostic_sink(nvs_runtime::OutputSink::Buffer(Vec::new()));
        ctx
    }

    /// One `Core\Debug::dump(7)` made in `ctx`, tail array and release included.
    fn dump_in(ctx: &mut nvs_runtime::Ctx) {
        let mut tail = nvs_runtime::NvsArray::new();
        tail.append(Value::int(7));
        let tail = Value::array(tail);
        nvs_runtime::call(nvs_core_debug_dump::HELPER, ctx, &[Value::null(), tail])
            .expect("a dump cannot fail");
        #[expect(
            unsafe_code,
            reason = "this frame built the array and still owns the only \
                      reference to it; the helper borrowed it"
        )]
        drop(unsafe { OwnedValue::from_raw(tail) });
    }

    /// `rule:errors/debug-dump`'s HTTP rows: inside a request a dump is a
    /// **record** at `Debug`, not the plaintext line the row above it writes,
    /// and with `[debug] inline` unset nothing reaches the body at all. The
    /// case writes `[log] level = "Debug"`, because the production default
    /// `Info` drops a `Debug` record.
    ///
    /// Asserted on the rendering's frame rather than on the whole line, because
    /// which envelope keys a record carries is `nvs_render::json`'s own test and
    /// `Ctx::write_log_record`'s; what is this module's is that the dump went
    /// through them.
    // covers: Core\Debug::dump
    #[test]
    fn a_dump_inside_a_request_is_a_record_and_not_a_line() {
        let mut ctx = requesting("[log]\nlevel = \"Debug\"\n");
        dump_in(&mut ctx);
        let written = ctx
            .take_buffered_diagnostic()
            .expect("the diagnostic channel buffers");
        let written = String::from_utf8(written).expect("a JSON Lines record is text");
        assert!(
            written.starts_with('{') && written.contains(r#""level":"debug""#),
            "a dump in a request is one record at `Debug`: {written}"
        );
        assert!(
            written.contains('7'),
            "and the dumped value is still its node: {written}"
        );
        assert_eq!(
            ctx.take_buffered_output().as_deref(),
            Some(b"".as_slice()),
            "with the directive unset the record is all there is"
        );
    }

    /// `[debug] inline`'s two rows, both halves: the block reaches an HTML body
    /// and never a JSON one, and it reaches it when the request *finishes*
    /// rather than where the dump was written.
    ///
    /// The JSON leg is the security half — an endpoint answers the same shape
    /// in development as in production, so a client's strict validator cannot
    /// pass against one and fail against the other — and it is asserted through
    /// the same flush as the HTML leg, a declaration being the only thing
    /// between them.
    #[test]
    fn debug_inline_appends_a_block_to_an_html_body_and_never_to_a_json_one() {
        let mut html = requesting("[debug]\ninline = true\n");
        dump_in(&mut html);
        assert_eq!(
            html.take_buffered_output().as_deref(),
            Some(b"".as_slice()),
            "nothing is in the body while there is still markup to write"
        );
        html.flush_inline_debug().expect("a body sink never fails");
        let body =
            String::from_utf8(html.take_buffered_output().unwrap_or_default()).expect("markup");
        let nonce = html
            .take_style_nonce()
            .expect("a block brings its style's nonce");
        let block = body
            .strip_prefix(&nvs_render::html::style_element(&nonce))
            .expect("the style element comes first");
        assert!(
            block.starts_with("<div class=\"nvs-nodes\">") && block.contains('7'),
            "the body takes the collapsible block, rendered for its own carrier: {body}"
        );

        let mut json = requesting("[debug]\ninline = true\n");
        dump_in(&mut json);
        json.declare_content_type("application/json");
        json.flush_inline_debug().expect("a body sink never fails");
        assert_eq!(
            json.take_buffered_output().as_deref(),
            Some(b"".as_slice()),
            "a JSON body is never modified, in either mode"
        );
    }

    /// An array may contain one long text many times, so its rendering is many times as long as
    /// the array. The rendering asks the memory limit as it grows.
    // covers: Core\Debug::render
    #[cfg_attr(miri, ignore = "renders megabytes 16 times")]
    #[test]
    fn a_rendered_array_stops_at_the_memory_limit() {
        let text = OwnedValue::text(&"a".repeat(1 << 20));
        let mut rows = nvs_runtime::NvsArray::new();
        for _ in 0..40 {
            rows.append(text.clone().into_raw());
        }
        let rows = OwnedValue::from(rows);
        let past =
            crate::tests::limit::most_past_the_limit(nvs_core_debug_render::HELPER, &[rows.get()]);
        assert!(past < 1 << 20, "{past} bytes past the limit");
    }

    /// A dump written into the response asks the memory limit for its markup and
    /// for the blocks kept until the request ends. So neither one large dump
    /// nor many small ones pass the limit.
    // covers: Core\Debug::dump
    #[cfg_attr(miri, ignore = "renders megabytes 32 times")]
    #[test]
    fn an_inline_dump_stops_at_the_memory_limit() {
        let past = |values: usize, dumps: usize| {
            let mut tail = nvs_runtime::NvsArray::new();
            for _ in 0..values {
                tail.append(Value::text(&"<".repeat(1024)));
            }
            let tail = OwnedValue::from(tail);
            let mut most = 0;
            for limit in (1..=16).map(|step: usize| step << 20) {
                let mut ctx = requesting("[debug]\ninline = true\n");
                ctx.set_memory_limit(limit);
                for _ in 0..dumps {
                    let args = [Value::null(), tail.get()];
                    if nvs_runtime::call(nvs_core_debug_dump::HELPER, &mut ctx, &args).is_err() {
                        break;
                    }
                }
                most = most.max(ctx.memory_peak().saturating_sub(limit));
            }
            most
        };
        let (large, many) = (past(8000, 1), past(20, 400));
        assert!(
            large < 1 << 20 && many < 1 << 20,
            "past the limit: one large dump {large} bytes, many small ones {many}"
        );
    }

    /// The HTML of an array writes each key quoted and escaped, which may be
    /// several times as long as the key. No copy of it is made without asking
    /// the memory limit. The call at the largest limit shows the whole key.
    // covers: Core\Debug::dump
    #[cfg_attr(miri, ignore = "renders megabytes 16 times")]
    #[test]
    fn a_long_key_in_an_inline_dump_stops_at_the_memory_limit() {
        let mut keyed = nvs_runtime::NvsArray::new();
        // A private-use character has 3 bytes, and `\u{e000}` has 8.
        let key = "\u{E000}".repeat(1 << 18);
        keyed.set(nvs_runtime::NvsStr::new(key.as_bytes()), Value::int(1));
        let mut tail = nvs_runtime::NvsArray::new();
        tail.append(OwnedValue::from(keyed).into_raw());
        let tail = OwnedValue::from(tail);
        let (mut most, mut shown) = (0, 0);
        for limit in (1..=16).map(|step: usize| step << 20) {
            let mut ctx = requesting("[debug]\ninline = true\n");
            ctx.set_memory_limit(limit);
            let args = [Value::null(), tail.get()];
            let _ = nvs_runtime::call(nvs_core_debug_dump::HELPER, &mut ctx, &args);
            most = most.max(ctx.memory_peak().saturating_sub(limit));
            ctx.set_memory_limit(1 << 30);
            ctx.flush_inline_debug().expect("a body sink never fails");
            shown = ctx.take_buffered_output().map_or(0, |page| page.len());
        }
        assert!(shown > 8 << 18, "the largest limit shows {shown} bytes");
        assert!(most < 1 << 18, "{most} bytes past the limit");
    }

    /// The debug spool keeps a copy of a log's message and a tree of the values.
    /// Both ask the memory limit first, for a dump and for a log record. The line
    /// is written with no copy of it.
    /// An array with one key takes far more memory in the tree than in the line.
    // covers: Core\Debug::dump, Core\Log::write
    #[cfg_attr(miri, ignore = "renders megabytes many times")]
    #[test]
    fn a_spool_line_of_values_stops_at_the_memory_limit() {
        let dir = nvs_repo::scratch("debug-spool-limit");
        nvs_runtime::spool::install(nvs_runtime::spool::Writer::new(
            dir.to_path_buf(),
            "1-2-0".to_owned(),
            u64::MAX,
        ));
        let config = crate::tests::granting(
            "[mode]\ndefault = \"development\"\n\n[debug]\nstore = true\n\n\
             [log]\nlevel = \"Debug\"\n",
        );
        // An array of `outer` arrays that each have `cell` `inner` times.
        let table = |outer: usize, inner: usize, cell: &OwnedValue| {
            let mut row = nvs_runtime::NvsArray::new();
            for _ in 0..inner {
                row.append(cell.clone().into_raw());
            }
            let row = OwnedValue::from(row);
            let mut rows = nvs_runtime::NvsArray::new();
            for _ in 0..outer {
                rows.append(row.clone().into_raw());
            }
            OwnedValue::from(rows)
        };
        let mut pair = nvs_runtime::NvsArray::new();
        pair.set(nvs_runtime::NvsStr::new(b"a"), Value::null());
        let cases = [
            ("texts", table(90, 90, &OwnedValue::text(&"a".repeat(1000)))),
            (
                "controls",
                table(90, 90, &OwnedValue::text(&"\u{1}".repeat(1000))),
            ),
            ("arrays of one key", table(90, 50, &OwnedValue::from(pair))),
            ("a long message", table(1, 1, &OwnedValue::text("a"))),
        ];
        let mut found = Vec::new();
        for (name, values) in &cases {
            let dump = [Value::null(), values.get()];
            let message = OwnedValue::text(&match *name {
                "a long message" => "\n".repeat(1 << 20),
                _ => "a message".to_owned(),
            });
            let severity = i64::from(Level::Error.syslog_severity());
            let log = [
                Value::null(),
                Value::int(severity),
                message.get(),
                values.get(),
            ];
            let members: [(&str, nvs_runtime::Helper, &[Value]); 2] = [
                ("dump", nvs_core_debug_dump::HELPER, &dump),
                ("log", crate::log::nvs_core_log_write::HELPER, &log),
            ];
            for (member, helper, args) in members {
                let past = crate::tests::limit::most_past_each_limit(Some(&config), |ctx| {
                    ctx.set_diagnostic_sink(nvs_runtime::OutputSink::Sink);
                    nvs_runtime::floor::expire_log_windows();
                    let _ = nvs_runtime::call(helper, ctx, args);
                });
                if past > 256 << 10 {
                    found.push(format!("{member}, {name}: {past}"));
                }
            }
        }
        // In `production` the line has the type of each value, however many a call spreads.
        let mut many = nvs_runtime::NvsArray::new();
        for _ in 0..50_000 {
            many.append(Value::null());
        }
        let many = OwnedValue::from(many);
        let production = crate::tests::granting("[debug]\nstore = true\n");
        for (mode, config) in [("development", &config), ("production", &production)] {
            let past = crate::tests::limit::most_past_each_limit(Some(config), |ctx| {
                ctx.set_diagnostic_sink(nvs_runtime::OutputSink::Sink);
                let args = [Value::null(), many.get()];
                let _ = nvs_runtime::call(nvs_core_debug_dump::HELPER, ctx, &args);
            });
            if past > 256 << 10 {
                found.push(format!("dump of many values, {mode}: {past}"));
            }
        }
        assert!(found.is_empty(), "bytes past the memory limit: {found:#?}");
    }

    /// `rule:errors/a-record-names-where-it-was-produced`: the record a dump
    /// produces names the file, line and member its own call was written at,
    /// read off the constant [`crate::registry::SOURCE_MEMBERS`] puts in
    /// argument 0.
    ///
    /// Asserted on the record rather than on what the channel shows, because
    /// `rule:errors/debug-dump` sends a dump's *nodes* to the terminal and
    /// renders no envelope there. The datum is on the record for the renderings
    /// that do carry one — `nvs_render::json` writes every envelope key — and
    /// putting it anywhere else would be the second construction
    /// `rule:errors/diagnostic-record` refuses.
    // covers: Core\Debug::dump
    #[test]
    fn a_dump_reports_the_line_it_was_written_on() {
        let written_at = Source {
            file: "app/Main.nvs".to_owned(),
            line: 42,
            member: Some("Main::main".to_owned()),
        };
        let blob = nvs_runtime::source::encode(&written_at);
        #[expect(
            unsafe_code,
            reason = "this frame baked the blob and it outlives the read"
        )]
        let source = unsafe { nvs_runtime::source::of_operand(Value::source_const(blob.as_ptr())) };
        let mut tail = nvs_runtime::NvsArray::new();
        tail.append(Value::int(7));
        let tail = Value::array(tail);
        let record = record_of(source, &tail).expect("a variadic tail is an array");
        assert_eq!(
            record.envelope.source,
            Some(written_at),
            "one datum, carried from the call site to the envelope unchanged"
        );
        assert_eq!(
            record.nodes.len(),
            1,
            "and the value dumped is still the record's one node"
        );
        #[expect(
            unsafe_code,
            reason = "this frame built the array and still owns the only \
                      reference to it; the record borrowed it"
        )]
        drop(unsafe { OwnedValue::from_raw(tail) });
    }

    /// `rule:testing/the-debug-stream-reaches-the-service-through-the-disk`: a dump of an object
    /// with a `secret` property is one `dump` line, inside a request and outside one, and no byte
    /// of the secret reaches the spool. Inside the request its record also reaches the log, at
    /// `[log] level = "Debug"`, and still writes no `log` line.
    // covers: Core\Debug::dump
    #[test]
    fn a_dump_is_one_spool_dump_line_with_no_byte_of_a_secret() {
        let mut table = nvs_runtime::ClassTable::new();
        let login = table.define("Login", &["user", "password"], &[]);
        table.set_secret_fields(login, vec![false, true]);
        let dir = nvs_repo::scratch("debug-dump-spool");
        nvs_runtime::spool::install(nvs_runtime::spool::Writer::new(
            dir.to_path_buf(),
            "1-2-0".to_owned(),
            u64::MAX,
        ));
        let written = "[debug]\nstore = true\n\n[log]\nlevel = \"Debug\"\n";
        let mut inside = requesting(written);
        let mut outside = nvs_runtime::Ctx::buffered();
        outside.set_diagnostic_sink(nvs_runtime::OutputSink::Buffer(Vec::new()));
        // The request runs in `production`, whose line keeps only types. The run outside it is in
        // `development`, so its line keeps the tree with the secret replaced.
        outside.set_config(crate::tests::granting(&format!(
            "[mode]\ndefault = \"development\"\n\n{written}"
        )));
        for ctx in [&mut inside, &mut outside] {
            #[expect(
                unsafe_code,
                reason = "the table outlives every value built from it, and the one \
                          reference the object is built with moves into the tail array"
            )]
            let object = unsafe { nvs_runtime::NvsObj::new(table.desc(login)) };
            object.set_field(0, Value::text("ada@example.com"));
            object.set_field(1, Value::text("hunter2-login-secret"));
            let mut tail = nvs_runtime::NvsArray::new();
            tail.append(Value::object(object));
            let tail = Value::array(tail);
            nvs_runtime::call(nvs_core_debug_dump::HELPER, ctx, &[Value::null(), tail])
                .expect("a dump cannot fail");
            #[expect(
                unsafe_code,
                reason = "this frame built the array and still owns the only \
                          reference to it; the helper borrowed it"
            )]
            drop(unsafe { OwnedValue::from_raw(tail) });
        }
        let logged = inside
            .take_buffered_diagnostic()
            .expect("the diagnostic channel buffers");
        assert!(
            String::from_utf8_lossy(&logged).contains(r#""level":"debug""#),
            "the dump inside the request reached the log as a record"
        );
        nvs_runtime::spool::seal_now();

        let mut raw = Vec::new();
        for entry in std::fs::read_dir(&dir).expect("the spool directory") {
            raw.extend(std::fs::read(entry.expect("an entry").path()).expect("a file"));
        }
        let lines: Vec<nvs_runtime::spool::Line> = std::str::from_utf8(&raw)
            .expect("a spool file is UTF-8")
            .lines()
            .map(|line| nvs_runtime::spool::Line::parse(line).expect("a line"))
            .collect();
        assert_eq!(lines.len(), 2, "one line per dump: {lines:?}");
        let withheld = lines
            .iter()
            .filter(|line| matches!(&line.record, nvs_runtime::spool::Record::Dump(dump) if dump.withheld))
            .count();
        assert_eq!(
            withheld, 1,
            "the request's line is withheld, and the other is not"
        );
        for line in &lines {
            let nvs_runtime::spool::Record::Dump(dump) = &line.record else {
                panic!("a dump wrote a line that is not a `dump` line: {line:?}");
            };
            let tree = dump.tree.to_string();
            if dump.withheld {
                assert_eq!(
                    dump.tree,
                    serde_json::json!({"$withheld": [{"type": "Login"}]})
                );
            } else {
                assert!(tree.contains("ada@example.com"), "{tree}");
            }
        }
        assert!(
            !raw.windows(7).any(|window| window == b"hunter2"),
            "a byte of the secret reached a spool file"
        );
    }

    /// `rule:testing/a-recorded-request-keeps-its-input-with-credentials-replaced`: in
    /// `production` a dump's line keeps its site and each value's type and size, and no byte of
    /// any value, secret or not.
    // covers: Core\Debug::dump
    #[test]
    fn production_record_keeps_no_secret_a_dump_keeps_its_type_and_size() {
        let mut table = nvs_runtime::ClassTable::new();
        let login = table.define("Login", &["user", "password"], &[]);
        let dir = nvs_repo::scratch("debug-dump-production");
        nvs_runtime::spool::install(nvs_runtime::spool::Writer::new(
            dir.to_path_buf(),
            "1-2-0".to_owned(),
            u64::MAX,
        ));
        let mut ctx = requesting("[mode]\ndefault = \"production\"\n\n[debug]\nstore = true\n");
        #[expect(
            unsafe_code,
            reason = "the table outlives every value built from it, and the one \
                      reference the object is built with moves into the tail array"
        )]
        let object = unsafe { nvs_runtime::NvsObj::new(table.desc(login)) };
        object.set_field(0, Value::text("ada@example.com"));
        object.set_field(1, Value::text("hunter2-plain-field"));
        let mut tail = nvs_runtime::NvsArray::new();
        tail.append(Value::object(object));
        tail.append(Value::text("a token of 21 bytes.."));
        let tail = Value::array(tail);
        nvs_runtime::call(
            nvs_core_debug_dump::HELPER,
            &mut ctx,
            &[Value::null(), tail],
        )
        .expect("a dump cannot fail");
        #[expect(
            unsafe_code,
            reason = "this frame built the array and still owns the only \
                      reference to it; the helper borrowed it"
        )]
        drop(unsafe { OwnedValue::from_raw(tail) });
        nvs_runtime::spool::seal_now();

        let mut raw = Vec::new();
        for entry in std::fs::read_dir(&dir).expect("the spool directory") {
            raw.extend(std::fs::read(entry.expect("an entry").path()).expect("a file"));
        }
        let lines: Vec<nvs_runtime::spool::Line> = std::str::from_utf8(&raw)
            .expect("a spool file is UTF-8")
            .lines()
            .map(|line| nvs_runtime::spool::Line::parse(line).expect("a line"))
            .collect();
        let [line] = lines.as_slice() else {
            panic!("one dump writes one line: {lines:?}");
        };
        let nvs_runtime::spool::Record::Dump(dump) = &line.record else {
            panic!("a dump wrote a line that is not a `dump` line: {line:?}");
        };
        assert!(dump.withheld, "a production dump says it kept no value");
        assert_eq!(
            dump.tree,
            serde_json::json!({"$withheld": [{"type": "Login"}, {"type": "string", "size": 21}]})
        );
        for value in [&b"ada@example"[..], b"hunter2", b"token"] {
            assert!(
                !raw.windows(value.len()).any(|window| window == value),
                "a byte of a dumped value reached a production spool file"
            );
        }
    }

    /// A command-line context under `written`, whose `[debug] mode` is the ceiling.
    fn probing(written: &str) -> nvs_runtime::Ctx {
        let mut ctx = nvs_runtime::Ctx::buffered();
        ctx.set_config(crate::tests::granting(written));
        ctx
    }

    /// `startTrace($path)` in `ctx`: the message it threw, or `None` when it started.
    fn start_trace_at(ctx: &mut nvs_runtime::Ctx, path: &std::path::Path) -> Option<String> {
        // Slot 0 is the call site, which no compiled unit made here.
        let args = [Value::null(), Value::text(&path.to_string_lossy())];
        let answered = nvs_runtime::call(nvs_core_debug_start_trace::HELPER, ctx, &args);
        #[expect(
            unsafe_code,
            reason = "this frame owns exactly the one reference the list built"
        )]
        drop(unsafe { OwnedValue::from_raw(args[1]) });
        answered
            .err()
            .map(|_| ctx.take_pending().unwrap_or_default().into_owned())
    }

    /// `rule:testing/debug-surface`: a start and its stop bracket the calls between them. The
    /// probe is on and the sink named from `startTrace` to `stopTrace`, and both are gone after.
    // covers: Core\Debug::startTrace
    // covers: Core\Debug::stopTrace
    #[cfg_attr(
        miri,
        ignore = "canonicalises a scratch directory, which Miri does not emulate"
    )]
    #[test]
    fn a_trace_starts_and_stops_around_the_calls_between() {
        let dir = nvs_repo::scratch("debug-trace");
        let mut ctx = probing(&format!(
            "[debug]\nmode = []\n\n[capabilities.debug]\ntrace = ['{}']\n",
            dir.display()
        ));
        assert!(
            start_trace_at(&mut ctx, &dir.join("calls.jsonl")).is_some(),
            "an empty mode has no `trace` to start"
        );

        let mut ctx = probing(&format!(
            "[debug]\nmode = [\"trace\"]\n\n[capabilities.debug]\ntrace = ['{}']\n",
            dir.display()
        ));
        nvs_runtime::call(nvs_core_debug_stop_trace::HELPER, &mut ctx, &[])
            .expect("a stop never throws");
        assert!(
            !ctx.debug_flags().contains(DebugFlags::TRACE),
            "a stop narrows the mode's default"
        );
        let path = dir.join("calls.jsonl");
        assert_eq!(
            start_trace_at(&mut ctx, &path),
            None,
            "the mode allows `trace`"
        );
        assert!(ctx.debug_flags().contains(DebugFlags::TRACE));
        assert_eq!(ctx.trace_sink(), Some(path.as_path()));
        let again = start_trace_at(&mut ctx, &path).expect("one trace at a time");
        assert!(again.contains("stopTrace"), "{again}");
        nvs_runtime::call(nvs_core_debug_stop_trace::HELPER, &mut ctx, &[])
            .expect("a stop never throws");
        assert!(!ctx.debug_flags().contains(DebugFlags::TRACE));
        assert_eq!(ctx.trace_sink(), None);
    }

    /// `rule:testing/debug-probes`: writing a trace is its own grant, so a path outside
    /// `debug.trace` throws even with `fs.write` granted everywhere, and the probe stays off.
    // covers: Core\Debug::startTrace
    #[cfg_attr(
        miri,
        ignore = "canonicalises a scratch directory, which Miri does not emulate"
    )]
    #[test]
    fn a_trace_path_outside_its_grant_throws() {
        let dir = nvs_repo::scratch("debug-ungranted");
        let mut ctx = probing("[debug]\nmode = [\"trace\"]\n\n[capabilities.fs]\nwrite = true\n");
        nvs_runtime::call(nvs_core_debug_stop_trace::HELPER, &mut ctx, &[])
            .expect("a stop never throws");
        let refused = start_trace_at(&mut ctx, &dir.join("calls.jsonl"))
            .expect("`fs.write` is not `debug.trace`");
        assert!(refused.contains("debug.trace"), "{refused}");
        assert!(!ctx.debug_flags().contains(DebugFlags::TRACE));
        assert_eq!(ctx.trace_sink(), None);
    }

    /// `rule:testing/debug-mode-directive`: a program narrows `[debug] mode` and never widens it.
    /// `coverage` alone in the mode lets coverage start, and neither its branch half nor a profile.
    // covers: Core\Debug::startCoverage
    // covers: Core\Debug::stopCoverage
    // covers: Core\Debug::startProfile
    #[test]
    fn a_program_cannot_widen_debug_mode() {
        let mut ctx = probing("[debug]\nmode = [\"coverage\"]\n");
        nvs_runtime::call(nvs_core_debug_stop_coverage::HELPER, &mut ctx, &[])
            .expect("a stop never throws");
        assert!(ctx.debug_flags().is_empty());
        nvs_runtime::call(
            nvs_core_debug_start_coverage::HELPER,
            &mut ctx,
            &[Value::bool(false)],
        )
        .expect("the mode allows `coverage`");
        assert_eq!(ctx.debug_flags(), DebugFlags::COVERAGE);

        let branches = nvs_runtime::call(
            nvs_core_debug_start_coverage::HELPER,
            &mut ctx,
            &[Value::bool(true)],
        );
        assert!(branches.is_err(), "`branch` is not in the mode");
        let refused = ctx.take_pending().unwrap_or_default();
        assert!(
            refused.contains("`\"branch\"`") && refused.contains("[debug]"),
            "{refused}"
        );
        assert_eq!(
            ctx.debug_flags(),
            DebugFlags::COVERAGE,
            "a refused start turns nothing on"
        );

        let path = Value::text("/profile.json");
        let profile = nvs_runtime::call(
            nvs_core_debug_start_profile::HELPER,
            &mut ctx,
            &[Value::null(), path],
        );
        #[expect(
            unsafe_code,
            reason = "the call borrowed the one reference this frame built"
        )]
        drop(unsafe { OwnedValue::from_raw(path) });
        assert!(
            profile.is_err(),
            "`profile` is not in the mode, and nothing grants the path"
        );
        drop(ctx.take_pending());
        assert!(!ctx.debug_flags().contains(DebugFlags::PROFILE));
    }

    /// `rule:testing/debug-surface`: a profile's start names its sink and turns the timing probe
    /// on, a second start throws until the stop, and the stop turns both off.
    // covers: Core\Debug::startProfile
    // covers: Core\Debug::stopProfile
    #[cfg_attr(
        miri,
        ignore = "canonicalises a scratch directory, which Miri does not emulate"
    )]
    #[test]
    fn a_profile_starts_and_stops_its_probe_and_sink() {
        let dir = nvs_repo::scratch("debug-profile");
        let mut ctx = probing(&format!(
            "[debug]\nmode = [\"profile\"]\n\n[capabilities.debug]\nprofile = ['{}']\n",
            dir.display()
        ));
        nvs_runtime::call(nvs_core_debug_stop_profile::HELPER, &mut ctx, &[])
            .expect("a stop never throws");
        assert!(!ctx.debug_flags().contains(DebugFlags::PROFILE));
        let path = dir.join("profile.speedscope.json");
        let start = |ctx: &mut nvs_runtime::Ctx| {
            let args = [Value::null(), Value::text(&path.to_string_lossy())];
            let answered = nvs_runtime::call(nvs_core_debug_start_profile::HELPER, ctx, &args);
            #[expect(
                unsafe_code,
                reason = "this frame owns exactly the one reference the list built"
            )]
            drop(unsafe { OwnedValue::from_raw(args[1]) });
            answered
                .err()
                .map(|_| ctx.take_pending().unwrap_or_default().into_owned())
        };
        assert_eq!(start(&mut ctx), None, "the mode allows `profile`");
        assert!(ctx.debug_flags().contains(DebugFlags::PROFILE));
        assert_eq!(ctx.profile_sink(), Some(path.as_path()));
        let again = start(&mut ctx).expect("one profile at a time");
        assert!(again.contains("stopProfile"), "{again}");
        nvs_runtime::call(nvs_core_debug_stop_profile::HELPER, &mut ctx, &[])
            .expect("a stop never throws");
        assert!(!ctx.debug_flags().contains(DebugFlags::PROFILE));
        assert_eq!(ctx.profile_sink(), None);
    }

    /// `rule:testing/debug-surface`: a trace or profile whose file could not take every write
    /// throws at its stop, naming the file, and the probe is off anyway. `/dev/full` takes the
    /// create and fails every write, which no conformance case can arrange.
    // covers: Core\Debug::stopTrace
    // covers: Core\Debug::stopProfile
    #[cfg(target_os = "linux")]
    #[cfg_attr(miri, ignore = "opens a device file, which Miri does not emulate")]
    #[test]
    fn a_failed_write_throws_at_the_stop() {
        let mut ctx = probing(
            "[debug]\nmode = [\"trace\", \"profile\"]\n\n\
             [capabilities.debug]\ntrace = ['/dev']\nprofile = ['/dev']\n",
        );
        let full = std::path::Path::new("/dev/full");
        assert_eq!(start_trace_at(&mut ctx, full), None, "the create succeeds");
        let name = b"Here::call";
        let at: *mut nvs_runtime::Ctx = &raw mut ctx;
        #[expect(unsafe_code, reason = "the context and the name outlive both calls")]
        unsafe {
            nvs_runtime::nvs_probe_call_enter(at, name.as_ptr(), name.len());
            nvs_runtime::nvs_probe_call_exit(at, name.as_ptr(), name.len(), 0);
        }
        let stopped = nvs_runtime::call(nvs_core_debug_stop_trace::HELPER, &mut ctx, &[]);
        assert!(stopped.is_err(), "the call's line never reached the file");
        let thrown = ctx.take_pending().unwrap_or_default();
        assert!(
            thrown.contains("stopTrace could not write every call to `/dev/full`"),
            "{thrown}"
        );
        assert!(!ctx.debug_flags().contains(DebugFlags::TRACE));

        let args = [Value::null(), Value::text("/dev/full")];
        let started = nvs_runtime::call(nvs_core_debug_start_profile::HELPER, &mut ctx, &args);
        #[expect(
            unsafe_code,
            reason = "this frame owns exactly the one reference the list built"
        )]
        drop(unsafe { OwnedValue::from_raw(args[1]) });
        assert!(started.is_ok(), "the create succeeds");
        let stopped = nvs_runtime::call(nvs_core_debug_stop_profile::HELPER, &mut ctx, &[]);
        assert!(
            stopped.is_err(),
            "the profile's tail never reached the file"
        );
        let thrown = ctx.take_pending().unwrap_or_default();
        assert!(
            thrown.contains("stopProfile could not write every call to `/dev/full`"),
            "{thrown}"
        );
        assert!(!ctx.debug_flags().contains(DebugFlags::PROFILE));
    }

    /// `rule:testing/debug-surface`: `coverage()` reads the host's table back as path, line and
    /// count. A line is its largest statement's count, and a line that did not run is not listed.
    // covers: Core\Debug::coverage
    #[test]
    fn coverage_reads_the_table_back_by_path_and_line() {
        let mut lines = nvs_runtime::StmtLines::new();
        lines.push("app/Main.nvs", 3);
        lines.push("app/Main.nvs", 3);
        lines.push("app/Main.nvs", 4);
        lines.push("app/Lib.nvs", 9);
        let hits =
            std::sync::Arc::new(nvs_runtime::StmtHits::new(4).located(std::sync::Arc::new(lines)));
        hits.record(0);
        hits.record(1);
        hits.record(1);
        hits.record(3);
        let mut ctx = nvs_runtime::Ctx::buffered();
        ctx.set_stmt_hits(Some(hits));

        let answered = nvs_runtime::call(nvs_core_debug_coverage::HELPER, &mut ctx, &[])
            .expect("a read-back never throws");
        let files = crate::arr::borrowed(answered.array_ptr().expect("an array"));
        let main = files
            .get(b"app/Main.nvs")
            .expect("a file that ran is listed");
        let main = crate::arr::borrowed(main.array_ptr().expect("an array of lines"));
        assert_eq!(main.get_index(3).and_then(Value::as_int), Some(2));
        assert!(
            main.get_index(4).is_none(),
            "a line that did not run is not listed"
        );
        let lib = files.get(b"app/Lib.nvs").expect("the second file");
        let lib = crate::arr::borrowed(lib.array_ptr().expect("an array of lines"));
        assert_eq!(lib.get_index(9).and_then(Value::as_int), Some(1));
        #[expect(
            unsafe_code,
            reason = "the call returned the one reference to the array"
        )]
        drop(unsafe { OwnedValue::from_raw(answered) });
    }

    /// `rule:errors/renderings`: `render` answers exactly what a `dump` of the
    /// same value writes, minus the line `dump` ends with — [`rendered`]'s own
    /// bound, and what lets an inline snapshot share the walk rather than grow
    /// a second one.
    ///
    /// Asserted as the agreement between the two rather than against a text
    /// literal, so a change to the walk cannot leave one of them right and the
    /// other wrong.
    // covers: Core\Debug::render
    #[test]
    fn render_answers_what_a_dump_writes_without_its_trailing_line() {
        let mut ctx = nvs_runtime::Ctx::buffered();
        ctx.set_diagnostic_sink(nvs_runtime::OutputSink::Buffer(Vec::new()));
        dump_in(&mut ctx);
        let written = ctx
            .take_buffered_diagnostic()
            .expect("the diagnostic channel buffers");
        let answered = rendered(Value::int(7));
        assert!(
            !answered.ends_with('\n'),
            "`render` answers a value and the caller decides where the line ends: {answered:?}"
        );
        assert_eq!(
            written,
            format!("{answered}\n").into_bytes(),
            "one walk and two producers: a dump is the rendering plus the line it ends with"
        );
    }
}
