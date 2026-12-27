//! `rule:routing/matched-once-before-the-handler`
//! 's route table, as a *running* program sees it: the rows the compiler
//! built, and the match the door takes against them once.
//!
//! # Why the table is a runtime value at all
//!
//! [`crate::commands`]' argument, one table along, and the same one that rule makes
//! for itself: the table is a compile product — `nvs_types::routes::RouteTable`,
//! built by the same discovery scan (`rule:programs/autoload`) `rule:tooling/terminal-output-is-a-sink`'s commands are — and the
//! question asked of it is a *request's*, which no compile-time answer can
//! hold. So the rows cross, and they cross as **strings and two closed enums**:
//! [`CaptureConv`], which is the one thing a matcher needs that no string
//! spells, and [`Param`], which is what a converted capture became. Nothing
//! below this line learns that a compiler exists — this crate has no
//! `nvs-types` dependency and could not name one of its types if it wanted to.
//!
//! # Where the two halves live
//!
//! The **table** is installed on [`crate::Ctx`] before the program runs, by
//! whoever compiled it, exactly as the command table and the configuration
//! snapshot are. A context with no table is a program that declared no
//! `#[Route]`, which is `rule:routing/table-is-opt-in`'s opt-in rule as a member sees it.
//!
//! The **match** is not on the context: it is on [`crate::Inbound`], because it
//! is a fact about the request rather than about the program, and
//! `rule:routing/matched-once-before-the-handler` is that it is taken once *before* any application code and travels from
//! there. `nvs_server::route` is the door that takes it and the home of that
//! direction; `Core\Request::route()` is the one reader.
//!
//! # What matching is, and what it is deliberately not
//!
//! [`Routes::match_request`] answers with the row and its typed captures, and
//! **dispatches nothing** — `rule:routing/the-servers-match-dispatches-nothing`. A failed conversion is not a
//! match, which is why the walk continues to the next row rather than answering
//! with a row whose capture it could not fill.
//!
//! **A capture typed as a class built from text is the one exception, and it is
//! not a conversion this walk performs.** [`CaptureConv::Parses`] matches on
//! shape and carries the segment with the class that claims it, because this
//! walk runs at the door with no program installed and reaching a compiled
//! `parse` here would put an implementor's body over every request URL ahead of
//! anything that rate-limits it. Such a capture converts where the match
//! crosses into the program, and a segment the class refuses throws there — a
//! `400` over a route that did match, rather than the `404` a failed conversion
//! leads to. `rule:security/route-capture-is-laundered-by-its-type` is the home
//! of the split and of what it costs.
//!
//! Where two rows both match, the one with *more fixed segments earlier* wins:
//! every row carries a rank — one byte per segment, fixed below capture below
//! optional below catch-all — and the smallest rank in load order is the answer.
//! That is `matchit`'s left-to-right precedence, which `rule:routing/path-grammar` names as the
//! model, stated as a comparison rather than grown out of a trie.
//!
//! **The match crosses as four answers and a row index, and never as the row.**
//! `Core\Request::route()` answers with `nvs_stdlib::router`'s
//! `Core\Router\Match`, built out of [`Match`] where the match crosses: the
//! name, the captures, the declared verb and the access decision's name, which
//! are what a dispatcher reads, and [`Match::index`], which no member returns.
//! The [`Route`] itself stays on this side, and so does its handler label,
//! because a program that could read `Class::method` off a match is one step
//! from the dispatch `rule:routing/matching-is-not-dispatching` refuses.
//! `Core\Router\Match::attribute<T>()` reads the label through the index on
//! this side and hands back only the attribute payload it selects.
//!
//! **What it spends:** one `Arc` clone per request that carries a table, over
//! one `String` per row's verb, path, name, handler and access decision — tens
//! of them for an application, and nothing at all for a program that declares no
//! route. A *matched* request holds one `Arc` bump on the row plus one `String`
//! per capture, which is the segment text it converted, and a second `String`
//! for a capture typed as a class built from text, which is that class's own
//! name. A time capture holds its converted `jiff` value instead, and every
//! [`Param`] is as large as its largest arm, the `jiff::ZonedDateTime` of a `DateTime`
//! query value. O(in-flight requests), per `rule:programs/memory-priority`.
//!
//! **A capture leaves this crate as the segment arrived, still
//! percent-encoded**, and is decoded once on the far side of the crossing.
//! [`Route::convert`] is why the decode cannot be here: it runs first, so a
//! segment decoded before it would let `%34` reach a `{ n: uint }` route as `4`.
//! The decoder is `nvs_stdlib::uri`'s — a second one here would be the
//! two-that-agree-today failure the tainted laundering rules exist to prevent —
//! and `nvs_stdlib::router`'s `capture_value` is both the crossing and the home
//! of that rule, including what a capture whose octets are not UTF-8 becomes. A
//! `uint` capture is unaffected either way: no digit has an encoded spelling.
//!
//! **A time capture is never decoded at all.** `Date`, `TimeOfDay`, `Instant`
//! and a `DateTime` query value are read by [`crate::iso`] as the segment
//! arrived, so `08%3A30` is no time of day. One value has one spelling, which
//! is the `uint` rule's reason again, and `Core\Router::url` writes each
//! without encoding it, because every byte of the three path grammars is legal
//! in a segment.
//!
//! # A trie picks the candidates, and the rank still picks the winner
//!
//! [`Routes::match_request`] does not visit every row. The table keeps a trie
//! keyed by each row's **leading fixed segments**, built once in
//! [`Routes::new`]: a row hangs off the node its fixed prefix ends at, which is
//! the depth of its first capture, or its full length where it has none. A
//! request descends that trie one piece at a time and collects the rows hung
//! along the way — exactly the rows whose fixed prefix equals the request's
//! own — and only those reach the verb comparison and [`Route::fill`]. So what
//! a match costs grows with the path and with the rows sharing its prefix,
//! not with the table.
//!
//! The trie is a filter and nothing more. Every row a request could fill is a
//! candidate, because a fixed segment that is not the request's piece at that
//! depth is one `fill` would refuse; and the candidates are visited in load
//! order, so the smallest rank and its load-order tie-break are the same
//! comparison over the same rows that win it. Precedence is not re-derived
//! out of the trie's shape, which is why the trie needs no wildcard edges.
//!
//! What stays linear is a table whose rows begin with a capture — `/{lang}/…`
//! on every row hangs every row off the root — which is the walk this
//! replaced, and no slower than it.
//!
//! **What it spends:** one node per distinct fixed prefix plus one index per
//! row, built once per table and shared by every request that carries it; and
//! per request one `Vec` of candidate indexes, sorted back into load order.
//!
//! The figure lives in `benches/abi-probe/benches/routing.rs`, which matches
//! one request against tables differing only in how many rows they hold, and
//! the guard beside it in `benches/abi-probe/tests/perf_guards.rs` fails a
//! build when that table size starts to show. `benches/scaling/request/routes.nvs`
//! is the same question asked of a served program.

use std::collections::HashMap;
use std::sync::Arc;

use crate::decimal::Decimal;

/// What a capture's text becomes before it reaches the program.
///
/// `rule:routing/a-capture-narrows-to-a-closed-set`'s "a capture narrows to a closed set with a type" as the *one*
/// fact about that type which crosses: not the type, but the conversion the
/// checker already picked for it. [`crate::commands::ArgConv`] is the sibling
/// this is modelled on, and `nvs_types::routes::RouteParam`'s `ty` and
/// `allowed` are where the choice is made.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CaptureConv {
    /// `string` — the segment's own text, unconverted and `tainted`.
    Text,
    /// `int` — a signed decimal, and **no match** where the segment is not one.
    Int,
    /// `uint` — as [`Self::Int`], and no match where the number is negative.
    Uint,
    /// `decimal` — `rule:types/conversion`'s literal, whole, and no match where the
    /// segment is not one. The parse is [`crate::decimal::Decimal::parse`]
    /// itself rather than a grammar written here: a second decimal reader
    /// would agree today and drift tomorrow, which is the `Uuid` arm's reason
    /// one type along.
    Decimal,
    /// `Core\Uuid` — RFC 9562 § 4's canonical form, and no match where the
    /// segment is not one. The parse is [`crate::uuid::read`], which is where
    /// that grammar lives *because* this arm has to reach it: the class is
    /// `nvs_stdlib::uuid`'s, one crate above, and a capture is accepted or
    /// refused here. That module's doc is the home of the placement.
    Uuid,
    /// `bool`, `true` or `false` — a `#[Query]` value only, since a path
    /// capture of these is `E0752`. `1` is `true` and `0` is `false`, and any
    /// other text is no value: `true`, `on`, an empty value and a bare key
    /// included. `None` is `bool`, and `Some(v)` is the single value `v`,
    /// which admits only its own digit. One value has one spelling, the one
    /// `Core\Router::url` writes (`rule:security/route-capture-is-laundered-by-its-type`).
    Bool(Option<bool>),
    /// `Core\Time\Date` — [`crate::iso::date`]'s `YYYY-MM-DD`, and no match
    /// where the segment is not one. This arm and the three after it read the
    /// segment as it arrived, never percent-decoded: every byte their grammars
    /// admit is legal in a segment, so a decode could only give one value a
    /// second spelling. [`crate::iso`]'s doc is the home of the placement.
    Date,
    /// `Core\Time\TimeOfDay` — [`crate::iso::time_of_day`]'s `HH:MM[:SS[.f]]`.
    TimeOfDay,
    /// `Core\Time\Instant` — [`crate::iso::instant`]'s date, time and `Z` or
    /// offset.
    Instant,
    /// `Core\Time\DateTime` — [`crate::iso::zoned`]'s text, which must write its
    /// `[Zone]`. A `#[Query]` value only: almost every zone name has a `/`, and
    /// the server refuses a path with an encoded `/` in it, so a path capture of
    /// this type is `E0752`.
    DateTime,
    /// `rule:routing/a-capture-narrows-to-a-closed-set`'s closed set: each admitted value, in the order
    /// the union declares them. A segment that spells one becomes that value,
    /// so a set of `int` values gives an `int`. A segment outside the set is no match, which is
    /// what makes the narrowing a property of the *table* rather than a check
    /// the handler was trusted to write.
    OneOf(Vec<crate::commands::SetValue>),
    /// A class a segment reaches through its own `parse` —
    /// `rule:expressions/try-parse`'s pair read as the `Parses` interface —
    /// named here so the crossing can reach that member. Every such class but
    /// `Core\Uuid`, which the arm above reads natively and which therefore
    /// still narrows the match.
    ///
    /// **The segment matches on shape and this walk converts nothing**, which
    /// is the whole of why the class name travels beside it. A match runs at
    /// the door with no armed class table and before anything rate-limits the
    /// request that reached it, so reaching a compiled `parse` from here would
    /// put a body that can loop, allocate and throw over every request URL
    /// including the ones that match no route at all;
    /// [`crate::commands::ArgConv::Parses`] is the one home of what that reach
    /// costs. `nvs_stdlib::router`'s `capture_value` is the binding site that
    /// makes it instead, and a segment the class refuses throws there rather
    /// than falling through to the next route — the class-typed exception
    /// `rule:security/route-capture-is-laundered-by-its-type` carves out of its
    /// own "a failed conversion is not a match".
    Parses(String),
    /// An enum, or a subset of one: every admitted case as the segment text it
    /// matches on and the constant that text becomes, and a segment naming none
    /// of them is no match, exactly as a failed `int` conversion is.
    ///
    /// **Which spelling each case took is decided while compiling** —
    /// `rule:routing/an-enum-capture-is-spelled-by-its-backing-value-or-its-case-name`
    /// takes the written backing value where every admitted case wrote one and
    /// the case name otherwise, and `nvs_types::routes`' `enum_capture` is the
    /// one reading of it. Nothing about that choice crosses, because nothing
    /// here has a second question to ask of it: the match is a lookup in the set
    /// that arrived.
    ///
    /// **The value is the case's own backing integer**, handed over as
    /// [`Param::Int`] or [`Param::Uint`] rather than as an arm of its own. A
    /// case is indistinguishable from that integer by the time it is a
    /// [`Value`](crate::Value) ([`crate::object::EnumCases`] says so), so
    /// constructing anything would be constructing the number twice —
    /// [`crate::commands::ArgConv::Enum`] is the same decision for a
    /// command-line word, and the reason both can make it is that an enum has no
    /// class machinery to reach for.
    Enum {
        /// The enum's declared name, fully qualified — carried for the reason
        /// [`Self::Parses`] carries its class: the compiler resolved it once,
        /// and a [`Match`] hands over the captures and never the row.
        class: String,
        /// Every admitted case: the segment text, and the value it becomes.
        cases: Vec<(String, crate::commands::CaseValue)>,
    },
    /// A declared type no arm above turns text into. No program that compiles
    /// builds one: every type a capture or a query value may declare has an
    /// arm. The segment matches and its text is handed over —
    /// never silently `Text`, so a type admitted without an arm stays visible
    /// here rather than becoming a behaviour somebody has to notice.
    Unconverted,
}

impl CaptureConv {
    /// `text` converted the way this capture converts a segment, or `None`
    /// where the segment is not one of its values.
    ///
    /// Public because the compiler asks it too: a literal link value is held to
    /// the conversion its capture takes (`nvs_stdlib::router`'s
    /// `segment_converts`), and a second parser there would agree today and
    /// drift tomorrow.
    #[must_use]
    pub fn convert(&self, text: &str) -> Option<Param> {
        match self {
            Self::Text | Self::Unconverted => Some(Param::Text(text.to_owned())),
            // The segment and the class that claims it, neither of which this
            // walk may act on and both of which the crossing needs.
            Self::Parses(class) => Some(Param::Parses {
                class: class.clone(),
                text: text.to_owned(),
            }),
            Self::Int => text.parse::<i64>().ok().map(Param::Int),
            Self::Uint => text.parse::<u64>().ok().map(Param::Uint),
            Self::Decimal => Decimal::parse(text).map(Param::Decimal),
            Self::Uuid => crate::uuid::read(text).map(Param::Uuid),
            Self::Date => crate::iso::date(text).ok().map(Param::Date),
            Self::TimeOfDay => crate::iso::time_of_day(text).ok().map(Param::TimeOfDay),
            Self::Instant => crate::iso::instant(text).ok().map(Param::Instant),
            Self::DateTime => crate::iso::zoned(text).ok().map(Param::DateTime),
            Self::Bool(only) => {
                let value = match text {
                    "1" => true,
                    "0" => false,
                    _ => return None,
                };
                only.is_none_or(|only| only == value)
                    .then_some(Param::Bool(value))
            }
            Self::OneOf(admitted) => {
                use crate::commands::SetValue;
                SetValue::find(admitted, text).map(|value| match value {
                    SetValue::Text(text) => Param::Text(text.clone()),
                    SetValue::Int(number) => Param::Int(*number),
                    SetValue::Bool(value) => Param::Bool(*value),
                })
            }
            // Compared byte for byte and case-sensitively under either
            // spelling, as `Seg::Fixed` is: a case name is a name
            // (`rule:classes/names-resolve-case-sensitively`), and a backing
            // value has one decimal spelling and no other.
            Self::Enum { cases, .. } => {
                cases
                    .iter()
                    .find(|(spelling, _)| spelling == text)
                    .map(|(_, value)| match value {
                        crate::commands::CaseValue::Int(number) => Param::Int(*number),
                        crate::commands::CaseValue::Uint(number) => Param::Uint(*number),
                    })
            }
        }
    }
}

/// One capture of a route: the parameter it binds and the conversion its text
/// takes.
///
/// Apart from the path it was written in because the path is text and this is
/// what the *signature* said about it — the two are joined by name, which is
/// `rule:routing/a-query-parameter-is-declared-like-a-capture`'s own rule for relating a capture to a parameter.
#[derive(Clone, Debug)]
pub struct Capture {
    /// The parameter's name, sigil-less, as that rule compares it.
    pub name: String,
    /// What this capture's text becomes.
    pub conv: CaptureConv,
}

/// One `#[Query]` parameter of a route: the key it binds, the conversion its
/// value takes, and the value an absent key gives it
/// (`rule:routing/a-query-parameter-is-declared-like-a-capture`).
///
/// A list of its own on [`Route`] rather than more [`Capture`]s, because the
/// matcher reads every capture and must read none of these: a query value takes
/// no part in choosing a route. `nvs_stdlib::router`'s `dispatch` is the one
/// reader, once the route has matched.
///
/// **What it spends:** one `String` for the key and, for a key with a default other than `null`,
/// that default converted once at boot. Per declared parameter, shared by every
/// request the table answers.
#[derive(Clone, Debug)]
pub struct QueryParam {
    /// The parameter's name, sigil-less, which is also the query key.
    pub name: String,
    /// What the key's value becomes. The same table a capture converts by.
    pub conv: CaptureConv,
    /// What an absent key gives. A default is the only thing that makes a key
    /// optional.
    pub default: QueryDefault,
}

/// What a `#[Query]` parameter's absent key gives it.
///
/// [`Self::Null`] is its own arm and not a [`Param`], because a capture is
/// never `null`: only a query value declared `?T $x = null` may be absent with
/// no value at all.
#[derive(Clone, Debug, PartialEq)]
pub enum QueryDefault {
    /// No default: an absent key is a `400`.
    Required,
    /// The written `= null` of a `?T` parameter: an absent key gives `null`.
    Null,
    /// The declared default, already converted by [`QueryParam::conv`].
    Given(Param),
}

/// A capture as the request filled it — the "typed parameters" of
/// `rule:routing/the-servers-match-dispatches-nothing`.
#[derive(Clone, Debug, PartialEq)]
pub enum Param {
    /// The segment's text. `tainted` everywhere above this crate: it is a
    /// request path the peer wrote.
    Text(String),
    /// A `int` capture, converted.
    Int(i64),
    /// A `uint` capture, converted.
    Uint(u64),
    /// A `decimal` capture, converted — the value, not the text it arrived as,
    /// so `19.90` keeps the scale `rule:types/conversion` says it renders with.
    Decimal(Decimal),
    /// A `Core\Uuid` capture, converted: the sixteen octets, in the order the
    /// canonical text writes them. The bytes rather than a type, because the
    /// type is `nvs_stdlib::uuid`'s — this is the argument its `of_octets`
    /// already takes, which is the same seam `rule:core-classes/db-column-types`'s `UUID` column
    /// crosses on.
    Uuid([u8; 16]),
    /// A `bool` query value, converted from `1` or `0`.
    Bool(bool),
    /// A `Core\Time\Date` capture, converted. The `jiff` value rather than the
    /// class, for [`Self::Uuid`]'s reason: the class is `nvs_stdlib::time`'s.
    Date(jiff::civil::Date),
    /// A `Core\Time\TimeOfDay` capture, converted.
    TimeOfDay(jiff::civil::Time),
    /// A `Core\Time\Instant` capture, converted.
    Instant(jiff::Timestamp),
    /// A `Core\Time\DateTime` query value, converted, with the zone its text
    /// named.
    DateTime(jiff::ZonedDateTime),
    /// A capture typed as a class built from text, as the two facts the
    /// crossing needs to finish it: the class that claims the segment, and the
    /// segment itself, still exactly as the peer wrote it.
    ///
    /// The one form that is not yet the value it will become, and it is not a
    /// [`Self::Text`] either — [`CaptureConv::Parses`] owns why this walk may
    /// not run a program's `parse`. The class name rides here rather than being
    /// looked back up, because a [`Match`] hands over the captures and never
    /// the row (the module doc's *The match crosses as four answers and a row
    /// index*).
    Parses {
        /// The class whose `parse` the crossing calls, fully qualified.
        class: String,
        /// The segment, still percent-encoded, exactly as [`Self::Text`]
        /// carries one: the decode is `nvs_stdlib::uri`'s and happens once, on
        /// the far side.
        text: String,
    },
}

/// One segment of a route's path as [`Route::link_pieces`] gives it: the text
/// of a fixed segment, without its `/`, or the name of a capture.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LinkPiece<'a> {
    /// A fixed segment's text.
    Fixed(&'a str),
    /// `{name}`.
    Required(&'a str),
    /// `{name?}`.
    Optional(&'a str),
    /// `{name...}`.
    Rest(&'a str),
}

/// `rule:routing/path-grammar`'s three capture forms and the fixed segment that is none of them, as the
/// matcher walks a path rather than as an author wrote one.
///
/// Parsed once, when the row is built, because a path is fixed for the life of
/// the program and re-reading its braces per request would be the same answer
/// bought again at every hop.
#[derive(Clone, Debug, Eq, PartialEq)]
enum Seg {
    /// Compared byte for byte and case-sensitively
    /// (`rule:classes/names-resolve-case-sensitively`).
    Fixed(String),
    /// `{name}` — one whole segment, which may not be empty.
    One(String),
    /// `{name?}` — one whole segment or none.
    Optional(String),
    /// `{name...}` — every remaining segment, as one value.
    Rest(String),
}

impl Seg {
    /// This form's place in `rule:routing/precedence-is-structural`: lower binds tighter.
    fn rank(&self) -> u8 {
        match self {
            Self::Fixed(_) => 0,
            Self::One(_) => 1,
            Self::Optional(_) => 2,
            Self::Rest(_) => 3,
        }
    }
}

/// One row of the route table: a declared route, and what a match against it
/// answers with.
///
/// `nvs_types::routes::Route`'s fields that survive the crossing — the verb,
/// the path, the route's name, the handler label and `rule:attributes/access-is-a-required-sibling`'s access decision —
/// plus the two things derived from the path once at boot: its parsed segments
/// and its rank. The OpenAPI half of the compiler's row (summary, tags,
/// security, errors, example) does not cross: nothing a *request* asks reads
/// it, and `rule:routing/api-document-is-generated-from-the-route-table`'s document is generated from the compiler's own table.
///
/// Built through [`Route::new`] rather than as a literal, because those two
/// derived fields are not the caller's to state — two fields that must agree
/// are two fields that can disagree.
#[derive(Clone, Debug)]
pub struct Route {
    verb: String,
    path: String,
    handler: String,
    access: Option<String>,
    csrf: bool,
    opted_out: bool,
    slotted: bool,
    static_handler: bool,
    returns_value: bool,
    captures: Vec<Capture>,
    queries: Vec<QueryParam>,
    segments: Vec<Seg>,
    rank: Vec<u8>,
}

/// `rule:security/csrf-is-on-by-default`'s four verbs — the ones a CSRF check covers — spelled as the
/// `Core\Http\Method` cases a row's [`Route::verb`] is written in.
///
/// A second reading of that rule's list; `nvs_types::routes::UNSAFE_VERBS`
/// is the compiler's, for the diagnostic that refuses a pointless opt-out. The
/// two crates do not meet — nothing below this one depends on the checker — and
/// they are asking different questions of the same rule, whose one home is its
/// fragment. What crosses between them is [`Route::csrf`]'s answer and not this
/// list.
const UNSAFE_VERBS: [&str; 4] = ["Post", "Put", "Patch", "Delete"];

impl Route {
    /// The row a compiled `#[Route]` becomes, with its path read as
    /// `rule:routing/path-grammar` reads it.
    ///
    /// A segment that is neither fixed text nor a well-formed capture is taken
    /// as a **fixed segment**, which is the fail-closed reading: it then matches its
    /// own text and absorbs nothing. Such a path does not compile
    /// (`nvs_types::routes::parse_path` refuses it), so this is only reachable
    /// from a table built by hand.
    #[must_use]
    pub fn new(
        verb: impl Into<String>,
        path: impl Into<String>,
        handler: impl Into<String>,
        access: Option<String>,
        captures: Vec<Capture>,
    ) -> Self {
        let verb = verb.into();
        let path = path.into();
        let segments = segments_of(&path);
        let rank = segments.iter().map(Seg::rank).collect();
        // `rule:security/csrf-is-on-by-default`'s default, derived rather than passed: on for the four
        // unsafe verbs and off for every other, so a table built by hand is
        // fail-closed by construction. `rule:attributes/access-payload`'s `csrf: false` opt-out is the rare half and is
        // [`Self::without_csrf`].
        let csrf = UNSAFE_VERBS.contains(&verb.as_str());
        Self {
            verb,
            path,
            handler: handler.into(),
            access,
            csrf,
            opted_out: false,
            slotted: false,
            static_handler: false,
            returns_value: false,
            captures,
            queries: Vec::new(),
            segments,
            rank,
        }
    }

    /// The same row with its `#[Query]` parameters recorded. A builder for
    /// [`Self::with_slotted`]'s reason: most routes declare none.
    #[must_use]
    pub fn with_queries(mut self, queries: Vec<QueryParam>) -> Self {
        self.queries = queries;
        self
    }

    /// Every `#[Query]` parameter this route declares, in declaration order.
    /// Empty for a route that declares none, which then reads no query string.
    #[must_use]
    pub fn queries(&self) -> &[QueryParam] {
        &self.queries
    }

    /// The same row with `rule:attributes/access-payload`'s opt-out recorded — the `csrf: false`
    /// its `#[Access]` wrote — so a request that matches it is not checked,
    /// neither as a write nor as an upgrade.
    ///
    /// A builder rather than another parameter to [`Self::new`], because the
    /// answer it changes is one every other row takes from its verb: a
    /// parameter would put the safe value in every call site that has nothing
    /// to say about it, and would make forgetting it fail open.
    #[must_use]
    pub fn without_csrf(mut self) -> Self {
        self.csrf = false;
        self.opted_out = true;
        self
    }

    /// `rule:security/csrf-is-on-by-default`'s upgrade half for this row:
    /// whether an upgrade that matched it has its `Origin` checked.
    ///
    /// Every row but an opted-out one, whatever its verb, because the upgrade
    /// a browser sends is a `GET` and the verb half would cover none of them.
    /// `nvs_server::route::csrf` is the door's reader and the only one.
    #[must_use]
    pub fn upgrade_checked(&self) -> bool {
        !self.opted_out
    }

    /// `rule:security/csrf-is-on-by-default`'s answer for this row: whether a request that matched it is
    /// CSRF-checked.
    ///
    /// The verb's half and `#[Access]`'s `csrf: false` opt-out already folded together, because a
    /// reader of a match is asking one question and the two halves are decided
    /// at two different times — the verb here at boot, the opt-out by the
    /// compiler that wrote the row. `nvs_server::route::csrf_required` is the
    /// door's reader and the only one.
    #[must_use]
    pub fn csrf(&self) -> bool {
        self.csrf
    }

    /// The same row with `rule:core-classes/html-later`'s `slotted: true`
    /// recorded, so a response to a request that matched it is slotted.
    ///
    /// A builder for [`Self::without_csrf`]'s reason: almost every row is not
    /// slotted, and a parameter would put `false` in every call site.
    #[must_use]
    pub fn with_slotted(mut self) -> Self {
        self.slotted = true;
        self
    }

    /// Whether the route was declared `slotted: true`.
    #[must_use]
    pub fn slotted(&self) -> bool {
        self.slotted
    }

    /// The same row with its handler recorded as a `static` method, which
    /// `Core\Router::dispatch` calls through the class rather than through an
    /// instance it builds. A builder for [`Self::with_slotted`]'s reason.
    #[must_use]
    pub fn with_static_handler(mut self) -> Self {
        self.static_handler = true;
        self
    }

    /// Whether [`Self::handler`] is a `static` method.
    #[must_use]
    pub fn static_handler(&self) -> bool {
        self.static_handler
    }

    /// The same row with its handler recorded as returning a value: its
    /// declared return type is neither `void` nor `never`. A builder for
    /// [`Self::with_slotted`]'s reason.
    #[must_use]
    pub fn with_returned_value(mut self) -> Self {
        self.returns_value = true;
        self
    }

    /// Whether [`Self::handler`] returns a value, which `Core\Router::dispatch`
    /// hands to a gate that implements `Core\Router\Responder`.
    #[must_use]
    pub fn returns_value(&self) -> bool {
        self.returns_value
    }

    /// The `Core\Http\Method` case this route is declared under, by its own
    /// name — `Get`, `Post`.
    #[must_use]
    pub fn verb(&self) -> &str {
        &self.verb
    }

    /// The path exactly as written, captures and all.
    #[must_use]
    pub fn path(&self) -> &str {
        &self.path
    }

    /// `Class::method` the attribute was attached to.
    #[must_use]
    pub fn handler(&self) -> &str {
        &self.handler
    }

    /// `rule:attributes/access-is-a-required-sibling`'s access decision as the name it resolved to, which
    /// `rule:security/access-is-checked-for-presence-not-meaning`
    /// leaves to whoever dispatches. `None` only for a program that was
    /// already refused.
    #[must_use]
    pub fn access(&self) -> Option<&str> {
        self.access.as_deref()
    }

    /// Every capture this route declares, by name.
    #[must_use]
    pub fn captures(&self) -> &[Capture] {
        &self.captures
    }

    /// The path's segments after its leading `/`, in order, as a link writes
    /// them. `nvs_stdlib::router` builds a link out of these for a method
    /// reference passed as a value, so the path is read by [`segments_of`]
    /// alone and the grammar has no second reader here.
    pub fn link_pieces(&self) -> impl Iterator<Item = LinkPiece<'_>> {
        // `skip(1)`: a path begins at `/`, so the first segment is the empty
        // text in front of it.
        self.segments.iter().skip(1).map(|segment| match segment {
            Seg::Fixed(text) => LinkPiece::Fixed(text),
            Seg::One(name) => LinkPiece::Required(name),
            Seg::Optional(name) => LinkPiece::Optional(name),
            Seg::Rest(name) => LinkPiece::Rest(name),
        })
    }

    /// The captures `request` fills, or `None` where this row does not match it
    /// at all — including the row that matches shape-wise and whose conversion
    /// failed, which is a miss: a failed conversion is not a match.
    fn fill(&self, request: &Pieces<'_>) -> Option<Vec<(String, Param)>> {
        let mut filled: Vec<(String, Param)> = Vec::new();
        let mut index = 0usize;
        for segment in &self.segments {
            match segment {
                Seg::Fixed(text) => {
                    if request.get(index)? != text.as_str() {
                        return None;
                    }
                    index += 1;
                }
                Seg::One(name) => {
                    let text = request.get(index)?;
                    // A capture is "one whole segment", and `//` carries none:
                    // admitting it would bind an empty string to a parameter
                    // whose declaration says a segment was there.
                    if text.is_empty() {
                        return None;
                    }
                    filled.push((name.clone(), self.convert(name, text)?));
                    index += 1;
                }
                Seg::Optional(name) => match request.get(index) {
                    // `/posts` against `/posts/{page?}`: the segment is absent
                    // and so is the parameter.
                    None => {}
                    // `/posts/` — a trailing slash is the same absence written
                    // with one more byte, and not an empty value.
                    Some("") => index += 1,
                    Some(text) => {
                        filled.push((name.clone(), self.convert(name, text)?));
                        index += 1;
                    }
                },
                Seg::Rest(name) => {
                    let rest = request.rest(index)?;
                    if rest.is_empty() {
                        return None;
                    }
                    filled.push((name.clone(), self.convert(name, rest)?));
                    index = request.len();
                }
            }
        }
        // Every segment of the request has to have been claimed: a route is
        // matched whole, and a prefix of one is a different path.
        (index == request.len()).then_some(filled)
    }

    /// `text` as the parameter `name` is declared to take it, or `None` where
    /// it is not one of those values.
    ///
    /// A capture no declaration names is [`CaptureConv::Text`]: it cannot occur
    /// in a program that compiles (an unbound capture is
    /// `code::E_ROUTE_CAPTURE_UNBOUND`), and text is what the segment already
    /// is.
    fn convert(&self, name: &str, text: &str) -> Option<Param> {
        self.captures
            .iter()
            .find(|capture| capture.name == name)
            .map_or(&CaptureConv::Text, |capture| &capture.conv)
            .convert(text)
    }
}

/// A request path and its leading segments, split at each `/`.
///
/// Only one segment more than the table's longest path is split off, because a
/// row that fits has no more: a rest capture takes what is left as one slice of
/// the path. So the list is bounded by the table and never by the request.
struct Pieces<'p> {
    path: &'p str,
    pieces: Vec<&'p str>,
}

impl<'p> Pieces<'p> {
    /// `path` for a table whose longest path has `longest` segments.
    fn of(path: &'p str, longest: usize) -> Self {
        Self {
            path,
            pieces: path.split('/').take(longest.saturating_add(1)).collect(),
        }
    }

    fn get(&self, index: usize) -> Option<&'p str> {
        self.pieces.get(index).copied()
    }

    /// How many segments were split off. A path with more than the table's
    /// longest one has one more here, so no row claims it whole.
    fn len(&self) -> usize {
        self.pieces.len()
    }

    /// The path from segment `index` to its end, or `None` where the path has
    /// no such segment.
    fn rest(&self, index: usize) -> Option<&'p str> {
        let before = self.pieces.get(..index)?;
        // Each segment in front has one `/` behind it.
        let start = before.iter().map(|piece| piece.len() + 1).sum::<usize>();
        self.path.get(start..)
    }
}

/// `rule:routing/path-grammar` over one path, as the matcher needs it.
///
/// The leading empty piece `"/users"` splits into is kept rather than skipped,
/// so that a request path — which also begins at the root — is compared piece
/// for piece with no offset to remember.
fn segments_of(path: &str) -> Vec<Seg> {
    path.split('/')
        .map(|segment| {
            let Some(inner) = segment
                .strip_prefix('{')
                .and_then(|rest| rest.strip_suffix('}'))
            else {
                return Seg::Fixed(segment.to_owned());
            };
            if let Some(name) = inner.strip_suffix("...") {
                Seg::Rest(name.to_owned())
            } else if let Some(name) = inner.strip_suffix('?') {
                Seg::Optional(name.to_owned())
            } else if inner.is_empty() {
                Seg::Fixed(segment.to_owned())
            } else {
                Seg::One(inner.to_owned())
            }
        })
        .collect()
}

/// One node of the module doc's trie: the rows whose fixed prefix ends here,
/// and the nodes one fixed segment further on.
///
/// A node at depth `d` stands for the request's first `d` pieces. A row whose
/// segments before `d` are all [`Seg::Fixed`] has consumed exactly one piece
/// each to get here, so its segment `d` — a capture, or nothing — is compared
/// against piece `d` by [`Route::fill`] with no offset to account for.
#[derive(Clone, Debug, Default)]
struct Prefix {
    here: Vec<usize>,
    next: HashMap<String, Prefix>,
}

impl Prefix {
    /// Hangs row `index` off the node its leading fixed segments lead to.
    fn insert(&mut self, segments: &[Seg], index: usize) {
        let mut node = self;
        for segment in segments {
            let Seg::Fixed(text) = segment else {
                break;
            };
            node = node.next.entry(text.clone()).or_default();
        }
        node.here.push(index);
    }
}

/// The match `rule:routing/matched-once-before-the-handler` takes: the row the
/// request selected, and the captures it filled.
///
/// It holds the row rather than a copy of its fields — one atomic bump against
/// a clone of every `String` in it — and the capture names it does copy are the
/// few a path declares. The row outliving the table is what makes the match
/// *travel*: a request carries this from the door to `Core\Request::route()`
/// with nothing left to look up, which is that rule stated as an ownership.
#[derive(Clone, Debug)]
pub struct Match {
    route: Arc<Route>,
    /// The row's place in [`Routes::rows`] of the table that matched it.
    index: usize,
    params: Vec<(String, Param)>,
}

impl Match {
    /// The row this request matched.
    #[must_use]
    pub fn route(&self) -> &Route {
        &self.route
    }

    /// The row's place in [`Routes::rows`] of the table that matched it.
    ///
    /// `nvs_stdlib::router`'s `Core\Router\Match` keeps this integer in place
    /// of the row, so `attribute<T>()` can read the row's handler label back on
    /// this side of the crossing. No member returns it.
    #[must_use]
    pub fn index(&self) -> usize {
        self.index
    }

    /// The matched row's path pattern as its `#[Route]` wrote it, such as
    /// `/users/{id}`, which
    /// `rule:observability/route-label-is-the-path-pattern`'s `route`
    /// label reads. Every row has one, so every matched request is labelled.
    #[must_use]
    pub fn pattern(&self) -> &str {
        self.route.path()
    }

    /// Every capture the path filled, in path order.
    #[must_use]
    pub fn params(&self) -> &[(String, Param)] {
        &self.params
    }

    /// One capture by the parameter name it binds.
    #[must_use]
    pub fn param(&self, name: &str) -> Option<&Param> {
        self.params
            .iter()
            .find(|(bound, _)| bound == name)
            .map(|(_, value)| value)
    }
}

/// Every route the program declares, in the compiler's own load order.
///
/// A `Vec` rather than a map, which is the compiler-side table's shape and its
/// reason: a path key is a *shape* rather than the written text, so nothing
/// could be looked up by one. Order is also what breaks a precedence tie —
/// [`Self::match_request`] takes the first row of the best rank. Beside it, the
/// module doc's trie over the rows' fixed prefixes, which only narrows which
/// rows that comparison visits.
#[derive(Clone, Debug, Default)]
pub struct Routes {
    rows: Vec<Arc<Route>>,
    /// The rows by their leading fixed segments, as indexes into `rows`.
    prefixes: Prefix,
    /// The most segments one path of the table has, the old paths of
    /// [`Self::moved`] included. It bounds what [`Pieces::of`] splits off a
    /// request path.
    longest: usize,
    /// Whether the unit that declared these rows also **links** to one
    /// absolutely — [`Self::absolute_links`], and the one fact here that is
    /// about the calls rather than about the declarations.
    absolute_links: bool,
    /// Whether the unit that declared these rows calls `Core\Router::dispatch`
    /// — [`Self::dispatches`], a fact about the calls for the reason
    /// `absolute_links` is one.
    dispatches: bool,
    /// Every handler in a folder with `links` and no `code` the unit links to —
    /// [`Self::module_links`], a fact about the calls for the reason
    /// `absolute_links` is one. Empty for most units.
    module_links: Vec<String>,
    /// `rule:routing/a-moved-route-redirects`' old paths, one per verb, in
    /// load order. The compiler keeps them disjoint from [`Self::rows`].
    moved: Vec<Moved>,
    /// Each of [`Self::moved`]'s two paths read once, in the same order.
    moved_shapes: Vec<MovedShape>,
    /// [`Self::moved`] by the leading fixed segments of `from`, as indexes,
    /// for [`Self::prefixes`]' reason.
    moved_prefixes: Prefix,
}

/// One [`Moved`] row's two paths as the matcher reads them, parsed once when
/// the table is built.
#[derive(Clone, Debug)]
struct MovedShape {
    from: Vec<Seg>,
    to: Vec<Seg>,
    rank: Vec<u8>,
}

/// A request that named an old path (`rule:routing/a-moved-route-redirects`):
/// the row it matched and the current path filled with its raw segments.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Redirect<'a> {
    moved: &'a Moved,
    path: String,
}

impl Redirect<'_> {
    /// The old path pattern the request matched, which is its `route` label
    /// (`rule:observability/route-label-is-the-path-pattern`).
    #[must_use]
    pub fn pattern(&self) -> &str {
        &self.moved.from
    }

    /// The `Location` of the `308`: `mount`, the current path filled with the
    /// segments as they arrived, and `?query` when `query` is not empty.
    ///
    /// Nothing is decoded, so the value is made only of bytes the request line
    /// already carried. [`fill_raw`] and [`write_raw`] match no request whose
    /// path would start `//` or `/\`, or carry a `\` or a control byte, so the
    /// value starts with one `/` and names no host.
    #[must_use]
    pub fn location(&self, mount: &str, query: &str) -> String {
        // A mount at the root may arrive as `/`, which would write `//`.
        let mount = mount.trim_end_matches('/');
        let mut out = String::with_capacity(mount.len() + self.path.len() + query.len() + 1);
        out.push_str(mount);
        out.push_str(&self.path);
        if !query.is_empty() {
            out.push('?');
            out.push_str(query);
        }
        out
    }
}

/// An old path's captures by name, each as the raw text the request sent.
type Captured<'s> = Vec<(&'s str, String)>;

/// Every capture `segments` fills from `request`, as the raw text, or `None`
/// where the shape does not fit. [`Route::fill`]'s walk with no conversion: an
/// old path only redirects, and the request to the new path converts.
fn fill_raw<'s>(segments: &'s [Seg], request: &Pieces<'_>) -> Option<Captured<'s>> {
    let mut filled: Vec<(&str, String)> = Vec::new();
    let mut index = 0usize;
    for segment in segments {
        match segment {
            Seg::Fixed(text) => {
                if request.get(index)? != text.as_str() {
                    return None;
                }
                index += 1;
            }
            Seg::One(name) => {
                let text = request.get(index)?;
                if text.is_empty() || !location_safe(text) {
                    return None;
                }
                filled.push((name, text.to_owned()));
                index += 1;
            }
            Seg::Optional(name) => match request.get(index) {
                None => {}
                Some("") => index += 1,
                Some(text) => {
                    if !location_safe(text) {
                        return None;
                    }
                    filled.push((name, text.to_owned()));
                    index += 1;
                }
            },
            Seg::Rest(name) => {
                let rest = request.rest(index)?;
                if rest.is_empty() || !location_safe(rest) {
                    return None;
                }
                filled.push((name, rest.to_owned()));
                index = request.len();
            }
        }
    }
    (index == request.len()).then_some(filled)
}

/// `to` with each capture replaced by its raw text in `filled`. An absent
/// optional capture writes nothing, and its `/` with it. `None` where `to`
/// names a capture `filled` lacks, which a compiled table never has.
fn write_raw(to: &[Seg], filled: &Captured<'_>) -> Option<String> {
    let raw = |name: &str| {
        filled
            .iter()
            .find(|(bound, _)| *bound == name)
            .map(|(_, text)| text.as_str())
    };
    let mut out = String::new();
    // `skip(1)`: the empty text in front of the leading `/`.
    for segment in to.iter().skip(1) {
        match segment {
            Seg::Fixed(text) => {
                out.push('/');
                out.push_str(text);
            }
            Seg::One(name) | Seg::Rest(name) => {
                out.push('/');
                out.push_str(raw(name)?);
            }
            Seg::Optional(name) => {
                if let Some(text) = raw(name) {
                    out.push('/');
                    out.push_str(text);
                }
            }
        }
    }
    if out.is_empty() {
        out.push('/');
    }
    // A browser reads `//host` and `/\host` as another site. A capture first
    // in `to` with an empty piece of a rest capture could still write that.
    if out.starts_with("//") || out.starts_with("/\\") {
        return None;
    }
    Some(out)
}

/// Whether a raw capture may be copied into a `Location`. A browser reads a
/// `\` as a `/` and drops a tab or a line ending, so `/\host` and `/<tab>\host`
/// would name another site. Such a request is not redirected: the table missed
/// it, so it gets the answer any unclaimed path gets.
fn location_safe(raw: &str) -> bool {
    !raw.bytes()
        .any(|byte| byte == b'\\' || byte < 0x20 || byte == 0x7f)
}

/// Every index `prefixes` hangs at the nodes `request`'s leading pieces reach,
/// sorted into load order.
fn candidates_in(prefixes: &Prefix, request: &Pieces<'_>) -> Vec<usize> {
    let mut found: Vec<usize> = Vec::new();
    let mut node = prefixes;
    let mut pieces = request.pieces.iter();
    loop {
        found.extend_from_slice(&node.here);
        let Some(next) = pieces.next().and_then(|piece| node.next.get(*piece)) else {
            break;
        };
        node = next;
    }
    found.sort_unstable();
    found
}

/// One old path of a route, for one verb (`rule:routing/a-moved-route-redirects`).
///
/// One per `#[Core\Route\Moved]` and verb, per compiled unit, shared by every
/// request. Nothing here is per request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Moved {
    /// The verb, as [`Route`] spells it: `Get`, `Post`.
    pub verb: String,
    /// The old path, as `from` wrote it.
    pub from: String,
    /// The route's current path pattern, which a redirect fills.
    pub to: String,
    /// `Class::method`, as [`Route`]'s handler.
    pub handler: String,
}

/// A request the door refused, which a dispatching program still runs for in
/// `rule:routing/a-gate-answers-around-every-handler`'s refusal mode.
///
/// Each case is one the door decides before the program exists, and
/// [`Self::status`] is the status the door answers it with when the program
/// does not answer it. `Core\Router::dispatch` reads it off the carrier
/// ([`crate::Inbound::refusal`]) and tells the gate the matching
/// `Core\Router\Refusal` case.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The verb is not a `Core\Http\Method` case: `501`.
    UnknownMethod,
    /// `rule:security/csrf-is-on-by-default`'s check refused the write: `403`.
    Csrf,
    /// The declared body length is over the server's cap: `413`.
    BodyTooLarge,
    /// The request's first run was stopped by its memory or CPU-time limit,
    /// and this is the second run, in a fresh isolate under the same limits:
    /// `500`. Not a refusal the door decides but one it answers the same way,
    /// so `dispatch` calls the gate's `failed` rather than `refused`.
    Limit,
}

impl Refusal {
    /// The status the door answers this refusal with.
    #[must_use]
    pub fn status(self) -> u16 {
        match self {
            Self::UnknownMethod => 501,
            Self::Csrf => 403,
            Self::BodyTooLarge => 413,
            Self::Limit => 500,
        }
    }
}

impl Routes {
    /// The table holding `rows`, in load order.
    #[must_use]
    pub fn new(rows: Vec<Route>) -> Self {
        let mut prefixes = Prefix::default();
        for (index, row) in rows.iter().enumerate() {
            prefixes.insert(&row.segments, index);
        }
        let longest = rows.iter().map(|row| row.segments.len()).max();
        Self {
            rows: rows.into_iter().map(Arc::new).collect(),
            prefixes,
            longest: longest.unwrap_or(0),
            absolute_links: false,
            dispatches: false,
            module_links: Vec::new(),
            moved: Vec::new(),
            moved_shapes: Vec::new(),
            moved_prefixes: Prefix::default(),
        }
    }

    /// The same table, with the old paths `moved`, each read once and indexed
    /// by its leading fixed segments as the rows are.
    #[must_use]
    pub fn with_moved(mut self, moved: Vec<Moved>) -> Self {
        let mut prefixes = Prefix::default();
        let shapes: Vec<MovedShape> = moved
            .iter()
            .map(|row| {
                let from = segments_of(&row.from);
                let rank = from.iter().map(Seg::rank).collect();
                MovedShape {
                    from,
                    to: segments_of(&row.to),
                    rank,
                }
            })
            .collect();
        for (index, shape) in shapes.iter().enumerate() {
            prefixes.insert(&shape.from, index);
        }
        self.longest = shapes
            .iter()
            .map(|shape| shape.from.len())
            .fold(self.longest, usize::max);
        self.moved = moved;
        self.moved_shapes = shapes;
        self.moved_prefixes = prefixes;
        self
    }

    /// The old path this method and this path name, and the current path it
    /// redirects to (`rule:routing/a-moved-route-redirects`).
    ///
    /// The door asks it **only once [`Self::match_request`] has answered
    /// `None`**, so a request a route claims pays nothing for it. The compiler
    /// keeps the old paths disjoint from the rows by shape. A capture is not
    /// converted here: the request to the current path converts it, and a
    /// segment it refuses is that request's `404`. Precedence among old paths
    /// is the rows' own, and `HEAD` matches an old path of a `Get` route.
    #[must_use]
    pub fn match_moved(&self, method: &str, path: &str) -> Option<Redirect<'_>> {
        if self.moved.is_empty() {
            return None;
        }
        let verb = if method.eq_ignore_ascii_case("HEAD") {
            "GET"
        } else {
            method
        };
        let request = Pieces::of(path, self.longest);
        let mut best: Option<(&MovedShape, usize, Captured<'_>)> = None;
        for index in candidates_in(&self.moved_prefixes, &request) {
            if !self.moved[index].verb.eq_ignore_ascii_case(verb) {
                continue;
            }
            let shape = &self.moved_shapes[index];
            let Some(filled) = fill_raw(&shape.from, &request) else {
                continue;
            };
            // Strictly better, so a tie is the old path loaded first.
            if best
                .as_ref()
                .is_none_or(|(winner, _, _)| shape.rank < winner.rank)
            {
                best = Some((shape, index, filled));
            }
        }
        let (_, index, filled) = best?;
        Some(Redirect {
            moved: &self.moved[index],
            path: write_raw(&self.moved_shapes[index].to, &filled)?,
        })
    }

    /// Every old path, in load order.
    #[must_use]
    pub fn moved(&self) -> &[Moved] {
        &self.moved
    }

    /// Every row whose leading fixed segments are `request`'s own, as indexes
    /// in load order — the only rows [`Route::fill`] could fill.
    fn candidates(&self, request: &Pieces<'_>) -> Vec<usize> {
        candidates_in(&self.prefixes, request)
    }

    /// The same table, declared by a unit that builds an absolute link.
    ///
    /// A builder rather than an argument, because it is the one fact here a
    /// route declaration does not carry: the compiler reads it off the call
    /// sites it resolved (`nvs_types::ExprTypeTable::links_absolutely`), and it
    /// rides on the table because a link resolves against exactly this table
    /// and crosses by exactly this channel.
    #[must_use]
    pub fn linking_absolutely(mut self) -> Self {
        self.absolute_links = true;
        self
    }

    /// Every row, in load order.
    #[must_use]
    pub fn rows(&self) -> &[Arc<Route>] {
        &self.rows
    }

    /// Whether the unit that declared this table builds an absolute link over a
    /// route name given as a string literal.
    ///
    /// Read at boot and never per request: it is
    /// `rule:routing/an-origin-is-per-mount-and-checked-at-boot`'s question,
    /// and the whole point of asking it at a mount's expansion is that nothing
    /// asks it while a request is being answered.
    #[must_use]
    pub fn absolute_links(&self) -> bool {
        self.absolute_links
    }

    /// The same table, declared by a unit that links to `handlers` in a folder
    /// with `links` and no `code` (`nvs_types::ExprTypeTable::module_links`).
    #[must_use]
    pub fn linking_to_modules(mut self, handlers: Vec<String>) -> Self {
        self.module_links = handlers;
        self
    }

    /// Every handler of another module the unit links to, sorted and once
    /// each. Read at boot and on each expansion, never per request: the server
    /// finds the mount that serves each one
    /// (`rule:routing/a-link-reaches-another-module`).
    #[must_use]
    pub fn module_links(&self) -> &[String] {
        &self.module_links
    }

    /// The same table, declared by a unit that calls `Core\Router::dispatch`
    /// (`nvs_types::routes::RouteTable::dispatches`).
    #[must_use]
    pub fn dispatching(mut self) -> Self {
        self.dispatches = true;
        self
    }

    /// Whether the unit that declared this table calls `Core\Router::dispatch`,
    /// which is what puts its requests in
    /// `rule:routing/a-gate-answers-around-every-handler`'s refusal mode: a
    /// request the door refuses still runs the program, with the [`Refusal`]
    /// on its carrier. A unit that dispatches by hand keeps the door's empty
    /// answers, because it would read a refused request as one with no route.
    #[must_use]
    pub fn dispatches(&self) -> bool {
        self.dispatches
    }

    /// The match: this method and this path against the whole table, once
    /// (`rule:routing/matched-once-before-the-handler`).
    ///
    /// `None` is "nothing matched", which is a served request like any other —
    /// nothing here dispatches and nothing here refuses. The `404`/`405` of
    /// `rule:routing/a-refused-verb-is-not-a-missing-path` is
    /// the *other* question, asked only once this one has answered `None`.
    ///
    /// **`HEAD` matches a route declared `Get`**, which is RFC 9110 § 9.3.2's
    /// own reading of the verb and is what `Core\Request::method` already
    /// answers with; a table that made them different would have the door and
    /// the program disagreeing about which handler a `HEAD` is for.
    ///
    /// **What it spends:** the captures of the best row so far beside those of
    /// the row that replaces it. The captures of one row are parts of the path
    /// that do not overlap, so that is at most twice the path. A caller whose
    /// path has no bound asks the memory limit for it first.
    #[must_use]
    pub fn match_request(&self, method: &str, path: &str) -> Option<Match> {
        let verb = if method.eq_ignore_ascii_case("HEAD") {
            "GET"
        } else {
            method
        };
        let request = Pieces::of(path, self.longest);
        let mut best: Option<(&Vec<u8>, Match)> = None;
        for index in self.candidates(&request) {
            let row = &self.rows[index];
            if !row.verb.eq_ignore_ascii_case(verb) {
                continue;
            }
            // Strictly better, so a tie is the row that was loaded first. It is
            // asked before the fill, which copies the text of each capture.
            if best
                .as_ref()
                .is_some_and(|(best_rank, _)| row.rank >= **best_rank)
            {
                continue;
            }
            let Some(params) = row.fill(&request) else {
                continue;
            };
            best = Some((
                &row.rank,
                Match {
                    route: Arc::clone(row),
                    index,
                    params,
                },
            ));
        }
        best.map(|(_, matched)| matched)
    }

    /// `rule:routing/a-refused-verb-is-not-a-missing-path`'s question: every verb
    /// this path claims, in load order.
    ///
    /// Empty is "no route claims this path at all" — the `404`. Non-empty is
    /// the `405`, and the list is the `Allow:` header RFC 9110 requires beside
    /// it. It is asked **only once [`Self::match_request`] has answered
    /// `None`**, so a served request never walks this.
    ///
    /// The same walk, with the verb filter dropped and the rank ignored: a row
    /// claims the path iff [`Route::fill`] fills it, which is what makes
    /// `rule:routing/a-trailing-segment-may-be-absent` fall out rather than needing a case — `/posts` and
    /// `/posts/3` against `/posts/{page?}` are both fills, so the shorter form
    /// cannot `404` while the longer one `405`s. A failed conversion is not a
    /// claim, on the match's own reading: a `uint` capture that the segment is not
    /// leaves the path unclaimed by that row, exactly as it leaves it unmatched.
    ///
    /// **`HEAD` is never synthesized into the answer**, although
    /// [`Self::match_request`] serves one from a row declared `Get`. The two
    /// agree without it: a `HEAD` against a path with a `Get` row *matched*, so
    /// this is never asked; and a path with no `Get` row does not serve `HEAD`
    /// either, so naming it in `Allow:` would advertise a method the door
    /// refuses. What the member answers is what the table declares.
    ///
    /// **What it spends:** the discarded captures of each row whose shape fits
    /// and whose verb is not in the answer yet, because it reuses `fill` rather
    /// than growing a second shape-only walk that would have to agree with it
    /// forever. One row's captures are held at a time, which is at most one copy
    /// of the path. That is on the `405` path only, where a response is being
    /// built regardless.
    #[must_use]
    pub fn methods_for(&self, path: &str) -> Vec<&str> {
        let request = Pieces::of(path, self.longest);
        let mut verbs: Vec<&str> = Vec::new();
        for index in self.candidates(&request) {
            let row = &self.rows[index];
            // Two rows may claim one path under one verb — a fixed segment and the
            // capture it beat — and `Allow: GET, GET` is not a header.
            if verbs
                .iter()
                .any(|verb| verb.eq_ignore_ascii_case(&row.verb))
            {
                continue;
            }
            if row.fill(&request).is_some() {
                verbs.push(&row.verb);
            }
        }
        verbs
    }
}

#[cfg(test)]
mod tests {
    use super::{Capture, CaptureConv, Decimal, Param, Routes};

    /// A path is split one segment past the table's longest one. A rest capture
    /// still takes every segment to the end, and a longer path is no match.
    #[test]
    fn a_path_longer_than_the_table_is_matched_whole() {
        let row = |path: &str| super::Route::new("Get", path, "A::b", None, vec![]);
        let table = Routes::new(vec![row("/{a}/{b}"), row("/files/{rest...}")]).with_moved(vec![
            super::Moved {
                verb: "Get".to_owned(),
                from: "/old/deep/down/{rest...}".to_owned(),
                to: "/files/{rest...}".to_owned(),
                handler: "A::b".to_owned(),
            },
        ]);
        let text = |path: &str| {
            let params = table.match_request("GET", path)?.params;
            match params.last() {
                Some((_, Param::Text(text))) => Some(text.clone()),
                _ => None,
            }
        };
        assert_eq!(text("/files/a//b/c/d/").as_deref(), Some("a//b/c/d/"));
        assert_eq!(text("/files//").as_deref(), Some("/"));
        assert_eq!(text("/files/"), None, "a rest capture is never empty");
        assert_eq!(text("/x/y").as_deref(), Some("y"));
        assert_eq!(text("/x/y/z"), None);
        assert_eq!(text("/x/y/z/1/2/3/4"), None);
        assert_eq!(table.methods_for("/files/a/b/c/d/e/f"), ["Get"]);
        assert!(table.methods_for("/x/y/z/1/2/3/4").is_empty());
        let moved = |path: &str| {
            table
                .match_moved("GET", path)
                .map(|redirect| redirect.path.clone())
        };
        assert_eq!(
            moved("/old/deep/down/a/b//c/").as_deref(),
            Some("/files/a/b//c/")
        );
        assert_eq!(moved("/old/deep/down/"), None);
    }

    /// A table of the shapes `rule:routing/path-grammar` admits, in a deliberately
    /// unhelpful load order: the capture rows come before the fixed segments
    /// they have to lose to.
    fn table() -> Routes {
        Routes::new(vec![
            super::Route::new(
                "Get",
                "/users/{id}",
                "App\\Users::show",
                Some("Core\\Audience::Public".to_owned()),
                vec![Capture {
                    name: "id".to_owned(),
                    conv: CaptureConv::Uint,
                }],
            ),
            super::Route::new("Get", "/users/new", "App\\Users::new", None, vec![]),
            super::Route::new("Post", "/users", "App\\Users::create", None, vec![]),
            super::Route::new(
                "Get",
                "/posts/{page?}",
                "App\\Posts::list",
                None,
                vec![Capture {
                    name: "page".to_owned(),
                    conv: CaptureConv::Uint,
                }],
            ),
            super::Route::new(
                "Get",
                "/files/{rest...}",
                "App\\Files::send",
                None,
                vec![Capture {
                    name: "rest".to_owned(),
                    conv: CaptureConv::Text,
                }],
            ),
            super::Route::new(
                "Get",
                "/{lang}/about",
                "App\\Pages::about",
                None,
                vec![Capture {
                    name: "lang".to_owned(),
                    conv: CaptureConv::OneOf(vec![
                        crate::commands::SetValue::Text("en".to_owned()),
                        crate::commands::SetValue::Text("de".to_owned()),
                    ]),
                }],
            ),
        ])
    }

    /// Rows hung at different depths of the prefix trie still compete on rank
    /// and then on load order, as one comparison over every row would have it.
    #[test]
    fn the_prefix_trie_keeps_precedence_across_its_depths() {
        let text = |name: &str| Capture {
            name: name.to_owned(),
            conv: CaptureConv::Text,
        };
        let routes = Routes::new(vec![
            super::Route::new("Get", "/{lang}/posts", "A::lang", None, vec![text("lang")]),
            super::Route::new("Get", "/en/{page}", "A::page", None, vec![text("page")]),
            super::Route::new("Get", "/en/{slug}", "A::slug", None, vec![text("slug")]),
            super::Route::new("Get", "/{rest...}", "A::rest", None, vec![text("rest")]),
        ]);
        let handler = |path: &str| {
            routes
                .match_request("GET", path)
                .map(|matched| matched.route().handler().to_owned())
        };
        // `/en/{page}` has its fixed segment earlier than `/{lang}/posts`.
        assert_eq!(handler("/en/posts").as_deref(), Some("A::page"));
        // A tie in rank goes to the row loaded first.
        assert_eq!(handler("/en/hello").as_deref(), Some("A::page"));
        // A row hung off the root still matches a request no fixed row claims.
        assert_eq!(handler("/de/posts").as_deref(), Some("A::lang"));
        assert_eq!(handler("/de/x/y").as_deref(), Some("A::rest"));
        assert_eq!(routes.methods_for("/en/posts"), vec!["Get"]);
    }

    /// `rule:routing/path-grammar`'s forms each match what they claim, and the verb selects among
    /// rows sharing a path.
    #[test]
    fn every_capture_form_matches_the_shape_its_grammar_declares() {
        let routes = table();
        let matched = routes.match_request("GET", "/users/42").expect("a match");
        assert_eq!(matched.pattern(), "/users/{id}");
        assert_eq!(matched.param("id"), Some(&Param::Uint(42)));

        assert_eq!(
            routes
                .match_request("GET", "/posts")
                .expect("an absent optional")
                .params(),
            &[]
        );
        assert_eq!(
            routes
                .match_request("GET", "/posts/3")
                .expect("a filled optional")
                .param("page"),
            Some(&Param::Uint(3))
        );
        assert_eq!(
            routes
                .match_request("GET", "/files/a/b/c.png")
                .expect("a catch-all")
                .param("rest"),
            Some(&Param::Text("a/b/c.png".to_owned()))
        );
        assert_eq!(
            routes
                .match_request("POST", "/users")
                .expect("the verb selects")
                .route()
                .handler(),
            "App\\Users::create"
        );
        assert!(routes.match_request("DELETE", "/users").is_none());
    }

    /// `rule:routing/precedence-is-structural`, and its "a failed conversion is
    /// not a match" — both
    /// asserted where the answer is a *different* row rather than nothing, so a
    /// matcher that took the first shape-wise hit fails here.
    #[test]
    fn a_fixed_segment_beats_a_capture_and_a_failed_conversion_is_a_miss() {
        let routes = table();
        assert_eq!(
            routes
                .match_request("GET", "/users/new")
                .expect("the fixed-segment row")
                .route()
                .handler(),
            "App\\Users::new"
        );
        // `/users/{id}` is `uint` and `/users/new` is spelled differently, so
        // nothing in the table claims this path.
        assert!(routes.match_request("GET", "/users/-1").is_none());
        assert!(routes.match_request("GET", "/en/about").is_some());
        // `rule:routing/a-capture-narrows-to-a-closed-set`: `fr` is not a value the union declares.
        assert!(routes.match_request("GET", "/fr/about").is_none());
    }

    /// A route is matched whole: neither a prefix of one nor a path with an
    /// empty segment where a capture is declared.
    #[test]
    fn a_partial_path_and_an_empty_segment_are_both_misses() {
        let routes = table();
        assert!(routes.match_request("GET", "/users").is_none());
        assert!(routes.match_request("GET", "/users/42/edit").is_none());
        assert!(routes.match_request("GET", "/users/").is_none());
        assert!(routes.match_request("GET", "//about").is_none());
    }

    /// RFC 9110 § 9.3.2, and the reason `Core\Request::method` answers `Get`
    /// for one: a `HEAD` is a `GET` that stops at the head.
    #[test]
    fn head_matches_a_route_declared_get() {
        let matched = table().match_request("HEAD", "/users/7").expect("a match");
        assert_eq!(matched.param("id"), Some(&Param::Uint(7)));
    }

    /// `rule:routing/a-refused-verb-is-not-a-missing-path`'s two answers, asked
    /// of the same table the match walks: empty is
    /// the `404` and non-empty is the `405`'s `Allow:`, with both bounds named
    /// together so a member that claimed everything or nothing fails here.
    #[test]
    fn methods_for_answers_the_verbs_a_path_claims_and_nothing_where_none_does() {
        let routes = table();
        // The `405`: the path is claimed, just not under the verb asked for.
        assert!(routes.match_request("GET", "/users").is_none());
        assert_eq!(routes.methods_for("/users"), vec!["Post"]);
        // The `404`: nothing in the table claims this path at all…
        assert!(routes.methods_for("/nothing/here").is_empty());
        // …including the path whose *shape* fits and whose conversion does
        // not, which the match counts as a miss and so does this.
        assert!(routes.methods_for("/users/-1").is_empty());
        // No `HEAD` is invented beside the `Get` it would be served from.
        assert_eq!(routes.methods_for("/users/42"), vec!["Get"]);
    }

    /// `rule:routing/a-trailing-segment-may-be-absent`, stated as the agreement it exists to force: the
    /// two forms of a terminal node answer the same verbs, so the shorter one
    /// cannot `404` while the longer one `405`s.
    #[test]
    fn both_forms_of_an_optional_capture_claim_the_same_verbs() {
        let routes = table();
        assert_eq!(routes.methods_for("/posts"), vec!["Get"]);
        assert_eq!(routes.methods_for("/posts"), routes.methods_for("/posts/3"));
    }

    /// The answer is the *verbs*, once each and in load order — not one entry
    /// per row, which the fixed-segment-beats-a-capture table would otherwise make
    /// into `Allow: GET, GET`.
    #[test]
    fn a_paths_verbs_are_reported_once_each_in_load_order() {
        let text = |name: &str| {
            vec![Capture {
                name: name.to_owned(),
                conv: CaptureConv::Text,
            }]
        };
        let routes = Routes::new(vec![
            super::Route::new(
                "Delete",
                "/users/{id}",
                "App\\Users::destroy",
                None,
                text("id"),
            ),
            super::Route::new("Get", "/users/{id}", "App\\Users::show", None, text("id")),
            super::Route::new("Get", "/users/me", "App\\Users::me", None, vec![]),
        ]);
        assert_eq!(routes.methods_for("/users/me"), vec!["Delete", "Get"]);
    }

    /// The class-typed capture's half of
    /// `rule:routing/a-capture-narrows-to-a-closed-set`, on the side that runs at the
    /// door: the segment matches on **shape**, and the class name travels
    /// beside its text rather than this walk reaching a `parse`.
    ///
    /// Both halves named together, because a matcher that converted here would
    /// pass the first assertion and fail the second — and converting here is
    /// what `rule:security/route-capture-is-laundered-by-its-type` forbids,
    /// since a match runs at the door ahead of everything that rate-limits the
    /// request that reached it. `nvs_stdlib::router`'s `capture_value` is the
    /// binding site that converts instead.
    #[test]
    fn a_parses_capture_matches_on_shape_and_crosses_as_the_class_and_its_text() {
        let routes = Routes::new(vec![super::Route::new(
            "Get",
            "/deploy/{target}",
            "App\\Deploys::show",
            None,
            vec![Capture {
                name: "target".to_owned(),
                conv: CaptureConv::Parses("App\\Slug".to_owned()),
            }],
        )]);
        let matched = |path: &str| routes.match_request("GET", path);
        let crossed = |text: &str| {
            Some(Param::Parses {
                class: "App\\Slug".to_owned(),
                text: text.to_owned(),
            })
        };

        assert_eq!(
            matched("/deploy/prod").expect("a match").param("target"),
            crossed("prod").as_ref()
        );

        // A segment no slug could be matches too: this walk holds no class
        // table to ask, so shape is the whole of what it decides. The segment
        // also crosses undecoded, which is the second thing the binding site
        // owns — a converted capture is read out of the raw segment here.
        assert_eq!(
            matched("/deploy/%20!!").expect("a match").param("target"),
            crossed("%20!!").as_ref(),
            "the segment crosses as it arrived, converted by nothing"
        );

        // Shape is what it narrows on, and it still narrows: one capture is
        // one segment, and a path with another segment on it is a different
        // route rather than a longer value.
        assert!(matched("/deploy/prod/eu").is_none());
        assert!(matched("/deploy").is_none());
    }

    /// `rule:routing/a-capture-narrows-to-a-closed-set`'s narrowing, for the
    /// type whose reader this crate owns: a `decimal`
    /// capture converts, and a segment that is not one is **no match** rather
    /// than text handed to a handler that declared a number.
    ///
    /// Both sides named together, because a conversion that refused everything
    /// would pass either half alone. The refused half is the point: a matcher
    /// that handed every segment over as text passes the first assertion and
    /// fails the rest.
    #[test]
    fn a_decimal_capture_converts_and_refuses_what_is_not_one() {
        let routes = Routes::new(vec![super::Route::new(
            "Get",
            "/orders/{total}",
            "App\\Orders::show",
            None,
            vec![Capture {
                name: "total".to_owned(),
                conv: CaptureConv::Decimal,
            }],
        )]);
        let matched = |path: &str| routes.match_request("GET", path);

        // The value, not the text: `19.90` keeps its scale, and an integral
        // segment is a decimal too.
        assert_eq!(
            matched("/orders/19.90").expect("a match").param("total"),
            Some(&Param::Decimal(Decimal::parse("19.90").expect("a decimal")))
        );
        assert_eq!(
            matched("/orders/-7").expect("a match").param("total"),
            Some(&Param::Decimal(Decimal::parse("-7").expect("a decimal")))
        );

        // The grammar admitted is `rule:types/conversion`'s whole literal and not a
        // narrower one this arm picked: an exponent is a decimal literal, so a
        // segment written that way matches. Asserted because delegating is the
        // rule here — a hand-written `[0-9.]` check would pass every other line
        // of this test and fail this one.
        assert!(matched("/orders/1e3").is_some());

        // Refused, and the row is the only one in the table, so a refusal is a
        // miss: the segment is not a decimal literal, is one with something
        // stuck to it, or is empty. `parse` decides all of them — this arm
        // never spells the grammar out a second time.
        for segment in ["abc", "19.90usd", "", " 1"] {
            assert!(
                matched(&format!("/orders/{segment}")).is_none(),
                "`{segment}` is not a decimal literal and must not match"
            );
        }
    }

    /// A `bool` query value has one spelling per value: `1` and `0`.
    #[test]
    fn a_bool_query_value_reads_1_and_0_and_nothing_else() {
        let conv = CaptureConv::Bool(None);
        assert_eq!(conv.convert("1"), Some(Param::Bool(true)));
        assert_eq!(conv.convert("0"), Some(Param::Bool(false)));
        for text in [
            "true", "false", "on", "off", "yes", "", "01", "10", " 1", "1 ", "-0", "2",
        ] {
            assert_eq!(
                conv.convert(text),
                None,
                "`{text}` is not a `bool` query value"
            );
        }
    }

    /// `true` and `false` are each one value, so each admits its own digit only.
    #[test]
    fn a_bool_query_value_of_a_single_value_type_admits_its_own_digit() {
        let yes = CaptureConv::Bool(Some(true));
        assert_eq!(yes.convert("1"), Some(Param::Bool(true)));
        assert_eq!(yes.convert("0"), None);
        assert_eq!(yes.convert("true"), None);
        let no = CaptureConv::Bool(Some(false));
        assert_eq!(no.convert("0"), Some(Param::Bool(false)));
        assert_eq!(no.convert("1"), None);
        assert_eq!(no.convert("false"), None);
    }

    /// The same narrowing for the type whose class this crate does *not* own: a
    /// `Core\Uuid` capture converts to the sixteen octets, and a segment that is
    /// not RFC 9562 § 4's canonical form is **no match** rather than text handed
    /// to a handler that declared an identifier.
    ///
    /// Both sides named together, for the `decimal` case's reason. The refused
    /// half is what the placement buys: [`crate::uuid`] puts the parse on this
    /// side of the walk, so a segment that is not one is a miss here rather
    /// than text handed to the crate above.
    #[test]
    fn a_uuid_capture_converts_and_refuses_what_is_not_one() {
        let routes = Routes::new(vec![super::Route::new(
            "Get",
            "/tenants/{tenant}",
            "App\\Tenants::show",
            None,
            vec![Capture {
                name: "tenant".to_owned(),
                conv: CaptureConv::Uuid,
            }],
        )]);
        let matched = |path: &str| routes.match_request("GET", path);

        // The octets, not the text: what crosses is what
        // `nvs_stdlib::uuid::of_octets` takes, so the program is handed a value
        // with a type rather than 36 characters it would read a second time.
        assert_eq!(
            matched("/tenants/0fb0bc5c-4e24-4e4e-8e1e-6a6b8a0e1b2c")
                .expect("a match")
                .param("tenant"),
            Some(&Param::Uuid([
                0x0f, 0xb0, 0xbc, 0x5c, 0x4e, 0x24, 0x4e, 0x4e, 0x8e, 0x1e, 0x6a, 0x6b, 0x8a, 0x0e,
                0x1b, 0x2c
            ]))
        );

        // Refused, and the row is the only one in the table, so a refusal is a
        // miss. The non-canonical spellings of a *valid* UUID are named among
        // them because a route that accepted those would key on two strings
        // that are one identity, which is the whole of why `Core\Uuid`'s reader
        // is strict.
        for segment in [
            "not-a-uuid",
            "0fb0bc5c4e244e4e8e1e6a6b8a0e1b2c",
            "urn:uuid:0fb0bc5c-4e24-4e4e-8e1e-6a6b8a0e1b2c",
            "",
        ] {
            assert!(
                matched(&format!("/tenants/{segment}")).is_none(),
                "`{segment}` is not a canonical UUID and must not match"
            );
        }
    }

    /// One row with one capture of `conv`, matched against `/at/{segment}`.
    fn time_matched(conv: CaptureConv, segment: &str) -> Option<Param> {
        let routes = Routes::new(vec![super::Route::new(
            "Get",
            "/at/{when}",
            "App\\Calendar::show",
            None,
            vec![Capture {
                name: "when".to_owned(),
                conv,
            }],
        )]);
        routes
            .match_request("GET", &format!("/at/{segment}"))
            .and_then(|matched| matched.param("when").cloned())
    }

    /// A `Date` capture converts `YYYY-MM-DD` and nothing else, so a segment
    /// that is not a date is no match.
    #[test]
    fn time_capture_date_converts_and_refuses_what_is_not_one() {
        assert_eq!(
            time_matched(CaptureConv::Date, "2026-01-05"),
            Some(Param::Date(jiff::civil::date(2026, 1, 5)))
        );
        for segment in [
            "2026-1-05",
            "2026-02-30",
            "20260105",
            "2026-01-05T00:00",
            "today",
            "",
        ] {
            assert_eq!(
                time_matched(CaptureConv::Date, segment),
                None,
                "`{segment}` is not a date and must not match"
            );
        }
    }

    /// A `TimeOfDay` capture converts `HH:MM`, `HH:MM:SS` and a fraction.
    #[test]
    fn time_capture_time_of_day_converts_and_refuses_what_is_not_one() {
        assert_eq!(
            time_matched(CaptureConv::TimeOfDay, "08:30"),
            Some(Param::TimeOfDay(jiff::civil::time(8, 30, 0, 0)))
        );
        assert_eq!(
            time_matched(CaptureConv::TimeOfDay, "23:59:59.5"),
            Some(Param::TimeOfDay(jiff::civil::time(23, 59, 59, 500_000_000)))
        );
        for segment in ["24:00", "8:30", "08:60", "08:30:60", "0830", "noon"] {
            assert_eq!(
                time_matched(CaptureConv::TimeOfDay, segment),
                None,
                "`{segment}` is not a time of day and must not match"
            );
        }
    }

    /// An `Instant` capture needs a date, a time and `Z` or an offset.
    #[test]
    fn time_capture_instant_converts_and_refuses_what_is_not_one() {
        let at: jiff::Timestamp = "2026-01-05T07:30:00Z".parse().expect("an instant");
        assert_eq!(
            time_matched(CaptureConv::Instant, "2026-01-05T07:30:00Z"),
            Some(Param::Instant(at))
        );
        assert_eq!(
            time_matched(CaptureConv::Instant, "2026-01-05T08:30:00+01:00"),
            Some(Param::Instant(at))
        );
        for segment in [
            "2026-01-05T07:30:00",
            "2026-01-05",
            "2026-01-05t07:30:00Z",
            "1767598200",
        ] {
            assert_eq!(
                time_matched(CaptureConv::Instant, segment),
                None,
                "`{segment}` is not an instant and must not match"
            );
        }
    }

    /// A `DateTime` value needs its `[Zone]`, because nothing else names one.
    /// The offset before it picks one moment, and the zone must have it.
    #[test]
    #[cfg_attr(miri, ignore = "`jiff` finds no time zone database under Miri")]
    fn time_capture_datetime_reads_its_offset_and_zone() {
        let conv = CaptureConv::DateTime;
        let Some(Param::DateTime(at)) = conv.convert("2026-01-05T08:30:00+01:00[Europe/Vienna]")
        else {
            panic!("a zoned time converts");
        };
        assert_eq!(at.timestamp().to_string(), "2026-01-05T07:30:00Z");
        assert_eq!(at.time_zone().iana_name(), Some("Europe/Vienna"));
        // Without an offset the local time is placed in the zone.
        assert!(conv.convert("2026-01-05T08:30:00[Europe/Vienna]").is_some());
        for text in [
            "2026-01-05T08:30:00",
            "2026-01-05T08:30:00+01:00",
            "2026-01-05T08:30:00Z",
            "2026-01-05T08:30:00+02:00[Europe/Vienna]",
            "2026-01-05T08:30:00[Mars/Olympus]",
            &format!("2026-01-05T08:30:00[{}]", "A".repeat(4096)),
        ] {
            assert_eq!(conv.convert(text), None, "`{text}` is not a zoned time");
        }
    }

    /// A time capture is read as the segment arrived, so a percent-encoded
    /// byte is never decoded into a digit or a `:`.
    #[test]
    fn time_capture_reads_the_segment_as_it_arrived() {
        assert_eq!(time_matched(CaptureConv::Date, "2026-01-0%35"), None);
        assert_eq!(time_matched(CaptureConv::TimeOfDay, "08%3A30"), None);
        assert_eq!(
            time_matched(CaptureConv::Instant, "2026-01-05T07%3A30%3A00Z"),
            None
        );
        assert!(time_matched(CaptureConv::TimeOfDay, "08:30").is_some());
    }

    /// `rule:routing/a-refused-verb-is-not-a-missing-path`'s two answers as the
    /// *decision* taken over them: a miss is the `404`
    /// exactly where nothing claims the path, and the `405` otherwise, with the
    /// answer spelling the `Allow:` RFC 9110 requires beside it.
    ///
    /// **Filed here rather than in `nvs-server`.**
    /// `rule:routing/the-servers-match-dispatches-nothing` forbids the door to send
    /// either status — "the program may still serve the request however it
    /// likes, because nothing here dispatches" — and a door that refused a miss
    /// would refuse every request of a program declaring no `#[Route]` at all,
    /// since an empty table claims no path. So both answers are a computation
    /// *this* table performs and the program sends, and this is the only crate
    /// where the claim can be asserted against something that exists.
    #[test]
    fn no_methods_for_a_path_is_404_and_some_is_405_with_allow() {
        let routes = table();
        // What a sender does with the answer, written out once here because
        // nothing in this crate does it: the status, and the field value that
        // rides beside a `405`. The `expect` is the rule's calling order — the walk
        // is asked *only* once the match has answered `None`.
        let answer = |verb: &str, path: &str| {
            assert!(
                routes.match_request(verb, path).is_none(),
                "{verb} {path} matched; the refused-verb check runs only after a miss"
            );
            let verbs = routes.methods_for(path);
            if verbs.is_empty() {
                (404, String::new())
            } else {
                (405, verbs.join(", "))
            }
        };

        // The `405`: the path is claimed, under verbs the header now names.
        assert_eq!(answer("DELETE", "/users/42"), (405, "Get".to_owned()));
        assert_eq!(answer("GET", "/users"), (405, "Post".to_owned()));
        assert_eq!(answer("PUT", "/files/a/b.png"), (405, "Get".to_owned()));
        assert_eq!(answer("POST", "/en/about"), (405, "Get".to_owned()));

        // The `404`, and each way a path goes unclaimed: no row's shape
        // fits it, or a shape fits under a conversion the segment fails —
        // whether that conversion is a number or a closed set.
        assert_eq!(answer("GET", "/nothing/here"), (404, String::new()));
        assert_eq!(answer("GET", "/users/-1"), (404, String::new()));
        assert_eq!(answer("GET", "/fr/about"), (404, String::new()));

        // The other side of the bound: a `405` is a *refused* verb rather than
        // an unknown path, so each of those paths is served under the verb it
        // declares. A member answering `405` for everything passes the block
        // above and fails here.
        assert!(routes.match_request("GET", "/users/42").is_some());
        assert!(routes.match_request("POST", "/users").is_some());
        assert!(routes.match_request("GET", "/files/a/b.png").is_some());
        assert!(routes.match_request("GET", "/en/about").is_some());
    }

    /// `rule:routing/a-moved-route-redirects`'s old paths, grouped so `cargo
    /// test --lib moved` selects every one of them by its path.
    mod moved {
        use super::super::{Moved, Route};
        use super::{Capture, CaptureConv, Routes, table};

        /// A table with one route and two old paths, as a renamed module has them.
        fn moved_table() -> Routes {
            let moved = |verb: &str, from: &str, to: &str| Moved {
                verb: verb.to_owned(),
                from: from.to_owned(),
                to: to.to_owned(),
                handler: "App\\People::show".to_owned(),
            };
            Routes::new(vec![
                Route::new("Get", "/users/new", "App\\Users::new", None, vec![]),
                Route::new(
                    "Get",
                    "/people/{id}",
                    "App\\People::show",
                    None,
                    vec![Capture {
                        name: "id".to_owned(),
                        conv: CaptureConv::Uint,
                    }],
                ),
            ])
            .with_moved(vec![
                moved("Get", "/users/{id}", "/people/{id}"),
                moved("Post", "/archive/{year}/{page?}", "/posts/{year}/{page?}"),
                moved("Get", "/old-files/{rest...}", "/files/{rest...}"),
            ])
        }

        /// `rule:routing/a-moved-route-redirects`: the route table never answers
        /// with an old path, and an old path is found only where no route claims
        /// the request.
        // covers: lang:attributes/core-route-moved-an-old-path-that-redirects
        #[test]
        fn a_moved_row_matches_only_after_a_miss() {
            let routes = moved_table();
            assert!(routes.match_request("GET", "/users/7").is_none());
            assert!(routes.methods_for("/users/7").is_empty());
            let redirect = routes.match_moved("GET", "/users/7").expect("an old path");
            assert_eq!(redirect.pattern(), "/users/{id}");
            assert_eq!(redirect.location("", ""), "/people/7");
            // `HEAD` matches the old path of a `Get` route, and another verb does not.
            assert!(routes.match_moved("HEAD", "/users/7").is_some());
            assert!(routes.match_moved("POST", "/users/7").is_none());
            // A route wins: the door asks for an old path only after this missed.
            assert!(routes.match_request("GET", "/users/new").is_some());
            // A table with no old paths answers `None` at once.
            assert!(table().match_moved("GET", "/users/7").is_none());
        }

        /// The segments are copied as they arrived, never decoded or converted, and
        /// the query follows them unchanged.
        #[test]
        fn a_moved_location_copies_the_raw_segments_and_the_query() {
            let routes = moved_table();
            let redirect = routes
                .match_moved("GET", "/users/a%2Fb")
                .expect("an old path");
            assert_eq!(redirect.location("", "x=%20&y"), "/people/a%2Fb?x=%20&y");
            let rest = routes
                .match_moved("GET", "/old-files/a/b%20c.png")
                .expect("an old path");
            assert_eq!(rest.location("", ""), "/files/a/b%20c.png");
        }

        /// A browser reads `\` as `/` and drops a tab, so a capture with either, or
        /// a rest capture with an empty piece first in `to`, would name another
        /// site. Such a request is not redirected.
        #[test]
        fn a_moved_location_never_names_another_site() {
            let moved = |verb: &str, from: &str, to: &str| Moved {
                verb: verb.to_owned(),
                from: from.to_owned(),
                to: to.to_owned(),
                handler: "App\\Pages::show".to_owned(),
            };
            let routes = Routes::new(vec![]).with_moved(vec![
                moved("Get", "/old/{name}", "/{name}"),
                moved("Get", "/files/{path...}", "/{path...}"),
            ]);
            for path in [
                "/old/\\evil.example",
                "/old/\\\\evil.example",
                "/old/\t\\evil.example",
                "/files/\\evil.example",
                "/files//evil.example",
            ] {
                assert!(routes.match_moved("GET", path).is_none(), "{path:?}");
            }
            let encoded = routes
                .match_moved("GET", "/old/%5Cevil.example")
                .expect("an old path");
            assert_eq!(encoded.location("", ""), "/%5Cevil.example");
            let plain = routes
                .match_moved("GET", "/files/a/b")
                .expect("an old path");
            assert_eq!(plain.location("", ""), "/a/b");
            // A mount at the root written `/` adds no second `/`.
            assert_eq!(plain.location("/", ""), "/a/b");
        }

        /// `Location` starts with the prefix the mount stripped.
        #[test]
        fn a_moved_location_keeps_the_mount_prefix() {
            let routes = moved_table();
            let redirect = routes.match_moved("GET", "/users/7").expect("an old path");
            assert_eq!(
                redirect.location("/blog", "page=2"),
                "/blog/people/7?page=2"
            );
        }

        /// An optional capture the request did not send is not written either.
        #[test]
        fn an_absent_optional_capture_stays_absent() {
            let routes = moved_table();
            let absent = routes
                .match_moved("POST", "/archive/2026")
                .expect("an old path");
            assert_eq!(absent.location("", ""), "/posts/2026");
            let trailing = routes
                .match_moved("POST", "/archive/2026/")
                .expect("an old path");
            assert_eq!(trailing.location("", ""), "/posts/2026");
            let present = routes
                .match_moved("POST", "/archive/2026/3")
                .expect("an old path");
            assert_eq!(present.location("", ""), "/posts/2026/3");
        }
    }
}
