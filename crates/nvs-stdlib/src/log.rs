//! `Core\Log` — `rule:errors/log-write`'s reporting half: one member a program writes a record with, and
//! `rule:errors/log-level`'s `Core\Log::Level` beside it because that member is the only thing that
//! takes one.
//!
//! **The level enum's integers are the syslog severities, not ordinals.**
//! `rule:errors/log-level` fixes the mapping — `Debug` 7, `Info` 6, `Warn` 4, `Error` 3,
//! `Critical` 2 — because `rule:errors/engine-floor` names `syslog` as a target and a
//! severity is not optional there. Writing the severity as each case's own
//! constant makes the enum *be* the mapping rather than the first of two
//! tables that would then have to agree; [`crate::router::METHOD`] writes its
//! integers out for the same reason and spends them differently. Two
//! consequences a reader should have in hand: the roster is deliberately not
//! monotonic in ordinal order (`Warn` is 4, skipping syslog's `Notice` 5, which
//! that rule declines along with the rest of PSR-3's eight), and `[log] level`'s
//! minimum is a `<=` over these numbers rather than a `>=`, because a smaller
//! severity is a louder record.
//!
//! # What a record is, and what this module does *not* own
//!
//! `rule:errors/log-write`'s claim is about **sameness**: the tier-4 engine floor and
//! ordinary application code write the same record through the same native
//! helper, so a log pipeline never has to reconcile two shapes. The record
//! itself — its envelope, its node model and its three renderings — is
//! `rule:errors/diagnostic-record`'s and belongs to `nvs-render`, and **this module owns none of it**.
//! [`record`] builds an [`nvs_render::Record`] and [`nvs_render::json::line`]
//! renders it; which keys a line carries, that an absent one is omitted rather
//! than written empty, and how a value JSON has no spelling for is written are
//! all decided there, once, for both callers. That module's own doc comment
//! owns why the rendering sits beside `nvs_render::plain::render` rather than in
//! `nvs-runtime` beside the ladder.
//!
//! **The second caller is `nvs_runtime::floor`**, and its module doc owns the
//! floor's half of `rule:errors/log-write`. `floor::uncaught` builds the same [`Record`] out of an
//! uncaught `Throwable` and renders it through the same
//! [`nvs_render::json::line`]; the one difference is *where* the bytes go, not
//! what they are, and § *Where the bytes go* below owns that. The claim is
//! asserted rather than asserted-about:
//! `application_code_and_the_engine_floor_produce_schema_identical_records`
//! puts one error through both callers and compares the two lines byte for
//! byte. What that caller cost is the `nvs-runtime` → `nvs-render` dependency
//! edge, which `rule:errors/diagnostic-record` sanctions and `nvs-render`'s own § *Where this
//! sits* prices.
//!
//! **The envelope is `level` and `msg` for a CLI run, and six keys inside a
//! request.** `rule:errors/log-write`'s other four — `ts`, `request_id`, `trace_id` and `span_id` —
//! are stamped by
//! [`Ctx::stamp_envelope`](nvs_runtime::Ctx::stamp_envelope), which is the
//! method `nvs_runtime::floor` calls too and is the one home for which key
//! comes from what: `request_id` is the id this process drew for the request
//! (`rule:observability/a-trace-id-exists-for-every-request`), and
//! `trace_id`/`span_id` arrive on top of it for a sampled or a continued
//! trace, which is `rule:observability/a-log-record-carries-trace-ids-when-a-trace-is-active`.
//! Without them a log line could not be jumped to from a trace, which is the
//! whole of what that rule asks for. An absent key is omitted rather
//! than written empty; `fields` follows that rule too, so an empty bag is an
//! absent key and not `{}`.
//!
//! # Where the bytes go
//!
//! [`Ctx::write_log_record`](nvs_runtime::Ctx::write_log_record), which is the
//! one reader of `[log] target`, `level` and `format`. **Every one of
//! `rule:errors/record-producers`'s writers calls it**, so a deployment naming a
//! destination gets one destination and not several — `rule:errors/log-write`'s
//! sameness is about the record, and a per-caller destination is the other half
//! of the same claim. That method's doc comment owns the routing.
//!
//! With no target configured a record goes to the diagnostic channel,
//! [`Ctx::write_diagnostic`](nvs_runtime::Ctx::write_diagnostic), which is the
//! process's standard error (`rule:errors/engine-floor`). It never goes to the
//! program's output: inside a request that is the response body, and a record
//! carries the source path, the request id and every field, unescaped.
//! `Core\Out::capture` therefore never captures a record.

use nvs_render::{Level, Node, Record, Rendered, Source};
use nvs_runtime::{Ctx, Fault, Value};

use crate::registry::{
    CaseDoc, ClassDoc, Const, CoreClass, CoreEnum, CoreMethod, CoreTy, EnumDoc, MethodDoc,
    ParamDoc, Qual, TextOrigin,
};

/// This class's fully-qualified name, in one place so the registry row and
/// every message quoting it cannot drift apart.
pub(crate) const NAME: &str = r"Core\Log";

/// [`LEVEL`]'s fully-qualified name, written once for the same reason.
pub(crate) const LEVEL_NAME: &str = r"Core\Log::Level";

/// `rule:errors/log-level`'s five cases, valued by the syslog severity that section fixes
/// for each — this module's own doc comment owns why the value is the severity
/// rather than an ordinal.
pub(crate) const LEVEL: CoreEnum = CoreEnum {
    name: LEVEL_NAME,
    cases: &[
        ("Debug", 7),
        ("Info", 6),
        ("Warn", 4),
        ("Error", 3),
        ("Critical", 2),
    ],
    doc: Some(&LEVEL_DOC),
};

/// [`LEVEL`]'s reference card — `rule:core-api/reference-card`.
const LEVEL_DOC: EnumDoc = EnumDoc {
    short: "How serious a log record is. Each of the five cases has the number of its syslog \
            severity, so a `syslog` target can use it directly. A smaller number is more serious.",
    cases: &[
        CaseDoc {
            name: "Debug",
            desc: "Details for the person who is debugging this run. `Core\\Debug::dump` writes \
                   at this level inside a web request. In production, a `Debug` record is kept \
                   only when `[log] level` is `\"Debug\"`.",
        },
        CaseDoc {
            name: "Info",
            desc: "Something the program did that the person who runs the server wants to see \
                   in the log.",
        },
        CaseDoc {
            name: "Warn",
            desc: "Something went wrong, and the program continued. Examples are a retry, a \
                   fallback, or a deprecated path that is still in use.",
        },
        CaseDoc {
            name: "Error",
            desc: "An operation failed. An uncaught `Throwable` is written at this level.",
        },
        CaseDoc {
            name: "Critical",
            desc: "The most serious level. It is used when a resource limit stops a request. It \
                   is also used when a program has stopped and Novis writes the record for it.",
        },
    ],
};

/// The registry row. See [`crate::registry::CLASSES`].
///
/// `rule:errors/log-write`, and beside `Core\Fatal` because the two are one ladder:
/// the rung above every `catch` and the reporting half every rung of it
/// ends at. [`crate::log`] owns why the level enum's integers are syslog
/// severities and where a record goes when no target is named.
// rank: 850
pub(crate) const CLASS: CoreClass = CoreClass {
    properties: &[],
    name: NAME,
    doc: Some(&CARD),
    methods: &[CoreMethod {
        name: "write",
        names: &["level", "message", "fields"],
        params: &[
            CoreTy::Enum(LEVEL_NAME),
            CoreTy::Text(Qual::Neutral),
            CoreTy::Array(&CoreTy::Mixed),
        ],
        defaults: &[Const::EmptyArray],
        return_ty: CoreTy::Void,
        text: TextOrigin::Unmarked,
        symbol: "nvs_core_log_write",
        doc: Some(&WRITE_DOC),
    }],
    instance: &[],
    slots: &[],
    constants: &[],
};

/// `Core\Log`'s class card — `rule:core-api/reference-card`.
const CARD: ClassDoc = ClassDoc {
    short: "Writes log records. `write` writes one record with a level, a message and any extra \
            fields. The `[log]` settings decide where records go, which levels are kept and \
            which format is used.",
};

/// `Core\Log::write`'s reference card — `rule:core-api/reference-card`.
const WRITE_DOC: MethodDoc = MethodDoc {
    short: "Writes one log record. Novis writes its own records in the same format, such as \
                   the record of an error that nothing caught. The setting `[log] target` in \
                   `nvs.toml` says where records go. Without this setting, a server that runs \
                   as a service writes to `logs/nvs.log` in its data folder. Every other \
                   program writes to standard error. A record never appears in the program's \
            output or in a web response. `[log] format` sets the format. `\"json\"` writes one \
            JSON object per line, and `\"text\"` writes plain text. The default is `\"json\"` \
            in production and `\"text\"` in development.",
    params: &[
        ParamDoc {
            name: "level",
            desc: "How serious the record is. Each case of `Core\\Log::Level` has the number that \
                   syslog, the standard log system of Unix, uses for that level. A smaller \
                   number is more serious.",
            shape: &[],
        },
        ParamDoc {
            name: "message",
            desc: "What happened, as one plain sentence. A `tainted` value (text from outside \
                   the program) is allowed here. A line break is written as \
                   `\\n` in JSON and as `␊` in text, so the message always stays on one line. \
                   Every other control character except a tab is replaced by a visible \
                   character, such as `␛`. A `secret` value, such as a password, does not \
                   compile here, because people read the log.",
            shape: &[],
        },
        ParamDoc {
            name: "fields",
            desc: "Extra data about the event. It is written as a `fields` object next to the \
                   message. When it is empty, the record has no `fields` key. Some values have \
                   no form in the log, such as `bytes`, a callable or an object that contains \
                   itself. Novis writes a text that describes such a value, and the record is \
                   still written.",
            shape: &[],
        },
    ],
    ret: "Nothing. If a record cannot be written, it is lost and not written again. The log is \
          not a place to store the program's data.",
    errors: &[],
};

/// The address of one of *this* module's symbols, or `None` for a symbol that
/// belongs to another domain. See [`crate::address_of`].
pub(crate) fn address(symbol: &str) -> Option<nvs_runtime::Entry> {
    Some(nvs_runtime::Entry::borrowed(match symbol {
        "nvs_core_log_write" => nvs_core_log_write::ENTRY,
        _ => return None,
    }))
}

nvs_runtime::nvs_helper! {
    /// `Core\Log::write(Core\Log::Level $level, string $message, array<string, mixed> $fields = []): void`
    /// — `rule:errors/log-write`.
    ///
    /// One write call per record rather than one per field: JSON Lines' whole
    /// contract is that a record is a line, and a partial write interleaved
    /// with another core's is the one way to break it.
    ///
    /// Where that one call lands is
    /// [`Ctx::write_log_record`](nvs_runtime::Ctx::write_log_record)'s, not
    /// this member's — the module doc's § *Where the bytes go*.
    fn nvs_core_log_write(ctx, args: [4]) {
        #[expect(
            unsafe_code,
            reason = "the carrier came out of a `SourceConst` the compiled unit baked into its own data section, which outlives every request served from it"
        )]
        let source = unsafe { nvs_runtime::source::of_operand(args[0]) };
        let level = level_of(&args[1])?;
        let message = crate::string_arg(&args[2], r"Core\Log::write's $message")?;
        // A record below `[log] level` is never written, so it is never built
        // either. Building it first would cost the fields' conversion, the
        // clock and a slot in `nvs_runtime::floor`'s coalescing table, and
        // that slot could push out a record that is written.
        if !ctx.log_writes(level) {
            return Ok(Value::null());
        }
        let mut record = record(ctx, source, level, message, args[3])?;
        // Under `nvs test`, the record is kept for `Core\Test::logs` as well, before the repeat
        // bound: a test that writes one record twice reads it twice
        // (`rule:testing/a-test-reads-its-logs-and-mail`).
        if let Some(records) = ctx.test_records() {
            nvs_runtime::affordable(Some(message.len()), MEMBER)?;
            records.log(kept(level, message, &record));
        }
        // `rule:errors/a-repeat-is-bounded-at-the-sink-that-suffers`: a run of
        // identical records is one line in the log target, with the count
        // `nvs_runtime::floor` stamps on, and one debug spool line for each.
        //
        // The failure is unreachable from source. Absent a `[log] target` the destination is
        // the process's standard error, which nothing in the language moves or
        // closes, the reason `Core\Debug::dump`'s own write gives. With one
        // configured it is the operator's file, which a full disk can fail:
        // that is a `FATAL` and not a throw, because a `catch` around a log
        // write is not where a deployment's unwritable log gets handled.
        ctx.write_bounded_record(&mut record)
            .map_err(|why| Fault::fatal(format!("Core\\Log::write could not write: {why}")))?;
        Ok(Value::null())
    }
}

/// The member's name in the message of a refused allocation.
const MEMBER: &str = r"Core\Log::write";

/// `record` as the test's store keeps it: the level's name, the message, and the fields as the
/// JSON object a `[log]` line writes for them.
fn kept(level: Level, message: &str, record: &Record) -> nvs_runtime::test_records::KeptLog {
    let fields = if record.envelope.fields.is_empty() {
        String::new()
    } else {
        nvs_render::json::fields_text(&record.envelope.fields)
    };
    nvs_runtime::test_records::KeptLog {
        level: level.name(),
        message: message.to_owned(),
        fields,
    }
}

/// The `Core\Log::Level` case in slot 0, as the record model's own level.
///
/// [`LEVEL`]'s cases are valued by their syslog severities, so what arrives
/// here is one of `rule:errors/log-level`'s five integers and
/// [`Level::from_syslog_severity`] reads it back — this module holds no second
/// enum and no second table, which is what keeps a case added to one from being
/// either surface with no rendering or a rendering nothing can reach.
fn level_of(value: &Value) -> Result<Level, Fault> {
    if let Some(level) = value
        .as_int()
        .and_then(|severity| u8::try_from(severity).ok())
        .and_then(Level::from_syslog_severity)
    {
        return Ok(level);
    }
    // Unreachable from source: the row's parameter is `CoreTy::Enum`, so
    // `E0401` refuses anything that is not a case of it at the call, and a
    // case of it is one of the five integers above. What this catches is a
    // lowering bug, and it is fatal rather than thrown for the reason
    // `crate::hash`'s `digest_kind` gives: a runtime-contract violation is not
    // something a program can catch its way out of.
    Err(Fault::fatal(format!(
        "Core\\Log::write expected a `Core\\Log::Level` case, got tag {} value {:?}",
        value.tag_byte(),
        value.as_int()
    )))
}

/// This call as `rule:errors/diagnostic-record`'s record — the envelope fields this crate has a
/// source for, and the bag as named nodes.
///
/// `source` is the one field neither this crate nor the context can answer for:
/// `rule:errors/a-record-names-where-it-was-produced` makes it a property of the
/// *call site*, so it arrives as the constant
/// [`crate::registry::SOURCE_MEMBERS`] puts in argument 0 and is set here
/// rather than by [`Ctx::stamp_envelope`], which answers for the request.
///
/// Everything past building it belongs elsewhere: which keys a rendering
/// writes and that an absent one is omitted rather than empty are
/// `nvs-render`'s, and *which* rendering is
/// [`Ctx::write_log_record`](nvs_runtime::Ctx::write_log_record)'s, under
/// `[log] format`. That is `rule:errors/log-write`'s *one implementation, two callers* —
/// the engine floor builds the same `Record` and hands it to the same method,
/// so neither this member nor the floor has a rendering to choose.
///
/// The message and the fields are copied, and a visitor may have written both.
/// So each copy asks the request's memory limit first.
///
/// # Errors
///
/// The memory limit's `FATAL`, where it refuses a copy.
fn record(
    ctx: &Ctx,
    source: Option<Source>,
    level: Level,
    message: &str,
    fields: Value,
) -> Result<Record, Fault> {
    let mut record = Record::at(level);
    let plan = nvs_render::text::plan(message);
    nvs_runtime::affordable(Some(plan.written_len()), MEMBER)?;
    record.envelope.message = Some(Rendered::of(&plan));
    record.envelope.source = source;
    record.envelope.fields = named(fields);
    // The walk of the fields stops at a refusal and has no error of its own.
    if let Some(breach) = ctx.memory_breach() {
        return Err(breach);
    }
    // `rule:errors/log-write`'s other four envelope keys, from the one place that has them and for
    // both of that rule's writers — [`Ctx::stamp_envelope`]'s own doc owns
    // which key comes from what and why a CLI run gets none of them.
    ctx.stamp_envelope(&mut record.envelope);
    Ok(record)
}

/// Writes one line an extension's guest logged — through `nvs:ext/log`, or a line of its stdout
/// or stderr — as a record of `ctx`'s request, with the extension's name as its `channel` field.
///
/// It takes the path [`nvs_core_log_write()`] takes, so `[log] level`, `target` and `format` and
/// the repeat bound apply to a guest's line as they apply to the program's own: one record
/// shape, whoever wrote it (`rule:errors/log-write`). The record has no `source`, because no
/// Novis call site wrote it.
///
/// # Errors
///
/// Whatever [`Ctx::write_bounded_record`] returns for a configured target that fails, and
/// `OutOfMemory` where the request's memory limit refuses the copy of `message`. The request then
/// stops at its next poll.
pub fn extension_line(
    ctx: &mut Ctx,
    level: Level,
    channel: &str,
    message: &str,
) -> std::io::Result<()> {
    if !ctx.log_writes(level) {
        return Ok(());
    }
    let mut record = Record::at(level);
    let plan = nvs_render::text::plan(message);
    if !nvs_runtime::budget::affords(plan.written_len()) {
        return Err(std::io::ErrorKind::OutOfMemory.into());
    }
    record.envelope.message = Some(Rendered::of(&plan));
    record.envelope.fields = vec![(
        "channel".to_owned(),
        Node::Scalar(nvs_render::Scalar::Str {
            text: Rendered::new(channel),
            bytes: channel.len(),
        }),
    )];
    ctx.stamp_envelope(&mut record.envelope);
    ctx.write_bounded_record(&mut record)
}

/// The `fields` bag as the envelope's named nodes.
///
/// Walked by [`crate::debug::node`] — the *one* walk — rather than by a second
/// traversal written here, so a value carried as a log field and the same value
/// dumped are the same node, and `rule:errors/record-transformations`'s substitution, redaction and
/// elision reach a log record without this module applying any of them itself.
///
/// A bag walks to whichever of the two array shapes its keys make it: a map
/// keeps its own keys, and a list — which `["a", "b"]` is — takes its indices
/// back as names, because the envelope's fields are named and an array's list
/// shape is exactly the one whose names are `"0"`, `"1"`, ….
fn named(fields: Value) -> Vec<(String, Node)> {
    match crate::debug::node(fields) {
        Node::Map(entries) => entries
            .into_iter()
            .map(|(key, node)| (key.into_string(), node))
            .collect(),
        Node::Sequence(items) => items
            .into_iter()
            .enumerate()
            .map(|(index, node)| (index.to_string(), node))
            .collect(),
        // Unreachable from source: the row's parameter is a `CoreTy::Array`, so
        // `E0401` refuses anything that is not one at the call, and the walk
        // answers one of the two shapes above for every array — the third
        // answer it has, `Node::Elided(Elision::Depth)`, needs a depth this is
        // the root of.
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use nvs_render::{Level, Source};
    use nvs_runtime::logfile::LogFile;
    use nvs_runtime::{
        ClassTable, Ctx, ErrorClass, Inbound, NvsArray, NvsStr, OutputSink, TraceContext, Value,
        call, floor,
    };

    use super::{LEVEL, nvs_core_log_write};

    /// A buffered context whose diagnostic channel is a buffer too, which is
    /// where a record goes when no `[log] target` is named.
    fn logging() -> Ctx {
        let mut ctx = Ctx::buffered();
        ctx.set_diagnostic_sink(OutputSink::Buffer(Vec::new()));
        ctx
    }

    /// Everything on `ctx`'s diagnostic channel since it was last read, after
    /// checking that none of it reached the program's output.
    fn logged(ctx: &mut Ctx) -> String {
        assert_eq!(
            ctx.take_buffered_output().unwrap_or_default(),
            b"",
            "a record with no `[log] target` reached the program's output"
        );
        String::from_utf8(
            ctx.take_buffered_diagnostic()
                .expect("the case pointed the channel at a buffer"),
        )
        .expect("a JSON Lines line is text")
    }

    /// The integer `Core\Log::Level::Error` arrives as, read off [`LEVEL`]'s own
    /// row rather than written out here: a lowered enum case *is* that integer,
    /// and a second copy would be exactly the drift the row exists to prevent.
    fn error_severity() -> i64 {
        LEVEL
            .cases
            .iter()
            .find(|(case, _)| *case == "Error")
            .map(|(_, severity)| *severity)
            .expect("`rule:errors/log-level`'s roster has an `Error`")
    }

    /// `rule:errors/log-write`'s headline claim, asked as an **agreement** rather than as
    /// a sentence: the tier-4 engine floor and ordinary application code
    /// produce the *same* record for the same error, so a log pipeline never
    /// has to reconcile two shapes depending on which tier happened to write a
    /// line.
    ///
    /// Both halves are driven for real — the floor through
    /// [`nvs_runtime::floor::uncaught`], the application through
    /// [`super::nvs_core_log_write`] itself — and the comparison is of the two
    /// rendered lines, byte for byte up to the frames. That is what makes this
    /// a check on the *serialiser* rather than on two struct literals: a second
    /// writer growing on either side would still print plausibly on its own
    /// line, and would differ here in the first key it spelled its own way.
    ///
    /// The one thing the floor's line carries that the application's does not
    /// is the **frames**, which `rule:errors/record-producers` makes the
    /// record's own nodes and which this caller has no source for — the same
    /// asymmetry `the-floor-and-core-log-write-record-the-same-error-the-same-way.nvst`
    /// states from the other end, where the application's line is the one
    /// carrying a `source`. So the agreement asserted is that the floor's line
    /// *is* the application's with the nodes appended: one envelope, one bag,
    /// one order, one serialiser.
    ///
    /// The application's side is written the way a program writes it: the class
    /// is an ordinary `fields` bag, since `rule:errors/log-write` makes it a field and not an
    /// envelope key, and the level crosses as the integer a
    /// lowered case is. `ts`, `request_id`, `trace_id` and `span_id` are absent
    /// from both, because this context answers no request and that rule's four
    /// request keys are stamped from one — the same agreement one step further
    /// out, and a floor that filled an envelope key its ordinary-code twin does
    /// not would be the divergence this test exists to catch.
    /// [`a_cli_runs_record_is_still_level_and_msg_alone`] asks the same
    /// absence of the application half on its own.
    // covers: Core\Log::write
    #[test]
    fn application_code_and_the_engine_floor_produce_schema_identical_records() {
        // `rule:errors/log-write`'s error, thrown the way a helper's failure is and
        // unwound through one compiled frame so that it carries a backtrace.
        // The class table is the `Core\Error` tree's root shape and arrives the one way a
        // context takes one (`Ctx::set_runtime_error_class`).
        const SLOTS: [&str; 4] = ["message", "previous", "backtrace", "location"];
        let mut classes = ClassTable::new();
        let root = classes.define("RuntimeError", &SLOTS, &[]);
        let mut ctx = logging();
        ctx.set_runtime_error_class(ErrorClass::new(std::sync::Arc::new(classes), root));
        ctx.set_pending("the store said no");
        ctx.push_frame("Main::main");
        let thrown = ctx.take_thrown();
        assert!(
            !thrown.is_none(),
            "an installed class is what promotes a bare failure to an object"
        );
        let trace = thrown.trace_as_string();
        assert!(!trace.is_empty(), "one unwound frame is one backtrace");

        let floored = nvs_render::json::line(&floor::uncaught(&thrown));

        let mut fields = NvsArray::new();
        fields.set(NvsStr::new(b"class"), Value::text(&thrown.class_name()));
        write_released(
            &mut ctx,
            [
                no_source(),
                Value::int(error_severity()),
                Value::text(&thrown.message()),
                Value::array(fields),
            ],
            "a buffered sink is the one output that cannot fail",
        );
        let written = logged(&mut ctx);

        let (envelope, nodes) = floored
            .split_once(",\"nodes\":")
            .expect("the floor's record carries the frames this caller has none of");
        assert_eq!(
            format!("{envelope}}}\n"),
            written,
            "`rule:errors/log-write`: one record, two callers — every key, in one order, \
             from one serialiser"
        );
        assert_eq!(
            nodes, "[{\"function\":\"Main::main\"}]}\n",
            "and what the floor adds is the frames, one node each, from the same \
             trace `{trace}` a program reads off the object"
        );
        assert_eq!(
            written,
            "{\"level\":\"error\",\"msg\":\"the store said no\",\
             \"fields\":{\"class\":\"RuntimeError\"}}\n",
            "and the shape both wrote is the log record's — the envelope keys they have a \
             source for, then the bag, and nothing empty"
        );
    }

    /// The zero word [`crate::registry::SOURCE_MEMBERS`] hands a producer
    /// with no call site — what a test driving the helper by hand holds, there
    /// being no compiled unit under it to have baked a carrier.
    fn no_source() -> Value {
        Value::null()
    }

    /// One `Core\Log::write` of `"a message"` from `source`, as the line it
    /// wrote — the whole helper, so what is asserted is what a target receives.
    fn from_source(source: Value) -> String {
        let mut ctx = logging();
        write_released(
            &mut ctx,
            [
                source,
                Value::int(error_severity()),
                Value::text("a message"),
                Value::array(NvsArray::new()),
            ],
            "a buffered sink is the one output that cannot fail",
        );
        logged(&mut ctx)
    }

    /// Calls `Core\Log::write` with `args`, then releases the message and the
    /// `fields` array this frame built for it. The source word and the level
    /// are not refcounted. `failed` is the panic message for a write that
    /// throws.
    fn write_released(ctx: &mut Ctx, args: [Value; 4], failed: &str) {
        call(nvs_core_log_write::HELPER, ctx, &args).expect(failed);
        let [_, _, message, fields] = args;
        #[expect(
            unsafe_code,
            reason = "this frame owns the one reference it built of each, and \
                      `Core\\Log::write` retains neither past the call"
        )]
        unsafe {
            drop(nvs_runtime::OwnedValue::from_raw(message));
            drop(nvs_runtime::OwnedValue::from_raw(fields));
        }
    }

    /// `rule:errors/a-record-names-where-it-was-produced`'s member half: a
    /// record produced inside a method names it, and one produced at file scope
    /// names the file and the line alone rather than an empty member.
    ///
    /// Read off the rendered line rather than off the envelope, because the
    /// omission is only a *fact* once a rendering has had the chance to write
    /// the key — the same reason
    /// [`a_field_with_no_value_is_omitted_rather_than_empty`] asks its question
    /// of the serialiser.
    #[test]
    fn a_log_record_reports_its_enclosing_member_and_none_at_file_scope() {
        let inside = nvs_runtime::source::encode(&Source {
            file: "app/Handler.nvs".to_owned(),
            line: 118,
            member: Some("Handler::respond".to_owned()),
        });
        let at_scope = nvs_runtime::source::encode(&Source {
            file: "script.nvs".to_owned(),
            line: 3,
            member: None,
        });
        #[expect(
            unsafe_code,
            reason = "both blobs are this frame's own and outlive the calls"
        )]
        let (inside, at_scope) = unsafe {
            (
                Value::source_const(inside.as_ptr()),
                Value::source_const(at_scope.as_ptr()),
            )
        };
        let member = from_source(inside);
        let scope = from_source(at_scope);
        assert!(
            member.contains(
                "\"source\":{\"file\":\"app/Handler.nvs\",\"line\":118,\
                 \"member\":\"Handler::respond\"}"
            ),
            "a record produced in a member names it: {member}"
        );
        assert!(
            scope.contains("\"source\":{\"file\":\"script.nvs\",\"line\":3}"),
            "and a script's own statement names the file and the line: {scope}"
        );
        assert!(
            !scope.contains("member"),
            "with no member key at all, rather than an empty one: {scope}"
        );
    }

    /// `rule:errors/a-record-names-where-it-was-produced`'s other end: a
    /// producer the compiler had no call site for is handed the zero word, and
    /// the record it writes has no `source` key rather than an empty one.
    ///
    /// The whole line, not a `contains`: an empty envelope key would print
    /// plausibly against any assertion made about the keys around it.
    #[test]
    fn a_producer_with_no_source_omits_the_field_rather_than_rendering_it_empty() {
        assert_eq!(
            from_source(no_source()),
            "{\"level\":\"error\",\"msg\":\"a message\"}\n",
            "the envelope's existing rule, applied to one more field"
        );
    }

    /// A trace id and parent span that are somebody else's, so that a
    /// continuation can be told from a fresh draw.
    ///
    /// W3C's own worked example, and both are what a `traceparent` carries:
    /// thirty-two and sixteen characters of lower-case hex, neither all-zero.
    const TRACE: &str = "4bf92f3577b34da6a3ce929d0e0e4736";
    /// [`TRACE`]'s parent span, on the same terms.
    const SPAN: &str = "00f067aa0ba902b7";

    /// A buffered context **answering a request**, which is the source
    /// [`Ctx::stamp_envelope`] reads `rule:errors/log-write`'s four request keys from.
    ///
    /// `traceparent` is the only way a trace becomes *active* today: `rule:observability/a-trace-id-exists-for-every-request`
    /// 's head-based `[trace] sample` is unbuilt, so a root's flag is always
    /// `false` and an inbound sampled header is the one thing that sets it —
    /// `nvs_runtime::trace_context`'s own *What is not here yet* owns that.
    /// `None` is therefore the ordinary served request, which has an id and no
    /// trace being recorded.
    fn serving(traceparent: Option<&str>) -> Ctx {
        let mut ctx = logging();
        let mut inbound = Inbound::new("GET", "/orders", "");
        if let Some(header) = traceparent {
            inbound.set_trace_context(TraceContext::continuing(Some(header), 0.0));
        }
        ctx.set_inbound(inbound);
        ctx
    }

    /// One `Core\Log::write` of `message` on `ctx`, as the line it wrote.
    fn written(ctx: &mut Ctx, message: &str) -> String {
        write_released(
            ctx,
            [
                no_source(),
                Value::int(error_severity()),
                Value::text(message),
                Value::array(NvsArray::new()),
            ],
            "a buffered sink is the one output that cannot fail",
        );
        logged(ctx)
    }

    /// That line as the object it is, parsed rather than matched on, so an
    /// assertion is about a key and not about where a comma fell.
    fn parsed(line: &str) -> serde_json::Value {
        serde_json::from_str(line.trim_end())
            .expect("`rule:errors/renderings` renders one JSON object per line")
    }

    /// The envelope keys that object carries, sorted.
    fn keys(line: &str) -> Vec<String> {
        let mut found: Vec<String> = parsed(line)
            .as_object()
            .expect("one record is one object")
            .keys()
            .cloned()
            .collect();
        found.sort();
        found
    }

    /// `rule:errors/log-write`'s `ts` and `request_id`, which a record written inside a
    /// request carries.
    ///
    /// Neither is *frozen*: a fixture pinning a timestamp or an id is a fixture
    /// that has to be rewritten every run. What is asserted is that the keys
    /// are there, that `ts` leads the line — `rule:errors/renderings`'s reading order — and
    /// that `request_id` is the context's **own** trace id rather than a second
    /// identifier this member drew for itself, which `rule:observability/a-trace-id-exists-for-every-request` forbids in as
    /// many words.
    #[test]
    fn a_record_written_inside_a_request_carries_ts_and_request_id() {
        let mut ctx = serving(None);
        let expected = ctx.trace_context().trace_id_hex();
        let line = written(&mut ctx, "the store said no");
        let doc = parsed(&line);

        assert!(
            line.starts_with("{\"ts\":\""),
            "the envelope renders in reading order and `ts` leads it: {line}"
        );
        assert_eq!(expected.len(), 32, "a trace id is sixteen bytes as hex");
        assert_eq!(
            doc["request_id"].as_str(),
            Some(expected.as_str()),
            "`rule:observability/a-trace-id-exists-for-every-request` makes the trace id the only request identifier, so \
             the record names that one rather than minting its own"
        );
        assert!(
            doc["ts"].as_str().is_some_and(|ts| ts.ends_with('Z')),
            "the stamp is RFC 3339 and renders in UTC: {line}"
        );
    }

    /// `rule:observability/a-log-record-carries-trace-ids-when-a-trace-is-active`'s
    /// `trace_id`/`span_id`, asked on **both sides of the bound**: a
    /// request whose trace is being recorded carries them, and the ordinary
    /// request — which has an id and is not sampled — does not.
    ///
    /// A stamp that wrote them unconditionally passes the first half on its own
    /// and makes every line claim a span no backend was ever sent, which is
    /// exactly the thing that rule's "omitted rather than empty" is protecting.
    ///
    /// The trace id is compared against the *header* and not against the
    /// context, so this pins the continuation too:
    /// `rule:observability/an-inbound-traceparent-is-continued` adopts an inbound
    /// trace's id, and a line naming a freshly drawn one could not be joined to
    /// the caller's trace at all. The span goes the other way — a record names
    /// the span it was **written in**, which is this request's own root and
    /// never the caller's, the two being kept apart by
    /// `nvs_runtime::TraceContext` — so what is asserted of it is both halves:
    /// this request's, and not the one that arrived.
    #[test]
    fn a_record_written_while_a_trace_is_active_carries_trace_id_and_span_id() {
        let header = format!("00-{TRACE}-{SPAN}-01");
        let mut sampled = serving(Some(&header));
        let doc = parsed(&written(&mut sampled, "the store said no"));
        assert_eq!(
            doc["trace_id"].as_str(),
            Some(TRACE),
            "the record continues the trace the request arrived carrying"
        );
        let own = sampled.trace_context().span_id_hex();
        assert_eq!(
            doc["span_id"].as_str(),
            Some(own.as_str()),
            "and the span the record was written in"
        );
        assert_ne!(
            doc["span_id"].as_str(),
            Some(SPAN),
            "the record claimed the caller's span as its own"
        );
        let request = sampled.trace_context().request_id_hex();
        assert_eq!(
            doc["request_id"].as_str(),
            Some(request.as_str()),
            "the request key is the id this process drew"
        );
        assert_ne!(
            doc["request_id"].as_str(),
            Some(TRACE),
            "the request key is the trace id the client chose"
        );

        let mut unsampled = serving(None);
        // Another message, so this is a record of its own rather than a second
        // occurrence of the one above: the request keys are exactly what
        // `rule:errors/a-repeat-is-bounded-at-the-sink-that-suffers` does not
        // let a window distinguish by, so two writes differing only in them are
        // one line.
        let quiet = keys(&written(&mut unsampled, "the queue is full"));
        assert!(
            !quiet
                .iter()
                .any(|key| key == "trace_id" || key == "span_id"),
            "both are omitted while no trace is active: {quiet:?}"
        );
    }

    /// `rule:observability/a-log-record-carries-trace-ids-when-a-trace-is-active`'s
    /// omission rule, asserted by **counting the keys three shapes
    /// produce** rather than by reading one of them: a record carries exactly
    /// the envelope keys its context has a source for, and an absent one is
    /// gone rather than written empty.
    ///
    /// Three contexts, because the rule only bites where the sources differ — a
    /// CLI run, a served request with no active trace, and a served request
    /// with one. A stamp that wrote `""` for what it did not have would print
    /// plausibly on any single line here and would fail every count; so would
    /// one that wrote `"fields":{}` for the empty bag each of the three passes.
    #[test]
    fn a_field_with_no_value_is_omitted_rather_than_empty() {
        let header = format!("00-{TRACE}-{SPAN}-01");
        let shapes: [(Ctx, &[&str]); 3] = [
            (logging(), &["level", "msg"]),
            (serving(None), &["level", "msg", "request_id", "ts"]),
            (
                serving(Some(&header)),
                &["level", "msg", "request_id", "span_id", "trace_id", "ts"],
            ),
        ];
        for (index, (mut ctx, expected)) in shapes.into_iter().enumerate() {
            // A message per shape, because what is being counted is the keys of
            // three separate records: three identical ones are one line and a
            // count, under `rule:errors/a-repeat-is-bounded-at-the-sink-that-suffers`.
            let line = written(&mut ctx, &format!("the store said no {index}"));
            let found = keys(&line);
            let mut wanted: Vec<String> = expected.iter().map(|key| (*key).to_owned()).collect();
            wanted.sort();
            assert_eq!(
                found, wanted,
                "the keys this context has a source for, and no others: {line}"
            );
            assert!(
                !line.contains("\"\""),
                "and nothing it lacks is written as an empty value: {line}"
            );
        }
    }

    /// The two-key envelope a CLI run still produces, which is what makes
    /// `rule:errors/log-write`'s four request keys **additive**: no record that had a shape before
    /// them has a different one now.
    ///
    /// Byte for byte rather than by key, because this is also the shape
    /// [`application_code_and_the_engine_floor_produce_schema_identical_records`]
    /// compares the engine floor against. A `ts` read off the clock regardless
    /// of context would pass a key count here and would put the two writers of
    /// that rule one key apart, which is the divergence it forbids.
    #[test]
    fn a_cli_runs_record_is_still_level_and_msg_alone() {
        let mut ctx = logging();
        assert_eq!(
            written(&mut ctx, "the store said no"),
            "{\"level\":\"error\",\"msg\":\"the store said no\"}\n",
            "the four request keys have no source outside a request, and a \
             record that had none of them still has none"
        );
    }

    /// `rule:http-server/the-floor-cannot-fill-the-disk`'s two bounds on the floor, asked of the **sink** rather
    /// than of either caller — which is the section's own shape, so that no
    /// caller has to be trusted to be rare.
    ///
    /// The rate limit is asked in three steps, because two of them pass on
    /// their own over a sink that simply dropped repeats: a burst becomes one
    /// line, the *next* occurrence after the window carries how many it stands
    /// for, and a record that differs is never held back at all. A limiter
    /// missing the second would lose the multiplicity silently, and one missing
    /// the third would delay the one line a developer is waiting for behind an
    /// unrelated loop.
    ///
    /// Rotation is asked as the **product** that is the actual bound —
    /// everything on disk, live file and retained rotations together, against
    /// `(keep + 1) * max_bytes` — rather than as a count of files, since a
    /// target that rotated diligently and retained everything would pass a file
    /// count while filling the disk anyway. The records are made distinct so
    /// the rate limit above does not answer for the rotation below, which is
    /// also the one arrangement in which both bounds are in force at once.
    #[test]
    fn the_engine_floor_rotates_and_rate_limits_itself() {
        let mut ctx = Ctx::buffered();
        ctx.set_diagnostic_sink(OutputSink::Buffer(Vec::new()));
        let repeated = floor::note(Level::Error, "the store said no");

        for _ in 0..5 {
            floor::report(&mut ctx, &repeated);
        }
        let burst = diagnostic(&mut ctx);
        assert_eq!(
            burst.len(),
            1,
            "five identical records inside one window are one line: {burst:?}"
        );
        assert!(
            !burst[0].contains("\"count\""),
            "and the first of them stands only for itself: {}",
            burst[0]
        );

        floor::expire_coalescing_window();
        floor::report(&mut ctx, &repeated);
        let carried = diagnostic(&mut ctx);
        assert_eq!(carried.len(), 1, "the window reopens on one line");
        assert!(
            carried[0].contains("\"count\":5"),
            "carrying the four it swallowed and itself: {}",
            carried[0]
        );

        floor::report(&mut ctx, &floor::note(Level::Error, "a different failure"));
        let other = diagnostic(&mut ctx);
        assert_eq!(other.len(), 1, "a record that differs is written at once");
        assert!(
            !other[0].contains("\"count\""),
            "and stands only for itself: {}",
            other[0]
        );

        // `rule:http-server/the-floor-cannot-fill-the-disk`'s first bullet. Two records fit in a 256-byte file.
        // The loop writes until three times the retention bound is produced, so
        // the rotation is reached many times over and the retention bound is
        // what stops the target growing with the loop.
        const MAX_BYTES: u64 = 256;
        const KEEP: usize = 2;
        let (_dir, path) = scratch("floor.log");
        ctx.set_diagnostic_sink(OutputSink::File(LogFile::with_bounds(
            &path, MAX_BYTES, KEEP,
        )));
        let mut produced = 0;
        let mut n = 0;
        while produced <= 3 * (KEEP as u64 + 1) * MAX_BYTES {
            let record = floor::note(Level::Error, &format!("failure {n}"));
            produced += nvs_render::json::line(&record).len() as u64;
            floor::report(&mut ctx, &record);
            n += 1;
        }
        // Drop the sink, so the handle is closed before the assertions read
        // what it wrote.
        ctx.set_diagnostic_sink(OutputSink::Sink);

        let mut held = 0;
        for n in 0..=KEEP {
            let rotation = rotation(&path, n);
            let bytes = std::fs::read(&rotation)
                .unwrap_or_else(|why| panic!("rotation {n} is on disk: {why}"));
            assert!(
                bytes.len() as u64 <= MAX_BYTES,
                "no file passes its own bound: rotation {n} holds {} bytes",
                bytes.len()
            );
            for line in String::from_utf8(bytes.clone())
                .expect("JSON Lines is text")
                .lines()
            {
                assert!(
                    line.starts_with('{') && line.ends_with('}'),
                    "a record is a line, and a rotation never cuts one: {line}"
                );
            }
            held += bytes.len() as u64;
        }
        assert!(
            !rotation(&path, KEEP + 1).exists(),
            "the retention bound is {KEEP} rotations beside the live file"
        );
        assert!(
            held <= (KEEP as u64 + 1) * MAX_BYTES && held < produced,
            "the target holds at most `(keep + 1) * max_bytes` however much is \
             written through it: {held} of {produced} produced"
        );
    }

    /// `rule:errors/engine-floor`'s directive, asked of both of `rule:errors/record-producers`'s writers at
    /// once: a deployment that names a destination gets **one** destination,
    /// and neither caller keeps a channel of its own beside it.
    ///
    /// Asserted as a destination the two of them *share* rather than as two
    /// readings of the directive, which is `rule:errors/log-write`'s sameness one step past the
    /// record's shape. The two channels a target displaces are checked as well
    /// as the file that replaced them, because a writer that wrote to both
    /// would satisfy every assertion about the file alone while doubling every
    /// record a deployment collects.
    #[test]
    fn both_writers_land_in_the_target_the_deployment_named() {
        let (_dir, path) = scratch("named-target.log");
        let mut ctx = Ctx::buffered();
        ctx.set_diagnostic_sink(OutputSink::Buffer(Vec::new()));
        ctx.set_config(crate::tests::granting(&format!(
            "[log]\ntarget = \"file:{}\"\n",
            path.display().to_string().replace('\\', "\\\\")
        )));

        write_released(
            &mut ctx,
            [
                no_source(),
                Value::int(error_severity()),
                Value::text("the application said so"),
                Value::array(NvsArray::new()),
            ],
            "a configured file target is not a failure a program can cause",
        );
        floor::report(&mut ctx, &floor::note(Level::Error, "the floor said so"));

        assert!(
            ctx.take_buffered_output()
                .expect("a buffered context hands its bytes back")
                .is_empty(),
            "a named target is where the record goes, not a second copy beside \
             the program's own output"
        );
        assert!(
            diagnostic(&mut ctx).is_empty(),
            "and the floor's own channel is displaced by it in the same way"
        );

        // Dropping the context closes the handle, so the assertions below read
        // what the sink actually committed rather than what it may still hold.
        drop(ctx);
        let written = std::fs::read_to_string(&path)
            .expect("the target the configuration named is the file on disk");
        let lines: Vec<&str> = written.lines().collect();
        assert_eq!(
            lines.len(),
            2,
            "one line per record, from both writers, in the order they wrote: \
             {written}"
        );
        assert!(
            lines[0].contains("\"msg\":\"the application said so\"")
                && lines[1].contains("\"msg\":\"the floor said so\""),
            "and each is the record its own caller built: {written}"
        );
        assert!(
            lines
                .iter()
                .all(|line| line.starts_with("{\"level\":\"error\",")),
            "rendered by one serialiser at one destination: {written}"
        );
    }

    /// `rule:errors/log-level`'s last paragraph, asked of both writers at once: `[log]
    /// level` is the minimum level **written**, so a record quieter than it is
    /// written by neither caller and one at or above it by both.
    ///
    /// A sweep over the whole roster, asserted by *counting* rather than by
    /// reading one pair off: the failure this is written around is the floor
    /// implemented with `rule:errors/log-level`'s syslog severities the wrong way round,
    /// which inverts the entire table while still answering plausibly for the
    /// configured level itself — `Warn` under a `Warn` minimum is written
    /// either way. One row of this table cannot tell those apart and the table
    /// can.
    #[test]
    fn the_configured_minimum_is_the_floor_both_writers_write_over() {
        let (_dir, path) = scratch("minimum-level.log");
        let mut ctx = Ctx::buffered();
        ctx.set_config(crate::tests::granting(&format!(
            "[log]\ntarget = \"file:{}\"\nlevel = \"Warn\"\n",
            path.display().to_string().replace('\\', "\\\\")
        )));

        for level in Level::ALL {
            write_released(
                &mut ctx,
                [
                    no_source(),
                    Value::int(level.syslog_severity().into()),
                    Value::text(level.name()),
                    Value::array(NvsArray::new()),
                ],
                "a record the floor drops is not a failure either",
            );
            floor::report(&mut ctx, &floor::note(level, "the floor said so"));
        }

        // Dropping the context closes the handle, for the reason the test
        // above gives.
        drop(ctx);
        let written = std::fs::read_to_string(&path)
            .expect("the target the configuration named is the file on disk");
        for level in Level::ALL {
            let wanted = usize::from(level >= Level::Warn) * 2;
            let landed = written
                .lines()
                .filter(|line| line.starts_with(&format!("{{\"level\":\"{}\",", level.name())))
                .count();
            assert_eq!(
                landed,
                wanted,
                "under `level = \"Warn\"`, a `{}` record is written by {}: {written}",
                level.name(),
                if wanted == 0 {
                    "neither writer"
                } else {
                    "both writers"
                }
            );
        }
        assert_eq!(
            written.lines().count(),
            6,
            "three levels at or above the minimum, from two writers: {written}"
        );
    }

    /// A record below `[log] level` takes no slot in the coalescing table, so a
    /// run of them cannot push out the window of a record that is written.
    ///
    /// One `Error` opens a window, then more distinct `Debug` records than the
    /// table has slots arrive under `level = "Warn"`. The repeat of the `Error`
    /// is still inside its window and is swallowed, so the output is one line.
    /// A filtered record that took a slot would have evicted that window, and
    /// the repeat would be a second line.
    // covers: Core\Log::write
    #[cfg_attr(
        miri,
        ignore = "the window is one real second, and Miri takes longer than that between writes"
    )]
    #[test]
    fn a_record_below_the_minimum_takes_no_coalescing_slot() {
        let mut ctx = logging();
        ctx.set_config(crate::tests::granting("[log]\nlevel = \"Warn\"\n"));
        let write = |ctx: &mut Ctx, level: Level, message: &str| {
            write_released(
                ctx,
                [
                    no_source(),
                    Value::int(level.syslog_severity().into()),
                    Value::text(message),
                    Value::array(NvsArray::new()),
                ],
                "a buffered sink is the one output that cannot fail",
            );
        };

        write(&mut ctx, Level::Error, "the one that is written");
        for n in 0..floor::LOG_WINDOW_SLOTS * 2 {
            write(&mut ctx, Level::Debug, &format!("filtered {n}"));
        }
        write(&mut ctx, Level::Error, "the one that is written");

        let output = logged(&mut ctx);
        assert_eq!(
            output.lines().count(),
            1,
            "the repeat is inside its window, which no filtered record evicted: {output}"
        );
    }

    /// `rule:errors/renderings`'s second rendering, asked of both writers at once: under
    /// `[log] format = "text"` the target carries plaintext records and no JSON
    /// Lines at all, from the application's writer and from the floor alike.
    ///
    /// The *agreement* is the claim, not the layout — `nvs_render::plain`'s own
    /// tests own what a plaintext record looks like. What could break here is
    /// one writer rendering for itself: a producer that still called
    /// `nvs_render::json::line` would leave a file with one of each and pass
    /// every assertion made about the other one alone.
    #[test]
    fn both_writers_emit_the_rendering_the_deployment_configured() {
        let (_dir, path) = scratch("text-format.log");
        let mut ctx = Ctx::buffered();
        ctx.set_config(crate::tests::granting(&format!(
            "[log]\ntarget = \"file:{}\"\nformat = \"text\"\n",
            path.display().to_string().replace('\\', "\\\\")
        )));

        write_released(
            &mut ctx,
            [
                no_source(),
                Value::int(Level::Error.syslog_severity().into()),
                Value::text("the application said so"),
                Value::array(NvsArray::new()),
            ],
            "a configured target is where the record goes",
        );
        floor::report(&mut ctx, &floor::note(Level::Error, "the floor said so"));

        drop(ctx);
        let written = std::fs::read_to_string(&path)
            .expect("the target the configuration named is the file on disk");
        assert!(
            !written.contains("{\"level\""),
            "`format = \"text\"` selects one rendering for every writer: {written}"
        );
        let headers: Vec<&str> = written
            .lines()
            .filter(|line| line.starts_with('['))
            .collect();
        assert_eq!(
            headers,
            vec![
                "[error] the application said so",
                "[error] the floor said so"
            ],
            "both writers render through `nvs_render::plain`: {written}"
        );
    }

    /// A line ending in the message, in a field's key or in its value starts
    /// no line of the log, in either format. In the text format each field has
    /// one indented line, and only the record's own line starts with `[`.
    // covers: Core\Log::write
    #[test]
    fn a_line_ending_in_a_record_starts_no_line_in_either_format() {
        for (format, lines) in [("json", 1), ("text", 2)] {
            let (_dir, path) = scratch("hostile-fields.log");
            let mut ctx = Ctx::buffered();
            ctx.set_config(crate::tests::granting(&format!(
                "[log]\ntarget = \"file:{}\"\nformat = \"{format}\"\n",
                path.display().to_string().replace('\\', "\\\\")
            )));
            let mut fields = NvsArray::new();
            fields.set(
                nvs_runtime::NvsStr::new(b"key\r\n[error] forged"),
                Value::text("value\r\n[error] forged"),
            );
            write_released(
                &mut ctx,
                [
                    no_source(),
                    Value::int(error_severity()),
                    // Its own message per format: a record like the last one is a repeat, and
                    // a repeat writes no line.
                    Value::text(&format!("{format}\r\n[error] forged")),
                    Value::array(fields),
                ],
                "a configured target is where the record goes",
            );
            drop(ctx);

            let written = std::fs::read_to_string(&path)
                .expect("the target the configuration named is the file on disk");
            assert_eq!(written.lines().count(), lines, "{format}: {written:?}");
            assert!(!written.contains('\r'), "{format}: {written:?}");
            assert!(
                written.lines().skip(1).all(|line| line.starts_with("  ")),
                "{format}: {written:?}"
            );
            assert_eq!(
                written.matches("forged").count(),
                3,
                "the message, the key and the value are all in the record: {written:?}"
            );
        }
    }

    /// Each copy of a record asks the memory limit first: the message, a key
    /// and a value of `fields`, and the line of each format. A control
    /// character is written three times as long as it is, and a quote twice.
    #[cfg_attr(miri, ignore = "it writes many megabytes")]
    #[test]
    fn a_record_stops_at_the_memory_limit() {
        use nvs_runtime::OwnedValue;
        const LENGTH: usize = 1 << 20;
        let text = |character: &str| OwnedValue::text(&character.repeat(LENGTH));
        let fields = |key: &str, value: Value| {
            let mut fields = NvsArray::new();
            fields.set(NvsStr::new(key.as_bytes()), value);
            OwnedValue::from(fields)
        };
        let short = OwnedValue::text("a message");
        let none = OwnedValue::from(NvsArray::new());
        // One text in 90 entries of an array that is in 90 entries itself.
        let cell = OwnedValue::text(&"\u{1}".repeat(1000));
        let mut row = NvsArray::new();
        for _ in 0..90 {
            row.append(cell.clone().into_raw());
        }
        let row = OwnedValue::from(row);
        let mut rows = NvsArray::new();
        for _ in 0..90 {
            rows.append(row.clone().into_raw());
        }
        let cases = [
            ("a plain message", text("a"), none.clone()),
            ("a message of controls", text("\u{1}"), none.clone()),
            ("a message of quotes", text("\""), none.clone()),
            ("a message of line feeds", text("\n"), none),
            (
                "a long key",
                short.clone(),
                fields(&"\u{1}".repeat(LENGTH), Value::int(1)),
            ),
            ("many values", short, fields("rows", Value::array(rows))),
        ];
        let mut found = Vec::new();
        for format in ["json", "text"] {
            let config = crate::tests::granting(&format!("[log]\nformat = \"{format}\"\n"));
            for (name, message, fields) in &cases {
                let args = [
                    no_source(),
                    Value::int(error_severity()),
                    message.get(),
                    fields.get(),
                ];
                let past = crate::tests::limit::most_past_each_limit(Some(&config), |ctx| {
                    ctx.set_diagnostic_sink(OutputSink::Sink);
                    // A record of the last second is not written again.
                    floor::expire_log_windows();
                    let _ = call(nvs_core_log_write::HELPER, ctx, &args);
                });
                if past > LENGTH / 16 {
                    found.push(format!("{name}, {format}: {past}"));
                }
            }
        }
        assert!(found.is_empty(), "bytes past the memory limit: {found:#?}");
    }

    /// The copy of an extension's log line asks the memory limit first. A
    /// control character is written three times as long as it is.
    #[cfg_attr(miri, ignore = "it writes many megabytes")]
    #[test]
    fn a_line_of_an_extension_stops_at_the_memory_limit() {
        const LENGTH: usize = 1 << 20;
        let mut found = Vec::new();
        for format in ["json", "text"] {
            let config = crate::tests::granting(&format!("[log]\nformat = \"{format}\"\n"));
            for character in ["a", "\u{1}", "\""] {
                let message = character.repeat(LENGTH);
                let past = crate::tests::limit::most_past_each_limit(Some(&config), |ctx| {
                    ctx.set_diagnostic_sink(OutputSink::Sink);
                    // A record of the last second is not written again.
                    floor::expire_log_windows();
                    let _ = super::extension_line(ctx, Level::Error, "Shop\\Lists", &message);
                });
                if past > LENGTH / 16 {
                    found.push(format!("{character:?}, {format}: {past}"));
                }
            }
        }
        assert!(found.is_empty(), "bytes past the memory limit: {found:#?}");
    }

    /// Everything on the diagnostic channel since it was last read, one line
    /// each.
    fn diagnostic(ctx: &mut Ctx) -> Vec<String> {
        String::from_utf8(
            ctx.take_buffered_diagnostic()
                .expect("the case pointed the channel at a buffer"),
        )
        .expect("a JSON Lines line is text")
        .lines()
        .map(ToOwned::to_owned)
        .collect()
    }

    /// The path rotation `n` of `path` takes, where 0 is the live file — the
    /// spelling `nvs_runtime::logfile` writes, restated here because a case
    /// asserting a retention bound has to name the file the bound is about.
    fn rotation(path: &std::path::Path, n: usize) -> std::path::PathBuf {
        if n == 0 {
            return path.to_owned();
        }
        let mut name = path.to_owned().into_os_string();
        name.push(format!(".{n}"));
        std::path::PathBuf::from(name)
    }

    /// A path in a scratch directory this case owns, and the guard that
    /// deletes the directory, with every rotation in it, when the case ends.
    fn scratch(name: &str) -> (nvs_repo::Scratch, std::path::PathBuf) {
        let dir = nvs_repo::scratch("log-rotation");
        let path = dir.join(name);
        (dir, path)
    }

    /// [`LEVEL`]'s rows and the record model's roster name the same five cases,
    /// and each row's integer is the severity the model reads it back by. These
    /// are the pair that would otherwise drift: the enum is what a program
    /// writes and the roster is what the record is rendered from, so a case in
    /// one alone is either surface with no rendering or a rendering nothing can
    /// reach.
    #[test]
    fn the_levels_and_their_tags_agree() {
        assert_eq!(
            LEVEL.cases.len(),
            5,
            "`rule:errors/log-level`'s roster is five cases"
        );
        for (case, severity) in LEVEL.cases {
            let severity = u8::try_from(*severity)
                .unwrap_or_else(|_| panic!("`Core\\Log::Level::{case}` is not a syslog severity"));
            let level = Level::from_syslog_severity(severity)
                .unwrap_or_else(|| panic!("`Core\\Log::Level::{case}` has no level"));
            assert_eq!(
                level.name(),
                case.to_lowercase(),
                "`Core\\Log::Level::{case}` renders as its own name, lowercased"
            );
        }
    }

    /// A severity no row declares has no case, which is what makes
    /// [`super::level_of`]'s refusal a real check rather than a formality —
    /// syslog's `Notice` (5) and `Alert` (1) are the two `rule:errors/log-level` names as
    /// rejected, so they are the ones asked for here.
    #[test]
    fn an_undeclared_severity_is_not_a_case() {
        for absent in [0, 1, 5, 8, 255] {
            assert!(
                Level::from_syslog_severity(absent).is_none(),
                "{absent} is not one of `rule:errors/log-level`'s five severities"
            );
        }
    }
}
