//! `rule:tooling/commands-are-compiled`'s
//! command table, as a *running* program sees it: the rows the compiler built,
//! carried on the request's own context.
//!
//! # Why the table is a runtime value at all
//!
//! `rule:tooling/commands-are-compiled` says `Core\Command::help` and `::run` are **generated from the table**,
//! and the table is a compile product — `nvs_types::commands::CommandTable`,
//! built by the same discovery scan (`rule:programs/autoload`) `rule:routing/routes-are-compiled-not-registered`'s routes are. The alternative
//! this rejects is answering those members while checking, which is what
//! `Core\Program::classes` does: `help` takes a
//! `?string $name` a program is free to compute, so an expansion would have to
//! fold every page the program could ask for and index them, and `run` reads
//! the process's own argument vector, which no compile-time answer can hold.
//!
//! So the rows cross instead, and they cross as **strings and one closed enum**
//! — the same decision `nvs_types::commands::Command`'s own docs make about
//! crossing into `nvs-ir`, with [`ArgConv`] the one thing a matcher needs that
//! no string spells: which conversion the checker picked for a parameter.
//! Nothing below this line learns that a compiler exists: this crate has no
//! `nvs-types` dependency and could not name one of its types if it wanted to.
//!
//! # Where it is installed, and what a context without one means
//!
//! Written onto [`crate::Ctx`] before the program runs, by whoever compiled it
//! — `nvs run` today — exactly as the configuration snapshot and the origin are,
//! and never rewritten during the run. A context with no table is a program
//! that declared no `#[Command]`, which is `rule:tooling/commands-are-compiled`'s "a program with no `#[Command]`
//! builds no table, runs no scan, and pays nothing" as a member sees it, and it
//! is also every context nobody installed one on. Both answer the same way, so
//! there is one case to write rather than two.
//!
//! **What it spends:** one `Arc` clone per request, over one `String` per name,
//! `about:`, spelling and declared default the program wrote — tens of them for
//! a CLI, and nothing at all for a program with no command. O(in-flight
//! requests), per
//! `rule:programs/memory-priority`.
//!
//! # Every conversion `rule:tooling/commands-are-compiled` admits is on the table
//!
//! Including the one `rule:routing/a-capture-narrows-to-a-closed-set` spells as a union: `Log::Level::Warn|Log::Level::Error`
//! crosses as [`ArgConv::Enum`] carrying those two cases, because the two
//! questions a subset raises — which word, and what it becomes — are the ones
//! that arm already answers for a whole enum, so a subset is those same pairs
//! with the cases the union did not name dropped. The filter is
//! `nvs_types::commands`'s, where `rule:tooling/commands-are-compiled` owns the spelling;
//! `nvs_types::routes::closed_set` still answers `None` for such a union on
//! purpose, since it also serves
//! `rule:routing/a-capture-narrows-to-a-closed-set`'s route captures, whose
//! spelling is `Core\Router::match`'s to decide.

/// What an argument's text becomes before the handler is called.
///
/// `rule:tooling/commands-are-compiled`'s "a matched value's type comes from the parameter" as the *one* fact
/// about that type which crosses: not the type, but the conversion the checker
/// already picked for it. `nvs_types::commands::ArgConv` is where the choice is
/// made and is the home of the rule; this is the same closed set with the
/// compiler's types taken off it.
/// Not `Copy` since [`Self::OneOf`] carries its set; `nvs_types::commands::
/// ArgConv`'s own note is the home of why that costs nothing.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ArgConv {
    /// `string` — the argument's own text, unconverted and `tainted`.
    Text,
    /// `bool` — `rule:tooling/commands-are-compiled`'s flag, which an option is given by being *written* rather
    /// than by carrying text. A positional declared `bool` has no such spelling
    /// to be written, so it reads the words `true` and `false`.
    Flag,
    /// `int` — a signed decimal, and a usage error where the text is not one.
    Int,
    /// `uint` — as [`Self::Int`], and a usage error where the number is
    /// negative.
    Uint,
    /// `decimal` — `rule:types/decimal`'s exact number, and a usage error where the text is
    /// not one. [`crate::decimal`]'s parse is the whole grammar, which is the
    /// same one a route capture is narrowed by.
    Decimal,
    /// `Core\Uuid` — RFC 9562 § 4's canonical form, and a usage error for
    /// anything else. [`crate::uuid`] is that parse's one home, so a word a
    /// command line supplies and a segment a route matches are admitted by one
    /// grammar rather than by two that agree today.
    Uuid,
    /// `Core\Time\Date` — [`crate::iso::date`]'s text, and a usage error for
    /// anything else. [`crate::iso`] is the grammar `Date::fromIso` and a route
    /// capture read, so the three cannot come to disagree.
    Date,
    /// `Core\Time\TimeOfDay` — [`crate::iso::time_of_day`]'s text.
    TimeOfDay,
    /// `Core\Time\Instant` — [`crate::iso::instant`]'s text.
    Instant,
    /// `Core\Time\DateTime` — [`crate::iso::zoned`]'s text, with its `[Zone]`.
    DateTime,
    /// A class implementing `Parses` — the argument's text through that class's
    /// own `parse`, and a usage error carrying what the parse said where it
    /// refused. The name is the label that call is made through.
    ///
    /// **This is the one home of where a conversion path may reach a compiled
    /// `parse`, because only one of the two paths may.** The reach is
    /// [`crate::call_static`] over `Class::parse`, which is the same route
    /// `Core\Command::run` already takes to the handler: a command argument
    /// converts inside a program whose class table is armed and whose own code
    /// is about to run regardless.
    ///
    /// It is `parse` and never `rule:expressions/try-parse`'s twin. That twin
    /// is a default on a compiler-declared interface, and `nvs_types::layout`
    /// enters no method for one of those, so an implementor inherits nothing a
    /// descriptor's method table could name. Catching the throw at this
    /// boundary *is* what that rule says `tryParse` does — and a command line
    /// is input, so a word the class refuses is a usage error rather than a
    /// throw, which is [`Self::OneOf`]'s rule reached from the other side.
    ///
    /// **[`crate::routes::CaptureConv`] has no such arm and is not to gain one.**
    /// A route matches at the door: `nvs-server`'s matching step holds no
    /// context at all, and `nvs-cli`'s runner matches before the compiled unit
    /// is installed on one, so there is no class table to resolve the label in.
    /// Arming one earlier is the smaller half of the reason. The larger half is
    /// that an implementor's `parse` would then be application-authored code
    /// over the request path running before anything rate-limits it — the
    /// security objection `rule:routing/a-capture-narrows-to-a-closed-set`
    /// already makes to a regex constraint, and a `parse` body is strictly more
    /// than a regex. So the router narrows on the conversions it reads natively
    /// and a route capture converts at its binding site, where a segment the
    /// class refuses is a `400`; [`crate::routes::CaptureConv::Parses`] is this
    /// arm's other half, carrying the segment and the class to that site and
    /// converting nothing on the way.
    Parses(String),
    /// `rule:routing/a-capture-narrows-to-a-closed-set`'s closed set: each
    /// value a set of allowed values admits, in the order the union declares
    /// them, and a usage error for anything else — a command line is input, so
    /// a word outside the set is never a throw. A lone single-value type is the
    /// set with one member.
    ///
    /// The handler receives the [`SetValue`] and never the word, because the
    /// parameter's slot has the type of the value: a text in the slot of an
    /// `int` would be read as a number.
    OneOf(Vec<SetValue>),
    /// An enum, or the subset of one `rule:routing/a-capture-narrows-to-a-closed-set` spells as a union of its cases: every
    /// admitted case as the word a command line writes it with and the value
    /// that word becomes, ascending by value, with the enum's own name beside
    /// them.
    ///
    /// **The word is the case name and the value is the case's backing
    /// integer**, both decided in `nvs_types::commands::ArgConv::Enum`, which is
    /// the home of why. What this side is for is the consequence: a case is
    /// its integer under the enum tag by the time it is a
    /// [`Value`](crate::Value) (`rule:enums/representation`), so the
    /// conversion constructs nothing and reaches no class descriptor — the set
    /// that crosses *is* the answer, exactly as [`Self::OneOf`]'s is.
    ///
    /// The class is the half [`Self::OneOf`] has not got, and both readers of
    /// this row want it: `rule:tooling/commands-are-compiled`'s usage line and the refusal, each of
    /// which says what the words are cases of.
    Enum {
        /// The enum's declared name.
        class: String,
        /// Every case: the word, and the value it becomes. Ascending by value —
        /// the compiler sorted them, because the map it read has no declaration
        /// order and a message has to read the same on two builds.
        cases: Vec<(String, CaseValue)>,
    },
    /// `array<string>` on the last positional parameter: every positional
    /// word left once the arguments before it are filled, and an empty array
    /// when none is left
    /// (`rule:tooling/a-parameter-is-an-argument-unless-it-is-an-option`).
    Words,
    /// A parameter whose declared type reaches no conversion — a type `rule:tooling/commands-are-compiled` does
    /// not admit, or a union naming cases of two different enums, which leaves
    /// no enum for a word to be a case of.
    ///
    /// The compiler refuses such a parameter where it is written, an
    /// `#[Option]` and a positional alike, so a row carrying this is a table
    /// the compiler did not check. `Core\Command::run` answers it as an engine
    /// fault, before any word is matched.
    Unconverted,
}

/// One member of a set of allowed values, with the type the parameter's slot
/// has: `"en"` is text, `1` is an `int` and `true` is a `bool`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SetValue {
    /// A single `string` value.
    Text(String),
    /// A single `int` value.
    Int(i64),
    /// `true` or `false`, which only a command's argument has. A query value
    /// of these types is [`crate::routes::CaptureConv::Bool`].
    Bool(bool),
}

impl SetValue {
    /// The member of `set` that `text` spells, or `None`. A number has one
    /// spelling, so `01` is not `1`.
    #[must_use]
    pub fn find<'a>(set: &'a [Self], text: &str) -> Option<&'a Self> {
        set.iter().find(|value| match value {
            Self::Text(admitted) => admitted == text,
            Self::Int(_) | Self::Bool(_) => value.to_string() == text,
        })
    }
}

impl std::fmt::Display for SetValue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Text(text) => f.write_str(text),
            Self::Int(number) => write!(f, "{number}"),
            Self::Bool(value) => write!(f, "{value}"),
        }
    }
}

/// One enum case's constant value, in `rule:enums/one-backing-type`'s own two integer types.
///
/// `nvs_types::enums::EnumValue` as a running program holds it, and **not**
/// widened to the `i128` [`crate::object::EnumCases`] holds. The two carry the
/// same numbers for opposite reasons: that one answers a *membership test* over
/// a roster, where one field for both backings is what makes a binary search
/// one search; this one is handed straight to [`Value::int`](crate::Value::int)
/// or [`Value::uint`](crate::Value::uint), so a widened number would have to be
/// narrowed back at the one point where guessing wrong is unobservable.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CaseValue {
    /// A case of an `int`-backed enum.
    Int(i64),
    /// A case of a `uint`-backed enum.
    Uint(u64),
}

/// One argument of a command, in the order it was declared.
///
/// `nvs_types::commands::CommandArg`'s fields that survive the crossing. The
/// declared *type* is not among them — [`ArgConv`] is what a matcher needs of
/// it, and it is one closed set rather than the type lattice.
#[derive(Clone, Debug)]
pub struct CommandArg {
    /// The parameter's own name, sigil-less — what a positional argument is
    /// called in usage text.
    pub param: String,
    /// Every spelling this argument answers to, with the `-`/`--` a command
    /// line writes. **Empty exactly for a positional argument**, which is how
    /// the two are told apart here for the reason the compiler's own row states:
    /// two fields that must agree are two fields that can disagree.
    pub spellings: Vec<String>,
    /// The `#[Option]`'s `about:`, or `None` on a positional argument.
    pub about: Option<String>,
    /// The parameter's declared default, as the text a command line would have
    /// written to supply it — `Some("3")` for `rule:tooling/commands-are-compiled`'s `#[Option] uint $retries =
    /// 3`, and `None` for an argument a command line must fill itself.
    ///
    /// Text rather than a constant, because [`ArgConv`] already turns a word
    /// into the parameter's value and a defaulted argument is then the same
    /// value a written one would have been; `nvs_types::commands::CommandArg`'s
    /// own field is the home of that reasoning. **A flag ignores it** — `rule:tooling/commands-are-compiled`
    /// gives an option that is `bool` by being *written*, so the one nobody
    /// wrote is `false` whatever its declaration says.
    pub default: Option<String>,
    /// What this argument's text becomes before the handler is called.
    pub conv: ArgConv,
}

impl CommandArg {
    /// Whether this argument is an option rather than a positional — see
    /// [`Self::spellings`].
    #[must_use]
    pub fn is_option(&self) -> bool {
        !self.spellings.is_empty()
    }
}

/// One row of `rule:tooling/commands-are-compiled`'s table: a declared command and the arguments a command line
/// fills.
#[derive(Clone, Debug)]
pub struct Command {
    /// `rule:tooling/commands-are-compiled`'s `name:` — the word a command line selects this command by.
    pub name: String,
    /// `rule:tooling/commands-are-compiled`'s `about:`, the line a usage page renders beside the name, or `None`
    /// where the author wrote none. Nothing is derived from the method's name.
    pub about: Option<String>,
    /// `Class::method` the `#[Command]` was attached to, which is what `rule:tooling/commands-are-compiled`'s
    /// dispatch calls.
    pub handler: String,
    /// Every parameter in declaration order, positionals and options in one
    /// list, because that order *is* the positional order.
    pub args: Vec<CommandArg>,
}

/// Every command the program declares, in the compiler's own load order.
///
/// A `Vec` rather than a map, which is the compiler-side table's shape and its
/// reason: order is what makes a rendered page deterministic for an unchanged
/// program. A duplicate name cannot reach here at all — `rule:tooling/commands-are-compiled` makes it a compile
/// error.
#[derive(Clone, Debug, Default)]
pub struct CommandTable {
    rows: Vec<Command>,
}

impl CommandTable {
    /// The table holding `rows`, in the order they are to be rendered.
    #[must_use]
    pub fn new(rows: Vec<Command>) -> Self {
        Self { rows }
    }

    /// Every row, in load order.
    #[must_use]
    pub fn rows(&self) -> &[Command] {
        &self.rows
    }

    /// The row a command line's first word names, or `None` where the program
    /// declares no such command.
    #[must_use]
    pub fn named(&self, name: &str) -> Option<&Command> {
        self.rows.iter().find(|row| row.name == name)
    }
}
