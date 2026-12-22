//! `rule:expressions/intrinsic-list-is-closed`'s
//! closed list: the `Core` members whose pattern-like argument the compiler
//! reads while checking, and the hook that consults it.
//!
//! The sibling of [`crate::retrieval`], [`crate::program`] and
//! [`crate::links`] — a `Core` call the compiler knows by name — and it
//! differs from all three in what it does with the answer: those three
//! *replace* the call, and this one leaves it exactly as written.
//! `rule:expressions/intrinsic-constant-arguments` is why: a pattern written as
//! a string literal is **validated** always and **prepared** where there is
//! something to prepare, and neither is an evaluation. `$when->format("y")`
//! still formats at run time, because the instant and the zone are runtime
//! values.
//!
//! # What is decided here
//!
//! * **The roster is the closed list verbatim**, and adding a row is a compiler
//!   change with a fixture — that rule's own words. The consequence is
//!   deliberate asymmetry: `Core\Time\Date::format` reads the same CLDR
//!   patterns `Core\Time\DateTime::format` does and is not on the list, so its
//!   malformed literal is still a throw. Widening the roster to "every member
//!   whose parameter happens to be a pattern" is exactly the open extension
//!   point the closed list refuses, and the cost of the asymmetry is one row per member
//!   whenever someone decides a member has earned one.
//! * **A row is matched nominally**, against the *declaring* class
//!   [`crate::expr::calls`] resolved — never against what the call site
//!   spelled. `use Core\Str;` and `Core\Str::format(...)` are one member, and
//!   no userland `Str` is any of them, which is the same rule the four
//!   attribute passes are held to.
//! * **A refusal must be one the runtime would also have made.**
//!   `rule:expressions/preparation-preserves-behaviour` makes preparation
//!   produce an earlier answer and never a different one, so where
//!   a static type admits *any* value the runtime would have accepted, this
//!   pass says nothing: `%d` against a `?int` is left alone, because the
//!   runtime only throws on the `null` and this pass cannot know there is one.
//! * **One row refuses what the runtime accepts, and it is the exception the
//!   bullet above is stated against.** [`Grammar::MetricName`] reads
//!   `rule:observability/metrics-three-members`'s `[a-z][a-z0-9_]*` out of a
//!   written literal, while `nvs_runtime::metrics::Registry` fixes whatever it
//!   is handed — because a metric write may not fail the request that made it,
//!   which is the reading
//!   `rule:observability/past-max-series-a-new-series-is-refused` already gives
//!   a series past the bound. A naming convention enforced with a throw would
//!   be a request lost to a spelling, so the grammar is enforced where it is
//!   free and a name a request computed is accumulated as written.
//! * **A member's own restriction on a well-formed pattern is a column on the
//!   row.** `Core\Time\DateTime::parse` refuses a *zonal* field in a pattern the
//!   grammar reads perfectly well, because its zone is argument 3 rather than
//!   something the pattern names — a rule about the member and not about the
//!   pattern language, so it rides beside the [`Grammar`] rather than
//!   splitting it ([`Restriction`]). The refusal itself is still
//!   `nvs_stdlib::cldr`'s, which is what keeps it the bullet above's kind: the
//!   member makes it too, before it reads a byte of text.
//! * **An argument is addressed by the parameter it fills, never by where it
//!   was written.** The call's [`ArgSlot`] mapping arrives from
//!   [`crate::expr::args::check_args_typed`], which already had to work it out
//!   to type the arguments at all, so `Core\Str::format(template: "%d", $n)`
//!   is read exactly as the positional spelling is
//!   (`rule:core-api/parameters-are-callable-by-name`). A `...` is the one
//!   shape that still says nothing about the *tail*: how many entries an array
//!   hands over is a run-time fact, so the template's own grammar is read and
//!   the count against its arguments is not.
//! * **The operator's half is a pass of its own.** A `Db::open` host literal,
//!   a queue-name literal and a regex literal that needs the backtracking
//!   engine depend on the configuration, not on the program. The body check
//!   records each as an [`OperatorSite`] with no configuration in it, and
//!   [`judge_operator`] decides the sites after the fold, on every file of
//!   every check, a file whose output came from its record included. So a
//!   file's record holds under any `[capabilities]` block and any
//!   `[regex] backtracking`, and `nvs check` and `nvs run` share it.
//!   [`crate::check::check_program_granted`] is how a caller hands the pass a
//!   configuration, and `None` there is "no configuration was read" rather
//!   than an empty grant set: the pass then says nothing about a host at all.
//!   The door is still `nvs_runtime::capability::require`, and the soundness
//!   rule holds either way. Which commands hand one over, and why `nvs run` is
//!   deliberately not one of them, is `nvs-cli`'s `front_end_granted`. The
//!   grants are asked through [`nvs_config::capability::Authority`] as a CLI
//!   run, the widest kind of run, so the check refuses only a host that no run
//!   is granted. Cost: one site per such literal in the file's output and its
//!   record, and one grant lookup per site per check. Nothing runs on the
//!   request path.
//! * **A refusal underlines the offset inside the pattern, where the grammar
//!   that read it says where it was.**
//!   `rule:expressions/intrinsic-constant-arguments` asks for the exact
//!   offset, and a literal's own span cannot give it: that span covers the
//!   quotes and the escapes, so a byte of the *decoded* text has no column until something
//!   maps it back. [`decoded_span`] is that map —
//!   `nvs_syntax::string_lit`'s second cooking mode, run only once a
//!   diagnostic is being built, so an accepted pattern never pays for it. The
//!   bound is which grammars can ask: `nvs_stdlib::format` locates every
//!   placeholder it reads and every refusal it makes
//!   ([`nvs_stdlib::format::Written`]), so a bad `%q` and an argument of the
//!   wrong type each underline the placeholder alone. The selector parser
//!   locates its refusals the same way. The SQL, regex, CLDR and
//!   metric-name validators answer with a message and no position, so their
//!   refusals underline the whole pattern; the message quotes the offending
//!   text, which is what a reader searches for. One *spelling* falls back the
//!   same way for a different reason: a heredoc's flexible-indentation strip
//!   moves every byte off the offset it was written at, so its decoded text
//!   has no column to point at — which spellings can answer is
//!   `nvs_syntax::string_lit`'s own doc.
//!
//! * **What preparation leaves behind reaches the member, as a fact and never
//!   as an object.** Preparation is a channel rather than a store:
//!   [`crate::expr_table::Prepared`] files what a row's grammar answered under
//!   the *call's* span, `nvs-ir` reads it there and hands it over as
//!   `nvs_stdlib::registry::PREPARED_MEMBERS`' argument 0, and the word rides in
//!   the unit's own code — so
//!   `rule:packaging/an-artifact-is-one-immutable-content-addressed-file`'s
//!   artifact carries it with nothing to serialize. The bound is what a word
//!   can be: a compiled automaton belongs to the core that built it, so
//!   `Core\Regex::compile` is handed the **tier** its pattern settled in and
//!   spends the compile itself. Every other row prepares by validating alone —
//!   the answer a parsed CLDR pattern or a bound SQL statement would carry is
//!   built at each call, and joining the roster is what would change that.

use nvs_config::capability::{Authority, Cap, Run};
use nvs_diagnostics::{Diagnostic, SourceFile, Span, code};
use nvs_hir::QName;
use nvs_syntax::ast::{Arg, CallArgs, Expr, ExprKind};

use crate::Env;
use crate::defaults::ConstArg;
use crate::expr::args::argument_filling;
use crate::expr_table::{ArgSlot, FormatPiece, Prepared, PreparedFact};
use crate::ty::{Ty, TypeId};

/// What kind of small program a folded argument is, and therefore which
/// grammar reads it.
///
/// One variant per grammar of the closed list rather than one per row: two
/// members reading CLDR patterns share [`Grammar::DateFormat`], because two
/// grammars for one pattern language is the divergence
/// `rule:expressions/preparation-preserves-behaviour` forbids.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Grammar {
    /// `rule:core-classes/regex-two-tiers`'s pattern syntax, and the engine tier it decides.
    Regex,
    /// The CSS selector subset `Core\Xml\Node::find` and `::findAll` read.
    Selector,
    /// `Core\Uri`'s well-formedness.
    Uri,
    /// `nvs_stdlib::cldr`'s pattern letters.
    DateFormat,
    /// `rule:types/duration`'s `30s`/`1h30m` grammar.
    Duration,
    /// `rule:core-classes/a-time-class-builds-its-own-values`'s ISO 8601
    /// extended form of one time class, read by `nvs_stdlib::time::validate_iso`
    /// alone. A text names a date that exists or it is refused, so
    /// `'2024-02-30'` is a refusal here and a `ParseError` at run time.
    Iso(nvs_stdlib::time::IsoForm),
    /// `Core\Str::format`'s `printf` template, which is the one grammar that
    /// is also checked *against the call's other arguments*.
    Template,
    /// `rule:core-classes/db-parameters`'s placeholder spelling, checked against the *params array*
    /// written beside it — the second grammar read against another argument,
    /// and the only one whose other argument is a single array rather than the
    /// variadic tail. `rule:core-classes/db-compile-time-query-checking` is
    /// what puts it on the closed list; the vendors' SQL itself is not read here
    /// and that rule says why.
    Sql,
    /// A hostname, read against the compiling machine's `db.open` grant —
    /// `rule:core-classes/db-compile-time-query-checking`'s second sentence.
    ///
    /// The odd one out, twice over, and both are deliberate. It is the only
    /// variant whose second half is the *machine's configuration* rather than
    /// the call's other arguments, and the only one that reads nothing about
    /// the text's own shape: a hostname's grammar is not what that rule asks about,
    /// and a host this rejects is one that parses perfectly. It stays a
    /// [`Grammar`] anyway because everything else about the row is the same
    /// question — a written literal at a known address on a closed list of
    /// members, refused only where the runtime would refuse it too — and a
    /// second table beside this one, holding one row, would be the open
    /// extension point the closed list refuses.
    Host,
    /// A queue name, read against the compiling machine's `queue.purge` grant
    /// — `rule:concurrency/queue-deletion-is-explicit-and-bounded`'s grant,
    /// asked before the program runs.
    ///
    /// [`Host`](Self::Host)'s question one capability over, and on this table
    /// for the reason that variant states: what differs between the two is
    /// which grant is walked, not what kind of check it is. The name is
    /// matched exactly, through
    /// [`Capabilities::allows_name`](nvs_config::capability::Capabilities::allows_name),
    /// because a queue name is a flat string the program itself picked and has
    /// no labels for a `*.` to match at.
    QueueName,
    /// A series name, read against
    /// `rule:observability/metrics-three-members`'s `[a-z][a-z0-9_]*`.
    ///
    /// The only variant whose refusal the runtime does not also make, and the
    /// module doc's fourth bullet is where that is argued: a name a request
    /// computed is accumulated as written, because a metric write may not fail
    /// the request that made it. So this reads the text's own shape, like every
    /// variant above [`Host`](Self::Host), and is the one that answers about a
    /// convention rather than about what a member can parse.
    MetricName,
}

/// One row of the closed list: a member, and which of its arguments is the small
/// program.
struct Intrinsic {
    /// The declaring class's fully-qualified name.
    owner: &'static str,
    member: &'static str,
    /// The **parameter** the pattern fills — 0 for a subject that is itself
    /// the pattern, 1 for `Core\Time\DateTime::parse`, whose subject is the text being
    /// parsed (`rule:core-api/shape-rules` R1). A receiver is not a parameter,
    /// so an instance row counts from the first written argument.
    ///
    /// A parameter rather than a position, because a `name:` fills its own
    /// parameter wherever it was written: [`argument_filling`] turns this into
    /// the written argument through the call's own mapping, and for an
    /// all-positional list the two numbers are the same.
    at: usize,
    /// Which field *inside* the argument at [`Self::at`] carries the literal,
    /// or `None` where the argument is itself it.
    ///
    /// `rule:core-api/shape-flattens-at-the-abi`'s merged ABI does not answer this and is not what this addresses:
    /// that flattening is `nvs_ir::lower`'s, and it happens to an argument
    /// already checked. Here the shape is still one written literal, so the
    /// address is a field *name* — `rule:types/anonymous-object` makes [`ExprKind::AnonObject`] the only spelling a shape argument
    /// has, and it carries no shorthand, no spread and no computed key for the
    /// match to fall through.
    ///
    /// A row still names exactly one literal: this addresses a *deeper* one,
    /// never a second. [`addressed`] is where the two cases meet, and every
    /// check below reads the expression it answers with rather than the
    /// argument.
    field: Option<&'static str>,
    /// The member's own refusal over a pattern its grammar reads perfectly
    /// well, or `None` where the grammar is the whole of what it accepts.
    ///
    /// A [`Grammar`] is one language and is shared by every row that reads it;
    /// this is the half that is about the *member*, which is why it is a
    /// second column rather than a second variant. Each value names the
    /// grammar it narrows, so the arm that reads a row's grammar is the one
    /// that applies it.
    restriction: Option<Restriction>,
    grammar: Grammar,
}

/// A member's own rule about a well-formed pattern — [`Intrinsic::restriction`].
#[derive(Clone, Copy, PartialEq, Eq)]
enum Restriction {
    /// `Core\Time\DateTime::parse` names no zone: its zone is argument 3, so a pattern
    /// naming one too would be two answers with no rule to pick between them
    /// (`rule:core-api/shape-rules` R20). Narrows [`Grammar::DateFormat`], and
    /// the refusal is `nvs_stdlib::cldr::validate_civil`'s — the same walk
    /// `Core\Time\DateTime::parse` itself makes before it reads a byte of text, so this
    /// stays a refusal the runtime also makes.
    CivilFields,
    /// `Core\Time\Date::parse` names date letters only: a `Date` has no time
    /// of day and no zone to keep a read one in. Narrows
    /// [`Grammar::DateFormat`], and the refusal is
    /// `nvs_stdlib::cldr::validate_date`'s, the walk the member makes too.
    DateFields,
}

/// `rule:expressions/intrinsic-list-is-closed`'s
/// table, and the whole of it. Nothing outside this constant is an intrinsic,
/// and nothing adds to it at run time.
const INTRINSICS: &[Intrinsic] = &[
    Intrinsic {
        owner: r"Core\Regex",
        member: "compile",
        at: 0,
        field: None,
        restriction: None,
        grammar: Grammar::Regex,
    },
    Intrinsic {
        owner: r"Core\Xml\Node",
        member: "find",
        at: 0,
        field: None,
        restriction: None,
        grammar: Grammar::Selector,
    },
    Intrinsic {
        owner: r"Core\Xml\Node",
        member: "findAll",
        at: 0,
        field: None,
        restriction: None,
        grammar: Grammar::Selector,
    },
    Intrinsic {
        owner: r"Core\Uri",
        member: "parse",
        at: 0,
        field: None,
        restriction: None,
        grammar: Grammar::Uri,
    },
    // `rule:security/outbound-url-is-a-sink`'s URL written as a string literal. Every member below
    // reaches `nvs_stdlib::http`'s `judged_host`, which refuses both of what
    // `Grammar::Uri` refuses — a text that is not a URI reference and a port
    // past `65535` — so a refusal here is one the call would have thrown.
    Intrinsic {
        owner: r"Core\Http\Client",
        member: "get",
        at: 0,
        field: None,
        restriction: None,
        grammar: Grammar::Uri,
    },
    Intrinsic {
        owner: r"Core\Http\Client",
        member: "post",
        at: 0,
        field: None,
        restriction: None,
        grammar: Grammar::Uri,
    },
    Intrinsic {
        owner: r"Core\Http\Client",
        member: "put",
        at: 0,
        field: None,
        restriction: None,
        grammar: Grammar::Uri,
    },
    Intrinsic {
        owner: r"Core\Http\Client",
        member: "patch",
        at: 0,
        field: None,
        restriction: None,
        grammar: Grammar::Uri,
    },
    Intrinsic {
        owner: r"Core\Http\Client",
        member: "delete",
        at: 0,
        field: None,
        restriction: None,
        grammar: Grammar::Uri,
    },
    Intrinsic {
        owner: r"Core\Http\Client",
        member: "head",
        at: 0,
        field: None,
        restriction: None,
        grammar: Grammar::Uri,
    },
    Intrinsic {
        owner: r"Core\Http\Client",
        member: "request",
        at: 1,
        field: None,
        restriction: None,
        grammar: Grammar::Uri,
    },
    Intrinsic {
        owner: r"Core\Http\Client",
        member: "openStream",
        at: 1,
        field: None,
        restriction: None,
        grammar: Grammar::Uri,
    },
    Intrinsic {
        owner: r"Core\Http\Client",
        member: "openSocket",
        at: 0,
        field: None,
        restriction: None,
        grammar: Grammar::Uri,
    },
    Intrinsic {
        owner: r"Core\Http",
        member: "allowUrl",
        at: 0,
        field: None,
        restriction: None,
        grammar: Grammar::Uri,
    },
    Intrinsic {
        owner: r"Core\Time\DateTime",
        member: "format",
        at: 0,
        field: None,
        restriction: None,
        grammar: Grammar::DateFormat,
    },
    Intrinsic {
        owner: r"Core\Time\DateTime",
        member: "parse",
        at: 1,
        field: None,
        restriction: Some(Restriction::CivilFields),
        grammar: Grammar::DateFormat,
    },
    Intrinsic {
        owner: r"Core\Time\Date",
        member: "parse",
        at: 1,
        field: None,
        restriction: Some(Restriction::DateFields),
        grammar: Grammar::DateFormat,
    },
    // One row per `fromIso`, each reading its class's one form with the parser
    // the member itself reads it with, `nvs_stdlib::time::validate_iso`.
    Intrinsic {
        owner: r"Core\Time\Instant",
        member: "fromIso",
        at: 0,
        field: None,
        restriction: None,
        grammar: Grammar::Iso(nvs_stdlib::time::IsoForm::Instant),
    },
    Intrinsic {
        owner: r"Core\Time\Date",
        member: "fromIso",
        at: 0,
        field: None,
        restriction: None,
        grammar: Grammar::Iso(nvs_stdlib::time::IsoForm::Date),
    },
    Intrinsic {
        owner: r"Core\Time\TimeOfDay",
        member: "fromIso",
        at: 0,
        field: None,
        restriction: None,
        grammar: Grammar::Iso(nvs_stdlib::time::IsoForm::TimeOfDay),
    },
    Intrinsic {
        owner: r"Core\Time\DateTime",
        member: "fromIso",
        at: 0,
        field: None,
        restriction: None,
        grammar: Grammar::Iso(nvs_stdlib::time::IsoForm::DateTime),
    },
    Intrinsic {
        owner: r"Core\Time\Duration",
        member: "parse",
        at: 0,
        field: None,
        restriction: None,
        grammar: Grammar::Duration,
    },
    Intrinsic {
        owner: r"Core\Str",
        member: "format",
        at: 0,
        field: None,
        restriction: None,
        grammar: Grammar::Template,
    },
    // `rule:core-classes/db-compile-time-query-checking`'s members, on both
    // classes that declare them: `rule:core-classes/db-transactions`'s
    // `Core\Db\Transaction` forwards the interface to its connection, so the
    // same statement written inside a transaction is the same check. The rows
    // are nominal against the *declaring* class, so the receiver is not counted
    // and `at: 0` is the `sql` parameter on every one of them.
    //
    // `executeMany` is deliberately absent: its second argument is `sets`, a
    // list of parameter *sets* rather than one, so the count this pass makes is
    // not the count that member binds.
    Intrinsic {
        owner: r"Core\Db\Connection",
        member: "query",
        at: 0,
        field: None,
        restriction: None,
        grammar: Grammar::Sql,
    },
    Intrinsic {
        owner: r"Core\Db\Connection",
        member: "queryAs",
        at: 0,
        field: None,
        restriction: None,
        grammar: Grammar::Sql,
    },
    Intrinsic {
        owner: r"Core\Db\Connection",
        member: "execute",
        at: 0,
        field: None,
        restriction: None,
        grammar: Grammar::Sql,
    },
    // `queryEach` binds the same one statement `query` does —
    // `rule:core-classes/db-statement-members` gives them one signature and one
    // binding rule, and where the rows are when the member
    // answers is nothing this pass can see. `queryEachAs` is that member at a
    // written type, and what a row becomes is not a binding either.
    Intrinsic {
        owner: r"Core\Db\Connection",
        member: "queryEach",
        at: 0,
        field: None,
        restriction: None,
        grammar: Grammar::Sql,
    },
    Intrinsic {
        owner: r"Core\Db\Connection",
        member: "queryEachAs",
        at: 0,
        field: None,
        restriction: None,
        grammar: Grammar::Sql,
    },
    Intrinsic {
        owner: r"Core\Db\Transaction",
        member: "query",
        at: 0,
        field: None,
        restriction: None,
        grammar: Grammar::Sql,
    },
    Intrinsic {
        owner: r"Core\Db\Transaction",
        member: "queryAs",
        at: 0,
        field: None,
        restriction: None,
        grammar: Grammar::Sql,
    },
    Intrinsic {
        owner: r"Core\Db\Transaction",
        member: "execute",
        at: 0,
        field: None,
        restriction: None,
        grammar: Grammar::Sql,
    },
    Intrinsic {
        owner: r"Core\Db\Transaction",
        member: "queryEach",
        at: 0,
        field: None,
        restriction: None,
        grammar: Grammar::Sql,
    },
    Intrinsic {
        owner: r"Core\Db\Transaction",
        member: "queryEachAs",
        at: 0,
        field: None,
        restriction: None,
        grammar: Grammar::Sql,
    },
    // `rule:core-classes/db-compile-time-query-checking`'s second sentence, and
    // the only row that addresses a field: `Core\Db` writes the host inside the
    // `Db\Settings` shape, so `at` names the shape and `field` names the key.
    // `connect` has no row beside it on purpose — its endpoint is the one an
    // operator wrote into root-owned configuration, which
    // `rule:core-classes/db-capabilities` pre-approves, and there is no
    // program-supplied host to read.
    Intrinsic {
        owner: r"Core\Db",
        member: "open",
        at: 0,
        field: Some("host"),
        restriction: None,
        grammar: Grammar::Host,
    },
    // `rule:concurrency/queue-deletion-is-explicit-and-bounded`'s written queue
    // name. `purge`'s subject is the queue itself (`rule:core-api/shape-rules`
    // R1), so `at: 0` addresses the argument rather than a field inside a
    // shape. `delete` has no row beside it, and cannot have one: its queue
    // arrives inside a `Queue\Id` at run time, so there is no written name for
    // this pass to read and the door is the only place its grant is asked
    // about.
    Intrinsic {
        owner: r"Core\Queue",
        member: "purge",
        at: 0,
        field: None,
        restriction: None,
        grammar: Grammar::QueueName,
    },
    // `rule:observability/metrics-three-members`'s series name, on all three
    // verbs: the grammar belongs to the series rather than to the verb it was
    // first written with, so reading it on one member and not the others would
    // make one name a compile error in one call and fine in the next.
    //
    // `at: 0` on every row, because `at` names a parameter the **call site**
    // filled and the constant `nvs_stdlib::registry::SOURCE_MEMBERS` splices in
    // front of the name is `nvs-ir`'s, added long after this pass has run.
    Intrinsic {
        owner: r"Core\Metrics",
        member: "increment",
        at: 0,
        field: None,
        restriction: None,
        grammar: Grammar::MetricName,
    },
    Intrinsic {
        owner: r"Core\Metrics",
        member: "observe",
        at: 0,
        field: None,
        restriction: None,
        grammar: Grammar::MetricName,
    },
    Intrinsic {
        owner: r"Core\Metrics",
        member: "setGauge",
        at: 0,
        field: None,
        restriction: None,
        grammar: Grammar::MetricName,
    },
];

/// The closed list's row for a resolved target, or `None` for the overwhelming majority of
/// calls — the nominal test [`crate::links::is_link`] makes, answered with the
/// row rather than with a `bool` because every caller needs the row next.
fn row(owner: &QName, member: &str) -> Option<&'static Intrinsic> {
    let owner = owner.as_str();
    INTRINSICS
        .iter()
        .find(|row| row.owner == owner && row.member == member)
}

/// Reads an intrinsic's literal argument, where the call has one — the hook
/// both call sites in [`crate::expr::calls`] reach after the target has
/// resolved and the arguments have been typed.
///
/// `arg_types` is indexed by *written* argument, so an instance call's
/// receiver is not in it and neither is a default the site did not write.
/// Reports nothing at all for a call whose argument does not fold, which is
/// `rule:expressions/intrinsic-constant-arguments`: nothing is refused for
/// being dynamic.
///
/// `call_span` is the whole call's, and it is the address anything *prepared*
/// is filed under — [`crate::expr_table::Prepared`] says why that rather than
/// the literal's own span, which every refusal below still underlines.
pub(crate) fn check_call(
    owner: &QName,
    member: &str,
    call_span: Span,
    args: &CallArgs,
    arg_types: &[TypeId],
    slots: &[ArgSlot],
    env: &mut Env<'_>,
) {
    let Some(row) = row(owner, member) else {
        return;
    };
    let CallArgs::List(list) = args else {
        return;
    };
    let Some(arg) = argument_filling(row.at, list, slots) else {
        // Nothing fills the row's parameter: a call too short to have written
        // it, which is the arity check's refusal and already made, or a `...`
        // hiding it among a subject's entries.
        return;
    };
    let Some(pattern) = addressed(row, &arg.value, env.src) else {
        return;
    };
    let span = pattern.span;
    let Some(ConstArg::Str(text)) = folded_str(pattern, env) else {
        return;
    };
    match row.grammar {
        Grammar::Template => {
            let tail = tail_types(row, list, arg_types, slots);
            let lowered = check_template(&text, pattern, tail.as_deref(), env);
            // The pieces name arguments by their place in the written list,
            // so a call with a named argument stays a call.
            if let Some(pieces) = lowered
                && list.iter().all(|arg| arg.name.is_none() && !arg.spread)
            {
                env.exprs.record_format(
                    call_span,
                    pieces
                        .into_iter()
                        .map(|piece| match piece {
                            FormatPiece::Argument(index) => {
                                FormatPiece::Argument(row.at + 1 + index)
                            }
                            FormatPiece::Integer { argument, kind } => FormatPiece::Integer {
                                argument: row.at + 1 + argument,
                                kind,
                            },
                            FormatPiece::Converted { argument, spec } => FormatPiece::Converted {
                                argument: row.at + 1 + argument,
                                spec,
                            },
                            FormatPiece::Rendered { argument, spec } => FormatPiece::Rendered {
                                argument: row.at + 1 + argument,
                                spec,
                            },
                            text @ FormatPiece::Text(_) => text,
                        })
                        .collect(),
                );
            }
        }
        Grammar::Sql => check_sql(&text, span, row, list, slots, env),
        // Both CLDR rows read the same pattern language through the same
        // `compile`, which is why they share one variant: the two members
        // differ only in what they do with the pieces afterwards, and a row's
        // `restriction` is where that difference is written down. One walk
        // answers both questions, so a pattern that is malformed *and* zonal
        // reports what the first call would have thrown.
        Grammar::DateFormat => {
            let refused = match row.restriction {
                Some(Restriction::CivilFields) => nvs_stdlib::cldr::validate_civil(&text),
                Some(Restriction::DateFields) => nvs_stdlib::cldr::validate_date(&text),
                None => nvs_stdlib::cldr::validate(&text),
            };
            match refused {
                // What crosses is that the pattern was *written*, which is the
                // whole of what the member can use: the compiled pieces belong
                // to the core that builds them, and `nvs_stdlib::cldr` owns why
                // a pattern the program assembled is compiled at the call.
                Ok(()) => {
                    if nvs_stdlib::cldr::week_year_without_week(&text) {
                        report_week_year(span, env);
                    }
                    env.exprs.record_prepared(
                        call_span,
                        Prepared {
                            literal: span,
                            fact: PreparedFact::CldrPattern,
                        },
                    );
                }
                Err(message) => report_malformed(span, &message, env),
            }
        }
        // `rule:core-classes/regex-compile-time-tiering`'s compile-time fact, both halves of it: the pattern is
        // offered to the same two engines the first call would have offered it
        // to, and the tier it landed in is written down where `nvs-ir` reads
        // it back. The tier is settleable here for the reason
        // `nvs_stdlib::regex::Tier` states — it is a property of the pattern
        // text, decided by which engine's parser refused a construct, so a
        // checking run and a request cannot disagree about it.
        // The tier is also what `[regex] backtracking` judges: under `warn` a
        // backtracking literal is reported and still prepared, and under `deny`
        // it does not compile.
        Grammar::Regex => match nvs_stdlib::regex::validate(&text) {
            Ok(tier) => {
                if tier == nvs_stdlib::regex::Tier::Backtracking {
                    env.operator_sites.push(OperatorSite {
                        span,
                        kind: OperatorKind::Backtracking,
                    });
                }
                env.exprs.record_prepared(
                    call_span,
                    Prepared {
                        literal: span,
                        fact: PreparedFact::RegexTier(tier),
                    },
                );
            }
            Err(message) => report_malformed(span, &message, env),
        },
        // The parser the call itself runs, so it refuses exactly what the call
        // would have thrown for. Nothing is prepared: a selector parses in one
        // pass over a short text, and the call does it again.
        Grammar::Selector => {
            if let Err(why) = nvs_stdlib::validate_selector(&text) {
                let at = decoded_span(pattern, why.written, env).unwrap_or(span);
                report_malformed(at, &why.message, env);
            }
        }
        // Both of `Core\Uri::parse`'s throwing steps, which is the rule its
        // own `tryParse` is written around: a validator that agrees with the
        // parser about only one of them is the divergence that member exists
        // to prevent.
        Grammar::Uri => {
            if let Err(message) = nvs_stdlib::uri::validate(&text) {
                report_malformed(span, &message, env);
            }
        }
        // `rule:types/duration`'s three places that must agree already share one parser,
        // and it lives in `nvs-syntax` because the lexer is one of the three.
        // So this arm reaches no validator of its own: the function below is
        // the same call `nvs_core_time_duration_parse` makes and the same one
        // the lexer makes for a `1h30m` literal, which is why a folded
        // `Core\Time\Duration::parse("1h30m")` cannot disagree with either.
        Grammar::Duration => {
            if let Err(err) = nvs_syntax::duration::parse(&text) {
                report_malformed(span, &err.message(), env);
            }
        }
        // The member reads the text with the same function, so a literal this
        // accepts is one the call reads, and a refusal is the `ParseError` the
        // call would have thrown. A `DateTime` text with no `[Zone]` needs
        // `$zone`, so the call is refused only where nothing fills it: a
        // written `null` there, or a `...` that may fill it, is the run
        // time's refusal alone.
        Grammar::Iso(nvs_stdlib::time::IsoForm::DateTime) => {
            let zone_given = argument_filling(row.at + 1, list, slots).is_some()
                || list.iter().any(|arg| arg.spread);
            if let Err(message) = nvs_stdlib::time::validate_datetime_iso(&text, zone_given) {
                report_malformed(span, &message, env);
            }
        }
        Grammar::Iso(form) => {
            if let Err(message) = nvs_stdlib::time::validate_iso(form, &text) {
                report_malformed(span, &message, env);
            }
        }
        // The verdict reads the operator's grants, so it is the pass's
        // ([`judge_operator`]), and the record keeps the literal alone.
        Grammar::Host => env.operator_sites.push(OperatorSite {
            span,
            kind: OperatorKind::Host(text),
        }),
        Grammar::QueueName => env.operator_sites.push(OperatorSite {
            span,
            kind: OperatorKind::QueueName(text),
        }),
        // The one arm whose refusal the runtime does not repeat, for the reason
        // [`Grammar::MetricName`] gives. The grammar itself is
        // `nvs_stdlib::metrics`', so the checker and the reference card cannot
        // come to spell it differently.
        Grammar::MetricName => {
            if let Err(message) = nvs_stdlib::metrics::validate_name(&text) {
                report_metric_name(span, &message, env);
            }
        }
    }
}

/// A query written as a string literal, and the params array literal written beside it — `rule:core-classes/db-compile-time-query-checking`'s four clauses: an unterminated
/// string literal, a refused second statement, placeholder count and
/// positional-vs-named consistency.
///
/// The halves are two codes because they are two kinds of mistake. An
/// unterminated region and a second statement are texts this member cannot send
/// whatever it is handed, and they are read off the literal alone — so they are
/// asked before the params array is looked at and answered however unreadable
/// it turns out to be. The other two are a pairing that could have been written
/// to agree.
///
/// The refusal is `nvs_stdlib::db`'s, which runs the rewriter the request
/// itself would have run; `check_written_query`'s doc owns why it is the
/// rewriter rather than a second reader, and why a refusal has to hold on all
/// four dialects.
///
/// **The params array is read for its shape and never for its values.** Every
/// element stands in as one bound slot, including a `Core\Db::inList(…)`:
/// `rule:core-classes/db-parameters`'s expansion changes how many *markers* an
/// element renders to and never how many slots the call binds, which is the
/// only number either check counts. An array this pass cannot read whole — a
/// spread, a variable, keyed and unkeyed elements mixed — is not read at all,
/// because nothing is refused for being dynamic.
fn check_sql(
    text: &str,
    span: nvs_diagnostics::Span,
    row: &Intrinsic,
    list: &[Arg],
    slots: &[ArgSlot],
    env: &mut Env<'_>,
) {
    // The literal's own regions first: a string literal or a comment the text
    // never leaves makes every byte after it read as being inside it, so the
    // statement count below and the placeholder count under that are both read
    // off a scan that has already gone astray.
    if let Err(message) = nvs_stdlib::db::check_closed_regions(text) {
        report_malformed(span, &message, env);
        return;
    }
    // The one-statement count next, because it too is a fact about the literal
    // alone and holds however unreadable the params array beside it turns out
    // to be.
    if let Err(message) = nvs_stdlib::db::check_single_statement(text) {
        report_malformed(span, &message, env);
        return;
    }
    let Some(params) = argument_filling(row.at + 1, list, slots) else {
        // A missing argument is the arity check's refusal, already made.
        return;
    };
    let ExprKind::ArrayLiteral(items) = &params.value.unparenthesized().kind else {
        return;
    };
    if items.iter().any(|item| item.spread || item.by_ref) {
        return;
    }
    let keyed = items.iter().filter(|item| item.key.is_some()).count();
    let refused = if keyed == 0 {
        nvs_stdlib::db::check_written_query(
            text,
            nvs_stdlib::db::WrittenQueryParams::Positional(items.len()),
        )
    } else if keyed == items.len() {
        let mut names = Vec::with_capacity(items.len());
        for item in items {
            let Some(key) = item.key.as_ref() else {
                return;
            };
            let Some(ConstArg::Str(name)) = folded_str(key, env) else {
                return;
            };
            names.push(name);
        }
        let keys: Vec<&str> = names.iter().map(String::as_str).collect();
        nvs_stdlib::db::check_written_query(text, nvs_stdlib::db::WrittenQueryParams::Named(&keys))
    } else {
        // Both placeholder spellings in one array. The array is neither list-keyed nor
        // string-keyed, and the `LogicError` for that is raised where the array
        // is rather than against the query.
        return;
    };
    if let Err(message) = refused {
        report_query(span, &message, env);
    }
}

/// The types the variadic tail behind `row.at` binds, in the order it binds
/// them: the values `Core\Str::format`'s template reads.
///
/// `None` where a `...` fills that tail, which is the one shape whose count is
/// a run-time fact — and the only one, because a `name:` never reaches a
/// variadic tail (`crate::expr::args::map_arguments`' rule 2) and a positional
/// argument cannot follow one.
fn tail_types(
    row: &Intrinsic,
    list: &[Arg],
    arg_types: &[TypeId],
    slots: &[ArgSlot],
) -> Option<Vec<TypeId>> {
    if slots.len() != list.len() {
        // No mapping, so the call is the all-positional one `argument_filling`
        // already read positionally: the tail is what follows the template.
        return Some(arg_types.iter().skip(row.at + 1).copied().collect());
    }
    let mut tail = Vec::new();
    for (&slot, &ty) in slots.iter().zip(arg_types) {
        match slot {
            ArgSlot::Param(index) if index > row.at => tail.push(ty),
            ArgSlot::Param(_) => {}
            ArgSlot::Spread(_) | ArgSlot::Unresolved => return None,
        }
    }
    Some(tail)
}

/// `Core\Str::format`'s template, against the values the tail behind it binds.
///
/// Three refusals, and they are `nvs_stdlib::format`'s own three: a
/// placeholder the grammar cannot read, an argument the template asks for and
/// the call did not give, and an argument no placeholder consumes. The fourth
/// — a value with no reading for its conversion — is the one this pass makes
/// *narrower* than the runtime does, per the module docs' third bullet.
///
/// Returns the pieces `nvs-ir` lowers the call to, with argument indices
/// counted from the first value after the template, when the template passes
/// every check: [`format_pieces`] where it accepts them, and
/// [`rendered_pieces`] for every other template. `None` keeps the call.
fn check_template(
    text: &str,
    pattern: &Expr,
    values: Option<&[TypeId]>,
    env: &mut Env<'_>,
) -> Option<Vec<FormatPiece>> {
    let span = pattern.span;
    let placeholders = match nvs_stdlib::format::placeholders(text) {
        Ok(placeholders) => placeholders,
        Err(why) => {
            let at = decoded_span(pattern, why.written, env).unwrap_or(span);
            report_malformed(at, &why.message, env);
            return None;
        }
    };
    // The template's own grammar is read however the arguments were written;
    // the three refusals below are each a count against them, and a `...`
    // hands over entries whose count is a run-time fact.
    let values = values?;
    let given = values.len();
    let mut read = vec![false; given];
    for placeholder in &placeholders {
        let Some(seen) = read.get_mut(placeholder.index) else {
            let at = decoded_span(pattern, placeholder.written, env).unwrap_or(span);
            report_mismatch(
                at,
                &nvs_stdlib::format::reads_missing(placeholder.index, given),
                "the template reads further than the arguments go",
                env,
            );
            return None;
        };
        *seen = true;
    }
    if let Some(unused) = read.iter().position(|seen| !seen) {
        report_mismatch(
            span,
            &nvs_stdlib::format::never_read(unused),
            "an argument no placeholder in this template reads",
            env,
        );
        return None;
    }
    for placeholder in &placeholders {
        let ty = values[placeholder.index];
        if reads_number(placeholder.conversion) && !may_be_number(ty, env) {
            let described = env.interner.describe(ty);
            let conversion = placeholder.conversion;
            let at = decoded_span(pattern, placeholder.written, env).unwrap_or(span);
            report_mismatch(
                at,
                &format!(
                    "`%{conversion}` reads a number, and argument {} is a `{described}`",
                    placeholder.index + 1
                ),
                "this template and these arguments do not fit",
                env,
            );
            return None;
        }
    }
    format_pieces(text, &placeholders, values, env).or_else(|| rendered_pieces(text, &placeholders))
}

/// A checked template as text and [`FormatPiece::Rendered`] pieces, for a
/// template [`format_pieces`] does not accept: an argument number, a float
/// conversion, or a value whose conversion may throw.
///
/// `nvs-ir` evaluates every argument first, in written order, and then
/// renders the placeholders in written order, which is what the member does.
/// So a later argument's side effects happen before an earlier placeholder
/// throws, and the first placeholder that cannot render throws the member's
/// own message. An argument number is removed from each placeholder, because
/// the piece names its argument itself. `None` for an empty template, which
/// stays a call.
fn rendered_pieces(
    text: &str,
    placeholders: &[nvs_stdlib::format::Placeholder],
) -> Option<Vec<FormatPiece>> {
    let mut pieces = Vec::with_capacity(placeholders.len() * 2 + 1);
    let mut from = 0;
    for placeholder in placeholders {
        let between = &text[from..placeholder.written.at];
        if !between.is_empty() {
            pieces.push(FormatPiece::Text(between.replace("%%", "%")));
        }
        let spec = &text[placeholder.written.at..placeholder.written.at + placeholder.written.len];
        pieces.push(FormatPiece::Rendered {
            argument: placeholder.index,
            spec: without_argument_number(spec),
        });
        from = placeholder.written.at + placeholder.written.len;
    }
    if from < text.len() {
        pieces.push(FormatPiece::Text(text[from..].replace("%%", "%")));
    }
    (!pieces.is_empty()).then_some(pieces)
}

/// `spec` with the `1$` of an argument number removed, so `%2$-5s` is
/// `%-5s`. The number is the digits right after the `%`, so a `$` used as a
/// padding character, as in `%'$5d`, stays.
fn without_argument_number(spec: &str) -> String {
    let after = &spec[1..];
    let digits = after.bytes().take_while(u8::is_ascii_digit).count();
    match after[digits..].strip_prefix('$') {
        Some(rest) if digits > 0 => format!("%{rest}"),
        _ => spec.to_owned(),
    }
}

/// A checked template as text and argument pieces, or `None` when the
/// member's own rendering could differ from a concatenation.
///
/// Every placeholder must read the next argument, with no argument number, so
/// each argument is read once, in written order. A plain `%d` over an `int`
/// and a plain `%s` over an `int` or a non-secret `string` are an
/// [`FormatPiece::Argument`], the types interpolation converts to the same
/// text. Any other placeholder [`converts_without_throwing`] accepts is a
/// [`FormatPiece::Integer`] over an `int` or a `uint`, and a
/// [`FormatPiece::Converted`] over a `string`. Between two placeholders the
/// only `%` left is a `%%`.
fn format_pieces(
    text: &str,
    placeholders: &[nvs_stdlib::format::Placeholder],
    values: &[TypeId],
    env: &Env<'_>,
) -> Option<Vec<FormatPiece>> {
    let mut pieces = Vec::with_capacity(placeholders.len() * 2 + 1);
    let mut from = 0;
    for (position, placeholder) in placeholders.iter().enumerate() {
        let ty = env.interner.get(values[position]);
        let fits = matches!(
            (placeholder.conversion, ty),
            ('d' | 's', Ty::Int) | ('s', Ty::String | Ty::TaintedString)
        );
        let spec = &text[placeholder.written.at..placeholder.written.at + placeholder.written.len];
        let piece = if placeholder.plain && fits {
            FormatPiece::Argument(position)
        } else if !spec.contains('$') && converts_without_throwing(spec, placeholder.conversion, ty)
        {
            let integer = match ty {
                Ty::Int => nvs_stdlib::format::integer_part(spec, false),
                Ty::Uint => nvs_stdlib::format::integer_part(spec, true),
                _ => None,
            };
            match integer {
                Some(kind) => FormatPiece::Integer {
                    argument: position,
                    kind,
                },
                None => FormatPiece::Converted {
                    argument: position,
                    spec: spec.to_owned(),
                },
            }
        } else {
            return None;
        };
        if placeholder.index != position {
            return None;
        }
        let between = &text[from..placeholder.written.at];
        if !between.is_empty() {
            pieces.push(FormatPiece::Text(between.replace("%%", "%")));
        }
        pieces.push(piece);
        from = placeholder.written.at + placeholder.written.len;
    }
    if from < text.len() {
        pieces.push(FormatPiece::Text(text[from..].replace("%%", "%")));
    }
    (!pieces.is_empty()).then_some(pieces)
}

/// Whether `nvs_stdlib::format` renders the placeholder `spec` over a value of
/// `ty` without throwing.
///
/// An integer conversion reads every `int` and `uint`, and `%s` reads those
/// and every `string`. A width or precision of at most four digits keeps the
/// padding far below any memory limit a request can reach.
fn converts_without_throwing(spec: &str, conversion: char, ty: &Ty) -> bool {
    let reads = match conversion {
        'd' | 'u' | 'x' | 'X' | 'o' | 'b' => matches!(ty, Ty::Int | Ty::Uint),
        's' => matches!(ty, Ty::Int | Ty::Uint | Ty::String | Ty::TaintedString),
        _ => false,
    };
    let longest_number = spec
        .split(|c: char| !c.is_ascii_digit())
        .map(str::len)
        .max()
        .unwrap_or(0);
    reads && longest_number <= 4
}

/// Whether a conversion needs a number rather than anything renderable — every
/// one but `%s`, which is `nvs_runtime::value_to_string`'s own question and is
/// left to it.
const fn reads_number(conversion: char) -> bool {
    !matches!(conversion, 's')
}

/// Whether *some* value of this static type is one the runtime's own reader
/// would accept for a numeric conversion — `nvs_stdlib::format`'s `integer`
/// and `floating` rows, read as a question about a type.
///
/// The direction matters and is the soundness rule
/// (`rule:expressions/preparation-preserves-behaviour`): this answers `true`
/// whenever a refusal would be a guess, so `?int`, `mixed` and a type variable
/// all pass and only a type with no numeric reading at all is refused.
fn may_be_number(ty: TypeId, env: &Env<'_>) -> bool {
    match env.interner.get(ty) {
        Ty::Int
        | Ty::Uint
        | Ty::Float
        | Ty::Decimal
        | Ty::Bool
        | Ty::True
        | Ty::False
        | Ty::SingleValueInt(_) => true,
        // `rule:types/conversion`'s one unchecked position, and the two shapes standing
        // for a type this call site does not name: nothing is knowable here,
        // so nothing is refused.
        Ty::Mixed | Ty::Error | Ty::TypeVar(_) | Ty::Never => true,
        Ty::Union(members) => members.iter().any(|member| may_be_number(*member, env)),
        _ => false,
    }
}

/// The exact offset `rule:expressions/intrinsic-constant-arguments` asks for:
/// the span of a range of the pattern's *decoded* text,
/// for a refusal that knows where inside the pattern it is pointing.
///
/// The map from decoded bytes back to columns is
/// `nvs_syntax::string_lit`'s second cooking mode, run here and only here —
/// **a diagnostic is already being emitted by the time this is called**, so
/// the pass that accepts a pattern never builds one. What it holds while it is
/// alive is that module's own docs.
///
/// `None` is every case where an offset is not knowable, and the caller
/// underlines the whole pattern instead: a pattern the fold assembled out of
/// more than one literal, which has no single written text to point into, and
/// the spellings whose decoded bytes have no source offsets at all.
fn decoded_span(
    pattern: &Expr,
    written: nvs_stdlib::format::Written,
    env: &Env<'_>,
) -> Option<nvs_diagnostics::Span> {
    let ExprKind::Str(literal) = pattern.unparenthesized().kind else {
        return None;
    };
    let (_, positions) = crate::string_lit::cook_string_literal_positions(env.src, literal);
    crate::string_lit::decoded_range_span(literal, &positions, written.at, written.len)
}

/// A literal whose verdict reads the operator's configuration: a host, a queue
/// name, or a regex pattern that needs the backtracking engine. The body check
/// records it with no configuration in it, and [`judge_operator`] decides it
/// on every check.
///
/// Memory: one site per such literal, with its text, in the file's output and
/// its record, per program and per literal.
#[derive(Clone, Debug)]
pub(crate) struct OperatorSite {
    span: Span,
    kind: OperatorKind,
}

/// What an [`OperatorSite`] is, with what the pass reads of it.
#[derive(Clone, Debug)]
pub(crate) enum OperatorKind {
    /// A `Db::open` host, checked against `db.open`.
    Host(String),
    /// A queue name, checked against `queue.purge`.
    QueueName(String),
    /// A regex pattern only the backtracking engine accepts.
    Backtracking,
}

crate::record::codec_struct!(OperatorSite { span, kind });
crate::record::codec_enum!(OperatorKind {
    0 => Host(text),
    1 => QueueName(text),
    2 => Backtracking,
});

/// The operator pass: decides every site of one file's check under the
/// operator's `[capabilities]` `grants` and the policy `backtracking`.
///
/// `grants` is `None` where the caller read no configuration, and then a host
/// or a queue name is left to the door. `nvs run` passes `None` on purpose
/// (`nvs-cli`'s `front_end_granted`). The rule for anything added here: a
/// grant may only move a refusal `nvs_runtime::capability::require` would also
/// make *earlier*, never make one it would not. So the pass reads the grants
/// through the same list walk the door does, and a scope it cannot resolve
/// statically is left to the door. It runs after the fold on every file of
/// every check, a file whose output came from its record included. Cost: one
/// grant lookup per site per check. Nothing runs on the request path.
pub(crate) fn judge_operator(
    sites: &[OperatorSite],
    grants: Option<&nvs_config::tree::Capabilities>,
    backtracking: nvs_config::regex::Backtracking,
    diags: &mut nvs_diagnostics::Diagnostics,
) {
    for site in sites {
        match &site.kind {
            OperatorKind::Host(host) => {
                if let Some(grants) = grants
                    && !Authority::new(Some(grants), Run::cli(None)).allows_host(Cap::DbOpen, host)
                {
                    report_ungranted(site.span, host, diags);
                }
            }
            OperatorKind::QueueName(queue) => {
                if let Some(grants) = grants
                    && !Authority::new(Some(grants), Run::cli(None))
                        .allows_name(Cap::QueuePurge, queue)
                {
                    report_ungranted_queue(site.span, queue, diags);
                }
            }
            OperatorKind::Backtracking => report_backtracking(site.span, backtracking, diags),
        }
    }
}

/// Validation: a malformed constant, reported where it was written.
fn report_malformed(span: nvs_diagnostics::Span, message: &str, env: &mut Env<'_>) {
    let stated = message
        .strip_prefix("Core\\Str::format(): ")
        .unwrap_or(message);
    env.diags.report(
        Diagnostic::error(
            code::E_INTRINSIC_LITERAL_MALFORMED,
            format!("this text is not valid for this function: {stated}"),
        )
        .with_primary(span, "read while compiling, because it is a constant")
        .with_help(
            "a string written directly in the code is checked while compiling, with the same \
             parser the program uses when it runs. The first call would throw this error. A \
             computed string is checked when the program runs",
        ),
    );
}

/// A written date pattern with the week-based year `Y` and no week `w`, which
/// is almost always a typo for `y`. A warning, because the pattern is valid and
/// a program may mean it.
fn report_week_year(span: nvs_diagnostics::Span, env: &mut Env<'_>) {
    env.diags.report(
        Diagnostic::warning(
            code::W_WEEK_YEAR_WITHOUT_WEEK,
            "this pattern has `Y`, the year of the ISO week, and no week number `w`",
        )
        .with_primary(span, "`Y` is not always the calendar year")
        .with_help(
            "write `y` for the calendar year, as in `yyyy-MM-dd`. On 2024-12-30, `YYYY` \
             writes 2025",
        ),
    );
}

/// A pattern literal only the backtracking engine accepts, reported as
/// `[regex] backtracking` says (`rule:core-classes/regex-compile-time-tiering`):
/// nothing under `allow`, `W1029` under `warn` and `E0893` under `deny`. The
/// whole literal is underlined, because the engine's parser names no offset for
/// the construct that needs it.
fn report_backtracking(
    span: nvs_diagnostics::Span,
    backtracking: nvs_config::regex::Backtracking,
    diags: &mut nvs_diagnostics::Diagnostics,
) {
    use nvs_config::regex::Backtracking;

    const NEEDS: &str = "This pattern needs the backtracking regex engine.";
    let diagnostic = match backtracking {
        Backtracking::Allow => return,
        Backtracking::Warn => Diagnostic::warning(
            code::W_REGEX_BACKTRACKING,
            format!("{NEEDS} `[regex] backtracking` is `warn` in `nvs.toml`."),
        )
        .with_primary(
            span,
            "this pattern has lookaround, a backreference or a possessive quantifier",
        ),
        Backtracking::Deny => Diagnostic::error(
            code::E_REGEX_BACKTRACKING_DENIED,
            format!("{NEEDS} `[regex] backtracking` is `deny` in `nvs.toml`."),
        )
        .with_primary(
            span,
            "this pattern has lookaround, a backreference or a possessive quantifier",
        )
        .with_help(
            "Write the pattern without lookaround, backreferences and possessive quantifiers, \
             or set `backtracking` to `warn` or `allow`.",
        ),
    };
    diags.report(diagnostic);
}

/// A series name outside `rule:observability/metrics-three-members`'s grammar,
/// refused where it was written.
///
/// [`report_malformed`]'s code, because it is that kind of mistake — a literal
/// this member does not read — and its own help, because that function's
/// closing promise is untrue here: a computed name is not checked when it runs,
/// and a reader who expects it to be has been told the wrong thing about their
/// program.
fn report_metric_name(span: nvs_diagnostics::Span, message: &str, env: &mut Env<'_>) {
    env.diags.report(
        Diagnostic::error(
            code::E_INTRINSIC_LITERAL_MALFORMED,
            format!("this text is not valid for this function: {message}"),
        )
        .with_primary(span, "read while compiling, because it is a constant")
        .with_help(
            "a series name is lower case, digits and `_`, starting with a letter — \
             `http_requests_total` rather than `HttpRequests` — so that every backend a \
             scrape reaches spells it the same way; a name a request computes is not read \
             here and accumulates as written",
        ),
    );
}

/// The template refusals that are about the *call* rather than the literal:
/// a count or a type the arguments beside it do not satisfy.
fn report_mismatch(span: nvs_diagnostics::Span, message: &str, label: &str, env: &mut Env<'_>) {
    let stated = message
        .strip_prefix("Core\\Str::format(): ")
        .unwrap_or(message);
    env.diags.report(
        Diagnostic::error(
            code::E_FORMAT_TEMPLATE_MISMATCH,
            format!("this template and its arguments do not agree: {stated}"),
        )
        .with_primary(span, label)
        .with_help(
            "every argument must be read by at least one placeholder and every placeholder must \
             have an argument to read — `%1$s` numbers them where the order differs",
        ),
    );
}

/// `rule:core-classes/db-compile-time-query-checking`'s refusals, which are the
/// same *kind* as [`report_mismatch`]'s and share its code: the literal is one
/// the rewriter reads perfectly well, and the mistake is in the pairing.
fn report_query(span: nvs_diagnostics::Span, message: &str, env: &mut Env<'_>) {
    env.diags.report(
        Diagnostic::error(
            code::E_FORMAT_TEMPLATE_MISMATCH,
            format!("this query and its parameters do not agree: {message}"),
        )
        .with_primary(span, "read while compiling, because it is a constant")
        .with_help(
            "the compiler checks a query written in the code. The first call would throw a \
             `LogicError` for the same reason. A query uses `?` or `:name` for its \
             parameters, and one query uses only one of the two",
        ),
    );
}

/// `rule:core-classes/db-compile-time-query-checking`'s host refusal, which is
/// not [`report_query`]'s kind at all: nothing is wrong with the literal, and
/// what the message has to carry is the *deployment* it was checked against.
///
/// The help names `db.open` and not a launderer, because the answer is an
/// operator's and not the program's — `rule:core-classes/db-capabilities` makes
/// an address a sink with no way through from inside the program, and this is
/// the other half of that: a host nobody granted is a host this deployment
/// does not reach, however it was written.
fn report_ungranted(
    span: nvs_diagnostics::Span,
    host: &str,
    diags: &mut nvs_diagnostics::Diagnostics,
) {
    diags.report(
        Diagnostic::error(
            code::E_UNGRANTED_HOST,
            format!("`{host}` is not a host this deployment's `db.open` grants"),
        )
        .with_primary(span, "read while compiling, because it is a constant")
        .with_help(
            "`db.open` lists the hosts that a `Db\\Settings` from the program may connect to. \
             A host that is not listed is not allowed. Add this host to `[capabilities] db.open` \
             in `nvs.toml`, or write a `[db.<name>]` block and open it with `Core\\Db::connect`",
        ),
    );
}

/// `rule:concurrency/queue-deletion-is-explicit-and-bounded`'s refusal, which
/// is [`report_ungranted`]'s kind exactly: nothing is wrong with the literal,
/// and what the message has to carry is the *deployment* it was checked
/// against.
///
/// The help names the grant and no way around it, for the reason the rule
/// gives: the queue name is program-written, but destroying the record that
/// work existed is the operator's answer, and the entry belongs in the one
/// place in a deployment that holds the name rather than on the request path.
fn report_ungranted_queue(
    span: nvs_diagnostics::Span,
    queue: &str,
    diags: &mut nvs_diagnostics::Diagnostics,
) {
    diags.report(
        Diagnostic::error(
            code::E_UNGRANTED_QUEUE,
            format!("`{queue}` is not a queue this deployment's `queue.purge` grants"),
        )
        .with_primary(span, "read while compiling, because it is a constant")
        .with_help(
            "`queue.purge` lists the queues that a program may delete rows from. A queue that \
             is not listed is not allowed. Add this queue to `[app.capabilities.queue] purge` \
             in `nvs.toml`",
        ),
    );
}

/// The expression a row addresses: the written argument itself, or the one
/// field named inside the anonymous object written there.
///
/// The two cases meet here rather than at each grammar's arm, so that
/// everything below reads *one* expression and neither knows nor cares how
/// deep it was written. [`Intrinsic::field`] owns why the address is a name.
///
/// `None` — nothing to read, and never a refusal of its own. An argument that
/// is not a literal shape at all is not read, because nothing is refused for
/// being dynamic, and a field the literal did
/// not write is either the arm check's error, already reported, or a default
/// this pass never saw the text of.
fn addressed<'a>(row: &Intrinsic, arg: &'a Expr, src: &SourceFile) -> Option<&'a Expr> {
    let Some(name) = row.field else {
        return Some(arg);
    };
    let ExprKind::AnonObject(fields) = &arg.unparenthesized().kind else {
        return None;
    };
    fields
        .iter()
        .find(|field| crate::span_text(src, field.name) == name)
        .map(|field| &field.value)
}

/// One expression folded as a `string`, through the one literal decoder — see
/// [`crate::links::folded_str`], which reads a route name the same way.
fn folded_str(expr: &Expr, env: &mut Env<'_>) -> Option<ConstArg> {
    let declared = env.interner.intern(Ty::String);
    crate::defaults::literal_default(expr, declared, env)
}

/// [`report_week_year`]: which written date patterns warn about `Y`.
#[cfg(test)]
mod week_year {
    use nvs_diagnostics::{Diagnostics, SourceMap, code};
    use nvs_hir::resolve_file;
    use nvs_syntax::parse_file;

    use crate::expr_table::ExprTypeTable;
    use crate::ty::TypeInterner;

    /// How many `W1038` warnings checking `src` reports.
    fn warnings(src: &str) -> usize {
        let mut map = SourceMap::new();
        let table = nvs_config::grants::Grants::parse(&mut map, "package.toml", "")
            .expect("the grants table parses");
        let file = map.add("t.nvs", src);
        let mut diags = Diagnostics::new();
        let stmts = parse_file(map.file(file), &mut diags);
        assert!(!diags.has_errors(), "fixture failed to parse: {diags:?}");
        let module = resolve_file(&stmts, map.file(file), &mut diags);
        assert!(!diags.has_errors(), "fixture failed to resolve: {diags:?}");
        crate::check::check_program_loaded(
            &[crate::ProgramFile {
                src: map.file(file),
                stmts: &stmts,
            }],
            &module,
            None,
            nvs_config::regex::Backtracking::Allow,
            &table,
            None,
            &[],
            &mut TypeInterner::new(),
            &mut ExprTypeTable::new(),
            &mut diags,
        );
        assert!(!diags.has_errors(), "{diags:?}");
        diags
            .iter()
            .filter(|d| d.code == Some(code::W_WEEK_YEAR_WITHOUT_WEEK))
            .count()
    }

    /// `YYYY-MM-dd` in `format` and in `parse` warns once each. A pattern
    /// built at run time is not judged.
    #[test]
    fn a_week_based_year_without_a_week_warns() {
        let src = r"<?nvs
var $at = Core\Time\DateTime::fromIso('2024-12-30T10:00[UTC]');
echo $at->format('YYYY-MM-dd');
var $read = Core\Time\DateTime::parse('2025-12-30', 'YYYY-MM-dd', 'UTC');
var $y = 'Y';
echo $at->format($y . 'YYY');
";
        assert_eq!(warnings(src), 2);
    }

    /// `Y` beside a week `w`, and the calendar year `y`, do not warn.
    #[test]
    fn a_week_based_year_with_a_week_does_not_warn() {
        let src = r#"<?nvs
var $at = Core\Time\DateTime::fromIso('2024-12-30T10:00[UTC]');
echo $at->format("YYYY-'W'ww");
echo $at->format('yyyy-MM-dd');
echo $at->format("'Y' yyyy");
"#;
        assert_eq!(warnings(src), 0);
    }
}
